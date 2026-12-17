//! API: Anmeldung, Sitzung, öffentlicher Bereich (Api.Public.ps1): Katalog, eigene Ausleihen, Vormerkungen, Erscheinungsbild.

use crate::auth::permissions::{get_effective_permissions, perm_keys, test_permission, PERM_ADMIN_KEY};
use crate::config::{cfg_b, cfg_find, cfg_i, cfg_s};
use crate::db::{merge_params, write_audit, Params};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::state::{cfg, st, Session};
use crate::util::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// Mandanten-Geltungsbereich
// ---------------------------------------------------------------------------

/// Ergebnis von Get-ScopeParams (`scopeAll`, `scopeTenant`)
#[derive(Debug, Clone)]
pub struct Scope {
    pub all: bool,
    pub tenant: String,
}

impl Scope {
    pub fn params(&self) -> Params {
        params! {"scopeAll" => self.all, "scopeTenant" => self.tenant.clone()}
    }
}

/// Get-ScopeParams: welche Mandanten eine Abfrage sehen darf (Mandant immer aus der Sitzung)
pub fn get_scope_params(req: &Req, query_tenant: &str, allow_cross: bool) -> Scope {
    let s = req.sess();
    if s.role == "guest" {
        return Scope { all: false, tenant: s.tenant_id.clone().unwrap_or_default() };
    }
    if s.role == "admin" {
        let mut t = query_tenant.to_string();
        if t.is_empty() {
            t = s.acting_tenant.clone().unwrap_or_default();
        }
        if t.is_empty() || ps_eq(&t, "all") {
            return Scope { all: true, tenant: String::new() };
        }
        return Scope { all: false, tenant: t };
    }
    if allow_cross {
        return Scope { all: true, tenant: String::new() };
    }
    Scope { all: false, tenant: s.tenant_id.clone().unwrap_or_default() }
}

/// Get-WriteTenant: Mandant, in dem geschrieben wird
pub fn get_write_tenant(req: &Req) -> ApiResult<String> {
    let s = req.sess();
    if s.role == "admin" {
        let t = s.acting_tenant.clone().unwrap_or_default();
        if t.is_empty() {
            stop_api!(400, "Bitte wählen Sie oben zuerst einen Mandanten (Schule) aus.");
        }
        return Ok(t);
    }
    Ok(s.tenant_id.clone().unwrap_or_default())
}

/// Assert-TenantAccess
pub fn assert_tenant_access(req: &Req, tenant_id: &str) -> ApiResult<()> {
    let s = req.sess();
    if s.role == "admin" {
        return Ok(());
    }
    if !ps_eq(&s.tenant_id.clone().unwrap_or_default(), tenant_id) {
        stop_api!(403, "Dieses Medium gehört zu einer anderen Schule (Mandant).");
    }
    Ok(())
}

/// `[long]$Req.Params.<name>`
pub fn param_long(req: &Req, name: &str) -> ApiResult<i64> {
    let v = req.p(name);
    match parse_net_int(&v) {
        Some(n) => Ok(n),
        None => Err(crate::error::ApiError::msg(format!("Der Wert \"{v}\" kann nicht in den Typ \"System.Int64\" konvertiert werden."))),
    }
}

// ---------------------------------------------------------------------------
// Sitzung
// ---------------------------------------------------------------------------

const TENANT_BRAND_SQL: &str = "SELECT t.id, t.name, t.short_name, t.brand_color, left(lg.sha256, 16) AS logo, t.age_groups
FROM tenants t LEFT JOIN tenant_logos lg ON lg.tenant_id = t.id
WHERE t.active ORDER BY t.name";

/// Get-ImageSpec (Meta.ps1) als JSON für /api/me
fn image_settings() -> Value {
    let spec = crate::meta::get_image_spec();
    json!({ "width": spec.width, "height": spec.height, "quality": num_f64(spec.quality), "auto": cfg_b(&cfg(), "Library.ImageFormat.AutoNormalize") })
}

