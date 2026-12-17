//! Testumgebung für die Integrationstests: frische PostgreSQL-Datenbank aus db/schema.sql je Test, eigener `sam`-Prozess an einem freien Port.
//!
//! Verbindung über die Umgebungsvariablen des Servers: BIBLIOTHEK_DB_HOST, BIBLIOTHEK_DB_PORT, BIBLIOTHEK_DB_USER (braucht CREATEDB),
//! BIBLIOTHEK_DB_PASSWORD, BIBLIOTHEK_DB_SSLMODE. Ohne BIBLIOTHEK_DB_HOST werden die Tests übersprungen.
#![allow(dead_code)]

use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const TEMPLATE_DB: &str = "sam_test_template";

/// Schlüssel der PostgreSQL-Advisory-Lock, die den Aufbau der Vorlage serialisiert ("SAMTPL")
const TEMPLATE_LOCK: i64 = 0x5341_4d54_504c;

pub fn env(k: &str, d: &str) -> String {
    std::env::var(k).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| d.to_string())
}

/// Ohne Datenbank: Test überspringen
pub fn db_available() -> bool {
    if std::env::var("BIBLIOTHEK_DB_HOST").map(|v| v.is_empty()).unwrap_or(true) {
        eprintln!("BIBLIOTHEK_DB_HOST nicht gesetzt – Integrationstest übersprungen.");
        return false;
    }
    true
}

