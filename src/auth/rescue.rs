//! Notfallzugang der Schulträger-Administration (Rescue.ps1)

use crate::auth::guest::convert_to_guest_ip;
use crate::auth::session::{remove_bib_session, remove_sessions_where, set_session_cookie, Access};
use crate::auth::setup::{new_password_hash_async, new_setup_password, test_password_hash_async, PBKDF2_ITERATIONS};
use crate::db::{write_audit_system, Db};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::util::{Obj, RowExt};
use serde_json::{json, Value};

pub const RESCUE_SAM: &str = "notfall";
const RESCUE_DEFAULT_MINUTES: i64 = 60;
const RESCUE_MIN_MINUTES: i64 = 5;
const RESCUE_MAX_MINUTES: i64 = 1440;
const RESCUE_MAX_FAILURES: i64 = 10;
const RESCUE_MAX_NETS: usize = 20;

fn net_alias(k: &str) -> Option<&'static [&'static str]> {
    match k {
        "lokal" | "local" => Some(&["127.0.0.0/8", "::1/128"]),
        "privat" | "private" => Some(&["127.0.0.0/8", "::1/128", "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "fc00::/7"]),
        _ => None,
    }
}

/// ISO-Zeit (UTC, wie aus der Datenbank) als lokale Zeit „dd.MM.yyyy HH:mm“
pub fn iso_to_local_text(v: &Value) -> String {
    let s = crate::util::ps_str(v);
    match chrono::DateTime::parse_from_rfc3339(&s) {
        Ok(t) => t.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M").to_string(),
        Err(_) => s,
    }
}

/// Get-RescueRow
pub async fn get_rescue_row(db: &mut Db) -> ApiResult<Option<Obj>> {
    db.row(
        r#"SELECT sam, state, activation, password_hash, allow_from::text[] AS allow_from, reason, started_at, started_by, expires_at, failures, logins,
       last_login, last_login_ip, ended_at, ended_by, ended_reason,
       (state = 'active' AND expires_at > now()) AS usable,
       greatest(0, ceil(extract(epoch FROM (expires_at - now())) / 60))::int AS minutes_left
FROM rescue_access WHERE id = 1"#,
        &params! {},
    )
    .await
}

/// Test-RescueActive
pub async fn test_rescue_active(db: &mut Db) -> bool {
    db.scalar("SELECT EXISTS (SELECT 1 FROM rescue_access WHERE state = 'active' AND expires_at > now())", &params! {}).await.map(|c| c.as_bool()).unwrap_or(false)
}

/// Get-RescueClientIp: über einen Proxy ohne TrustProxy ist die echte Adresse unbekannt -> ''
pub fn get_rescue_client_ip(req: &Req) -> String {
    let ip = convert_to_guest_ip(&req.ip);
    if ip.is_empty() {
        return String::new();
    }
    if let Ok(a) = ip.parse::<std::net::IpAddr>() {
        if crate::http::client_ip::is_loopback(&a) && (!req.ctx.header("x-real-ip").is_empty() || !req.ctx.header("x-forwarded-for").is_empty()) {
            return String::new();
        }
    }
    ip
}

/// Test-RescueIpAllowed
pub async fn test_rescue_ip_allowed(db: &mut Db, ip: &str) -> ApiResult<bool> {
    if ip.is_empty() {
        return Ok(false);
    }
    Ok(db.scalar("SELECT coalesce(@ip::inet <<= ANY (allow_from), false) FROM rescue_access WHERE id = 1", &params! {"ip" => ip}).await?.as_bool())
}

/// Remove-RescueSessions
pub fn remove_rescue_sessions() -> usize {
    remove_sessions_where(|s| s.is_rescue)
}

/// Stop-RescueAccess: `true`, wenn er eingeschaltet war
pub async fn stop_rescue_access(db: &mut Db, by: &str, reason: &str) -> ApiResult<bool> {
    let done = db
        .scalar(
            "UPDATE rescue_access SET state = 'ended', password_hash = NULL, ended_at = now(), ended_by = @by, ended_reason = @reason\nWHERE id = 1 AND state = 'active'\nRETURNING 1",
            &params! {"by" => by, "reason" => reason},
        )
        .await?;
    if done.is_null() {
        return Ok(false);
    }
    db.exec("UPDATE users SET enabled = false WHERE sam = @s AND NOT EXISTS (SELECT 1 FROM local_accounts la WHERE la.sam = users.sam)", &params! {"s" => RESCUE_SAM}).await?;
    let n = if crate::state::try_st().is_some() { remove_rescue_sessions() } else { 0 };
    write_audit_system(db, by, "rescue.end", RESCUE_SAM, Some(json!({ "reason": reason, "sessions": n }))).await?;
    crate::log_warn!("Notfallzugang beendet ({}; durch {}; {} Sitzung(en) beendet).", reason, by, n);
    Ok(true)
}

/// Stop-ExpiredRescue (Hauptschleife und Start)
pub async fn stop_expired_rescue(db: &mut Db) -> ApiResult<()> {
    let exp = match db.scalar("SELECT 1 FROM rescue_access WHERE id = 1 AND state = 'active' AND expires_at <= now()", &params! {}).await {
        Ok(c) => c,
        Err(_) => return Ok(()),
    };
    if !exp.is_null() {
        stop_rescue_access(db, "System", "Frist abgelaufen").await?;
    }
    let has = crate::auth::session::all_sessions().iter().any(|s| s.lock().is_rescue);
    if has && !test_rescue_active(db).await {
        remove_rescue_sessions();
    }
    Ok(())
}

pub struct RescueLogin {
    pub ok: bool,
    pub access: Option<Access>,
    pub activation: String,
}

/// Invoke-RescueLogin: `None` = nicht der Notfallzugang
pub async fn invoke_rescue_login(req: &mut Req, sam: &str, password: &str) -> ApiResult<Option<RescueLogin>> {
    if sam != RESCUE_SAM {
        return Ok(None);
    }
    let row = match get_rescue_row(&mut req.db).await {
        Ok(Some(r)) => r,
        _ => return Ok(None),
    };
    if !row.b("usable") {
        return Ok(None);
    }
    let ip = get_rescue_client_ip(req);
    if !test_rescue_ip_allowed(&mut req.db, &ip).await? {
        let shown = if ip.is_empty() { format!("{} (über einen Proxy ohne Server.TrustProxy – echte Adresse unbekannt)", req.ip) } else { ip.clone() };
        crate::log_warn!("Notfallzugang: Anmeldung von {} abgelehnt (Adresse nicht in den erlaubten Netzen).", shown);
        write_audit_system(&mut req.db, RESCUE_SAM, "rescue.fail", RESCUE_SAM, Some(json!({ "ip": req.ip, "why": "network" }))).await?;
        return Ok(Some(RescueLogin { ok: false, access: None, activation: String::new() }));
    }
    if !test_password_hash_async(password, &row.s("passwordHash")).await {
        let fails = req.db.scalar("UPDATE rescue_access SET failures = failures + 1 WHERE id = 1 AND state = 'active' RETURNING failures", &params! {}).await?.as_i64();
        crate::log_warn!("Notfallzugang: falscher Notfallcode von {} ({}/{}).", ip, fails, RESCUE_MAX_FAILURES);
        write_audit_system(&mut req.db, RESCUE_SAM, "rescue.fail", RESCUE_SAM, Some(json!({ "ip": ip, "why": "code", "failures": fails }))).await?;
        if fails >= RESCUE_MAX_FAILURES {
            stop_rescue_access(&mut req.db, "System", &format!("Zu viele Fehlversuche ({fails})")).await?;
        }
        return Ok(Some(RescueLogin { ok: false, access: None, activation: String::new() }));
    }
    req.db.exec("UPDATE rescue_access SET logins = logins + 1, last_login = now(), last_login_ip = @ip WHERE id = 1", &params! {"ip" => ip.clone()}).await?;
    crate::log_warn!("Notfallzugang: Anmeldung von {} (Zugang bis {}).", ip, iso_to_local_text(&row.v("expiresAt")));
    write_audit_system(&mut req.db, RESCUE_SAM, "rescue.login", RESCUE_SAM, Some(json!({ "ip": ip }))).await?;
    let access = Access { sam: sam.to_string(), display_name: "Notfallzugang".into(), role: "admin".into(), ..Default::default() };
    Ok(Some(RescueLogin { ok: true, access: Some(access), activation: row.s("activation") }))
}

/// Assert-RescueSession
pub async fn assert_rescue_session(req: &mut Req) -> ApiResult<()> {
    let s = req.sess();
    if !req.has_session() || !s.is_rescue {
        return Ok(());
    }
    let ip = get_rescue_client_ip(req);
    let ok = req
        .db
        .scalar(
            "SELECT EXISTS (SELECT 1 FROM rescue_access WHERE id = 1 AND state = 'active' AND expires_at > now() AND activation = @a\n               AND @ip::text IS NOT NULL AND @ip::inet <<= ANY (allow_from))",
            &params! {"a" => s.rescue_activation.clone(), "ip" => crate::util::null_if_empty(&ip)},
        )
        .await
        .map(|c| c.as_bool())
        .unwrap_or(false);
    if !ok {
        remove_bib_session(&s.sid);
        set_session_cookie(&mut req.ctx, "", true);
        stop_api!(401, "Der Notfallzugang ist beendet oder abgelaufen. Bitte melden Sie sich mit Ihrem Konto an.", "auth");
    }
    Ok(())
}

/// Get-RescueMeInfo (für /api/me)
pub async fn get_rescue_me_info(req: &mut Req) -> Value {
    let s = req.sess();
    if s.role != "admin" {
        return Value::Null;
    }
    let row = match get_rescue_row(&mut req.db).await {
        Ok(Some(r)) => r,
        _ => return Value::Null,
    };
    if !row.b("usable") {
        return Value::Null;
    }
    json!({
        "self": s.is_rescue,
        "sam": row.s("sam"),
        "expiresAt": row.v("expiresAt"),
        "minutesLeft": row.i("minutesLeft"),
        "startedBy": row.s("startedBy"),
        "reason": row.s("reason"),
        "ad": crate::ad::servers::get_ad_server_summary(&crate::state::cfg())
    })
}

/// GET /api/rescue/hint (ohne Anmeldung)
pub async fn invoke_api_rescue_hint(req: &mut Req) -> ApiResult<Reply> {
    let row = get_rescue_row(&mut req.db).await.ok().flatten();
    let row = match row {
        Some(r) if r.b("usable") => r,
        _ => return Ok(json!({ "active": false }).into()),
    };
    let ip = get_rescue_client_ip(req);
    if !test_rescue_ip_allowed(&mut req.db, &ip).await? {
        return Ok(json!({ "active": false }).into());
    }
    Ok(json!({ "active": true, "sam": row.s("sam"), "expiresAt": row.v("expiresAt") }).into())
}

fn str_array(v: &Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.iter().map(|x| Value::String(crate::util::ps_str(x))).collect()),
        Value::Null => json!([]),
        other => json!([crate::util::ps_str(other)]),
    }
}

