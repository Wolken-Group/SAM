//! Warnung bei fehlendem oder unerreichbarem Active Directory (AdHealth.ps1).
//!
//! Zustände: off, unknown, ok, degraded, config, down. Grundlage ist der Fail-Over-Zustand aus ldap.rs; ein eigener
//! Hintergrundlauf prüft alle Auth.Ad.HealthCheckSeconds jeden Domänencontroller einzeln. Seitenaufrufe lesen nur den Speicher.

use super::ldap::{format_ad_error, open_bib_ldap_server, register_ad_server_failure, register_ad_server_success, test_ad_failover_error, write_ad_server_event, AdError};
use super::servers::{format_ad_iso_time, get_ad_server_status_list};
use crate::config::{cfg_i, get_ad_server_list, test_ad_enabled};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::state::cfg;
use crate::util::*;
use chrono::{DateTime, Utc};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Default, Clone)]
pub struct AdHealthState {
    pub running: bool,
    pub last_check: Option<DateTime<Utc>>,
    pub last_check_ms: Option<i64>,
    pub config_error: String,
    pub config_error_at: Option<DateTime<Utc>>,
    pub level: String,
    pub public: String,
    pub down_since: Option<DateTime<Utc>>,
    pub last_reminder: Option<DateTime<Utc>>,
    pub check_now: bool,
}

pub static AD_HEALTH: Lazy<Mutex<AdHealthState>> = Lazy::new(|| Mutex::new(AdHealthState::default()));
/// Hintergrundlauf aktiv (entspricht „Handle nicht abgeschlossen“)
pub static LOOP_ALIVE: AtomicBool = AtomicBool::new(false);
/// Hauptprogramm und „Jetzt prüfen“ können gleichzeitig Übergänge auswerten – jede Meldung nur einmal
static TRANSITION_LOCK: Lazy<tokio::sync::Mutex<()>> = Lazy::new(|| tokio::sync::Mutex::new(()));

/// Get-AdHealthInterval: wirksames Prüfintervall in Sekunden (0 = keine Hintergrundprüfung)
pub fn get_ad_health_interval(c: &Value) -> i64 {
    let v = cfg_i(c, "Auth.Ad.HealthCheckSeconds");
    if v <= 0 {
        return 0;
    }
    v.clamp(30, 3600)
}

/// Get-AdHealth: Gesamtzustand aus dem Speicher (keine AD-Verbindung)
pub fn get_ad_health(c: &Value) -> Obj {
    let h = AD_HEALTH.lock().clone();
    let mut out = crate::obj! {
        "state" => "off", "total" => 0, "ok" => 0, "down" => 0, "unknown" => 0, "since" => Value::Null, "lastError" => Value::Null,
        "lastErrorAt" => Value::Null, "lastOkAt" => Value::Null, "checkedAt" => format_ad_iso_time(h.last_check), "configError" => Value::Null,
        "downServers" => json!([]), "intervalSeconds" => get_ad_health_interval(c)
    };
    if !test_ad_enabled(c) {
        return out;
    }
    let l = get_ad_server_status_list(c);
    let bad: Vec<&Obj> = l.iter().filter(|x| ["down", "error"].contains(&x.s("state").as_str())).collect();
    let ok_n = l.iter().filter(|x| x.s("state") == "ok").count();
    out.insert("total".into(), json!(l.len()));
    out.insert("ok".into(), json!(ok_n));
    out.insert("down".into(), json!(bad.len()));
    out.insert("unknown".into(), json!(l.iter().filter(|x| x.s("state") == "unknown").count()));
    out.insert("downServers".into(), json!(bad.iter().map(|b| format!("{}:{}", b.s("host"), b.s("port"))).collect::<Vec<_>>()));
    let (le, lea) = super::servers::last_bad_error(&l);
    out.insert("lastError".into(), le);
    out.insert("lastErrorAt".into(), lea.clone());
    let mut lo: Vec<&Obj> = l.iter().filter(|x| !x.s("lastOk").is_empty()).collect();
    lo.sort_by_key(|b| std::cmp::Reverse(b.s("lastOk")));
    if let Some(f) = lo.first() {
        out.insert("lastOkAt".into(), f.v("lastOk"));
    }
    if !h.config_error.is_empty() {
        out.insert("configError".into(), json!(h.config_error));
    }
    let state = if !l.is_empty() && bad.len() >= l.len() {
        "down"
    } else if !h.config_error.is_empty() {
        "config"
    } else if !bad.is_empty() {
        "degraded"
    } else if ok_n > 0 {
        "ok"
    } else {
        "unknown"
    };
    out.insert("state".into(), json!(state));
    if state == "down" {
        out.insert("since".into(), if h.down_since.is_some() { format_ad_iso_time(h.down_since) } else { lea });
    }
    out
}

