//! `sam run-update`: installiert die angeforderte Version. Läuft als root (systemd-Einheit sam-update.service).
//!
//! Ablauf: Anforderung lesen und löschen → Release selbst bei GitHub nachschlagen → Paket und Prüfsumme laden → Datenbank
//! sichern → installieren → prüfen, ob die neue Version antwortet. Schlägt die Installation oder die Prüfung fehl, kommt die
//! vorherige Version zurück. Die Datenbank wird nie automatisch zurückgesetzt (db/schema.sql ergänzt nur); die Sicherung
//! liegt unter `backups/`.
//!
//! Zwei Wege (siehe `Method`):
//! * **Debian-Paket** (Debian, Ubuntu): `apt-get install ./sam_<Version>_<Architektur>.deb`. Rückfall: das Paket der
//!   vorherigen Version erneut installieren (liegt unter `packages/`, sonst aus dem Release der installierten Version).
//!   Ein Server, der noch mit install.sh aus dem ZIP-Paket installiert wurde, wird dabei auf das Paket umgestellt; für
//!   diesen einen Schritt wird der Programmstand als Dateien aufgehoben und bei einem Fehlschlag zurückgespielt.
//! * **ZIP-Paket** (Linux ohne dpkg): entpacken, Programmordner aufheben, `install.sh --update` aus dem Paket.
//!
//! Nichts aus dem Datenordner des Dienstes wird als Pfad oder Befehl verwendet; aus der Datenbank kommen das Repository
//! und der Zugriffsschlüssel (Einstellungen der Schulträger-Administration), solange die Umgebungsdatei sie nicht festlegt.

use super::github::GitHub;
use super::*;
use crate::config::{cfg_at, cfg_s, get_config_secret};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

const MAX_PACKAGE: u64 = 300 * 1024 * 1024;
const MAX_UNPACKED: u64 = 800 * 1024 * 1024;
const KEEP_BACKUPS: usize = 5;
const INSTALL_TIMEOUT: Duration = Duration::from_secs(20 * 60);
/// Teile des Programmordners, die install.sh ersetzt
const APP_PARTS: [&str; 7] = ["bin", "www", "db", "config", "README.md", "VERSION", "CHANGELOG.md"];
/// Name des Debian-Pakets
const DEB_PACKAGE: &str = "sam";
/// Befehl sam-admin einer Installation mit install.sh (das Paket bringt /usr/sbin/sam-admin mit)
const LEGACY_ADMIN_CMD: &str = "/usr/local/sbin/sam-admin";

struct Run {
    app: PathBuf,
    dir: PathBuf,
    status: Value,
    log: PathBuf,
}

impl Run {
    fn say(&self, text: &str) {
        crate::log_info!("{text}");
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(&self.log) {
            let _ = writeln!(f, "{} {text}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
        }
    }

    fn write_status(&self) {
        let tmp = self.dir.join("status.tmp");
        let r = std::fs::write(&tmp, self.status.to_string())
            .and_then(|_| std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)))
            .and_then(|_| std::fs::rename(&tmp, self.dir.join("status.json")));
        if let Err(e) = r {
            crate::log_error!("Update: Zustand nicht schreibbar: {e}");
        }
    }

    fn phase(&mut self, text: &str) {
        self.status["phase"] = json!(text);
        self.write_status();
        self.say(text);
    }

    fn finish(&mut self, state: &str, message: &str) {
        self.status["state"] = json!(state);
        self.status["message"] = json!(message);
        self.status["finishedAt"] = json!(crate::backup::now_iso());
        self.write_status();
        self.say(message);
    }
}

/// Anforderung lesen und sofort entfernen (sonst startet die Pfad-Einheit den Updater erneut)
fn take_request() -> Result<Option<Value>, String> {
    let path = request_dir().join("request.json");
    if std::fs::symlink_metadata(&path).is_err() {
        return Ok(None);
    }
    let v = read_request_file(&path, 4096);
    std::fs::remove_file(&path).map_err(|e| format!("Die Anforderung lässt sich nicht entfernen: {e}"))?;
    v.map(Some).ok_or_else(|| "Die Anforderung ist unlesbar.".into())
}

/// Die Anforderung liegt in einem Ordner, den der Dienst beschreiben darf – dieser Lauf ist root. Deshalb: keiner Verknüpfung
/// folgen (O_NOFOLLOW), nicht an einer Pipe hängen bleiben (O_NONBLOCK), nur eine gewöhnliche, kleine Datei lesen. Geprüft wird
/// die geöffnete Datei selbst, nicht der Name (der sich zwischen Prüfung und Lesen austauschen ließe).
fn read_request_file(path: &Path, max: u64) -> Option<Value> {
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC).open(path).ok()?;
    let m = f.metadata().ok()?;
    if !m.is_file() || m.len() > max {
        return None;
    }
    let mut buf = Vec::new();
    f.take(max + 1).read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > max {
        return None;
    }
    serde_json::from_slice(&buf).ok()
}

