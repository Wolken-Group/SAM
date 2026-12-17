//! Benutzerverwaltung einer Schule und Bereinigung von Konten, die im AD nicht mehr vorkommen (Users.ps1).

use crate::config::{cfg_b, cfg_i};
use crate::db::{write_audit, write_audit_db, Db, P};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::mail::{get_mail_mode, test_mail_address, SQL_USER_MAIL};
use crate::state::cfg;
use crate::util::*;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::collections::HashSet;

/// Get-OrphanedAccounts: Konten ohne AD-Eintrag, aber mit offenen Ausleihen
pub async fn get_orphaned_accounts(db: &mut Db, tenant: &str) -> ApiResult<Vec<Obj>> {
    db.rows(
        "SELECT u.sam, u.display_name, to_char(u.missing_since AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY') AS since, count(l.id) AS open_loans
FROM users u JOIN loans l ON l.borrower_sam = u.sam AND l.return_date IS NULL
WHERE u.tenant_id = @t AND u.missing_since IS NOT NULL
GROUP BY u.sam, u.display_name, u.missing_since
ORDER BY u.missing_since, u.display_name",
        &params! { "t" => tenant },
    )
    .await
}

/// Remove-UserAccount (in der Transaktion des Aufrufers); liefert die Zahl anonymisierter Ausleihen
pub async fn remove_user_account(db: &mut Db, sam: &str) -> ApiResult<i64> {
    let open = db.scalar("SELECT 1 FROM loans WHERE borrower_sam = @s AND return_date IS NULL LIMIT 1", &params! { "s" => sam }).await?;
    if !open.is_null() {
        stop_api!(409, "Das Konto hat noch Medien ausgeliehen und kann nicht gelöscht werden.");
    }
    let anon = db.exec("UPDATE loans SET borrower_sam = NULL, borrower_label = '(Konto gelöscht)' WHERE borrower_sam = @s", &params! { "s" => sam }).await? as i64;
    db.exec("DELETE FROM reservations WHERE user_sam = @s", &params! { "s" => sam }).await?;
    db.exec(
        "
UPDATE bookings SET user_sam = NULL, user_label = '(Konto gelöscht)',
    status = CASE WHEN status = 'active' AND ends_at > now() THEN 'cancelled' ELSE status END,
    cancelled_at = CASE WHEN status = 'active' AND ends_at > now() THEN now() ELSE cancelled_at END,
    cancelled_by = CASE WHEN status = 'active' AND ends_at > now() THEN 'system' ELSE cancelled_by END,
    cancel_reason = CASE WHEN status = 'active' AND ends_at > now() THEN 'Konto gelöscht' ELSE cancel_reason END
WHERE user_sam = @s
",
        &params! { "s" => sam },
    )
    .await?;
    db.exec("DELETE FROM perm_grants WHERE subject_type = 'user' AND subject_key = @s", &params! { "s" => sam }).await?;
    db.exec(
        "UPDATE mail_settings SET recipients = (SELECT coalesce(jsonb_agg(e), '[]'::jsonb) FROM jsonb_array_elements(recipients) e WHERE NOT (e->>'type' = 'user' AND e->>'key' = @s)) WHERE recipients @> jsonb_build_array(jsonb_build_object('type', 'user', 'key', @s::text))",
        &params! { "s" => sam },
    )
    .await?;
    db.exec("DELETE FROM mail_outbox WHERE to_sam = @s", &params! { "s" => sam }).await?;
    db.exec("DELETE FROM users WHERE sam = @s", &params! { "s" => sam }).await?;
    Ok(anon)
}

#[derive(Debug, Clone, Default)]
pub struct MissingResult {
    pub marked: i64,
    pub skipped: bool,
    pub message: String,
}

const ABSENT_SQL: &str = "(last_sync IS NULL OR last_sync < now()) AND NOT EXISTS (SELECT 1 FROM local_accounts la WHERE la.sam = users.sam)";

