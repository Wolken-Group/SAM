//! Zwischenspeicher für Katalogdaten (MetaCache.ps1).

use super::*;
use crate::config::cfg_at;
use crate::db::{merge_params, Db, P};
use crate::domain::records::{add_meta_record, find_global_record_id, get_record_ident, get_record_params, Actor, GLOBAL_TYPES};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::log::truncate_utf16;
use crate::state::cfg;
use crate::util::*;
use serde_json::json;

/// Get-MetaCacheConfig
pub fn get_meta_cache_config() -> Value {
    get_meta_config().in_get("Cache").unwrap_or(Value::Null)
}

fn ttl_days() -> i64 {
    ps_long0(&get_meta_cache_config().in_get("TtlDays").unwrap_or_default())
}

/// Test-MetaCacheEnabled
pub fn test_meta_cache_enabled() -> bool {
    let m = get_meta_config();
    let c = m.in_get("Cache").unwrap_or(serde_json::Value::Null);
    ps_bool(&m.in_get("Enabled").unwrap_or_default()) && !c.is_null() && ps_bool(&c.in_get("Enabled").unwrap_or_default())
}

/// Clear-MetaCache: abgelaufene und überzählige Sätze ohne Exemplar entfernen, offene Änderungsvorschläge verfallen lassen
pub async fn clear_meta_cache(db: &mut Db) -> crate::error::ApiResult<u64> {
    let c = cfg_at(&cfg(), "Library.Metadata.Cache");
    let mut n = 0u64;
    if !c.is_null() {
        let ttl = ps_long0(&c.in_get("TtlDays").unwrap_or_default());
        if ttl > 0 {
            n += db.exec("DELETE FROM meta_records r WHERE r.tenant_id IS NULL AND r.fetched_at < now() - make_interval(days => @d) AND NOT EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id)", &crate::params! {"d" => (ttl * 2) as i32}).await?;
        }
        let max = ps_long0(&c.in_get("MaxEntries").unwrap_or_default());
        if max > 0 {
            n += db
                .exec(
                    "DELETE FROM meta_records WHERE id IN (\n    SELECT r.id FROM meta_records r WHERE r.tenant_id IS NULL AND NOT EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id)\n    ORDER BY coalesce(r.last_used_at, r.fetched_at) DESC OFFSET @max)",
                    &crate::params! {"max" => max as i32},
                )
                .await?;
        }
    }
    n += db.exec("DELETE FROM meta_records r WHERE r.tenant_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id)", &crate::params! {}).await?;
    let days = ps_long0(&crate::domain::records::get_review_config().in_get("ExpireDays").unwrap_or_default());
    if days > 0 {
        let e = db.exec("UPDATE meta_changes SET status = 'expired', decided_at = now(), decided_by = 'system' WHERE status = 'pending' AND proposed_at < now() - make_interval(days => @d)", &crate::params! {"d" => days as i32}).await?;
        if e > 0 {
            crate::log_info!("Katalogdaten: {e} offene Änderungsvorschläge abgelaufen.");
        }
    }
    Ok(n)
}

/// Get-MetaCacheKeys: ISBN immer als ISBN-13 ('isbn:978…'), ISSN mit Bindestrich, EAN als Ziffern.
/// Eine EAN, die eine ISBN-13 ist, zählt auch als ISBN. Ungültige Prüfziffern ergeben keinen Schlüssel.
pub fn get_meta_cache_keys(isbn: &str, issn: &str, ean: &str) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    let d = isbn_digits(isbn);
    let mut isbn13 = String::new();
    if d.chars().count() == 10 {
        isbn13 = to_isbn13(&d);
    } else if test_isbn13(&d) {
        isbn13 = d;
    }
    if !isbn13.is_empty() {
        keys.push(format!("isbn:{isbn13}"));
    }
    let e = rx(r"[^0-9]").replace_all(ean, "").to_string();
    if cmatch(&e, r"^[0-9]{8,14}$") {
        keys.push(format!("ean:{e}"));
        let k = format!("isbn:{e}");
        if test_isbn13(&e) && !keys.contains(&k) {
            keys.push(k);
        }
    }
    let s = issn_normal(issn);
    if !s.is_empty() {
        keys.push(format!("issn:{s}"));
    }
    keys
}

/// Get-MetaCacheQueryKeys: Schlüssel für eine Suchanfrage
pub fn get_meta_cache_query_keys(mode: &str, query: &str) -> Vec<String> {
    match mode.to_lowercase().as_str() {
        "isbn" => get_meta_cache_keys(query, "", ""),
        "issn" => get_meta_cache_keys("", query, ""),
        "ean" => get_meta_cache_keys("", "", query),
        _ => vec![],
    }
}