/// Get-MeObject
pub async fn get_me_object(req: &mut Req) -> ApiResult<Value> {
    let c = cfg();
    let s = req.sess();
    let mut me = Obj::new();
    me.insert("sam".into(), json!(s.sam));
    me.insert("name".into(), json!(s.name));
    me.insert("role".into(), json!(s.role));
    me.insert("tenantId".into(), json!(s.tenant_id));
    me.insert("tenantName".into(), Value::Null);
    me.insert("actingTenant".into(), json!(s.acting_tenant));
    me.insert("csrf".into(), json!(s.csrf));
    let meta_on = cfg_b(&c, "Library.Metadata.Enabled");
    me.insert(
        "settings".into(),
        json!({
            "crossTenantCatalog": cfg_b(&c, "Library.CrossTenantCatalog"),
            "allowSelfRenewal": cfg_b(&c, "Library.AllowSelfRenewal"),
            "inventoryPrefix": cfg_s(&c, "Library.InventoryPrefix"),
            "authMode": crate::config::auth_mode_label(&c),
            "maxImportRows": cfg_i(&c, "Library.MaxImportRows"),
            "metadataEnabled": meta_on,
            "coversEnabled": meta_on && cfg_b(&c, "Library.Metadata.Covers.Enabled"),
            "imagesEnabled": crate::meta::image_search::test_image_search_enabled(),
            "cacheEnabled": crate::meta::cache::test_meta_cache_enabled(),
            "metaReview": crate::domain::records::review_enabled(),
            "image": image_settings(),
            "booking": {
                "dayStart": cfg_s(&c, "Library.Booking.DayStart"),
                "dayEnd": cfg_s(&c, "Library.Booking.DayEnd"),
                "slotMinutes": cfg_i(&c, "Library.Booking.SlotMinutes"),
                "maxAdvanceDays": cfg_i(&c, "Library.Booking.MaxAdvanceDays"),
                "maxHours": cfg_i(&c, "Library.Booking.MaxHours"),
            }
        }),
    );
    let perms = get_effective_permissions(req).await?;
    let mut perm_list: Vec<String> = Vec::new();
    let mut all_keys = vec![PERM_ADMIN_KEY];
    all_keys.extend(perm_keys());
    for k in all_keys {
        if perms.contains(k) {
            perm_list.push(k.to_string());
        }
    }
    me.insert("permissions".into(), json!(perm_list));
    me.insert("kinds".into(), json!(crate::domain::kinds::get_kind_views(&mut req.db).await));
    me.insert("libraryAdmin".into(), json!(perms.contains(PERM_ADMIN_KEY)));
    let tenants = req.db.rows(TENANT_BRAND_SQL, &params! {}).await?;
    if s.role == "admin" {
        me.insert("tenants".into(), json!(tenants));
    }
    let own = s.tenant_id.clone().unwrap_or_default();
    for t in &tenants {
        if !own.is_empty() && ps_eq(&t.s("id"), &own) {
            me.insert("tenantName".into(), t.v("shortName"));
        }
    }
    me.insert("school".into(), get_school_brand(&tenants, &get_brand_tenant_id(&s)));
    let setup = crate::auth::setup::get_setup_me_info(req).await;
    me.insert("setup".into(), setup);
    let rescue = crate::auth::rescue::get_rescue_me_info(req).await;
    me.insert("rescue".into(), rescue);
    let adh = crate::ad::health::get_ad_health_view(req).await.unwrap_or(Value::Null);
    me.insert("adHealth".into(), adh);
    me.insert(
        "local".into(),
        if s.is_local { json!({ "mustChange": s.local_must_change, "minPasswordLength": crate::auth::local_accounts::LOCAL_MIN_PASSWORD_LENGTH }) } else { Value::Null },
    );
    Ok(Value::Object(me))
}

/// Get-BrandTenantId
pub fn get_brand_tenant_id(s: &Session) -> String {
    if s.role == "admin" {
        return s.acting_tenant.clone().unwrap_or_default();
    }
    s.tenant_id.clone().unwrap_or_default()
}

/// Get-SchoolBrand
pub fn get_school_brand(tenants: &[Obj], tenant_id: &str) -> Value {
    if tenant_id.is_empty() {
        return Value::Null;
    }
    for t in tenants {
        if ps_eq(&t.s("id"), tenant_id) {
            let ages: Vec<String> = as_list(&t.v("ageGroups")).iter().map(ps_str).collect();
            return json!({ "id": t.s("id"), "name": t.s("name"), "shortName": t.s("shortName"), "color": t.v("brandColor"), "logo": t.v("logo"), "ageGroups": ages });
        }
    }
    Value::Null
}