/// Update-MissingAccounts: fehlende Konten markieren (mit Schutz gegen Fehlkonfiguration)
pub async fn update_missing_accounts(db: &mut Db, tenant: &str, seen: i64) -> ApiResult<MissingResult> {
    let c = cfg();
    let max_pct = cfg_i(&c, "Auth.Ad.Cleanup.MaxRemovalPercent");
    let row = db
        .row(
            &format!(
                "
SELECT count(*) FILTER (WHERE enabled) AS active_before,
       count(*) FILTER (WHERE enabled AND missing_since IS NULL AND {ABSENT_SQL}) AS newly_absent
FROM users WHERE tenant_id = @t AND NOT EXISTS (SELECT 1 FROM local_accounts la WHERE la.sam = users.sam)
"
            ),
            &params! { "t" => tenant },
        )
        .await?;
    let active = row.i("activeBefore");
    let absent = row.i("newlyAbsent");
    if absent > 0 && seen == 0 {
        return Ok(MissingResult {
            marked: 0,
            skipped: true,
            message: format!("Schule {tenant}: Das Verzeichnis lieferte keine Konten – es wurde nichts deaktiviert (Auth.Ad.BaseDn und die OU der Schule prüfen)."),
        });
    }
    if active >= 20 && absent * 100 > active * max_pct {
        return Ok(MissingResult {
            marked: 0,
            skipped: true,
            message: format!("Schule {tenant}: {absent} von {active} Konten fehlen im Verzeichnis (mehr als {max_pct} %) – aus Sicherheitsgründen wurde nichts deaktiviert. Bitte AD und OU prüfen."),
        });
    }
    let n = db
        .exec(
            &format!("UPDATE users SET enabled = false, missing_since = coalesce(missing_since, now()) WHERE tenant_id = @t AND {ABSENT_SQL} AND (enabled OR missing_since IS NULL)"),
            &params! { "t" => tenant },
        )
        .await? as i64;
    Ok(MissingResult { marked: n, skipped: false, message: String::new() })
}

#[derive(Debug, Clone, Default)]
pub struct RemoveResult {
    pub deleted: i64,
    pub kept: i64,
}

/// Remove-MissingAccounts: nach der Karenzzeit löschen (je Konto eine eigene Transaktion)
pub async fn remove_missing_accounts(db: &mut Db, tenant: &str) -> ApiResult<RemoveResult> {
    let c = cfg();
    let mut res = RemoveResult {
        kept: db
            .scalar_i64(
                "SELECT count(DISTINCT u.sam) FROM users u JOIN loans l ON l.borrower_sam = u.sam AND l.return_date IS NULL WHERE u.tenant_id = @t AND u.missing_since IS NOT NULL",
                &params! { "t" => tenant },
            )
            .await?,
        ..Default::default()
    };
    if !cfg_b(&c, "Auth.Ad.Cleanup.Enabled") {
        return Ok(res);
    }
    let rows = db
        .rows(
            "
SELECT u.sam, u.display_name FROM users u
WHERE u.tenant_id = @t AND u.missing_since IS NOT NULL AND u.missing_since < now() - make_interval(days => @g)
  AND NOT EXISTS (SELECT 1 FROM loans l WHERE l.borrower_sam = u.sam AND l.return_date IS NULL)
ORDER BY u.missing_since LIMIT 200
",
            &params! { "t" => tenant, "g" => cfg_i(&c, "Auth.Ad.Cleanup.GraceDays") as i32 },
        )
        .await?;
    for u in rows {
        let sam = u.s("sam");
        let r: ApiResult<()> = async {
            db.begin().await?;
            let inner: ApiResult<()> = async {
                let anon = remove_user_account(db, &sam).await?;
                write_audit_db(db, "system", "user.delete.auto", &sam, Some(json!({ "reason": "nicht mehr im Verzeichnis", "anonymizedLoans": anon })), tenant).await?;
                Ok(())
            }
            .await;
            match inner {
                Ok(()) => db.commit().await,
                Err(e) => {
                    db.rollback().await;
                    Err(e)
                }
            }
        }
        .await;
        match r {
            Ok(()) => res.deleted += 1,
            Err(e) => log_warn!("Konto {sam} konnte nicht gelöscht werden: {e}"),
        }
    }
    Ok(res)
}

/// Format-SyncMessage
pub fn format_sync_message(count: i64, tenants: i64, marked: i64, deleted: i64, kept: i64, warnings: &[String]) -> String {
    let mut m = format!("{count} Konten aus {tenants} Mandanten abgeglichen.");
    if marked > 0 {
        m.push_str(&format!(" {marked} Konten fehlen jetzt im Verzeichnis (deaktiviert)."));
    }
    if deleted > 0 {
        m.push_str(&format!(" {deleted} Konten gelöscht."));
    }
    if kept > 0 {
        m.push_str(&format!(" {kept} fehlende Konten bleiben wegen offener Ausleihen bestehen."));
    }
    for w in warnings {
        m.push_str(" WARNUNG: ");
        m.push_str(w);
    }
    m
}

// ---------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------

