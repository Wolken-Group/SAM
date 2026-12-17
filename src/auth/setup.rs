//! Temporäres Einrichtungskonto (Setup.ps1)

use crate::auth::session::{remove_bib_session, remove_sessions_where, set_session_cookie, Access};
use crate::db::{write_audit, write_audit_system, Db};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::state::st;
use crate::util::{Obj, RowExt};
use base64::Engine;
use rand::Rng;
use serde_json::{json, Value};

pub const SETUP_SAM: &str = "einrichtung";
pub const SETUP_VALID_DAYS: i64 = 7;
/// Runden für neue Kennwort-Hashes (Empfehlung für PBKDF2-HMAC-SHA256: 600 000). Gespeicherte Hashes nennen ihre Rundenzahl
/// selbst und bleiben gültig; lokale Konten werden bei der nächsten Anmeldung auf den aktuellen Wert umgerechnet.
pub const PBKDF2_ITERATIONS: u32 = 600000;
pub const SETUP_MIN_PASSWORD_LENGTH: usize = 12;

/// New-SetupPassword: 4 Blöcke zu 5 Zeichen aus einem Alphabet ohne leicht verwechselbare Zeichen
pub fn new_setup_password() -> String {
    let alpha: Vec<char> = "abcdefghjkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789".chars().collect();
    let mut rng = rand::rngs::OsRng;
    let mut s = String::new();
    for i in 0..20 {
        if i > 0 && i % 5 == 0 {
            s.push('-');
        }
        s.push(alpha[rng.gen_range(0..alpha.len())]);
    }
    s
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

/// PBKDF2-Hash im Format pbkdf2-sha256$<Iterationen>$<Salz base64>$<Hash base64>
pub fn new_password_hash(password: &str, iterations: u32) -> String {
    let mut salt = [0u8; 16];
    rand::rngs::OsRng.fill(&mut salt);
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(password.as_bytes(), &salt, iterations, &mut out);
    format!("pbkdf2-sha256${}${}${}", iterations, b64().encode(salt), b64().encode(out))
}

pub fn new_setup_password_hash(password: &str) -> String {
    new_password_hash(password, PBKDF2_ITERATIONS)
}

/// Test-SetupPasswordHash (gleiches Format auch für lokale Konten und den Notfallzugang)
pub fn test_password_hash(password: &str, stored: &str) -> bool {
    if stored.is_empty() {
        return false;
    }
    let p: Vec<&str> = stored.split('$').collect();
    if p.len() != 4 || p[0] != "pbkdf2-sha256" {
        return false;
    }
    let it = match crate::util::try_parse_int(p[1]) {
        Some(n) if (10000..=10000000).contains(&n) => n as u32,
        _ => return false,
    };
    let salt = match b64().decode(p[2].trim()) {
        Ok(s) => s,
        Err(_) => return false,
    };
    let want = match b64().decode(p[3].trim()) {
        Ok(s) => s,
        Err(_) => return false,
    };
    if want.is_empty() {
        return false;
    }
    let mut got = vec![0u8; want.len()];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(password.as_bytes(), &salt, it, &mut got);
    subtle::ConstantTimeEq::ct_eq(&got[..], &want[..]).into()
}

/// Rundenzahl eines gespeicherten Hashes (None = unbekanntes Format)
pub fn password_hash_iterations(stored: &str) -> Option<u32> {
    let p: Vec<&str> = stored.split('$').collect();
    if p.len() != 4 || p[0] != "pbkdf2-sha256" {
        return None;
    }
    crate::util::try_parse_int(p[1]).and_then(|n| u32::try_from(n).ok())
}

/// PBKDF2 ist absichtlich langsam: im Blocking-Pool rechnen
pub async fn test_password_hash_async(password: &str, stored: &str) -> bool {
    let (p, s) = (password.to_string(), stored.to_string());
    tokio::task::spawn_blocking(move || test_password_hash(&p, &s)).await.unwrap_or(false)
}
pub async fn new_password_hash_async(password: &str, iterations: u32) -> String {
    let p = password.to_string();
    tokio::task::spawn_blocking(move || new_password_hash(&p, iterations)).await.unwrap_or_default()
}

/// Rechenzeit einer Kennwortprüfung aufwenden, obwohl es kein Konto gibt: ohne Active Directory verriete sonst die Antwortzeit,
/// welche Anmeldenamen als lokale Konten existieren (vorhandene Konten kosten eine PBKDF2-Prüfung, unbekannte Namen nichts).
pub async fn burn_password_check(password: &str) {
    static DUMMY: once_cell::sync::Lazy<String> = once_cell::sync::Lazy::new(|| new_password_hash("kein-solches-konto", PBKDF2_ITERATIONS));
    let p = password.to_string();
    let _ = tokio::task::spawn_blocking(move || test_password_hash(&p, &DUMMY)).await;
}

/// Get-SetupAccountRow
pub async fn get_setup_account_row(db: &mut Db) -> ApiResult<Option<Obj>> {
    db.row("SELECT sam, state, password_hash, must_change, created_at, expires_at, last_login, closed_at, closed_by, closed_reason, (state = 'open' AND expires_at > now()) AS usable FROM setup_account WHERE id = 1", &params! {}).await
}

/// Test-SetupAccountOpen (Fehler zählen als „nein“)
pub async fn test_setup_account_open(db: &mut Db) -> bool {
    match db.scalar("SELECT EXISTS (SELECT 1 FROM setup_account WHERE state = 'open' AND expires_at > now())", &params! {}).await {
        Ok(c) => c.as_bool(),
        Err(_) => false,
    }
}

/// Test-SetupFreshDatabase
pub async fn test_setup_fresh_database(db: &mut Db) -> ApiResult<bool> {
    Ok(db
        .scalar("SELECT NOT EXISTS (SELECT 1 FROM tenants) AND NOT EXISTS (SELECT 1 FROM users) AND NOT EXISTS (SELECT 1 FROM admin_grants) AND NOT EXISTS (SELECT 1 FROM setup_account) AND NOT EXISTS (SELECT 1 FROM local_accounts)", &params! {})
        .await?
        .as_bool())
}

/// Remove-SetupSessions
pub fn remove_setup_sessions() -> usize {
    remove_sessions_where(|s| s.is_setup)
}

/// Close-SetupAccount: `true`, wenn es offen war
pub async fn close_setup_account(db: &mut Db, by: &str, reason: &str) -> ApiResult<bool> {
    let done = db
        .scalar(
            "UPDATE setup_account SET state = 'closed', password_hash = NULL, must_change = false, closed_at = now(), closed_by = @by, closed_reason = @reason\nWHERE id = 1 AND state = 'open'\nRETURNING 1",
            &params! {"by" => by, "reason" => reason},
        )
        .await?;
    if done.is_null() {
        return Ok(false);
    }
    db.exec("UPDATE users SET enabled = false WHERE sam = (SELECT sam FROM setup_account WHERE id = 1)", &params! {}).await?;
    st().set_setup_open(false);
    let n = remove_setup_sessions();
    write_audit_system(db, by, "setup.close", SETUP_SAM, Some(json!({ "reason": reason }))).await?;
    crate::log_info!("Temporäres Einrichtungskonto abgeschlossen ({}; durch {}; {} Sitzung(en) beendet).", reason, by, n);
    Ok(true)
}

pub struct SetupLogin {
    pub ok: bool,
    pub access: Option<Access>,
    pub must_change: bool,
}

/// Invoke-SetupLogin: `None` = nicht das Einrichtungskonto
pub async fn invoke_setup_login(db: &mut Db, sam: &str, password: &str) -> Option<SetupLogin> {
    if sam != SETUP_SAM {
        return None;
    }
    let row = match get_setup_account_row(db).await {
        Ok(Some(r)) => r,
        _ => return None,
    };
    if row.s("state") != "open" {
        return None;
    }
    if !test_password_hash_async(password, &row.s("passwordHash")).await {
        if !row.b("usable") {
            return None;
        }
        return Some(SetupLogin { ok: false, access: None, must_change: false });
    }
    if !row.b("usable") {
        return Some(SetupLogin {
            ok: true,
            access: Some(Access { denied: "Das temporäre Einrichtungskonto ist abgelaufen. Ein neues Einmalkennwort vergibt die Serveradministration mit „sudo sam-admin --renew-setup-account“ (Windows: „Run-Bibliothek.ps1 -RenewSetupAccount“, siehe README).".into(), ..Default::default() }),
            must_change: false,
        });
    }
    let _ = db.exec("UPDATE setup_account SET last_login = now() WHERE id = 1", &params! {}).await;
    let access = Access { sam: sam.to_string(), dn: String::new(), display_name: "Temporäre Einrichtung".into(), mail: String::new(), tenant_id: None, role: "admin".into(), is_teacher: false, denied: String::new(), ad_groups: None };
    Some(SetupLogin { ok: true, access: Some(access), must_change: row.b("mustChange") })
}

/// Invoke-SetupAfterAdminLogin
pub async fn invoke_setup_after_admin_login(db: &mut Db, sam: &str) {
    if !st().setup_open() {
        match db.scalar("SELECT state FROM setup_account WHERE id = 1", &params! {}).await {
            Ok(c) if c.as_str() == "open" => {}
            _ => return,
        }
    }
    if let Err(e) = close_setup_account(db, sam, &format!("Erste Anmeldung eines Schulträger-Administrators ({sam})")).await {
        crate::log_error!("Einrichtungskonto konnte nicht abgeschlossen werden: {}", e);
    }
}

const SETUP_MUST_CHANGE_ALLOWED: &[&str] = &["Invoke-ApiMe", "Invoke-ApiLogout", "Invoke-ApiSetupPassword", "Invoke-ApiKinds"];

/// Assert-SetupSession
pub async fn assert_setup_session(req: &mut Req, handler: &str) -> ApiResult<()> {
    let s = req.sess();
    if !req.has_session() || !s.is_setup {
        return Ok(());
    }
    if !test_setup_account_open(&mut req.db).await {
        remove_bib_session(&s.sid);
        set_session_cookie(&mut req.ctx, "", true);
        stop_api!(401, "Das temporäre Einrichtungskonto ist abgeschlossen oder abgelaufen. Bitte mit einem Administratorkonto anmelden.", "auth");
    }
    if s.setup_must_change && !SETUP_MUST_CHANGE_ALLOWED.contains(&handler) {
        stop_api!(403, "Bitte ändern Sie zuerst das Einmalkennwort des Einrichtungskontos.", "setup_password");
    }
    Ok(())
}

/// Get-SetupMeInfo (für /api/me)
pub async fn get_setup_me_info(req: &mut Req) -> Value {
    let s = req.sess();
    if s.role != "admin" {
        return Value::Null;
    }
    let row = match get_setup_account_row(&mut req.db).await {
        Ok(Some(r)) => r,
        _ => return Value::Null,
    };
    if row.s("state") != "open" {
        return Value::Null;
    }
    json!({
        "self": s.is_setup,
        "mustChange": s.is_setup && s.setup_must_change,
        "sam": row.s("sam"),
        "expiresAt": row.v("expiresAt"),
        "usable": row.b("usable"),
        "validDays": SETUP_VALID_DAYS
    })
}

fn in_text(input: &Obj, key: &str) -> String {
    match crate::util::oget(input, key) {
        Value::Null => String::new(),
        v => crate::util::ps_str(&v),
    }
}

/// POST /api/setup/password { current, password }
pub async fn invoke_api_setup_password(req: &mut Req) -> ApiResult<Reply> {
    if !req.sess().is_setup {
        stop_api!(403, "Nur für das temporäre Einrichtungskonto.", "forbidden");
    }
    let input = req.body().await?;
    let cur = in_text(&input, "current");
    let new = in_text(&input, "password");
    let nlen = crate::log::len_utf16(&new);
    if nlen < SETUP_MIN_PASSWORD_LENGTH {
        stop_api!(400, format!("Das neue Kennwort muss mindestens {SETUP_MIN_PASSWORD_LENGTH} Zeichen lang sein."));
    }
    if nlen > 256 {
        stop_api!(400, "Das neue Kennwort ist zu lang.");
    }
    if new.to_lowercase() == cur.to_lowercase() {
        stop_api!(400, "Das neue Kennwort muss sich vom bisherigen unterscheiden.");
    }
    let row = get_setup_account_row(&mut req.db).await?;
    if row.is_none() || !row.b("usable") {
        stop_api!(401, "Das Einrichtungskonto ist abgeschlossen oder abgelaufen.", "auth");
    }
    if !test_password_hash_async(&cur, &row.s("passwordHash")).await {
        crate::auth::bruteforce::register_login_failure(&req.sam(), &req.ip);
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        stop_api!(400, "Das bisherige Kennwort stimmt nicht.");
    }
    let h = new_password_hash_async(&new, PBKDF2_ITERATIONS).await;
    req.db.exec("UPDATE setup_account SET password_hash = @h, must_change = false WHERE id = 1 AND state = 'open'", &params! {"h" => h}).await?;
    req.sess_mut(|s| s.setup_must_change = false);
    let sid = req.sess().sid;
    remove_sessions_where(|s| s.is_setup && s.sid != sid);
    write_audit(req, "setup.password", SETUP_SAM, None, "").await?;
    Ok(crate::api::public::get_me_object(req).await?.into())
}

/// GET /api/setup
pub async fn invoke_api_setup_status(req: &mut Req) -> ApiResult<Reply> {
    let row = match get_setup_account_row(&mut req.db).await? {
        Some(r) => r,
        None => return Ok(json!({ "exists": false }).into()),
    };
    Ok(json!({
        "exists": true,
        "sam": row.s("sam"),
        "state": row.s("state"),
        "usable": row.b("usable"),
        "mustChange": row.b("mustChange"),
        "createdAt": row.v("createdAt"),
        "expiresAt": row.v("expiresAt"),
        "lastLogin": row.v("lastLogin"),
        "closedAt": row.v("closedAt"),
        "closedBy": row.s("closedBy"),
        "closedReason": row.s("closedReason"),
        "self": req.sess().is_setup
    })
    .into())
}

/// POST /api/setup/close
pub async fn invoke_api_setup_close(req: &mut Req) -> ApiResult<Reply> {
    let me = req.sess();
    let ok = close_setup_account(&mut req.db, &me.sam, "Einrichtung in der Oberfläche abgeschlossen").await?;
    if !ok {
        stop_api!(409, "Das Einrichtungskonto ist bereits abgeschlossen.");
    }
    if me.is_setup {
        set_session_cookie(&mut req.ctx, "", true);
    }
    Ok(json!({ "ok": true, "loggedOut": me.is_setup }).into())
}

/// Write-SetupCredentials: Kennwort NUR auf die Standardausgabe
fn write_setup_credentials(password: &str, expires: &crate::db::Cell) {
    let exp = expires.as_ts().map(|t| t.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M").to_string()).unwrap_or_default();
    println!("SAM_SETUP_USER={SETUP_SAM}");
    println!("SAM_SETUP_PASSWORD={password}");
    println!("SAM_SETUP_EXPIRES={exp}");
}

/// Invoke-SetupAccountCli: Exit-Code 0 = angelegt/erneuert, 3 = nicht nötig
pub async fn invoke_setup_account_cli(renew: bool) -> anyhow::Result<i32> {
    let mut db = crate::state::db().await.map_err(|e| anyhow::anyhow!("{e}"))?;
    let pw = new_setup_password();
    let hash = new_password_hash_async(&pw, PBKDF2_ITERATIONS).await;
    let exp;
    if renew {
        let row = get_setup_account_row(&mut db).await?;
        let row = match row {
            Some(r) => r,
            None => {
                crate::log_warn!("Es gibt kein Einrichtungskonto, das erneuert werden könnte (Neuinstallation: --new-setup-account).");
                return Ok(3);
            }
        };
        if row.s("state") != "open" {
            crate::log_warn!("Das Einrichtungskonto ist {} und lässt sich nicht erneuern.", if row.s("state") == "closed" { "abgeschlossen" } else { "für diese (bestehende) Installation nicht vorgesehen" });
            return Ok(3);
        }
        exp = db.scalar(&format!("UPDATE setup_account SET password_hash = @h, must_change = true, expires_at = now() + interval '{SETUP_VALID_DAYS} days' WHERE id = 1 AND state = 'open' RETURNING expires_at"), &params! {"h" => hash}).await?;
        remove_setup_sessions();
        write_audit_system(&mut db, "Kommandozeile", "setup.renew", SETUP_SAM, None).await?;
        crate::log_info!("Einrichtungskonto erneuert (neues Einmalkennwort, gültig {} Tage).", SETUP_VALID_DAYS);
    } else {
        let e = crate::tx!(db, {
            db.exec("LOCK TABLE setup_account IN EXCLUSIVE MODE", &params! {}).await?;
            if !test_setup_fresh_database(&mut db).await? {
                Ok(None)
            } else {
                Ok(Some(db.scalar(&format!("INSERT INTO setup_account (sam, state, password_hash, must_change, expires_at) VALUES (@sam, 'open', @h, true, now() + interval '{SETUP_VALID_DAYS} days') RETURNING expires_at"), &params! {"sam" => SETUP_SAM, "h" => hash}).await?))
            }
        });
        exp = match e {
            Some(x) => x,
            None => {
                crate::log_info!("Kein Einrichtungskonto angelegt: Die Datenbank ist keine Neuinstallation (Schulen, Benutzer, Administratoren oder ein früheres Einrichtungskonto vorhanden).");
                return Ok(3);
            }
        };
        write_audit_system(&mut db, "Installer", "setup.create", SETUP_SAM, None).await?;
        crate::log_info!("Temporäres Einrichtungskonto „{}“ angelegt (gültig {} Tage).", SETUP_SAM, SETUP_VALID_DAYS);
    }
    write_setup_credentials(&pw, &exp);
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_hashes() {
        let t = std::time::Instant::now();
        let h = new_setup_password_hash("Korrekt-Pferd-Batterie");
        eprintln!("PBKDF2 mit {PBKDF2_ITERATIONS} Runden: {} ms", t.elapsed().as_millis());
        assert_eq!(password_hash_iterations(&h), Some(PBKDF2_ITERATIONS));
        assert!(test_password_hash("Korrekt-Pferd-Batterie", &h));
        assert!(!test_password_hash("korrekt-pferd-batterie", &h));
        // ältere Hashes mit weniger Runden bleiben gültig und werden als veraltet erkannt
        let old = new_password_hash("Korrekt-Pferd-Batterie", 310000);
        assert!(test_password_hash("Korrekt-Pferd-Batterie", &old));
        assert_eq!(password_hash_iterations(&old), Some(310000));
        assert_eq!(password_hash_iterations("unbekannt"), None);
        assert!(!test_password_hash("x", ""));
        assert!(!test_password_hash("x", "pbkdf2-sha256$5$AAAA$AAAA"));
    }
}
