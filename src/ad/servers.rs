//! Mehrere Domänencontroller: Statusanzeige, Verbindungstest je Server, Ausfall-Merker zurücksetzen (Api.AdServers.ps1).

use super::ldap::{format_ad_error, invoke_bib_ldap_search, open_bib_ldap_server, test_ad_tcp_connect, AdError, AD_SERVER_STATE};
use crate::config::{cfg_b, cfg_i, cfg_s, convert_ad_server_entry, get_ad_server_list, test_ad_enabled, AdServer};
use crate::db::write_audit;
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::state::cfg;
use crate::util::*;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::time::Instant;

/// Format-AdIsoTime
pub fn format_ad_iso_time(v: Option<DateTime<Utc>>) -> Value {
    match v {
        Some(t) => json!(iso_utc(&t)),
        None => Value::Null,
    }
}

/// Get-AdServerStatusList: Zustand je Domänencontroller aus dem Speicher
pub fn get_ad_server_status_list(c: &Value) -> Vec<Obj> {
    let st = AD_SERVER_STATE.lock();
    let now = Utc::now();
    let mut list = Vec::new();
    for s in get_ad_server_list(c) {
        let tls = if s.ssl {
            "Ssl"
        } else if s.start_tls {
            "StartTls"
        } else {
            "None"
        };
        let mut o = crate::obj! {
            "host" => s.host.clone(), "port" => s.port, "tls" => tls, "position" => s.index + 1, "preferred" => s.index == 0,
            "current" => st.current == s.key, "state" => "unknown", "skippedUntil" => Value::Null, "lastOk" => Value::Null, "lastMs" => Value::Null,
            "lastError" => Value::Null, "lastErrorAt" => Value::Null, "failures" => 0
        };
        if let Some(e) = st.servers.get(&s.key) {
            if e.down_until.map(|d| d > now).unwrap_or(false) {
                o.insert("state".into(), json!("down"));
                o.insert("skippedUntil".into(), format_ad_iso_time(e.down_until));
            } else if e.last_ok_at.is_some() && (e.last_error_at.is_none() || e.last_ok_at >= e.last_error_at) {
                o.insert("state".into(), json!("ok"));
            } else if e.last_error_at.is_some() {
                o.insert("state".into(), json!("error"));
            }
            o.insert("lastOk".into(), format_ad_iso_time(e.last_ok_at));
            o.insert("lastMs".into(), json!(e.last_ms));
            o.insert("lastError".into(), if e.last_error.is_empty() { Value::Null } else { json!(e.last_error) });
            o.insert("lastErrorAt".into(), format_ad_iso_time(e.last_error_at));
            o.insert("failures".into(), json!(e.failures));
        }
        list.push(o);
    }
    list
}

/// Letzter Fehler unter den ausgefallenen Servern: "host:port – Fehler"
pub fn last_bad_error(l: &[Obj]) -> (Value, Value) {
    let mut bad: Vec<&Obj> = l.iter().filter(|x| ["down", "error"].contains(&x.s("state").as_str())).collect();
    bad.sort_by_key(|b| std::cmp::Reverse(b.s("lastErrorAt")));
    match bad.first() {
        Some(e) => (json!(format!("{}:{} – {}", e.s("host"), e.s("port"), e.s("lastError"))), e.v("lastErrorAt")),
        None => (Value::Null, Value::Null),
    }
}

/// Get-AdServerSummary: Kurzfassung für die Leiste des Notfallzugangs
pub fn get_ad_server_summary(c: &Value) -> Value {
    if !test_ad_enabled(c) {
        return json!({ "enabled": false, "total": 0, "ok": 0, "down": 0, "unknown": 0, "lastError": null });
    }
    let l = get_ad_server_status_list(c);
    let (err, _) = last_bad_error(&l);
    json!({
        "enabled": true,
        "total": l.len(),
        "ok": l.iter().filter(|x| x.s("state") == "ok").count(),
        "down": l.iter().filter(|x| ["down", "error"].contains(&x.s("state").as_str())).count(),
        "unknown": l.iter().filter(|x| x.s("state") == "unknown").count(),
        "lastError": err
    })
}