pub async fn run_cli(app: PathBuf, version: String) -> i32 {
    let request = match take_request() {
        Ok(Some(r)) => r,
        Ok(None) => {
            crate::log_info!("Update: keine Anforderung vorhanden.");
            return 0;
        }
        Err(e) => {
            crate::log_error!("Update: {e}");
            return 1;
        }
    };
    let dir = update_dir();
    if let Err(e) = std::fs::DirBuilder::new().recursive(true).mode(0o755).create(&dir) {
        crate::log_error!("Update: {}: {e}", dir.display());
        return 1;
    }
    let tag = request["tag"].as_str().unwrap_or("").to_string();
    let by: String = request["requestedBy"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(100).collect();
    let log = dir.join("update.log");
    let _ = std::fs::remove_file(&log);
    // Protokoll lesbar für den Dienst (Gruppe seines Datenordners), nicht für alle
    if std::fs::OpenOptions::new().write(true).create_new(true).mode(0o640).open(&log).is_ok() {
        if let Some(gid) = request_dir().parent().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.gid()) {
            let _ = std::os::unix::fs::chown(&log, None, Some(gid));
        }
    }
    let mut run = Run {
        status: json!({"state": "running", "phase": "startet", "tag": tag, "fromVersion": version, "toVersion": version_of_tag(&tag), "requestedBy": by, "startedAt": crate::backup::now_iso()}),
        app,
        dir,
        log,
    };
    run.write_status();
    let result = install(&mut run, &tag, &version).await;
    let _ = std::fs::remove_dir_all(run.dir.join("work"));
    let (state, message, code) = match result {
        Ok(()) => ("ok", format!("Version {} wurde installiert.", version_of_tag(&tag)), 0),
        Err(Failure::Before(e)) => ("failed", format!("{} Es wurde nichts geändert.", sentence(&e)), 1),
        Err(Failure::RolledBack(e)) => ("rolledback", format!("{} Die vorherige Version {version} wurde wiederhergestellt.", sentence(&e)), 1),
        Err(Failure::Broken(e)) => ("failed", e, 1),
    };
    run.finish(state, &message);
    if let Ok(mut db) = crate::state::db().await {
        let action = if state == "ok" { "update.installed" } else { "update.failed" };
        let _ = crate::db::write_audit_system(&mut db, "system", action, version_of_tag(&tag), Some(json!({"from": version, "requestedBy": by, "message": message}))).await;
    }
    code
}

/// Meldung mit genau einem Punkt am Ende
fn sentence(s: &str) -> String {
    format!("{}.", s.trim_end().trim_end_matches('.'))
}

enum Failure {
    /// vor dem ersten Eingriff in die Installation
    Before(String),
    RolledBack(String),
    Broken(String),
}

impl From<String> for Failure {
    fn from(e: String) -> Self {
        Failure::Before(e)
    }
}

async fn install(run: &mut Run, tag: &str, current: &str) -> Result<(), Failure> {
    if !valid_tag(tag) {
        return Err(Failure::Before("Die Anforderung nennt keine gültige Version.".into()));
    }
    let target = version_of_tag(tag).to_string();
    if compare_versions(&target, current) != Some(std::cmp::Ordering::Greater) {
        return Err(Failure::Before(format!("Version {target} ist nicht neuer als die installierte Version {current}.")));
    }
    if !run.app.join("www").join("index.html").is_file() || !run.app.join("VERSION").is_file() {
        return Err(Failure::Before(format!("{} sieht nicht nach dem Programmordner aus (SAM_ROOT).", run.app.display())));
    }

    run.phase("Release bei GitHub nachschlagen");
    let config = match crate::settings::get_db_settings_config(&run.app).await {
        Some(c) => c,
        None => crate::state::cfg().as_ref().clone(),
    };
    let gh = github(&config)?;
    run.status["repository"] = json!(gh.repo);
    run.say(&format!("Quelle: GitHub-Repository {}", gh.repo));
    let release = gh.release_by_tag(tag).await?;
    if release.draft || release.tag != tag {
        return Err(Failure::Before("Dieses Release ist nicht veröffentlicht.".into()));
    }
    if (release.prerelease || target.contains('-')) && !crate::config::cfg_b(&config, "Update.Prerelease") {
        return Err(Failure::Before("Vorabversionen sind in den Einstellungen ausgeschaltet.".into()));
    }

    let work = run.dir.join("work");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::DirBuilder::new().mode(0o700).create(&work).map_err(|e| format!("{}: {e}", work.display()))?;

    match method() {
        Method::Deb => install_deb(run, &gh, &release, &target, current, &config, &work).await,
        Method::Zip => install_zip(run, &gh, &release, &target, current, &config, &work).await,
    }
}

