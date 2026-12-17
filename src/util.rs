//! Gemeinsame Hilfsfunktionen (Common.ps1): Eingabeprüfung, PowerShell-Umwandlungen, CSV, Suche, Kryptografie.

use crate::error::{ApiError, ApiResult};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::HashMap;

pub type Obj = Map<String, Value>;

// ---------------------------------------------------------------------------
// Reguläre Ausdrücke (zwischengespeichert)
// ---------------------------------------------------------------------------
static RX_CACHE: Lazy<Mutex<HashMap<String, &'static Regex>>> = Lazy::new(|| Mutex::new(HashMap::new()));

/// Regex wie in PowerShell `-cmatch` (Groß-/Kleinschreibung beachten). Wird einmal übersetzt und gemerkt.
pub fn rx(pattern: &str) -> &'static Regex {
    let mut c = RX_CACHE.lock();
    if let Some(r) = c.get(pattern) {
        return r;
    }
    let r: &'static Regex = Box::leak(Box::new(Regex::new(pattern).unwrap_or_else(|e| panic!("Regex {pattern}: {e}"))));
    c.insert(pattern.to_string(), r);
    r
}

/// Regex wie in PowerShell `-match` (ohne Groß-/Kleinschreibung).
pub fn rxi(pattern: &str) -> &'static Regex {
    rx(&format!("(?i){pattern}"))
}

/// `-cmatch`
pub fn cmatch(s: &str, pattern: &str) -> bool {
    rx(pattern).is_match(s)
}
/// `-match`
pub fn imatch(s: &str, pattern: &str) -> bool {
    rxi(pattern).is_match(s)
}

// ---------------------------------------------------------------------------
// PowerShell-Umwandlungen für JSON-Werte
// ---------------------------------------------------------------------------

/// Zahl wie .NET `ToString()` (Ganzzahlen ohne Nachkommastellen, Double kürzeste Darstellung).
pub fn num_to_ps_string(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        return i.to_string();
    }
    if let Some(u) = n.as_u64() {
        return u.to_string();
    }
    let raw = n.to_string();
    // Ganzzahl außerhalb von Int64 (BigInteger in PowerShell)
    if raw.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return raw;
    }
    match n.as_f64() {
        Some(f) => fmt_double(f),
        None => raw,
    }
}

/// Double wie .NET Core (`R`): 5 statt 5.0, 0.1, 1E+21.
pub fn fmt_double(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "∞".into() } else { "-∞".into() };
    }
    if f.fract() == 0.0 && f.abs() < 1e15 {
        return format!("{}", f as i64);
    }
    let a = f.abs();
    if !(1e-5..1e15).contains(&a) {
        // Exponentialschreibweise wie .NET: 1E+21, 1E-07
        let s = format!("{:E}", f);
        if let Some((m, e)) = s.split_once('E') {
            let ei: i32 = e.parse().unwrap_or(0);
            let sign = if ei < 0 { '-' } else { '+' };
            return format!("{m}E{sign}{:02}", ei.abs());
        }
        return s;
    }
    format!("{}", f)
}

/// `[string]$v` in PowerShell.
pub fn ps_str(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Bool(b) => if *b { "True".into() } else { "False".into() },
        Value::Number(n) => num_to_ps_string(n),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(ps_str).collect::<Vec<_>>().join(" "),
        Value::Object(_) => "System.Collections.Hashtable".into(),
    }
}

/// `[bool]$v` in PowerShell.
pub fn ps_bool(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => match a.len() {
            0 => false,
            1 => ps_bool(&a[0]),
            _ => true,
        },
        Value::Object(_) => true,
    }
}

/// .NET `Math.Round` (kaufmännisch zur geraden Zahl, wie `[int]` auf Double).
pub fn round_half_even(f: f64) -> f64 {
    let r = f.round();
    if (f - f.trunc()).abs() == 0.5 {
        let t = f.trunc();
        if (t as i64) % 2 == 0 { t } else { r }
    } else {
        r
    }
}

