//! Metadaten-Manager (MetaSync.ps1): gemeinsame Katalogsätze regelmäßig mit den Quellen abgleichen.

use super::open::{get_ol_json, merge_keys, search_meta_all};
use super::{get_meta_config, isbn_digits, limit_text, test_isbn10, test_isbn13};
use crate::api::public::get_scope_params;
use crate::config::cfg_at;
use crate::db::{merge_params, write_audit, Db, P};
use crate::domain::records::{Changes, RECORD_FIELDS};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::state::cfg;
use crate::util::*;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::LazyLock;

pub use super::compare::COMPARE_FIELDS as SYNC_FIELDS;
use super::compare::{get_sync_diff, identifier_query};

/// Get-MetaSyncConfig: Library.Metadata.Sync oder die Vorgaben
pub fn get_meta_sync_config() -> Value {
    let c = cfg_at(&cfg(), "Library.Metadata.Sync");
    if c.is_null() {
        return json!({ "Enabled": true, "IntervalDays": 90, "MaxPerRun": 100, "RunHour": 3, "AdminVotesForSchools": true });
    }
    c
}

/// `[bool](Get-MetaSyncConfig).AdminVotesForSchools`
pub fn admin_votes_for_schools() -> bool {
    ps_bool(&get_meta_sync_config().in_get("AdminVotesForSchools").unwrap_or_default())
}

/// Remove-SyncResultFields: übernommene Felder aus dem Abgleichsergebnis entfernen (ohne Restfelder: Status "same")
pub async fn remove_sync_result_fields(db: &mut Db, record_id: i64, keys: &[String]) -> ApiResult<()> {
    let Some(r) = db.row("SELECT status, fields::text AS fields_json, sources FROM meta_sync_results WHERE record_id = @id FOR UPDATE", &params! {"id" => record_id}).await? else {
        return Ok(());
    };
    let mut f = match serde_json::from_str::<Value>(&r.s("fieldsJson")) {
        Ok(Value::Object(m)) => m,
        _ => Obj::new(),
    };
    for k in keys {
        f.shift_remove(k);
    }
    let mut status = r.s("status");
    if status == "diff" && f.is_empty() {
        status = "same".into();
    }
    let text = if f.is_empty() { "{}".to_string() } else { Value::Object(f).to_string() };
    db.exec(
        "
UPDATE meta_sync_results SET status = @st, fields = @f::jsonb, sig = md5((@f::jsonb)::text),
    dismissed_at = CASE WHEN dismissed_sig = md5((@f::jsonb)::text) THEN dismissed_at ELSE NULL END,
    dismissed_by = CASE WHEN dismissed_sig = md5((@f::jsonb)::text) THEN dismissed_by ELSE NULL END,
    dismissed_sig = CASE WHEN dismissed_sig = md5((@f::jsonb)::text) THEN dismissed_sig ELSE NULL END
WHERE record_id = @id
",
        &params! {"id" => record_id, "st" => status, "f" => text},
    )
    .await?;
    Ok(())
}

fn sync_cfg_i(k: &str) -> i64 {
    ps_long0(&get_meta_sync_config().in_get(k).unwrap_or_default())
}

fn sync_cfg_b(k: &str) -> bool {
    ps_bool(&get_meta_sync_config().in_get(k).unwrap_or_default())
}

fn meta_enabled() -> bool {
    ps_bool(&get_meta_config().in_get("Enabled").unwrap_or_default())
}

/// Get-MetaSyncState
#[derive(Debug, Clone)]
pub struct MetaSyncState {
    pub running: bool,
    pub trigger: String,
    pub started: Option<String>,
    pub ended: Option<String>,
    pub ok: Option<bool>,
    pub total: i64,
    pub done: i64,
    pub diff: i64,
    pub same: i64,
    pub not_found: i64,
    pub failed: i64,
    pub message: String,
    pub last_night: String,
}

pub static SYNC_STATE: LazyLock<Mutex<MetaSyncState>> = LazyLock::new(|| {
    Mutex::new(MetaSyncState {
        running: false,
        trigger: String::new(),
        started: None,
        ended: None,
        ok: None,
        total: 0,
        done: 0,
        diff: 0,
        same: 0,
        not_found: 0,
        failed: 0,
        message: "Noch kein Abgleich ausgeführt.".into(),
        last_night: String::new(),
    })
});

