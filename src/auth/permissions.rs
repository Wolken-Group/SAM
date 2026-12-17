//! Rechte und Benutzergruppen einer Schule (Permissions.ps1)

use crate::db::{write_audit, Db};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::util::{get_in_str, get_search_clause, imatch, null_if_empty, oget, ps_eq, ps_str, Obj, RowExt};
use indexmap::{IndexMap, IndexSet};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const PERM_CATALOG: &[(&str, &str, &str)] = &[
    ("items.view", "Bestand ansehen", "Medienliste, Kategorien und Gruppen der Schule ansehen, Exportieren, Übersicht (Startseite)."),
    ("items.edit", "Medien pflegen", "Medien anlegen, ändern, aussondern und löschen; Import, Katalogsuche (SRU/Z39.50) und Cover."),
    ("categories.manage", "Kategorien verwalten", "Kategorien anlegen, umbenennen, Leihfristen je Kategorie festlegen, löschen."),
    ("groups.manage", "Gruppen (Sets) verwalten", "Gruppen anlegen, Medien zuordnen, für den Kalender freigeben, löschen."),
    ("loans.manage", "Ausleihe und Rückgabe", "Medien und ganze Gruppen verleihen, zurücknehmen, verlängern; Vormerkungen der Schule einsehen."),
    ("bookings.create", "Im Kalender reservieren", "Geräte, Medien und ganze Sets für einen Zeitraum reservieren."),
    ("bookings.manage", "Fremde Reservierungen stornieren", "Reservierungen anderer Personen der Schule stornieren (umfasst „Im Kalender reservieren“)."),
    ("reports.view", "Statistiken ansehen", "Statistiken und Berichte der Schule ansehen (Kennzahlen, Verläufe, Ranglisten). Namen von Entleihern und Überfälligkeitslisten zusätzlich nur mit „Ausleihe und Rückgabe“."),
];
pub const PERM_ADMIN_KEY: &str = "library.admin";
pub const PERM_TEACHER_DEFAULTS: &[&str] = &["items.view", "items.edit", "categories.manage", "groups.manage", "loans.manage", "bookings.create", "reports.view"];
const PERM_SUBJECT_TYPES: &[&str] = &["role", "user", "group", "adgroup"];

pub fn perm_keys() -> Vec<&'static str> {
    PERM_CATALOG.iter().map(|c| c.0).collect()
}

fn perm_implies(k: &str) -> &'static [&'static str] {
    match k {
        "items.edit" | "categories.manage" | "groups.manage" | "loans.manage" => &["items.view"],
        "bookings.manage" => &["bookings.create"],
        _ => &[],
    }
}

/// Expand-Permissions
pub fn expand_permissions(granted: &[String]) -> IndexSet<String> {
    let mut set = IndexSet::new();
    for g in granted {
        if g == PERM_ADMIN_KEY {
            set.insert(PERM_ADMIN_KEY.to_string());
            for k in perm_keys() {
                set.insert(k.to_string());
            }
            continue;
        }
        set.insert(g.clone());
        for i in perm_implies(g) {
            set.insert(i.to_string());
        }
    }
    set
}