/// `[long]$v` bzw. `[int]$v` (ohne Bereichsprüfung). Ungültige Texte liefern `None` (PowerShell würde werfen).
pub fn ps_long(v: &Value) -> Option<i64> {
    match v {
        Value::Null => Some(0),
        Value::Bool(b) => Some(*b as i64),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| round_half_even(f) as i64)),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                return Some(0);
            }
            parse_net_int(t).or_else(|| t.parse::<f64>().ok().map(|f| round_half_even(f) as i64))
        }
        _ => None,
    }
}

/// `[long]$v`, ungültig = 0
pub fn ps_long0(v: &Value) -> i64 {
    ps_long(v).unwrap_or(0)
}

/// `[int]::TryParse` / `[long]::TryParse`: Leerraum am Rand, optionales Vorzeichen, nur Ziffern.
pub fn parse_net_int(s: &str) -> Option<i64> {
    let t = s.trim_matches(|c: char| c == ' ' || ('\u{9}'..='\u{d}').contains(&c));
    if t.is_empty() {
        return None;
    }
    let (neg, digits) = if let Some(r) = t.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = t.strip_prefix('+') {
        (false, r)
    } else {
        (false, t)
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let v: i128 = digits.parse().ok()?;
    let v = if neg { -v } else { v };
    if v < i64::MIN as i128 || v > i64::MAX as i128 {
        return None;
    }
    Some(v as i64)
}

/// `[int]::TryParse` (Bereich Int32)
pub fn try_parse_int(s: &str) -> Option<i32> {
    parse_net_int(s).and_then(|v| i32::try_from(v).ok())
}

/// Ist der Wert eine Aufzählung (aber kein Text)? (`-is [IEnumerable] -and -isnot [string]`)
pub fn is_enumerable(v: &Value) -> bool {
    matches!(v, Value::Array(_) | Value::Object(_))
}

/// `@($x)`: Wert als Liste
pub fn as_list(v: &Value) -> Vec<Value> {
    match v {
        Value::Null => vec![],
        Value::Array(a) => a.clone(),
        other => vec![other.clone()],
    }
}

// ---------------------------------------------------------------------------
// Eingaben prüfen (JSON-Body oder Abfrageparameter)
// ---------------------------------------------------------------------------

/// Quelle für Eingaben: JSON-Objekt (Body) oder Abfrageparameter. Schlüssel ohne Groß-/Kleinschreibung (PowerShell-Hashtable).
pub trait InSource {
    fn in_get(&self, key: &str) -> Option<Value>;
    fn in_has(&self, key: &str) -> bool {
        self.in_get(key).is_some()
    }
}

impl InSource for Obj {
    fn in_get(&self, key: &str) -> Option<Value> {
        if let Some(v) = self.get(key) {
            return Some(v.clone());
        }
        self.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone())
    }
}

impl InSource for Value {
    fn in_get(&self, key: &str) -> Option<Value> {
        match self {
            Value::Object(m) => m.in_get(key),
            _ => None,
        }
    }
}

/// Wert eines Objekts (ohne Groß-/Kleinschreibung), `Null` wenn nicht vorhanden.
pub fn oget(o: &Obj, key: &str) -> Value {
    o.in_get(key).unwrap_or(Value::Null)
}

pub fn strip_ctrl(s: &str) -> String {
    rx(r"[\x00-\x08\x0B\x0C\x0E-\x1F]").replace_all(s, "").into_owned()
}

/// .NET `String.Trim()`
pub fn net_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace())
}

/// Get-InStr
pub fn get_in_str<S: InSource + ?Sized>(input: &S, key: &str, max: usize, required: bool, label: &str) -> ApiResult<String> {
    let label = if label.is_empty() { key } else { label };
    let mut v = String::new();
    if let Some(raw) = input.in_get(key) {
        if !raw.is_null() {
            if is_enumerable(&raw) {
                return Err(ApiError::api(400, format!("Ungültiger Wert für '{label}'.")));
            }
            v = strip_ctrl(net_trim(&ps_str(&raw)));
        }
    }
    if crate::log::len_utf16(&v) > max {
        return Err(ApiError::api(400, format!("'{label}' ist zu lang (maximal {max} Zeichen).")));
    }
    if required && v.is_empty() {
        return Err(ApiError::api(400, format!("'{label}' ist erforderlich.")));
    }
    Ok(v)
}

