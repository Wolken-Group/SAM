//! API: Katalogdaten-Abfrage (SRU/Z39.50/Open Library/Google Books), Bilder/Cover, Cover-Hintergrundlauf (Api.Meta.ps1).
//! Nur für Lehrkräfte und Schulträger-Administration (Katalogisierung); Bilder dürfen alle angemeldeten Benutzer sehen.

use crate::api::public::get_scope_params;
use crate::db::{merge_params, write_audit};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::meta::cache::*;
use crate::meta::covers::{assert_valid_image, find_cover, save_image, ImageInfo};
use crate::meta::http_client::assert_meta_rate;
use crate::meta::open::search_meta_all;
use crate::meta::sru::search_meta_source;
use crate::meta::*;
use crate::util::*;
use base64::Engine;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

fn meta_enabled() -> bool {
    ps_bool(&get_meta_config().in_get("Enabled").unwrap_or_default())
}

fn covers_enabled() -> bool {
    meta_enabled() && ps_bool(&get_meta_config().in_get("Covers").unwrap_or_default().in_get("Enabled").unwrap_or_default())
}

/// GET /api/meta/sources
pub async fn invoke_api_meta_sources(_req: &mut Req) -> ApiResult<Reply> {
    let on = meta_enabled();
    let mut list: Vec<Value> = Vec::new();
    if on {
        let sources = get_meta_sources();
        // Sammelsuche: befragt alle passenden Quellen und führt die Treffer zusammen; steht vorn, sobald es mehr als eine Quelle gibt
        if sources.len() > 1 {
            list.push(json!({ "id": "_all", "label": "Alle Quellen (zusammengeführt)", "protocol": "Sammelsuche", "types": [] }));
        }
        for s in &sources {
            let types = match s.in_get("Types") {
                None | Some(Value::Null) => vec![],
                Some(v) => as_list(&v),
            };
            list.push(json!({ "id": src_s(s, "Id"), "label": src_s(s, "Label"), "protocol": src_s(s, "Protocol"), "types": types }));
        }
    }
    let cache_on = test_meta_cache_enabled();
    if cache_on {
        // Pseudo-Quelle: durchsucht bereits abgerufene und erfasste Daten (ohne Netzzugriff)
        list.push(json!({ "id": "_cache", "label": "Zwischenspeicher (gespeicherte Daten)", "protocol": "Cache", "types": [] }));
    }
    Ok(json!({ "enabled": on, "sources": list, "cacheEnabled": cache_on, "coversEnabled": covers_enabled(), "imagesEnabled": image_search::test_image_search_enabled() }).into())
}

/// Add-OwnedCounts: wie viele Exemplare mit diesen Kennungen besitzt die eigene Schule bereits?
/// (ISBN-10 und ISBN-13 gleichgesetzt; bei mehreren Kennungen eines Treffers gilt der höchste Wert)
async fn add_owned_counts(req: &mut Req, records: &mut [Obj]) -> ApiResult<()> {
    let mut keys_by_record: Vec<Vec<String>> = Vec::new();
    let mut all: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for r in records.iter() {
        let k = get_meta_cache_keys(&r.s("isbn"), &r.s("issn"), &r.s("ean"));
        for x in &k {
            if seen.insert(x.clone()) {
                all.push(x.clone());
            }
        }
        keys_by_record.push(k);
    }
    let mut counts: HashMap<String, i64> = HashMap::new();
    if !all.is_empty() {
        let scope = get_scope_params(req, "", false);
        let p = merge_params(&[&scope.params(), &params! {"ckeys" => all}]);
        let rows = req
            .db
            .rows(
                "
SELECT k.key, count(*) AS n
FROM items i
JOIN meta_records r ON r.id = i.meta_id
CROSS JOIN LATERAL unnest(r.cache_keys) AS k(key)
WHERE (@scopeAll OR i.tenant_id = @scopeTenant) AND i.status <> 'retired' AND r.cache_keys && @ckeys::text[] AND k.key = ANY(@ckeys::text[])
GROUP BY k.key
",
                &p,
            )
            .await?;
        for x in rows {
            counts.insert(x.s("key").to_lowercase(), x.i("n"));
        }
    }
    for (i, r) in records.iter_mut().enumerate() {
        let mut n = 0;
        for k in &keys_by_record[i] {
            if let Some(c) = counts.get(&k.to_lowercase()) {
                if *c > n {
                    n = *c;
                }
            }
        }
        r.insert("owned".into(), json!(n));
    }
    Ok(())
}

