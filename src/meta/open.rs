//! Katalogdaten ohne Zugangsschlüssel und Sammelsuche über mehrere Quellen (MetaOpen.ps1):
//! Open Library (books-API, search.json, Ausgaben eines Werks), Google Books (volumes) und die Pseudo-Quelle „_all“.

use super::cache::get_meta_cache_keys;
use super::http_client::{escape_data_string, http_get, HttpGetOpts};
use super::marc::{clear_marc_text, first_year, language_name};
use super::sru::{search_meta_source, SearchResult};
use super::*;
use crate::error::ApiResult;
use crate::util::*;
use serde_json::json;
use std::collections::{HashMap, HashSet};

const LANG_CODES2: &[(&str, &str)] = &[
    ("de", "Deutsch"),
    ("en", "Englisch"),
    ("fr", "Französisch"),
    ("es", "Spanisch"),
    ("it", "Italienisch"),
    ("tr", "Türkisch"),
    ("ru", "Russisch"),
    ("la", "Latein"),
    ("pl", "Polnisch"),
    ("ar", "Arabisch"),
    ("nl", "Niederländisch"),
    ("pt", "Portugiesisch"),
    ("el", "Griechisch"),
    ("zh", "Chinesisch"),
    ("ja", "Japanisch"),
    ("sv", "Schwedisch"),
    ("da", "Dänisch"),
    ("no", "Norwegisch"),
    ("cs", "Tschechisch"),
    ("uk", "Ukrainisch"),
];

// ---------------------------------------------------------------------------
// Hilfsfunktionen
// ---------------------------------------------------------------------------

/// `@($x)` für JSON-Werte: Array → Elemente, Null → leer, sonst ein Element
fn items(v: Option<&Value>) -> Vec<Value> {
    match v {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(a)) => a.clone(),
        Some(x) => vec![x.clone()],
    }
}

fn js(v: Option<&Value>) -> String {
    v.map(ps_str).unwrap_or_default()
}

/// Join-Creators: höchstens drei Namen
pub fn join_creators(names: &[String]) -> String {
    let mut list: Vec<String> = Vec::new();
    for n in names {
        let s = net_trim(n).to_string();
        if !s.is_empty() && !list.contains(&s) {
            list.push(s);
        }
    }
    if list.is_empty() {
        return String::new();
    }
    let mut out = list[..list.len().min(3)].join("; ");
    if list.len() > 3 {
        out.push_str(" u. a.");
    }
    out
}

/// Get-BestIsbn: ISBN-13 bevorzugt, sonst ISBN-10 umgerechnet
pub fn best_isbn(values: &[String]) -> String {
    let (mut i13, mut i10) = (String::new(), String::new());
    for v in values.iter().take(60) {
        let d = isbn_digits(v);
        if i13.is_empty() && test_isbn13(&d) {
            i13 = d;
        } else if i10.is_empty() && test_isbn10(&d) {
            i10 = d;
        }
    }
    if !i13.is_empty() {
        return i13;
    }
    if !i10.is_empty() {
        return to_isbn13(&i10);
    }
    String::new()
}

/// Get-LanguageLabel: Sprachbezeichnung aus einem 2- oder 3-stelligen Code
pub fn language_label(code: &str) -> String {
    let c = net_trim(code).to_lowercase();
    if c.is_empty() {
        return String::new();
    }
    if crate::log::len_utf16(&c) == 2 {
        if let Some((_, l)) = LANG_CODES2.iter().find(|(k, _)| *k == c) {
            return l.to_string();
        }
    }
    language_name(&c)
}