// ---------------------------------------------------------------------------
// Katalogquellen befragen
// ---------------------------------------------------------------------------

/// Get-OlEditionSummary: Beschreibung der AUSGABE in Open Library (zur ISBN)
async fn ol_edition_summary(isbn: &str) -> ApiResult<String> {
    let d = isbn_digits(isbn);
    if !(test_isbn13(&d) || test_isbn10(&d)) {
        return Ok(String::new());
    }
    let Some(Value::Object(j)) = get_ol_json(&format!("https://openlibrary.org/isbn/{d}.json"), 8000).await? else {
        return Ok(String::new());
    };
    let t = match j.get("description") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(o)) if o.get("value").map(ps_bool).unwrap_or(false) => ps_str(&o["value"]),
        _ => String::new(),
    };
    if t.is_empty() {
        return Ok(String::new());
    }
    // Open Library hängt oft "-----" und "Source: ..." an
    let t = t.replace("\r\n", "\n");
    let t = rx(r"\n-{5,}").split(&t).next().unwrap_or("").to_string();
    let t = net_trim(&rx(r"[ \t]+").replace_all(&t, " ")).to_string();
    Ok(limit_text(&t, 4000))
}

struct SyncExternal {
    found: bool,
    ext: Obj,
    sources: Vec<String>,
    message: String,
}

/// Find-SyncExternal: befragt die Quellen zu einem Katalogsatz; Fehler (keine Quelle antwortet) werden ausgelöst
async fn find_sync_external(row: &Obj) -> ApiResult<SyncExternal> {
    let Some((mode, query)) = identifier_query(row) else {
        return Ok(SyncExternal { found: false, ext: Obj::new(), sources: vec![], message: "Der Katalogsatz hat keine Kennung (ISBN, EAN oder ISSN).".into() });
    };
    let res = search_meta_all(&row.s("itemType"), mode, &query, "").await?;
    let own: HashSet<String> = merge_keys(row).into_iter().collect();
    let hit = res.records.iter().find(|r| merge_keys(r).iter().any(|k| own.contains(k)));
    let Some(hit) = hit else {
        return Ok(SyncExternal { found: false, ext: Obj::new(), sources: vec![], message: "Keine der Quellen kennt diese Kennung.".into() });
    };
    let mut ext = Obj::new();
    for &k in SYNC_FIELDS {
        ext.insert(k.to_string(), hit.get(k).cloned().unwrap_or(Value::Null));
    }
    let mut sources: Vec<String> = match hit.get("sources") {
        Some(v) if !v.is_null() => as_list(v).iter().map(ps_str).collect(),
        _ => vec![],
    };
    // Zusammenfassung fehlt in allen Quellen: die Ausgabe in Open Library fragen (nur bei ISBN; ein Fehler dort verhindert den Abgleich nicht)
    if net_trim(&ext.s("description")).is_empty() && !row.s("isbn").is_empty() {
        match ol_edition_summary(&row.s("isbn")).await {
            Ok(s) if !s.is_empty() => {
                ext.insert("description".into(), json!(s));
                sources.push("Open Library".into());
            }
            Ok(_) => {}
            Err(e) => crate::log_warn!("Metadaten-Abgleich: Open Library (Beschreibung): {e}"),
        }
    }
    Ok(SyncExternal { found: true, ext, sources, message: String::new() })
}

// ---------------------------------------------------------------------------
// Ergebnis speichern
// ---------------------------------------------------------------------------

