//! Sitzungen und Cookies (Auth.ps1)

use crate::http::Ctx;
use crate::state::{st, Session, SessionRef};
use chrono::Utc;
use parking_lot::Mutex;
use std::sync::Arc;

pub const BIB_COOKIE: &str = "bib_sid";
/// Höchstzahl gleichzeitiger Sitzungen je Konto (mehrere Geräte/Browser, z. B. das gemeinsame Konto der Ausleihtheke)
pub const MAX_SESSIONS_PER_ACCOUNT: usize = 50;

/// Angaben zur angemeldeten Person (`$Access`)
#[derive(Debug, Clone, Default)]
pub struct Access {
    pub sam: String,
    pub dn: String,
    pub display_name: String,
    pub mail: String,
    pub tenant_id: Option<String>,
    pub role: String,
    pub is_teacher: bool,
    pub denied: String,
    /// AD-Gruppen (nur im AD-Modus bekannt; sonst None = gespeicherten Stand behalten)
    pub ad_groups: Option<Vec<String>>,
}

pub fn empty_session() -> Session {
    let now = Utc::now();
    Session {
        sid: String::new(),
        csrf: String::new(),
        sam: String::new(),
        name: String::new(),
        role: String::new(),
        tenant_id: None,
        acting_tenant: None,
        created: now,
        last_seen: now,
        ip: String::new(),
        is_setup: false,
        setup_must_change: false,
        is_local: false,
        local_must_change: false,
        is_rescue: false,
        rescue_activation: String::new(),
        guest: false,
    }
}

/// New-BibSession
pub fn new_bib_session(access: &Access, ip: &str) -> SessionRef {
    let mut s = empty_session();
    s.sid = crate::util::new_random_token();
    s.csrf = crate::util::new_random_token();
    s.sam = access.sam.clone();
    s.name = access.display_name.clone();
    s.role = access.role.clone();
    s.tenant_id = access.tenant_id.clone();
    s.acting_tenant = access.tenant_id.clone();
    s.ip = ip.to_string();
    let sid = s.sid.clone();
    let r = Arc::new(Mutex::new(s));
    let mut m = st().sessions.lock();
    // Je Konto nur eine begrenzte Zahl gleichzeitiger Sitzungen: die ältesten weichen (Schutz des Arbeitsspeichers,
    // und ein abgegriffenes Kennwort hält nicht beliebig viele Sitzungen offen)
    let own: Vec<(chrono::DateTime<Utc>, String)> = m
        .iter()
        .filter_map(|(k, v)| {
            let g = v.lock();
            (g.sam == access.sam).then(|| (g.last_seen, k.clone()))
        })
        .collect();
    for k in sessions_to_drop(own, MAX_SESSIONS_PER_ACCOUNT) {
        m.remove(&k);
    }
    m.insert(sid, r.clone());
    r
}

/// Kennungen der am längsten ungenutzten Sitzungen, die weichen müssen, damit mit einer neuen höchstens `max` bestehen
fn sessions_to_drop(mut own: Vec<(chrono::DateTime<Utc>, String)>, max: usize) -> Vec<String> {
    if own.len() < max {
        return Vec::new();
    }
    own.sort();
    let excess = own.len() + 1 - max;
    own.into_iter().take(excess).map(|(_, k)| k).collect()
}

fn expired(s: &Session) -> bool {
    let cfg = crate::state::cfg();
    let now = Utc::now();
    let idle = crate::config::cfg_i(&cfg, "Server.SessionIdleMinutes") as f64;
    let max = crate::config::cfg_i(&cfg, "Server.SessionMinutes") as f64;
    let mins = |t: chrono::DateTime<Utc>| (now - t).num_milliseconds() as f64 / 60000.0;
    mins(s.last_seen) > idle || mins(s.created) > max
}

/// Get-RequestSession (`no_touch`: Abfragen der Oberfläche, die die Sitzung nicht verlängern sollen)
pub fn get_request_session(ctx: &Ctx, no_touch: bool) -> Option<SessionRef> {
    let c = ctx.cookie(BIB_COOKIE)?;
    if c.is_empty() {
        return None;
    }
    let s = st().sessions.lock().get(&c).cloned()?;
    {
        let g = s.lock();
        if expired(&g) {
            drop(g);
            st().sessions.lock().remove(&c);
            return None;
        }
    }
    if !no_touch {
        s.lock().last_seen = Utc::now();
    }
    Some(s)
}

/// Remove-BibSession
pub fn remove_bib_session(sid: &str) {
    st().sessions.lock().remove(sid);
}

/// Alle Sitzungen, für die `pred` zutrifft, entfernen; Anzahl
pub fn remove_sessions_where(pred: impl Fn(&Session) -> bool) -> usize {
    let mut m = st().sessions.lock();
    let keys: Vec<String> = m.iter().filter(|(_, v)| pred(&v.lock())).map(|(k, _)| k.clone()).collect();
    for k in &keys {
        m.remove(k);
    }
    keys.len()
}

/// Momentaufnahme aller Sitzungen
pub fn all_sessions() -> Vec<SessionRef> {
    st().sessions.lock().values().cloned().collect()
}

/// Remove-ExpiredSessions (auch Fehlversuchs-Zähler älter als 30 Minuten)
pub fn remove_expired_sessions() {
    {
        let mut m = st().sessions.lock();
        let keys: Vec<String> = m.iter().filter(|(_, v)| expired(&v.lock())).map(|(k, _)| k.clone()).collect();
        for k in keys {
            m.remove(&k);
        }
    }
    let now = Utc::now();
    st().failures.lock().retain(|_, e| (now - e.first).num_milliseconds() as f64 / 60000.0 <= 30.0);
}

/// Set-SessionCookie
pub fn set_session_cookie(ctx: &mut Ctx, value: &str, expire: bool) {
    let mut v = format!("{BIB_COOKIE}={value}; Path=/; HttpOnly; SameSite=Strict");
    if ctx.https {
        v.push_str("; Secure");
    }
    if expire {
        v.push_str("; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT");
    }
    ctx.add_header("Set-Cookie", v);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oldest_sessions_make_room() {
        let t = |m: i64| Utc::now() - chrono::Duration::minutes(m);
        let own = vec![(t(5), "b".to_string()), (t(50), "a".to_string()), (t(1), "c".to_string())];
        assert!(sessions_to_drop(own.clone(), 4).is_empty());
        assert_eq!(sessions_to_drop(own.clone(), 3), ["a"]);
        assert_eq!(sessions_to_drop(own, 2), ["a", "b"]);
        assert!(sessions_to_drop(Vec::new(), 1).is_empty());
    }
}
