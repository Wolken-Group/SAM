//! Schulträger-Administratoren (Admins.ps1): Konfiguration, lokale Konten und Zuordnungen in der Oberfläche (admin_grants).

use super::ldap::{
    get_directory_group, get_directory_group_members, get_directory_user, new_bib_ldap_service_connection, search_directory_groups, search_directory_users, test_ad_membership,
    AdError, BibLdap,
};
use crate::config::{cfg_list, cfg_s, test_ad_enabled};
use crate::db::{write_audit, Db};
use crate::error::{api, api_code, ApiError, ApiResult};
use crate::http::{Reply, Req};
use crate::state::cfg;
use crate::util::*;
use serde_json::{json, Value};

/// Get-AdminGroupMaxMembers
pub fn get_admin_group_max_members() -> usize {
    let m = try_parse_int(&cfg_s(&cfg(), "Auth.Ad.AdminGroupMaxMembers")).unwrap_or(0);
    if m < 1 { 50 } else { m as usize }
}

/// Get-DnCommonName: Anzeigename (CN) aus einem DN
pub fn get_dn_common_name(dn: &str) -> String {
    if let Some(m) = rxi(r"^\s*cn=((?:\\.|[^,\\])+)").captures(dn) {
        return rx(r"\\(.)").replace_all(&m[1], "$1").into_owned();
    }
    dn.to_string()
}

/// Get-AdminGrants
pub async fn get_admin_grants(db: &mut Db) -> ApiResult<Vec<Obj>> {
    db.rows("SELECT id, subject_type, subject_key, label, detail, added_by, added_at FROM admin_grants ORDER BY added_at, id", &params! {}).await
}

/// Test-ConfigAdmin
pub async fn test_config_admin(sam: &str, dn: &str, svc: Option<&mut BibLdap>) -> bool {
    let c = cfg();
    if cfg_list(&c, "Auth.Ad.AdminUsers").iter().any(|u| ps_eq(u, sam)) {
        return true;
    }
    let g = cfg_s(&c, "Auth.Ad.AdminGroupDn");
    if !g.is_empty() && !dn.is_empty() {
        if let Some(s) = svc {
            return test_ad_membership(s, dn, &g).await;
        }
    }
    false
}

/// Test-GrantAdmin
pub async fn test_grant_admin(grants: &[Obj], sam: &str, dn: &str, mut svc: Option<&mut BibLdap>) -> bool {
    for g in grants {
        let t = g.s("subjectType");
        if ps_eq(&t, "user") {
            if ps_eq(&g.s("subjectKey"), sam) {
                return true;
            }
        } else if ps_eq(&t, "adgroup") && !dn.is_empty() {
            if let Some(s) = svc.as_deref_mut() {
                if test_ad_membership(s, dn, &g.s("subjectKey")).await {
                    return true;
                }
            }
        }
    }
    false
}

/// Test-SchoolOwnerAdmin (Grants aus der Datenbank)
pub async fn test_school_owner_admin(db: &mut Db, sam: &str, dn: &str, svc: Option<&mut BibLdap>) -> ApiResult<bool> {
    test_school_owner_admin_with(db, sam, dn, svc, None).await
}

/// Test-SchoolOwnerAdmin mit vorgegebenen Zuordnungen
pub async fn test_school_owner_admin_with(db: &mut Db, sam: &str, dn: &str, mut svc: Option<&mut BibLdap>, grants: Option<Vec<Obj>>) -> ApiResult<bool> {
    if test_config_admin(sam, dn, svc.as_deref_mut()).await {
        return Ok(true);
    }
    if crate::auth::local_accounts::test_local_account_admin(db, sam).await {
        return Ok(true);
    }
    let grants = match grants {
        Some(g) => g,
        None => get_admin_grants(db).await?,
    };
    Ok(test_grant_admin(&grants, sam, dn, svc).await)
}

/// Invoke-AdminDirectory: ohne AD 409, technische Fehler 503
fn assert_admin_directory() -> ApiResult<()> {
    if !test_ad_enabled(&cfg()) {
        return Err(api_code(
            409,
            "Es ist kein Active Directory eingerichtet. Schulträger-Administratoren legen Sie dann als lokales Konto unter „Benutzerkonten“ an (Rolle „Schulträger-Administration“).",
            "no_ad",
        ));
    }
    Ok(())
}

