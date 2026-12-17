//! Bilder (Meta.ps1 §5) und Reiter „Titelbilder“ des Metadaten-Managers (MetaCovers.ps1).
//! Bildformate werden nur anhand der Dateikopf-Bytes erkannt (Typ und Abmessungen); SVG und andere aktive Formate werden nicht akzeptiert.

use super::http_client::{escape_data_string, get_json_from_url, http_get, parse_url, url_host, HttpGetOpts};
use super::*;
use crate::api::public::get_scope_params;
use crate::db::{merge_params, write_audit, Db, P};
use crate::domain::records::{get_record_row, update_record_fields, Actor, Changes, GLOBAL_TYPES};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq)]
pub struct ImageInfo {
    pub ty: &'static str,
    pub width: i64,
    pub height: i64,
}

/// Get-ImageInfo: Bildformat anhand der Kopf-Bytes, None bei ungültigen Daten
pub fn get_image_info(b: &[u8]) -> Option<ImageInfo> {
    if b.len() < 24 {
        return None;
    }
    let u = |i: usize| b[i] as i64;
    // PNG
    if b[..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] {
        let w = (((u(16) << 24) | (u(17) << 16) | (u(18) << 8) | u(19)) as u32 as i32) as i64;
        let h = (((u(20) << 24) | (u(21) << 16) | (u(22) << 8) | u(23)) as u32 as i32) as i64;
        return Some(ImageInfo { ty: "image/png", width: w, height: h });
    }
    // GIF
    if b[0] == 0x47 && b[1] == 0x49 && b[2] == 0x46 && b[3] == 0x38 && (b[4] == 0x37 || b[4] == 0x39) && b[5] == 0x61 {
        return Some(ImageInfo { ty: "image/gif", width: u(6) + (u(7) << 8), height: u(8) + (u(9) << 8) });
    }
    // WebP (RIFF....WEBP)
    if &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        let fmt = &b[12..16];
        let (w, h);
        if fmt == b"VP8X" && b.len() >= 30 {
            w = 1 + (u(24) + (u(25) << 8) + (u(26) << 16));
            h = 1 + (u(27) + (u(28) << 8) + (u(29) << 16));
        } else if fmt == b"VP8 " && b.len() >= 30 {
            w = (u(26) + (u(27) << 8)) & 0x3FFF;
            h = (u(28) + (u(29) << 8)) & 0x3FFF;
        } else if fmt == b"VP8L" && b.len() >= 25 {
            let v = ((u(21) + (u(22) << 8) + (u(23) << 16) + (u(24) << 24)) as u32 as i32) as i64;
            w = 1 + (v & 0x3FFF);
            h = 1 + ((v >> 14) & 0x3FFF);
        } else {
            return None;
        }
        return Some(ImageInfo { ty: "image/webp", width: w, height: h });
    }
    // JPEG: Marker durchlaufen bis zu einem SOF-Segment
    if b[0] == 0xFF && b[1] == 0xD8 && b[2] == 0xFF {
        let mut i: i64 = 2;
        while i + 9 < b.len() as i64 {
            let iu = i as usize;
            if b[iu] != 0xFF {
                i += 1;
                continue;
            }
            let m = b[iu + 1];
            if m == 0xFF {
                i += 1;
                continue;
            }
            if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
                i += 2;
                continue;
            }
            let seg = (u(iu + 2) << 8) + u(iu + 3);
            if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
                let h = (u(iu + 5) << 8) + u(iu + 6);
                let w = (u(iu + 7) << 8) + u(iu + 8);
                return Some(ImageInfo { ty: "image/jpeg", width: w, height: h });
            }
            i += 2 + seg;
        }
        return None;
    }
    None
}

/// `[Math]::Round(x, 1)` (Banker's Rounding) als Text wie PowerShell
fn round1(x: f64) -> String {
    let r = (x * 10.0).round_ties_even() / 10.0;
    fmt_double(r)
}

