//! S.A.M. – Startprogramm (Start-Bibliothek.ps1): Kommandozeile, Start des Servers, Hauptschleife.
//!
//! Schalter wie im Original (PowerShell-Parameter → Rust): `--self-test`, `--ignore-db-settings`, `--new-setup-account`, `--renew-setup-account`,
//! `--rescue-mode` (`--rescue-minutes`, `--rescue-allow-from`, `--rescue-reason`), `--rescue-end`, `--rescue-status`,
//! `--settings-path` (ohne Wirkung). Unterbefehle: `serve` (Standard) und `restore` (Restore-Bibliothek.ps1).

use clap::{Args, Parser, Subcommand};
use sam::config::{cfg_i, cfg_s, get_ad_server_list, get_config_secret, read_app_config, test_ad_enabled};
use sam::state::{st, AppState};
use sam::{log_error, log_info, log_warn};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Parser, Debug)]
#[command(name = "sam", version, about = "S.A.M. – Schul-Ausleih- und Medienverwaltung")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    #[command(flatten)]
    serve: ServeArgs,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Server starten (Standard)
    Serve(ServeArgs),
    /// Sicherung zurückspielen (Restore-Bibliothek.ps1)
    Restore(sam::restore::RestoreArgs),
    /// Angefordertes Update installieren (als root, ruft die systemd-Einheit sam-update auf)
    RunUpdate,
}

#[derive(Args, Debug, Default, Clone)]
struct ServeArgs {
    /// Nur die eingebauten Standardwerte verwenden, Einstellungen aus der Datenbank ignorieren
    #[arg(long = "ignore-db-settings")]
    ignore_db_settings: bool,
    /// Veraltet und ohne Wirkung (settings.json bis Version 16.3)
    #[arg(long = "settings-path", default_value = "")]
    settings_path: String,
    /// Konfiguration, Datenbank und AD-Anbindung prüfen und beenden (Exit-Code 0 = OK)
    #[arg(long = "self-test")]
    self_test: bool,
    /// Temporäres Einrichtungskonto auf einer frischen Datenbank anlegen (Exit-Code 0 = angelegt, 3 = nicht angelegt)
    #[arg(long = "new-setup-account")]
    new_setup_account: bool,
    /// Neues Einmalkennwort und neue Frist für ein offenes Einrichtungskonto
    #[arg(long = "renew-setup-account")]
    renew_setup_account: bool,
    /// Notfallzugang der Schulträger-Administration einschalten
    #[arg(long = "rescue-mode")]
    rescue_mode: bool,
    /// Dauer des Notfallzugangs in Minuten (Standard 60, 5 bis 1440)
    #[arg(long = "rescue-minutes", default_value_t = 0)]
    rescue_minutes: i64,
    /// Erlaubte Netze: privat (Standard), lokal oder Adressen/Netze (mehrere mit Komma)
    #[arg(long = "rescue-allow-from", num_args = 1.., value_delimiter = None)]
    rescue_allow_from: Vec<String>,
    /// Anlass (erscheint in der Oberfläche und im Änderungsprotokoll)
    #[arg(long = "rescue-reason", default_value = "")]
    rescue_reason: String,
    /// Notfallzugang sofort beenden (Exit-Code 0; 3 = war nicht eingeschaltet)
    #[arg(long = "rescue-end")]
    rescue_end: bool,
    /// Zustand des Notfallzugangs (Exit-Code 0 = eingeschaltet, 3 = aus)
    #[arg(long = "rescue-status")]
    rescue_status: bool,
}