async fn cached_reply(req: &mut Req, entries: &[CacheEntry]) -> ApiResult<Vec<Obj>> {
    add_meta_cache_hits(&mut req.db, entries).await;
    let mut recs: Vec<Obj> = entries.iter().map(to_cached_record).collect();
    add_owned_counts(req, &mut recs).await?;
    Ok(recs)
}

/// POST /api/meta/search
pub async fn invoke_api_meta_search(req: &mut Req) -> ApiResult<Reply> {
    if !meta_enabled() {
        stop_api!(409, "Die Katalogdaten-Abfrage ist nicht aktiviert.");
    }
    let input = req.body().await?;
    let src_id = get_in_str(&input, "source", 40, true, "Quelle")?;
    let item_type = get_in_str(&input, "itemType", 20, false, "Grundart")?;
    if !item_type.is_empty() && !ps_in(&item_type, &["book", "magazine", "cd"]) {
        stop_api!(400, "Katalogdaten gibt es nur für Bücher, Zeitschriften und CDs.");
    }
    let mut mode = get_in_str(&input, "mode", 10, false, "Suchart")?;
    if mode.is_empty() {
        mode = "auto".into();
    }
    if !ps_in(&mode, &["auto", "isbn", "issn", "ean", "title", "any"]) {
        stop_api!(400, "Ungültige Suchart.");
    }
    let query = get_in_str(&input, "query", 200, true, "Suchbegriff")?;
    let author = get_in_str(&input, "author", 100, false, "Autor")?;
    let refresh = get_in_bool(&input, "refresh");
    if crate::log::len_utf16(net_trim(&query)) < 2 {
        stop_api!(400, "Bitte geben Sie mindestens zwei Zeichen ein.");
    }
    let cache_on = test_meta_cache_enabled();
    let cache_tenant = get_scope_params(req, "", false).tenant;

    // Pseudo-Quelle: nur der Zwischenspeicher (Textsuche)
    if ps_eq(&src_id, "_cache") {
        if !cache_on {
            stop_api!(409, "Der Zwischenspeicher ist nicht aktiviert.");
        }
        // Eine ISBN/ISSN/EAN wird über die Kennungen gefunden (egal ob mit oder ohne Bindestriche), alles andere als Text
        let mut c_mode = resolve_meta_mode(&mode, &query);
        let c_keys = get_meta_cache_query_keys(&c_mode, &query);
        let entries = if !c_keys.is_empty() {
            find_meta_cache(&mut req.db, &cache_tenant, &c_keys, 10).await?
        } else {
            c_mode = "any".into();
            search_meta_cache(&mut req.db, &cache_tenant, &query, &item_type, 20).await?
        };
        let recs = cached_reply(req, &entries).await?;
        return Ok(json!({ "source": "_cache", "mode": c_mode, "total": recs.len(), "records": recs, "cache": { "hit": !recs.is_empty(), "only": true } }).into());
    }

    let is_all = ps_eq(&src_id, "_all");
    let mut src = Value::Null;
    if is_all {
        if get_meta_sources().is_empty() {
            stop_api!(404, "Es ist keine Katalogquelle eingerichtet.");
        }
    } else {
        match get_meta_source(&src_id) {
            Some(s) => src = s,
            None => stop_api!(404, "Die Katalogquelle ist nicht vorhanden oder deaktiviert."),
        }
    }
    let resolved = resolve_meta_mode(&mode, &query);

    // 1. Zwischenspeicher: bei ISBN/ISSN/EAN zuerst nachsehen (außer „erneut abrufen“)
    let keys = if cache_on { get_meta_cache_query_keys(&resolved, &query) } else { vec![] };
    let mut stale: Option<Vec<CacheEntry>> = None;
    if !keys.is_empty() {
        let hits = find_meta_cache(&mut req.db, &cache_tenant, &keys, 5).await?;
        let (old, fresh): (Vec<CacheEntry>, Vec<CacheEntry>) = hits.into_iter().partition(|h| h.stale);
        if !fresh.is_empty() && !refresh {
            let recs = cached_reply(req, &fresh).await?;
            return Ok(json!({ "source": src_id, "mode": resolved, "total": recs.len(), "records": recs, "cache": { "hit": true, "refreshable": true } }).into());
        }
        if !old.is_empty() && ps_bool(&get_meta_cache_config().in_get("ServeStale").unwrap_or_default()) {
            stale = Some(old);
        } else if !fresh.is_empty() && refresh {
            stale = Some(fresh);
        }
    }

    // 2. Katalog befragen
    assert_meta_rate(&req.sam())?;
    let res = if is_all {
        search_meta_all(&item_type, &resolved, &query, &author).await.map(|r| (r.total, r.records, Some(r.warnings)))
    } else {
        search_meta_source(&src, &item_type, &resolved, &query, &author).await.map(|r| (r.total, r.records, None))
    };
    let (total, mut records, warnings) = match res {
        Ok(r) => r,
        Err(e) if e.is_api() => return Err(e),
        Err(e) => {
            crate::log_warn!("Katalogabfrage {src_id} fehlgeschlagen: {e}");
            if let Some(stale) = stale {
                // Notlösung: der Katalog antwortet nicht, aber es gibt (ältere) gespeicherte Daten
                let recs = cached_reply(req, &stale).await?;
                let msg = format!("Der Katalog ist gerade nicht erreichbar. Angezeigt werden gespeicherte Daten: {}", limit_text(&e.to_string(), 160));
                return Ok(json!({ "source": src_id, "mode": resolved, "total": recs.len(), "records": recs, "cache": { "hit": true, "offline": true, "refreshable": true, "message": msg } }).into());
            }
            stop_api!(502, limit_text(&e.to_string(), 300));
        }
    };

    // 3. Treffer im Zwischenspeicher ablegen (Fehler dürfen die Suche nicht verhindern)
    let mut stored = 0;
    if cache_on {
        let sam = req.sam();
        for r in &records {
            let save_src = if is_all { r.s("metaSource") } else { src_id.clone() };
            match save_meta_cache_record(&mut req.db, r, &save_src, &sam, &item_type).await {
                Ok(true) => stored += 1,
                Ok(false) => {}
                Err(e) => crate::log_warn!("Zwischenspeicher: Eintrag nicht gespeichert: {e}"),
            }
        }
    }
    add_owned_counts(req, &mut records).await?;
    let mut out = json!({ "source": src_id, "mode": resolved, "total": total, "records": records, "cache": { "hit": false, "stored": stored, "refreshed": refresh } });
    if let Some(w) = warnings {
        out["warnings"] = json!(w);
    }
    Ok(out.into())
}

