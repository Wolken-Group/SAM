//! Active-Directory-Anbindung (Ad.ps1): LDAP-Verbindungen mit Fail-Over über mehrere Domänencontroller, Suche, Anmeldung.

use crate::auth::session::Access;
use crate::config::{cfg_at, cfg_b, cfg_i, cfg_s, get_ad_server_list, get_config_secret, AdServer};
use crate::db::Db;
use crate::state::cfg;
use crate::util::*;
use chrono::{DateTime, Utc};
use ldap3::controls::{PagedResults, RawControl};
use ldap3::{Ldap, LdapConnAsync, LdapConnSettings, LdapError, Scope, SearchEntry};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fmt;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Fehler (entspricht LdapException / DirectoryOperationException / Socket- und Zeitfehlern)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum AdError {
    /// LDAP-Fehler mit Ergebniscode (LdapException)
    Ldap { code: u32, message: String, server_message: String },
    /// Antwort des Verzeichnisses auf eine Anfrage (DirectoryOperationException)
    Op { code: u32, message: String },
    /// Netzwerk: keine Verbindung, Zeitüberschreitung (SocketException, TimeoutException, IOException)
    Net(String),
    /// Einrichtungsfehler hier am Server (kein Wechsel des Domänencontrollers)
    Config(String),
    /// Sonstiges (`throw '…'`)
    Other(String),
}

impl fmt::Display for AdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AdError::Ldap { message, .. } | AdError::Op { message, .. } => write!(f, "{message}"),
            AdError::Net(m) | AdError::Config(m) | AdError::Other(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for AdError {}

impl From<crate::error::ApiError> for AdError {
    fn from(e: crate::error::ApiError) -> Self {
        AdError::Other(e.to_string())
    }
}

/// Meldungstexte der .NET-Ausnahmen zu LDAP-Ergebniscodes
pub fn ldap_code_message(code: u32) -> String {
    match code {
        1 => "An operation error occurred.".into(),
        2 => "A protocol error occurred.".into(),
        3 => "The time limit set by the server-side time limit parameter was exceeded.".into(),
        4 => "The size limit was exceeded.".into(),
        8 => "Strong authentication is required for this operation.".into(),
        10 => "A referral was returned from the server.".into(),
        32 => "The object does not exist.".into(),
        34 => "The distinguished name contains invalid syntax.".into(),
        48 => "The authentication method is not supported.".into(),
        49 => "The supplied credential is invalid.".into(),
        50 => "The user has insufficient access rights.".into(),
        51 => "The server is busy.".into(),
        52 => "The server is unavailable.".into(),
        53 => "The server is unwilling to process the request.".into(),
        81 => "The LDAP server is unavailable.".into(),
        85 => "The operation was aborted because the client side timeout limit was exceeded.".into(),
        91 => "The connection cannot be established.".into(),
        n => format!("LDAP error {n}."),
    }
}

fn ldap_err(code: u32, server_message: &str) -> AdError {
    AdError::Ldap { code, message: ldap_code_message(code), server_message: server_message.to_string() }
}

/// Fehler der LDAP-Bibliothek in die Fehlerarten des Originals übersetzen
pub fn map_ldap_error(e: LdapError) -> AdError {
    match e {
        LdapError::LdapResult { result } => ldap_err(result.rc, &result.text),
        LdapError::Io { source } => match source.kind() {
            std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted | std::io::ErrorKind::BrokenPipe => {
                ldap_err(81, &source.to_string())
            }
            _ => AdError::Net(source.to_string()),
        },
        LdapError::Timeout { .. } => ldap_err(85, ""),
        LdapError::EndOfStream | LdapError::ResultRecv { .. } | LdapError::OpSend { .. } | LdapError::IdScrubSend { .. } => ldap_err(81, ""),
        LdapError::Rustls { source } => ldap_err(81, &source.to_string()),
        LdapError::DNSName { source } => ldap_err(81, &source.to_string()),
        other => AdError::Other(other.to_string()),
    }
}

/// Test-AdFailoverError: technischer Fehler, bei dem ein anderer Domänencontroller helfen kann
pub fn test_ad_failover_error(e: &AdError) -> bool {
    match e {
        AdError::Op { .. } => false,
        AdError::Ldap { code, .. } => ![32, 34, 48, 49, 50, 53].contains(code),
        AdError::Config(_) => false,
        _ => true,
    }
}

/// Test-AdServerDownError: sicher vom Ausfall des Servers während einer bestehenden Verbindung
pub fn test_ad_server_down_error(e: &AdError) -> bool {
    match e {
        AdError::Ldap { code, .. } => [51, 52, 81, 85, 91].contains(code),
        AdError::Net(_) => true,
        _ => false,
    }
}

/// Format-AdError
pub fn format_ad_error(e: &AdError) -> String {
    match e {
        AdError::Ldap { code, message, server_message } => {
            let mut m = format!("LDAP {code}: {message}");
            if !server_message.is_empty() {
                m.push_str(&format!(" ({server_message})"));
            }
            m
        }
        other => other.to_string(),
    }
}

/// ConvertTo-LdapFilterValue (RFC 4515)
pub fn convert_to_ldap_filter_value(v: &str) -> String {
    v.replace('\\', "\\5c").replace('*', "\\2a").replace('(', "\\28").replace(')', "\\29").replace('\0', "\\00")
}

// ---------------------------------------------------------------------------
// Zustand je Domänencontroller (gemeinsamer Speicher)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct ServerState {
    pub down_until: Option<DateTime<Utc>>,
    pub last_error: String,
    pub last_error_at: Option<DateTime<Utc>>,
    pub last_ok_at: Option<DateTime<Utc>>,
    pub last_ms: Option<i64>,
    pub failures: i64,
    pub successes: i64,
    pub last_report_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Default)]
