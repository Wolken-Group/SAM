//! Routing und zentrale Fehlerbehandlung (Http.ps1 `Invoke-ApiRequest`)

use super::body::BodySource;
use super::response::{send_file, send_json, send_response, Body};
use super::{Ctx, Reply, Req};
use crate::error::{api_code, ApiError, ApiResult};
use hyper::Response;
use indexmap::IndexMap;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::json;
use std::collections::HashMap;

pub struct Route {
    pub method: &'static str,
    pub rx: Regex,
    pub auth: &'static str,
    pub handler: &'static str,
}

pub static ROUTES: Lazy<Vec<Route>> = Lazy::new(|| {
    super::routes::ROUTE_DEFS
        .iter()
        .map(|(m, p, a, h)| {
            // Gäste (ohne Anmeldung) dürfen nur lesen: eine Gast-Route mit anderer Methode als GET ist ein Programmierfehler
            assert!(!(*a == "guest" && *m != "GET"), "Route {m} {p}: Zugriff 'guest' ist nur für GET erlaubt.");
            Route { method: m, rx: Regex::new(&format!("^{p}$")).expect("Routen-Regex"), auth: a, handler: h }
        })
        .collect()
});

/// Erste passende Route; `Err(405/404)` wie im Original
pub fn find_route(method: &str, path: &str) -> ApiResult<(&'static Route, HashMap<String, String>)> {
    let mut known = false;
    for r in ROUTES.iter() {
        if let Some(c) = r.rx.captures(path) {
            known = true;
            if r.method == method {
                let mut params = HashMap::new();
                for name in r.rx.capture_names().flatten() {
                    let v = c.name(name).map(|m| m.as_str()).unwrap_or("");
                    params.insert(name.to_string(), unescape_data_string(v));
                }
                return Ok((r, params));
            }
        }
    }
    if known {
        return Err(crate::error::api(405, "Methode nicht erlaubt."));
    }
    Err(crate::error::api(404, "Nicht gefunden."))
}

