//! API für Lehrkräfte und Schulträger (Api.Staff.ps1): Übersicht, Bestand, Ausleihe, Rückgabe, Vormerkungen, CSV-Export/-Import.
//! Lehrkräfte arbeiten ausschließlich im eigenen Mandanten. Die Inventarnummer ist global eindeutig, daher kann jede Lehrkraft per
//! /api/lookup nachsehen, zu welcher Schule ein Medium gehört – aber nur den eigenen Bestand ändern.

use crate::api::booking::{get_loan_booking_conflict, stop_future_bookings_req};
use crate::api::groups::{get_inv_no_list, resolve_category_name, resolve_group_by_name, resolve_group_input};
use crate::api::public::{assert_tenant_access, get_scope_params, get_write_tenant, param_long};
use crate::auth::permissions::{hide_borrower_fields, test_library_admin, test_permission};
use crate::config::cfg_i;
use crate::db::{merge_params, write_audit, Db, Params, P};
use crate::domain::damages::{add_damage_rows, get_damage_id_list, resolve_damage_selection, set_item_damages};
use crate::domain::inventory::new_inv_nos;
use crate::domain::kinds::{assert_kind_creatable, get_item_kinds, get_kind_keys, get_kind_label, test_item_kind, test_kind_creatable};
use crate::domain::records::{get_item_field_error, get_record_ident, get_record_params, move_item_record_to_tenant, remove_record_if_unused, resolve_new_item_record, resolve_updated_item_record, test_record_global, Actor};
use crate::domain::{SQL_CAT_JOIN, SQL_LOAN_DAYS};
use crate::error::{api_code, ApiError, ApiResult};
use crate::http::{Reply, Req};
use crate::mail::{add_mail_after_commit, format_mail_date};
use crate::state::cfg;
use crate::util::*;
use chrono::Datelike;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Get-StatusLabel
pub fn get_status_label(status: &str) -> String {
    match status.to_lowercase().as_str() {
        "active" => "aktiv".into(),
        "defect" => "defekt".into(),
        "retired" => "ausgesondert".into(),
        "lost" => "verloren".into(),
        _ => status.to_string(),
    }
}

/// Get-TypeLabel
pub async fn get_type_label(t: &str) -> String {
    get_kind_label(t).await
}

// ---------------------------------------------------------------------------
// Übersicht
// ---------------------------------------------------------------------------

pub async fn invoke_api_dashboard(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let sp = scope.params();
    let is_owner = req.role() == "admin";
    let can_items = test_permission(req, "items.view").await?;
    let can_loans = test_permission(req, "loans.manage").await?;
    let can_book = test_permission(req, "bookings.create").await?;
    let can_reports = test_permission(req, "reports.view").await?;
    let can_admin = test_library_admin(req).await?;
    let db = &mut req.db;
    let mut scope_name = "Alle Mandanten".to_string();
    if !scope.all {
        scope_name = db.scalar_str("SELECT short_name FROM tenants WHERE id = @t", &params! {"t" => scope.tenant.as_str()}).await?;
    }

    let mut by_type: Vec<Obj> = vec![];
    let mut inv: IndexMap<&str, i64> = IndexMap::from([("total", 0), ("available", 0), ("loaned", 0), ("overdue", 0), ("defect", 0)]);
    if can_items {
        by_type = db
            .rows(
                "
SELECT i.item_type,
       count(*) AS total,
       count(*) FILTER (WHERE i.status = 'active' AND l.id IS NULL) AS available,
       count(*) FILTER (WHERE l.id IS NOT NULL) AS loaned,
       count(*) FILTER (WHERE l.id IS NOT NULL AND l.due_date < current_date) AS overdue,
       count(*) FILTER (WHERE i.status = 'defect') AS defect
FROM items i
LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
WHERE (@scopeAll OR i.tenant_id = @scopeTenant) AND i.status <> 'retired'
GROUP BY i.item_type
ORDER BY i.item_type
",
                &sp,
            )
            .await?;
        for r in &by_type {
            for k in ["total", "available", "loaned", "overdue", "defect"] {
                *inv.get_mut(k).unwrap() += r.i(k);
            }
        }
    }

    let (mut reservations, mut overdue_count, mut loans_today, mut returns_today) = (0i64, 0i64, 0i64, 0i64);
    let mut overdue: Vec<Obj> = vec![];
    if can_loans {
        reservations = db.scalar_i64("SELECT count(*) FROM reservations WHERE status = 'open' AND (@scopeAll OR tenant_id = @scopeTenant)", &sp).await?;
        overdue_count = db.scalar_i64("SELECT count(*) FROM loans WHERE return_date IS NULL AND due_date < current_date AND (@scopeAll OR tenant_id = @scopeTenant)", &sp).await?;
        overdue = db
            .rows(
                "
SELECT l.id, l.inv_no, i.title, i.item_type, l.borrower_label AS borrower, l.due_date, (current_date - l.due_date) AS days_overdue, t.short_name AS tenant_name
FROM loans l
JOIN item_full i ON i.inv_no = l.inv_no
JOIN tenants t ON t.id = l.tenant_id
WHERE l.return_date IS NULL AND l.due_date < current_date AND (@scopeAll OR l.tenant_id = @scopeTenant)
ORDER BY l.due_date, l.inv_no
LIMIT 10
",
                &sp,
            )
            .await?;
        let day = db
            .row(
                "
SELECT count(*) FILTER (WHERE loan_date >= (date_trunc('day', now() AT TIME ZONE 'Europe/Berlin') AT TIME ZONE 'Europe/Berlin')) AS loans_today,
       count(*) FILTER (WHERE return_date >= (date_trunc('day', now() AT TIME ZONE 'Europe/Berlin') AT TIME ZONE 'Europe/Berlin')) AS returns_today
FROM loans
WHERE (@scopeAll OR tenant_id = @scopeTenant)
  AND (loan_date >= (date_trunc('day', now() AT TIME ZONE 'Europe/Berlin') AT TIME ZONE 'Europe/Berlin')
       OR return_date >= (date_trunc('day', now() AT TIME ZONE 'Europe/Berlin') AT TIME ZONE 'Europe/Berlin'))
",
                &sp,
            )
            .await?;
        if let Some(d) = day {
            loans_today = d.i("loansToday");
            returns_today = d.i("returnsToday");
        }
    }

    let mut bookings_today = 0i64;
    let mut next_bookings: Vec<Obj> = vec![];
    if can_book {
        bookings_today = db
            .scalar_i64(
                "
SELECT count(DISTINCT b.group_id) FROM bookings b
WHERE b.status = 'active' AND (@scopeAll OR b.tenant_id = @scopeTenant)
  AND (b.starts_at AT TIME ZONE 'Europe/Berlin')::date = (now() AT TIME ZONE 'Europe/Berlin')::date
",
                &sp,
            )
            .await?;
        next_bookings = db
            .rows(
                "
SELECT b.group_id, min(b.starts_at) AS starts_at, min(b.ends_at) AS ends_at, min(b.user_label) AS user_label, min(b.purpose) AS purpose,
       count(*) AS item_count, min(i.title) AS title, min(t.short_name) AS tenant_name
FROM bookings b
JOIN item_full i ON i.inv_no = b.inv_no
JOIN tenants t ON t.id = b.tenant_id
WHERE b.status = 'active' AND (@scopeAll OR b.tenant_id = @scopeTenant)
  AND b.ends_at > now()
  AND (b.starts_at AT TIME ZONE 'Europe/Berlin')::date = (now() AT TIME ZONE 'Europe/Berlin')::date
GROUP BY b.group_id
ORDER BY min(b.starts_at), min(b.group_id::text)
LIMIT 6
",
                &sp,
            )
            .await?;
    }

    let mut orphaned = 0i64;
    if can_loans || can_reports {
        orphaned = db
            .scalar_i64("SELECT count(DISTINCT u.sam) FROM users u JOIN loans l ON l.borrower_sam = u.sam AND l.return_date IS NULL WHERE u.missing_since IS NOT NULL AND (@scopeAll OR u.tenant_id = @scopeTenant)", &sp)
            .await?;
    }
    let mut failed_mails = 0i64;
    if can_admin {
        failed_mails = db.scalar_i64("SELECT count(*) FROM mail_outbox WHERE status = 'failed' AND (@scopeAll OR tenant_id = @scopeTenant)", &sp).await?;
    }

    let mut meta_counts = json!({ "review": 0, "mine": 0 });
    if can_admin || test_permission(req, "items.edit").await? {
        meta_counts = crate::api::meta_changes::get_meta_change_counts(req).await?;
    }

    let mut schools: Vec<Obj> = vec![];
    if is_owner && scope.all {
        schools = req
            .db
            .rows(
                "
SELECT t.id, t.short_name,
       count(i.inv_no) AS items,
       count(l.id) AS loaned,
       count(l.id) FILTER (WHERE l.due_date < current_date) AS overdue,
       count(i.inv_no) FILTER (WHERE i.status = 'defect') AS defect
FROM tenants t
LEFT JOIN items i ON i.tenant_id = t.id AND i.status <> 'retired'
LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
WHERE t.active
GROUP BY t.id, t.short_name
ORDER BY t.short_name
",
                &params! {},
            )
            .await?;
    }
    let ad_health = crate::ad::health::get_ad_health_view(req).await.unwrap_or(Value::Null);
    let review = ps_long0(&meta_counts.in_get("review").unwrap_or_default());

    Ok(json!({
        "scope": scope_name,
        "scopeAll": scope.all,
        "byType": by_type,
        "inventory": inv.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<String, Value>>(),
        "openReservations": reservations,
        "overdue": overdue,
        "canLoans": can_loans,
        "orphanedAccounts": orphaned,
        "canReports": can_reports,
        "todo": { "overdue": overdue_count, "reservations": reservations, "defect": inv["defect"], "orphanedAccounts": orphaned, "failedMails": failed_mails, "metaReview": review },
        "metaChanges": meta_counts,
        "adHealth": ad_health,
        "today": { "loans": loans_today, "returns": returns_today, "bookings": bookings_today, "nextBookings": next_bookings },
        "schools": schools
    })
    .into())
}