pub struct AdServerStates {
    pub servers: HashMap<String, ServerState>,
    pub current: String,
}

pub static AD_SERVER_STATE: Lazy<Mutex<AdServerStates>> = Lazy::new(|| Mutex::new(AdServerStates::default()));

/// Write-AdServerEvent: Ausfälle und Wechsel im Protokoll der Oberfläche
pub async fn write_ad_server_event(action: &str, target: &str, details: Value) {
    let r = async {
        let mut db = crate::state::db().await?;
        crate::db::write_audit_system(&mut db, "system", action, target, Some(details)).await
    }
    .await;
    if let Err(e) = r {
        log_warn!("AD-Serverereignis konnte nicht protokolliert werden: {e}");
    }
}

/// Register-AdServerFailure
pub async fn register_ad_server_failure(server: &AdServer, message: &str) {
    let hold = cfg_i(&cfg(), "Auth.Ad.FailoverHoldSeconds");
    let was_up = {
        let mut st = AD_SERVER_STATE.lock();
        let now = Utc::now();
        let s = st.servers.entry(server.key.clone()).or_default();
        let known_down = s.last_error_at.is_some() && (s.last_ok_at.is_none() || s.last_ok_at < s.last_error_at);
        let was_up = !known_down || s.last_report_at.is_none() || (now - s.last_report_at.unwrap()).num_seconds() >= 15 * 60;
        if was_up {
            s.last_report_at = Some(now);
        }
        s.failures += 1;
        s.last_error = message.to_string();
        s.last_error_at = Some(now);
        if hold > 0 {
            s.down_until = Some(now + chrono::Duration::seconds(hold));
        }
        if st.current == server.key {
            st.current = String::new();
        }
        was_up
    };
    if was_up {
        let mut txt = format!("Domänencontroller {} nicht erreichbar: {}", server.label, message);
        if hold > 0 {
            txt.push_str(&format!(" – wird {hold} Sekunden übersprungen."));
        }
        log_warn!("{txt}");
        write_ad_server_event("ad.server.down", &server.label, json!({"message": message, "holdSeconds": hold})).await;
    }
}

/// Register-AdServerSuccess (`probe`: nur „erreichbar“ merken, den benutzten Server nicht ändern)
pub async fn register_ad_server_success(server: &AdServer, ms: i64, probe: bool) {
    let (was_down, prev) = {
        let mut st = AD_SERVER_STATE.lock();
        let s = st.servers.entry(server.key.clone()).or_default();
        let was_down = s.failures > 0 && s.last_error_at.is_some() && (s.last_ok_at.is_none() || s.last_ok_at < s.last_error_at);
        s.down_until = None;
        s.last_ok_at = Some(Utc::now());
        s.last_ms = Some(ms);
        s.successes += 1;
        let prev = st.current.clone();
        if !probe {
            st.current = server.key.clone();
        }
        (was_down, prev)
    };
    if was_down {
        log_info!("Domänencontroller {} ist wieder erreichbar.", server.label);
        write_ad_server_event("ad.server.up", &server.label, json!({"ms": ms})).await;
    }
    if probe {
        return;
    }
    if prev != server.key {
        let list = get_ad_server_list(&cfg());
        if list.len() > 1 {
            if server.index == 0 {
                if !prev.is_empty() {
                    log_info!("AD: zurück auf den bevorzugten Domänencontroller {}.", server.label);
                    write_ad_server_event("ad.server.switch", &server.label, json!({"from": prev, "preferred": true})).await;
                }
            } else {
                log_warn!("AD: Ausweichen auf Domänencontroller {} (Nr. {} der Liste).", server.label, server.index + 1);
                write_ad_server_event("ad.server.switch", &server.label, json!({"from": prev, "preferred": false, "position": server.index + 1})).await;
            }
        }
    }
}

