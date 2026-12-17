//! HTTP-Schicht (Http.ps1): Anfrage-Kontext, Antworttypen, Routing, statische Dateien, Server.

pub mod body;
pub mod client_ip;
pub mod response;
pub mod router;
pub mod routes;
pub mod security;
pub mod server;
pub mod static_files;

use crate::db::Db;
use crate::error::ApiResult;
use crate::state::{Session, SessionRef};
use crate::util::Obj;
use hyper::HeaderMap;
use indexmap::IndexMap;
use serde_json::Value;
use std::collections::HashMap;

/// Antwort eines Handlers: JSON, Rohdaten (`_raw`) oder gestreamte Datei (`_file`)
pub enum Reply {
    Json(Value),
    Raw { status: u16, content_type: String, bytes: Vec<u8>, headers: Vec<(String, String)> },
    File { content_type: String, path: std::path::PathBuf, headers: Vec<(String, String)>, delete_after: bool },
}

impl From<Value> for Reply {
    fn from(v: Value) -> Self {
        Reply::Json(v)
    }
}
impl From<Obj> for Reply {
    fn from(v: Obj) -> Self {
        Reply::Json(Value::Object(v))
    }
}

impl Reply {
    pub fn raw(content_type: &str, bytes: Vec<u8>) -> Reply {
        Reply::Raw { status: 200, content_type: content_type.to_string(), bytes, headers: vec![] }
    }
    pub fn raw_h(content_type: &str, bytes: Vec<u8>, headers: Vec<(String, String)>) -> Reply {
        Reply::Raw { status: 200, content_type: content_type.to_string(), bytes, headers }
    }
}

/// Verbindungs-/Antwort-Kontext (`$Ctx`): Kopfzeilen der Anfrage und zusätzliche Kopfzeilen der Antwort (Set-Cookie)
pub struct Ctx {
    pub headers: HeaderMap,
    pub remote: std::net::IpAddr,
    pub https: bool,
    pub resp_headers: Vec<(String, String)>,
}

impl Ctx {
    pub fn header(&self, name: &str) -> String {
        self.headers.get(name).map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned()).unwrap_or_default()
    }
    pub fn has_header(&self, name: &str) -> bool {
        self.headers.contains_key(name)
    }
    /// `$Ctx.Request.Cookies[name].Value`
    pub fn cookie(&self, name: &str) -> Option<String> {
        for hv in self.headers.get_all(hyper::header::COOKIE) {
            let s = String::from_utf8_lossy(hv.as_bytes());
            for part in s.split([';', ',']) {
                let part = part.trim();
                if let Some((k, v)) = part.split_once('=') {
                    if k.trim() == name {
                        let v = v.trim();
                        let v = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(v);
                        return Some(v.to_string());
                    }
                }
            }
        }
        None
    }
    pub fn add_header(&mut self, k: &str, v: String) {
        self.resp_headers.push((k.to_string(), v));
    }
}

/// Anfrage (`$Req`) für die Handler
pub struct Req {
    pub ctx: Ctx,
    pub method: String,
    pub path: String,
    pub params: HashMap<String, String>,
    pub query: IndexMap<String, (String, String)>,
    pub session: Option<SessionRef>,
    pub db: Db,
    pub ip: String,
    pub handler: &'static str,
    pub body_src: body::BodySource,
    body_cache: Option<Obj>,
    pub mail_queue: Vec<Value>,
    /// Wirksame Rechte dieser Anfrage (Get-EffectivePermissions, zwischengespeichert)
    pub perms: Option<std::collections::HashSet<String>>,
}

impl Req {
    pub fn new(ctx: Ctx, method: String, path: String, params: HashMap<String, String>, query: IndexMap<String, (String, String)>, session: Option<SessionRef>, db: Db, ip: String, handler: &'static str, body_src: body::BodySource) -> Req {
        Req { ctx, method, path, params, query, session, db, ip, handler, body_src, body_cache: None, mail_queue: vec![], perms: None }
    }

    /// Get-Body (Standardgrenze 64 KiB)
    pub async fn body(&mut self) -> ApiResult<Obj> {
        self.body_max(65536).await
    }

    pub async fn body_max(&mut self, max: usize) -> ApiResult<Obj> {
        if let Some(b) = &self.body_cache {
            return Ok(b.clone());
        }
        let b = self.body_src.read_json(&self.ctx, max).await?;
        self.body_cache = Some(b.clone());
        Ok(b)
    }

    /// `$Req.Query[key]` (ohne Groß-/Kleinschreibung); `None`, wenn nicht angegeben
    pub fn q(&self, key: &str) -> Option<String> {
        self.query.get(&key.to_lowercase()).map(|(_, v)| v.clone())
    }
    /// `[string]$Req.Query[key]`
    pub fn qs(&self, key: &str) -> String {
        self.q(key).unwrap_or_default()
    }
    /// Abfrageparameter als Tabelle (für Get-InStr usw.)
    pub fn query_obj(&self) -> Obj {
        let mut o = Obj::new();
        for (k, v) in self.query.values() {
            o.insert(k.clone(), Value::String(v.clone()));
        }
        o
    }
    /// `$Req.Params[key]`
    pub fn p(&self, key: &str) -> String {
        self.params.get(key).cloned().unwrap_or_default()
    }

    /// Momentaufnahme der Sitzung (`$Req.Session`); leere Gast-Sitzung, falls keine (darf in Handlern nicht vorkommen)
    pub fn sess(&self) -> Session {
        match &self.session {
            Some(s) => s.lock().clone(),
            None => crate::auth::session::empty_session(),
        }
    }
    pub fn has_session(&self) -> bool {
        self.session.is_some()
    }
    pub fn sam(&self) -> String {
        self.session.as_ref().map(|s| s.lock().sam.clone()).unwrap_or_default()
    }
    pub fn role(&self) -> String {
        self.session.as_ref().map(|s| s.lock().role.clone()).unwrap_or_default()
    }
    pub fn is_admin(&self) -> bool {
        self.role() == "admin"
    }
    /// Sitzung ändern (z. B. ActingTenant)
    pub fn sess_mut<R>(&self, f: impl FnOnce(&mut Session) -> R) -> Option<R> {
        self.session.as_ref().map(|s| f(&mut s.lock()))
    }
    pub fn header(&self, name: &str) -> String {
        self.ctx.header(name)
    }
}
