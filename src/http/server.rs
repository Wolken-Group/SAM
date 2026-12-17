//! HTTP-Server (Start-Bibliothek.ps1 `New-BibListener`, Http.ps1 `Invoke-HttpRequest`/`Start-WorkerLoop`, `Send-StaticFile`).
//!
//! Der Server lauscht an den Adressen aus Server.Prefix (http://Host:Port/; TLS übernimmt nginx). Server.Workers begrenzt wie die
//! Worker-Runspaces des Originals die Zahl gleichzeitig bearbeiteter Anfragen; weitere Anfragen warten.
//!
//! Schutz vor Überlastung durch offene Verbindungen (Slowloris u. Ä.), falls der Server ohne vorgeschalteten Proxy erreichbar ist:
//! Obergrenze für gleichzeitige Verbindungen (gesamt und je fremder Adresse), Frist für die Kopfzeilen einer Anfrage (gilt auch
//! für untätige Keep-Alive-Verbindungen) und begrenzte Größe der Kopfzeilen. Den Anfragekörper begrenzt `body.rs` zeitlich.

use super::body::BodySource;
use super::response::{send_response, Body};
use super::Ctx;
use futures_util::FutureExt;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::{TokioIo, TokioTimer};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

/// Höchstzahl gleichzeitig offener Verbindungen (alle Adressen zusammen); weitere warten in der Warteschlange des Betriebssystems
pub const MAX_CONNECTIONS: usize = 2048;
/// Höchstzahl gleichzeitig offener Verbindungen je fremder Adresse (nicht für 127.0.0.1/::1, von dort kommt der Proxy).
/// Großzügig, weil ganze Schulen hinter einer NAT-Adresse sitzen können (Browser öffnen bis zu sechs Verbindungen).
pub const MAX_CONNECTIONS_PER_IP: usize = 256;
/// Frist für die vollständigen Kopfzeilen einer Anfrage; läuft auch, während eine Keep-Alive-Verbindung auf die nächste Anfrage wartet
const HEADER_TIMEOUT_REMOTE: Duration = Duration::from_secs(20);
/// Verbindungen vom eigenen Rechner (nginx hält sie bis zu 60 Sekunden offen) dürfen länger untätig sein
const HEADER_TIMEOUT_LOCAL: Duration = Duration::from_secs(300);
/// Kopfzeilen und Anfragezeile zusammen (hyper: Lesepuffer); nginx erlaubt standardmäßig 4 × 8 KiB
const MAX_HEADER_BYTES: usize = 64 * 1024;

/// Offene Verbindungen je fremder Adresse
static CONN_PER_IP: Lazy<Mutex<HashMap<IpAddr, usize>>> = Lazy::new(|| Mutex::new(HashMap::new()));

/// Zählt eine Verbindung ihrer Adresse zu und gibt sie beim Schließen wieder frei
struct IpSlot(Option<IpAddr>);

impl IpSlot {
    /// `None`, wenn die Adresse schon zu viele Verbindungen offen hält
    fn acquire(ip: IpAddr) -> Option<IpSlot> {
        if super::client_ip::is_loopback(&ip) {
            return Some(IpSlot(None));
        }
        let mut m = CONN_PER_IP.lock();
        let n = m.entry(ip).or_insert(0);
        if *n >= MAX_CONNECTIONS_PER_IP {
            return None;
        }
        *n += 1;
        Some(IpSlot(Some(ip)))
    }
}

impl Drop for IpSlot {
    fn drop(&mut self) {
        if let Some(ip) = self.0.take() {
            let mut m = CONN_PER_IP.lock();
            if let Some(n) = m.get_mut(&ip) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    m.remove(&ip);
                }
            }
        }
    }
}

/// Ein geöffneter Listener je Präfix
pub struct BibListener {
    pub listeners: Vec<(String, TcpListener)>,
}