/// Get-AdServerOrder: verfügbare Server in Listenreihenfolge, gemerkte Ausfälle zuletzt
pub fn get_ad_server_order(prefer_key: &str) -> Vec<AdServer> {
    let list = get_ad_server_list(&cfg());
    let now = Utc::now();
    let st = AD_SERVER_STATE.lock();
    let mut up = Vec::new();
    let mut held = Vec::new();
    for s in &list {
        match st.servers.get(&s.key) {
            Some(e) if e.down_until.map(|d| d > now).unwrap_or(false) => held.push(s.clone()),
            _ => up.push(s.clone()),
        }
    }
    let mut order = Vec::new();
    if !prefer_key.is_empty() {
        for s in &list {
            if s.key == prefer_key {
                order.push(s.clone());
            }
        }
    }
    for s in up.into_iter().chain(held) {
        if s.key != prefer_key {
            order.push(s);
        }
    }
    order
}

// ---------------------------------------------------------------------------
// Verbindungen
// ---------------------------------------------------------------------------

/// Geöffnete und gebundene LDAP-Verbindung zu einem Domänencontroller
pub struct BibLdap {
    pub ldap: Ldap,
    pub server: AdServer,
    pub timeout: Duration,
}

impl BibLdap {
    /// Dispose
    pub async fn close(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(2), self.ldap.unbind()).await;
    }
}

fn host_bare(h: &str) -> &str {
    h.trim_matches(|c| c == '[' || c == ']')
}

/// Test-AdTcpConnect: TCP-Verbindung mit eigenem Zeitlimit
pub async fn test_ad_tcp_connect(host: &str, port: u16, timeout_ms: u64) -> Result<(), AdError> {
    let h = host_bare(host).to_string();
    match tokio::time::timeout(Duration::from_millis(timeout_ms), tokio::net::TcpStream::connect((h.as_str(), port))).await {
        Ok(Ok(_s)) => Ok(()),
        Ok(Err(e)) => Err(AdError::Net(e.to_string())),
        Err(_) => Err(AdError::Net(format!("Keine Antwort auf Port {port} innerhalb von {} Sekunden.", fmt_double((timeout_ms as f64 / 1000.0 * 10.0).round() / 10.0)))),
    }
}

fn connect_timeout_secs() -> u64 {
    let ct = cfg_i(&cfg(), "Auth.Ad.ConnectTimeoutSeconds");
    if ct <= 0 { 3 } else { ct as u64 }
}

/// Open-BibLdapServer: Verbindung zu genau einem Server aufbauen und binden (ohne Fail-Over)
pub async fn open_bib_ldap_server(server: &AdServer, bind_dn: &str, password: &str, anonymous: bool) -> Result<BibLdap, AdError> {
    let c = cfg();
    if !server.ssl && !server.start_tls && !cfg_b(&c, "Auth.Ad.AllowInsecure") {
        return Err(AdError::Config(format!("Die AD-Verbindung zu {} muss per LDAPS (UseSsl) oder StartTLS (UseStartTls) gesichert sein.", server.label)));
    }
    let ct = connect_timeout_secs();
    test_ad_tcp_connect(&server.host, server.port, ct * 1000).await?;
    let mut tsec = cfg_i(&c, "Auth.Ad.TimeoutSeconds");
    if tsec <= 0 {
        tsec = 10;
    }
    let timeout = Duration::from_secs(tsec as u64);
    let scheme = if server.ssl { "ldaps" } else { "ldap" };
    let url = format!("{scheme}://{}:{}", server.host, server.port);
    let settings = LdapConnSettings::new().set_conn_timeout(Duration::from_secs(ct)).set_starttls(server.start_tls && !server.ssl);
    let (conn, mut ldap) = match tokio::time::timeout(Duration::from_secs(ct + tsec as u64), LdapConnAsync::with_settings(settings, &url)).await {
        Ok(r) => r.map_err(map_ldap_error)?,
        Err(_) => return Err(ldap_err(85, "")),
    };
    tokio::spawn(async move {
        let _ = conn.drive().await;
    });
    let res = if anonymous { ldap.with_timeout(timeout).simple_bind("", "").await } else { ldap.with_timeout(timeout).simple_bind(bind_dn, password).await };
    match res.and_then(|r| r.success()) {
        Ok(_) => Ok(BibLdap { ldap, server: server.clone(), timeout }),
        Err(e) => {
            let _ = tokio::time::timeout(Duration::from_secs(1), ldap.unbind()).await;
            Err(map_ldap_error(e))
        }
    }
}