/// POST /api/meta/cover
pub async fn invoke_api_meta_cover(req: &mut Req) -> ApiResult<Reply> {
    if !covers_enabled() {
        stop_api!(409, "Die Cover-Suche ist nicht aktiviert.");
    }
    let input = req.body().await?;
    let ty = get_in_str(&input, "itemType", 20, false, "Grundart")?;
    if !ty.is_empty() && !ps_in(&ty, &["book", "magazine", "cd"]) {
        stop_api!(400, "Cover werden nur für Bücher, Zeitschriften und CDs automatisch gesucht. Für andere Medien bitte ein Bild hochladen.");
    }
    let isbn = get_in_str(&input, "isbn", 30, false, "ISBN")?;
    let ean = get_in_str(&input, "ean", 30, false, "EAN")?;
    let title = get_in_str(&input, "title", 300, false, "Titel")?;
    let creator = get_in_str(&input, "creator", 200, false, "Autor")?;
    let text = get_in_bool(&input, "textSearch");
    if isbn.is_empty() && ean.is_empty() && !(text && !title.is_empty()) {
        stop_api!(400, "Für die Cover-Suche werden ISBN oder EAN (oder Titel mit Textsuche) benötigt.");
    }
    assert_meta_rate(&req.sam())?;
    let img = match find_cover(&ty, &isbn, &ean, &title, &creator, text, 8000).await {
        Ok(i) => i,
        Err(e) if e.is_api() => return Err(e),
        Err(e) => stop_api!(502, limit_text(&e.to_string(), 300)),
    };
    let Some(img) = img else {
        return Ok(json!({ "found": false }).into());
    };
    // Das Bild wird NICHT gespeichert: die Oberfläche bringt es auf die Standardgröße und lädt es dann hoch (POST /api/images).
    Ok(json!({ "found": true, "data": base64::engine::general_purpose::STANDARD.encode(&img.bytes), "type": img.ty, "source": img.source }).into())
}

