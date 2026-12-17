//! Lokale Konten (LocalAccounts.ps1, ab 18.0)

use crate::auth::bruteforce::{clear_login_failures, register_login_failure, test_login_locked};
use crate::auth::session::{remove_bib_session, remove_sessions_where, set_session_cookie, Access};
use crate::auth::setup::{new_password_hash_async, new_setup_password, test_password_hash_async, test_setup_account_open, PBKDF2_ITERATIONS, SETUP_SAM};
use crate::db::{write_audit, write_audit_system, Db, P};
use crate::error::{ApiError, ApiResult};
use crate::http::{Reply, Req};
use crate::util::{get_in_bool, get_in_str, get_paging, get_query_choice, get_search_clause, has_key, imatch, in_text, new_page_result, ps_eq, Obj, RowExt};
use serde_json::{json, Value};

pub const LOCAL_SAM_PATTERN: &str = r"^[a-z0-9][a-z0-9._-]{1,63}$";
pub const LOCAL_RESERVED_SAMS: &[&str] = &["system", "gast", "guest", "notfall"];
pub const LOCAL_MIN_PASSWORD_LENGTH: usize = 12;
pub const LOCAL_ROLES: &[(&str, &str)] = &[("user", "Schülerin/Schüler bzw. Nutzer"), ("teacher", "Lehrkraft"), ("admin", "Schulträger-Administration")];
const LOCAL_MUST_CHANGE_ALLOWED: &[&str] = &["Invoke-ApiMe", "Invoke-ApiLogout", "Invoke-ApiMyPassword", "Invoke-ApiKinds"];

/// Test-LocalAccountAdmin
pub async fn test_local_account_admin(db: &mut Db, sam: &str) -> bool {
    if sam.is_empty() {
        return false;
    }
    db.scalar("SELECT 1 FROM local_accounts WHERE sam = @s AND role = 'admin' AND NOT locked", &params! {"s" => sam}).await.map(|c| !c.is_null()).unwrap_or(false)
}

/// Get-LocalAdminAccounts
pub async fn get_local_admin_accounts(db: &mut Db) -> Vec<Obj> {
    db.rows("SELECT la.sam, u.display_name, la.locked, la.created_by, la.created_at FROM local_accounts la JOIN users u ON u.sam = la.sam WHERE la.role = 'admin' ORDER BY u.display_name, la.sam", &params! {}).await.unwrap_or_default()
}

/// Assert-LocalPasswordPolicy
pub fn assert_local_password_policy(password: &str, sam: &str) -> ApiResult<()> {
    let n = crate::log::len_utf16(password);
    if n < LOCAL_MIN_PASSWORD_LENGTH {
        stop_api!(400, format!("Das Kennwort muss mindestens {LOCAL_MIN_PASSWORD_LENGTH} Zeichen lang sein."));
    }
    if n > 256 {
        stop_api!(400, "Das Kennwort ist zu lang (höchstens 256 Zeichen).");
    }
    if !sam.is_empty() && password.to_lowercase().contains(&sam.to_lowercase()) {
        stop_api!(400, "Das Kennwort darf den Anmeldenamen nicht enthalten.");
    }
    if imatch(password, r"^\s|\s$") {
        stop_api!(400, "Das Kennwort darf nicht mit Leerzeichen beginnen oder enden.");
    }
    Ok(())
}

/// Remove-AccountSessions
pub fn remove_account_sessions(sam: &str, except_sid: &str) -> usize {
    remove_sessions_where(|s| ps_eq(&s.sam, sam) && s.sid != except_sid)
}

/// Test-OtherOwnerAccessRemains
pub async fn test_other_owner_access_remains(db: &mut Db, sam: &str) -> ApiResult<bool> {
    if crate::config::test_ad_enabled(&crate::state::cfg()) {
        return Ok(true);
    }
    if test_setup_account_open(db).await {
        return Ok(true);
    }
    let n = db.scalar_i64("SELECT count(*) FROM local_accounts WHERE role = 'admin' AND NOT locked AND password_hash IS NOT NULL AND sam <> @s", &params! {"s" => sam}).await?;
    Ok(n > 0)
}

pub struct LocalLogin {
    pub ok: bool,
    pub access: Option<Access>,
    pub must_change: bool,
}

