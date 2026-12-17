//! Bildauswahl bei der Katalogisierung (ImageSearch.ps1).
//! Statt ein einzelnes Cover stillschweigend zu übernehmen, gibt es mehrere Vorschläge (Open Library, Google Books, Amazon,
//! MusicBrainz, eigener Cover-Dienst; optional Google-Bildersuche mit eigenem Schlüssel). Die Vorschläge liegen kurzzeitig
//! auf dem Server (Token je Vorschlag); der Browser lädt Vorschaubilder nur über /api/meta/image-candidates/<token>/thumb.
//! Abrufe fremder Adressen gehen nur an öffentliche Server (siehe http_client::assert_public_url).

use super::covers::{cover_isbns, find_cover_provider, get_image_info, RemoteImage};
use super::http_client::{assert_meta_rate, escape_data_string, http_get, parse_url, url_host, HttpGetOpts};
use super::open::{get_ol_json, google_books_volumes};
use super::*;
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::log::{len_utf16, truncate_utf16};
use base64::Engine;
use chrono::{DateTime, Duration, Utc};
use parking_lot::Mutex;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// Get-ImagesConfig
pub fn get_images_config() -> Value {
    get_meta_config().in_get("Images").unwrap_or(Value::Null)
}

/// Test-ImageSearchEnabled
pub fn test_image_search_enabled() -> bool {
    let m = get_meta_config();
    let i = m.in_get("Images").unwrap_or(Value::Null);
    ps_bool(&m.in_get("Enabled").unwrap_or_default()) && !i.is_null() && ps_bool(&i.in_get("Enabled").unwrap_or_default())
}

fn section_s(sec: &Value, k: &str) -> String {
    ps_str(&sec.in_get(k).unwrap_or_default())
}

/// Get-ImageSecret: Schlüssel bevorzugt aus der Umgebungsvariablen, sonst aus der Konfiguration
fn get_image_secret(sec: &Value, value_key: &str, env_key: &str) -> String {
    let mut v = String::new();
    let env_name = section_s(sec, env_key);
    if !env_name.is_empty() {
        v = crate::config::read_secret_env(&format!("Library.Metadata.Images.Google.{env_key}"), &env_name);
    }
    if v.is_empty() {
        v = section_s(sec, value_key);
    }
    net_trim(&v).to_string()
}

// ---------------------------------------------------------------------------
// Vorschläge und ihr Speicher (kurzlebig, je Benutzer)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct Cand {
    pub provider: String,
    pub title: String,
    pub page_url: String,
    pub host: String,
    pub full_url: String,
    pub thumb_url: String,
    pub width: i64,
    pub height: i64,
    pub bytes: Option<Vec<u8>>,
    pub ty: String,
    pub thumb_bytes: Option<Vec<u8>>,
    pub thumb_type: String,
    pub sam: String,
    pub created: Option<DateTime<Utc>>,
    pub token: String,
}

/// New-ImageCand
#[allow(clippy::too_many_arguments)]
fn new_cand(provider: &str, title: &str, page_url: &str, host: &str, full_url: &str, thumb_url: &str, width: i64, height: i64) -> Cand {
    Cand {
        provider: provider.into(),
        title: limit_text(title, 160),
        page_url: page_url.into(),
        host: host.into(),
        full_url: full_url.into(),
        thumb_url: thumb_url.into(),
        width,
        height,
        ..Default::default()
    }
}

static STORE: LazyLock<Mutex<HashMap<String, Cand>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Clear-ExpiredCandidates
fn clear_expired_candidates() {
    let ttl = ps_long0(&get_images_config().in_get("CandidateTtlMinutes").unwrap_or_default()).max(1);
    let limit = Utc::now() - Duration::minutes(ttl);
    let mut st = STORE.lock();
    st.retain(|_, e| e.created.map(|c| c >= limit).unwrap_or(false));
    // Obergrenze, falls jemand sehr viele Suchen auslöst: die ältesten verwerfen
    if st.len() > 600 {
        let mut sorted: Vec<(String, Option<DateTime<Utc>>)> = st.iter().map(|(k, v)| (k.clone(), v.created)).collect();
        sorted.sort_by_key(|x| x.1);
        let n = st.len() - 500;
        for (k, _) in sorted.into_iter().take(n) {
            st.remove(&k);
        }
    }
}