pub async fn invoke_api_users(req: &mut Req) -> ApiResult<Reply> {
    let tenant = crate::auth::permissions::get_perm_tenant(req).await?;
    let filter = get_query_choice(req.q("filter").as_deref(), &["nomail", "missing", "withloans", "disabled"]);
    let paging = get_paging(req.q("page").as_deref(), req.q("pageSize").as_deref(), 25);
    let search = get_search_clause("u.search_text", &req.qs("q"), "s");
    let mail = SQL_USER_MAIL;
    let wh = match filter.as_str() {
        "nomail" => format!("AND u.enabled AND {mail} IS NULL"),
        "missing" => "AND u.missing_since IS NOT NULL".to_string(),
        "withloans" => "AND EXISTS (SELECT 1 FROM loans l WHERE l.borrower_sam = u.sam AND l.return_date IS NULL)".to_string(),
        "disabled" => "AND NOT u.enabled".to_string(),
        _ => String::new(),
    };
    let mut p = search.params.clone();
    p.extend(params! { "t" => tenant.as_str(), "limit" => paging.size as i32, "offset" => paging.offset as i32 });
    let rows = req
        .db
        .rows(
            &format!(
                "
SELECT u.sam, u.display_name, u.is_teacher, u.enabled, u.mail, u.mail_override, {mail} AS mail_effective, u.mail_optout,
       u.missing_since, u.last_login, o.open_loans,
       ((NOT u.enabled OR u.missing_since IS NOT NULL) AND o.open_loans = 0 AND NOT EXISTS (SELECT 1 FROM local_accounts la WHERE la.sam = u.sam)) AS deletable,
       EXISTS (SELECT 1 FROM local_accounts la WHERE la.sam = u.sam) AS is_local,
       count(*) OVER() AS total
FROM users u
CROSS JOIN LATERAL (SELECT count(*) AS open_loans FROM loans l WHERE l.borrower_sam = u.sam AND l.return_date IS NULL) o
WHERE u.tenant_id = @t {wh} {}
ORDER BY u.display_name, u.sam
LIMIT @limit OFFSET @offset
",
                search.sql
            ),
            &p,
        )
        .await?;
    let mut page = new_page_result(rows, &paging);
    let sum = req
        .db
        .row(
            &format!(
                "
SELECT count(*) AS total, count(*) FILTER (WHERE u.enabled) AS active,
       count(*) FILTER (WHERE u.enabled AND {mail} IS NULL) AS no_mail,
       count(*) FILTER (WHERE u.missing_since IS NOT NULL) AS missing,
       count(*) FILTER (WHERE NOT u.enabled) AS disabled
FROM users u WHERE u.tenant_id = @t
"
            ),
            &params! { "t" => tenant.as_str() },
        )
        .await?;
    let orphans = get_orphaned_accounts(&mut req.db, &tenant).await?;
    let c = cfg();
    if let Value::Object(m) = &mut page {
        m.insert(
            "summary".into(),
            json!({ "total": sum.i("total"), "active": sum.i("active"), "noMail": sum.i("noMail"), "missing": sum.i("missing"), "disabled": sum.i("disabled"), "orphaned": orphans.len() }),
        );
        m.insert("cleanup".into(), json!({ "enabled": cfg_b(&c, "Auth.Ad.Cleanup.Enabled"), "graceDays": cfg_i(&c, "Auth.Ad.Cleanup.GraceDays") }));
        m.insert("mailMode".into(), json!(get_mail_mode()));
    }
    Ok(page.into())
}

pub async fn invoke_api_user_loans(req: &mut Req) -> ApiResult<Reply> {
    let tenant = crate::auth::permissions::get_perm_tenant(req).await?;
    let sam = req.p("sam").to_lowercase();
    let u = req.db.row("SELECT sam, display_name FROM users WHERE sam = @s AND tenant_id = @t", &params! { "s" => sam.as_str(), "t" => tenant.as_str() }).await?;
    let Some(u) = u else {
        stop_api!(404, "Das Konto gehört nicht zu dieser Schule (oder ist unbekannt).");
    };
    let rows = req
        .db
        .rows(
            &format!(
                "
SELECT l.id, l.inv_no, i.title, i.creator, i.item_type, i.cover_id, i.category, l.loan_date, l.due_date, l.renewals, t.max_renewals,
       l.lent_by, coalesce(s.display_name, l.lent_by) AS lent_by_name, l.batch_id, l.group_name,
       (l.due_date - current_date) AS days_left, {} AS loan_days
FROM loans l
JOIN item_full i ON i.inv_no = l.inv_no
JOIN tenants t ON t.id = l.tenant_id
LEFT JOIN users s ON s.sam = l.lent_by
{}
WHERE l.borrower_sam = @s AND l.tenant_id = @t AND l.return_date IS NULL
ORDER BY l.due_date, l.loan_date, l.inv_no
LIMIT 500
",
                crate::domain::SQL_LOAN_DAYS,
                crate::domain::SQL_CAT_JOIN
            ),
            &params! { "s" => sam.as_str(), "t" => tenant.as_str() },
        )
        .await?;
    let can_renew = crate::auth::permissions::test_permission(req, "loans.manage").await?;
    Ok(json!({ "sam": sam, "name": u.s("displayName"), "loans": rows, "canRenew": can_renew }).into())
}