/// Invoke-LocalLogin: `None` = kein lokales Konto
pub async fn invoke_local_login(db: &mut Db, sam: &str, password: &str) -> ApiResult<Option<LocalLogin>> {
    let row = db
        .row(
            r#"SELECT la.sam, la.role, la.tenant_id, la.password_hash, la.must_change, la.locked, u.display_name, u.mail, coalesce(t.active, false) AS tenant_active
FROM local_accounts la
JOIN users u ON u.sam = la.sam
LEFT JOIN tenants t ON t.id = la.tenant_id
WHERE la.sam = @s"#,
            &params! {"s" => sam},
        )
        .await;
    let row = match row {
        Ok(Some(r)) => r,
        _ => return Ok(None),
    };
    if !test_password_hash_async(password, &row.s("passwordHash")).await {
        return Ok(Some(LocalLogin { ok: false, access: None, must_change: false }));
    }
    if row.b("locked") {
        return Ok(Some(LocalLogin { ok: true, access: Some(Access { denied: "Ihr Konto ist gesperrt. Bitte wenden Sie sich an die Schulträger-Administration.".into(), ..Default::default() }), must_change: false }));
    }
    let mut role = row.s("role");
    if role != "admin" && crate::ad::admins::test_school_owner_admin(db, sam, "", None).await? {
        role = "admin".into();
    }
    let tenant_id = if row.s("tenantId").is_empty() { None } else { Some(row.s("tenantId")) };
    let mut denied = String::new();
    if role != "admin" {
        if tenant_id.is_none() {
            denied = "Ihr Konto ist keiner Schule zugeordnet. Bitte wenden Sie sich an die Schulträger-Administration.".into();
        } else if !row.b("tenantActive") {
            denied = "Die Schule Ihres Kontos ist nicht (mehr) aktiv. Bitte wenden Sie sich an die Schulträger-Administration.".into();
        }
    }
    if denied.is_empty() {
        db.exec("UPDATE local_accounts SET last_login = now() WHERE sam = @s", &params! {"s" => sam}).await?;
        // Älteren Hash (weniger Runden) mit dem eben geprüften Kennwort auf den aktuellen Stand bringen
        let stored = row.s("passwordHash");
        if crate::auth::setup::password_hash_iterations(&stored).map(|n| n < PBKDF2_ITERATIONS).unwrap_or(false) {
            let h = new_password_hash_async(password, PBKDF2_ITERATIONS).await;
            if !h.is_empty() {
                db.exec("UPDATE local_accounts SET password_hash = @h WHERE sam = @s AND password_hash = @old", &params! {"h" => h, "s" => sam, "old" => stored}).await?;
            }
        }
    }
    let mut name = row.s("displayName");
    if name.is_empty() {
        name = sam.to_string();
    }
    let access = Access { sam: sam.to_string(), dn: String::new(), display_name: name, mail: row.s("mail"), tenant_id, role, is_teacher: row.s("role") == "teacher", denied, ad_groups: None };
    Ok(Some(LocalLogin { ok: true, access: Some(access), must_change: row.b("mustChange") }))
}

/// Assert-LocalSession
pub async fn assert_local_session(req: &mut Req, handler: &str) -> ApiResult<()> {
    let s = req.sess();
    if !req.has_session() || !s.is_local {
        return Ok(());
    }
    let row = req.db.row("SELECT locked, must_change FROM local_accounts WHERE sam = @s", &params! {"s" => s.sam.clone()}).await?;
    if row.is_none() || row.b("locked") {
        remove_bib_session(&s.sid);
        set_session_cookie(&mut req.ctx, "", true);
        stop_api!(401, "Ihr Konto wurde gesperrt oder gelöscht.", "auth");
    }
    if s.local_must_change && !LOCAL_MUST_CHANGE_ALLOWED.contains(&handler) {
        stop_api!(403, "Bitte ändern Sie zuerst Ihr Kennwort.", "local_password");
    }
    Ok(())
}

/// POST /api/my/password
pub async fn invoke_api_my_password(req: &mut Req) -> ApiResult<Reply> {
    let s = req.sess();
    if !s.is_local {
        stop_api!(409, "Ihr Kennwort verwalten Sie im Active Directory (bzw. beim Einrichtungskonto über dessen eigenen Dialog).");
    }
    let input = req.body().await?;
    let cur = in_text(&input, "current");
    let new = in_text(&input, "password");
    let sam = s.sam.clone();
    assert_local_password_policy(&new, &sam)?;
    if new == cur {
        stop_api!(400, "Das neue Kennwort muss sich vom bisherigen unterscheiden.");
    }
    if test_login_locked(&sam, &req.ip) {
        stop_api!(429, "Zu viele Fehlversuche. Bitte warten Sie 15 Minuten und versuchen Sie es dann erneut.");
    }
    let row = req.db.row("SELECT password_hash, locked FROM local_accounts WHERE sam = @s", &params! {"s" => sam.clone()}).await?;
    if row.is_none() || row.b("locked") {
        stop_api!(401, "Ihr Konto wurde gesperrt oder gelöscht.", "auth");
    }
    if !test_password_hash_async(&cur, &row.s("passwordHash")).await {
        register_login_failure(&sam, &req.ip);
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        stop_api!(400, "Das bisherige Kennwort stimmt nicht.");
    }
    let h = new_password_hash_async(&new, PBKDF2_ITERATIONS).await;
    req.db.exec("UPDATE local_accounts SET password_hash = @h, must_change = false, password_changed_at = now(), updated_at = now(), updated_by = @s WHERE sam = @s", &params! {"h" => h, "s" => sam.clone()}).await?;
    req.sess_mut(|x| x.local_must_change = false);
    let other = remove_account_sessions(&sam, &s.sid);
    write_audit(req, "local.password.self", &sam, Some(json!({ "otherSessionsEnded": other })), "").await?;
    Ok(crate::api::public::get_me_object(req).await?.into())
}