/// ConvertTo-Sam (Ad.ps1): Anmeldename ohne Domäne, klein geschrieben
pub fn convert_to_sam(username: &str) -> String {
    let mut u = net_trim(username).to_string();
    if let Some(i) = u.rfind('\\') {
        u = u[i + 1..].to_string();
    } else if let Some(i) = u.find('@') {
        u = u[..i].to_string();
    }
    let u = u.to_lowercase();
    if cmatch(&u, r"^[\p{L}0-9][\p{L}0-9._-]{0,63}$") {
        return u;
    }
    String::new()
}

const LOGIN_FAILED: &str = "Anmeldung fehlgeschlagen. Bitte Benutzername und Passwort prüfen.";

pub async fn invoke_api_login(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let username = get_in_str(&input, "username", 128, true, "Benutzername")?;
    let password = in_text(&input, "password");
    if password.is_empty() {
        stop_api!(400, "Bitte geben Sie Benutzername und Passwort ein.");
    }
    if crate::log::len_utf16(&password) > 256 {
        stop_api!(400, "Das Passwort ist zu lang.");
    }
    let sam = convert_to_sam(&username);
    let ip = req.ip.clone();
    if sam.is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        stop_api!(401, LOGIN_FAILED);
    }
    if crate::auth::bruteforce::test_login_locked(&sam, &ip) {
        stop_api!(429, "Zu viele Fehlversuche. Bitte warten Sie 15 Minuten und versuchen Sie es dann erneut.");
    }

    // Reihenfolge: Notfallzugang, Einrichtungskonto, lokales Konto, Active Directory
    let mut access = None;
    let mut setup = None;
    let mut local = None;
    let rescue = crate::auth::rescue::invoke_rescue_login(req, &sam, &password).await?;
    if let Some(r) = &rescue {
        if r.ok {
            access = r.access.clone();
        }
    } else {
        setup = crate::auth::setup::invoke_setup_login(&mut req.db, &sam, &password).await;
        if let Some(s) = &setup {
            if s.ok {
                access = s.access.clone();
            }
        } else {
            local = crate::auth::local_accounts::invoke_local_login(&mut req.db, &sam, &password).await?;
            if let Some(l) = &local {
                if l.ok {
                    access = l.access.clone();
                }
            } else if crate::config::test_ad_enabled(&cfg()) {
                match crate::ad::ldap::invoke_ad_login(&mut req.db, &sam, &password).await {
                    Ok(a) => access = a,
                    Err(e) => {
                        log_error!("AD-Anmeldung technisch fehlgeschlagen: {e}");
                        stop_api!(503, "Der Anmeldeserver (Active Directory) ist derzeit nicht erreichbar (keiner der eingetragenen Domänencontroller antwortet). Bitte später erneut versuchen. (Für die Schulträger-Administration kann die Serveradministration einen zeitlich begrenzten Notfallzugang einschalten.)");
                    }
                }
            } else {
                // Unbekannter Name ohne AD: dieselbe Rechenzeit wie bei einem vorhandenen lokalen Konto
                crate::auth::setup::burn_password_check(&password).await;
            }
        }
    }

    let access = match access {
        Some(a) => a,
        None => {
            crate::auth::bruteforce::register_login_failure(&sam, &ip);
            log_warn!("Anmeldung fehlgeschlagen: {sam} von {ip}");
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            stop_api!(401, LOGIN_FAILED);
        }
    };
    if !access.denied.is_empty() {
        stop_api!(403, access.denied.clone());
    }
    crate::auth::bruteforce::clear_login_failures(&sam);

    let tenant_param = access.tenant_id.clone().filter(|t| !t.is_empty());
    let ad_known = access.ad_groups.is_some();
    let ad_groups: Vec<String> = access.ad_groups.clone().unwrap_or_default();
    req.db
        .exec(
            "INSERT INTO users (sam, tenant_id, display_name, mail, dn, is_teacher, enabled, last_login, ad_groups)
VALUES (@sam, @tenant::text, @name, @mail::text, @dn::text, @teacher, true, now(), @adgroups)
ON CONFLICT (sam) DO UPDATE SET tenant_id = EXCLUDED.tenant_id, display_name = EXCLUDED.display_name, mail = EXCLUDED.mail,
    dn = EXCLUDED.dn, is_teacher = EXCLUDED.is_teacher, enabled = true, last_login = now(), missing_since = NULL,
    ad_groups = CASE WHEN @adknown THEN EXCLUDED.ad_groups ELSE users.ad_groups END",
            &params! {"sam" => sam.clone(), "tenant" => tenant_param.clone(), "name" => access.display_name.clone(), "mail" => null_if_empty(&access.mail),
            "dn" => null_if_empty(&access.dn), "teacher" => access.is_teacher, "adgroups" => ad_groups, "adknown" => ad_known},
        )
        .await?;

    // Bestehende Sitzung dieses Browsers beenden (neue Kennung nach jeder Anmeldung)
    if let Some(old) = req.ctx.cookie(crate::auth::session::BIB_COOKIE) {
        if !old.is_empty() {
            crate::auth::session::remove_bib_session(&old);
        }
    }
    let session = crate::auth::session::new_bib_session(&access, &ip);
    let (is_setup, is_rescue) = {
        let mut s = session.lock();
        if let Some(st) = &setup {
            if st.ok {
                s.is_setup = true;
                s.setup_must_change = st.must_change;
            }
        }
        if let Some(r) = &rescue {
            if r.ok {
                s.is_rescue = true;
                s.rescue_activation = r.activation.clone();
            }
        }
        if let Some(l) = &local {
            if l.ok {
                s.is_local = true;
                s.local_must_change = l.must_change;
            }
        }
        (s.is_setup, s.is_rescue)
    };
    let sid = session.lock().sid.clone();
    req.session = Some(session);
    req.perms = None;
    crate::auth::session::set_session_cookie(&mut req.ctx, &sid, false);
    write_audit(req, "login", &sam, None, &access.tenant_id.clone().unwrap_or_default()).await?;
    if access.role == "admin" && !is_setup && !is_rescue {
        crate::auth::setup::invoke_setup_after_admin_login(&mut req.db, &sam).await;
    }
    Ok(get_me_object(req).await?.into())
}