/// New-BibLdapConnection: Verbindung mit Fail-Over (Server der Reihe nach)
pub async fn new_bib_ldap_connection(bind_dn: &str, password: &str, prefer: Option<&AdServer>) -> Result<BibLdap, AdError> {
    let order = get_ad_server_order(prefer.map(|p| p.key.as_str()).unwrap_or(""));
    if order.is_empty() {
        return Err(AdError::Other("Kein Domänencontroller konfiguriert (Auth.Ad.Servers bzw. Auth.Ad.Host).".into()));
    }
    let mut errors = Vec::new();
    for s in &order {
        let sw = Instant::now();
        match open_bib_ldap_server(s, bind_dn, password, false).await {
            Ok(c) => {
                register_ad_server_success(s, sw.elapsed().as_millis() as i64, false).await;
                return Ok(c);
            }
            Err(e) => {
                if !test_ad_failover_error(&e) {
                    return Err(e);
                }
                let m = format_ad_error(&e);
                register_ad_server_failure(s, &m).await;
                errors.push(format!("{}: {}", s.label, m));
            }
        }
    }
    if order.len() == 1 {
        return Err(AdError::Other(format!("Der Domänencontroller ist nicht erreichbar ({}).", errors[0])));
    }
    Err(AdError::Other(format!("Keiner der {} Domänencontroller ist erreichbar ({}).", order.len(), errors.join("; "))))
}

/// Dienstkonto aus der Konfiguration: (BindUser, Kennwort)
pub fn get_service_account() -> (String, String) {
    let c = cfg();
    let ad = cfg_at(&c, "Auth.Ad");
    (cfg_s(&c, "Auth.Ad.BindUser"), get_config_secret("Auth.Ad.BindPasswordEnv", &ad, "BindPasswordEnv", "BindPassword"))
}

/// New-BibLdapServiceConnection
pub async fn new_bib_ldap_service_connection() -> Result<BibLdap, AdError> {
    let (user, pw) = get_service_account();
    if user.is_empty() || pw.is_empty() {
        return Err(AdError::Other("Das AD-Dienstkonto (BindUser / Passwort) ist nicht konfiguriert.".into()));
    }
    new_bib_ldap_connection(&user, &pw, None).await
}

/// Ergebnis einer Suche: `dn` und Attributnamen in Kleinbuchstaben (nur Textattribute, erster Wert)
pub type LdapEntry = HashMap<String, String>;

pub fn entry_get(e: &LdapEntry, k: &str) -> String {
    e.get(k).cloned().unwrap_or_default()
}

/// Invoke-BibLdapSearch (Scope: "Subtree", "OneLevel", "Base"; `max_entries` > 0: nach so vielen Treffern aufhören)
pub async fn invoke_bib_ldap_search(conn: &mut BibLdap, base_dn: &str, filter: &str, attributes: &[&str], scope: &str, max_entries: usize) -> Result<Vec<LdapEntry>, AdError> {
    invoke_bib_ldap_search_where(conn, base_dn, filter, attributes, scope, max_entries, &|_| true).await
}