/// Get-LocalAccountView
pub async fn get_local_account_view(db: &mut Db, sam: &str) -> ApiResult<Option<Obj>> {
    db.row(
        r#"SELECT la.sam, u.display_name, u.mail, la.role, la.tenant_id, t.short_name AS tenant_name, la.locked, la.must_change,
       (la.password_hash IS NOT NULL) AS has_password, la.created_at, la.created_by, la.updated_at, la.updated_by, la.password_changed_at, la.last_login,
       (SELECT count(*) FROM loans l WHERE l.borrower_sam = la.sam AND l.return_date IS NULL) AS open_loans
FROM local_accounts la JOIN users u ON u.sam = la.sam LEFT JOIN tenants t ON t.id = la.tenant_id
WHERE la.sam = @s"#,
        &params! {"s" => sam},
    )
    .await
}

fn opt_obj(o: Option<Obj>) -> Value {
    o.map(Value::Object).unwrap_or(Value::Null)
}

/// GET /api/admin/accounts
pub async fn invoke_api_local_accounts(req: &mut Req) -> ApiResult<Reply> {
    let paging = get_paging(req.q("page").as_deref(), req.q("pageSize").as_deref(), 25);
    let search = get_search_clause("u.search_text", &req.qs("q"), "s");
    let role = get_query_choice(req.q("role").as_deref(), &["user", "teacher", "admin"]);
    let state = get_query_choice(req.q("state").as_deref(), &["locked", "mustchange", "active"]);
    let tenant = crate::util::net_trim(&req.qs("tenant")).to_string();
    if crate::log::len_utf16(&tenant) > 40 {
        stop_api!(400, "Ungültige Schule.");
    }
    let wh = match state.as_str() {
        "locked" => "AND la.locked",
        "mustchange" => "AND la.must_change AND NOT la.locked",
        "active" => "AND NOT la.locked",
        _ => "",
    };
    let mut p = search.params.clone();
    p.extend(params! {"role" => role, "tenant" => tenant, "limit" => paging.size as i32, "offset" => paging.offset as i32});
    let sql = format!(
        r#"SELECT la.sam, u.display_name, u.mail, la.role, la.tenant_id, t.short_name AS tenant_name, la.locked, la.must_change,
       (la.password_hash IS NOT NULL) AS has_password, la.created_at, la.created_by, la.updated_at, la.password_changed_at, la.last_login,
       (SELECT count(*) FROM loans l WHERE l.borrower_sam = la.sam AND l.return_date IS NULL) AS open_loans,
       count(*) OVER() AS total
FROM local_accounts la JOIN users u ON u.sam = la.sam LEFT JOIN tenants t ON t.id = la.tenant_id
WHERE (@role = '' OR la.role = @role) AND (@tenant = '' OR la.tenant_id = @tenant) {wh} {}
ORDER BY u.display_name, la.sam
LIMIT @limit OFFSET @offset"#,
        search.sql
    );
    let rows = req.db.rows(&sql, &p).await?;
    let mut page = new_page_result(rows, &paging);
    let sum = req.db.row("SELECT count(*) AS total, count(*) FILTER (WHERE locked) AS locked, count(*) FILTER (WHERE must_change AND NOT locked) AS must_change, count(*) FILTER (WHERE role = 'admin' AND NOT locked) AS admins FROM local_accounts", &params! {}).await?;
    let o = page.as_object_mut().unwrap();
    o.insert("summary".into(), json!({ "total": sum.i("total"), "locked": sum.i("locked"), "mustChange": sum.i("mustChange"), "admins": sum.i("admins") }));
    o.insert("roles".into(), Value::Array(LOCAL_ROLES.iter().map(|(v, l)| json!({ "value": v, "label": l })).collect()));
    o.insert("minPasswordLength".into(), json!(LOCAL_MIN_PASSWORD_LENGTH));
    o.insert("adEnabled".into(), json!(crate::config::test_ad_enabled(&crate::state::cfg())));
    o.insert("me".into(), json!(req.sam()));
    Ok(page.into())
}