/// Save-SyncResult: bei 'error' bleibt ein vorhandenes Ergebnis mit Unterschieden unverändert; ein verworfenes Ergebnis bleibt verworfen,
/// solange sich die Unterschiede nicht ändern
async fn save_sync_result(db: &mut Db, id: i64, status: &str, fields: Option<&Obj>, sources: &[String], message: &str) -> ApiResult<()> {
    let text = match fields {
        Some(f) if !f.is_empty() => crate::http::response::json_text(&Value::Object(f.clone())),
        _ => "{}".to_string(),
    };
    db.exec(
        "
INSERT INTO meta_sync_results (record_id, checked_at, status, fields, sources, message, sig)
VALUES (@id, now(), @st, @fields::jsonb, @src::text[], @msg::text, md5((@fields::jsonb)::text))
ON CONFLICT (record_id) DO UPDATE SET
    checked_at = now(), status = EXCLUDED.status, fields = EXCLUDED.fields, sources = EXCLUDED.sources, message = EXCLUDED.message, sig = EXCLUDED.sig,
    dismissed_at  = CASE WHEN meta_sync_results.dismissed_sig IS NOT NULL AND meta_sync_results.dismissed_sig = EXCLUDED.sig THEN meta_sync_results.dismissed_at ELSE NULL END,
    dismissed_by  = CASE WHEN meta_sync_results.dismissed_sig IS NOT NULL AND meta_sync_results.dismissed_sig = EXCLUDED.sig THEN meta_sync_results.dismissed_by ELSE NULL END,
    dismissed_sig = CASE WHEN meta_sync_results.dismissed_sig IS NOT NULL AND meta_sync_results.dismissed_sig = EXCLUDED.sig THEN meta_sync_results.dismissed_sig ELSE NULL END
WHERE meta_sync_results.status <> 'diff' OR EXCLUDED.status <> 'error'
",
        &params! {"id" => id, "st" => status, "fields" => text, "src" => sources.to_vec(), "msg" => null_if_empty(&limit_text(message, 300))},
    )
    .await?;
    Ok(())
}

/// Invoke-SyncCheckRecord: prüft einen Katalogsatz gegen die Quellen und speichert das Ergebnis ('diff' | 'same' | 'notfound').
/// Bei einem Fehler wird der nächste Versuch nach einem Tag fällig (nicht erst nach IntervalDays).
pub async fn sync_check_record(db: &mut Db, row: &Obj) -> ApiResult<String> {
    let id = row.i("id");
    let days = sync_cfg_i("IntervalDays");
    let r: ApiResult<String> = async {
        let f = find_sync_external(row).await?;
        if !f.found {
            save_sync_result(db, id, "notfound", None, &[], &f.message).await?;
            db.exec("UPDATE meta_records SET sync_checked_at = now() WHERE id = @id", &params! {"id" => id}).await?;
            return Ok("notfound".to_string());
        }
        let diff = get_sync_diff(row, &f.ext);
        let status = if diff.is_empty() { "same" } else { "diff" };
        save_sync_result(db, id, status, Some(&diff), &f.sources, "").await?;
        db.exec("UPDATE meta_records SET sync_checked_at = now() WHERE id = @id", &params! {"id" => id}).await?;
        Ok(status.to_string())
    }
    .await;
    if let Err(e) = &r {
        let msg = limit_text(&e.to_string(), 280);
        let _ = save_sync_result(db, id, "error", None, &[], &msg).await;
        let _ = db
            .exec("UPDATE meta_records SET sync_checked_at = now() - make_interval(days => @d) + interval '1 day' WHERE id = @id", &params! {"id" => id, "d" => days as i32})
            .await;
    }
    r
}

// ---------------------------------------------------------------------------
// Auswahl der Katalogsätze
// ---------------------------------------------------------------------------

/// Gemeinsame Katalogsätze mit Exemplaren (im Geltungsbereich), deren Grundart den Abgleich eingeschaltet hat und die eine Kennung haben
const SQL_SYNC_ELIGIBLE: &str = "
FROM meta_records r
JOIN item_kinds k ON k.key = r.item_type
LEFT JOIN meta_sync_results s ON s.record_id = r.id
LEFT JOIN LATERAL (SELECT c.id FROM meta_changes c WHERE c.record_id = r.id AND c.origin = 'sync' AND c.status = 'pending' ORDER BY c.id LIMIT 1) p ON true
WHERE r.tenant_id IS NULL AND k.meta_sync AND NOT k.device
  AND (coalesce(r.isbn, '') <> '' OR coalesce(r.ean, '') <> '' OR coalesce(r.issn, '') <> '')
  AND EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id AND (@scopeAll OR i.tenant_id = @scopeTenant))