/// GET /api/rescue
pub async fn invoke_api_rescue_status(req: &mut Req) -> ApiResult<Reply> {
    let row = get_rescue_row(&mut req.db).await?;
    let events = req.db.rows("SELECT ts AS at, actor, action, details::text AS details FROM audit_log WHERE action LIKE 'rescue.%' ORDER BY id DESC LIMIT 50", &params! {}).await?;
    let row = match row {
        Some(r) => r,
        None => return Ok(json!({ "exists": false, "events": events }).into()),
    };
    Ok(json!({
        "exists": true,
        "sam": row.s("sam"),
        "state": row.s("state"),
        "usable": row.b("usable"),
        "startedAt": row.v("startedAt"),
        "startedBy": row.s("startedBy"),
        "reason": row.s("reason"),
        "expiresAt": row.v("expiresAt"),
        "minutesLeft": row.i("minutesLeft"),
        "allowFrom": str_array(&row.v("allowFrom")),
        "logins": row.i("logins"),
        "failures": row.i("failures"),
        "lastLogin": row.v("lastLogin"),
        "lastLoginIp": row.s("lastLoginIp"),
        "endedAt": row.v("endedAt"),
        "endedBy": row.s("endedBy"),
        "endedReason": row.s("endedReason"),
        "self": req.sess().is_rescue,
        "ad": crate::ad::servers::get_ad_server_summary(&crate::state::cfg()),
        "events": events
    })
    .into())
}