/// Spalten eines Katalogsatzes für die Treffer der Suche (r = meta_records, n_items = Zahl der Exemplare)
const SQL_RECORD_HIT: &str = "
r.id, r.item_type, r.title, r.creator, r.isbn, r.issn, r.ean, r.publisher, r.pub_year, r.edition, r.series, r.pages, r.language, r.subjects,
r.description, r.meta_source, r.cover_id, r.fetched_at, r.tenant_id,
(SELECT count(*) FROM items i WHERE i.meta_id = r.id) AS n_items,
(NOT EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id) AND r.tenant_id IS NULL AND @ttl > 0 AND r.fetched_at < now() - make_interval(days => @ttl)) AS stale
";

/// ConvertTo-RecordItem: Textfelder auf die Grenzen der Datenbank kürzen
pub fn to_record_item(record: &Obj, source: &str, default_type: &str) -> Obj {
    let mut ty = record.s("itemType");
    if ty.is_empty() {
        ty = default_type.to_string();
    }
    if ty.is_empty() {
        ty = "book".into();
    }
    let t = truncate_utf16(net_trim(&record.s("title")), 300).to_string();
    let nz = |k: &str, n: usize| -> Value { json!(null_if_empty(truncate_utf16(net_trim(&record.s(k)), n))) };
    let py = record.s("pubYear");
    let year = if cmatch(&py, r"^[0-9]{4}$") { Value::String(py) } else { Value::Null };
    let mut ean = rx(r"[^0-9]").replace_all(&record.s("ean"), "").to_string();
    if ean.len() > 20 {
        ean.clear();
    }
    let mut o = Obj::new();
    o.insert("itemType".into(), json!(ty));
    o.insert("title".into(), json!(t));
    o.insert("creator".into(), nz("creator", 200));
    o.insert("isbn".into(), nz("isbn", 30));
    o.insert("issn".into(), nz("issn", 20));
    o.insert("ean".into(), json!(null_if_empty(&ean)));
    o.insert("publisher".into(), nz("publisher", 200));
    o.insert("pubYear".into(), year);
    o.insert("edition".into(), nz("edition", 120));
    o.insert("series".into(), nz("series", 200));
    o.insert("pages".into(), nz("pages", 80));
    o.insert("language".into(), nz("language", 40));
    o.insert("subjects".into(), nz("subjects", 500));
    o.insert("description".into(), nz("description", 4000));
    o.insert("metaSource".into(), json!(null_if_empty(source)));
    o.insert("coverId".into(), Value::Null);
    o
}

/// Save-MetaCacheRecord: legt abgerufene Katalogdaten als gemeinsamen Satz ohne Exemplar an bzw. aktualisiert einen
/// vorhandenen Zwischenspeicher-Eintrag. Sätze, die Exemplare verwenden, bleiben unverändert.
pub async fn save_meta_cache_record(db: &mut Db, record: &Obj, source: &str, by: &str, default_type: &str) -> ApiResult<bool> {
    let item = to_record_item(record, source, default_type);
    let ty = item.s("itemType");
    if item.s("title").is_empty() || !GLOBAL_TYPES.iter().any(|g| ps_eq(g, &ty)) {
        return Ok(false);
    }
    let Some(ident) = get_record_ident(db, &item).await? else {
        return Ok(false);
    };
    let id = find_global_record_id(db, &ty, &ident).await?;
    let Some(id) = id else {
        add_meta_record(&Actor::system(by), db, "", &item, by, Some(ident)).await?;
        return Ok(true);
    };
    let mut p: crate::db::Params = get_record_params(&item).into_iter().filter(|(k, _)| k != "type" && k != "cover").collect();
    p.push(("id".into(), P::from(id)));
    p.push(("by".into(), P::from(by)));
    db.exec(
        "
UPDATE meta_records r SET title = @title, creator = @creator::text, isbn = @isbn::text, issn = @issn::text, ean = @ean::text, publisher = @publisher::text,
    pub_year = @pubyear::text, edition = @edition::text, series = @series::text, pages = @pages::text, language = @language::text,
    subjects = @subjects::text, description = @description::text, meta_source = @metasource::text,
    version = version + 1, fetched_at = now(), updated_at = now(), updated_by = @by
WHERE r.id = @id AND NOT EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id)
",
        &p,
    )
    .await?;
    Ok(true)
}

/// Eintrag der Katalogsatz-Suche (@{ Id; Record; Origin; FetchedAt; Stale; Copies })
#[derive(Clone, Debug)]
pub struct CacheEntry {
    pub id: i64,
    pub record: Obj,
    pub origin: String,
    pub fetched_at: Value,
    pub stale: bool,
    pub copies: i64,
}