/// Ergebnis nach einem Fehlschlag: vorheriger Stand wiederhergestellt oder nicht
fn after_rollback(error: String, restored: Result<(), String>, dump: &Path) -> Failure {
    match restored {
        Ok(()) => Failure::RolledBack(format!("Die Installation ist fehlgeschlagen: {error}")),
        Err(e) => Failure::Broken(format!(
            "Die Installation ist fehlgeschlagen ({error}) und die vorherige Version ließ sich nicht wiederherstellen ({e}). Bitte auf dem Server prüfen (journalctl -u sam -e; journalctl -u sam-update -e); Sicherung der Datenbank: {}",
            dump.display()
        )),
    }
}

// ---------------------------------------------------------------------------
// ZIP-Paket mit install.sh
// ---------------------------------------------------------------------------
async fn install_zip(run: &mut Run, gh: &GitHub, release: &super::github::Release, target: &str, current: &str, config: &Value, work: &Path) -> Result<(), Failure> {
    run.phase("Paket herunterladen und Prüfsumme vergleichen");
    let zip = download_verified(gh, release, &zip_name(target), work).await?;
    let pkg = work.join("pkg");
    unpack(&zip, &pkg)?;
    check_package(&pkg, target).await?;

    run.phase("Datenbank sichern");
    let dump = backup_database(&run.dir, current, config).await?;
    run.say(&format!("Sicherung: {}", dump.display()));

    run.phase("Programmstand aufheben");
    let previous = run.dir.join("previous");
    keep_previous(&run.app, &previous, false)?;

    run.phase("Installieren (install.sh --update)");
    let installed = match run_install(&pkg, &run.log).await {
        Ok(()) => {
            run.phase("Neue Version prüfen");
            wait_for_version(config, target).await
        }
        Err(e) => Err(e),
    };
    let Err(error) = installed else { return Ok(()) };

    run.phase("Vorherige Version wiederherstellen");
    let restored = match restore_previous(&run.app, &previous, false).await {
        Ok(()) => wait_for_version(config, current).await,
        Err(e) => Err(e),
    };
    Err(after_rollback(error, restored, &dump))
}

// ---------------------------------------------------------------------------
// Debian-Paket
// ---------------------------------------------------------------------------
/// Womit der vorherige Stand zurückkommt
enum Rollback {
    /// Paket der vorherigen Version erneut installieren
    Package(PathBuf),
    /// Erste Umstellung einer Installation mit install.sh: Paket bei dpkg wieder austragen, aufgehobene Dateien zurückspielen
    Files(PathBuf),
}

async fn install_deb(run: &mut Run, gh: &GitHub, release: &super::github::Release, target: &str, current: &str, config: &Value, work: &Path) -> Result<(), Failure> {
    run.phase("Paket herunterladen und Prüfsumme vergleichen");
    let deb = download_verified(gh, release, &deb_name(target), work).await?;
    check_deb(&deb, target).await?;

    let packages = run.dir.join("packages");
    let managed = dpkg_state().await?.files;
    let rollback_deb = if managed {
        run.phase("Paket der installierten Version für den Rückfall bereitlegen");
        Some(previous_deb(gh, &packages, current).await?)
    } else {
        run.say("Diese Installation stammt aus dem ZIP-Paket (install.sh) und wird jetzt auf das Paket sam umgestellt.");
        None
    };

    run.phase("Datenbank sichern");
    let dump = backup_database(&run.dir, current, config).await?;
    run.say(&format!("Sicherung: {}", dump.display()));

    let previous = run.dir.join("previous");
    let rollback = match rollback_deb {
        Some(old) => Rollback::Package(old),
        None => {
            run.phase("Programmstand aufheben");
            keep_previous(&run.app, &previous, true)?;
            Rollback::Files(previous.clone())
        }
    };

    run.phase("Installieren (apt-get install)");
    let installed = match apt_install(&deb, &run.log).await {
        Ok(()) => {
            run.phase("Neue Version prüfen");
            wait_for_version(config, target).await
        }
        Err(e) => Err(e),
    };
    let Err(error) = installed else {
        // für den Rückfall beim nächsten Update
        if let Err(e) = keep_package(&deb, &packages) {
            run.say(&format!("Hinweis: Das Paket ließ sich nicht für einen späteren Rückfall aufheben ({e}); es wird dann erneut geladen."));
        }
        let _ = std::fs::remove_dir_all(&previous);
        return Ok(());
    };

    run.phase("Vorherige Version wiederherstellen");
    let restored = match &rollback {
        Rollback::Package(old) => match apt_install(old, &run.log).await {
            Ok(()) => Ok(()),
            // apt-get weigert sich, wenn dpkg das Paket nur halb entpackt hat; dpkg selbst installiert darüber
            Err(_) => dpkg_install(old, &run.log).await,
        },
        Rollback::Files(previous) => match dpkg_forget(&run.log).await {
            Ok(()) => restore_previous(&run.app, previous, true).await,
            Err(e) => Err(e),
        },
    };
    let restored = match restored {
        Ok(()) => wait_for_version(config, current).await,
        Err(e) => Err(e),
    };
    Err(after_rollback(error, restored, &dump))
}

