//! Get-ClientIp / Test-HttpsRequest

use super::Ctx;
use std::net::{IpAddr, Ipv4Addr};

pub fn is_loopback(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_loopback(),
        IpAddr::V6(a) => a.is_loopback(),
    }
}

fn parse_v4_part(p: &str) -> Option<u64> {
    if p.is_empty() {
        return None;
    }
    if let Some(h) = p.strip_prefix("0x").or_else(|| p.strip_prefix("0X")) {
        if h.is_empty() {
            return Some(0);
        }
        return u64::from_str_radix(h, 16).ok();
    }
    if p.len() > 1 && p.starts_with('0') {
        return u64::from_str_radix(&p[1..], 8).ok();
    }
    if !p.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    p.parse().ok()
}

/// IPv4 in den Kurzformen, die .NET `IPAddress.TryParse` annimmt (a, a.b, a.b.c, a.b.c.d; dezimal, oktal, hex)
fn parse_v4_legacy(s: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let nums: Vec<u64> = parts.iter().map(|p| parse_v4_part(p)).collect::<Option<Vec<_>>>()?;
    let n = nums.len();
    let mut val: u64 = 0;
    for (i, x) in nums.iter().enumerate() {
        if i < n - 1 {
            if *x > 255 {
                return None;
            }
            val |= x << (8 * (3 - i));
        } else {
            let bits = 8 * (4 - i as u64);
            if bits < 64 && *x >= (1u64 << bits) {
                return None;
            }
            val |= x;
        }
    }
    Some(Ipv4Addr::from(val as u32))
}

/// `[System.Net.IPAddress]::TryParse` + `ToString()`: normalisierte Schreibweise oder `None`
pub fn parse_ip_net(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    if t.contains(':') {
        let inner = t.strip_prefix('[').map(|x| x.split(']').next().unwrap_or("")).unwrap_or(t);
        let (addr, scope) = match inner.split_once('%') {
            Some((a, z)) => (a, Some(z)),
            None => (inner, None),
        };
        let ip: std::net::Ipv6Addr = addr.parse().ok()?;
        let mut out = ip.to_string();
        if let Some(z) = scope {
            if z.is_empty() || !z.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return None;
            }
            if let Ok(n) = z.parse::<u32>() {
                if n != 0 {
                    out = format!("{out}%{n}");
                }
            }
        }
        return Some(out);
    }
    parse_v4_legacy(t).map(|a| a.to_string())
}

pub fn get_client_ip(ctx: &Ctx) -> String {
    let cfg = crate::state::cfg();
    if crate::config::cfg_b(&cfg, "Server.TrustProxy") && is_loopback(&ctx.remote) {
        let x = ctx.header("x-real-ip");
        if !x.is_empty() && crate::log::len_utf16(&x) <= 45 {
            if let Some(a) = parse_ip_net(&x) {
                return a;
            }
        }
    }
    ctx.remote.to_string()
}

pub fn test_https(headers: &hyper::HeaderMap, remote: &IpAddr) -> bool {
    let cfg = crate::state::cfg();
    if crate::config::cfg_b(&cfg, "Server.TrustProxy") && is_loopback(remote) {
        return headers.get("x-forwarded-proto").map(|v| v.as_bytes() == b"https").unwrap_or(false);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ip_forms() {
        assert_eq!(parse_ip_net("10.1.2.3").as_deref(), Some("10.1.2.3"));
        assert_eq!(parse_ip_net("1").as_deref(), Some("0.0.0.1"));
        assert_eq!(parse_ip_net("::FFFF:10.0.0.1").as_deref(), Some("::ffff:10.0.0.1"));
        assert_eq!(parse_ip_net("fe80::1%3").as_deref(), Some("fe80::1%3"));
        assert_eq!(parse_ip_net("abc"), None);
        assert_eq!(parse_ip_net("256.1.1.1"), None);
    }
}