/// Get-AdHealthView: was eine angemeldete Person sieht (None = keine Anzeige)
pub async fn get_ad_health_view(req: &mut Req) -> ApiResult<Value> {
    if !req.has_session() || req.sess().guest {
        return Ok(Value::Null);
    }
    let is_owner = req.role() == "admin";
    let mut is_lib = false;
    if !is_owner {
        is_lib = crate::auth::permissions::test_library_admin(req).await.unwrap_or(false);
    }
    if !is_owner && !is_lib {
        return Ok(Value::Null);
    }
    let mut a = get_ad_health(&cfg());
    if is_owner {
        a.insert("audience".into(), json!("owner"));
        return Ok(Value::Object(a));
    }
    let state = a.s("state");
    if state != "down" && state != "config" {
        return Ok(json!({ "state": "hidden", "audience": "library" }));
    }
    Ok(json!({ "state": state, "audience": "library", "since": a.v("since"), "total": a.v("total"), "checkedAt": a.v("checkedAt"), "intervalSeconds": a.v("intervalSeconds") }))
}

/// Invoke-AdHealthCheck: prüft jeden eingetragenen Domänencontroller einmal
pub async fn invoke_ad_health_check() {
    let sw0 = Instant::now();
    let c = cfg();
    if !test_ad_enabled(&c) {
        AD_HEALTH.lock().config_error.clear();
    } else {
        let (user, pw) = super::ldap::get_service_account();
        let anon = user.is_empty() || pw.is_empty();
        let mut cfg_err = String::new();
        for s in get_ad_server_list(&c) {
            let sw = Instant::now();
            let r = if anon { open_bib_ldap_server(&s, "", "", true).await } else { open_bib_ldap_server(&s, &user, &pw, false).await };
            match r {
                Ok(conn) => {
                    conn.close().await;
                    register_ad_server_success(&s, sw.elapsed().as_millis() as i64, true).await;
                }
                Err(err) => {
                    if test_ad_failover_error(&err) {
                        register_ad_server_failure(&s, &format_ad_error(&err)).await;
                    } else {
                        // Der Server hat geantwortet (z. B. falsches Kennwort des Dienstkontos) oder ein Fehler hier am Server
                        if matches!(err, AdError::Ldap { .. } | AdError::Op { .. }) {
                            register_ad_server_success(&s, sw.elapsed().as_millis() as i64, true).await;
                        }
                        if cfg_err.is_empty() {
                            cfg_err = format!("{}: {}", s.label, format_ad_error(&err));
                        }
                    }
                }
            }
        }
        if anon && cfg_err.is_empty() {
            cfg_err = "Das AD-Dienstkonto (Dienstkonto-DN bzw. Kennwort in der Umgebungsvariablen) ist nicht eingetragen – Anmeldung und Abgleich über das AD sind so nicht möglich.".into();
        }
        let mut h = AD_HEALTH.lock();
        if !cfg_err.is_empty() {
            if h.config_error != cfg_err {
                h.config_error_at = Some(Utc::now());
            }
            h.config_error = cfg_err;
        } else {
            h.config_error.clear();
            h.config_error_at = None;
        }
    }
    let mut h = AD_HEALTH.lock();
    h.last_check = Some(Utc::now());
    h.last_check_ms = Some(sw0.elapsed().as_millis() as i64);
}