/// Assert-ValidImage: wirft 400/413/422, wenn das Bild nicht verwendbar ist
pub fn assert_valid_image(bytes: &[u8], min_side: i64, max_bytes: usize) -> ApiResult<ImageInfo> {
    if bytes.is_empty() {
        stop_api!(400, "Das Bild ist leer.");
    }
    if bytes.len() > max_bytes {
        stop_api!(413, format!("Das Bild ist zu groß (maximal {} MB).", round1(max_bytes as f64 / 1048576.0)));
    }
    let Some(info) = get_image_info(bytes) else {
        stop_api!(400, "Nur JPEG-, PNG-, GIF- und WebP-Bilder werden unterstützt.");
    };
    if info.width < min_side || info.height < min_side {
        stop_api!(422, "Das Bild ist zu klein (vermutlich ein Platzhalter).");
    }
    if info.width > 6000 || info.height > 6000 {
        stop_api!(422, "Die Bildabmessungen sind zu groß.");
    }
    Ok(info)
}

/// Save-Image: speichert ein geprüftes Bild (dedupliziert über SHA-256) und liefert die Bild-ID
pub async fn save_image(db: &mut Db, bytes: &[u8], content_type: &str, source: &str, by: &str, normalized: bool) -> ApiResult<i64> {
    let hash = hex::encode(Sha256::digest(bytes));
    db.scalar_i64(
        "
INSERT INTO images (sha256, content_type, byte_size, data, source, created_by, normalized)
VALUES (@h, @ct, @n, @d, @src, @by, @norm)
ON CONFLICT (sha256) DO UPDATE SET normalized = images.normalized OR EXCLUDED.normalized
RETURNING id
",
        &params! {"h" => hash, "ct" => content_type, "n" => bytes.len() as i32, "d" => P::Bytes(bytes.to_vec()), "src" => source, "by" => by, "norm" => normalized},
    )
    .await
}

fn covers_cfg() -> Value {
    get_meta_config().in_get("Covers").unwrap_or_default()
}

fn cs(c: &Value, k: &str) -> String {
    ps_str(&c.in_get(k).unwrap_or_default())
}

/// Get-CoverHosts
pub fn get_cover_hosts() -> Vec<String> {
    let cfg = covers_cfg();
    let mut hosts: Vec<String> =
        ["covers.openlibrary.org", "openlibrary.org", "archive.org", "books.google.com", "books.googleusercontent.com", "www.googleapis.com", "googleapis.com", "musicbrainz.org", "coverartarchive.org"]
            .iter()
            .map(|s| s.to_string())
            .collect();
    for h in as_list(&cfg.in_get("AllowedHosts").unwrap_or_default()) {
        if ps_bool(&h) {
            hosts.push(ps_str(&h));
        }
    }
    let tpl = cs(&cfg, "TemplateUrl");
    if !tpl.is_empty() {
        if let Ok(u) = parse_url(&tpl.replace("{isbn}", "0").replace("{ean}", "0")) {
            hosts.push(url_host(&u));
        }
    }
    hosts
}

#[derive(Debug, Clone)]
pub struct RemoteImage {
    pub bytes: Vec<u8>,
    pub ty: &'static str,
    pub width: i64,
    pub height: i64,
    pub source: String,
}

/// Get-RemoteImage: Bild über eine feste Adresse (nur freigegebene Hosts), geprüft
pub async fn get_remote_image(url: &str, max_wait_ms: i64) -> ApiResult<Option<RemoteImage>> {
    let cfg = covers_cfg();
    let hosts = get_cover_hosts();
    let max = ps_long0(&cfg.in_get("MaxBytes").unwrap_or_default()).max(0) as usize;
    let r = http_get(url, &HttpGetOpts { max_bytes: max, allowed_hosts: &hosts, accept: "image/*", max_wait_ms, ..Default::default() }).await?;
    let Some(b) = r.ok_bytes() else {
        return Ok(None);
    };
    match get_image_info(b) {
        Some(info) if info.width >= 60 && info.height >= 60 => Ok(Some(RemoteImage { bytes: b.to_vec(), ty: info.ty, width: info.width, height: info.height, source: String::new() })),
        _ => Ok(None),
    }
}