/// Get-EffectivePermissions (je Anfrage zwischengespeichert)
pub async fn get_effective_permissions(req: &mut Req) -> ApiResult<HashSet<String>> {
    if let Some(p) = &req.perms {
        return Ok(p.clone());
    }
    let s = req.sess();
    let set: HashSet<String> = if s.role == "guest" {
        HashSet::new()
    } else if s.role == "admin" {
        expand_permissions(&[PERM_ADMIN_KEY.to_string()]).into_iter().collect()
    } else if s.tenant_id.clone().unwrap_or_default().is_empty() {
        HashSet::new()
    } else {
        let rows = req
            .db
            .rows(
                r#"SELECT DISTINCT g.permission
FROM perm_grants g
WHERE g.tenant_id = @tenant
  AND ( (g.subject_type = 'role'  AND g.subject_key = @role)
     OR (g.subject_type = 'user'  AND g.subject_key = @sam)
     OR (g.subject_type = 'group' AND g.subject_key IN (SELECT m.group_id::text FROM perm_group_members m JOIN perm_groups pg ON pg.id = m.group_id WHERE m.sam = @sam AND pg.tenant_id = @tenant))
     OR (g.subject_type = 'adgroup' AND g.subject_key IN (SELECT unnest(u.ad_groups) FROM users u WHERE u.sam = @sam AND u.tenant_id = @tenant)) )"#,
                &params! {"tenant" => s.tenant_id.clone().unwrap_or_default(), "sam" => s.sam.clone(), "role" => s.role.clone()},
            )
            .await?;
        let names: Vec<String> = rows.iter().map(|r| r.s("permission")).collect();
        expand_permissions(&names).into_iter().collect()
    };
    req.perms = Some(set.clone());
    Ok(set)
}

/// Test-Permission
pub async fn test_permission(req: &mut Req, perm: &str) -> ApiResult<bool> {
    Ok(get_effective_permissions(req).await?.contains(perm))
}

/// Test-AnyPermission
pub async fn test_any_permission(req: &mut Req) -> ApiResult<bool> {
    Ok(!get_effective_permissions(req).await?.is_empty())
}

/// Assert-Permission
pub async fn assert_permission(req: &mut Req, perm: &str) -> ApiResult<()> {
    if !test_permission(req, perm).await? {
        stop_api!(403, "Dafür fehlt Ihnen die Berechtigung.", "forbidden");
    }
    Ok(())
}

/// Test-LibraryAdmin
pub async fn test_library_admin(req: &mut Req) -> ApiResult<bool> {
    test_permission(req, PERM_ADMIN_KEY).await
}

/// Assert-RouteAccess
pub async fn assert_route_access(req: &mut Req, access: &str) -> ApiResult<()> {
    if imatch(access, "^(user|admin|guest)$") {
        return Ok(());
    }
    if imatch(access, "^staff$") {
        if !test_any_permission(req).await? {
            stop_api!(403, "Dafür fehlt Ihnen die Berechtigung.", "forbidden");
        }
        return Ok(());
    }
    if imatch(access, "^libadmin$") {
        if !test_library_admin(req).await? {
            stop_api!(403, "Dafür fehlt Ihnen die Berechtigung.", "forbidden");
        }
        return Ok(());
    }
    if let Some(c) = crate::util::rxi(r"^perm:(?P<p>[a-z]+(\.[a-z]+)+)$").captures(access) {
        let p = c["p"].to_string();
        return assert_permission(req, &p).await;
    }
    crate::throw!("Unbekannte Zugriffsangabe der Route: {access}")
}

/// Hide-BorrowerFields: Namen von Entleihern nur mit „Ausleihe und Rückgabe“
pub async fn hide_borrower_fields(req: &mut Req, rows: &mut [Obj], keys: &[&str]) -> ApiResult<()> {
    if test_permission(req, "loans.manage").await? {
        return Ok(());
    }
    for r in rows.iter_mut() {
        for k in keys {
            if r.contains_key(*k) {
                r.insert(k.to_string(), Value::Null);
            }
        }
    }
    Ok(())
}

/// Get-PermTenant: Schule, für die Rechte/Einstellungen gelten (Schulträger: gewählte Schule bzw. ?tenant=)
pub async fn get_perm_tenant(req: &mut Req) -> ApiResult<String> {
    let s = req.sess();
    if s.role == "admin" {
        let mut t = req.qs("tenant");
        if t.is_empty() {
            t = s.acting_tenant.clone().unwrap_or_default();
        }
        if t.is_empty() || ps_eq(&t, "all") {
            stop_api!(400, "Bitte wählen Sie oben zuerst eine Schule aus.");
        }
        let ex = req.db.scalar("SELECT 1 FROM tenants WHERE id = @id", &params! {"id" => t.clone()}).await?;
        if ex.is_null() {
            stop_api!(404, "Schule nicht gefunden.");
        }
        return Ok(t);
    }
    Ok(s.tenant_id.unwrap_or_default())
}

