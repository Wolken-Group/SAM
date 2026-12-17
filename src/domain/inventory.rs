//! Inventarnummern nach Muster und weitere Nummernkreise (Inventory.ps1).
//!
//! Platzhalter: {YY} zweistelliges Jahr, {YYYY} vierstelliges Jahr, {N...} laufende Nummer (Anzahl der N = Mindestanzahl Stellen).
//! Feste Zeichen: A-Z, 0-9, Punkt, Minus. Die laufende Nummer steht immer am Ende und zählt je Präfix.

use crate::config::{cfg_i, cfg_s};
use crate::db::{write_audit, Db, P};
use crate::domain::kinds::{get_kind_keys, get_kind_label};
use crate::error::{ApiError, ApiResult};
use crate::http::{Reply, Req};
use crate::state::cfg;
use crate::util::*;
use chrono::Datelike;
use serde_json::{json, Value};
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq)]
pub enum InvPart {
    Lit(String),
    Yy,
    Yyyy,
}

#[derive(Debug, Clone, Default)]
pub struct InvPattern {
    pub ok: bool,
    pub error: String,
    pub empty: bool,
    pub pattern: String,
    pub parts: Vec<InvPart>,
    pub digits: usize,
}

fn inv_err(msg: impl Into<String>) -> InvPattern {
    InvPattern { ok: false, error: msg.into(), ..Default::default() }
}

/// Read-InvPattern
pub fn read_inv_pattern(pattern: &str) -> InvPattern {
    let p = net_trim(pattern).to_uppercase();
    if p.is_empty() {
        return InvPattern { ok: true, empty: true, ..Default::default() };
    }
    if len_utf16(&p) > 60 {
        return inv_err("Das Muster ist zu lang (höchstens 60 Zeichen).");
    }
    let tok = rx(r"^(?:\{(?P<tok>YYYY|YY|N{1,12})\}|(?P<lit>[A-Z0-9.\-]))");
    let mut parts = Vec::new();
    let mut pos = 0usize;
    let mut digits = 0usize;
    let mut saw_n = false;
    while pos < p.len() {
        let rest = &p[pos..];
        let Some(m) = tok.captures(rest) else {
            let bad: String = rest.chars().take(8).collect();
            return inv_err(format!("Ungültiges Zeichen im Muster bei '{bad}'. Erlaubt sind A–Z, 0–9, Punkt, Minus sowie {{YY}}, {{YYYY}} und {{NNNN}}."));
        };
        if saw_n {
            return inv_err("Die laufende Nummer {NNNN} muss am Ende des Musters stehen.");
        }
        if let Some(l) = m.name("lit") {
            parts.push(InvPart::Lit(l.as_str().to_string()));
        } else {
            let t = m.name("tok").map(|x| x.as_str()).unwrap_or("");
            match t {
                "YY" => parts.push(InvPart::Yy),
                "YYYY" => parts.push(InvPart::Yyyy),
                _ => {
                    saw_n = true;
                    digits = t.len();
                }
            }
        }
        pos += m.get(0).map(|x| x.len()).unwrap_or(1);
    }
    if !saw_n {
        return inv_err("Das Muster braucht eine laufende Nummer am Ende, z. B. {NNNN}.");
    }
    if parts.is_empty() {
        return inv_err("Vor der laufenden Nummer muss mindestens ein festes Zeichen oder ein Jahr stehen, z. B. TA{YY}-{NNNN}.");
    }
    let mut lead = String::new();
    for x in &parts {
        match x {
            InvPart::Lit(v) => lead.push_str(v),
            _ => break,
        }
    }
    if lead.starts_with("GR-") {
        return inv_err("Das Muster darf nicht mit 'GR-' beginnen (reserviert für Gruppen-Etiketten).");
    }
    let res = InvPattern { ok: true, error: String::new(), empty: false, pattern: p, parts, digits };
    if get_inv_prefix(&res, 2000).len() + digits > 40 {
        return inv_err("Die erzeugten Nummern wären länger als 40 Zeichen.");
    }
    res
}