fn entity(name: &str) -> Option<char> {
    const E: &[(&str, u32)] = &[
        ("quot", 34), ("amp", 38), ("apos", 39), ("lt", 60), ("gt", 62), ("nbsp", 160), ("iexcl", 161), ("cent", 162), ("pound", 163), ("curren", 164), ("yen", 165),
        ("brvbar", 166), ("sect", 167), ("uml", 168), ("copy", 169), ("ordf", 170), ("laquo", 171), ("not", 172), ("shy", 173), ("reg", 174), ("macr", 175),
        ("deg", 176), ("plusmn", 177), ("sup2", 178), ("sup3", 179), ("acute", 180), ("micro", 181), ("para", 182), ("middot", 183), ("cedil", 184),
        ("sup1", 185), ("ordm", 186), ("raquo", 187), ("frac14", 188), ("frac12", 189), ("frac34", 190), ("iquest", 191), ("Agrave", 192), ("Aacute", 193),
        ("Acirc", 194), ("Atilde", 195), ("Auml", 196), ("Aring", 197), ("AElig", 198), ("Ccedil", 199), ("Egrave", 200), ("Eacute", 201), ("Ecirc", 202),
        ("Euml", 203), ("Igrave", 204), ("Iacute", 205), ("Icirc", 206), ("Iuml", 207), ("ETH", 208), ("Ntilde", 209), ("Ograve", 210), ("Oacute", 211),
        ("Ocirc", 212), ("Otilde", 213), ("Ouml", 214), ("times", 215), ("Oslash", 216), ("Ugrave", 217), ("Uacute", 218), ("Ucirc", 219), ("Uuml", 220),
        ("Yacute", 221), ("THORN", 222), ("szlig", 223), ("agrave", 224), ("aacute", 225), ("acirc", 226), ("atilde", 227), ("auml", 228), ("aring", 229),
        ("aelig", 230), ("ccedil", 231), ("egrave", 232), ("eacute", 233), ("ecirc", 234), ("euml", 235), ("igrave", 236), ("iacute", 237), ("icirc", 238),
        ("iuml", 239), ("eth", 240), ("ntilde", 241), ("ograve", 242), ("oacute", 243), ("ocirc", 244), ("otilde", 245), ("ouml", 246), ("divide", 247),
        ("oslash", 248), ("ugrave", 249), ("uacute", 250), ("ucirc", 251), ("uuml", 252), ("yacute", 253), ("thorn", 254), ("yuml", 255), ("OElig", 338),
        ("oelig", 339), ("Scaron", 352), ("scaron", 353), ("Yuml", 376), ("fnof", 402), ("circ", 710), ("tilde", 732), ("Alpha", 913), ("Beta", 914),
        ("Gamma", 915), ("Delta", 916), ("Omega", 937), ("alpha", 945), ("beta", 946), ("gamma", 947), ("delta", 948), ("pi", 960), ("omega", 969),
        ("ensp", 8194), ("emsp", 8195), ("thinsp", 8201), ("zwnj", 8204), ("zwj", 8205), ("lrm", 8206), ("rlm", 8207), ("ndash", 8211), ("mdash", 8212),
        ("lsquo", 8216), ("rsquo", 8217), ("sbquo", 8218), ("ldquo", 8220), ("rdquo", 8221), ("bdquo", 8222), ("dagger", 8224), ("Dagger", 8225),
        ("bull", 8226), ("hellip", 8230), ("permil", 8240), ("prime", 8242), ("Prime", 8243), ("lsaquo", 8249), ("rsaquo", 8250), ("oline", 8254),
        ("frasl", 8260), ("euro", 8364), ("trade", 8482), ("larr", 8592), ("uarr", 8593), ("rarr", 8594), ("darr", 8595), ("harr", 8596), ("minus", 8722),
        ("infin", 8734), ("ne", 8800), ("le", 8804), ("ge", 8805), ("loz", 9674), ("spades", 9824), ("clubs", 9827), ("hearts", 9829), ("diams", 9830),
    ];
    E.iter().find(|(n, _)| *n == name).and_then(|(_, c)| char::from_u32(*c))
}

/// `[System.Net.WebUtility]::HtmlDecode`
pub fn html_decode(t: &str) -> String {
    if !t.contains('&') {
        return t.to_string();
    }
    rx(r"&(#[0-9]{1,7}|#[xX][0-9A-Fa-f]{1,6}|[A-Za-z][A-Za-z0-9]{1,8});")
        .replace_all(t, |c: &regex::Captures| {
            let n = &c[1];
            let ch = if let Some(h) = n.strip_prefix("#x").or_else(|| n.strip_prefix("#X")) {
                u32::from_str_radix(h, 16).ok().and_then(char::from_u32)
            } else if let Some(d) = n.strip_prefix('#') {
                d.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                entity(n)
            };
            ch.map(|x| x.to_string()).unwrap_or_else(|| c[0].to_string())
        })
        .into_owned()
}

/// ConvertFrom-HtmlText: Beschreibungen enthalten bei Google Books teils HTML
pub fn from_html_text(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let t = rx(r"(?i)<(br|/p|/li|/div)[^>]*>").replace_all(text, " ");
    let t = rx(r"<[^>]+>").replace_all(&t, "");
    clear_marc_text(&html_decode(&t))
}