/// Start-AdHealthLoop: prüft im eingestellten Abstand (erste Prüfung 5 s nach dem Start) und sofort bei CheckNow
pub fn start_ad_health_loop(running: std::sync::Arc<AtomicBool>) {
    LOOP_ALIVE.store(true, Ordering::SeqCst);
    tokio::spawn(async move {
        let mut next = Utc::now() + chrono::Duration::seconds(5);
        while running.load(Ordering::SeqCst) {
            let iv = get_ad_health_interval(&cfg());
            let now = Utc::now();
            let check_now = AD_HEALTH.lock().check_now;
            if check_now || (iv > 0 && now >= next) {
                AD_HEALTH.lock().check_now = false;
                if test_ad_enabled(&cfg()) {
                    AD_HEALTH.lock().running = true;
                    let r = tokio::spawn(invoke_ad_health_check()).await;
                    if let Err(e) = r {
                        log_error!("AD-Prüfung fehlgeschlagen: {e}");
                    }
                    AD_HEALTH.lock().running = false;
                } else {
                    AD_HEALTH.lock().last_check = Some(now);
                }
                next = Utc::now() + chrono::Duration::seconds(iv.max(30));
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        LOOP_ALIVE.store(false, Ordering::SeqCst);
    });
}

/// ConvertTo-AdPublicStatus
pub fn convert_to_ad_public_status(state: &str) -> &'static str {
    match state {
        "off" => "notConfigured",
        "down" | "config" => "unreachable",
        _ => "ok",
    }
}

/// Update-AdHealthTransition: vom Hauptprogramm etwa alle 10 Sekunden (schreibt bei Zustandswechseln ins Protokoll)
pub async fn update_ad_health_transition() {
    let _g = TRANSITION_LOCK.lock().await;
    let a = get_ad_health(&cfg());
    let cur = a.s("state");
    let now = Utc::now();
    enum Ev {
        None,
        Reminder(i64),
        Down,
        Off,
        Config,
        Other { prev: String, mins: i64 },
    }
    let ev = {
        let mut h = AD_HEALTH.lock();
        h.public = convert_to_ad_public_status(&cur).to_string();
        let prev = h.level.clone();
        if cur == "down" && prev == "down" {
            match h.last_reminder {
                Some(lr) if (now - lr).num_seconds() as f64 / 60.0 >= 60.0 => {
                    h.last_reminder = Some(now);
                    let mins = h.down_since.map(|d| ((now - d).num_milliseconds() as f64 / 60000.0).round() as i64).unwrap_or(0);
                    Ev::Reminder(mins)
                }
                _ => Ev::None,
            }
        } else if cur == prev {
            Ev::None
        } else if cur == "unknown" {
            h.level = cur.clone();
            Ev::None
        } else {
            h.level = cur.clone();
            match cur.as_str() {
                "down" => {
                    h.down_since = Some(now);
                    h.last_reminder = Some(now);
                    Ev::Down
                }
                "off" => {
                    h.down_since = None;
                    Ev::Off
                }
                "config" => {
                    h.down_since = None;
                    Ev::Config
                }
                _ => {
                    let mins = if prev == "down" { h.down_since.map(|d| ((now - d).num_milliseconds() as f64 / 60000.0).round() as i64).unwrap_or(0) } else { 0 };
                    h.down_since = None;
                    Ev::Other { prev, mins }
                }
            }
        }
    };
    match ev {
        Ev::None => {}
        Ev::Reminder(mins) => {
            log_warn!("Active Directory: weiterhin kein Domänencontroller erreichbar (seit {mins} Minuten). Letzter Fehler: {}", a.s("lastError"));
        }
        Ev::Down => {
            let total = a.i("total");
            let n = if total == 1 { "Der Domänencontroller ist nicht".to_string() } else { format!("Keiner der {total} Domänencontroller ist") };
            log_warn!(
                "Active Directory: {n} erreichbar – Anmeldung mit Schulkonten und AD-Abgleich sind nicht möglich (lokale Konten und Notfallzugang funktionieren). Letzter Fehler: {}",
                a.s("lastError")
            );
            write_ad_server_event("ad.server.all_down", "", json!({ "total": total, "message": a.s("lastError") })).await;
        }
        Ev::Off => {
            log_warn!("Active Directory ist nicht eingerichtet (kein Domänencontroller eingetragen): Anmeldung nur mit lokalen Konten. Einrichten unter Schulträger → Einstellungen → Active Directory.");
        }
        Ev::Config => {
            log_warn!("Active Directory: Domänencontroller erreichbar, aber die Einrichtung ist fehlerhaft: {}", a.s("configError"));
            write_ad_server_event("ad.server.config", "", json!({ "message": a.s("configError") })).await;
        }
        Ev::Other { prev, mins } => {
            if prev == "down" {
                log_info!("Active Directory ist wieder erreichbar ({} von {} Domänencontrollern; Ausfall etwa {mins} Minuten).", a.i("ok"), a.i("total"));
                write_ad_server_event("ad.server.recovered", "", json!({ "ok": a.i("ok"), "total": a.i("total"), "minutes": mins })).await;
            } else if prev == "config" {
                log_info!("Active Directory: Anmeldung des Dienstkontos funktioniert wieder.");
            }
            if cur == "degraded" {
                let ds: Vec<String> = a.v("downServers").as_array().map(|x| x.iter().map(ps_str).collect()).unwrap_or_default();
                log_warn!("Active Directory: {} von {} Domänencontrollern nicht erreichbar ({}) – Fail-Over aktiv.", a.i("down"), a.i("total"), ds.join(", "));
            }
        }
    }
}

/// Get-AdPublicStatus
pub fn get_ad_public_status() -> String {
    let v = AD_HEALTH.lock().public.clone();
    if ["ok", "unreachable", "notConfigured"].contains(&v.as_str()) {
        v
    } else {
        "ok".into()
    }
}

/// GET /api/ad/status (ohne Anmeldung, vom Router vorab beantwortet)
pub fn ad_public_status_value() -> Value {
    json!({ "status": get_ad_public_status() })
}

/// Invoke-ApiAdPublicStatus (Routentabelle)
pub async fn invoke_api_ad_public_status(_req: &mut Req) -> ApiResult<Reply> {
    Ok(ad_public_status_value().into())
}

/// GET /api/ad/health
pub async fn invoke_api_ad_health(req: &mut Req) -> ApiResult<Reply> {
    let v = get_ad_health_view(req).await?;
    if v.is_null() {
        return Ok(json!({ "state": "hidden" }).into());
    }
    Ok(v.into())
}

/// POST /api/admin/ad/health/check
pub async fn invoke_api_ad_health_check(req: &mut Req) -> ApiResult<Reply> {
    let before = AD_HEALTH.lock().last_check;
    if LOOP_ALIVE.load(Ordering::SeqCst) {
        AD_HEALTH.lock().check_now = true;
        let sw = Instant::now();
        while sw.elapsed() < Duration::from_secs(30) {
            tokio::time::sleep(Duration::from_millis(250)).await;
            let h = AD_HEALTH.lock();
            if !h.check_now && !h.running && h.last_check != before {
                break;
            }
        }
    } else {
        invoke_ad_health_check().await;
    }
    update_ad_health_transition().await;
    let mut v = get_ad_health_view(req).await?;
    let finished = AD_HEALTH.lock().last_check != before;
    if let Value::Object(m) = &mut v {
        m.insert("finished".into(), json!(finished));
    } else {
        v = json!({ "finished": finished });
    }
    Ok(v.into())
}
