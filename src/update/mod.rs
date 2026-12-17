//! Updates aus einem (privaten) GitHub-Repository: prüfen, vergleichen, Installation anfordern, Zeitplan.
//!
//! Der Dienst läuft ohne Schreibrecht auf das Programm. Er schreibt deshalb nur eine Anforderung (`request.json`) in seinen
//! Datenordner; die Installation übernimmt `sam run-update` als root (systemd-Einheit sam-update, siehe `run.rs`). Der Updater
//! entnimmt der Anforderung nur die Versionsnummer. Die API-Adresse steht fest bzw. in der Umgebungsdatei, die nur root ändern kann.
//!
//! Das Repository stellt die Schulträger-Administration in der Oberfläche ein (`Update.Repository`, ab 19.6). Damit bestimmt
//! sie, woher der Updater Programme holt, die er als root installiert. Wer das nicht will, legt die Quelle mit
//! `BIBLIOTHEK_UPDATE_REPO` in der Umgebungsdatei fest: Dann gilt dieser Wert und die Oberfläche kann ihn nicht ändern.
//!
//! Pakete: unter Debian/Ubuntu das Paket `sam_<Version>_<Architektur>.deb` (Installation mit apt-get), sonst das ZIP-Paket
//! mit `install.sh` (siehe `Method`).

pub mod github;
#[cfg(unix)]
pub mod run;

use crate::config::{cfg_b, cfg_i, cfg_s};
use crate::util::cmatch;
use chrono::Timelike;
use github::{GitHub, Release};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const DEFAULT_REPO: &str = "Wolken-Group/SAM";
const DEFAULT_API: &str = "https://api.github.com";
const TOKEN_ENV: &str = "BIBLIOTHEK_GITHUB_TOKEN";
const RX_TAG: &str = r"^v?[0-9]{1,4}\.[0-9]{1,4}\.[0-9]{1,4}(-[0-9A-Za-z.]{1,20})?$";
/// Ein Lauf, der länger „läuft“, wurde unterbrochen (Neustart des Rechners o. Ä.)
const STALE_RUN_MINUTES: i64 = 60;

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_string())
}

// ---------------------------------------------------------------------------
// Quelle und Orte
// ---------------------------------------------------------------------------
const RX_REPO: &str = r"^[A-Za-z0-9_][A-Za-z0-9_.-]{0,99}/[A-Za-z0-9_][A-Za-z0-9_.-]{0,99}$";

pub fn valid_repo(r: &str) -> bool {
    cmatch(r, RX_REPO) && !r.split('/').any(|p| p == "." || p == "..")
}

/// „Besitzer/Name“ aus einer Eingabe: auch die Adresse des Repositorys (https://github.com/Besitzer/Name, mit oder ohne .git)
pub fn normalize_repo(input: &str) -> Option<String> {
    let mut r = input.trim();
    for prefix in ["https://github.com/", "http://github.com/", "github.com/", "git@github.com:"] {
        if r.get(..prefix.len()).map(|p| p.eq_ignore_ascii_case(prefix)).unwrap_or(false) {
            r = &r[prefix.len()..];
            break;
        }
    }
    let r = r.trim_end_matches('/');
    let r = r.strip_suffix(".git").unwrap_or(r);
    valid_repo(r).then(|| r.to_string())
}

/// Repository aus der Umgebungsdatei: legt die Quelle fest (in der Oberfläche dann nicht änderbar)
pub fn env_repo() -> Option<String> {
    Some(env_or("BIBLIOTHEK_UPDATE_REPO", "")).filter(|r| !r.is_empty())
}

/// (Repository, Herkunft): Umgebungsdatei („env“) vor Einstellung der Oberfläche („ui“) vor dem Standard („standard“)
pub fn repo(config: &Value) -> Result<(String, &'static str), String> {
    if let Some(r) = env_repo() {
        return if valid_repo(&r) { Ok((r, "env")) } else { Err("BIBLIOTHEK_UPDATE_REPO muss die Form „Besitzer/Name“ haben.".into()) };
    }
    let r = cfg_s(config, "Update.Repository").trim().to_string();
    if r.is_empty() || r == DEFAULT_REPO {
        return Ok((DEFAULT_REPO.to_string(), "standard"));
    }
    if valid_repo(&r) {
        Ok((r, "ui"))
    } else {
        Err("Das eingestellte Repository (Update.Repository) muss die Form „Besitzer/Name“ haben.".into())
    }
}