/// Get-InvPrefix: der feste Teil der Nummer für ein Jahr, z. B. "TA24-"
pub fn get_inv_prefix(parsed: &InvPattern, year: i64) -> String {
    let mut sb = String::new();
    for part in &parsed.parts {
        match part {
            InvPart::Lit(v) => sb.push_str(v),
            InvPart::Yy => sb.push_str(&format!("{:02}", (year % 100).abs())),
            InvPart::Yyyy => sb.push_str(&format!("{year:04}")),
        }
    }
    sb
}

/// Get-InvYear
pub fn get_inv_year(v: &Value) -> i64 {
    let s = ps_str(v);
    if v.is_null() || s.is_empty() {
        return chrono::Local::now().year() as i64;
    }
    match try_parse_int(&s) {
        Some(y) => y as i64,
        None => chrono::Local::now().year() as i64,
    }
}

fn pad(n: i64, digits: usize) -> String {
    format!("{n:0digits$}")
}

/// Get-InvExample: Beispielnummer ohne Datenbankzugriff
pub fn get_inv_example(parsed: &InvPattern, year: i64) -> String {
    if parsed.empty {
        let c = cfg();
        return format!("{}{}", cfg_s(&c, "Library.InventoryPrefix"), pad(1, cfg_i(&c, "Library.InventoryDigits").max(0) as usize));
    }
    format!("{}{}", get_inv_prefix(parsed, year), pad(1, parsed.digits))
}

pub async fn get_inv_pattern_for(db: &mut Db, item_type: &str) -> ApiResult<String> {
    let v = db.scalar("SELECT pattern FROM inv_patterns WHERE item_type = @t", &params! { "t" => item_type }).await?;
    Ok(if v.is_null() { String::new() } else { v.as_str() })
}

pub async fn get_inv_series_by_category(db: &mut Db, item_type: &str, category: &str) -> ApiResult<Option<Obj>> {
    if category.is_empty() {
        return Ok(None);
    }
    db.row("SELECT id, name, item_type, category, pattern FROM inv_series WHERE item_type = @t AND lower(category) = lower(@c)", &params! { "t" => item_type, "c" => category })
        .await
}

pub struct ResolvedPattern {
    pub pattern: String,
    pub series_id: Option<i64>,
    pub series_name: String,
}

/// Resolve-InvPattern: gewählter Kreis > Kreis zur Kategorie > Muster der Grundart
pub async fn resolve_inv_pattern(db: &mut Db, item_type: &str, category: &str, series_id: &Value) -> ApiResult<ResolvedPattern> {
    if !series_id.is_null() && !ps_str(series_id).is_empty() {
        let Some(sid) = parse_net_int(&ps_str(series_id)) else { stop_api!(400, "Ungültiger Nummernkreis.") };
        let row = db.row("SELECT id, name, item_type, pattern FROM inv_series WHERE id = @id", &params! { "id" => sid }).await?;
        let Some(row) = row else { stop_api!(404, "Der Nummernkreis existiert nicht (mehr).") };
        if !ps_eq(&row.s("itemType"), item_type) {
            stop_api!(400, format!("Der Nummernkreis '{}' gehört zu einer anderen Grundart.", row.s("name")));
        }
        return Ok(ResolvedPattern { pattern: row.s("pattern"), series_id: Some(row.i("id")), series_name: row.s("name") });
    }
    if let Some(bc) = get_inv_series_by_category(db, item_type, category).await? {
        return Ok(ResolvedPattern { pattern: bc.s("pattern"), series_id: Some(bc.i("id")), series_name: bc.s("name") });
    }
    Ok(ResolvedPattern { pattern: get_inv_pattern_for(db, item_type).await?, series_id: None, series_name: String::new() })
}

const SQL_EXISTING_MAX: &str = "SELECT coalesce(max(substr(inv_no, length(@prefix::text) + 1)::bigint), 0)
FROM items
WHERE starts_with(inv_no, @prefix::text) AND substr(inv_no, length(@prefix::text) + 1) ~ '^[0-9]{1,15}$'";

/// Get-InvExistingMax
pub async fn get_inv_existing_max(db: &mut Db, prefix: &str) -> ApiResult<i64> {
    db.scalar_i64(SQL_EXISTING_MAX, &params! { "prefix" => prefix }).await
}

