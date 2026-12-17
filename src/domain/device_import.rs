//! Excel-Import für Geräte (DeviceImport.ps1), nur Schulträger
//!
//! Die Oberfläche liest die .xlsx-Datei im Browser, der Schulträger ordnet die Spalten zu; hierher kommen nur noch die Zeilen als JSON:
//!   POST /api/admin/device-import
//!   { kind, tenant, existing = skip|update, loanable, bookable, skipErrors, dryRun,
//!     rows: [ { line, tenant, inv, title, creator, serialNo, location, category, acquiredYear, condition, notes } ] }
//! Vorhandene Geräte werden über die Inventarnummer erkannt, ohne Inventarnummer über die Seriennummer (gleiche Grundart).
//! existing=update überschreibt nur Felder, die in der Zeile einen Wert haben; Freigaben gelten nur für neue Geräte.
//! Mit Fehlern wird nichts übernommen, außer skipErrors ist gesetzt (dann nur die fehlerfreien Zeilen).

use crate::api::groups::resolve_category_name;
use crate::api::staff::add_item_row;
use crate::config::cfg_i;
use crate::db::{write_audit, Db};
use crate::domain::inventory::new_inv_nos;
use crate::domain::kinds::{get_kind_entry, get_kind_label};
use crate::domain::records::{remove_record_if_unused, resolve_new_item_record, Actor};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::state::cfg;
use crate::util::*;
use chrono::Datelike;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Get-DeviceImportText
fn get_device_import_text(row: &Value, key: &str, max: usize, label: &str, errors: &mut Vec<String>) -> String {
    let mut v = String::new();
    if let Some(raw) = row.in_get(key).filter(|x| !x.is_null()) {
        if is_enumerable(&raw) {
            errors.push(format!("Ungültiger Wert in „{label}“."));
            return String::new();
        }
        let s = rx(r"[\x00-\x08\x0B\x0C\x0E-\x1F]").replace_all(&ps_str(&raw), " ").into_owned();
        v = net_trim(&rx(r"\s+").replace_all(&s, " ")).to_string();
    }
    if len_utf16(&v) > max {
        errors.push(format!("„{label}“ ist zu lang (höchstens {max} Zeichen)."));
    }
    v
}

#[derive(Default)]
struct Entry {
    /// false = keine gültige Zeile (kein Objekt): nur Zeile und Fehler
    valid: bool,
    line: i64,
    tenant: String,
    inv: String,
    serial: String,
    title: String,
    creator: String,
    location: String,
    category: String,
    condition: String,
    notes: String,
    acquired_year: Option<i64>,
    errors: Vec<String>,
    action: String,
    item: Obj,
}

impl Entry {
    fn result(&self) -> Value {
        let opt = |s: &str| if self.valid { json!(s) } else { Value::Null };
        json!({
            "line": self.line, "action": self.action, "inv": if self.inv.is_empty() { Value::Null } else { json!(self.inv) },
            "tenant": opt(&self.tenant), "title": opt(&self.title), "serialNo": opt(&self.serial), "message": self.errors.join(" ")
        })
    }
}

fn nz(s: &str) -> Value {
    match null_if_empty(s) {
        Some(x) => Value::String(x),
        None => Value::Null,
    }
}

async fn resolve_cat(db: &mut Db, cache: &mut HashMap<String, Value>, tid: &str, name: &str) -> ApiResult<Value> {
    if name.is_empty() {
        return Ok(Value::Null);
    }
    let ck = format!("{tid}|{}", name.to_lowercase());
    if !cache.contains_key(&ck) {
        let v = match resolve_category_name(db, tid, &json!(name)).await? {
            Some(c) => json!(c),
            None => Value::Null,
        };
        cache.insert(ck.clone(), v);
    }
    Ok(cache[&ck].clone())
}