// ---------------------------------------------------------------------------
// Bilder ausliefern / hochladen
// ---------------------------------------------------------------------------

/// GET /api/images/<id>: Lehrkräfte sehen jedes Bild, alle anderen nur Bilder von sichtbaren Medien ihres Bereichs
pub async fn invoke_api_image_get(req: &mut Req) -> ApiResult<Reply> {
    let id = parse_net_int(&req.p("id")).unwrap_or(0);
    let staff = crate::auth::permissions::test_permission(req, "items.view").await?;
    let cross = crate::config::cfg_b(&crate::state::cfg(), "Library.CrossTenantCatalog");
    let scope = get_scope_params(req, "", cross);
    let p = merge_params(&[&scope.params(), &params! {"id" => id, "staff" => staff}]);
    let guest_sql = crate::auth::guest::get_guest_item_sql(req, "it");
    let meta = req
        .db
        .row(
            &format!(
                "
SELECT m.sha256, m.content_type FROM images m
WHERE m.id = @id AND (@staff OR EXISTS (SELECT 1 FROM items it JOIN meta_records mr ON mr.id = it.meta_id WHERE mr.cover_id = m.id AND it.status = 'active' AND (@scopeAll OR it.tenant_id = @scopeTenant)
{guest_sql}))"
            ),
            &p,
        )
        .await?;
    let Some(meta) = meta else {
        stop_api!(404, "Bild nicht gefunden.");
    };
    let etag = format!("\"{}\"", meta.s("sha256"));
    let headers = vec![("ETag".to_string(), etag.clone()), ("Cache-Control".to_string(), "private, max-age=31536000, immutable".to_string())];
    let inm = req.header("If-None-Match");
    if !inm.is_empty() && net_trim(&inm) == etag {
        return Ok(Reply::Raw { status: 304, content_type: meta.s("contentType"), bytes: vec![], headers });
    }
    let data = req.db.scalar("SELECT data FROM images WHERE id = @id", &params! {"id" => id}).await?;
    let crate::db::Cell::Bytes(bytes) = data else {
        stop_api!(404, "Bild nicht gefunden.");
    };
    Ok(Reply::raw_h(&meta.s("contentType"), bytes, headers))
}

/// Read-Base64Field: Feld „data“ (Base64 oder data-URL) als Bytes; 400, wenn es fehlt oder nicht lesbar ist
pub fn read_base64_field(input: &Obj, key: &str) -> ApiResult<Vec<u8>> {
    let mut b64 = match input.in_get(key) {
        None | Some(Value::Null) => String::new(),
        Some(v) => ps_str(&v),
    };
    if let Some(m) = rx(r"^data:[a-z/+.-]+;base64,").find(&b64) {
        b64 = b64[m.end()..].to_string();
    }
    if b64.is_empty() {
        stop_api!(400, "Es wurde kein Bild übermittelt.");
    }
    // [Convert]::FromBase64String überspringt Leerraum
    let clean: String = b64.chars().filter(|c| !matches!(c, ' ' | '\t' | '\r' | '\n')).collect();
    match base64::engine::general_purpose::STANDARD.decode(clean.as_bytes()) {
        Ok(b) => Ok(b),
        Err(_) => stop_api!(400, "Das Bild ist nicht lesbar."),
    }
}

