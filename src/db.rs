//! Datenbankzugriff (Db.ps1): PostgreSQL über tokio-postgres/deadpool.
//!
//! Verhalten wie Npgsql im Original:
//! * Platzhalter `@name` werden in `$n` umgeschrieben; jeder Wert wird mit seinem eigenen Typ gesendet
//!   (Text → text, Int32 → int4, Int64 → int8 …), `NULL` ohne Typ (der Server leitet ihn ab).
//! * Ergebnisspalten werden von snake_case in camelCase umbenannt, `date` → `yyyy-MM-dd`,
//!   `timestamptz` → UTC `yyyy-MM-ddTHH:mm:ssZ`, `uuid` → Text, `json`/`jsonb` → Text, `bytea`/Arrays → Listen.
//! * Sitzung mit `TimeZone=Europe/Berlin`, `application_name=bibliothek`, Abfragezeitlimit 30 s.

use crate::error::{ApiError, ApiResult};
use crate::util::Obj;
use bytes::BytesMut;
use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use postgres_types::{FromSql, IsNull, Kind, ToSql, Type};
use serde_json::Value;
use std::error::Error as StdError;

// ---------------------------------------------------------------------------
// Parameterwerte
// ---------------------------------------------------------------------------
#[derive(Debug, Clone)]
pub enum P {
    Null,
    Text(String),
    I16(i16),
    I32(i32),
    I64(i64),
    F64(f64),
    Bool(bool),
    Bytes(Vec<u8>),
    TextArr(Vec<String>),
    I32Arr(Vec<i32>),
    I64Arr(Vec<i64>),
    Ts(DateTime<Utc>),
    TsLocal(NaiveDateTime),
    Date(NaiveDate),
    Uuid(uuid::Uuid),
}

impl P {
    pub fn pg_type(&self) -> Type {
        match self {
            P::Null => Type::UNKNOWN,
            P::Text(_) => Type::TEXT,
            P::I16(_) => Type::INT2,
            P::I32(_) => Type::INT4,
            P::I64(_) => Type::INT8,
            P::F64(_) => Type::FLOAT8,
            P::Bool(_) => Type::BOOL,
            P::Bytes(_) => Type::BYTEA,
            P::TextArr(_) => Type::TEXT_ARRAY,
            P::I32Arr(_) => Type::INT4_ARRAY,
            P::I64Arr(_) => Type::INT8_ARRAY,
            P::Ts(_) => Type::TIMESTAMPTZ,
            P::TsLocal(_) => Type::TIMESTAMP,
            P::Date(_) => Type::DATE,
            P::Uuid(_) => Type::UUID,
        }
    }
    /// Text oder NULL (leerer Text = NULL, wie `Get-NullIfEmpty`)
    pub fn text_or_null(s: &str) -> P {
        if s.is_empty() { P::Null } else { P::Text(s.to_string()) }
    }
}

impl ToSql for P {
    fn to_sql(&self, ty: &Type, out: &mut BytesMut) -> Result<IsNull, Box<dyn StdError + Sync + Send>> {
        match self {
            P::Null => Ok(IsNull::Yes),
            P::Text(s) => s.as_str().to_sql(ty, out),
            P::I16(v) => v.to_sql(ty, out),
            P::I32(v) => v.to_sql(ty, out),
            P::I64(v) => v.to_sql(ty, out),
            P::F64(v) => v.to_sql(ty, out),
            P::Bool(v) => v.to_sql(ty, out),
            P::Bytes(v) => v.as_slice().to_sql(ty, out),
            P::TextArr(v) => v.to_sql(ty, out),
            P::I32Arr(v) => v.to_sql(ty, out),
            P::I64Arr(v) => v.to_sql(ty, out),
            P::Ts(v) => v.to_sql(ty, out),
            P::TsLocal(v) => v.to_sql(ty, out),
            P::Date(v) => v.to_sql(ty, out),
            P::Uuid(v) => v.to_sql(ty, out),
        }
    }
    fn accepts(_ty: &Type) -> bool {
        true
    }
    postgres_types::to_sql_checked!();
}

macro_rules! p_from {
    ($t:ty, $v:ident, $e:expr) => {
        impl From<$t> for P {
            fn from($v: $t) -> Self {
                $e
            }
        }
    };
}
p_from!(String, v, P::Text(v));
p_from!(&String, v, P::Text(v.clone()));
p_from!(&str, v, P::Text(v.to_string()));
p_from!(i16, v, P::I16(v));
p_from!(i32, v, P::I32(v));
p_from!(i64, v, P::I64(v));
p_from!(f64, v, P::F64(v));
p_from!(bool, v, P::Bool(v));
p_from!(Vec<u8>, v, P::Bytes(v));
p_from!(Vec<String>, v, P::TextArr(v));
p_from!(Vec<i32>, v, P::I32Arr(v));
p_from!(Vec<i64>, v, P::I64Arr(v));
p_from!(DateTime<Utc>, v, P::Ts(v));
p_from!(NaiveDate, v, P::Date(v));
p_from!(uuid::Uuid, v, P::Uuid(v));
p_from!(&Value, v, value_to_param(v));
p_from!(Value, v, value_to_param(&v));

impl<T: Into<P>> From<Option<T>> for P {
    fn from(v: Option<T>) -> Self {
        match v {
            Some(x) => x.into(),
            None => P::Null,
        }
    }
}

