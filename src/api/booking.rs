//! API: Kalender / Reservierungen (Api.Booking.ps1) – Geräte, Medien und ganze Sets für Zeitfenster am selben Tag.
//!
//! Zeiten laufen über die API IMMER als Ortszeit Europe/Berlin ("2026-03-04", "08:15"); gespeichert werden echte Zeitpunkte.
//! Die Datenbank erzwingt per Ausschluss-Bedingung, dass dasselbe Medium nicht doppelt gebucht werden kann.

use crate::api::public::{get_scope_params, param_long};
use crate::api::staff::get_status_label;
use crate::auth::permissions::test_permission;
use crate::config::cfg_at;
use crate::db::{merge_params, write_audit, Db};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::mail::{add_mail_after_commit, format_mail_date, get_mail_mode};
use crate::state::cfg;
use crate::util::*;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Höchstzahl Medien je Buchungsvorgang und offene Vorgänge je Person
const BOOKING_MAX_ITEMS: usize = 250;
const BOOKING_MAX_OPEN_PROCESSES: i64 = 100;

const SQL_BOOK_START: &str = "((@date::date + @startt::time) AT TIME ZONE 'Europe/Berlin')";
const SQL_BOOK_END: &str = "((@date::date + @endt::time) AT TIME ZONE 'Europe/Berlin')";

fn booking_cfg() -> Value {
    cfg_at(&cfg(), "Library.Booking")
}

/// ConvertTo-Minutes
fn to_minutes(hhmm: &str, label: &str) -> ApiResult<i64> {
    match rx(r"^([01][0-9]|2[0-3]):([0-5][0-9])$").captures(hhmm) {
        Some(c) => Ok(c[1].parse::<i64>().unwrap_or(0) * 60 + c[2].parse::<i64>().unwrap_or(0)),
        None => Err(crate::error::api(400, format!("'{label}' muss im Format HH:MM angegeben werden."))),
    }
}

/// Test-BookingWindow: Datum und Zeitfenster prüfen (Raster, Tagesgrenzen, Höchstdauer)
fn test_booking_window(date: &str, start: &str, end: &str) -> ApiResult<()> {
    let c = booking_cfg();
    if !test_valid_date(date) {
        stop_api!(400, "Ungültiges Datum.");
    }
    let slot = ps_long0(&c.in_get("SlotMinutes").unwrap_or_default()).max(5);
    let s_min = to_minutes(start, "Beginn")?;
    let e_min = to_minutes(end, "Ende")?;
    let day_start_s = ps_str(&c.in_get("DayStart").unwrap_or_default());
    let day_end_s = ps_str(&c.in_get("DayEnd").unwrap_or_default());
    let day_start = to_minutes(&day_start_s, "DayStart")?;
    let day_end = to_minutes(&day_end_s, "DayEnd")?;
    if e_min <= s_min {
        stop_api!(400, "Das Ende muss nach dem Beginn liegen.");
    }
    if s_min % slot != 0 || e_min % slot != 0 {
        stop_api!(400, format!("Buchungen sind nur im {slot}-Minuten-Raster möglich."));
    }
    if s_min < day_start || e_min > day_end {
        stop_api!(400, format!("Buchungen sind nur zwischen {day_start_s} und {day_end_s} Uhr möglich. Für mehrere Tage nutzen Sie bitte die Ausleihe."));
    }
    let max_hours = c.in_get("MaxHours").unwrap_or_default();
    if e_min - s_min > ps_long0(&max_hours) * 60 {
        stop_api!(400, format!("Eine Buchung darf höchstens {} Stunden dauern.", ps_str(&max_hours)));
    }
    Ok(())
}