fn rec_obj(pairs: Vec<(&str, Value)>) -> Obj {
    let mut o = Obj::new();
    for (k, v) in pairs {
        o.insert(k.to_string(), v);
    }
    o
}

fn first_publisher(v: Option<&Value>) -> String {
    let mut pub_ = String::new();
    for p in items(v) {
        if pub_.is_empty() && ps_bool(&p) {
            pub_ = if p.is_object() { js(p.get("name")) } else { ps_str(&p) };
        }
    }
    pub_
}

// ---------------------------------------------------------------------------
// Open Library
// ---------------------------------------------------------------------------

/// Get-OlJson
pub async fn get_ol_json(url: &str, max_wait_ms: i64) -> ApiResult<Option<Value>> {
    let hosts = vec!["openlibrary.org".to_string()];
    let r = http_get(url, &HttpGetOpts { max_bytes: 2097152, allowed_hosts: &hosts, accept: "application/json", max_wait_ms, ..Default::default() }).await?;
    if r.status == 404 {
        return Ok(None);
    }
    if r.status == 429 || r.status == 403 {
        crate::throw!("Open Library: Anfragelimit erreicht. Bitte kurz warten.");
    }
    let Some(b) = r.ok_bytes() else {
        crate::throw!("Open Library antwortet mit Status {}.", r.status);
    };
    match serde_json::from_slice::<Value>(b) {
        Ok(v) => Ok(Some(v)),
        Err(_) => crate::throw!("Die Antwort von Open Library ist nicht lesbar."),
    }
}

/// ConvertFrom-OlData: Ausgabe aus der books-API (jscmd=data)
pub fn from_ol_data(d: &Value, source_id: &str) -> Option<Obj> {
    let d = d.as_object()?;
    let mut title = clear_marc_text(&js(d.get("title")));
    if title.is_empty() {
        return None;
    }
    let sub = clear_marc_text(&js(d.get("subtitle")));
    if !sub.is_empty() {
        title = format!("{title} : {sub}");
    }
    let mut names = Vec::new();
    for a in items(d.get("authors")) {
        if let Some(n) = a.get("name").filter(|n| ps_bool(n)) {
            names.push(clear_marc_text(&ps_str(n)));
        }
    }
    let pub_ = first_publisher(d.get("publishers"));
    let mut vals = Vec::new();
    if let Some(ids) = d.get("identifiers").and_then(|i| i.as_object()) {
        for k in ["isbn_13", "isbn_10"] {
            for v in items(ids.get(k)) {
                if ps_bool(&v) {
                    vals.push(ps_str(&v));
                }
            }
        }
    }
    let mut subjects: Vec<String> = Vec::new();
    for s in items(d.get("subjects")) {
        if subjects.len() >= 8 {
            break;
        }
        if let Some(n) = s.get("name").filter(|n| ps_bool(n)) {
            subjects.push(clear_marc_text(&ps_str(n)));
        }
    }
    let pages = if d.get("number_of_pages").map(ps_bool).unwrap_or(false) {
        format!("{} S.", js(d.get("number_of_pages")))
    } else if d.get("pagination").map(ps_bool).unwrap_or(false) {
        limit_text(&clear_marc_text(&js(d.get("pagination"))), 80)
    } else {
        String::new()
    };
    let olid = rx(r"^.*/").replace(&js(d.get("key")), "").to_string();
    Some(rec_obj(vec![
        ("itemType", json!("book")),
        ("title", json!(limit_text(&title, 300))),
        ("creator", json!(limit_text(&join_creators(&names), 200))),
        ("isbn", json!(best_isbn(&vals))),
        ("issn", json!("")),
        ("ean", json!("")),
        ("publisher", json!(limit_text(&clear_marc_text(&pub_), 200))),
        ("pubYear", json!(first_year(&js(d.get("publish_date"))))),
        ("edition", json!("")),
        ("series", json!("")),
        ("pages", json!(pages)),
        ("language", json!("")),
        ("description", json!("")),
        ("subjects", json!(limit_text(&subjects.join("; "), 500))),
        ("sourceId", json!(olid)),
        ("metaSource", json!(source_id)),
    ]))
}