// ---------------------------------------------------------------------------
// Bestand
// ---------------------------------------------------------------------------

pub async fn invoke_api_items(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let search = get_search_clause("i.search_text", &req.qs("q"), "q");
    let paging = get_paging(req.q("page").as_deref(), req.q("pageSize").as_deref(), 25);
    let keys = get_kind_keys(Some(&mut req.db)).await;
    let keys_ref: Vec<&str> = keys.iter().map(|s| s.as_str()).collect();
    let gq = req.qs("group");
    let group = if imatch(&gq, r"^\d{1,18}$") { parse_net_int(&gq).unwrap_or(0) } else { 0 };
    let p = merge_params(&[
        &scope.params(),
        &search.params,
        &params! {
            "type" => get_query_choice(req.q("type").as_deref(), &keys_ref),
            "status" => get_query_choice(req.q("status").as_deref(), &["active", "defect", "retired", "lost"]),
            "category" => req.qs("category"),
            "group" => group,
            "grouped" => get_query_choice(req.q("grouped").as_deref(), &["yes", "no"]),
            "avail" => get_query_choice(req.q("availability").as_deref(), &["available", "loaned", "overdue"]),
            "damaged" => get_query_choice(req.q("damaged").as_deref(), &["yes", "no"]),
            "loan" => get_query_choice(req.q("loan").as_deref(), &["yes", "no"]),
            "book" => get_query_choice(req.q("book").as_deref(), &["yes", "no"]),
            "limit" => paging.size as i32,
            "offset" => paging.offset as i32
        },
    ]);
    let sql = format!(
        "
SELECT i.inv_no, i.tenant_id, t.short_name AS tenant_name, i.item_type, i.title, i.creator, i.isbn, i.serial_no, i.category,
       i.location, i.item_condition, i.notes, i.status,
       i.issn, i.ean, i.publisher, i.pub_year, i.edition, i.series, i.pages, i.language, i.subjects, i.description, i.meta_source,
       i.cover_id, i.bookable, i.loanable, i.acquired_year, i.group_id, g.name AS group_name, g.code AS group_code, g.visible AS group_visible,
       i.meta_id, i.meta_version, (i.meta_tenant IS NULL) AS meta_shared,
       (SELECT count(*) FROM items x WHERE x.meta_id = i.meta_id) AS meta_copies,
       (SELECT count(*) FROM items x WHERE x.meta_id = i.meta_id AND x.tenant_id <> i.tenant_id) AS meta_other_copies,
       (SELECT c.id FROM meta_changes c WHERE c.record_id = i.meta_id AND c.tenant_id = i.tenant_id AND c.status = 'pending' AND c.origin = 'edit') AS meta_pending,
       (l.id IS NOT NULL) AS loaned, l.id AS loan_id, l.due_date AS due_date, l.borrower_label AS borrower,
       (l.id IS NOT NULL AND l.due_date < current_date) AS overdue,
       (SELECT count(*) FROM item_damages d WHERE d.inv_no = i.inv_no AND d.resolved_at IS NULL) AS damage_count,
       (SELECT string_agg(d.label, '; ' ORDER BY d.label) FROM item_damages d WHERE d.inv_no = i.inv_no AND d.resolved_at IS NULL) AS damage_labels,
       count(*) OVER() AS total
FROM item_full i
JOIN tenants t ON t.id = i.tenant_id
LEFT JOIN item_groups g ON g.id = i.group_id
LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
WHERE (@scopeAll OR i.tenant_id = @scopeTenant)
  AND (@type = '' OR i.item_type = @type)
  AND (@damaged = ''
       OR (@damaged = 'yes' AND EXISTS (SELECT 1 FROM item_damages d WHERE d.inv_no = i.inv_no AND d.resolved_at IS NULL))
       OR (@damaged = 'no' AND NOT EXISTS (SELECT 1 FROM item_damages d WHERE d.inv_no = i.inv_no AND d.resolved_at IS NULL)))
  AND ((@status = '' AND i.status <> 'retired') OR i.status = @status)
  AND (@category = '' OR lower(i.category) = lower(@category))
  AND (@group = 0 OR i.group_id = @group)
  AND (@grouped = '' OR (@grouped = 'yes' AND i.group_id IS NOT NULL) OR (@grouped = 'no' AND i.group_id IS NULL))
  AND (@loan = '' OR (@loan = 'yes' AND i.loanable) OR (@loan = 'no' AND NOT i.loanable))
  AND (@book = '' OR (@book = 'yes' AND i.bookable) OR (@book = 'no' AND NOT i.bookable))
  AND (@avail = ''
       OR (@avail = 'available' AND i.status = 'active' AND l.id IS NULL)
       OR (@avail = 'loaned' AND l.id IS NOT NULL)
       OR (@avail = 'overdue' AND l.id IS NOT NULL AND l.due_date < current_date))
  {}
ORDER BY i.title, i.inv_no
LIMIT @limit OFFSET @offset
",
        search.sql
    );
    let mut rows = req.db.rows(&sql, &p).await?;
    hide_borrower_fields(req, &mut rows, &["borrower", "loanId"]).await?;
    Ok(new_page_result(rows, &paging).into())
}

/// Read-ItemInput: Eingaben eines Mediums (Katalog- und Exemplarfelder)
pub async fn read_item_input(input: &Obj, create: bool) -> ApiResult<Obj> {
    let t = get_in_str(input, "itemType", 20, true, "Grundart")?;
    if !ps_in(&t, &get_kind_keys(None).await) {
        stop_api!(400, "Ungültige Grundart.");
    }
    let mut status = get_in_str(input, "status", 20, false, "Status")?;
    if status.is_empty() {
        status = "active".into();
    }
    if !ps_in(&status, &["active", "defect", "retired", "lost"]) {
        stop_api!(400, "Ungültiger Status.");
    }
    let mut bookable = Value::Null;
    if !oget(input, "bookable").is_null() {
        bookable = Value::Bool(get_in_bool(input, "bookable"));
    }
    let mut loanable = Value::Null;
    if !oget(input, "loanable").is_null() {
        loanable = Value::Bool(get_in_bool(input, "loanable"));
    }
    if create {
        if bookable.is_null() {
            bookable = Value::Bool(false);
        }
        if loanable.is_null() {
            loanable = Value::Bool(false);
        }
    }
    let mut cover = Value::Null;
    let cv = oget(input, "coverId");
    if !cv.is_null() && !ps_str(&cv).is_empty() {
        match try_parse_long(&cv) {
            Some(c) if c >= 1 => cover = json!(c),
            _ => stop_api!(400, "Ungültiges Bild."),
        }
    }
    let nz = |s: String| -> Value {
        match null_if_empty(&s) {
            Some(x) => Value::String(x),
            None => Value::Null,
        }
    };
    let mut item = Obj::new();
    item.insert("itemType".into(), json!(t));
    item.insert("status".into(), json!(status));
    item.insert("title".into(), json!(get_in_str(input, "title", 300, true, "Titel / Bezeichnung")?));
    item.insert("creator".into(), nz(get_in_str(input, "creator", 200, false, "Autor / Hersteller")?));
    item.insert("isbn".into(), nz(get_in_str(input, "isbn", 30, false, "ISBN")?));
    item.insert("issn".into(), nz(get_in_str(input, "issn", 20, false, "ISSN")?));
    item.insert("ean".into(), nz(rx(r"[\s-]").replace_all(&get_in_str(input, "ean", 30, false, "EAN")?, "").to_string()));
    item.insert("publisher".into(), nz(get_in_str(input, "publisher", 200, false, "Verlag")?));
    item.insert("pubYear".into(), nz(get_in_str(input, "pubYear", 4, false, "Erscheinungsjahr")?));
    item.insert("edition".into(), nz(get_in_str(input, "edition", 120, false, "Auflage")?));
    item.insert("series".into(), nz(get_in_str(input, "series", 200, false, "Reihe")?));
    item.insert("pages".into(), nz(get_in_str(input, "pages", 80, false, "Seiten")?));
    item.insert("language".into(), nz(get_in_str(input, "language", 40, false, "Sprache")?));
    item.insert("subjects".into(), nz(get_in_str(input, "subjects", 500, false, "Schlagwörter")?));
    item.insert("description".into(), nz(get_in_str(input, "description", 4000, false, "Beschreibung")?));
    item.insert("metaSource".into(), nz(get_in_str(input, "metaSource", 60, false, "Quelle der Katalogdaten")?));
    item.insert("coverId".into(), cover);
    item.insert("bookable".into(), bookable);
    item.insert("loanable".into(), loanable);
    item.insert("serialNo".into(), nz(get_in_str(input, "serialNo", 80, false, "Seriennummer")?));
    item.insert("category".into(), nz(get_in_str(input, "category", 80, false, "Kategorie")?));
    item.insert("location".into(), nz(get_in_str(input, "location", 120, false, "Standort")?));
    item.insert("condition".into(), nz(get_in_str(input, "condition", 120, false, "Zustand")?));
    item.insert("notes".into(), nz(get_in_str(input, "notes", 1000, false, "Bemerkung")?));
    let ay = get_in_int(input, "acquiredYear", 1900, 2100, 0, "Anschaffungsjahr")?;
    item.insert("acquiredYear".into(), if ay > 0 { json!(ay) } else { Value::Null });
    item.insert("groupId".into(), Value::Null);
    let err = get_item_field_error(&item);
    if !err.is_empty() {
        stop_api!(400, err);
    }
    Ok(item)
}