/// JSON-Wert als Parameter (wie ein .NET-Wert aus `ConvertFrom-Json`: Int64, Double, Boolean, String)
pub fn value_to_param(v: &Value) -> P {
    match v {
        Value::Null => P::Null,
        Value::Bool(b) => P::Bool(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                P::I64(i)
            } else {
                P::F64(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => P::Text(s.clone()),
        Value::Array(a) => P::TextArr(a.iter().map(crate::util::ps_str).collect()),
        Value::Object(_) => P::Text(v.to_string()),
    }
}

pub type Params = Vec<(String, P)>;

/// Parameterliste: `params!{ "t" => tenant, "n" => 5i32 }`
#[macro_export]
macro_rules! params {
    () => { Vec::<(String, $crate::db::P)>::new() };
    ($($k:expr => $v:expr),+ $(,)?) => {
        vec![$( (($k).to_string(), $crate::db::P::from($v)) ),+]
    };
}

/// Merge-Params: spätere Listen überschreiben gleichnamige Werte
pub fn merge_params(lists: &[&Params]) -> Params {
    let mut out: Params = Vec::new();
    for l in lists {
        for (k, v) in l.iter() {
            if let Some(e) = out.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(k)) {
                e.1 = v.clone();
            } else {
                out.push((k.clone(), v.clone()));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// SQL-Umschreibung: @name -> $n, Aufteilung mehrerer Anweisungen
// ---------------------------------------------------------------------------
struct Rewritten {
    /// je Anweisung: SQL mit $n und die Indizes der verwendeten Parameter (in $-Reihenfolge)
    statements: Vec<(String, Vec<usize>)>,
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}
fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn rewrite_sql(sql: &str, names: &[String]) -> Rewritten {
    let chars: Vec<char> = sql.chars().collect();
    let n = chars.len();
    let mut statements = Vec::new();
    let mut cur = String::new();
    let mut used: Vec<usize> = Vec::new();
    let mut i = 0;
    let lookup = |name: &str| -> Option<usize> {
        names.iter().position(|x| x == name).or_else(|| names.iter().position(|x| x.eq_ignore_ascii_case(name)))
    };
    let mut paren_depth = 0i32;
    while i < n {
        let c = chars[i];
        // Kommentare
        if c == '-' && i + 1 < n && chars[i + 1] == '-' {
            while i < n && chars[i] != '\n' {
                cur.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < n && chars[i + 1] == '*' {
            let mut depth = 0;
            while i < n {
                if chars[i] == '/' && i + 1 < n && chars[i + 1] == '*' {
                    depth += 1;
                    cur.push_str("/*");
                    i += 2;
                    continue;
                }
                if chars[i] == '*' && i + 1 < n && chars[i + 1] == '/' {
                    depth -= 1;
                    cur.push_str("*/");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                cur.push(chars[i]);
                i += 1;
            }
            continue;
        }
        // Zeichenketten
        if c == '\'' {
            let escaped = i > 0 && (chars[i - 1] == 'E' || chars[i - 1] == 'e') && (i < 2 || !is_ident_char(chars[i - 2]));
            cur.push(c);
            i += 1;
            while i < n {
                let d = chars[i];
                cur.push(d);
                i += 1;
                if escaped && d == '\\' && i < n {
                    cur.push(chars[i]);
                    i += 1;
                    continue;
                }
                if d == '\'' {
                    if i < n && chars[i] == '\'' {
                        cur.push('\'');
                        i += 1;
                        continue;
                    }
                    break;
                }
            }
            continue;
        }
        if c == '"' {
            cur.push(c);
            i += 1;
            while i < n {
                let d = chars[i];
                cur.push(d);
                i += 1;
                if d == '"' {
                    break;
                }
            }
            continue;
        }
        // Dollar-Quoting $tag$ ... $tag$
        if c == '$' && (i == 0 || !is_ident_char(chars[i - 1])) {
            let mut j = i + 1;
            while j < n && is_ident_char(chars[j]) && !(j == i + 1 && chars[j].is_ascii_digit()) {
                j += 1;
            }
            if j < n && chars[j] == '$' && !(j > i + 1 && chars[i + 1].is_ascii_digit()) {
                let tag: String = chars[i..=j].iter().collect();
                cur.push_str(&tag);
                i = j + 1;
                // bis zum schließenden Tag
                let tag_chars: Vec<char> = tag.chars().collect();
                while i < n {
                    if chars[i] == '$' && i + tag_chars.len() <= n && chars[i..i + tag_chars.len()] == tag_chars[..] {
                        cur.push_str(&tag);
                        i += tag_chars.len();
                        break;
                    }
                    cur.push(chars[i]);
                    i += 1;
                }
                continue;
            }
        }
        // Platzhalter @name
        if c == '@' && i + 1 < n && is_ident_start(chars[i + 1]) && (i == 0 || !is_ident_char(chars[i - 1])) {
            let mut j = i + 1;
            while j < n && is_ident_char(chars[j]) {
                j += 1;
            }
            let name: String = chars[i + 1..j].iter().collect();
            if let Some(idx) = lookup(&name) {
                let pos = match used.iter().position(|u| *u == idx) {
                    Some(p) => p,
                    None => {
                        used.push(idx);
                        used.len() - 1
                    }
                };
                cur.push_str(&format!("${}", pos + 1));
                i = j;
                continue;
            }
        }
        if c == '(' {
            paren_depth += 1;
        } else if c == ')' {
            paren_depth -= 1;
        } else if c == ';' && paren_depth <= 0 {
            if !cur.trim().is_empty() {
                statements.push((std::mem::take(&mut cur), std::mem::take(&mut used)));
            } else {
                cur.clear();
            }
            i += 1;
            continue;
        }
        cur.push(c);
        i += 1;
    }
    if !cur.trim().is_empty() {
        statements.push((cur, used));
    }
    Rewritten { statements }
}

// ---------------------------------------------------------------------------
// Ergebniswerte
// ---------------------------------------------------------------------------

/// Roher Spaltenwert (nimmt jeden Typ an)
struct Raw<'a>(Option<&'a [u8]>);
impl<'a> FromSql<'a> for Raw<'a> {
    fn from_sql(_ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn StdError + Sync + Send>> {
        Ok(Raw(Some(raw)))
    }
    fn from_sql_null(_ty: &Type) -> Result<Self, Box<dyn StdError + Sync + Send>> {
        Ok(Raw(None))
    }
    fn accepts(_ty: &Type) -> bool {
        true
    }
}

/// Wert einer Ergebnisspalte (entspricht dem .NET-Wert aus Npgsql)
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// numeric als Dezimaltext
    Numeric(String),
    Text(String),
    /// json/jsonb als Text (Npgsql liefert Text)
    Json(String),
    Bytes(Vec<u8>),
    Date(NaiveDate),
    Ts(DateTime<Utc>),
    TsLocal(NaiveDateTime),
    Uuid(uuid::Uuid),
    Arr(Vec<Cell>),
}

fn pg_epoch() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2000, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap()
}

fn decode_numeric(raw: &[u8]) -> String {
    if raw.len() < 8 {
        return "0".into();
    }
    let ndigits = i16::from_be_bytes([raw[0], raw[1]]) as i32;
    let weight = i16::from_be_bytes([raw[2], raw[3]]) as i32;
    let sign = u16::from_be_bytes([raw[4], raw[5]]);
    let dscale = i16::from_be_bytes([raw[6], raw[7]]) as i32;
    if sign == 0xC000 {
        return "NaN".into();
    }
    let digits: Vec<i32> = (0..ndigits as usize)
        .map(|k| i16::from_be_bytes([raw[8 + 2 * k], raw[9 + 2 * k]]) as i32)
        .collect();
    // ganzzahliger Teil
    let mut int_part = String::new();
    if weight < 0 {
        int_part.push('0');
    } else {
        for w in 0..=weight {
            let d = digits.get(w as usize).copied().unwrap_or(0);
            if w == 0 {
                int_part.push_str(&d.to_string());
            } else {
                int_part.push_str(&format!("{d:04}"));
            }
        }
    }
    let mut frac = String::new();
    if dscale > 0 {
        let mut k = weight + 1;
        while (frac.len() as i32) < dscale {
            let d = if k < 0 { 0 } else { digits.get(k as usize).copied().unwrap_or(0) };
            frac.push_str(&format!("{d:04}"));
            k += 1;
        }
        frac.truncate(dscale as usize);
    }
    let mut s = String::new();
    if sign == 0x4000 {
        s.push('-');
    }
    s.push_str(&int_part);
    if !frac.is_empty() {
        s.push('.');
        s.push_str(&frac);
    }
    s
}

fn decode_cell(ty: &Type, raw: Option<&[u8]>) -> Cell {
    use postgres_protocol::types as t;
    let raw = match raw {
        None => return Cell::Null,
        Some(r) => r,
    };
    match *ty {
        Type::BOOL => Cell::Bool(t::bool_from_sql(raw).unwrap_or(false)),
        Type::INT2 => Cell::Int(t::int2_from_sql(raw).unwrap_or(0) as i64),
        Type::INT4 => Cell::Int(t::int4_from_sql(raw).unwrap_or(0) as i64),
        Type::INT8 => Cell::Int(t::int8_from_sql(raw).unwrap_or(0)),
        Type::OID => Cell::Int(t::oid_from_sql(raw).unwrap_or(0) as i64),
        Type::FLOAT4 => Cell::Float(t::float4_from_sql(raw).unwrap_or(0.0) as f64),
        Type::FLOAT8 => Cell::Float(t::float8_from_sql(raw).unwrap_or(0.0)),
        Type::NUMERIC => Cell::Numeric(decode_numeric(raw)),
        Type::JSONB => Cell::Json(String::from_utf8_lossy(raw.get(1..).unwrap_or(&[])).into_owned()),
        Type::JSON => Cell::Json(String::from_utf8_lossy(raw).into_owned()),
        Type::BYTEA => Cell::Bytes(raw.to_vec()),
        Type::DATE => {
            let d = t::date_from_sql(raw).unwrap_or(0);
            Cell::Date(pg_epoch().date() + chrono::Duration::days(d as i64))
        }
        Type::TIMESTAMPTZ => {
            let us = t::timestamp_from_sql(raw).unwrap_or(0);
            Cell::Ts(Utc.from_utc_datetime(&(pg_epoch() + chrono::Duration::microseconds(us))))
        }
        Type::TIMESTAMP => {
            let us = t::timestamp_from_sql(raw).unwrap_or(0);
            Cell::TsLocal(pg_epoch() + chrono::Duration::microseconds(us))
        }
        Type::UUID => match t::uuid_from_sql(raw) {
            Ok(b) => Cell::Uuid(uuid::Uuid::from_bytes(b)),
            Err(_) => Cell::Null,
        },
        Type::INET | Type::CIDR => match t::inet_from_sql(raw) {
            Ok(v) => {
                let addr = v.addr();
                let full = if addr.is_ipv4() { 32 } else { 128 };
                if *ty == Type::INET && v.netmask() == full {
                    Cell::Text(addr.to_string())
                } else {
                    Cell::Text(format!("{}/{}", addr, v.netmask()))
                }
            }
            Err(_) => Cell::Null,
        },
        Type::INTERVAL => {
            if raw.len() >= 16 {
                let us = i64::from_be_bytes(raw[0..8].try_into().unwrap());
                let days = i32::from_be_bytes(raw[8..12].try_into().unwrap());
                let months = i32::from_be_bytes(raw[12..16].try_into().unwrap());
                let total = us / 1_000_000 + days as i64 * 86400 + months as i64 * 30 * 86400;
                Cell::Text(format!("{}:{:02}:{:02}", total / 3600, (total % 3600) / 60, total % 60))
            } else {
                Cell::Null
            }
        }
        Type::TIME => {
            let us = t::time_from_sql(raw).unwrap_or(0);
            let s = us / 1_000_000;
            Cell::Text(format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60))
        }
        _ => {
            if let Kind::Array(elem) = ty.kind() {
                match t::array_from_sql(raw) {
                    Ok(arr) => {
                        use postgres_protocol::types::ArrayValues;
                        let _ = arr.dimensions();
                        let mut out = Vec::new();
                        let mut vals: ArrayValues = arr.values();
                        while let Ok(Some(v)) = fallible_iterator::FallibleIterator::next(&mut vals) {
                            out.push(decode_cell(elem, v));
                        }
                        Cell::Arr(out)
                    }
                    Err(_) => Cell::Null,
                }
            } else {
                Cell::Text(String::from_utf8_lossy(raw).into_owned())
            }
        }
    }
}

impl Cell {
    /// Wert in JSON wie `Convert-DbValue` + `ConvertTo-Json`
    pub fn to_json(&self) -> Value {
        match self {
            Cell::Null => Value::Null,
            Cell::Bool(b) => Value::Bool(*b),
            Cell::Int(i) => Value::from(*i),
            Cell::Float(f) => serde_json::Number::from_f64(*f).map(Value::Number).unwrap_or(Value::Null),
            Cell::Numeric(s) => {
                // Newtonsoft schreibt Dezimalzahlen immer mit Nachkommastelle (5 -> 5.0)
                let txt = if s.contains('.') || s == "NaN" { s.clone() } else { format!("{s}.0") };
                serde_json::from_str::<Value>(&txt).unwrap_or(Value::String(s.clone()))
            }
            Cell::Text(s) | Cell::Json(s) => Value::String(s.clone()),
            Cell::Bytes(b) => Value::Array(b.iter().map(|x| Value::from(*x)).collect()),
            Cell::Date(d) => Value::String(d.format("%Y-%m-%d").to_string()),
            Cell::Ts(t) => Value::String(crate::util::iso_utc(t)),
            Cell::TsLocal(t) => {
                let u = chrono::Local.from_local_datetime(t).earliest().map(|x| x.with_timezone(&Utc)).unwrap_or_else(|| Utc.from_utc_datetime(t));
                Value::String(crate::util::iso_utc(&u))
            }
            Cell::Uuid(u) => Value::String(u.to_string()),
            Cell::Arr(a) => Value::Array(a.iter().map(|c| c.to_json()).collect()),
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Cell::Null)
    }
    /// `[string]$v`
    pub fn as_str(&self) -> String {
        match self {
            Cell::Null => String::new(),
            Cell::Text(s) | Cell::Json(s) | Cell::Numeric(s) => s.clone(),
            Cell::Uuid(u) => u.to_string(),
            Cell::Ts(t) => t.format("%m/%d/%Y %H:%M:%S").to_string(),
            Cell::Date(d) => d.format("%m/%d/%Y 00:00:00").to_string(),
            other => crate::util::ps_str(&other.to_json()),
        }
    }
    /// `[long]$v`
    pub fn as_i64(&self) -> i64 {
        match self {
            Cell::Int(i) => *i,
            Cell::Float(f) => crate::util::round_half_even(*f) as i64,
            Cell::Numeric(s) => s.parse::<f64>().map(|f| crate::util::round_half_even(f) as i64).unwrap_or(0),
            Cell::Bool(b) => *b as i64,
            Cell::Text(s) => crate::util::parse_net_int(s).unwrap_or(0),
            _ => 0,
        }
    }
    pub fn as_opt_i64(&self) -> Option<i64> {
        if self.is_null() { None } else { Some(self.as_i64()) }
    }
    /// `[bool]$v`
    pub fn as_bool(&self) -> bool {
        match self {
            Cell::Null => false,
            Cell::Bool(b) => *b,
            Cell::Int(i) => *i != 0,
            Cell::Float(f) => *f != 0.0,
            Cell::Text(s) => !s.is_empty(),
            _ => true,
        }
    }
    pub fn as_ts(&self) -> Option<DateTime<Utc>> {
        match self {
            Cell::Ts(t) => Some(*t),
            Cell::TsLocal(t) => chrono::Local.from_local_datetime(t).earliest().map(|x| x.with_timezone(&Utc)),
            Cell::Date(d) => chrono::Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().map(|x| x.with_timezone(&Utc)),
            _ => None,
        }
    }
    pub fn opt_str(&self) -> Option<String> {
        if self.is_null() { None } else { Some(self.as_str()) }
    }
}

/// Zeile als geordnetes JSON-Objekt (camelCase)
pub type Row = Obj;

pub fn camel_case(name: &str) -> String {
    crate::util::rx("_([a-z0-9])").replace_all(name, |c: &regex::Captures| c[1].to_uppercase()).into_owned()
}

/// Zeilen als Zellen (für Spalten mit speziellem Bedarf)
pub struct CellRows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

// ---------------------------------------------------------------------------
// Verbindung
// ---------------------------------------------------------------------------
pub struct Db {
    client: deadpool_postgres::Object,
    in_tx: bool,
}

impl Db {
    pub fn new(client: deadpool_postgres::Object) -> Self {
        Db { client, in_tx: false }
    }

    pub fn client(&self) -> &tokio_postgres::Client {
        &self.client
    }

    async fn run(&mut self, sql: &str, params: &Params) -> Result<Vec<(Vec<tokio_postgres::Row>, u64)>, ApiError> {
        let names: Vec<String> = params.iter().map(|(k, _)| k.clone()).collect();
        let rw = rewrite_sql(sql, &names);
        let mut results = Vec::new();
        for (stmt, used) in &rw.statements {
            let upper = stmt.trim().to_ascii_uppercase();
            if upper == "BEGIN" || upper.starts_with("BEGIN ") || upper.starts_with("START TRANSACTION") {
                self.in_tx = true;
            } else if upper == "COMMIT" || upper == "ROLLBACK" || upper == "END" {
                self.in_tx = false;
            }
            let vals: Vec<(&(dyn ToSql + Sync), Type)> = used.iter().map(|i| (&params[*i].1 as &(dyn ToSql + Sync), params[*i].1.pg_type())).collect();
            let res = self.client.query_typed(stmt.as_str(), &vals).await;
            let rows = match res {
                Ok(r) => r,
                Err(e) => {
                    // Parameter ohne ableitbaren Typ (nur NULL): wie Npgsql als Text senden
                    if e.as_db_error().map(|d| d.code().code() == "42P18").unwrap_or(false) {
                        let vals2: Vec<(&(dyn ToSql + Sync), Type)> = used
                            .iter()
                            .map(|i| {
                                let p = &params[*i].1;
                                let ty = if matches!(p, P::Null) { Type::TEXT } else { p.pg_type() };
                                (p as &(dyn ToSql + Sync), ty)
                            })
                            .collect();
                        self.client.query_typed(stmt.as_str(), &vals2).await?
                    } else {
                        return Err(e.into());
                    }
                }
            };
            let n = rows.len() as u64;
            results.push((rows, n));
        }
        Ok(results)
    }

    /// Invoke-DbExec: Anzahl betroffener Zeilen (Summe über alle Anweisungen)
    pub async fn exec(&mut self, sql: &str, params: &Params) -> ApiResult<u64> {
        let names: Vec<String> = params.iter().map(|(k, _)| k.clone()).collect();
        let rw = rewrite_sql(sql, &names);
        let mut total = 0u64;
        for (stmt, used) in &rw.statements {
            let upper = stmt.trim().to_ascii_uppercase();
            if upper == "BEGIN" || upper.starts_with("BEGIN ") || upper.starts_with("START TRANSACTION") {
                self.in_tx = true;
            } else if upper == "COMMIT" || upper == "ROLLBACK" || upper == "END" {
                self.in_tx = false;
            }
            let n = match self.exec_one(stmt, used, params, false).await {
                Ok(n) => n,
                Err(e) if e.as_db_error().map(|d| d.code().code() == "42P18").unwrap_or(false) => self.exec_one(stmt, used, params, true).await?,
                Err(e) => return Err(e.into()),
            };
            total += n;
        }
        Ok(total)
    }

    async fn exec_one(&self, stmt: &str, used: &[usize], params: &Params, null_as_text: bool) -> Result<u64, tokio_postgres::Error> {
        use futures_util::StreamExt;
        let vals: Vec<(&(dyn ToSql + Sync), Type)> = used
            .iter()
            .map(|i| {
                let p = &params[*i].1;
                let ty = if null_as_text && matches!(p, P::Null) { Type::TEXT } else { p.pg_type() };
                (p as &(dyn ToSql + Sync), ty)
            })
            .collect();
        let stream = self.client.query_typed_raw(stmt, vals).await?;
        futures_util::pin_mut!(stream);
        while let Some(r) = stream.next().await {
            r?;
        }
        Ok(stream.rows_affected().unwrap_or(0))
    }

    /// Zeilen der ersten Anweisung nacheinander lesen (erste Spalte als Text), ohne das Ergebnis im Speicher zu halten
    /// (Export-TenantData: `ExecuteReader` mit `GetString(0)`). Rückgabe: Anzahl der Zeilen.
    pub async fn for_each_text<F: FnMut(&str) -> std::io::Result<()>>(&mut self, sql: &str, params: &Params, mut f: F) -> ApiResult<u64> {
        use futures_util::StreamExt;
        let names: Vec<String> = params.iter().map(|(k, _)| k.clone()).collect();
        let rw = rewrite_sql(sql, &names);
        let (stmt, used) = match rw.statements.first() {
            Some(x) => x,
            None => return Ok(0),
        };
        let vals: Vec<(&(dyn ToSql + Sync), Type)> = used.iter().map(|i| (&params[*i].1 as &(dyn ToSql + Sync), params[*i].1.pg_type())).collect();
        let stream = self.client.query_typed_raw(stmt.as_str(), vals).await?;
        futures_util::pin_mut!(stream);
        let mut n = 0u64;
        while let Some(r) = stream.next().await {
            let row = r?;
            let s: Option<&str> = row.try_get(0)?;
            f(s.unwrap_or(""))?;
            n += 1;
        }
        Ok(n)
    }

    /// Invoke-DbRows: alle Zeilen der ersten Anweisung mit Ergebnis, als JSON-Objekte (camelCase)
    pub async fn rows(&mut self, sql: &str, params: &Params) -> ApiResult<Vec<Row>> {
        let cr = self.cell_rows(sql, params).await?;
        Ok(cr
            .rows
            .into_iter()
            .map(|r| {
                let mut m = Obj::new();
                for (i, c) in r.into_iter().enumerate() {
                    m.insert(cr.columns[i].clone(), c.to_json());
                }
                m
            })
            .collect())
    }

    /// Zeilen als Zellen (Spaltennamen in camelCase)
    pub async fn cell_rows(&mut self, sql: &str, params: &Params) -> ApiResult<CellRows> {
        let results = self.run(sql, params).await?;
        for (rows, _) in results {
            if let Some(first) = rows.first() {
                let columns: Vec<String> = first.columns().iter().map(|c| camel_case(c.name())).collect();
                let out = rows
                    .iter()
                    .map(|r| (0..r.len()).map(|i| decode_cell(r.columns()[i].type_(), r.get::<_, Raw>(i).0)).collect())
                    .collect();
                return Ok(CellRows { columns, rows: out });
            }
        }
        Ok(CellRows { columns: vec![], rows: vec![] })
    }

    /// Invoke-DbRow: erste Zeile oder None
    pub async fn row(&mut self, sql: &str, params: &Params) -> ApiResult<Option<Row>> {
        Ok(self.rows(sql, params).await?.into_iter().next())
    }

    /// Invoke-DbScalar: erste Spalte der ersten Zeile (Null, wenn keine Zeile)
    pub async fn scalar(&mut self, sql: &str, params: &Params) -> ApiResult<Cell> {
        let cr = self.cell_rows(sql, params).await?;
        Ok(cr.rows.into_iter().next().and_then(|r| r.into_iter().next()).unwrap_or(Cell::Null))
    }

    pub async fn scalar_i64(&mut self, sql: &str, params: &Params) -> ApiResult<i64> {
        Ok(self.scalar(sql, params).await?.as_i64())
    }
    pub async fn scalar_str(&mut self, sql: &str, params: &Params) -> ApiResult<String> {
        Ok(self.scalar(sql, params).await?.as_str())
    }
    pub async fn scalar_bool(&mut self, sql: &str, params: &Params) -> ApiResult<bool> {
        Ok(self.scalar(sql, params).await?.as_bool())
    }

    pub async fn begin(&mut self) -> ApiResult<()> {
        self.client.batch_execute("BEGIN").await?;
        self.in_tx = true;
        Ok(())
    }
    pub async fn commit(&mut self) -> ApiResult<()> {
        self.client.batch_execute("COMMIT").await?;
        self.in_tx = false;
        Ok(())
    }
    pub async fn rollback(&mut self) {
        let _ = self.client.batch_execute("ROLLBACK").await;
        self.in_tx = false;
    }
    pub fn in_tx(&self) -> bool {
        self.in_tx
    }
    /// Abschluss einer Anfrage: offene Transaktion zurückrollen (Npgsql macht das bei der Rückgabe an den Pool)
    pub async fn finish(&mut self) {
        if self.in_tx {
            self.rollback().await;
        }
    }

    /// Get-NextInvNo
    pub async fn next_inv_no(&mut self, prefix: &str, digits: usize) -> ApiResult<String> {
        for _ in 0..50 {
            let n = self.scalar_i64("SELECT nextval('inventory_no_seq')", &params! {}).await?;
            let inv = format!("{prefix}{:0width$}", n, width = digits);
            let exists = self.scalar("SELECT 1 FROM items WHERE inv_no = @i", &params! {"i" => inv.clone()}).await?;
            if exists.is_null() {
                return Ok(inv);
            }
        }
        Err(ApiError::msg("Es konnte keine freie Inventarnummer vergeben werden."))
    }
}

/// Führt einen Block in einer Transaktion aus (Invoke-DbTx): BEGIN, bei Erfolg COMMIT, bei Fehler ROLLBACK und Fehler weiterreichen.
#[macro_export]
macro_rules! tx {
    ($db:expr, $body:block) => {{
        $db.begin().await?;
        let __r: $crate::error::ApiResult<_> = async { $body }.await;
        match __r {
            Ok(v) => {
                $db.commit().await?;
                v
            }
            Err(e) => {
                $db.rollback().await;
                return Err(e.into());
            }
        }
    }};
}

// ---------------------------------------------------------------------------
// Pool
// ---------------------------------------------------------------------------
pub struct DbSettings {
    pub host: String,
    pub port: u16,
    pub name: String,
    pub user: String,
    pub password: String,
    pub max_pool: usize,
    pub ssl_mode: String,
    pub application_name: String,
    /// Abfragezeitlimit in Sekunden (0 = keins)
    pub command_timeout: u32,
}

pub fn db_settings_from_config(cfg: &Value) -> DbSettings {
    use crate::config::{cfg_i, cfg_s, get_config_secret};
    let db = crate::config::cfg_at(cfg, "Database");
    DbSettings {
        host: cfg_s(cfg, "Database.Host"),
        port: cfg_i(cfg, "Database.Port") as u16,
        name: cfg_s(cfg, "Database.Name"),
        user: cfg_s(cfg, "Database.User"),
        password: get_config_secret("Database.PasswordEnv", &db, "PasswordEnv", "Password"),
        max_pool: cfg_i(cfg, "Database.MaxPoolSize").max(1) as usize,
        ssl_mode: cfg_s(cfg, "Database.SslMode"),
        application_name: "bibliothek".into(),
        command_timeout: 30,
    }
}

pub fn pg_config(s: &DbSettings) -> tokio_postgres::Config {
    let mut c = tokio_postgres::Config::new();
    c.host(&s.host);
    c.port(s.port);
    c.dbname(&s.name);
    c.user(&s.user);
    if !s.password.is_empty() {
        c.password(&s.password);
    }
    c.application_name(&s.application_name);
    c.connect_timeout(std::time::Duration::from_secs(15));
    let mut opts = String::from("-c TimeZone=Europe/Berlin");
    if s.command_timeout > 0 {
        opts.push_str(&format!(" -c statement_timeout={}", s.command_timeout as u64 * 1000));
    }
    c.options(&opts);
    let mode = s.ssl_mode.to_ascii_lowercase();
    c.ssl_mode(match mode.as_str() {
        "disable" => tokio_postgres::config::SslMode::Disable,
        "require" | "verifyca" | "verify-ca" | "verifyfull" | "verify-full" => tokio_postgres::config::SslMode::Require,
        _ => tokio_postgres::config::SslMode::Prefer,
    });
    c
}

mod tls {
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{DigitallySignedStruct, Error, SignatureScheme};
    use std::sync::Arc;

    /// Prefer/Require: verschlüsseln ohne Zertifikatsprüfung (wie Npgsql)
    #[derive(Debug)]
    pub struct NoVerify(pub Arc<rustls::crypto::CryptoProvider>);
    impl ServerCertVerifier for NoVerify {
        fn verify_server_cert(&self, _e: &CertificateDer<'_>, _i: &[CertificateDer<'_>], _s: &ServerName<'_>, _o: &[u8], _n: UnixTime) -> Result<ServerCertVerified, Error> {
            Ok(ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
            rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
        }
        fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
            rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.0.signature_verification_algorithms.supported_schemes()
        }
    }

    /// VerifyCA: Zertifikatskette prüfen, Namen nicht
    #[derive(Debug)]
    pub struct CaOnly(pub Arc<rustls::client::WebPkiServerVerifier>);
    impl ServerCertVerifier for CaOnly {
        fn verify_server_cert(&self, e: &CertificateDer<'_>, i: &[CertificateDer<'_>], s: &ServerName<'_>, o: &[u8], n: UnixTime) -> Result<ServerCertVerified, Error> {
            match self.0.verify_server_cert(e, i, s, o, n) {
                Err(Error::InvalidCertificate(rustls::CertificateError::NotValidForName)) => Ok(ServerCertVerified::assertion()),
                other => other,
            }
        }
        fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
            self.0.verify_tls12_signature(m, c, d)
        }
        fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
            self.0.verify_tls13_signature(m, c, d)
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.0.supported_verify_schemes()
        }
    }

    pub fn roots() -> rustls::RootCertStore {
        let mut roots = rustls::RootCertStore::empty();
        let native = rustls_native_certs::load_native_certs();
        for c in native.certs {
            let _ = roots.add(c);
        }
        // eigenes Stammzertifikat wie libpq (~/.postgresql/root.crt)
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("APPDATA")) {
            let p = std::path::Path::new(&home).join(".postgresql").join("root.crt");
            if let Ok(pem) = std::fs::read(&p) {
                for c in rustls_pemfile_like(&pem) {
                    let _ = roots.add(c);
                }
            }
        }
        if roots.is_empty() {
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        }
        roots
    }

    fn rustls_pemfile_like(pem: &[u8]) -> Vec<CertificateDer<'static>> {
        use base64::Engine;
        let text = String::from_utf8_lossy(pem);
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut inside = false;
        for line in text.lines() {
            if line.starts_with("-----BEGIN CERTIFICATE") {
                inside = true;
                cur.clear();
            } else if line.starts_with("-----END CERTIFICATE") {
                inside = false;
                if let Ok(b) = base64::engine::general_purpose::STANDARD.decode(cur.trim()) {
                    out.push(CertificateDer::from(b));
                }
            } else if inside {
                cur.push_str(line.trim());
            }
        }
        out
    }

    #[allow(deprecated)]
    pub fn client_config(mode: &str) -> rustls::ClientConfig {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let builder = rustls::ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().expect("TLS");
        match mode {
            "verifyfull" | "verify-full" => builder.with_root_certificates(roots()).with_no_client_auth(),
            "verifyca" | "verify-ca" => {
                let v = rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(roots()), provider).build().expect("TLS");
                builder.dangerous().with_custom_certificate_verifier(Arc::new(CaOnly(v))).with_no_client_auth()
            }
            _ => builder.dangerous().with_custom_certificate_verifier(Arc::new(NoVerify(provider))).with_no_client_auth(),
        }
    }
}