/// Get-InInt
pub fn get_in_int<S: InSource + ?Sized>(input: &S, key: &str, min: i64, max: i64, default: i64, label: &str) -> ApiResult<i64> {
    let label = if label.is_empty() { key } else { label };
    let raw = match input.in_get(key) {
        None | Some(Value::Null) => return Ok(default),
        Some(r) => r,
    };
    let s = ps_str(&raw);
    if s.is_empty() {
        return Ok(default);
    }
    let n = match try_parse_int(&s) {
        Some(n) => n as i64,
        None => return Err(ApiError::api(400, format!("'{label}' muss eine ganze Zahl sein."))),
    };
    if n < min || n > max {
        return Err(ApiError::api(400, format!("'{label}' muss zwischen {min} und {max} liegen.")));
    }
    Ok(n)
}

/// Get-InBool
pub fn get_in_bool<S: InSource + ?Sized>(input: &S, key: &str) -> bool {
    match input.in_get(key) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => b,
        Some(v) => {
            let s = ps_str(&v).to_lowercase();
            matches!(s.as_str(), "true" | "1" | "yes" | "ja")
        }
    }
}

/// Get-NullIfEmpty
pub fn null_if_empty(s: &str) -> Option<String> {
    if s.is_empty() { None } else { Some(s.to_string()) }
}

/// Format-InvNo
pub fn format_inv_no(s: &str) -> String {
    net_trim(s).to_uppercase()
}

/// Test-InvNo
pub fn test_inv_no(s: &str) -> bool {
    cmatch(s, r"^[A-Z0-9][A-Z0-9._-]{0,39}$")
}

/// Get-QueryChoice: erlaubten Wert in seiner Schreibweise (Vergleich ohne Groß-/Kleinschreibung)
pub fn get_query_choice(v: Option<&str>, allowed: &[&str]) -> String {
    let v = v.unwrap_or("");
    if v.is_empty() {
        return String::new();
    }
    for a in allowed {
        if a.to_lowercase() == v.to_lowercase() {
            return a.to_string();
        }
    }
    String::new()
}

/// Test-ValidDate (yyyy-MM-dd)
pub fn test_valid_date(s: &str) -> bool {
    s.len() == 10 && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok() && cmatch(s, r"^\d{4}-\d{2}-\d{2}$")
}

/// ConvertTo-NormalizedDn
pub fn normalize_dn(dn: &str) -> String {
    if dn.is_empty() {
        return String::new();
    }
    net_trim(&rx(r"\s*,\s*").replace_all(dn, ",")).to_lowercase()
}

// ---------------------------------------------------------------------------
// Suche (Trigramm-Index): jedes Wort muss im Suchtext vorkommen
// ---------------------------------------------------------------------------
pub struct SearchClause {
    pub sql: String,
    pub params: Vec<(String, crate::db::P)>,
}

/// Get-SearchClause
pub fn get_search_clause(column: &str, query: &str, prefix: &str) -> SearchClause {
    let mut sql = String::new();
    let mut params = Vec::new();
    let mut i = 0;
    for t in rx(r"\s+").split(query) {
        if t.is_empty() {
            continue;
        }
        if i >= 8 {
            break;
        }
        let name = format!("{prefix}{i}");
        sql.push_str(&format!(" AND {column} LIKE '%' || lower(@{name}) || '%'"));
        let term = crate::log::truncate_utf16(t, 60);
        let esc = rx(r"([\\%_])").replace_all(term, r"\$1").into_owned();
        params.push((name, crate::db::P::Text(esc)));
        i += 1;
    }
    SearchClause { sql, params }
}

// ---------------------------------------------------------------------------
// Kryptografie-Helfer
// ---------------------------------------------------------------------------

