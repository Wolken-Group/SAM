//! Kategorien, Gruppen (Sets) und Sammel-Ausleihen (Api.Groups.ps1)
//!
//! Kategorien: pro Schule verwaltete Liste (flach, ohne Hierarchie). items.category bleibt der gespeicherte Text; die Verwaltung
//!   liefert Auswahlliste, Umbenennen/Zusammenführen an einer Stelle und optional eine abweichende Leihfrist.
//! Gruppen: ein Medium gehört zu höchstens einer Gruppe (z. B. "Tablet-Koffer A"). Die Gruppe hat ein eigenes Etikett (GR-0001),
//!   wird in einem Zug an eine Klasse/Person verliehen und ebenso zurückgenommen. Jede Ausleihe bleibt eine Zeile je Medium;
//!   zusammengehörige Zeilen teilen sich loans.batch_id.

use crate::api::booking::{get_loan_booking_conflict, stop_future_bookings_req};
use crate::api::public::{assert_tenant_access, get_scope_params, get_write_tenant, param_long};
use crate::api::staff::{complete_loan_return, get_status_label, update_loan_due};
use crate::auth::permissions::hide_borrower_fields;
use crate::db::{merge_params, write_audit, Db};
use crate::domain::kinds::get_kind_keys;
use crate::domain::{SQL_CAT_JOIN, SQL_LOAN_DAYS};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::mail::{add_mail_after_commit, format_mail_date};
use crate::util::*;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};

// ---------------------------------------------------------------------------
// Hilfsfunktionen
// ---------------------------------------------------------------------------

/// Get-InvNoList: Liste von Inventarnummern aus dem JSON-Body (eindeutig, geprüft, ordinal sortiert)
pub fn get_inv_no_list(input: &Obj, key: &str, max: usize, required: bool) -> ApiResult<Vec<String>> {
    let raw = oget(input, key);
    if raw.is_null() {
        if required {
            stop_api!(400, "Bitte wählen Sie mindestens ein Medium aus.");
        }
        return Ok(vec![]);
    }
    let Some(list) = as_enumerable(&raw) else {
        stop_api!(400, "Ungültige Liste von Inventarnummern.");
    };
    let mut set: BTreeSet<String> = BTreeSet::new();
    for x in &list {
        let inv = format_inv_no(&ps_str(x));
        if !test_inv_no(&inv) {
            stop_api!(400, "Ungültige Inventarnummer in der Liste.");
        }
        set.insert(inv);
    }
    if set.len() > max {
        stop_api!(400, format!("Es können höchstens {max} Medien auf einmal verarbeitet werden."));
    }
    if required && set.is_empty() {
        stop_api!(400, "Bitte wählen Sie mindestens ein Medium aus.");
    }
    Ok(set.into_iter().collect())
}

fn squash_ws(s: &str) -> String {
    net_trim(&rx(r"\s+").replace_all(s, " ")).to_string()
}

/// Resolve-CategoryName: Kategorie-Name in die verwaltete Schreibweise bringen; unbekannte Namen werden angelegt. Leer → None.
pub async fn resolve_category_name(db: &mut Db, tenant: &str, name: &Value) -> ApiResult<Option<String>> {
    let n = ps_str(name);
    if net_trim(&n).is_empty() {
        return Ok(None);
    }
    let n = squash_ws(&n);
    if len_utf16(&n) > 80 {
        stop_api!(400, "'Kategorie' ist zu lang (maximal 80 Zeichen).");
    }
    let p = params! {"t" => tenant, "n" => n.as_str()};
    let hit = db.scalar("SELECT name FROM categories WHERE tenant_id = @t AND lower(name) = lower(@n)", &p).await?;
    if !hit.is_null() {
        return Ok(Some(hit.as_str()));
    }
    db.exec("INSERT INTO categories (tenant_id, name) VALUES (@t, @n) ON CONFLICT DO NOTHING", &p).await?;
    let hit = db.scalar("SELECT name FROM categories WHERE tenant_id = @t AND lower(name) = lower(@n)", &p).await?;
    if !hit.is_null() {
        return Ok(Some(hit.as_str()));
    }
    Ok(Some(n))
}

/// Get-GroupRow: Gruppe nach ID oder Etikett (GR-0001); nur eigene Schule (Schulträger: alle)
pub async fn get_group_row(req: &mut Req, key: &str, lock: bool) -> ApiResult<Obj> {
    let is_code = cmatch(key, r"^GR-[0-9]{4,12}$");
    let (cond, p) = if is_code {
        ("g.code = @k", params! {"k" => key})
    } else {
        let Some(id) = parse_net_int(key) else {
            stop_api!(404, "Gruppe nicht gefunden.");
        };
        ("g.id = @k", params! {"k" => id})
    };
    let suffix = if lock { " FOR UPDATE OF g" } else { "" };
    let sql = format!(
        "SELECT g.id, g.code, g.name, g.description, g.bookable, g.visible, g.guest_browse, g.tenant_id, t.short_name AS tenant_name, t.guest_browse AS tenant_guest_browse, cardinality(t.guest_subnets) > 0 AS tenant_guest_nets FROM item_groups g JOIN tenants t ON t.id = g.tenant_id WHERE {cond}{suffix}"
    );
    let Some(g) = req.db.row(&sql, &p).await? else {
        stop_api!(404, "Gruppe nicht gefunden.");
    };
    let s = req.sess();
    if s.role != "admin" && !ps_eq(&s.tenant_id.unwrap_or_default(), &g.s("tenantId")) {
        stop_api!(404, "Gruppe nicht gefunden.");
    }
    Ok(g)
}

