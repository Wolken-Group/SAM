//! HTTP-Abrufe der Katalogdienste (Meta.ps1, Abschnitt 1): gemeinsamer Client, Host-Freigaben, Ratenbegrenzung je Dienst und
//! je Benutzer, Größenlimit, einzeln geprüfte Weiterleitungen; Schutz vor Abrufen interner Adressen (ImageSearch.ps1).

use super::get_meta_config;
use crate::error::{ApiError, ApiResult};
use crate::util::*;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use reqwest::Url;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};

static START: Lazy<Instant> = Lazy::new(Instant::now);
/// nächster freier Zeitpunkt je Host (`$global:Bib.HostNext`)
static HOST_NEXT: Lazy<Mutex<HashMap<String, i64>>> = Lazy::new(|| Mutex::new(HashMap::new()));
/// Zeitpunkte der letzten Abfragen je Benutzer (`$global:Bib.MetaRate`)
static META_RATE: Lazy<Mutex<HashMap<String, VecDeque<i64>>>> = Lazy::new(|| Mutex::new(HashMap::new()));

/// `[Environment]::TickCount64`
pub fn tick_ms() -> i64 {
    START.elapsed().as_millis() as i64
}

/// `[Uri]::EscapeDataString`
pub fn escape_data_string(s: &str) -> String {
    const SET: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');
    percent_encoding::utf8_percent_encode(s, SET).to_string()
}

/// Host wie `[Uri].Host` (IPv6 in eckigen Klammern)
pub fn url_host(u: &Url) -> String {
    match u.host() {
        Some(url::Host::Ipv6(a)) => format!("[{a}]"),
        Some(h) => h.to_string(),
        None => String::new(),
    }
}

/// Test-HostAllowed
pub fn test_host_allowed(host: &str, allowed: &[String]) -> bool {
    let h = host.to_lowercase();
    for a in allowed {
        let x = net_trim(&a.to_lowercase()).to_string();
        if x.is_empty() {
            continue;
        }
        if h == x || h.ends_with(&format!(".{x}")) {
            return true;
        }
    }
    false
}

fn client_builder() -> reqwest::ClientBuilder {
    let cfg = get_meta_config();
    let secs = ps_long0(&cfg.in_get("TimeoutSeconds").unwrap_or_default()).max(1) as u64;
    let ua = ps_str(&cfg.in_get("UserAgent").unwrap_or_default());
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(secs))
        .pool_idle_timeout(Duration::from_secs(300))
        .user_agent(ua)
}

/// Get-BibHttpClient
pub fn get_http_client() -> reqwest::Client {
    if let Some(c) = super::HTTP_CLIENT.read().as_ref() {
        return c.clone();
    }
    let mut w = super::HTTP_CLIENT.write();
    if let Some(c) = w.as_ref() {
        return c.clone();
    }
    let client = client_builder().build().unwrap_or_default();
    *w = Some(client.clone());
    client
}

/// Namensauflösung, die nur Adressen im öffentlichen Internet liefert. `assert_public_url` prüft die Adressen vor dem Abruf;
/// ohne diese zweite Prüfung könnte ein fremder DNS-Server beim eigentlichen Verbindungsaufbau eine andere, interne Adresse
/// nennen (DNS-Rebinding). Nennt der Name auch nur eine interne Adresse, wird er gar nicht verbunden.
struct PublicOnlyResolver;

impl reqwest::dns::Resolve for PublicOnlyResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let host = name.as_str().to_string();
            let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            if addrs.is_empty() || addrs.iter().any(|a| !test_public_address(a.ip())) {
                let e: Box<dyn std::error::Error + Send + Sync> = format!("Der Host {host} liegt nicht im öffentlichen Internet").into();
                return Err(e);
            }
            let it: reqwest::dns::Addrs = Box::new(addrs.into_iter());
            Ok(it)
        })
    }
}