/// Reserve-InvCounter: reserviert `count` laufende Nummern (Transaktion des Aufrufers) und liefert die zuletzt vergebene
pub async fn reserve_inv_counter(db: &mut Db, prefix: &str, count: i64) -> ApiResult<i64> {
    db.exec(
        "
INSERT INTO inv_counters (prefix, last_n)
SELECT @prefix::text, coalesce(max(substr(inv_no, length(@prefix::text) + 1)::bigint), 0)
FROM items
WHERE starts_with(inv_no, @prefix::text) AND substr(inv_no, length(@prefix::text) + 1) ~ '^[0-9]{1,15}$'
ON CONFLICT (prefix) DO NOTHING
",
        &params! { "prefix" => prefix },
    )
    .await?;
    db.scalar_i64("UPDATE inv_counters SET last_n = last_n + @c WHERE prefix = @prefix RETURNING last_n", &params! { "prefix" => prefix, "c" => count }).await
}

/// New-InvNos: vergibt `count` neue, global eindeutige Inventarnummern (innerhalb einer Transaktion)
pub async fn new_inv_nos(db: &mut Db, item_type: &str, year: &Value, count: i64, category: &str, series_id: &Value) -> ApiResult<Vec<String>> {
    let mut result: Vec<String> = Vec::new();
    let parsed = read_inv_pattern(&resolve_inv_pattern(db, item_type, category, series_id).await?.pattern);
    if !parsed.ok {
        stop_api!(500, format!("Das gespeicherte Inventarnummern-Muster ist ungültig: {}", parsed.error));
    }
    if parsed.empty {
        let c = cfg();
        let prefix = cfg_s(&c, "Library.InventoryPrefix");
        let digits = cfg_i(&c, "Library.InventoryDigits").max(0) as usize;
        for _ in 0..count {
            result.push(db.next_inv_no(&prefix, digits).await?);
        }
        return Ok(result);
    }
    let y = get_inv_year(year);
    let prefix = get_inv_prefix(&parsed, y);
    let mut need = count;
    let mut round = 0;
    while round < 30 && need > 0 {
        let last = reserve_inv_counter(db, &prefix, need).await?;
        let cands: Vec<String> = ((last - need + 1)..=last).map(|n| format!("{prefix}{}", pad(n, parsed.digits))).collect();
        let mut taken = HashSet::new();
        for r in db.rows("SELECT inv_no FROM items WHERE inv_no = ANY(@c)", &params! { "c" => P::TextArr(cands.clone()) }).await? {
            taken.insert(r.s("invNo"));
        }
        for c in cands {
            if !taken.contains(&c) {
                result.push(c);
            }
        }
        need = count - result.len() as i64;
        round += 1;
    }
    if need > 0 {
        return Err(ApiError::msg("Es konnten nicht genug freie Inventarnummern vergeben werden."));
    }
    Ok(result)
}

/// Get-InvPreview: die nächsten Nummern, ohne Zähler zu verändern
pub async fn get_inv_preview(db: &mut Db, item_type: &str, year: &Value, count: i64, pattern_override: Option<String>, category: &str, series_id: &Value) -> ApiResult<Value> {
    let mut via = Value::Null;
    let pat = match pattern_override {
        Some(p) => p,
        None => {
            let res = resolve_inv_pattern(db, item_type, category, series_id).await?;
            if let Some(id) = res.series_id {
                via = json!({ "id": id, "name": res.series_name });
            }
            res.pattern
        }
    };
    let parsed = read_inv_pattern(&pat);
    if !parsed.ok {
        return Ok(json!({ "ok": false, "error": parsed.error }));
    }
    let y = get_inv_year(year);
    let mut numbers = Vec::new();
    if parsed.empty {
        let c = cfg();
        let prefix = cfg_s(&c, "Library.InventoryPrefix");
        let digits = cfg_i(&c, "Library.InventoryDigits").max(0) as usize;
        let next = db.scalar_i64("SELECT last_value + CASE WHEN is_called THEN 1 ELSE 0 END FROM inventory_no_seq", &params! {}).await?;
        for i in 0..count {
            numbers.push(format!("{prefix}{}", pad(next + i, digits)));
        }
        return Ok(json!({ "ok": true, "legacy": true, "pattern": "", "year": y, "numbers": numbers, "series": via }));
    }
    let prefix = get_inv_prefix(&parsed, y);
    let v = db.scalar("SELECT last_n FROM inv_counters WHERE prefix = @p", &params! { "p" => prefix.as_str() }).await?;
    let last = if !v.is_null() { v.as_i64() } else { get_inv_existing_max(db, &prefix).await? };
    for i in 1..=count {
        numbers.push(format!("{prefix}{}", pad(last + i, parsed.digits)));
    }
    Ok(json!({ "ok": true, "legacy": false, "pattern": parsed.pattern, "year": y, "prefix": prefix, "numbers": numbers, "series": via }))
}

