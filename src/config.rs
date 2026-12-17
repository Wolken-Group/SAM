//! Konfiguration (Common.ps1 `Read-AppConfig`, Settings.ps1 Laden): eingebaute Standardwerte < Datenbank. `Database.*` kommt aus den Umgebungsvariablen.
//! Die Konfiguration ist wie im Original eine verschachtelte Tabelle (hier `serde_json::Value`); Schlüssel ohne Groß-/Kleinschreibung.

use crate::util::{net_trim, ps_bool, ps_long0, ps_str, Obj};
use serde_json::{json, Value};

pub fn defaults() -> Value {
    json!({
        "Server": { "Prefix": ["http://127.0.0.1:8080/"], "Workers": 8, "SessionMinutes": 480, "SessionIdleMinutes": 60, "TrustProxy": true, "LoginMaxFailuresUser": 5, "LoginMaxFailuresIp": 200 },
        "Database": { "Host": "127.0.0.1", "Port": 5432, "Name": "bibliothek", "User": "bibliothek", "PasswordEnv": "BIBLIOTHEK_DB_PASSWORD", "Password": "", "MaxPoolSize": 40, "SslMode": "Prefer" },
        "Auth": {
            "Ad": {
                "Host": "", "Port": 636, "UseSsl": true, "UseStartTls": false, "AllowInsecure": false, "BaseDn": "",
                "BindUser": "", "BindPasswordEnv": "BIBLIOTHEK_AD_PASSWORD", "BindPassword": "",
                "AdminGroupDn": "", "AdminUsers": [], "AdminGroupMaxMembers": 50, "SyncIntervalMinutes": 60, "TimeoutSeconds": 10,
                "Servers": [], "ConnectTimeoutSeconds": 3, "FailoverHoldSeconds": 300,
                "HealthCheckSeconds": 120,
                "BrowseRoots": [],
                "Cleanup": { "Enabled": true, "GraceDays": 7, "MaxRemovalPercent": 25 }
            }
        },
        "Mail": {
            "Mode": "Off", "Host": "", "Port": 587, "Security": "StartTls", "User": "", "PasswordEnv": "BIBLIOTHEK_SMTP_PASSWORD", "Password": "",
            "From": "", "FromName": "Bibliothek", "ReplyTo": "", "PickupDirectory": "mail-out",
            "BaseUrl": "", "DailyRunHour": 7, "MaxAttempts": 5, "BatchSize": 40, "KeepDays": 60, "TimeoutSeconds": 20
        },
        "Backup": { "DefaultPath": "", "PgDumpPath": "", "AllowedRoots": [], "TimeoutMinutes": 120, "RetryMinutes": 60, "MaxRetries": 3 },
        "Branding": { "Title": "S.A.M.", "Subtitle": "", "LogoFile": "" },
        "Update": { "Repository": crate::update::DEFAULT_REPO, "AutoCheck": true, "CheckIntervalHours": 24, "AutoInstall": false, "InstallTime": "03:00", "Prerelease": false, "Token": "" },
        "Library": {
            "InventoryPrefix": "INV-", "InventoryDigits": 7, "CrossTenantCatalog": false, "AllowSelfRenewal": true,
            "MaxOpenReservationsPerUser": 5, "AnonymizeReturnedLoansAfterDays": 365, "AuditRetentionDays": 730, "MaxImportRows": 5000,
            "ImageFormat": { "Width": 400, "Height": 600, "Quality": 85, "AutoNormalize": true },
            "Metadata": {
                "Enabled": true,
                "UserAgent": "Bibliothek-Schultraeger/2.0 (+mailto:bibliothek@example.org)",
                "TimeoutSeconds": 12, "MaxRecords": 10, "RequestsPerUserPer5Min": 60,
                "HostDelaysMs": { "openlibrary.org": 1100, "covers.openlibrary.org": 150, "musicbrainz.org": 1100, "googleapis.com": 500, "books.google.com": 150, "coverartarchive.org": 300, "archive.org": 200, "media-amazon.com": 150, "ssl-images-amazon.com": 150, "dnb.de": 300, "k10plus.de": 300 },
                "Cache": { "Enabled": true, "TtlDays": 180, "MaxEntries": 50000, "ServeStale": true },
                "Review": { "Enabled": true, "ExpireDays": 90 },
                "Sync": { "Enabled": true, "IntervalDays": 90, "MaxPerRun": 100, "RunHour": 3, "AdminVotesForSchools": true },
                "Sources": [
                    { "Id": "dnb", "Label": "Deutsche Nationalbibliothek (SRU)", "Protocol": "SRU", "Url": "https://services.dnb.de/sru/dnb", "Version": "1.1", "RecordSchema": "MARC21-xml", "Dialect": "dnb", "Types": ["book", "magazine"], "Enabled": true },
                    { "Id": "dnb-dma", "Label": "DNB Musikarchiv (SRU, CDs)", "Protocol": "SRU", "Url": "https://services.dnb.de/sru/dnb.dma", "Version": "1.1", "RecordSchema": "MARC21-xml", "Dialect": "dnb", "Types": ["cd"], "Enabled": true },
                    { "Id": "zdb", "Label": "Zeitschriftendatenbank ZDB (SRU)", "Protocol": "SRU", "Url": "https://services.dnb.de/sru/zdb", "Version": "1.1", "RecordSchema": "MARC21-xml", "Dialect": "zdb", "Types": ["magazine"], "Enabled": true },
                    { "Id": "k10plus", "Label": "K10plus (SRU, GBV/SWB)", "Protocol": "SRU", "Url": "https://sru.k10plus.de/k10plus", "Version": "1.1", "RecordSchema": "marcxml", "Dialect": "k10plus", "Types": ["book", "magazine", "cd"], "Enabled": true },
                    { "Id": "k10plus-z3950", "Label": "K10plus (Z39.50)", "Protocol": "Z3950", "Host": "z3950.k10plus.de", "Port": 20012, "Database": "k10plus", "RecordSyntax": "usmarc", "Encoding": "utf-8", "Types": ["book", "magazine", "cd"], "Enabled": false },
                    { "Id": "openlibrary", "Label": "Open Library", "Protocol": "OpenLibrary", "Types": ["book"], "Enabled": true },
                    { "Id": "googlebooks", "Label": "Google Books", "Protocol": "GoogleBooks", "Types": ["book", "magazine"], "Enabled": true }
                ],
                "Covers": {
                    "Enabled": true,
                    "Providers": ["openlibrary", "googlebooks", "musicbrainz", "template"],
                    "OpenLibrarySize": "L", "GoogleBooksApiKey": "", "GoogleBooksApiKeyEnv": "BIBLIOTHEK_GOOGLEBOOKS_KEY",
                    "TemplateUrl": "", "AllowedHosts": [], "MaxBytes": 2097152, "JobMaxPerRun": 150
                },
                "Images": {
                    "Enabled": true, "Providers": ["openlibrary", "googlebooks", "amazon", "musicbrainz", "template"],
                    "MaxCandidates": 16, "ThumbMaxBytes": 524288, "CandidateTtlMinutes": 20, "AllowHttp": false, "AllowPrivateHosts": false,
                    "Google": { "Enabled": false, "ApiKey": "", "ApiKeyEnv": "BIBLIOTHEK_GOOGLE_CSE_KEY", "Cx": "", "CxEnv": "BIBLIOTHEK_GOOGLE_CSE_CX", "Num": 8, "Safe": "active", "Endpoint": "https://www.googleapis.com/customsearch/v1" },
                }
            },
            "Booking": { "DayStart": "07:30", "DayEnd": "17:30", "SlotMinutes": 15, "MaxAdvanceDays": 270, "MaxHours": 10, "KeepDays": 180 }
        }
    })
}