/// Get-IdList: ganze Zahlen (IDs) aus einer JSON-Liste
fn get_id_list(input: &Obj, key: &str, max: usize, message: &str) -> ApiResult<Vec<i64>> {
    let mut ids: Vec<i64> = Vec::new();
    let raw = oget(input, key);
    if !raw.is_null() {
        let Some(list) = as_enumerable(&raw) else {
            stop_api!(400, message.to_string());
        };
        for x in &list {
            match try_parse_long(x) {
                Some(n) if n >= 1 => {
                    if !ids.contains(&n) {
                        ids.push(n);
                    }
                }
                _ => stop_api!(400, message.to_string()),
            }
        }
    }
    if ids.len() > max {
        stop_api!(400, format!("Es können höchstens {max} Sets auf einmal gebucht werden."));
    }
    Ok(ids)
}

#[derive(Debug, Clone)]
struct Problem {
    inv_no: String,
    title: String,
    code: String,
    reason: String,
}

/// Get-BookingProblems: je Medium mit Problem ein Eintrag (code: status | notbookable | loaned | booked)
async fn get_booking_problems(db: &mut Db, items: &[Obj], date: &str, start: &str, end: &str, check_bookable: &HashMap<String, bool>) -> ApiResult<HashMap<String, Problem>> {
    let mut problems: HashMap<String, Problem> = HashMap::new();
    let mut invs: Vec<String> = Vec::new();
    for it in items {
        let inv = it.s("invNo");
        if it.s("status") != "active" {
            problems.insert(inv.clone(), Problem { inv_no: inv.clone(), title: it.s("title"), code: "status".into(), reason: format!("ist derzeit nicht verfügbar (Status: {})", get_status_label(&it.s("status"))) });
        } else if check_bookable.contains_key(&inv) && !it.b("bookable") {
            problems.insert(inv.clone(), Problem { inv_no: inv.clone(), title: it.s("title"), code: "notbookable".into(), reason: "ist nicht für den Kalender freigegeben".into() });
        } else {
            invs.push(inv);
        }
    }
    if invs.is_empty() {
        return Ok(problems);
    }
    let loans = db
        .rows(
            "SELECT l.inv_no, l.due_date FROM loans l WHERE l.inv_no = ANY(@invs) AND l.return_date IS NULL AND (l.due_date >= @date::date OR @date::date <= (now() AT TIME ZONE 'Europe/Berlin')::date) ORDER BY l.inv_no",
            &params! {"invs" => invs.clone(), "date" => date},
        )
        .await?;
    for l in &loans {
        let inv = l.s("invNo");
        let due = format_mail_date(&l.s("dueDate"));
        let mut title = String::new();
        for it in items {
            if ps_eq(&it.s("invNo"), &inv) {
                title = it.s("title");
            }
        }
        problems.insert(inv.clone(), Problem { inv_no: inv, title, code: "loaned".into(), reason: format!("ist verliehen (fällig am {due}) und deshalb zu diesem Termin nicht reservierbar") });
    }
    let clashes = db
        .rows(
            &format!(
                "
SELECT DISTINCT ON (b.inv_no) b.inv_no, i.title, b.user_label,
       to_char(b.starts_at AT TIME ZONE 'Europe/Berlin', 'HH24:MI') AS s, to_char(b.ends_at AT TIME ZONE 'Europe/Berlin', 'HH24:MI') AS e
FROM bookings b JOIN item_full i ON i.inv_no = b.inv_no
WHERE b.inv_no = ANY(@invs) AND b.status = 'active' AND tstzrange(b.starts_at, b.ends_at) && tstzrange({SQL_BOOK_START}, {SQL_BOOK_END})
ORDER BY b.inv_no, b.starts_at
"
            ),
            &params! {"date" => date, "startt" => start, "endt" => end, "invs" => invs},
        )
        .await?;
    for c in &clashes {
        let inv = c.s("invNo");
        if problems.contains_key(&inv) {
            continue;
        }
        problems.insert(inv.clone(), Problem { inv_no: inv, title: c.s("title"), code: "booked".into(), reason: format!("ist von {} bis {} Uhr bereits durch {} gebucht", c.s("s"), c.s("e"), c.s("userLabel")) });
    }
    Ok(problems)
}