/// Wie `invoke_bib_ldap_search`, behält aber nur Treffer, deren DN `keep` bejaht; nur die behaltenen zählen für `max_entries`
/// (der Verzeichnis-Browser blendet damit Bereiche anderer Schulen aus, ohne dass sie die Obergrenze aufbrauchen).
pub async fn invoke_bib_ldap_search_where(
    conn: &mut BibLdap,
    base_dn: &str,
    filter: &str,
    attributes: &[&str],
    scope: &str,
    max_entries: usize,
    keep: &(dyn Fn(&str) -> bool + Sync),
) -> Result<Vec<LdapEntry>, AdError> {
    let sc = match scope {
        "Base" => Scope::Base,
        "OneLevel" => Scope::OneLevel,
        _ => Scope::Subtree,
    };
    let paged = scope != "Base";
    let page_size = if max_entries > 0 { (max_entries + 1).min(500) } else { 500 } as i32;
    let mut out = Vec::new();
    let mut cookie: Vec<u8> = Vec::new();
    loop {
        let t = conn.timeout;
        let ldap = &mut conn.ldap;
        ldap.with_timeout(t);
        if paged {
            let pr: RawControl = PagedResults { size: page_size, cookie: cookie.clone() }.into();
            ldap.with_controls(pr);
        }
        let res = ldap.search(base_dn, sc, filter, attributes.to_vec()).await;
        let res = match res {
            Ok(r) => r,
            Err(e) => {
                let ae = map_ldap_error(e);
                if test_ad_server_down_error(&ae) {
                    register_ad_server_failure(&conn.server.clone(), &format_ad_error(&ae)).await;
                }
                return Err(ae);
            }
        };
        let ldap3::SearchResult(entries, result) = res;
        if result.rc != 0 && !(result.rc == 10 && !entries.is_empty()) {
            let ae = if [51, 52, 81, 85, 91].contains(&result.rc) { ldap_err(result.rc, &result.text) } else { AdError::Op { code: result.rc, message: ldap_code_message(result.rc) } };
            if test_ad_server_down_error(&ae) {
                register_ad_server_failure(&conn.server.clone(), &format_ad_error(&ae)).await;
            }
            return Err(ae);
        }
        for re in entries {
            if re.is_ref() {
                continue;
            }
            let se = SearchEntry::construct(re);
            if !keep(&se.dn) {
                continue;
            }
            let mut h = LdapEntry::new();
            h.insert("dn".into(), se.dn.clone());
            for (an, vals) in se.attrs {
                if let Some(v) = vals.into_iter().next() {
                    h.insert(an.to_lowercase(), v);
                }
            }
            out.push(h);
        }
        if max_entries > 0 && out.len() > max_entries {
            break;
        }
        let mut next = Vec::new();
        if paged {
            for c in &result.ctrls {
                if c.1.ctype == "1.2.840.113556.1.4.319" && c.1.val.is_some() {
                    let p: PagedResults = c.1.parse();
                    next = p.cookie;
                }
            }
        }
        if next.is_empty() {
            break;
        }
        cookie = next;
    }
    Ok(out)
}

/// Find-AdUser
pub async fn find_ad_user(conn: &mut BibLdap, sam: &str) -> Result<Option<LdapEntry>, AdError> {
    let base = cfg_s(&cfg(), "Auth.Ad.BaseDn");
    let f = format!("(&(objectCategory=person)(objectClass=user)(sAMAccountName={}))", convert_to_ldap_filter_value(sam));
    let res = invoke_bib_ldap_search(conn, &base, &f, &["sAMAccountName", "displayName", "givenName", "sn", "mail", "userAccountControl"], "Subtree", 0).await?;
    if res.len() != 1 {
        return Ok(None);
    }
    Ok(res.into_iter().next())
}

/// Test-AdMembership: verschachtelte Gruppenmitgliedschaft
pub async fn test_ad_membership(conn: &mut BibLdap, user_dn: &str, group_dn: &str) -> bool {
    if group_dn.is_empty() {
        return false;
    }
    let f = format!("(memberOf:1.2.840.113556.1.4.1941:={})", convert_to_ldap_filter_value(group_dn));
    match invoke_bib_ldap_search(conn, user_dn, &f, &["distinguishedName"], "Base", 0).await {
        Ok(r) => !r.is_empty(),
        Err(e) => {
            log_warn!("Gruppenprüfung fehlgeschlagen ({group_dn}): {e}");
            false
        }
    }
}

/// Get-PermAdGroupDns
pub async fn get_perm_ad_group_dns(db: &mut Db, tenant_id: &str) -> crate::error::ApiResult<Vec<String>> {
    let rows = db.rows("SELECT DISTINCT subject_key FROM perm_grants WHERE tenant_id = @t AND subject_type = 'adgroup'", &params! {"t" => tenant_id}).await?;
    Ok(rows.iter().map(|r| r.s("subjectKey")).collect())
}

/// Get-AuthTenants
pub async fn get_auth_tenants(db: &mut Db) -> crate::error::ApiResult<Vec<Obj>> {
    db.rows("SELECT id, name, short_name, ad_user_ou, ad_teacher_group, ad_teacher_ou FROM tenants WHERE active", &params! {}).await
}

