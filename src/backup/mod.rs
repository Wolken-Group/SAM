//! Sicherungen (Backup.ps1): Einstellungen, Zeitplan, Gesamtsicherung (pg_dump), Aufbewahrung, Pfadprüfung, Auftragssteuerung.
//!
//! Eine Gesamtsicherung ist ein Ordner `bibliothek-JJJJMMTT-HHMMSS` im eingestellten Speicherpfad:
//! - `database.dump`: die Datenbank im Custom-Format von pg_dump (zurückspielen mit pg_restore bzw. `sam restore`)
//! - `config/`: settings.json (Abschrift der Einstellungen aus der Datenbank, Kennwörter und API-Schlüssel entfernt) und Logo – wenn
//!   „Konfiguration“ gewählt ist. Direkt eingetragene API-Schlüssel (Tabelle app_secrets) werden nie gesichert.
//! - `manifest.json`: Inhalt, Version, Schema-Version, Größe und SHA-256 jeder Datei
//!
//! Der Ordner entsteht zuerst als `.partial-…` und wird erst nach erfolgreichem Abschluss umbenannt. Eine Sicherung ohne
//! manifest.json (abgebrochen) wird nie als vollständig angezeigt und nie von der Aufbewahrung gelöscht oder mitgezählt.
//! Ein Auftrag läuft als eigene tokio-Aufgabe (`start_backup_job`); der Zeitplan wird alle 30 Sekunden aus der Hauptschleife geprüft.
//! Sicherungen je Schule (Revisionen) stehen unter `<Speicherpfad>/mandanten/<schule>/` und werden in [`tenant`] behandelt.
//! Es läuft immer höchstens ein Auftrag (Gesamtsicherung, Sicherung einer Schule, Vorschau oder Wiederherstellung) gleichzeitig.

pub mod pgtools;
pub mod tenant;

use crate::config::{cfg_at, cfg_i, cfg_list, cfg_s, get_config_secret};
use crate::db::{write_audit_system, Db};
use crate::error::ApiResult;
use crate::state::{cfg, st};
use crate::util::*;
use chrono::{DateTime, Datelike, Duration as CDuration, Local, LocalResult, NaiveDateTime, TimeZone, Utc};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use pgtools::{find_pg_tool, get_pg_tool_version, invoke_backup_process};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const BACKUP_NAME_RX: &str = r"^bibliothek-\d{8}-\d{6}$";

/// Auswählbarer Inhalt einer Gesamtsicherung. `tables`: Tabellen, deren DATEN weggelassen werden, wenn der Inhalt nicht gewählt ist
/// (die Struktur bleibt immer erhalten). Alle übrigen Tabellen gehören zu „catalog“ und werden immer gesichert, sobald irgendein
/// Datenbank-Inhalt gewählt ist.
pub struct ContentDef {
    pub key: &'static str,
    pub db: bool,
    pub default: bool,
    pub tables: &'static [&'static str],
    pub label: &'static str,
    pub help: &'static str,
}

pub const BACKUP_CONTENT_DEFS: &[ContentDef] = &[
    ContentDef {
        key: "catalog",
        db: true,
        default: true,
        tables: &[],
        label: "Stammdaten und Bestand",
        help: "Schulen, Benutzer, Rechte, Einstellungen der Oberfläche (Einstellungen und Datenquellen, ohne direkt eingetragene API-Schlüssel), Grundarten, Medien mit Katalogdaten, Kategorien, Gruppen, Schäden, Inventarnummern-Muster und Änderungsvorschläge. Grundlage aller Datenbank-Inhalte.",
    },
    ContentDef {
        key: "loans",
        db: true,
        default: true,
        tables: &["loans", "reservations", "bookings"],
        label: "Ausleihen, Vormerkungen und Kalender-Reservierungen",
        help: "Aktuelle und frühere Ausleihen, Vormerkungen und Buchungen. Ohne diesen Inhalt gehen nach einer Wiederherstellung alle Ausleihen verloren.",
    },
    ContentDef {
        key: "images",
        db: true,
        default: true,
        tables: &["images"],
        label: "Titelbilder",
        help: "Cover und Fotos (liegen in der Datenbank und sind meist der größte Teil). Ohne Bilder lassen sich Cover nach einer Wiederherstellung mit „Cover nachladen“ neu holen; selbst hochgeladene Fotos gehen verloren.",
    },
    ContentDef { key: "audit", db: true, default: true, tables: &["audit_log"], label: "Protokoll", help: "Wer hat wann was getan (Seite „Protokoll“)." },
    ContentDef {
        key: "mailqueue",
        db: true,
        default: false,
        tables: &["mail_outbox"],
        label: "Mail-Warteschlange",
        help: "Noch nicht versandte und kürzlich versandte Benachrichtigungen. Für eine Wiederherstellung meist nicht nötig.",
    },
    ContentDef {
        key: "config",
        db: false,
        default: true,
        tables: &[],
        label: "Einstellungen (Abschrift) und Logo",
        help: "Abschrift der Einstellungen aus der Datenbank (settings.json, nur zum Nachlesen) und die Logo-Datei des Schulträgers. Kennwörter und API-Schlüssel werden durch leere Werte ersetzt; Zugangsdaten aus der Umgebungsdatei (systemd) bzw. secrets.env werden nicht gesichert. Die Einstellungen selbst stecken in der Datenbank-Sicherung (Stammdaten und Bestand).",
    },
];

pub fn get_backup_content_keys() -> Vec<&'static str> {
    BACKUP_CONTENT_DEFS.iter().map(|d| d.key).collect()
}

// ---------------------------------------------------------------------------
// Gemeinsamer Zustand des laufenden Auftrags (Get-BackupState)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct JobInfo {
    pub id: String,
    pub ty: String,
    pub tenant: String,
    pub name: String,
    pub by: String,
}

#[derive(Clone, Debug)]
pub struct JobResult {
    pub id: String,
    pub ty: String,
    pub tenant: String,
    pub name: String,
    pub by: String,
    pub ok: bool,
    pub message: String,
    pub report: Value,
    pub folder: String,
    pub finished_at: String,
}

/// Gemerkte Vorschau: Eine Wiederherstellung ist nur nach einer Vorschau derselben Revision möglich (30 Minuten gültig)
#[derive(Clone, Debug)]
pub struct PreviewMark {
    pub tenant: String,
    pub name: String,
    pub at: DateTime<Utc>,
}

#[derive(Default)]
pub struct BackupState {
    pub running: bool,
    pub phase: String,
    pub started: String,
    pub job: Option<JobInfo>,
    pub result: Option<JobResult>,
    pub previews: HashMap<String, PreviewMark>,
}

pub static BACKUP_STATE: Lazy<Mutex<BackupState>> = Lazy::new(|| Mutex::new(BackupState::default()));

pub fn backup_running() -> bool {
    BACKUP_STATE.lock().running
}

pub fn set_phase(p: impl Into<String>) {
    BACKUP_STATE.lock().phase = p.into();
}

/// Auftrag für `start_backup_job`: Type full | tenant | preview | restore
#[derive(Clone, Debug, Default)]
pub struct JobSpec {
    pub ty: String,
    pub tenant: String,
    pub name: String,
    pub kind: String,
    pub by: String,
    pub description: String,
}

/// Ergebnis eines Laufs (Hashtable `ok, folder, bytes, message, removed, checksum, report`)
#[derive(Clone, Debug, Default)]
pub struct RunResult {
    pub ok: bool,
    pub folder: String,
    pub bytes: i64,
    pub message: String,
    pub removed: Vec<String>,
    pub checksum: String,
    pub report: Value,
}

impl RunResult {
    pub fn fail(message: impl Into<String>) -> Self {
        RunResult { ok: false, message: message.into(), ..Default::default() }
    }
}

// ---------------------------------------------------------------------------
// Hilfen: Größe, Zeit, Dateien
// ---------------------------------------------------------------------------

fn group_de(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// Format-BackupSize: „{N0} Byte“ unter 1024, sonst eine Nachkommastelle (de-DE) mit KB/MB/GB/TB
pub fn format_backup_size(bytes: i64) -> String {
    let mut b = bytes as f64;
    if b < 1024.0 {
        return format!("{} Byte", group_de(bytes));
    }
    let units = ["KB", "MB", "GB", "TB"];
    let mut i: i32 = -1;
    while b >= 1024.0 && i < 3 {
        b /= 1024.0;
        i += 1;
    }
    // .NET rundet bei der Zahlformatierung kaufmännisch (vom Nullpunkt weg)
    let r = (b * 10.0).round() as i64;
    format!("{},{} {}", group_de(r / 10), (r % 10).abs(), units[i as usize])
}

/// ConvertFrom-IsoUtc
pub fn from_iso_utc(text: &str) -> Option<DateTime<Utc>> {
    let s = net_trim(text);
    if s.is_empty() {
        return None;
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&Utc));
    }
    for f in ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, f) {
            return Some(Utc.from_utc_datetime(&n));
        }
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0)?));
    }
    None
}