/// HTTP-Client für Abrufe mit `public_only`: baut selbst keine Verbindung zu internen Adressen auf. (Läuft der Abruf über einen
/// Proxy aus der Umgebung – HTTPS_PROXY –, löst dieser den Namen auf; dann gilt nur die Prüfung in `assert_public_url`.)
pub fn get_public_http_client() -> reqwest::Client {
    if let Some(c) = super::PUBLIC_HTTP_CLIENT.read().as_ref() {
        return c.clone();
    }
    let mut w = super::PUBLIC_HTTP_CLIENT.write();
    if let Some(c) = w.as_ref() {
        return c.clone();
    }
    let client = client_builder().dns_resolver(std::sync::Arc::new(PublicOnlyResolver)).build().unwrap_or_default();
    *w = Some(client.clone());
    client
}

/// Images.AllowPrivateHosts: Abrufe interner Adressen ausdrücklich erlaubt (z. B. ein Bildserver im eigenen Netz)
fn private_hosts_allowed() -> bool {
    let cfg = super::image_search::get_images_config();
    !cfg.is_null() && ps_bool(&cfg.in_get("AllowPrivateHosts").unwrap_or_default())
}

/// Get-HostDelayMs: Mindestabstand zwischen zwei Anfragen an denselben Dienst
pub fn get_host_delay_ms(host: &str) -> i64 {
    let delays = get_meta_config().in_get("HostDelaysMs").unwrap_or_default();
    let h = host.to_lowercase();
    let mut best = 0i64;
    let mut best_len: i64 = -1;
    if let Value::Object(o) = delays {
        for (k, v) in &o {
            let key = k.to_lowercase();
            if (h == key || h.ends_with(&format!(".{key}"))) && crate::log::len_utf16(&key) as i64 > best_len {
                best = ps_long0(v);
                best_len = crate::log::len_utf16(&key) as i64;
            }
        }
    }
    best
}

/// Wait-HostRate
pub async fn wait_host_rate(host: &str, max_wait_ms: i64) -> ApiResult<()> {
    let min = get_host_delay_ms(host);
    if min <= 0 {
        return Ok(());
    }
    let wait;
    {
        let mut d = HOST_NEXT.lock();
        let now = tick_ms();
        let next = d.get(host).copied().unwrap_or(0);
        let slot = now.max(next);
        wait = slot - now;
        if wait > max_wait_ms {
            stop_api!(429, "Der Auskunftsdienst ist gerade ausgelastet. Bitte versuchen Sie es in einer Minute erneut.");
        }
        d.insert(host.to_string(), slot + min);
    }
    if wait > 0 {
        tokio::time::sleep(Duration::from_millis(wait as u64)).await;
    }
    Ok(())
}

/// Assert-MetaRate: Begrenzung der Suchanfragen je Benutzer
pub fn assert_meta_rate(sam: &str) -> ApiResult<()> {
    let max = ps_long0(&get_meta_config().in_get("RequestsPerUserPer5Min").unwrap_or_default());
    if max <= 0 {
        return Ok(());
    }
    let mut d = META_RATE.lock();
    let now = tick_ms();
    let q = d.entry(sam.to_string()).or_default();
    while q.front().map(|f| now - f > 300000).unwrap_or(false) {
        q.pop_front();
    }
    if q.len() as i64 >= max {
        stop_api!(429, "Zu viele Katalog-/Cover-Abfragen in kurzer Zeit. Bitte warten Sie einige Minuten.");
    }
    q.push_back(now);
    Ok(())
}

pub struct HttpGetOpts<'a> {
    pub max_bytes: usize,
    pub allowed_hosts: &'a [String],
    pub accept: &'a str,
    pub max_wait_ms: i64,
    pub public_only: bool,
    pub headers: &'a [(String, String)],
}

impl Default for HttpGetOpts<'_> {
    fn default() -> Self {
        HttpGetOpts { max_bytes: 4194304, allowed_hosts: &[], accept: "*/*", max_wait_ms: 8000, public_only: false, headers: &[] }
    }
}