fn tool(env: &str, default: &str) -> String {
    std::env::var(env).ok().filter(|s| !s.is_empty()).unwrap_or_else(|| default.into())
}

/// Ausgabe eines kurzen Hilfsprogramms (dpkg-deb, dpkg-query): (Erfolg, Standardausgabe, Fehlerausgabe)
async fn tool_output(program: &str, args: &[&str]) -> Result<(bool, String, String), String> {
    let out = tokio::time::timeout(Duration::from_secs(60), tokio::process::Command::new(program).args(args).env("LC_ALL", "C").stdin(Stdio::null()).kill_on_drop(true).output())
        .await
        .map_err(|_| format!("{program} antwortet nicht"))?
        .map_err(|e| format!("{program} lässt sich nicht starten: {e}"))?;
    Ok((out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).trim().to_string()))
}

/// Ist das Paket wirklich „sam“ in der erwarteten Version und für diese Architektur?
async fn check_deb(deb: &Path, version: &str) -> Result<(), String> {
    let (ok, out, err) = tool_output(&tool("SAM_UPDATE_DPKG_DEB", "dpkg-deb"), &["--field", &deb.to_string_lossy(), "Package", "Version", "Architecture"]).await?;
    if !ok {
        return Err(format!("Das Paket ist kein lesbares Debian-Paket: {err}"));
    }
    let field = |name: &str| out.lines().find_map(|l| l.strip_prefix(name).and_then(|r| r.strip_prefix(':')).map(|v| v.trim().to_string())).unwrap_or_default();
    let (package, found, arch) = (field("Package"), field("Version"), field("Architecture"));
    if package != DEB_PACKAGE {
        return Err(format!("Das Paket heißt „{package}“, erwartet war „{DEB_PACKAGE}“."));
    }
    if found != deb_version(version) {
        return Err(format!("Das Paket enthält Version {found}, erwartet war {}.", deb_version(version)));
    }
    if arch != deb_arch() && arch != "all" {
        return Err(format!("Das Paket ist für die Architektur {arch} gebaut, dieser Server braucht {}.", deb_arch()));
    }
    Ok(())
}

#[derive(Default)]
struct DpkgState {
    /// dpkg führt Dateien des Pakets (installiert, auch halb installiert oder nicht fertig eingerichtet)
    files: bool,
    /// dpkg kennt das Paket überhaupt (auch nur noch seine Konfiguration)
    known: bool,
}

/// Zustand des Pakets sam bei dpkg
async fn dpkg_state() -> Result<DpkgState, String> {
    let (ok, out, _) = tool_output(&tool("SAM_UPDATE_DPKG_QUERY", "dpkg-query"), &["--show", "--showformat", "${db:Status-Abbrev}", DEB_PACKAGE]).await?;
    if !ok {
        // dpkg-query meldet ein unbekanntes Paket mit einem Fehlercode
        return Ok(DpkgState::default());
    }
    // zweites Zeichen: n = nicht installiert, c = nur Konfiguration, sonst liegen Dateien des Pakets auf dem System
    let state = out.chars().nth(1).unwrap_or('n');
    Ok(DpkgState { files: !matches!(state, 'n' | 'c'), known: state != 'n' })
}

