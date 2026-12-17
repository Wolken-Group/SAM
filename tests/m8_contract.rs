//! Meilenstein 8: Abnahme – Vertragstest der Schnittstelle gegen Erwartungen aus der PowerShell-Fassung 19.2.0.
//!
//! `tests/m8_expected.json` wird von `tools/api_parity.py --emit` aus den PowerShell-Quellen erzeugt (Routentabelle aus
//! lib/Http.ps1 mit Beispielpfaden, Einstellungen aus lib/Settings.ps1 mit den Standardwerten aus lib/Common.ps1,
//! API-Aufrufe aus www/app.js). Geprüft wird hier der laufende Rust-Server:
//! - jede der 189 Routen ohne Anmeldung (401 bzw. erreichbar), mit falscher Methode (405), unbekannte Pfade (404),
//! - mit Sitzung: Schulträger-Routen für Lehrkräfte gesperrt (403 forbidden), ändernde Anfragen ohne Token (403 csrf),
//!   alle GET-Routen als Schulträger ohne Serverfehler,
//! - Sicherheitsheader, JSON-Fehlerformat `{error, code}`, statische Dateien,
//! - Einstellungen (Abschnitte, Felder, Grenzen, Optionen, Standardwerte) wie in Invoke-ApiSettings,
//! - alle API-Aufrufe der Oberfläche treffen eine Route,
//! - bewusst geänderte Texte (frühere Skriptnamen → neue Befehle) am laufenden Server und an der Kommandozeile.
//!
//! Mit `SAM_PS_SRC=/pfad/zu/Bibliothek` läuft zusätzlich der statische Abgleich `tools/api_parity.py` (Fehlertexte,
//! Standardwerte, Routentabelle) gegen die Quellen der PowerShell-Fassung.

mod common;
use common::*;
use serde_json::{json, Value};
use std::time::Duration;

const MSG_LOGIN: &str = "Bitte melden Sie sich an.";
const MSG_FORBIDDEN: &str = "Dafür fehlt Ihnen die Berechtigung.";
const MSG_CSRF: &str = "Ungültiges Sicherheitstoken. Bitte laden Sie die Seite neu.";
const MSG_405: &str = "Methode nicht erlaubt.";
const MSG_404: &str = "Nicht gefunden.";
const MSG_EXPIRED: &str = "Ihre Sitzung ist abgelaufen. Bitte melden Sie sich erneut an.";
const CSP: &str = "default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; connect-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

fn expected() -> Value {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("m8_expected.json");
    serde_json::from_slice(&std::fs::read(&p).expect("tests/m8_expected.json")).expect("JSON")
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

struct Problems(Vec<String>);
impl Problems {
    fn check(&mut self, ok: bool, msg: impl FnOnce() -> String) {
        if !ok {
            self.0.push(msg());
        }
    }
    fn finish(self, what: &str) {
        if !self.0.is_empty() {
            panic!("{what}: {} Abweichung(en)\n  {}", self.0.len(), self.0.join("\n  "));
        }
    }
}

/// Anfrage mit eigener Methode, optional ohne CSRF-Token, mit Zeitlimit
async fn req(c: &mut Client, method: &str, path: &str, csrf: bool) -> Option<Resp> {
    let fut = async {
        if method == "GET" {
            c.get(path).await
        } else if csrf {
            c.method(method, path, json!({})).await
        } else {
            let saved = std::mem::take(&mut c.csrf);
            let r = c.method(method, path, json!({})).await;
            c.csrf = saved;
            r
        }
    };
    tokio::time::timeout(Duration::from_secs(30), fut).await.ok()
}

fn header(r: &Resp, k: &str) -> String {
    r.headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string()
}

fn check_security_headers(p: &mut Problems, what: &str, r: &Resp) {
    for (k, v) in [
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "no-referrer"),
        ("cross-origin-opener-policy", "same-origin"),
        ("cross-origin-resource-policy", "same-origin"),
        ("permissions-policy", "camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()"),
        ("x-permitted-cross-domain-policies", "none"),
        ("origin-agent-cluster", "?1"),
        ("content-security-policy", CSP),
    ] {
        let got = header(r, k);
        p.check(got == v, || format!("{what}: Header {k} = {got:?}, erwartet {v:?}"));
    }
}

fn check_api_error(p: &mut Problems, what: &str, r: &Resp, status: u16, msg: &str, code: &str) {
    p.check(r.status == status, || format!("{what}: Status {} statt {status} ({})", r.status, r.text));
    p.check(s(&r.json["error"]) == msg, || format!("{what}: Fehlertext {:?} statt {msg:?}", r.json["error"]));
    p.check(s(&r.json["code"]) == code, || format!("{what}: Code {:?} statt {code:?}", r.json["code"]));
    p.check(header(r, "content-type") == "application/json; charset=utf-8", || format!("{what}: Content-Type {:?}", header(r, "content-type")));
    p.check(header(r, "cache-control") == "no-store", || format!("{what}: Cache-Control {:?}", header(r, "cache-control")));
}