/// Add-ImageCandidate: Token (16 Zufallsbytes, hex)
fn add_image_candidate(sam: &str, mut c: Cand) -> String {
    use rand::RngCore;
    let mut b = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut b);
    let token = hex::encode(b);
    c.sam = sam.to_string();
    c.created = Some(Utc::now());
    c.token = token.clone();
    STORE.lock().entry(token.clone()).or_insert(c);
    token
}

/// Get-ImageCandidate
fn get_image_candidate(token: &str, sam: &str) -> ApiResult<Cand> {
    let e = STORE.lock().get(token).cloned();
    match e {
        Some(e) if e.sam == sam => Ok(e),
        _ => stop_api!(404, "Dieser Bildvorschlag ist abgelaufen. Bitte suchen Sie erneut."),
    }
}

// ---------------------------------------------------------------------------
// Suchanfrage
// ---------------------------------------------------------------------------

/// Get-ImageQuery
async fn get_image_query(db: &mut crate::db::Db, item_type: &str, isbn: &str, ean: &str, title: &str, creator: &str) -> String {
    let word = match item_type.to_lowercase().as_str() {
        "book" => "Buch Cover".to_string(),
        "magazine" => "Zeitschrift Titelseite".to_string(),
        "cd" => "CD Cover".to_string(),
        "tablet" => "Tablet".to_string(),
        _ => match crate::domain::kinds::get_kind_entry(item_type, Some(db)).await {
            Some(kd) if !kd.b("builtin") => kd.s("label"),
            _ => String::new(),
        },
    };
    let mut parts: Vec<String> = Vec::new();
    if !title.is_empty() {
        parts.push(limit_text(title, 100));
        if !creator.is_empty() && ps_in(item_type, &["book", "magazine", "cd"]) {
            parts.push(limit_text(creator, 60));
        }
    } else {
        let d = isbn_digits(isbn);
        let e = rx(r"[^0-9]").replace_all(ean, "").to_string();
        if !d.is_empty() {
            parts.push(d);
        } else if !e.is_empty() {
            parts.push(e);
        }
    }
    if parts.is_empty() {
        return String::new();
    }
    if !word.is_empty() {
        parts.push(word);
    }
    limit_text(net_trim(&parts.join(" ")), 200)
}

/// ConvertTo-HttpUrl
fn to_http_url(v: Option<&Value>) -> String {
    let s = net_trim(&v.map(ps_str).unwrap_or_default()).to_string();
    if !imatch(&s, r"^https?://[^\s]+$") || len_utf16(&s) > 2000 {
        return String::new();
    }
    if parse_url(&s).is_err() {
        return String::new();
    }
    s
}

/// Get-HostOfUrl
fn host_of_url(u: &str) -> String {
    parse_url(u).map(|x| url_host(&x)).unwrap_or_default()
}

fn int_of(o: &Value, k: &str) -> i64 {
    match o.get(k) {
        Some(v) if !v.is_null() => ps_long0(v),
        _ => 0,
    }
}

fn json_of(bytes: &[u8], err: &str) -> ApiResult<Value> {
    serde_json::from_slice::<Value>(bytes).map_err(|_| crate::error::ApiError::msg(err))
}

fn list_of(v: Option<&Value>) -> Vec<Value> {
    match v {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(a)) => a.clone(),
        Some(x) => vec![x.clone()],
    }
}

// ---------------------------------------------------------------------------
// Anbieter: Webbildersuchen (None = nicht eingerichtet)
// ---------------------------------------------------------------------------