pub fn create_pool(s: &DbSettings) -> anyhow::Result<deadpool_postgres::Pool> {
    let cfg = pg_config(s);
    let mgr_cfg = deadpool_postgres::ManagerConfig { recycling_method: deadpool_postgres::RecyclingMethod::Custom("ROLLBACK; CLOSE ALL; RESET ALL; UNLISTEN *; SELECT pg_advisory_unlock_all(); DISCARD TEMP; DISCARD SEQUENCES;".into()) };
    let mode = s.ssl_mode.to_ascii_lowercase();
    let mgr = if mode == "disable" {
        deadpool_postgres::Manager::from_config(cfg, tokio_postgres::NoTls, mgr_cfg)
    } else {
        let tls = tokio_postgres_rustls::MakeRustlsConnect::new(tls::client_config(&mode));
        deadpool_postgres::Manager::from_config(cfg, tls, mgr_cfg)
    };
    let pool = deadpool_postgres::Pool::builder(mgr)
        .max_size(s.max_pool)
        .wait_timeout(Some(std::time::Duration::from_secs(15)))
        .create_timeout(Some(std::time::Duration::from_secs(15)))
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .build()?;
    Ok(pool)
}

/// Einzelne Verbindung außerhalb des Pools (z. B. ohne Zeitlimit für Sicherungen)
pub async fn connect_single(s: &DbSettings) -> anyhow::Result<tokio_postgres::Client> {
    let cfg = pg_config(s);
    let mode = s.ssl_mode.to_ascii_lowercase();
    if mode == "disable" {
        let (client, conn) = cfg.connect(tokio_postgres::NoTls).await?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        Ok(client)
    } else {
        let tls = tokio_postgres_rustls::MakeRustlsConnect::new(tls::client_config(&mode));
        let (client, conn) = cfg.connect(tls).await?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        Ok(client)
    }
}