#[derive(Debug, Clone)]
pub struct HttpResult {
    pub status: u16,
    pub content_type: String,
    pub bytes: Option<Vec<u8>>,
    pub final_url: String,
}

impl HttpResult {
    pub fn ok_bytes(&self) -> Option<&[u8]> {
        if (200..300).contains(&self.status) {
            self.bytes.as_deref()
        } else {
            None
        }
    }
}

/// Read-LimitedResponse
async fn read_limited(mut resp: reqwest::Response, max: usize) -> ApiResult<Vec<u8>> {
    if let Some(len) = resp.content_length() {
        if len as usize > max {
            crate::throw!("Die Antwort des Dienstes ist zu groß.");
        }
    }
    let mut out: Vec<u8> = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(c)) => {
                out.extend_from_slice(&c);
                if out.len() > max {
                    crate::throw!("Die Antwort des Dienstes ist zu groß.");
                }
            }
            Ok(None) => break,
            Err(e) => {
                let m = if e.is_timeout() { "Zeitüberschreitung".to_string() } else { e.to_string() };
                crate::throw!("Die Antwort des Dienstes ist unvollständig ({m}).");
            }
        }
    }
    Ok(out)
}

/// `[Uri]::new($Url)`
pub fn parse_url(url: &str) -> ApiResult<Url> {
    Url::parse(net_trim(url)).map_err(|_| ApiError::msg("Ungültige Adresse."))
}

/// Invoke-BibHttpGet: GET mit Größenlimit, Host-Freigabeliste (auch für Weiterleitungen) und Ratenbegrenzung.
/// Kopfzeilen gehen nur an den ursprünglichen Host, nie an Weiterleitungsziele.
pub async fn http_get(url: &str, o: &HttpGetOpts<'_>) -> ApiResult<HttpResult> {
    let client = if o.public_only && !private_hosts_allowed() { get_public_http_client() } else { get_http_client() };
    let mut current = parse_url(url)?;
    let first_host = url_host(&current);
    for _hop in 0..=4 {
        let scheme = current.scheme().to_string();
        if scheme != "https" && scheme != "http" {
            crate::throw!("Nur http(s)-Adressen sind erlaubt.");
        }
        let host = url_host(&current);
        if !o.allowed_hosts.is_empty() && !test_host_allowed(&host, o.allowed_hosts) {
            crate::throw!("Der Host {host} ist nicht freigegeben.");
        }
        if o.public_only {
            assert_public_url(&current).await?;
        }
        wait_host_rate(&host, o.max_wait_ms).await?;
        let mut rb = client.get(current.clone()).header("Accept", o.accept);
        if host == first_host {
            for (k, v) in o.headers {
                rb = rb.header(k.as_str(), v.as_str());
            }
        }
        let resp = match rb.send().await {
            Ok(r) => r,
            Err(e) => {
                let m = if e.is_timeout() { "Zeitüberschreitung".to_string() } else { error_text(&e) };
                crate::throw!("Der Dienst {host} ist nicht erreichbar ({m}).");
            }
        };
        let code = resp.status().as_u16();
        if (300..400).contains(&code) {
            if let Some(loc) = resp.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()) {
                current = current.join(loc).map_err(|_| ApiError::msg("Ungültige Weiterleitung."))?;
                continue;
            }
        }
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| net_trim(s.split(';').next().unwrap_or("")).to_string())
            .unwrap_or_default();
        let final_url = current.as_str().to_string();
        let bytes = if (200..300).contains(&code) { Some(read_limited(resp, o.max_bytes).await?) } else { None };
        return Ok(HttpResult { status: code, content_type: ct, bytes, final_url });
    }
    crate::throw!("Zu viele Weiterleitungen.")
}

/// Fehlermeldung eines Abrufs (innerste Ursache, ohne Adresse)
fn error_text(e: &reqwest::Error) -> String {
    let mut s = String::new();
    let mut src = std::error::Error::source(e);
    while let Some(x) = src {
        s = x.to_string();
        src = x.source();
    }
    if s.is_empty() {
        s = e.to_string();
        if let Some(u) = e.url() {
            s = s.replace(&format!(" ({})", u.as_str()), "");
        }
    }
    s
}