pub async fn invoke_api_logout(req: &mut Req) -> ApiResult<Reply> {
    let sid = req.sess().sid;
    crate::auth::session::remove_bib_session(&sid);
    crate::auth::session::set_session_cookie(&mut req.ctx, "", true);
    Ok(json!({"ok": true}).into())
}

pub async fn invoke_api_me(req: &mut Req) -> ApiResult<Reply> {
    Ok(get_me_object(req).await?.into())
}

/// Schulträger-Admin: aktiven Mandanten wechseln (oder „alle“)
pub async fn invoke_api_set_tenant(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let t = get_in_str(&input, "tenantId", 40, false, "")?;
    if t.is_empty() || ps_eq(&t, "all") {
        req.sess_mut(|s| s.acting_tenant = None);
    } else {
        let ex = req.db.scalar("SELECT 1 FROM tenants WHERE id = @id AND active", &params! {"id" => t.clone()}).await?;
        if ex.is_null() {
            stop_api!(404, "Mandant nicht gefunden.");
        }
        req.sess_mut(|s| s.acting_tenant = Some(t.clone()));
    }
    req.perms = None;
    let tenants = req
        .db
        .rows("SELECT t.id, t.name, t.short_name, t.brand_color, left(lg.sha256, 16) AS logo, t.age_groups FROM tenants t LEFT JOIN tenant_logos lg ON lg.tenant_id = t.id WHERE t.active", &params! {})
        .await?;
    let acting = req.sess().acting_tenant;
    Ok(json!({ "ok": true, "actingTenant": acting, "school": get_school_brand(&tenants, &acting.clone().unwrap_or_default()) }).into())
}

// ---------------------------------------------------------------------------
// Katalog
// ---------------------------------------------------------------------------

