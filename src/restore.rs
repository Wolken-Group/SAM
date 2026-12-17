//! `sam restore` (Restore-Bibliothek.ps1): Sicherung in eine PostgreSQL-Datenbank zurückspielen – Gesamtsicherung (Ordner
//! `bibliothek-JJJJMMTT-HHMMSS`) oder Revision einer einzelnen Schule (Ordner `bibliothek-<schule>-JJJJMMTT-HHMMSS` unter `mandanten/<schule>/`).
//!
//! 1. Prüft die Prüfsummen aller Dateien der Sicherung (manifest.json) und ob das Datenbankarchiv lesbar ist.
//! 2. Legt die Zieldatenbank neu an (eine vorhandene Datenbank wird nur mit `--force` ersetzt).
//! 3. Spielt das Archiv in drei Abschnitten zurück (Struktur, Daten, Indizes/Fremdschlüssel). Zwischen Daten und Fremdschlüsseln werden
//!    Verweise auf Titelbilder entfernt, die in der Sicherung nicht enthalten sind (wenn „Titelbilder“ nicht mitgesichert wurde);
//!    die betroffenen Cover werden danach über „Cover nachladen“ neu geholt.
//!
//! Das Programm ändert weder die laufende Anwendung noch deren Konfiguration. Zum Zurückspielen in die ECHTE Datenbank: Anwendung beenden,
//! mit `--database <Name der echten Datenbank> --force` wiederherstellen, Anwendung starten. Die gesicherte settings.json (Unterordner config;
//! Abschrift der Einstellungen) enthält keine Kennwörter und keine API-Schlüssel; sie wird nie automatisch eingespielt.
//!
//! Revision einer Schule (ab Schema 26): Es wird nur diese Schule in der mit `--database` genannten, vorhandenen Datenbank auf den Stand der
//! Revision gebracht; andere Schulen bleiben unberührt. `--dry-run` zeigt nur, was sich ändern würde. Ohne `--dry-run` ist `--force` nötig;
//! vorher wird automatisch eine Revision des aktuellen Stands der Schule neben der gewählten Revision angelegt.
//!
//! Einzelne Schule aus einer Gesamtsicherung: `--extract-tenant <schule>` spielt die Gesamtsicherung wie gewohnt in eine Hilfsdatenbank
//! (Standard bibliothek_wiederherstellung), bringt deren Schema auf den Stand dieser Programmversion und legt daraus eine Revision der Schule an
//! (Standard: `<Speicherpfad>/mandanten/<schule>/`). Diese Revision lässt sich danach in der Oberfläche mit Vorschau zurückspielen.
//!
//! Kennwörter werden nur über Umgebungsvariablen übergeben (an pg_restore/psql als PGPASSWORD, nie auf der Kommandozeile) und nie ausgegeben.

use crate::backup::tenant::{export_tenant_data, get_revision_checksum, import_tenant_data, test_revision_files, TENANT_BACKUP_CONTENT_KEYS, TENANT_ID_RX};
use crate::backup::{file_sha256, from_iso_utc, host_name, read_backup_manifest, rel_path, write_manifest};
use crate::db::{Db, DbSettings};
use crate::util::*;
use chrono::{DateTime, Local, Utc};
use clap::Args;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const DEFAULT_DATABASE: &str = "bibliothek_wiederherstellung";