/// Paket der installierten Version für den Rückfall: aus `packages/`, sonst aus dem Release dieser Version
async fn previous_deb(gh: &GitHub, packages: &Path, current: &str) -> Result<PathBuf, String> {
    let name = deb_name(current);
    let file = packages.join(&name);
    if file.is_file() && check_deb(&file, current).await.is_ok() {
        return Ok(file);
    }
    let manual = "Ohne dieses Paket ließe sich ein fehlgeschlagenes Update nicht zurücknehmen, deshalb wird nicht installiert. Von Hand aktualisieren: das neue Paket aus dem Release laden und sudo apt install ./<Datei>.deb ausführen";
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(packages).map_err(|e| format!("{}: {e}", packages.display()))?;
    let _ = std::fs::remove_file(&file);
    let fetched = async {
        let release = gh.release_by_tag(&format!("v{current}")).await?;
        let got = download_verified(gh, &release, &name, packages).await?;
        check_deb(&got, current).await?;
        Ok::<PathBuf, String>(got)
    }
    .await;
    let _ = std::fs::remove_file(packages.join(format!("{name}.sha256")));
    fetched.map_err(|e| {
        let _ = std::fs::remove_file(&file);
        format!("Das Paket der installierten Version {current} ({name}) ist nicht verfügbar: {}. {manual}", e.trim_end_matches('.'))
    })
}

/// Das installierte Paket aufheben (genau eines): Damit kommt beim nächsten Update die vorherige Version zurück
fn keep_package(deb: &Path, packages: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(packages)?;
    let Some(name) = deb.file_name() else { return Ok(()) };
    for e in std::fs::read_dir(packages)?.flatten() {
        if e.file_name() != name {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let dest = packages.join(name);
    if std::fs::rename(deb, &dest).is_err() {
        std::fs::copy(deb, &dest)?;
    }
    std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o600))
}

/// Befehl ausführen, Ausgabe ins Protokoll des Laufs
async fn run_logged(mut cmd: tokio::process::Command, what: &str, log: &Path) -> Result<(), String> {
    let out = std::fs::OpenOptions::new().append(true).open(log).map_err(|e| format!("Protokoll: {e}"))?;
    let err = out.try_clone().map_err(|e| format!("Protokoll: {e}"))?;
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::from(out)).stderr(Stdio::from(err)).kill_on_drop(true).spawn().map_err(|e| format!("{what} lässt sich nicht starten: {e}"))?;
    let status = tokio::time::timeout(INSTALL_TIMEOUT, child.wait()).await.map_err(|_| format!("{what} dauert zu lange"))?.map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{what} meldet einen Fehler (siehe Protokoll)"))
    }
}

/// `apt-get install ./paket.deb`: fehlende Abhängigkeiten kommen mit, sonst nichts (keine empfohlenen Pakete). Eigene
/// Konfigurationsdateien bleiben, Rückfragen gibt es keine; auf eine laufende Paketverwaltung wird bis zu zehn Minuten gewartet.
async fn apt_install(deb: &Path, log: &Path) -> Result<(), String> {
    let mut cmd = tokio::process::Command::new(tool("SAM_UPDATE_APT", "apt-get"));
    cmd.args(["install", "--yes", "--quiet", "--no-install-recommends", "--allow-downgrades", "-o", "DPkg::Lock::Timeout=600", "-o", "Dpkg::Use-Pty=0", "-o", "Dpkg::Options::=--force-confdef", "-o", "Dpkg::Options::=--force-confold"])
        .arg(deb)
        .current_dir("/")
        .env("DEBIAN_FRONTEND", "noninteractive")
        .env("APT_LISTCHANGES_FRONTEND", "none")
        .env("NEEDRESTART_SUSPEND", "1")
        .env("LC_ALL", "C.UTF-8");
    run_logged(cmd, "apt-get install", log).await
}

/// `dpkg --install`: zweiter Versuch beim Rückfall (das Paket der vorherigen Version war schon einmal installiert,
/// seine Abhängigkeiten sind also erfüllt)
async fn dpkg_install(deb: &Path, log: &Path) -> Result<(), String> {
    let mut cmd = tokio::process::Command::new(tool("SAM_UPDATE_DPKG", "dpkg"));
    cmd.args(["--install", "--force-confdef", "--force-confold"]).arg(deb).current_dir("/").env("DEBIAN_FRONTEND", "noninteractive").env("LC_ALL", "C.UTF-8");
    run_logged(cmd, "dpkg --install", log).await
}