/// Search-GoogleImages
async fn search_google_images(query: &str, max_wait_ms: i64) -> ApiResult<Option<Vec<Cand>>> {
    let g = get_images_config().in_get("Google").unwrap_or_default();
    if g.is_null() || !ps_bool(&g.in_get("Enabled").unwrap_or_default()) {
        return Ok(None);
    }
    let key = get_image_secret(&g, "ApiKey", "ApiKeyEnv");
    let cx = get_image_secret(&g, "Cx", "CxEnv");
    if key.is_empty() || cx.is_empty() {
        return Ok(None);
    }
    let ep = section_s(&g, "Endpoint");
    let num = ps_long0(&g.in_get("Num").unwrap_or_default()).clamp(1, 10);
    let mut safe = section_s(&g, "Safe");
    if !ps_in(&safe, &["active", "off"]) {
        safe = "active".into();
    }
    let fields = "items(title,link,displayLink,image(contextLink,height,width,thumbnailLink))";
    let u = format!(
        "{ep}?key={}&cx={}&searchType=image&num={num}&safe={safe}&hl=de&q={}&fields={}",
        escape_data_string(&key),
        escape_data_string(&cx),
        escape_data_string(query),
        escape_data_string(fields)
    );
    let hosts = vec![url_host(&parse_url(&ep)?)];
    let r = http_get(&u, &HttpGetOpts { max_bytes: 1048576, allowed_hosts: &hosts, accept: "application/json", max_wait_ms, ..Default::default() }).await?;
    if r.status == 429 || r.status == 403 {
        crate::throw!("Google lehnt die Anfrage ab (Tageskontingent erschöpft, Schlüssel oder Suchmaschinen-ID ungültig).");
    }
    let Some(b) = r.ok_bytes() else {
        crate::throw!("Google antwortet mit Status {}.", r.status);
    };
    let j = json_of(b, "Die Antwort von Google ist nicht lesbar.")?;
    let mut out = Vec::new();
    let Some(items) = j.as_object().and_then(|o| o.get("items")) else {
        return Ok(Some(out));
    };
    for it in list_of(Some(items)) {
        let full = to_http_url(it.get("link"));
        if full.is_empty() {
            continue;
        }
        let (mut page, mut thumb, mut w, mut h) = (String::new(), String::new(), 0, 0);
        if let Some(img) = it.get("image").filter(|v| !v.is_null()) {
            page = to_http_url(img.get("contextLink"));
            thumb = to_http_url(img.get("thumbnailLink"));
            w = int_of(img, "width");
            h = int_of(img, "height");
        }
        let host = host_of_url(if !page.is_empty() { &page } else { &full });
        out.push(new_cand("google", &it.get("title").map(ps_str).unwrap_or_default(), &page, &host, &full, &thumb, w, h));
    }
    Ok(Some(out))
}

// ---------------------------------------------------------------------------
// Anbieter ohne Zugangsschlüssel: Open Library, Google Books, Amazon (mehrere Vorschläge je Anbieter)
// ---------------------------------------------------------------------------

/// Get-FirstCreator: erster Verfasser ohne Zusätze („A; B u. a.“ → „A“)
fn first_creator(c: &str) -> String {
    let c = c.split(';').next().unwrap_or("");
    net_trim(&rx(r"\s*\(Hrsg\.\)\s*$").replace(c, "")).to_string()
}

/// Get-CoverTextQuery: eigener Suchbegriff des Benutzers, sonst Titel und erster Verfasser
fn cover_text_query(text_query: &str, title: &str, creator: &str) -> String {
    let q = net_trim(text_query);
    if !q.is_empty() {
        return limit_text(q, 150);
    }
    let mut parts = Vec::new();
    if !title.is_empty() {
        parts.push(limit_text(title, 100));
        let c = first_creator(creator);
        if !c.is_empty() {
            parts.push(limit_text(&c, 60));
        }
    }
    net_trim(&parts.join(" ")).to_string()
}

/// Add-CoverId
fn add_cover_id(list: &mut Vec<i64>, v: Option<&Value>) {
    let Some(v) = v.filter(|v| !v.is_null()) else { return };
    let s = ps_str(v);
    if let Some(n) = parse_net_int(&s) {
        if n > 0 && !list.contains(&n) {
            list.push(n);
        }
    }
}

pub struct CoverIds {
    pub isbns: Vec<String>,
    pub ean: String,
}

/// Get-CoverIdentifiers
pub fn get_cover_identifiers(isbn: &str, ean: &str) -> CoverIds {
    let ean_d = rx(r"[^0-9]").replace_all(ean, "").to_string();
    CoverIds { isbns: cover_isbns(isbn, &ean_d), ean: ean_d }
}