/// ConvertTo-IsoUtc
pub fn to_iso_utc(t: &DateTime<Utc>) -> String {
    iso_utc(t)
}

pub fn now_iso() -> String {
    iso_utc(&Utc::now())
}

/// Ortszeit (ohne Zeitzone) eines UTC-Zeitpunkts – wie `.ToLocalTime()` für die Zeitplan-Rechnung
pub fn to_local_naive(t: &DateTime<Utc>) -> NaiveDateTime {
    t.with_timezone(&Local).naive_local()
}

/// Ortszeit → UTC (`.ToUniversalTime()`); in der Lücke der Sommerzeitumstellung wie .NET mit dem Versatz vor der Lücke
pub fn local_naive_to_utc(n: &NaiveDateTime) -> DateTime<Utc> {
    match Local.from_local_datetime(n) {
        LocalResult::Single(d) => d.with_timezone(&Utc),
        LocalResult::Ambiguous(a, _) => a.with_timezone(&Utc),
        LocalResult::None => {
            let later = *n + CDuration::hours(1);
            match Local.from_local_datetime(&later).earliest() {
                Some(d) => d.with_timezone(&Utc) - CDuration::hours(1),
                None => Utc.from_utc_datetime(n),
            }
        }
    }
}

/// `@($x)` einer Manifest-Angabe: Liste bleibt Liste, Einzelwert wird zur Liste mit einem Element (auch $null)
pub fn ps_array(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.clone(),
        other => vec![other.clone()],
    }
}

/// Zeitangabe aus einem Manifest (Get-ManifestIso)
pub fn manifest_iso(v: &Value) -> String {
    ps_str(v)
}

/// SHA-256 einer Datei (Kleinbuchstaben), in einem eigenen Thread berechnet
pub async fn file_sha256(path: &Path) -> std::io::Result<String> {
    let p = path.to_path_buf();
    tokio::task::spawn_blocking(move || -> std::io::Result<String> {
        use sha2::{Digest, Sha256};
        let mut f = std::fs::File::open(&p)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        Ok(hex::encode(h.finalize()))
    })
    .await
    .map_err(std::io::Error::other)?
}

/// Relativer Name („data/x.jsonl.gz“) als Pfad unterhalb von `dir`
pub fn rel_path(dir: &Path, rel: &str) -> PathBuf {
    let mut p = dir.to_path_buf();
    for seg in rel.split(['/', '\\']) {
        if !seg.is_empty() {
            p.push(seg);
        }
    }
    p
}

/// Get-BackupFileEntry: name, bytes, sha256
pub async fn get_backup_file_entry(dir: &Path, rel: &str) -> Result<Obj, String> {
    let f = rel_path(dir, rel);
    let meta = std::fs::metadata(&f).map_err(|e| io_message(&e, &f))?;
    let sha = file_sha256(&f).await.map_err(|e| io_message(&e, &f))?;
    Ok(obj! { "name" => rel, "bytes" => meta.len() as i64, "sha256" => sha })
}

/// Fehlermeldung einer Dateioperation (ähnlich den .NET-Meldungen, auf die die Oberfläche Hinweise stützt)
pub fn io_message(e: &std::io::Error, path: &Path) -> String {
    let p = path.to_string_lossy();
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => format!("Access to the path '{p}' is denied."),
        std::io::ErrorKind::NotFound => format!("Could not find a part of the path '{p}'."),
        _ => {
            let t = e.to_string();
            let t = rx(r"\s*\(os error \d+\)$").replace(&t, "").into_owned();
            format!("{t} : '{p}'")
        }
    }
}

pub fn host_name() -> String {
    hostname::get().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `[int]((Get-Date) - $t0).TotalSeconds`
fn elapsed_seconds(t0: &DateTime<Utc>) -> i64 {
    let ms = (Utc::now() - *t0).num_milliseconds() as f64 / 1000.0;
    round_half_even(ms) as i64
}

/// `$text.Substring(0, max) + ' …'` bei Überlänge (UTF-16)
pub fn cut_message(text: &str, max: usize) -> String {
    if len_utf16(text) > max {
        format!("{} …", truncate_utf16(text, max))
    } else {
        text.to_string()
    }
}

/// Meldungstext eines Fehlers wie `$_.Exception.Message`
pub fn err_text(e: &crate::error::ApiError) -> String {
    e.to_string()
}

/// Manifest als JSON-Datei (`ConvertTo-Json` + Zeilenumbruch, UTF-8 ohne BOM)
pub fn write_manifest(path: &Path, manifest: &Value) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    text.push_str(if cfg!(windows) { "\r\n" } else { "\n" });
    std::fs::write(path, text).map_err(|e| io_message(&e, path))
}

// ---------------------------------------------------------------------------
// Speicherpfad
// ---------------------------------------------------------------------------

/// Get-BackupDefaultPath
pub fn get_backup_default_path() -> String {
    let c = net_trim(&cfg_s(&cfg(), "Backup.DefaultPath")).to_string();
    if !c.is_empty() {
        return c;
    }
    if cfg!(windows) {
        return st().root.join("backups").to_string_lossy().into_owned();
    }
    "/var/lib/bibliothek/backups".to_string()
}

fn path_eq(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.to_uppercase() == b.to_uppercase()
    } else {
        a == b
    }
}

fn trim_seps(s: &str) -> &str {
    s.trim_end_matches(['\\', '/'])
}

/// Test-PathInside
pub fn test_path_inside(path: &str, parent: &str) -> bool {
    let p = trim_seps(path);
    let q = trim_seps(parent);
    if path_eq(p, q) {
        return true;
    }
    let prefix = format!("{q}{}", std::path::MAIN_SEPARATOR);
    if cfg!(windows) {
        p.to_uppercase().starts_with(&prefix.to_uppercase())
    } else {
        p.starts_with(&prefix)
    }
}

fn normalize_segments<'a>(segs: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut out: Vec<&str> = Vec::new();
    for s in segs {
        match s {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            x => out.push(x),
        }
    }
    out
}

/// Wurzel eines vollständigen Pfads (`[System.IO.Path]::GetPathRoot`)
pub fn get_path_root(full: &str) -> String {
    if cfg!(windows) {
        let s = full.replace('/', "\\");
        if let Some(r) = s.strip_prefix("\\\\") {
            let mut it = r.split('\\').filter(|x| !x.is_empty());
            let server = it.next().unwrap_or("");
            let share = it.next().unwrap_or("");
            return format!("\\\\{server}\\{share}");
        }
        if s.len() >= 2 && s.as_bytes()[1] == b':' {
            return format!("{}\\", &s[..2]);
        }
        String::new()
    } else if full.starts_with('/') {
        "/".to_string()
    } else {
        String::new()
    }
}

/// `[System.IO.Path]::GetFullPath`: Trenner vereinheitlichen, „.“ und doppelte Trenner entfernen, „..“ auflösen
pub fn get_full_path(p: &str) -> String {
    if cfg!(windows) {
        let mut s = p.replace('/', "\\");
        let is_abs = s.starts_with("\\\\") || (s.len() >= 2 && s.as_bytes()[1] == b':');
        if !is_abs {
            let cwd = std::env::current_dir().map(|c| c.to_string_lossy().into_owned()).unwrap_or_default();
            s = format!("{}\\{}", cwd.trim_end_matches('\\'), s.trim_start_matches('\\'));
        }
        let root = get_path_root(&s);
        let rest = &s[root.len().min(s.len())..];
        let segs = normalize_segments(rest.split('\\'));
        let root = if root.ends_with('\\') { root } else { format!("{root}\\") };
        format!("{}{}", root, segs.join("\\"))
    } else {
        let abs = if p.starts_with('/') {
            p.to_string()
        } else {
            let cwd = std::env::current_dir().map(|c| c.to_string_lossy().into_owned()).unwrap_or_default();
            format!("{}/{}", cwd.trim_end_matches('/'), p)
        };
        format!("/{}", normalize_segments(abs.split('/')).join("/"))
    }
}

fn join_path(a: &str, b: &str) -> String {
    format!("{}{}{}", trim_seps(a), std::path::MAIN_SEPARATOR, b)
}