/// Read-LocalRoleTenant
async fn read_local_role_tenant(db: &mut Db, input: &Obj, role: &str) -> ApiResult<Option<String>> {
    if !LOCAL_ROLES.iter().any(|(r, _)| ps_eq(r, role)) {
        stop_api!(400, "Bitte wählen Sie eine Rolle (Schülerin/Schüler, Lehrkraft oder Schulträger-Administration).");
    }
    let tenant = get_in_str(input, "tenantId", 40, false, "Schule")?;
    if tenant.is_empty() {
        if role != "admin" {
            stop_api!(400, "Bitte wählen Sie die Schule des Kontos.");
        }
        return Ok(None);
    }
    let ok = db.scalar("SELECT 1 FROM tenants WHERE id = @t AND active", &params! {"t" => tenant.clone()}).await?;
    if ok.is_null() {
        stop_api!(400, "Diese Schule gibt es nicht oder sie ist nicht aktiv.");
    }
    Ok(Some(tenant))
}

/// Read-LocalMail
fn read_local_mail(input: &Obj) -> ApiResult<Option<String>> {
    let m = get_in_str(input, "mail", 254, false, "Mail-Adresse")?;
    if m.is_empty() {
        return Ok(None);
    }
    if !crate::mail::test_mail_address(&m) {
        stop_api!(400, "Das ist keine gültige Mail-Adresse.");
    }
    Ok(Some(m))
}

/// POST /api/admin/accounts
pub async fn invoke_api_local_account_create(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let sam = crate::util::net_trim(&get_in_str(&input, "sam", 64, true, "Anmeldename")?).to_lowercase();
    if !imatch(&sam, LOCAL_SAM_PATTERN) {
        stop_api!(400, "Der Anmeldename muss 2 bis 64 Zeichen lang sein und darf nur Kleinbuchstaben a–z, Ziffern, Punkt, Binde- und Unterstrich enthalten (erstes Zeichen Buchstabe oder Ziffer).");
    }
    if sam == SETUP_SAM || LOCAL_RESERVED_SAMS.contains(&sam.as_str()) {
        stop_api!(400, format!("Der Anmeldename „{sam}“ ist reserviert."));
    }
    let name = crate::util::net_trim(&get_in_str(&input, "displayName", 200, true, "Anzeigename")?).to_string();
    if crate::log::len_utf16(&name) < 2 {
        stop_api!(400, "Der Anzeigename ist zu kurz.");
    }
    let mail = read_local_mail(&input)?;
    let role = get_in_str(&input, "role", 20, true, "Rolle")?;
    let tenant = read_local_role_tenant(&mut req.db, &input, &role).await?;
    let mut must_change = true;
    if has_key(&input, "mustChange") {
        must_change = get_in_bool(&input, "mustChange");
    }
    let mut pw = in_text(&input, "password");
    let mut generated = false;
    if pw.is_empty() {
        pw = new_setup_password();
        generated = true;
        must_change = true;
    }
    assert_local_password_policy(&pw, &sam)?;

    if let Some(ex) = req.db.row("SELECT sam, dn FROM users WHERE sam = @s", &params! {"s" => sam.clone()}).await? {
        if !ex.s("dn").is_empty() {
            stop_api!(409, format!("Den Anmeldenamen „{sam}“ gibt es bereits als AD-Konto."));
        }
        stop_api!(409, format!("Den Anmeldenamen „{sam}“ gibt es bereits."));
    }
    let mut warning = String::new();
    if crate::config::test_ad_enabled(&crate::state::cfg()) {
        match crate::ad::ldap::get_directory_user(&sam).await {
            Ok(Some(_)) => stop_api!(409, format!("Den Anmeldenamen „{sam}“ gibt es im Active Directory. Ein lokales Konto mit demselben Namen würde das AD-Konto verdecken – bitte einen anderen Namen wählen.")),
            Ok(None) => {}
            Err(e) => {
                crate::log_warn!("Lokales Konto {}: AD-Prüfung nicht möglich: {}", sam, crate::ad::ldap::format_ad_error(&e));
                warning = "Das Active Directory war nicht erreichbar; ob es dort ein gleichnamiges Konto gibt, wurde nicht geprüft.".into();
            }
        }
    }
    let by = req.sam();
    let hash = new_password_hash_async(&pw, PBKDF2_ITERATIONS).await;
    let tenant_s = tenant.clone().unwrap_or_default();
    crate::tx!(req.db, {
        req.db
            .exec(
                "INSERT INTO users (sam, tenant_id, display_name, mail, dn, is_teacher, enabled) VALUES (@s, @t::text, @n, @m::text, NULL, @teacher, true)",
                &params! {"s" => sam.clone(), "t" => tenant.clone(), "n" => name.clone(), "m" => mail.clone(), "teacher" => role == "teacher"},
            )
            .await?;
        req.db
            .exec(
                "INSERT INTO local_accounts (sam, role, tenant_id, password_hash, must_change, created_by, updated_by, password_changed_at) VALUES (@s, @r, @t::text, @h, @mc, @by, @by, now())",
                &params! {"s" => sam.clone(), "r" => role.clone(), "t" => tenant.clone(), "h" => hash.clone(), "mc" => must_change, "by" => by.clone()},
            )
            .await?;
        write_audit(req, "local.create", &sam, Some(json!({ "role": role, "mustChange": must_change, "generated": generated })), &tenant_s).await?;
        Ok(())
    });
    let acc = get_local_account_view(&mut req.db, &sam).await?;
    let mut out = json!({ "ok": true, "account": opt_obj(acc), "warning": if warning.is_empty() { Value::Null } else { json!(warning) } });
    if generated {
        out.as_object_mut().unwrap().insert("password".into(), json!(pw));
    }
    Ok(out.into())
}

