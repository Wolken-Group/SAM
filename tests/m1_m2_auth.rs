//! Meilensteine 1 und 2: Gerüst (statische Dateien, Fehlerantworten, Sicherheitsheader, CLI) sowie Anmeldung und Rechte
//! (Einrichtungskonto, lokale Konten, Sitzungen, CSRF, Brute-Force-Schutz, Notfallzugang).

mod common;
use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn static_files_and_errors() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("static").await;
    let srv = env.start(json!({})).await;
    let mut c = srv.client();

    let r = c.get("/").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.headers["content-type"], "text/html; charset=utf-8");
    assert_eq!(r.headers["cache-control"], "no-cache");
    assert_eq!(r.headers["x-frame-options"], "DENY");
    assert_eq!(r.text.as_bytes(), std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/www/index.html")).unwrap().as_slice());
    let r = c.get("/APP.JS").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.headers["content-type"], "text/javascript; charset=utf-8");
    let r = c.get("/gibt-es-nicht.html").await;
    assert_eq!((r.status, r.text.as_str()), (404, "Nicht gefunden."));
    let r = c.post("/index.html", json!({})).await;
    assert_eq!((r.status, r.text.as_str()), (405, "Methode nicht erlaubt."));

    let r = c.get("/api/gibt-es-nicht").await;
    assert_eq!(r.status, 404);
    assert_eq!(r.json, json!({"error": "Nicht gefunden.", "code": ""}));
    assert_eq!(r.headers["cache-control"], "no-store");
    let r = c.get("/api/login").await;
    assert_eq!(r.status, 405);
    assert_eq!(r.json["error"], "Methode nicht erlaubt.");
    let r = c.get("/api/me").await;
    assert_eq!(r.status, 401);
    assert_eq!(r.json, json!({"error": "Bitte melden Sie sich an.", "code": "auth"}));
    let r = c.get("/api/branding").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json["product"], "S.A.M.");
    assert_eq!(r.json["logo"], false);
    let r = c.get("/api/ad/status").await;
    assert_eq!(r.status, 200);
    env.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_account_local_accounts_and_csrf() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("setup").await;
    let (code, out) = run_cli(&env.db, &["--new-setup-account"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(kv(&out, "SAM_SETUP_USER"), "einrichtung");
    let pw = kv(&out, "SAM_SETUP_PASSWORD");
    assert!(pw.len() >= 12);
    // zweiter Aufruf: keine Neuinstallation mehr → 3
    let (code, _) = run_cli(&env.db, &["--new-setup-account"]);
    assert_eq!(code, 3);

    let dbname = env.db.clone();
    let srv = env.start(json!({})).await;
    assert!(srv.log_text().contains("Das temporäre Einrichtungskonto „einrichtung“ ist offen."), "{}", srv.log_text());
    let mut c = srv.client();
    let r = c.login("einrichtung", "falsch").await;
    assert_eq!(r.status, 401, "{}", r.text);
    let r = c.login("Einrichtung", &pw).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["setup"]["mustChange"], true);
    assert!(r.headers.get_all("set-cookie").iter().any(|v| v.to_str().unwrap().contains("HttpOnly")));

    // Ohne CSRF-Token
    let saved = std::mem::take(&mut c.csrf);
    let r = c.post("/api/setup/password", json!({"current": pw, "password": "ein-neues-langes-Kennwort-123"})).await;
    assert_eq!((r.status, r.json["code"].as_str().unwrap()), (403, "csrf"));
    c.csrf = saved;
    // Solange das Kennwort nicht geändert ist, ist alles andere gesperrt
    let r = c.get("/api/admin/accounts").await;
    assert_eq!(r.status, 403, "{}", r.text);
    let r = c.post("/api/setup/password", json!({"current": pw, "password": "kurz"})).await;
    assert_eq!(r.status, 400);
    let r = c.post("/api/setup/password", json!({"current": pw, "password": "ein-neues-langes-Kennwort-123"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["setup"]["mustChange"], false);

    // Lokales Schulträger-Konto anlegen und damit anmelden
    let r = c.post("/api/admin/accounts", json!({"sam": "Admin.Lokal", "displayName": "Lokale Administration", "role": "admin", "password": "Sehr-Geheimes-Kennwort-42", "mustChange": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = c.get("/api/admin/accounts").await;
    assert_eq!(r.status, 200);
    let list = r.json["items"].as_array().cloned().unwrap_or_default();
    assert_eq!(r.json["summary"]["admins"], 1);
    assert!(list.iter().any(|a| a["sam"] == "admin.lokal"), "{}", r.text);
    let r = c.post("/api/logout", json!({})).await;
    assert_eq!(r.status, 200);
    let r = c.get("/api/me").await;
    assert_eq!(r.status, 401);

    let mut a = srv.client();
    let r = a.login("admin.lokal", "Sehr-Geheimes-Kennwort-42").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["role"], "admin");
    // Erste Anmeldung eines Schulträger-Administrators schließt das Einrichtungskonto
    let r = a.get("/api/setup").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let db = db_client(&dbname).await;
    let state: String = db.query_one("SELECT state FROM setup_account WHERE id = 1", &[]).await.unwrap().get(0);
    assert_eq!(state, "closed");
    let mut e = srv.client();
    let r = e.login("einrichtung", "ein-neues-langes-Kennwort-123").await;
    assert_eq!(r.status, 401);

    // Änderungsprotokoll
    let n: i64 = db.query_one("SELECT count(*) FROM audit_log WHERE action = 'setup.password'", &[]).await.unwrap().get(0);
    assert_eq!(n, 1);
    drop(e);
    env.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn brute_force_lock() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("brute").await;
    let srv = env.start(json!({"Server": {"LoginMaxFailuresUser": 3}})).await;
    let mut c = srv.client();
    for _ in 0..3 {
        let r = c.login("niemand", "falsch").await;
        assert_eq!(r.status, 401, "{}", r.text);
    }
    let r = c.login("niemand", "falsch").await;
    assert_eq!(r.status, 429, "{}", r.text);
    env.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rescue_cli_and_login() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("rescue").await;
    let (code, _) = run_cli(&env.db, &["--rescue-status"]);
    assert_eq!(code, 3);
    let (code, _) = run_cli(&env.db, &["--rescue-end"]);
    assert_eq!(code, 3);
    let (code, _) = run_cli(&env.db, &["--rescue-mode", "--rescue-end"]);
    assert_eq!(code, 1);
    let (code, out) = run_cli(&env.db, &["--rescue-mode", "--rescue-minutes", "30", "--rescue-allow-from", "lokal", "--rescue-reason", "Test"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(kv(&out, "SAM_RESCUE_USER"), "notfall");
    let code_s = kv(&out, "SAM_RESCUE_CODE");
    assert!(!code_s.is_empty());
    assert!(!kv(&out, "SAM_RESCUE_ALLOW").is_empty());
    let (code, _) = run_cli(&env.db, &["--rescue-status"]);
    assert_eq!(code, 0);

    let srv = env.start(json!({})).await;
    let mut c = srv.client();
    let r = c.get("/api/rescue/hint").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = c.login("notfall", &code_s).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["role"], "admin");
    assert!(r.json["rescue"].is_object(), "{}", r.text);
    let r = c.post("/api/rescue/end", json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let (code, _) = run_cli(&env.db, &["--rescue-status"]);
    assert_eq!(code, 3);
    env.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn self_test_cli() {
    if !db_available() {
        return;
    }
    let env = TestEnv::new("selftest").await;
    let (code, out) = run_cli(&env.db, &["--self-test"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("Selbsttest erfolgreich."));
    assert!(out.contains("Datenbank OK (Schema-Version 26, 0 Mandanten)"));
    env.finish().await;
}