fn admin_directory_error(e: AdError) -> ApiError {
    log_error!("AD-Abfrage (Administratoren) fehlgeschlagen: {e}");
    api(503, "Das Active Directory ist derzeit nicht erreichbar oder lehnt die Abfrage ab. Bitte später erneut versuchen.")
}

/// Remove-AdminSessions: meldet alle Schulträger-Administratoren ab (außer der angegebenen Sitzung)
pub fn remove_admin_sessions(except_sid: &str) -> usize {
    crate::auth::session::remove_sessions_where(|s| s.role == "admin" && s.sid != except_sid)
}

async fn get_admin_entry_view(entry: &Obj, svc: Option<&mut BibLdap>, max: usize) -> Obj {
    let mut e = Obj::new();
    for k in ["id", "source", "type", "key", "label", "detail", "addedBy", "addedAt"] {
        e.insert(k.into(), entry.v(k));
    }
    if entry.s("type") == "adgroup" {
        e.insert("members".into(), json!([]));
        e.insert("membersMore".into(), json!(false));
        e.insert("memberError".into(), json!(""));
        if !test_ad_enabled(&cfg()) {
            e.insert("memberError".into(), json!("Kein Active Directory eingerichtet – Mitglieder unbekannt."));
        } else if let Some(s) = svc {
            match get_directory_group_members(&entry.s("detail"), max, Some(s)).await {
                Ok((members, more)) => {
                    e.insert("members".into(), json!(members));
                    e.insert("membersMore".into(), json!(more));
                }
                Err(err) => {
                    log_warn!("Mitglieder der Gruppe '{}' nicht lesbar: {}", entry.s("detail"), err);
                    e.insert("memberError".into(), json!("Die Mitglieder konnten nicht gelesen werden."));
                }
            }
        } else {
            e.insert("memberError".into(), json!("Das Active Directory ist derzeit nicht erreichbar."));
        }
    }
    e
}

fn entry(id: Value, source: &str, typ: &str, key: &str, label: &str, detail: &str, added_by: &str, added_at: Value) -> Obj {
    crate::obj! {"id" => id, "source" => source, "type" => typ, "key" => key, "label" => label, "detail" => detail, "addedBy" => added_by, "addedAt" => added_at}
}

pub async fn invoke_api_admin_list(req: &mut Req) -> ApiResult<Reply> {
    let c = cfg();
    let ad_mode = test_ad_enabled(&c);
    let mut entries: Vec<Obj> = Vec::new();
    if ad_mode {
        let g = cfg_s(&c, "Auth.Ad.AdminGroupDn");
        if !g.is_empty() {
            entries.push(entry(Value::Null, "config", "adgroup", &normalize_dn(&g), &get_dn_common_name(&g), &g, "", Value::Null));
        }
        for u in cfg_list(&c, "Auth.Ad.AdminUsers") {
            if !u.is_empty() {
                entries.push(entry(Value::Null, "config", "user", &u, &u, &u, "", Value::Null));
            }
        }
    }
    for la in crate::auth::local_accounts::get_local_admin_accounts(&mut req.db).await {
        let detail = format!("{}{}", la.s("sam"), if la.b("locked") { " · gesperrt" } else { "" });
        entries.push(entry(Value::Null, "local", "user", &la.s("sam"), &la.s("displayName"), &detail, &la.s("createdBy"), la.v("createdAt")));
    }
    for g in get_admin_grants(&mut req.db).await? {
        entries.push(entry(json!(g.i("id")), "ui", &g.s("subjectType"), &g.s("subjectKey"), &g.s("label"), &g.s("detail"), &g.s("addedBy"), g.v("addedAt")));
    }
    let max = get_admin_group_max_members();
    let mut svc: Option<BibLdap> = None;
    if ad_mode && entries.iter().any(|e| e.s("type") == "adgroup") {
        match new_bib_ldap_service_connection().await {
            Ok(s) => svc = Some(s),
            Err(e) => log_warn!("AD-Verbindung für die Administratorenliste fehlgeschlagen: {e}"),
        }
    }
    let mut views = Vec::new();
    for en in &entries {
        views.push(get_admin_entry_view(en, svc.as_mut(), max).await);
    }
    if let Some(s) = svc {
        s.close().await;
    }
    Ok(json!({ "adMode": ad_mode, "maxMembers": max, "me": req.sam(), "entries": views }).into())
}