// ---------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------

pub async fn invoke_api_inv_patterns(req: &mut Req) -> ApiResult<Reply> {
    let mut saved: std::collections::HashMap<String, Obj> = std::collections::HashMap::new();
    for r in req.db.rows("SELECT item_type, pattern, updated_at, updated_by FROM inv_patterns", &params! {}).await? {
        saved.insert(r.s("itemType").to_lowercase(), r);
    }
    let year = chrono::Local::now().year() as i64;
    let mut list = Vec::new();
    for t in get_kind_keys(Some(&mut req.db)).await {
        let (mut pat, mut upd) = (String::new(), Value::Null);
        if let Some(s) = saved.get(&t.to_lowercase()) {
            pat = s.s("pattern");
            upd = s.v("updatedAt");
        }
        let parsed = read_inv_pattern(&pat);
        let example = if parsed.ok { get_inv_example(&parsed, year) } else { String::new() };
        list.push(json!({ "itemType": t, "label": get_kind_label(&t).await, "pattern": pat, "example": example, "updatedAt": upd }));
    }
    Ok(json!({ "year": year, "patterns": list, "legacyPrefix": cfg_s(&cfg(), "Library.InventoryPrefix") }).into())
}

pub async fn invoke_api_inv_patterns_save(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let Value::Object(pats) = oget(&input, "patterns") else { stop_api!(400, "Bitte übermitteln Sie die Muster je Grundart.") };
    let keys = get_kind_keys(Some(&mut req.db)).await;
    let mut clean = Obj::new();
    for (k, raw) in &pats {
        if !keys.iter().any(|x| ps_eq(x, k)) {
            stop_api!(400, format!("Unbekannte Grundart '{k}'."));
        }
        if raw.is_array() || raw.is_object() {
            stop_api!(400, "Ungültiges Muster.");
        }
        let p = read_inv_pattern(&ps_str(raw));
        if !p.ok {
            stop_api!(400, format!("{}: {}", get_kind_label(k).await, p.error));
        }
        clean.insert(k.clone(), json!(p.pattern));
    }
    let by = req.sam();
    let out = tx!(req.db, {
        for (k, p) in &clean {
            req.db
                .exec(
                    "
INSERT INTO inv_patterns (item_type, pattern, updated_by) VALUES (@t, @p, @by)
ON CONFLICT (item_type) DO UPDATE SET pattern = EXCLUDED.pattern, updated_at = now(), updated_by = EXCLUDED.updated_by
",
                    &params! { "t" => k.as_str(), "p" => ps_str(p), "by" => by.as_str() },
                )
                .await?;
        }
        write_audit(req, "inventory.patterns", "", Some(Value::Object(clean.clone())), "").await?;
        Ok(json!({ "ok": true }))
    });
    Ok(out.into())
}