#[derive(Args, Debug, Clone)]
pub struct RestoreArgs {
    /// Ordner der Sicherung (enthält manifest.json und database.dump)
    #[arg(long = "backup-dir")]
    pub backup_dir: String,
    /// Name der Zieldatenbank (Standard: bibliothek_wiederherstellung – bewusst nicht die laufende Datenbank)
    #[arg(long = "database")]
    pub database: Option<String>,
    /// Datenbankserver
    #[arg(long = "pg-host", default_value = "127.0.0.1")]
    pub pg_host: String,
    /// Port
    #[arg(long = "pg-port", default_value_t = 5432)]
    pub pg_port: u16,
    /// Datenbankbenutzer, dem die zurückgespielten Objekte gehören
    #[arg(long = "pg-user", default_value = "bibliothek")]
    pub pg_user: String,
    /// Benutzer, der die Datenbank anlegt/löscht (braucht CREATEDB; Standard: gleich --pg-user)
    #[arg(long = "pg-admin-user", default_value = "")]
    pub pg_admin_user: String,
    /// Umgebungsvariable mit dem Kennwort von --pg-user (nicht gesetzt: ohne Kennwort, .pgpass/trust)
    #[arg(long = "pg-password-env", default_value = "BIBLIOTHEK_DB_PASSWORD")]
    pub pg_password_env: String,
    /// Umgebungsvariable mit dem Kennwort von --pg-admin-user (Standard: wie --pg-password-env)
    #[arg(long = "pg-admin-password-env", default_value = "")]
    pub pg_admin_password_env: String,
    /// Ordner mit pg_restore und psql, falls sie nicht im PATH liegen
    #[arg(long = "pg-bin-dir", default_value = "")]
    pub pg_bin_dir: String,
    /// Eine vorhandene Datenbank gleichen Namens löschen und ersetzen
    #[arg(long = "force")]
    pub force: bool,
    /// Nur prüfen (Prüfsummen, Archiv lesbar); nichts wiederherstellen
    #[arg(long = "verify-only")]
    pub verify_only: bool,
    /// Nur bei Revisionen einer Schule: Trockenlauf (Vorschau der Änderungen), nichts wird geändert
    #[arg(long = "dry-run")]
    pub dry_run: bool,
    /// Nur bei Gesamtsicherungen: Kennung der Schule, deren Daten als Revision herausgelöst werden sollen
    #[arg(long = "extract-tenant", default_value = "")]
    pub extract_tenant: String,
    /// Zielordner für --extract-tenant (Standard: <Ordner der Gesamtsicherung>/../mandanten/<schule>)
    #[arg(long = "out-dir", default_value = "")]
    pub out_dir: String,
}

/// Write-Step
fn step(text: &str) {
    println!("» {text}");
}

struct Ctx {
    a: RestoreArgs,
    database: String,
    root: PathBuf,
    app_version: String,
}

/// Einstieg für `sam restore`. `root` = Programmordner (db/schema.sql), `app_version` = Inhalt der Datei VERSION.
pub async fn run(args: RestoreArgs, root: PathBuf, app_version: String) -> i32 {
    let mut a = args;
    if a.pg_admin_user.is_empty() {
        a.pg_admin_user = a.pg_user.clone();
    }
    if a.pg_admin_password_env.is_empty() {
        a.pg_admin_password_env = a.pg_password_env.clone();
    }
    let database = a.database.clone().unwrap_or_else(|| DEFAULT_DATABASE.to_string());
    let ctx = Ctx { a, database, root, app_version };
    match restore(&ctx).await {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

// ---------------------------------------------------------------------------
// Werkzeuge (pg_restore, psql)
// ---------------------------------------------------------------------------

fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// Programm im PATH (Get-Command -CommandType Application)
fn search_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let c = dir.join(exe_name(name));
        if c.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if std::fs::metadata(&c).map(|m| m.permissions().mode() & 0o111 == 0).unwrap_or(true) {
                    continue;
                }
            }
            return Some(c);
        }
    }
    None
}

/// Unterordner nach der Zahl im Namen absteigend (Sort-Object { [int]($_.Name -replace '\D', '') } -Descending), jeweils mit bin/
fn version_bin_dirs(base: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<(i64, PathBuf)> = match std::fs::read_dir(base) {
        Ok(rd) => rd
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| {
                let n: String = e.file_name().to_string_lossy().chars().filter(|c| c.is_ascii_digit()).collect();
                (n.parse::<i64>().unwrap_or(0), e.path().join("bin"))
            })
            .collect(),
        Err(_) => vec![],
    };
    dirs.sort_by_key(|d| std::cmp::Reverse(d.0));
    dirs.into_iter().map(|d| d.1).collect()
}