/// Find-TenantForDn: Schule, unter deren OU das Konto liegt (spezifischere OU gewinnt)
pub fn find_tenant_for_dn(tenants: &[Obj], dn: &str) -> Option<Obj> {
    let d = normalize_dn(dn);
    let mut best: Option<Obj> = None;
    let mut best_len: i64 = -1;
    for t in tenants {
        let ou = normalize_dn(&t.s("adUserOu"));
        if !ou.is_empty() && d.ends_with(&format!(",{ou}")) && ou.len() as i64 > best_len {
            best = Some(t.clone());
            best_len = ou.len() as i64;
        }
    }
    best
}

fn display_name_of(u: &LdapEntry, sam: &str) -> String {
    let mut name = entry_get(u, "displayname");
    if name.is_empty() {
        name = net_trim(&format!("{} {}", entry_get(u, "givenname"), entry_get(u, "sn"))).to_string();
    }
    if name.is_empty() {
        name = sam.to_string();
    }
    name
}

fn uac_of(u: &LdapEntry) -> i32 {
    try_parse_int(&entry_get(u, "useraccountcontrol")).unwrap_or(0)
}

/// Invoke-AdLogin: `Ok(None)` bei falschen Zugangsdaten; technische Fehler als `Err`
pub async fn invoke_ad_login(db: &mut Db, sam: &str, password: &str) -> Result<Option<Access>, AdError> {
    match invoke_ad_login_once(db, sam, password).await {
        Ok(a) => Ok(a),
        Err(e) => {
            if !test_ad_server_down_error(&e) || get_ad_server_list(&cfg()).len() < 2 {
                return Err(e);
            }
            log_warn!("AD-Anmeldung: Abbruch während der Anfrage ({}), neuer Versuch mit dem nächsten Domänencontroller.", format_ad_error(&e));
            invoke_ad_login_once(db, sam, password).await
        }
    }
}

async fn invoke_ad_login_once(db: &mut Db, sam: &str, password: &str) -> Result<Option<Access>, AdError> {
    let mut svc = new_bib_ldap_service_connection().await?;
    let r = ad_login_with(&mut svc, db, sam, password).await;
    svc.close().await;
    r
}

async fn ad_login_with(svc: &mut BibLdap, db: &mut Db, sam: &str, password: &str) -> Result<Option<Access>, AdError> {
    let u = match find_ad_user(svc, sam).await? {
        Some(u) => u,
        None => return Ok(None),
    };
    if uac_of(&u) & 2 != 0 {
        return Ok(None);
    }
    let dn = entry_get(&u, "dn");
    // Kennwort prüfen: Bind als Benutzer, derselbe Domänencontroller wie das Dienstkonto zuerst
    match new_bib_ldap_connection(&dn, password, Some(&svc.server.clone())).await {
        Ok(c) => c.close().await,
        Err(AdError::Ldap { code: 49, .. }) => return Ok(None),
        Err(e) => return Err(e),
    }
    let tenants = get_auth_tenants(db).await?;
    let tenant = find_tenant_for_dn(&tenants, &dn);
    let is_admin = crate::ad::admins::test_school_owner_admin(db, sam, &dn, Some(svc)).await?;
    let mut is_teacher = false;
    if let Some(t) = &tenant {
        let tou = t.s("adTeacherOu");
        if !tou.is_empty() {
            let o = normalize_dn(&tou);
            if normalize_dn(&dn).ends_with(&format!(",{o}")) {
                is_teacher = true;
            }
        }
        let tg = t.s("adTeacherGroup");
        if !is_teacher && !tg.is_empty() {
            is_teacher = test_ad_membership(svc, &dn, &tg).await;
        }
    }
    let name = display_name_of(&u, sam);
    let mut ad_groups = Vec::new();
    if let Some(t) = &tenant {
        for gdn in get_perm_ad_group_dns(db, &t.s("id")).await? {
            if test_ad_membership(svc, &dn, &gdn).await {
                ad_groups.push(gdn);
            }
        }
    }
    let role = if is_admin {
        "admin"
    } else if is_teacher {
        "teacher"
    } else {
        "user"
    };
    let tenant_id = tenant.as_ref().map(|t| t.s("id"));
    let denied = if role != "admin" && tenant_id.is_none() { "Ihr Konto ist keiner Schule (Mandant) zugeordnet. Bitte wenden Sie sich an die Administration.".to_string() } else { String::new() };
    Ok(Some(Access {
        sam: sam.to_string(),
        dn,
        display_name: name,
        mail: entry_get(&u, "mail"),
        tenant_id,
        role: role.into(),
        is_teacher,
        denied,
        ad_groups: Some(ad_groups),
    }))
}