pub async fn invoke_api_booking_items(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, "", false);
    let rows = req
        .db
        .rows(
            "
SELECT i.inv_no, i.title, i.item_type, i.category, i.location, t.short_name AS tenant_name, l.due_date AS loaned_until,
       i.group_id AS item_group_id, g.name AS item_group_name
FROM item_full i
JOIN tenants t ON t.id = i.tenant_id
LEFT JOIN item_groups g ON g.id = i.group_id
LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
WHERE i.bookable AND i.status = 'active' AND (@scopeAll OR i.tenant_id = @scopeTenant)
ORDER BY i.item_type, coalesce(i.category, ''), i.title, i.inv_no
LIMIT 1000
",
            &scope.params(),
        )
        .await?;
    let sets = req
        .db
        .rows(
            "
SELECT g.id, g.code, g.name, g.description, g.tenant_id, t.short_name AS tenant_name,
       count(i.inv_no) AS member_count,
       count(i.inv_no) FILTER (WHERE i.status = 'active') AS active_count,
       min(i.item_type) AS item_type
FROM item_groups g
JOIN tenants t ON t.id = g.tenant_id
JOIN item_full i ON i.group_id = g.id AND i.status <> 'retired'
WHERE g.bookable AND (@scopeAll OR g.tenant_id = @scopeTenant)
GROUP BY g.id, t.short_name
HAVING count(i.inv_no) FILTER (WHERE i.status = 'active') > 0
ORDER BY lower(g.name), g.id
LIMIT 300
",
            &scope.params(),
        )
        .await?;
    Ok(json!({ "items": rows, "sets": sets }).into())
}

pub async fn invoke_api_bookings(req: &mut Req) -> ApiResult<Reply> {
    let today = req.db.scalar_str("SELECT to_char(now() AT TIME ZONE 'Europe/Berlin', 'YYYY-MM-DD')", &params! {}).await?;
    let mut from = req.qs("from");
    if from.is_empty() {
        from = today;
    }
    let mut to = req.qs("to");
    if to.is_empty() {
        to = from.clone();
    }
    if !test_valid_date(&from) || !test_valid_date(&to) {
        stop_api!(400, "Ungültiges Datum.");
    }
    let d1 = chrono::NaiveDate::parse_from_str(&from, "%Y-%m-%d").unwrap_or_default();
    let d2 = chrono::NaiveDate::parse_from_str(&to, "%Y-%m-%d").unwrap_or_default();
    if d2 < d1 {
        stop_api!(400, "Das Ende liegt vor dem Beginn.");
    }
    if (d2 - d1).num_days() > 61 {
        stop_api!(400, "Es können höchstens 62 Tage auf einmal angezeigt werden.");
    }
    let scope = get_scope_params(req, "", false);
    let sam = req.sam();
    let rows = req
        .db
        .rows(
            "
SELECT b.id, b.group_id, b.item_group_id, b.item_group_name, b.inv_no, i.title, i.item_type, b.user_label, coalesce(b.user_sam = @sam, false) AS mine, b.purpose,
       to_char(b.starts_at AT TIME ZONE 'Europe/Berlin', 'YYYY-MM-DD') AS day,
       to_char(b.starts_at AT TIME ZONE 'Europe/Berlin', 'HH24:MI') AS start_time,
       to_char(b.ends_at AT TIME ZONE 'Europe/Berlin', 'HH24:MI') AS end_time
FROM bookings b
JOIN item_full i ON i.inv_no = b.inv_no
WHERE b.status = 'active' AND (@scopeAll OR b.tenant_id = @scopeTenant)
  AND b.starts_at >= (@dfrom::date)::timestamp AT TIME ZONE 'Europe/Berlin'
  AND b.starts_at <  ((@dto::date + 1)::timestamp AT TIME ZONE 'Europe/Berlin')
ORDER BY b.starts_at, b.inv_no
",
            &merge_params(&[&scope.params(), &params! {"dfrom" => from.as_str(), "dto" => to.as_str(), "sam" => sam}]),
        )
        .await?;
    let can_manage = test_permission(req, "bookings.manage").await?;
    Ok(json!({ "from": from, "to": to, "bookings": rows, "canManage": can_manage }).into())
}