/// Read-StandardImage: Bild aus dem Anfragetext, geprüft auf die Standardgröße
fn read_standard_image(input: &Obj) -> ApiResult<(Vec<u8>, ImageInfo)> {
    let bytes = read_base64_field(input, "data")?;
    let info = assert_valid_image(&bytes, 40, 2097152)?;
    let spec = get_image_spec();
    if info.width != spec.width || info.height != spec.height {
        stop_api!(
            422,
            format!(
                "Das Bild muss genau {} × {} Pixel groß sein (ist {} × {}). Die Oberfläche passt Bilder normalerweise automatisch an – bitte laden Sie die Seite neu.",
                spec.width, spec.height, info.width, info.height
            )
        );
    }
    Ok((bytes, info))
}

/// POST /api/images
pub async fn invoke_api_image_upload(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body_max(3145728).await?;
    let (bytes, info) = read_standard_image(&input)?;
    let mut source = "upload".to_string();
    let given = get_in_str(&input, "source", 120, false, "Herkunft")?;
    if !given.is_empty() && cmatch(&given, r"^[A-Za-z0-9:._/-]{1,120}$") {
        source = given;
    }
    let sam = req.sam();
    let id = save_image(&mut req.db, &bytes, info.ty, &source, &sam, true).await?;
    write_audit(req, "image.upload", &id.to_string(), Some(json!({ "bytes": bytes.len(), "type": info.ty, "source": source })), "").await?;
    Ok(json!({ "ok": true, "imageId": id, "width": info.width, "height": info.height }).into())
}

/// GET /api/images/normalize: Bilder, die noch nicht die Standardgröße haben (Schulträger)
pub async fn invoke_api_image_normalize_list(req: &mut Req) -> ApiResult<Reply> {
    let mut limit = 50i64;
    let ql = req.qs("limit");
    if imatch(&ql, r"^\d{1,3}$") {
        limit = parse_net_int(&ql).unwrap_or(0).clamp(1, 200);
    }
    let spec = get_image_spec();
    let sum = req.db.row("SELECT count(*) AS total, count(*) FILTER (WHERE NOT normalized) AS todo FROM images", &params! {}).await?.unwrap_or_default();
    let rows = req
        .db
        .rows("SELECT m.id FROM images m WHERE NOT m.normalized AND EXISTS (SELECT 1 FROM meta_records r WHERE r.cover_id = m.id) ORDER BY m.id LIMIT @n", &params! {"n" => limit as i32})
        .await?;
    let ids: Vec<i64> = rows.iter().map(|r| r.i("id")).collect();
    Ok(json!({ "width": spec.width, "height": spec.height, "quality": spec.quality, "total": sum.i("total"), "todo": sum.i("todo"), "ids": ids }).into())
}

/// POST /api/images/<id>/normalize: das umgerechnete Bild bekommt eine neue ID; die Katalogsätze werden umgehängt
pub async fn invoke_api_image_normalize(req: &mut Req) -> ApiResult<Reply> {
    let old = parse_net_int(&req.p("id")).unwrap_or(0);
    let input = req.body_max(3145728).await?;
    let (bytes, info) = read_standard_image(&input)?;
    let sam = req.sam();
    let r = tx!(req.db, {
        let Some(old_row) = req.db.row("SELECT source, created_by FROM images WHERE id = @id FOR UPDATE", &params! {"id" => old}).await? else {
            stop_api!(404, "Bild nicht gefunden.");
        };
        // Herkunft bleibt erhalten (Cover-Dienst, Hochladen …); „Cover erneuern“ ersetzt nur Bilder aus Cover-Diensten. Ältere Bilder tragen „normalized“.
        let (src, by) = if old_row.s("source").is_empty() { ("normalized".to_string(), sam.clone()) } else { (old_row.s("source"), old_row.s("createdBy")) };
        let by = if by.is_empty() { sam.clone() } else { by };
        let new = save_image(&mut req.db, &bytes, info.ty, &src, &by, true).await?;
        if new == old {
            req.db.exec("UPDATE images SET normalized = true WHERE id = @id", &params! {"id" => old}).await?;
            return Ok(json!({ "ok": true, "imageId": old, "replaced": false }));
        }
        let n = req.db.exec("UPDATE meta_records SET cover_id = @n, version = version + 1, updated_at = now() WHERE cover_id = @o", &params! {"n" => new, "o" => old}).await?;
        req.db
            .exec(
                "UPDATE meta_changes SET changes = jsonb_set(changes, '{coverId,new}', to_jsonb(@n::bigint)) WHERE status = 'pending' AND changes->'coverId'->>'new' = @os",
                &params! {"n" => new, "os" => old.to_string()},
            )
            .await?;
        req.db.exec("DELETE FROM images WHERE id = @o", &params! {"o" => old}).await?;
        write_audit(req, "image.normalize", &old.to_string(), Some(json!({ "newId": new, "records": n })), "").await?;
        Ok(json!({ "ok": true, "imageId": new, "replaced": true, "records": n }))
    });
    Ok(r.into())
}

