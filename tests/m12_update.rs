//! Updates aus einem GitHub-Repository: Prüfen und Vergleichen über die API, das einstellbare Repository, Anforderung der
//! Installation und der Updater `sam run-update` (Prüfsumme, Sicherung, Installation, Rückfall) – mit dem ZIP-Paket
//! (install.sh) und mit dem Debian-Paket (apt-get). GitHub wird durch einen kleinen Server ersetzt; die Pakete enthalten
//! Platzhalter, apt-get und dpkg sind durch Skripte ersetzt, die ein Paket nur in einen Testordner entpacken.
#![cfg(unix)]

mod common;
use common::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PW: &str = "Sehr-Geheimes-Kennwort-42";
const TOKEN: &str = "github_pat_test_0123456789";
const NEW: &str = "99.1.0";

struct Fake {
    /// Repository, das dieser Ersatz für GitHub kennt
    repo: String,
    /// Dateien der Releases (Paket und Prüfsummendatei): die Nummer des Anhangs ist die Stelle in der Liste + 1
    files: Vec<(String, Vec<u8>)>,
    /// Programmordner: /api/branding meldet die Version aus seiner Datei VERSION
    app: PathBuf,
    /// Anfragen an die Download-Adresse: war ein Authorization-Kopf dabei?
    blob_auth: Vec<bool>,
}

impl Fake {
    /// Datei eines Releases veröffentlichen (ersetzt eine gleichnamige) samt Prüfsummendatei
    fn publish(&mut self, name: &str, content: Vec<u8>, broken_sum: bool) {
        let sum = if broken_sum { "0".repeat(64) } else { hex::encode(Sha256::digest(&content)) };
        self.put(name, content);
        self.put(&format!("{name}.sha256"), format!("{sum}  {name}\n").into_bytes());
    }
    fn put(&mut self, name: &str, content: Vec<u8>) {
        match self.files.iter_mut().find(|(n, _)| n == name) {
            Some(f) => f.1 = content,
            None => self.files.push((name.to_string(), content)),
        }
    }
    fn remove_version(&mut self, version: &str) {
        // die Nummern der übrigen Anhänge sollen bleiben: Inhalt leeren und umbenennen statt entfernen
        for f in self.files.iter_mut().filter(|(n, _)| belongs_to(n, version)) {
            f.0 = format!("entfernt-{}", f.0);
        }
    }
    fn has_version(&self, version: &str) -> bool {
        self.files.iter().any(|(n, _)| belongs_to(n, version))
    }
}

/// Gehört die Datei zum Release dieser Version? (sam-<Version>-linux-<Arch>.zip, sam_<Version>_<Arch>.deb)
fn belongs_to(name: &str, version: &str) -> bool {
    name.starts_with(&format!("sam-{version}-")) || name.starts_with(&format!("sam_{version}_"))
}

async fn serve(l: tokio::net::TcpListener, state: Arc<Mutex<Fake>>, blob_port: u16) {
    loop {
        let Ok((mut s, _)) = l.accept().await else { return };
        let state = state.clone();
        tokio::spawn(async move {
            let mut buf = vec![0u8; 8192];
            let n = s.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
            let lower = req.to_ascii_lowercase();
            let authorized = lower.contains(&format!("authorization: bearer {}", TOKEN.to_ascii_lowercase()));
            let (status, extra, body) = respond(&path, authorized, lower.contains("authorization:"), &state, blob_port);
            let mut r = format!("HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
            r.extend(body);
            let _ = s.write_all(&r).await;
            let _ = s.shutdown().await;
        });
    }
}

fn release(f: &Fake, version: &str, notes: &str) -> Value {
    let assets: Vec<Value> = f.files.iter().enumerate().filter(|(_, (n, _))| belongs_to(n, version)).map(|(i, (n, _))| json!({"id": i + 1, "name": n})).collect();
    json!({"tag_name": format!("v{version}"), "name": format!("S.A.M. {version}"), "body": notes, "draft": false, "prerelease": false, "published_at": "2030-01-02T03:04:05Z", "assets": assets})
}

fn respond(path: &str, authorized: bool, any_auth: bool, state: &Arc<Mutex<Fake>>, blob_port: u16) -> (&'static str, String, Vec<u8>) {
    let ok = |v: Value| ("200 OK", "Content-Type: application/json\r\n".to_string(), v.to_string().into_bytes());
    let not_found = || ("404 Not Found", String::new(), b"{}".to_vec());
    let mut f = state.lock().unwrap();
    if path == "/api/branding" {
        let v = std::fs::read_to_string(f.app.join("VERSION")).unwrap_or_default();
        return ok(json!({"version": v.trim()}));
    }
    if let Some(id) = path.strip_prefix("/blob/") {
        f.blob_auth.push(any_auth);
        let body = id.parse::<usize>().ok().and_then(|i| f.files.get(i.wrapping_sub(1))).map(|x| x.1.clone());
        return match body {
            Some(b) => ("200 OK", String::new(), b),
            None => not_found(),
        };
    }
    if !authorized {
        return ("401 Unauthorized", String::new(), b"{}".to_vec());
    }
    let Some(rest) = path.strip_prefix(&format!("/repos/{}", f.repo)) else { return not_found() };
    if rest.starts_with("/releases?") {
        let mut draft = release(&f, "100.0.0", "Entwurf");
        draft["draft"] = json!(true);
        return ok(json!([draft, release(&f, NEW, "## Neu\n- Alles besser"), release(&f, "99.0.0", "Zwischenstand"), release(&f, "0.9.0", "alt")]));
    }
    if let Some(version) = rest.strip_prefix("/releases/tags/v") {
        return if f.has_version(version) { ok(release(&f, version, "## Neu")) } else { not_found() };
    }
    if rest.starts_with("/compare/") {
        return ok(json!({"total_commits": 2, "commits": [
            {"sha": "1111111111111111111111111111111111111111", "commit": {"message": "Erste Änderung\n\nDetails", "author": {"name": "A", "date": "2030-01-01T00:00:00Z"}}},
            {"sha": "2222222222222222222222222222222222222222", "commit": {"message": "Zweite Änderung", "author": {"name": "B", "date": "2030-01-02T00:00:00Z"}}}],
            "files": [{"filename": "src/main.rs", "status": "modified", "additions": 3, "deletions": 1}]}));
    }
    if let Some(id) = rest.strip_prefix("/releases/assets/") {
        // wie GitHub: Umleitung auf eine andere Adresse
        return ("302 Found", format!("Location: http://127.0.0.1:{blob_port}/blob/{id}\r\n"), Vec::new());
    }
    not_found()
}

/// (API-Port, Zustand)
async fn fake_github(repo: &str) -> (u16, Arc<Mutex<Fake>>) {
    let state = Arc::new(Mutex::new(Fake { repo: repo.to_string(), files: Vec::new(), app: PathBuf::new(), blob_auth: Vec::new() }));
    let blob = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let blob_port = blob.local_addr().unwrap().port();
    let api = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = api.local_addr().unwrap().port();
    tokio::spawn(serve(blob, state.clone(), blob_port));
    tokio::spawn(serve(api, state.clone(), blob_port));
    (port, state)
}

/// Namen der Pakete, wie der Server sie erwartet
fn zip_name(version: &str) -> String {
    format!("sam-{version}-linux-{}.zip", std::env::consts::ARCH)
}

fn deb_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    }
}