/// Add-DefaultGrants
pub async fn add_default_grants(db: &mut Db, tenant_id: &str, by: &str) -> ApiResult<()> {
    for p in PERM_TEACHER_DEFAULTS {
        db.exec("INSERT INTO perm_grants (tenant_id, subject_type, subject_key, permission, granted_by) VALUES (@t, 'role', 'teacher', @p, @by) ON CONFLICT DO NOTHING", &params! {"t" => tenant_id, "p" => *p, "by" => by}).await?;
    }
    Ok(())
}

/// Resolve-PermSubject
async fn resolve_perm_subject(db: &mut Db, tenant: &str, ty: &str, key: &str) -> ApiResult<String> {
    if !PERM_SUBJECT_TYPES.iter().any(|t| ps_eq(t, ty)) {
        stop_api!(400, "Ungültiger Berechtigten-Typ.");
    }
    let k = crate::util::net_trim(key).to_string();
    if k.is_empty() {
        stop_api!(400, "Bitte geben Sie an, wer das Recht bekommen soll.");
    }
    match ty.to_lowercase().as_str() {
        "role" => {
            if !ps_eq(&k, "teacher") {
                stop_api!(400, "Als Rolle ist nur 'teacher' (alle Lehrkräfte) möglich.");
            }
            Ok(k)
        }
        "user" => {
            let sam = k.to_lowercase();
            let u = db.row("SELECT sam, tenant_id, enabled FROM users WHERE sam = @sam", &params! {"sam" => sam.clone()}).await?;
            if u.is_none() || !ps_eq(&u.s("tenantId"), tenant) {
                stop_api!(404, "Diese Person gehört nicht zu dieser Schule (oder ist unbekannt).");
            }
            Ok(sam)
        }
        "group" => {
            let id = match crate::util::parse_net_int(&k) {
                Some(n) => n,
                None => stop_api!(400, "Ungültige Benutzergruppe."),
            };
            let g = db.row("SELECT id FROM perm_groups WHERE id = @id AND tenant_id = @t", &params! {"id" => id, "t" => tenant}).await?;
            if g.is_none() {
                stop_api!(404, "Die Benutzergruppe gehört nicht zu dieser Schule (oder ist unbekannt).");
            }
            Ok(id.to_string())
        }
        _ => {
            if !crate::config::test_ad_enabled(&crate::state::cfg()) {
                stop_api!(409, "AD-Gruppen gibt es nur mit eingerichtetem Active Directory.");
            }
            if !imatch(&k, "^[A-Za-z]+=.+,[A-Za-z]+=.+") {
                stop_api!(400, "Bitte geben Sie den Distinguished Name der AD-Gruppe an (z. B. CN=Medienbeauftragte,OU=Gruppen,DC=schule,DC=example).");
            }
            if crate::log::len_utf16(&k) > 500 {
                stop_api!(400, "Der Distinguished Name ist zu lang.");
            }
            Ok(crate::util::normalize_dn(&k))
        }
    }
}

/// Get-PermSubjectLabel
fn get_perm_subject_label(ty: &str, key: &str, users: &HashMap<String, String>, groups: &HashMap<String, String>) -> String {
    match ty.to_lowercase().as_str() {
        "role" => "Alle Lehrkräfte".into(),
        "user" => users.get(&key.to_lowercase()).cloned().unwrap_or_else(|| key.to_string()),
        "group" => groups.get(&key.to_lowercase()).cloned().unwrap_or_else(|| format!("Gruppe {key}")),
        "adgroup" => match crate::util::rx("^cn=([^,]+)").captures(key) {
            Some(m) => format!("AD: {}", &m[1]),
            None => key.to_string(),
        },
        _ => key.to_string(),
    }
}

