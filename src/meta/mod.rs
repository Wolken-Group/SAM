//! Katalogdaten aus dem Netz (Meta.ps1 und Nachbarn): Konfiguration und gemeinsame Helfer.

pub mod cache;
pub mod compare;
pub mod covers;
pub mod http_client;
pub mod image_search;
pub mod manager;
pub mod marc;
pub mod open;
pub mod sru;
pub mod sync;
pub mod z3950;

pub use sync::sync_tick;

/// CQL-Dialekte der SRU-Quellen (`$script:CqlDialects`): Indexnamen je Suchfeld
pub const CQL_DIALECTS: &[(&str, &[(&str, &str)])] = &[
    ("dnb", &[("isbn", "num"), ("issn", "num"), ("ean", "num"), ("title", "tit"), ("author", "per"), ("any", "woe")]),
    ("generic", &[("isbn", "bath.isbn"), ("issn", "bath.issn"), ("ean", "bath.standardIdentifier"), ("title", "dc.title"), ("author", "dc.creator"), ("any", "cql.serverChoice")]),
    ("k10plus", &[("isbn", "pica.isb"), ("issn", "pica.iss"), ("ean", "pica.num"), ("title", "pica.tit"), ("author", "pica.per"), ("any", "pica.all")]),
    ("zdb", &[("isbn", "num"), ("issn", "iss"), ("ean", "num"), ("title", "tit"), ("author", "per"), ("any", "woe")]),
];

pub fn cql_dialect(name: &str) -> Option<&'static [(&'static str, &'static str)]> {
    CQL_DIALECTS.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
}

/// Gemeinsamer HTTP-Client der Katalogabrufe (`$global:Bib.HttpClient`); wird bei geänderter Kennung/Zeitlimit neu erzeugt
pub static HTTP_CLIENT: once_cell::sync::Lazy<parking_lot::RwLock<Option<reqwest::Client>>> = once_cell::sync::Lazy::new(|| parking_lot::RwLock::new(None));

/// Wie HTTP_CLIENT, löst Namen aber nur zu Adressen im öffentlichen Internet auf (Abrufe frei gewählter Bildadressen)
pub static PUBLIC_HTTP_CLIENT: once_cell::sync::Lazy<parking_lot::RwLock<Option<reqwest::Client>>> = once_cell::sync::Lazy::new(|| parking_lot::RwLock::new(None));

pub fn reset_http_client() {
    *HTTP_CLIENT.write() = None;
    *PUBLIC_HTTP_CLIENT.write() = None;
}

use crate::config::cfg_at;
use crate::state::cfg;
use crate::util::*;
use serde_json::Value;

/// Get-MetaConfig: Library.Metadata
pub fn get_meta_config() -> Value {
    cfg_at(&cfg(), "Library.Metadata")
}

#[derive(Debug, Clone, Copy)]
pub struct ImageSpec {
    pub width: i64,
    pub height: i64,
    pub quality: f64,
}

/// Get-ImageSpec: Zielformat für Titelbilder
pub fn get_image_spec() -> ImageSpec {
    let c = cfg_at(&cfg(), "Library.ImageFormat");
    let (mut w, mut h, mut q) = (400i64, 600i64, 85i64);
    if c.is_object() {
        let get = |k: &str| c.in_get(k).filter(|v| !v.is_null()).map(|v| ps_long0(&v));
        if let Some(v) = get("Width") {
            if (100..=2000).contains(&v) {
                w = v;
            }
        }
        if let Some(v) = get("Height") {
            if (100..=3000).contains(&v) {
                h = v;
            }
        }
        if let Some(v) = get("Quality") {
            if (40..=100).contains(&v) {
                q = v;
            }
        }
    }
    ImageSpec { width: w, height: h, quality: q as f64 / 100.0 }
}

// ---------------------------------------------------------------------------
// ISBN / ISSN / EAN
// ---------------------------------------------------------------------------

/// ConvertTo-IsbnDigits
pub fn isbn_digits(v: &str) -> String {
    rx(r"[^0-9Xx]").replace_all(v, "").to_uppercase()
}

fn dig(c: u8) -> u32 {
    (c as char).to_digit(10).unwrap_or(0)
}

/// Test-Isbn10
pub fn test_isbn10(d: &str) -> bool {
    if !cmatch(d, r"^[0-9]{9}[0-9X]$") {
        return false;
    }
    let mut sum = 0u32;
    for (i, c) in d.bytes().enumerate() {
        let v = if c == b'X' { 10 } else { dig(c) };
        sum += v * (10 - i as u32);
    }
    sum.is_multiple_of(11)
}

/// Get-Ean13CheckDigit
pub fn ean13_check_digit(first12: &str) -> u32 {
    let mut sum = 0u32;
    for (i, c) in first12.bytes().take(12).enumerate() {
        let w = if i % 2 == 1 { 3 } else { 1 };
        sum += dig(c) * w;
    }
    (10 - (sum % 10)) % 10
}

/// Test-Ean13: gültige 13-stellige Nummer (ISBN-13 und EAN-13 haben dieselbe Prüfziffer)
pub fn test_ean13(d: &str) -> bool {
    if !cmatch(d, r"^[0-9]{13}$") {
        return false;
    }
    ean13_check_digit(&d[..12]) == dig(d.as_bytes()[12])
}

/// Test-Isbn13
pub fn test_isbn13(d: &str) -> bool {
    cmatch(d, r"^97[89][0-9]{10}$") && test_ean13(d)
}