";

const SQL_SYNC_ROW_COLS: &str = "
r.id, r.item_type, r.title, r.creator, r.isbn, r.issn, r.ean, r.publisher, r.pub_year, r.edition, r.series, r.pages, r.language, r.subjects, r.description, r.version
";

// ---------------------------------------------------------------------------
// Hintergrundlauf
// ---------------------------------------------------------------------------

async fn meta_sync_job_inner(scope_all: bool, scope_tenant: &str, manual: bool) -> ApiResult<()> {
    let mut db = crate::state::db().await?;
    let max = sync_cfg_i("MaxPerRun");
    let days = sync_cfg_i("IntervalDays");
    let due = if manual {
        "(r.sync_checked_at IS NULL OR r.sync_checked_at < now() - interval '1 hour')"
    } else {
        "(r.sync_checked_at IS NULL OR r.sync_checked_at < now() - make_interval(days => @days))"
    };
    let rows = db
        .rows(
            &format!("SELECT {SQL_SYNC_ROW_COLS} {SQL_SYNC_ELIGIBLE} AND {due} ORDER BY r.sync_checked_at NULLS FIRST, r.id LIMIT @max"),
            &params! {"scopeAll" => scope_all, "scopeTenant" => scope_tenant, "days" => days as i32, "max" => max as i32},
        )
        .await?;
    SYNC_STATE.lock().total = rows.len() as i64;
    let mut consecutive = 0;
    for row in &rows {
        match sync_check_record(&mut db, row).await {
            Ok(res) => {
                let mut st = SYNC_STATE.lock();
                match res.as_str() {
                    "diff" => st.diff += 1,
                    "same" => st.same += 1,
                    _ => st.not_found += 1,
                }
                consecutive = 0;
            }
            Err(e) => {
                SYNC_STATE.lock().failed += 1;
                consecutive += 1;
                crate::log_warn!("Metadaten-Abgleich: {e}");
                if consecutive >= 5 {
                    crate::throw!("Die Katalogquellen sind nicht erreichbar – der Lauf wurde abgebrochen.");
                }
            }
        }
        SYNC_STATE.lock().done += 1;
    }
    let mut st = SYNC_STATE.lock();
    st.ok = Some(true);
    let failed = if st.failed > 0 { format!(", {} mit Fehler", st.failed) } else { String::new() };
    st.message = format!("{} Titel geprüft: {} mit Unterschieden, {} ohne, {} nicht gefunden{}.", st.done, st.diff, st.same, st.not_found, failed);
    if rows.len() as i64 >= max {
        st.message.push_str(" Es sind weitere Titel fällig – der Lauf kann erneut gestartet werden.");
    }
    Ok(())
}

/// Invoke-MetaSyncJob
async fn meta_sync_job(scope_all: bool, scope_tenant: String, manual: bool) {
    let r = meta_sync_job_inner(scope_all, &scope_tenant, manual).await;
    let mut st = SYNC_STATE.lock();
    if let Err(e) = r {
        st.ok = Some(false);
        st.message = e.to_string();
        crate::log_error!("Metadaten-Abgleich fehlgeschlagen: {e}");
    }
    st.ended = Some(iso_utc(&chrono::Utc::now()));
    st.running = false;
}

/// Start-MetaSyncJobAsync: false, wenn bereits ein Lauf läuft
pub fn start_meta_sync_job_async(scope_all: bool, scope_tenant: &str, manual: bool) -> bool {
    {
        let mut st = SYNC_STATE.lock();
        if st.running {
            return false;
        }
        st.running = true;
        st.trigger = if manual { "manual" } else { "night" }.into();
        st.started = Some(iso_utc(&chrono::Utc::now()));
        st.ended = None;
        st.ok = None;
        st.total = 0;
        st.done = 0;
        st.diff = 0;
        st.same = 0;
        st.not_found = 0;
        st.failed = 0;
        st.message = "läuft …".into();
    }
    tokio::spawn(meta_sync_job(scope_all, scope_tenant.to_string(), manual));
    true
}