pub async fn invoke_api_catalog(req: &mut Req) -> ApiResult<Reply> {
    let cross = cfg_b(&cfg(), "Library.CrossTenantCatalog");
    let scope = get_scope_params(req, &req.qs("tenant"), cross);
    let search = get_search_clause("i.search_text", &req.qs("q"), "q");
    let paging = get_paging(req.q("page").as_deref(), req.q("pageSize").as_deref(), 24);
    let keys = crate::domain::kinds::get_kind_keys(Some(&mut req.db)).await;
    let key_refs: Vec<&str> = keys.iter().map(|s| s.as_str()).collect();
    let p = merge_params(&[
        &scope.params(),
        &search.params,
        &params! {
            "type" => get_query_choice(req.q("type").as_deref(), &key_refs),
            "category" => req.qs("category"),
            "availOnly" => req.qs("available") == "1",
            "limit" => paging.size,
            "offset" => paging.offset
        },
    ]);
    let sql = format!(
        "SELECT i.inv_no, i.tenant_id, t.short_name AS tenant_name, i.item_type, i.title, i.creator, i.isbn, i.category, i.location,
       i.pub_year, i.cover_id, i.loanable,
       (l.id IS NOT NULL) AS loaned, l.due_date AS due_date, count(*) OVER() AS total
FROM item_full i
JOIN tenants t ON t.id = i.tenant_id
LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
WHERE (@scopeAll OR i.tenant_id = @scopeTenant)
  AND i.status = 'active'
  AND (@type = '' OR i.item_type = @type)
  AND (@category = '' OR i.category = @category)
  AND (NOT @availOnly OR (l.id IS NULL AND i.loanable))
{}  {}
ORDER BY i.title, i.inv_no
LIMIT @limit OFFSET @offset",
        crate::auth::guest::get_guest_item_sql(req, "i"),
        search.sql
    );
    let rows = req.db.rows(&sql, &p).await?;
    Ok(new_page_result(rows, &paging).into())
}

pub async fn invoke_api_catalog_item(req: &mut Req) -> ApiResult<Reply> {
    let inv = format_inv_no(&req.p("inv"));
    let cross = cfg_b(&cfg(), "Library.CrossTenantCatalog");
    let scope = get_scope_params(req, "", cross);
    let guest_sql = crate::auth::guest::get_guest_item_sql(req, "i");
    let sql = format!(
        "SELECT i.inv_no, i.tenant_id, t.short_name AS tenant_name, i.item_type, i.title, i.creator, i.isbn, i.category, i.location,
       i.item_condition, i.issn, i.ean, i.publisher, i.pub_year, i.edition, i.series, i.pages, i.language, i.subjects, i.description,
       bib_subject_labels(i.subjects) AS subject_list,
       i.cover_id, i.bookable, i.loanable, i.work_key, (l.id IS NOT NULL) AS loaned, l.due_date AS due_date,
       COALESCE(l.borrower_sam = @sam, false) AS loaned_by_me,
       EXISTS (SELECT 1 FROM reservations r WHERE r.inv_no = i.inv_no AND r.user_sam = @sam AND r.status = 'open') AS reserved_by_me,
       (SELECT count(*) FROM reservations r WHERE r.inv_no = i.inv_no AND r.status = 'open') AS reservation_count
FROM item_full i
JOIN tenants t ON t.id = i.tenant_id
LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
WHERE i.inv_no = @inv AND i.status = 'active' AND (@scopeAll OR i.tenant_id = @scopeTenant)
{guest_sql}"
    );
    let p = merge_params(&[&scope.params(), &params! {"inv" => inv.clone(), "sam" => req.sam()}]);
    let mut row = match req.db.row(&sql, &p).await? {
        Some(r) => r,
        None => stop_api!(404, "Medium nicht gefunden."),
    };
    if crate::auth::guest::test_guest_session(req) {
        row.insert("loanedByMe".into(), json!(false));
        row.insert("reservedByMe".into(), json!(false));
    }
    let work_key = row.s("workKey");
    row.shift_remove("workKey");
    let gsql = format!(
        "SELECT t.short_name AS tenant_name, coalesce(i.location, '') AS location,
       count(*) AS total,
       count(*) FILTER (WHERE l.id IS NULL AND i.loanable) AS available,
       count(*) FILTER (WHERE l.id IS NOT NULL) AS loaned,
       count(*) FILTER (WHERE l.id IS NULL AND NOT i.loanable) AS not_loanable,
       min(l.due_date) AS next_due
FROM item_full i
JOIN tenants t ON t.id = i.tenant_id
LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
WHERE i.work_key = @wk AND i.status = 'active' AND (@scopeAll OR i.tenant_id = @scopeTenant)
{guest_sql}GROUP BY i.tenant_id, t.short_name, coalesce(i.location, '')
ORDER BY (count(*) FILTER (WHERE l.id IS NULL AND i.loanable) = 0), t.short_name, coalesce(i.location, '')
LIMIT 100"
    );
    let groups = req.db.rows(&gsql, &merge_params(&[&scope.params(), &params! {"wk" => work_key}])).await?;
    let mut total = 0i64;
    let mut available = 0i64;
    for g in &groups {
        total += g.i("total");
        available += g.i("available");
    }
    row.insert("copyTotal".into(), json!(total));
    row.insert("copyAvailable".into(), json!(available));
    row.insert("copyGroups".into(), json!(groups));
    Ok(row.into())
}

