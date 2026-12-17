//! Externe PostgreSQL-Programme (Backup.ps1 `Invoke-BackupProcess`, `Find-PgTool`, `Get-PgToolVersion`, `Get-PgMajor`).

use crate::config::cfg_s;
use crate::util::net_trim;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;

pub struct ProcResult {
    pub code: i32,
    pub out: String,
    pub err: String,
    pub timed_out: bool,
}

/// Invoke-BackupProcess: Programm mit Argumenten und Umgebung starten, Ausgaben sammeln, nach Zeitlimit beenden
pub async fn invoke_backup_process(exe: &str, args: &[String], env: &HashMap<String, String>, timeout_seconds: u64) -> std::io::Result<ProcResult> {
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    for (k, v) in env {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn()?;
    let mut so = child.stdout.take();
    let mut se = child.stderr.take();
    let out_task = tokio::spawn(async move {
        let mut b = Vec::new();
        if let Some(s) = so.as_mut() {
            let _ = s.read_to_end(&mut b).await;
        }
        b
    });
    let err_task = tokio::spawn(async move {
        let mut b = Vec::new();
        if let Some(s) = se.as_mut() {
            let _ = s.read_to_end(&mut b).await;
        }
        b
    });
    match tokio::time::timeout(Duration::from_secs(timeout_seconds), child.wait()).await {
        Ok(status) => {
            let status = status?;
            let out = out_task.await.unwrap_or_default();
            let err = err_task.await.unwrap_or_default();
            Ok(ProcResult { code: status.code().unwrap_or(-1), out: String::from_utf8_lossy(&out).into_owned(), err: String::from_utf8_lossy(&err).into_owned(), timed_out: false })
        }
        Err(_) => {
            let _ = child.kill().await;
            Ok(ProcResult { code: -1, out: String::new(), err: format!("Zeitüberschreitung nach {} Minuten – das Programm wurde beendet.", timeout_seconds / 60), timed_out: true })
        }
    }
}

fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn digits_of(s: &str) -> i64 {
    let d: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    d.parse().unwrap_or(0)
}

fn versioned_bins(base: &Path, exe: &str) -> Vec<PathBuf> {
    let mut dirs: Vec<(i64, PathBuf)> = match std::fs::read_dir(base) {
        Ok(rd) => rd.flatten().filter(|e| e.path().is_dir()).map(|e| (digits_of(&e.file_name().to_string_lossy()), e.path())).collect(),
        Err(_) => vec![],
    };
    dirs.sort_by_key(|b| std::cmp::Reverse(b.0));
    dirs.into_iter().map(|(_, p)| p.join("bin").join(exe)).collect()
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let c = dir.join(exe_name(name));
        if c.is_file() {
            return Some(c);
        }
    }
    None
}

/// Netzwerkpfad (UNC)? Von dort wird nichts gestartet und kein Logo gelesen: der Dienst würde sich bei einem fremden Rechner
/// anmelden und dessen Programm ausführen.
pub fn is_network_path(path: &str) -> bool {
    let p = path.trim_start();
    p.starts_with("\\\\") || p.starts_with("//") || p.starts_with("\\/") || p.starts_with("/\\")
}

/// Heißt die Datei wie das Programm `name` (unter Windows auch mit .exe)?
fn is_tool_file(path: &Path, name: &str) -> bool {
    let f = path.file_name().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    f == name || f == format!("{name}.exe")
}

/// Prüfung von Backup.PgDumpPath: Der Eintrag lässt sich in der Oberfläche ändern und bestimmt, welches Programm der Dienst
/// startet. Erlaubt ist ein vollständiger lokaler Pfad zu einem Ordner oder zur Datei pg_dump selbst. `None` = in Ordnung.
///
/// `strict` (beim Speichern in der Oberfläche): zusätzlich muss der Pfad vollständig sein und darf kein „..“ enthalten. Beim
/// Verwenden gilt das nicht, damit ein älterer Eintrag dieser Art weiter funktioniert.
pub fn pg_tool_path_problem(path: &str, strict: bool) -> Option<String> {
    let t = net_trim(path);
    if t.is_empty() {
        return None;
    }
    if is_network_path(t) {
        return Some("Backup.PgDumpPath: Netzwerkpfade sind nicht erlaubt (das Programm muss auf diesem Rechner liegen).".into());
    }
    let p = Path::new(t);
    if strict && !p.is_absolute() {
        return Some("Backup.PgDumpPath: Bitte einen vollständigen Pfad angeben.".into());
    }
    if strict && t.split(['\\', '/']).any(|x| x == "..") {
        return Some("Backup.PgDumpPath darf kein „..“ enthalten.".into());
    }
    if p.is_file() && !is_tool_file(p, "pg_dump") {
        return Some("Backup.PgDumpPath muss ein Ordner oder die Datei pg_dump sein.".into());
    }
    None
}