// ---------------------------------------------------------------------------
// Cover-Hintergrundlauf (Cover für vorhandene Medien mit ISBN/EAN nachladen, gedrosselt)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CoverState {
    pub running: bool,
    pub started: Option<String>,
    pub ended: Option<String>,
    pub ok: Option<bool>,
    pub total: i64,
    pub done: i64,
    pub found: i64,
    pub failed: i64,
    pub message: String,
}

pub static COVER_STATE: LazyLock<Mutex<CoverState>> =
    LazyLock::new(|| Mutex::new(CoverState { running: false, started: None, ended: None, ok: None, total: 0, done: 0, found: 0, failed: 0, message: "Noch kein Cover-Lauf ausgeführt.".into() }));

/// Neu abgerufene Bilder müssen mindestens so breit sein, sonst lohnt das Ersetzen nicht (die früheren Abrufe waren 128 bis 180 Pixel breit)
const REFRESH_MIN_WIDTH: i64 = 300;

/// Bilder, die vor diesem Zeitpunkt abgerufen wurden, stammen aus der Zeit der kleinen Quellgrößen und werden auch innerhalb der 30 Tage erneut geprüft
const REFRESH_NOT_BEFORE: &str = "2026-12-10T00:00:00+00";

/// Titel, deren vorhandenes Titelbild beim Erneuern ersetzt werden darf: von Cover-Diensten abgerufen (auch wenn es später auf die Standardgröße
/// umgerechnet wurde) und nicht von Hand hochgeladen oder über die Bildersuche gewählt. Ohne offene Änderungsvorschläge.
const SQL_COVER_REFRESH: &str = "
SELECT r.id AS record_id, r.item_type, r.title, r.creator, r.isbn, r.ean, r.cover_id
FROM meta_records r
JOIN images m ON m.id = r.cover_id
WHERE r.item_type IN ('book', 'cd')
  AND (coalesce(r.isbn, '') <> '' OR coalesce(r.ean, '') <> '')
  AND (m.created_by IN ('cover-job', 'cover-refresh') OR m.source = 'normalized')
  AND m.source IN ('openlibrary', 'googlebooks', 'musicbrainz', 'template', 'normalized')
  AND (r.cover_checked_at IS NULL OR r.cover_checked_at < now() - interval '30 days' OR r.cover_checked_at < @notBefore::timestamptz)
  AND NOT EXISTS (SELECT 1 FROM meta_changes c WHERE c.record_id = r.id AND c.status = 'pending')
  AND EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id AND i.status = 'active' AND (@scopeAll OR i.tenant_id = @scopeTenant))
ORDER BY r.cover_checked_at NULLS FIRST, r.id
LIMIT @max
";