/// Präfix `http://Host:Port/` in Adressen zum Binden zerlegen. `+` und `*` = alle Adressen.
pub fn prefix_addrs(prefix: &str) -> anyhow::Result<Vec<SocketAddr>> {
    let p = prefix.trim();
    let rest = match p.get(..7) {
        Some(s) if s.eq_ignore_ascii_case("http://") => &p[7..],
        _ => anyhow::bail!("Ungültiges Präfix '{p}' (erwartet http://Host:Port/)."),
    };
    let hostport = rest.split('/').next().unwrap_or("");
    if hostport.is_empty() {
        anyhow::bail!("Ungültiges Präfix '{p}' (erwartet http://Host:Port/).");
    }
    let (host, port) = if let Some(stripped) = hostport.strip_prefix('[') {
        let end = stripped.find(']').ok_or_else(|| anyhow::anyhow!("Ungültiges Präfix '{p}'."))?;
        let h = &stripped[..end];
        let after = &stripped[end + 1..];
        let port = match after.strip_prefix(':') {
            Some(ps) => ps.parse::<u16>().map_err(|_| anyhow::anyhow!("Ungültiger Port im Präfix '{p}'."))?,
            None => 80,
        };
        (h.to_string(), port)
    } else {
        match hostport.rsplit_once(':') {
            Some((h, ps)) => (h.to_string(), ps.parse::<u16>().map_err(|_| anyhow::anyhow!("Ungültiger Port im Präfix '{p}'."))?),
            None => (hostport.to_string(), 80),
        }
    };
    if host == "+" || host == "*" {
        return Ok(vec![SocketAddr::new(IpAddr::from([0u8, 0, 0, 0]), port), SocketAddr::new(IpAddr::from([0u16; 8]), port)]);
    }
    if host.eq_ignore_ascii_case("localhost") {
        return Ok(vec![SocketAddr::new(IpAddr::from([127u8, 0, 0, 1]), port)]);
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let addrs: Vec<SocketAddr> = std::net::ToSocketAddrs::to_socket_addrs(&(host.as_str(), port))?.collect();
    if addrs.is_empty() {
        anyhow::bail!("Der Name '{host}' im Präfix '{p}' lässt sich nicht auflösen.");
    }
    Ok(addrs)
}

fn bind_one(addr: SocketAddr) -> std::io::Result<std::net::TcpListener> {
    let domain = if addr.is_ipv4() { socket2::Domain::IPV4 } else { socket2::Domain::IPV6 };
    let s = socket2::Socket::new(domain, socket2::Type::STREAM, Some(socket2::Protocol::TCP))?;
    if addr.is_ipv6() {
        let _ = s.set_only_v6(true);
    }
    #[cfg(not(windows))]
    s.set_reuse_address(true)?;
    s.bind(&addr.into())?;
    s.listen(1024)?;
    s.set_nonblocking(true)?;
    Ok(s.into())
}

/// New-BibListener: alle Präfixe öffnen (Fehler bei einem = keiner offen)
pub fn new_bib_listener(prefixes: &[String]) -> anyhow::Result<BibListener> {
    let mut out = Vec::new();
    for p in prefixes {
        let addrs = prefix_addrs(p)?;
        let mut any = false;
        let mut last_err = None;
        for a in addrs {
            if out.iter().any(|(_, l): &(String, TcpListener)| l.local_addr().map(|x| x == a).unwrap_or(false)) {
                any = true;
                continue;
            }
            match bind_one(a) {
                Ok(l) => {
                    out.push((p.clone(), TcpListener::from_std(l)?));
                    any = true;
                }
                Err(e) => last_err = Some(e),
            }
        }
        if !any {
            let e = last_err.map(|e| e.to_string()).unwrap_or_default();
            anyhow::bail!("Adresse {p} lässt sich nicht öffnen: {e}");
        }
    }
    Ok(BibListener { listeners: out })
}

/// Send-StaticFile
fn send_static_file(https: bool, method: &str, path: &str) -> Response<Body> {
    if method != "GET" && method != "HEAD" {
        return send_response(405, "text/plain; charset=utf-8", "Methode nicht erlaubt.".as_bytes().to_vec(), https, &[], &[], false);
    }
    match super::static_files::lookup(path) {
        None => send_response(404, "text/plain; charset=utf-8", "Nicht gefunden.".as_bytes().to_vec(), https, &[], &[], false),
        Some(f) => send_response(200, &f.content_type, f.bytes.to_vec(), https, &[("Cache-Control".into(), "no-cache".into())], &[], method == "HEAD"),
    }
}

/// Invoke-HttpRequest
pub async fn invoke_http_request(req: Request<Incoming>, remote: IpAddr) -> Response<Body> {
    let method = req.method().as_str().to_uppercase();
    let path = req.uri().path().to_string();
    let query = req.uri().query().unwrap_or("").to_string();
    let (parts, body) = req.into_parts();
    let https = super::client_ip::test_https(&parts.headers, &remote);
    // hyper begrenzt nur seinen Lesepuffer (und lässt bis zum Doppelten durch): hier die feste Obergrenze
    let head_bytes = path.len() + query.len() + parts.headers.iter().map(|(k, v)| k.as_str().len() + v.len() + 4).sum::<usize>();
    if head_bytes > MAX_HEADER_BYTES {
        return send_response(431, "text/plain; charset=utf-8", "Die Kopfzeilen der Anfrage sind zu groß.".as_bytes().to_vec(), https, &[("Connection".into(), "close".into())], &[], false);
    }
    let ctx = Ctx { headers: parts.headers, remote, https, resp_headers: Vec::new() };
    if path.starts_with("/api/") {
        super::router::invoke_api_request(ctx, &method, &path, &query, BodySource::Incoming(Some(body))).await
    } else {
        send_static_file(https, &method, &path)
    }
}

/// Anfragen annehmen und bearbeiten, bis `running` false wird
pub async fn serve(listener: BibListener, workers: usize, running: Arc<AtomicBool>) {
    let sem = Arc::new(Semaphore::new(workers.max(1)));
    let conn_sem = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut tasks = Vec::new();
    for (_prefix, l) in listener.listeners {
        let sem = sem.clone();
        let conn_sem = conn_sem.clone();
        let running = running.clone();
        tasks.push(tokio::spawn(async move {
            while running.load(Ordering::SeqCst) {
                // Erst einen freien Platz abwarten, dann annehmen: bei Überlast bleiben neue Verbindungen in der Warteschlange
                let conn_permit = tokio::select! {
                    p = conn_sem.clone().acquire_owned() => match p {
                        Ok(p) => p,
                        Err(_) => break,
                    },
                    _ = tokio::time::sleep(Duration::from_millis(500)) => continue,
                };
                let accepted = tokio::select! {
                    a = l.accept() => a,
                    _ = tokio::time::sleep(Duration::from_millis(500)) => continue,
                };
                let (stream, peer) = match accepted {
                    Ok(x) => x,
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                };
                let remote = match peer.ip() {
                    IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(v6)),
                    v4 => v4,
                };
                // Zu viele Verbindungen von einer fremden Adresse: sofort schließen
                let Some(ip_slot) = IpSlot::acquire(remote) else { continue };
                let _ = stream.set_nodelay(true);
                let sem = sem.clone();
                tokio::spawn(async move {
                    let _conn_permit = conn_permit;
                    let _ip_slot = ip_slot;
                    let svc = service_fn(move |req: Request<Incoming>| {
                        let sem = sem.clone();
                        async move {
                            let _permit = sem.acquire_owned().await;
                            let res = std::panic::AssertUnwindSafe(invoke_http_request(req, remote)).catch_unwind().await;
                            let resp = match res {
                                Ok(r) => r,
                                Err(p) => {
                                    let msg = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                                    crate::log_error!("Unbehandelter Fehler: {msg}");
                                    // wie jede andere Antwort mit den Sicherheits-Kopfzeilen, ohne Einzelheiten des Fehlers
                                    send_response(500, "text/plain; charset=utf-8", Vec::new(), false, &[("Cache-Control".into(), "no-store".into())], &[], false)
                                }
                            };
                            Ok::<_, Infallible>(resp)
                        }
                    });
                    let header_timeout = if super::client_ip::is_loopback(&remote) { HEADER_TIMEOUT_LOCAL } else { HEADER_TIMEOUT_REMOTE };
                    let mut http = hyper::server::conn::http1::Builder::new();
                    http.keep_alive(true).timer(TokioTimer::new()).header_read_timeout(header_timeout).max_buf_size(MAX_HEADER_BYTES);
                    let conn = http.serve_connection(TokioIo::new(stream), svc);
                    let _ = conn.await;
                });
            }
        }));
    }
    for t in tasks {
        let _ = t.await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes() {
        assert_eq!(prefix_addrs("http://127.0.0.1:8080/").unwrap(), vec!["127.0.0.1:8080".parse().unwrap()]);
        assert_eq!(prefix_addrs("HTTP://localhost:81/").unwrap(), vec!["127.0.0.1:81".parse().unwrap()]);
        assert_eq!(prefix_addrs("http://[::1]:8080/").unwrap(), vec!["[::1]:8080".parse().unwrap()]);
        assert_eq!(prefix_addrs("http://+:8080/").unwrap().len(), 2);
        assert!(prefix_addrs("https://x/").is_err());
    }

    #[test]
    fn connections_per_address() {
        // eigener Rechner (Proxy): nicht gezählt
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        let many: Vec<IpSlot> = (0..MAX_CONNECTIONS_PER_IP + 5).filter_map(|_| IpSlot::acquire(local)).collect();
        assert_eq!(many.len(), MAX_CONNECTIONS_PER_IP + 5);
        // fremde Adresse: begrenzt, nach dem Schließen wieder frei
        let ip: IpAddr = "203.0.113.77".parse().unwrap();
        let mut held: Vec<IpSlot> = (0..MAX_CONNECTIONS_PER_IP).filter_map(|_| IpSlot::acquire(ip)).collect();
        assert_eq!(held.len(), MAX_CONNECTIONS_PER_IP);
        assert!(IpSlot::acquire(ip).is_none());
        assert!(IpSlot::acquire("203.0.113.78".parse().unwrap()).is_some());
        held.pop();
        assert!(IpSlot::acquire(ip).is_some());
        drop(held);
        assert!(!CONN_PER_IP.lock().contains_key(&ip));
    }
}
