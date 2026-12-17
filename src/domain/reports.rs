//! Statistik und Berichte (Reports.ps1)
//!
//! Recht "reports.view": Kennzahlen, Verläufe, Ranglisten ohne Namen von Entleihern. Namen (Überfälligkeitslisten, Konten ohne AD-Eintrag mit
//! Ausleihen) nur mit zusätzlichem Recht "loans.manage". Schulträger sehen alle Schulen zusammen (mit Vergleich je Schule) oder eine einzelne.

use crate::api::public::{get_scope_params, Scope};
use crate::auth::permissions::{assert_permission, test_library_admin, test_permission};
use crate::config::{cfg_at, cfg_b, cfg_i};
use crate::db::{merge_params, write_audit, Params};
use crate::domain::kinds::{get_kind_keys, get_kind_label};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::mail::get_mail_mode;
use crate::state::cfg;
use crate::util::*;
use chrono::{Datelike, Months, NaiveDate};
use serde_json::{json, Value};
use std::collections::HashMap;

/// höchstens fünf Jahre je Auswertung
const REPORT_MAX_DAYS: i64 = 1830;
const SQL_LOCAL_DATE: &str = "AT TIME ZONE 'Europe/Berlin')::date";

struct Period {
    from: String,
    to: String,
}

/// Get-ReportPeriod: Standard sind die letzten zwölf ganzen Monate bis heute
fn get_report_period(req: &Req) -> ApiResult<Period> {
    let from_in = req.qs("from");
    let to_in = req.qs("to");
    let parse = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    let mut to = chrono::Local::now().date_naive();
    if !to_in.is_empty() {
        match parse(&to_in).filter(|_| test_valid_date(&to_in)) {
            Some(d) => to = d,
            None => stop_api!(400, "Ungültiges Enddatum."),
        }
    }
    let mut from = NaiveDate::from_ymd_opt(to.year(), to.month(), 1).and_then(|d| d.checked_sub_months(Months::new(11))).unwrap_or(to);
    if !from_in.is_empty() {
        match parse(&from_in).filter(|_| test_valid_date(&from_in)) {
            Some(d) => from = d,
            None => stop_api!(400, "Ungültiges Anfangsdatum."),
        }
    }
    if from > to {
        stop_api!(400, "Das Anfangsdatum liegt nach dem Enddatum.");
    }
    if (to - from).num_days() > REPORT_MAX_DAYS {
        stop_api!(400, "Der Zeitraum darf höchstens fünf Jahre umfassen.");
    }
    Ok(Period { from: from.format("%Y-%m-%d").to_string(), to: to.format("%Y-%m-%d").to_string() })
}

/// Grundlage der Auswertung: Zeitraum + Mandanten-Geltungsbereich (Parameter @from, @to, @scopeAll, @scopeTenant)
struct ReportContext {
    period: Period,
    scope: Scope,
    p: Params,
}

async fn get_report_context(req: &mut Req) -> ApiResult<ReportContext> {
    let period = get_report_period(req)?;
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    if !scope.all {
        let ex = req.db.scalar("SELECT 1 FROM tenants WHERE id = @t", &params! {"t" => scope.tenant.as_str()}).await?;
        if ex.is_null() {
            stop_api!(404, "Schule nicht gefunden.");
        }
    }
    let p = merge_params(&[&scope.params(), &params! {"from" => period.from.as_str(), "to" => period.to.as_str()}]);
    Ok(ReportContext { period, scope, p })
}

pub async fn invoke_api_report_overview(req: &mut Req) -> ApiResult<Reply> {
    let c = get_report_context(req).await?;
    Ok(report_overview(req, &c).await?.into())
}