fn deb_name(version: &str) -> String {
    format!("sam_{version}_{}.deb", deb_arch())
}

struct Dirs {
    base: PathBuf,
}

impl Dirs {
    fn new(tag: &str) -> Dirs {
        let base = std::env::temp_dir().join(format!("sam-update-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for d in ["update", "state/update", "units"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        Dirs { base }
    }
    fn p(&self, rel: &str) -> PathBuf {
        self.base.join(rel)
    }
    /// Umgebung für Server und Updater. `repo`: Wert von BIBLIOTHEK_UPDATE_REPO (None = nicht gesetzt, das Repository
    /// kommt dann aus den Einstellungen); `method`: zip oder deb.
    fn envs(&self, api: u16, repo: Option<&str>, method: &str) -> Vec<(&'static str, String)> {
        let s = |p: &str| self.p(p).to_string_lossy().into_owned();
        vec![
            ("BIBLIOTHEK_UPDATE_API", format!("http://127.0.0.1:{api}")),
            ("BIBLIOTHEK_UPDATE_REPO", repo.unwrap_or("").to_string()),
            ("BIBLIOTHEK_GITHUB_TOKEN", String::new()),
            ("SAM_UPDATE_METHOD", method.to_string()),
            ("SAM_UPDATE_DIR", s("update")),
            ("SAM_UPDATE_REQUEST_DIR", s("state/update")),
            ("SAM_UPDATE_UNIT_DIR", s("units")),
            ("SAM_UPDATE_ADMIN_CMD", s("local-sbin/sam-admin")),
            ("SAM_UPDATE_SYSTEMCTL", "true".to_string()),
            ("SAM_UPDATE_HEALTH_SECONDS", "3".to_string()),
        ]
    }
}

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// Einrichtungskonto → lokales Schulträger-Konto → angemeldeter Client
async fn admin(env: &mut TestEnv, envs: &[(&str, String)]) -> Client {
    let (code, out) = run_cli(&env.db, &["--new-setup-account"]);
    assert_eq!(code, 0, "{out}");
    let pw = kv(&out, "SAM_SETUP_PASSWORD");
    let srv = env.start_with_env(json!({}), envs).await;
    let mut c = srv.client();
    assert_eq!(c.login("einrichtung", &pw).await.status, 200);
    assert_eq!(c.post("/api/setup/password", json!({"current": pw, "password": "ein-neues-langes-Kennwort-123"})).await.status, 200);
    let r = c.post("/api/admin/accounts", json!({"sam": "Admin.Lokal", "displayName": "Admin", "role": "admin", "password": PW, "mustChange": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let mut a = srv.client();
    assert_eq!(a.login("admin.lokal", PW).await.status, 200);
    a
}

/// Feld der Einstellungsseite „Updates“
fn update_field(r: &Resp, path: &str) -> Value {
    r.json["sections"][0]["fields"].as_array().unwrap().iter().find(|f| f["path"] == path).cloned().unwrap_or(Value::Null)
}

#[tokio::test]
async fn check_compare_and_request() {
    if !db_available() {
        return;
    }
    let (api, state) = fake_github("acme/sam").await;
    {
        // ein Release enthält beide Pakete: das Debian-Paket und (für ältere Installationen) das ZIP-Paket
        let mut f = state.lock().unwrap();
        f.publish(&zip_name(NEW), b"zip".to_vec(), false);
        f.publish(&deb_name(NEW), b"deb".to_vec(), false);
    }
    let dirs = Dirs::new("api");
    let mut env = TestEnv::new("updapi").await;
    let mut a = admin(&mut env, &dirs.envs(api, Some("acme/sam"), "")).await;
    let srv = env.server.as_ref().unwrap();
    // ohne Anmeldung kein Zugriff
    assert_eq!(srv.client().get("/api/admin/update").await.status, 401);

    let r = a.get("/api/admin/update").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["repository"], "acme/sam");
    assert_eq!(r.json["repositorySource"], "env");
    assert_eq!(r.json["tokenSet"], false);
    assert_eq!(r.json["installReady"], false);
    // ohne Schlüssel lehnt der Server ab, die Meldung steht im Ergebnis
    let r = a.post("/api/admin/update/check", json!({})).await;
    assert_eq!(r.json["check"]["ok"], false, "{}", r.text);
    assert!(r.json["check"]["error"].as_str().unwrap().contains("abgelehnt"), "{}", r.text);

    // Einstellungen der Seite „Updates“
    let r = a.get("/api/admin/settings?page=update").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["sections"].as_array().unwrap().len(), 1);
    // Die Umgebungsdatei legt das Repository fest: Die Oberfläche zeigt es, kann es aber nicht ändern
    let field = update_field(&r, "Update.Repository");
    assert_eq!(field["value"], "acme/sam", "{field}");
    assert_eq!(field["readonly"], true, "{field}");
    for body in [json!({"values": {"Update.Repository": "boese/sam"}}), json!({"reset": ["Update.Repository"]})] {
        let r = a.method("PUT", "/api/admin/settings", body).await;
        assert_eq!(r.status, 400, "{}", r.text);
        assert!(r.text.contains("Umgebungsdatei"), "{}", r.text);
    }
    assert_eq!(a.get("/api/admin/update").await.json["repository"], "acme/sam");

    let r = a.method("PUT", "/api/admin/settings", json!({"values": {"Update.Token": TOKEN, "Update.AutoCheck": false}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.get("/api/admin/settings?page=update").await;
    assert!(!r.text.contains(TOKEN), "Der Schlüssel darf nie ausgeliefert werden");

    let r = a.post("/api/admin/update/check", json!({})).await;
    let check = &r.json["check"];
    assert_eq!(check["ok"], true, "{}", r.text);
    assert_eq!(check["repository"], "acme/sam");
    assert_eq!(check["latest"]["version"], NEW);
    assert_eq!(check["latest"]["hasPackage"], true);
    let package = check["latest"]["package"].as_str().unwrap();
    assert!(package == zip_name(NEW) || package == deb_name(NEW), "{package}");
    assert_eq!(package.ends_with(".deb"), r.json["packageKind"] == "deb", "{}", r.text);
    let versions: Vec<&str> = check["releases"].as_array().unwrap().iter().map(|x| x["version"].as_str().unwrap()).collect();
    assert_eq!(versions, [NEW, "99.0.0"], "ohne Entwürfe und ältere Versionen");
    assert_eq!(check["compare"]["totalCommits"], 2);
    assert_eq!(check["compare"]["commits"][0]["subject"], "Zweite Änderung");
    assert_eq!(check["compare"]["files"][0]["name"], "src/main.rs");
    assert!(!r.text.contains(TOKEN));

    // Installation: erst mit eingerichtetem Update-Dienst
    let r = a.post("/api/admin/update/install", json!({"version": NEW})).await;
    assert_eq!(r.status, 409, "{}", r.text);
    std::fs::write(dirs.p("update/ready"), "").unwrap();
    let r = a.post("/api/admin/update/install", json!({"version": "99.0.0"})).await;
    assert_eq!(r.status, 409, "nur die neueste Version: {}", r.text);
    let r = a.post("/api/admin/update/install", json!({"version": NEW})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let req: Value = serde_json::from_slice(&std::fs::read(dirs.p("state/update/request.json")).unwrap()).unwrap();
    assert_eq!(req["tag"], format!("v{NEW}"));
    assert_eq!(req["requestedBy"], "admin.lokal");
    let r = a.post("/api/admin/update/install", json!({"version": NEW})).await;
    assert_eq!(r.status, 409, "{}", r.text);
    let db = db_client(&env.db).await;
    let n: i64 = db.query_one("SELECT count(*) FROM audit_log WHERE action = 'update.install'", &[]).await.unwrap().get(0);
    assert_eq!(n, 1);
    env.finish().await;
}

/// Das Repository lässt sich in der Oberfläche ändern (solange die Umgebungsdatei es nicht festlegt); der Updater, der
/// als root läuft, nimmt dieselbe Einstellung und denselben Schlüssel aus der Datenbank.
#[tokio::test]
async fn repository_from_settings() {
    if !db_available() {
        return;
    }
    let (api, state) = fake_github("schule/sam-fork").await;
    let dirs = Dirs::new("repo");
    let mut env = TestEnv::new("updrepo").await;
    let mut a = admin(&mut env, &dirs.envs(api, None, "zip")).await;

    // Voreinstellung
    let r = a.get("/api/admin/update").await;
    assert_eq!(r.json["repository"], "Wolken-Group/SAM", "{}", r.text);
    assert_eq!(r.json["repositorySource"], "standard");
    let r = a.get("/api/admin/settings?page=update").await;
    let field = update_field(&r, "Update.Repository");
    assert_eq!((field["value"].as_str(), field["readonly"].as_bool(), field["source"].as_str()), (Some("Wolken-Group/SAM"), Some(false), Some("standard")), "{field}");
    let r = a.method("PUT", "/api/admin/settings", json!({"values": {"Update.Token": TOKEN}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    // das voreingestellte Repository kennt dieser Server nicht
    let r = a.post("/api/admin/update/check", json!({})).await;
    assert_eq!(r.json["check"]["ok"], false, "{}", r.text);
    assert!(r.json["check"]["error"].as_str().unwrap().contains("Wolken-Group/SAM"), "{}", r.text);

    // nur „Besitzer/Name“ (oder die Adresse bei GitHub) wird angenommen
    for bad in ["", "sam", "a/b/c", "../../etc/passwd", "https://example.org/schule/sam", "schule/sam fork", "schule/sam?x=1"] {
        let r = a.method("PUT", "/api/admin/settings", json!({"values": {"Update.Repository": bad}})).await;
        assert_eq!(r.status, 400, "{bad}: {}", r.text);
    }
    assert_eq!(a.get("/api/admin/update").await.json["repository"], "Wolken-Group/SAM");

    let r = a.method("PUT", "/api/admin/settings", json!({"values": {"Update.Repository": " https://github.com/schule/sam-fork.git "}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.get("/api/admin/update").await;
    assert_eq!(r.json["repository"], "schule/sam-fork", "{}", r.text);
    assert_eq!(r.json["repositorySource"], "ui");
    assert!(r.json["check"].is_null(), "das Ergebnis der alten Quelle gilt nicht mehr: {}", r.text);
    let field = update_field(&a.get("/api/admin/settings?page=update").await, "Update.Repository");
    assert_eq!((field["value"].as_str(), field["source"].as_str()), (Some("schule/sam-fork"), Some("ui")), "{field}");
    // die Änderung steht mit altem und neuem Wert im Protokoll
    let db = db_client(&env.db).await;
    let row = db.query_one("SELECT actor, target, details::text FROM audit_log WHERE action = 'update.repository' ORDER BY id LIMIT 1", &[]).await.unwrap();
    let detail: Value = serde_json::from_str(&row.get::<_, String>(2)).unwrap();
    assert_eq!((row.get::<_, String>(0).as_str(), row.get::<_, String>(1).as_str()), ("admin.lokal", "schule/sam-fork"));
    assert_eq!(detail, json!({"from": "Wolken-Group/SAM", "to": "schule/sam-fork"}));

    state.lock().unwrap().publish(&zip_name(NEW), package(GOOD_INSTALL), false);
    let r = a.post("/api/admin/update/check", json!({})).await;
    let check = &r.json["check"];
    assert_eq!(check["ok"], true, "{}", r.text);
    assert_eq!(check["repository"], "schule/sam-fork");
    assert_eq!(check["latest"]["version"], NEW);
    assert_eq!(check["latest"]["package"], zip_name(NEW));
    assert_eq!(check["latest"]["hasPackage"], true);

    // Der Updater (eigener Prozess, als root gedacht) liest Repository und Schlüssel aus der Datenbank. Die neue Version
    // prüft er unter Server.Prefix: dort antwortet der Ersatz-Server (der laufende Server liest den Wert erst beim Start).
    db.execute(
        "INSERT INTO app_settings (key, value, updated_by) VALUES ('Server.Prefix', $1::text::jsonb, 'test') ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
        &[&json!([format!("http://127.0.0.1:{api}/")]).to_string()],
    )
    .await
    .unwrap();
    let app = app_dir(&dirs.p("app"));
    state.lock().unwrap().app = app.clone();
    let envs = dirs.envs(api, None, "zip");
    let (code, st) = run_updater(&env.db, &dirs, &app, &envs, &format!("v{NEW}")).await;
    assert_eq!((code, st["state"].as_str()), (0, Some("ok")), "{st}\n{}", std::fs::read_to_string(dirs.p("update/update.log")).unwrap_or_default());
    assert_eq!(st["repository"], "schule/sam-fork");
    assert_eq!(std::fs::read_to_string(app.join("VERSION")).unwrap(), NEW);
    assert!(std::fs::read_to_string(dirs.p("update/update.log")).unwrap().contains("Quelle: GitHub-Repository schule/sam-fork"));

    // Zurücksetzen: wieder die Voreinstellung
    let r = a.method("PUT", "/api/admin/settings", json!({"reset": ["Update.Repository"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.get("/api/admin/update").await;
    assert_eq!((r.json["repository"].as_str(), r.json["repositorySource"].as_str()), (Some("Wolken-Group/SAM"), Some("standard")), "{}", r.text);
    let n: i64 = db.query_one("SELECT count(*) FROM audit_log WHERE action = 'update.repository'", &[]).await.unwrap().get(0);
    assert_eq!(n, 2);
    env.finish().await;
}

const GOOD_INSTALL: &str = "#!/usr/bin/env bash\nset -e\n[ \"$1\" = --update ]\ncp VERSION \"$TEST_APP/VERSION\"\ncp www/index.html \"$TEST_APP/www/index.html\"\ncp bin/sam \"$TEST_APP/bin/sam\"\necho installiert\n";

/// ZIP-Paket mit Platzhaltern; `install` ist der Inhalt von install.sh
fn package(install: &str) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default();
    let bin = format!("#!/bin/sh\necho sam {NEW}\n");
    for (name, content) in [("install.sh", install), ("bin/sam", bin.as_str()), ("www/index.html", "neu"), ("db/schema.sql", ""), ("config/sam.service", ""), ("VERSION", NEW)] {
        z.start_file(name, opt).unwrap();
        z.write_all(content.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// Programmordner einer Installation mit install.sh (Version 19.0.0)
fn app_dir(app: &Path) -> PathBuf {
    let _ = std::fs::remove_dir_all(app);
    for d in ["bin", "www", "db", "config"] {
        std::fs::create_dir_all(app.join(d)).unwrap();
    }
    for (f, c) in [("VERSION", "19.0.0"), ("www/index.html", "alt"), ("bin/sam", "altes Programm"), ("db/schema.sql", ""), ("config/sam.service", "")] {
        std::fs::write(app.join(f), c).unwrap();
    }
    app.to_path_buf()
}

async fn run_updater(db: &str, dirs: &Dirs, app: &Path, envs: &[(&'static str, String)], tag: &str) -> (i32, Value) {
    std::fs::write(dirs.p("state/update/request.json"), json!({"tag": tag, "requestedBy": "admin.lokal"}).to_string()).unwrap();
    // asynchron: der Ersatz-Server läuft in derselben Laufzeit
    let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_sam"))
        .arg("run-update")
        .env("BIBLIOTHEK_DB_NAME", db)
        .env("SAM_ROOT", app)
        .env("TEST_APP", app)
        .env("TEST_BASE", &dirs.base)
        .env_remove("BIBLIOTHEK_LOGFILE")
        .envs(envs.iter().cloned())
        .output()
        .await
        .expect("sam run-update");
    assert!(!dirs.p("state/update/request.json").exists(), "Anforderung muss entfernt sein");
    let status = std::fs::read(dirs.p("update/status.json")).map(|b| serde_json::from_slice(&b).unwrap()).unwrap_or(Value::Null);
    (out.status.code().unwrap_or(-1), status)
}

/// Umgebung mit dem Zugriffsschlüssel aus der Umgebungsdatei (statt aus der Datenbank)
fn with_token(mut envs: Vec<(&'static str, String)>) -> Vec<(&'static str, String)> {
    envs.retain(|(k, _)| *k != "BIBLIOTHEK_GITHUB_TOKEN");
    envs.push(("BIBLIOTHEK_GITHUB_TOKEN", TOKEN.to_string()));
    envs
}

#[tokio::test]
async fn updater_installs_and_rolls_back() {
    if !db_available() {
        return;
    }
    let (api, state) = fake_github("acme/sam").await;
    let dirs = Dirs::new("run");
    let env = TestEnv::new("updrun").await;
    let db = db_client(&env.db).await;
    // Der Updater prüft die neue Version unter Server.Prefix: dort antwortet der Ersatz-Server
    db.execute("INSERT INTO app_settings (key, value, updated_by) VALUES ('Server.Prefix', $1::text::jsonb, 'test')", &[&json!([format!("http://127.0.0.1:{api}/")]).to_string()]).await.unwrap();
    let publish = |install: &str, broken_sum: bool| {
        let mut f = state.lock().unwrap();
        f.publish(&zip_name(NEW), package(install), broken_sum);
        f.app = dirs.p("app");
    };
    let failing = format!("{GOOD_INSTALL}echo kaputt >&2\nexit 1\n");
    let tag = format!("v{NEW}");
    let read = |app: &Path, f: &str| std::fs::read_to_string(app.join(f)).unwrap();
    let envs = with_token(dirs.envs(api, Some("acme/sam"), "zip"));

    // falsche Prüfsumme: nichts geändert
    let app = app_dir(&dirs.p("app"));
    publish(GOOD_INSTALL, true);
    let (code, st) = run_updater(&env.db, &dirs, &app, &envs, &tag).await;
    assert_eq!((code, st["state"].as_str()), (1, Some("failed")), "{st}");
    assert!(st["message"].as_str().unwrap().contains("Prüfsumme"), "{st}");
    assert_eq!(read(&app, "VERSION"), "19.0.0");

    // install.sh scheitert nach halber Arbeit: alter Stand zurück
    publish(&failing, false);
    let (code, st) = run_updater(&env.db, &dirs, &app, &envs, &tag).await;
    assert_eq!((code, st["state"].as_str()), (1, Some("rolledback")), "{st}");
    assert_eq!(read(&app, "VERSION"), "19.0.0");
    assert_eq!(read(&app, "www/index.html"), "alt");
    assert_eq!(read(&app, "bin/sam"), "altes Programm");
    assert!(std::fs::read_to_string(dirs.p("update/update.log")).unwrap().contains("kaputt"));

    // Erfolg
    publish(GOOD_INSTALL, false);
    let (code, st) = run_updater(&env.db, &dirs, &app, &envs, &tag).await;
    assert_eq!((code, st["state"].as_str()), (0, Some("ok")), "{st}\n{}", std::fs::read_to_string(dirs.p("update/update.log")).unwrap_or_default());
    assert_eq!(st["repository"], "acme/sam");
    assert_eq!(read(&app, "VERSION"), NEW);
    let dumps = std::fs::read_dir(dirs.p("update/backups")).unwrap().count();
    assert_eq!(dumps, 2, "je Installationsversuch eine Sicherung");

    // dieselbe oder eine ältere Version wird nicht installiert, ebenso wenig ein unsinniger Tag
    for bad in [tag.as_str(), "v1.0.0", "../../etc"] {
        let (code, st) = run_updater(&env.db, &dirs, &app, &envs, bad).await;
        assert_eq!((code, st["state"].as_str()), (1, Some("failed")), "{bad}: {st}");
    }

    // Der Schlüssel geht nicht an die Download-Adresse
    {
        let f = state.lock().unwrap();
        assert!(!f.blob_auth.is_empty() && f.blob_auth.iter().all(|a| !a), "{:?}", f.blob_auth);
    }
    let n: i64 = db.query_one("SELECT count(*) FROM audit_log WHERE action = 'update.installed'", &[]).await.unwrap().get(0);
    assert_eq!(n, 1);
    env.finish().await;
}

// ---------------------------------------------------------------------------
// Debian-Paket
// ---------------------------------------------------------------------------
fn have_dpkg_deb() -> bool {
    std::process::Command::new("dpkg-deb").arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
}

/// Kleines Debian-Paket mit Platzhaltern unter opt/sam (gebaut mit dpkg-deb)
fn build_deb(dir: &Path, package: &str, version: &str) -> Vec<u8> {
    let root = dir.join(format!("deb-{package}-{version}"));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["DEBIAN", "opt/sam/www", "opt/sam/bin"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::set_permissions(root.join("DEBIAN"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let control = format!("Package: {package}\nVersion: {version}\nArchitecture: {}\nMaintainer: Test <test@localhost>\nDescription: Test\n", deb_arch());
    for (f, c) in [("DEBIAN/control", control.as_str()), ("opt/sam/VERSION", version), ("opt/sam/www/index.html", "aus dem Paket"), ("opt/sam/bin/sam", "Programm aus dem Paket")] {
        std::fs::write(root.join(f), c).unwrap();
    }
    let out = dir.join(format!("{package}-{version}.deb"));
    let built = std::process::Command::new("dpkg-deb").args(["--build", "--root-owner-group"]).arg(&root).arg(&out).output().expect("dpkg-deb --build");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    std::fs::read(&out).unwrap()
}

fn script(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Ersatz für apt-get, dpkg und dpkg-query: „installiert“ wird in $TEST_BASE/root, der Zustand des Pakets steht in
/// $TEST_BASE/dpkg-state (Kürzel wie bei dpkg-query). Gibt es $TEST_BASE/fail-<Version>, scheitert die Einrichtung dieser
/// Version, nachdem ihre Dateien schon entpackt sind (wie ein Fehler im postinst). Wie das echte Paket ersetzt die
/// Installation die Einheiten und den Befehl sam-admin einer Installation mit install.sh.
const FAKE_INSTALL: &str = r#"#!/usr/bin/env bash
set -eu
deb="${*: -1}"
echo "$(basename "$0") $* ROLLBACK=${SAM_UPDATE_ROLLBACK:-}" | sed "s|$TEST_BASE/||g" >> "$TEST_BASE/calls.log"
version="$(dpkg-deb --field "$deb" Version)"
dpkg-deb --extract "$deb" "$TEST_BASE/root"
rm -f "$TEST_BASE/units/sam.service" "$TEST_BASE/units/sam-update.service" "$TEST_BASE/units/sam-update.path" "$TEST_BASE/local-sbin/sam-admin"
if [ -e "$TEST_BASE/fail-$version" ]; then
  echo "iF" > "$TEST_BASE/dpkg-state"
  echo "postinst kaputt ($version)" >&2
  exit 100
fi
echo "ii" > "$TEST_BASE/dpkg-state"
echo "eingerichtet: $version"
"#;

const FAKE_DPKG: &str = r#"#!/usr/bin/env bash
set -eu
echo "dpkg $* ROLLBACK=${SAM_UPDATE_ROLLBACK:-}" | sed "s|$TEST_BASE/||g" >> "$TEST_BASE/calls.log"
case "$1" in
  --purge)
    [ "${SAM_UPDATE_ROLLBACK:-}" = 1 ] || { echo "ohne SAM_UPDATE_ROLLBACK würde das Paket Einstellungen löschen" >&2; exit 1; }
    rm -rf "${TEST_BASE:?}/root/opt/sam"
    rm -f "$TEST_BASE/dpkg-state"
    ;;
  *) echo "unerwarteter Aufruf: dpkg $*" >&2; exit 2 ;;
esac
"#;

const FAKE_DPKG_QUERY: &str = r#"#!/usr/bin/env bash
[ -f "$TEST_BASE/dpkg-state" ] || { echo "dpkg-query: no packages found matching sam" >&2; exit 1; }
printf '%s ' "$(cat "$TEST_BASE/dpkg-state")"
"#;

/// Updates mit dem Debian-Paket: Umstellung einer Installation mit install.sh (samt Rückfall auf den aufgehobenen Stand),
/// danach Paket über Paket (Rückfall durch das Paket der vorherigen Version).
#[tokio::test]
async fn updater_installs_debian_package() {
    if !db_available() {
        return;
    }
    if !have_dpkg_deb() {
        eprintln!("dpkg-deb fehlt – Test des Debian-Pakets übersprungen.");
        return;
    }
    const NEXT: &str = "99.2.0";
    const LAST: &str = "99.3.0";
    let (api, state) = fake_github("acme/sam").await;
    let dirs = Dirs::new("deb");
    let env = TestEnv::new("upddeb").await;
    let db = db_client(&env.db).await;
    db.execute("INSERT INTO app_settings (key, value, updated_by) VALUES ('Server.Prefix', $1::text::jsonb, 'test')", &[&json!([format!("http://127.0.0.1:{api}/")]).to_string()]).await.unwrap();

    script(&dirs.p("tools/apt-get"), FAKE_INSTALL);
    script(&dirs.p("tools/dpkg"), FAKE_DPKG);
    script(&dirs.p("tools/dpkg-query"), FAKE_DPKG_QUERY);
    let mut envs = with_token(dirs.envs(api, Some("acme/sam"), "deb"));
    for (k, tool) in [("SAM_UPDATE_APT", "apt-get"), ("SAM_UPDATE_DPKG", "dpkg"), ("SAM_UPDATE_DPKG_QUERY", "dpkg-query")] {
        envs.push((k, dirs.p(&format!("tools/{tool}")).to_string_lossy().into_owned()));
    }
    let publish = |name: &str, package: &str, version: &str, broken_sum: bool| {
        let deb = build_deb(&dirs.p("build"), package, version);
        state.lock().unwrap().publish(name, deb, broken_sum);
    };
    let log = || std::fs::read_to_string(dirs.p("update/update.log")).unwrap_or_default();
    let calls = || std::fs::read_to_string(dirs.p("calls.log")).unwrap_or_default().lines().map(str::to_string).collect::<Vec<_>>();
    let clear_calls = || {
        let _ = std::fs::remove_file(dirs.p("calls.log"));
    };
    let read = |app: &Path, f: &str| std::fs::read_to_string(app.join(f)).unwrap_or_default();
    let packages = || {
        let mut l: Vec<String> = std::fs::read_dir(dirs.p("update/packages")).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        l.sort();
        l
    };

    // Installation mit install.sh: Programmordner, Einheiten unter /etc/systemd/system, /usr/local/sbin/sam-admin
    let app = app_dir(&dirs.p("root/opt/sam"));
    state.lock().unwrap().app = app.clone();
    let legacy = [("units/sam.service", "alte Einheit"), ("units/sam-update.service", "alter Updater"), ("units/sam-update.path", "alter Wächter"), ("local-sbin/sam-admin", "altes sam-admin")];
    for (f, c) in legacy {
        script(&dirs.p(f), c);
    }
    let tag = format!("v{NEW}");

    // falsche Prüfsumme, falsches Paket, falsche Version: nichts geändert, apt-get nie aufgerufen
    publish(&deb_name(NEW), "sam", NEW, true);
    let (code, st) = run_updater(&env.db, &dirs, &app, &envs, &tag).await;
    assert_eq!((code, st["state"].as_str()), (1, Some("failed")), "{st}");
    assert!(st["message"].as_str().unwrap().contains("Prüfsumme"), "{st}");
    publish(&deb_name(NEW), "etwas-anderes", NEW, false);
    let (code, st) = run_updater(&env.db, &dirs, &app, &envs, &tag).await;
    assert_eq!((code, st["state"].as_str()), (1, Some("failed")), "{st}");
    assert!(st["message"].as_str().unwrap().contains("etwas-anderes"), "{st}");
    publish(&deb_name(NEW), "sam", "98.0.0", false);
    let (code, st) = run_updater(&env.db, &dirs, &app, &envs, &tag).await;
    assert_eq!((code, st["state"].as_str()), (1, Some("failed")), "{st}");
    assert!(st["message"].as_str().unwrap().contains("98.0.0"), "{st}");
    assert!(calls().is_empty(), "{:?}", calls());
    assert_eq!(read(&app, "VERSION"), "19.0.0");

    // Umstellung scheitert bei der Einrichtung: Paket bei dpkg austragen, aufgehobenen Stand zurückspielen
    publish(&deb_name(NEW), "sam", NEW, false);
    std::fs::write(dirs.p(&format!("fail-{NEW}")), "").unwrap();
    let (code, st) = run_updater(&env.db, &dirs, &app, &envs, &tag).await;
    assert_eq!((code, st["state"].as_str()), (1, Some("rolledback")), "{st}\n{}", log());
    assert_eq!(calls().len(), 2, "{:?}", calls());
    assert!(calls()[0].starts_with("apt-get install ") && calls()[0].contains(&format!("update/work/{}", deb_name(NEW))), "{:?}", calls());
    assert!(calls()[0].contains("--no-install-recommends"), "keine zusätzlichen Pakete: {:?}", calls());
    assert_eq!(calls()[1], "dpkg --purge --force-remove-reinstreq sam ROLLBACK=1");
    assert!(!dirs.p("dpkg-state").exists());
    assert_eq!((read(&app, "VERSION").as_str(), read(&app, "www/index.html").as_str(), read(&app, "bin/sam").as_str()), ("19.0.0", "alt", "altes Programm"));
    for (f, c) in legacy {
        assert_eq!(std::fs::read_to_string(dirs.p(f)).unwrap_or_default(), c, "{f} muss wieder da sein");
    }
    assert_eq!(std::fs::metadata(dirs.p("local-sbin/sam-admin")).unwrap().permissions().mode() & 0o111, 0o111, "sam-admin bleibt ausführbar");
    assert!(log().contains("postinst kaputt"), "{}", log());
    assert!(packages().is_empty(), "{:?}", packages());

    // Umstellung gelingt: Das Paket ist installiert und wird für den nächsten Rückfall aufgehoben
    std::fs::remove_file(dirs.p(&format!("fail-{NEW}"))).unwrap();
    clear_calls();
    let (code, st) = run_updater(&env.db, &dirs, &app, &envs, &tag).await;
    assert_eq!((code, st["state"].as_str()), (0, Some("ok")), "{st}\n{}", log());
    assert_eq!((read(&app, "VERSION").as_str(), read(&app, "www/index.html").as_str()), (NEW, "aus dem Paket"));
    assert_eq!(calls().len(), 1, "{:?}", calls());
    assert_eq!(packages(), [deb_name(NEW)]);
    assert!(!dirs.p("update/previous").exists() && !dirs.p("update/work").exists());
    assert!(!dirs.p("units/sam.service").exists(), "die Einheiten bringt jetzt das Paket mit");
    assert!(log().contains("wird jetzt auf das Paket sam umgestellt"), "{}", log());

    // Paket über Paket, Einrichtung scheitert: Das aufgehobene Paket der vorherigen Version wird wieder installiert
    publish(&deb_name(NEXT), "sam", NEXT, false);
    std::fs::write(dirs.p(&format!("fail-{NEXT}")), "").unwrap();
    clear_calls();
    let (code, st) = run_updater(&env.db, &dirs, &app, &envs, &format!("v{NEXT}")).await;
    assert_eq!((code, st["state"].as_str()), (1, Some("rolledback")), "{st}\n{}", log());
    assert_eq!(calls().len(), 2, "{:?}", calls());
    assert!(calls()[0].contains(&format!("update/work/{}", deb_name(NEXT))) && calls()[1].contains(&format!("update/packages/{}", deb_name(NEW))), "{:?}", calls());
    assert!(calls()[1].starts_with("apt-get install ") && calls()[1].contains("--allow-downgrades"), "{:?}", calls());
    assert_eq!(read(&app, "VERSION"), NEW);
    assert_eq!(std::fs::read_to_string(dirs.p("dpkg-state")).unwrap().trim(), "ii");
    assert_eq!(packages(), [deb_name(NEW)]);

    // Das Paket der installierten Version liegt nicht mehr bereit: Es kommt aus dem Release dieser Version
    std::fs::remove_file(dirs.p(&format!("fail-{NEXT}"))).unwrap();
    std::fs::remove_dir_all(dirs.p("update/packages")).unwrap();
    clear_calls();
    let (code, st) = run_updater(&env.db, &dirs, &app, &envs, &format!("v{NEXT}")).await;
    assert_eq!((code, st["state"].as_str()), (0, Some("ok")), "{st}\n{}", log());
    assert_eq!(read(&app, "VERSION"), NEXT);
    assert_eq!(calls().len(), 1, "{:?}", calls());
    assert_eq!(packages(), [deb_name(NEXT)], "nur das installierte Paket bleibt");

    // Gibt es kein Paket der installierten Version, ließe sich ein Fehlschlag nicht zurücknehmen: nicht installieren
    publish(&deb_name(LAST), "sam", LAST, false);
    std::fs::remove_dir_all(dirs.p("update/packages")).unwrap();
    state.lock().unwrap().remove_version(NEXT);
    clear_calls();
    let (code, st) = run_updater(&env.db, &dirs, &app, &envs, &format!("v{LAST}")).await;
    assert_eq!((code, st["state"].as_str()), (1, Some("failed")), "{st}");
    let message = st["message"].as_str().unwrap();
    assert!(message.contains("nicht verfügbar") && message.contains("Es wurde nichts geändert"), "{st}");
    assert!(calls().is_empty(), "{:?}", calls());
    assert_eq!(read(&app, "VERSION"), NEXT);

    // Der Schlüssel geht nicht an die Download-Adresse
    {
        let f = state.lock().unwrap();
        assert!(!f.blob_auth.is_empty() && f.blob_auth.iter().all(|a| !a), "{:?}", f.blob_auth);
    }
    let n: i64 = db.query_one("SELECT count(*) FROM audit_log WHERE action = 'update.installed'", &[]).await.unwrap().get(0);
    assert_eq!(n, 2);
    env.finish().await;
}