// ---------------------------------------------------------------------------
// Eigene Ausleihen / Vormerkungen
// ---------------------------------------------------------------------------

pub async fn invoke_api_my_loans(req: &mut Req) -> ApiResult<Reply> {
    let sam = req.sam();
    let mut open = req
        .db
        .rows(
            "SELECT l.id, l.inv_no, i.title, i.creator, i.item_type, i.cover_id, l.loan_date, l.due_date, l.renewals, t.short_name AS tenant_name, l.batch_id, l.group_name,
       (l.due_date < current_date) AS overdue,
       (i.item_type IN ('book', 'magazine', 'cd') AND l.renewals < t.max_renewals AND l.due_date >= current_date
        AND NOT EXISTS (SELECT 1 FROM reservations r WHERE r.inv_no = l.inv_no AND r.status = 'open' AND r.user_sam <> l.borrower_sam)) AS can_renew
FROM loans l
JOIN item_full i ON i.inv_no = l.inv_no
JOIN tenants t ON t.id = l.tenant_id
WHERE l.borrower_sam = @sam AND l.return_date IS NULL
ORDER BY l.due_date, l.inv_no",
            &params! {"sam" => sam.clone()},
        )
        .await?;
    if !cfg_b(&cfg(), "Library.AllowSelfRenewal") {
        for r in open.iter_mut() {
            r.insert("canRenew".into(), json!(false));
        }
    }
    let history = req
        .db
        .rows(
            "SELECT l.id, l.inv_no, i.title, i.item_type, i.cover_id, l.loan_date, l.due_date, l.return_date
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no
WHERE l.borrower_sam = @sam AND l.return_date IS NOT NULL
ORDER BY l.return_date DESC
LIMIT 50",
            &params! {"sam" => sam.clone()},
        )
        .await?;
    let res = req
        .db
        .rows(
            "SELECT r.id, r.inv_no, i.title, i.creator, i.item_type, i.cover_id, r.created_at, t.short_name AS tenant_name,
       (SELECT count(*) FROM loans l WHERE l.inv_no = r.inv_no AND l.return_date IS NULL) > 0 AS loaned
FROM reservations r
JOIN item_full i ON i.inv_no = r.inv_no
JOIN tenants t ON t.id = r.tenant_id
WHERE r.user_sam = @sam AND r.status = 'open'
ORDER BY r.created_at",
            &params! {"sam" => sam},
        )
        .await?;
    Ok(json!({ "open": open, "history": history, "reservations": res }).into())
}

pub async fn invoke_api_my_renew(req: &mut Req) -> ApiResult<Reply> {
    if !cfg_b(&cfg(), "Library.AllowSelfRenewal") {
        stop_api!(403, "Die Selbstverlängerung ist nicht aktiviert.");
    }
    let id = param_long(req, "id")?;
    let sam = req.sam();
    let res = tx!(req.db, {
        let sql = format!(
            "SELECT l.id, l.inv_no, l.due_date, l.renewals, i.item_type, t.max_renewals,
       (l.due_date >= current_date) AS not_overdue,
       EXISTS (SELECT 1 FROM reservations r WHERE r.inv_no = l.inv_no AND r.status = 'open' AND r.user_sam <> l.borrower_sam) AS reserved_by_other,
       {} AS days
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no JOIN tenants t ON t.id = l.tenant_id
{}
WHERE l.id = @id AND l.borrower_sam = @sam AND l.return_date IS NULL
FOR UPDATE OF l",
            crate::domain::SQL_LOAN_DAYS,
            crate::domain::SQL_CAT_JOIN
        );
        let row = match req.db.row(&sql, &params! {"id" => id, "sam" => sam.clone()}).await? {
            Some(r) => r,
            None => stop_api!(404, "Ausleihe nicht gefunden."),
        };
        if !["book", "magazine", "cd"].iter().any(|t| ps_eq(t, &row.s("itemType"))) {
            stop_api!(409, "Geräte (Tablets, Arbeitsmittel und andere Grundarten) können nicht selbst verlängert werden. Bitte wenden Sie sich an die Bibliothek.");
        }
        if !row.b("notOverdue") {
            stop_api!(409, "Das Medium ist überfällig und kann nicht mehr verlängert werden. Bitte geben Sie es zurück.");
        }
        if row.i("renewals") >= row.i("maxRenewals") {
            stop_api!(409, "Die maximale Anzahl an Verlängerungen ist erreicht.");
        }
        if row.b("reservedByOther") {
            stop_api!(409, "Das Medium ist für jemand anderen vorgemerkt und kann nicht verlängert werden.");
        }
        let new = req
            .db
            .scalar(
                "UPDATE loans SET due_date = GREATEST(due_date, current_date) + @days::int, renewals = renewals + 1 WHERE id = @id RETURNING to_char(due_date, 'YYYY-MM-DD')",
                &params! {"id" => id, "days" => row.i("days") as i32},
            )
            .await?;
        write_audit(req, "loan.renew.self", &row.s("invNo"), Some(json!({"loanId": id})), "").await?;
        Ok(json!({ "ok": true, "dueDate": new.to_json() }))
    });
    Ok(res.into())
}