/// New-RandomToken: 32 Zufallsbytes, Base64url ohne Auffüllung
pub fn new_random_token() -> String {
    use base64::Engine;
    use rand::RngCore;
    let mut b = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// Test-FixedTimeEqual
pub fn fixed_time_eq(a: &str, b: &str) -> bool {
    use subtle::ConstantTimeEq;
    let x = a.as_bytes();
    let y = b.as_bytes();
    if x.len() != y.len() {
        return false;
    }
    x.ct_eq(y).into()
}

// ---------------------------------------------------------------------------
// CSV (Import/Export, Excel-kompatibel mit Semikolon)
// ---------------------------------------------------------------------------

/// Get-CsvDelimiter
pub fn get_csv_delimiter(text: &str) -> char {
    let first = text.split('\n').next().unwrap_or("");
    let mut best = ';';
    let mut max: i64 = -1;
    for d in [';', ',', '\t'] {
        let cnt = first.chars().filter(|c| *c == d).count() as i64;
        if cnt > max {
            max = cnt;
            best = d;
        }
    }
    best
}

/// ConvertFrom-CsvText
pub fn csv_parse(text: &str, delim: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    if text.is_empty() {
        return rows;
    }
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let chars: Vec<char> = text.chars().collect();
    let mut row: Vec<String> = Vec::new();
    let mut sb = String::new();
    let mut in_q = false;
    let n = chars.len();
    let mut i = 0;
    while i < n {
        let c = chars[i];
        if in_q {
            if c == '"' {
                if i + 1 < n && chars[i + 1] == '"' {
                    sb.push('"');
                    i += 1;
                } else {
                    in_q = false;
                }
            } else {
                sb.push(c);
            }
        } else if c == '"' && sb.is_empty() {
            in_q = true;
        } else if c == delim {
            row.push(std::mem::take(&mut sb));
        } else if c == '\r' {
        } else if c == '\n' {
            row.push(std::mem::take(&mut sb));
            if !(row.len() == 1 && row[0].is_empty()) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else {
            sb.push(c);
        }
        i += 1;
    }
    if !sb.is_empty() || !row.is_empty() {
        row.push(sb);
        if !(row.len() == 1 && row[0].is_empty()) {
            rows.push(row);
        }
    }
    rows
}

/// ConvertTo-CsvCell
pub fn csv_cell(v: &Value, delim: char) -> String {
    if v.is_null() {
        return String::new();
    }
    csv_cell_str(&ps_str(v), delim)
}

pub fn csv_cell_str(s: &str, delim: char) -> String {
    let mut s = s.to_string();
    if let Some(c) = s.chars().next() {
        if "=+-@\t\r".contains(c) {
            s = format!("'{s}");
        }
    }
    if s.contains(delim) || s.contains('"') || s.contains('\n') || s.contains('\r') {
        return format!("\"{}\"", s.replace('"', "\"\""));
    }
    s
}

// ---------------------------------------------------------------------------
// Zeit
// ---------------------------------------------------------------------------

/// UTC-Zeitpunkt im Format der Datenbankausgabe (`yyyy-MM-ddTHH:mm:ssZ`)
pub fn iso_utc(t: &chrono::DateTime<chrono::Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// .NET `ToString('o')` für UTC-Zeitpunkte: `2026-12-08T10:00:00.1234567Z`
pub fn iso_o_utc(t: &chrono::DateTime<chrono::Utc>) -> String {
    let ticks = t.timestamp_subsec_nanos() / 100;
    format!("{}.{:07}Z", t.format("%Y-%m-%dT%H:%M:%S"), ticks)
}

/// .NET `ToString('o')` für Ortszeit: `2026-12-08T11:00:00.1234567+01:00`
pub fn iso_o_local(t: &chrono::DateTime<chrono::Local>) -> String {
    let ticks = t.timestamp_subsec_nanos() / 100;
    format!("{}.{:07}{}", t.format("%Y-%m-%dT%H:%M:%S"), ticks, t.format("%:z"))
}

/// Hashtable-artiges Objekt bauen: `obj!{ "a" => 1, "b" => "x" }`
#[macro_export]
macro_rules! obj {
    () => { serde_json::Map::<String, serde_json::Value>::new() };
    ($($k:expr => $v:expr),+ $(,)?) => {{
        let mut m = serde_json::Map::<String, serde_json::Value>::new();
        $( m.insert(($k).to_string(), serde_json::json!($v)); )+
        m
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_roundtrip() {
        let rows = csv_parse("\u{FEFF}a;b;\"c;d\"\r\n\"x\"\"y\";2;\n\n", ';');
        assert_eq!(rows, vec![vec!["a", "b", "c;d"], vec!["x\"y", "2", ""]]);
        assert_eq!(csv_cell_str("=1+2", ';'), "'=1+2");
        assert_eq!(csv_cell_str("a;b", ';'), "\"a;b\"");
        assert_eq!(get_csv_delimiter("a,b,c;d"), ',');
    }

    #[test]
    fn int_parse() {
        assert_eq!(try_parse_int(" 42 "), Some(42));
        assert_eq!(try_parse_int("+7"), Some(7));
        assert_eq!(try_parse_int("4.0"), None);
        assert_eq!(try_parse_int("99999999999"), None);
        assert_eq!(fmt_double(5.0), "5");
        assert_eq!(fmt_double(0.1), "0.1");
        assert_eq!(fmt_double(1e21), "1E+21");
    }

    #[test]
    fn search_clause() {
        let c = get_search_clause("x.s", "  ab_c  d%  ", "q");
        assert_eq!(c.sql, " AND x.s LIKE '%' || lower(@q0) || '%' AND x.s LIKE '%' || lower(@q1) || '%'");
        match &c.params[0].1 {
            crate::db::P::Text(s) => assert_eq!(s, r"ab\_c"),
            _ => panic!(),
        }
    }

    #[test]
    fn misc() {
        assert!(test_inv_no("INV-0000001"));
        assert!(!test_inv_no("inv-1"));
        assert_eq!(normalize_dn(" OU=A , DC=x "), "ou=a,dc=x");
        assert_eq!(get_query_choice(Some("BOOK"), &["book", "cd"]), "book");
        assert!(test_valid_date("2026-02-28"));
        assert!(!test_valid_date("2026-02-30"));
        assert_eq!(new_random_token().len(), 43);
    }
}

/// Bequemer Zugriff auf Zeilen/Tabellen (`[string]$row.x`, `[bool]$row.x`, `[int]$row.x`)
pub trait RowExt {
    fn v(&self, k: &str) -> Value;
    fn s(&self, k: &str) -> String {
        ps_str(&self.v(k))
    }
    fn b(&self, k: &str) -> bool {
        ps_bool(&self.v(k))
    }
    fn i(&self, k: &str) -> i64 {
        ps_long0(&self.v(k))
    }
    fn opt_s(&self, k: &str) -> Option<String> {
        match self.v(k) {
            Value::Null => None,
            v => Some(ps_str(&v)),
        }
    }
    fn is_null(&self, k: &str) -> bool {
        self.v(k).is_null()
    }
}
impl RowExt for Obj {
    fn v(&self, k: &str) -> Value {
        oget(self, k)
    }
}
impl RowExt for Value {
    fn v(&self, k: &str) -> Value {
        match self {
            Value::Object(o) => oget(o, k),
            _ => Value::Null,
        }
    }
}
impl RowExt for Option<Obj> {
    fn v(&self, k: &str) -> Value {
        match self {
            Some(o) => oget(o, k),
            None => Value::Null,
        }
    }
}

/// Get-Paging
#[derive(Debug, Clone, Copy)]
pub struct Paging {
    pub page: i64,
    pub size: i64,
    pub offset: i64,
}

pub fn get_paging(q_page: Option<&str>, q_size: Option<&str>, default_size: i64) -> Paging {
    let mut page = 1i64;
    let mut size = default_size;
    if let Some(p) = q_page {
        if imatch(p, r"^\d{1,6}$") {
            page = p.trim().parse::<i64>().unwrap_or(1).max(1);
        }
    }
    if let Some(s) = q_size {
        if imatch(s, r"^\d{1,3}$") {
            size = s.trim().parse::<i64>().unwrap_or(default_size).clamp(1, 200);
        }
    }
    Paging { page, size, offset: (page - 1) * size }
}

/// New-PageResult: entfernt `total` aus den Zeilen und liefert { total, page, pageSize, items }
pub fn new_page_result(mut rows: Vec<Obj>, p: &Paging) -> Value {
    let mut total = 0i64;
    for r in rows.iter_mut() {
        total = ps_long0(&oget(r, "total"));
        r.shift_remove("total");
    }
    let mut o = Obj::new();
    o.insert("total".into(), Value::from(total));
    o.insert("page".into(), Value::from(p.page));
    o.insert("pageSize".into(), Value::from(p.size));
    o.insert("items".into(), Value::Array(rows.into_iter().map(Value::Object).collect()));
    Value::Object(o)
}

/// PowerShell `-eq`/`-ne` für Texte: ohne Unterscheidung der Groß-/Kleinschreibung
pub fn ps_eq(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// Wert aus dem Body: `[string]$in[key]`, wenn vorhanden und nicht null, sonst ''
pub fn in_text(input: &Obj, key: &str) -> String {
    match oget(input, key) {
        Value::Null => String::new(),
        v => ps_str(&v),
    }
}

/// `$in.ContainsKey(key)` (ohne Groß-/Kleinschreibung)
pub fn has_key(input: &Obj, key: &str) -> bool {
    input.in_has(key)
}

/// Gleitkommazahl als JSON-Zahl in PowerShell-Schreibweise (1.0 -> 1, 0.85 -> 0.85)
pub fn num_f64(f: f64) -> Value {
    if !f.is_finite() {
        return Value::String(fmt_double(f));
    }
    serde_json::from_str::<Value>(&fmt_double(f).replace("E+", "e+").replace("E-", "e-")).unwrap_or(Value::Null)
}

/// Kulturabhängiger Textvergleich wie Sort-Object (de-DE): Groß/Klein und Umlaute zunächst gleichwertig
pub fn culture_key(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    s.nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .flat_map(|c| c.to_lowercase())
        .collect::<String>()
        .replace('ß', "ss")
}

pub fn culture_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let ka = culture_key(a);
    let kb = culture_key(b);
    ka.cmp(&kb)
        .then_with(|| {
            // gleiche Grundform: Kleinbuchstaben vor Großbuchstaben, ohne Akzent vor mit Akzent
            let la: String = a.chars().map(|c| if c.is_lowercase() { '0' } else { '1' }).collect();
            let lb: String = b.chars().map(|c| if c.is_lowercase() { '0' } else { '1' }).collect();
            la.cmp(&lb)
        })
        .then_with(|| a.cmp(b))
}
pub use crate::log::{len_utf16, truncate_utf16};

/// PowerShell `-in`/`-contains` für Texte (ohne Groß-/Kleinschreibung)
pub fn ps_in<S: AsRef<str>>(s: &str, list: &[S]) -> bool {
    list.iter().any(|x| ps_eq(x.as_ref(), s))
}

/// Liste aus dem Body wie `$raw -is [IEnumerable] -and $raw -isnot [string]`: Some(Elemente) bei JSON-Liste (oder Objekt), None sonst
pub fn as_enumerable(v: &Value) -> Option<Vec<Value>> {
    match v {
        Value::Array(a) => Some(a.clone()),
        Value::Object(_) => Some(vec![v.clone()]),
        _ => None,
    }
}

/// `[long]::TryParse([string]$x, [ref]$n)`
pub fn try_parse_long(v: &Value) -> Option<i64> {
    let s = match v {
        Value::Null => String::new(),
        x => ps_str(x),
    };
    parse_net_int(&s)
}