/// Invoke-MetaSyncTick: einmal am Tag ab RunHour (Serverzeit) startet der nächtliche Lauf für alle Schulen
pub async fn sync_tick() {
    if !sync_cfg_b("Enabled") || !meta_enabled() {
        return;
    }
    let now = chrono::Local::now();
    let today = now.format("%Y-%m-%d").to_string();
    {
        let mut st = SYNC_STATE.lock();
        if st.running {
            return;
        }
        if st.last_night == today || (chrono::Timelike::hour(&now) as i64) < sync_cfg_i("RunHour") {
            return;
        }
        st.last_night = today;
    }
    start_meta_sync_job_async(true, "", false);
}

// ---------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------

/// Get-SyncFieldLabel
fn sync_field_label(key: &str) -> String {
    RECORD_FIELDS.iter().find(|(k, _, _)| ps_eq(k, key)).map(|(_, _, l)| l.to_string()).unwrap_or_else(|| key.to_string())
}

fn parse_fields(text: &str) -> Option<Obj> {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(o)) => Some(o),
        _ => None,
    }
}

/// ConvertTo-SyncView: Katalogsatz des Abgleichs für die Oberfläche
fn to_sync_view(r: &Obj) -> Value {
    let f = if ps_bool(&r.v("fieldsJson")) { parse_fields(&r.s("fieldsJson")) } else { None };
    let mut fields = Vec::new();
    for &k in SYNC_FIELDS {
        let Some(e) = f.as_ref().and_then(|f| f.get(k)) else { continue };
        let cur = e.get("current").cloned().unwrap_or(Value::Null);
        let empty = cur.is_null() || net_trim(&ps_str(&cur)).is_empty();
        fields.push(json!({ "key": k, "label": sync_field_label(k), "current": cur, "external": e.get("external").cloned().unwrap_or(Value::Null), "empty": empty, "now": r.v(k) }));
    }
    let srcs: Vec<String> = if r.is_null("sources") { vec![] } else { as_list(&r.v("sources")).iter().map(ps_str).collect() };
    let status = if ps_bool(&r.v("status")) { r.s("status") } else { "unchecked".into() };
    let state = if !r.is_null("proposalId") {
        "proposed"
    } else if status == "diff" && !r.is_null("dismissedAt") {
        "dismissed"
    } else if status == "diff" {
        "open"
    } else {
        "none"
    };
    json!({
        "recordId": r.i("id"), "itemType": r.s("itemType"), "title": r.s("title"), "creator": r.v("creator"), "isbn": r.v("isbn"), "issn": r.v("issn"), "ean": r.v("ean"),
        "publisher": r.v("publisher"), "pubYear": r.v("pubYear"), "description": r.v("description"), "hasSummary": !net_trim(&r.s("description")).is_empty(),
        "copies": r.i("copies"), "schools": r.i("schools"), "checkedAt": r.v("checkedAt"), "syncCheckedAt": r.v("syncCheckedAt"),
        "status": status, "state": state, "message": r.v("message"), "sources": srcs, "fields": fields,
        "proposalId": r.v("proposalId"), "dismissedAt": r.v("dismissedAt")
    })
}

/// Assert-SyncScope: Schulträger jeden Titel; Bibliotheksadmin Titel, von denen die Schule Exemplare hat
pub async fn assert_sync_scope(req: &mut Req, record_id: i64) -> ApiResult<()> {
    let scope = get_scope_params(req, "", false);
    let mut p = scope.params();
    p.push(("r".into(), P::from(record_id)));
    let ok = req.db.scalar("SELECT 1 FROM items i WHERE i.meta_id = @r AND (@scopeAll OR i.tenant_id = @scopeTenant) LIMIT 1", &p).await?;
    if ok.is_null() {
        stop_api!(403, "Dieser Titel gehört nicht zu den Medien Ihrer Schule.", "forbidden");
    }
    Ok(())
}