pub fn github(config: &Value) -> Result<GitHub, String> {
    GitHub::new(&env_or("BIBLIOTHEK_UPDATE_API", DEFAULT_API), &repo(config)?.0, &token(config).0)
}

/// (Zugriffsschlüssel, Herkunft): Umgebungsdatei vor Datenbank
pub fn token(config: &Value) -> (String, &'static str) {
    let e = env_or(TOKEN_ENV, "");
    if !e.is_empty() {
        return (e, "env");
    }
    let t = cfg_s(config, "Update.Token").trim().to_string();
    let src = if t.is_empty() { "" } else { "ui" };
    (t, src)
}

/// Ordner des Updaters (gehört root, der Dienst liest nur)
pub fn update_dir() -> PathBuf {
    PathBuf::from(env_or("SAM_UPDATE_DIR", "/var/lib/sam-update"))
}

/// Ordner der Anforderung (im Datenordner des Dienstes)
pub fn request_dir() -> PathBuf {
    let d = env_or("SAM_UPDATE_REQUEST_DIR", "");
    if !d.is_empty() {
        return PathBuf::from(d);
    }
    let state = env_or("STATE_DIRECTORY", "");
    let state = state.split(':').next().filter(|s| !s.is_empty()).unwrap_or("/var/lib/sam");
    Path::new(state).join("update")
}

/// Ist der Update-Dienst eingerichtet? (install.sh legt die Datei `ready` an)
pub fn install_ready() -> bool {
    cfg!(unix) && update_dir().join("ready").is_file()
}

/// Commit, aus dem das installierte Programm gebaut wurde (Datei COMMIT im Programmordner)
pub fn installed_commit(root: &Path) -> Option<String> {
    let t = std::fs::read_to_string(root.join("COMMIT")).ok()?;
    let t = t.trim();
    cmatch(t, "^[0-9a-f]{40}$").then(|| t.to_string())
}

/// Art des Installationspakets auf diesem System
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method {
    /// Debian-Paket, Installation mit apt-get (Debian, Ubuntu)
    Deb,
    /// ZIP-Paket mit install.sh (Linux ohne dpkg; unter Windows nur zum Herunterladen)
    Zip,
}

/// Debian/Ubuntu: das .deb-Paket, sonst das ZIP-Paket. `SAM_UPDATE_METHOD=zip|deb` in der Umgebungsdatei legt es fest.
pub fn method() -> Method {
    match env_or("SAM_UPDATE_METHOD", "").to_ascii_lowercase().as_str() {
        "deb" => return Method::Deb,
        "zip" => return Method::Zip,
        _ => {}
    }
    if cfg!(target_os = "linux") && Path::new("/usr/bin/dpkg").is_file() && Path::new("/usr/bin/apt-get").is_file() {
        Method::Deb
    } else {
        Method::Zip
    }
}

/// Architektur, wie Debian sie nennt
pub fn deb_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "i386",
        "arm" => "armhf",
        other => other,
    }
}

/// Versionsnummer im Debian-Paket: Vorabversionen mit Tilde (19.6.0-rc.1 → 19.6.0~rc.1), damit sie vor 19.6.0 einsortiert werden
pub fn deb_version(version: &str) -> String {
    version.replace('-', "~")
}

pub fn deb_name(version: &str) -> String {
    format!("sam_{version}_{}.deb", deb_arch())
}

pub fn zip_name(version: &str) -> String {
    format!("sam-{version}-{}-{}.zip", std::env::consts::OS, std::env::consts::ARCH)
}

/// Dateiname des Pakets im Release, das dieser Server installiert
pub fn package_name(version: &str) -> String {
    match method() {
        Method::Deb => deb_name(version),
        Method::Zip => zip_name(version),
    }
}

// ---------------------------------------------------------------------------
// Versionsnummern
// ---------------------------------------------------------------------------
pub fn valid_tag(tag: &str) -> bool {
    cmatch(tag, RX_TAG)
}