// ---------------------------------------------------------------------------
// Zugriff (Schlüssel ohne Groß-/Kleinschreibung wie in PowerShell-Hashtables)
// ---------------------------------------------------------------------------
pub fn obj_get<'a>(o: &'a Obj, key: &str) -> Option<&'a Value> {
    o.get(key).or_else(|| o.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v))
}

/// Wert unter einem Pfad `A.B.C` (Null, wenn nicht vorhanden)
pub fn cfg_at(cfg: &Value, path: &str) -> Value {
    cfg_find(cfg, path).cloned().unwrap_or(Value::Null)
}

/// Get-CfgPathValue: `Some(Wert)` wenn vorhanden (auch Null)
pub fn cfg_find<'a>(cfg: &'a Value, path: &str) -> Option<&'a Value> {
    let mut node = cfg;
    for part in path.split('.') {
        match node {
            Value::Object(o) => {
                let v = obj_get(o, part)?;
                node = v
            },
            _ => return None,
        }
    }
    Some(node)
}

pub fn cfg_s(cfg: &Value, path: &str) -> String {
    cfg_find(cfg, path).map(ps_str).unwrap_or_default()
}
pub fn cfg_i(cfg: &Value, path: &str) -> i64 {
    cfg_find(cfg, path).map(ps_long0).unwrap_or(0)
}
pub fn cfg_b(cfg: &Value, path: &str) -> bool {
    cfg_find(cfg, path).map(ps_bool).unwrap_or(false)
}
/// `@($cfg.X)` als Liste von Texten
pub fn cfg_list(cfg: &Value, path: &str) -> Vec<String> {
    match cfg_find(cfg, path) {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(a)) => a.iter().filter(|v| !v.is_null()).map(ps_str).collect(),
        Some(v) => vec![ps_str(v)],
    }
}