/// GET /api/perms/catalog
pub async fn invoke_api_perm_catalog(_req: &mut Req) -> ApiResult<Reply> {
    let perms: Vec<Value> = PERM_CATALOG.iter().map(|(k, l, h)| json!({ "key": k, "label": l, "help": h })).collect();
    Ok(json!({ "permissions": perms, "adminKey": PERM_ADMIN_KEY }).into())
}

/// GET /api/perms/overview
pub async fn invoke_api_perm_overview(req: &mut Req) -> ApiResult<Reply> {
    let t = get_perm_tenant(req).await?;
    let db = &mut req.db;
    let grants = db.rows("SELECT subject_type, subject_key, permission FROM perm_grants WHERE tenant_id = @t ORDER BY subject_type, subject_key, permission", &params! {"t" => t.clone()}).await?;
    let mut users = HashMap::new();
    for u in db.rows("SELECT u.sam, u.display_name FROM users u WHERE u.tenant_id = @t AND u.sam IN (SELECT subject_key FROM perm_grants WHERE tenant_id = @t AND subject_type = 'user')", &params! {"t" => t.clone()}).await? {
        users.insert(u.s("sam").to_lowercase(), u.s("displayName"));
    }
    let mut groups = HashMap::new();
    for g in db.rows("SELECT id, name FROM perm_groups WHERE tenant_id = @t", &params! {"t" => t.clone()}).await? {
        groups.insert(g.s("id").to_lowercase(), g.s("name"));
    }
    let mut by: IndexMap<String, (Obj, Vec<String>)> = IndexMap::new();
    for g in grants {
        let id = format!("{}|{}", g.s("subjectType"), g.s("subjectKey"));
        let e = by.entry(id.to_lowercase()).or_insert_with(|| {
            let mut o = Obj::new();
            o.insert("subjectType".into(), json!(g.s("subjectType")));
            o.insert("subjectKey".into(), json!(g.s("subjectKey")));
            o.insert("label".into(), json!(get_perm_subject_label(&g.s("subjectType"), &g.s("subjectKey"), &users, &groups)));
            (o, vec![])
        });
        e.1.push(g.s("permission"));
    }
    let subjects: Vec<Value> = by
        .into_values()
        .map(|(mut o, p)| {
            o.insert("permissions".into(), json!(p));
            Value::Object(o)
        })
        .collect();
    let tn = db.scalar("SELECT short_name FROM tenants WHERE id = @t", &params! {"t" => t.clone()}).await?.as_str();
    Ok(json!({
        "tenantId": t,
        "tenantName": tn,
        "subjects": subjects,
        "canGrantAdmin": req.role() == "admin",
        "adMode": crate::config::test_ad_enabled(&crate::state::cfg())
    })
    .into())
}