pub fn version_of_tag(tag: &str) -> &str {
    tag.strip_prefix('v').unwrap_or(tag)
}

fn parse_version(v: &str) -> Option<([u64; 3], Option<&str>)> {
    let v = version_of_tag(v);
    let (main, pre) = match v.split_once('-') {
        Some((m, p)) => (m, Some(p)),
        None => (v, None),
    };
    let mut n = [0u64; 3];
    let mut it = main.split('.');
    for x in &mut n {
        *x = it.next()?.parse().ok()?;
    }
    it.next().is_none().then_some((n, pre))
}

/// Vergleich zweier Versionen (1.2.0-rc.1 < 1.2.0); None, wenn eine nicht lesbar ist
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let (an, ap) = parse_version(a)?;
    let (bn, bp) = parse_version(b)?;
    Some(an.cmp(&bn).then_with(|| match (ap, bp) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => compare_pre(x, y),
    }))
}

fn compare_pre(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.split('.'), b.split('.'));
    loop {
        let o = match (x.next(), y.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) => match (p.parse::<u64>(), q.parse::<u64>()) {
                (Ok(m), Ok(n)) => m.cmp(&n),
                (Ok(_), Err(_)) => Ordering::Less,
                (Err(_), Ok(_)) => Ordering::Greater,
                _ => p.cmp(q),
            },
        };
        if o != Ordering::Equal {
            return o;
        }
    }
}

/// Releases, die neuer sind als `current`, neueste zuerst
pub fn newer_releases(all: Vec<Release>, current: &str, prerelease: bool) -> Vec<Release> {
    let mut l: Vec<Release> = all
        .into_iter()
        .filter(|r| !r.draft && valid_tag(&r.tag) && (prerelease || (!r.prerelease && !version_of_tag(&r.tag).contains('-'))))
        .filter(|r| compare_versions(&r.tag, current) == Some(Ordering::Greater))
        .collect();
    l.sort_by(|a, b| compare_versions(&b.tag, &a.tag).unwrap_or(Ordering::Equal));
    l
}

// ---------------------------------------------------------------------------
// Prüfen
// ---------------------------------------------------------------------------
#[derive(Default)]
struct CheckState {
    result: Option<Value>,
    last: Option<Instant>,
    /// Tag (JJJJ-MM-TT), an dem die automatische Installation zuletzt geprüft hat
    auto_day: String,
    busy: bool,
}

static STATE: Lazy<Mutex<CheckState>> = Lazy::new(|| Mutex::new(CheckState::default()));

/// Ergebnis der letzten Prüfung (seit dem Start des Dienstes)
pub fn last_check() -> Option<Value> {
    STATE.lock().result.clone()
}

/// Ergebnis verwerfen, wenn sich die Quelle geändert hat (anderes Repository, anderer Schlüssel): Es gehört zur alten Quelle
pub fn reset_check() {
    let mut s = STATE.lock();
    s.result = None;
    s.last = None;
}

fn shorten(s: &str, max: usize) -> String {
    let t = crate::log::truncate_utf16(s, max);
    if t.len() < s.len() {
        format!("{t} …")
    } else {
        t.to_string()
    }
}

async fn comparison(gh: &GitHub, root: &Path, current: &str, head: &str) -> Result<Value, String> {
    // Genauer Stand aus der Datei COMMIT, sonst der Tag der installierten Version
    let base = installed_commit(root).unwrap_or_else(|| format!("v{current}"));
    let v = gh.compare(&base, head).await?;
    let text = |x: &Value, p: &str| x.pointer(p).and_then(Value::as_str).unwrap_or("").to_string();
    let list = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let (commits, files) = (list("commits"), list("files"));
    let total = v.get("total_commits").and_then(Value::as_u64).unwrap_or(commits.len() as u64);
    // GitHub liefert höchstens 250 Commits (älteste zuerst) und 300 Dateien; gezeigt werden die neuesten Commits
    let shown: Vec<Value> = commits
        .iter()
        .rev()
        .take(100)
        .map(|c| {
            let sha = text(c, "/sha");
            json!({
                "sha": sha.get(..7).unwrap_or(&sha),
                "subject": shorten(text(c, "/commit/message").lines().next().unwrap_or(""), 200),
                "author": text(c, "/commit/author/name"),
                "date": text(c, "/commit/author/date")
            })
        })
        .collect();
    let file_list: Vec<Value> = files
        .iter()
        .take(300)
        .map(|f| json!({"name": text(f, "/filename"), "status": text(f, "/status"), "additions": f.get("additions").and_then(Value::as_u64).unwrap_or(0), "deletions": f.get("deletions").and_then(Value::as_u64).unwrap_or(0)}))
        .collect();
    let truncated = total > shown.len() as u64 || files.len() >= 300;
    Ok(json!({"base": base, "head": head, "totalCommits": total, "commits": shown, "files": file_list, "truncated": truncated}))
}