/// ConvertFrom-OlEditionEntry: Ausgabe aus /works/OL…W/editions.json
pub fn from_ol_edition(en: &Value, creator: &str, source_id: &str) -> Option<Obj> {
    let en = en.as_object()?;
    let mut title = clear_marc_text(&js(en.get("title")));
    if title.is_empty() {
        return None;
    }
    let sub = clear_marc_text(&js(en.get("subtitle")));
    if !sub.is_empty() {
        title = format!("{title} : {sub}");
    }
    let mut vals = Vec::new();
    for k in ["isbn_13", "isbn_10"] {
        for v in items(en.get(k)) {
            if ps_bool(&v) {
                vals.push(ps_str(&v));
            }
        }
    }
    let isbn = best_isbn(&vals);
    if isbn.is_empty() {
        return None;
    }
    let pub_ = first_publisher(en.get("publishers"));
    let pages = if en.get("number_of_pages").map(ps_bool).unwrap_or(false) { format!("{} S.", js(en.get("number_of_pages"))) } else { String::new() };
    let mut lang = String::new();
    for l in items(en.get("languages")) {
        if lang.is_empty() && l.is_object() {
            lang = language_label(&rxi("^/languages/").replace(&js(l.get("key")), ""));
        }
    }
    let mut series = String::new();
    for s in items(en.get("series")) {
        if series.is_empty() && ps_bool(&s) {
            series = clear_marc_text(&ps_str(&s));
        }
    }
    let olid = rx(r"^.*/").replace(&js(en.get("key")), "").to_string();
    Some(rec_obj(vec![
        ("itemType", json!("book")),
        ("title", json!(limit_text(&title, 300))),
        ("creator", json!(limit_text(creator, 200))),
        ("isbn", json!(isbn)),
        ("issn", json!("")),
        ("ean", json!("")),
        ("publisher", json!(limit_text(&clear_marc_text(&pub_), 200))),
        ("pubYear", json!(first_year(&js(en.get("publish_date"))))),
        ("edition", json!(limit_text(&clear_marc_text(&js(en.get("edition_name"))), 120))),
        ("series", json!(limit_text(&series, 200))),
        ("pages", json!(pages)),
        ("language", json!(limit_text(&lang, 40))),
        ("description", json!("")),
        ("subjects", json!("")),
        ("sourceId", json!(olid)),
        ("metaSource", json!(source_id)),
    ]))
}

/// Search-OpenLibrarySource
pub async fn search_open_library_source(src: &Value, _item_type: &str, mode: &str, query: &str, author: &str, max: i64) -> ApiResult<SearchResult> {
    let id = src_s(src, "Id");
    let mut records: Vec<Obj> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let q = net_trim(query).to_string();
    let mut digits = isbn_digits(&q);
    let ean_digits = rx(r"[^0-9]").replace_all(&q, "").to_string();
    let mut mode = mode.to_lowercase();
    if mode == "ean" && test_isbn13(&ean_digits) {
        mode = "isbn".into();
        digits = ean_digits;
    }
    if mode == "issn" || mode == "ean" {
        return Ok(SearchResult { total: 0, records });
    }
    if mode == "isbn" {
        let mut isbns: Vec<String> = Vec::new();
        if test_isbn13(&digits) {
            isbns.push(digits.clone());
            let d10 = to_isbn10(&digits);
            if !d10.is_empty() {
                isbns.push(d10);
            }
        } else if test_isbn10(&digits) {
            isbns.push(to_isbn13(&digits));
            isbns.push(digits.clone());
        } else {
            return Ok(SearchResult { total: 0, records });
        }
        let keys = isbns.iter().map(|i| format!("ISBN:{i}")).collect::<Vec<_>>().join(",");
        let j = get_ol_json(&format!("https://openlibrary.org/api/books?format=json&jscmd=data&bibkeys={keys}"), 8000).await?;
        if let Some(Value::Object(o)) = j {
            for (_, v) in o {
                let Some(mut rec) = from_ol_data(&v, &id) else { continue };
                if rec.s("isbn").is_empty() {
                    rec.insert("isbn".into(), json!(isbns[0]));
                }
                if !seen.insert(format!("{}|{}", rec.s("isbn"), rec.s("title"))) {
                    continue;
                }
                records.push(rec);
            }
        }
        return Ok(SearchResult { total: records.len() as i64, records });
    }

    // Titel / Stichwort: Werke suchen, dann je Werk die Ausgaben (mit ISBN, deutsche zuerst)
    let mut u = "https://openlibrary.org/search.json?limit=5&fields=key,title,author_name".to_string();
    if mode == "title" {
        u.push_str(&format!("&title={}", escape_data_string(&limit_text(&q, 150))));
    } else {
        u.push_str(&format!("&q={}", escape_data_string(&limit_text(&q, 150))));
    }
    if !author.is_empty() {
        u.push_str(&format!("&author={}", escape_data_string(&limit_text(author, 80))));
    }
    let j = get_ol_json(&u, 8000).await?;
    let Some(Value::Object(j)) = j else {
        return Ok(SearchResult { total: 0, records });
    };
    if !j.contains_key("docs") {
        return Ok(SearchResult { total: 0, records });
    }
    let mut works = 0;
    let mut last_err = String::new();
    for doc in items(j.get("docs")) {
        if works >= 3 || records.len() as i64 >= max {
            break;
        }
        if !doc.is_object() {
            continue;
        }
        let wk = js(doc.get("key"));
        if !cmatch(&wk, r"^/works/OL[0-9]+W$") {
            continue;
        }
        works += 1;
        let names: Vec<String> = items(doc.get("author_name")).iter().map(ps_str).collect();
        let creator = join_creators(&names);
        let e = match get_ol_json(&format!("https://openlibrary.org{wk}/editions.json?limit=20"), 8000).await {
            Ok(e) => e,
            Err(x) => {
                last_err = x.to_string();
                continue;
            }
        };
        let entries = match &e {
            Some(Value::Object(o)) if o.contains_key("entries") => items(o.get("entries")),
            _ => vec![],
        };
        let mut ger = Vec::new();
        let mut other = Vec::new();
        for en in entries {
            if !en.is_object() {
                continue;
            }
            let is_ger = items(en.get("languages")).iter().any(|l| l.is_object() && ps_eq(&js(l.get("key")), "/languages/ger"));
            if is_ger {
                ger.push(en);
            } else {
                other.push(en);
            }
        }
        let mut per_work = 0;
        for en in ger.iter().chain(other.iter()) {
            if per_work >= 6 || records.len() as i64 >= max {
                break;
            }
            let Some(rec) = from_ol_edition(en, &creator, &id) else { continue };
            if !seen.insert(rec.s("isbn")) {
                continue;
            }
            records.push(rec);
            per_work += 1;
        }
    }
    if records.is_empty() && !last_err.is_empty() {
        return Err(crate::error::ApiError::msg(last_err));
    }
    Ok(SearchResult { total: records.len() as i64, records })
}