pub async fn invoke_api_bookings_mine(req: &mut Req) -> ApiResult<Reply> {
    let sam = req.sam();
    let rows = req
        .db
        .rows(
            "
SELECT b.id, b.group_id, b.item_group_id, b.item_group_name, b.inv_no, i.title, i.item_type, b.purpose, t.short_name AS tenant_name,
       to_char(b.starts_at AT TIME ZONE 'Europe/Berlin', 'YYYY-MM-DD') AS day,
       to_char(b.starts_at AT TIME ZONE 'Europe/Berlin', 'HH24:MI') AS start_time,
       to_char(b.ends_at AT TIME ZONE 'Europe/Berlin', 'HH24:MI') AS end_time
FROM bookings b
JOIN item_full i ON i.inv_no = b.inv_no
JOIN tenants t ON t.id = b.tenant_id
WHERE b.status = 'active' AND b.user_sam = @sam AND b.ends_at > now()
ORDER BY b.starts_at, b.inv_no
LIMIT 500
",
            &params! {"sam" => sam},
        )
        .await?;
    Ok(json!({ "bookings": rows }).into())
}

/// Get-BookableSetRows
async fn get_bookable_set_rows(req: &mut Req, set_ids: &[i64]) -> ApiResult<Vec<Obj>> {
    let scope = get_scope_params(req, "", false);
    let sets = req
        .db
        .rows(
            "SELECT g.id, g.code, g.name, g.tenant_id, g.bookable FROM item_groups g WHERE g.id = ANY(@ids) AND (@scopeAll OR g.tenant_id = @scopeTenant) ORDER BY g.id",
            &merge_params(&[&scope.params(), &params! {"ids" => set_ids.to_vec()}]),
        )
        .await?;
    if sets.len() != set_ids.len() {
        stop_api!(404, "Set nicht gefunden.");
    }
    for g in &sets {
        if !g.b("bookable") {
            stop_api!(409, format!("Das Set '{}' ist nicht für den Kalender freigegeben.", g.s("name")));
        }
    }
    Ok(sets)
}

pub async fn invoke_api_booking_set_check(req: &mut Req) -> ApiResult<Reply> {
    let (date, start, end) = (req.qs("date"), req.qs("start"), req.qs("end"));
    test_booking_window(&date, &start, &end)?;
    let id = match parse_net_int(&req.qs("setId")) {
        Some(n) if n >= 1 => n,
        _ => stop_api!(400, "Ungültiges Set."),
    };
    let sets = get_bookable_set_rows(req, &[id]).await?;
    let g = &sets[0];
    let members = req
        .db
        .rows("SELECT i.inv_no, i.title, i.item_type, i.status, i.bookable FROM item_full i WHERE i.group_id = @g AND i.status <> 'retired' ORDER BY i.inv_no LIMIT 500", &params! {"g" => g.i("id")})
        .await?;
    if members.is_empty() {
        stop_api!(409, format!("Das Set '{}' enthält keine Medien.", g.s("name")));
    }
    let problems = get_booking_problems(&mut req.db, &members, &date, &start, &end, &HashMap::new()).await?;
    let mut list = Vec::new();
    let mut free = 0;
    for m in &members {
        match problems.get(&m.s("invNo")) {
            None => {
                free += 1;
                list.push(json!({ "invNo": m.v("invNo"), "title": m.v("title"), "ok": true, "reason": "", "code": "" }));
            }
            Some(p) => list.push(json!({ "invNo": m.v("invNo"), "title": m.v("title"), "ok": false, "reason": p.reason, "code": p.code })),
        }
    }
    Ok(json!({ "set": { "id": g.v("id"), "code": g.v("code"), "name": g.v("name") }, "total": members.len(), "available": free, "members": list }).into())
}