/// [Uri]::UnescapeDataString: %XX-Folgen als UTF-8 dekodieren, ungültige Folgen bleiben stehen
pub fn unescape_data_string(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            let h = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("00");
            out.push(u8::from_str_radix(h, 16).unwrap_or(0));
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    match String::from_utf8(out) {
        Ok(x) => x,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

/// Abfrageparameter wie HttpListener.QueryString in eine Hashtable (Schlüssel ohne Groß-/Kleinschreibung, doppelte mit Komma verbunden)
pub fn parse_query(raw: &str) -> IndexMap<String, (String, String)> {
    let mut m: IndexMap<String, (String, String)> = IndexMap::new();
    if raw.is_empty() {
        return m;
    }
    for part in raw.split('&') {
        if part.is_empty() {
            continue;
        }
        let (k, v) = match part.split_once('=') {
            Some((k, v)) => (k, v),
            None => continue, // ohne '=' hat .NET keinen Schlüssel (null) – wird übersprungen
        };
        let k = url_decode(k);
        let v = url_decode(v);
        if k.is_empty() {
            continue;
        }
        let lk = k.to_lowercase();
        match m.get_mut(&lk) {
            Some(e) => {
                e.1.push(',');
                e.1.push_str(&v);
            }
            None => {
                m.insert(lk, (k, v));
            }
        }
    }
    m
}

fn url_decode(s: &str) -> String {
    let s = s.replace('+', " ");
    percent_encoding::percent_decode_str(&s).decode_utf8_lossy().into_owned()
}

/// Wert der Kopfzeile Sec-Fetch-Site: nur Anfragen der eigenen Oberfläche (`same-origin`), vom Benutzer selbst ausgelöste (`none`)
/// und solche ohne die Kopfzeile (Skripte, ältere Browser, http) gelten als eigene Anfragen.
pub fn test_same_origin_fetch(sec_fetch_site: &str) -> bool {
    let v = sec_fetch_site.trim();
    v.is_empty() || v.eq_ignore_ascii_case("same-origin") || v.eq_ignore_ascii_case("none")
}

fn error_parts(e: &ApiError) -> (u16, String, String, bool) {
    e.to_response_parts()
}

/// Invoke-ApiRequest
pub async fn invoke_api_request(ctx: Ctx, method: &str, path: &str, raw_query: &str, body: BodySource) -> Response<Body> {
    let https = ctx.https;
    let (res, extra) = route_and_run(ctx, method, path, raw_query, body).await;
    match res {
        Ok(Reply::Json(v)) => send_json(200, &v, https, &extra),
        Ok(Reply::Raw { status, content_type, bytes, headers }) => send_response(status, &content_type, bytes, https, &headers, &extra, false),
        Ok(Reply::File { content_type, path: fp, headers, delete_after }) => send_file(&content_type, &fp, https, &headers, &extra, delete_after).await,
        Err(e) => {
            let (status, msg, code, log) = error_parts(&e);
            if log {
                crate::log_error!("API {} {}: {} | {}", method, path, e, e.stack());
            }
            send_json(status, &json!({ "error": msg, "code": code }), https, &extra)
        }
    }
}

async fn route_and_run(mut ctx: Ctx, method: &str, path: &str, raw_query: &str, body: BodySource) -> (ApiResult<Reply>, Vec<(String, String)>) {
    macro_rules! tri {
        ($e:expr) => {
            match $e {
                Ok(v) => v,
                Err(e) => return (Err(e.into()), ctx.resp_headers),
            }
        };
    }
    let (route, params) = tri!(find_route(method, path));

    // Ändernde Anfragen von fremden Seiten ablehnen (zusätzlich zu SameSite-Cookie und CSRF-Token; schützt auch die Anmeldung,
    // die noch kein Token haben kann). Browser senden Sec-Fetch-Site an https-Adressen; Skripte ohne diese Kopfzeile bleiben möglich.
    if method != "GET" && !test_same_origin_fetch(&ctx.header("sec-fetch-site")) {
        return (Err(api_code(403, "Diese Anfrage kommt von einer anderen Website und wurde abgelehnt.", "origin")), ctx.resp_headers);
    }

    // Öffentlicher AD-Zustand (ab 19.2): sofort aus dem Speicher beantworten – keine Sitzung, keine Datenbankverbindung, keine AD-Abfrage
    if route.handler == "Invoke-ApiAdPublicStatus" {
        return (Ok(Reply::Json(crate::ad::health::ad_public_status_value())), ctx.resp_headers);
    }
    let ip = super::client_ip::get_client_ip(&ctx);
    let mut session = crate::auth::session::get_request_session(&ctx, route.handler == "Invoke-ApiAdHealth");
    let mut db = None;
    if route.auth != "none" {
        // Ohne Sitzung: auf Gast-Routen aus dem Netz einer Schule mit „Stöbern ohne Anmeldung“ eine Gast-Sitzung nur für diese Anfrage
        if session.is_none() && route.auth == "guest" {
            // Abgelaufene/unbekannte Sitzung nicht still zum Gast machen; das Cookie wird gelöscht
            if crate::auth::guest::test_session_cookie_present(&ctx) {
                crate::auth::session::set_session_cookie(&mut ctx, "", true);
                return (Err(api_code(401, "Ihre Sitzung ist abgelaufen. Bitte melden Sie sich erneut an.", "auth")), ctx.resp_headers);
            }
            let mut d = tri!(crate::state::db().await);
            session = tri!(crate::auth::guest::get_guest_session(&mut d, &ip).await);
            db = Some(d);
        }
        let s = match &session {
            Some(s) => s.lock().clone(),
            None => return (Err(api_code(401, "Bitte melden Sie sich an.", "auth")), ctx.resp_headers),
        };
        if route.auth == "admin" && s.role != "admin" {
            return (Err(api_code(403, "Dafür fehlt Ihnen die Berechtigung.", "forbidden")), ctx.resp_headers);
        }
        if method != "GET" {
            let tok = ctx.header("x-csrf-token");
            if !crate::util::fixed_time_eq(&tok, &s.csrf) {
                return (Err(api_code(403, "Ungültiges Sicherheitstoken. Bitte laden Sie die Seite neu.", "csrf")), ctx.resp_headers);
            }
        }
    }

    let query = parse_query(raw_query);
    let db = match db {
        Some(d) => d,
        None => tri!(crate::state::db().await),
    };
    let mut req = Req::new(ctx, method.to_string(), path.to_string(), params, query, session, db, ip, route.handler, body);
    let res = run_handler(&mut req, route).await;
    req.db.finish().await;
    (res, std::mem::take(&mut req.ctx.resp_headers))
}

async fn run_handler(req: &mut Req, route: &Route) -> ApiResult<Reply> {
    if route.auth != "none" {
        let s = req.sess();
        // Sitzung des temporären Einrichtungskontos: noch gültig? Kennwort schon geändert? (lib/Setup.ps1)
        if req.has_session() && s.is_setup {
            crate::auth::setup::assert_setup_session(req, route.handler).await?;
        }
        // Sitzung eines lokalen Kontos: noch vorhanden und nicht gesperrt? Kennwortwechsel offen? (lib/LocalAccounts.ps1)
        if req.has_session() && s.is_local {
            crate::auth::local_accounts::assert_local_session(req, route.handler).await?;
        }
        // Sitzung des Notfallzugangs: noch eingeschaltet, dieselbe Einschaltung, Adresse erlaubt? (lib/Rescue.ps1)
        if req.has_session() && s.is_rescue {
            crate::auth::rescue::assert_rescue_session(req).await?;
        }
        crate::auth::permissions::assert_route_access(req, route.auth).await?;
    }
    let result = crate::api::dispatch(req).await;
    // Mails zu Ereignissen dieser Anfrage erst jetzt einreihen: alle Änderungen sind abgeschlossen (Add-MailAfterCommit)
    if result.is_ok() && !req.mail_queue.is_empty() {
        crate::mail::publish_queued_mails(req).await?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routes_compile_and_match() {
        assert_eq!(ROUTES.len(), 196);
        let (r, p) = find_route("GET", "/api/catalog/INV-0000001").unwrap();
        assert_eq!(r.handler, "Invoke-ApiCatalogItem");
        assert_eq!(p["inv"], "INV-0000001");
        assert!(matches!(find_route("POST", "/api/branding"), Err(ApiError::Api { status: 405, .. })));
        assert!(matches!(find_route("GET", "/api/nix"), Err(ApiError::Api { status: 404, .. })));
        let (r, p) = find_route("GET", "/api/groups/GR-0001").unwrap();
        assert_eq!(r.handler, "Invoke-ApiGroupGet");
        assert_eq!(p["id"], "GR-0001");
        let (r, _) = find_route("GET", "/api/admin/directory").unwrap();
        assert_eq!(r.handler, "Invoke-ApiDirectoryBrowse");
    }
    #[test]
    fn query() {
        let q = parse_query("a=1&A=2&b=x+y%C3%A4&c&=z");
        assert_eq!(q["a"].1, "1,2");
        assert_eq!(q["b"].1, "x yä");
        assert!(!q.contains_key("c"));
        assert_eq!(unescape_data_string("m%C3%BCller%zz"), "müller%zz");
    }
    #[test]
    fn fetch_site() {
        for ok in ["", "same-origin", "Same-Origin", "none", " none "] {
            assert!(test_same_origin_fetch(ok), "{ok}");
        }
        for bad in ["cross-site", "same-site", "x"] {
            assert!(!test_same_origin_fetch(bad), "{bad}");
        }
    }
}