/// Resolve-BackupPath: prüft die Schreibweise und liefert den vollständigen, bereinigten Pfad. Leer = Standardpfad.
pub fn resolve_backup_path(path: &str) -> Result<String, String> {
    let mut p = net_trim(path).to_string();
    if p.is_empty() {
        p = get_backup_default_path();
    }
    if len_utf16(&p) > 500 {
        return Err("Der Pfad ist zu lang (höchstens 500 Zeichen).".into());
    }
    if p.chars().any(|c| (c as u32) < 0x20) {
        return Err("Der Pfad enthält Steuerzeichen.".into());
    }
    if cfg!(windows) {
        if !imatch(&p, r"^([A-Za-z]:[\\/]|\\\\[^\\/]+[\\/][^\\/]+)") {
            return Err(r"Bitte einen vollständigen Pfad angeben, z. B. D:\Sicherung oder \\server\freigabe\bibliothek.".into());
        }
    } else if !p.starts_with('/') {
        return Err("Bitte einen vollständigen Pfad angeben, der mit / beginnt (z. B. /mnt/sicherung/bibliothek).".into());
    }
    if p.split(['\\', '/']).any(|s| s == "..") {
        return Err("Der Pfad darf kein „..“ enthalten.".into());
    }
    let full = get_full_path(&p);
    let root_of = get_path_root(&full);
    if trim_seps(&full).to_lowercase() == trim_seps(&root_of).to_lowercase() {
        return Err("Das Wurzelverzeichnis ist als Speicherpfad nicht erlaubt. Bitte einen Unterordner wählen.".into());
    }
    let full = trim_seps(&full).to_string();
    let app = get_full_path(&st().root.to_string_lossy());
    let app = trim_seps(&app).to_string();
    if path_eq(&full, &app) {
        return Err("Der Speicherpfad darf nicht der Programmordner selbst sein.".into());
    }
    for sub in ["www", "lib", "db", "bin", "config", "windows"] {
        if test_path_inside(&full, &join_path(&app, sub)) {
            return Err(format!("Der Speicherpfad darf nicht in einem Programmordner der Anwendung liegen ({sub})."));
        }
    }
    let allowed: Vec<String> = cfg_list(&cfg(), "Backup.AllowedRoots").into_iter().filter(|a| !a.is_empty()).collect();
    if !allowed.is_empty() && !allowed.iter().any(|a| test_path_inside(&full, &get_full_path(a))) {
        return Err(format!("Der Pfad liegt nicht in einem erlaubten Bereich (Backup.AllowedRoots in der Konfiguration: {}).", allowed.join(", ")));
    }
    Ok(full)
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetDiskFreeSpaceExW(dir: *const u16, free_to_caller: *mut u64, total: *mut u64, total_free: *mut u64) -> i32;
}

/// Get-BackupFreeSpace: freier Speicherplatz in Byte oder None, wenn er sich nicht ermitteln lässt
pub async fn get_backup_free_space(path: &str) -> Option<i64> {
    #[cfg(windows)]
    {
        if !imatch(path, "^[A-Za-z]:") {
            return None;
        }
        let root: Vec<u16> = format!("{}:\\", &path[..1]).encode_utf16().chain(std::iter::once(0)).collect();
        let (mut free, mut total, mut tf) = (0u64, 0u64, 0u64);
        // SAFETY: nullterminierte UTF-16-Zeichenkette und gültige Zeiger auf lokale Variablen
        let ok = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, &mut tf) };
        if ok != 0 {
            Some(free as i64)
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        let mut existing = PathBuf::from(path);
        while !existing.is_dir() {
            match existing.parent() {
                Some(p) if !p.as_os_str().is_empty() => existing = p.to_path_buf(),
                _ => return None,
            }
        }
        let r = invoke_backup_process("df", &["-Pk".to_string(), "--".to_string(), existing.to_string_lossy().into_owned()], &HashMap::new(), 15).await.ok()?;
        if r.code != 0 {
            return None;
        }
        let line = r.out.split('\n').rfind(|l| !net_trim(l).is_empty())?;
        let cols: Vec<&str> = rx(r"\s+").split(line).collect();
        if cols.len() >= 4 {
            return cols[3].parse::<i64>().ok().map(|v| v * 1024);
        }
        None
    }
}

/// Test-BackupTarget: legt den Ordner bei Bedarf an und prüft per Testdatei, ob die Anwendung dort schreiben darf.
pub async fn test_backup_target(path: &str) -> Obj {
    let mut res = obj! { "ok" => false, "path" => "", "message" => "", "created" => false, "freeBytes" => Value::Null };
    let full = match resolve_backup_path(path) {
        Ok(f) => f,
        Err(m) => {
            res.insert("message".into(), json!(m));
            return res;
        }
    };
    res.insert("path".into(), json!(full));
    let dir = PathBuf::from(&full);
    let mut created = false;
    let mut failure: Option<String> = None;
    if !dir.is_dir() {
        match std::fs::create_dir_all(&dir) {
            Ok(()) => created = true,
            Err(e) => failure = Some(io_message(&e, &dir)),
        }
    }
    res.insert("created".into(), json!(created));
    if failure.is_none() {
        let probe = dir.join(format!(".schreibtest-{}", uuid::Uuid::new_v4().simple()));
        if let Err(e) = std::fs::write(&probe, "ok").and_then(|_| std::fs::remove_file(&probe)) {
            failure = Some(io_message(&e, &probe));
        }
    }
    if let Some(mut msg) = failure {
        if imatch(&msg, "read-only|schreibgesch") {
            msg.push_str(" – Unter Linux erlaubt der systemd-Dienst nur /var/lib/bibliothek; für andere Pfade ReadWritePaths= in der Dienstdatei ergänzen (siehe README, Abschnitt „Sicherung“).");
        }
        res.insert("message".into(), json!(format!("Im Ordner kann nicht geschrieben werden: {msg}")));
        return res;
    }
    res.insert("freeBytes".into(), json!(get_backup_free_space(&full).await));
    res.insert("ok".into(), json!(true));
    let m = if created { "Der Ordner wurde angelegt; die Anwendung kann dort schreiben." } else { "Der Ordner ist vorhanden; die Anwendung kann dort schreiben." };
    res.insert("message".into(), json!(m));
    res
}

// ---------------------------------------------------------------------------
// Einstellungen
// ---------------------------------------------------------------------------

/// Zeitplan (gemeinsam für Gesamtsicherung und Sicherung je Schule)
#[derive(Clone, Debug)]
pub struct Schedule {
    pub enabled: bool,
    pub mode: String,
    pub every_hours: i64,
    pub at_time: String,
    pub weekday: i64,
    pub schedule_since: String,
}

#[derive(Clone, Debug)]
pub struct BackupSettings {
    pub enabled: bool,
    pub mode: String,
    pub every_hours: i64,
    pub at_time: String,
    pub weekday: i64,
    pub path: String,
    pub effective_path: String,
    pub keep_count: i64,
    pub keep_days: i64,
    pub tenant_keep_count: i64,
    pub tenant_keep_days: i64,
    pub tenant_with_full: bool,
    pub contents: Vec<String>,
    pub schedule_since: String,
    pub updated_at: String,
    pub updated_by: String,
}

impl BackupSettings {
    pub fn schedule(&self) -> Schedule {
        Schedule { enabled: self.enabled, mode: self.mode.clone(), every_hours: self.every_hours, at_time: self.at_time.clone(), weekday: self.weekday, schedule_since: self.schedule_since.clone() }
    }
    pub fn to_json(&self) -> Value {
        Value::Object(obj! {
            "enabled" => self.enabled, "mode" => self.mode, "everyHours" => self.every_hours, "atTime" => self.at_time, "weekday" => self.weekday,
            "path" => self.path, "effectivePath" => self.effective_path, "keepCount" => self.keep_count, "keepDays" => self.keep_days,
            "tenantKeepCount" => self.tenant_keep_count, "tenantKeepDays" => self.tenant_keep_days, "tenantWithFull" => self.tenant_with_full,
            "contents" => self.contents, "scheduleSince" => self.schedule_since, "updatedAt" => self.updated_at, "updatedBy" => self.updated_by,
        })
    }
}

