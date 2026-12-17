//! Protokoll auf stdout (journald) im Format von `Write-Log` (Common.ps1):
//! `yyyy-MM-dd HH:mm:ss [LEVEL] Meldung` (Ortszeit), Zeilenumbrüche werden zu Leerzeichen,
//! höchstens 1500 Zeichen. Optional zusätzlich in die Datei aus `BIBLIOTHEK_LOGFILE`.

use std::io::Write;

static LOCK: parking_lot::Mutex<()> = parking_lot::const_mutex(());

/// Kürzt einen Text auf `max` UTF-16-Einheiten (wie .NET `Substring`).
pub fn truncate_utf16(s: &str, max: usize) -> &str {
    let mut units = 0usize;
    for (i, c) in s.char_indices() {
        let l = c.len_utf16();
        if units + l > max {
            return &s[..i];
        }
        units += l;
    }
    s
}

/// Länge in UTF-16-Einheiten (wie .NET `String.Length`).
pub fn len_utf16(s: &str) -> usize {
    s.chars().map(|c| c.len_utf16()).sum()
}

pub fn write_log(level: &str, message: &str) {
    let re = crate::util::rx(r"[\r\n]+");
    let m = re.replace_all(message, " ");
    let m: String = if len_utf16(&m) > 1500 {
        format!("{}...", truncate_utf16(&m, 1500))
    } else {
        m.into_owned()
    };
    let line = format!("{} [{}] {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), level, m);
    let _g = LOCK.lock();
    {
        let out = std::io::stdout();
        let mut o = out.lock();
        let _ = writeln!(o, "{line}");
        let _ = o.flush();
    }
    if let Ok(lf) = std::env::var("BIBLIOTHEK_LOGFILE") {
        if !lf.is_empty() {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&lf) {
                let nl = if cfg!(windows) { "\r\n" } else { "\n" };
                let _ = write!(f, "{line}{nl}");
            }
        }
    }
}

#[macro_export]
macro_rules! log_info { ($($a:tt)*) => { $crate::log::write_log("INFO", &format!($($a)*)) } }
#[macro_export]
macro_rules! log_warn { ($($a:tt)*) => { $crate::log::write_log("WARN", &format!($($a)*)) } }
#[macro_export]
macro_rules! log_error { ($($a:tt)*) => { $crate::log::write_log("ERROR", &format!($($a)*)) } }