pub async fn invoke_api_device_import(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body_max(16777216).await?;
    let dry = get_in_bool(&input, "dryRun");
    let skip_errors = get_in_bool(&input, "skipErrors");
    let mut mode = get_in_str(&input, "existing", 10, false, "Vorhandene Geräte")?;
    if mode.is_empty() {
        mode = "skip".into();
    }
    if !ps_in(&mode, &["skip", "update"]) {
        stop_api!(400, "Vorhandene Geräte: „skip“ oder „update“.");
    }
    let kind_key = get_in_str(&input, "kind", 30, true, "Grundart")?;
    let Some(kind) = get_kind_entry(&kind_key, Some(&mut req.db)).await else {
        stop_api!(400, "Unbekannte Grundart.");
    };
    if !kind.b("device") {
        stop_api!(400, "Der Excel-Import ist für Grundarten für Geräte gedacht (z. B. Tablet). Bücher, Zeitschriften und CDs übernehmen die Schulen über den CSV-Import im Bestand.");
    }
    let loanable = get_in_bool(&input, "loanable");
    let bookable = get_in_bool(&input, "bookable");
    let Some(rows_in) = as_enumerable(&oget(&input, "rows")) else {
        stop_api!(400, "Es wurden keine Zeilen übergeben.");
    };
    if rows_in.is_empty() {
        stop_api!(400, "Die Liste enthält keine Zeilen.");
    }
    let max_rows = cfg_i(&cfg(), "Library.MaxImportRows");
    if rows_in.len() as i64 > max_rows {
        stop_api!(400, format!("Zu viele Zeilen (höchstens {max_rows} je Import, Einstellung Library.MaxImportRows)."));
    }

    // Schulen: Kürzel, Kurzname oder Name (ohne Groß-/Kleinschreibung)
    let tenants = req.db.rows("SELECT id, name, short_name, active FROM tenants", &params! {}).await?;
    let mut tmap: HashMap<String, String> = HashMap::new();
    for t in &tenants {
        for n in [t.s("id"), t.s("shortName"), t.s("name")] {
            let k = net_trim(&n).to_lowercase();
            if !k.is_empty() && !tmap.contains_key(&k) {
                tmap.insert(k, t.s("id"));
            }
        }
    }
    let mut fixed_tenant = get_in_str(&input, "tenant", 120, false, "Schule")?;
    if !fixed_tenant.is_empty() {
        match tmap.get(&fixed_tenant.to_lowercase()) {
            Some(id) => fixed_tenant = id.clone(),
            None => stop_api!(400, "Die gewählte Schule gibt es nicht."),
        }
    }

    // 1. Zeilen prüfen
    let this_year = chrono::Local::now().year() as i64;
    let kind_type = kind.s("key");
    let mut list: Vec<Entry> = Vec::new();
    let mut seen_inv: IndexMap<String, i64> = IndexMap::new();
    let mut seen_serial: IndexMap<String, i64> = IndexMap::new();
    for (n, r) in rows_in.iter().enumerate() {
        let mut errs: Vec<String> = Vec::new();
        let mut line = n as i64 + 2;
        if r.is_object() {
            let lv = ps_str(&r.in_get("line").unwrap_or_default());
            if imatch(&lv, r"^\d{1,7}$") {
                if let Ok(l) = lv.parse::<i64>() {
                    line = l;
                }
            }
        }
        if !r.is_object() {
            list.push(Entry { valid: false, line, errors: vec!["Ungültige Zeile.".into()], action: "error".into(), ..Default::default() });
            continue;
        }
        let mut tenant = fixed_tenant.clone();
        if tenant.is_empty() {
            let tn = get_device_import_text(r, "tenant", 120, "Schule", &mut errs).to_lowercase();
            if tn.is_empty() {
                errs.push("Die Schule fehlt.".into());
            } else if let Some(id) = tmap.get(&tn) {
                tenant = id.clone();
            } else {
                errs.push(format!("Unbekannte Schule „{tn}“."));
            }
        }
        let inv = format_inv_no(&get_device_import_text(r, "inv", 40, "Inventarnummer", &mut errs));
        if !inv.is_empty() {
            if !test_inv_no(&inv) {
                errs.push(format!("Ungültige Inventarnummer „{inv}“ (erlaubt: A–Z, 0–9, Punkt, Minus, Unterstrich)."));
            } else if let Some(l) = seen_inv.get(&inv) {
                errs.push(format!("Die Inventarnummer {inv} steht schon in Zeile {l}."));
            } else {
                seen_inv.insert(inv.clone(), line);
            }
        }
        let serial = get_device_import_text(r, "serialNo", 80, "Seriennummer", &mut errs);
        if !serial.is_empty() {
            let sk = serial.to_lowercase();
            if let Some(l) = seen_serial.get(&sk) {
                errs.push(format!("Die Seriennummer {serial} steht schon in Zeile {l}."));
            } else {
                seen_serial.insert(sk, line);
            }
        }
        let title = get_device_import_text(r, "title", 300, "Bezeichnung", &mut errs);
        let creator = get_device_import_text(r, "creator", 200, &kind.s("creatorLabel"), &mut errs);
        let location = get_device_import_text(r, "location", 120, "Standort", &mut errs);
        let category = get_device_import_text(r, "category", 80, "Kategorie", &mut errs);
        let condition = get_device_import_text(r, "condition", 120, "Zustand", &mut errs);
        let notes = get_device_import_text(r, "notes", 1000, "Bemerkung", &mut errs);
        let acq_text = get_device_import_text(r, "acquiredYear", 10, "Anschaffungsjahr", &mut errs);
        let mut acq = None;
        if !acq_text.is_empty() {
            match rx(r"^(?:\d{1,2}\.\d{1,2}\.)?((?:19|20)\d{2})(?:-\d{2}-\d{2})?$").captures(&acq_text) {
                Some(m) => acq = m[1].parse::<i64>().ok(),
                None => errs.push(format!("Ungültiges Anschaffungsjahr „{acq_text}“ (vierstellig, z. B. 2024).")),
            }
        }
        list.push(Entry { valid: true, line, tenant, inv, serial, title, creator, location, category, condition, notes, acquired_year: acq, errors: errs, ..Default::default() });
    }

    // 2. Vorhandene Geräte: Inventarnummer (alle Grundarten, schulübergreifend eindeutig), sonst Seriennummer (gleiche Grundart)
    let invs: Vec<String> = seen_inv.keys().cloned().collect();
    let sers: Vec<String> = seen_serial.keys().cloned().collect();
    let mut by_inv: HashMap<String, Obj> = HashMap::new();
    // None = mehrere vorhandene Geräte mit dieser Seriennummer
    let mut by_serial: HashMap<String, Option<Obj>> = HashMap::new();
    if !invs.is_empty() || !sers.is_empty() {
        let found = req
            .db
            .rows(
                "
SELECT i.inv_no, i.tenant_id, i.item_type, i.serial_no, i.meta_id, t.short_name AS tenant_name
FROM items i JOIN tenants t ON t.id = i.tenant_id
WHERE i.inv_no = ANY(@invs) OR (i.item_type = @k AND lower(i.serial_no) = ANY(@sers))
",
                &params! {"invs" => invs, "sers" => sers, "k" => kind_type.as_str()},
            )
            .await?;
        for f in found {
            if !f.s("serialNo").is_empty() && ps_eq(&f.s("itemType"), &kind_type) {
                let sk = f.s("serialNo").to_lowercase();
                by_serial.entry(sk).and_modify(|v| *v = None).or_insert_with(|| Some(f.clone()));
            }
            by_inv.insert(f.s("invNo").to_uppercase(), f);
        }
    }
    let mut counts: IndexMap<&str, i64> = IndexMap::from([("create", 0), ("update", 0), ("skip", 0), ("error", 0)]);
    for e in list.iter_mut() {
        let mut errs: Vec<String> = e.errors.iter().filter(|x| !x.is_empty()).cloned().collect();
        if errs.is_empty() {
            let mut ex: Option<Obj> = None;
            if !e.inv.is_empty() && by_inv.contains_key(&e.inv.to_uppercase()) {
                ex = by_inv.get(&e.inv.to_uppercase()).cloned();
            } else if e.inv.is_empty() && !e.serial.is_empty() {
                if let Some(hit) = by_serial.get(&e.serial.to_lowercase()) {
                    match hit {
                        Some(f) => ex = Some(f.clone()),
                        None => errs.push("Diese Seriennummer haben mehrere vorhandene Geräte; bitte die Inventarnummer angeben.".into()),
                    }
                }
            }
            if let Some(ex) = ex {
                if !ps_eq(&ex.s("itemType"), &kind_type) {
                    errs.push(format!("Die Inventarnummer {} gehört zu einem Medium der Grundart „{}“.", ex.s("invNo"), get_kind_label(&ex.s("itemType")).await));
                } else if !ps_eq(&ex.s("tenantId"), &e.tenant) {
                    errs.push(format!("Das Gerät {} gehört zur Schule „{}“ (Umsetzen über den Bestand).", ex.s("invNo"), ex.s("tenantName")));
                } else {
                    e.inv = ex.s("invNo");
                    e.action = if ps_eq(&mode, "update") { "update".into() } else { "skip".into() };
                }
            } else if errs.is_empty() {
                e.action = "create".into();
            }
        }
        if !errs.is_empty() {
            e.action = "error".into();
            e.errors = errs;
        }
        if let Some(c) = counts.get_mut(e.action.as_str()) {
            *c += 1;
        }
    }
    let counts_json = || Value::Object(counts.iter().map(|(k, v)| (k.to_string(), json!(v))).collect());
    let blocked = counts["error"] > 0 && !skip_errors;
    if dry || blocked || counts["create"] + counts["update"] == 0 {
        let results: Vec<Value> = list.iter().take(1000).map(|e| e.result()).collect();
        return Ok(json!({ "ok": !blocked, "dryRun": dry, "imported": false, "counts": counts_json(), "results": results }).into());
    }

    // 3. Übernehmen (eine Transaktion)
    let actor = Actor::of(req);
    let by = actor.sam.clone();
    let kind_label = kind.s("label");
    let (n_created, n_updated) = tx!(req.db, {
        let mut cat_cache: HashMap<String, Value> = HashMap::new();
        let mut created: Vec<String> = Vec::new();
        let mut updated = 0i64;
        let mut need: IndexMap<String, Vec<usize>> = IndexMap::new();
        for (idx, e) in list.iter_mut().enumerate() {
            if e.action == "update" {
                let cur = req
                    .db
                    .row(
                        "SELECT inv_no, meta_id, title, creator, isbn, issn, ean, publisher, pub_year, edition, series, pages, language, subjects, description, meta_source, cover_id FROM item_full WHERE inv_no = @inv FOR UPDATE",
                        &params! {"inv" => e.inv.as_str()},
                    )
                    .await?;
                let Some(cur) = cur else {
                    continue;
                };
                let meta_id = cur.i("metaId");
                let new_title = if e.title.is_empty() { cur.s("title") } else { e.title.clone() };
                let new_creator = if e.creator.is_empty() { cur.v("creator") } else { json!(e.creator) };
                if new_title != cur.s("title") || ps_str(&new_creator) != cur.s("creator") {
                    let mut item = Obj::new();
                    item.insert("itemType".into(), json!(kind_type));
                    item.insert("title".into(), json!(new_title));
                    item.insert("creator".into(), nz(&ps_str(&new_creator)));
                    for (k, col) in [
                        ("isbn", "isbn"),
                        ("issn", "issn"),
                        ("ean", "ean"),
                        ("publisher", "publisher"),
                        ("pubYear", "pubYear"),
                        ("edition", "edition"),
                        ("series", "series"),
                        ("pages", "pages"),
                        ("language", "language"),
                        ("subjects", "subjects"),
                        ("description", "description"),
                        ("metaSource", "metaSource"),
                        ("coverId", "coverId"),
                    ] {
                        item.insert(k.into(), cur.v(col));
                    }
                    let rec = resolve_new_item_record(&actor, &mut req.db, &e.tenant, &item, &e.inv, true).await?;
                    if rec.id != meta_id {
                        req.db.exec("UPDATE items SET meta_id = @m WHERE inv_no = @inv", &params! {"m" => rec.id, "inv" => e.inv.as_str()}).await?;
                        remove_record_if_unused(&mut req.db, Some(meta_id)).await?;
                    }
                }
                let cat = resolve_cat(&mut req.db, &mut cat_cache, &e.tenant, &e.category).await?;
                req.db
                    .exec(
                        "
UPDATE items SET serial_no = coalesce(@serial::text, serial_no), location = coalesce(@loc::text, location), category = coalesce(@cat::text, category),
    item_condition = coalesce(@cond::text, item_condition), notes = coalesce(@notes::text, notes), acquired_year = coalesce(@acq::smallint, acquired_year),
    updated_at = now(), updated_by = @by
WHERE inv_no = @inv
",
                        &params! {
                            "serial" => null_if_empty(&e.serial), "loc" => null_if_empty(&e.location), "cat" => cat, "cond" => null_if_empty(&e.condition),
                            "notes" => null_if_empty(&e.notes), "acq" => e.acquired_year, "by" => by.as_str(), "inv" => e.inv.as_str()
                        },
                    )
                    .await?;
                updated += 1;
                continue;
            }
            if e.action != "create" {
                continue;
            }
            let year = e.acquired_year.unwrap_or(this_year);
            let title = if e.title.is_empty() { kind_label.clone() } else { e.title.clone() };
            let cat = resolve_cat(&mut req.db, &mut cat_cache, &e.tenant, &e.category).await?;
            let mut item = Obj::new();
            for (k, v) in [
                ("itemType", json!(kind_type)),
                ("status", json!("active")),
                ("title", json!(title)),
                ("creator", nz(&e.creator)),
                ("isbn", Value::Null),
                ("issn", Value::Null),
                ("ean", Value::Null),
                ("publisher", Value::Null),
                ("pubYear", Value::Null),
                ("edition", Value::Null),
                ("series", Value::Null),
                ("pages", Value::Null),
                ("language", Value::Null),
                ("subjects", Value::Null),
                ("description", Value::Null),
                ("metaSource", Value::Null),
                ("coverId", Value::Null),
                ("bookable", json!(bookable)),
                ("loanable", json!(loanable)),
                ("serialNo", nz(&e.serial)),
                ("category", cat),
                ("location", nz(&e.location)),
                ("condition", nz(&e.condition)),
                ("notes", nz(&e.notes)),
                ("acquiredYear", json!(year)),
                ("groupId", Value::Null),
            ] {
                item.insert(k.into(), v);
            }
            if !e.inv.is_empty() {
                let (tenant, inv) = (e.tenant.clone(), e.inv.clone());
                let rec = resolve_new_item_record(&actor, &mut req.db, &tenant, &item, &inv, true).await?;
                add_item_row(&mut req.db, &by, &tenant, &item, &inv, rec.id).await?;
                created.push(inv);
            } else {
                // Nummern nach Muster: je Grundart, Jahr und Kategorie in einem Zug (Reihenfolge wie in der Datei)
                let k = format!("{year}|{}", item.s("category").to_lowercase());
                need.entry(k).or_default().push(idx);
            }
            e.item = item;
        }
        for grp in need.values() {
            let first = list[grp[0]].item.clone();
            let nos = new_inv_nos(&mut req.db, &kind_type, &first.v("acquiredYear"), grp.len() as i64, &first.s("category"), &Value::Null).await?;
            for (i, idx) in grp.iter().enumerate() {
                let inv = nos[i].clone();
                list[*idx].inv = inv.clone();
                let (tenant, item) = (list[*idx].tenant.clone(), list[*idx].item.clone());
                let rec = resolve_new_item_record(&actor, &mut req.db, &tenant, &item, &inv, true).await?;
                add_item_row(&mut req.db, &by, &tenant, &item, &inv, rec.id).await?;
                created.push(inv);
            }
        }
        write_audit(
            req,
            "devices.import",
            &kind_type,
            Some(json!({ "kind": kind_type, "created": created.len(), "updated": updated, "skipped": counts["skip"], "errors": counts["error"], "first": created.first().cloned().unwrap_or_default() })),
            "",
        )
        .await?;
        Ok((created.len(), updated))
    });
    // Ergebnisliste mit den vergebenen Nummern
    let results: Vec<Value> = list.iter().take(1000).map(|e| e.result()).collect();
    Ok(json!({ "ok": true, "dryRun": false, "imported": true, "counts": counts_json(), "created": n_created, "updated": n_updated, "results": results }).into())
}