async fn do_check(config: &Value, root: &Path, current: &str) -> Result<Value, String> {
    if compare_versions(current, current).is_none() {
        return Err(format!("Die installierte Version „{current}“ lässt sich nicht vergleichen (Datei VERSION im Programmordner prüfen)."));
    }
    let gh = github(config)?;
    let all = gh.releases().await?;
    let any = all.iter().any(|r| !r.draft && valid_tag(&r.tag));
    let newer = newer_releases(all, current, cfg_b(config, "Update.Prerelease"));
    let releases: Vec<Value> = newer
        .iter()
        .map(|r| json!({"version": version_of_tag(&r.tag), "tag": r.tag, "name": r.name, "publishedAt": r.published_at, "prerelease": r.prerelease, "notes": shorten(&r.notes, 20_000)}))
        .collect();
    let mut res = json!({"ok": true, "repository": gh.repo, "available": !newer.is_empty(), "latest": Value::Null, "releases": releases, "compare": Value::Null, "compareNote": Value::Null, "note": Value::Null});
    if let Some(l) = newer.first() {
        let version = version_of_tag(&l.tag);
        let package = package_name(version);
        let complete = l.asset(&package).is_some() && l.asset(&format!("{package}.sha256")).is_some();
        res["latest"] = json!({"version": version, "tag": l.tag, "package": package, "hasPackage": complete});
        match comparison(&gh, root, current, &l.tag).await {
            Ok(c) => res["compare"] = c,
            Err(e) => res["compareNote"] = json!(format!("Der Vergleich der Programmstände ist nicht möglich: {e}")),
        }
    } else if !any {
        res["note"] = json!("Im Repository gibt es noch keine Veröffentlichung (Release) mit einer Versionsnummer.");
    }
    Ok(res)
}

/// Jetzt prüfen und das Ergebnis merken (Fehler stehen im Ergebnis)
pub async fn check_now() -> Value {
    let config = crate::state::cfg();
    let st = crate::state::st();
    let mut res = match do_check(&config, &st.root, &st.app_version).await {
        Ok(v) => v,
        Err(e) => json!({"ok": false, "error": e}),
    };
    res["checkedAt"] = json!(crate::backup::now_iso());
    let mut s = STATE.lock();
    s.result = Some(res.clone());
    s.last = Some(Instant::now());
    res
}