pub async fn invoke_api_reservation_create(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let inv = format_inv_no(&get_in_str(&input, "invNo", 40, true, "Inventarnummer")?);
    if !test_inv_no(&inv) {
        stop_api!(400, "Ungültige Inventarnummer.");
    }
    let cross = cfg_b(&cfg(), "Library.CrossTenantCatalog");
    let scope = get_scope_params(req, "", cross);
    let sam = req.sam();
    let max_open = cfg_i(&cfg(), "Library.MaxOpenReservationsPerUser");
    let res = tx!(req.db, {
        let item = req
            .db
            .row("SELECT i.inv_no, i.tenant_id, m.title, i.status, i.loanable FROM items i JOIN meta_records m ON m.id = i.meta_id WHERE i.inv_no = @inv FOR UPDATE OF i", &params! {"inv" => inv.clone()})
            .await?;
        let item = match item {
            Some(i) if ps_eq(&i.s("status"), "active") => i,
            _ => stop_api!(404, "Medium nicht gefunden."),
        };
        if !scope.all && !ps_eq(&scope.tenant, &item.s("tenantId")) {
            stop_api!(404, "Medium nicht gefunden.");
        }
        if !item.b("loanable") {
            stop_api!(409, "Dieses Medium ist nicht ausleihbar und kann deshalb nicht vorgemerkt werden.", "notloanable");
        }
        let mine = req.db.scalar("SELECT 1 FROM loans WHERE inv_no = @inv AND borrower_sam = @sam AND return_date IS NULL", &params! {"inv" => inv.clone(), "sam" => sam.clone()}).await?;
        if !mine.is_null() {
            stop_api!(409, "Sie haben dieses Medium bereits ausgeliehen.");
        }
        let cnt = req.db.scalar_i64("SELECT count(*) FROM reservations WHERE user_sam = @sam AND status = 'open'", &params! {"sam" => sam.clone()}).await?;
        if cnt >= max_open {
            stop_api!(409, format!("Sie haben bereits {max_open} offene Vormerkungen."));
        }
        let id = req
            .db
            .scalar(
                "INSERT INTO reservations (inv_no, tenant_id, user_sam) VALUES (@inv, @tenant, @sam) ON CONFLICT (inv_no, user_sam) WHERE status = 'open' DO NOTHING RETURNING id",
                &params! {"inv" => inv.clone(), "tenant" => item.s("tenantId"), "sam" => sam.clone()},
            )
            .await?;
        if id.is_null() {
            stop_api!(409, "Sie haben dieses Medium bereits vorgemerkt.");
        }
        write_audit(req, "reservation.create", &inv, None, &item.s("tenantId")).await?;
        Ok(json!({ "ok": true, "id": id.as_i64() }))
    });
    Ok(res.into())
}

pub async fn invoke_api_reservation_cancel(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let sam = req.sam();
    let staff = test_permission(req, "loans.manage").await?;
    let scope = get_scope_params(req, "", false);
    let row = req
        .db
        .row(
            "UPDATE reservations SET status = 'cancelled', closed_at = now()
WHERE id = @id AND status = 'open'
  AND (user_sam = @sam OR (@staff AND (@scopeAll OR tenant_id = @scopeTenant)))
RETURNING id, inv_no, tenant_id",
            &merge_params(&[&scope.params(), &params! {"id" => id, "sam" => sam, "staff" => staff}]),
        )
        .await?;
    let row = match row {
        Some(r) => r,
        None => stop_api!(404, "Vormerkung nicht gefunden."),
    };
    write_audit(req, "reservation.cancel", &row.s("invNo"), None, &row.s("tenantId")).await?;
    Ok(json!({"ok": true}).into())
}

