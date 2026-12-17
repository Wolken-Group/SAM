//! API für die Schulträger-Administration (Api.Admin.ps1): Mandanten (Schulen), Statistik, AD-Abgleich, Protokoll,
//! Erscheinungsbild je Schule (Logo).

use crate::auth::guest::{assert_no_subnet_overlap, read_guest_subnets, test_guest_session};
use crate::auth::permissions::add_default_grants;
use crate::config::test_ad_enabled;
use crate::db::{merge_params, write_audit, Cell, Db, P};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::meta::covers::assert_valid_image;
use crate::state::cfg;
use crate::util::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Altersstufen einer Schule für die altersgerechte Darstellung (ab Version 16.1, Schema 17), in fester Reihenfolge:
/// gs = Grundschule (Klasse 1–6), os = Oberschule / Sekundarstufe I (Klasse 7–10), gy = gymnasiale Oberstufe / Sekundarstufe II (Klasse 11–13)
const AGE_GROUPS: &[&str] = &["gs", "os", "gy"];

/// Read-AgeGroups: Liste in fester Reihenfolge, ohne Doppelte
pub fn read_age_groups(input: &Obj) -> ApiResult<Vec<String>> {
    let raw = oget(input, "ageGroups");
    let mut seen: Vec<String> = Vec::new();
    let items: Vec<Value> = match &raw {
        Value::Null => Vec::new(),
        Value::String(_) | Value::Bool(_) | Value::Number(_) => stop_api!(400, "Die Altersstufen müssen als Liste angegeben werden."),
        Value::Array(a) => a.clone(),
        // Eine Hashtable ist aufzählbar, wird von foreach aber nicht aufgelöst
        Value::Object(_) => vec![raw.clone()],
    };
    for a in items {
        let v = ps_str(&a);
        if !AGE_GROUPS.contains(&v.as_str()) {
            stop_api!(400, format!("Unbekannte Altersstufe '{v}' (erlaubt: gs, os, gy)."));
        }
        if !seen.contains(&v) {
            seen.push(v);
        }
    }
    Ok(AGE_GROUPS.iter().filter(|g| seen.iter().any(|s| s == *g)).map(|g| g.to_string()).collect())
}

/// Eingaben für Anlegen/Ändern einer Schule (Read-TenantInput)
#[derive(Debug, Clone, Default)]
pub struct TenantInput {
    pub id: String,
    pub name: String,
    pub short_name: String,
    pub ad_user_ou: String,
    pub ad_teacher_group: Option<String>,
    pub ad_teacher_ou: Option<String>,
    pub set_days: bool,
    pub loan_days: Vec<(String, i32)>,
    pub max_renewals: i64,
    pub max_loans_per_user: i64,
    pub active: bool,
    pub set_color: bool,
    pub brand_color: Option<String>,
    pub set_nets: bool,
    pub guest_subnets: Vec<String>,
    pub set_ages: bool,
    pub age_groups: Vec<String>,
}