pub async fn invoke_api_admin_search(req: &mut Req) -> ApiResult<Reply> {
    let typ = req.qs("type");
    if !ps_eq(&typ, "user") && !ps_eq(&typ, "adgroup") {
        stop_api!(400, "Bitte wählen Sie, ob nach Konten oder nach Gruppen gesucht wird.");
    }
    let q = net_trim(&req.qs("q")).to_string();
    if crate::log::len_utf16(&q) < 2 {
        return Ok(json!({ "results": [], "more": false }).into());
    }
    if crate::log::len_utf16(&q) > 100 {
        stop_api!(400, "Der Suchbegriff ist zu lang.");
    }
    let max = 15usize;
    let grants = get_admin_grants(&mut req.db).await?;
    let mut have: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for g in &grants {
        have.insert(format!("{}:{}", g.s("subjectType"), g.s("subjectKey")).to_lowercase(), "ui".into());
    }
    let c = cfg();
    let gdn = cfg_s(&c, "Auth.Ad.AdminGroupDn");
    if !gdn.is_empty() {
        have.insert(format!("adgroup:{}", normalize_dn(&gdn)).to_lowercase(), "config".into());
    }
    for u in cfg_list(&c, "Auth.Ad.AdminUsers") {
        if !u.is_empty() {
            have.insert(format!("user:{u}").to_lowercase(), "config".into());
        }
    }
    assert_admin_directory()?;
    let is_user = ps_eq(&typ, "user");
    let found = if is_user { search_directory_users(&q, max, None).await } else { search_directory_groups(&q, max, None).await }.map_err(admin_directory_error)?;
    let more = found.len() > max;
    let mut out = Vec::new();
    for f in found.into_iter().take(max) {
        if is_user {
            let k = f.s("sam");
            let detail = if f.s("mail").is_empty() { k.clone() } else { format!("{k} · {}", f.s("mail")) };
            let present = have.get(&format!("user:{k}").to_lowercase()).cloned().unwrap_or_default();
            out.push(json!({"type": "user", "key": k, "label": f.s("name"), "detail": detail, "present": present}));
        } else {
            let k = normalize_dn(&f.s("dn"));
            let detail = if f.s("description").is_empty() { f.s("dn") } else { f.s("description") };
            let present = have.get(&format!("adgroup:{k}").to_lowercase()).cloned().unwrap_or_default();
            out.push(json!({"type": "adgroup", "key": f.s("dn"), "label": f.s("name"), "detail": detail, "present": present}));
        }
    }
    Ok(json!({ "results": out, "more": more }).into())
}