/// Find-PgTool (des Wiederherstellungsprogramms): --pg-bin-dir, dann PATH, dann die üblichen Installationsorte
fn find_pg_tool(ctx: &Ctx, name: &str) -> Result<PathBuf, String> {
    let exe = exe_name(name);
    if !ctx.a.pg_bin_dir.is_empty() {
        let c = Path::new(&ctx.a.pg_bin_dir).join(&exe);
        if c.is_file() {
            return Ok(c);
        }
        return Err(format!("{exe} wurde in {} nicht gefunden.", ctx.a.pg_bin_dir));
    }
    if let Some(p) = search_path(name) {
        return Ok(p);
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(b) = std::env::var_os(var) {
                let pg = PathBuf::from(b).join("PostgreSQL");
                if pg.exists() {
                    dirs.extend(version_bin_dirs(&pg));
                }
            }
        }
    } else if Path::new("/usr/lib/postgresql").exists() {
        dirs.extend(version_bin_dirs(Path::new("/usr/lib/postgresql")));
    }
    for d in dirs {
        let c = d.join(&exe);
        if c.is_file() {
            return Ok(c);
        }
    }
    Err(format!("{name} wurde nicht gefunden (Ubuntu: Paket postgresql-client; sonst --pg-bin-dir angeben)."))
}

