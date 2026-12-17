//! Schutz vor Passwort-Raten (Auth.ps1): zählt pro Benutzername und pro IP-Adresse

use crate::state::{st, FailEntry};
use chrono::{Duration, Utc};

/// Obergrenze der gemerkten Zähler (Schutz des Arbeitsspeichers bei Anmeldeversuchen mit ständig neuen Namen/Adressen)
const MAX_FAILURE_ENTRIES: usize = 200_000;

/// Schlüssel des Zählers je Adresse. IPv6: das /64-Netz – wer ein ganzes Präfix besitzt, bekäme sonst mit jeder seiner
/// 2^64 Adressen einen frischen Zähler.
pub fn ip_key(ip: &str) -> String {
    let plain = ip.split('%').next().unwrap_or(ip);
    match plain.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(a)) => match a.to_ipv4_mapped() {
            Some(v4) => format!("ip:{v4}"),
            None => {
                let s = a.segments();
                format!("ip:{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        },
        Ok(std::net::IpAddr::V4(a)) => format!("ip:{a}"),
        Err(_) => format!("ip:{ip}"),
    }
}

/// Test-LoginLocked
pub fn test_login_locked(sam: &str, ip: &str) -> bool {
    let now = Utc::now();
    let f = st().failures.lock();
    for k in [format!("u:{sam}"), ip_key(ip)] {
        if let Some(e) = f.get(&k) {
            if e.locked_until.map(|t| t > now).unwrap_or(false) {
                return true;
            }
        }
    }
    false
}

/// Get-LoginLimit
fn get_login_limit(key: &str, default: i64, min: i64, max: i64) -> i64 {
    let cfg = crate::state::cfg();
    let v = match crate::config::cfg_find(&cfg, &format!("Server.{key}")) {
        Some(v) if !v.is_null() => v.clone(),
        _ => return default,
    };
    match crate::util::try_parse_int(&crate::util::ps_str(&v)) {
        Some(n) => (n as i64).max(min).min(max),
        None => default,
    }
}

/// Register-LoginFailure
pub fn register_login_failure(sam: &str, ip: &str) {
    let now = Utc::now();
    let max_user = get_login_limit("LoginMaxFailuresUser", 5, 3, 50);
    let max_ip = get_login_limit("LoginMaxFailuresIp", 200, 20, 10000);
    let mut f = st().failures.lock();
    if f.len() >= MAX_FAILURE_ENTRIES {
        // Abgelaufene Zähler entfernen; bleibt die Tabelle voll, zählen nur noch die Sperren weiter (nichts Neues aufnehmen)
        f.retain(|_, e| e.locked_until.map(|t| t > now).unwrap_or(false) || (now - e.first).num_milliseconds() as f64 / 60000.0 <= 15.0);
    }
    for (key, max) in [(format!("u:{sam}"), max_user), (ip_key(ip), max_ip)] {
        if f.len() >= MAX_FAILURE_ENTRIES && !f.contains_key(&key) {
            continue;
        }
        let fresh = match f.get(&key) {
            None => true,
            Some(e) => (now - e.first).num_milliseconds() as f64 / 60000.0 > 15.0,
        };
        if fresh {
            f.insert(key.clone(), FailEntry { fails: 0, first: now, locked_until: None });
        }
        let e = f.get_mut(&key).unwrap();
        e.fails += 1;
        if e.fails >= max {
            e.locked_until = Some(now + Duration::minutes(15));
        }
    }
}

/// Clear-LoginFailures
pub fn clear_login_failures(sam: &str) {
    st().failures.lock().remove(&format!("u:{sam}"));
}

#[cfg(test)]
mod tests {
    use super::ip_key;

    #[test]
    fn ip_keys() {
        assert_eq!(ip_key("10.1.2.3"), "ip:10.1.2.3");
        assert_eq!(ip_key("::ffff:10.1.2.3"), "ip:10.1.2.3");
        // gleiches /64-Netz = gleicher Zähler
        assert_eq!(ip_key("2001:db8:1:2:aaaa::1"), "ip:2001:db8:1:2::/64");
        assert_eq!(ip_key("2001:db8:1:2:bbbb:cccc:dddd:eeee"), ip_key("2001:db8:1:2::1"));
        assert_ne!(ip_key("2001:db8:1:3::1"), ip_key("2001:db8:1:2::1"));
        assert_eq!(ip_key("fe80::1%3"), "ip:fe80:0:0:0::/64");
        assert_eq!(ip_key("kein-ip"), "ip:kein-ip");
    }
}
