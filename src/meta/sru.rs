//! Suche (Meta.ps1, Abschnitt 4): CQL-Aufbau, SRU-Client und gemeinsamer Einstieg `Search-MetaSource`.

use super::http_client::{escape_data_string, http_get, url_host, HttpGetOpts};
use super::marc::{from_marc21, from_marcxml_node, from_unimarc, inner_text, parse_safe_xml, xml_text, MarcRecord};
use super::*;
use crate::error::{ApiError, ApiResult};
use crate::util::*;
use std::collections::{HashMap, HashSet};

/// Ergebnis einer Abfrage (`@{ Total; Records }`)
#[derive(Debug, Default)]
pub struct RawResult {
    pub total: i64,
    pub records: Vec<MarcRecord>,
}

#[derive(Debug, Default)]
pub struct SearchResult {
    pub total: i64,
    pub records: Vec<Obj>,
}

/// Format-CqlTerm
pub fn format_cql_term(v: &str) -> String {
    let v = rx(r#"[\*\?\^\x00-\x1F"\\]"#).replace_all(v, " ");
    let v = rx(r"\s+").replace_all(&v, " ");
    format!("\"{}\"", net_trim(&v))
}

/// Get-SearchWords
pub fn search_words(text: &str, max: usize) -> Vec<String> {
    let mut w = Vec::new();
    let t = rx(r#"[\*\?\^\x00-\x1F"\\()]"#).replace_all(text, " ");
    for p in rx(r"\s+").split(&t) {
        if !p.is_empty() && w.len() < max {
            w.push(p.to_string());
        }
    }
    w
}

/// Get-SourceIndexMap
pub fn source_index_map(src: &Value) -> HashMap<String, String> {
    let mut d = src_s(src, "Dialect");
    if d.is_empty() || cql_dialect(&d).is_none() {
        d = "generic".into();
    }
    let mut map: HashMap<String, String> = cql_dialect(&d).unwrap_or_default().iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    if let Some(Value::Object(ix)) = src.in_get("Indexes") {
        for (k, v) in ix {
            let key = map.keys().find(|x| ps_eq(x, &k)).cloned().unwrap_or(k);
            map.insert(key, ps_str(&v));
        }
    }
    map
}

/// New-CqlQuery
pub fn new_cql_query(src: &Value, mode: &str, query: &str, author: &str) -> ApiResult<String> {
    let ix = source_index_map(src);
    let g = |k: &str| ix.get(k).cloned().unwrap_or_default();
    let q = crate::log::truncate_utf16(net_trim(query), 200).to_string();
    match mode.to_lowercase().as_str() {
        "isbn" => {
            let d = isbn_digits(&q);
            let mut alts: Vec<String> = Vec::new();
            if test_isbn13(&d) {
                alts.push(d.clone());
                let d10 = to_isbn10(&d);
                if !d10.is_empty() {
                    alts.push(d10);
                }
            } else if test_isbn10(&d) {
                alts.push(to_isbn13(&d));
                alts.push(d);
            } else {
                alts.push(d);
            }
            Ok(format!("({})", alts.iter().map(|a| format!("{}={}", g("isbn"), format_cql_term(a))).collect::<Vec<_>>().join(" or ")))
        }
        "issn" => {
            let mut n = issn_normal(&q);
            if n.is_empty() {
                n = q.clone();
            }
            Ok(format!("({}={} or {}={})", g("issn"), format_cql_term(&n), g("issn"), format_cql_term(&rxi("-").replace_all(&n, ""))))
        }
        "ean" => Ok(format!("{}={}", g("ean"), format_cql_term(&rx(r"[^0-9]").replace_all(&q, "")))),
        _ => {
            let mut parts: Vec<String> = Vec::new();
            let field = if ps_eq(mode, "title") { g("title") } else { g("any") };
            for w in search_words(&q, 6) {
                parts.push(format!("{field}={}", format_cql_term(&w)));
            }
            if !author.is_empty() {
                for w in search_words(author, 3) {
                    parts.push(format!("{}={}", g("author"), format_cql_term(&w)));
                }
            }
            if parts.is_empty() {
                stop_api!(400, "Bitte geben Sie einen Suchbegriff ein.");
            }
            Ok(parts.join(" and "))
        }
    }
}

/// Invoke-SruSearch
pub async fn sru_search(src: &Value, cql: &str, max_records: i64) -> ApiResult<RawResult> {
    let mut schema = src_s(src, "RecordSchema");
    if schema.is_empty() {
        schema = "marcxml".into();
    }
    let mut version = src_s(src, "Version");
    if version.is_empty() {
        version = "1.1".into();
    }
    let pairs = [("version", version), ("operation", "searchRetrieve".to_string()), ("query", cql.to_string()), ("recordSchema", schema), ("maximumRecords", max_records.to_string()), ("startRecord", "1".to_string())];
    let qs = pairs.iter().map(|(k, v)| format!("{}={}", escape_data_string(k), escape_data_string(v))).collect::<Vec<_>>().join("&");
    let base = src_s(src, "Url");
    let url = format!("{base}{}{qs}", if base.contains('?') { "&" } else { "?" });
    let src_host = super::http_client::parse_url(&base).map(|u| url_host(&u))?;
    let hosts = vec![src_host];
    let r = http_get(&url, &HttpGetOpts { max_bytes: 8388608, allowed_hosts: &hosts, accept: "text/xml, application/xml;q=0.9", ..Default::default() }).await?;
    let Some(bytes) = r.ok_bytes() else {
        crate::throw!("Der Katalogdienst hat mit HTTP-Status {} geantwortet.", r.status);
    };
    let text = xml_text(bytes);
    let doc = parse_safe_xml(&text).map_err(|_| ApiError::msg("Die Antwort des Katalogdienstes ist kein gültiges XML."))?;
    let named = |n: &roxmltree::Node, name: &str| n.is_element() && n.tag_name().name() == name;
    let diag = doc.descendants().filter(|n| named(n, "diagnostics")).flat_map(|d| d.children().filter(|c| named(c, "diagnostic")).collect::<Vec<_>>()).next();
    if let Some(diag) = diag {
        let mut msg = String::new();
        for name in ["message", "details"] {
            if let Some(n) = diag.children().find(|c| named(c, name)) {
                let t = inner_text(n);
                if !t.is_empty() {
                    msg.push(' ');
                    msg.push_str(&t);
                }
            }
        }
        crate::throw!("Der Katalogdienst meldet einen Fehler:{}", if msg.is_empty() { " unbekannt".to_string() } else { msg });
    }
    let mut total = 0i64;
    if let Some(nr) = doc.descendants().find(|n| named(n, "numberOfRecords")) {
        if let Ok(v) = net_trim(&inner_text(nr)).parse::<i32>() {
            total = v as i64;
        }
    }
    let mut recs = Vec::new();
    for rd in doc.descendants().filter(|n| named(n, "recordData")) {
        for r in rd.children().filter(|c| named(c, "record")) {
            recs.push(from_marcxml_node(r));
        }
    }
    Ok(RawResult { total, records: recs })
}

/// Search-MetaSource: Quelle abfragen, Treffer in Katalogsätze umwandeln, passende Grundarten zuerst
pub async fn search_meta_source(src: &Value, item_type: &str, mode: &str, query: &str, author: &str) -> ApiResult<SearchResult> {
    let mr = src.in_get("MaxRecords").filter(ps_bool).unwrap_or_else(|| get_meta_config().in_get("MaxRecords").unwrap_or_default());
    let max = ps_long0(&mr).clamp(1, 25);
    let protocol = src_s(src, "Protocol").to_lowercase();
    if protocol == "openlibrary" {
        return super::open::search_open_library_source(src, item_type, mode, query, author, max).await;
    }
    if protocol == "googlebooks" {
        return super::open::search_google_books_source(src, item_type, mode, query, author, max).await;
    }
    let raw = if protocol == "z3950" {
        super::z3950::z3950_search(src, mode, query, author, max).await?
    } else {
        let cql = new_cql_query(src, mode, query, author)?;
        sru_search(src, &cql, max).await?
    };
    let unimarc = src_s(src, "RecordSyntax").to_lowercase() == "unimarc";
    let sid = src_s(src, "Id");
    let mut items: Vec<Obj> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for rec in &raw.records {
        let n = if unimarc { from_unimarc(rec, &sid) } else { from_marc21(rec, &sid) };
        let Some(n) = n else { continue };
        let key = format!("{}|{}|{}|{}|{}", n.s("isbn"), n.s("issn"), n.s("ean"), n.s("title").to_lowercase(), n.s("pubYear"));
        if !seen.insert(key.to_lowercase()) {
            continue;
        }
        items.push(n);
    }
    let (mut all, rest): (Vec<Obj>, Vec<Obj>) = items.into_iter().partition(|n| !item_type.is_empty() && ps_eq(&n.s("itemType"), item_type));
    all.extend(rest);
    Ok(SearchResult { total: raw.total, records: all })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cql() {
        let dnb = json!({"Id": "dnb", "Dialect": "dnb"});
        assert_eq!(new_cql_query(&dnb, "isbn", "3-446-17645-4", "").unwrap(), "(num=\"9783446176454\" or num=\"3446176454\")");
        assert_eq!(new_cql_query(&dnb, "issn", "0028-0836", "").unwrap(), "(num=\"0028-0836\" or num=\"00280836\")");
        assert_eq!(new_cql_query(&json!({}), "any", "kleine \"Raupe\" (Carle)", "Eric").unwrap(), "cql.serverChoice=\"kleine\" and cql.serverChoice=\"Raupe\" and cql.serverChoice=\"Carle\" and dc.creator=\"Eric\"");
        assert_eq!(new_cql_query(&json!({"Dialect": "k10plus", "Indexes": {"title": "pica.tst"}}), "title", "Raupe", "").unwrap(), "pica.tst=\"Raupe\"");
        assert!(new_cql_query(&dnb, "any", " ** ", "").is_err());
    }
}