const BACKUP_SETTINGS_SQL: &str = r#"
SELECT enabled, mode, every_hours, at_time, weekday, path, keep_count, keep_days, tenant_keep_count, tenant_keep_days, tenant_with_full, contents,
       to_char(schedule_since AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS schedule_since,
       to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS updated_at, updated_by
FROM backup_settings WHERE id = 1
"#;

/// Get-BackupSettings
pub async fn get_backup_settings(db: &mut Db) -> ApiResult<BackupSettings> {
    let mut r = db.row(BACKUP_SETTINGS_SQL, &params! {}).await?;
    if r.is_none() {
        db.exec("INSERT INTO backup_settings (id) VALUES (1) ON CONFLICT DO NOTHING", &params! {}).await?;
        r = db.row(BACKUP_SETTINGS_SQL, &params! {}).await?;
    }
    let keys = get_backup_content_keys();
    let contents: Vec<String> = r.s("contents").split(',').map(|x| net_trim(x).to_string()).filter(|x| !x.is_empty() && ps_in(x, &keys)).collect();
    let stored = r.s("path");
    Ok(BackupSettings {
        enabled: r.b("enabled"),
        mode: r.s("mode"),
        every_hours: r.i("everyHours"),
        at_time: r.s("atTime"),
        weekday: r.i("weekday"),
        effective_path: if stored.is_empty() { get_backup_default_path() } else { stored.clone() },
        path: stored,
        keep_count: r.i("keepCount"),
        keep_days: r.i("keepDays"),
        tenant_keep_count: r.i("tenantKeepCount"),
        tenant_keep_days: r.i("tenantKeepDays"),
        tenant_with_full: r.b("tenantWithFull"),
        contents,
        schedule_since: r.s("scheduleSince"),
        updated_at: r.s("updatedAt"),
        updated_by: r.s("updatedBy"),
    })
}

/// Eingaben der Oberfläche (Read-BackupSettingsInput)
#[derive(Clone, Debug)]
pub struct BackupSettingsInput {
    pub enabled: bool,
    pub mode: String,
    pub every_hours: i64,
    pub at_time: String,
    pub weekday: i64,
    pub keep_count: i64,
    pub keep_days: i64,
    pub tenant_keep_count: i64,
    pub tenant_keep_days: i64,
    pub tenant_with_full: bool,
    pub path: String,
    pub contents: Vec<String>,
}

pub const AT_TIME_RX: &str = r"^([01][0-9]|2[0-3]):[0-5][0-9]$";

/// Read-BackupSettingsInput: prüft die Eingaben der Oberfläche und liefert die Werte zum Speichern (400 bei Fehlern)
pub fn read_backup_settings_input(input: &Obj) -> ApiResult<BackupSettingsInput> {
    let enabled = get_in_bool(input, "enabled");
    let mode = get_in_str(input, "mode", 10, true, "Intervall")?;
    if !ps_in(&mode, &["hours", "daily", "weekly"]) {
        stop_api!(400, "Das Intervall muss „alle n Stunden“, „täglich“ oder „wöchentlich“ sein.");
    }
    let every_hours = get_in_int(input, "everyHours", 1, 168, 24, "Stunden zwischen den Sicherungen")?;
    let mut at_time = get_in_str(input, "atTime", 5, false, "Uhrzeit")?;
    if at_time.is_empty() {
        at_time = "02:00".into();
    }
    if !imatch(&at_time, AT_TIME_RX) {
        stop_api!(400, "Die Uhrzeit muss im Format HH:MM angegeben werden (z. B. 02:00).");
    }
    let weekday = get_in_int(input, "weekday", 1, 7, 1, "Wochentag")?;
    let keep_count = get_in_int(input, "keepCount", 1, 365, 14, "Anzahl aufbewahrter Sicherungen")?;
    let keep_days = get_in_int(input, "keepDays", 0, 3650, 0, "Aufbewahrung in Tagen")?;
    let tenant_keep_count = get_in_int(input, "tenantKeepCount", 1, 365, 14, "Revisionen je Schule")?;
    let tenant_keep_days = get_in_int(input, "tenantKeepDays", 0, 3650, 0, "Aufbewahrung je Schule in Tagen")?;
    let tenant_with_full = get_in_bool(input, "tenantWithFull");
    let path = get_in_str(input, "path", 500, false, "Speicherpfad")?;
    if !path.is_empty() {
        if let Err(m) = resolve_backup_path(&path) {
            stop_api!(400, m);
        }
    }
    let raw = input.in_get("contents").unwrap_or(Value::Null);
    let items = match as_enumerable(&raw) {
        Some(i) => i,
        None => stop_api!(400, "Bitte wählen Sie die Inhalte der Sicherung aus."),
    };
    let keys = get_backup_content_keys();
    let mut set: Vec<String> = Vec::new();
    for x in items {
        let k = net_trim(&ps_str(&x)).to_string();
        if !ps_in(&k, &keys) {
            stop_api!(400, format!("Unbekannter Inhalt '{k}'."));
        }
        if !set.contains(&k) {
            set.push(k);
        }
    }
    if set.is_empty() {
        stop_api!(400, "Bitte wählen Sie mindestens einen Inhalt für die Sicherung aus.");
    }
    let needs_catalog: Vec<&str> = BACKUP_CONTENT_DEFS.iter().filter(|d| d.db && d.key != "catalog").map(|d| d.key).collect();
    if set.iter().any(|k| ps_in(k, &needs_catalog)) && !set.iter().any(|k| k == "catalog") {
        stop_api!(400, "Ausleihen, Titelbilder, Protokoll und Mail-Warteschlange lassen sich nur zusammen mit „Stammdaten und Bestand“ sichern (sie verweisen darauf).");
    }
    // feste Reihenfolge
    let contents: Vec<String> = keys.iter().filter(|k| set.iter().any(|s| s == *k)).map(|k| k.to_string()).collect();
    Ok(BackupSettingsInput { enabled, mode, every_hours, at_time, weekday, keep_count, keep_days, tenant_keep_count, tenant_keep_days, tenant_with_full, path, contents })
}

/// Save-BackupSettings (der Bezugspunkt des Zeitplans wird neu gesetzt, wenn sich der Zeitplan ändert)
pub async fn save_backup_settings(db: &mut Db, s: &BackupSettingsInput, by: &str) -> ApiResult<()> {
    let cur = get_backup_settings(db).await?;
    let changed = cur.enabled != s.enabled || !ps_eq(&cur.mode, &s.mode) || cur.every_hours != s.every_hours || !ps_eq(&cur.at_time, &s.at_time) || cur.weekday != s.weekday;
    db.exec(
        r#"
UPDATE backup_settings SET enabled = @en, mode = @mode, every_hours = @eh, at_time = @at, weekday = @wd, path = @path, keep_count = @keep, contents = @contents,
    keep_days = @kd, tenant_keep_count = @tkc, tenant_keep_days = @tkd, tenant_with_full = @twf,
    schedule_since = CASE WHEN @changed THEN now() ELSE schedule_since END, updated_at = now(), updated_by = @by
WHERE id = 1
"#,
        &params! {
            "en" => s.enabled, "mode" => s.mode.as_str(), "eh" => s.every_hours as i32, "at" => s.at_time.as_str(), "wd" => s.weekday as i32,
            "path" => s.path.as_str(), "keep" => s.keep_count as i32, "contents" => s.contents.join(","), "changed" => changed, "by" => by,
            "kd" => s.keep_days as i32, "tkc" => s.tenant_keep_count as i32, "tkd" => s.tenant_keep_days as i32, "twf" => s.tenant_with_full,
        },
    )
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Zeitplan
// ---------------------------------------------------------------------------

/// Get-BackupBaseline: spätere Zeit aus letztem Lauf und letzter Änderung des Zeitplans (lokale Serverzeit)
pub fn get_backup_baseline(s: &Schedule, last_start_utc: Option<DateTime<Utc>>) -> NaiveDateTime {
    let since = from_iso_utc(&s.schedule_since).map(|d| to_local_naive(&d)).unwrap_or_else(|| Local::now().naive_local());
    if let Some(ls) = last_start_utc {
        let ls = to_local_naive(&ls);
        if ls > since {
            return ls;
        }
    }
    since
}

/// Get-BackupPlannedTime: der erste geplante Zeitpunkt NACH dem Bezugspunkt. Ist er erreicht, ist eine Sicherung fällig – auch eine
/// verpasste (Server war aus).
pub fn get_backup_planned_time(s: &Schedule, baseline: NaiveDateTime) -> NaiveDateTime {
    if ps_eq(&s.mode, "hours") {
        return baseline + CDuration::hours(s.every_hours);
    }
    let mut parts = s.at_time.split(':');
    let h: i64 = parts.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0);
    let m: i64 = parts.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0);
    let t = CDuration::hours(h) + CDuration::minutes(m);
    let weekly = ps_eq(&s.mode, "weekly");
    let mut day = baseline.date();
    if weekly {
        for _ in 0..7 {
            if day.weekday().number_from_monday() as i64 == s.weekday {
                break;
            }
            day = day.succ_opt().unwrap_or(day);
        }
    }
    let mut slot = day.and_hms_opt(0, 0, 0).unwrap_or(baseline) + t;
    while slot <= baseline {
        slot += if weekly { CDuration::days(7) } else { CDuration::days(1) };
    }
    slot
}

/// Test-BackupDue
pub fn test_backup_due(s: &Schedule, baseline: NaiveDateTime, now: NaiveDateTime) -> bool {
    if !s.enabled {
        return false;
    }
    get_backup_planned_time(s, baseline) <= now
}

/// Geplanter Zeitpunkt als ISO-UTC-Text
pub fn planned_iso(s: &Schedule, last_start: Option<DateTime<Utc>>) -> String {
    let base = get_backup_baseline(s, last_start);
    to_iso_utc(&local_naive_to_utc(&get_backup_planned_time(s, base)))
}