/// Assert-ImageExists
pub async fn assert_image_exists(db: &mut Db, image_id: &Value) -> ApiResult<()> {
    if image_id.is_null() {
        return Ok(());
    }
    let ok = db.scalar("SELECT 1 FROM images WHERE id = @id", &params! {"id" => ps_long0(image_id)}).await?;
    if ok.is_null() {
        stop_api!(400, "Das gewählte Bild existiert nicht mehr. Bitte laden Sie es erneut.");
    }
    Ok(())
}

/// Get-ItemParams: Exemplarfelder
pub fn get_item_params(item: &Obj) -> Params {
    params! {
        "type" => item.v("itemType"), "bookable" => item.b("bookable"), "loanable" => item.b("loanable"),
        "serial" => item.v("serialNo"), "category" => item.v("category"), "location" => item.v("location"), "cond" => item.v("condition"),
        "notes" => item.v("notes"), "status" => item.v("status"), "acqyear" => item.v("acquiredYear"), "group" => item.v("groupId")
    }
}

/// Add-ItemRow
pub async fn add_item_row(db: &mut Db, by: &str, tenant: &str, item: &Obj, inv: &str, meta_id: i64) -> ApiResult<()> {
    db.exec(
        "
INSERT INTO items (inv_no, tenant_id, item_type, meta_id, bookable, loanable, serial_no, category, location, item_condition, notes, status, acquired_year, group_id, created_by, updated_by)
VALUES (@inv, @tenant, @type, @meta, @bookable, @loanable, @serial::text, @category::text, @location::text, @cond::text, @notes::text, @status, @acqyear::smallint, @group::bigint, @by, @by)
",
        &merge_params(&[&get_item_params(item), &params! {"inv" => inv, "tenant" => tenant, "meta" => meta_id, "by" => by}]),
    )
    .await?;
    Ok(())
}

/// Eigene (feste) Inventarnummern vergibt nur der Schulträger; die Schulen bekommen ihre Nummern nach dem Muster der Grundart.
pub const OWN_INV_NO_DENIED: &str = "Eigene Inventarnummern vergibt nur der Schulträger. Lassen Sie die Inventarnummer leer: Sie wird automatisch nach dem Muster der Grundart vergeben.";

fn assert_own_inv_no_allowed(req: &Req, has_own: bool) -> ApiResult<()> {
    if has_own && !req.is_admin() {
        return Err(api_code(403, OWN_INV_NO_DENIED, "owninvno"));
    }
    Ok(())
}

pub async fn invoke_api_item_create(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let tenant = get_write_tenant(req)?;
    let mut item = read_item_input(&input, true).await?;
    assert_kind_creatable(req, &item.s("itemType")).await?;
    let inv_in = format_inv_no(&get_in_str(&input, "invNo", 40, false, "Inventarnummer")?);
    assert_own_inv_no_allowed(req, !inv_in.is_empty())?;
    let copies = get_in_int(&input, "copies", 1, 200, 1, "Anzahl")?;
    if !inv_in.is_empty() && copies > 1 {
        stop_api!(400, "Eine feste Inventarnummer ist nur bei Anzahl 1 möglich.");
    }
    if !inv_in.is_empty() && !test_inv_no(&inv_in) {
        stop_api!(400, "Ungültige Inventarnummer (erlaubt: A–Z, 0–9, Punkt, Minus; höchstens 40 Zeichen).");
    }
    if item.is_null("acquiredYear") {
        item.insert("acquiredYear".into(), json!(chrono::Local::now().year()));
    }
    assert_image_exists(&mut req.db, &item.v("coverId")).await?;
    let damage_ids = get_damage_id_list(&input, "damageIds", 100)?;
    let actor = Actor::of(req);
    let r = tx!(req.db, {
        let cat = resolve_category_name(&mut req.db, &tenant, &item.v("category")).await?;
        item.insert("category".into(), opt_json(cat));
        let gid = resolve_group_input(&mut req.db, &tenant, &input).await?;
        item.insert("groupId".into(), opt_json(gid));
        let damage_rows = resolve_damage_selection(&mut req.db, &tenant, &item.s("itemType"), &damage_ids, &[]).await?;
        let dmg_blocking = damage_rows.iter().any(|d| d.b("blocksUse"));
        if dmg_blocking && ps_eq(&item.s("status"), "active") {
            item.insert("status".into(), json!("defect"));
        }
        let mut nos: Vec<String> = vec![];
        if inv_in.is_empty() {
            let series = get_in_str(&input, "seriesId", 20, false, "Nummernkreis")?;
            nos = new_inv_nos(&mut req.db, &item.s("itemType"), &item.v("acquiredYear"), copies, &item.s("category"), &json!(series)).await?;
        }
        let mut created: Vec<String> = Vec::new();
        let first_inv = if inv_in.is_empty() { nos.first().cloned().unwrap_or_default() } else { inv_in.clone() };
        let meta = resolve_new_item_record(&actor, &mut req.db, &tenant, &item, &first_inv, false).await?;
        let targets: Vec<String> = if inv_in.is_empty() { nos.clone() } else { vec![inv_in.clone()] };
        for inv in targets {
            if !inv_in.is_empty() {
                let owner = req.db.row("SELECT t.short_name FROM items i JOIN tenants t ON t.id = i.tenant_id WHERE i.inv_no = @i", &params! {"i" => inv_in.as_str()}).await?;
                if let Some(o) = owner {
                    stop_api!(409, format!("Die Inventarnummer {} ist bereits vergeben (Schule: {}).", inv_in, o.s("shortName")));
                }
            }
            add_item_row(&mut req.db, &actor.sam, &tenant, &item, &inv, meta.id).await?;
            if !damage_rows.is_empty() {
                add_damage_rows(&actor, &mut req.db, &inv, &damage_rows, "item").await?;
            }
            created.push(inv);
        }
        write_audit(
            req,
            "item.create",
            &created[0],
            Some(json!({ "count": copies, "title": item.v("title"), "type": item.v("itemType"), "first": created[0], "last": created[created.len() - 1], "damages": damage_rows.len(), "meta": meta.mode, "record": meta.id })),
            &tenant,
        )
        .await?;
        Ok(json!({ "ok": true, "created": created, "status": item.v("status"), "meta": meta.to_json() }))
    });
    Ok(r.into())
}

fn opt_json<T: Into<Value>>(v: Option<T>) -> Value {
    match v {
        Some(x) => x.into(),
        None => Value::Null,
    }
}

pub async fn invoke_api_item_update(req: &mut Req) -> ApiResult<Reply> {
    let inv = format_inv_no(&req.p("inv"));
    let input = req.body().await?;
    let mut item = read_item_input(&input, false).await?;
    let by = req.sam();
    let set_group = has_key(&input, "groupId");
    let set_damages = has_key(&input, "damageIds");
    let damage_ids = get_damage_id_list(&input, "damageIds", 100)?;
    assert_image_exists(&mut req.db, &item.v("coverId")).await?;
    let actor = Actor::of(req);
    let r = tx!(req.db, {
        let Some(cur) = req.db.row("SELECT inv_no, tenant_id, status, meta_id, item_type, category, bookable, loanable FROM items WHERE inv_no = @inv FOR UPDATE", &params! {"inv" => inv.as_str()}).await? else {
            stop_api!(404, "Medium nicht gefunden.");
        };
        let tenant = cur.s("tenantId");
        assert_tenant_access(req, &tenant)?;
        if !ps_eq(&item.s("itemType"), &cur.s("itemType")) {
            assert_kind_creatable(req, &item.s("itemType")).await?;
        }
        if item.is_null("bookable") {
            item.insert("bookable".into(), json!(cur.b("bookable")));
        }
        if item.is_null("loanable") {
            item.insert("loanable".into(), json!(cur.b("loanable")));
        }
        let mut dmg = None;
        if set_damages {
            let d = set_item_damages(&actor, &mut req.db, &inv, &tenant, &item.s("itemType"), &damage_ids, "item").await?;
            if d.blocking && ps_eq(&item.s("status"), "active") {
                let open_loan = req.db.scalar("SELECT 1 FROM loans WHERE inv_no = @inv AND return_date IS NULL", &params! {"inv" => inv.as_str()}).await?;
                if open_loan.is_null() {
                    item.insert("status".into(), json!("defect"));
                }
            }
            dmg = Some(d);
        }
        if !ps_eq(&item.s("status"), "active") {
            let open = req.db.scalar("SELECT 1 FROM loans WHERE inv_no = @inv AND return_date IS NULL", &params! {"inv" => inv.as_str()}).await?;
            if !open.is_null() {
                stop_api!(409, "Das Medium ist noch ausgeliehen. Bitte zuerst zurücknehmen, bevor der Status geändert wird.");
            }
        }
        let cat = resolve_category_name(&mut req.db, &tenant, &item.v("category")).await?;
        item.insert("category".into(), opt_json(cat));
        if set_group {
            let gid = resolve_group_input(&mut req.db, &tenant, &input).await?;
            item.insert("groupId".into(), opt_json(gid));
        }
        let mv = oget(&input, "metaVersion");
        let meta_version = if !mv.is_null() && imatch(&ps_str(&mv), r"^\d{1,9}$") { parse_net_int(&ps_str(&mv)) } else { None };
        let scope_in = get_in_str(&input, "metaScope", 10, false, "")?;
        if !scope_in.is_empty() && !ps_in(&scope_in, &["all", "single"]) {
            stop_api!(400, "Ungültige Angabe zum Geltungsbereich der Katalogdaten.");
        }
        let scope = if scope_in.is_empty() { "all".to_string() } else { scope_in.to_lowercase() };
        let meta = resolve_updated_item_record(&actor, &mut req.db, &tenant, &item, &inv, cur.i("metaId"), &scope, meta_version).await?;
        req.db
            .exec(
                "
UPDATE items SET item_type = @type, meta_id = @meta, bookable = @bookable, loanable = @loanable, serial_no = @serial::text,
    category = @category::text, location = @location::text, item_condition = @cond::text, notes = @notes::text,
    status = @status, acquired_year = @acqyear::smallint, group_id = CASE WHEN @setgroup THEN @group::bigint ELSE group_id END,
    updated_at = now(), updated_by = @by
WHERE inv_no = @inv
",
                &merge_params(&[&get_item_params(&item), &params! {"inv" => inv.as_str(), "by" => by.as_str(), "setgroup" => set_group, "meta" => meta.id}]),
            )
            .await?;
        let status = item.s("status");
        if !ps_eq(&cur.s("status"), &status) {
            req.db
                .exec("UPDATE reservations SET status = 'cancelled', closed_at = now() WHERE inv_no = @inv AND status = 'open' AND @st <> 'active'", &params! {"inv" => inv.as_str(), "st" => status.as_str()})
                .await?;
        }
        let mut cancelled = 0i64;
        if !ps_eq(&status, "active") {
            cancelled = stop_future_bookings_req(req, &inv, &format!("Medium nicht verfügbar (Status: {})", get_status_label(&status)), &by).await?;
        } else if !item.b("bookable") {
            cancelled = stop_future_bookings_req(req, &inv, "Medium ist nicht mehr reservierbar", &by).await?;
        }
        if cur.b("loanable") && !item.b("loanable") {
            req.db.exec("UPDATE reservations SET status = 'cancelled', closed_at = now() WHERE inv_no = @inv AND status = 'open'", &params! {"inv" => inv.as_str()}).await?;
        }
        write_audit(req, "item.update", &inv, Some(json!({ "status": status, "cancelledBookings": cancelled, "meta": meta.mode, "loanable": item.b("loanable"), "bookable": item.b("bookable") })), &tenant).await?;
        if let Some(d) = &dmg {
            if !d.added.is_empty() || !d.resolved.is_empty() {
                write_audit(req, "item.damage", &inv, Some(json!({ "added": d.added, "resolved": d.resolved })), &tenant).await?;
            }
        }
        Ok(json!({ "ok": true, "cancelledBookings": cancelled, "status": status, "meta": meta.to_json() }))
    });
    Ok(r.into())
}