/// Find-PgTool: Backup.PgDumpPath (Datei oder Ordner), dann PATH, dann die üblichen Installationsorte
pub fn find_pg_tool(name: &str) -> Option<String> {
    let exe = exe_name(name);
    let cfg_path = net_trim(&cfg_s(&crate::state::cfg(), "Backup.PgDumpPath")).to_string();
    if !cfg_path.is_empty() {
        if let Some(problem) = pg_tool_path_problem(&cfg_path, false) {
            static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                crate::log_warn!("{problem} Der Eintrag wird nicht verwendet.");
            }
            return None;
        }
        let p = Path::new(&cfg_path);
        if p.is_dir() {
            let c = p.join(&exe);
            if c.is_file() {
                return Some(c.to_string_lossy().into_owned());
            }
        } else if p.is_file() {
            if name == "pg_dump" {
                return Some(cfg_path);
            }
            if let Some(parent) = p.parent() {
                let c = parent.join(&exe);
                if c.is_file() {
                    return Some(c.to_string_lossy().into_owned());
                }
            }
        }
        return None;
    }
    if let Some(p) = which(name) {
        return Some(p.to_string_lossy().into_owned());
    }
    let mut cands: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(var) {
                let b = Path::new(&base).join("PostgreSQL");
                if b.exists() {
                    cands.extend(versioned_bins(&b, &exe));
                }
            }
        }
    } else {
        let b = Path::new("/usr/lib/postgresql");
        if b.exists() {
            cands.extend(versioned_bins(b, &exe));
        }
        cands.push(PathBuf::from(format!("/usr/bin/{exe}")));
        cands.push(PathBuf::from(format!("/usr/local/bin/{exe}")));
    }
    cands.into_iter().find(|c| c.is_file()).map(|c| c.to_string_lossy().into_owned())
}

/// Get-PgToolVersion
pub async fn get_pg_tool_version(exe: &str) -> String {
    if exe.is_empty() {
        return String::new();
    }
    match invoke_backup_process(exe, &["--version".to_string()], &HashMap::new(), 20).await {
        Ok(r) if r.code == 0 => net_trim(&r.out).to_string(),
        _ => String::new(),
    }
}

/// Get-PgMajor
pub fn get_pg_major(version_text: &str) -> i64 {
    match crate::util::rx(r"(\d+)(\.\d+)*").captures(version_text) {
        Some(m) => m[1].parse().unwrap_or(0),
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_paths() {
        assert!(is_network_path("\\\\server\\share\\pg_dump.exe"));
        assert!(is_network_path("//server/share/bin"));
        assert!(!is_network_path("/usr/lib/postgresql/16/bin"));
        assert!(!is_network_path("C:\\Program Files\\PostgreSQL\\16\\bin"));
        assert!(pg_tool_path_problem("", true).is_none());
        assert!(pg_tool_path_problem("//fremd/freigabe/pg_dump", false).is_some());
        assert!(pg_tool_path_problem("bin/pg_dump", true).is_some());
        assert!(pg_tool_path_problem("bin/pg_dump", false).is_none());
        // vorhandene Datei mit anderem Namen: kein beliebiges Programm starten
        let exe = std::env::current_exe().unwrap();
        assert!(pg_tool_path_problem(&exe.to_string_lossy(), false).is_some());
        // Ordner sind erlaubt (darin wird nur nach pg_dump/pg_restore/psql gesucht)
        assert!(pg_tool_path_problem(&exe.parent().unwrap().to_string_lossy(), true).is_none());
        assert!(is_tool_file(Path::new("/x/PG_DUMP.EXE"), "pg_dump") && is_tool_file(Path::new("/x/pg_dump"), "pg_dump") && !is_tool_file(Path::new("/x/sh"), "pg_dump"));
    }
}