// ---------------------------------------------------------------------------
// Änderungsprotokoll (Db.ps1 Write-Audit, Backup.ps1 Write-AuditSystem)
// ---------------------------------------------------------------------------
/// Write-Audit: Eintrag mit der angemeldeten Person als Akteur
pub async fn write_audit(req: &mut crate::http::Req, action: &str, target: &str, details: Option<Value>, tenant_id: &str) -> ApiResult<()> {
    let actor = req.sam();
    write_audit_db(&mut req.db, &actor, action, target, details, tenant_id).await
}

/// Write-Audit mit beliebigem Akteur (z. B. „system“ beim AD-Abgleich, New-SystemReq)
pub async fn write_audit_db(db: &mut Db, actor: &str, action: &str, target: &str, details: Option<Value>, tenant_id: &str) -> ApiResult<()> {
    let d = match details {
        Some(v) => crate::http::response::json_text(&v),
        None => "{}".to_string(),
    };
    let tenant = if tenant_id.is_empty() { P::Null } else { P::Text(tenant_id.to_string()) };
    db.exec(
        "INSERT INTO audit_log (actor, tenant_id, action, target, details) VALUES (@actor, @tenant::text, @action, @target::text, @details::jsonb)",
        &params! {"actor" => actor, "tenant" => tenant, "action" => action, "target" => crate::util::null_if_empty(target), "details" => d},
    )
    .await?;
    Ok(())
}