/// Get-SyncRecord: Katalogsatz, der abgeglichen werden darf (gemeinsam, Grundart mit Abgleich); sonst 409
async fn get_sync_record(db: &mut Db, record_id: i64, lock: bool) -> ApiResult<Obj> {
    let mut sql = format!("SELECT {SQL_SYNC_ROW_COLS}, r.tenant_id, k.meta_sync, k.device FROM meta_records r JOIN item_kinds k ON k.key = r.item_type WHERE r.id = @id");
    if lock {
        sql.push_str(" FOR UPDATE OF r");
    }
    let Some(r) = db.row(&sql, &params! {"id" => record_id}).await? else {
        stop_api!(404, "Katalogsatz nicht gefunden.");
    };
    if !r.is_null("tenantId") {
        stop_api!(409, "Nur gemeinsame Katalogsätze lassen sich abgleichen.");
    }
    if r.b("device") || !r.b("metaSync") {
        stop_api!(409, "Für diese Grundart ist der Metadaten-Abgleich nicht eingeschaltet (Seite Grundarten).");
    }
    Ok(r)
}

/// GET /api/meta/sync/status
pub async fn invoke_api_meta_sync_status(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let c = req
        .db
        .row(
            &format!(
                "SELECT count(*) AS eligible, count(*) FILTER (WHERE r.sync_checked_at IS NULL) AS unchecked, \
count(*) FILTER (WHERE s.status = 'diff' AND s.dismissed_at IS NULL AND p.id IS NULL) AS open_count, \
count(*) FILTER (WHERE p.id IS NOT NULL) AS proposed, \
count(*) FILTER (WHERE s.dismissed_at IS NOT NULL AND p.id IS NULL) AS dismissed, \
count(*) FILTER (WHERE coalesce(r.description, '') = '') AS no_summary {SQL_SYNC_ELIGIBLE}"
            ),
            &scope.params(),
        )
        .await?
        .unwrap_or_default();
    let mut kinds = Vec::new();
    for k in crate::domain::kinds::get_item_kinds(Some(&mut req.db)).await {
        if !k.b("device") {
            kinds.push(json!({ "key": k.s("key"), "label": k.s("labelPl"), "metaSync": k.b("metaSync") }));
        }
    }
    let st = SYNC_STATE.lock().clone();
    let job = json!({
        "running": st.running, "trigger": st.trigger, "started": st.started, "ended": st.ended, "ok": st.ok,
        "total": st.total, "done": st.done, "diff": st.diff, "same": st.same, "notFound": st.not_found, "failed": st.failed, "message": st.message
    });
    Ok(json!({
        "enabled": sync_cfg_b("Enabled") && meta_enabled(), "intervalDays": sync_cfg_i("IntervalDays"), "maxPerRun": sync_cfg_i("MaxPerRun"), "runHour": sync_cfg_i("RunHour"),
        "adminVotes": sync_cfg_b("AdminVotesForSchools"), "kinds": kinds,
        "counts": { "eligible": c.i("eligible"), "unchecked": c.i("unchecked"), "open": c.i("openCount"), "proposed": c.i("proposed"), "dismissed": c.i("dismissed"), "noSummary": c.i("noSummary") },
        "job": job
    })
    .into())
}