/// Get-BackupLastRun
pub async fn get_backup_last_run(db: &mut Db) -> ApiResult<Option<Obj>> {
    db.row(
        r#"
SELECT id, to_char(started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS started_at,
       to_char(finished_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS finished_at,
       kind, started_by, status, message, folder, path, size_bytes, contents, description, checksum
FROM backup_runs WHERE scope = 'all' AND operation = 'backup' ORDER BY started_at DESC, id DESC LIMIT 1
"#,
        &params! {},
    )
    .await
}

/// Get-BackupFailStreak: fehlgeschlagene Läufe nach Zeitplan seit der letzten erfolgreichen Sicherung, höchstens 12 Stunden zurück
pub async fn get_backup_fail_streak(db: &mut Db) -> ApiResult<i64> {
    db.scalar_i64(
        r#"
SELECT count(*) FROM backup_runs r
WHERE r.scope = 'all' AND r.operation = 'backup' AND r.status = 'failed' AND r.kind = 'auto' AND r.started_at > now() - interval '12 hours'
  AND r.started_at > coalesce((SELECT max(started_at) FROM backup_runs WHERE status = 'ok' AND scope = 'all' AND operation = 'backup'), 'epoch'::timestamptz)
"#,
        &params! {},
    )
    .await
}

/// Test-BackupRetryDue: ein fehlgeschlagener Lauf nach Zeitplan wird nach RetryMinutes wiederholt, höchstens MaxRetries-mal
pub fn test_backup_retry_due(last: &Option<Obj>, streak: i64, now: NaiveDateTime) -> bool {
    let Some(l) = last else { return false };
    if !ps_eq(&l.s("status"), "failed") || !ps_eq(&l.s("kind"), "auto") {
        return false;
    }
    let c = cfg();
    if streak > cfg_i(&c, "Backup.MaxRetries") {
        return false;
    }
    let Some(at) = from_iso_utc(&l.s("startedAt")) else { return false };
    now >= to_local_naive(&at) + CDuration::minutes(cfg_i(&c, "Backup.RetryMinutes"))
}

/// Invoke-BackupSchedulerTick (alle 30 Sekunden aus der Hauptschleife)
pub async fn invoke_backup_scheduler_tick() -> ApiResult<()> {
    if backup_running() {
        return Ok(());
    }
    let mut due;
    {
        let mut db = crate::state::db().await?;
        let s = get_backup_settings(&mut db).await?;
        if !s.enabled {
            return Ok(());
        }
        let last = get_backup_last_run(&mut db).await?;
        let now = Local::now().naive_local();
        let last_start = last.as_ref().and_then(|l| from_iso_utc(&l.s("startedAt")));
        let base = get_backup_baseline(&s.schedule(), last_start);
        due = test_backup_due(&s.schedule(), base, now);
        if !due && last.as_ref().map(|l| ps_eq(&l.s("status"), "failed")).unwrap_or(false) {
            let streak = get_backup_fail_streak(&mut db).await?;
            due = test_backup_retry_due(&last, streak, now);
        }
        if !due && last.as_ref().map(|l| ps_eq(&l.s("status"), "running")).unwrap_or(false) {
            due = false;
        }
    }
    if due {
        start_backup_async("auto", "system", "Nach Zeitplan");
    }
    Ok(())
}

/// Invoke-TenantBackupSchedulerTick: höchstens ein fälliger Auftrag je Aufruf (der nächste folgt beim nächsten Aufruf)
pub async fn invoke_tenant_backup_scheduler_tick() -> ApiResult<()> {
    if backup_running() {
        return Ok(());
    }
    let mut due_tenant = String::new();
    {
        let mut db = crate::state::db().await?;
        let now = Local::now().naive_local();
        let rows = db.rows("SELECT b.tenant_id FROM backup_tenant_settings b JOIN tenants t ON t.id = b.tenant_id WHERE b.enabled AND t.active ORDER BY b.tenant_id", &params! {}).await?;
        for row in rows {
            let tid = row.s("tenantId");
            let ts = tenant::get_tenant_backup_settings(&mut db, &tid).await?;
            let last = tenant::get_tenant_backup_last_run(&mut db, &tid, "backup").await?;
            let last_start = last.as_ref().and_then(|l| from_iso_utc(&l.s("startedAt")));
            if last.as_ref().map(|l| ps_eq(&l.s("status"), "running")).unwrap_or(false) {
                continue;
            }
            let sch = ts.schedule();
            if test_backup_due(&sch, get_backup_baseline(&sch, last_start), now) {
                due_tenant = tid;
                break;
            }
        }
    }
    if !due_tenant.is_empty() {
        start_backup_job(JobSpec { ty: "tenant".into(), tenant: due_tenant, kind: "auto".into(), by: "system".into(), description: "Nach Zeitplan".into(), ..Default::default() });
    }
    Ok(())
}

/// Reset-BackupStaleRuns: Läufe, die beim Beenden noch liefen, als abgebrochen markieren
pub async fn reset_backup_stale_runs() -> ApiResult<()> {
    let mut db = crate::state::db().await?;
    let n = db
        .exec("UPDATE backup_runs SET status = 'failed', finished_at = now(), message = 'Abgebrochen: Die Anwendung wurde während der Sicherung beendet.' WHERE status = 'running'", &params! {})
        .await?;
    if n > 0 {
        crate::log_warn!("Sicherung: {n} unterbrochene Läufe als fehlgeschlagen markiert.");
    }
    Ok(())
}

pub async fn reset_backup_stale_runs_logged() {
    if let Err(e) = reset_backup_stale_runs().await {
        crate::log_warn!("Sicherung: Aufräumen unterbrochener Läufe nicht möglich: {e}");
    }
}

/// Zeitpläne der Gesamtsicherung und der Sicherungen je Schule (alle 30 Sekunden aus der Hauptschleife)
pub async fn scheduler_ticks() {
    if let Err(e) = invoke_backup_scheduler_tick().await {
        crate::log_error!("Sicherung (Zeitplan): {e}");
    }
    if let Err(e) = invoke_tenant_backup_scheduler_tick().await {
        crate::log_error!("Sicherung der Schulen (Zeitplan): {e}");
    }
}

// ---------------------------------------------------------------------------
// Sicherungen im Speicherpfad
// ---------------------------------------------------------------------------

/// Read-BackupManifest: manifest.json eines Sicherungsordners (nur mit app = Bibliothek)
pub fn read_backup_manifest(dir: &Path) -> Option<Obj> {
    let f = dir.join("manifest.json");
    if !f.is_file() {
        return None;
    }
    let bytes = std::fs::read(&f).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}');
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(m)) if ps_eq(&ps_str(&oget(&m, "app")), "Bibliothek") => Some(m),
        _ => None,
    }
}

/// Unterordner eines Ordners, deren Name auf das Muster passt (ohne Groß-/Kleinschreibung), absteigend sortiert
pub fn list_dirs_matching(root: &Path, pattern: &str, include_hidden: bool) -> Vec<String> {
    let mut names: Vec<String> = match std::fs::read_dir(root) {
        Ok(rd) => rd
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| include_hidden || !n.starts_with('.'))
            .filter(|n| imatch(n, pattern))
            .collect(),
        Err(_) => vec![],
    };
    names.sort_by(|a, b| b.cmp(a));
    names
}

/// Summe der Dateigrößen eines Manifests
pub fn manifest_bytes(m: &Obj) -> i64 {
    ps_array(&oget(m, "files")).iter().map(|f| ps_long0(&f.v("bytes"))).sum()
}

/// Get-BackupFiles: vollständige Sicherungen (mit Manifest), neueste zuerst
pub fn get_backup_files(root: &str) -> Vec<Obj> {
    let mut list = Vec::new();
    if root.is_empty() || !Path::new(root).is_dir() {
        return list;
    }
    for name in list_dirs_matching(Path::new(root), BACKUP_NAME_RX, false) {
        let Some(m) = read_backup_manifest(&Path::new(root).join(&name)) else { continue };
        let database = oget(&m, "database");
        let checksum = oget(&m, "checksum");
        list.push(obj! {
            "name" => name, "createdAt" => manifest_iso(&oget(&m, "createdAt")), "bytes" => manifest_bytes(&m), "contents" => ps_array(&oget(&m, "contents")),
            "version" => ps_str(&oget(&m, "version")), "schemaVersion" => oget(&m, "schemaVersion"), "kind" => ps_str(&oget(&m, "kind")),
            "startedBy" => ps_str(&oget(&m, "startedBy")), "description" => ps_str(&oget(&m, "description")), "scope" => "all",
            "checksum" => if ps_bool(&checksum) { ps_str(&checksum) } else { tenant::get_revision_checksum(&ps_array(&oget(&m, "files"))) },
            "verified" => ps_bool(&database) && ps_bool(&database.v("verified")), "hasDatabase" => ps_bool(&database), "hasConfig" => ps_bool(&oget(&m, "config")),
        });
    }
    list
}

/// Löscht Teil-Ordner (`.partial-…`), die älter als 6 Stunden sind
pub fn remove_stale_partials(root: &Path, pattern: &str) {
    let limit = std::time::SystemTime::now() - std::time::Duration::from_secs(6 * 3600);
    for name in list_dirs_matching(root, pattern, true) {
        let p = root.join(&name);
        let old = std::fs::metadata(&p).and_then(|m| m.modified()).map(|t| t < limit).unwrap_or(false);
        if old {
            let _ = std::fs::remove_dir_all(&p);
        }
    }
}