/// PUT /api/perms/subject
pub async fn invoke_api_perm_set(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let t = get_perm_tenant(req).await?;
    let ty = get_in_str(&input, "subjectType", 20, true, "Typ")?;
    let key = get_in_str(&input, "subjectKey", 500, true, "Berechtigter")?;
    let raw = oget(&input, "permissions");
    let items: Vec<Value> = match &raw {
        Value::Array(a) => a.clone(),
        Value::Object(_) => vec![raw.clone()],
        _ => stop_api!(400, "Bitte übergeben Sie die Liste der Rechte."),
    };
    let keys = perm_keys();
    let mut wanted: IndexSet<String> = IndexSet::new();
    for x in items {
        let p = ps_str(&x);
        if p != PERM_ADMIN_KEY && !keys.iter().any(|k| ps_eq(k, &p)) {
            stop_api!(400, format!("Unbekanntes Recht: {p}"));
        }
        wanted.insert(p);
    }
    let is_owner = req.role() == "admin";
    let by = req.sam();
    // Bibliotheksadmins dürfen keine AD-Gruppen aus dem Bereich einer anderen Schule berechtigen (auch nicht per Handeingabe)
    let foreign = if !is_owner && ps_eq(&ty, "adgroup") { crate::ad::dirbrowse::load_foreign_schools(&mut req.db, &t).await? } else { crate::ad::dirbrowse::ForeignSchools::none() };
    let res = crate::tx!(req.db, {
        let subject = resolve_perm_subject(&mut req.db, &t, &ty, &key).await?;
        let mut had: IndexSet<String> = IndexSet::new();
        for r in req.db.rows("SELECT permission FROM perm_grants WHERE tenant_id = @t AND subject_type = @ty AND subject_key = @k FOR UPDATE", &params! {"t" => t.clone(), "ty" => ty.clone(), "k" => subject.clone()}).await? {
            had.insert(r.s("permission"));
        }
        let want_admin = wanted.contains(PERM_ADMIN_KEY);
        let had_admin = had.contains(PERM_ADMIN_KEY);
        if want_admin != had_admin {
            if !is_owner {
                stop_api!(403, "Bibliotheksadmins legt nur die Schulträger-Administration fest.", "forbidden");
            }
            if want_admin && !["user", "adgroup"].iter().any(|x| ps_eq(x, &ty)) {
                stop_api!(400, "Bibliotheksadmin kann nur eine einzelne Person oder eine AD-Gruppe sein.");
            }
        }
        let mut wanted = wanted.clone();
        if want_admin {
            wanted.clear();
            wanted.insert(PERM_ADMIN_KEY.to_string());
        }
        let remove: Vec<String> = had.iter().filter(|x| !wanted.contains(*x)).cloned().collect();
        let add: Vec<String> = wanted.iter().filter(|x| !had.contains(*x)).cloned().collect();
        // Neue Rechte an eine AD-Gruppe aus dem Bereich einer anderen Schule vergibt nur die Schulträger-Administration; entziehen darf jeder Bibliotheksadmin
        if !add.is_empty() && foreign.contains(&subject) {
            stop_api!(403, "Diese AD-Gruppe liegt im Verzeichnisbereich einer anderen Schule und kann hier nicht verwendet werden.", "forbidden");
        }
        if !remove.is_empty() {
            req.db.exec("DELETE FROM perm_grants WHERE tenant_id = @t AND subject_type = @ty AND subject_key = @k AND permission = ANY(@ps)", &params! {"t" => t.clone(), "ty" => ty.clone(), "k" => subject.clone(), "ps" => remove.clone()}).await?;
        }
        for p in &add {
            req.db.exec("INSERT INTO perm_grants (tenant_id, subject_type, subject_key, permission, granted_by) VALUES (@t, @ty, @k, @p, @by) ON CONFLICT DO NOTHING", &params! {"t" => t.clone(), "ty" => ty.clone(), "k" => subject.clone(), "p" => p.clone(), "by" => by.clone()}).await?;
        }
        write_audit(req, "perm.set", &format!("{ty}:{subject}"), Some(json!({ "added": add, "removed": remove })), &t).await?;
        Ok(json!({ "ok": true, "added": add.len(), "removed": remove.len() }))
    });
    Ok(res.into())
}

/// GET /api/perms/users
pub async fn invoke_api_perm_users(req: &mut Req) -> ApiResult<Reply> {
    let t = get_perm_tenant(req).await?;
    let q = req.qs("q");
    if crate::log::len_utf16(crate::util::net_trim(&q)) < 2 {
        return Ok(json!({ "users": [] }).into());
    }
    let search = get_search_clause("u.search_text", &q, "s");
    let mut p = search.params.clone();
    p.extend(params! {"t" => t});
    let rows = req.db.rows(&format!("SELECT u.sam, u.display_name, u.is_teacher\nFROM users u\nWHERE u.enabled AND u.tenant_id = @t {}\nORDER BY u.display_name\nLIMIT 15", search.sql), &p).await?;
    Ok(json!({ "users": rows }).into())
}