/// Remove-ItemCore: löscht ein Medium samt offener Vormerkungen und Kalender-Reservierungen (nicht bei Ausleihhistorie)
async fn remove_item_core(req: &mut Req, inv: &str) -> ApiResult<Value> {
    let r = tx!(req.db, {
        let Some(cur) = req.db.row("SELECT inv_no, tenant_id, meta_id FROM items WHERE inv_no = @inv FOR UPDATE", &params! {"inv" => inv}).await? else {
            stop_api!(404, "Medium nicht gefunden.", "notfound");
        };
        assert_tenant_access(req, &cur.s("tenantId"))?;
        let hist = req.db.scalar("SELECT 1 FROM loans WHERE inv_no = @inv LIMIT 1", &params! {"inv" => inv}).await?;
        if !hist.is_null() {
            stop_api!(409, "Das Medium hat eine Ausleihhistorie und kann nicht gelöscht werden. Setzen Sie stattdessen den Status \"ausgesondert\".", "hasloans");
        }
        req.db.exec("DELETE FROM reservations WHERE inv_no = @inv", &params! {"inv" => inv}).await?;
        req.db.exec("DELETE FROM bookings WHERE inv_no = @inv", &params! {"inv" => inv}).await?;
        req.db.exec("DELETE FROM items WHERE inv_no = @inv", &params! {"inv" => inv}).await?;
        let mid = if cur.is_null("metaId") { None } else { Some(cur.i("metaId")) };
        remove_record_if_unused(&mut req.db, mid).await?;
        write_audit(req, "item.delete", inv, None, &cur.s("tenantId")).await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r)
}

pub async fn invoke_api_item_delete(req: &mut Req) -> ApiResult<Reply> {
    let inv = format_inv_no(&req.p("inv"));
    Ok(remove_item_core(req, &inv).await?.into())
}

pub async fn invoke_api_items_delete(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let invs = get_inv_no_list(&input, "invNos", 200, true)?;
    let mut deleted = 0;
    let mut skipped: Vec<Value> = Vec::new();
    for inv in &invs {
        match remove_item_core(req, inv).await {
            Ok(_) => deleted += 1,
            Err(ApiError::Api { message, code, .. }) => skipped.push(json!({ "invNo": inv, "code": code, "reason": message })),
            Err(e) => return Err(e),
        }
    }
    Ok(json!({ "ok": true, "deleted": deleted, "skipped": skipped }).into())
}

pub async fn invoke_api_item_history(req: &mut Req) -> ApiResult<Reply> {
    let inv = format_inv_no(&req.p("inv"));
    let Some(cur) = req.db.row("SELECT tenant_id FROM items WHERE inv_no = @inv", &params! {"inv" => inv.as_str()}).await? else {
        stop_api!(404, "Medium nicht gefunden.");
    };
    assert_tenant_access(req, &cur.s("tenantId"))?;
    let rows = req
        .db
        .rows(
            "
SELECT l.id, l.borrower_label AS borrower, l.loan_date, l.due_date, l.return_date, l.renewals, l.lent_by, l.returned_by
FROM loans l WHERE l.inv_no = @inv ORDER BY l.loan_date DESC LIMIT 100
",
            &params! {"inv" => inv.as_str()},
        )
        .await?;
    Ok(json!({ "invNo": inv, "loans": rows }).into())
}

pub async fn invoke_api_item_transfer(req: &mut Req) -> ApiResult<Reply> {
    let inv = format_inv_no(&req.p("inv"));
    let input = req.body().await?;
    let target = get_in_str(&input, "tenantId", 40, true, "Ziel-Mandant")?;
    let actor = Actor::of(req);
    let r = tx!(req.db, {
        let Some(cur) = req.db.row("SELECT inv_no, tenant_id, meta_id FROM items WHERE inv_no = @inv FOR UPDATE", &params! {"inv" => inv.as_str()}).await? else {
            stop_api!(404, "Medium nicht gefunden.");
        };
        if ps_eq(&cur.s("tenantId"), &target) {
            stop_api!(409, "Das Medium gehört bereits zu diesem Mandanten.");
        }
        let t = req.db.scalar("SELECT 1 FROM tenants WHERE id = @t AND active", &params! {"t" => target.as_str()}).await?;
        if t.is_null() {
            stop_api!(404, "Ziel-Mandant nicht gefunden.");
        }
        let open = req.db.scalar("SELECT 1 FROM loans WHERE inv_no = @inv AND return_date IS NULL", &params! {"inv" => inv.as_str()}).await?;
        if !open.is_null() {
            stop_api!(409, "Das Medium ist ausgeliehen und kann erst nach der Rückgabe umgesetzt werden.");
        }
        req.db.exec("UPDATE items SET tenant_id = @t, group_id = NULL, updated_at = now(), updated_by = @by WHERE inv_no = @inv", &params! {"t" => target.as_str(), "inv" => inv.as_str(), "by" => actor.sam.as_str()}).await?;
        move_item_record_to_tenant(&actor, &mut req.db, &inv, cur.i("metaId"), &target).await?;
        req.db.exec("UPDATE reservations SET status = 'cancelled', closed_at = now() WHERE inv_no = @inv AND status = 'open'", &params! {"inv" => inv.as_str()}).await?;
        stop_future_bookings_req(req, &inv, "Medium wurde an eine andere Schule umgesetzt", &actor.sam).await?;
        write_audit(req, "item.transfer", &inv, Some(json!({ "from": cur.s("tenantId"), "to": target })), &target).await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r.into())
}

pub async fn invoke_api_lookup(req: &mut Req) -> ApiResult<Reply> {
    let inv = format_inv_no(&req.p("inv"));
    let row = req
        .db
        .row(
            &format!(
                "
SELECT i.inv_no, i.tenant_id, t.name AS tenant_name, t.short_name AS tenant_short, i.item_type, i.title, i.creator, i.location, i.status, i.cover_id, i.bookable, i.loanable,
       i.category, i.group_id, g.name AS group_name, g.code AS group_code, g.visible AS group_visible,
       (l.id IS NOT NULL) AS loaned, l.id AS loan_id, l.borrower_label AS borrower, l.loan_date, l.due_date AS due_date,
       (l.id IS NOT NULL AND l.due_date < current_date) AS overdue,
       {SQL_LOAN_DAYS} AS default_days,
       current_date + {SQL_LOAN_DAYS} AS default_due_date
FROM item_full i
JOIN tenants t ON t.id = i.tenant_id
{SQL_CAT_JOIN}
LEFT JOIN item_groups g ON g.id = i.group_id
LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
WHERE i.inv_no = @inv
"
            ),
            &params! {"inv" => inv.as_str()},
        )
        .await?;
    let Some(mut row) = row else {
        stop_api!(404, "Zu dieser Inventarnummer gibt es kein Medium.");
    };
    let s = req.sess();
    let own = s.role == "admin" || ps_eq(&s.tenant_id.clone().unwrap_or_default(), &row.s("tenantId"));
    row.insert("own".into(), json!(own));
    let can_loans = test_permission(req, "loans.manage").await?;
    row.insert("canLoans".into(), json!(can_loans));
    row.insert("damages".into(), json!([]));
    if own {
        let d = req.db.rows("SELECT label, blocks_use FROM item_damages WHERE inv_no = @inv AND resolved_at IS NULL ORDER BY label", &params! {"inv" => inv.as_str()}).await?;
        row.insert("damages".into(), json!(d));
    }
    if own && !can_loans {
        for k in ["loanId", "borrower", "loanDate"] {
            row.insert(k.into(), Value::Null);
        }
        row.insert("reservations".into(), json!([]));
    } else if own {
        let res = req
            .db
            .rows(
                "
SELECT r.id, r.user_sam, u.display_name AS name, r.created_at
FROM reservations r JOIN users u ON u.sam = r.user_sam
WHERE r.inv_no = @inv AND r.status = 'open' ORDER BY r.created_at
",
                &params! {"inv" => inv.as_str()},
            )
            .await?;
        row.insert("reservations".into(), json!(res));
    } else {
        for k in ["loanId", "borrower", "loanDate", "dueDate", "overdue", "defaultDays", "defaultDueDate", "location", "groupId", "groupName", "groupCode"] {
            row.insert(k.into(), Value::Null);
        }
        row.insert("reservations".into(), json!([]));
    }
    Ok(row.into())
}

pub async fn invoke_api_users_search(req: &mut Req) -> ApiResult<Reply> {
    let q = req.qs("q");
    if len_utf16(net_trim(&q)) < 2 {
        return Ok(json!({ "users": [] }).into());
    }
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let search = get_search_clause("u.search_text", &q, "q");
    let p = merge_params(&[&scope.params(), &search.params]);
    let rows = req
        .db
        .rows(
            &format!(
                "
SELECT u.sam, u.display_name, u.mail, u.is_teacher, u.tenant_id,
       (SELECT count(*) FROM loans l WHERE l.borrower_sam = u.sam AND l.return_date IS NULL) AS open_loans
FROM users u
WHERE u.enabled AND (@scopeAll OR u.tenant_id = @scopeTenant) {}
ORDER BY u.display_name
LIMIT 15
",
                search.sql
            ),
            &p,
        )
        .await?;
    Ok(json!({ "users": rows }).into())
}

// ---------------------------------------------------------------------------
// Ausleihe / Rückgabe
// ---------------------------------------------------------------------------

pub async fn invoke_api_loans(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let mut state = get_query_choice(req.q("state").as_deref(), &["open", "overdue", "returned"]);
    if state.is_empty() {
        state = "open".into();
    }
    let search = get_search_clause("lower(i.inv_no || ' ' || i.title || ' ' || l.borrower_label || ' ' || coalesce(l.group_name, ''))", &req.qs("q"), "q");
    let paging = get_paging(req.q("page").as_deref(), req.q("pageSize").as_deref(), 25);
    let (order, rn_order) = if state == "returned" { ("f.return_date DESC, f.inv_no", "l.return_date DESC, l.inv_no") } else { ("f.due_date, f.inv_no", "l.due_date, l.inv_no") };
    let p = merge_params(&[&scope.params(), &search.params, &params! {"state" => state.as_str(), "limit" => paging.size as i32, "offset" => paging.offset as i32}]);
    let sql = format!(
        "
WITH f AS (
    SELECT l.id, l.inv_no, i.title, i.item_type, l.borrower_sam, l.borrower_label AS borrower, l.loan_date, l.due_date, l.return_date,
           l.renewals, l.lent_by, t.short_name AS tenant_name, l.batch_id, l.group_name,
           (l.return_date IS NULL AND l.due_date < current_date) AS overdue,
           CASE WHEN l.batch_id IS NULL THEN 1 ELSE count(*) OVER (PARTITION BY l.batch_id) END AS batch_size,
           CASE WHEN l.batch_id IS NULL THEN 1 ELSE row_number() OVER (PARTITION BY l.batch_id ORDER BY {rn_order}) END AS rn
    FROM loans l
    JOIN item_full i ON i.inv_no = l.inv_no
    JOIN tenants t ON t.id = l.tenant_id
    WHERE (@scopeAll OR l.tenant_id = @scopeTenant)
      AND ((@state = 'open' AND l.return_date IS NULL)
        OR (@state = 'overdue' AND l.return_date IS NULL AND l.due_date < current_date)
        OR (@state = 'returned' AND l.return_date IS NOT NULL))
      {}
)
SELECT f.id, f.inv_no, f.title, f.item_type, f.borrower_sam, f.borrower, f.loan_date, f.due_date, f.return_date, f.renewals, f.lent_by,
       f.tenant_name, f.batch_id, f.group_name, f.overdue, f.batch_size, count(*) OVER() AS total
FROM f
WHERE f.rn = 1
ORDER BY {order}
LIMIT @limit OFFSET @offset
",
        search.sql
    );
    let rows = req.db.rows(&sql, &p).await?;
    Ok(new_page_result(rows, &paging).into())
}

pub async fn invoke_api_loan_create(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let inv = format_inv_no(&get_in_str(&input, "invNo", 40, true, "Inventarnummer")?);
    if !test_inv_no(&inv) {
        stop_api!(400, "Ungültige Inventarnummer.");
    }
    let sam = get_in_str(&input, "borrowerSam", 64, false, "Entleiher")?.to_lowercase();
    let mut label = get_in_str(&input, "borrowerLabel", 80, false, "Bezeichnung des Entleihers")?;
    let due_in = get_in_str(&input, "dueDate", 10, false, "Fälligkeitsdatum")?;
    let notes = get_in_str(&input, "notes", 300, false, "Bemerkung")?;
    let ignore_res = get_in_bool(&input, "ignoreReservation");
    let ignore_booking = get_in_bool(&input, "ignoreBooking");
    if sam.is_empty() && label.is_empty() {
        stop_api!(400, "Bitte wählen Sie einen Entleiher aus oder geben Sie eine Bezeichnung (z. B. Klasse 7a) ein.");
    }
    if !sam.is_empty() {
        label = String::new();
    }
    if !due_in.is_empty() && !test_valid_date(&due_in) {
        stop_api!(400, "Ungültiges Fälligkeitsdatum.");
    }
    let by = req.sam();
    let r = tx!(req.db, {
        let item = req
            .db
            .row(
                &format!("SELECT i.inv_no, i.tenant_id, i.item_type, i.status, i.loanable, m.title, cat.loan_days AS cat_days FROM items i JOIN meta_records m ON m.id = i.meta_id {SQL_CAT_JOIN} WHERE i.inv_no = @inv FOR UPDATE OF i"),
                &params! {"inv" => inv.as_str()},
            )
            .await?;
        let Some(item) = item else {
            stop_api!(404, "Zu dieser Inventarnummer gibt es kein Medium.");
        };
        let tenant = item.s("tenantId");
        assert_tenant_access(req, &tenant)?;
        if item.s("status") != "active" {
            stop_api!(409, format!("Das Medium hat den Status '{}' und kann nicht ausgeliehen werden.", get_status_label(&item.s("status"))));
        }
        if !item.b("loanable") {
            stop_api!(409, "Dieses Medium ist nicht ausleihbar. Die Freigabe „ausleihbar“ wird im Medium gesetzt (Bestand → Bearbeiten).", "notloanable");
        }
        if let Some(open) = req.db.row("SELECT borrower_label FROM loans WHERE inv_no = @inv AND return_date IS NULL", &params! {"inv" => inv.as_str()}).await? {
            stop_api!(409, format!("Das Medium ist bereits ausgeliehen an: {}", open.s("borrowerLabel")));
        }
        let ten = req.db.row("SELECT max_loans_per_user FROM tenants WHERE id = @t", &params! {"t" => tenant.as_str()}).await?;
        let days = req.db.scalar_i64(&format!("SELECT {SQL_LOAN_DAYS} FROM items i {SQL_CAT_JOIN} WHERE i.inv_no = @inv"), &params! {"inv" => inv.as_str()}).await?;

        let mut borrower_sam: Option<String> = None;
        let mut borrower_label = label.clone();
        if !sam.is_empty() {
            let u = req.db.row("SELECT sam, display_name, tenant_id, enabled FROM users WHERE sam = @sam", &params! {"sam" => sam.as_str()}).await?;
            let Some(u) = u.filter(|u| u.b("enabled")) else {
                stop_api!(404, "Der Entleiher wurde nicht gefunden oder ist deaktiviert.");
            };
            if !ps_eq(&u.s("tenantId"), &tenant) {
                stop_api!(409, "Der Entleiher gehört zu einer anderen Schule als das Medium.");
            }
            let cnt = req.db.scalar_i64("SELECT count(DISTINCT coalesce(batch_id::text, id::text)) FROM loans WHERE borrower_sam = @sam AND return_date IS NULL", &params! {"sam" => sam.as_str()}).await?;
            if cnt >= ten.i("maxLoansPerUser") {
                stop_api!(409, format!("Der Entleiher hat bereits {cnt} Medien ausgeliehen (Höchstzahl: {}).", ten.s("maxLoansPerUser")));
            }
            borrower_sam = Some(sam.clone());
            borrower_label = u.s("displayName");
        }

        let first = req
            .db
            .row("SELECT r.user_sam, u.display_name FROM reservations r JOIN users u ON u.sam = r.user_sam WHERE r.inv_no = @inv AND r.status = 'open' ORDER BY r.created_at LIMIT 1", &params! {"inv" => inv.as_str()})
            .await?;
        if let Some(f) = &first {
            if !ps_eq(&f.s("userSam"), borrower_sam.as_deref().unwrap_or("")) && !ignore_res {
                stop_api!(409, format!("Das Medium ist für {} vorgemerkt.", f.s("displayName")), "reserved");
            }
        }
        if !due_in.is_empty() {
            let ok = req.db.scalar_bool("SELECT @due::date BETWEEN current_date AND current_date + 366", &params! {"due" => due_in.as_str()}).await?;
            if !ok {
                stop_api!(400, "Das Fälligkeitsdatum muss zwischen heute und einem Jahr in der Zukunft liegen.");
            }
        }
        if !ignore_booking {
            let due_check = if due_in.is_empty() { req.db.scalar_str("SELECT to_char(current_date + @days::int, 'YYYY-MM-DD')", &params! {"days" => days as i32}).await? } else { due_in.clone() };
            if let Some(clash) = get_loan_booking_conflict(&mut req.db, &inv, &due_check, &[Some(by.clone()), borrower_sam.clone()]).await? {
                stop_api!(409, format!("Das Medium ist am {} von {} bis {} Uhr für {} gebucht.", clash.s("day"), clash.s("s"), clash.s("e"), clash.s("userLabel")), "booked");
            }
        }
        let loan = req
            .db
            .row(
                "
INSERT INTO loans (inv_no, tenant_id, borrower_sam, borrower_label, due_date, lent_by, notes)
VALUES (@inv, @tenant, @sam::text, @label, COALESCE(@due::date, current_date + @days::int), @by, @notes::text)
RETURNING id, due_date
",
                &params! {"inv" => inv.as_str(), "tenant" => tenant.as_str(), "sam" => borrower_sam.clone(), "label" => borrower_label.as_str(), "due" => null_if_empty(&due_in), "days" => days as i32, "by" => by.as_str(), "notes" => null_if_empty(&notes)},
            )
            .await?
            .unwrap_or_default();
        if let Some(bs) = &borrower_sam {
            req.db.exec("UPDATE reservations SET status = 'fulfilled', closed_at = now() WHERE inv_no = @inv AND user_sam = @sam AND status = 'open'", &params! {"inv" => inv.as_str(), "sam" => bs.as_str()}).await?;
        }
        write_audit(req, "loan.create", &inv, Some(json!({ "borrower": borrower_label, "due": loan.v("dueDate") })), &tenant).await?;
        add_mail_after_commit(
            req,
            &tenant,
            "loan.created",
            borrower_sam.as_deref().unwrap_or(""),
            json!({ "borrower": borrower_label, "items": [{ "title": item.s("title"), "inv": inv, "due": format_mail_date(&loan.s("dueDate")) }] }),
        );
        Ok(json!({ "ok": true, "id": loan.v("id"), "invNo": inv, "title": item.v("title"), "borrower": borrower_label, "dueDate": loan.v("dueDate") }))
    });
    Ok(r.into())
}

/// Complete-LoanReturn: nimmt ein Medium zurück (Transaktion des Aufrufers); 404 unbekannt, 409 nicht ausgeliehen
pub async fn complete_loan_return(req: &mut Req, inv: &str, mark_defect: bool) -> ApiResult<Value> {
    let by = req.sam();
    let loan = req
        .db
        .row(
            "
SELECT l.id, l.tenant_id, l.borrower_label, l.due_date, i.title, i.item_type, (l.due_date < current_date) AS overdue
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no
WHERE l.inv_no = @inv AND l.return_date IS NULL
FOR UPDATE OF l
",
            &params! {"inv" => inv},
        )
        .await?;
    let Some(loan) = loan else {
        let exists = req.db.scalar("SELECT 1 FROM items WHERE inv_no = @inv", &params! {"inv" => inv}).await?;
        if exists.is_null() {
            stop_api!(404, "Zu dieser Inventarnummer gibt es kein Medium.");
        }
        stop_api!(409, "Dieses Medium ist nicht ausgeliehen.");
    };
    let tenant = loan.s("tenantId");
    assert_tenant_access(req, &tenant)?;
    req.db.exec("UPDATE loans SET return_date = now(), returned_by = @by WHERE id = @id", &params! {"id" => loan.i("id"), "by" => by.as_str()}).await?;
    if mark_defect {
        req.db.exec("UPDATE items SET status = 'defect', updated_at = now(), updated_by = @by WHERE inv_no = @inv", &params! {"inv" => inv, "by" => by.as_str()}).await?;
    }
    let mut next = None;
    if !mark_defect {
        next = req
            .db
            .row("SELECT r.user_sam, u.display_name AS name FROM reservations r JOIN users u ON u.sam = r.user_sam WHERE r.inv_no = @inv AND r.status = 'open' ORDER BY r.created_at LIMIT 1", &params! {"inv" => inv})
            .await?;
    }
    write_audit(req, "loan.return", inv, Some(json!({ "borrower": loan.s("borrowerLabel"), "defect": mark_defect })), &tenant).await?;
    let mut next_name = Value::Null;
    if let Some(n) = &next {
        next_name = n.v("name");
        add_mail_after_commit(req, &tenant, "reservation.ready", &n.s("userSam"), json!({ "borrower": n.s("name"), "items": [{ "title": loan.s("title"), "inv": inv }] }));
    }
    Ok(json!({ "ok": true, "invNo": inv, "title": loan.v("title"), "itemType": loan.s("itemType"), "borrower": loan.v("borrowerLabel"), "overdue": loan.v("overdue"), "markedDefect": mark_defect, "nextReservation": next_name }))
}

pub async fn invoke_api_loan_return(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let inv = format_inv_no(&get_in_str(&input, "invNo", 40, true, "Inventarnummer")?);
    if !test_inv_no(&inv) {
        stop_api!(400, "Ungültige Inventarnummer.");
    }
    let mark_defect = get_in_bool(&input, "markDefect");
    let r = tx!(req.db, { complete_loan_return(req, &inv, mark_defect).await });
    Ok(r.into())
}

/// Update-LoanDue: verlängert eine offene Ausleihe um die Leihfrist des Mediums (Transaktion des Aufrufers)
pub async fn update_loan_due(req: &mut Req, id: i64) -> ApiResult<Value> {
    let row = req
        .db
        .row(
            &format!(
                "
SELECT l.id, l.inv_no, l.tenant_id, {SQL_LOAN_DAYS} AS days
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no JOIN tenants t ON t.id = l.tenant_id
{SQL_CAT_JOIN}
WHERE l.id = @id AND l.return_date IS NULL
FOR UPDATE OF l
"
            ),
            &params! {"id" => id},
        )
        .await?;
    let Some(row) = row else {
        stop_api!(404, "Offene Ausleihe nicht gefunden.");
    };
    assert_tenant_access(req, &row.s("tenantId"))?;
    let new = req
        .db
        .scalar_str(
            "UPDATE loans SET due_date = GREATEST(due_date, current_date) + @days::int, renewals = renewals + 1, due_notified_on = NULL, overdue_notified_on = NULL WHERE id = @id RETURNING to_char(due_date, 'YYYY-MM-DD')",
            &params! {"id" => id, "days" => row.i("days") as i32},
        )
        .await?;
    write_audit(req, "loan.renew", &row.s("invNo"), Some(json!({ "loanId": id })), &row.s("tenantId")).await?;
    Ok(json!({ "ok": true, "invNo": row.s("invNo"), "dueDate": new }))
}

pub async fn invoke_api_loan_renew(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let r = tx!(req.db, { update_loan_due(req, id).await });
    Ok(r.into())
}

pub async fn invoke_api_loan_set_due(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let input = req.body().await?;
    let raw = get_in_str(&input, "dueDate", 10, true, "Fällig am")?;
    let due = match chrono::NaiveDate::parse_from_str(&raw, "%Y-%m-%d") {
        Ok(d) if cmatch(&raw, r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$") => d,
        _ => stop_api!(400, "Bitte ein gültiges Datum angeben (JJJJ-MM-TT)."),
    };
    let today = chrono::Local::now().date_naive();
    if due < today {
        stop_api!(400, "Das Fälligkeitsdatum darf nicht in der Vergangenheit liegen.");
    }
    if due > today + chrono::Duration::days(365) {
        stop_api!(400, "Das Fälligkeitsdatum darf höchstens ein Jahr in der Zukunft liegen.");
    }
    let r = tx!(req.db, {
        let Some(row) = req.db.row("SELECT id, inv_no, tenant_id, due_date FROM loans WHERE id = @id AND return_date IS NULL FOR UPDATE", &params! {"id" => id}).await? else {
            stop_api!(404, "Offene Ausleihe nicht gefunden.");
        };
        assert_tenant_access(req, &row.s("tenantId"))?;
        let old = row.s("dueDate");
        let new = due.format("%Y-%m-%d").to_string();
        if new != old {
            req.db
                .exec(
                    "
UPDATE loans SET due_date = @d::date, renewals = renewals + CASE WHEN @d::date > due_date THEN 1 ELSE 0 END, due_notified_on = NULL, overdue_notified_on = NULL
WHERE id = @id
",
                    &params! {"d" => new.as_str(), "id" => id},
                )
                .await?;
            write_audit(req, "loan.due", &row.s("invNo"), Some(json!({ "loanId": id, "from": old, "to": new })), &row.s("tenantId")).await?;
        }
        Ok(json!({ "ok": true, "invNo": row.s("invNo"), "dueDate": new }))
    });
    Ok(r.into())
}

pub async fn invoke_api_reservations(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let paging = get_paging(req.q("page").as_deref(), req.q("pageSize").as_deref(), 50);
    let p = merge_params(&[&scope.params(), &params! {"limit" => paging.size as i32, "offset" => paging.offset as i32}]);
    let rows = req
        .db
        .rows(
            "
SELECT r.id, r.inv_no, i.title, i.item_type, r.user_sam, u.display_name AS user_name, r.created_at, t.short_name AS tenant_name,
       l.due_date AS due_date, (l.id IS NOT NULL) AS loaned, count(*) OVER() AS total
FROM reservations r
JOIN item_full i ON i.inv_no = r.inv_no
JOIN users u ON u.sam = r.user_sam
JOIN tenants t ON t.id = r.tenant_id
LEFT JOIN loans l ON l.inv_no = r.inv_no AND l.return_date IS NULL
WHERE r.status = 'open' AND (@scopeAll OR r.tenant_id = @scopeTenant)
ORDER BY r.created_at
LIMIT @limit OFFSET @offset
",
            &p,
        )
        .await?;
    Ok(new_page_result(rows, &paging).into())
}

// ---------------------------------------------------------------------------
// CSV-Export / -Import des Bestands
// ---------------------------------------------------------------------------

/// UTF-8 mit BOM (wie die CSV-Dateien des Originals)
pub fn utf8_bom(text: &str) -> Vec<u8> {
    let mut b = vec![0xEF, 0xBB, 0xBF];
    b.extend_from_slice(text.as_bytes());
    b
}

pub async fn invoke_api_items_export(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let rows = req
        .db
        .rows(
            "
SELECT i.inv_no, i.item_type, i.title, i.creator, i.isbn, i.issn, i.ean, i.publisher, i.pub_year, i.edition, i.series, i.pages, i.language,
       i.subjects, i.description, i.loanable, i.bookable, i.serial_no, i.category, i.acquired_year, g.name AS group_name, i.location, i.item_condition, i.notes, i.status,
       t.short_name AS tenant_name, l.borrower_label AS borrower, l.due_date AS due_date
FROM item_full i
JOIN tenants t ON t.id = i.tenant_id
LEFT JOIN item_groups g ON g.id = i.group_id
LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
WHERE (@scopeAll OR i.tenant_id = @scopeTenant)
ORDER BY i.inv_no
LIMIT 100000
",
            &scope.params(),
        )
        .await?;
    let d = ';';
    let mut sb = String::from("Inventarnummer;Grundart;Titel;Autor/Hersteller;ISBN;ISSN;EAN;Verlag;Erscheinungsjahr;Auflage;Reihe;Seiten;Sprache;Schlagwörter;Beschreibung;Ausleihbar;Reservierbar;Seriennummer;Kategorie;Anschaffungsjahr;Gruppe;Standort;Zustand;Bemerkung;Status;Mandant;Ausgeliehen an;Faellig am\r\n");
    let mut labels: HashMap<String, String> = HashMap::new();
    for r in &rows {
        let t = r.s("itemType");
        if !labels.contains_key(&t) {
            labels.insert(t.clone(), get_type_label(&t).await);
        }
        let bk = if r.b("bookable") { "ja" } else { "nein" };
        let ln = if r.b("loanable") { "ja" } else { "nein" };
        let cells: Vec<Value> = vec![
            r.v("invNo"),
            json!(labels[&t]),
            r.v("title"),
            r.v("creator"),
            r.v("isbn"),
            r.v("issn"),
            r.v("ean"),
            r.v("publisher"),
            r.v("pubYear"),
            r.v("edition"),
            r.v("series"),
            r.v("pages"),
            r.v("language"),
            r.v("subjects"),
            r.v("description"),
            json!(ln),
            json!(bk),
            r.v("serialNo"),
            r.v("category"),
            r.v("acquiredYear"),
            r.v("groupName"),
            r.v("location"),
            r.v("itemCondition"),
            r.v("notes"),
            json!(get_status_label(&r.s("status"))),
            r.v("tenantName"),
            r.v("borrower"),
            r.v("dueDate"),
        ];
        sb.push_str(&cells.iter().map(|c| csv_cell(c, d)).collect::<Vec<_>>().join(";"));
        sb.push_str("\r\n");
    }
    write_audit(req, "items.export", "", Some(json!({ "rows": rows.len() })), "").await?;
    let fname = format!("bestand-{}.csv", chrono::Local::now().format("%Y%m%d"));
    Ok(Reply::raw_h("text/csv; charset=utf-8", utf8_bom(&sb), vec![("Content-Disposition".into(), format!("attachment; filename=\"{fname}\"")), ("Cache-Control".into(), "no-store".into())]))
}

/// ConvertTo-ImportType: Schlüssel oder Bezeichnung einer Grundart (Einzahl oder Mehrzahl), übliche Schreibweisen
pub async fn convert_to_import_type(v: &str, kinds: &[Obj]) -> String {
    let lw = net_trim(v).to_lowercase();
    if lw.is_empty() {
        return String::new();
    }
    for k in kinds {
        if lw == k.s("key") || lw == k.s("label").to_lowercase() || lw == k.s("labelPl").to_lowercase() {
            return k.s("key");
        }
    }
    let syn = match lw.as_str() {
        "buch" | "book" | "b" => "book",
        "zeitschrift" | "magazine" | "heft" | "zeitung" | "z" => "magazine",
        "cd" | "audio-cd" | "hörbuch" | "hoerbuch" => "cd",
        "tablet" | "ipad" | "t" => "tablet",
        "arbeitsmittel" | "equipment" | "gerät" | "geraet" | "material" | "a" => "equipment",
        _ => "",
    };
    if !syn.is_empty() && test_item_kind(syn, None).await {
        return syn.to_string();
    }
    String::new()
}

/// ConvertTo-ImportStatus
pub fn convert_to_import_status(v: &str) -> String {
    match net_trim(v).to_lowercase().as_str() {
        "" | "aktiv" | "active" => "active",
        "defekt" | "defect" => "defect",
        "ausgesondert" | "retired" => "retired",
        "verloren" | "lost" => "lost",
        _ => "",
    }
    .to_string()
}

const IMPORT_ALIASES: &[(&str, &[&str])] = &[
    ("inv", &["inventarnummer", "inv_no", "invno", "inventarnr", "inventar-nr"]),
    ("type", &["grundart", "typ", "type", "medientyp", "medienart"]),
    ("title", &["titel", "title", "bezeichnung", "name"]),
    ("creator", &["autor/hersteller", "autor / hersteller", "autor", "creator", "hersteller"]),
    ("isbn", &["isbn"]),
    ("issn", &["issn"]),
    ("ean", &["ean", "barcode", "gtin", "upc"]),
    ("publisher", &["verlag", "publisher", "label"]),
    ("pubyear", &["erscheinungsjahr", "jahr", "pub_year", "year"]),
    ("edition", &["auflage", "edition", "ausgabe"]),
    ("series", &["reihe", "serie", "series"]),
    ("pages", &["seiten", "umfang", "pages", "spieldauer"]),
    ("language", &["sprache", "language"]),
    ("subjects", &["schlagwörter", "schlagwoerter", "schlagworte", "subjects", "thema"]),
    ("description", &["beschreibung", "inhalt", "description", "abstract"]),
    ("loanable", &["ausleihbar", "leihbar", "loanable", "ausleihe"]),
    ("bookable", &["reservierbar", "buchbar", "bookable", "kalender", "reservieren"]),
    ("serial", &["seriennummer", "serial_no", "serial", "sn"]),
    ("category", &["kategorie", "category", "fach"]),
    ("acquired", &["anschaffungsjahr", "angeschafft", "acquired", "acquired_year", "beschaffungsjahr"]),
    ("group", &["gruppe", "group", "set", "koffer"]),
    ("location", &["standort", "location", "ort", "raum"]),
    ("condition", &["zustand", "condition"]),
    ("notes", &["bemerkung", "bemerkungen", "notes", "notiz", "anmerkung"]),
    ("status", &["status"]),
];

struct ImportEntry {
    inv: String,
    item: Obj,
    group: String,
}

/// Schlüssel für den Zwischenspeicher der Katalogsätze beim Import (gleiche Felder = gleicher Satz)
fn import_record_key(p: &Params) -> String {
    let mut v: Vec<(&String, String)> = p
        .iter()
        .map(|(k, v)| {
            (
                k,
                match v {
                    P::Null => String::new(),
                    P::Text(s) => s.clone(),
                    P::I64(n) => n.to_string(),
                    P::I32(n) => n.to_string(),
                    P::Bool(b) => if *b { "True".into() } else { "False".into() },
                    other => format!("{other:?}"),
                },
            )
        })
        .collect();
    v.sort_by_key(|a| a.0.to_lowercase());
    v.into_iter().map(|(_, s)| s).collect::<Vec<_>>().join("\u{1}")
}

pub async fn invoke_api_items_import(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body_max(8388608).await?;
    let tenant = get_write_tenant(req)?;
    let dry = get_in_bool(&input, "dryRun");
    let csv = in_text(&input, "csv");
    if net_trim(&csv).is_empty() {
        stop_api!(400, "Die CSV-Datei ist leer.");
    }
    let max_rows = cfg_i(&cfg(), "Library.MaxImportRows");
    let rows = csv_parse(&csv, get_csv_delimiter(&csv));
    if rows.len() < 2 {
        stop_api!(400, "Die CSV-Datei enthält keine Datenzeilen (erste Zeile = Spaltenüberschriften).");
    }
    if rows.len() as i64 - 1 > max_rows {
        stop_api!(400, format!("Zu viele Zeilen (maximal {max_rows} pro Import)."));
    }
    let header = &rows[0];
    let mut col: HashMap<&str, usize> = HashMap::new();
    for (i, h) in header.iter().enumerate() {
        let h = net_trim(h).to_lowercase();
        for (k, al) in IMPORT_ALIASES {
            if al.contains(&h.as_str()) && !col.contains_key(k) {
                col.insert(k, i);
            }
        }
    }
    if !col.contains_key("title") || !col.contains_key("type") {
        stop_api!(400, "Die Spalten 'Grundart' und 'Titel' werden mindestens benötigt.");
    }
    let kinds = get_item_kinds(Some(&mut req.db)).await;
    let kind_labels: Vec<String> = kinds.iter().map(|k| k.s("label")).collect();
    let mut errors: Vec<Value> = Vec::new();
    let mut items: Vec<ImportEntry> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let get = |r: &Vec<String>, k: &str| -> String {
        match col.get(k) {
            Some(&i) if i < r.len() => net_trim(&r[i]).to_string(),
            _ => String::new(),
        }
    };
    let nz = |s: String| -> Value {
        match null_if_empty(&s) {
            Some(x) => Value::String(x),
            None => Value::Null,
        }
    };
    let yes = ["ja", "x", "1", "true", "yes", "j"];
    let is_owner = req.is_admin();
    for (ri, r) in rows.iter().enumerate().skip(1) {
        let line = ri + 1;
        let t = convert_to_import_type(&get(r, "type"), &kinds).await;
        let status = convert_to_import_status(&get(r, "status"));
        let title = get(r, "title");
        let inv = format_inv_no(&get(r, "inv"));
        if t.is_empty() {
            errors.push(json!({ "line": line, "message": format!("Grundart unbekannt (erlaubt: {}).", kind_labels.join(", ")) }));
            continue;
        }
        if !test_kind_creatable(req, &t).await {
            errors.push(json!({ "line": line, "message": format!("Medien der Grundart „{}“ legt nur der Schulträger an.", get_kind_label(&t).await) }));
            continue;
        }
        if status.is_empty() {
            errors.push(json!({ "line": line, "message": "Status unbekannt (erlaubt: aktiv, defekt, ausgesondert, verloren)." }));
            continue;
        }
        if title.is_empty() || len_utf16(&title) > 300 {
            errors.push(json!({ "line": line, "message": "Titel fehlt oder ist zu lang." }));
            continue;
        }
        if !inv.is_empty() {
            if !is_owner {
                errors.push(json!({ "line": line, "message": "Eigene Inventarnummern vergibt nur der Schulträger. Bitte die Spalte „Inventarnummer“ leer lassen: Die Nummer wird automatisch nach dem Muster der Grundart vergeben." }));
                continue;
            }
            if !test_inv_no(&inv) {
                errors.push(json!({ "line": line, "message": format!("Ungültige Inventarnummer '{inv}'.") }));
                continue;
            }
            if seen.iter().any(|s| ps_eq(s, &inv)) {
                errors.push(json!({ "line": line, "message": format!("Inventarnummer '{inv}' kommt in der Datei doppelt vor.") }));
                continue;
            }
            seen.push(inv.clone());
        }
        let bookable = col.contains_key("bookable") && yes.contains(&get(r, "bookable").to_lowercase().as_str());
        let loanable = col.contains_key("loanable") && yes.contains(&get(r, "loanable").to_lowercase().as_str());
        let acq = get(r, "acquired");
        let mut acq_year = Value::Null;
        if !acq.is_empty() {
            if !cmatch(&acq, r"^(19|20)[0-9]{2}$") || acq.parse::<i64>().unwrap_or(0) > 2100 {
                errors.push(json!({ "line": line, "message": format!("Ungültiges Anschaffungsjahr '{acq}' (vierstellig, 1900–2100).") }));
                continue;
            }
            acq_year = json!(acq.parse::<i64>().unwrap_or(0));
        }
        let group_name = get(r, "group");
        if len_utf16(&group_name) > 120 {
            errors.push(json!({ "line": line, "message": "Der Gruppenname ist zu lang (maximal 120 Zeichen)." }));
            continue;
        }
        let mut item = Obj::new();
        item.insert("acquiredYear".into(), acq_year);
        item.insert("groupId".into(), Value::Null);
        item.insert("itemType".into(), json!(t));
        item.insert("status".into(), json!(status));
        item.insert("title".into(), json!(title));
        item.insert("creator".into(), nz(get(r, "creator")));
        item.insert("isbn".into(), nz(get(r, "isbn")));
        item.insert("serialNo".into(), nz(get(r, "serial")));
        item.insert("issn".into(), nz(get(r, "issn")));
        item.insert("ean".into(), nz(rx(r"[\s-]").replace_all(&get(r, "ean"), "").to_string()));
        item.insert("publisher".into(), nz(get(r, "publisher")));
        item.insert("pubYear".into(), nz(get(r, "pubyear")));
        item.insert("edition".into(), nz(get(r, "edition")));
        item.insert("series".into(), nz(get(r, "series")));
        item.insert("pages".into(), nz(get(r, "pages")));
        item.insert("language".into(), nz(get(r, "language")));
        item.insert("subjects".into(), nz(get(r, "subjects")));
        item.insert("description".into(), nz(get(r, "description")));
        item.insert("metaSource".into(), Value::Null);
        item.insert("coverId".into(), Value::Null);
        item.insert("bookable".into(), json!(bookable));
        item.insert("loanable".into(), json!(loanable));
        item.insert("category".into(), nz(get(r, "category")));
        item.insert("location".into(), nz(get(r, "location")));
        item.insert("condition".into(), nz(get(r, "condition")));
        item.insert("notes".into(), nz(get(r, "notes")));
        let field_err = get_item_field_error(&item);
        if !field_err.is_empty() {
            errors.push(json!({ "line": line, "message": field_err }));
            continue;
        }
        items.push(ImportEntry { inv, item, group: group_name });
    }
    if !seen.is_empty() {
        let existing = req.db.rows("SELECT inv_no FROM items WHERE inv_no = ANY(@arr)", &params! {"arr" => seen.clone()}).await?;
        for n in &existing {
            errors.push(json!({ "line": 0, "message": format!("Die Inventarnummer '{}' existiert bereits (Inventarnummern sind schulübergreifend eindeutig).", n.s("invNo")) }));
        }
    }
    if !errors.is_empty() {
        let shown: Vec<Value> = errors.iter().take(50).cloned().collect();
        return Ok(json!({ "ok": false, "dryRun": dry, "count": items.len(), "errorCount": errors.len(), "errors": shown }).into());
    }
    if dry {
        return Ok(json!({ "ok": true, "dryRun": true, "count": items.len(), "errorCount": 0, "errors": [] }).into());
    }

    let actor = Actor::of(req);
    let by = actor.sam.clone();
    let r = tx!(req.db, {
        let mut cat_cache: HashMap<String, Value> = HashMap::new();
        let mut group_cache: HashMap<String, i64> = HashMap::new();
        for e in items.iter_mut() {
            let cat = e.item.s("category");
            if !cat.is_empty() {
                let ck = cat.to_lowercase();
                if !cat_cache.contains_key(&ck) {
                    let v = opt_json(resolve_category_name(&mut req.db, &tenant, &e.item.v("category")).await?);
                    cat_cache.insert(ck.clone(), v);
                }
                e.item.insert("category".into(), cat_cache[&ck].clone());
            }
            if !e.group.is_empty() {
                let gk = e.group.to_lowercase();
                if !group_cache.contains_key(&gk) {
                    let id = resolve_group_by_name(&mut req.db, &tenant, &e.group, &by).await?;
                    group_cache.insert(gk.clone(), id);
                }
                e.item.insert("groupId".into(), json!(group_cache[&gk]));
            }
        }
        let mut rec_cache: HashMap<String, i64> = HashMap::new();
        // 1. Zeilen mit eigener Inventarnummer, 2. danach die Nummern nach Muster
        for e in items.iter().filter(|e| !e.inv.is_empty()) {
            let rec = import_rec(&actor, &mut req.db, &tenant, &e.item, &e.inv, &mut rec_cache).await?;
            add_item_row(&mut req.db, &by, &tenant, &e.item, &e.inv, rec).await?;
        }
        let mut need: IndexMap<String, Vec<usize>> = IndexMap::new();
        let year_now = chrono::Local::now().year();
        for (idx, e) in items.iter_mut().enumerate() {
            if !e.inv.is_empty() {
                continue;
            }
            if e.item.is_null("acquiredYear") {
                e.item.insert("acquiredYear".into(), json!(year_now));
            }
            let k = format!("{}|{}|{}", e.item.s("itemType"), e.item.s("acquiredYear"), e.item.s("category").to_lowercase());
            need.entry(k).or_default().push(idx);
        }
        let mut generated = 0;
        for (_, list) in &need {
            let first = &items[list[0]].item;
            let nos = new_inv_nos(&mut req.db, &first.s("itemType"), &first.v("acquiredYear"), list.len() as i64, &first.s("category"), &Value::Null).await?;
            for (i, idx) in list.iter().enumerate() {
                let item = items[*idx].item.clone();
                let rec = import_rec(&actor, &mut req.db, &tenant, &item, &nos[i], &mut rec_cache).await?;
                add_item_row(&mut req.db, &by, &tenant, &item, &nos[i], rec).await?;
                generated += 1;
            }
        }
        write_audit(req, "items.import", "", Some(json!({ "count": items.len(), "generated": generated })), &tenant).await?;
        Ok(json!({ "ok": true, "dryRun": false, "count": items.len(), "errorCount": 0, "errors": [] }))
    });
    Ok(r.into())
}

async fn import_rec(actor: &Actor, db: &mut Db, tenant: &str, item: &Obj, inv: &str, cache: &mut HashMap<String, i64>) -> ApiResult<i64> {
    let ident = get_record_ident(db, item).await?;
    let ck = if test_record_global(&item.s("itemType"), &ident) {
        format!("g|{}|{}", item.s("itemType"), ident.clone().unwrap_or_default())
    } else {
        format!("p|{}|{}", item.s("itemType"), import_record_key(&get_record_params(item)))
    };
    if let Some(id) = cache.get(&ck) {
        return Ok(*id);
    }
    let id = resolve_new_item_record(actor, db, tenant, item, inv, true).await?.id;
    cache.insert(ck, id);
    Ok(id)
}