/// POST /api/rescue/end
pub async fn invoke_api_rescue_end(req: &mut Req) -> ApiResult<Reply> {
    let me = req.sess();
    let ok = stop_rescue_access(&mut req.db, &me.sam, "In der Oberfläche beendet").await?;
    if !ok {
        stop_api!(409, "Der Notfallzugang ist bereits beendet.");
    }
    if me.is_rescue {
        set_session_cookie(&mut req.ctx, "", true);
    }
    Ok(json!({ "ok": true, "loggedOut": me.is_rescue }).into())
}

/// Resolve-RescueNetworks
async fn resolve_rescue_networks(db: &mut Db, allow_from: &[String]) -> anyhow::Result<Vec<String>> {
    let mut items: Vec<String> = allow_from.iter().flat_map(|x| crate::util::rx(r"[\s,;]+").split(x).map(|s| s.to_string()).collect::<Vec<_>>()).filter(|s| !s.is_empty()).collect();
    if items.is_empty() {
        items = vec!["privat".into()];
    }
    let mut raw: Vec<String> = Vec::new();
    for x in items {
        match net_alias(&x.to_lowercase()) {
            Some(a) => raw.extend(a.iter().map(|s| s.to_string())),
            None => raw.push(x),
        }
    }
    let rows = db
        .rows(
            r#"SELECT x.raw, n::text AS net, family(n) AS fam, masklen(n) AS len
FROM unnest(@nets::text[]) WITH ORDINALITY AS x(raw, ord)
LEFT JOIN LATERAL (SELECT bib_try_cidr(x.raw) AS n) c ON true
ORDER BY x.ord"#,
            &params! {"nets" => raw},
        )
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut set = std::collections::BTreeSet::new();
    for r in rows {
        if r.is_null("net") {
            anyhow::bail!("„{}“ ist keine gültige Adresse und kein gültiges Netz (Beispiele: privat, lokal, 10.20.0.0/16, 192.168.5.17).", r.s("raw"));
        }
        let min = if r.i("fam") == 6 { 7 } else { 8 };
        if r.i("len") < min {
            anyhow::bail!("„{}“ ist zu groß (IPv4 mindestens /8, IPv6 mindestens /7).", r.s("raw"));
        }
        set.insert(r.s("net"));
    }
    if set.len() > RESCUE_MAX_NETS {
        anyhow::bail!("Höchstens {} Netze.", RESCUE_MAX_NETS);
    }
    Ok(set.into_iter().collect())
}