fn with_source(img: Option<RemoteImage>, s: &str) -> Option<RemoteImage> {
    img.map(|mut i| {
        i.source = s.to_string();
        i
    })
}

fn first_item(v: Option<&Value>) -> Option<Value> {
    match v {
        Some(Value::Array(a)) => a.first().cloned(),
        Some(x) if !x.is_null() => Some(x.clone()),
        _ => None,
    }
}

pub fn open_library_size() -> String {
    let s = cs(&covers_cfg(), "OpenLibrarySize");
    if ps_in(&s, &["S", "M", "L"]) {
        s
    } else {
        "L".into()
    }
}

/// Get-CoverFromOpenLibrary
async fn cover_from_open_library(isbns: &[String], title: &str, creator: &str, text_search: bool, max_wait_ms: i64) -> ApiResult<Option<RemoteImage>> {
    let size = open_library_size();
    for i in isbns {
        let img = get_remote_image(&format!("https://covers.openlibrary.org/b/isbn/{i}-{size}.jpg?default=false"), max_wait_ms).await?;
        if img.is_some() {
            return Ok(with_source(img, "openlibrary"));
        }
    }
    if text_search && !title.is_empty() {
        let mut u = format!("https://openlibrary.org/search.json?limit=1&fields=cover_i&title={}", escape_data_string(&limit_text(title, 120)));
        if !creator.is_empty() {
            u.push_str(&format!("&author={}", escape_data_string(&limit_text(creator, 80))));
        }
        let j = get_json_from_url(&u, &["openlibrary.org".to_string()], max_wait_ms).await?;
        if let Some(j) = j {
            if let Some(d0) = first_item(j.get("docs")) {
                if d0.get("cover_i").map(ps_bool).unwrap_or(false) {
                    let cid = ps_long0(&d0["cover_i"]);
                    let img = get_remote_image(&format!("https://covers.openlibrary.org/b/id/{cid}-{size}.jpg?default=false"), max_wait_ms).await?;
                    if img.is_some() {
                        return Ok(with_source(img, "openlibrary"));
                    }
                }
            }
        }
    }
    Ok(None)
}

/// Get-CoverFromGoogleBooks
async fn cover_from_google_books(isbns: &[String], max_wait_ms: i64) -> ApiResult<Option<RemoteImage>> {
    let key = super::open::google_books_key();
    for i in isbns {
        let mut u = format!("https://www.googleapis.com/books/v1/volumes?maxResults=1&fields=items(volumeInfo/imageLinks)&q=isbn:{i}");
        if !key.is_empty() {
            u.push_str(&format!("&key={}", escape_data_string(&key)));
        }
        let Some(j) = get_json_from_url(&u, &["www.googleapis.com".to_string()], max_wait_ms).await? else { continue };
        let Some(it) = first_item(j.get("items")) else { continue };
        let links = it.get("volumeInfo").and_then(|v| v.get("imageLinks")).cloned().unwrap_or(Value::Null);
        if links.is_null() {
            continue;
        }
        let thumb = if links.get("thumbnail").map(ps_bool).unwrap_or(false) { ps_str(&links["thumbnail"]) } else { links.get("smallThumbnail").map(ps_str).unwrap_or_default() };
        if thumb.is_empty() {
            continue;
        }
        let thumb = rxi("^http://").replace(&thumb, "https://").to_string();
        let thumb = rxi("&edge=curl").replace_all(&thumb, "").to_string();
        // Die Adresse aus der API (zoom=1) liefert nur etwa 128 Pixel Breite, das Bild wird beim Umrechnen auf die Standardgröße unscharf.
        // zoom=0 ist die größte Fassung; ist sie nicht abrufbar, bleibt es bei der Adresse aus der API.
        let mut img = None;
        if rxi("[?&]zoom=[1-9]").is_match(&thumb) {
            img = get_remote_image(&rxi("([?&])zoom=[1-9]").replace(&thumb, "${1}zoom=0"), max_wait_ms).await?;
        }
        if img.is_none() {
            img = get_remote_image(&thumb, max_wait_ms).await?;
        }
        if img.is_some() {
            return Ok(with_source(img, "googlebooks"));
        }
    }
    Ok(None)
}