async fn connect(db: &str) -> tokio_postgres::Client {
    let mut cfg = tokio_postgres::Config::new();
    cfg.host(env("BIBLIOTHEK_DB_HOST", "127.0.0.1"))
        .port(env("BIBLIOTHEK_DB_PORT", "5432").parse().unwrap())
        .user(env("BIBLIOTHEK_DB_USER", "bibliothek"))
        .password(env("BIBLIOTHEK_DB_PASSWORD", ""))
        .dbname(db);
    let (c, conn) = cfg.connect(tokio_postgres::NoTls).await.unwrap_or_else(|e| panic!("Verbindung zur Datenbank {db} nicht möglich: {e}"));
    tokio::spawn(async move {
        let _ = conn.await;
    });
    c
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

async fn template_exists(admin: &tokio_postgres::Client) -> bool {
    admin.query_one("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)", &[&TEMPLATE_DB]).await.unwrap().get(0)
}

/// Vorlage mit db/schema.sql einmalig anlegen.
///
/// Alle Tests eines Testprogramms laufen als Threads in *einem* Prozess (gleiche `process::id()`); zusätzlich können mehrere
/// Testprogramme gleichzeitig laufen. Der Aufbau wird deshalb mit einer PostgreSQL-Advisory-Lock serialisiert: sie gilt thread-
/// und prozessübergreifend und wird beim Schließen der Verbindung frei, auch nach einem Panic. Gebaut wird unter eigenem,
/// eindeutigem Namen und erst nach dem Einspielen des Schemas in die Vorlage umbenannt – so sieht nie jemand eine halbfertige
/// Vorlage, und kein Test löscht oder benennt die Aufbaudatenbank eines anderen um.
async fn ensure_template() {
    let admin = connect("postgres").await;
    if template_exists(&admin).await {
        return;
    }
    tokio::time::timeout(Duration::from_secs(120), admin.batch_execute(&format!("SELECT pg_advisory_lock({TEMPLATE_LOCK})")))
        .await
        .expect("Sperre für den Aufbau der Vorlage nicht erhalten (Zeitüberschreitung)")
        .expect("Sperre für den Aufbau der Vorlage");
    // Inzwischen kann ein anderer Test die Vorlage fertiggestellt haben
    if template_exists(&admin).await {
        return;
    }
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let tmp = format!("sam_test_build_{}_{}", std::process::id(), COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let _ = admin.batch_execute(&format!("DROP DATABASE IF EXISTS {tmp}")).await;
    admin.batch_execute(&format!("CREATE DATABASE {tmp}")).await.expect("Aufbaudatenbank anlegen");
    let applied = async {
        let c = connect(&tmp).await;
        let sql = std::fs::read_to_string(root().join("db").join("schema.sql")).unwrap();
        c.batch_execute(&sql).await
    }
    .await;
    if let Err(e) = applied {
        let _ = admin.batch_execute(&format!("DROP DATABASE IF EXISTS {tmp} WITH (FORCE)")).await;
        panic!("db/schema.sql einspielen: {e}");
    }
    // Die Verbindung zu tmp ist geschlossen, sobald der Server das bemerkt hat; erst dann lässt sich die Datenbank umbenennen
    let mut renamed = false;
    let mut last_err = String::new();
    for _ in 0..50 {
        match admin.batch_execute(&format!("ALTER DATABASE {tmp} RENAME TO {TEMPLATE_DB}")).await {
            Ok(_) => {
                renamed = true;
                break;
            }
            Err(e) => {
                last_err = e.to_string();
                if template_exists(&admin).await {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
    if !renamed {
        let _ = admin.batch_execute(&format!("DROP DATABASE IF EXISTS {tmp} WITH (FORCE)")).await;
        if !template_exists(&admin).await {
            panic!("Vorlage {TEMPLATE_DB} ließ sich nicht anlegen: {last_err}");
        }
    }
}

/// Frische Datenbank aus der Vorlage
pub async fn new_test_db(tag: &str) -> String {
    ensure_template().await;
    let admin = connect("postgres").await;
    let name = format!("sam_t_{}_{}_{}", tag, std::process::id(), rand_suffix());
    let mut last = String::new();
    for _ in 0..50 {
        match admin.batch_execute(&format!("CREATE DATABASE {name} TEMPLATE {TEMPLATE_DB}")).await {
            Ok(_) => return name,
            Err(e) => {
                last = e.to_string();
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        }
    }
    panic!("Testdatenbank ließ sich nicht anlegen: {last}");
}

fn rand_suffix() -> String {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    format!("{:x}", n)
}

pub async fn drop_test_db(name: &str) {
    let admin = connect("postgres").await;
    let _ = admin.batch_execute(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)")).await;
}

pub async fn db_client(name: &str) -> tokio_postgres::Client {
    connect(name).await
}

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// `sam` mit Argumenten gegen die Testdatenbank ausführen: (Exit-Code, stdout)
pub fn run_cli(db: &str, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_sam"))
        .args(args)
        .env("BIBLIOTHEK_DB_NAME", db)
        .env("SAM_ROOT", root())
        .env_remove("BIBLIOTHEK_LOGFILE")
        .output()
        .expect("sam starten");
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn kv(out: &str, key: &str) -> String {
    out.lines().find_map(|l| l.strip_prefix(&format!("{key}="))).unwrap_or("").to_string()
}

pub struct Server {
    pub db: String,
    pub port: u16,
    pub base: String,
    child: Child,
    pub log: Arc<Mutex<Vec<String>>>,
}

impl Server {
    /// Server mit eigener Adresse (und weiteren Einstellungen) starten. Die Einstellungen stehen wie im Betrieb in der Datenbank (`app_settings`).
    pub async fn start(db: &str, extra_cfg: Value) -> Server {
        Server::start_with_env(db, extra_cfg, &[]).await
    }

    /// wie `start`, mit zusätzlichen Umgebungsvariablen für den Prozess
    pub async fn start_with_env(db: &str, extra_cfg: Value, envs: &[(&str, String)]) -> Server {
        let port = free_port();
        let mut cfg = json!({ "Server": { "Prefix": [format!("http://127.0.0.1:{port}/")] } });
        merge(&mut cfg, &extra_cfg);
        let mut settings = Vec::new();
        flatten("", &cfg, &mut settings);
        let admin = connect(db).await;
        for (key, val) in settings {
            admin
                .execute("INSERT INTO app_settings (key, value, updated_by) VALUES ($1, $2::text::jsonb, 'test') ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value", &[&key, &val.to_string()])
                .await
                .unwrap_or_else(|e| panic!("Einstellung {key} ließ sich nicht eintragen: {e}"));
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_sam"))
            .env("BIBLIOTHEK_DB_NAME", db)
            .env("SAM_ROOT", root())
            .env_remove("BIBLIOTHEK_LOGFILE")
            .envs(envs.iter().map(|(k, v)| (*k, v.as_str())))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("sam starten");
        let log = Arc::new(Mutex::new(Vec::new()));
        for pipe in [child.stdout.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>)].into_iter().flatten() {
            let log = log.clone();
            std::thread::spawn(move || {
                for l in BufReader::new(pipe).lines().map_while(Result::ok) {
                    log.lock().unwrap().push(l);
                }
            });
        }
        let base = format!("http://127.0.0.1:{port}");
        let t0 = Instant::now();
        loop {
            if tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
                break;
            }
            if let Ok(Some(st)) = child.try_wait() {
                panic!("sam beendet ({st}):\n{}", log.lock().unwrap().join("\n"));
            }
            if t0.elapsed() > Duration::from_secs(30) {
                panic!("sam startet nicht:\n{}", log.lock().unwrap().join("\n"));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Server { db: db.to_string(), port, base, child, log }
    }

    pub fn log_text(&self) -> String {
        self.log.lock().unwrap().join("\n")
    }

    pub fn client(&self) -> Client {
        Client { base: self.base.clone(), http: reqwest::Client::builder().cookie_store(true).build().unwrap(), csrf: String::new() }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Verschachtelte Einstellungen in Schlüssel wie in `app_settings` auflösen (`{"Server": {"Workers": 2}}` → `Server.Workers` = 2)
fn flatten(prefix: &str, v: &Value, out: &mut Vec<(String, Value)>) {
    match v {
        Value::Object(m) if !m.is_empty() => {
            for (k, x) in m {
                let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten(&key, x, out);
            }
        }
        other => out.push((prefix.to_string(), other.clone())),
    }
}

fn merge(a: &mut Value, b: &Value) {
    if let (Value::Object(am), Value::Object(bm)) = (a, b) {
        for (k, v) in bm {
            match am.get_mut(k) {
                Some(x) if x.is_object() && v.is_object() => merge(x, v),
                _ => {
                    am.insert(k.clone(), v.clone());
                }
            }
        }
    }
}

pub struct Client {
    pub base: String,
    pub http: reqwest::Client,
    pub csrf: String,
}

pub struct Resp {
    pub status: u16,
    pub json: Value,
    pub text: String,
    pub headers: reqwest::header::HeaderMap,
}

impl Client {
    async fn send(&mut self, rb: reqwest::RequestBuilder) -> Resp {
        let r = rb.send().await.expect("Anfrage");
        let status = r.status().as_u16();
        let headers = r.headers().clone();
        let text = r.text().await.unwrap_or_default();
        let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if let Some(c) = json.get("csrf").and_then(|v| v.as_str()) {
            self.csrf = c.to_string();
        }
        Resp { status, json, text, headers }
    }
    pub async fn get(&mut self, path: &str) -> Resp {
        let rb = self.http.get(format!("{}{}", self.base, path));
        self.send(rb).await
    }
    pub async fn method(&mut self, m: &str, path: &str, body: Value) -> Resp {
        let rb = self.http.request(reqwest::Method::from_bytes(m.as_bytes()).unwrap(), format!("{}{}", self.base, path)).header("Content-Type", "application/json").header("X-CSRF-Token", self.csrf.clone()).body(body.to_string());
        self.send(rb).await
    }
    pub async fn post(&mut self, path: &str, body: Value) -> Resp {
        self.method("POST", path, body).await
    }
    pub async fn put(&mut self, path: &str, body: Value) -> Resp {
        self.method("PUT", path, body).await
    }
    pub async fn delete(&mut self, path: &str) -> Resp {
        self.method("DELETE", path, json!({})).await
    }
    pub async fn login(&mut self, user: &str, pw: &str) -> Resp {
        self.post("/api/login", json!({ "username": user, "password": pw })).await
    }
}

/// Testumgebung: Datenbank + Server; räumt beim Ende auf
pub struct TestEnv {
    pub db: String,
    pub server: Option<Server>,
}

impl TestEnv {
    pub async fn new(tag: &str) -> TestEnv {
        TestEnv { db: new_test_db(tag).await, server: None }
    }
    pub async fn start(&mut self, extra_cfg: Value) -> &Server {
        self.server = Some(Server::start(&self.db, extra_cfg).await);
        self.server.as_ref().unwrap()
    }
    pub async fn start_with_env(&mut self, extra_cfg: Value, envs: &[(&str, String)]) -> &Server {
        self.server = Some(Server::start_with_env(&self.db, extra_cfg, envs).await);
        self.server.as_ref().unwrap()
    }
    pub async fn finish(mut self) {
        self.server.take();
        drop_test_db(&self.db).await;
    }
}