pub async fn invoke_api_booking_create(req: &mut Req) -> ApiResult<Reply> {
    let c = booking_cfg();
    let input = req.body().await?;
    let date = get_in_str(&input, "date", 10, true, "Datum")?;
    let start = get_in_str(&input, "start", 5, true, "Beginn")?;
    let end = get_in_str(&input, "end", 5, true, "Ende")?;
    let purpose = get_in_str(&input, "purpose", 200, false, "Verwendungszweck")?;
    let partial = get_in_bool(&input, "partial");

    let mut explicit: Vec<String> = Vec::new();
    let raw = oget(&input, "invNos");
    if !raw.is_null() {
        let Some(list) = as_enumerable(&raw) else {
            stop_api!(400, "Bitte wählen Sie mindestens ein Medium oder Set aus.");
        };
        for x in &list {
            let inv = format_inv_no(&ps_str(x));
            if !test_inv_no(&inv) {
                stop_api!(400, "Ungültige Inventarnummer.");
            }
            if !explicit.contains(&inv) {
                explicit.push(inv);
            }
        }
    }
    let set_ids = get_id_list(&input, "setIds", 20, "Ungültiges Set.")?;
    if explicit.is_empty() && set_ids.is_empty() {
        stop_api!(400, "Bitte wählen Sie mindestens ein Medium oder Set aus.");
    }
    if explicit.len() > 60 {
        stop_api!(400, "Es können höchstens 60 einzelne Medien auf einmal gebucht werden. Ganze Sets buchen Sie als Set.");
    }
    explicit.sort();

    test_booking_window(&date, &start, &end)?;
    let scope = get_scope_params(req, "", false);
    let s = req.sess();
    let sam = s.sam.clone();
    let label = if s.name.is_empty() { sam.clone() } else { s.name.clone() };
    let tp = params! {"date" => date.as_str(), "startt" => start.as_str(), "endt" => end.as_str()};
    let process_id = uuid::Uuid::new_v4().to_string();
    let max_adv = c.in_get("MaxAdvanceDays").unwrap_or_default();

    let r = tx!(req.db, {
        let chk = req
            .db
            .row(
                &format!("SELECT ({SQL_BOOK_END} > now()) AS future_ok, (@date::date <= (now() AT TIME ZONE 'Europe/Berlin')::date + @adv) AS adv_ok"),
                &params! {"date" => date.as_str(), "endt" => end.as_str(), "adv" => ps_long0(&max_adv) as i32},
            )
            .await?;
        if !chk.b("futureOk") {
            stop_api!(400, "Dieser Zeitraum liegt bereits in der Vergangenheit.");
        }
        if !chk.b("advOk") {
            stop_api!(400, format!("Buchungen sind höchstens {} Tage im Voraus möglich.", ps_str(&max_adv)));
        }

        let sets = if set_ids.is_empty() { vec![] } else { get_bookable_set_rows(req, &set_ids).await? };
        let set_by_id: HashMap<i64, Obj> = sets.iter().map(|g| (g.i("id"), g.clone())).collect();

        let items = req
            .db
            .rows(
                "SELECT i.inv_no, i.tenant_id, m.title, i.status, i.bookable, i.group_id FROM items i JOIN meta_records m ON m.id = i.meta_id WHERE i.inv_no = ANY(@invs) OR (i.group_id = ANY(@sets) AND i.status <> 'retired') ORDER BY i.inv_no FOR UPDATE OF i",
                &params! {"invs" => explicit.clone(), "sets" => set_ids.clone()},
            )
            .await?;
        let have: HashMap<String, &Obj> = items.iter().map(|it| (it.s("invNo"), it)).collect();
        for inv in &explicit {
            if !have.contains_key(inv) {
                stop_api!(404, format!("Medium {inv} nicht gefunden."));
            }
        }
        if items.len() > BOOKING_MAX_ITEMS {
            stop_api!(400, format!("Es können höchstens {BOOKING_MAX_ITEMS} Medien auf einmal gebucht werden."));
        }
        let mut set_of: HashMap<String, Obj> = HashMap::new();
        for it in &items {
            if !it.is_null("groupId") {
                if let Some(g) = set_by_id.get(&it.i("groupId")) {
                    set_of.insert(it.s("invNo"), g.clone());
                }
            }
        }
        for g in &sets {
            let n = items.iter().filter(|it| !it.is_null("groupId") && it.i("groupId") == g.i("id")).count();
            if n == 0 {
                stop_api!(409, format!("Das Set '{}' enthält keine Medien.", g.s("name")));
            }
        }
        for it in &items {
            if !scope.all && !ps_eq(&scope.tenant, &it.s("tenantId")) {
                stop_api!(404, format!("Medium {} nicht gefunden.", it.s("invNo")));
            }
        }
        let mut need_bookable: HashMap<String, bool> = HashMap::new();
        for inv in &explicit {
            if !set_of.contains_key(inv) {
                need_bookable.insert(inv.clone(), true);
            }
        }
        let problems = get_booking_problems(&mut req.db, &items, &date, &start, &end, &need_bookable).await?;

        for inv in &explicit {
            if set_of.contains_key(inv) {
                continue;
            }
            if let Some(p) = problems.get(inv) {
                let code = if p.code == "loaned" || p.code == "booked" { p.code.clone() } else { String::new() };
                stop_api!(409, format!("{} ({}) {}.", p.title, p.inv_no, p.reason), code);
            }
        }
        let mut skipped: Vec<Value> = Vec::new();
        let mut set_stats: IndexMap<i64, (i64, String, i64, i64)> = IndexMap::new();
        for g in &sets {
            set_stats.insert(g.i("id"), (g.i("id"), g.s("name"), 0, 0));
        }
        for it in &items {
            let inv = it.s("invNo");
            let Some(g) = set_of.get(&inv) else {
                continue;
            };
            let st = set_stats.get_mut(&g.i("id")).unwrap();
            if problems.contains_key(&inv) {
                st.3 += 1;
            } else {
                st.2 += 1;
            }
        }
        for g in &sets {
            let st = set_stats[&g.i("id")].clone();
            if st.3 == 0 {
                continue;
            }
            if st.2 == 0 {
                stop_api!(409, format!("Im Set '{}' ist zu diesem Termin kein Medium frei.", g.s("name")), "setconflict");
            }
            if !partial {
                let mut example = String::new();
                for it in &items {
                    let inv = it.s("invNo");
                    if let (Some(sg), Some(p)) = (set_of.get(&inv), problems.get(&inv)) {
                        if sg.i("id") == g.i("id") {
                            example = format!("{} ({}) {}", p.title, inv, p.reason);
                            break;
                        }
                    }
                }
                stop_api!(409, format!("Im Set '{}' sind {} von {} Medien zu diesem Termin nicht frei, z. B. {}. Sie können das Set ohne diese Medien buchen.", g.s("name"), st.3, st.3 + st.2, example), "setconflict");
            }
        }
        let mut to_book: Vec<&Obj> = Vec::new();
        for it in &items {
            let inv = it.s("invNo");
            if let Some(p) = problems.get(&inv) {
                skipped.push(json!({ "invNo": inv, "title": it.s("title"), "reason": p.reason }));
            } else {
                to_book.push(it);
            }
        }
        if to_book.is_empty() {
            stop_api!(409, "Es ist nichts zu buchen.");
        }
        let cnt = req.db.scalar_i64("SELECT count(DISTINCT group_id) FROM bookings WHERE user_sam = @sam AND status = 'active' AND ends_at > now()", &params! {"sam" => sam.as_str()}).await?;
        if cnt >= BOOKING_MAX_OPEN_PROCESSES {
            stop_api!(409, "Sie haben bereits sehr viele kommende Buchungen. Bitte stornieren Sie nicht mehr benötigte Buchungen.");
        }
        for it in &to_book {
            let inv = it.s("invNo");
            let (sid, sname) = match set_of.get(&inv) {
                Some(g) => (Some(g.i("id")), Some(g.s("name"))),
                None => (None, None),
            };
            req.db
                .exec(
                    &format!(
                        "
INSERT INTO bookings (group_id, inv_no, tenant_id, user_sam, user_label, starts_at, ends_at, purpose, created_by, item_group_id, item_group_name)
VALUES (@gid::uuid, @inv, @tenant, @sam, @label, {SQL_BOOK_START}, {SQL_BOOK_END}, @purpose::text, @sam, @sid::bigint, @sname::text)
"
                    ),
                    &merge_params(&[&tp, &params! {"gid" => process_id.as_str(), "inv" => inv.as_str(), "tenant" => it.s("tenantId"), "sam" => sam.as_str(), "label" => label.as_str(), "purpose" => null_if_empty(&purpose), "sid" => sid, "sname" => sname}]),
                )
                .await?;
        }
        let set_info: Vec<Value> = sets
            .iter()
            .map(|g| {
                let st = &set_stats[&g.i("id")];
                json!({ "id": st.0, "name": st.1, "booked": st.2, "skipped": st.3 })
            })
            .collect();
        let mail_when = format!("{}, {} bis {} Uhr", format_mail_date(&date), start, end);
        let mail_items: Vec<Value> = to_book.iter().map(|it| json!({ "title": it.s("title"), "inv": it.s("invNo"), "when": mail_when })).collect();
        let set_names: Vec<String> = sets.iter().map(|g| g.s("name")).collect();
        let tenant0 = to_book[0].s("tenantId");
        let inv0 = to_book[0].s("invNo");
        add_mail_after_commit(req, &tenant0, "booking.created", &sam, json!({ "borrower": label, "items": mail_items, "purpose": purpose, "setName": set_names.join(", ") }));
        let inv_list: Vec<String> = to_book.iter().map(|it| it.s("invNo")).collect();
        let set_codes: Vec<String> = sets.iter().map(|g| g.s("code")).collect();
        write_audit(req, "booking.create", &inv0, Some(json!({ "invNos": inv_list, "sets": set_codes, "date": date, "start": start, "end": end, "skipped": skipped.len() })), &tenant0).await?;
        Ok(json!({ "ok": true, "groupId": process_id, "count": to_book.len(), "skipped": skipped, "sets": set_info }))
    });
    Ok(r.into())
}