// ---------------------------------------------------------------------------
// Verzeichnis: Suche und Nachschlagen (Admins.ps1)
// ---------------------------------------------------------------------------

/// New-LdapWordFilter: jedes Wort muss in einem der Attribute vorkommen
pub fn new_ldap_word_filter(query: &str, attributes: &[&str]) -> String {
    let words: Vec<&str> = rx(r"\s+").split(query).filter(|w| !w.is_empty()).take(4).collect();
    let mut out = String::new();
    for w in words {
        let ew = convert_to_ldap_filter_value(w);
        out.push_str("(|");
        for a in attributes {
            out.push_str(&format!("({a}=*{ew}*)"));
        }
        out.push(')');
    }
    out
}

/// Verbindung des Aufrufers oder eigene Verbindung des Dienstkontos (`$Svc = $null` → eigene öffnen und wieder schließen)
#[allow(clippy::large_enum_variant)]
pub enum SvcHold<'a> {
    Borrowed(&'a mut BibLdap),
    Owned(BibLdap),
}

impl SvcHold<'_> {
    pub fn get(&mut self) -> &mut BibLdap {
        match self {
            SvcHold::Borrowed(b) => b,
            SvcHold::Owned(o) => o,
        }
    }
    pub async fn done(self) {
        if let SvcHold::Owned(o) = self {
            o.close().await;
        }
    }
}

pub async fn hold_service(svc: Option<&mut BibLdap>) -> Result<SvcHold<'_>, AdError> {
    match svc {
        Some(s) => Ok(SvcHold::Borrowed(s)),
        None => Ok(SvcHold::Owned(new_bib_ldap_service_connection().await?)),
    }
}

fn sort_by_name_take(mut v: Vec<Obj>, n: usize) -> Vec<Obj> {
    v.sort_by_key(|a| a.s("name").to_lowercase());
    v.truncate(n);
    v
}

/// Search-DirectoryUsers: [{ sam, name, mail }]
pub async fn search_directory_users(query: &str, max: usize, svc: Option<&mut BibLdap>) -> Result<Vec<Obj>, AdError> {
    let q = net_trim(query).to_string();
    let base = cfg_s(&cfg(), "Auth.Ad.BaseDn");
    let mut h = hold_service(svc).await?;
    let filter = format!(
        "(&(objectCategory=person)(objectClass=user)(!(userAccountControl:1.2.840.113556.1.4.803:=2)){})",
        new_ldap_word_filter(&q, &["sAMAccountName", "displayName", "cn", "mail"])
    );
    let rows = invoke_bib_ldap_search(h.get(), &base, &filter, &["sAMAccountName", "displayName", "mail"], "Subtree", max).await;
    h.done().await;
    let mut res = Vec::new();
    for r in rows? {
        let sam = entry_get(&r, "samaccountname").to_lowercase();
        if !cmatch(&sam, r"^[\p{L}0-9][\p{L}0-9._-]{0,63}$") {
            continue;
        }
        let name = entry_get(&r, "displayname");
        res.push(crate::obj! {"sam" => sam.clone(), "name" => if name.is_empty() { sam.clone() } else { name }, "mail" => entry_get(&r, "mail")});
    }
    Ok(sort_by_name_take(res, max + 1))
}

/// Search-DirectoryGroups: [{ dn, name, description }]
pub async fn search_directory_groups(query: &str, max: usize, svc: Option<&mut BibLdap>) -> Result<Vec<Obj>, AdError> {
    let q = net_trim(query).to_string();
    let base = cfg_s(&cfg(), "Auth.Ad.BaseDn");
    let mut h = hold_service(svc).await?;
    let filter = format!("(&(objectCategory=group)(groupType:1.2.840.113556.1.4.803:=2147483648){})", new_ldap_word_filter(&q, &["cn", "sAMAccountName"]));
    let rows = invoke_bib_ldap_search(h.get(), &base, &filter, &["cn", "sAMAccountName", "description"], "Subtree", max).await;
    h.done().await;
    let mut res = Vec::new();
    for r in rows? {
        let mut name = entry_get(&r, "cn");
        if name.is_empty() {
            name = entry_get(&r, "samaccountname");
        }
        res.push(crate::obj! {"dn" => entry_get(&r, "dn"), "name" => name, "description" => entry_get(&r, "description")});
    }
    Ok(sort_by_name_take(res, max + 1))
}