/// ConvertFrom-RecordRows
pub fn from_record_rows(rows: &[Obj]) -> Vec<CacheEntry> {
    let mut out = Vec::new();
    for r in rows {
        let mut rec = Obj::new();
        for k in ["title", "creator", "isbn", "issn", "ean", "publisher", "pubYear", "edition", "series", "pages", "language", "subjects", "description"] {
            if let Some(v) = r.get(k) {
                if !v.is_null() && !ps_str(v).is_empty() {
                    rec.insert(k.to_string(), v.clone());
                }
            }
        }
        rec.insert("itemType".into(), json!(r.s("itemType")));
        if ps_bool(&r.v("metaSource")) {
            rec.insert("metaSource".into(), json!(r.s("metaSource")));
        }
        if !r.is_null("coverId") {
            rec.insert("coverId".into(), json!(r.i("coverId")));
        }
        let copies = r.i("nItems");
        out.push(CacheEntry { id: r.i("id"), record: rec, origin: if copies > 0 { "manual" } else { "remote" }.into(), fetched_at: r.v("fetchedAt"), stale: r.b("stale"), copies });
    }
    out
}

/// Find-MetaCache: Katalogsätze zu den Kennungen; vorhandene Bestandsdaten zuerst (nach Zahl der Exemplare), dann abgerufene
pub async fn find_meta_cache(db: &mut Db, tenant: &str, keys: &[String], max: i64) -> ApiResult<Vec<CacheEntry>> {
    if keys.is_empty() {
        return Ok(vec![]);
    }
    let rows = db
        .rows(
            &format!(
                "SELECT * FROM (SELECT {SQL_RECORD_HIT} FROM meta_records r\nWHERE r.cache_keys && @ckeys::text[] AND (r.tenant_id IS NULL OR r.tenant_id = @tenant)) x\nORDER BY (n_items > 0) DESC, n_items DESC, fetched_at DESC, id\nLIMIT @max"
            ),
            &params! {"ckeys" => keys.to_vec(), "tenant" => tenant, "max" => max as i32, "ttl" => ttl_days() as i32},
        )
        .await?;
    Ok(from_record_rows(&rows))
}

/// Search-MetaCache: Textsuche in den Katalogsätzen (Pseudo-Quelle „_cache“ der Katalogsuche)
pub async fn search_meta_cache(db: &mut Db, tenant: &str, query: &str, item_type: &str, max: i64) -> ApiResult<Vec<CacheEntry>> {
    let sc = get_search_clause("r.search_text", query, "q");
    if sc.sql.is_empty() {
        return Ok(vec![]);
    }
    let p = merge_params(&[&sc.params, &params! {"tenant" => tenant, "type" => item_type, "max" => max as i32, "ttl" => ttl_days() as i32}]);
    let rows = db
        .rows(
            &format!(
                "SELECT * FROM (SELECT {SQL_RECORD_HIT}, r.hits FROM meta_records r\nWHERE (r.tenant_id IS NULL OR r.tenant_id = @tenant) AND (@type = '' OR r.item_type = @type) {}) x\nORDER BY (n_items > 0) DESC, hits DESC, fetched_at DESC, id\nLIMIT @max",
                sc.sql
            ),
            &p,
        )
        .await?;
    Ok(from_record_rows(&rows))
}

/// Add-MetaCacheHits: zählt die Verwendung; Fehler dürfen die Suche nie verhindern
pub async fn add_meta_cache_hits(db: &mut Db, entries: &[CacheEntry]) {
    let ids: Vec<i64> = entries.iter().map(|e| e.id).collect();
    if ids.is_empty() {
        return;
    }
    if let Err(e) = db.exec("UPDATE meta_records SET hits = hits + 1, last_used_at = now() WHERE id = ANY(@ids)", &params! {"ids" => ids}).await {
        crate::log_warn!("Zwischenspeicher: Zähler nicht aktualisiert: {e}");
    }
}

/// ConvertTo-CachedRecord: Katalogsatz für die Antwort der Suche kennzeichnen
pub fn to_cached_record(e: &CacheEntry) -> Obj {
    let mut r = e.record.clone();
    r.insert("fromCache".into(), json!(true));
    r.insert("cacheOrigin".into(), json!(e.origin));
    r.insert("cachedAt".into(), e.fetched_at.clone());
    r.insert("cacheStale".into(), json!(e.stale));
    r.insert("recordId".into(), json!(e.id));
    r.insert("catalogCopies".into(), json!(e.copies));
    if !r.get("metaSource").map(ps_bool).unwrap_or(false) {
        r.insert("metaSource".into(), json!("cache"));
    }
    r
}