/// Programmordner (mit www/): SAM_ROOT, sonst der Ordner der Programmdatei bzw. einer seiner Elternordner, sonst das aktuelle Verzeichnis
fn find_root() -> PathBuf {
    if let Ok(r) = std::env::var("SAM_ROOT") {
        if !r.is_empty() {
            return PathBuf::from(r);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let exe = exe.canonicalize().unwrap_or(exe);
        let mut dir = exe.parent().map(Path::to_path_buf);
        for _ in 0..4 {
            match dir {
                Some(d) => {
                    if d.join("www").join("index.html").is_file() {
                        return d;
                    }
                    dir = d.parent().map(Path::to_path_buf);
                }
                None => break,
            }
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Get-AppVersion: Datei VERSION im Programmordner
fn get_app_version(root: &Path) -> String {
    match std::fs::read_to_string(root.join("VERSION")) {
        Ok(t) => {
            let t = t.trim();
            if sam::util::cmatch(t, "^[0-9A-Za-z][0-9A-Za-z.+_-]{0,29}$") {
                t.to_string()
            } else {
                "unbekannt".into()
            }
        }
        Err(_) => "unbekannt".into(),
    }
}

fn main() {
    let cli = Cli::parse();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("sam").build().expect("Tokio-Laufzeit");
    let code = rt.block_on(async move {
        match cli.command {
            Some(Command::Restore(a)) => {
                let root = find_root();
                let version = get_app_version(&root);
                sam::restore::run(a, root, version).await
            }
            Some(Command::Serve(a)) => run(a).await,
            Some(Command::RunUpdate) => run_update().await,
            None => run(cli.serve).await,
        }
    });
    rt.shutdown_timeout(std::time::Duration::from_secs(3));
    std::process::exit(code);
}

#[cfg(unix)]
async fn run_update() -> i32 {
    let root = find_root();
    let version = get_app_version(&root);
    let base = match read_app_config(None) {
        Ok(c) => c,
        Err(e) => {
            log_error!("{e}");
            return 1;
        }
    };
    let db_settings = sam::db::db_settings_from_config(&base);
    sam::state::init(AppState::new(root.clone(), base.clone(), db_settings, version.clone()));
    st().set_config(base);
    sam::update::run::run_cli(root, version).await
}

#[cfg(not(unix))]
async fn run_update() -> i32 {
    log_error!("Die automatische Installation gibt es nur unter Linux. Unter Windows: Paket herunterladen und windows\\Install-Bibliothek.ps1 erneut ausführen.");
    2
}

async fn run(args: ServeArgs) -> i32 {
    match start(args).await {
        Ok(code) => code,
        Err(e) => {
            log_error!("{e}");
            1
        }
    }
}

async fn start(args: ServeArgs) -> anyhow::Result<i32> {
    let root = find_root();

    // settings.json aus Version 16.3 wird nicht mehr gelesen – darauf hinweisen
    let mut legacy: Vec<PathBuf> = Vec::new();
    if !args.settings_path.is_empty() {
        legacy.push(PathBuf::from(&args.settings_path));
    }
    let state_dir = std::env::var("STATE_DIRECTORY").unwrap_or_default();
    let state_dir = state_dir.split(':').next().unwrap_or("").to_string();
    if !state_dir.is_empty() {
        legacy.push(Path::new(&state_dir).join("settings.json"));
    }
    let mut seen = Vec::new();
    for lp in legacy {
        if seen.contains(&lp) {
            continue;
        }
        if lp.is_file() {
            log_warn!("Die Datei {} wird nicht mehr verwendet: Einstellungen der Oberfläche stehen seit Version 16.4 in der Datenbank. Bitte die Werte unter Schulträger → Einstellungen bzw. Datenquellen neu eintragen und die Datei dann löschen.", lp.display());
        }
        seen.push(lp);
    }

    // Eingebaute Standardwerte; Database.* aus den Umgebungsvariablen BIBLIOTHEK_DB_*
    let base_config = read_app_config(None)?;
    let app_version = get_app_version(&root);
    let db_settings = sam::db::db_settings_from_config(&base_config);
    sam::state::init(AppState::new(root.clone(), base_config.clone(), db_settings, app_version.clone()));

    // Temporäres Einrichtungskonto (Installer bzw. Serveradministration)
    if args.new_setup_account || args.renew_setup_account {
        return Ok(match sam::auth::setup::invoke_setup_account_cli(args.renew_setup_account).await {
            Ok(c) => c,
            Err(e) => {
                log_error!("Einrichtungskonto: {e}");
                1
            }
        });
    }
    // Notfallzugang: Ein-/Ausschalten; der laufende Dienst liest den Zustand aus der Datenbank
    if args.rescue_mode || args.rescue_end || args.rescue_status {
        if [args.rescue_mode, args.rescue_end, args.rescue_status].iter().filter(|x| **x).count() > 1 {
            log_error!("Bitte nur einen der Schalter --rescue-mode, --rescue-end, --rescue-status angeben.");
            return Ok(1);
        }
        let action = if args.rescue_mode {
            "Start"
        } else if args.rescue_end {
            "End"
        } else {
            "Status"
        };
        return Ok(match sam::auth::rescue::invoke_rescue_cli(action, args.rescue_minutes, &args.rescue_allow_from, &args.rescue_reason).await {
            Ok(c) => c,
            Err(e) => {
                log_error!("Notfallzugang: {e}");
                1
            }
        });
    }

    // Solange das Einrichtungskonto offen ist, darf der Server auch ohne AD-Angaben starten
    st().set_setup_open(false);
    if let Ok(mut sc) = sam::state::db().await {
        let open = sam::auth::setup::test_setup_account_open(&mut sc).await;
        st().set_setup_open(open);
        if !open {
            if let Ok(true) = sc.scalar_bool("SELECT EXISTS (SELECT 1 FROM setup_account WHERE state = 'open')", &sam::params! {}).await {
                log_warn!("Das temporäre Einrichtungskonto ist abgelaufen. Neues Einmalkennwort und neue Frist: sam --renew-setup-account (Linux: als Dienstbenutzer mit den Umgebungsvariablen des Dienstes, siehe README), danach den Dienst neu starten.");
            }
        }
    }
    if st().setup_open() {
        log_warn!("Das temporäre Einrichtungskonto „einrichtung“ ist offen. Es wird abgeschlossen, sobald sich ein Schulträger-Administrator anmeldet (oder unter Administratoren → „Einrichtung abschließen“).");
    }

    let mut config = None;
    let mut using_db_settings = false;
    if args.ignore_db_settings {
        log_warn!("Einstellungen aus der Datenbank werden ignoriert (--ignore-db-settings): es gelten nur die eingebauten Standardwerte.");
    } else {
        config = sam::settings::get_db_settings_config(&root).await;
        if config.is_some() {
            using_db_settings = true;
            log_info!("Einstellungen aus der Datenbank geladen (sie überschreiben die Standardwerte).");
        }
    }
    let mut config = match config {
        Some(c) => c,
        None => {
            sam::settings::test_bib_config(&base_config, &root).map_err(|e| anyhow::anyhow!(e))?;
            base_config.clone()
        }
    };
    st().set_config(config.clone());
    if test_ad_enabled(&config) {
        let list = get_ad_server_list(&config);
        let text: Vec<String> = list.iter().map(|s| format!("{}{}", s.label, if s.ssl { " (LDAPS)" } else if s.start_tls { " (STARTTLS)" } else { " (unverschlüsselt)" })).collect();
        let extra = if list.len() > 1 {
            format!(" (Fail-Over; Verbindungsaufbau höchstens {} s je Server, Ausfall gemerkt {} s)", cfg_i(&config, "Auth.Ad.ConnectTimeoutSeconds"), cfg_i(&config, "Auth.Ad.FailoverHoldSeconds"))
        } else {
            String::new()
        };
        log_info!("Domänencontroller: {}{}", text.join(" → "), extra);
    }

    if args.self_test {
        return Ok(self_test(&config, using_db_settings, &app_version).await);
    }

    let www = root.join("www");
    let files = sam::http::static_files::load_static_files(&www)?;
    *st().static_files.write() = files;
    if sam::api::public::get_brand_logo(&config, &root).ok().flatten().is_some() {
        sam::settings::reload_brand_logo(&config, &root);
        log_info!("Logo des Schulträgers geladen (Branding.LogoFile).");
    }

    // Datenbank erreichbar? (frühzeitig und mit klarer Meldung scheitern)
    let v = {
        let mut probe = sam::state::db().await.map_err(|e| anyhow::anyhow!("{e}"))?;
        let v = probe.scalar("SELECT version FROM schema_version ORDER BY version DESC LIMIT 1", &sam::params! {}).await.map_err(|e| anyhow::anyhow!("{e}"))?;
        v.as_i64()
    };
    log_info!("Datenbank verbunden (Schema-Version {v}).");
    let min_schema = 26;
    if v < min_schema {
        log_error!("Die Datenbank hat Schema {v}, diese Version braucht Schema {min_schema}. Bitte db/schema.sql einspielen (Linux: sudo ./install.sh, Windows: windows\\Install-Bibliothek.ps1 erneut ausführen oder psql -f db/schema.sql).");
        return Ok(1);
    }
    // Notfallzugang: beim Start abgelaufenen beenden bzw. auf einen eingeschalteten hinweisen; Übergang vom früheren Testmodus
    if let Ok(mut mc) = sam::state::db().await {
        if sam::auth::rescue::stop_expired_rescue(&mut mc).await.is_ok() && sam::auth::rescue::test_rescue_active(&mut mc).await {
            log_warn!("Der Notfallzugang „notfall“ ist eingeschaltet (sam --rescue-status / --rescue-end).");
        }
        if let Err(e) = sam::auth::local_accounts::invoke_legacy_test_mode_migration(&mut mc).await {
            log_error!("Umstellung des früheren Testmodus fehlgeschlagen (es wurde nichts geändert; Anmeldung mit lokalen Konten/AD möglich): {e}");
        }
    }

    let prefixes: Vec<String> = sam::util::as_list(&sam::config::cfg_at(&config, "Server.Prefix")).iter().map(sam::util::ps_str).collect();
    let listener = match sam::http::server::new_bib_listener(&prefixes) {
        Ok(l) => l,
        Err(e) => {
            let default_prefixes: Vec<String> = sam::util::as_list(&sam::config::cfg_at(&base_config, "Server.Prefix")).iter().map(sam::util::ps_str).collect();
            if using_db_settings && default_prefixes.join("|") != prefixes.join("|") {
                log_error!("Der Server konnte an den Adressen aus den Einstellungen in der Datenbank nicht starten ({e}). Es gelten die Standardadressen: {}", default_prefixes.join(", "));
                sam::config::cfg_set(&mut config, "Server.Prefix", serde_json::json!(default_prefixes));
                sam::settings::test_bib_config(&config, &root).map_err(|e| anyhow::anyhow!(e))?;
                st().set_config(config.clone());
                sam::http::server::new_bib_listener(&default_prefixes)?
            } else {
                return Err(e);
            }
        }
    };
    let shown: Vec<String> = sam::util::as_list(&sam::config::cfg_at(&config, "Server.Prefix")).iter().map(sam::util::ps_str).collect();
    let workers = cfg_i(&config, "Server.Workers").max(1) as usize;
    log_info!("S.A.M. {app_version} gestartet: {} (Workers: {workers}, Anmeldung: {}, Schema {v})", shown.join(", "), if test_ad_enabled(&config) { "AD + lokale Konten" } else { "lokale Konten" });

    let running = Arc::new(AtomicBool::new(true));
    let server = tokio::spawn(sam::http::server::serve(listener, workers, running.clone()));
    let jobs = tokio::spawn(sam::jobs::main_loop(running.clone()));
    wait_for_shutdown().await;
    log_info!("S.A.M. wird beendet ...");
    running.store(false, Ordering::SeqCst);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let _ = server.await;
        let _ = jobs.await;
    })
    .await;
    Ok(0)
}

#[cfg(unix)]
async fn wait_for_shutdown() {
    use tokio::signal::unix::{signal, SignalKind};
    let mut term = signal(SignalKind::terminate()).expect("SIGTERM");
    let mut int = signal(SignalKind::interrupt()).expect("SIGINT");
    tokio::select! {
        _ = term.recv() => {},
        _ = int.recv() => {},
    }
}

#[cfg(not(unix))]
async fn wait_for_shutdown() {
    let _ = tokio::signal::ctrl_c().await;
}

/// -SelfTest: Konfiguration, Datenbank, AD und pg_dump prüfen
async fn self_test(config: &serde_json::Value, using_db_settings: bool, app_version: &str) -> i32 {
    let mut failed = false;
    log_info!("S.A.M. {app_version} (Rust) auf {} {}", std::env::consts::OS, std::env::consts::ARCH);
    let set_src = if using_db_settings { "Einstellungen aus der Datenbank" } else { "Standardwerte" };
    log_info!("Konfiguration OK ({set_src}), Anmeldung: {}", if test_ad_enabled(config) { "Active Directory und lokale Konten" } else { "nur lokale Konten (kein AD eingetragen)" });
    let r: Result<(), sam::error::ApiError> = async {
        let mut c = sam::state::db().await?;
        let ver = c.scalar("SELECT version FROM schema_version ORDER BY version DESC LIMIT 1", &sam::params! {}).await?;
        let tn = c.scalar("SELECT count(*) FROM tenants", &sam::params! {}).await?;
        log_info!("Datenbank OK (Schema-Version {}, {} Mandanten)", ver.as_str(), tn.as_str());
        if ver.as_i64() >= 23 {
            let la = c.row("SELECT count(*) AS n, count(*) FILTER (WHERE role = 'admin' AND NOT locked AND password_hash IS NOT NULL) AS admins FROM local_accounts", &sam::params! {}).await?;
            use sam::util::RowExt;
            log_info!("Lokale Konten: {} (davon aktive Schulträger-Administration: {})", la.s("n"), la.s("admins"));
        }
        let legacy = c.scalar("SELECT value #>> '{}' FROM app_settings WHERE key = 'Auth.Mode'", &sam::params! {}).await?;
        if legacy.as_str() == "Test" {
            log_warn!("In der Datenbank steht noch Auth.Mode = Test (Testmodus, nicht mehr unterstützt). Beim nächsten Start werden die Testbenutzer zu lokalen Konten umgestellt.");
        }
        Ok(())
    }
    .await;
    if let Err(e) = r {
        log_error!("Datenbank: {e}");
        failed = true;
    }
    if test_ad_enabled(config) {
        match sam::ad::ldap::new_bib_ldap_service_connection().await {
            Ok(mut svc) => {
                let label = svc.server.label.clone();
                match sam::ad::ldap::invoke_bib_ldap_search(&mut svc, &cfg_s(config, "Auth.Ad.BaseDn"), "(objectClass=*)", &["distinguishedName"], "Base", 0).await {
                    Ok(r) => log_info!("Active Directory OK (Dienstkonto-Bind erfolgreich über {label}, Basis-DN gefunden: {})", if r.is_empty() { "False" } else { "True" }),
                    Err(e) => {
                        log_error!("Active Directory: {}", sam::ad::ldap::format_ad_error(&e));
                        failed = true;
                    }
                }
                svc.close().await;
            }
            Err(e) => {
                log_error!("Active Directory: {}", sam::ad::ldap::format_ad_error(&e));
                failed = true;
            }
        }
        let list = get_ad_server_list(config);
        if list.len() > 1 {
            let ad = sam::config::cfg_at(config, "Auth.Ad");
            let pw = get_config_secret("Auth.Ad.BindPasswordEnv", &ad, "BindPasswordEnv", "BindPassword");
            let user = cfg_s(config, "Auth.Ad.BindUser");
            for srv in &list {
                match sam::ad::ldap::open_bib_ldap_server(srv, &user, &pw, false).await {
                    Ok(one) => {
                        one.close().await;
                        log_info!("  Domänencontroller {}/{} {}: OK", srv.index + 1, list.len(), srv.label);
                    }
                    Err(e) => log_warn!("  Domänencontroller {}/{} {}: {}", srv.index + 1, list.len(), srv.label, sam::ad::ldap::format_ad_error(&e)),
                }
            }
        }
    }
    match sam::backup::pgtools::find_pg_tool("pg_dump") {
        Some(p) => log_info!("Sicherung: pg_dump gefunden ({}).", sam::backup::pgtools::get_pg_tool_version(&p).await),
        None => log_warn!("Sicherung: pg_dump nicht gefunden – die automatische Sicherung kann die Datenbank nicht sichern (Ubuntu: Paket postgresql-client; sonst Backup.PgDumpPath)."),
    }
    if failed {
        return 1;
    }
    log_info!("Selbsttest erfolgreich.");
    0
}