/// Invoke-RescueCli: Exit-Codes wie im Original
pub async fn invoke_rescue_cli(action: &str, minutes: i64, allow_from: &[String], reason: &str) -> anyhow::Result<i32> {
    let mut db = crate::state::db().await.map_err(|e| anyhow::anyhow!("{e}"))?;
    if db.scalar("SELECT 1 FROM rescue_access LIMIT 1", &params! {}).await.is_err() {
        anyhow::bail!("Die Datenbank kennt den Notfallzugang noch nicht (Schema 24). Bitte zuerst db/schema.sql einspielen.");
    }
    let os_user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
    let who = if os_user.is_empty() { "Kommandozeile".to_string() } else { format!("Kommandozeile ({os_user})") };
    match action {
        "Status" => {
            let row = get_rescue_row(&mut db).await?;
            match row {
                Some(r) if r.b("usable") => {
                    let nets: Vec<String> = match r.v("allowFrom") {
                        Value::Array(a) => a.iter().map(crate::util::ps_str).collect(),
                        _ => vec![],
                    };
                    crate::log_info!(
                        "Notfallzugang: EIN bis {} (noch {} Min.), Netze {}, Anmeldungen {}, Fehlversuche {}",
                        iso_to_local_text(&r.v("expiresAt")),
                        r.i("minutesLeft"),
                        nets.join(", "),
                        r.i("logins"),
                        r.i("failures")
                    );
                    Ok(0)
                }
                other => {
                    crate::log_info!("Notfallzugang: aus.");
                    if let Some(r) = other {
                        if r.s("state") == "ended" {
                            crate::log_info!("Zuletzt beendet: {} ({})", r.s("endedAt"), r.s("endedReason"));
                        }
                    }
                    Ok(3)
                }
            }
        }
        "End" => {
            if stop_rescue_access(&mut db, &who, "Auf dem Server beendet (--rescue-end)").await? {
                return Ok(0);
            }
            crate::log_info!("Der Notfallzugang war nicht eingeschaltet.");
            Ok(3)
        }
        _ => {
            let minutes = if minutes <= 0 { RESCUE_DEFAULT_MINUTES } else { minutes };
            if !(RESCUE_MIN_MINUTES..=RESCUE_MAX_MINUTES).contains(&minutes) {
                anyhow::bail!("--rescue-minutes muss zwischen {} und {} liegen.", RESCUE_MIN_MINUTES, RESCUE_MAX_MINUTES);
            }
            if crate::log::len_utf16(reason) > 500 {
                anyhow::bail!("--rescue-reason ist zu lang (höchstens 500 Zeichen).");
            }
            let nets = resolve_rescue_networks(&mut db, allow_from).await?;
            let code = new_setup_password();
            let hash = new_password_hash_async(&code, PBKDF2_ITERATIONS).await;
            let act = crate::util::new_random_token();
            let exp = db
                .scalar(
                    r#"INSERT INTO rescue_access (id, sam, state, activation, password_hash, allow_from, reason, started_at, started_by, expires_at, failures, logins,
                           last_login, last_login_ip, ended_at, ended_by, ended_reason)
VALUES (1, @sam, 'active', @act, @h, @nets::cidr[], @reason, now(), @by, now() + make_interval(mins => @m), 0, 0, NULL, NULL, NULL, NULL, NULL)
ON CONFLICT (id) DO UPDATE SET sam = EXCLUDED.sam, state = 'active', activation = EXCLUDED.activation, password_hash = EXCLUDED.password_hash,
    allow_from = EXCLUDED.allow_from, reason = EXCLUDED.reason, started_at = now(), started_by = EXCLUDED.started_by, expires_at = EXCLUDED.expires_at,
    failures = 0, logins = 0, last_login = NULL, last_login_ip = NULL, ended_at = NULL, ended_by = NULL, ended_reason = NULL
RETURNING expires_at"#,
                    &params! {"sam" => RESCUE_SAM, "act" => act, "h" => hash, "nets" => nets.clone(), "reason" => reason, "by" => who.clone(), "m" => minutes as i32},
                )
                .await?;
            write_audit_system(&mut db, &who, "rescue.start", RESCUE_SAM, Some(json!({ "minutes": minutes, "allowFrom": nets, "reason": reason }))).await?;
            crate::log_warn!("Notfallzugang eingeschaltet für {} Minuten (Netze: {}). Anmeldung mit „{}“ und dem angezeigten Notfallcode.", minutes, nets.join(", "), RESCUE_SAM);
            let exp_text = exp.as_ts().map(|t| t.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M").to_string()).unwrap_or_default();
            println!("SAM_RESCUE_USER={RESCUE_SAM}");
            println!("SAM_RESCUE_CODE={code}");
            println!("SAM_RESCUE_EXPIRES={exp_text}");
            println!("SAM_RESCUE_ALLOW={}", nets.join(","));
            Ok(0)
        }
    }
}