/// Search-OpenLibraryImages
async fn search_open_library_images(ids: &CoverIds, title: &str, creator: &str, text_query: &str, max_wait_ms: i64) -> ApiResult<Option<Vec<Cand>>> {
    let text = cover_text_query(text_query, title, creator);
    if ids.isbns.is_empty() && text.is_empty() {
        return Ok(None);
    }
    let mut cover_ids: Vec<i64> = Vec::new();
    let mut work_key = String::new();
    let mut found = false;
    let mut err = String::new();
    let is_work = |s: &str| cmatch(s, r"^/works/OL[0-9]+W$");
    // 1. Ausgabe zur ISBN: deren Cover und das zugehörige Werk
    for isbn in &ids.isbns {
        if found {
            break;
        }
        let ed = match get_ol_json(&format!("https://openlibrary.org/isbn/{isbn}.json"), max_wait_ms).await {
            Ok(v) => v,
            Err(e) => {
                err = e.to_string();
                continue;
            }
        };
        let Some(Value::Object(ed)) = ed else { continue };
        found = true;
        for c in list_of(ed.get("covers")) {
            add_cover_id(&mut cover_ids, Some(&c));
        }
        for w in list_of(ed.get("works")) {
            if work_key.is_empty() && w.is_object() {
                let k = w.get("key").map(ps_str).unwrap_or_default();
                if is_work(&k) {
                    work_key = k;
                }
            }
        }
    }
    // 2. Stichwortsuche: ohne ISBN-Treffer oder bei eigenem Suchbegriff
    if (!found || !text_query.is_empty()) && !text.is_empty() {
        match get_ol_json(&format!("https://openlibrary.org/search.json?limit=8&fields=key,title,cover_i&q={}", escape_data_string(&text)), max_wait_ms).await {
            Ok(Some(Value::Object(j))) if j.contains_key("docs") => {
                for doc in list_of(j.get("docs")) {
                    if !doc.is_object() {
                        continue;
                    }
                    add_cover_id(&mut cover_ids, doc.get("cover_i"));
                    let k = doc.get("key").map(ps_str).unwrap_or_default();
                    if work_key.is_empty() && is_work(&k) {
                        work_key = k;
                    }
                }
            }
            Ok(_) => {}
            Err(e) => err = e.to_string(),
        }
    }
    // 3. weitere Cover desselben Werks (andere Ausgaben)
    if !work_key.is_empty() && cover_ids.len() < 8 {
        match get_ol_json(&format!("https://openlibrary.org{work_key}.json"), max_wait_ms).await {
            Ok(Some(Value::Object(w))) => {
                for c in list_of(w.get("covers")) {
                    add_cover_id(&mut cover_ids, Some(&c));
                }
            }
            Ok(_) => {}
            Err(e) => {
                if err.is_empty() {
                    err = e.to_string();
                }
            }
        }
    }
    if cover_ids.is_empty() && !err.is_empty() {
        return Err(crate::error::ApiError::msg(err));
    }
    let page = if work_key.is_empty() { String::new() } else { format!("https://openlibrary.org{work_key}") };
    let out = cover_ids
        .iter()
        .take(8)
        .map(|cid| {
            new_cand(
                "openlibrary",
                "Open Library",
                &page,
                "openlibrary.org",
                &format!("https://covers.openlibrary.org/b/id/{cid}-L.jpg?default=false"),
                &format!("https://covers.openlibrary.org/b/id/{cid}-M.jpg?default=false"),
                0,
                0,
            )
        })
        .collect();
    Ok(Some(out))
}