/// Das Paket bei dpkg wieder austragen (nach einer fehlgeschlagenen ersten Umstellung). Die Skripte des Pakets lassen
/// dabei alles Übrige unberührt (SAM_UPDATE_ROLLBACK); die Programmdateien kommen danach aus dem aufgehobenen Stand zurück.
/// `--purge` statt `--remove`: Sonst bliebe das Paket als „entfernt, Einstellungen vorhanden“ stehen, und ein späteres
/// Aufräumen solcher Reste (apt purge) würde die Einstellungen der wiederhergestellten Installation löschen.
async fn dpkg_forget(log: &Path) -> Result<(), String> {
    if !dpkg_state().await?.known {
        return Ok(());
    }
    let mut cmd = tokio::process::Command::new(tool("SAM_UPDATE_DPKG", "dpkg"));
    cmd.args(["--purge", "--force-remove-reinstreq", DEB_PACKAGE]).current_dir("/").env("SAM_UPDATE_ROLLBACK", "1").env("DEBIAN_FRONTEND", "noninteractive").env("LC_ALL", "C.UTF-8");
    run_logged(cmd, "dpkg --purge", log).await
}

async fn download_verified(gh: &GitHub, release: &super::github::Release, name: &str, work: &Path) -> Result<PathBuf, String> {
    let sum_name = format!("{name}.sha256");
    let (Some(zip_id), Some(sum_id)) = (release.asset(name), release.asset(&sum_name)) else {
        return Err(format!("Das Release enthält nicht die Dateien {name} und {sum_name}."));
    };
    let sum_file = work.join(&sum_name);
    gh.download(sum_id, &sum_file, 4096).await?;
    let sum = std::fs::read_to_string(&sum_file).map_err(|e| format!("Prüfsumme unlesbar: {e}"))?;
    let expected = sum.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    let zip = work.join(name);
    gh.download(zip_id, &zip, MAX_PACKAGE).await?;
    let mut f = std::fs::File::open(&zip).map_err(|e| format!("{}: {e}", zip.display()))?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 65536];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", zip.display()))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    if expected.len() != 64 || hex::encode(hash.finalize()) != expected {
        return Err("Die Prüfsumme des Pakets stimmt nicht.".into());
    }
    Ok(zip)
}

fn unpack(zip: &Path, dest: &Path) -> Result<(), String> {
    let bad = |e: &dyn std::fmt::Display| format!("Das Paket lässt sich nicht entpacken: {e}.");
    let mut a = zip::ZipArchive::new(std::fs::File::open(zip).map_err(|e| bad(&e))?).map_err(|e| bad(&e))?;
    std::fs::create_dir_all(dest).map_err(|e| bad(&e))?;
    let mut total = 0u64;
    for i in 0..a.len() {
        let mut entry = a.by_index(i).map_err(|e| bad(&e))?;
        // keine Pfade nach außerhalb, keine Symlinks
        let rel = entry.enclosed_name().ok_or_else(|| bad(&"unzulässiger Dateiname"))?;
        if entry.unix_mode().map(|m| m & 0o170000 == 0o120000).unwrap_or(false) {
            return Err(bad(&"Verknüpfungen sind nicht erlaubt"));
        }
        let out = dest.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| bad(&e))?;
            continue;
        }
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p).map_err(|e| bad(&e))?;
        }
        let mut f = std::fs::File::create(&out).map_err(|e| bad(&e))?;
        total += std::io::copy(&mut (&mut entry).take(MAX_UNPACKED - total + 1), &mut f).map_err(|e| bad(&e))?;
        if total > MAX_UNPACKED {
            return Err(bad(&"Inhalt unerwartet groß"));
        }
        let mode = if rel == Path::new("bin/sam") || rel.extension().map(|x| x == "sh").unwrap_or(false) { 0o755 } else { 0o644 };
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode)).map_err(|e| bad(&e))?;
    }
    Ok(())
}