/// Cover erneuern: Für Titel mit einem von Cover-Diensten abgerufenen Titelbild wird das Bild erneut abgerufen und ersetzt, wenn es breit genug ist
async fn cover_refresh_inner(scope_all: bool, scope_tenant: &str) -> ApiResult<()> {
    let mut db = crate::state::db().await?;
    let max = ps_long0(&get_meta_config().in_get("Covers").unwrap_or_default().in_get("JobMaxPerRun").unwrap_or_default());
    let rows = db
        .rows(SQL_COVER_REFRESH, &params! {"scopeAll" => scope_all, "scopeTenant" => scope_tenant, "max" => max as i32, "notBefore" => REFRESH_NOT_BEFORE})
        .await?;
    COVER_STATE.lock().total = rows.len() as i64;
    let mut consecutive = 0;
    let mut kept = 0i64;
    for r in &rows {
        let one: ApiResult<()> = async {
            let img = find_cover(&r.s("itemType"), &r.s("isbn"), &r.s("ean"), &r.s("title"), &r.s("creator"), false, 600000).await?;
            let mut replaced = false;
            if let Some(img) = img.filter(|i| i.width >= REFRESH_MIN_WIDTH) {
                let id = save_image(&mut db, &img.bytes, img.ty, &img.source, "cover-refresh", false).await?;
                if id != r.i("coverId") {
                    let n = db
                        .exec(
                            "UPDATE meta_records SET cover_id = @id, cover_checked_at = now(), version = version + 1, updated_at = now(), updated_by = 'cover-refresh' WHERE id = @r AND cover_id = @old",
                            &params! {"id" => id, "r" => r.i("recordId"), "old" => r.i("coverId")},
                        )
                        .await?;
                    replaced = n > 0;
                }
            }
            if replaced {
                COVER_STATE.lock().found += 1;
            } else {
                kept += 1;
                db.exec("UPDATE meta_records SET cover_checked_at = now() WHERE id = @r", &params! {"r" => r.i("recordId")}).await?;
            }
            Ok(())
        }
        .await;
        match one {
            Ok(()) => consecutive = 0,
            Err(e) => {
                COVER_STATE.lock().failed += 1;
                consecutive += 1;
                crate::log_warn!("Cover erneuern: {e}");
                if consecutive >= 5 {
                    crate::throw!("Die Cover-Dienste sind nicht erreichbar – der Lauf wurde abgebrochen.");
                }
            }
        }
        COVER_STATE.lock().done += 1;
    }
    let mut st = COVER_STATE.lock();
    st.ok = Some(true);
    st.message = format!("{} Titel geprüft, {} Cover ersetzt, {} unverändert (kein größeres Bild gefunden).", st.done, st.found, kept);
    if rows.len() as i64 >= max {
        st.message.push_str(" Es gibt noch weitere Titel – der Lauf kann erneut gestartet werden.");
    }
    Ok(())
}

async fn cover_job_inner(scope_all: bool, scope_tenant: &str) -> ApiResult<()> {
    let mut db = crate::state::db().await?;
    let max = ps_long0(&get_meta_config().in_get("Covers").unwrap_or_default().in_get("JobMaxPerRun").unwrap_or_default());
    // Katalogsätze (nicht Exemplare): ein Satz = ein Werk; es zählen nur Sätze, deren Exemplare im Bestand sind
    let rows = db
        .rows(
            "
SELECT r.id AS record_id, r.item_type, r.title, r.creator, r.isbn, r.ean
FROM meta_records r
WHERE r.cover_id IS NULL AND r.item_type IN ('book', 'cd')
  AND (coalesce(r.isbn, '') <> '' OR coalesce(r.ean, '') <> '')
  AND (r.cover_checked_at IS NULL OR r.cover_checked_at < now() - interval '30 days')
  AND EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id AND i.status = 'active' AND (@scopeAll OR i.tenant_id = @scopeTenant))
ORDER BY r.cover_checked_at NULLS FIRST, r.id
LIMIT @max
",
            &params! {"scopeAll" => scope_all, "scopeTenant" => scope_tenant, "max" => max as i32},
        )
        .await?;
    COVER_STATE.lock().total = rows.len() as i64;
    let mut consecutive = 0;
    for r in &rows {
        let one: ApiResult<()> = async {
            let img = find_cover(&r.s("itemType"), &r.s("isbn"), &r.s("ean"), &r.s("title"), &r.s("creator"), false, 600000).await?;
            if let Some(img) = img {
                let id = save_image(&mut db, &img.bytes, img.ty, &img.source, "cover-job", false).await?;
                db.exec(
                    "UPDATE meta_records SET cover_id = @id, cover_checked_at = now(), version = version + 1, updated_at = now(), updated_by = 'cover-job' WHERE id = @r AND cover_id IS NULL",
                    &params! {"id" => id, "r" => r.i("recordId")},
                )
                .await?;
                COVER_STATE.lock().found += 1;
            } else {
                db.exec("UPDATE meta_records SET cover_checked_at = now() WHERE id = @r AND cover_id IS NULL", &params! {"r" => r.i("recordId")}).await?;
            }
            Ok(())
        }
        .await;
        match one {
            Ok(()) => consecutive = 0,
            Err(e) => {
                COVER_STATE.lock().failed += 1;
                consecutive += 1;
                crate::log_warn!("Cover-Lauf: {e}");
                if consecutive >= 5 {
                    crate::throw!("Die Cover-Dienste sind nicht erreichbar – der Lauf wurde abgebrochen.");
                }
            }
        }
        COVER_STATE.lock().done += 1;
    }
    let mut st = COVER_STATE.lock();
    st.ok = Some(true);
    st.message = format!("{} Werke geprüft, {} Cover gefunden.", st.done, st.found);
    if rows.len() as i64 >= max {
        st.message.push_str(" Es gibt noch weitere Medien ohne Cover – der Lauf kann erneut gestartet werden.");
    }
    Ok(())
}