pub async fn invoke_api_user_update(req: &mut Req) -> ApiResult<Reply> {
    let tenant = crate::auth::permissions::get_perm_tenant(req).await?;
    let sam = req.p("sam").to_lowercase();
    let input = req.body().await?;
    let u = req.db.row("SELECT sam FROM users WHERE sam = @s AND tenant_id = @t", &params! { "s" => sam.as_str(), "t" => tenant.as_str() }).await?;
    if u.is_none() {
        stop_api!(404, "Das Konto gehört nicht zu dieser Schule (oder ist unbekannt).");
    }
    let set_override = has_key(&input, "mailOverride");
    let set_optout = has_key(&input, "mailOptout");
    if !set_override && !set_optout {
        stop_api!(400, "Es wurde nichts geändert.");
    }
    let mut over: Option<String> = None;
    if set_override {
        let a = get_in_str(&input, "mailOverride", 254, false, "Mail-Adresse")?;
        if !a.is_empty() {
            if !test_mail_address(&a) {
                stop_api!(400, "Das ist keine gültige Mail-Adresse.");
            }
            over = Some(a);
        }
    }
    let optout = get_in_bool(&input, "mailOptout");
    req.db
        .exec(
            "
UPDATE users SET mail_override = CASE WHEN @so THEN @ov::text ELSE mail_override END, mail_optout = CASE WHEN @sp THEN @op ELSE mail_optout END
WHERE sam = @s AND tenant_id = @t
",
            &params! { "so" => set_override, "ov" => over.clone(), "sp" => set_optout, "op" => optout, "s" => sam.as_str(), "t" => tenant.as_str() },
        )
        .await?;
    let details = json!({
        "mailOverride": if set_override { json!(over.is_some()) } else { Value::Null },
        "mailOptout": if set_optout { json!(optout) } else { Value::Null }
    });
    write_audit(req, "user.update", &sam, Some(details), &tenant).await?;
    let row = req
        .db
        .row(&format!("SELECT u.mail, u.mail_override, {SQL_USER_MAIL} AS mail_effective, u.mail_optout FROM users u WHERE u.sam = @s"), &params! { "s" => sam.as_str() })
        .await?;
    Ok(json!({ "ok": true, "mail": row.v("mail"), "mailOverride": row.v("mailOverride"), "mailEffective": row.v("mailEffective"), "mailOptout": row.v("mailOptout") }).into())
}

pub async fn invoke_api_user_delete(req: &mut Req) -> ApiResult<Reply> {
    let tenant = crate::auth::permissions::get_perm_tenant(req).await?;
    let sam = req.p("sam").to_lowercase();
    if ps_eq(&sam, &req.sam()) {
        stop_api!(409, "Das eigene Konto kann nicht gelöscht werden.");
    }
    let out = tx!(req.db, {
        let u = req
            .db
            .row("SELECT sam, display_name, enabled, missing_since FROM users WHERE sam = @s AND tenant_id = @t FOR UPDATE", &params! { "s" => sam.as_str(), "t" => tenant.as_str() })
            .await?;
        let Some(u) = u else {
            stop_api!(404, "Das Konto gehört nicht zu dieser Schule (oder ist unbekannt).");
        };
        if !req.db.scalar("SELECT 1 FROM local_accounts WHERE sam = @s", &params! { "s" => sam.as_str() }).await?.is_null() {
            stop_api!(409, "Das ist ein lokales Konto. Lokale Konten verwaltet die Schulträger-Administration unter „Benutzerkonten“.");
        }
        if u.b("enabled") && u.is_null("missingSince") {
            stop_api!(409, "Aktive Konten werden nicht von Hand gelöscht. Gelöscht werden nur Konten, die im Active Directory nicht mehr vorkommen oder deaktiviert sind.");
        }
        let open = req.db.scalar_i64("SELECT count(*) FROM loans WHERE borrower_sam = @s AND return_date IS NULL", &params! { "s" => sam.as_str() }).await?;
        if open > 0 {
            stop_api!(409, format!("Das Konto hat noch {open} Medien ausgeliehen. Bitte zuerst zurücknehmen."));
        }
        let anon = remove_user_account(&mut req.db, &sam).await?;
        write_audit(req, "user.delete", &sam, Some(json!({ "anonymizedLoans": anon })), &tenant).await?;
        Ok(json!({ "ok": true, "anonymizedLoans": anon }))
    });
    Ok(out.into())
}