/// Remove-OldBackups: behält die neuesten `keep` Sicherungen und löscht zusätzlich Sicherungen, die älter als `days` Tage sind
/// (0 = aus; die neueste bleibt immer); entfernt außerdem liegengebliebene Teil-Ordner nach 6 Stunden.
/// Es werden ausschließlich Ordner mit passendem Namen UND gültigem Manifest gelöscht.
pub fn remove_old_backups(root: &str, keep: i64, days: i64) -> Vec<String> {
    let mut removed = Vec::new();
    let valid = get_backup_files(root);
    let limit = if days > 0 { Some(Utc::now() - CDuration::days(days)) } else { None };
    for (i, b) in valid.iter().enumerate().skip(1) {
        let old = match limit {
            Some(l) => from_iso_utc(&b.s("createdAt")).map(|c| c < l).unwrap_or(false),
            None => false,
        };
        if i as i64 >= keep || old {
            let name = b.s("name");
            match std::fs::remove_dir_all(Path::new(root).join(&name)) {
                Ok(()) => removed.push(name),
                Err(e) => crate::log_warn!("Sicherung: {name} konnte nicht gelöscht werden: {e}"),
            }
        }
    }
    remove_stale_partials(Path::new(root), r"^\.partial-bibliothek-\d{8}-\d{6}$");
    removed
}

/// Remove-BackupFolder
pub fn remove_backup_folder(root: &str, name: &str) -> Result<(), String> {
    if !imatch(name, BACKUP_NAME_RX) {
        return Err("Ungültiger Name der Sicherung.".into());
    }
    let dir = Path::new(root).join(name);
    if read_backup_manifest(&dir).is_none() {
        return Err("Sicherung nicht gefunden.".into());
    }
    std::fs::remove_dir_all(&dir).map_err(|e| io_message(&e, &dir))
}

/// Get-BackupGroupSizes: Größen der Inhalte (Schätzung für die Oberfläche)
pub async fn get_backup_group_sizes(db: &mut Db) -> ApiResult<Obj> {
    let rows = db.rows("SELECT c.relname AS name, pg_table_size(c.oid) AS bytes FROM pg_class c WHERE c.relnamespace = 'public'::regnamespace AND c.relkind = 'r'", &params! {}).await?;
    let mut by_table: HashMap<String, i64> = HashMap::new();
    let mut total = 0i64;
    for r in &rows {
        by_table.insert(r.s("name"), r.i("bytes"));
        total += r.i("bytes");
    }
    let mut sizes = Obj::new();
    let mut others = 0i64;
    for def in BACKUP_CONTENT_DEFS {
        if def.tables.is_empty() {
            continue;
        }
        let sum: i64 = def.tables.iter().map(|t| by_table.get(*t).copied().unwrap_or(0)).sum();
        sizes.insert(def.key.into(), json!(sum));
        others += sum;
    }
    sizes.insert("catalog".into(), json!(total - others));
    Ok(sizes)
}

// ---------------------------------------------------------------------------
// Sicherungslauf
// ---------------------------------------------------------------------------

pub const SECRET_NAME_RX: &str = "(password|apikey|secret|token)$";

/// Clear-ConfigSecrets: entfernt Kennwörter und API-Schlüssel (Namen, die auf Password/ApiKey/Secret/Token enden; Verweise auf
/// Umgebungsvariablen bleiben) und liefert ihre Anzahl
pub fn clear_config_secrets(node: &mut Value) -> i64 {
    let mut n = 0;
    match node {
        Value::Object(m) => {
            for (k, v) in m.iter_mut() {
                if imatch(k, SECRET_NAME_RX) && matches!(v, Value::String(s) if !s.is_empty()) {
                    *v = Value::String(String::new());
                    n += 1;
                } else {
                    n += clear_config_secrets(v);
                }
            }
        }
        Value::Array(a) => {
            for x in a.iter_mut() {
                n += clear_config_secrets(x);
            }
        }
        _ => {}
    }
    n
}

/// Copy-BackupConfig: Abschrift der Einstellungen (settings.json) und Logo nach `<dir>/config`
pub async fn copy_backup_config(dir: &Path) -> Result<(Vec<String>, i64), String> {
    let dest = dir.join("config");
    std::fs::create_dir_all(&dest).map_err(|e| io_message(&e, &dest))?;
    let mut obj = Obj::new();
    let mut redacted = 0i64;
    {
        let mut db = crate::state::db().await.map_err(|e| err_text(&e))?;
        let rows = db.rows("SELECT key, value::text AS value FROM app_settings ORDER BY key", &params! {}).await.map_err(|e| err_text(&e))?;
        for r in rows {
            let k = r.s("key");
            let mut v: Value = serde_json::from_str(&r.s("value")).unwrap_or(Value::Null);
            if imatch(&k, SECRET_NAME_RX) && matches!(&v, Value::String(s) if !s.is_empty()) {
                v = Value::String(String::new());
                redacted += 1;
            } else {
                redacted += clear_config_secrets(&mut v);
            }
            obj.insert(k, v);
        }
    }
    let mut text = serde_json::to_string_pretty(&Value::Object(obj)).map_err(|e| e.to_string())?;
    text.push_str(if cfg!(windows) { "\r\n" } else { "\n" });
    let sf = dest.join("settings.json");
    std::fs::write(&sf, text).map_err(|e| io_message(&e, &sf))?;
    let mut names = vec!["config/settings.json".to_string()];
    if let Some(logo) = crate::api::public::resolve_brand_logo_path(&cfg(), &st().root) {
        if logo.is_file() {
            let ln = logo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let target = dest.join(&ln);
            std::fs::copy(&logo, &target).map_err(|e| io_message(&e, &target))?;
            names.push(format!("config/{ln}"));
        }
    }
    Ok((names, redacted))
}

pub struct DumpInfo {
    pub tool: String,
    pub verified: bool,
    pub excluded: Vec<String>,
}

pub const PG_DUMP_MISSING: &str = "pg_dump wurde nicht gefunden. Bitte den PostgreSQL-Client installieren (Ubuntu: postgresql-client) oder Backup.PgDumpPath in der Konfiguration setzen.";

/// Umgebung für pg_dump/pg_restore aus der Datenbank-Konfiguration (Kennwort nur über PGPASSWORD, nie auf der Befehlszeile)
pub fn pg_env(app_name: &str) -> HashMap<String, String> {
    let c = cfg();
    let dbs = cfg_at(&c, "Database");
    let mut env: HashMap<String, String> = HashMap::new();
    env.insert("PGCONNECT_TIMEOUT".into(), "15".into());
    env.insert("PGAPPNAME".into(), app_name.into());
    let ssl = match cfg_s(&dbs, "SslMode").to_lowercase().as_str() {
        "disable" => Some("disable"),
        "allow" => Some("allow"),
        "prefer" => Some("prefer"),
        "require" => Some("require"),
        "verifyca" => Some("verify-ca"),
        "verifyfull" => Some("verify-full"),
        _ => None,
    };
    if let Some(m) = ssl {
        env.insert("PGSSLMODE".into(), m.into());
    }
    let pw = get_config_secret("Database.PasswordEnv", &dbs, "PasswordEnv", "Password");
    if !pw.is_empty() {
        env.insert("PGPASSWORD".into(), pw);
    }
    env
}

fn collapse_ws(s: &str) -> String {
    net_trim(&rx(r"\s+").replace_all(s, " ")).to_string()
}

/// Invoke-BackupDatabaseDump: pg_dump im Custom-Format, Daten nicht gewählter Inhalte (und immer app_secrets, rescue_access) ausgelassen;
/// Gegenprobe mit `pg_restore --list`
pub async fn invoke_backup_database_dump(out_file: &Path, contents: &[String]) -> Result<DumpInfo, String> {
    let dump = find_pg_tool("pg_dump").ok_or_else(|| PG_DUMP_MISSING.to_string())?;
    let c = cfg();
    let dbs = cfg_at(&c, "Database");
    let mut a: Vec<String> = vec!["--format=custom".into(), "--no-owner".into(), "--no-privileges".into(), "--no-password".into(), format!("--file={}", out_file.to_string_lossy())];
    a.extend(["--host".to_string(), cfg_s(&dbs, "Host"), "--port".to_string(), cfg_i(&dbs, "Port").to_string(), "--username".to_string(), cfg_s(&dbs, "User")]);
    let mut excluded: Vec<String> = Vec::new();
    for def in BACKUP_CONTENT_DEFS {
        if def.db && !def.tables.is_empty() && !ps_in(def.key, contents) {
            for t in def.tables {
                a.push(format!("--exclude-table-data=public.{t}"));
                excluded.push(t.to_string());
            }
        }
    }
    // Direkt eingetragene API-Schlüssel (Einstellungen der Oberfläche) gehören nicht in eine Sicherung, die auf anderen Rechnern liegen kann
    a.push("--exclude-table-data=public.app_secrets".into());
    excluded.push("app_secrets".into());
    // Notfallzugang (ab 19.0): Zustand und Code-Hash nicht sichern – eine Wiederherstellung darf keinen früheren Notfallcode wieder gültig
    // machen. Die Tabelle selbst (Struktur) ist in der Sicherung; nach dem Zurückspielen ist der Notfallzugang aus.
    a.push("--exclude-table-data=public.rescue_access".into());
    excluded.push("rescue_access".into());
    a.push(cfg_s(&dbs, "Name"));
    let env = pg_env("bibliothek-backup");
    let timeout = (cfg_i(&c, "Backup.TimeoutMinutes") * 60).max(0) as u64;
    let r = invoke_backup_process(&dump, &a, &env, timeout).await.map_err(|e| e.to_string())?;
    if r.code != 0 {
        let err = cut_message(&collapse_ws(&r.err), 600);
        return Err(format!("pg_dump ist fehlgeschlagen (Code {}): {err}", r.code));
    }
    if std::fs::metadata(out_file).map(|m| m.len() < 1).unwrap_or(true) {
        return Err("pg_dump hat keine Datei geliefert.".into());
    }
    // Gegenprobe: Ist die Datei als Archiv lesbar?
    let mut verified = false;
    if let Some(restore) = find_pg_tool("pg_restore") {
        let v = invoke_backup_process(&restore, &["--list".to_string(), out_file.to_string_lossy().into_owned()], &HashMap::new(), 600).await.map_err(|e| e.to_string())?;
        if v.code != 0 {
            return Err(format!("Die Datenbanksicherung ist nicht lesbar (pg_restore --list): {}", collapse_ws(&v.err)));
        }
        verified = true;
    }
    Ok(DumpInfo { tool: get_pg_tool_version(&dump).await, verified, excluded })
}