/// Set-CfgPathValue (legt fehlende Abschnitte an)
pub fn cfg_set(root: &mut Value, path: &str, value: Value) {
    if !root.is_object() {
        *root = Value::Object(Obj::new());
    }
    let parts: Vec<&str> = path.split('.').collect();
    let mut node = root;
    for p in &parts[..parts.len() - 1] {
        let o = node.as_object_mut().unwrap();
        let key = o.keys().find(|k| k.eq_ignore_ascii_case(p)).cloned().unwrap_or_else(|| p.to_string());
        let entry = o.entry(key).or_insert_with(|| Value::Object(Obj::new()));
        if !entry.is_object() {
            *entry = Value::Object(Obj::new());
        }
        node = entry;
    }
    let o = node.as_object_mut().unwrap();
    let last = parts[parts.len() - 1];
    let key = o.keys().find(|k| k.eq_ignore_ascii_case(last)).cloned().unwrap_or_else(|| last.to_string());
    o.insert(key, value);
}

/// Remove-CfgPathValue: entfernt einen Wert und danach leer gewordene Abschnitte
pub fn cfg_remove(root: &mut Value, path: &str) {
    let parts: Vec<&str> = path.split('.').collect();
    fn rec(node: &mut Value, parts: &[&str]) -> bool {
        let o = match node.as_object_mut() {
            Some(o) => o,
            None => return false,
        };
        let key = match o.keys().find(|k| k.eq_ignore_ascii_case(parts[0])).cloned() {
            Some(k) => k,
            None => return false,
        };
        if parts.len() == 1 {
            o.shift_remove(&key);
            return true;
        }
        let child = o.get_mut(&key).unwrap();
        if !child.is_object() {
            return false;
        }
        if rec(child, &parts[1..]) && child.as_object().map(|c| c.is_empty()).unwrap_or(false) {
            o.shift_remove(&key);
        }
        true
    }
    rec(root, &parts);
}