/// GET /api/perms/effective
pub async fn invoke_api_perm_effective(req: &mut Req) -> ApiResult<Reply> {
    let t = get_perm_tenant(req).await?;
    let sam = crate::util::net_trim(&req.qs("sam")).to_lowercase();
    if sam.is_empty() {
        stop_api!(400, "Bitte geben Sie eine Person an.");
    }
    let u = req.db.row("SELECT sam, display_name, is_teacher, tenant_id FROM users WHERE sam = @sam", &params! {"sam" => sam.clone()}).await?;
    if u.is_none() || !ps_eq(&u.s("tenantId"), &t) {
        stop_api!(404, "Diese Person gehört nicht zu dieser Schule.");
    }
    let role = if u.b("isTeacher") { "teacher" } else { "user" };
    let rows = req
        .db
        .rows(
            r#"SELECT g.subject_type, g.subject_key, g.permission, pg.name AS group_name
FROM perm_grants g
LEFT JOIN perm_groups pg ON g.subject_type = 'group' AND pg.id::text = g.subject_key
WHERE g.tenant_id = @tenant
  AND ( (g.subject_type = 'role'  AND g.subject_key = @role)
     OR (g.subject_type = 'user'  AND g.subject_key = @sam)
     OR (g.subject_type = 'group' AND g.subject_key IN (SELECT m.group_id::text FROM perm_group_members m JOIN perm_groups x ON x.id = m.group_id WHERE m.sam = @sam AND x.tenant_id = @tenant))
     OR (g.subject_type = 'adgroup' AND g.subject_key IN (SELECT unnest(uu.ad_groups) FROM users uu WHERE uu.sam = @sam)) )
ORDER BY g.permission, g.subject_type"#,
            &params! {"tenant" => t.clone(), "sam" => sam.clone(), "role" => role},
        )
        .await?;
    let mut sources: IndexMap<String, Vec<String>> = IndexMap::new();
    for r in &rows {
        let src = match r.s("subjectType").to_lowercase().as_str() {
            "role" => "als Lehrkraft".to_string(),
            "user" => "persönlich".to_string(),
            "group" => format!("über Gruppe {}", r.s("groupName")),
            _ => "über AD-Gruppe".to_string(),
        };
        sources.entry(r.s("permission")).or_default().push(src);
    }
    let keys: Vec<String> = sources.keys().cloned().collect();
    let eff = expand_permissions(&keys);
    let mut list: Vec<Value> = Vec::new();
    let mut all = vec![PERM_ADMIN_KEY];
    all.extend(perm_keys());
    for k in all {
        if !eff.contains(k) {
            continue;
        }
        let mut from: Vec<String> = Vec::new();
        if let Some(v) = sources.get(k) {
            from = v.clone();
        } else if sources.contains_key(PERM_ADMIN_KEY) {
            from = vec!["als Bibliotheksadmin".into()];
        } else {
            for sk in sources.keys() {
                if perm_implies(sk).contains(&k) {
                    let label = PERM_CATALOG.iter().find(|c| ps_eq(c.0, sk)).map(|c| c.1.to_string()).unwrap_or_else(|| sk.clone());
                    from.push(format!("enthalten in „{label}“"));
                }
            }
        }
        list.push(json!({ "permission": k, "from": from }));
    }
    Ok(json!({ "sam": sam, "name": u.s("displayName"), "role": role, "permissions": list }).into())
}

/// Get-PermGroupRow
async fn get_perm_group_row(req: &mut Req, id: &str, lock: bool) -> ApiResult<Obj> {
    let n = match crate::util::parse_net_int(id) {
        Some(n) => n,
        None => stop_api!(404, "Benutzergruppe nicht gefunden."),
    };
    let t = get_perm_tenant(req).await?;
    let sql = format!("SELECT id, tenant_id, name, description FROM perm_groups WHERE id = @id AND tenant_id = @t{}", if lock { " FOR UPDATE" } else { "" });
    match req.db.row(&sql, &params! {"id" => n, "t" => t}).await? {
        Some(g) => Ok(g),
        None => stop_api!(404, "Benutzergruppe nicht gefunden."),
    }
}