/// Read-TenantInput
pub async fn read_tenant_input(db: &mut Db, input: &Obj, create: bool) -> ApiResult<TenantInput> {
    let mut t = TenantInput::default();
    if create {
        t.id = get_in_str(input, "id", 40, true, "Kürzel (ID)")?.to_lowercase();
        if !imatch(&t.id, r"^[a-z0-9][a-z0-9-]{1,38}$") {
            stop_api!(400, "Das Kürzel darf nur Kleinbuchstaben, Ziffern und Bindestriche enthalten (2–39 Zeichen).");
        }
    }
    t.name = get_in_str(input, "name", 120, true, "Name der Schule")?;
    if t.name.encode_utf16().count() < 2 {
        stop_api!(400, "Der Name ist zu kurz.");
    }
    t.short_name = get_in_str(input, "shortName", 40, false, "Kurzname")?;
    if t.short_name.is_empty() {
        t.short_name = t.name.clone();
    }
    t.ad_user_ou = get_in_str(input, "adUserOu", 500, false, "AD-OU der Schule")?;
    t.ad_teacher_group = null_if_empty(&get_in_str(input, "adTeacherGroup", 500, false, "AD-Gruppe der Lehrkräfte")?);
    t.ad_teacher_ou = null_if_empty(&get_in_str(input, "adTeacherOu", 500, false, "AD-OU der Lehrkräfte")?);
    for (k, v) in [("adUserOu", Some(t.ad_user_ou.clone())), ("adTeacherGroup", t.ad_teacher_group.clone()), ("adTeacherOu", t.ad_teacher_ou.clone())] {
        if let Some(v) = v {
            if !v.is_empty() && !imatch(&v, r"^[A-Za-z]+=.+") {
                stop_api!(400, format!("Der Wert für '{k}' ist kein gültiger Distinguished Name (z. B. OU=Schule1,OU=Schulen,DC=schule,DC=example)."));
            }
        }
    }
    if test_ad_enabled(&cfg()) && t.ad_user_ou.is_empty() {
        stop_api!(400, "Bitte geben Sie die AD-OU der Schule an (Zuordnung der Benutzer zum Mandanten).");
    }
    // Leihfristen: ab Schema 18 je Grundart; hier nur die Abweichungen dieser Schule. Fehlt der Schlüssel, bleiben sie unverändert.
    t.set_days = input.in_has("loanDays");
    if t.set_days {
        t.loan_days = read_tenant_kind_days(db, input).await?;
    }
    t.max_renewals = get_in_int(input, "maxRenewals", 0, 20, 2, "Verlängerungen")?;
    t.max_loans_per_user = get_in_int(input, "maxLoansPerUser", 1, 200, 10, "Maximale Ausleihen je Person")?;
    t.active = true;
    if input.in_has("active") {
        t.active = get_in_bool(input, "active");
    }
    // Akzentfarbe: #rrggbb oder leer (= Standardfarbe). Fehlt der Schlüssel, bleibt die Farbe unverändert.
    t.set_color = input.in_has("brandColor");
    let color = get_in_str(input, "brandColor", 7, false, "Farbe der Schule")?.to_lowercase();
    if !color.is_empty() && !imatch(&color, r"^#[0-9a-f]{6}$") {
        stop_api!(400, "Die Farbe der Schule muss im Format #rrggbb angegeben werden (z. B. #1f6fd1).");
    }
    t.brand_color = null_if_empty(&color);
    // Netze für „Stöbern ohne Anmeldung“: Prüfung beim Aufrufer (braucht die Datenbank). Fehlt der Schlüssel, bleiben sie unverändert.
    t.set_nets = input.in_has("guestSubnets");
    // Altersstufen: fehlt der Schlüssel, bleiben sie unverändert
    t.set_ages = input.in_has("ageGroups");
    if t.set_ages {
        t.age_groups = read_age_groups(input)?;
    }
    Ok(t)
}

/// Read-TenantKindDays: abweichende Leihfristen je Grundart { "<Grundart>": Tage }; null oder leer = Leihfrist der Grundart
pub async fn read_tenant_kind_days(db: &mut Db, input: &Obj) -> ApiResult<Vec<(String, i32)>> {
    let raw = oget(input, "loanDays");
    let mut out: Vec<(String, i32)> = Vec::new();
    if raw.is_null() {
        return Ok(out);
    }
    let Value::Object(map) = raw else {
        stop_api!(400, "Die Leihfristen je Grundart müssen als Zuordnung Grundart → Tage angegeben werden.");
    };
    for (key, v) in map.iter() {
        let Some(kind) = crate::domain::kinds::get_kind_entry(key, Some(&mut *db)).await else {
            stop_api!(400, format!("Unbekannte Grundart '{key}'."));
        };
        if v.is_null() || net_trim(&ps_str(v)).is_empty() {
            continue;
        }
        match try_parse_int(net_trim(&ps_str(v))) {
            Some(n) if (1..=365).contains(&n) => {
                // Hashtable mit Standardvergleich: gleicher Schlüssel in anderer Schreibweise überschreibt
                if let Some(e) = out.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
                    e.1 = n;
                } else {
                    out.push((key.clone(), n));
                }
            }
            _ => stop_api!(400, format!("Die Leihfrist für „{}“ muss zwischen 1 und 365 Tagen liegen.", kind.s("label"))),
        }
    }
    Ok(out)
}