/// Merge-Config (rekursiv, Schlüssel ohne Groß-/Kleinschreibung; Schreibweise der Basis bleibt)
pub fn merge_config(base: &Value, over: &Value) -> Value {
    let mut result = match base {
        Value::Object(o) => o.clone(),
        _ => Obj::new(),
    };
    if let Value::Object(ov) = over {
        for (k, v) in ov {
            let existing = result.keys().find(|x| x.eq_ignore_ascii_case(k)).cloned();
            match existing {
                Some(ek) => {
                    let cur = result.get(&ek).unwrap();
                    if cur.is_object() && v.is_object() {
                        let merged = merge_config(cur, v);
                        result.insert(ek, merged);
                    } else {
                        result.insert(ek, v.clone());
                    }
                }
                None => {
                    result.insert(k.clone(), v.clone());
                }
            }
        }
    }
    Value::Object(result)
}

/// Umgebungsvariablen mit Zugangsdaten und die Einstellung, die sie lesen darf ("" = keine Einstellung der Oberfläche).
/// Die Namen der Variablen lassen sich in der Oberfläche ändern. Ohne diese Zuordnung könnte die Schulträger-Administration
/// z. B. das Datenbankkennwort als „Mail-Kennwort“ eintragen und es von einem fremden Mailserver entgegennehmen lassen.
const RESERVED_SECRET_ENVS: &[(&str, &str)] = &[
    ("BIBLIOTHEK_DB_PASSWORD", "Database.PasswordEnv"),
    ("BIBLIOTHEK_AD_PASSWORD", "Auth.Ad.BindPasswordEnv"),
    ("BIBLIOTHEK_SMTP_PASSWORD", "Mail.PasswordEnv"),
    ("BIBLIOTHEK_GOOGLEBOOKS_KEY", "Library.Metadata.Covers.GoogleBooksApiKeyEnv"),
    ("BIBLIOTHEK_GOOGLE_CSE_KEY", "Library.Metadata.Images.Google.ApiKeyEnv"),
    ("BIBLIOTHEK_GOOGLE_CSE_CX", "Library.Metadata.Images.Google.CxEnv"),
    ("BIBLIOTHEK_GITHUB_TOKEN", ""),
    ("PGPASSWORD", ""),
    ("PGPASSFILE", ""),
];

/// Einstellungen, die den Namen einer Umgebungsvariablen mit Zugangsdaten enthalten
pub const SECRET_ENV_SETTINGS: &[&str] =
    &["Database.PasswordEnv", "Auth.Ad.BindPasswordEnv", "Mail.PasswordEnv", "Library.Metadata.Covers.GoogleBooksApiKeyEnv", "Library.Metadata.Images.Google.ApiKeyEnv", "Library.Metadata.Images.Google.CxEnv"];

/// Darf die Einstellung `setting` die Umgebungsvariable `name` lesen? (Zugangsdaten eines anderen Zwecks: nein)
pub fn secret_env_allowed(setting: &str, name: &str) -> bool {
    !RESERVED_SECRET_ENVS.iter().any(|(env, owner)| env.eq_ignore_ascii_case(name) && *owner != setting)
}

/// Wert der Umgebungsvariablen `name` für die Einstellung `setting`; leer, wenn sie fehlt oder einem anderen Zweck gehört
pub fn read_secret_env(setting: &str, name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    if !secret_env_allowed(setting, name) {
        static WARNED: once_cell::sync::Lazy<parking_lot::Mutex<std::collections::HashSet<String>>> = once_cell::sync::Lazy::new(Default::default);
        if WARNED.lock().insert(format!("{setting}={name}")) {
            crate::log_warn!("{setting}: Die Umgebungsvariable {name} enthält Zugangsdaten für einen anderen Zweck und wird hier nicht gelesen.");
        }
        return String::new();
    }
    std::env::var(name).unwrap_or_default()
}

/// Get-ConfigSecret: bevorzugt aus der Umgebungsvariablen, sonst direkt aus der Konfiguration.
/// `setting` ist der Pfad der Einstellung mit dem Namen der Variablen (z. B. "Mail.PasswordEnv").
pub fn get_config_secret(setting: &str, section: &Value, env_key: &str, direct_key: &str) -> String {
    let v = read_secret_env(setting, &cfg_s(section, env_key));
    if !v.is_empty() {
        return v;
    }
    cfg_s(section, direct_key)
}