/// Resolve-GroupInput: groupId aus dem Body (Medium anlegen/ändern): None = keine Gruppe, sonst die geprüfte ID
pub async fn resolve_group_input(db: &mut Db, tenant: &str, input: &Obj) -> ApiResult<Option<i64>> {
    let v = oget(input, "groupId");
    if v.is_null() || ps_str(&v).is_empty() {
        return Ok(None);
    }
    let id = match try_parse_long(&v) {
        Some(id) if id >= 1 => id,
        _ => stop_api!(400, "Ungültige Gruppe."),
    };
    let g = db.row("SELECT id, tenant_id FROM item_groups WHERE id = @id", &params! {"id" => id}).await?;
    match g {
        Some(g) if g.s("tenantId") == tenant => Ok(Some(id)),
        _ => stop_api!(400, "Die gewählte Gruppe existiert nicht (oder gehört zu einer anderen Schule)."),
    }
}

/// Resolve-GroupByName: Gruppe zum Namen (Import): vorhandene suchen, sonst anlegen. Liefert die ID.
pub async fn resolve_group_by_name(db: &mut Db, tenant: &str, name: &str, by: &str) -> ApiResult<i64> {
    let n = squash_ws(name);
    let p = params! {"t" => tenant, "n" => n.as_str(), "by" => by};
    let id = db.scalar("SELECT id FROM item_groups WHERE tenant_id = @t AND lower(name) = lower(@n)", &p).await?;
    if !id.is_null() {
        return Ok(id.as_i64());
    }
    let mut id = db.scalar("INSERT INTO item_groups (tenant_id, name, created_by) VALUES (@t, @n, @by) ON CONFLICT DO NOTHING RETURNING id", &p).await?;
    if id.is_null() {
        id = db.scalar("SELECT id FROM item_groups WHERE tenant_id = @t AND lower(name) = lower(@n)", &p).await?;
    }
    Ok(id.as_i64())
}

// ---------------------------------------------------------------------------
// Kategorien
// ---------------------------------------------------------------------------

pub async fn invoke_api_categories(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let keys = get_kind_keys(Some(&mut req.db)).await;
    let t = get_query_choice(req.q("type").as_deref(), &keys.iter().map(|s| s.as_str()).collect::<Vec<_>>());
    let rows = req
        .db
        .rows(
            "
SELECT c.id, c.name, c.item_type, c.loan_days, c.tenant_id, t.short_name AS tenant_name,
       (SELECT count(*) FROM items i WHERE i.tenant_id = c.tenant_id AND lower(i.category) = lower(c.name)) AS item_count
FROM categories c
JOIN tenants t ON t.id = c.tenant_id
WHERE (@scopeAll OR c.tenant_id = @scopeTenant)
  AND (@type = '' OR c.item_type IS NULL OR c.item_type = @type)
ORDER BY lower(c.name), c.id
LIMIT 1000
",
            &merge_params(&[&scope.params(), &params! {"type" => t}]),
        )
        .await?;
    Ok(json!({ "categories": rows }).into())
}

struct CategoryInput {
    name: String,
    item_type: Option<String>,
    loan_days: Option<i64>,
}

async fn read_category_input(input: &Obj) -> ApiResult<CategoryInput> {
    let name = squash_ws(&get_in_str(input, "name", 80, true, "Name der Kategorie")?);
    let t = get_in_str(input, "itemType", 20, false, "Grundart")?;
    if !t.is_empty() && !ps_in(&t, &get_kind_keys(None).await) {
        stop_api!(400, "Ungültige Grundart.");
    }
    let d = get_in_int(input, "loanDays", 1, 365, 0, "Leihfrist")?;
    Ok(CategoryInput { name, item_type: null_if_empty(&t), loan_days: if d > 0 { Some(d) } else { None } })
}

pub async fn invoke_api_category_create(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let tenant = get_write_tenant(req)?;
    let c = read_category_input(&input).await?;
    let dup = req.db.scalar("SELECT 1 FROM categories WHERE tenant_id = @t AND lower(name) = lower(@n)", &params! {"t" => tenant.as_str(), "n" => c.name.as_str()}).await?;
    if !dup.is_null() {
        stop_api!(409, "Diese Kategorie gibt es schon.");
    }
    let id = req
        .db
        .scalar_i64(
            "INSERT INTO categories (tenant_id, name, item_type, loan_days) VALUES (@t, @n, @type::text, @days::int) RETURNING id",
            &params! {"t" => tenant.as_str(), "n" => c.name.as_str(), "type" => c.item_type.clone(), "days" => c.loan_days},
        )
        .await?;
    write_audit(req, "category.create", &c.name, Some(json!({ "id": id })), &tenant).await?;
    Ok(json!({ "ok": true, "id": id }).into())
}

