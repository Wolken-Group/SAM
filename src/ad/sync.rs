//! Abgleich AD -> Tabelle "users" (Ad.ps1 Sync-AdUsers, Sync-AdUsersOnce, Start-AdSyncAsync).

use super::ldap::{convert_to_ldap_filter_value, format_ad_error, get_perm_ad_group_dns, invoke_bib_ldap_search, new_bib_ldap_service_connection, test_ad_server_down_error, AdError};
use crate::config::{get_ad_server_list, test_ad_enabled};
use crate::db::{Db, P};
use crate::domain::users::{format_sync_message, remove_missing_accounts, update_missing_accounts};
use crate::state::cfg;
use crate::util::*;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct SyncState {
    pub running: bool,
    pub last_start: Option<String>,
    pub last_end: Option<String>,
    pub last_ok: Option<bool>,
    pub last_message: String,
}

impl Default for SyncState {
    fn default() -> Self {
        SyncState { running: false, last_start: None, last_end: None, last_ok: None, last_message: "Noch kein Abgleich ausgeführt.".into() }
    }
}

pub static SYNC_STATE: Lazy<Mutex<SyncState>> = Lazy::new(|| Mutex::new(SyncState::default()));

/// Fehler beim Abgleich: LDAP oder Datenbank
#[derive(Debug)]
pub enum SyncError {
    Ad(AdError),
    Api(crate::error::ApiError),
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SyncError::Ad(e) => write!(f, "{e}"),
            SyncError::Api(e) => write!(f, "{e}"),
        }
    }
}

impl From<AdError> for SyncError {
    fn from(e: AdError) -> Self {
        SyncError::Ad(e)
    }
}
impl From<crate::error::ApiError> for SyncError {
    fn from(e: crate::error::ApiError) -> Self {
        SyncError::Api(e)
    }
}

/// Sync-AdUsers
pub async fn sync_ad_users() -> Result<String, SyncError> {
    if !test_ad_enabled(&cfg()) {
        return Ok("Kein Active Directory eingerichtet – nichts abzugleichen (Anmeldung nur mit lokalen Konten).".into());
    }
    match sync_ad_users_once().await {
        Ok(m) => Ok(m),
        Err(SyncError::Ad(e)) if test_ad_server_down_error(&e) && get_ad_server_list(&cfg()).len() >= 2 => {
            log_warn!("AD-Abgleich: Abbruch während der Abfrage ({}), neuer Versuch mit dem nächsten Domänencontroller.", format_ad_error(&e));
            sync_ad_users_once().await
        }
        Err(e) => Err(e),
    }
}

async fn sync_ad_users_once() -> Result<String, SyncError> {
    let mut db = crate::state::db().await?;
    let mut svc = new_bib_ldap_service_connection().await?;
    let r = sync_inner(&mut db, &mut svc).await;
    svc.close().await;
    db.finish().await;
    r
}