/// Read-AppConfig: eingebaute Standardwerte, darüber `Database.*` aus den Umgebungsvariablen `BIBLIOTHEK_DB_*`, darüber `over`
/// (die Einstellungen aus der Datenbank). Eine Konfigurationsdatei gibt es nicht.
pub fn read_app_config(over: Option<&Value>) -> anyhow::Result<Value> {
    let mut user = Value::Object(Obj::new());
    let mut env_db = Obj::new();
    for (k, env) in [("Host", "BIBLIOTHEK_DB_HOST"), ("Port", "BIBLIOTHEK_DB_PORT"), ("Name", "BIBLIOTHEK_DB_NAME"), ("User", "BIBLIOTHEK_DB_USER"), ("SslMode", "BIBLIOTHEK_DB_SSLMODE"), ("MaxPoolSize", "BIBLIOTHEK_DB_POOL")] {
        if let Ok(ev) = std::env::var(env) {
            if !ev.is_empty() {
                if k == "Port" || k == "MaxPoolSize" {
                    match crate::util::try_parse_int(&ev) {
                        Some(n) => {
                            env_db.insert(k.into(), json!(n));
                        }
                        None => anyhow::bail!("{env} muss eine Zahl sein."),
                    }
                } else {
                    env_db.insert(k.into(), json!(ev));
                }
            }
        }
    }
    if !env_db.is_empty() {
        user = merge_config(&user, &json!({ "Database": env_db }));
    }
    if let Some(o) = over {
        if o.is_object() {
            user = merge_config(&user, o);
        }
    }
    let mut cfg = merge_config(&defaults(), &user);
    normalize(&mut cfg);
    Ok(cfg)
}

fn as_array(v: &Value) -> Vec<Value> {
    crate::util::as_list(v)
}

fn clamp(v: i64, lo: i64, hi: i64) -> i64 {
    v.max(lo).min(hi)
}

/// Nachbearbeitung wie am Ende von Read-AppConfig
fn normalize(cfg: &mut Value) {
    let prefix = as_array(&cfg_at(cfg, "Server.Prefix"));
    cfg_set(cfg, "Server.Prefix", Value::Array(prefix));
    let admins: Vec<Value> = as_array(&cfg_at(cfg, "Auth.Ad.AdminUsers")).iter().map(|v| json!(ps_str(v).to_lowercase())).collect();
    cfg_set(cfg, "Auth.Ad.AdminUsers", Value::Array(admins));
    for legacy in ["Mode", "TestUsers", "TestGroups", "TestComputers"] {
        cfg_remove(cfg, &format!("Auth.{legacy}"));
    }
    let roots: Vec<Value> = as_array(&cfg_at(cfg, "Auth.Ad.BrowseRoots")).iter().map(|v| net_trim(&ps_str(v)).to_string()).filter(|s| !s.is_empty()).map(Value::String).collect();
    cfg_set(cfg, "Auth.Ad.BrowseRoots", Value::Array(roots));
    let gd = cfg_i(cfg, "Auth.Ad.Cleanup.GraceDays");
    cfg_set(cfg, "Auth.Ad.Cleanup.GraceDays", json!(gd));
    let servers: Vec<Value> = as_array(&cfg_at(cfg, "Auth.Ad.Servers")).into_iter().filter(|v| !v.is_null()).collect();
    cfg_set(cfg, "Auth.Ad.Servers", Value::Array(servers));
    let ct = clamp(cfg_i(cfg, "Auth.Ad.ConnectTimeoutSeconds"), 1, 60);
    cfg_set(cfg, "Auth.Ad.ConnectTimeoutSeconds", json!(ct));
    let fh = clamp(cfg_i(cfg, "Auth.Ad.FailoverHoldSeconds"), 0, 3600);
    cfg_set(cfg, "Auth.Ad.FailoverHoldSeconds", json!(fh));
    let hc = cfg_i(cfg, "Auth.Ad.HealthCheckSeconds");
    cfg_set(cfg, "Auth.Ad.HealthCheckSeconds", json!(if hc <= 0 { 0 } else { clamp(hc, 30, 3600) }));
    let ar: Vec<Value> = as_array(&cfg_at(cfg, "Backup.AllowedRoots")).into_iter().filter(ps_bool).collect();
    cfg_set(cfg, "Backup.AllowedRoots", Value::Array(ar));
    for bk in ["TimeoutMinutes", "RetryMinutes", "MaxRetries"] {
        let v = cfg_i(cfg, &format!("Backup.{bk}"));
        cfg_set(cfg, &format!("Backup.{bk}"), json!(v));
    }
    for p in ["Library.Metadata.Sources", "Library.Metadata.Covers.Providers", "Library.Metadata.Covers.AllowedHosts", "Library.Metadata.Images.Providers"] {
        let v = as_array(&cfg_at(cfg, p));
        cfg_set(cfg, p, Value::Array(v));
    }
    let iv = clamp(cfg_i(cfg, "Library.Metadata.Sync.IntervalDays"), 1, 3650);
    cfg_set(cfg, "Library.Metadata.Sync.IntervalDays", json!(iv));
    let mp = clamp(cfg_i(cfg, "Library.Metadata.Sync.MaxPerRun"), 1, 2000);
    cfg_set(cfg, "Library.Metadata.Sync.MaxPerRun", json!(mp));
    let rh = clamp(cfg_i(cfg, "Library.Metadata.Sync.RunHour"), 0, 23);
    cfg_set(cfg, "Library.Metadata.Sync.RunHour", json!(rh));
}

