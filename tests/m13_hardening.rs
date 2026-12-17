//! Härtung (19.5.0): Anfragen fremder Websites, übergroße Kopfzeilen, Einstellungen, über die sich Zugangsdaten des Servers
//! abgreifen oder fremde Programme starten ließen, und das Umrechnen älterer Kennwort-Hashes.

mod common;
use common::*;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ADMIN_PW: &str = "Sehr-Geheimes-Kennwort-42";

async fn admin(env: &mut TestEnv) -> Client {
    let (code, out) = run_cli(&env.db, &["--new-setup-account"]);
    assert_eq!(code, 0, "{out}");
    let pw = kv(&out, "SAM_SETUP_PASSWORD");
    let srv = env.start(json!({})).await;
    let mut c = srv.client();
    assert_eq!(c.login("einrichtung", &pw).await.status, 200);
    let r = c.post("/api/setup/password", json!({"current": pw, "password": "ein-neues-langes-Kennwort-123"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = c.post("/api/admin/accounts", json!({"sam": "Admin.Lokal", "displayName": "Lokale Administration", "role": "admin", "password": ADMIN_PW, "mustChange": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let mut a = srv.client();
    let r = a.login("admin.lokal", ADMIN_PW).await;
    assert_eq!(r.status, 200, "{}", r.text);
    a
}

/// Anfrage mit der Kopfzeile Sec-Fetch-Site, wie sie ein Browser sendet
async fn fetch(c: &Client, method: &str, path: &str, site: &str, body: Value) -> (u16, Value) {
    let r = c
        .http
        .request(reqwest::Method::from_bytes(method.as_bytes()).unwrap(), format!("{}{}", c.base, path))
        .header("Content-Type", "application/json")
        .header("X-CSRF-Token", c.csrf.clone())
        .header("Sec-Fetch-Site", site)
        .body(body.to_string())
        .send()
        .await
        .expect("Anfrage");
    let status = r.status().as_u16();
    (status, r.json().await.unwrap_or(Value::Null))
}

#[tokio::test(flavor = "multi_thread")]
async fn cross_site_requests_are_rejected() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m13site").await;
    let a = admin(&mut env).await;

    // Anmeldung von einer fremden Seite aus (hat noch kein CSRF-Token): abgelehnt, bevor das Kennwort geprüft wird
    let anon = env.server.as_ref().unwrap().client();
    for site in ["cross-site", "same-site"] {
        let (status, j) = fetch(&anon, "POST", "/api/login", site, json!({"username": "admin.lokal", "password": ADMIN_PW})).await;
        assert_eq!((status, j["code"].as_str()), (403, Some("origin")), "{site}: {j}");
    }
    // angemeldet, gültiges Token, aber fremde Herkunft: abgelehnt
    let (status, j) = fetch(&a, "PUT", "/api/admin/settings", "cross-site", json!({"values": {"Server.Workers": 9}})).await;
    assert_eq!((status, j["code"].as_str()), (403, Some("origin")), "{j}");
    // die eigene Oberfläche und Adresszeile/Lesezeichen bleiben erlaubt; Lesen ist nie betroffen
    let (status, j) = fetch(&a, "PUT", "/api/admin/settings", "same-origin", json!({"values": {"Server.Workers": 9}})).await;
    assert_eq!(status, 200, "{j}");
    let (status, _) = fetch(&a, "GET", "/api/me", "cross-site", json!({})).await;
    assert_eq!(status, 200);
    let (status, j) = fetch(&anon, "POST", "/api/login", "none", json!({"username": "admin.lokal", "password": ADMIN_PW})).await;
    assert_eq!(status, 200, "{j}");
    env.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_cannot_leak_secrets_or_start_programs() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m13settings").await;
    let mut a = admin(&mut env).await;
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    for (values, part) in [
        (json!({"Mail.PasswordEnv": "BIBLIOTHEK_DB_PASSWORD"}), "anderen Zweck"),
        (json!({"Auth.Ad.BindPasswordEnv": "BIBLIOTHEK_GITHUB_TOKEN"}), "anderen Zweck"),
        (json!({"Library.Metadata.Images.Google.ApiKeyEnv": "BIBLIOTHEK_SMTP_PASSWORD"}), "anderen Zweck"),
        (json!({"Mail.PasswordEnv": "PATH"}), "BIBLIOTHEK_ oder SAM_"),
        (json!({"Backup.PgDumpPath": "//fremd/freigabe/pg_dump"}), "Netzwerkpfade"),
        (json!({"Backup.PgDumpPath": exe}), "pg_dump"),
        (json!({"Branding.LogoFile": "//fremd/freigabe/logo.png"}), "Netzwerkpfade"),
    ] {
        let r = a.put("/api/admin/settings", json!({"values": values})).await;
        assert_eq!(r.status, 400, "{values}: {}", r.text);
        assert!(r.json["error"].as_str().unwrap_or_default().contains(part), "{values}: {}", r.text);
    }
    // eine eigene Variable mit dem üblichen Vorsatz bleibt möglich
    let r = a.put("/api/admin/settings", json!({"values": {"Mail.PasswordEnv": "SAM_SMTP_KENNWORT"}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    env.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_headers_are_refused() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m13header").await;
    let port = env.start(json!({})).await.port;
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let req = format!("GET /api/branding HTTP/1.1\r\nHost: test\r\nX-Gross: {}\r\n\r\n", "a".repeat(100 * 1024));
    // der Server darf die Verbindung schließen, bevor alles gesendet ist
    let _ = s.write_all(req.as_bytes()).await;
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(10), s.read_to_end(&mut buf)).await;
    let head = String::from_utf8_lossy(&buf);
    assert!(head.starts_with("HTTP/1.1 431"), "Antwort: {:?}", head.lines().next());
    // übliche Anfragen bleiben unberührt
    let mut c = env.server.as_ref().unwrap().client();
    assert_eq!(c.get("/api/branding").await.status, 200);
    env.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn old_password_hash_is_upgraded_on_login() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m13hash").await;
    let _a = admin(&mut env).await;
    let db = db_client(&env.db).await;
    let old = sam::auth::setup::new_password_hash(ADMIN_PW, 310000);
    db.execute("UPDATE local_accounts SET password_hash = $1 WHERE sam = 'admin.lokal'", &[&old]).await.unwrap();
    let mut c = env.server.as_ref().unwrap().client();
    // falsches Kennwort: der Hash bleibt
    assert_eq!(c.login("admin.lokal", "falsches-Kennwort-0000").await.status, 401);
    let h: String = db.query_one("SELECT password_hash FROM local_accounts WHERE sam = 'admin.lokal'", &[]).await.unwrap().get(0);
    assert_eq!(h, old);
    // richtige Anmeldung: mit dem geprüften Kennwort auf die aktuelle Rundenzahl umgerechnet, weiterhin gültig
    assert_eq!(c.login("admin.lokal", ADMIN_PW).await.status, 200);
    let h: String = db.query_one("SELECT password_hash FROM local_accounts WHERE sam = 'admin.lokal'", &[]).await.unwrap().get(0);
    assert_eq!(sam::auth::setup::password_hash_iterations(&h), Some(sam::auth::setup::PBKDF2_ITERATIONS));
    assert!(sam::auth::setup::test_password_hash(ADMIN_PW, &h));
    let mut c2 = env.server.as_ref().unwrap().client();
    assert_eq!(c2.login("admin.lokal", ADMIN_PW).await.status, 200);
    env.finish().await;
}