/// PUT /api/admin/accounts/{sam}
pub async fn invoke_api_local_account_update(req: &mut Req) -> ApiResult<Reply> {
    let sam = req.p("sam").to_lowercase();
    let mut input = req.body().await?;
    let cur = match get_local_account_view(&mut req.db, &sam).await? {
        Some(c) => c,
        None => stop_api!(404, "Dieses lokale Konto gibt es nicht (mehr)."),
    };
    let me = req.sess();
    let is_self = ps_eq(&sam, &me.sam);
    let mut name = cur.s("displayName");
    if has_key(&input, "displayName") {
        name = crate::util::net_trim(&get_in_str(&input, "displayName", 200, true, "Anzeigename")?).to_string();
        if crate::log::len_utf16(&name) < 2 {
            stop_api!(400, "Der Anzeigename ist zu kurz.");
        }
    }
    let mut mail: Option<String> = cur.opt_s("mail");
    if has_key(&input, "mail") {
        mail = read_local_mail(&input)?;
    }
    let mut role = cur.s("role");
    let mut tenant: Option<String> = if cur.s("tenantId").is_empty() { None } else { Some(cur.s("tenantId")) };
    if has_key(&input, "role") || has_key(&input, "tenantId") {
        if has_key(&input, "role") {
            role = get_in_str(&input, "role", 20, true, "Rolle")?;
        }
        if !has_key(&input, "tenantId") {
            input.insert("tenantId".into(), tenant.clone().map(Value::String).unwrap_or(Value::Null));
        }
        tenant = read_local_role_tenant(&mut req.db, &input, &role).await?;
    }
    let mut locked = cur.b("locked");
    if has_key(&input, "locked") {
        locked = get_in_bool(&input, "locked");
    }
    let loses_admin = (cur.s("role") == "admin" && !cur.b("locked")) && (!ps_eq(&role, "admin") || locked);
    if is_self && (locked || !ps_eq(&role, &cur.s("role"))) {
        stop_api!(409, "Ihr eigenes Konto können Sie nicht sperren und seine Rolle nicht ändern. Das muss eine andere Person der Schulträger-Administration tun.", "self-lockout");
    }
    if loses_admin && !test_other_owner_access_remains(&mut req.db, &sam).await? {
        stop_api!(409, "Das ist das letzte aktive Konto der Schulträger-Administration (kein Active Directory eingerichtet). Legen Sie zuerst ein weiteres an.", "self-lockout");
    }
    let mut changed = Obj::new();
    if !ps_eq(&name, &cur.s("displayName")) {
        changed.insert("displayName".into(), json!(true));
    }
    if !ps_eq(&mail.clone().unwrap_or_default(), &cur.s("mail")) {
        changed.insert("mail".into(), json!(true));
    }
    if !ps_eq(&role, &cur.s("role")) {
        changed.insert("role".into(), json!(role));
    }
    let tenant_s = tenant.clone().unwrap_or_default();
    if !ps_eq(&tenant_s, &cur.s("tenantId")) {
        changed.insert("tenantId".into(), tenant.clone().map(Value::String).unwrap_or(Value::Null));
    }
    if locked != cur.b("locked") {
        changed.insert("locked".into(), json!(locked));
    }
    if changed.is_empty() {
        stop_api!(400, "Es wurde nichts geändert.");
    }
    let by = me.sam.clone();
    let action = if changed.contains_key("locked") {
        if locked {
            "local.lock"
        } else {
            "local.unlock"
        }
    } else {
        "local.update"
    };
    crate::tx!(req.db, {
        req.db
            .exec(
                "UPDATE users SET display_name = @n, mail = @m::text, tenant_id = @t::text, is_teacher = @teacher, enabled = NOT @l WHERE sam = @s",
                &params! {"n" => name.clone(), "m" => mail.clone(), "t" => tenant.clone(), "teacher" => role == "teacher", "l" => locked, "s" => sam.clone()},
            )
            .await?;
        req.db
            .exec(
                "UPDATE local_accounts SET role = @r, tenant_id = @t::text, locked = @l, updated_at = now(), updated_by = @by WHERE sam = @s",
                &params! {"r" => role.clone(), "t" => tenant.clone(), "l" => locked, "by" => by.clone(), "s" => sam.clone()},
            )
            .await?;
        write_audit(req, action, &sam, Some(Value::Object(changed.clone())), &tenant_s).await?;
        Ok(())
    });
    let mut ended = 0;
    if changed.contains_key("role") || changed.contains_key("tenantId") || locked {
        ended = remove_account_sessions(&sam, &me.sid);
    }
    let acc = get_local_account_view(&mut req.db, &sam).await?;
    Ok(json!({ "ok": true, "account": opt_obj(acc), "sessionsEnded": ended }).into())
}