/// Write-AuditSystem: Eintrag ohne Anfrage (Hintergrundläufe, Kommandozeile)
pub async fn write_audit_system(db: &mut Db, actor: &str, action: &str, target: &str, details: Option<Value>) -> ApiResult<()> {
    let d = match details {
        Some(v) => crate::http::response::json_text(&v),
        None => "{}".to_string(),
    };
    db.exec(
        "INSERT INTO audit_log (actor, tenant_id, action, target, details) VALUES (@actor, NULL, @action, @target::text, @details::jsonb)",
        &params! {"actor" => actor, "action" => action, "target" => crate::util::null_if_empty(target), "details" => d},
    )
    .await?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrite() {
        let names = vec!["t".to_string(), "q0".to_string(), "unused".to_string()];
        let r = rewrite_sql("SELECT '@t', \"@t\" FROM x WHERE a = @t AND b LIKE @q0 AND c @> d AND e = @t::text -- @q0\n; SELECT $tag$ @t $tag$, @q0", &names);
        assert_eq!(r.statements.len(), 2);
        assert_eq!(r.statements[0].0, "SELECT '@t', \"@t\" FROM x WHERE a = $1 AND b LIKE $2 AND c @> d AND e = $1::text -- @q0\n");
        assert_eq!(r.statements[0].1, vec![0, 1]);
        assert_eq!(r.statements[1].0, " SELECT $tag$ @t $tag$, $1");
        assert_eq!(r.statements[1].1, vec![1]);
    }

    #[test]
    fn plpgsql_body_not_split() {
        let r = rewrite_sql("DO $$ BEGIN PERFORM 1; END $$", &[]);
        assert_eq!(r.statements.len(), 1);
    }

    #[test]
    fn numeric() {
        // 12.50: ndigits=2 weight=0 sign=0 dscale=2 digits 12, 5000
        let raw = [0u8, 2, 0, 0, 0, 0, 0, 2, 0, 12, 0x13, 0x88];
        assert_eq!(decode_numeric(&raw), "12.50");
        // 0.05: ndigits=1 weight=-1 dscale=2 digits 500
        let raw = [0u8, 1, 0xff, 0xff, 0, 0, 0, 2, 0x01, 0xf4];
        assert_eq!(decode_numeric(&raw), "0.05");
        assert_eq!(camel_case("due_date_x1"), "dueDateX1");
    }
}