/// Invoke-CoverJob
async fn cover_job(scope_all: bool, scope_tenant: String, refresh: bool) {
    let r = if refresh { cover_refresh_inner(scope_all, &scope_tenant).await } else { cover_job_inner(scope_all, &scope_tenant).await };
    let mut st = COVER_STATE.lock();
    if let Err(e) = r {
        st.ok = Some(false);
        st.message = e.to_string();
        crate::log_error!("Cover-Lauf fehlgeschlagen: {e}");
    }
    st.ended = Some(iso_utc(&chrono::Utc::now()));
    st.running = false;
}

/// Start-CoverJobAsync
pub fn start_cover_job_async(scope_all: bool, scope_tenant: &str, refresh: bool) -> bool {
    {
        let mut st = COVER_STATE.lock();
        if st.running {
            return false;
        }
        st.running = true;
        st.started = Some(iso_utc(&chrono::Utc::now()));
        st.ended = None;
        st.ok = None;
        st.total = 0;
        st.done = 0;
        st.found = 0;
        st.failed = 0;
        st.message = if refresh { "erneuert Cover …".into() } else { "läuft …".into() };
    }
    tokio::spawn(cover_job(scope_all, scope_tenant.to_string(), refresh));
    true
}

/// GET /api/covers/job
pub async fn invoke_api_cover_job_status(_req: &mut Req) -> ApiResult<Reply> {
    let st = COVER_STATE.lock().clone();
    Ok(json!({
        "running": st.running, "started": st.started, "ended": st.ended, "ok": st.ok,
        "total": st.total, "done": st.done, "found": st.found, "failed": st.failed, "message": st.message
    })
    .into())
}

/// POST /api/covers/job
pub async fn invoke_api_cover_job_start(req: &mut Req) -> ApiResult<Reply> {
    if !covers_enabled() {
        stop_api!(409, "Die Cover-Suche ist nicht aktiviert.");
    }
    let input = req.body().await?;
    // Vorhandene Titelbilder neu abrufen und ersetzen: nur die Schulträger-Administration (gemeinsame Katalogsätze, gilt für alle Schulen)
    let refresh = get_in_bool(&input, "refresh");
    if refresh && req.role() != "admin" {
        stop_api!(403, "Vorhandene Titelbilder darf nur die Schulträger-Administration neu abrufen.");
    }
    let scope = get_scope_params(req, "", false);
    if !start_cover_job_async(scope.all, &scope.tenant, refresh) {
        stop_api!(409, "Es läuft bereits ein Cover-Lauf.");
    }
    write_audit(req, "covers.job.start", "", Some(json!({ "all": scope.all, "refresh": refresh })), &scope.tenant).await?;
    Ok(json!({ "ok": true }).into())
}