pub async fn invoke_api_ad_servers(req: &mut Req) -> ApiResult<Reply> {
    let c = cfg();
    let list = get_ad_server_status_list(&c);
    let mut events = Vec::new();
    match req
        .db
        .rows("SELECT ts, action, target, details::text AS details FROM audit_log WHERE action LIKE 'ad.server.%' ORDER BY ts DESC, id DESC LIMIT 20", &params! {})
        .await
    {
        Ok(rows) => {
            for r in rows {
                let txt = r.s("details");
                let det = if txt.trim().is_empty() { Value::Null } else { serde_json::from_str::<Value>(&txt).unwrap_or_else(|_| json!({})) };
                events.push(json!({ "ts": r.v("ts"), "action": r.s("action"), "target": r.s("target"), "details": det }));
            }
        }
        Err(e) => log_warn!("AD-Serverereignisse nicht lesbar: {e}"),
    }
    Ok(json!({
        "enabled": test_ad_enabled(&c),
        "servers": list,
        "events": events,
        "health": crate::ad::health::get_ad_health(&c),
        "connectTimeoutSeconds": cfg_i(&c, "Auth.Ad.ConnectTimeoutSeconds"),
        "holdSeconds": cfg_i(&c, "Auth.Ad.FailoverHoldSeconds"),
        "timeoutSeconds": cfg_i(&c, "Auth.Ad.TimeoutSeconds")
    })
    .into())
}

fn step(name: &str, ok: bool, ms: u128, message: &str) -> Value {
    json!({ "step": name, "ok": ok, "ms": ms as i64, "message": message })
}