/// Einrichtungskonto → lokale Schulträger-Administration, Schule, Lehrkraft
async fn setup(env: &mut TestEnv) -> (Client, Client, Client) {
    let (code, out) = run_cli(&env.db, &["--new-setup-account"]);
    assert_eq!(code, 0, "{out}");
    let pw = kv(&out, "SAM_SETUP_PASSWORD");
    let srv = env.start(json!({})).await;
    let mut c = srv.client();
    assert_eq!(c.login("einrichtung", &pw).await.status, 200);
    let r = c.post("/api/setup/password", json!({"current": pw, "password": "ein-neues-langes-Kennwort-123"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = c.post("/api/admin/accounts", json!({"sam": "admin.m8", "displayName": "Abnahme", "role": "admin", "password": "Sehr-Geheimes-Kennwort-42", "mustChange": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let mut admin = srv.client();
    let r = admin.login("admin.m8", "Sehr-Geheimes-Kennwort-42").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = admin.post("/api/admin/tenants", json!({"id": "gs-nord", "name": "Grundschule Nord"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = admin.post("/api/admin/accounts", json!({"sam": "lehrer.m8", "displayName": "Lehrkraft", "role": "teacher", "tenantId": "gs-nord", "password": "Lehrer-Kennwort-12345", "mustChange": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let mut teacher = srv.client();
    let r = teacher.login("lehrer.m8", "Lehrer-Kennwort-12345").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let anon = srv.client();
    (admin, teacher, anon)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn m8_api_contract() {
    if !db_available() {
        return;
    }
    let exp = expected();
    let routes = exp["routes"].as_array().unwrap().clone();
    assert_eq!(routes.len(), 189, "Routentabelle der PowerShell-Fassung");
    let mut env = TestEnv::new("m8contract").await;
    let (mut admin, mut teacher, mut anon) = setup(&mut env).await;

    // 1) Ohne Anmeldung: jede Route
    let mut p = Problems(Vec::new());
    for r in &routes {
        let (m, path, auth) = (s(&r["method"]), s(&r["sample"]), s(&r["effective"]["auth"]));
        let what = format!("ohne Anmeldung {m} {path} ({})", s(&r["handler"]));
        let Some(resp) = req(&mut anon, m, path, false).await else {
            p.0.push(format!("{what}: keine Antwort in 30 s"));
            continue;
        };
        check_security_headers(&mut p, &what, &resp);
        if auth == "none" {
            p.check(resp.status != 401 && resp.status != 405 && !(resp.status == 404 && s(&resp.json["error"]) == MSG_404), || format!("{what}: Status {} ({})", resp.status, resp.text));
        } else {
            check_api_error(&mut p, &what, &resp, 401, MSG_LOGIN, "auth");
        }
        // falsche Methode
        let wm = s(&r["wrongMethod"]);
        if let Some(resp) = req(&mut anon, wm, path, false).await {
            check_api_error(&mut p, &format!("{wm} {path}"), &resp, 405, MSG_405, "");
        }
    }
    // unbekannte Pfade, abgelaufene Sitzung auf einer Gast-Route, statische Dateien
    for path in ["/api/gibt-es-nicht", "/api/items/ungültig!", "/api/", "/api/me/"] {
        let r = anon.get(path).await;
        check_api_error(&mut p, &format!("GET {path}"), &r, 404, MSG_404, "");
    }
    {
        let r = anon.http.get(format!("{}/api/catalog/INV-0000001", anon.base)).header("Cookie", "bib_sid=abgelaufen0000000000000000000000").send().await.unwrap();
        let status = r.status().as_u16();
        let cookie = r.headers().get("set-cookie").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
        let body: Value = r.json().await.unwrap_or(Value::Null);
        p.check(status == 401 && s(&body["error"]) == MSG_EXPIRED, || format!("abgelaufene Sitzung auf Gast-Route: {status} {body}"));
        p.check(cookie.is_empty() || cookie.contains("bib_sid=;") || cookie.to_lowercase().contains("expires") || cookie.to_lowercase().contains("max-age=0"), || format!("abgelaufene Sitzung: Cookie wird nicht gelöscht ({cookie})"));
    }
    let r = anon.get("/").await;
    p.check(r.status == 200 && header(&r, "content-type").starts_with("text/html") && header(&r, "cache-control") == "no-cache", || format!("GET /: {} {:?}", r.status, header(&r, "content-type")));
    check_security_headers(&mut p, "GET /", &r);
    let r = anon.get("/gibt-es-nicht.html").await;
    p.check(r.status == 404 && r.text == MSG_404 && header(&r, "content-type") == "text/plain; charset=utf-8", || format!("GET /gibt-es-nicht.html: {} {:?}", r.status, r.text));
    let r = anon.method("POST", "/index.html", json!({})).await;
    p.check(r.status == 405 && r.text == MSG_405, || format!("POST /index.html: {} {:?}", r.status, r.text));
    p.finish("Routen ohne Anmeldung");

    // 2) Lehrkraft: Schulträger-Routen gesperrt (vor der CSRF-Prüfung), ändernde Anfragen ohne Token: csrf
    let mut p = Problems(Vec::new());
    for r in &routes {
        let (m, path, auth) = (s(&r["method"]), s(&r["sample"]), s(&r["effective"]["auth"]));
        if auth == "none" {
            continue;
        }
        let what = format!("Lehrkraft {m} {path} ({})", s(&r["handler"]));
        if auth == "admin" {
            let Some(resp) = req(&mut teacher, m, path, false).await else {
                p.0.push(format!("{what}: keine Antwort"));
                continue;
            };
            check_api_error(&mut p, &what, &resp, 403, MSG_FORBIDDEN, "forbidden");
        } else if m != "GET" {
            let Some(resp) = req(&mut teacher, m, path, false).await else {
                p.0.push(format!("{what}: keine Antwort"));
                continue;
            };
            check_api_error(&mut p, &format!("{what} ohne Token"), &resp, 403, MSG_CSRF, "csrf");
        }
    }
    p.finish("Routen als Lehrkraft");

    // 3) Schulträger: ändernde Anfragen ohne Token → csrf; alle GET-Routen ohne Serverfehler
    let mut p = Problems(Vec::new());
    let mut get_status = Vec::new();
    for r in &routes {
        let (m, path, auth) = (s(&r["method"]), s(&r["sample"]), s(&r["effective"]["auth"]));
        if auth == "none" {
            continue;
        }
        let what = format!("Schulträger {m} {path} ({})", s(&r["handler"]));
        let Some(resp) = req(&mut admin, m, path, false).await else {
            p.0.push(format!("{what}: keine Antwort in 30 s"));
            continue;
        };
        if m != "GET" {
            check_api_error(&mut p, &format!("{what} ohne Token"), &resp, 403, MSG_CSRF, "csrf");
        } else {
            p.check(resp.status != 500 && resp.status != 401 && resp.status != 405, || format!("{what}: Status {} ({})", resp.status, resp.text.chars().take(200).collect::<String>()));
            p.check(!(resp.status == 404 && s(&resp.json["error"]) == MSG_404 && resp.json["code"] == ""), || format!("{what}: Router meldet unbekannten Pfad"));
            if resp.status >= 400 {
                p.check(resp.json["error"].is_string() && resp.json.get("code").is_some(), || format!("{what}: Fehler ohne {{error, code}}: {}", resp.text));
            }
            get_status.push(format!("{} {}", resp.status, s(&r["handler"])));
        }
    }
    p.finish("Routen als Schulträger");
    eprintln!("GET-Routen als Schulträger: {} geprüft", get_status.len());

    // 4) Einstellungen wie Invoke-ApiSettings (Abschnitte, Felder, Grenzen, Optionen, Standardwerte)
    let mut p = Problems(Vec::new());
    for page in ["settings", "sources"] {
        let r = admin.get(&format!("/api/admin/settings?page={page}")).await;
        assert_eq!(r.status, 200, "{}", r.text);
        let want = exp["settings"][page].as_array().unwrap();
        let got = r.json["sections"].as_array().unwrap();
        p.check(want.len() == got.len(), || format!("{page}: {} Abschnitte statt {}", got.len(), want.len()));
        for (w, g) in want.iter().zip(got) {
            let sid = s(&w["id"]);
            for k in ["id", "title", "note"] {
                p.check(w[k] == g[k], || format!("{page}/{sid}: {k} {} ≠ {}", g[k], w[k]));
            }
            let (wf, gf) = (w["fields"].as_array().unwrap(), g["fields"].as_array().unwrap());
            p.check(wf.len() == gf.len(), || format!("{page}/{sid}: {} Felder statt {}", gf.len(), wf.len()));
            for (a, b) in wf.iter().zip(gf) {
                let path = s(&a["path"]);
                for k in ["path", "type", "label", "help", "restart", "readonly", "min", "max", "options", "isSet"] {
                    let (x, y) = (&a[k], &b[k]);
                    let same = match (x.as_f64(), y.as_f64()) {
                        (Some(i), Some(j)) => i == j,
                        _ => x == y,
                    };
                    p.check(same, || format!("{page}/{path}: {k} = {y} statt {x}"));
                }
                // Standardwerte (frische Datenbank); Adressen stehen im Test in der Datenbank, Database.* kommt aus der Umgebung
                if a.get("value").is_some() && path != "Server.Prefix" && !path.starts_with("Database.") {
                    let (x, y) = (&a["value"], &b["value"]);
                    let same = match (x.as_f64(), y.as_f64()) {
                        (Some(i), Some(j)) => i == j,
                        _ => x == y,
                    };
                    p.check(same, || format!("{page}/{path}: Standardwert {y} statt {x}"));
                }
            }
        }
    }
    p.finish("Einstellungen");

    // 5) Aufrufe der Oberfläche: Pfad und Methode werden vom Router erkannt (kein 404/405 des Routers)
    let mut p = Problems(Vec::new());
    let calls = exp["frontend"].as_array().unwrap();
    for c in calls {
        let (m, path) = (s(&c["method"]), s(&c["path"]));
        let Some(resp) = req(&mut anon, m, path, false).await else {
            p.0.push(format!("Oberfläche {m} {path}: keine Antwort"));
            continue;
        };
        p.check(resp.status != 405 && !(resp.status == 404 && s(&resp.json["error"]) == MSG_404), || format!("Oberfläche {m} {path} (aus {}): {} {}", s(&c["source"]), resp.status, resp.text));
    }
    p.finish("Aufrufe der Oberfläche");
    eprintln!("{} Aufrufe der Oberfläche geprüft", calls.len());

    drop((admin, teacher, anon));
    env.finish().await;
}

/// Statischer Abgleich mit den Quellen der PowerShell-Fassung (nur mit SAM_PS_SRC)
#[test]
fn m8_parity_with_powershell_sources() {
    let Ok(ps) = std::env::var("SAM_PS_SRC") else {
        eprintln!("SAM_PS_SRC nicht gesetzt – statischer Abgleich übersprungen.");
        return;
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = std::process::Command::new("python3").arg(root.join("tools").join("api_parity.py")).arg("--ps-src").arg(&ps).output().expect("python3");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "tools/api_parity.py meldet Abweichungen:\n{text}{}", String::from_utf8_lossy(&out.stderr));
}

/// Bewusst geänderte Texte (Abweichung von 1:1 auf Wunsch des Nutzers, Liste in tools/api_parity.py INTENTIONAL_CHANGES):
/// Sie nennen die neuen Befehle statt der alten PowerShell-Skripte; Statuscodes bleiben gleich.
#[tokio::test(flavor = "multi_thread")]
async fn m8_changed_texts_name_new_commands() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m8texte").await;

    // Kommandozeile: Notfallzugang mit ungültiger Dauer, Beenden auf dem Server (Grund im Verlauf)
    let (code, out) = run_cli(&env.db, &["--rescue-mode", "--rescue-minutes", "99999", "--rescue-allow-from", "lokal"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("--rescue-minutes muss zwischen") && !out.contains("-RescueMinutes"), "{out}");
    let (code, out) = run_cli(&env.db, &["--rescue-mode", "--rescue-allow-from", "lokal", "--rescue-reason", "Test"]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = run_cli(&env.db, &["--rescue-end"]);
    assert_eq!(code, 0, "{out}");
    let db = db_client(&env.db).await;
    let reason: Option<String> = db.query_one("SELECT ended_reason FROM rescue_access WHERE id = 1", &[]).await.unwrap().get(0);
    assert_eq!(reason.as_deref(), Some("Auf dem Server beendet (--rescue-end)"));

    // Anmeldung mit abgelaufenem Einrichtungskonto: 403 wie bisher, Text nennt den neuen Befehl
    let (code, out) = run_cli(&env.db, &["--new-setup-account"]);
    assert_eq!(code, 0, "{out}");
    let pw = kv(&out, "SAM_SETUP_PASSWORD");
    db.execute("UPDATE setup_account SET expires_at = now() - interval '1 minute' WHERE id = 1", &[]).await.unwrap();
    let srv = env.start(json!({})).await;
    let mut c = srv.client();
    let r = c.login("einrichtung", &pw).await;
    assert_eq!(r.status, 403, "{}", r.text);
    assert_eq!(
        s(&r.json["error"]),
        "Das temporäre Einrichtungskonto ist abgelaufen. Ein neues Einmalkennwort vergibt die Serveradministration mit „sudo sam-admin --renew-setup-account“ (Windows: „Run-Bibliothek.ps1 -RenewSetupAccount“, siehe README)."
    );
    drop(c);
    drop(db);
    env.finish().await;
}