pub async fn invoke_api_inv_preview(req: &mut Req) -> ApiResult<Reply> {
    let keys = get_kind_keys(Some(&mut req.db)).await;
    let key_refs: Vec<&str> = keys.iter().map(|s| s.as_str()).collect();
    let ty = get_query_choice(req.q("type").as_deref(), &key_refs);
    if ty.is_empty() {
        stop_api!(400, "Bitte wählen Sie eine Grundart.");
    }
    let mut copies = 1i64;
    let qc = req.qs("copies");
    if imatch(&qc, r"^\d{1,3}$") {
        copies = qc.trim().parse::<i64>().unwrap_or(1).clamp(1, 3);
    }
    let mut year = Value::Null;
    let qy = req.qs("year");
    if imatch(&qy, r"^\d{4}$") {
        year = json!(qy.trim().parse::<i64>().unwrap_or(0));
    }
    let over = req.q("pattern");
    let mut cat = net_trim(&rx(r"\s+").replace_all(&req.qs("category"), " ")).to_string();
    if len_utf16(&cat) > 80 {
        cat = truncate_utf16(&cat, 80).to_string();
    }
    let sid = req.q("seriesId").map(Value::String).unwrap_or(Value::Null);
    let v = get_inv_preview(&mut req.db, &ty, &year, copies, over, &cat, &sid).await?;
    Ok(v.into())
}

/// Get-InvSeriesList
pub async fn get_inv_series_list(db: &mut Db) -> ApiResult<Vec<Value>> {
    let year = chrono::Local::now().year() as i64;
    let mut out = Vec::new();
    for r in db.rows("SELECT id, name, item_type, category, pattern, updated_at, updated_by FROM inv_series ORDER BY item_type, lower(name)", &params! {}).await? {
        let parsed = read_inv_pattern(&r.s("pattern"));
        let example = if parsed.ok { get_inv_example(&parsed, year) } else { String::new() };
        out.push(json!({
            "id": r.v("id"), "name": r.v("name"), "itemType": r.v("itemType"), "typeLabel": get_kind_label(&r.s("itemType")).await, "category": r.v("category"),
            "pattern": r.v("pattern"), "example": example, "updatedAt": r.v("updatedAt"), "updatedBy": r.v("updatedBy")
        }));
    }
    Ok(out)
}

pub async fn invoke_api_inv_series(req: &mut Req) -> ApiResult<Reply> {
    let mut cats: Vec<String> = vec![];
    if req.role() == "admin" {
        cats = req.db.rows("SELECT DISTINCT name FROM categories ORDER BY name LIMIT 300", &params! {}).await?.iter().map(|r| r.s("name")).collect();
    }
    let series = get_inv_series_list(&mut req.db).await?;
    Ok(json!({ "series": series, "categories": cats, "year": chrono::Local::now().year() }).into())
}

struct SeriesInput {
    name: String,
    ty: String,
    cat: Option<String>,
    pattern: String,
}

async fn read_inv_series_input(input: &Obj, db: &mut Db, ignore_id: i64) -> ApiResult<SeriesInput> {
    let name = net_trim(&rx(r"\s+").replace_all(&get_in_str(input, "name", 80, true, "Name")?, " ")).to_string();
    let ty = get_in_str(input, "itemType", 20, true, "Grundart")?;
    let keys = get_kind_keys(Some(db)).await;
    if !keys.iter().any(|k| ps_eq(k, &ty)) {
        stop_api!(400, "Bitte wählen Sie eine gültige Grundart.");
    }
    let cat = net_trim(&rx(r"\s+").replace_all(&get_in_str(input, "category", 80, false, "Kategorie")?, " ")).to_string();
    let raw = get_in_str(input, "pattern", 60, true, "Muster")?;
    let p = read_inv_pattern(&raw);
    if !p.ok {
        stop_api!(400, p.error);
    }
    if p.empty {
        stop_api!(400, "Das Muster darf nicht leer sein (z. B. NB{YY}-{NNNN}).");
    }
    let dup = db.scalar("SELECT 1 FROM inv_series WHERE lower(name) = lower(@n) AND id <> @id", &params! { "n" => name.as_str(), "id" => ignore_id }).await?;
    if !dup.is_null() {
        stop_api!(409, format!("Ein Nummernkreis mit dem Namen '{name}' existiert bereits."));
    }
    if !cat.is_empty() {
        let dc = db
            .row("SELECT name FROM inv_series WHERE item_type = @t AND lower(category) = lower(@c) AND id <> @id", &params! { "t" => ty.as_str(), "c" => cat.as_str(), "id" => ignore_id })
            .await?;
        if let Some(dc) = dc {
            stop_api!(409, format!("Für {} in der Kategorie '{cat}' gibt es schon den Nummernkreis '{}'.", get_kind_label(&ty).await, dc.s("name")));
        }
    }
    Ok(SeriesInput { name, ty, cat: null_if_empty(&cat), pattern: p.pattern })
}