// ---------------------------------------------------------------------------
// Active Directory: Serverliste (Ad.ps1, Abschnitt „Mehrere Domänencontroller“)
// ---------------------------------------------------------------------------
const AD_HOST_RX: &str = r"^(?:[A-Za-z0-9](?:[A-Za-z0-9-]{0,62})(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,62}))*|\[[0-9A-Fa-f:.]{2,45}\])$";
pub const AD_MAX_SERVERS: usize = 10;

/// Split-AdHostPort
pub fn split_ad_host_port(text: &str) -> Result<(String, i64), String> {
    let mut t = net_trim(text).to_string();
    let mut port = 0i64;
    if let Some(m) = crate::util::rx(r"^(?P<h>\[[^\]]+\]|[^:]+):(?P<p>\d{1,5})$").captures(&t) {
        port = m["p"].parse().unwrap_or(0);
        t = m["h"].to_string();
    }
    if !crate::util::imatch(&t, AD_HOST_RX) || crate::log::len_utf16(&t) > 255 {
        return Err(format!("Ungültiger Domänencontroller „{text}“ (erlaubt: Rechnername, FQDN oder IP-Adresse, optional mit :Port)."));
    }
    if port != 0 && !(1..=65535).contains(&port) {
        return Err(format!("Ungültiger Port in „{text}“."));
    }
    Ok((t, port))
}

#[derive(Debug, Clone)]
pub struct AdServerEntry {
    pub host: String,
    pub port: i64,
    pub tls: String,
}

impl AdServerEntry {
    pub fn to_value(&self) -> Value {
        let mut o = Obj::new();
        o.insert("Host".into(), json!(self.host));
        o.insert("Port".into(), json!(self.port));
        o.insert("Tls".into(), json!(self.tls));
        Value::Object(o)
    }
}

fn dict_get_either<'a>(o: &'a Obj, a: &str, b: &str) -> Option<&'a Value> {
    o.get(a).or_else(|| o.get(b)).or_else(|| obj_get(o, a))
}