// ---------------------------------------------------------------------------
// Erscheinungsbild (Branding)
// ---------------------------------------------------------------------------

pub fn brand_logo_type(ext: &str) -> Option<&'static str> {
    match ext {
        ".svg" => Some("image/svg+xml"),
        ".png" => Some("image/png"),
        ".jpg" | ".jpeg" => Some("image/jpeg"),
        ".webp" => Some("image/webp"),
        _ => None,
    }
}

/// `[System.IO.Path]::GetExtension($p).ToLowerInvariant()`
pub fn path_ext_lower(p: &Path) -> String {
    p.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default()
}

/// Resolve-BrandLogoPath
pub fn resolve_brand_logo_path(c: &Value, root: &Path) -> Option<PathBuf> {
    let f = net_trim(&cfg_s(c, "Branding.LogoFile")).to_string();
    if f.is_empty() {
        return None;
    }
    let p = PathBuf::from(&f);
    Some(if p.is_absolute() { p } else { root.join(p) })
}

/// Test-BrandingConfig: Fehlertexte wie im Original (Start bricht ab)
pub fn test_branding_config(c: &Value, root: &Path) -> Result<(), String> {
    for k in ["Title", "Subtitle"] {
        let v = cfg_s(c, &format!("Branding.{k}"));
        if crate::log::len_utf16(&v) > 80 {
            return Err(format!("Branding.{k} darf höchstens 80 Zeichen lang sein."));
        }
        if imatch(&v, r"[\x00-\x1f]") {
            return Err(format!("Branding.{k} darf keine Steuerzeichen enthalten."));
        }
    }
    if net_trim(&cfg_s(c, "Branding.Title")).is_empty() {
        return Err("Branding.Title darf nicht leer sein.".into());
    }
    let path = match resolve_brand_logo_path(c, root) {
        Some(p) => p,
        None => return Ok(()),
    };
    let ext = path_ext_lower(&path);
    if brand_logo_type(&ext).is_none() {
        return Err(format!("Branding.LogoFile muss eine .svg-, .png-, .jpg- oder .webp-Datei sein (gefunden: '{ext}')."));
    }
    if !path.is_file() {
        return Err(format!("Branding.LogoFile nicht gefunden: {}", path.display()));
    }
    if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > 524288 {
        return Err("Branding.LogoFile ist größer als 512 KB. Bitte eine kleinere Datei verwenden.".into());
    }
    Ok(())
}

/// Get-BrandLogo: (Inhaltstyp, Bytes) oder None
pub fn get_brand_logo(c: &Value, root: &Path) -> anyhow::Result<Option<(String, Vec<u8>)>> {
    let path = match resolve_brand_logo_path(c, root) {
        Some(p) => p,
        None => return Ok(None),
    };
    let ext = path_ext_lower(&path);
    let ct = brand_logo_type(&ext).unwrap_or("application/octet-stream").to_string();
    Ok(Some((ct, std::fs::read(&path)?)))
}

pub async fn invoke_api_branding(_req: &mut Req) -> ApiResult<Reply> {
    let c = cfg();
    let mut title = net_trim(&cfg_s(&c, "Branding.Title")).to_string();
    if title.is_empty() || ps_eq(&title, "Bibliothek") || ps_eq(&title, "LeihMa") {
        title = "S.A.M.".into();
    }
    let logo = st().static_files.read().contains_key("/brand-logo");
    let _ = cfg_find(&c, "Branding");
    Ok(json!({
        "product": "S.A.M.",
        "productLong": "Schul-Ausleih- und Medienverwaltung",
        "title": title,
        "subtitle": net_trim(&cfg_s(&c, "Branding.Subtitle")),
        "logo": logo,
        "version": st().app_version.clone()
    })
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sam_conversion() {
        assert_eq!(convert_to_sam(" SCHULE\\Max.Muster "), "max.muster");
        assert_eq!(convert_to_sam("Jörg@schule.local"), "jörg");
        assert_eq!(convert_to_sam("-abc"), "");
        assert_eq!(convert_to_sam(""), "");
    }
}