/// Get-JsonFromUrl: JSON (Hashtable) oder None
pub async fn get_json_from_url(url: &str, hosts: &[String], max_wait_ms: i64) -> ApiResult<Option<Value>> {
    let r = http_get(url, &HttpGetOpts { max_bytes: 1048576, allowed_hosts: hosts, accept: "application/json", max_wait_ms, ..Default::default() }).await?;
    let Some(b) = r.ok_bytes() else {
        return Ok(None);
    };
    Ok(serde_json::from_str::<Value>(String::from_utf8_lossy(b).trim_start_matches('\u{FEFF}')).ok())
}

// ---------------------------------------------------------------------------
// Schutz vor Abrufen interner Adressen (SSRF)
// ---------------------------------------------------------------------------

/// Test-PublicAddress
pub fn test_public_address(ip: IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        x => x,
    };
    if ip.is_loopback() {
        return false;
    }
    match ip {
        IpAddr::V4(a) => {
            let b = a.octets();
            if b[0] == 0 || b[0] == 10 || b[0] == 127 || b[0] >= 224 {
                return false;
            }
            if b[0] == 100 && (64..=127).contains(&b[1]) {
                return false;
            }
            if b[0] == 169 && b[1] == 254 {
                return false;
            }
            if b[0] == 172 && (16..=31).contains(&b[1]) {
                return false;
            }
            if b[0] == 192 && b[1] == 168 {
                return false;
            }
            if b[0] == 192 && b[1] == 0 && b[2] == 0 {
                return false;
            }
            if b[0] == 198 && (b[1] == 18 || b[1] == 19) {
                return false;
            }
            // Dokumentationsnetze und 6to4-Relay (im Internet nicht geroutet)
            if (b[0] == 192 && b[1] == 0 && b[2] == 2) || (b[0] == 198 && b[1] == 51 && b[2] == 100) || (b[0] == 203 && b[1] == 0 && b[2] == 113) || (b[0] == 192 && b[1] == 88 && b[2] == 99) {
                return false;
            }
            true
        }
        IpAddr::V6(a) => {
            let b = a.octets();
            let seg = a.segments();
            let seg0 = seg[0];
            let link_local = (seg0 & 0xFFC0) == 0xFE80;
            let site_local = (seg0 & 0xFFC0) == 0xFEC0;
            let multicast = b[0] == 0xFF;
            let teredo = seg0 == 0x2001 && seg[1] == 0;
            if link_local || site_local || multicast || teredo {
                return false;
            }
            if (b[0] & 0xFE) == 0xFC {
                return false;
            }
            if b.iter().all(|x| *x == 0) {
                return false;
            }
            // Adressen, die eine IPv4-Adresse enthalten, zählen wie diese: IPv4-kompatibel (::a.b.c.d), NAT64 (64:ff9b::/96,
            // 64:ff9b:1::/48) und 6to4 (2002::/16) – sonst führte ein Übergang doch ins interne Netz
            let embedded = if b[..12].iter().all(|x| *x == 0) || (seg0 == 0x64 && seg[1] == 0xff9b) {
                Some(std::net::Ipv4Addr::new(b[12], b[13], b[14], b[15]))
            } else if seg0 == 0x2002 {
                Some(std::net::Ipv4Addr::new(b[2], b[3], b[4], b[5]))
            } else {
                None
            };
            if let Some(v4) = embedded {
                return test_public_address(IpAddr::V4(v4));
            }
            // Dokumentation (2001:db8::/32), verworfene Pakete (100::/64), ORCHID (2001:10::/28, 2001:20::/28)
            if (seg0 == 0x2001 && seg[1] == 0x0db8) || (seg0 == 0x0100 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0) || (seg0 == 0x2001 && (seg[1] & 0xFFF0 == 0x0010 || seg[1] & 0xFFF0 == 0x0020)) {
                return false;
            }
            true
        }
    }
}