/// POST /api/admin/accounts/{sam}/password
pub async fn invoke_api_local_account_password(req: &mut Req) -> ApiResult<Reply> {
    let sam = req.p("sam").to_lowercase();
    if ps_eq(&sam, &req.sam()) {
        stop_api!(409, "Ihr eigenes Kennwort ändern Sie über „Kennwort ändern“ oben bei Ihrem Namen.");
    }
    let cur = match get_local_account_view(&mut req.db, &sam).await? {
        Some(c) => c,
        None => stop_api!(404, "Dieses lokale Konto gibt es nicht (mehr)."),
    };
    let input = req.body().await?;
    let mut must_change = true;
    if has_key(&input, "mustChange") {
        must_change = get_in_bool(&input, "mustChange");
    }
    let mut pw = in_text(&input, "password");
    let mut generated = false;
    if pw.is_empty() {
        pw = new_setup_password();
        generated = true;
        must_change = true;
    }
    assert_local_password_policy(&pw, &sam)?;
    let h = new_password_hash_async(&pw, PBKDF2_ITERATIONS).await;
    req.db
        .exec(
            "UPDATE local_accounts SET password_hash = @h, must_change = @mc, password_changed_at = now(), updated_at = now(), updated_by = @by WHERE sam = @s",
            &params! {"h" => h, "mc" => must_change, "by" => req.sam(), "s" => sam.clone()},
        )
        .await?;
    clear_login_failures(&sam);
    let ended = remove_account_sessions(&sam, "");
    write_audit(req, "local.password.reset", &sam, Some(json!({ "mustChange": must_change, "generated": generated, "sessionsEnded": ended })), &cur.s("tenantId")).await?;
    let acc = get_local_account_view(&mut req.db, &sam).await?;
    let mut out = json!({ "ok": true, "account": opt_obj(acc), "sessionsEnded": ended });
    if generated {
        out.as_object_mut().unwrap().insert("password".into(), json!(pw));
    }
    Ok(out.into())
}