async fn sync_inner(db: &mut Db, svc: &mut super::ldap::BibLdap) -> Result<String, SyncError> {
    let mut count = 0i64;
    let mut tenant_count = 0i64;
    let (mut marked, mut deleted, mut kept) = (0i64, 0i64, 0i64);
    let mut warn: Vec<String> = Vec::new();
    let tenants = db.rows("SELECT id, ad_user_ou, ad_teacher_group, ad_teacher_ou FROM tenants WHERE active AND ad_user_ou <> ''", &params! {}).await?;
    for t in tenants {
        let ou = t.s("adUserOu");
        let mut teacher_dns: HashSet<String> = HashSet::new();
        if !t.s("adTeacherGroup").is_empty() {
            let f = format!("(&(objectCategory=person)(objectClass=user)(memberOf:1.2.840.113556.1.4.1941:={}))", convert_to_ldap_filter_value(&t.s("adTeacherGroup")));
            for m in invoke_bib_ldap_search(svc, &ou, &f, &["distinguishedName"], "Subtree", 0).await? {
                teacher_dns.insert(normalize_dn(&entry(&m, "dn")));
            }
        }
        let teacher_ou = normalize_dn(&t.s("adTeacherOu"));
        let mut perm_members: HashMap<String, Vec<String>> = HashMap::new();
        for gdn in get_perm_ad_group_dns(db, &t.s("id")).await? {
            let gf = format!("(&(objectCategory=person)(objectClass=user)(memberOf:1.2.840.113556.1.4.1941:={}))", convert_to_ldap_filter_value(&gdn));
            for m in invoke_bib_ldap_search(svc, &ou, &gf, &["distinguishedName"], "Subtree", 0).await? {
                perm_members.entry(normalize_dn(&entry(&m, "dn"))).or_default().push(gdn.clone());
            }
        }
        let users = invoke_bib_ldap_search(
            svc,
            &ou,
            "(&(objectCategory=person)(objectClass=user)(sAMAccountName=*))",
            &["sAMAccountName", "displayName", "givenName", "sn", "mail", "userAccountControl"],
            "Subtree",
            0,
        )
        .await?;
        let tenant_id = t.s("id");
        let mut local_sams: HashSet<String> = HashSet::new();
        for ls in db.rows("SELECT sam FROM local_accounts", &params! {}).await? {
            local_sams.insert(ls.s("sam"));
        }
        let done: crate::error::ApiResult<(i64, crate::domain::users::MissingResult)> = async {
            db.begin().await?;
            let r: crate::error::ApiResult<(i64, crate::domain::users::MissingResult)> = async {
                let mut n = 0i64;
                for u in &users {
                    let sam = entry(u, "samaccountname").to_lowercase();
                    if !rx(r"^[\p{L}0-9][\p{L}0-9._-]{0,63}$").is_match(&sam) {
                        continue;
                    }
                    if local_sams.iter().any(|l| ps_eq(l, &sam)) {
                        warn.push(format!("Das AD-Konto '{sam}' heißt wie ein lokales Konto und wurde nicht übernommen."));
                        continue;
                    }
                    let uac = try_parse_int(&entry(u, "useraccountcontrol")).unwrap_or(0);
                    let dn_norm = normalize_dn(&entry(u, "dn"));
                    let is_teacher = teacher_dns.contains(&dn_norm) || (!teacher_ou.is_empty() && dn_norm.ends_with(&format!(",{teacher_ou}")));
                    let mut name = entry(u, "displayname");
                    if name.is_empty() {
                        name = net_trim(&format!("{} {}", entry(u, "givenname"), entry(u, "sn"))).to_string();
                    }
                    if name.is_empty() {
                        name = sam.clone();
                    }
                    let my_groups = perm_members.get(&dn_norm).cloned().unwrap_or_default();
                    db.exec(
                        "INSERT INTO users (sam, tenant_id, display_name, mail, dn, is_teacher, enabled, last_sync, ad_groups)
VALUES (@sam, @tenant, @name, @mail::text, @dn::text, @teacher, @enabled, now(), @adgroups)
ON CONFLICT (sam) DO UPDATE SET tenant_id = EXCLUDED.tenant_id, display_name = EXCLUDED.display_name,
    mail = EXCLUDED.mail, dn = EXCLUDED.dn, is_teacher = EXCLUDED.is_teacher, enabled = EXCLUDED.enabled, last_sync = EXCLUDED.last_sync,
    ad_groups = EXCLUDED.ad_groups, missing_since = NULL",
                        &params! {
                            "sam" => sam.as_str(), "tenant" => tenant_id.as_str(), "name" => name, "mail" => null_if_empty(&entry(u, "mail")),
                            "dn" => null_if_empty(&entry(u, "dn")), "teacher" => is_teacher, "enabled" => (uac & 2) == 0, "adgroups" => P::TextArr(my_groups)
                        },
                    )
                    .await?;
                    n += 1;
                }
                let cl = update_missing_accounts(db, &tenant_id, n).await?;
                Ok((n, cl))
            }
            .await;
            match r {
                Ok(v) => {
                    db.commit().await?;
                    Ok(v)
                }
                Err(e) => {
                    db.rollback().await;
                    Err(e)
                }
            }
        }
        .await;
        let (n, cl) = done?;
        count += n;
        marked += cl.marked;
        if cl.skipped {
            warn.push(cl.message.clone());
            log_warn!("{}", cl.message);
        }
        let del = remove_missing_accounts(db, &tenant_id).await?;
        deleted += del.deleted;
        kept += del.kept;
        tenant_count += 1;
    }
    Ok(format_sync_message(count, tenant_count, marked, deleted, kept, &warn))
}

fn entry(e: &super::ldap::LdapEntry, k: &str) -> String {
    e.get(k).cloned().unwrap_or_default()
}

fn now_iso() -> String {
    iso_utc(&chrono::Utc::now())
}

/// Start-AdSyncAsync: startet den Abgleich im Hintergrund; false, wenn bereits einer läuft
pub fn start_ad_sync_async() -> bool {
    {
        let mut st = SYNC_STATE.lock();
        if st.running {
            return false;
        }
        st.running = true;
        st.last_start = Some(now_iso());
        st.last_message = "läuft …".into();
    }
    tokio::spawn(async {
        let r = tokio::spawn(sync_ad_users()).await;
        let mut st = SYNC_STATE.lock();
        match r {
            Ok(Ok(msg)) => {
                st.last_ok = Some(true);
                st.last_message = msg.clone();
                log_info!("AD-Abgleich: {msg}");
            }
            Ok(Err(e)) => {
                st.last_ok = Some(false);
                st.last_message = e.to_string();
                log_error!("AD-Abgleich fehlgeschlagen: {e}");
            }
            Err(e) => {
                st.last_ok = Some(false);
                st.last_message = e.to_string();
                log_error!("AD-Abgleich fehlgeschlagen: {e}");
            }
        }
        st.last_end = Some(now_iso());
        st.running = false;
    });
    true
}