pub async fn invoke_api_ad_server_test(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body_max(16384).await?;
    let raw = input.v("server");
    if !raw.is_object() {
        stop_api!(400, "Server fehlt.");
    }
    let e = match convert_ad_server_entry(&raw) {
        Ok(e) => e,
        Err(m) => stop_api!(400, m),
    };
    let c = cfg();
    let mut shared_port = cfg_i(&c, "Auth.Ad.Port");
    let mut ssl = cfg_b(&c, "Auth.Ad.UseSsl");
    let mut stls = cfg_b(&c, "Auth.Ad.UseStartTls");
    if let Value::Object(sh) = input.v("shared") {
        if !sh.v("port").is_null() {
            if let Some(n) = try_parse_int(&sh.s("port")) {
                if (1..=65535).contains(&n) {
                    shared_port = n as i64;
                }
            }
        }
        if has_key(&sh, "ssl") {
            ssl = sh.b("ssl");
        }
        if has_key(&sh, "startTls") {
            stls = sh.b("startTls");
        }
    }
    let mut port = e.port;
    if port == 0 {
        port = shared_port;
    }
    match e.tls.as_str() {
        "Ssl" => {
            ssl = true;
            stls = false;
        }
        "StartTls" => {
            ssl = false;
            stls = true;
        }
        "None" => {
            ssl = false;
            stls = false;
        }
        _ => {}
    }
    let srv = AdServer {
        host: e.host.clone(),
        port: port.clamp(0, 65535) as u16,
        ssl,
        start_tls: stls,
        tls: e.tls.clone(),
        key: format!("{}:{}", e.host.to_lowercase(), port),
        index: usize::MAX,
        label: format!("{}:{}", e.host, port),
    };
    let tls_label = if ssl {
        "LDAPS"
    } else if stls {
        "STARTTLS"
    } else {
        "unverschlüsselt"
    };
    let mut steps: Vec<Value> = Vec::new();
    let mut result = crate::obj! {"ok" => false, "server" => srv.label.clone(), "tls" => tls_label, "steps" => Value::Null, "dnsHostName" => Value::Null, "namingContext" => Value::Null, "sameDomain" => Value::Null};
    write_audit(req, "ad.server.test", &srv.label, Some(json!({"tls": tls_label})), "").await?;
    let mut ct = cfg_i(&c, "Auth.Ad.ConnectTimeoutSeconds");
    if ct <= 0 {
        ct = 3;
    }
    // 1. TCP
    let sw = Instant::now();
    if let Err(err) = test_ad_tcp_connect(&srv.host, srv.port, ct as u64 * 1000).await {
        steps.push(step("Verbindung (TCP)", false, sw.elapsed().as_millis(), &format_ad_error(&err)));
        result.insert("steps".into(), json!(steps));
        return Ok(result.into());
    }
    steps.push(step("Verbindung (TCP)", true, sw.elapsed().as_millis(), &format!("Port {port} erreichbar.")));
    // 2. TLS + Bind
    let (user, pw) = super::ldap::get_service_account();
    let anon = user.is_empty() || pw.is_empty();
    let sw = Instant::now();
    let step_name = format!("Anmeldung ({tls_label})");
    let mut conn = match open_bib_ldap_server(&srv, &user, &pw, anon).await {
        Ok(cn) => {
            let what = if anon { "Anonym verbunden (kein Dienstkonto eingetragen)." } else { "Dienstkonto angemeldet." };
            steps.push(step(&step_name, true, sw.elapsed().as_millis(), what));
            cn
        }
        Err(err) => {
            let mut m = format_ad_error(&err);
            if matches!(err, AdError::Ldap { code: 49, .. }) {
                m = format!("Server erreichbar, aber das Dienstkonto oder sein Kennwort wird abgelehnt (gilt für die ganze Domäne). {m}");
            }
            steps.push(step(&step_name, false, sw.elapsed().as_millis(), &m));
            result.insert("steps".into(), json!(steps));
            return Ok(result.into());
        }
    };
    // 3. RootDSE
    let sw = Instant::now();
    let base_dn = cfg_s(&c, "Auth.Ad.BaseDn");
    match invoke_bib_ldap_search(&mut conn, "", "(objectClass=*)", &["defaultNamingContext", "dnsHostName"], "Base", 0).await {
        Ok(rd) => {
            if let Some(first) = rd.first() {
                result.insert("dnsHostName".into(), first.get("dnshostname").map(|s| json!(s)).unwrap_or(Value::Null));
                result.insert("namingContext".into(), first.get("defaultnamingcontext").map(|s| json!(s)).unwrap_or(Value::Null));
            }
            let base = normalize_dn(&base_dn);
            let nc_raw = result.s("namingContext");
            let nc = normalize_dn(&nc_raw);
            let mut ok_dom = true;
            let mut msg = format!("Domäne: {}", if nc_raw.is_empty() { "unbekannt".to_string() } else { nc_raw.clone() });
            if !nc.is_empty() && !base.is_empty() {
                let same = base == nc || base.ends_with(&format!(",{nc}"));
                result.insert("sameDomain".into(), json!(same));
                if !same {
                    ok_dom = false;
                    msg.push_str(&format!(" – passt NICHT zum Basis-DN ({base_dn}). Ist das ein Server einer anderen Domäne?"));
                }
            }
            steps.push(step("Domäne (RootDSE)", ok_dom, sw.elapsed().as_millis(), &msg));
        }
        Err(err) => steps.push(step("Domäne (RootDSE)", false, sw.elapsed().as_millis(), &format_ad_error(&err))),
    }
    // 4. Basis-DN lesbar (nur mit Dienstkonto)
    if !anon && !base_dn.is_empty() {
        let sw = Instant::now();
        match invoke_bib_ldap_search(&mut conn, &base_dn, "(objectClass=*)", &["distinguishedName"], "Base", 0).await {
            Ok(r) => steps.push(step("Basis-DN lesen", !r.is_empty(), sw.elapsed().as_millis(), if r.is_empty() { "nicht gefunden" } else { "gefunden" })),
            Err(err) => steps.push(step("Basis-DN lesen", false, sw.elapsed().as_millis(), &format_ad_error(&err))),
        }
    }
    conn.close().await;
    let ok = steps.iter().all(|s| s["ok"].as_bool().unwrap_or(false));
    result.insert("steps".into(), json!(steps));
    result.insert("ok".into(), json!(ok));
    log_info!("AD-Verbindungstest {} durch {}: {}", srv.label, req.sam(), if ok { "erfolgreich" } else { "mit Fehlern" });
    Ok(result.into())
}

pub async fn invoke_api_ad_server_reset(req: &mut Req) -> ApiResult<Reply> {
    let n = {
        let mut st = AD_SERVER_STATE.lock();
        let now = Utc::now();
        let mut n = 0;
        for e in st.servers.values_mut() {
            if e.down_until.map(|d| d > now).unwrap_or(false) {
                n += 1;
            }
            e.down_until = None;
        }
        n
    };
    write_audit(req, "ad.server.reset", "", Some(json!({"released": n})), "").await?;
    log_info!("AD: gemerkte Serverausfälle zurückgesetzt durch {} ({n}).", req.sam());
    Ok(json!({ "ok": true, "released": n }).into())
}