/// DELETE /api/admin/accounts/{sam}
pub async fn invoke_api_local_account_delete(req: &mut Req) -> ApiResult<Reply> {
    let sam = req.p("sam").to_lowercase();
    if ps_eq(&sam, &req.sam()) {
        stop_api!(409, "Ihr eigenes Konto können Sie nicht löschen.", "self-lockout");
    }
    let mut res = crate::tx!(req.db, {
        let cur = match req.db.row("SELECT la.sam, la.role, la.locked, la.tenant_id FROM local_accounts la WHERE la.sam = @s FOR UPDATE", &params! {"s" => sam.clone()}).await? {
            Some(c) => c,
            None => stop_api!(404, "Dieses lokale Konto gibt es nicht (mehr)."),
        };
        if cur.s("role") == "admin" && !cur.b("locked") && !test_other_owner_access_remains(&mut req.db, &sam).await? {
            stop_api!(409, "Das ist das letzte aktive Konto der Schulträger-Administration (kein Active Directory eingerichtet). Legen Sie zuerst ein weiteres an.", "self-lockout");
        }
        let open = req.db.scalar_i64("SELECT count(*) FROM loans WHERE borrower_sam = @s AND return_date IS NULL", &params! {"s" => sam.clone()}).await?;
        if open > 0 {
            stop_api!(409, format!("Das Konto hat noch {open} Medien ausgeliehen. Bitte zuerst zurücknehmen."));
        }
        req.db.exec("DELETE FROM admin_grants WHERE subject_type = 'user' AND subject_key = @s", &params! {"s" => sam.clone()}).await?;
        let anon = crate::domain::users::remove_user_account(&mut req.db, &sam).await?;
        req.db.exec("DELETE FROM local_accounts WHERE sam = @s", &params! {"s" => sam.clone()}).await?;
        write_audit(req, "local.delete", &sam, Some(json!({ "anonymizedLoans": anon })), &cur.s("tenantId")).await?;
        Ok(json!({ "ok": true, "anonymizedLoans": anon }))
    });
    res.as_object_mut().unwrap().insert("sessionsEnded".into(), json!(remove_account_sessions(&sam, "")));
    Ok(res.into())
}