/// GET /api/meta/sync?view=open|proposed|dismissed|nosummary|all&kind=&q=&page=
pub async fn invoke_api_meta_sync_list(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let mut view = get_query_choice(req.q("view").as_deref(), &["open", "proposed", "dismissed", "nosummary", "all"]);
    if view.is_empty() {
        view = "open".into();
    }
    let mut p = scope.params();
    let mut wh = match view.as_str() {
        "open" => " AND s.status = 'diff' AND s.dismissed_at IS NULL AND p.id IS NULL".to_string(),
        "proposed" => " AND p.id IS NOT NULL".to_string(),
        "dismissed" => " AND s.dismissed_at IS NOT NULL AND p.id IS NULL".to_string(),
        "nosummary" => " AND coalesce(r.description, '') = ''".to_string(),
        _ => String::new(),
    };
    let kind = req.qs("kind");
    if !kind.is_empty() {
        if !cmatch(&kind, "^[a-z][a-z0-9_]{1,29}$") {
            stop_api!(400, "Ungültige Grundart.");
        }
        wh.push_str(" AND r.item_type = @kind");
        p.push(("kind".into(), P::from(kind)));
    }
    let q = net_trim(&req.qs("q")).to_string();
    if !q.is_empty() {
        let sc = get_search_clause("r.search_text", &q, "q");
        wh.push_str(&sc.sql);
        p = merge_params(&[&p, &sc.params]);
    }
    let limit = 50i64;
    let mut page = parse_net_int(&req.qs("page")).filter(|v| *v >= i32::MIN as i64 && *v <= i32::MAX as i64).unwrap_or(0);
    if !(0..=100000).contains(&page) {
        page = 0;
    }
    let total = req.db.scalar_i64(&format!("SELECT count(*) {SQL_SYNC_ELIGIBLE}{wh}"), &p).await?;
    p.push(("limit".into(), P::from(limit as i32)));
    p.push(("offset".into(), P::from((page * limit) as i32)));
    let rows = req
        .db
        .rows(
            &format!(
                "SELECT {SQL_SYNC_ROW_COLS}, r.sync_checked_at, s.checked_at, s.status, s.fields::text AS fields_json, s.sources, s.message, s.dismissed_at, p.id AS proposal_id, \
(SELECT count(*) FROM items i WHERE i.meta_id = r.id) AS copies, (SELECT count(DISTINCT i.tenant_id) FROM items i WHERE i.meta_id = r.id) AS schools \
{SQL_SYNC_ELIGIBLE}{wh} ORDER BY (s.status = 'diff') DESC NULLS LAST, coalesce(s.checked_at, r.sync_checked_at) DESC NULLS LAST, r.id LIMIT @limit OFFSET @offset"
            ),
            &p,
        )
        .await?;
    let out: Vec<Value> = rows.iter().map(to_sync_view).collect();
    Ok(json!({ "view": view, "page": page, "pageSize": limit, "total": total, "records": out }).into())
}

/// POST /api/meta/sync/run
pub async fn invoke_api_meta_sync_run(req: &mut Req) -> ApiResult<Reply> {
    if !meta_enabled() {
        stop_api!(409, "Die Katalogabfrage ist ausgeschaltet (Library.Metadata.Enabled).");
    }
    let scope = get_scope_params(req, "", false);
    if !start_meta_sync_job_async(scope.all, &scope.tenant, true) {
        stop_api!(409, "Es läuft bereits ein Abgleich.");
    }
    write_audit(req, "metasync.run", "", Some(json!({ "all": scope.all })), &scope.tenant).await?;
    Ok(json!({ "ok": true }).into())
}

fn record_id_of(input: &Obj) -> ApiResult<i64> {
    let id = get_in_int(input, "recordId", 1, 2147483647, 0, "Katalogsatz")?;
    if id < 1 {
        stop_api!(400, "Bitte einen Katalogsatz angeben.");
    }
    Ok(id)
}

/// POST /api/meta/sync/check { recordId }
pub async fn invoke_api_meta_sync_check(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let id = record_id_of(&input)?;
    if !meta_enabled() {
        stop_api!(409, "Die Katalogabfrage ist ausgeschaltet (Library.Metadata.Enabled).");
    }
    assert_sync_scope(req, id).await?;
    let row = get_sync_record(&mut req.db, id, false).await?;
    super::http_client::assert_meta_rate(&req.sam())?;
    let res = match sync_check_record(&mut req.db, &row).await {
        Ok(r) => r,
        Err(e) => stop_api!(502, format!("Der Abgleich ist fehlgeschlagen: {}", limit_text(&e.to_string(), 200))),
    };
    Ok(json!({ "ok": true, "result": res }).into())
}

/// POST /api/meta/sync/dismiss { recordId, undo }
pub async fn invoke_api_meta_sync_dismiss(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let id = record_id_of(&input)?;
    let undo = get_in_bool(&input, "undo");
    assert_sync_scope(req, id).await?;
    get_sync_record(&mut req.db, id, false).await?;
    if undo {
        req.db.exec("UPDATE meta_sync_results SET dismissed_at = NULL, dismissed_by = NULL, dismissed_sig = NULL WHERE record_id = @id", &params! {"id" => id}).await?;
    } else {
        let n = req.db.exec("UPDATE meta_sync_results SET dismissed_at = now(), dismissed_by = @by, dismissed_sig = sig WHERE record_id = @id AND status = 'diff'", &params! {"id" => id, "by" => req.sam()}).await?;
        if n == 0 {
            stop_api!(409, "Zu diesem Titel gibt es kein Ergebnis mit Unterschieden.");
        }
    }
    write_audit(req, "metasync.dismiss", &id.to_string(), Some(json!({ "undo": undo })), "").await?;
    Ok(json!({ "ok": true }).into())
}