pub async fn invoke_api_users_mail_import(req: &mut Req) -> ApiResult<Reply> {
    let tenant = crate::auth::permissions::get_perm_tenant(req).await?;
    let input = req.body_max(8388608).await?;
    let dry = get_in_bool(&input, "dryRun");
    let csv = in_text(&input, "csv");
    if net_trim(&csv).is_empty() {
        stop_api!(400, "Die CSV-Datei ist leer.");
    }
    let rows = csv_parse(&csv, get_csv_delimiter(&csv));
    let max = cfg_i(&cfg(), "Library.MaxImportRows");
    if rows.len() < 2 {
        stop_api!(400, "Die CSV-Datei enthält keine Datenzeilen (erste Zeile = Spaltenüberschriften).");
    }
    if rows.len() as i64 - 1 > max {
        stop_api!(400, format!("Zu viele Zeilen (maximal {max} pro Import)."));
    }
    let (mut i_sam, mut i_mail) = (-1i64, -1i64);
    for (i, h) in rows[0].iter().enumerate() {
        let n = net_trim(h).to_lowercase();
        if i_sam < 0 && ["benutzername", "anmeldename", "samaccountname", "sam", "login", "benutzer", "konto"].contains(&n.as_str()) {
            i_sam = i as i64;
        }
        if i_mail < 0 && ["e-mail", "email", "mail", "e-mail-adresse", "emailadresse", "mailadresse"].contains(&n.as_str()) {
            i_mail = i as i64;
        }
    }
    if i_sam < 0 || i_mail < 0 {
        stop_api!(400, "Die Spalten 'Benutzername' und 'E-Mail' werden benötigt.");
    }
    let mut errors: Vec<Value> = Vec::new();
    let mut map: IndexMap<String, String> = IndexMap::new();
    for (r, row) in rows.iter().enumerate().skip(1) {
        let line = r + 1;
        let sam = row.get(i_sam as usize).map(|s| net_trim(s).to_lowercase()).unwrap_or_default();
        let mail = row.get(i_mail as usize).map(|s| net_trim(s).to_string()).unwrap_or_default();
        if sam.is_empty() || mail.is_empty() {
            continue;
        }
        if !test_mail_address(&mail) {
            errors.push(json!({ "line": line, "message": format!("Ungültige Mail-Adresse bei '{sam}'.") }));
            continue;
        }
        map.insert(sam, mail);
    }
    let mut known: HashSet<String> = HashSet::new();
    if !map.is_empty() {
        let keys: Vec<String> = map.keys().cloned().collect();
        for u in req.db.rows("SELECT sam FROM users WHERE tenant_id = @t AND sam = ANY(@s)", &params! { "t" => tenant.as_str(), "s" => P::TextArr(keys) }).await? {
            known.insert(u.s("sam"));
        }
    }
    let mut apply: Vec<String> = Vec::new();
    let mut unknown = 0i64;
    for k in map.keys() {
        if known.contains(k) {
            apply.push(k.clone());
        } else {
            unknown += 1;
        }
    }
    if !dry && !apply.is_empty() {
        let mails: Vec<String> = apply.iter().map(|k| map[k].clone()).collect();
        let n_err = errors.len();
        let n_apply = apply.len();
        tx!(req.db, {
            req.db
                .exec(
                    "UPDATE users u SET mail_override = v.m FROM unnest(@sams::text[], @mails::text[]) AS v(s, m) WHERE u.sam = v.s AND u.tenant_id = @t",
                    &params! { "sams" => P::TextArr(apply.clone()), "mails" => P::TextArr(mails), "t" => tenant.as_str() },
                )
                .await?;
            write_audit(req, "users.mail-import", "", Some(json!({ "updated": n_apply, "unknown": unknown, "errors": n_err })), &tenant).await?;
            Ok(())
        });
    }
    Ok(json!({ "ok": errors.is_empty(), "dryRun": dry, "updated": apply.len(), "unknown": unknown, "errors": errors }).into())
}