/// Search-GoogleBooksImages
async fn search_google_books_images(ids: &CoverIds, title: &str, creator: &str, text_query: &str, max_wait_ms: i64) -> ApiResult<Option<Vec<Cand>>> {
    let text = cover_text_query(text_query, title, creator);
    let mut queries: Vec<String> = Vec::new();
    if text_query.is_empty() && !ids.isbns.is_empty() {
        queries.push(format!("isbn:{}", ids.isbns[0]));
    }
    if !text.is_empty() {
        queries.push(net_trim(&rx(r#"["\\]"#).replace_all(&text, " ")).to_string());
    }
    if queries.is_empty() {
        return Ok(None);
    }
    let fields = "items(id,volumeInfo(title,imageLinks,infoLink))";
    let mut out: Vec<Cand> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut err = String::new();
    for gq in &queries {
        if out.len() >= 6 {
            break;
        }
        let j = match google_books_volumes(gq, 8, fields, max_wait_ms).await {
            Ok(j) => j,
            Err(e) => {
                err = e.to_string();
                continue;
            }
        };
        let Some(items) = j.as_object().and_then(|o| o.get("items")) else { continue };
        for it in list_of(Some(items)) {
            if out.len() >= 6 {
                break;
            }
            if !it.is_object() {
                continue;
            }
            let vid = it.get("id").map(ps_str).unwrap_or_default();
            if !cmatch(&vid, r"^[A-Za-z0-9_-]{6,24}$") {
                continue;
            }
            let Some(vi) = it.get("volumeInfo").filter(|v| v.is_object()) else { continue };
            if !vi.get("imageLinks").map(|l| l.is_object()).unwrap_or(false) {
                continue;
            }
            if !seen.insert(vid.clone()) {
                continue;
            }
            // Die Detailseite wird nur übernommen, wenn sie bei Google liegt; sonst die feste Adresse
            let mut page = rxi("^http://").replace(&to_http_url(vi.get("infoLink")), "https://").to_string();
            if !cmatch(&page, r"^https://(books|play)\.google\.[a-z.]{2,10}/") {
                page = format!("https://books.google.com/books?id={vid}");
            }
            let base = format!("https://books.google.com/books/content?id={vid}&printsec=frontcover&img=1");
            out.push(new_cand("googlebooks", &vi.get("title").map(ps_str).unwrap_or_default(), &page, "books.google.com", &format!("{base}&zoom=0"), &format!("{base}&zoom=1"), 0, 0));
        }
    }
    if out.is_empty() && !err.is_empty() {
        return Err(crate::error::ApiError::msg(err));
    }
    Ok(Some(out))
}

/// Get-PublicImageBytes: Bild von einer öffentlichen Adresse, geprüft; None, wenn nicht abrufbar oder ein Platzhalter
async fn get_public_image_bytes(url: &str, max_wait_ms: i64) -> ApiResult<Option<RemoteImage>> {
    let max = ps_long0(&get_meta_config().in_get("Covers").unwrap_or_default().in_get("MaxBytes").unwrap_or_default()).max(0) as usize;
    let r = http_get(url, &HttpGetOpts { max_bytes: max, accept: "image/*", max_wait_ms, public_only: true, ..Default::default() }).await?;
    let Some(b) = r.ok_bytes() else { return Ok(None) };
    match get_image_info(b) {
        Some(i) if i.width >= 60 && i.height >= 60 => Ok(Some(RemoteImage { bytes: b.to_vec(), ty: i.ty, width: i.width, height: i.height, source: String::new() })),
        _ => Ok(None),
    }
}

/// Search-AmazonImages: öffentliche Bildadresse zur ISBN-10 (.01 = amazon.com, .03 = amazon.de); 1×1-Platzhalter werden verworfen
async fn search_amazon_images(ids: &CoverIds, max_wait_ms: i64) -> ApiResult<Option<Vec<Cand>>> {
    let mut isbn10 = String::new();
    for i in &ids.isbns {
        if len_utf16(i) == 10 {
            isbn10 = i.clone();
        }
    }
    if isbn10.is_empty() {
        return Ok(None);
    }
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let sw = std::time::Instant::now();
    for variant in ["01", "03"] {
        for host in ["m.media-amazon.com", "images-na.ssl-images-amazon.com"] {
            if sw.elapsed().as_millis() > 15000 {
                break; // Amazon antwortet nicht: die Auswahl nicht aufhalten
            }
            let url = format!("https://{host}/images/P/{isbn10}.{variant}.LZZZZZZZ.jpg");
            let Ok(Some(img)) = get_public_image_bytes(&url, max_wait_ms).await else { continue };
            if seen.insert(hex::encode(Sha256::digest(&img.bytes))) {
                let mut c = new_cand("amazon", "Amazon", &format!("https://www.amazon.de/dp/{isbn10}"), "amazon", &url, "", img.width, img.height);
                c.bytes = Some(img.bytes);
                c.ty = img.ty.to_string();
                out.push(c);
            }
            break;
        }
    }
    Ok(Some(out))
}

fn provider_label(name: &str) -> &'static str {
    match name.to_lowercase().as_str() {
        "google" => "Google Bildersuche",
        "openlibrary" => "Open Library",
        "googlebooks" => "Google Books",
        "amazon" => "Amazon",
        "musicbrainz" => "MusicBrainz / Cover Art Archive",
        "template" => "Eigener Cover-Dienst",
        _ => "",
    }
}

pub struct CandResult {
    pub candidates: Vec<Cand>,
    pub providers: Vec<Value>,
}

/// Find-ImageCandidates: Vorschläge aller eingerichteten Anbieter; ein Ausfall eines Anbieters verhindert die übrigen nicht
#[allow(clippy::too_many_arguments)]
pub async fn find_image_candidates(sam: &str, item_type: &str, isbn: &str, ean: &str, title: &str, creator: &str, query: &str, max_wait_ms: i64, text_query: &str) -> ApiResult<CandResult> {
    let cfg = get_images_config();
    let covers_on = ps_bool(&get_meta_config().in_get("Covers").unwrap_or_default().in_get("Enabled").unwrap_or_default());
    let max = ps_long0(&cfg.in_get("MaxCandidates").unwrap_or_default()).clamp(1, 30) as usize;
    let ids = get_cover_identifiers(isbn, ean);
    let mut per_provider: Vec<Vec<Cand>> = Vec::new();
    let mut states: Vec<Value> = Vec::new();
    let is_book_mag = ps_in(item_type, &["book", "magazine", ""]);
    for p in as_list(&cfg.in_get("Providers").unwrap_or_default()) {
        let name = ps_str(&p);
        let label = provider_label(&name);
        if label.is_empty() {
            continue;
        }
        let r: ApiResult<Option<Vec<Cand>>> = match name.to_lowercase().as_str() {
            "google" => search_google_images(query, max_wait_ms).await,
            "openlibrary" => {
                if covers_on && is_book_mag {
                    search_open_library_images(&ids, title, creator, text_query, max_wait_ms).await
                } else {
                    Ok(None)
                }
            }
            "googlebooks" => {
                if covers_on && is_book_mag {
                    search_google_books_images(&ids, title, creator, text_query, max_wait_ms).await
                } else {
                    Ok(None)
                }
            }
            "amazon" => {
                if covers_on && ps_in(item_type, &["book", ""]) {
                    search_amazon_images(&ids, max_wait_ms).await
                } else {
                    Ok(None)
                }
            }
            _ => {
                if !covers_on {
                    Ok(None)
                } else {
                    match find_cover_provider(&name, item_type, &ids.isbns, &ids.ean, title, creator, true, max_wait_ms).await {
                        Ok(img) => {
                            let mut list = Vec::new();
                            if let Some(img) = img {
                                let mut c = new_cand(&name, label, "", &name, "", "", img.width, img.height);
                                c.title = label.to_string();
                                c.bytes = Some(img.bytes);
                                c.ty = img.ty.to_string();
                                list.push(c);
                            }
                            Ok(Some(list))
                        }
                        Err(e) => Err(e),
                    }
                }
            }
        };
        let mut state = json!({ "id": name, "label": label, "state": "ok", "count": 0, "message": "" });
        match r {
            Err(e) if e.is_api() => return Err(e),
            Err(e) => {
                state["state"] = json!("error");
                state["message"] = json!(limit_text(&e.to_string(), 200));
                crate::log_warn!("Bildsuche {name}: {e}");
            }
            Ok(None) => state["state"] = json!("notconfigured"),
            Ok(Some(list)) => {
                state["count"] = json!(list.len());
                per_provider.push(list);
            }
        }
        states.push(state);
    }
    // Reihum aus den Anbietern entnehmen, damit jeder Anbieter in der Auswahl vorkommt; gleiche Bildadresse nur einmal
    let mut result: Vec<Cand> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut round = 0;
    while result.len() < max {
        let mut any = false;
        for list in &per_provider {
            if round < list.len() {
                any = true;
                let c = &list[round];
                let dk = if c.full_url.is_empty() { format!("bytes:{}", c.provider) } else { c.full_url.clone() };
                if seen.insert(dk) && result.len() < max {
                    result.push(c.clone());
                }
            }
        }
        if !any {
            break;
        }
        round += 1;
    }
    for c in result.iter_mut() {
        c.token = add_image_candidate(sam, c.clone());
    }
    clear_expired_candidates();
    Ok(CandResult { candidates: result, providers: states })
}

// ---------------------------------------------------------------------------
// Bilder abrufen (Vorschau und Auswahl)
// ---------------------------------------------------------------------------

/// Get-CandidateThumb: Vorschaubild (beim ersten Abruf geholt und gemerkt); None, wenn nicht abrufbar
async fn get_candidate_thumb(c: &Cand) -> ApiResult<Option<(Vec<u8>, String)>> {
    if let Some(b) = &c.thumb_bytes {
        return Ok(Some((b.clone(), c.thumb_type.clone())));
    }
    if let Some(b) = &c.bytes {
        return Ok(Some((b.clone(), c.ty.clone())));
    }
    let max = ps_long0(&get_images_config().in_get("ThumbMaxBytes").unwrap_or_default()).max(0) as usize;
    let url = if c.thumb_url.is_empty() { c.full_url.clone() } else { c.thumb_url.clone() };
    if url.is_empty() {
        return Ok(None);
    }
    let r = http_get(&url, &HttpGetOpts { max_bytes: max, accept: "image/*", public_only: true, ..Default::default() }).await?;
    let Some(b) = r.ok_bytes() else { return Ok(None) };
    let Some(info) = get_image_info(b) else { return Ok(None) };
    if let Some(e) = STORE.lock().get_mut(&c.token) {
        e.thumb_bytes = Some(b.to_vec());
        e.thumb_type = info.ty.to_string();
    }
    Ok(Some((b.to_vec(), info.ty.to_string())))
}

pub struct PickedImage {
    pub bytes: Vec<u8>,
    pub ty: String,
    pub used_thumbnail: bool,
}

/// Get-CandidateImage: Bild in voller Größe; scheitert der Abruf, dient das Vorschaubild als Ersatz
async fn get_candidate_image(c: &Cand) -> ApiResult<PickedImage> {
    if let Some(b) = &c.bytes {
        return Ok(PickedImage { bytes: b.clone(), ty: c.ty.clone(), used_thumbnail: false });
    }
    let max = ps_long0(&get_meta_config().in_get("Covers").unwrap_or_default().in_get("MaxBytes").unwrap_or_default()).max(0) as usize;
    let mut reason = String::new();
    if !c.full_url.is_empty() {
        match http_get(&c.full_url, &HttpGetOpts { max_bytes: max, accept: "image/*", public_only: true, ..Default::default() }).await {
            Ok(r) => {
                if let Some(b) = r.ok_bytes() {
                    if let Some(info) = get_image_info(b) {
                        if info.width >= 60 && info.height >= 60 && info.width <= 6000 && info.height <= 6000 {
                            return Ok(PickedImage { bytes: b.to_vec(), ty: info.ty.to_string(), used_thumbnail: false });
                        }
                    }
                    reason = "Die Adresse liefert kein verwendbares Bild.".into();
                } else {
                    reason = format!("Der Server des Bildes antwortet nicht (Status {}).", r.status);
                }
            }
            Err(e) => reason = limit_text(&e.to_string(), 200),
        }
    }
    if let Ok(Some((b, ty))) = get_candidate_thumb(c).await {
        if let Some(info) = get_image_info(&b) {
            if info.width >= 60 && info.height >= 60 {
                return Ok(PickedImage { bytes: b, ty, used_thumbnail: true });
            }
        }
    }
    if reason.is_empty() {
        reason = "Das Bild ist nicht abrufbar.".into();
    }
    stop_api!(502, format!("Das gewählte Bild konnte nicht geladen werden. {reason} Bitte wählen Sie ein anderes oder laden Sie ein Bild hoch."));
}

// ---------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------

/// POST /api/meta/image-candidates
pub async fn invoke_api_image_candidates(req: &mut Req) -> ApiResult<Reply> {
    if !test_image_search_enabled() {
        stop_api!(409, "Die Bildauswahl ist nicht aktiviert.");
    }
    let input = req.body().await?;
    let ty = get_in_str(&input, "itemType", 20, false, "Grundart")?;
    if !ty.is_empty() && !ps_in(&ty, &crate::domain::kinds::get_kind_keys(Some(&mut req.db)).await) {
        stop_api!(400, "Ungültige Grundart.");
    }
    let isbn = get_in_str(&input, "isbn", 30, false, "ISBN")?;
    let ean = get_in_str(&input, "ean", 30, false, "EAN")?;
    let title = get_in_str(&input, "title", 300, false, "Titel")?;
    let creator = get_in_str(&input, "creator", 200, false, "Autor")?;
    let mut query = get_in_str(&input, "query", 200, false, "Suchbegriff")?;
    let typed = query.clone();
    let default = get_image_query(&mut req.db, &ty, &isbn, &ean, &title, &creator).await;
    if query.is_empty() {
        query = default.clone();
    }
    // Nur ein vom Benutzer geänderter Suchbegriff geht an die Buchdienste; der Vorgabetext enthält Zusatzwörter wie „Buch Cover“
    let text_query = if !typed.is_empty() && !ps_eq(&typed, &default) { typed } else { String::new() };
    if query.is_empty() {
        stop_api!(400, "Für die Bildsuche werden Titel, ISBN oder EAN (oder ein Suchbegriff) benötigt.");
    }
    let sam = req.sam();
    assert_meta_rate(&sam)?;
    let res = find_image_candidates(&sam, &ty, &isbn, &ean, &title, &creator, &query, 8000, &text_query).await?;
    let list: Vec<Value> = res
        .candidates
        .iter()
        .map(|c| {
            json!({
                "token": c.token, "provider": c.provider, "providerLabel": provider_label(&c.provider),
                "title": c.title, "host": c.host, "pageUrl": c.page_url, "width": c.width, "height": c.height
            })
        })
        .collect();
    Ok(json!({ "query": query, "candidates": list, "providers": res.providers }).into())
}

/// GET /api/meta/image-candidates/<token>/thumb
pub async fn invoke_api_image_candidate_thumb(req: &mut Req) -> ApiResult<Reply> {
    let cand = get_image_candidate(&req.p("token"), &req.sam())?;
    let t = match get_candidate_thumb(&cand).await {
        Ok(t) => t,
        Err(e) => {
            crate::log_info!("Vorschaubild nicht abrufbar: {e}");
            None
        }
    };
    let Some((bytes, ty)) = t else {
        stop_api!(404, "Vorschaubild nicht verfügbar.");
    };
    Ok(Reply::raw_h(&ty, bytes, vec![("Cache-Control".into(), "private, max-age=900".into())]))
}

/// POST /api/meta/image-pick { token }
pub async fn invoke_api_image_pick(req: &mut Req) -> ApiResult<Reply> {
    if !test_image_search_enabled() {
        stop_api!(409, "Die Bildauswahl ist nicht aktiviert.");
    }
    let input = req.body().await?;
    let token = get_in_str(&input, "token", 64, true, "Bildvorschlag")?;
    if !cmatch(&token, "^[0-9a-f]{32}$") {
        stop_api!(400, "Ungültiger Bildvorschlag.");
    }
    let sam = req.sam();
    let cand = get_image_candidate(&token, &sam)?;
    assert_meta_rate(&sam)?;
    let img = get_candidate_image(&cand).await?;
    let info = super::covers::assert_valid_image(&img.bytes, 60, 3145728)?;
    let source = truncate_utf16(&format!("{}:{}", cand.provider, cand.host), 120).to_string();
    // Das Bild wird NICHT gespeichert: die Oberfläche bringt es auf die Standardgröße und lädt es dann hoch (POST /api/images).
    crate::db::write_audit(
        req,
        "image.pick",
        &token,
        Some(json!({ "provider": cand.provider, "host": cand.host, "page": cand.page_url, "thumbnail": img.used_thumbnail, "width": info.width, "height": info.height })),
        "",
    )
    .await?;
    Ok(json!({
        "ok": true, "data": base64::engine::general_purpose::STANDARD.encode(&img.bytes), "type": info.ty, "source": source,
        "usedThumbnail": img.used_thumbnail, "width": info.width, "height": info.height, "provider": cand.provider
    })
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(first_creator("Carle, Eric (Hrsg.); Müller, A."), "Carle, Eric");
        assert_eq!(cover_text_query("", "Die kleine Raupe", "Carle, Eric; X"), "Die kleine Raupe Carle, Eric");
        assert_eq!(cover_text_query("  eigene Suche ", "T", "C"), "eigene Suche");
        assert_eq!(to_http_url(Some(&json!("https://example.org/a.jpg"))), "https://example.org/a.jpg");
        assert_eq!(to_http_url(Some(&json!("javascript:alert(1)"))), "");
        assert_eq!(to_http_url(Some(&json!("https://a b"))), "");
        let mut ids = vec![];
        add_cover_id(&mut ids, Some(&json!(123)));
        add_cover_id(&mut ids, Some(&json!("123")));
        add_cover_id(&mut ids, Some(&json!(-1)));
        assert_eq!(ids, vec![123]);
        let t = add_image_candidate("a", Cand::default());
        assert_eq!(t.len(), 32);
        assert!(get_image_candidate(&t, "a").is_ok());
        assert!(get_image_candidate(&t, "b").is_err());
    }
}