// ---------------------------------------------------------------------------
// Google Books
// ---------------------------------------------------------------------------

/// Get-GoogleBooksKey
pub fn google_books_key() -> String {
    let cfg = get_meta_config().in_get("Covers").unwrap_or_default();
    let mut key = String::new();
    let env_name = ps_str(&cfg.in_get("GoogleBooksApiKeyEnv").unwrap_or_default());
    if !env_name.is_empty() {
        key = crate::config::read_secret_env("Library.Metadata.Covers.GoogleBooksApiKeyEnv", &env_name);
    }
    if key.is_empty() {
        key = ps_str(&cfg.in_get("GoogleBooksApiKey").unwrap_or_default());
    }
    net_trim(&key).to_string()
}

/// Invoke-GoogleBooksVolumes
pub async fn google_books_volumes(q: &str, max: i64, fields: &str, max_wait_ms: i64) -> ApiResult<Value> {
    let key = google_books_key();
    let mut u = format!("https://www.googleapis.com/books/v1/volumes?maxResults={max}&q={}&fields={}", escape_data_string(q), escape_data_string(fields));
    if !key.is_empty() {
        u.push_str(&format!("&key={}", escape_data_string(&key)));
    }
    let hosts = vec!["www.googleapis.com".to_string()];
    let r = http_get(&u, &HttpGetOpts { max_bytes: 2097152, allowed_hosts: &hosts, accept: "application/json", max_wait_ms, ..Default::default() }).await?;
    if r.status == 429 || r.status == 403 {
        if !key.is_empty() {
            crate::throw!("Google Books: Kontingent erschöpft oder Schlüssel ungültig.");
        }
        crate::throw!("Google Books: Das gemeinsame Kontingent für Abfragen ohne Schlüssel ist gerade erschöpft. Bitte später erneut versuchen oder eine andere Quelle wählen.");
    }
    let Some(b) = r.ok_bytes() else {
        crate::throw!("Google Books antwortet mit Status {}.", r.status);
    };
    match serde_json::from_slice::<Value>(b) {
        Ok(v) => Ok(v),
        Err(_) => crate::throw!("Die Antwort von Google Books ist nicht lesbar."),
    }
}