/// POST /api/meta/sync/propose { recordId, fields: [...] }
pub async fn invoke_api_meta_sync_propose(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let id = record_id_of(&input)?;
    let mut keys: Vec<String> = Vec::new();
    match input.in_get("fields") {
        None | Some(Value::Null) => {}
        Some(Value::String(_)) | Some(Value::Number(_)) | Some(Value::Bool(_)) => stop_api!(400, "Die Felder des Vorschlags sind ungültig."),
        Some(v) => {
            for k in as_list(&v) {
                let s = ps_str(&k);
                if !SYNC_FIELDS.contains(&s.as_str()) {
                    stop_api!(400, format!("Das Feld '{s}' lässt sich nicht vorschlagen."));
                }
                if !keys.contains(&s) {
                    keys.push(s);
                }
            }
        }
    }
    if keys.is_empty() {
        stop_api!(400, "Bitte wählen Sie mindestens eine Angabe aus.");
    }
    assert_sync_scope(req, id).await?;
    let s = req.sess();
    let r = tx!(req.db, {
        let row = get_sync_record(&mut req.db, id, true).await?;
        let res = req.db.row("SELECT status, fields::text AS fields_json, sources, dismissed_at FROM meta_sync_results WHERE record_id = @id FOR UPDATE", &params! {"id" => id}).await?;
        let Some(res) = res.filter(|r| r.s("status") == "diff") else {
            stop_api!(409, "Zu diesem Titel gibt es kein Abgleichsergebnis mit Unterschieden. Bitte laden Sie die Seite neu.");
        };
        let open = crate::api::meta_changes::find_open_sync_proposal(&mut req.db, id).await?;
        // Die Schulträger-Administration übernimmt direkt und ersetzt dabei einen offenen Vorschlag (siehe unten)
        if open.is_some() && s.role != "admin" {
            stop_api!(409, "Zu diesem Titel liegt bereits ein offener Vorschlag aus dem Abgleich vor.");
        }
        let f = parse_fields(&res.s("fieldsJson"));
        let mut changes = Changes::new();
        for k in &keys {
            let Some(e) = f.as_ref().and_then(|f| f.get(k)) else {
                stop_api!(409, "Das Abgleichsergebnis hat sich geändert. Bitte laden Sie die Seite neu.");
            };
            let cur = row.v(k);
            let old = if net_trim(&ps_str(&cur)).is_empty() { Value::Null } else { cur };
            changes.insert(k.clone(), (old, json!(ps_str(&e.get("external").cloned().unwrap_or(Value::Null)))));
        }
        crate::domain::records::assert_proposal_values(&mut req.db, &changes).await?;
        // Schulträger-Administration: Änderung sofort übernehmen, ohne Vorschlag und ohne Zustimmung der Schulen
        if s.role == "admin" {
            crate::api::meta_changes::apply_changes_as_admin(req, id, &row.s("title"), &changes, "sync").await?;
            let fields: Vec<&String> = changes.keys().collect();
            return Ok(json!({ "ok": true, "proposalId": Value::Null, "applied": true, "direct": true, "fields": fields }));
        }
        let sources: Vec<String> = if res.is_null("sources") { vec![] } else { as_list(&res.v("sources")).iter().map(ps_str).collect() };
        let fields: Vec<String> = changes.keys().cloned().collect();
        let sub = crate::api::meta_changes::submit_sync_proposal(req, &row, &changes, &sources, "metasync.propose", json!({ "fields": fields, "sources": sources })).await?;
        Ok(json!({ "ok": true, "proposalId": sub.id, "applied": sub.applied, "fields": fields }))
    });
    Ok(r.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(sync_field_label("pubYear"), "Erscheinungsjahr");
    }
}