/// Set-BackupRun
async fn set_backup_run(db: &mut Db, id: i64, status: &str, message: &str, folder: &str, bytes: Option<i64>) -> ApiResult<()> {
    db.exec(
        "UPDATE backup_runs SET status = @s, finished_at = now(), message = @m, folder = @f::text, size_bytes = @b::bigint WHERE id = @id",
        &params! {"s" => status, "m" => message, "f" => null_if_empty(folder), "b" => bytes, "id" => id},
    )
    .await?;
    Ok(())
}

/// Freier Ordnername `<prefix><JJJJMMTT-HHMMSS>` (bis zu 5 Sekunden warten, wenn er schon belegt ist)
pub async fn free_folder_name(root: &Path, prefix: &str, t0: &DateTime<Local>) -> Result<String, String> {
    let mut name = format!("{prefix}{}", t0.format("%Y%m%d-%H%M%S"));
    let mut i = 0;
    while root.join(&name).exists() && i < 5 {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        name = format!("{prefix}{}", Local::now().format("%Y%m%d-%H%M%S"));
        i += 1;
    }
    if root.join(&name).exists() {
        return Err(format!("Der Ordner {name} ist schon vorhanden."));
    }
    Ok(name)
}

struct FullRunState {
    run_id: i64,
    partial: Option<PathBuf>,
}

async fn backup_run_inner(db: &mut Db, kind: &str, started_by: &str, description: &str, t0: DateTime<Utc>, rs: &mut FullRunState) -> Result<RunResult, String> {
    let e = |x: crate::error::ApiError| err_text(&x);
    let s = get_backup_settings(db).await.map_err(e)?;
    let contents = s.contents.clone();
    rs.run_id = db
        .scalar_i64(
            "INSERT INTO backup_runs (kind, started_by, status, path, contents, scope, operation, description) VALUES (@k, @b, 'running', @p, @c, 'all', 'backup', @d) RETURNING id",
            &params! {"k" => kind, "b" => started_by, "p" => s.effective_path.as_str(), "c" => contents.join(","), "d" => description},
        )
        .await
        .map_err(e)?;
    set_phase("Speicherpfad prüfen …");
    if contents.is_empty() {
        return Err("Es sind keine Inhalte für die Sicherung ausgewählt.".into());
    }
    let target = test_backup_target(&s.path).await;
    if !target.b("ok") {
        return Err(target.s("message"));
    }
    let root = PathBuf::from(target.s("path"));
    let t0_local = t0.with_timezone(&Local);
    let name = free_folder_name(&root, "bibliothek-", &t0_local).await?;
    let final_dir = root.join(&name);
    let partial = root.join(format!(".partial-{name}"));
    std::fs::create_dir_all(&partial).map_err(|x| io_message(&x, &partial))?;
    rs.partial = Some(partial.clone());

    let mut files: Vec<Value> = Vec::new();
    let db_contents: Vec<&str> = BACKUP_CONTENT_DEFS.iter().filter(|d| d.db).map(|d| d.key).collect();
    let mut manifest_db = Value::Null;
    let mut db_verified = true;
    if contents.iter().any(|c| ps_in(c, &db_contents)) {
        set_phase("Datenbank sichern …");
        let info = invoke_backup_database_dump(&partial.join("database.dump"), &contents).await?;
        files.push(Value::Object(get_backup_file_entry(&partial, "database.dump").await?));
        let c = cfg();
        db_verified = info.verified;
        manifest_db = json!({
            "name": cfg_s(&c, "Database.Name"), "host": cfg_s(&c, "Database.Host"), "port": cfg_i(&c, "Database.Port"),
            "file": "database.dump", "format": "custom", "tool": info.tool, "verified": info.verified, "excludedData": info.excluded,
        });
    }
    let mut manifest_cfg = Value::Null;
    let mut redacted = 0i64;
    if ps_in("config", &contents) {
        set_phase("Konfiguration sichern …");
        let (names, red) = copy_backup_config(&partial).await?;
        for n in names {
            files.push(Value::Object(get_backup_file_entry(&partial, &n).await?));
        }
        redacted = red;
        manifest_cfg = json!({ "redactedSecrets": red });
    }
    set_phase("Prüfsummen und Manifest …");
    let schema = db.scalar("SELECT max(version) FROM schema_version", &params! {}).await.map_err(e)?.to_json();
    let checksum = tenant::get_revision_checksum(&files);
    let mut manifest = obj! { "app" => "Bibliothek", "format" => 1, "scope" => "all" };
    manifest.insert("version".into(), json!(st().app_version));
    manifest.insert("schemaVersion".into(), schema);
    manifest.insert("createdAt".into(), json!(to_iso_utc(&t0)));
    manifest.insert("host".into(), json!(host_name()));
    manifest.insert("kind".into(), json!(kind));
    manifest.insert("startedBy".into(), json!(started_by));
    manifest.insert("description".into(), json!(description));
    manifest.insert("contents".into(), json!(contents));
    manifest.insert("database".into(), manifest_db.clone());
    manifest.insert("config".into(), manifest_cfg.clone());
    manifest.insert("files".into(), Value::Array(files.clone()));
    manifest.insert("checksum".into(), json!(checksum));
    manifest.insert("durationSeconds".into(), json!(elapsed_seconds(&t0)));
    write_manifest(&partial.join("manifest.json"), &Value::Object(manifest))?;
    std::fs::rename(&partial, &final_dir).map_err(|x| io_message(&x, &partial))?;
    rs.partial = None;
    let bytes: i64 = files.iter().map(|f| ps_long0(&f.v("bytes"))).sum();

    set_phase("Alte Sicherungen aufräumen …");
    let root_s = root.to_string_lossy().into_owned();
    let removed = remove_old_backups(&root_s, s.keep_count, s.keep_days);
    let mut msg = format!("{} Datei(en), {}", files.len(), format_backup_size(bytes));
    if !manifest_db.is_null() && !db_verified {
        msg.push_str("; Datenbank nicht gegengeprüft (pg_restore nicht gefunden)");
    }
    if !manifest_cfg.is_null() && redacted > 0 {
        msg.push_str(&format!("; {redacted} Kennwort/Schlüssel aus der Konfiguration entfernt"));
    }
    if !removed.is_empty() {
        msg.push_str(&format!("; {} ältere Sicherung(en) gelöscht", removed.len()));
    }
    // Auf Wunsch zusätzlich jede aktive Schule einzeln sichern (Revisionen je Schule, damit eine Schule allein zurückgespielt werden kann)
    if s.tenant_with_full {
        let mut ok_t = 0;
        let mut fail_t: Vec<String> = Vec::new();
        let tids: Vec<String> = db.rows("SELECT id FROM tenants WHERE active ORDER BY id", &params! {}).await.map_err(e)?.iter().map(|r| r.s("id")).collect();
        for tid in tids {
            let desc = format!("Mit Gesamtsicherung {name}{}", if description.is_empty() { String::new() } else { format!(": {description}") });
            let tr = tenant::invoke_tenant_backup_run(&tid, kind, started_by, &desc, None, &[]).await;
            if tr.ok {
                ok_t += 1;
            } else {
                fail_t.push(tid);
            }
        }
        msg.push_str(&format!("; {ok_t} Schule(n) einzeln gesichert"));
        if !fail_t.is_empty() {
            msg.push_str(&format!("; fehlgeschlagen: {}", fail_t.join(", ")));
        }
    }
    set_backup_run(db, rs.run_id, "ok", &msg, &name, Some(bytes)).await.map_err(e)?;
    db.exec("UPDATE backup_runs SET checksum = @c WHERE id = @id", &params! {"c" => checksum.as_str(), "id" => rs.run_id}).await.map_err(e)?;
    db.exec("DELETE FROM backup_runs WHERE id NOT IN (SELECT id FROM backup_runs ORDER BY started_at DESC, id DESC LIMIT 1000)", &params! {}).await.map_err(e)?;
    write_audit_system(db, started_by, "backup.run", &name, Some(json!({ "kind": kind, "bytes": bytes, "contents": contents, "description": description, "checksum": checksum })))
        .await
        .map_err(e)?;
    crate::log_info!("Sicherung {name} abgeschlossen ({msg}).");
    Ok(RunResult { ok: true, folder: name, bytes, message: msg, removed, checksum, report: Value::Null })
}