pub async fn invoke_api_inv_series_create(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    if req.db.scalar_i64("SELECT count(*) FROM inv_series", &params! {}).await? >= 200 {
        stop_api!(409, "Es sind höchstens 200 weitere Nummernkreise möglich.");
    }
    let v = read_inv_series_input(&input, &mut req.db, 0).await?;
    let by = req.sam();
    let out = tx!(req.db, {
        let r = req
            .db
            .row(
                "INSERT INTO inv_series (name, item_type, category, pattern, created_by, updated_by) VALUES (@n, @t, @c::text, @p, @by, @by) RETURNING id",
                &params! { "n" => v.name.as_str(), "t" => v.ty.as_str(), "c" => v.cat.clone(), "p" => v.pattern.as_str(), "by" => by.as_str() },
            )
            .await?;
        let id = r.v("id");
        write_audit(req, "inventory.series.create", &ps_str(&id), Some(json!({ "name": v.name, "type": v.ty, "category": v.cat, "pattern": v.pattern })), "").await?;
        Ok(json!({ "ok": true, "id": id }))
    });
    Ok(out.into())
}

pub async fn invoke_api_inv_series_update(req: &mut Req) -> ApiResult<Reply> {
    let id = crate::api::public::param_long(req, "id")?;
    let input = req.body().await?;
    if req.db.row("SELECT id FROM inv_series WHERE id = @id", &params! { "id" => id }).await?.is_none() {
        stop_api!(404, "Nummernkreis nicht gefunden.");
    }
    let v = read_inv_series_input(&input, &mut req.db, id).await?;
    let by = req.sam();
    let out = tx!(req.db, {
        req.db
            .exec(
                "UPDATE inv_series SET name = @n, item_type = @t, category = @c::text, pattern = @p, updated_at = now(), updated_by = @by WHERE id = @id",
                &params! { "id" => id, "n" => v.name.as_str(), "t" => v.ty.as_str(), "c" => v.cat.clone(), "p" => v.pattern.as_str(), "by" => by.as_str() },
            )
            .await?;
        write_audit(req, "inventory.series.update", &id.to_string(), Some(json!({ "name": v.name, "type": v.ty, "category": v.cat, "pattern": v.pattern })), "").await?;
        Ok(json!({ "ok": true }))
    });
    Ok(out.into())
}

pub async fn invoke_api_inv_series_delete(req: &mut Req) -> ApiResult<Reply> {
    let id = crate::api::public::param_long(req, "id")?;
    let ex = req.db.row("SELECT name FROM inv_series WHERE id = @id", &params! { "id" => id }).await?;
    let Some(ex) = ex else { stop_api!(404, "Nummernkreis nicht gefunden.") };
    req.db.exec("DELETE FROM inv_series WHERE id = @id", &params! { "id" => id }).await?;
    write_audit(req, "inventory.series.delete", &id.to_string(), Some(json!({ "name": ex.v("name") })), "").await?;
    Ok(json!({ "ok": true }).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        let p = read_inv_pattern("ta{yy}-{nnnn}");
        assert!(p.ok, "{}", p.error);
        assert_eq!(p.pattern, "TA{YY}-{NNNN}");
        assert_eq!(get_inv_prefix(&p, 2024), "TA24-");
        assert_eq!(p.digits, 4);
        assert!(read_inv_pattern("").empty);
        assert!(!read_inv_pattern("TA{NNNN}X").ok);
        assert!(!read_inv_pattern("{NNNN}").ok);
        assert!(!read_inv_pattern("GR-{NNNN}").ok);
        assert_eq!(read_inv_pattern("TA_{NN}").error, "Ungültiges Zeichen im Muster bei '_{NN}'. Erlaubt sind A–Z, 0–9, Punkt, Minus sowie {YY}, {YYYY} und {NNNN}.");
        let y = read_inv_pattern("B{YYYY}.{NN}");
        assert_eq!(get_inv_prefix(&y, 2010), "B2010.");
    }
}
