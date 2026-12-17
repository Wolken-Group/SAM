//! Gemeinsamer Zustand (im Original `$global:Bib`): Konfiguration, Datenbank-Pool, Sitzungen, Zustände der Hintergrundläufe.

use crate::db::{Db, DbSettings};
use crate::error::ApiResult;
use crate::util::Obj;
use chrono::{DateTime, Utc};
use deadpool_postgres::Pool;
use once_cell::sync::OnceCell;
use parking_lot::{Mutex, RwLock};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct StaticFile {
    pub content_type: String,
    pub bytes: bytes::Bytes,
}

/// Sitzung (Auth.ps1 `New-BibSession`, Gast-Sitzung aus Guest.ps1)
#[derive(Debug, Clone)]
pub struct Session {
    pub sid: String,
    pub csrf: String,
    pub sam: String,
    pub name: String,
    pub role: String,
    pub tenant_id: Option<String>,
    pub acting_tenant: Option<String>,
    pub created: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    pub ip: String,
    pub is_setup: bool,
    pub setup_must_change: bool,
    pub is_local: bool,
    pub local_must_change: bool,
    pub is_rescue: bool,
    pub rescue_activation: String,
    pub guest: bool,
}

pub type SessionRef = Arc<Mutex<Session>>;

#[derive(Debug, Clone)]
pub struct FailEntry {
    pub fails: i64,
    pub first: DateTime<Utc>,
    pub locked_until: Option<DateTime<Utc>>,
}

pub struct AppState {
    pub root: PathBuf,
    config: RwLock<Arc<Value>>,
    pub db_settings: RwLock<DbSettings>,
    pool: RwLock<Option<Pool>>,
    pub sessions: Mutex<HashMap<String, SessionRef>>,
    pub failures: Mutex<HashMap<String, FailEntry>>,
    pub static_files: RwLock<HashMap<String, Arc<StaticFile>>>,
    pub setup_open: AtomicBool,
    pub app_version: String,
    /// Weitere Zustände (Abgleich, Mail, Sicherung, …) als Tabellen wie im Original
    pub states: Mutex<HashMap<&'static str, Arc<Mutex<Obj>>>>,
}

static STATE: OnceCell<Arc<AppState>> = OnceCell::new();

pub fn init(st: AppState) -> Arc<AppState> {
    let a = Arc::new(st);
    let _ = STATE.set(a.clone());
    STATE.get().cloned().unwrap_or(a)
}

pub fn try_st() -> Option<&'static Arc<AppState>> {
    STATE.get()
}

pub fn st() -> &'static Arc<AppState> {
    STATE.get().expect("Anwendungszustand nicht initialisiert")
}

/// Wirksame Konfiguration (`$global:Bib.Config`)
pub fn cfg() -> Arc<Value> {
    match STATE.get() {
        Some(s) => s.config.read().clone(),
        None => Arc::new(crate::config::defaults()),
    }
}

impl AppState {
    /// `base_config`: eingebaute Standardwerte mit `Database.*` aus der Umgebung (Anfangswert der wirksamen Konfiguration)
    pub fn new(root: PathBuf, base_config: Value, db_settings: DbSettings, app_version: String) -> Self {
        AppState {
            root,
            config: RwLock::new(Arc::new(base_config)),
            db_settings: RwLock::new(db_settings),
            pool: RwLock::new(None),
            sessions: Mutex::new(HashMap::new()),
            failures: Mutex::new(HashMap::new()),
            static_files: RwLock::new(HashMap::new()),
            setup_open: AtomicBool::new(false),
            app_version,
            states: Mutex::new(HashMap::new()),
        }
    }

    pub fn set_config(&self, c: Value) {
        *self.config.write() = Arc::new(c);
    }

    pub fn config(&self) -> Arc<Value> {
        self.config.read().clone()
    }

    pub fn setup_open(&self) -> bool {
        self.setup_open.load(Ordering::SeqCst)
    }
    pub fn set_setup_open(&self, v: bool) {
        self.setup_open.store(v, Ordering::SeqCst)
    }

    fn pool(&self) -> anyhow::Result<Pool> {
        if let Some(p) = self.pool.read().as_ref() {
            return Ok(p.clone());
        }
        let mut w = self.pool.write();
        if let Some(p) = w.as_ref() {
            return Ok(p.clone());
        }
        let p = crate::db::create_pool(&self.db_settings.read())?;
        *w = Some(p.clone());
        Ok(p)
    }

    /// New-DbConnection
    pub async fn db(&self) -> ApiResult<Db> {
        let pool = self.pool()?;
        let obj = pool.get().await?;
        Ok(Db::new(obj))
    }

    /// Benannter Zustand (z. B. "SyncState"); wird beim ersten Zugriff mit den Startwerten angelegt
    pub fn state(&self, name: &'static str, init: impl FnOnce() -> Obj) -> Arc<Mutex<Obj>> {
        let mut m = self.states.lock();
        m.entry(name).or_insert_with(|| Arc::new(Mutex::new(init()))).clone()
    }
}

/// Kurzform: Datenbankverbindung aus dem globalen Zustand
pub async fn db() -> ApiResult<Db> {
    st().db().await
}