/// Invoke-Pg: startet ein Programm mit dem Kennwort aus der genannten Umgebungsvariablen (als PGPASSWORD); Fehler bei Exit-Code ≠ 0
async fn invoke_pg(exe: &Path, args: &[String], password_env: &str) -> Result<String, String> {
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let pw = if password_env.is_empty() { None } else { std::env::var(password_env).ok().filter(|v| !v.is_empty()) };
    match pw {
        Some(p) => {
            cmd.env("PGPASSWORD", p);
        }
        None => {
            cmd.env_remove("PGPASSWORD");
        }
    }
    cmd.env("PGCONNECT_TIMEOUT", "15");
    let file = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let out = cmd.output().await.map_err(|e| format!("{file} konnte nicht gestartet werden: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        let mut msg = net_trim(&msg).to_string();
        if len_utf16(&msg) > 800 {
            msg = format!("{} …", truncate_utf16(&msg, 800));
        }
        return Err(format!("{file} ist fehlgeschlagen (Code {}): {msg}", out.status.code().unwrap_or(-1)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

// ---------------------------------------------------------------------------
// Revisionen einzelner Schulen
// ---------------------------------------------------------------------------

/// New-SamConnection: Verbindung als --pg-user ohne Abfragezeitlimit
async fn new_sam_connection(ctx: &Ctx, db: &str) -> Result<Db, String> {
    let password = if ctx.a.pg_password_env.is_empty() { String::new() } else { std::env::var(&ctx.a.pg_password_env).unwrap_or_default() };
    let s = DbSettings {
        host: ctx.a.pg_host.clone(),
        port: ctx.a.pg_port,
        name: db.to_string(),
        user: ctx.a.pg_user.clone(),
        password,
        max_pool: 1,
        ssl_mode: "Prefer".into(),
        application_name: "bibliothek-restore".into(),
        command_timeout: 0,
    };
    let pool = crate::db::create_pool(&s).map_err(|e| e.to_string())?;
    let obj = pool.get().await.map_err(|e| format!("Verbindung zur Datenbank '{db}' nicht möglich: {e}"))?;
    Ok(Db::new(obj))
}

/// New-SamTenantRevision: legt eine Revision der Schule aus der Datenbank in `parent` an. Rückgabe: Ordnername
async fn new_sam_tenant_revision(ctx: &Ctx, db: &mut Db, tenant: &str, parent: &Path, created_utc: DateTime<Utc>, kind: &str, description: &str) -> Result<String, String> {
    let e = |x: crate::error::ApiError| x.to_string();
    let Some(ten) = db.row("SELECT id, name, short_name FROM tenants WHERE id = @t", &params! {"t" => tenant}).await.map_err(e)? else {
        return Err(format!("Die Schule '{tenant}' gibt es in dieser Datenbank nicht."));
    };
    std::fs::create_dir_all(parent).map_err(|x| crate::backup::io_message(&x, parent))?;
    let name = format!("bibliothek-{tenant}-{}", created_utc.with_timezone(&Local).format("%Y%m%d-%H%M%S"));
    let final_dir = parent.join(&name);
    if final_dir.exists() {
        return Err(format!("Der Ordner {} ist schon vorhanden.", final_dir.display()));
    }
    let partial = parent.join(format!(".partial-{name}"));
    std::fs::create_dir_all(&partial).map_err(|x| crate::backup::io_message(&x, &partial))?;
    let r: Result<(), String> = async {
        let contents: Vec<String> = TENANT_BACKUP_CONTENT_KEYS.iter().map(|s| s.to_string()).collect();
        let (parts, files) = export_tenant_data(db, tenant, &partial, &contents).await?;
        let schema = db.scalar("SELECT max(version) FROM schema_version", &params! {}).await.map_err(e)?.to_json();
        let mut m = obj! { "app" => "Bibliothek", "format" => 2, "scope" => "tenant" };
        m.insert("tenant".into(), json!({ "id": tenant, "name": ten.s("name"), "shortName": ten.s("shortName") }));
        m.insert("version".into(), json!(ctx.app_version));
        m.insert("schemaVersion".into(), schema);
        m.insert("createdAt".into(), json!(created_utc.format("%Y-%m-%dT%H:%M:%SZ").to_string()));
        m.insert("host".into(), json!(host_name()));
        m.insert("kind".into(), json!(kind));
        m.insert("startedBy".into(), json!("sam restore"));
        m.insert("description".into(), json!(description));
        m.insert("contents".into(), json!(contents));
        m.insert("parts".into(), Value::Array(parts));
        let checksum = get_revision_checksum(&files);
        m.insert("files".into(), Value::Array(files));
        m.insert("checksum".into(), json!(checksum));
        write_manifest(&partial.join("manifest.json"), &Value::Object(m))?;
        std::fs::rename(&partial, &final_dir).map_err(|x| crate::backup::io_message(&x, &partial))?;
        Ok(())
    }
    .await;
    if let Err(err) = r {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(err);
    }
    Ok(name)
}

/// Write-SamReport
fn write_sam_report(rep: &Obj) {
    for p in as_list(&oget(rep, "parts")) {
        let n = |k: &str| ps_long0(&p.v(k));
        if n("inserted") + n("updated") + n("deleted") + n("rejected") + n("conflicts") + n("nullified") == 0 {
            continue;
        }
        println!(
            "   {:<48} neu {:>5}  geändert {:>5}  gelöscht {:>5}  übersprungen {:>4}",
            ps_str(&p.v("label")),
            n("inserted"),
            n("updated"),
            n("deleted"),
            n("rejected") + n("conflicts")
        );
    }
    let t = oget(rep, "totals");
    step(&format!(
        "Summe: {} neu, {} geändert, {} gelöscht, {} unverändert, {} übersprungen",
        ps_long0(&t.v("inserted")),
        ps_long0(&t.v("updated")),
        ps_long0(&t.v("deleted")),
        ps_long0(&t.v("unchanged")),
        ps_long0(&t.v("skipped"))
    ));
    for w in as_list(&oget(rep, "warnings")) {
        println!("   Hinweis: {}", ps_str(&w));
    }
    let missing: Vec<String> = as_list(&oget(rep, "missingParts")).iter().map(ps_str).collect();
    if !missing.is_empty() {
        println!("   Nicht in der Revision (bleibt unverändert): {}", missing.join(", "));
    }
}

fn leaf(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn full_path(p: &str) -> PathBuf {
    PathBuf::from(crate::backup::get_full_path(p))
}

async fn restore_tenant_revision(ctx: &Ctx, dir: &Path) -> Result<(), String> {
    if !ctx.a.extract_tenant.is_empty() {
        return Err("--extract-tenant gilt nur für Gesamtsicherungen.".into());
    }
    let Some(mh) = read_backup_manifest(dir) else {
        return Err("manifest.json stammt nicht von der Bibliothek.".into());
    };
    let chk = test_revision_files(dir, &mh).await;
    if !chk.b("ok") {
        let problems: Vec<String> = as_list(&chk.v("problems")).iter().map(ps_str).collect();
        return Err(format!("Die Revision ist beschädigt oder verändert: {}", problems.join("; ")));
    }
    let tenant = oget(&mh, "tenant");
    let tid = ps_str(&tenant.v("id"));
    let sum = chk.s("checksum");
    step(&format!("Revision der Schule '{tid}' ({}); Prüfsumme {}…", ps_str(&tenant.v("name")), sum.chars().take(16).collect::<String>()));
    if ctx.a.verify_only {
        step("Fertig (nur geprüft, nichts wiederhergestellt).");
        return Ok(());
    }
    if ctx.a.database.is_none() {
        return Err("Bitte mit --database die Datenbank angeben, in der die Schule zurückgespielt werden soll (z. B. --database bibliothek). Mit --dry-run wird nur die Vorschau gezeigt.".into());
    }
    if !ctx.a.dry_run && !ctx.a.force {
        return Err("Zum Zurückspielen --force angeben (vorher mit --dry-run die Vorschau ansehen). Andere Schulen bleiben unberührt.".into());
    }
    let mut db = new_sam_connection(ctx, &ctx.database).await?;
    if !ctx.a.dry_run {
        let parent = dir.parent().map(Path::to_path_buf).unwrap_or_else(|| dir.to_path_buf());
        let pre = new_sam_tenant_revision(ctx, &mut db, &tid, &parent, Utc::now(), "pre-restore", &format!("Automatisch vor Wiederherstellung von {}", leaf(dir))).await?;
        step(&format!("Aktueller Stand der Schule gesichert: {pre}"));
    }
    step(if ctx.a.dry_run { "Trockenlauf (es wird nichts geändert) …" } else { "Schule wird zurückgespielt …" });
    let rep = import_tenant_data(&mut db, dir, &mh, &tid, ctx.a.dry_run).await?;
    write_sam_report(&rep);
    println!();
    if ctx.a.dry_run {
        println!("Fertig: Vorschau ohne Änderungen.");
    } else {
        println!("Fertig. Die Schule '{tid}' in der Datenbank '{}' hat jetzt den Stand der Revision; andere Schulen sind unverändert.", ctx.database);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Ablauf
// ---------------------------------------------------------------------------

async fn restore(ctx: &Ctx) -> Result<(), String> {
    let a = &ctx.a;
    let ident = "^[A-Za-z0-9_]{1,63}$";
    if !imatch(&ctx.database, ident) {
        return Err("Der Datenbankname darf nur Buchstaben, Ziffern und Unterstriche enthalten (höchstens 63 Zeichen).".into());
    }
    if !imatch(&a.pg_user, ident) || !imatch(&a.pg_admin_user, ident) {
        return Err("Benutzernamen dürfen nur Buchstaben, Ziffern und Unterstriche enthalten.".into());
    }

    // --- 1. Sicherung prüfen ---
    let dir = full_path(&a.backup_dir);
    let mf_file = dir.join("manifest.json");
    if !mf_file.is_file() {
        return Err(format!("Das ist keine vollständige Sicherung: {} fehlt.", mf_file.display()));
    }
    let text = std::fs::read_to_string(&mf_file).map_err(|e| crate::backup::io_message(&e, &mf_file))?;
    let mf: Obj = match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
        Ok(Value::Object(m)) => m,
        Ok(_) => Obj::new(),
        Err(e) => return Err(format!("manifest.json ist kein gültiges JSON: {e}")),
    };
    if !ps_eq(&ps_str(&oget(&mf, "app")), "Bibliothek") {
        return Err("manifest.json stammt nicht von der Bibliothek.".into());
    }
    let created_utc = from_iso_utc(&crate::backup::manifest_iso(&oget(&mf, "createdAt")));
    let contents: Vec<String> = crate::backup::ps_array(&oget(&mf, "contents")).iter().map(ps_str).collect();
    step(&format!(
        "Sicherung vom {} (Version {}, Schema {}), Inhalte: {}",
        created_utc.map(|d| d.with_timezone(&Local).format("%d.%m.%Y %H:%M").to_string()).unwrap_or_default(),
        ps_str(&oget(&mf, "version")),
        ps_str(&oget(&mf, "schemaVersion")),
        contents.join(", ")
    ));
    step("Prüfsummen prüfen …");
    let files = crate::backup::ps_array(&oget(&mf, "files"));
    for f in &files {
        let name = ps_str(&f.v("name"));
        let p = rel_path(&dir, &name);
        if !p.is_file() {
            return Err(format!("Datei fehlt: {name}"));
        }
        let h = file_sha256(&p).await.map_err(|e| crate::backup::io_message(&e, &p))?;
        if h != ps_str(&f.v("sha256")).to_lowercase() {
            return Err(format!("Prüfsumme stimmt nicht: {name} – die Datei ist beschädigt oder verändert."));
        }
    }
    step(&format!("{} Datei(en) in Ordnung.", files.len()));

    // --- Revision einer einzelnen Schule ---
    if ps_eq(&ps_str(&oget(&mf, "scope")), "tenant") {
        return restore_tenant_revision(ctx, &dir).await;
    }
    let database = oget(&mf, "database");
    if !ps_bool(&database) {
        if a.verify_only {
            step("Fertig: Die Sicherung enthält keine Datenbank, die Dateien sind unverändert.");
            return Ok(());
        }
        return Err("Diese Sicherung enthält keine Datenbank (nur Konfiguration). Es gibt nichts zurückzuspielen.".into());
    }
    let dump = rel_path(&dir, &ps_str(&database.v("file"))).to_string_lossy().into_owned();
    let restore_exe = find_pg_tool(ctx, "pg_restore")?;
    invoke_pg(&restore_exe, &strs(&["--list", &dump]), "").await?;
    step("Datenbankarchiv ist lesbar.");
    if a.verify_only {
        step("Fertig (nur geprüft, nichts wiederhergestellt).");
        return Ok(());
    }
    let psql = find_pg_tool(ctx, "psql")?;
    let db_name = &ctx.database;

    // --- 2. Zieldatenbank anlegen ---
    let conn = strs(&["-h", &a.pg_host, "-p", &a.pg_port.to_string()]);
    let mut adm = conn.clone();
    adm.extend(strs(&["-U", &a.pg_admin_user, "-X", "-v", "ON_ERROR_STOP=1", "-At"]));
    let with = |base: &Vec<String>, more: &[&str]| -> Vec<String> {
        let mut v = base.clone();
        v.extend(strs(more));
        v
    };
    let exists = invoke_pg(&psql, &with(&adm, &["-d", "postgres", "-c", &format!("SELECT 1 FROM pg_database WHERE datname = '{db_name}'")]), &a.pg_admin_password_env).await?;
    if net_trim(&exists) == "1" {
        if !a.force {
            return Err(format!("Die Datenbank '{db_name}' existiert bereits. Mit --force wird sie gelöscht und ersetzt (vorher die Anwendung beenden!)."));
        }
        step(&format!("Vorhandene Datenbank '{db_name}' wird gelöscht …"));
        invoke_pg(&psql, &with(&adm, &["-d", "postgres", "-c", &format!("DROP DATABASE \"{db_name}\" WITH (FORCE)")]), &a.pg_admin_password_env).await?;
    }
    step(&format!("Datenbank '{db_name}' wird angelegt (Besitzer {}) …", a.pg_user));
    invoke_pg(&psql, &with(&adm, &["-d", "postgres", "-c", &format!("CREATE DATABASE \"{db_name}\" OWNER \"{}\"", a.pg_user)]), &a.pg_admin_password_env).await?;

    // --- 3. Zurückspielen in drei Abschnitten ---
    let base = with(&conn, &["-U", &a.pg_user, "--no-owner", "--no-privileges", "--exit-on-error", "-d", db_name]);
    for sec in ["pre-data", "data"] {
        step(&format!("Abschnitt {sec} …"));
        invoke_pg(&restore_exe, &with(&base, &[&format!("--section={sec}"), &dump]), &a.pg_password_env).await?;
    }
    let own = with(&conn, &["-U", &a.pg_user, "-X", "-v", "ON_ERROR_STOP=1", "-At", "-d", db_name]);
    let cleared = invoke_pg(
        &psql,
        &with(
            &own,
            &["-c", "WITH u AS (UPDATE meta_records SET cover_id = NULL, cover_checked_at = NULL WHERE cover_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM images i WHERE i.id = meta_records.cover_id) RETURNING 1) SELECT count(*) FROM u"],
        ),
        &a.pg_password_env,
    )
    .await?;
    let cleared = net_trim(&cleared).to_string();
    if cleared.parse::<i64>().unwrap_or(0) > 0 {
        step(&format!("{cleared} Katalogsatz/-sätze verwiesen auf Titelbilder, die nicht gesichert waren; die Verweise wurden entfernt („Cover nachladen“ holt sie neu)."));
    }
    step("Abschnitt post-data (Indizes, Fremdschlüssel) …");
    invoke_pg(&restore_exe, &with(&base, &["--section=post-data", &dump]), &a.pg_password_env).await?;

    // --- 4. Kontrolle ---
    let sum = invoke_pg(
        &psql,
        &with(
            &own,
            &[
                "-F",
                "; ",
                "-c",
                "SELECT 'Medien: ' || (SELECT count(*) FROM items) || '; Benutzer: ' || (SELECT count(*) FROM users) || '; Ausleihen: ' || (SELECT count(*) FROM loans) || '; Bilder: ' || (SELECT count(*) FROM images) || '; Protokoll: ' || (SELECT count(*) FROM audit_log)",
            ],
        ),
        &a.pg_password_env,
    )
    .await?;
    step(&format!("Wiederhergestellt: {}", net_trim(&sum)));
    println!();
    println!("Fertig. Die Datenbank '{db_name}' enthält jetzt den Stand der Sicherung.");
    if ps_in("config", &contents) {
        println!("Hinweis: Die gesicherte Konfiguration (Unterordner config) wurde NICHT eingespielt; sie enthält keine Kennwörter und API-Schlüssel.");
    }
    let mut excl: Vec<String> = crate::backup::ps_array(&database.v("excludedData")).iter().map(ps_str).collect();
    if ps_in("app_secrets", &excl) {
        println!("Hinweis: Direkt eingetragene API-Schlüssel (Bildersuche, Google Books; Tabelle app_secrets) werden nie gesichert. Bitte unter Schulträger → Datenquellen neu eintragen oder die Umgebungsdatei verwenden.");
        excl.retain(|x| !ps_eq(x, "app_secrets"));
    }
    if !excl.is_empty() {
        println!("Hinweis: Folgende Tabellen wurden damals ohne Daten gesichert und sind leer: {}.", excl.join(", "));
    }

    // --- 5. Optional: eine Schule als Revision herauslösen ---
    if !a.extract_tenant.is_empty() {
        let tenant = a.extract_tenant.as_str();
        if !imatch(tenant, TENANT_ID_RX) {
            return Err("Ungültige Kennung der Schule.".into());
        }
        println!();
        step(&format!("Schema der Hilfsdatenbank '{db_name}' auf den Stand dieser Programmversion bringen …"));
        let schema_file = ctx.root.join("db").join("schema.sql").to_string_lossy().into_owned();
        invoke_pg(&psql, &with(&own, &["-q", "-f", &schema_file]), &a.pg_password_env).await?;
        let target = if a.out_dir.is_empty() {
            dir.parent().map(Path::to_path_buf).unwrap_or_else(|| dir.clone()).join("mandanten").join(tenant)
        } else {
            full_path(&a.out_dir)
        };
        let Some(created) = created_utc else {
            return Err("Der Zeitpunkt der Sicherung (createdAt) im Manifest ist ungültig.".into());
        };
        let mut db = new_sam_connection(ctx, db_name).await?;
        let rev = new_sam_tenant_revision(ctx, &mut db, tenant, &target, created, "manual", &format!("Aus Gesamtsicherung {}", leaf(&dir))).await?;
        step(&format!("Revision der Schule '{tenant}' angelegt: {}", target.join(&rev).display()));
        println!("Sie erscheint in der Oberfläche unter „Sicherung der Schule“ (wenn sie im Speicherpfad unter mandanten/<schule>/ liegt) und lässt sich dort mit Vorschau zurückspielen.");
        println!("Die Hilfsdatenbank '{db_name}' wird nicht mehr gebraucht und kann gelöscht werden.");
    }
    Ok(())
}