async fn report_overview(req: &mut Req, c: &ReportContext) -> ApiResult<Value> {
    let p = &c.p;
    let sp = c.scope.params();
    let scope_all = c.scope.all;
    let can_names = test_permission(req, "loans.manage").await?;
    let is_lib_admin = test_library_admin(req).await?;
    let ld = format!("(l.loan_date {SQL_LOCAL_DATE}");
    let rd = format!("(l.return_date {SQL_LOCAL_DATE}");
    let in_loan_period = format!("{ld} BETWEEN @from::date AND @to::date");
    let in_return_period = format!("l.return_date IS NOT NULL AND {rd} BETWEEN @from::date AND @to::date");
    let db = &mut req.db;

    // --- Bestand ---
    let stock = db.rows("SELECT i.item_type, i.status, count(*) AS n FROM items i WHERE (@scopeAll OR i.tenant_id = @scopeTenant) GROUP BY i.item_type, i.status", &sp).await?;
    let mut items: indexmap::IndexMap<&str, i64> = indexmap::IndexMap::from([("total", 0), ("active", 0), ("defect", 0), ("lost", 0), ("retired", 0)]);
    let mut types: HashMap<String, i64> = HashMap::new();
    for r in &stock {
        let n = r.i("n");
        *items.get_mut("total").unwrap() += n;
        let st = r.s("status").to_lowercase();
        if let Some(x) = items.get_mut(st.as_str()) {
            *x += n;
        }
        if st != "retired" {
            *types.entry(r.s("itemType")).or_insert(0) += n;
        }
    }

    // --- Ausleihen ---
    let loan_kpi = db
        .row(
            &format!(
                "
SELECT count(*) FILTER (WHERE l.return_date IS NULL) AS open_loans,
       count(*) FILTER (WHERE l.return_date IS NULL AND l.due_date < current_date) AS overdue_loans,
       count(*) FILTER (WHERE {in_loan_period}) AS loans_in_period,
       count(*) FILTER (WHERE {in_return_period}) AS returns_in_period,
       count(*) FILTER (WHERE {in_return_period} AND {rd} > l.due_date) AS late_returns,
       round(avg({rd} - {ld}) FILTER (WHERE {in_return_period})::numeric, 1) AS avg_days,
       count(DISTINCT l.borrower_sam) FILTER (WHERE {in_loan_period} AND l.borrower_sam IS NOT NULL) AS borrowers,
       coalesce(sum(l.renewals) FILTER (WHERE {in_loan_period}), 0) AS renewals
FROM loans l WHERE (@scopeAll OR l.tenant_id = @scopeTenant)
"
            ),
            p,
        )
        .await?
        .unwrap_or_default();
    let reservations = db.scalar_i64("SELECT count(*) FROM reservations WHERE status = 'open' AND (@scopeAll OR tenant_id = @scopeTenant)", &sp).await?;

    // --- Kalender ---
    let bk = db
        .row(
            "
SELECT count(DISTINCT b.group_id) FILTER (WHERE b.status = 'active') AS processes,
       coalesce(round((sum(extract(epoch FROM b.ends_at - b.starts_at)) FILTER (WHERE b.status = 'active') / 3600)::numeric, 1), 0) AS item_hours,
       count(DISTINCT b.group_id) FILTER (WHERE b.status = 'cancelled') AS cancelled
FROM bookings b
WHERE (@scopeAll OR b.tenant_id = @scopeTenant) AND (b.starts_at AT TIME ZONE 'Europe/Berlin')::date BETWEEN @from::date AND @to::date
",
            p,
        )
        .await?
        .unwrap_or_default();

    // --- Verlauf je Monat ---
    let timeline = db
        .rows(
            &format!(
                "
WITH months AS (SELECT generate_series(date_trunc('month', @from::date), date_trunc('month', @to::date), interval '1 month')::date AS m),
ln AS (SELECT date_trunc('month', l.loan_date AT TIME ZONE 'Europe/Berlin')::date AS m, count(*) AS n FROM loans l
       WHERE (@scopeAll OR l.tenant_id = @scopeTenant) AND {in_loan_period} GROUP BY 1),
rn AS (SELECT date_trunc('month', l.return_date AT TIME ZONE 'Europe/Berlin')::date AS m, count(*) AS n FROM loans l
       WHERE (@scopeAll OR l.tenant_id = @scopeTenant) AND {in_return_period} GROUP BY 1),
bn AS (SELECT date_trunc('month', b.starts_at AT TIME ZONE 'Europe/Berlin')::date AS m, count(DISTINCT b.group_id) AS n,
              sum(extract(epoch FROM b.ends_at - b.starts_at)) / 3600 AS h
       FROM bookings b WHERE (@scopeAll OR b.tenant_id = @scopeTenant) AND b.status = 'active'
         AND (b.starts_at AT TIME ZONE 'Europe/Berlin')::date BETWEEN @from::date AND @to::date GROUP BY 1)
SELECT to_char(months.m, 'YYYY-MM') AS month, coalesce(ln.n, 0) AS loans, coalesce(rn.n, 0) AS returns,
       coalesce(bn.n, 0) AS bookings, round(coalesce(bn.h, 0)::numeric, 1) AS booking_hours
FROM months LEFT JOIN ln ON ln.m = months.m LEFT JOIN rn ON rn.m = months.m LEFT JOIN bn ON bn.m = months.m
ORDER BY months.m
"
            ),
            p,
        )
        .await?;

    // --- Aufschlüsselungen ---
    let type_stats = db
        .rows(
            &format!(
                "
SELECT i.item_type,
       count(*) FILTER (WHERE {in_loan_period}) AS loans_in_period,
       count(*) FILTER (WHERE l.return_date IS NULL) AS open_loans,
       count(*) FILTER (WHERE l.return_date IS NULL AND l.due_date < current_date) AS overdue
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no
WHERE (@scopeAll OR l.tenant_id = @scopeTenant)
GROUP BY i.item_type
"
            ),
            p,
        )
        .await?;
    let stat_by_type: HashMap<String, &Obj> = type_stats.iter().map(|r| (r.s("itemType").to_lowercase(), r)).collect();
    let mut by_type: Vec<Value> = Vec::new();
    for t in get_kind_keys(Some(&mut *db)).await {
        let s = stat_by_type.get(&t.to_lowercase());
        let n = types.iter().find(|(k, _)| ps_eq(k, &t)).map(|(_, v)| *v).unwrap_or(0);
        if n == 0 && s.is_none() {
            continue;
        }
        by_type.push(json!({
            "type": t, "label": get_kind_label(&t).await, "items": n,
            "loans": s.map(|s| s.i("loansInPeriod")).unwrap_or(0), "open": s.map(|s| s.i("openLoans")).unwrap_or(0), "overdue": s.map(|s| s.i("overdue")).unwrap_or(0)
        }));
    }
    let mut top_items = db
        .rows(
            &format!(
                "
SELECT i.inv_no, i.title, i.item_type, count(*) AS loans
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no
WHERE (@scopeAll OR l.tenant_id = @scopeTenant) AND {in_loan_period}
GROUP BY i.inv_no, i.title, i.item_type ORDER BY count(*) DESC, i.title, i.inv_no LIMIT 10
"
            ),
            p,
        )
        .await?;
    for r in top_items.iter_mut() {
        let l = get_kind_label(&r.s("itemType")).await;
        r.insert("typeLabel".into(), json!(l));
    }
    let top_categories = db
        .rows(
            &format!(
                "
SELECT coalesce(nullif(btrim(i.category), ''), '(ohne Kategorie)') AS category, count(*) AS loans
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no
WHERE (@scopeAll OR l.tenant_id = @scopeTenant) AND {in_loan_period}
GROUP BY 1 ORDER BY count(*) DESC, 1 LIMIT 10
"
            ),
            p,
        )
        .await?;
    let mut top_booked = db
        .rows(
            "
SELECT i.inv_no, i.title, i.item_type, count(DISTINCT b.group_id) AS bookings,
       round((sum(extract(epoch FROM b.ends_at - b.starts_at)) / 3600)::numeric, 1) AS hours
FROM bookings b JOIN item_full i ON i.inv_no = b.inv_no
WHERE (@scopeAll OR b.tenant_id = @scopeTenant) AND b.status = 'active'
  AND (b.starts_at AT TIME ZONE 'Europe/Berlin')::date BETWEEN @from::date AND @to::date
GROUP BY i.inv_no, i.title, i.item_type ORDER BY sum(extract(epoch FROM b.ends_at - b.starts_at)) DESC, i.title LIMIT 10
",
            p,
        )
        .await?;
    for r in top_booked.iter_mut() {
        let l = get_kind_label(&r.s("itemType")).await;
        r.insert("typeLabel".into(), json!(l));
    }

    // --- Vergleich der Schulen (nur Schulträger, alle Schulen) ---
    let mut by_school = Value::Null;
    if scope_all {
        let rows = db
            .rows(
                &format!(
                    "
SELECT t.id, t.short_name, t.name,
       (SELECT count(*) FROM items i WHERE i.tenant_id = t.id AND i.status <> 'retired') AS items,
       (SELECT count(*) FROM loans l WHERE l.tenant_id = t.id AND l.return_date IS NULL) AS open_loans,
       (SELECT count(*) FROM loans l WHERE l.tenant_id = t.id AND l.return_date IS NULL AND l.due_date < current_date) AS overdue,
       (SELECT count(*) FROM loans l WHERE l.tenant_id = t.id AND {in_loan_period}) AS loans,
       (SELECT count(DISTINCT b.group_id) FROM bookings b WHERE b.tenant_id = t.id AND b.status = 'active'
          AND (b.starts_at AT TIME ZONE 'Europe/Berlin')::date BETWEEN @from::date AND @to::date) AS bookings
FROM tenants t WHERE t.active ORDER BY t.short_name
"
                ),
                &params! {"from" => c.period.from.as_str(), "to" => c.period.to.as_str()},
            )
            .await?;
        by_school = json!(rows);
    }

    let notices = get_report_notices(req, c, can_names, is_lib_admin).await?;
    let mut scope_name = "Alle Schulen".to_string();
    if !scope_all {
        scope_name = req.db.scalar_str("SELECT short_name FROM tenants WHERE id = @t", &params! {"t" => c.scope.tenant.as_str()}).await?;
    }
    let kpis = json!({
        "itemsTotal": items["total"], "itemsActive": items["active"], "itemsDefect": items["defect"], "itemsLost": items["lost"], "itemsRetired": items["retired"],
        "openLoans": loan_kpi.i("openLoans"), "overdueLoans": loan_kpi.i("overdueLoans"), "openReservations": reservations,
        "loansInPeriod": loan_kpi.i("loansInPeriod"), "returnsInPeriod": loan_kpi.i("returnsInPeriod"), "lateReturns": loan_kpi.i("lateReturns"),
        "avgLoanDays": loan_kpi.v("avgDays"), "activeBorrowers": loan_kpi.i("borrowers"), "renewals": loan_kpi.i("renewals"),
        "bookings": bk.i("processes"), "bookingItemHours": bk.v("itemHours"), "bookingsCancelled": bk.i("cancelled")
    });
    let conf = cfg();
    Ok(json!({
        "scope": { "all": scope_all, "tenantId": c.scope.tenant, "name": scope_name },
        "period": { "from": c.period.from, "to": c.period.to },
        "canSeeNames": can_names,
        "retention": { "bookingDays": cfg_i(&conf, "Library.Booking.KeepDays"), "anonymizeLoansDays": cfg_i(&conf, "Library.AnonymizeReturnedLoansAfterDays") },
        "kpis": kpis,
        "byType": by_type,
        "timeline": timeline,
        "topItems": top_items,
        "topCategories": top_categories,
        "topBooked": top_booked,
        "bySchool": by_school,
        "notices": notices
    }))
}