/// ConvertFrom-GbVolume
pub fn from_gb_volume(v: &Value, source_id: &str) -> Option<Obj> {
    let v = v.as_object()?;
    let vi = v.get("volumeInfo")?.as_object()?;
    let mut title = clear_marc_text(&js(vi.get("title")));
    if title.is_empty() {
        return None;
    }
    let sub = clear_marc_text(&js(vi.get("subtitle")));
    if !sub.is_empty() {
        title = format!("{title} : {sub}");
    }
    let mut vals = Vec::new();
    let mut issn = String::new();
    for ii in items(vi.get("industryIdentifiers")) {
        if !ii.is_object() {
            continue;
        }
        let t = js(ii.get("type")).to_uppercase();
        if t == "ISBN_13" || t == "ISBN_10" {
            vals.push(js(ii.get("identifier")));
        } else if t == "ISSN" && issn.is_empty() {
            issn = issn_normal(&js(ii.get("identifier")));
        }
    }
    let kind = if js(vi.get("printType")).to_uppercase() == "MAGAZINE" { "magazine" } else { "book" };
    let mut cats: Vec<String> = Vec::new();
    for c in items(vi.get("categories")) {
        if ps_bool(&c) && cats.len() < 6 {
            cats.push(clear_marc_text(&ps_str(&c)));
        }
    }
    let pages = if vi.get("pageCount").map(ps_bool).unwrap_or(false) { format!("{} S.", js(vi.get("pageCount"))) } else { String::new() };
    let authors: Vec<String> = items(vi.get("authors")).iter().map(ps_str).collect();
    Some(rec_obj(vec![
        ("itemType", json!(kind)),
        ("title", json!(limit_text(&title, 300))),
        ("creator", json!(limit_text(&join_creators(&authors), 200))),
        ("isbn", json!(best_isbn(&vals))),
        ("issn", json!(issn)),
        ("ean", json!("")),
        ("publisher", json!(limit_text(&clear_marc_text(&js(vi.get("publisher"))), 200))),
        ("pubYear", json!(first_year(&js(vi.get("publishedDate"))))),
        ("edition", json!("")),
        ("series", json!("")),
        ("pages", json!(pages)),
        ("language", json!(limit_text(&language_label(&js(vi.get("language"))), 40))),
        ("description", json!(limit_text(&from_html_text(&js(vi.get("description"))), 4000))),
        ("subjects", json!(limit_text(&cats.join("; "), 500))),
        ("sourceId", json!(js(v.get("id")))),
        ("metaSource", json!(source_id)),
    ]))
}