/// ConvertTo-AdServerEntry
pub fn convert_ad_server_entry(raw: &Value) -> Result<AdServerEntry, String> {
    match raw {
        Value::String(s) => {
            let (h, p) = split_ad_host_port(s)?;
            Ok(AdServerEntry { host: h, port: p, tls: String::new() })
        }
        Value::Object(o) => {
            let h = dict_get_either(o, "Host", "host").map(ps_str).unwrap_or_default();
            let (host, mut port) = split_ad_host_port(&h)?;
            if let Some(pv) = dict_get_either(o, "Port", "port") {
                if !pv.is_null() && !net_trim(&ps_str(pv)).is_empty() {
                    match crate::util::try_parse_int(net_trim(&ps_str(pv))) {
                        Some(n) if (0..=65535).contains(&n) => {
                            if n != 0 {
                                port = n as i64;
                            }
                        }
                        _ => return Err(format!("Ungültiger Port beim Server „{host}“.")),
                    }
                }
            }
            let mut tls = dict_get_either(o, "Tls", "tls").map(|v| net_trim(&ps_str(v)).to_string()).unwrap_or_default();
            if tls == "Shared" {
                tls = String::new();
            }
            if !["", "Ssl", "StartTls", "None"].contains(&tls.as_str()) {
                return Err(format!("Ungültige Verschlüsselung „{tls}“ beim Server „{host}“ (erlaubt: leer = gemeinsam, Ssl, StartTls, None)."));
            }
            Ok(AdServerEntry { host, port, tls })
        }
        _ => Err("Ungültiger Eintrag in der Serverliste.".into()),
    }
}