/// Invoke-BackupRun: führt eine Gesamtsicherung aus (über `invoke_backup_job` oder – in Tests – direkt)
pub async fn invoke_backup_run(kind: &str, started_by: &str, description: &str) -> RunResult {
    let t0 = Utc::now();
    let mut db = match crate::state::db().await {
        Ok(d) => d,
        Err(e) => {
            let m = err_text(&e);
            crate::log_error!("Sicherung: {m}");
            return RunResult::fail(m);
        }
    };
    let mut rs = FullRunState { run_id: 0, partial: None };
    match backup_run_inner(&mut db, kind, started_by, description, t0, &mut rs).await {
        Ok(r) => r,
        Err(err) => {
            let err = cut_message(&err, 800);
            if let Some(p) = rs.partial.take() {
                let _ = std::fs::remove_dir_all(p);
            }
            if rs.run_id > 0 {
                let _ = set_backup_run(&mut db, rs.run_id, "failed", &err, "", None).await;
            }
            let _ = write_audit_system(&mut db, started_by, "backup.failed", "", Some(json!({ "kind": kind, "message": err }))).await;
            crate::log_error!("Sicherung fehlgeschlagen: {err}");
            RunResult { ok: false, message: err, ..Default::default() }
        }
    }
}

// ---------------------------------------------------------------------------
// Aufträge im Hintergrund
// ---------------------------------------------------------------------------

/// Start-BackupJob: startet einen Auftrag im Hintergrund. Rückgabe: Kennung des Auftrags; None, wenn schon einer läuft.
///   full     Gesamtsicherung (kind, by, description)
///   tenant   Sicherung einer Schule (tenant, kind, by, description)
///   preview  Trockenlauf einer Wiederherstellung (tenant, name, by)
///   restore  Wiederherstellung (tenant, name, by, description); legt vorher automatisch eine Revision an
/// Das Ergebnis von Vorschau und Wiederherstellung steht danach in `BACKUP_STATE.result` (für die Oberfläche).
pub fn start_backup_job(spec: JobSpec) -> Option<String> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    {
        let mut s = BACKUP_STATE.lock();
        if s.running {
            return None;
        }
        s.running = true;
        s.phase = "startet …".into();
        s.started = now_iso();
        s.job = Some(JobInfo { id: id.clone(), ty: spec.ty.clone(), tenant: spec.tenant.clone(), name: spec.name.clone(), by: spec.by.clone() });
    }
    tokio::spawn(async move {
        invoke_backup_job(spec).await;
    });
    Some(id)
}

/// Invoke-BackupJob: führt einen Auftrag aus und hält das Ergebnis fest
pub async fn invoke_backup_job(spec: JobSpec) -> RunResult {
    use futures_util::FutureExt;
    BACKUP_STATE.lock().running = true;
    let s2 = spec.clone();
    let fut = async move {
        match s2.ty.to_lowercase().as_str() {
            "full" => Ok(invoke_backup_run(&s2.kind, &s2.by, &s2.description).await),
            "tenant" => Ok(tenant::invoke_tenant_backup_run(&s2.tenant, &s2.kind, &s2.by, &s2.description, None, &[]).await),
            "preview" => Ok(tenant::invoke_tenant_restore_run(&s2.tenant, &s2.name, &s2.by, true, "").await),
            "restore" => Ok(tenant::invoke_tenant_restore_run(&s2.tenant, &s2.name, &s2.by, false, &s2.description).await),
            _ => Err(format!("Unbekannter Sicherungsauftrag '{}'.", s2.ty)),
        }
    };
    let res = match std::panic::AssertUnwindSafe(fut).catch_unwind().await {
        Ok(Ok(r)) => r,
        Ok(Err(m)) => {
            crate::log_error!("Sicherung: {m}");
            RunResult::fail(m)
        }
        Err(_) => {
            let m = "Interner Fehler im Sicherungsauftrag.".to_string();
            crate::log_error!("Sicherung: {m}");
            RunResult::fail(m)
        }
    };
    let mut st = BACKUP_STATE.lock();
    let jid = st.job.as_ref().map(|j| j.id.clone()).unwrap_or_default();
    st.result = Some(JobResult {
        id: jid.clone(),
        ty: spec.ty.clone(),
        tenant: spec.tenant.clone(),
        name: spec.name.clone(),
        by: spec.by.clone(),
        ok: res.ok,
        message: res.message.clone(),
        report: res.report.clone(),
        folder: res.folder.clone(),
        finished_at: now_iso(),
    });
    if ps_eq(&spec.ty, "preview") && res.ok {
        st.previews.insert(jid, PreviewMark { tenant: spec.tenant.clone(), name: spec.name.clone(), at: Utc::now() });
    }
    st.running = false;
    st.phase.clear();
    st.job = None;
    drop(st);
    res
}

/// Start-BackupAsync: Gesamtsicherung im Hintergrund; false, wenn schon ein Auftrag läuft
pub fn start_backup_async(kind: &str, started_by: &str, description: &str) -> bool {
    start_backup_job(JobSpec { ty: "full".into(), kind: kind.into(), by: started_by.into(), description: description.into(), ..Default::default() }).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn sizes() {
        assert_eq!(format_backup_size(0), "0 Byte");
        assert_eq!(format_backup_size(1023), "1.023 Byte");
        assert_eq!(format_backup_size(1280), "1,3 KB");
        assert_eq!(format_backup_size(1536), "1,5 KB");
        assert_eq!(format_backup_size(5 * 1024 * 1024), "5,0 MB");
        assert_eq!(format_backup_size(1023 * 1024 * 1024 + 1000 * 1024 * 1024), "2,0 GB");
    }

    fn sched(mode: &str, at: &str, wd: i64, eh: i64) -> Schedule {
        Schedule { enabled: true, mode: mode.into(), every_hours: eh, at_time: at.into(), weekday: wd, schedule_since: String::new() }
    }

    #[test]
    fn planned_times() {
        let base = NaiveDate::from_ymd_opt(2026, 12, 8).unwrap().and_hms_opt(10, 30, 0).unwrap(); // Dienstag
        assert_eq!(get_backup_planned_time(&sched("hours", "02:00", 1, 6), base), base + CDuration::hours(6));
        assert_eq!(get_backup_planned_time(&sched("daily", "02:00", 1, 24), base), NaiveDate::from_ymd_opt(2026, 12, 9).unwrap().and_hms_opt(2, 0, 0).unwrap());
        assert_eq!(get_backup_planned_time(&sched("daily", "11:00", 1, 24), base), NaiveDate::from_ymd_opt(2026, 12, 8).unwrap().and_hms_opt(11, 0, 0).unwrap());
        // Montag 02:00 → nächster Montag
        assert_eq!(get_backup_planned_time(&sched("weekly", "02:00", 1, 24), base), NaiveDate::from_ymd_opt(2026, 12, 14).unwrap().and_hms_opt(2, 0, 0).unwrap());
        // Dienstag 10:30 genau zum Bezugspunkt → eine Woche später
        assert_eq!(get_backup_planned_time(&sched("weekly", "10:30", 2, 24), base), NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(10, 30, 0).unwrap());
        assert!(test_backup_due(&sched("daily", "02:00", 1, 24), base, base + CDuration::days(1)));
        assert!(!test_backup_due(&sched("daily", "02:00", 1, 24), base, base + CDuration::hours(2)));
    }

    #[test]
    fn secrets_cleared() {
        let mut v = json!({ "Smtp": { "Password": "x", "PasswordEnv": "ENV", "User": "u" }, "list": [{ "ApiKey": "k" }, { "token": "" }] });
        assert_eq!(clear_config_secrets(&mut v), 2);
        assert_eq!(v["Smtp"]["Password"], json!(""));
        assert_eq!(v["Smtp"]["PasswordEnv"], json!("ENV"));
        assert_eq!(v["list"][0]["ApiKey"], json!(""));
    }

    #[test]
    fn full_paths() {
        if !cfg!(windows) {
            assert_eq!(get_full_path("/mnt//sicherung/./x/"), "/mnt/sicherung/x");
            assert_eq!(get_path_root("/mnt/x"), "/");
            assert!(test_path_inside("/opt/app/www/x", "/opt/app/www"));
            assert!(test_path_inside("/opt/app/www", "/opt/app/www/"));
            assert!(!test_path_inside("/opt/app/wwwx", "/opt/app/www"));
        }
    }

    #[test]
    fn iso_parse() {
        let t = from_iso_utc("2026-12-08T10:00:00Z").unwrap();
        assert_eq!(to_iso_utc(&t), "2026-12-08T10:00:00Z");
        assert!(from_iso_utc("").is_none());
    }
}