/// ConvertTo-Isbn13
pub fn to_isbn13(d10: &str) -> String {
    if !test_isbn10(d10) {
        return String::new();
    }
    let b = format!("978{}", &d10[..9]);
    let c = ean13_check_digit(&b);
    format!("{b}{c}")
}

/// ConvertTo-Isbn10
pub fn to_isbn10(d13: &str) -> String {
    if !test_isbn13(d13) || !d13.starts_with("978") {
        return String::new();
    }
    let b = &d13[3..12];
    let mut sum = 0u32;
    for (i, c) in b.bytes().enumerate() {
        sum += dig(c) * (10 - i as u32);
    }
    let chk = (11 - (sum % 11)) % 11;
    if chk == 10 {
        return format!("{b}X");
    }
    format!("{b}{chk}")
}

/// ConvertTo-IssnNormal: „1234-5679“ oder leer
pub fn issn_normal(v: &str) -> String {
    let d = rx(r"[^0-9Xx]").replace_all(v, "").to_uppercase();
    if !cmatch(&d, r"^[0-9]{7}[0-9X]$") {
        return String::new();
    }
    let mut sum = 0u32;
    for (i, c) in d.bytes().take(7).enumerate() {
        sum += dig(c) * (8 - i as u32);
    }
    let chk = (11 - (sum % 11)) % 11;
    let cc = if chk == 10 { "X".to_string() } else { chk.to_string() };
    if cc != d[7..8] {
        return String::new();
    }
    format!("{}-{}", &d[..4], &d[4..])
}

/// ISBN-Varianten für Abfragen: ISBN-13 und ISBN-10 (sofern gültig)
pub fn isbn_alternatives(raw: &str) -> Vec<String> {
    let d = isbn_digits(raw);
    let mut out = Vec::new();
    if test_isbn13(&d) {
        out.push(d.clone());
        let x = to_isbn10(&d);
        if !x.is_empty() {
            out.push(x);
        }
    } else if test_isbn10(&d) {
        out.push(to_isbn13(&d));
        out.push(d);
    }
    out
}

/// Resolve-MetaMode: Eingabe einer Suchart zuordnen (isbn | issn | ean | any)
pub fn resolve_meta_mode(mode: &str, query: &str) -> String {
    if !mode.is_empty() && !ps_eq(mode, "auto") {
        return mode.to_string();
    }
    let q = net_trim(query);
    let digits = isbn_digits(q);
    if imatch(q, r"^[0-9Xx\s-]+$") {
        if test_isbn13(&digits) || test_isbn10(&digits) {
            return "isbn".into();
        }
        if !issn_normal(q).is_empty() {
            return "issn".into();
        }
        if imatch(&digits, r"^[0-9]{12,13}$") {
            return "ean".into();
        }
    }
    "any".into()
}

/// Limit-Text: auf `max` Zeichen kürzen (mit Auslassungszeichen)
pub fn limit_text(t: &str, max: usize) -> String {
    if crate::log::len_utf16(t) <= max {
        return t.to_string();
    }
    format!("{}…", crate::log::truncate_utf16(t, max.saturating_sub(1)).trim_end())
}

/// Get-MetaSources: aktive Quellen mit Id
pub fn get_meta_sources() -> Vec<Value> {
    let mut out = Vec::new();
    for s in as_list(&get_meta_config().in_get("Sources").unwrap_or_default()) {
        if !s.is_object() {
            continue;
        }
        if s.in_has("Enabled") && !ps_bool(&s.in_get("Enabled").unwrap_or_default()) {
            continue;
        }
        if ps_str(&s.in_get("Id").unwrap_or_default()).is_empty() {
            continue;
        }
        out.push(s);
    }
    out
}

/// Get-MetaSource
pub fn get_meta_source(id: &str) -> Option<Value> {
    get_meta_sources().into_iter().find(|s| ps_eq(&ps_str(&s.in_get("Id").unwrap_or_default()), id))
}

/// Feldwert einer Quelle (Hashtable-Zugriff ohne Groß-/Kleinschreibung) als Text
pub fn src_s(src: &Value, key: &str) -> String {
    ps_str(&src.in_get(key).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isbn_issn_ean() {
        assert!(test_isbn10("3446176454"));
        assert!(test_isbn10("080442957X"));
        assert!(!test_isbn10("3446176455"));
        assert_eq!(to_isbn13("3446176454"), "9783446176454");
        assert_eq!(to_isbn10("9783446176454"), "3446176454");
        assert_eq!(to_isbn10("9780804429573"), "080442957X");
        assert!(test_isbn13("9783446176454"));
        assert_eq!(issn_normal("0028-0836"), "0028-0836");
        assert_eq!(issn_normal("00280837"), "");
        assert_eq!(issn_normal("2434-561x"), "2434-561X");
        assert_eq!(resolve_meta_mode("auto", " 978-3-446-17645-4 "), "isbn");
        assert_eq!(resolve_meta_mode("", "0028-0836"), "issn");
        assert_eq!(resolve_meta_mode("", "4006381333931"), "ean");
        assert_eq!(resolve_meta_mode("", "Die Raupe"), "any");
        assert_eq!(resolve_meta_mode("title", "x"), "title");
        assert_eq!(limit_text("abcdef", 4), "abc…");
        assert_eq!(limit_text("ab  cdef", 4), "ab…");
        assert_eq!(isbn_alternatives("3-446-17645-4"), vec!["9783446176454".to_string(), "3446176454".to_string()]);
    }
}