pub async fn invoke_api_category_update(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let input = req.body().await?;
    let c = read_category_input(&input).await?;
    let by = req.sam();
    let r = tx!(req.db, {
        let Some(cur) = req.db.row("SELECT id, tenant_id, name FROM categories WHERE id = @id FOR UPDATE", &params! {"id" => id}).await? else {
            stop_api!(404, "Kategorie nicht gefunden.");
        };
        let tenant = cur.s("tenantId");
        assert_tenant_access(req, &tenant)?;
        let dup = req
            .db
            .scalar("SELECT 1 FROM categories WHERE tenant_id = @t AND lower(name) = lower(@n) AND id <> @id", &params! {"t" => tenant.as_str(), "n" => c.name.as_str(), "id" => id})
            .await?;
        if !dup.is_null() {
            stop_api!(409, "Eine Kategorie mit diesem Namen gibt es schon. Weisen Sie die Medien stattdessen dieser Kategorie zu.");
        }
        let mut moved = 0u64;
        if c.name != cur.s("name") {
            moved = req
                .db
                .exec(
                    "UPDATE items SET category = @new, updated_at = now(), updated_by = @by WHERE tenant_id = @t AND lower(category) = lower(@old)",
                    &params! {"new" => c.name.as_str(), "old" => cur.s("name"), "t" => tenant.as_str(), "by" => by.as_str()},
                )
                .await?;
        }
        req.db
            .exec(
                "UPDATE categories SET name = @n, item_type = @type::text, loan_days = @days::int WHERE id = @id",
                &params! {"n" => c.name.as_str(), "type" => c.item_type.clone(), "days" => c.loan_days, "id" => id},
            )
            .await?;
        write_audit(req, "category.update", &c.name, Some(json!({ "id": id, "from": cur.s("name"), "renamedItems": moved })), &tenant).await?;
        Ok(json!({ "ok": true, "renamedItems": moved }))
    });
    Ok(r.into())
}