/// Set-TenantKindDays
async fn set_tenant_kind_days(db: &mut Db, tenant: &str, days: &[(String, i32)], by: &str) -> ApiResult<()> {
    db.exec("DELETE FROM tenant_kind_days WHERE tenant_id = @t", &params! {"t" => tenant}).await?;
    for (k, d) in days {
        db.exec(
            "INSERT INTO tenant_kind_days (tenant_id, kind_key, loan_days, updated_by) VALUES (@t, @k, @d, @by)",
            &params! {"t" => tenant, "k" => k.as_str(), "d" => *d, "by" => by},
        )
        .await?;
    }
    Ok(())
}

/// Assert-NoOuOverlap: die OUs zweier Schulen dürfen sich nicht überschneiden
async fn assert_no_ou_overlap(db: &mut Db, id: &str, ou: &str) -> ApiResult<()> {
    let n = normalize_dn(ou);
    if n.is_empty() {
        return Ok(());
    }
    let others = db.rows("SELECT id, name, ad_user_ou FROM tenants WHERE id <> @id AND ad_user_ou <> ''", &params! {"id" => id}).await?;
    for o in others {
        let on = normalize_dn(&o.s("adUserOu"));
        if n == on || n.ends_with(&format!(",{on}")) || on.ends_with(&format!(",{n}")) {
            stop_api!(409, format!("Die OU überschneidet sich mit der Schule '{}'. Jede Schul-OU muss getrennt sein.", o.s("name")));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Mandanten
// ---------------------------------------------------------------------------

/// GET /api/admin/tenants
pub async fn invoke_api_tenants(req: &mut Req) -> ApiResult<Reply> {
    let rows = req
        .db
        .rows(
            "SELECT t.id, t.name, t.short_name, t.ad_user_ou, t.ad_teacher_group, t.ad_teacher_ou,
       t.max_renewals, t.max_loans_per_user, t.active,
       t.brand_color, left(lg.sha256, 16) AS logo, t.age_groups,
       t.guest_subnets::text[] AS guest_subnets, t.guest_browse,
       (SELECT count(*) FROM item_groups g WHERE g.tenant_id = t.id AND g.guest_browse) AS guest_groups,
       (SELECT count(*) FROM items i WHERE i.tenant_id = t.id) AS item_count,
       (SELECT count(*) FROM users u WHERE u.tenant_id = t.id AND u.enabled) AS user_count
FROM tenants t LEFT JOIN tenant_logos lg ON lg.tenant_id = t.id ORDER BY t.name",
            &params! {},
        )
        .await?;
    // abweichende Leihfristen je Grundart (Schlüssel -> Tage)
    let mut days: Vec<(String, Obj)> = Vec::new();
    for d in req.db.rows("SELECT tenant_id, kind_key, loan_days FROM tenant_kind_days", &params! {}).await? {
        let tid = d.s("tenantId");
        let pos = match days.iter().position(|(k, _)| ps_eq(k, &tid)) {
            Some(p) => p,
            None => {
                days.push((tid.clone(), Obj::new()));
                days.len() - 1
            }
        };
        days[pos].1.insert(d.s("kindKey"), Value::from(d.i("loanDays")));
    }
    let tenants: Vec<Value> = rows
        .into_iter()
        .map(|mut r| {
            let tid = r.s("id");
            let ld = days.iter().find(|(k, _)| ps_eq(k, &tid)).map(|(_, v)| v.clone()).unwrap_or_default();
            r.insert("loanDays".into(), Value::Object(ld));
            Value::Object(r)
        })
        .collect();
    Ok(json!({ "tenants": tenants }).into())
}

/// POST /api/admin/tenants
pub async fn invoke_api_tenant_create(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let mut t = read_tenant_input(&mut req.db, &input, true).await?;
    assert_no_ou_overlap(&mut req.db, &t.id, &t.ad_user_ou).await?;
    if t.set_nets {
        t.guest_subnets = read_guest_subnets(&mut req.db, &input, "guestSubnets").await?;
        assert_no_subnet_overlap(&mut req.db, &t.id, &t.guest_subnets).await?;
    }
    let by = req.sam();
    let r = tx!(req.db, {
        req.db
            .exec(
                "INSERT INTO tenants (id, name, short_name, ad_user_ou, ad_teacher_group, ad_teacher_ou, max_renewals, max_loans_per_user, active, brand_color, age_groups, guest_subnets)
VALUES (@id, @name, @short, @ou, @tg::text, @tou::text, @mr, @ml, @active, @color::text, coalesce(@ages::text[], '{}'::text[]),
        ARRAY(SELECT DISTINCT n FROM unnest(coalesce(@nets::text[], '{}'::text[])::cidr[]) AS n ORDER BY n))",
                &params! {
                    "id" => t.id.as_str(), "name" => t.name.as_str(), "short" => t.short_name.as_str(), "ou" => t.ad_user_ou.as_str(),
                    "tg" => t.ad_teacher_group.clone(), "tou" => t.ad_teacher_ou.clone(), "mr" => t.max_renewals as i32, "ml" => t.max_loans_per_user as i32,
                    "active" => t.active, "color" => t.brand_color.clone(), "ages" => P::TextArr(t.age_groups.clone()), "nets" => P::TextArr(t.guest_subnets.clone())
                },
            )
            .await?;
        if t.set_days {
            set_tenant_kind_days(&mut req.db, &t.id, &t.loan_days, &by).await?;
        }
        // Lehrkräfte arbeiten wie bisher; weitere Rechte und die Bibliotheksadmins legt der Schulträger bzw. die Schule selbst fest
        add_default_grants(&mut req.db, &t.id, &by).await?;
        write_audit(req, "tenant.create", &t.id, Some(json!({ "name": t.name, "guestSubnets": t.guest_subnets })), &t.id).await?;
        Ok(json!({ "ok": true, "id": t.id }))
    });
    Ok(r.into())
}

/// PUT /api/admin/tenants/{id}
pub async fn invoke_api_tenant_update(req: &mut Req) -> ApiResult<Reply> {
    let id = req.p("id");
    let input = req.body().await?;
    let mut t = read_tenant_input(&mut req.db, &input, false).await?;
    assert_no_ou_overlap(&mut req.db, &id, &t.ad_user_ou).await?;
    if t.set_nets {
        t.guest_subnets = read_guest_subnets(&mut req.db, &input, "guestSubnets").await?;
        assert_no_subnet_overlap(&mut req.db, &id, &t.guest_subnets).await?;
    }
    let by = req.sam();
    let r = tx!(req.db, {
        let n = req
            .db
            .exec(
                "UPDATE tenants SET name = @name, short_name = @short, ad_user_ou = @ou, ad_teacher_group = @tg::text, ad_teacher_ou = @tou::text,
    max_renewals = @mr, max_loans_per_user = @ml, active = @active,
    brand_color = CASE WHEN @setcolor THEN @color::text ELSE brand_color END,
    age_groups = CASE WHEN @setages THEN coalesce(@ages::text[], '{}'::text[]) ELSE age_groups END,
    guest_subnets = CASE WHEN @setnets THEN ARRAY(SELECT DISTINCT n FROM unnest(coalesce(@nets::text[], '{}'::text[])::cidr[]) AS n ORDER BY n) ELSE guest_subnets END
WHERE id = @id",
                &params! {
                    "id" => id.as_str(), "name" => t.name.as_str(), "short" => t.short_name.as_str(), "ou" => t.ad_user_ou.as_str(),
                    "tg" => t.ad_teacher_group.clone(), "tou" => t.ad_teacher_ou.clone(), "mr" => t.max_renewals as i32, "ml" => t.max_loans_per_user as i32,
                    "active" => t.active, "setcolor" => t.set_color, "color" => t.brand_color.clone(), "setages" => t.set_ages,
                    "ages" => P::TextArr(t.age_groups.clone()), "setnets" => t.set_nets, "nets" => P::TextArr(t.guest_subnets.clone())
                },
            )
            .await?;
        if n == 0 {
            stop_api!(404, "Mandant nicht gefunden.");
        }
        if t.set_days {
            set_tenant_kind_days(&mut req.db, &id, &t.loan_days, &by).await?;
        }
        let days = if t.set_days { Value::from(t.loan_days.len()) } else { Value::Null };
        let nets = if t.set_nets { json!(t.guest_subnets) } else { Value::Null };
        write_audit(req, "tenant.update", &id, Some(json!({ "name": t.name, "active": t.active, "loanDays": days, "guestSubnets": nets })), &id).await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r.into())
}

// ---------------------------------------------------------------------------
// Statistik und Protokoll
// ---------------------------------------------------------------------------

/// GET /api/admin/stats
pub async fn invoke_api_admin_stats(req: &mut Req) -> ApiResult<Reply> {
    let rows = req
        .db
        .rows(
            "SELECT t.id, t.name, t.short_name, t.active,
       (SELECT count(*) FROM items i WHERE i.tenant_id = t.id AND i.status <> 'retired') AS items,
       (SELECT count(*) FROM loans l WHERE l.tenant_id = t.id AND l.return_date IS NULL) AS loaned,
       (SELECT count(*) FROM loans l WHERE l.tenant_id = t.id AND l.return_date IS NULL AND l.due_date < current_date) AS overdue,
       (SELECT count(*) FROM users u WHERE u.tenant_id = t.id AND u.enabled) AS users,
       (SELECT count(*) FROM users u WHERE u.tenant_id = t.id AND u.enabled AND u.is_teacher) AS teachers
FROM tenants t ORDER BY t.name",
            &params! {},
        )
        .await?;
    Ok(json!({ "tenants": rows }).into())
}

/// GET /api/admin/audit?q=&page=&pageSize=
pub async fn invoke_api_audit(req: &mut Req) -> ApiResult<Reply> {
    let search = get_search_clause("lower(a.actor || ' ' || a.action || ' ' || coalesce(a.target, ''))", &req.qs("q"), "q");
    let paging = get_paging(req.q("page").as_deref(), req.q("pageSize").as_deref(), 50);
    let p = merge_params(&[&search.params, &params! {"limit" => paging.size, "offset" => paging.offset}]);
    let rows = req
        .db
        .rows(
            &format!(
                "SELECT a.id, a.ts, a.actor, a.tenant_id, a.action, a.target, a.details::text AS details, count(*) OVER() AS total
FROM audit_log a
WHERE true {}
ORDER BY a.ts DESC, a.id DESC
LIMIT @limit OFFSET @offset",
                search.sql
            ),
            &p,
        )
        .await?;
    Ok(new_page_result(rows, &paging).into())
}

// ---------------------------------------------------------------------------
// AD-Abgleich
// ---------------------------------------------------------------------------

/// Get-AuthModeLabel
pub fn get_auth_mode_label() -> &'static str {
    if test_ad_enabled(&cfg()) {
        "AD"
    } else {
        "Local"
    }
}

/// GET /api/admin/sync
pub async fn invoke_api_sync_status(_req: &mut Req) -> ApiResult<Reply> {
    let st = crate::ad::sync::SYNC_STATE.lock().clone();
    Ok(json!({
        "mode": get_auth_mode_label(),
        "running": st.running,
        "lastStart": st.last_start,
        "lastEnd": st.last_end,
        "lastOk": st.last_ok,
        "message": st.last_message
    })
    .into())
}

/// POST /api/admin/sync
pub async fn invoke_api_sync_start(req: &mut Req) -> ApiResult<Reply> {
    if !crate::ad::sync::start_ad_sync_async() {
        stop_api!(409, "Ein AD-Abgleich läuft bereits.");
    }
    write_audit(req, "ad.sync.start", "", None, "").await?;
    Ok(json!({ "ok": true }).into())
}

// ---------------------------------------------------------------------------
// Erscheinungsbild je Schule (ab Version 16): Logo hochladen, löschen, ausliefern
// ---------------------------------------------------------------------------

/// POST /api/admin/tenants/{id}/logo { data }: PNG, JPEG, WebP oder GIF (Base64 oder data-URL), höchstens 256 KB und 2000 × 2000 Pixel.
/// Keine SVG-Dateien: sie können Skripte enthalten und würden von derselben Adresse wie die Anwendung ausgeliefert.
pub async fn invoke_api_tenant_logo_set(req: &mut Req) -> ApiResult<Reply> {
    let id = req.p("id");
    let input = req.body_max(524288).await?;
    let bytes = crate::api::meta::read_base64_field(&input, "data")?;
    let info = assert_valid_image(&bytes, 16, 262144)?;
    if info.width > 2000 || info.height > 2000 {
        stop_api!(422, "Das Logo darf höchstens 2000 × 2000 Pixel groß sein.");
    }
    let hash = hex::encode(Sha256::digest(&bytes));
    let ex = req.db.scalar("SELECT 1 FROM tenants WHERE id = @id", &params! {"id" => id.as_str()}).await?;
    if ex.is_null() {
        stop_api!(404, "Schule nicht gefunden.");
    }
    let by = req.sam();
    let len = bytes.len();
    req.db
        .exec(
            "INSERT INTO tenant_logos (tenant_id, content_type, sha256, data, width, height, updated_at, updated_by)
VALUES (@id, @type, @sha, @data, @w, @h, now(), @by)
ON CONFLICT (tenant_id) DO UPDATE SET content_type = EXCLUDED.content_type, sha256 = EXCLUDED.sha256, data = EXCLUDED.data,
    width = EXCLUDED.width, height = EXCLUDED.height, updated_at = now(), updated_by = EXCLUDED.updated_by",
            &params! {"id" => id.as_str(), "type" => info.ty, "sha" => hash.as_str(), "data" => bytes, "w" => info.width as i32, "h" => info.height as i32, "by" => by},
        )
        .await?;
    write_audit(req, "tenant.logo.set", &id, Some(json!({ "bytes": len, "type": info.ty, "width": info.width, "height": info.height })), &id).await?;
    Ok(json!({ "ok": true, "logo": &hash[..16] }).into())
}

/// DELETE /api/admin/tenants/{id}/logo
pub async fn invoke_api_tenant_logo_delete(req: &mut Req) -> ApiResult<Reply> {
    let id = req.p("id");
    let n = req.db.exec("DELETE FROM tenant_logos WHERE tenant_id = @id", &params! {"id" => id.as_str()}).await?;
    if n > 0 {
        write_audit(req, "tenant.logo.delete", &id, None, &id).await?;
    }
    Ok(json!({ "ok": true }).into())
}

/// GET /api/tenants/{id}/logo: für alle Angemeldeten (das Logo ist nicht vertraulich) und Gäste der Schule; ETag = Prüfsumme
pub async fn invoke_api_tenant_logo(req: &mut Req) -> ApiResult<Reply> {
    let id = req.p("id");
    // Gäste (Stöbern ohne Anmeldung im Schulnetz) bekommen nur das Logo ihrer Schule
    if test_guest_session(req) && !ps_eq(&id, &req.sess().tenant_id.unwrap_or_default()) {
        stop_api!(404, "Kein Logo hinterlegt.");
    }
    let Some(row) = req.db.row("SELECT content_type, sha256 FROM tenant_logos WHERE tenant_id = @id", &params! {"id" => id.as_str()}).await? else {
        stop_api!(404, "Kein Logo hinterlegt.");
    };
    let etag = format!("\"{}\"", row.s("sha256"));
    let headers = vec![("ETag".to_string(), etag.clone()), ("Cache-Control".to_string(), "private, max-age=86400".to_string())];
    let inm = req.header("If-None-Match");
    if !inm.is_empty() && net_trim(&inm) == etag {
        return Ok(Reply::Raw { status: 304, content_type: row.s("contentType"), bytes: vec![], headers });
    }
    let Cell::Bytes(data) = req.db.scalar("SELECT data FROM tenant_logos WHERE tenant_id = @id", &params! {"id" => id.as_str()}).await? else {
        stop_api!(404, "Kein Logo hinterlegt.");
    };
    Ok(Reply::raw_h(&row.s("contentType"), data, headers))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(v: Value) -> Obj {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn age_groups_are_ordered_and_validated() {
        assert_eq!(read_age_groups(&obj(json!({"ageGroups": ["gy", "gs", "gy"]}))).unwrap(), vec!["gs", "gy"]);
        assert!(read_age_groups(&obj(json!({"ageGroups": null}))).unwrap().is_empty());
        assert!(read_age_groups(&obj(json!({}))).unwrap().is_empty());
        let e = read_age_groups(&obj(json!({"ageGroups": "gs"}))).unwrap_err();
        assert_eq!(e.to_string(), "Die Altersstufen müssen als Liste angegeben werden.");
        let e = read_age_groups(&obj(json!({"ageGroups": ["GS"]}))).unwrap_err();
        assert_eq!(e.to_string(), "Unbekannte Altersstufe 'GS' (erlaubt: gs, os, gy).");
        let e = read_age_groups(&obj(json!({"ageGroups": {"a": 1}}))).unwrap_err();
        assert_eq!(e.to_string(), "Unbekannte Altersstufe 'System.Collections.Hashtable' (erlaubt: gs, os, gy).");
    }
}