/// Search-GoogleBooksSource
pub async fn search_google_books_source(src: &Value, _item_type: &str, mode: &str, query: &str, author: &str, max: i64) -> ApiResult<SearchResult> {
    let id = src_s(src, "Id");
    let mut records: Vec<Obj> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let q = net_trim(query).to_string();
    let ean_digits = rx(r"[^0-9]").replace_all(&q, "").to_string();
    let mut mode = mode.to_lowercase();
    if mode == "ean" && test_isbn13(&ean_digits) {
        mode = "isbn".into();
    }
    let gq = match mode.as_str() {
        "isbn" => {
            let d = isbn_digits(&q);
            if test_isbn13(&d) {
                format!("isbn:{d}")
            } else if test_isbn10(&d) {
                format!("isbn:{}", to_isbn13(&d))
            } else {
                String::new()
            }
        }
        "issn" | "ean" => String::new(),
        _ => {
            let t = net_trim(&rx(r#"["\\]"#).replace_all(&q, " ")).to_string();
            let mut g = if mode == "title" { format!("intitle:\"{t}\"") } else { t };
            let a = net_trim(&rx(r#"["\\]"#).replace_all(author, " ")).to_string();
            if !a.is_empty() {
                g.push_str(&format!(" inauthor:\"{a}\""));
            }
            g
        }
    };
    if gq.is_empty() {
        return Ok(SearchResult { total: 0, records });
    }
    let fields = "totalItems,items(id,volumeInfo(title,subtitle,authors,publisher,publishedDate,description,industryIdentifiers,pageCount,categories,language,printType))";
    let j = google_books_volumes(&gq, max, fields, 8000).await?;
    let mut total = 0i64;
    if let Value::Object(o) = &j {
        if o.contains_key("items") {
            for it in items(o.get("items")) {
                let Some(rec) = from_gb_volume(&it, &id) else { continue };
                if !seen.insert(format!("{}|{}|{}", rec.s("isbn"), rec.s("title").to_lowercase(), rec.s("pubYear"))) {
                    continue;
                }
                records.push(rec);
            }
        }
        if o.get("totalItems").map(ps_bool).unwrap_or(false) {
            total = ps_long0(&o["totalItems"]);
        }
    }
    if total < records.len() as i64 {
        total = records.len() as i64;
    }
    Ok(SearchResult { total, records })
}

// ---------------------------------------------------------------------------
// Sammelsuche
// ---------------------------------------------------------------------------

/// Get-MetaMergeKeys: ISBN (als ISBN-13), EAN, ISSN; ohne Kennung ersatzweise Titel und Jahr
pub fn merge_keys(r: &Obj) -> Vec<String> {
    let mut keys = get_meta_cache_keys(&r.s("isbn"), &r.s("issn"), &r.s("ean"));
    if keys.is_empty() {
        let t = rx(r"[^\p{L}\p{N}]+").replace_all(&r.s("title").to_lowercase(), "").to_string();
        if !t.is_empty() {
            keys.push(format!("title:{t}|{}", r.s("pubYear")));
        }
    }
    keys
}

/// Get-SourceShortLabel: „Deutsche Nationalbibliothek (SRU)“ → „Deutsche Nationalbibliothek“
pub fn source_short_label(src: &Value) -> String {
    let l = src_s(src, "Label");
    if l.is_empty() {
        return src_s(src, "Id");
    }
    let s = net_trim(&rx(r"\s*\([^)]*\)\s*$").replace(&l, "")).to_string();
    if !s.is_empty() {
        s
    } else {
        l
    }
}

/// Merge-MetaRecord: füllt Lücken von `base` aus `other`; Beschreibung: die längere; Schlagwörter: Vereinigung
pub fn merge_record(base: &mut Obj, other: &Obj) {
    for f in ["itemType", "title", "creator", "isbn", "issn", "ean", "publisher", "pubYear", "edition", "series", "pages", "language"] {
        if base.s(f).is_empty() && !other.s(f).is_empty() {
            base.insert(f.to_string(), other.v(f));
        }
    }
    if crate::log::len_utf16(&other.s("description")) > crate::log::len_utf16(&base.s("description")) {
        base.insert("description".into(), other.v("description"));
    }
    let b = other.s("subjects");
    if !b.is_empty() {
        let mut seen: HashSet<String> = HashSet::new();
        let mut list: Vec<String> = Vec::new();
        for s in format!("{};{b}", base.s("subjects")).split(';') {
            let t = net_trim(s).to_string();
            if !t.is_empty() && seen.insert(t.to_lowercase()) {
                list.push(t);
            }
        }
        base.insert("subjects".into(), json!(limit_text(&list.join("; "), 500)));
    }
}

pub struct SourceGroup {
    pub source: Value,
    pub records: Vec<Obj>,
}

struct Entry {
    rec: Obj,
    labels: Vec<String>,
}

/// Merge-MetaGroups: zusammengeführte Sätze (höchstens `max`) und Zahl der verschiedenen Titel
pub fn merge_groups(groups: &[SourceGroup], item_type: &str, max: usize) -> (Vec<Obj>, usize) {
    let mut entries: Vec<Entry> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for g in groups {
        let label = source_short_label(&g.source);
        for r in &g.records {
            let keys = merge_keys(r);
            let hit = keys.iter().find_map(|k| index.get(&k.to_lowercase()).copied());
            let i = match hit {
                None => {
                    entries.push(Entry { rec: r.clone(), labels: vec![] });
                    entries.len() - 1
                }
                Some(i) => {
                    merge_record(&mut entries[i].rec, r);
                    i
                }
            };
            if !entries[i].labels.contains(&label) {
                entries[i].labels.push(label.clone());
            }
            for k in &keys {
                index.entry(k.to_lowercase()).or_insert(i);
            }
        }
    }
    let distinct = entries.len();
    let is_type = |e: &Entry| !item_type.is_empty() && ps_eq(&e.rec.s("itemType"), item_type);
    let mut buckets: [Vec<usize>; 4] = Default::default();
    for (i, e) in entries.iter().enumerate() {
        let b = match (e.labels.len() > 1, is_type(e)) {
            (true, true) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (false, false) => 3,
        };
        buckets[b].push(i);
    }
    let mut out = Vec::new();
    for b in &buckets {
        for &i in b {
            if out.len() >= max {
                break;
            }
            let mut rec = entries[i].rec.clone();
            rec.insert("sources".into(), json!(entries[i].labels));
            out.push(rec);
        }
    }
    (out, distinct)
}

/// Beantwortet die Quelle Sätze dieser Grundart? (Eine Quelle ohne Angabe „Types“ beantwortet alle; ohne Grundart gilt jede.)
pub fn source_serves_type(src: &Value, item_type: &str) -> bool {
    let types: Vec<String> = items(src.in_get("Types").as_ref()).iter().filter(|t| ps_bool(t)).map(ps_str).collect();
    item_type.is_empty() || types.is_empty() || ps_in(item_type, &types)
}

pub struct AllResult {
    pub total: i64,
    pub records: Vec<Obj>,
    pub warnings: Vec<Value>,
}

/// Search-MetaAll: alle passenden Quellen nacheinander befragen und die Treffer zusammenführen
pub async fn search_meta_all(item_type: &str, mode: &str, query: &str, author: &str) -> ApiResult<AllResult> {
    let sw = std::time::Instant::now();
    let budget_ms = 30000u128;
    let mut groups: Vec<SourceGroup> = Vec::new();
    let mut warnings: Vec<Value> = Vec::new();
    let mut asked = 0;
    let mut last_msg = String::new();
    for s in get_meta_sources() {
        if !source_serves_type(&s, item_type) {
            continue;
        }
        let label = source_short_label(&s);
        if sw.elapsed().as_millis() > budget_ms {
            warnings.push(json!({ "source": src_s(&s, "Id"), "label": label, "message": "nicht befragt (Zeitbudget der Sammelsuche aufgebraucht)" }));
            continue;
        }
        asked += 1;
        match search_meta_source(&s, item_type, mode, query, author).await {
            Ok(res) => groups.push(SourceGroup { source: s.clone(), records: res.records }),
            Err(e) => {
                last_msg = limit_text(&e.to_string(), 200);
                crate::log_warn!("Sammelsuche, Quelle {}: {}", src_s(&s, "Id"), last_msg);
                warnings.push(json!({ "source": src_s(&s, "Id"), "label": label, "message": last_msg }));
            }
        }
    }
    if asked == 0 {
        crate::throw!("Für diese Grundart ist keine Katalogquelle eingerichtet.");
    }
    if groups.is_empty() {
        crate::throw!("Keine Quelle hat geantwortet. {last_msg}");
    }
    let (records, distinct) = merge_groups(&groups, item_type, 25);
    Ok(AllResult { total: distinct as i64, records, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(join_creators(&["A".into(), " A ".into(), "B".into(), "C".into(), "D".into()]), "A; B; C u. a.");
        assert_eq!(best_isbn(&["x".into(), "3446176454".into(), "9783446176454".into()]), "9783446176454");
        assert_eq!(language_label("de"), "Deutsch");
        assert_eq!(language_label("ger"), "Deutsch");
        assert_eq!(language_label("xx"), "xx");
        assert_eq!(from_html_text("<p>Ein &quot;Buch&quot;</p><br/>über &auml;&#228;&#xE4; &amp; mehr&unknown;"), "Ein \"Buch\" über äää & mehr&unknown;");
        assert_eq!(source_short_label(&json!({"Label": "Deutsche Nationalbibliothek (SRU)"})), "Deutsche Nationalbibliothek");
    }

    #[test]
    fn merge() {
        let mk = |isbn: &str, title: &str, desc: &str, subj: &str, publisher: &str| {
            rec_obj(vec![("itemType", json!("book")), ("title", json!(title)), ("isbn", json!(isbn)), ("description", json!(desc)), ("subjects", json!(subj)), ("publisher", json!(publisher))])
        };
        let g = vec![
            SourceGroup { source: json!({"Id": "dnb", "Label": "DNB (SRU)"}), records: vec![mk("9783446176454", "Raupe", "kurz", "Tiere", ""), mk("", "Nur hier", "", "", "")] },
            SourceGroup { source: json!({"Id": "ol", "Label": "Open Library"}), records: vec![mk("3446176454", "Raupe!", "eine längere Beschreibung", "tiere; Natur", "Hanser")] },
        ];
        let (out, distinct) = merge_groups(&g, "book", 25);
        assert_eq!(distinct, 2);
        assert_eq!(out[0]["title"], "Raupe");
        assert_eq!(out[0]["publisher"], "Hanser");
        assert_eq!(out[0]["description"], "eine längere Beschreibung");
        assert_eq!(out[0]["subjects"], "Tiere; Natur");
        assert_eq!(out[0]["sources"], json!(["DNB", "Open Library"]));
        assert_eq!(out[1]["sources"], json!(["DNB"]));
    }
}