/// Assert-PublicUrl: wirft einen Fehler, wenn die Adresse nicht abgerufen werden darf
pub async fn assert_public_url(u: &Url) -> ApiResult<()> {
    let cfg = super::image_search::get_images_config();
    let has = !cfg.is_null();
    if has && ps_bool(&cfg.in_get("AllowPrivateHosts").unwrap_or_default()) {
        return Ok(());
    }
    let allow_http = has && ps_bool(&cfg.in_get("AllowHttp").unwrap_or_default());
    if u.scheme() != "https" && !(u.scheme() == "http" && allow_http) {
        crate::throw!("Es sind nur https-Adressen erlaubt.");
    }
    let port = u.port_or_known_default().unwrap_or(0);
    if port != 443 && port != 80 {
        crate::throw!("Es sind nur die Standard-Ports erlaubt.");
    }
    if !u.username().is_empty() || u.password().is_some() {
        crate::throw!("Adressen mit Zugangsdaten sind nicht erlaubt.");
    }
    let h = url_host(u);
    let addrs: Vec<IpAddr> = match u.host() {
        Some(url::Host::Ipv4(a)) => vec![IpAddr::V4(a)],
        Some(url::Host::Ipv6(a)) => vec![IpAddr::V6(a)],
        _ => {
            if !h.contains('.') {
                crate::throw!("Der Host {h} liegt nicht im öffentlichen Internet.");
            }
            match tokio::net::lookup_host((h.as_str(), port)).await {
                Ok(it) => it.map(|s| s.ip()).collect(),
                Err(_) => crate::throw!("Der Host {h} ist nicht auflösbar."),
            }
        }
    };
    if addrs.is_empty() {
        crate::throw!("Der Host {h} ist nicht auflösbar.");
    }
    for a in addrs {
        if !test_public_address(a) {
            crate::throw!("Der Host {h} liegt nicht im öffentlichen Internet und wird nicht abgerufen.");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_addresses() {
        for (ip, ok) in [("8.8.8.8", true), ("10.1.2.3", false), ("172.20.0.1", false), ("192.168.1.1", false), ("100.64.0.1", false), ("169.254.169.254", false), ("::1", false), ("fd00::1", false), ("::ffff:127.0.0.1", false), ("2a00:1450::1", true), ("fe80::1", false)] {
            assert_eq!(test_public_address(ip.parse().unwrap()), ok, "{ip}");
        }
        // eingebettete IPv4-Adressen (IPv4-kompatibel, NAT64, 6to4) und nicht geroutete Netze
        for (ip, ok) in [("::10.0.0.1", false), ("64:ff9b::a00:1", false), ("64:ff9b::808:808", true), ("2002:c0a8:101::1", false), ("2002:808:808::1", true), ("2001:db8::1", false), ("100::1", false), ("192.0.2.1", false), ("203.0.113.9", false), ("198.51.100.7", false)] {
            assert_eq!(test_public_address(ip.parse().unwrap()), ok, "{ip}");
        }
    }

    #[tokio::test]
    async fn public_only_resolver() {
        use reqwest::dns::Resolve;
        use std::str::FromStr;
        // localhost löst zu 127.0.0.1/::1 auf: der Client für öffentliche Abrufe verbindet nicht
        let r = PublicOnlyResolver.resolve(reqwest::dns::Name::from_str("localhost").unwrap()).await;
        assert!(r.is_err());
    }

    #[test]
    fn host_rules() {
        let allowed = vec!["openlibrary.org".to_string(), " ".to_string()];
        assert!(test_host_allowed("Covers.OpenLibrary.org", &allowed));
        assert!(!test_host_allowed("evilopenlibrary.org", &allowed));
        assert_eq!(escape_data_string("a b&c=ä~"), "a%20b%26c%3D%C3%A4~");
    }
}