pub async fn invoke_api_admin_add(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let typ = get_in_str(&input, "type", 20, true, "Art")?;
    let key = get_in_str(&input, "key", 500, true, "Eintrag")?;
    if !ps_eq(&typ, "user") && !ps_eq(&typ, "adgroup") {
        stop_api!(400, "Als Administrator sind nur ein einzelnes AD-Konto oder eine AD-Sicherheitsgruppe möglich.");
    }
    let ad_mode = test_ad_enabled(&cfg());
    let c = cfg();
    let (subject, label, detail);
    if ps_eq(&typ, "user") {
        let sam = crate::api::public::convert_to_sam(&key);
        if sam.is_empty() {
            stop_api!(400, "Bitte geben Sie einen gültigen Anmeldenamen an.");
        }
        if test_config_admin(&sam, "", None).await {
            stop_api!(409, "Dieses Konto ist bereits in der Konfiguration als Administrator eingetragen.");
        }
        if !req.db.scalar("SELECT 1 FROM local_accounts WHERE sam = @s", &params! {"s" => sam.clone()}).await?.is_null() {
            stop_api!(409, "Das ist ein lokales Konto. Seine Rolle ändern Sie unter „Benutzerkonten“.");
        }
        assert_admin_directory()?;
        let u = get_directory_user(&sam).await.map_err(admin_directory_error)?;
        let u = match u {
            Some(u) => u,
            None => stop_api!(404, "Ein Konto mit diesem Anmeldenamen gibt es im Verzeichnis nicht."),
        };
        if !u.enabled {
            stop_api!(409, "Dieses Konto ist im Active Directory deaktiviert.");
        }
        subject = sam.clone();
        label = u.name.clone();
        detail = sam;
    } else {
        if !imatch(&key, r"^[A-Za-z]+=.+,[A-Za-z]+=.+") {
            stop_api!(400, "Bitte wählen Sie die Gruppe über die Suche aus (Distinguished Name erwartet).");
        }
        let cfg_g = cfg_s(&c, "Auth.Ad.AdminGroupDn");
        if ad_mode && !cfg_g.is_empty() && normalize_dn(&key) == normalize_dn(&cfg_g) {
            stop_api!(409, "Diese Gruppe ist bereits in der Konfiguration (Auth.Ad.AdminGroupDn) als Administratorengruppe eingetragen.");
        }
        assert_admin_directory()?;
        let g = get_directory_group(&key, None).await.map_err(admin_directory_error)?;
        let g = match g {
            Some(g) => g,
            None => stop_api!(404, "Diese Gruppe gibt es im Verzeichnis nicht."),
        };
        if !g.b("security") {
            stop_api!(409, "Das ist keine Sicherheitsgruppe (Verteilerlisten können keine Rechte vergeben).");
        }
        let max = get_admin_group_max_members();
        let (_, more) = get_directory_group_members(&g.s("dn"), max, None).await.map_err(admin_directory_error)?;
        if more {
            stop_api!(
                409,
                format!(
                    "Die Gruppe {} hat mehr als {} Mitglieder. Schulträger-Administratoren sollten eine kleine, eigene Gruppe sein (Schutz davor, versehentlich zu viele Personen zu Administratoren zu machen). Legen Sie dafür eine eigene Gruppe an. Die Grenze lässt sich mit Auth.Ad.AdminGroupMaxMembers ändern.",
                    g.s("name"),
                    max
                )
            );
        }
        subject = normalize_dn(&g.s("dn"));
        label = g.s("name");
        detail = g.s("dn");
    }
    let by = req.sam();
    let id = req
        .db
        .scalar(
            "INSERT INTO admin_grants (subject_type, subject_key, label, detail, added_by) VALUES (@t, @k, @l, @d, @by) ON CONFLICT DO NOTHING RETURNING id",
            &params! {"t" => typ.clone(), "k" => subject.clone(), "l" => label.clone(), "d" => detail, "by" => by},
        )
        .await?;
    if id.is_null() {
        stop_api!(409, "Dieser Eintrag ist bereits Administrator.");
    }
    write_audit(req, "admin.add", &format!("{typ}:{subject}"), Some(json!({"label": label})), "").await?;
    Ok(json!({ "ok": true, "id": id.as_i64(), "label": label }).into())
}

pub async fn invoke_api_admin_remove(req: &mut Req) -> ApiResult<Reply> {
    let id = crate::api::public::param_long(req, "id")?;
    let row = match req.db.row("SELECT id, subject_type, subject_key, label FROM admin_grants WHERE id = @id", &params! {"id" => id}).await? {
        Some(r) => r,
        None => stop_api!(404, "Der Eintrag existiert nicht (mehr)."),
    };
    let sam = req.sam();
    let all = get_admin_grants(&mut req.db).await?;
    let remaining: Vec<Obj> = all.into_iter().filter(|g| g.i("id") != id).collect();
    let dn = req.db.scalar_str("SELECT dn FROM users WHERE sam = @s", &params! {"s" => sam.clone()}).await?;
    let mut svc = None;
    if test_ad_enabled(&cfg()) {
        svc = Some(new_bib_ldap_service_connection().await.map_err(admin_directory_error)?);
    }
    let stays = test_school_owner_admin_with(&mut req.db, &sam, &dn, svc.as_mut(), Some(remaining)).await;
    if let Some(s) = svc {
        s.close().await;
    }
    if !stays? {
        stop_api!(
            409,
            "Damit hätten Sie selbst keine Schulträger-Administration mehr. Entfernen Sie stattdessen einen anderen Eintrag, oder lassen Sie das eine andere Administratorin bzw. einen anderen Administrator tun.",
            "self-lockout"
        );
    }
    req.db.exec("DELETE FROM admin_grants WHERE id = @id", &params! {"id" => id}).await?;
    write_audit(req, "admin.remove", &format!("{}:{}", row.s("subjectType"), row.s("subjectKey")), Some(json!({"label": row.s("label")})), "").await?;
    let sid = req.sess().sid;
    let out = remove_admin_sessions(&sid);
    Ok(json!({ "ok": true, "loggedOut": out }).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cn() {
        assert_eq!(get_dn_common_name("CN=Admins\\, Schule,OU=G,DC=x"), "Admins, Schule");
        assert_eq!(get_dn_common_name("OU=G,DC=x"), "OU=G,DC=x");
    }
}