/// Invoke-LegacyTestModeMigration (Start): früheren Testmodus in lokale Konten überführen
pub async fn invoke_legacy_test_mode_migration(db: &mut Db) -> ApiResult<Option<(i64, bool)>> {
    let keys: Vec<String> = ["Auth.Mode", "Auth.TestUsers", "Auth.TestGroups", "Auth.TestComputers"].iter().map(|s| s.to_string()).collect();
    let rows = db.rows("SELECT key, value::text AS value FROM app_settings WHERE key = ANY(@k)", &params! {"k" => keys.clone()}).await?;
    if rows.is_empty() {
        return Ok(None);
    }
    let mut vals = std::collections::HashMap::new();
    for r in &rows {
        vals.insert(r.s("key"), serde_json::from_str::<Value>(&r.s("value")).unwrap_or(Value::Null));
    }
    let get = |k: &str| vals.get(k).cloned().unwrap_or(Value::Null);
    let mode = crate::util::ps_str(&get("Auth.Mode"));
    let was_test = mode == "Test";
    let mut report: Vec<Obj> = Vec::new();
    let test_users = crate::util::as_list(&get("Auth.TestUsers"));
    let groups = get("Auth.TestGroups");
    let computers = get("Auth.TestComputers");
    let (created, skipped) = crate::tx!(db, {
        let mut created = 0i64;
        if was_test {
            for tu in &test_users {
                let tu = match tu.as_object() {
                    Some(o) => o.clone(),
                    None => continue,
                };
                let sam = crate::util::net_trim(&tu.s("sam")).to_lowercase();
                let mut entry = Obj::new();
                entry.insert("sam".into(), json!(sam));
                entry.insert("role".into(), json!(tu.s("role")));
                entry.insert("tenantId".into(), json!(tu.s("tenantId")));
                entry.insert("displayName".into(), json!(tu.s("displayName")));
                entry.insert("migrated".into(), json!(false));
                entry.insert("note".into(), json!(""));
                let idx = report.len();
                report.push(entry);
                macro_rules! note {
                    ($t:expr) => {{
                        report[idx].insert("note".into(), json!($t));
                        continue;
                    }};
                }
                if !imatch(&sam, LOCAL_SAM_PATTERN) || sam == SETUP_SAM || LOCAL_RESERVED_SAMS.contains(&sam.as_str()) {
                    note!("ungültiger oder reservierter Anmeldename");
                }
                let mut role = tu.s("role");
                if !["user", "teacher", "admin"].iter().any(|r| ps_eq(r, &role)) {
                    role = "user".into();
                }
                let mut tenant: Option<String> = None;
                if !tu.s("tenantId").is_empty() && !db.scalar("SELECT 1 FROM tenants WHERE id = @t", &params! {"t" => tu.s("tenantId")}).await?.is_null() {
                    tenant = Some(tu.s("tenantId"));
                }
                if role != "admin" && tenant.is_none() {
                    note!("Schule fehlt oder existiert nicht");
                }
                if !db.scalar("SELECT 1 FROM local_accounts WHERE sam = @s", &params! {"s" => sam.clone()}).await?.is_null() {
                    note!("lokales Konto existiert bereits");
                }
                let u = db.row("SELECT sam, dn FROM users WHERE sam = @s", &params! {"s" => sam.clone()}).await?;
                if u.is_some() && !u.s("dn").is_empty() {
                    note!("gleichnamiges AD-Konto vorhanden");
                }
                let mut name = crate::util::net_trim(&tu.s("displayName")).to_string();
                if name.is_empty() {
                    name = sam.clone();
                }
                if crate::log::len_utf16(&name) > 200 {
                    name = crate::log::truncate_utf16(&name, 200).to_string();
                }
                let m = crate::util::net_trim(&tu.s("mail")).to_string();
                let mail: Option<String> = if m.is_empty() || crate::log::len_utf16(&m) > 254 || !crate::mail::test_mail_address(&m) { None } else { Some(m) };
                let pw = tu.s("password");
                let mut hash: Option<String> = None;
                let mut locked = false;
                if !pw.is_empty() {
                    hash = Some(new_password_hash_async(&pw, PBKDF2_ITERATIONS).await);
                } else {
                    locked = true;
                    report[idx].insert("note".into(), json!("ohne Kennwort: gesperrt angelegt"));
                }
                if u.is_none() {
                    db.exec("INSERT INTO users (sam, tenant_id, display_name, mail, is_teacher, enabled) VALUES (@s, @t::text, @n, @m::text, @teacher, @en)", &params! {"s" => sam.clone(), "t" => tenant.clone(), "n" => name.clone(), "m" => mail.clone(), "teacher" => role == "teacher", "en" => !locked}).await?;
                } else {
                    db.exec("UPDATE users SET tenant_id = @t::text, display_name = @n, mail = coalesce(@m::text, mail), is_teacher = @teacher, enabled = @en, missing_since = NULL WHERE sam = @s", &params! {"s" => sam.clone(), "t" => tenant.clone(), "n" => name.clone(), "m" => mail.clone(), "teacher" => role == "teacher", "en" => !locked}).await?;
                }
                db.exec("INSERT INTO local_accounts (sam, role, tenant_id, password_hash, must_change, locked, created_by, updated_by, password_changed_at) VALUES (@s, @r, @t::text, @h::text, true, @l, @by, @by, now())", &params! {"s" => sam.clone(), "r" => role.clone(), "t" => tenant.clone(), "h" => hash, "l" => locked, "by" => "Übernahme Testmodus"}).await?;
                report[idx].insert("migrated".into(), json!(true));
                created += 1;
            }
        }
        let archive = json!({
            "migratedAt": crate::util::iso_o_utc(&chrono::Utc::now()),
            "mode": mode,
            "users": report.iter().cloned().map(Value::Object).collect::<Vec<_>>(),
            "groups": groups,
            "computers": computers,
            "note": "Testmodus entfernt (S.A.M. 18.0). Kennwörter wurden nicht aufbewahrt; übernommene Testbenutzer sind lokale Konten (Schulträger → Benutzerkonten)."
        });
        db.exec("INSERT INTO app_settings (key, value, updated_by) VALUES ('System.LegacyTestMode', @v::jsonb, 'migration') ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now(), updated_by = EXCLUDED.updated_by", &params! {"v" => archive.to_string()}).await?;
        db.exec("DELETE FROM app_settings WHERE key = ANY(@k)", &params! {"k" => keys.clone()}).await?;
        let skipped = report.iter().filter(|e| !e.b("migrated")).count();
        write_audit_system(db, "Start", "legacy.testmode", "", Some(json!({ "mode": mode, "created": created, "skipped": skipped }))).await?;
        Ok::<_, ApiError>((created, skipped))
    });
    let _ = skipped;
    let mut warn = Vec::new();
    for e in &report {
        if !e.b("migrated") || !e.s("note").is_empty() {
            warn.push(format!("{}: {}", e.s("sam"), if e.s("note").is_empty() { "nicht übernommen".to_string() } else { e.s("note") }));
        }
    }
    if was_test {
        crate::log_warn!(
            "Der Testmodus wird nicht mehr unterstützt (ab S.A.M. 18.0). Die Einstellung Auth.Mode = Test wurde entfernt; {} Testbenutzer sind jetzt lokale Konten (Kennwort bei der nächsten Anmeldung ändern). Anmeldung: lokale Konten{}.",
            created,
            if crate::config::test_ad_enabled(&crate::state::cfg()) { " und Active Directory" } else { " (kein Active Directory eingerichtet)" }
        );
    } else {
        crate::log_info!("Veraltete Einträge des früheren Testmodus (Auth.Mode/Auth.TestUsers/…) aus den Einstellungen entfernt (aufbewahrt ohne Kennwörter unter System.LegacyTestMode).");
    }
    for w in warn {
        crate::log_warn!("Testbenutzer {}", w);
    }
    let _ = P::Null;
    Ok(Some((created, was_test)))
}