/// Get-ReportNotices: Hinweise, die Aufmerksamkeit brauchen (Konten ohne AD-Eintrag mit Ausleihen, wartende Löschungen, Mail-Störungen, Warnungen des Abgleichs)
async fn get_report_notices(req: &mut Req, c: &ReportContext, can_names: bool, is_lib_admin: bool) -> ApiResult<Vec<Value>> {
    let mut list: Vec<Value> = Vec::new();
    let s = c.scope.params();
    let orph = req
        .db
        .rows(
            "
SELECT u.sam, u.display_name, t.short_name AS tenant_name, to_char(u.missing_since AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY') AS since,
       count(l.id) AS open_loans,
       string_agg(i.title || ' (' || i.inv_no || ')', '; ' ORDER BY l.due_date) AS media
FROM users u
JOIN tenants t ON t.id = u.tenant_id
JOIN loans l ON l.borrower_sam = u.sam AND l.return_date IS NULL
JOIN item_full i ON i.inv_no = l.inv_no
WHERE u.missing_since IS NOT NULL AND (@scopeAll OR u.tenant_id = @scopeTenant)
GROUP BY u.sam, u.display_name, t.short_name, u.missing_since
ORDER BY u.missing_since, u.display_name
LIMIT 100
",
            &s,
        )
        .await?;
    if !orph.is_empty() {
        let rows: Vec<Value> = if can_names {
            orph.iter().take(50).map(|o| json!({ "sam": o.v("sam"), "name": o.v("displayName"), "school": o.v("tenantName"), "since": o.v("since"), "loans": o.i("openLoans"), "media": o.v("media") })).collect()
        } else {
            vec![]
        };
        let n = orph.len();
        let text = if n == 1 {
            "1 Konto kommt im AD nicht mehr vor, hat aber noch Medien. Dieses Konto wird nicht gelöscht, bis alles zurückgegeben ist; danach entfernt es der nächste Abgleich automatisch.".to_string()
        } else {
            format!("{n} Konten kommen im AD nicht mehr vor, haben aber noch Medien. Diese Konten werden nicht gelöscht, bis alles zurückgegeben ist; danach entfernt sie der nächste Abgleich automatisch.")
        };
        list.push(json!({ "kind": "orphaned", "level": "warn", "count": n, "title": "Konten nicht mehr im Active Directory, aber noch Medien ausgeliehen", "text": text, "hidden": !can_names, "rows": rows }));
    }
    let pending = req
        .db
        .scalar_i64(
            "
SELECT count(*) FROM users u WHERE u.missing_since IS NOT NULL AND (@scopeAll OR u.tenant_id = @scopeTenant)
  AND NOT EXISTS (SELECT 1 FROM loans l WHERE l.borrower_sam = u.sam AND l.return_date IS NULL)
",
            &s,
        )
        .await?;
    if pending > 0 {
        let conf = cfg();
        let one = pending == 1;
        let mut text = if one { "1 Konto kommt im AD nicht mehr vor und hat keine Medien mehr.".to_string() } else { format!("{pending} Konten kommen im AD nicht mehr vor und haben keine Medien mehr.") };
        if cfg_b(&conf, "Auth.Ad.Cleanup.Enabled") {
            text.push_str(&format!(" {} {} Tage nach dem Verschwinden beim nächsten Abgleich gelöscht.", if one { "Es wird" } else { "Sie werden" }, ps_str(&cfg_at(&conf, "Auth.Ad.Cleanup.GraceDays"))));
        } else {
            text.push_str(" Die automatische Löschung ist ausgeschaltet (Auth.Ad.Cleanup.Enabled).");
        }
        let title = if one { "Ein Konto wartet auf die Löschung" } else { "Konten warten auf die Löschung" };
        list.push(json!({ "kind": "pendingDeletion", "level": "info", "count": pending, "title": title, "text": text, "hidden": false, "rows": [] }));
    }
    if is_lib_admin && !ps_eq(&get_mail_mode(), "Off") {
        let failed = req.db.scalar_i64("SELECT count(*) FROM mail_outbox WHERE status = 'failed' AND created_at > now() - interval '14 days' AND (@scopeAll OR tenant_id = @scopeTenant)", &s).await?;
        if failed > 0 {
            let text = if failed == 1 {
                "1 Mail der letzten 14 Tage ist fehlgeschlagen (z. B. unbekannte Adresse). Details im Bereich Benachrichtigungen unter Gesendete Mails.".to_string()
            } else {
                format!("{failed} Mails der letzten 14 Tage sind fehlgeschlagen (z. B. unbekannte Adresse). Details im Bereich Benachrichtigungen unter Gesendete Mails.")
            };
            list.push(json!({ "kind": "mailFailed", "level": "warn", "count": failed, "title": "E-Mails konnten nicht zugestellt werden", "text": text, "hidden": false, "rows": [] }));
        }
    }
    if req.role() == "admin" {
        let msg = crate::ad::sync::SYNC_STATE.lock().last_message.clone();
        if imatch(&msg, "WARNUNG") {
            list.push(json!({ "kind": "syncWarning", "level": "warn", "count": 1, "title": "Warnung beim letzten AD-Abgleich", "text": msg, "hidden": false, "rows": [] }));
        }
    }
    Ok(list)
}

// ---------------------------------------------------------------------------
// CSV-Export (Semikolon, UTF-8 mit BOM – öffnet sich direkt in Excel)
// ---------------------------------------------------------------------------

/// Zelle wie ConvertTo-CsvCell auf einem Datenbankwert (Dezimalzahlen wie .NET decimal: 2.0 bleibt 2.0)
fn db_csv_cell(v: &Value) -> String {
    match v {
        Value::Number(n) => csv_cell_str(&n.to_string(), ';'),
        other => csv_cell(other, ';'),
    }
}

/// New-CsvResponse
pub fn new_csv_response(header: &[&str], rows: &[Vec<Value>], file_name: &str) -> Reply {
    let mut sb = header.iter().map(|h| csv_cell_str(h, ';')).collect::<Vec<_>>().join(";");
    sb.push_str("\r\n");
    for cells in rows {
        sb.push_str(&cells.iter().map(db_csv_cell).collect::<Vec<_>>().join(";"));
        sb.push_str("\r\n");
    }
    Reply::raw_h(
        "text/csv; charset=utf-8",
        crate::api::staff::utf8_bom(&sb),
        vec![("Content-Disposition".into(), format!("attachment; filename=\"{file_name}\"")), ("Cache-Control".into(), "no-store".into())],
    )
}

pub async fn invoke_api_report_export(req: &mut Req) -> ApiResult<Reply> {
    let kind = get_query_choice(req.q("kind").as_deref(), &["overdue", "loans", "timeline", "top-items", "by-type"]);
    if kind.is_empty() {
        stop_api!(400, "Unbekannte Auswertung.");
    }
    let c = get_report_context(req).await?;
    let in_loan_period = format!("(l.loan_date {SQL_LOCAL_DATE} BETWEEN @from::date AND @to::date");
    let stamp = chrono::Local::now().format("%Y%m%d").to_string();
    let (from, to) = (c.period.from.clone(), c.period.to.clone());
    let mut rows: Vec<Vec<Value>> = Vec::new();
    let header: &[&str];
    let file: String;
    match kind.as_str() {
        "overdue" => {
            assert_permission(req, "loans.manage").await?;
            let r = req
                .db
                .rows(
                    "
SELECT l.inv_no, i.title, i.item_type, l.borrower_label, to_char(l.loan_date AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY') AS loaned,
       to_char(l.due_date, 'DD.MM.YYYY') AS due, (current_date - l.due_date) AS days_over, t.short_name AS school
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no JOIN tenants t ON t.id = l.tenant_id
WHERE l.return_date IS NULL AND l.due_date < current_date AND (@scopeAll OR l.tenant_id = @scopeTenant)
ORDER BY l.due_date, l.inv_no LIMIT 100000
",
                    &c.scope.params(),
                )
                .await?;
            header = &["Inventarnummer", "Titel", "Grundart", "Entleiher", "Ausgeliehen am", "Fällig am", "Tage überfällig", "Schule"];
            for x in &r {
                rows.push(vec![x.v("invNo"), x.v("title"), json!(get_kind_label(&x.s("itemType")).await), x.v("borrowerLabel"), x.v("loaned"), x.v("due"), x.v("daysOver"), x.v("school")]);
            }
            file = format!("ueberfaellig-{stamp}.csv");
        }
        "loans" => {
            assert_permission(req, "loans.manage").await?;
            let r = req
                .db
                .rows(
                    &format!(
                        "
SELECT l.inv_no, i.title, i.item_type, i.category, l.borrower_label, to_char(l.loan_date AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY') AS loaned,
       to_char(l.due_date, 'DD.MM.YYYY') AS due, to_char(l.return_date AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY') AS returned, l.renewals, t.short_name AS school
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no JOIN tenants t ON t.id = l.tenant_id
WHERE (@scopeAll OR l.tenant_id = @scopeTenant) AND {in_loan_period}
ORDER BY l.loan_date, l.inv_no LIMIT 100000
"
                    ),
                    &c.p,
                )
                .await?;
            header = &["Inventarnummer", "Titel", "Grundart", "Kategorie", "Entleiher", "Ausgeliehen am", "Fällig am", "Zurückgegeben am", "Verlängerungen", "Schule"];
            for x in &r {
                rows.push(vec![
                    x.v("invNo"),
                    x.v("title"),
                    json!(get_kind_label(&x.s("itemType")).await),
                    x.v("category"),
                    x.v("borrowerLabel"),
                    x.v("loaned"),
                    x.v("due"),
                    x.v("returned"),
                    x.v("renewals"),
                    x.v("school"),
                ]);
            }
            file = format!("ausleihen-{from}-bis-{to}.csv");
        }
        "timeline" => {
            let ov = report_overview(req, &c).await?;
            header = &["Monat", "Ausleihen", "Rückgaben", "Buchungen", "Gebuchte Gerätestunden"];
            for x in as_list(&ov["timeline"]) {
                rows.push(vec![x["month"].clone(), x["loans"].clone(), x["returns"].clone(), x["bookings"].clone(), x["bookingHours"].clone()]);
            }
            file = format!("verlauf-{from}-bis-{to}.csv");
        }
        "by-type" => {
            let ov = report_overview(req, &c).await?;
            header = &["Grundart", "Medien (ohne ausgesonderte)", "Ausleihen im Zeitraum", "Zurzeit ausgeliehen", "Davon überfällig"];
            for x in as_list(&ov["byType"]) {
                rows.push(vec![x["label"].clone(), x["items"].clone(), x["loans"].clone(), x["open"].clone(), x["overdue"].clone()]);
            }
            file = format!("medientypen-{from}-bis-{to}.csv");
        }
        _ => {
            let r = req
                .db
                .rows(
                    &format!(
                        "
SELECT i.inv_no, i.title, i.item_type, coalesce(nullif(btrim(i.category), ''), '') AS category, count(*) AS loans
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no
WHERE (@scopeAll OR l.tenant_id = @scopeTenant) AND {in_loan_period}
GROUP BY i.inv_no, i.title, i.item_type, i.category ORDER BY count(*) DESC, i.title, i.inv_no LIMIT 500
"
                    ),
                    &c.p,
                )
                .await?;
            header = &["Inventarnummer", "Titel", "Grundart", "Kategorie", "Ausleihen im Zeitraum"];
            for x in &r {
                rows.push(vec![x.v("invNo"), x.v("title"), json!(get_kind_label(&x.s("itemType")).await), x.v("category"), x.v("loans")]);
            }
            file = format!("meistausgeliehen-{from}-bis-{to}.csv");
        }
    }
    write_audit(req, "report.export", &kind, Some(json!({ "rows": rows.len(), "from": from, "to": to })), &c.scope.tenant).await?;
    Ok(new_csv_response(header, &rows, &file))
}