/// GET /api/perms/groups
pub async fn invoke_api_perm_groups(req: &mut Req) -> ApiResult<Reply> {
    let t = get_perm_tenant(req).await?;
    let rows = req
        .db
        .rows(
            r#"SELECT g.id, g.name, g.description,
       (SELECT count(*) FROM perm_group_members m WHERE m.group_id = g.id) AS member_count,
       (SELECT coalesce(array_agg(p.permission ORDER BY p.permission), '{}') FROM perm_grants p WHERE p.tenant_id = g.tenant_id AND p.subject_type = 'group' AND p.subject_key = g.id::text) AS permissions
FROM perm_groups g
WHERE g.tenant_id = @t
ORDER BY lower(g.name), g.id
LIMIT 500"#,
            &params! {"t" => t},
        )
        .await?;
    Ok(json!({ "groups": rows }).into())
}

/// GET /api/perms/groups/{id}
pub async fn invoke_api_perm_group_get(req: &mut Req) -> ApiResult<Reply> {
    let id = req.p("id");
    let mut g = get_perm_group_row(req, &id, false).await?;
    let members = req
        .db
        .rows(
            "SELECT u.sam, u.display_name, u.is_teacher, u.enabled\nFROM perm_group_members m JOIN users u ON u.sam = m.sam\nWHERE m.group_id = @id\nORDER BY u.display_name, u.sam\nLIMIT 1000",
            &params! {"id" => g.i("id")},
        )
        .await?;
    g.insert("members".into(), json!(members));
    Ok(g.into())
}

/// Read-PermGroupInput
fn read_perm_group_input(input: &Obj) -> ApiResult<(String, Option<String>)> {
    let name = crate::util::net_trim(&crate::util::rx(r"\s+").replace_all(&get_in_str(input, "name", 80, true, "Name der Benutzergruppe")?, " ")).to_string();
    let desc = null_if_empty(&get_in_str(input, "description", 300, false, "Beschreibung")?);
    Ok((name, desc))
}

/// POST /api/perms/groups
pub async fn invoke_api_perm_group_create(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let t = get_perm_tenant(req).await?;
    let (name, desc) = read_perm_group_input(&input)?;
    let by = req.sam();
    let dup = req.db.scalar("SELECT 1 FROM perm_groups WHERE tenant_id = @t AND lower(name) = lower(@n)", &params! {"t" => t.clone(), "n" => name.clone()}).await?;
    if !dup.is_null() {
        stop_api!(409, "Eine Benutzergruppe mit diesem Namen gibt es schon.");
    }
    let id = req.db.scalar("INSERT INTO perm_groups (tenant_id, name, description, created_by) VALUES (@t, @n, @d::text, @by) RETURNING id", &params! {"t" => t.clone(), "n" => name.clone(), "d" => desc, "by" => by}).await?.to_json();
    write_audit(req, "permgroup.create", &name, Some(json!({ "id": id })), &t).await?;
    Ok(json!({ "ok": true, "id": id }).into())
}

/// PUT /api/perms/groups/{id}
pub async fn invoke_api_perm_group_update(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let (name, desc) = read_perm_group_input(&input)?;
    let id = req.p("id");
    crate::tx!(req.db, {
        let cur = get_perm_group_row(req, &id, true).await?;
        let dup = req.db.scalar("SELECT 1 FROM perm_groups WHERE tenant_id = @t AND lower(name) = lower(@n) AND id <> @id", &params! {"t" => cur.s("tenantId"), "n" => name.clone(), "id" => cur.i("id")}).await?;
        if !dup.is_null() {
            stop_api!(409, "Eine Benutzergruppe mit diesem Namen gibt es schon.");
        }
        req.db.exec("UPDATE perm_groups SET name = @n, description = @d::text WHERE id = @id", &params! {"n" => name.clone(), "d" => desc.clone(), "id" => cur.i("id")}).await?;
        write_audit(req, "permgroup.update", &name, Some(json!({ "id": cur.i("id") })), &cur.s("tenantId")).await?;
        Ok(())
    });
    Ok(json!({ "ok": true }).into())
}