const CANCEL_RETURNING: &str = "
RETURNING id, inv_no, tenant_id, user_sam, user_label,
          (SELECT i.title FROM item_full i WHERE i.inv_no = bookings.inv_no) AS title,
          to_char(starts_at AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY') AS day,
          to_char(starts_at AT TIME ZONE 'Europe/Berlin', 'HH24:MI') AS s,
          to_char(ends_at AT TIME ZONE 'Europe/Berlin', 'HH24:MI') AS e
";

pub async fn invoke_api_booking_cancel(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let all = req.qs("all") == "1";
    let s = req.sess();
    let scope = get_scope_params(req, "", false);
    let manage = test_permission(req, "bookings.manage").await?;
    let rows = req
        .db
        .rows(
            &format!(
                "
UPDATE bookings SET status = 'cancelled', cancelled_at = now(), cancelled_by = @sam, cancel_reason = 'Storniert'
WHERE status = 'active' AND ends_at > now()
  AND ((@all AND group_id = (SELECT g.group_id FROM bookings g WHERE g.id = @id)) OR id = @id)
  AND (user_sam = @sam OR (@manage AND (@scopeAll OR tenant_id = @scopeTenant)))
{CANCEL_RETURNING}"
            ),
            &merge_params(&[&scope.params(), &params! {"id" => id, "all" => all, "sam" => s.sam.as_str(), "manage" => manage}]),
        )
        .await?;
    if rows.is_empty() {
        stop_api!(404, "Buchung nicht gefunden (oder bereits vorbei).");
    }
    add_booking_cancel_mails(req, &rows, &s.name, "", &s.sam);
    let ids: Vec<Value> = rows.iter().map(|r| r.v("id")).collect();
    write_audit(req, "booking.cancel", &rows[0].s("invNo"), Some(json!({ "ids": ids })), &rows[0].s("tenantId")).await?;
    Ok(json!({ "ok": true, "cancelled": rows.len() }).into())
}

// ---------------------------------------------------------------------------
// Hilfsfunktionen für Ausleihe/Bestandspflege
// ---------------------------------------------------------------------------

/// Stop-FutureBookings (ohne Mail): kommende Buchungen eines Mediums stornieren; liefert die stornierten Zeilen
pub async fn stop_future_bookings(db: &mut Db, inv: &str, reason: &str, by: &str) -> ApiResult<Vec<Obj>> {
    db.rows(
        &format!(
            "
UPDATE bookings SET status = 'cancelled', cancelled_at = now(), cancelled_by = @by, cancel_reason = @reason
WHERE inv_no = @inv AND status = 'active' AND ends_at > now()
{CANCEL_RETURNING}"
        ),
        &params! {"inv" => inv, "reason" => reason, "by" => by},
    )
    .await
}

/// Stop-FutureBookings mit $Req: die Buchenden werden nach Abschluss der Anfrage per Mail benachrichtigt
pub async fn stop_future_bookings_req(req: &mut Req, inv: &str, reason: &str, by: &str) -> ApiResult<i64> {
    let rows = stop_future_bookings(&mut req.db, inv, reason, by).await?;
    if !rows.is_empty() {
        let s = req.sess();
        add_booking_cancel_mails(req, &rows, &s.name, reason, &s.sam);
    }
    Ok(rows.len() as i64)
}

/// Add-BookingCancelMails: je Schule und buchender Person eine Mail (Person nur, wenn sie nicht selbst storniert hat)
pub fn add_booking_cancel_mails(req: &mut Req, rows: &[Obj], by_name: &str, reason: &str, actor_sam: &str) {
    if ps_eq(&get_mail_mode(), "Off") {
        return;
    }
    let mut groups: IndexMap<String, Vec<&Obj>> = IndexMap::new();
    for r in rows {
        let k = format!("{}|{}", r.s("tenantId"), r.s("userSam"));
        groups.entry(k).or_default().push(r);
    }
    for (_, list) in groups {
        let first = list[0];
        let items: Vec<Value> = list.iter().map(|r| json!({ "title": r.s("title"), "inv": r.s("invNo"), "when": format!("{}, {} bis {} Uhr", r.s("day"), r.s("s"), r.s("e")) })).collect();
        let mut person = first.s("userSam");
        if ps_eq(&person, actor_sam) {
            person = String::new();
        }
        add_mail_after_commit(req, &first.s("tenantId"), "booking.cancelled", &person, json!({ "borrower": first.s("userLabel"), "items": items, "by": by_name, "reason": reason }));
    }
}

/// Get-LoanBookingConflict: Buchung einer anderen Person bis zum Rückgabetermin?
pub async fn get_loan_booking_conflict(db: &mut Db, inv: &str, due_date: &str, sams: &[Option<String>]) -> ApiResult<Option<Obj>> {
    let sams: Vec<String> = sams.iter().flatten().filter(|s| !s.is_empty()).cloned().collect();
    db.row(
        "
SELECT b.user_label,
       to_char(b.starts_at AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY') AS day,
       to_char(b.starts_at AT TIME ZONE 'Europe/Berlin', 'HH24:MI') AS s,
       to_char(b.ends_at AT TIME ZONE 'Europe/Berlin', 'HH24:MI') AS e
FROM bookings b
WHERE b.inv_no = @inv AND b.status = 'active' AND b.ends_at > now()
  AND b.starts_at < ((@due::date + 1)::timestamp AT TIME ZONE 'Europe/Berlin')
  AND (b.user_sam IS NULL OR NOT (b.user_sam = ANY(@sams)))
ORDER BY b.starts_at LIMIT 1
",
        &params! {"inv" => inv, "due" => due_date, "sams" => sams},
    )
    .await
}