/// Get-DirectoryUser: { sam, name, mail, enabled } oder None
#[derive(Debug, Clone)]
pub struct DirectoryUser {
    pub sam: String,
    pub name: String,
    pub mail: String,
    pub enabled: bool,
}

pub async fn get_directory_user_with(sam: &str, svc: Option<&mut BibLdap>) -> Result<Option<DirectoryUser>, AdError> {
    let mut h = hold_service(svc).await?;
    let u = find_ad_user(h.get(), sam).await;
    h.done().await;
    Ok(u?.map(|u| DirectoryUser { name: display_name_of(&u, sam), mail: entry_get(&u, "mail"), enabled: uac_of(&u) & 2 == 0, sam: sam.to_string() }))
}

/// Get-DirectoryUser (eigene Verbindung des Dienstkontos)
pub async fn get_directory_user(sam: &str) -> Result<Option<DirectoryUser>, AdError> {
    get_directory_user_with(sam, None).await
}

/// Get-DirectoryGroup: { dn, name, security } oder None
pub async fn get_directory_group(dn: &str, svc: Option<&mut BibLdap>) -> Result<Option<Obj>, AdError> {
    let mut h = hold_service(svc).await?;
    let rows = invoke_bib_ldap_search(h.get(), dn, "(objectClass=group)", &["cn", "sAMAccountName", "groupType"], "Base", 0).await;
    h.done().await;
    let rows = match rows {
        Ok(r) => r,
        Err(AdError::Op { code: 32, .. }) => return Ok(None),
        Err(e) => return Err(e),
    };
    if rows.len() != 1 {
        return Ok(None);
    }
    let r = &rows[0];
    let gt: i64 = parse_net_int(&entry_get(r, "grouptype")).unwrap_or(0);
    let mut name = entry_get(r, "cn");
    if name.is_empty() {
        name = entry_get(r, "samaccountname");
    }
    Ok(Some(crate::obj! {"dn" => entry_get(r, "dn"), "name" => name, "security" => (gt & 0x8000_0000) != 0}))
}

/// Get-DirectoryGroupMembers: { members: [{ sam, name }], more }
pub async fn get_directory_group_members(group_dn: &str, max: usize, svc: Option<&mut BibLdap>) -> Result<(Vec<Obj>, bool), AdError> {
    let mut list: Vec<Obj> = Vec::new();
    if crate::config::test_ad_enabled(&cfg()) {
        let base = cfg_s(&cfg(), "Auth.Ad.BaseDn");
        let mut h = hold_service(svc).await?;
        let f = format!("(&(objectCategory=person)(objectClass=user)(memberOf:1.2.840.113556.1.4.1941:={}))", convert_to_ldap_filter_value(group_dn));
        let rows = invoke_bib_ldap_search(h.get(), &base, &f, &["sAMAccountName", "displayName"], "Subtree", max).await;
        h.done().await;
        for r in rows? {
            let sam = entry_get(&r, "samaccountname").to_lowercase();
            let name = entry_get(&r, "displayname");
            list.push(crate::obj! {"sam" => sam.clone(), "name" => if name.is_empty() { sam } else { name }});
        }
    }
    let more = list.len() > max;
    Ok((sort_by_name_take(list, max), more))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters() {
        assert_eq!(convert_to_ldap_filter_value("a*(b)\\"), "a\\2a\\28b\\29\\5c");
        assert_eq!(new_ldap_word_filter(" max  mu ", &["cn", "mail"]), "(|(cn=*max*)(mail=*max*))(|(cn=*mu*)(mail=*mu*))");
        let t = vec![crate::obj! {"id" => "a", "adUserOu" => "OU=A,DC=x"}, crate::obj! {"id" => "b", "adUserOu" => "OU=B,OU=A,DC=x"}];
        assert_eq!(find_tenant_for_dn(&t, "CN=u,OU=B,OU=A,DC=x").unwrap().s("id"), "b");
        assert_eq!(find_tenant_for_dn(&t, "CN=u,OU=A,DC=x").unwrap().s("id"), "a");
        assert!(find_tenant_for_dn(&t, "CN=u,DC=x").is_none());
        assert!(test_ad_failover_error(&AdError::Net("x".into())));
        assert!(!test_ad_failover_error(&ldap_err(49, "")));
        assert!(test_ad_server_down_error(&ldap_err(81, "")));
        assert_eq!(format_ad_error(&ldap_err(49, "data 52e")), "LDAP 49: The supplied credential is invalid. (data 52e)");
    }
}