/// DELETE /api/perms/groups/{id}
pub async fn invoke_api_perm_group_delete(req: &mut Req) -> ApiResult<Reply> {
    let id = req.p("id");
    crate::tx!(req.db, {
        let cur = get_perm_group_row(req, &id, true).await?;
        let n = req.db.exec("DELETE FROM perm_grants WHERE tenant_id = @t AND subject_type = 'group' AND subject_key = @k", &params! {"t" => cur.s("tenantId"), "k" => cur.i("id").to_string()}).await?;
        req.db.exec("DELETE FROM perm_groups WHERE id = @id", &params! {"id" => cur.i("id")}).await?;
        write_audit(req, "permgroup.delete", &cur.s("name"), Some(json!({ "id": cur.i("id"), "grantsRemoved": n })), &cur.s("tenantId")).await?;
        Ok(())
    });
    Ok(json!({ "ok": true }).into())
}

/// Get-SamList
pub fn get_sam_list(input: &Obj, key: &str, max: usize) -> ApiResult<Vec<String>> {
    let raw = oget(input, key);
    let items: Vec<Value> = match &raw {
        Value::Array(a) => a.clone(),
        Value::Object(_) => vec![raw.clone()],
        _ => stop_api!(400, "Bitte wählen Sie mindestens eine Person aus."),
    };
    let mut set: IndexSet<String> = IndexSet::new();
    for x in items {
        let sam = crate::util::net_trim(&ps_str(&x)).to_lowercase();
        if !imatch(&sam, r"^[\p{L}0-9][\p{L}0-9._-]{0,63}$") {
            stop_api!(400, "Ungültiger Anmeldename in der Liste.");
        }
        set.insert(sam);
    }
    if set.is_empty() {
        stop_api!(400, "Bitte wählen Sie mindestens eine Person aus.");
    }
    if set.len() > max {
        stop_api!(400, format!("Es können höchstens {max} Personen auf einmal verarbeitet werden."));
    }
    Ok(set.into_iter().collect())
}

/// POST /api/perms/groups/{id}/members
pub async fn invoke_api_perm_group_members_add(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let sams = get_sam_list(&input, "sams", 200)?;
    let by = req.sam();
    let id = req.p("id");
    let n = crate::tx!(req.db, {
        let g = get_perm_group_row(req, &id, true).await?;
        let ok = req.db.rows("SELECT sam FROM users WHERE sam = ANY(@sams) AND tenant_id = @t AND enabled", &params! {"sams" => sams.clone(), "t" => g.s("tenantId")}).await?;
        if ok.len() != sams.len() {
            stop_api!(409, "Mindestens eine Person gehört nicht zu dieser Schule oder ist deaktiviert.");
        }
        let n = req.db.exec("INSERT INTO perm_group_members (group_id, sam, added_by) SELECT @id, s, @by FROM unnest(@sams) AS s ON CONFLICT DO NOTHING", &params! {"id" => g.i("id"), "by" => by.clone(), "sams" => sams.clone()}).await?;
        write_audit(req, "permgroup.members.add", &g.s("name"), Some(json!({ "count": n })), &g.s("tenantId")).await?;
        Ok(n)
    });
    Ok(json!({ "ok": true, "added": n }).into())
}

/// POST /api/perms/groups/{id}/members/remove
pub async fn invoke_api_perm_group_members_remove(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let sams = get_sam_list(&input, "sams", 200)?;
    let id = req.p("id");
    let n = crate::tx!(req.db, {
        let g = get_perm_group_row(req, &id, true).await?;
        let n = req.db.exec("DELETE FROM perm_group_members WHERE group_id = @id AND sam = ANY(@sams)", &params! {"id" => g.i("id"), "sams" => sams.clone()}).await?;
        write_audit(req, "permgroup.members.remove", &g.s("name"), Some(json!({ "count": n })), &g.s("tenantId")).await?;
        Ok(n)
    });
    Ok(json!({ "ok": true, "removed": n }).into())
}