/// ConvertTo-AdServerList
pub fn convert_ad_server_list(raw: &Value) -> Result<Vec<AdServerEntry>, String> {
    let items: Vec<Value> = match raw {
        Value::Null => vec![],
        Value::String(s) => crate::util::rx(r"[,;\s]+").split(s).filter(|x| !x.is_empty()).map(|x| json!(x)).collect(),
        Value::Object(_) => vec![raw.clone()],
        Value::Array(a) => a.clone(),
        _ => return Err("Serverliste erwartet.".into()),
    };
    let mut out: Vec<AdServerEntry> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for it in items {
        if it.is_null() {
            continue;
        }
        if let Value::String(s) = &it {
            if net_trim(s).is_empty() {
                continue;
            }
        }
        if let Value::Object(o) = &it {
            let mut hv = String::new();
            for k in ["Host", "host"] {
                if let Some(v) = o.get(k) {
                    hv = ps_str(v);
                }
            }
            if net_trim(&hv).is_empty() {
                continue;
            }
        }
        let e = convert_ad_server_entry(&it)?;
        let key = format!("{}:{}", e.host.to_lowercase(), e.port);
        if !seen.insert(key) {
            return Err(format!("Der Server „{}“ steht doppelt in der Liste.", e.host));
        }
        out.push(e);
    }
    if out.len() > AD_MAX_SERVERS {
        return Err(format!("Höchstens {AD_MAX_SERVERS} Domänencontroller."));
    }
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct AdServer {
    pub host: String,
    pub port: u16,
    pub ssl: bool,
    pub start_tls: bool,
    pub tls: String,
    pub key: String,
    pub index: usize,
    pub label: String,
}

fn ad_raw_list(cfg: &Value) -> Vec<Value> {
    let servers: Vec<Value> = as_array(&cfg_at(cfg, "Auth.Ad.Servers")).into_iter().filter(|v| !v.is_null()).collect();
    if !servers.is_empty() {
        return servers;
    }
    let host = net_trim(&cfg_s(cfg, "Auth.Ad.Host")).to_string();
    if host.is_empty() {
        return vec![];
    }
    crate::util::rx(r"[,;\s]+").split(&host).filter(|x| !x.is_empty()).map(|x| json!(x)).collect()
}

/// Get-AdServerList (wirksame, geordnete Liste)
pub fn get_ad_server_list(cfg: &Value) -> Vec<AdServer> {
    let mut out: Vec<AdServer> = Vec::new();
    if cfg_find(cfg, "Auth.Ad").is_none() {
        return out;
    }
    let mut i = 0;
    for r in ad_raw_list(cfg) {
        let e = match convert_ad_server_entry(&r) {
            Ok(e) => e,
            Err(m) => {
                crate::log_warn!("Auth.Ad.Servers: Eintrag übersprungen: {m}");
                continue;
            }
        };
        let mut port = e.port;
        if port == 0 {
            port = cfg_i(cfg, "Auth.Ad.Port");
        }
        if port <= 0 {
            port = 636;
        }
        let mut ssl = cfg_b(cfg, "Auth.Ad.UseSsl");
        let mut stls = cfg_b(cfg, "Auth.Ad.UseStartTls");
        match e.tls.as_str() {
            "Ssl" => {
                ssl = true;
                stls = false;
            }
            "StartTls" => {
                ssl = false;
                stls = true;
            }
            "None" => {
                ssl = false;
                stls = false;
            }
            _ => {}
        }
        let key = format!("{}:{}", e.host.to_lowercase(), port);
        if out.iter().any(|s| s.key == key) {
            continue;
        }
        out.push(AdServer { host: e.host.clone(), port: port as u16, ssl, start_tls: stls, tls: e.tls.clone(), key, index: i, label: format!("{}:{}", e.host, port) });
        i += 1;
    }
    out
}

/// Get-AdServerEditList (für die Oberfläche)
pub fn get_ad_server_edit_list(cfg: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for r in ad_raw_list(cfg) {
        match convert_ad_server_entry(&r) {
            Ok(e) => {
                let mut o = Obj::new();
                o.insert("host".into(), json!(e.host));
                o.insert("port".into(), if e.port > 0 { json!(e.port) } else { Value::Null });
                o.insert("tls".into(), json!(e.tls));
                out.push(Value::Object(o));
            }
            Err(_) => {
                let mut o = Obj::new();
                let h = match &r {
                    Value::Object(m) => m.get("Host").map(ps_str).unwrap_or_default(),
                    other => ps_str(other),
                };
                o.insert("host".into(), json!(h));
                o.insert("port".into(), Value::Null);
                o.insert("tls".into(), json!(""));
                out.push(Value::Object(o));
            }
        }
    }
    out
}

/// Test-AdEnabled
pub fn test_ad_enabled(cfg: &Value) -> bool {
    if cfg_find(cfg, "Auth.Ad").is_none() {
        return false;
    }
    let servers: Vec<Value> = as_array(&cfg_at(cfg, "Auth.Ad.Servers")).into_iter().filter(|v| !v.is_null()).collect();
    if !servers.is_empty() {
        return !get_ad_server_list(cfg).is_empty();
    }
    !net_trim(&cfg_s(cfg, "Auth.Ad.Host")).is_empty()
}

/// Get-AuthModeLabel
pub fn auth_mode_label(cfg: &Value) -> &'static str {
    if test_ad_enabled(cfg) { "AD" } else { "Local" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_merge() {
        let c = read_app_config(Some(&json!({"library": {"InventoryPrefix": "X-"}, "Auth": {"Mode": "Test"}}))).unwrap();
        assert_eq!(cfg_s(&c, "Library.InventoryPrefix"), "X-");
        assert!(cfg_find(&c, "Auth.Mode").is_none());
        assert_eq!(cfg_i(&c, "Auth.Ad.HealthCheckSeconds"), 120);
        assert!(!test_ad_enabled(&c));
        let c2 = read_app_config(Some(&json!({"Auth": {"Ad": {"Host": "dc1, dc2:389"}}}))).unwrap();
        let l = get_ad_server_list(&c2);
        assert_eq!(l.len(), 2);
        assert_eq!(l[1].label, "dc2:389");
        assert!(test_ad_enabled(&c2));
    }

    #[test]
    fn set_remove() {
        let mut v = json!({});
        cfg_set(&mut v, "A.B.C", json!(1));
        cfg_set(&mut v, "A.D", json!(2));
        cfg_remove(&mut v, "A.B.C");
        assert_eq!(v, json!({"A": {"D": 2}}));
        cfg_remove(&mut v, "A.D");
        assert_eq!(v, json!({}));
    }
}