async fn check_package(pkg: &Path, version: &str) -> Result<(), String> {
    for f in ["install.sh", "bin/sam", "www/index.html", "db/schema.sql", "config/sam.service", "VERSION"] {
        if !pkg.join(f).is_file() {
            return Err(format!("Das Paket ist unvollständig ({f} fehlt)."));
        }
    }
    let v = std::fs::read_to_string(pkg.join("VERSION")).unwrap_or_default();
    if v.trim() != version {
        return Err(format!("Das Paket enthält Version {}, erwartet war {version}.", v.trim()));
    }
    // Läuft das Programm auf diesem System (Architektur, Systembibliotheken)?
    let out = tokio::time::timeout(Duration::from_secs(30), tokio::process::Command::new(pkg.join("bin/sam")).arg("--version").kill_on_drop(true).output())
        .await
        .map_err(|_| "Das neue Programm antwortet nicht.".to_string())?
        .map_err(|e| format!("Das neue Programm lässt sich nicht starten: {e}."))?;
    if !out.status.success() {
        return Err(format!("Das neue Programm läuft auf diesem System nicht: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

async fn backup_database(dir: &Path, version: &str, config: &Value) -> Result<PathBuf, String> {
    let backups = dir.join("backups");
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&backups).map_err(|e| format!("{}: {e}", backups.display()))?;
    let file = backups.join(format!("vor-update-{}-{version}.dump", chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")));
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    // Programm bewusst nicht aus den Einstellungen (Backup.PgDumpPath): dieser Lauf ist root
    let tool = std::env::var("BIBLIOTHEK_UPDATE_PGDUMP").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/usr/bin/pg_dump".into());
    let db = cfg_at(config, "Database");
    let mut cmd = tokio::process::Command::new(&tool);
    cmd.args(["-Fc", "--no-password", "-f"])
        .arg(&file)
        .args(["-h", &cfg_s(config, "Database.Host"), "-p", &cfg_s(config, "Database.Port"), "-U", &cfg_s(config, "Database.User"), "-d", &cfg_s(config, "Database.Name")])
        .env("PGPASSWORD", get_config_secret("Database.PasswordEnv", &db, "PasswordEnv", "Password"))
        .kill_on_drop(true);
    let out = tokio::time::timeout(INSTALL_TIMEOUT, cmd.output()).await.map_err(|_| "Die Sicherung der Datenbank dauert zu lange.".to_string())?.map_err(|e| format!("{tool} lässt sich nicht starten: {e}."))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&file);
        return Err(format!("Die Sicherung der Datenbank ist fehlgeschlagen: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    // nur die neuesten Sicherungen behalten (Name beginnt mit dem Zeitpunkt)
    let mut old: Vec<PathBuf> = std::fs::read_dir(&backups).map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().map(|x| x == "dump").unwrap_or(false)).collect()).unwrap_or_default();
    old.sort();
    for p in old.iter().rev().skip(KEEP_BACKUPS) {
        let _ = std::fs::remove_file(p);
    }
    Ok(file)
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    let m = std::fs::symlink_metadata(from)?;
    if m.is_dir() {
        std::fs::create_dir_all(to)?;
        std::fs::set_permissions(to, m.permissions())?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_all(&e.path(), &to.join(e.file_name()))?;
        }
    } else if m.is_file() {
        std::fs::copy(from, to)?;
    }
    Ok(())
}

fn unit_dir() -> PathBuf {
    PathBuf::from(tool("SAM_UPDATE_UNIT_DIR", "/etc/systemd/system"))
}

/// Dateien außerhalb des Programmordners, die install.sh anlegt und das Paket ersetzt: (Ort, Name im aufgehobenen Stand).
/// `legacy`: alles, was bei der Umstellung auf das Paket verschwindet (sonst nur die Einheit des Dienstes).
fn outside_files(legacy: bool) -> Vec<(PathBuf, &'static str)> {
    let mut l = vec![(unit_dir().join("sam.service"), "sam.service.unit")];
    if legacy {
        l.push((unit_dir().join("sam-update.service"), "sam-update.service.unit"));
        l.push((unit_dir().join("sam-update.path"), "sam-update.path.unit"));
        l.push((PathBuf::from(tool("SAM_UPDATE_ADMIN_CMD", LEGACY_ADMIN_CMD)), "sam-admin.cmd"));
    }
    l
}

fn keep_previous(app: &Path, previous: &Path, legacy: bool) -> Result<(), String> {
    let r = (|| -> std::io::Result<()> {
        if previous.exists() {
            std::fs::remove_dir_all(previous)?;
        }
        std::fs::DirBuilder::new().mode(0o700).create(previous)?;
        for part in APP_PARTS.iter().chain(["COMMIT"].iter()) {
            if app.join(part).exists() {
                copy_all(&app.join(part), &previous.join(part))?;
            }
        }
        for (file, name) in outside_files(legacy) {
            if file.is_file() {
                std::fs::copy(&file, previous.join(name))?;
            }
        }
        Ok(())
    })();
    r.map_err(|e| format!("Der bisherige Programmstand lässt sich nicht aufheben: {e}."))
}

async fn systemctl(args: &[&str]) -> Result<(), String> {
    let systemctl = tool("SAM_UPDATE_SYSTEMCTL", "systemctl");
    let ok = tokio::process::Command::new(&systemctl).args(args).stdin(Stdio::null()).status().await.map_err(|e| format!("{systemctl}: {e}"))?;
    if ok.success() {
        Ok(())
    } else {
        Err(format!("systemctl {} ist fehlgeschlagen", args.join(" ")))
    }
}

async fn restore_previous(app: &Path, previous: &Path, legacy: bool) -> Result<(), String> {
    let r = (|| -> std::io::Result<()> {
        for part in APP_PARTS.iter().chain(["COMMIT"].iter()) {
            let (old, now) = (previous.join(part), app.join(part));
            if *part == "bin" {
                // Programm über eine temporäre Datei ersetzen (die laufende Datei darf nicht überschrieben werden)
                std::fs::create_dir_all(&now)?;
                std::fs::copy(old.join("sam"), now.join("sam.new"))?;
                std::fs::rename(now.join("sam.new"), now.join("sam"))?;
                continue;
            }
            if now.is_dir() {
                std::fs::remove_dir_all(&now)?;
            } else if now.exists() {
                std::fs::remove_file(&now)?;
            }
            if old.exists() {
                copy_all(&old, &now)?;
            }
        }
        for (file, name) in outside_files(legacy) {
            let old = previous.join(name);
            if old.is_file() {
                if let Some(dir) = file.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                // copy übernimmt auch die Rechte (sam-admin ist ausführbar)
                std::fs::copy(&old, &file)?;
            }
        }
        Ok(())
    })();
    r.map_err(|e| e.to_string())?;
    systemctl(&["daemon-reload"]).await?;
    if legacy {
        // dpkg hat beim Austragen des Pakets Dienst und Update-Wächter abgeschaltet
        systemctl(&["enable", "sam.service", "sam-update.path"]).await?;
        systemctl(&["start", "sam-update.path"]).await?;
    }
    systemctl(&["restart", "sam"]).await
}

/// `bash install.sh --update` aus dem entpackten Paket; Ausgabe ins Protokoll
async fn run_install(pkg: &Path, log: &Path) -> Result<(), String> {
    let mut cmd = tokio::process::Command::new("bash");
    cmd.arg(pkg.join("install.sh")).arg("--update").current_dir(pkg);
    run_logged(cmd, "install.sh", log).await
}

/// Adresse, unter der der Dienst auf diesem Rechner antwortet
fn local_url(config: &Value) -> String {
    let first = crate::util::as_list(&cfg_at(config, "Server.Prefix")).first().map(crate::util::ps_str).unwrap_or_default();
    let u = first.replace("//+", "//127.0.0.1").replace("//*", "//127.0.0.1").replace("//0.0.0.0", "//127.0.0.1").replace("//[::]", "//[::1]");
    let u = if u.is_empty() { "http://127.0.0.1:8080/".to_string() } else { u };
    format!("{}/api/branding", u.trim_end_matches('/'))
}

/// Warten, bis der Dienst mit der erwarteten Version antwortet
async fn wait_for_version(config: &Value, version: &str) -> Result<(), String> {
    let seconds = std::env::var("SAM_UPDATE_HEALTH_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(90u64);
    let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().map_err(|e| e.to_string())?;
    let url = local_url(config);
    let end = Instant::now() + Duration::from_secs(seconds);
    loop {
        if let Ok(r) = client.get(&url).send().await {
            if let Ok(b) = r.bytes().await {
                if serde_json::from_slice::<Value>(&b).map(|v| v["version"] == version).unwrap_or(false) {
                    return Ok(());
                }
            }
        }
        if Instant::now() >= end {
            return Err(format!("Der Dienst antwortet nach {seconds} Sekunden nicht mit Version {version}"));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_file_is_read_safely() {
        let dir = std::env::temp_dir().join(format!("sam-request-{}-{}", std::process::id(), crate::util::new_random_token()));
        std::fs::create_dir_all(&dir).unwrap();
        let real = dir.join("real.json");
        std::fs::write(&real, br#"{"tag":"v1.2.3","requestedBy":"x"}"#).unwrap();
        assert_eq!(read_request_file(&real, 4096).unwrap()["tag"], "v1.2.3");
        // Verknüpfung (z. B. auf eine Datei, die nur root lesen darf): wird nicht gelesen
        let link = dir.join("request.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(read_request_file(&link, 4096).is_none());
        // zu groß, kein JSON, Ordner
        let big = dir.join("big.json");
        std::fs::write(&big, format!("{{\"tag\":\"{}\"}}", "x".repeat(5000))).unwrap();
        assert!(read_request_file(&big, 4096).is_none());
        std::fs::write(&big, b"kein json").unwrap();
        assert!(read_request_file(&big, 4096).is_none());
        assert!(read_request_file(&dir, 4096).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