// ---------------------------------------------------------------------------
// Anforderung und Zustand der Installation
// ---------------------------------------------------------------------------
fn read_small_json(path: &Path, max: u64) -> Option<Value> {
    let m = std::fs::symlink_metadata(path).ok()?;
    if !m.is_file() || m.len() > max {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Noch nicht übernommene Anforderung
pub fn pending_request() -> Option<Value> {
    read_small_json(&request_dir().join("request.json"), 4096)
}

/// Zustand des letzten Update-Laufs (status.json des Updaters)
pub fn run_status() -> Option<Value> {
    let mut v = read_small_json(&update_dir().join("status.json"), 65536)?;
    if v["state"] == "running" {
        let stale = v["startedAt"].as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map(|t| (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_minutes() >= STALE_RUN_MINUTES).unwrap_or(true);
        if stale {
            v["state"] = json!("failed");
            v["message"] = json!("Der Update-Lauf wurde unterbrochen. Bitte auf dem Server prüfen: journalctl -u sam-update -e");
        }
    }
    Some(v)
}

pub fn busy() -> bool {
    pending_request().is_some() || run_status().map(|v| v["state"] == "running").unwrap_or(false)
}

/// Ende des Protokolls des letzten Laufs
pub fn run_log_tail() -> String {
    let t = std::fs::read(update_dir().join("update.log")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let lines: Vec<&str> = t.lines().collect();
    let from = lines.len().saturating_sub(60);
    // Farbcodes der Meldungen von install.sh entfernen
    crate::util::rx("\u{1b}\\[[0-9;]*m").replace_all(&lines[from..].join("\n"), "").into_owned()
}

/// Installation anfordern: der Updater (root) übernimmt die Datei
pub fn write_request(tag: &str, by: &str) -> std::io::Result<()> {
    let dir = request_dir();
    std::fs::create_dir_all(&dir)?;
    let tmp = dir.join("request.tmp");
    std::fs::write(&tmp, serde_json::to_vec(&json!({"tag": tag, "requestedBy": by, "requestedAt": crate::backup::now_iso()}))?)?;
    std::fs::rename(&tmp, dir.join("request.json"))
}

// ---------------------------------------------------------------------------
// Zeitplan (Hauptschleife, einmal je Minute)
// ---------------------------------------------------------------------------
/// Liegt `now` (Minuten seit Mitternacht) in der Stunde ab `start` („HH:MM“)?
fn in_install_window(start: &str, now: u32) -> bool {
    let Some((h, m)) = start.split_once(':') else { return false };
    let (Ok(h), Ok(m)) = (h.parse::<u32>(), m.parse::<u32>()) else { return false };
    (now + 1440 - (h * 60 + m) % 1440) % 1440 < 60
}

async fn auto_run() {
    let config = crate::state::cfg();
    let check = cfg_b(&config, "Update.AutoCheck");
    let install = cfg_b(&config, "Update.AutoInstall") && install_ready();
    // Das voreingestellte Repository ist privat: ohne Zugriffsschlüssel wäre jede Abfrage vergeblich
    let default_source = repo(&config).map(|r| r.1 == "standard").unwrap_or(true);
    if (!check && !install) || (token(&config).0.is_empty() && default_source) {
        return;
    }
    let now = chrono::Local::now();
    // Tag, an dem das Zeitfenster begonnen hat (Fenster über Mitternacht zählt einmal)
    let day = (now - chrono::Duration::minutes(59)).format("%Y-%m-%d").to_string();
    let hours = cfg_i(&config, "Update.CheckIntervalHours").clamp(1, 168) as u64;
    let (due_check, due_install) = {
        let s = STATE.lock();
        let due_check = check && s.last.map(|t| t.elapsed().as_secs() >= hours * 3600).unwrap_or(true);
        let due_install = install && in_install_window(&cfg_s(&config, "Update.InstallTime"), now.hour() * 60 + now.minute()) && s.auto_day != day;
        (due_check, due_install)
    };
    if !due_check && !due_install {
        return;
    }
    let res = check_now().await;
    if res["ok"] != true {
        crate::log_warn!("Updates (Zeitplan): {}", res["error"].as_str().unwrap_or(""));
        return;
    }
    if res["available"] == true {
        crate::log_info!("Updates: Version {} ist verfügbar.", res["latest"]["version"].as_str().unwrap_or(""));
    }
    if !due_install {
        return;
    }
    STATE.lock().auto_day = day;
    let (Some(tag), Some(version)) = (res["latest"]["tag"].as_str(), res["latest"]["version"].as_str()) else { return };
    if res["latest"]["hasPackage"] != true || busy() {
        return;
    }
    // Eine fehlgeschlagene Version nicht jede Nacht erneut versuchen – das entscheidet ein Mensch
    if run_status().map(|v| v["tag"] == tag && v["state"] != "ok").unwrap_or(false) {
        crate::log_warn!("Updates (Zeitplan): Version {version} ist beim letzten Versuch fehlgeschlagen und wird nicht automatisch wiederholt.");
        return;
    }
    if let Err(e) = write_request(tag, "system") {
        crate::log_error!("Updates (Zeitplan): Anforderung nicht schreibbar: {e}");
        return;
    }
    crate::log_info!("Updates: Installation von Version {version} angefordert (automatisch).");
    if let Ok(mut db) = crate::state::db().await {
        let _ = crate::db::write_audit_system(&mut db, "system", "update.install", version, Some(json!({"from": crate::state::st().app_version}))).await;
    }
}

/// Aus der Hauptschleife aufgerufen; läuft im Hintergrund und nie doppelt
pub fn scheduler_tick() {
    {
        let mut s = STATE.lock();
        if s.busy {
            return;
        }
        s.busy = true;
    }
    tokio::spawn(async {
        let r = tokio::spawn(auto_run()).await;
        if let Err(e) = r {
            crate::log_error!("Updates (Zeitplan): {e}");
        }
        STATE.lock().busy = false;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        use Ordering::*;
        for (a, b, o) in [("19.3.0", "19.2.0", Greater), ("v19.10.0", "19.9.5", Greater), ("19.2.0", "v19.2.0", Equal), ("19.3.0-rc.2", "19.3.0", Less), ("19.3.0-rc.10", "19.3.0-rc.2", Greater), ("20.0.0-beta", "19.9.9", Greater)] {
            assert_eq!(compare_versions(a, b), Some(o), "{a} / {b}");
        }
        assert_eq!(compare_versions("unbekannt", "1.0.0"), None);
        assert_eq!(compare_versions("1.0", "1.0.0"), None);
        assert!(valid_tag("v19.3.0") && valid_tag("19.3.0-rc.1"));
        assert!(!valid_tag("../19.3.0") && !valid_tag("v19.3.0/x") && !valid_tag("latest"));
    }

    #[test]
    fn newer_only() {
        let r = |tag: &str, pre: bool, draft: bool| Release { tag: tag.into(), name: String::new(), notes: String::new(), published_at: String::new(), prerelease: pre, draft, assets: vec![] };
        let all = vec![r("v19.1.0", false, false), r("v19.3.0", false, false), r("v19.5.0", false, true), r("v19.4.0", true, false), r("nightly", false, false), r("v19.10.0", false, false)];
        let tags = |pre| newer_releases(all.clone(), "19.2.0", pre).into_iter().map(|x| x.tag).collect::<Vec<_>>();
        assert_eq!(tags(false), ["v19.10.0", "v19.3.0"]);
        assert_eq!(tags(true), ["v19.10.0", "v19.4.0", "v19.3.0"]);
    }

    #[test]
    fn repositories() {
        assert!(valid_repo("Wolken-Group/SAM") && valid_repo("a/b") && valid_repo("acme/sam.rs_2"));
        for bad in ["", "sam", "a/b/c", "/sam", "a/", "a b/c", "../sam", "a/..", "a/.", "https://github.com/a/b", "a/b?x=1", "a/b#c"] {
            assert!(!valid_repo(bad), "{bad}");
        }
        assert_eq!(normalize_repo(" https://github.com/Wolken-Group/SAM.git ").as_deref(), Some("Wolken-Group/SAM"));
        assert_eq!(normalize_repo("HTTPS://GitHub.com/acme/sam/").as_deref(), Some("acme/sam"));
        assert_eq!(normalize_repo("git@github.com:acme/sam.git").as_deref(), Some("acme/sam"));
        assert_eq!(normalize_repo("acme/sam").as_deref(), Some("acme/sam"));
        assert_eq!(normalize_repo("https://gitlab.com/acme/sam"), None);
        assert_eq!(normalize_repo("https://github.com/acme/sam/releases"), None);
    }

    #[test]
    fn packages() {
        assert_eq!(deb_version("19.6.0"), "19.6.0");
        assert_eq!(deb_version("19.6.0-rc.1"), "19.6.0~rc.1");
        assert!(deb_name("19.6.0").starts_with("sam_19.6.0_") && deb_name("19.6.0").ends_with(".deb"));
        assert!(zip_name("19.6.0").starts_with("sam-19.6.0-") && zip_name("19.6.0").ends_with(".zip"));
    }

    #[test]
    fn install_window() {
        assert!(in_install_window("03:00", 180) && in_install_window("03:00", 239));
        assert!(!in_install_window("03:00", 179) && !in_install_window("03:00", 240));
        assert!(in_install_window("23:30", 10) && !in_install_window("23:30", 30));
        assert!(!in_install_window("", 0));
    }
}