pub async fn invoke_api_category_delete(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let r = tx!(req.db, {
        let Some(cur) = req.db.row("SELECT id, tenant_id, name FROM categories WHERE id = @id FOR UPDATE", &params! {"id" => id}).await? else {
            stop_api!(404, "Kategorie nicht gefunden.");
        };
        let tenant = cur.s("tenantId");
        assert_tenant_access(req, &tenant)?;
        let n = req.db.scalar_i64("SELECT count(*) FROM items WHERE tenant_id = @t AND lower(category) = lower(@n)", &params! {"t" => tenant.as_str(), "n" => cur.s("name")}).await?;
        if n > 0 {
            stop_api!(409, format!("Die Kategorie wird noch von {n} Medien verwendet. Weisen Sie diesen zuerst eine andere Kategorie zu."));
        }
        req.db.exec("DELETE FROM categories WHERE id = @id", &params! {"id" => id}).await?;
        write_audit(req, "category.delete", &cur.s("name"), None, &tenant).await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r.into())
}

/// Sammelaktion im Bestand: Kategorie für ausgewählte Medien setzen (leer = Kategorie entfernen)
pub async fn invoke_api_items_category(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let tenant = get_write_tenant(req)?;
    let invs = get_inv_no_list(&input, "invNos", 500, true)?;
    let cat_in = get_in_str(&input, "category", 80, false, "Kategorie")?;
    let by = req.sam();
    let r = tx!(req.db, {
        // Gibt es nichts zu ändern, wird auch keine Kategorie angelegt.
        let eligible = req.db.scalar_i64("SELECT count(*) FROM items WHERE inv_no = ANY(@invs) AND tenant_id = @t", &params! {"invs" => invs.clone(), "t" => tenant.as_str()}).await?;
        if eligible == 0 {
            return Ok(json!({ "ok": true, "updated": 0, "skipped": invs.len(), "category": cat_in }));
        }
        let cat = resolve_category_name(&mut req.db, &tenant, &Value::String(cat_in.clone())).await?;
        let rows = req
            .db
            .rows(
                "UPDATE items SET category = @c::text, updated_at = now(), updated_by = @by WHERE inv_no = ANY(@invs) AND tenant_id = @t RETURNING inv_no",
                &params! {"c" => cat.clone(), "by" => by.as_str(), "invs" => invs.clone(), "t" => tenant.as_str()},
            )
            .await?;
        write_audit(req, "items.category", "", Some(json!({ "category": cat, "count": rows.len() })), &tenant).await?;
        Ok(json!({ "ok": true, "updated": rows.len(), "skipped": invs.len() - rows.len(), "category": cat }))
    });
    Ok(r.into())
}

/// Freigaben "ausleihbar" und "reservierbar" für mehrere Medien auf einmal setzen (nicht angegebene bleiben unverändert)
pub async fn invoke_api_items_flags(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let tenant = get_write_tenant(req)?;
    let invs = get_inv_no_list(&input, "invNos", 500, true)?;
    let loan = if oget(&input, "loanable").is_null() { None } else { Some(get_in_bool(&input, "loanable")) };
    let book = if oget(&input, "bookable").is_null() { None } else { Some(get_in_bool(&input, "bookable")) };
    if loan.is_none() && book.is_none() {
        stop_api!(400, "Bitte „ausleihbar“ und/oder „reservierbar“ angeben.");
    }
    let by = req.sam();
    let r = tx!(req.db, {
        let rows = req.db.rows("SELECT inv_no, loanable, bookable, status FROM items WHERE inv_no = ANY(@invs) AND tenant_id = @t FOR UPDATE", &params! {"invs" => invs.clone(), "t" => tenant.as_str()}).await?;
        let mut cancelled_res = 0u64;
        let mut cancelled_book = 0i64;
        for r in &rows {
            let inv = r.s("invNo");
            let new_loan = loan.unwrap_or(r.b("loanable"));
            let new_book = book.unwrap_or(r.b("bookable"));
            req.db
                .exec("UPDATE items SET loanable = @l, bookable = @b, updated_at = now(), updated_by = @by WHERE inv_no = @i", &params! {"l" => new_loan, "b" => new_book, "by" => by.as_str(), "i" => inv.as_str()})
                .await?;
            if r.b("loanable") && !new_loan {
                cancelled_res += req.db.exec("UPDATE reservations SET status = 'cancelled', closed_at = now() WHERE inv_no = @i AND status = 'open'", &params! {"i" => inv.as_str()}).await?;
            }
            if r.b("bookable") && !new_book {
                cancelled_book += stop_future_bookings_req(req, &inv, "Medium ist nicht mehr reservierbar", &by).await?;
            }
        }
        write_audit(
            req,
            "items.flags",
            "",
            Some(json!({ "loanable": loan, "bookable": book, "count": rows.len(), "cancelledReservations": cancelled_res, "cancelledBookings": cancelled_book })),
            &tenant,
        )
        .await?;
        Ok(json!({ "ok": true, "updated": rows.len(), "skipped": invs.len() - rows.len(), "cancelledReservations": cancelled_res, "cancelledBookings": cancelled_book }))
    });
    Ok(r.into())
}

// ---------------------------------------------------------------------------
// Gruppen
// ---------------------------------------------------------------------------

pub async fn invoke_api_groups(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let search = get_search_clause("lower(g.name || ' ' || g.code || ' ' || coalesce(g.description, ''))", &req.qs("q"), "q");
    let sql = format!(
        "
SELECT g.id, g.code, g.name, g.description, g.bookable, g.visible, g.guest_browse, g.tenant_id, t.short_name AS tenant_name,
       count(i.inv_no) AS member_count,
       count(i.inv_no) FILTER (WHERE i.status = 'active' AND l.id IS NULL) AS available_count,
       count(i.inv_no) FILTER (WHERE l.id IS NOT NULL) AS loaned_count,
       count(i.inv_no) FILTER (WHERE l.id IS NOT NULL AND l.due_date < current_date) AS overdue_count,
       count(i.inv_no) FILTER (WHERE i.status <> 'active') AS unavailable_count,
       min(i.item_type) AS item_type
FROM item_groups g
JOIN tenants t ON t.id = g.tenant_id
LEFT JOIN items i ON i.group_id = g.id AND i.status <> 'retired'
LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
WHERE (@scopeAll OR g.tenant_id = @scopeTenant) {}
GROUP BY g.id, t.short_name
ORDER BY lower(g.name), g.id
LIMIT 500
",
        search.sql
    );
    let rows = req.db.rows(&sql, &merge_params(&[&scope.params(), &search.params])).await?;
    Ok(json!({ "groups": rows }).into())
}

/// Gruppe mit Mitgliedern. Der Schlüssel ist die ID oder das Etikett (GR-0001) – so findet der Scanner am Schalter die Gruppe.
pub async fn invoke_api_group_get(req: &mut Req) -> ApiResult<Reply> {
    let key = req.p("id");
    let mut g = get_group_row(req, &key, false).await?;
    let mut members = req
        .db
        .rows(
            &format!(
                "
SELECT i.inv_no, i.title, i.item_type, i.serial_no, i.status, i.category, i.location, i.cover_id, i.bookable, i.loanable,
       (l.id IS NOT NULL) AS loaned, l.id AS loan_id, l.borrower_label AS borrower, l.due_date AS due_date, l.batch_id,
       (l.id IS NOT NULL AND l.due_date < current_date) AS overdue,
       {SQL_LOAN_DAYS} AS default_days
FROM item_full i
JOIN tenants t ON t.id = i.tenant_id
{SQL_CAT_JOIN}
LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
WHERE i.group_id = @gid AND i.status <> 'retired'
ORDER BY i.inv_no
LIMIT 500
"
            ),
            &params! {"gid" => g.i("id")},
        )
        .await?;
    hide_borrower_fields(req, &mut members, &["borrower", "loanId", "batchId"]).await?;
    let (mut lendable, mut loaned, mut days) = (0i64, 0i64, 0i64);
    for m in &members {
        if m.b("loaned") {
            loaned += 1;
        } else if ps_eq(&m.s("status"), "active") {
            lendable += 1;
            let d = m.i("defaultDays");
            if days == 0 || d < days {
                days = d;
            }
        }
    }
    if days == 0 {
        days = 7;
    }
    let due = req.db.scalar_str("SELECT to_char(current_date + @d::int, 'YYYY-MM-DD')", &params! {"d" => days as i32}).await?;
    g.insert("members".into(), json!(members));
    g.insert("lendableCount".into(), json!(lendable));
    g.insert("loanedCount".into(), json!(loaned));
    g.insert("defaultDays".into(), json!(days));
    g.insert("defaultDueDate".into(), json!(due));
    Ok(g.into())
}

pub async fn invoke_api_group_create(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let tenant = get_write_tenant(req)?;
    let name = squash_ws(&get_in_str(&input, "name", 120, true, "Name der Gruppe")?);
    let desc = null_if_empty(&get_in_str(&input, "description", 500, false, "Beschreibung")?);
    let invs = get_inv_no_list(&input, "invNos", 500, false)?;
    // neue Sets sind im Kalender reservierbar, solange niemand etwas anderes festlegt
    let bookable = if has_key(&input, "bookable") { get_in_bool(&input, "bookable") } else { true };
    // „nicht sichtbar“ = reine Funktionsgruppe (Medien erscheinen nicht im Stöbern, Gruppe nicht im Bestand)
    let visible = if has_key(&input, "visible") { get_in_bool(&input, "visible") } else { true };
    // im Stöbern ohne Anmeldung (Schulnetz) nur, wenn ausdrücklich gewählt
    let guest = if has_key(&input, "guestBrowse") { get_in_bool(&input, "guestBrowse") } else { false };
    let by = req.sam();
    let r = tx!(req.db, {
        let dup = req.db.scalar("SELECT 1 FROM item_groups WHERE tenant_id = @t AND lower(name) = lower(@n)", &params! {"t" => tenant.as_str(), "n" => name.as_str()}).await?;
        if !dup.is_null() {
            stop_api!(409, "Eine Gruppe mit diesem Namen gibt es schon.");
        }
        let g = req
            .db
            .row(
                "INSERT INTO item_groups (tenant_id, name, description, bookable, visible, guest_browse, created_by) VALUES (@t, @n, @d::text, @b, @v, @gb, @by) RETURNING id, code",
                &params! {"t" => tenant.as_str(), "n" => name.as_str(), "d" => desc.clone(), "b" => bookable, "v" => visible, "gb" => guest, "by" => by.as_str()},
            )
            .await?
            .unwrap_or_default();
        let mut added = 0u64;
        if !invs.is_empty() {
            added = add_group_members(req, g.i("id"), &tenant, &invs, false).await?.0;
        }
        write_audit(req, "group.create", &g.s("code"), Some(json!({ "name": name, "members": added, "visible": visible, "guestBrowse": guest })), &tenant).await?;
        Ok(json!({ "ok": true, "id": g.v("id"), "code": g.v("code"), "added": added }))
    });
    Ok(r.into())
}

pub async fn invoke_api_group_update(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let name = squash_ws(&get_in_str(&input, "name", 120, true, "Name der Gruppe")?);
    let desc = null_if_empty(&get_in_str(&input, "description", 500, false, "Beschreibung")?);
    // nicht angegeben = unverändert
    let opt_bool = |k: &str| if oget(&input, k).is_null() { None } else { Some(get_in_bool(&input, k)) };
    let bookable = opt_bool("bookable");
    let visible = opt_bool("visible");
    let guest = opt_bool("guestBrowse");
    let key = req.p("id");
    let r = tx!(req.db, {
        let g = get_group_row(req, &key, true).await?;
        let tenant = g.s("tenantId");
        let dup = req
            .db
            .scalar("SELECT 1 FROM item_groups WHERE tenant_id = @t AND lower(name) = lower(@n) AND id <> @id", &params! {"t" => tenant.as_str(), "n" => name.as_str(), "id" => g.i("id")})
            .await?;
        if !dup.is_null() {
            stop_api!(409, "Eine Gruppe mit diesem Namen gibt es schon.");
        }
        req.db
            .exec(
                "UPDATE item_groups SET name = @n, description = @d::text, bookable = COALESCE(@b::boolean, bookable), visible = COALESCE(@v::boolean, visible), guest_browse = COALESCE(@gb::boolean, guest_browse) WHERE id = @id",
                &params! {"n" => name.as_str(), "d" => desc.clone(), "b" => bookable, "v" => visible, "gb" => guest, "id" => g.i("id")},
            )
            .await?;
        write_audit(req, "group.update", &g.s("code"), Some(json!({ "name": name, "bookable": bookable, "visible": visible, "guestBrowse": guest })), &tenant).await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r.into())
}

pub async fn invoke_api_group_delete(req: &mut Req) -> ApiResult<Reply> {
    let key = req.p("id");
    let r = tx!(req.db, {
        let g = get_group_row(req, &key, true).await?;
        let open = req.db.scalar_i64("SELECT count(*) FROM loans l JOIN items i ON i.inv_no = l.inv_no WHERE i.group_id = @id AND l.return_date IS NULL", &params! {"id" => g.i("id")}).await?;
        if open > 0 {
            stop_api!(409, format!("Zur Gruppe gehören noch {open} ausgeliehene Medien. Bitte zuerst zurücknehmen."));
        }
        req.db.exec("DELETE FROM item_groups WHERE id = @id", &params! {"id" => g.i("id")}).await?;
        write_audit(req, "group.delete", &g.s("code"), Some(json!({ "name": g.s("name") })), &g.s("tenantId")).await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r.into())
}

/// Add-GroupMembers: Medien zur Gruppe hinzufügen (Transaktion des Aufrufers). Ein Medium gehört zu höchstens einer Gruppe;
/// liegt es schon in einer anderen, wird erst nach Bestätigung (move) umgehängt. Liefert (hinzugefügt, umgehängt).
async fn add_group_members(req: &mut Req, group_id: i64, group_tenant: &str, invs: &[String], mv: bool) -> ApiResult<(u64, usize)> {
    let rows = req
        .db
        .rows(
            "SELECT i.inv_no, i.tenant_id, i.group_id, g.name AS group_name FROM items i LEFT JOIN item_groups g ON g.id = i.group_id WHERE i.inv_no = ANY(@invs) ORDER BY i.inv_no FOR UPDATE OF i",
            &params! {"invs" => invs.to_vec()},
        )
        .await?;
    if rows.len() != invs.len() {
        let have: HashSet<String> = rows.iter().map(|r| r.s("invNo")).collect();
        for i in invs {
            if !have.contains(i) {
                stop_api!(404, format!("Medium {i} nicht gefunden."));
            }
        }
    }
    let mut other: Vec<String> = Vec::new();
    for r in &rows {
        if !ps_eq(&r.s("tenantId"), group_tenant) {
            stop_api!(409, format!("Das Medium {} gehört zu einer anderen Schule und kann nicht in diese Gruppe.", r.s("invNo")));
        }
        if !r.is_null("groupId") && r.i("groupId") != group_id {
            other.push(format!("{} ({})", r.s("invNo"), r.s("groupName")));
        }
    }
    if !other.is_empty() && !mv {
        let mut show = other.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
        if other.len() > 5 {
            show.push_str(" …");
        }
        stop_api!(409, format!("Folgende Medien sind schon in einer anderen Gruppe: {show}. Sie werden nur dann umgehängt, wenn Sie das bestätigen."), "ingroup");
    }
    let n = req
        .db
        .exec(
            "UPDATE items SET group_id = @g, updated_at = now(), updated_by = @by WHERE inv_no = ANY(@invs) AND (group_id IS DISTINCT FROM @g)",
            &params! {"g" => group_id, "by" => req.sam(), "invs" => invs.to_vec()},
        )
        .await?;
    Ok((n, other.len()))
}

pub async fn invoke_api_group_members_add(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let invs = get_inv_no_list(&input, "invNos", 500, true)?;
    let mv = get_in_bool(&input, "move");
    let key = req.p("id");
    let r = tx!(req.db, {
        let g = get_group_row(req, &key, true).await?;
        let (added, moved) = add_group_members(req, g.i("id"), &g.s("tenantId"), &invs, mv).await?;
        write_audit(req, "group.members.add", &g.s("code"), Some(json!({ "count": added, "moved": moved })), &g.s("tenantId")).await?;
        Ok(json!({ "ok": true, "added": added, "moved": moved }))
    });
    Ok(r.into())
}

pub async fn invoke_api_group_members_remove(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let invs = get_inv_no_list(&input, "invNos", 500, true)?;
    let key = req.p("id");
    let r = tx!(req.db, {
        let g = get_group_row(req, &key, true).await?;
        let n = req
            .db
            .exec("UPDATE items SET group_id = NULL, updated_at = now(), updated_by = @by WHERE inv_no = ANY(@invs) AND group_id = @g", &params! {"g" => g.i("id"), "by" => req.sam(), "invs" => invs.clone()})
            .await?;
        write_audit(req, "group.members.remove", &g.s("code"), Some(json!({ "count": n })), &g.s("tenantId")).await?;
        Ok(json!({ "ok": true, "removed": n }))
    });
    Ok(r.into())
}

// ---------------------------------------------------------------------------
// Gruppen-Ausleihe: alle (gewählten) Medien der Gruppe in einem Vorgang an eine Person oder Klasse
// ---------------------------------------------------------------------------

pub async fn invoke_api_group_lend(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let sam = get_in_str(&input, "borrowerSam", 64, false, "Entleiher")?.to_lowercase();
    let mut label = get_in_str(&input, "borrowerLabel", 80, false, "Bezeichnung des Entleihers")?;
    let due_in = get_in_str(&input, "dueDate", 10, false, "Fälligkeitsdatum")?;
    let notes = get_in_str(&input, "notes", 300, false, "Bemerkung")?;
    let ignore_res = get_in_bool(&input, "ignoreReservation");
    let ignore_booking = get_in_bool(&input, "ignoreBooking");
    let explicit = !oget(&input, "invNos").is_null();
    let wanted = get_inv_no_list(&input, "invNos", 200, false)?;
    if explicit && wanted.is_empty() {
        stop_api!(400, "Bitte wählen Sie mindestens ein Medium der Gruppe aus.");
    }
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
    let key = req.p("id");
    let r = tx!(req.db, {
        let g = get_group_row(req, &key, true).await?;
        let tenant = g.s("tenantId");
        let members = req
            .db
            .rows(
                &format!(
                    "
SELECT i.inv_no, m.title, i.status, i.loanable, i.tenant_id, {SQL_LOAN_DAYS} AS days, l.id AS open_loan
FROM items i
JOIN meta_records m ON m.id = i.meta_id
JOIN tenants t ON t.id = i.tenant_id
{SQL_CAT_JOIN}
LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
WHERE i.group_id = @gid AND i.status <> 'retired'
ORDER BY i.inv_no
FOR UPDATE OF i
"
                ),
                &params! {"gid" => g.i("id")},
            )
            .await?;
        if members.is_empty() {
            stop_api!(409, "Die Gruppe enthält keine Medien.");
        }
        let by_inv: HashMap<String, &Obj> = members.iter().map(|m| (m.s("invNo"), m)).collect();
        let mut selected: Vec<&Obj> = Vec::new();
        if explicit {
            for w in &wanted {
                match by_inv.get(w) {
                    Some(m) => selected.push(m),
                    None => stop_api!(409, format!("Das Medium {w} gehört nicht zu dieser Gruppe.")),
                }
            }
        } else {
            selected.extend(members.iter());
        }
        let mut lend: Vec<&Obj> = Vec::new();
        let mut skipped: Vec<Value> = Vec::new();
        for m in selected {
            let why = if !m.is_null("openLoan") {
                "ist bereits ausgeliehen".to_string()
            } else if !m.b("loanable") {
                "ist nicht ausleihbar".to_string()
            } else if !ps_eq(&m.s("status"), "active") {
                format!("hat den Status '{}'", get_status_label(&m.s("status")))
            } else {
                String::new()
            };
            if why.is_empty() {
                lend.push(m);
            } else {
                skipped.push(json!({ "invNo": m.v("invNo"), "title": m.v("title"), "reason": why }));
            }
        }
        if explicit && !skipped.is_empty() {
            let s = &skipped[0];
            stop_api!(409, format!("{} ({}) {}. Bitte aktualisieren Sie die Auswahl.", ps_str(&s["title"]), ps_str(&s["invNo"]), ps_str(&s["reason"])));
        }
        if lend.is_empty() {
            stop_api!(409, "Kein Medium der Gruppe ist zurzeit ausleihbar.");
        }

        let ten = req.db.row("SELECT max_loans_per_user FROM tenants WHERE id = @t", &params! {"t" => tenant.as_str()}).await?;
        assert_tenant_access(req, &tenant)?;
        let mut borrower_sam: Option<String> = None;
        let mut borrower_label = label.clone();
        if !sam.is_empty() {
            let u = req.db.row("SELECT sam, display_name, tenant_id, enabled FROM users WHERE sam = @sam", &params! {"sam" => sam.as_str()}).await?;
            let Some(u) = u.filter(|u| u.b("enabled")) else {
                stop_api!(404, "Der Entleiher wurde nicht gefunden oder ist deaktiviert.");
            };
            if !ps_eq(&u.s("tenantId"), &tenant) {
                stop_api!(409, "Der Entleiher gehört zu einer anderen Schule als die Gruppe.");
            }
            // Eine Gruppen-Ausleihe zählt für die Höchstzahl als EINE Ausleihe
            let cnt = req.db.scalar_i64("SELECT count(DISTINCT coalesce(batch_id::text, id::text)) FROM loans WHERE borrower_sam = @sam AND return_date IS NULL", &params! {"sam" => sam.as_str()}).await?;
            if cnt >= ten.i("maxLoansPerUser") {
                stop_api!(409, format!("Der Entleiher hat bereits {cnt} Ausleihen (Höchstzahl: {}).", ten.s("maxLoansPerUser")));
            }
            borrower_sam = Some(sam.clone());
            borrower_label = u.s("displayName");
        }

        let invs: Vec<String> = lend.iter().map(|m| m.s("invNo")).collect();
        if !ignore_res {
            let queue = req
                .db
                .rows(
                    "SELECT DISTINCT ON (r.inv_no) r.inv_no, r.user_sam, u.display_name FROM reservations r JOIN users u ON u.sam = r.user_sam WHERE r.inv_no = ANY(@invs) AND r.status = 'open' ORDER BY r.inv_no, r.created_at",
                    &params! {"invs" => invs.clone()},
                )
                .await?;
            for f in &queue {
                if !ps_eq(&f.s("userSam"), borrower_sam.as_deref().unwrap_or("")) {
                    stop_api!(409, format!("Das Medium {} ist für {} vorgemerkt.", f.s("invNo"), f.s("displayName")), "reserved");
                }
            }
        }
        // Gemeinsame Leihfrist: gilt je Medium eine andere Frist, setzt die kürzeste das Datum (anpassbar im Dialog)
        let days = lend.iter().map(|m| m.i("days")).min().unwrap_or(0);
        if !due_in.is_empty() {
            let ok = req.db.scalar_bool("SELECT @due::date BETWEEN current_date AND current_date + 366", &params! {"due" => due_in.as_str()}).await?;
            if !ok {
                stop_api!(400, "Das Fälligkeitsdatum muss zwischen heute und einem Jahr in der Zukunft liegen.");
            }
        }
        if !ignore_booking {
            let due_check = if due_in.is_empty() { req.db.scalar_str("SELECT to_char(current_date + @days::int, 'YYYY-MM-DD')", &params! {"days" => days as i32}).await? } else { due_in.clone() };
            for m in &lend {
                if let Some(clash) = get_loan_booking_conflict(&mut req.db, &m.s("invNo"), &due_check, &[Some(by.clone()), borrower_sam.clone()]).await? {
                    stop_api!(
                        409,
                        format!("{} ({}) ist am {} von {} bis {} Uhr für {} gebucht.", m.s("title"), m.s("invNo"), clash.s("day"), clash.s("s"), clash.s("e"), clash.s("userLabel")),
                        "booked"
                    );
                }
            }
        }
        let batch = uuid::Uuid::new_v4().to_string();
        let mut due = Value::Null;
        for m in &lend {
            let loan = req
                .db
                .row(
                    "
INSERT INTO loans (inv_no, tenant_id, borrower_sam, borrower_label, due_date, lent_by, notes, batch_id, group_name)
VALUES (@inv, @tenant, @sam::text, @label, COALESCE(@due::date, current_date + @days::int), @by, @notes::text, @batch::uuid, @gname)
RETURNING id, due_date
",
                    &params! {
                        "inv" => m.s("invNo"), "tenant" => tenant.as_str(), "sam" => borrower_sam.clone(), "label" => borrower_label.as_str(),
                        "due" => null_if_empty(&due_in), "days" => days as i32, "by" => by.as_str(), "notes" => null_if_empty(&notes),
                        "batch" => batch.as_str(), "gname" => g.s("name")
                    },
                )
                .await?
                .unwrap_or_default();
            due = loan.v("dueDate");
        }
        if let Some(bs) = &borrower_sam {
            req.db
                .exec("UPDATE reservations SET status = 'fulfilled', closed_at = now() WHERE inv_no = ANY(@invs) AND user_sam = @sam AND status = 'open'", &params! {"invs" => invs.clone(), "sam" => bs.as_str()})
                .await?;
        }
        write_audit(req, "loan.batch.create", &g.s("code"), Some(json!({ "batch": batch, "group": g.s("name"), "borrower": borrower_label, "due": due, "invNos": invs })), &tenant).await?;
        let due_text = format_mail_date(&ps_str(&due));
        let mail_items: Vec<Value> = lend.iter().map(|m| json!({ "title": m.s("title"), "inv": m.s("invNo"), "due": due_text })).collect();
        add_mail_after_commit(req, &tenant, "loan.created", borrower_sam.as_deref().unwrap_or(""), json!({ "borrower": borrower_label, "items": mail_items }));
        Ok(json!({ "ok": true, "batchId": batch, "group": g.s("name"), "count": lend.len(), "borrower": borrower_label, "dueDate": due, "invNos": invs, "skipped": skipped }))
    });
    Ok(r.into())
}

// ---------------------------------------------------------------------------
// Sammel-Ausleihen (Rückgabe / Verlängerung mehrerer Medien, Anzeige eines Vorgangs)
// ---------------------------------------------------------------------------

pub async fn invoke_api_loan_batch(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, "", false);
    let batch = req.p("batch");
    let rows = req
        .db
        .rows(
            "
SELECT l.id, l.inv_no, i.title, i.item_type, i.serial_no, l.borrower_label AS borrower, l.loan_date, l.due_date, l.return_date, l.renewals, l.group_name,
       (l.return_date IS NULL AND l.due_date < current_date) AS overdue
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no
WHERE l.batch_id = @b::uuid AND (@scopeAll OR l.tenant_id = @scopeTenant)
ORDER BY (l.return_date IS NOT NULL), l.inv_no
LIMIT 500
",
            &merge_params(&[&scope.params(), &params! {"b" => batch.as_str()}]),
        )
        .await?;
    if rows.is_empty() {
        stop_api!(404, "Sammel-Ausleihe nicht gefunden.");
    }
    let open = rows.iter().filter(|r| r.is_null("returnDate")).count();
    Ok(json!({ "batchId": batch, "groupName": rows[0].v("groupName"), "borrower": rows[0].v("borrower"), "openCount": open, "loans": rows }).into())
}

/// Mehrere Medien auf einmal zurücknehmen; defects = Medien, die dabei als defekt markiert werden
pub async fn invoke_api_loans_return_many(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let invs = get_inv_no_list(&input, "invNos", 200, true)?;
    let defects = get_inv_no_list(&input, "defects", 200, false)?;
    let r = tx!(req.db, {
        let open = req.db.rows("SELECT inv_no FROM loans WHERE inv_no = ANY(@invs) AND return_date IS NULL ORDER BY inv_no", &params! {"invs" => invs.clone()}).await?;
        let have: HashSet<String> = open.iter().map(|o| o.s("invNo")).collect();
        let mut returned: Vec<Value> = Vec::new();
        let mut notes: Vec<Value> = Vec::new();
        let mut defect = 0;
        for inv in &invs {
            if !have.contains(inv) {
                continue;
            }
            let r = complete_loan_return(req, inv, ps_in(inv, &defects)).await?;
            if ps_bool(&r["markedDefect"]) {
                defect += 1;
            }
            returned.push(json!({ "invNo": r["invNo"], "title": r["title"], "overdue": r["overdue"], "markedDefect": r["markedDefect"] }));
            if ps_bool(&r["nextReservation"]) {
                notes.push(json!({ "invNo": r["invNo"], "title": r["title"], "name": r["nextReservation"] }));
            }
        }
        let skipped: Vec<&String> = invs.iter().filter(|i| !have.contains(*i)).collect();
        Ok(json!({ "ok": true, "returned": returned.len(), "defect": defect, "skipped": skipped, "reservations": notes, "items": returned }))
    });
    Ok(r.into())
}

pub async fn invoke_api_loans_renew_many(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let Some(raw) = as_enumerable(&oget(&input, "loanIds")) else {
        stop_api!(400, "Bitte wählen Sie mindestens eine Ausleihe aus.");
    };
    let mut ids: Vec<i64> = Vec::new();
    for x in &raw {
        let n = match try_parse_long(x) {
            Some(n) if n >= 1 => n,
            _ => stop_api!(400, "Ungültige Ausleihe in der Liste."),
        };
        if !ids.contains(&n) {
            ids.push(n);
        }
    }
    if ids.is_empty() {
        stop_api!(400, "Bitte wählen Sie mindestens eine Ausleihe aus.");
    }
    if ids.len() > 200 {
        stop_api!(400, "Es können höchstens 200 Ausleihen auf einmal verlängert werden.");
    }
    let r = tx!(req.db, {
        let open = req.db.rows("SELECT id FROM loans WHERE id = ANY(@ids) AND return_date IS NULL ORDER BY id", &params! {"ids" => ids.clone()}).await?;
        let mut due = Value::Null;
        for o in &open {
            let r = update_loan_due(req, o.i("id")).await?;
            if due.is_null() || ps_str(&r["dueDate"]) > ps_str(&due) {
                due = r["dueDate"].clone();
            }
        }
        Ok(json!({ "ok": true, "renewed": open.len(), "skipped": ids.len() - open.len(), "dueDate": due }))
    });
    Ok(r.into())
}