/// Get-CoverFromMusicBrainz
async fn cover_from_music_brainz(ean: &str, title: &str, creator: &str, text_search: bool, max_wait_ms: i64) -> ApiResult<Option<RemoteImage>> {
    let mut query = String::new();
    if cmatch(ean, r"^[0-9]{8,14}$") {
        query = format!("barcode:{ean}");
    } else if text_search && !title.is_empty() {
        query = format!("release:\"{}\"", rx(r#"["\\]"#).replace_all(&limit_text(title, 100), " "));
        if !creator.is_empty() {
            query.push_str(&format!(" AND artist:\"{}\"", rx(r#"["\\]"#).replace_all(&limit_text(creator, 80), " ")));
        }
    }
    if query.is_empty() {
        return Ok(None);
    }
    let Some(j) = get_json_from_url(&format!("https://musicbrainz.org/ws/2/release/?fmt=json&limit=3&query={}", escape_data_string(&query)), &["musicbrainz.org".to_string()], max_wait_ms).await? else {
        return Ok(None);
    };
    if !j.get("releases").map(ps_bool).unwrap_or(false) {
        return Ok(None);
    }
    for rel in as_list(&j["releases"]) {
        let id = rel.get("id").map(ps_str).unwrap_or_default();
        if !imatch(&id, r"^[0-9a-f-]{36}$") {
            continue;
        }
        let img = get_remote_image(&format!("https://coverartarchive.org/release/{id}/front-500"), max_wait_ms).await?;
        if img.is_some() {
            return Ok(with_source(img, "musicbrainz"));
        }
    }
    Ok(None)
}

/// Get-CoverFromTemplate
async fn cover_from_template(isbns: &[String], ean: &str, max_wait_ms: i64) -> ApiResult<Option<RemoteImage>> {
    let tpl = cs(&covers_cfg(), "TemplateUrl");
    if tpl.is_empty() {
        return Ok(None);
    }
    let mut ids: Vec<String> = Vec::new();
    if tpl.contains("{isbn}") {
        ids.extend(isbns.iter().cloned());
    }
    if tpl.contains("{ean}") && !ean.is_empty() {
        ids.push(ean.to_string());
    }
    for id in ids {
        // nur geprüfte Ziffern werden eingesetzt
        let u = tpl.replace("{isbn}", &id).replace("{ean}", &id);
        let img = get_remote_image(&u, max_wait_ms).await?;
        if img.is_some() {
            return Ok(with_source(img, "template"));
        }
    }
    Ok(None)
}

/// ISBN-Varianten für die Cover-Suche (ISBN-13 und ISBN-10; ersatzweise eine Buchland-EAN)
pub fn cover_isbns(isbn: &str, ean_digits: &str) -> Vec<String> {
    let mut isbns = Vec::new();
    let d = isbn_digits(isbn);
    if test_isbn13(&d) {
        isbns.push(d.clone());
        let x = to_isbn10(&d);
        if !x.is_empty() {
            isbns.push(x);
        }
    } else if test_isbn10(&d) {
        isbns.push(to_isbn13(&d));
        isbns.push(d);
    }
    if isbns.is_empty() && test_ean13(ean_digits) && imatch(ean_digits, "^97[89]") {
        isbns.push(ean_digits.to_string());
    }
    isbns
}

/// Get-CoverProviderImage: Bild eines einzelnen Cover-Dienstes (None, wenn der Dienst für die Grundart nicht in Frage kommt)
#[allow(clippy::too_many_arguments)]
pub async fn find_cover_provider(provider: &str, item_type: &str, isbns: &[String], ean_d: &str, title: &str, creator: &str, text_search: bool, max_wait_ms: i64) -> ApiResult<Option<RemoteImage>> {
    let is = |l: &[&str]| ps_in(item_type, l);
    match provider.to_lowercase().as_str() {
        "openlibrary" if is(&["book", "magazine", ""]) => cover_from_open_library(isbns, title, creator, text_search, max_wait_ms).await,
        "googlebooks" if is(&["book", ""]) && !isbns.is_empty() => cover_from_google_books(isbns, max_wait_ms).await,
        "musicbrainz" if is(&["cd", ""]) => cover_from_music_brainz(ean_d, title, creator, text_search, max_wait_ms).await,
        "template" => cover_from_template(isbns, ean_d, max_wait_ms).await,
        _ => Ok(None),
    }
}

/// Find-Cover: erste brauchbare Antwort der konfigurierten Anbieter gewinnt; None, wenn keines gefunden wurde.
/// `text_search`: zusätzlich nach Titel/Urheber suchen (nur für die Einzelsuche mit Sichtprüfung).
pub async fn find_cover(item_type: &str, isbn: &str, ean: &str, title: &str, creator: &str, text_search: bool, max_wait_ms: i64) -> ApiResult<Option<RemoteImage>> {
    let cfg = covers_cfg();
    if !ps_bool(&cfg.in_get("Enabled").unwrap_or_default()) {
        return Ok(None);
    }
    let ean_d = rx(r"[^0-9]").replace_all(ean, "").to_string();
    let isbns = cover_isbns(isbn, &ean_d);
    let providers = as_list(&cfg.in_get("Providers").unwrap_or_default());
    let mut errors = 0usize;
    for p in &providers {
        let p = ps_str(p);
        let r = find_cover_provider(&p, item_type, &isbns, &ean_d, title, creator, text_search, max_wait_ms).await;
        match r {
            Ok(Some(img)) => return Ok(Some(img)),
            Ok(None) => {}
            // z. B. 429: sofort an den Aufrufer
            Err(e) if e.is_api() => return Err(e),
            Err(e) => {
                errors += 1;
                crate::log_warn!("Cover-Anbieter {p}: {e}");
            }
        }
    }
    if errors >= providers.len() && errors > 0 {
        crate::throw!("Die Cover-Dienste sind derzeit nicht erreichbar.");
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Reiter „Titelbilder“ (MetaCovers.ps1)
// ---------------------------------------------------------------------------

/// Gemeinsame Katalogsätze mit nicht ausgesonderten Exemplaren im Geltungsbereich; p = offener Vorschlag, der das Titelbild ändert
const SQL_COVER_ELIGIBLE: &str = "
FROM meta_records r
LEFT JOIN LATERAL (SELECT c.id FROM meta_changes c WHERE c.record_id = r.id AND c.status = 'pending' AND (c.changes -> 'coverId') IS NOT NULL ORDER BY c.id LIMIT 1) p ON true
WHERE r.tenant_id IS NULL AND r.item_type IN ('book', 'magazine', 'cd')
  AND EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id AND i.status <> 'retired' AND (@scopeAll OR i.tenant_id = @scopeTenant))
";

/// GET /api/meta/covers/status
pub async fn invoke_api_meta_cover_status(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let c = req
        .db
        .row(
            &format!(
                "
SELECT count(*) AS eligible,
       count(*) FILTER (WHERE r.cover_id IS NULL) AS missing,
       count(*) FILTER (WHERE r.cover_id IS NOT NULL) AS with_cover,
       count(*) FILTER (WHERE p.id IS NOT NULL) AS proposed,
       count(*) FILTER (WHERE r.cover_id IS NULL AND r.item_type IN ('book', 'cd') AND (coalesce(r.isbn, '') <> '' OR coalesce(r.ean, '') <> '')) AS jobable {SQL_COVER_ELIGIBLE}"
            ),
            &scope.params(),
        )
        .await?
        .unwrap_or_default();
    let mut kinds = Vec::new();
    for k in crate::domain::kinds::get_item_kinds(Some(&mut req.db)).await {
        let key = k.s("key");
        if GLOBAL_TYPES.contains(&key.as_str()) {
            kinds.push(json!({ "key": key, "label": k.s("labelPl") }));
        }
    }
    let cfg = get_meta_config();
    Ok(json!({
        "imagesEnabled": super::image_search::test_image_search_enabled(),
        "coversEnabled": ps_bool(&cfg.in_get("Enabled").unwrap_or_default()) && ps_bool(&covers_cfg().in_get("Enabled").unwrap_or_default()),
        "kinds": kinds,
        "counts": { "eligible": c.i("eligible"), "missing": c.i("missing"), "withCover": c.i("withCover"), "proposed": c.i("proposed"), "jobable": c.i("jobable") }
    })
    .into())
}

/// GET /api/meta/covers?view=missing|all|proposed&kind=&q=&page=
pub async fn invoke_api_meta_cover_list(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let mut view = get_query_choice(req.q("view").as_deref(), &["missing", "all", "proposed"]);
    if view.is_empty() {
        view = "missing".into();
    }
    let mut p = scope.params();
    let mut wh = match view.as_str() {
        "missing" => " AND r.cover_id IS NULL".to_string(),
        "proposed" => " AND p.id IS NOT NULL".to_string(),
        _ => String::new(),
    };
    let kind = get_query_choice(req.q("kind").as_deref(), GLOBAL_TYPES);
    if !kind.is_empty() {
        wh.push_str(" AND r.item_type = @kind");
        p.push(("kind".into(), P::from(kind)));
    }
    let q = net_trim(&req.qs("q")).to_string();
    if !q.is_empty() {
        let sc = get_search_clause("r.search_text", &q, "q");
        wh.push_str(&sc.sql);
        p = merge_params(&[&p, &sc.params]);
    }
    let limit = 30i64;
    let mut page = parse_net_int(&req.qs("page")).filter(|v| *v >= i32::MIN as i64 && *v <= i32::MAX as i64).unwrap_or(0);
    if !(0..=100000).contains(&page) {
        page = 0;
    }
    let total = req.db.scalar_i64(&format!("SELECT count(*) {SQL_COVER_ELIGIBLE}{wh}"), &p).await?;
    p.push(("limit".into(), P::from(limit as i32)));
    p.push(("offset".into(), P::from((page * limit) as i32)));
    let rows = req
        .db
        .rows(
            &format!(
                "SELECT r.id, r.item_type, r.title, r.creator, r.isbn, r.issn, r.ean, r.publisher, r.pub_year, r.cover_id, r.version, p.id AS proposal_id, \
(SELECT count(*) FROM items i WHERE i.meta_id = r.id) AS copies, (SELECT count(DISTINCT i.tenant_id) FROM items i WHERE i.meta_id = r.id) AS schools \
{SQL_COVER_ELIGIBLE}{wh} ORDER BY lower(r.title), r.id LIMIT @limit OFFSET @offset"
            ),
            &p,
        )
        .await?;
    let out: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "recordId": r.i("id"), "itemType": r.s("itemType"), "title": r.s("title"), "creator": r.v("creator"), "isbn": r.v("isbn"), "issn": r.v("issn"), "ean": r.v("ean"),
                "publisher": r.v("publisher"), "pubYear": r.v("pubYear"), "coverId": r.v("coverId"), "proposalId": r.v("proposalId"),
                "copies": r.i("copies"), "schools": r.i("schools")
            })
        })
        .collect();
    Ok(json!({ "view": view, "page": page, "pageSize": limit, "total": total, "records": out }).into())
}

/// POST /api/meta/covers/set { recordId, imageId }: Titelbild setzen (leer) bzw. Ersetzen vorschlagen
pub async fn invoke_api_meta_cover_set(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let id = get_in_int(&input, "recordId", 1, 2147483647, 0, "Katalogsatz")?;
    let img = get_in_int(&input, "imageId", 1, 2147483647, 0, "Bild")?;
    if id < 1 {
        stop_api!(400, "Bitte einen Katalogsatz angeben.");
    }
    if img < 1 {
        stop_api!(400, "Bitte ein Bild angeben.");
    }
    super::sync::assert_sync_scope(req, id).await?;
    let s = req.sess();
    let tenant = if s.role != "admin" { s.tenant_id.clone().unwrap_or_default() } else { String::new() };
    let r = tx!(req.db, {
        let Some(row) = get_record_row(&mut req.db, id, true).await? else {
            stop_api!(404, "Katalogsatz nicht gefunden.");
        };
        if !row.is_null("tenantId") {
            stop_api!(409, "Nur die Titelbilder gemeinsamer Katalogsätze lassen sich hier ändern.");
        }
        if !GLOBAL_TYPES.contains(&row.s("itemType").as_str()) {
            stop_api!(409, "Für diese Grundart gibt es keine gemeinsamen Katalogsätze.");
        }
        crate::api::staff::assert_image_exists(&mut req.db, &json!(img)).await?;
        if !row.is_null("coverId") && row.i("coverId") == img {
            stop_api!(409, "Dieses Bild ist bereits das Titelbild.");
        }
        let mut changes: Changes = Changes::new();
        changes.insert("coverId".into(), (row.v("coverId"), json!(img)));
        // Noch kein Titelbild: setzen, es geht nichts verloren
        if row.is_null("coverId") {
            let actor = Actor::of(req);
            update_record_fields(&actor, &mut req.db, id, &changes, "").await?;
            write_audit(req, "meta.cover.set", &id.to_string(), Some(json!({ "title": row.s("title"), "imageId": img })), &tenant).await?;
            return Ok(json!({ "ok": true, "mode": "set", "applied": true }));
        }
        // Schulträger-Administration: ersetzen ohne Zustimmung der Schulen
        if s.role == "admin" {
            crate::api::meta_changes::apply_changes_as_admin(req, id, &row.s("title"), &changes, "cover").await?;
            return Ok(json!({ "ok": true, "mode": "replaced", "applied": true, "direct": true }));
        }
        // Ersetzen: Vorschlag, den alle Schulen mit Exemplaren des Titels bestätigen müssen
        if crate::api::meta_changes::find_open_sync_proposal(&mut req.db, id).await?.is_some() {
            stop_api!(409, "Zu diesem Titel liegt bereits ein offener Vorschlag aus dem Metadaten-Manager vor. Bitte entscheiden Sie zuerst darüber (Seite „Änderungsvorschläge“).");
        }
        crate::domain::records::assert_proposal_values(&mut req.db, &changes).await?;
        let sub = crate::api::meta_changes::submit_sync_proposal(req, &row, &changes, &["Bildersuche".to_string()], "metacover.propose", json!({ "imageId": img })).await?;
        Ok(json!({ "ok": true, "mode": "proposed", "proposalId": sub.id, "applied": sub.applied }))
    });
    Ok(r.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_headers() {
        let mut png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        png.extend_from_slice(&[0, 0, 1, 144, 0, 0, 2, 88]);
        assert_eq!(get_image_info(&png), Some(ImageInfo { ty: "image/png", width: 400, height: 600 }));
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&[0x90, 0x01, 0x58, 0x02]);
        gif.resize(24, 0);
        assert_eq!(get_image_info(&gif).unwrap().width, 400);
        // JPEG: APP0 überspringen, dann SOF0
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x02, 0x58, 0x01, 0x90];
        jpg.resize(40, 0);
        assert_eq!(get_image_info(&jpg), Some(ImageInfo { ty: "image/jpeg", width: 400, height: 600 }));
        let mut webp = b"RIFF\0\0\0\0WEBPVP8X".to_vec();
        webp.resize(24, 0);
        webp.extend_from_slice(&[0x8F, 0x01, 0x00, 0x57, 0x02, 0x00]);
        assert_eq!(get_image_info(&webp), Some(ImageInfo { ty: "image/webp", width: 400, height: 600 }));
        assert!(get_image_info(b"<svg xmlns='http://www.w3.org/2000/svg'/>").is_none());
        assert_eq!(round1(3145728.0 / 1048576.0), "3");
        assert_eq!(round1(2.25), "2.2");
        assert_eq!(cover_isbns("3-446-17645-4", ""), vec!["9783446176454", "3446176454"]);
        assert_eq!(cover_isbns("", "9791234567896"), vec!["9791234567896"]);
    }
}