// ---------------------------------------------------------------------------
// API: Verwaltung der Katalogdaten (nur Schulträger-Administration)
// ---------------------------------------------------------------------------

pub async fn invoke_api_meta_cache_status(req: &mut Req) -> ApiResult<Reply> {
    let ttl = ttl_days();
    let rec = req
        .db
        .row(
            "
SELECT count(*) FILTER (WHERE r.tenant_id IS NULL) AS shared,
       count(*) FILTER (WHERE r.tenant_id IS NULL AND u.n > 0) AS shared_used,
       count(*) FILTER (WHERE r.tenant_id IS NULL AND u.n = 0) AS cache_only,
       count(*) FILTER (WHERE r.tenant_id IS NULL AND u.n = 0 AND @ttl > 0 AND r.fetched_at < now() - make_interval(days => @ttl)) AS expired,
       count(*) FILTER (WHERE r.tenant_id IS NOT NULL) AS private,
       coalesce(sum(r.hits) FILTER (WHERE r.tenant_id IS NULL), 0) AS hits,
       min(r.fetched_at) FILTER (WHERE r.tenant_id IS NULL AND u.n = 0) AS oldest
FROM meta_records r LEFT JOIN LATERAL (SELECT count(*) AS n FROM items i WHERE i.meta_id = r.id) u ON true
",
            &params! {"ttl" => ttl as i32},
        )
        .await?;
    let schools = req
        .db
        .rows(
            "
SELECT t.id AS tenant_id, t.short_name AS tenant_name,
       (SELECT count(*) FROM meta_records r WHERE r.tenant_id = t.id) AS private_records,
       (SELECT count(*) FROM items i WHERE i.tenant_id = t.id) AS items
FROM tenants t WHERE t.active ORDER BY t.short_name
",
            &params! {},
        )
        .await?;
    let pending = req.db.scalar_i64("SELECT count(*) FROM meta_changes WHERE status = 'pending'", &params! {}).await?;
    let img = req.db.row("SELECT count(*) AS total, count(*) FILTER (WHERE normalized) AS normalized, coalesce(sum(byte_size), 0) AS bytes FROM images", &params! {}).await?.unwrap_or_default();
    let spec = get_image_spec();
    let c = get_meta_cache_config();
    Ok(json!({
        "enabled": test_meta_cache_enabled(), "ttlDays": ttl, "maxEntries": ps_long0(&c.in_get("MaxEntries").unwrap_or_default()),
        "records": rec.map(Value::Object).unwrap_or(Value::Null), "schools": schools, "pendingChanges": pending,
        "images": { "total": img.i("total"), "normalized": img.i("normalized"), "bytes": img.i("bytes"), "width": spec.width, "height": spec.height }
    })
    .into())
}

pub async fn invoke_api_meta_cache_clear(req: &mut Req) -> ApiResult<Reply> {
    let kind = get_query_choice(req.q("kind").as_deref(), &["expired", "unused"]);
    if kind.is_empty() {
        stop_api!(400, "Bitte geben Sie an, was geleert werden soll (expired, unused).");
    }
    let ttl = ttl_days();
    let mut n = 0u64;
    match kind.as_str() {
        "expired" => {
            if ttl > 0 {
                n = req
                    .db
                    .exec("DELETE FROM meta_records r WHERE r.tenant_id IS NULL AND r.fetched_at < now() - make_interval(days => @d) AND NOT EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id)", &params! {"d" => ttl as i32})
                    .await?;
            }
        }
        _ => n = req.db.exec("DELETE FROM meta_records r WHERE r.tenant_id IS NULL AND NOT EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id)", &params! {}).await?,
    }
    crate::db::write_audit(req, "metacache.clear", &kind, Some(json!({ "deleted": n })), "").await?;
    Ok(json!({ "ok": true, "deleted": n }).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(get_meta_cache_keys("3-446-17645-4", "", ""), vec!["isbn:9783446176454"]);
        assert_eq!(get_meta_cache_keys("", "", "978-3446176454"), vec!["ean:9783446176454", "isbn:9783446176454"]);
        assert_eq!(get_meta_cache_keys("9783446176454", "0028-0836", "4006381333931"), vec!["isbn:9783446176454", "ean:4006381333931", "issn:0028-0836"]);
        assert!(get_meta_cache_keys("9783446176455", "", "123").is_empty());
        assert_eq!(get_meta_cache_query_keys("issn", "00280836"), vec!["issn:0028-0836"]);
    }
}
