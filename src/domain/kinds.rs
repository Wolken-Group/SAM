//! Grundarten (Kinds.ps1): Leihfrist, Nummernmuster, Schadenarten, Bezeichnung und Symbol je Art; kurzer Zwischenspeicher.

use crate::db::Db;
use crate::error::{api, api_code, ApiResult};
use crate::http::{Reply, Req};
use crate::util::*;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const KIND_CACHE_SECONDS: u64 = 60;
pub const BUILTIN_KIND_KEYS: &[&str] = &["book", "magazine", "cd", "tablet", "equipment"];
pub const KIND_MAX: i64 = 100;

struct KindCache {
    at: Instant,
    ttl: Duration,
    list: Vec<Obj>,
}

static KIND_CACHE: Lazy<Mutex<Option<KindCache>>> = Lazy::new(|| Mutex::new(None));

fn kind_def(key: &str, label: &str, label_pl: &str, icon: char, creator: &str, days: i64, device: bool, carrier_only: bool) -> Obj {
    let mut o = Obj::new();
    o.insert("key".into(), json!(key));
    o.insert("label".into(), json!(label));
    o.insert("labelPl".into(), json!(label_pl));
    o.insert("icon".into(), json!(icon.to_string()));
    o.insert("creatorLabel".into(), json!(creator));
    o.insert("loanDays".into(), json!(days));
    o.insert("device".into(), json!(device));
    o.insert("likeType".into(), Value::Null);
    o.insert("builtin".into(), json!(false));
    o.insert("note".into(), Value::Null);
    o.insert("nameIsInv".into(), json!(true));
    o.insert("metaSync".into(), json!(false));
    o.insert("carrierOnly".into(), json!(carrier_only));
    o
}

/// Get-BuiltinKindDefs: Rückfall, wenn die Datenbank nicht erreichbar ist
pub fn get_builtin_kind_defs() -> Vec<Obj> {
    vec![
        kind_def("book", "Buch", "Bücher", '\u{1F4D5}', "Autor", 28, false, false),
        kind_def("magazine", "Zeitschrift", "Zeitschriften", '\u{1F4F0}', "Herausgeber", 28, false, false),
        kind_def("cd", "CD", "CDs", '\u{1F4BF}', "Interpret", 28, false, false),
        kind_def("tablet", "Tablet", "Tablets", '\u{1F4F1}', "Hersteller", 7, true, true),
        kind_def("equipment", "Arbeitsmittel", "Arbeitsmittel", '\u{1F9F0}', "Hersteller", 14, true, false),
    ]
}

/// Clear-KindCache
pub fn clear_kind_cache() {
    *KIND_CACHE.lock() = None;
}

async fn load_kinds(db: &mut Db) -> ApiResult<Vec<Obj>> {
    let found = db
        .rows("SELECT key, label, label_pl, icon, creator_label, loan_days, device, like_type, builtin, note, name_is_inv, meta_sync, carrier_only FROM item_kinds", &params! {})
        .await?;
    let mut list = Vec::new();
    for r in found {
        let mut o = Obj::new();
        o.insert("key".into(), json!(r.s("key")));
        o.insert("label".into(), json!(r.s("label")));
        o.insert("labelPl".into(), json!(r.s("labelPl")));
        o.insert("icon".into(), json!(r.s("icon")));
        o.insert("creatorLabel".into(), json!(r.s("creatorLabel")));
        o.insert("loanDays".into(), if r.is_null("loanDays") { Value::Null } else { json!(r.i("loanDays")) });
        o.insert("device".into(), json!(r.b("device")));
        o.insert("likeType".into(), if r.s("likeType").is_empty() { Value::Null } else { json!(r.s("likeType")) });
        o.insert("builtin".into(), json!(r.b("builtin")));
        o.insert("note".into(), if r.s("note").is_empty() { Value::Null } else { json!(r.s("note")) });
        o.insert("nameIsInv".into(), json!(if r.is_null("nameIsInv") { true } else { r.b("nameIsInv") }));
        o.insert("metaSync".into(), json!(if r.is_null("metaSync") { false } else { r.b("metaSync") }));
        o.insert("carrierOnly".into(), json!(if r.is_null("carrierOnly") { false } else { r.b("carrierOnly") }));
        list.push(o);
    }
    list.sort_by(|a, b| {
        let ia = BUILTIN_KIND_KEYS.iter().position(|k| *k == a.s("key")).unwrap_or(100);
        let ib = BUILTIN_KIND_KEYS.iter().position(|k| *k == b.s("key")).unwrap_or(100);
        ia.cmp(&ib).then_with(|| a.s("label").to_lowercase().cmp(&b.s("label").to_lowercase()))
    });
    Ok(list)
}

/// Get-ItemKinds: alle Grundarten (erst die fünf ursprünglichen in fester Reihenfolge, dann nach Bezeichnung)
pub async fn get_item_kinds(db: Option<&mut Db>) -> Vec<Obj> {
    {
        let c = KIND_CACHE.lock();
        if let Some(c) = c.as_ref() {
            if c.at.elapsed() < c.ttl {
                return c.list.clone();
            }
        }
    }
    let rows = match db {
        Some(d) => load_kinds(d).await.ok(),
        None => match crate::state::db().await {
            Ok(mut own) => load_kinds(&mut own).await.ok(),
            Err(_) => None,
        },
    };
    let (list, ttl) = match rows {
        Some(l) if !l.is_empty() => (l, KIND_CACHE_SECONDS),
        _ => (get_builtin_kind_defs(), 5),
    };
    *KIND_CACHE.lock() = Some(KindCache { at: Instant::now(), ttl: Duration::from_secs(ttl), list: list.clone() });
    list
}

/// Get-KindMap
pub async fn get_kind_map(db: Option<&mut Db>) -> HashMap<String, Obj> {
    get_item_kinds(db).await.into_iter().map(|k| (k.s("key"), k)).collect()
}

/// Get-KindEntry (Schlüssel exakt, wie die .NET-Hashtable mit Standardvergleich: ohne Groß-/Kleinschreibung)
pub async fn get_kind_entry(key: &str, db: Option<&mut Db>) -> Option<Obj> {
    if key.is_empty() {
        return None;
    }
    get_item_kinds(db).await.into_iter().find(|k| ps_eq(&k.s("key"), key))
}

/// Get-KindKeys
pub async fn get_kind_keys(db: Option<&mut Db>) -> Vec<String> {
    get_item_kinds(db).await.iter().map(|k| k.s("key")).collect()
}

/// Test-ItemKind
pub async fn test_item_kind(key: &str, db: Option<&mut Db>) -> bool {
    get_kind_entry(key, db).await.is_some()
}

/// Test-KindCreatable
pub async fn test_kind_creatable(req: &mut Req, key: &str) -> bool {
    if req.role() == "admin" {
        return true;
    }
    let k = get_kind_entry(key, Some(&mut req.db)).await;
    !(k.as_ref().map(|k| k.b("carrierOnly")).unwrap_or(false))
}

/// Assert-KindCreatable
pub async fn assert_kind_creatable(req: &mut Req, key: &str) -> ApiResult<()> {
    if test_kind_creatable(req, key).await {
        return Ok(());
    }
    let k = get_kind_entry(key, Some(&mut req.db)).await;
    let how = if k.b("device") { " (Geräte über den Excel-Import unter „Geräte-Import“)." } else { "." };
    Err(api_code(403, format!("Medien der Grundart „{}“ legt nur der Schulträger an{}", k.s("label"), how), "carrieronly"))
}

/// Get-KindLabel
pub async fn get_kind_label(key: &str) -> String {
    match get_kind_entry(key, None).await {
        Some(k) => k.s("label"),
        None => key.to_string(),
    }
}

/// ConvertTo-KindView
pub fn convert_to_kind_view(k: &Obj) -> Obj {
    let mut o = Obj::new();
    o.insert("key".into(), json!(k.s("key")));
    o.insert("label".into(), json!(k.s("label")));
    o.insert("labelPl".into(), json!(k.s("labelPl")));
    o.insert("icon".into(), json!(k.s("icon")));
    o.insert("creatorLabel".into(), json!(k.s("creatorLabel")));
    o.insert("loanDays".into(), k.v("loanDays"));
    o.insert("device".into(), json!(k.b("device")));
    o.insert("likeType".into(), k.v("likeType"));
    o.insert("builtin".into(), json!(false));
    o.insert("note".into(), k.v("note"));
    o.insert("nameIsInv".into(), json!(k.b("nameIsInv")));
    o.insert("metaSync".into(), json!(k.b("metaSync")));
    o.insert("carrierOnly".into(), json!(k.b("carrierOnly")));
    o
}

/// Get-KindViews
pub async fn get_kind_views(db: &mut Db) -> Vec<Obj> {
    get_item_kinds(Some(db)).await.iter().map(convert_to_kind_view).collect()
}

/// ConvertTo-KindKey: technischer Schlüssel aus der Bezeichnung
pub fn convert_to_kind_key(label: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let s = label.to_lowercase().replace('ä', "ae").replace('ö', "oe").replace('ü', "ue").replace('ß', "ss");
    let s: String = s.nfd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).collect();
    let s = rx(r"[^a-z0-9]+").replace_all(&s, "_").into_owned();
    let mut s = s.trim_matches('_').to_string();
    if s.is_empty() {
        s = "art".into();
    }
    if !s.chars().next().map(|c| c.is_ascii_lowercase()).unwrap_or(false) {
        s = format!("k_{s}");
    }
    if s.len() < 2 {
        s = format!("art_{s}");
    }
    if s.len() > 26 {
        s = s[..26].trim_end_matches('_').to_string();
    }
    s
}

/// New-KindKey
pub async fn new_kind_key(db: &mut Db, label: &str) -> ApiResult<String> {
    let base = convert_to_kind_key(label);
    let mut key = base.clone();
    for n in 2..100 {
        let ex = db.scalar("SELECT 1 FROM item_kinds WHERE key = @k", &params! {"k" => key.clone()}).await?;
        if ex.is_null() {
            return Ok(key);
        }
        key = format!("{base}_{n}");
    }
    stop_api!(409, "Für diese Bezeichnung konnte kein eindeutiger Schlüssel gebildet werden. Bitte wählen Sie eine andere Bezeichnung.")
}

/// Get-PatternLead: festes Anfangsstück eines Nummernmusters
pub fn get_pattern_lead(pattern: &str) -> String {
    let p = pattern.to_uppercase();
    match p.find('{') {
        None => p,
        Some(i) => p[..i].to_string(),
    }
}

/// Get-DefaultKindPattern
pub async fn get_default_kind_pattern(db: &mut Db, key: &str) -> ApiResult<String> {
    let mut used = std::collections::HashSet::new();
    for r in db.rows("SELECT pattern FROM inv_patterns UNION ALL SELECT pattern FROM inv_series", &params! {}).await? {
        used.insert(get_pattern_lead(&r.s("pattern")));
    }
    let mut letters = rx("[^A-Z]").replace_all(&key.to_uppercase(), "").into_owned();
    if letters.len() < 2 {
        letters.push_str("XX");
    }
    for len in [2usize, 3, 4, 5] {
        if letters.len() < len {
            break;
        }
        let lead = &letters[..len];
        if !used.contains(lead) {
            return Ok(format!("{lead}{{YY}}-{{NNNN}}"));
        }
    }
    for n in 1..=99 {
        let lead = format!("K{n:02}");
        if !used.contains(&lead) {
            return Ok(format!("{lead}{{YY}}-{{NNNN}}"));
        }
    }
    Ok("KX{YY}-{NNNN}".into())
}

fn usage_entry(items: i64, categories: i64, series: i64) -> Obj {
    let mut o = Obj::new();
    o.insert("items".into(), json!(items));
    o.insert("categories".into(), json!(categories));
    o.insert("series".into(), json!(series));
    o.insert("total".into(), json!(items + categories + series));
    o
}

/// Get-KindUsage
pub async fn get_kind_usage(db: &mut Db, key: &str) -> ApiResult<Obj> {
    let items = db.scalar_i64("SELECT count(*) FROM items WHERE item_type = @k", &params! {"k" => key}).await?;
    let cat = db.scalar_i64("SELECT count(*) FROM categories WHERE item_type = @k", &params! {"k" => key}).await?;
    let ser = db.scalar_i64("SELECT count(*) FROM inv_series WHERE item_type = @k", &params! {"k" => key}).await?;
    Ok(usage_entry(items, cat, ser))
}

/// Get-KindUsageMap
pub async fn get_kind_usage_map(db: &mut Db) -> ApiResult<HashMap<String, Obj>> {
    let mut m: HashMap<String, Obj> = HashMap::new();
    let sources = [
        ("items", "SELECT item_type AS k, count(*) AS n FROM items GROUP BY item_type"),
        ("categories", "SELECT item_type AS k, count(*) AS n FROM categories WHERE item_type IS NOT NULL GROUP BY item_type"),
        ("series", "SELECT item_type AS k, count(*) AS n FROM inv_series GROUP BY item_type"),
    ];
    for (name, sql) in sources {
        for r in db.rows(sql, &params! {}).await? {
            let k = r.s("k").to_lowercase();
            let e = m.entry(k).or_insert_with(|| usage_entry(0, 0, 0));
            e.insert(name.into(), json!(r.i("n")));
            let t = e.i("total") + r.i("n");
            e.insert("total".into(), json!(t));
        }
    }
    Ok(m)
}

// ---------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------

pub async fn invoke_api_kinds(req: &mut Req) -> ApiResult<Reply> {
    let views = get_kind_views(&mut req.db).await;
    if req.role() != "admin" {
        return Ok(json!({ "kinds": views }).into());
    }
    let usage = get_kind_usage_map(&mut req.db).await?;
    let mut out = Vec::new();
    for mut v in views {
        let k = v.s("key").to_lowercase();
        let u = usage.get(&k).cloned().unwrap_or_else(|| usage_entry(0, 0, 0));
        v.insert("usage".into(), Value::Object(u));
        out.push(Value::Object(v));
    }
    Ok(json!({ "kinds": out, "max": KIND_MAX }).into())
}

pub struct KindInput {
    pub label: String,
    pub label_pl: String,
    pub icon: String,
    pub creator_label: String,
    pub loan_days: i64,
    pub like_type: Option<String>,
    pub note: Option<String>,
    pub pattern: String,
    pub name_is_inv: Option<bool>,
    pub carrier_only: Option<bool>,
}

fn collapse_ws(s: &str) -> String {
    net_trim(&rx(r"\s+").replace_all(s, " ")).to_string()
}

/// Read-KindInput
pub async fn read_kind_input(input: &Obj, db: &mut Db, except_key: &str, creating: bool) -> ApiResult<KindInput> {
    let label = collapse_ws(&get_in_str(input, "label", 40, true, "Bezeichnung")?);
    if label.is_empty() {
        stop_api!(400, "Bitte eine Bezeichnung angeben.");
    }
    let mut label_pl = collapse_ws(&get_in_str(input, "labelPl", 40, false, "Mehrzahl")?);
    if label_pl.is_empty() {
        label_pl = label.clone();
    }
    let mut icon = get_in_str(input, "icon", 16, false, "Symbol")?;
    if icon.is_empty() {
        icon = '\u{1F4E6}'.to_string();
    }
    let mut creator = collapse_ws(&get_in_str(input, "creatorLabel", 30, false, "Bezeichnung des Herstellers")?);
    if creator.is_empty() {
        creator = "Hersteller".into();
    }
    let days = get_in_int(input, "loanDays", 1, 365, 14, "Leihfrist")?;
    let like = get_in_str(input, "likeType", 20, false, "Schadenarten-Vorlage")?;
    if !like.is_empty() && !["tablet", "equipment"].iter().any(|x| ps_eq(x, &like)) {
        stop_api!(400, "Die Schadenarten-Vorlage muss „Tablet“, „Arbeitsmittel“ oder leer sein.");
    }
    for k in get_item_kinds(Some(db)).await {
        if ps_eq(&k.s("key"), except_key) {
            continue;
        }
        for mine in [&label, &label_pl] {
            let ml = mine.to_lowercase();
            if ml == k.s("label").to_lowercase() || ml == k.s("labelPl").to_lowercase() {
                stop_api!(409, format!("Die Bezeichnung „{}“ gibt es schon (Grundart „{}“).", mine, k.s("label")));
            }
        }
    }
    let mut pattern = String::new();
    if creating {
        pattern = get_in_str(input, "pattern", 60, false, "Nummernmuster")?;
        if !pattern.is_empty() {
            let p = crate::domain::inventory::read_inv_pattern(&pattern);
            if !p.ok {
                return Err(api(400, p.error));
            }
            pattern = if p.empty { String::new() } else { p.pattern };
        }
    }
    let name_is_inv = if !input.v("nameIsInv").is_null() { Some(get_in_bool(input, "nameIsInv")) } else { None };
    let carrier_only = if !input.v("carrierOnly").is_null() { Some(get_in_bool(input, "carrierOnly")) } else { None };
    let note = null_if_empty(&get_in_str(input, "note", 300, false, "Bemerkung")?);
    Ok(KindInput { label, label_pl, icon, creator_label: creator, loan_days: days, like_type: null_if_empty(&like), note, pattern, name_is_inv, carrier_only })
}

pub async fn invoke_api_kind_create(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    if req.db.scalar_i64("SELECT count(*) FROM item_kinds", &params! {}).await? >= KIND_MAX {
        stop_api!(409, format!("Es sind höchstens {KIND_MAX} Grundarten möglich."));
    }
    let v = read_kind_input(&input, &mut req.db, "", true).await?;
    let name_is_inv = v.name_is_inv.unwrap_or(true);
    let carrier_only = v.carrier_only.unwrap_or(false);
    let by = req.sam();
    let res = tx!(req.db, {
        let key = new_kind_key(&mut req.db, &v.label).await?;
        let mut pattern = v.pattern.clone();
        if pattern.is_empty() {
            pattern = get_default_kind_pattern(&mut req.db, &key).await?;
        }
        req.db
            .exec(
                "INSERT INTO item_kinds (key, label, label_pl, icon, creator_label, loan_days, device, like_type, builtin, note, name_is_inv, carrier_only, created_by, updated_by)
VALUES (@k, @l, @lp, @i, @c, @d, true, @lt::text, false, @note::text, @inv, @co, @by, @by)",
                &params! {"k" => key.clone(), "l" => v.label.clone(), "lp" => v.label_pl.clone(), "i" => v.icon.clone(), "c" => v.creator_label.clone(), "d" => v.loan_days as i32,
                "lt" => v.like_type.clone(), "note" => v.note.clone(), "inv" => name_is_inv, "co" => carrier_only, "by" => by.clone()},
            )
            .await?;
        req.db
            .exec("INSERT INTO inv_patterns (item_type, pattern, updated_by) VALUES (@k, @p, @by)", &params! {"k" => key.clone(), "p" => pattern.clone(), "by" => by.clone()})
            .await?;
        let mut dmg = 0u64;
        if let Some(lt) = &v.like_type {
            dmg = req
                .db
                .exec(
                    "UPDATE damage_types SET item_types = array_append(item_types, @k), updated_at = now(), updated_by = @by WHERE @lt = ANY(item_types) AND NOT (@k = ANY(item_types))",
                    &params! {"k" => key.clone(), "lt" => lt.clone(), "by" => by.clone()},
                )
                .await?;
        }
        crate::db::write_audit(
            req,
            "kind.create",
            &key,
            Some(json!({"label": v.label, "labelPl": v.label_pl, "loanDays": v.loan_days, "likeType": v.like_type, "nameIsInv": name_is_inv, "carrierOnly": carrier_only, "pattern": pattern, "damageTypes": dmg})),
            "",
        )
        .await?;
        Ok(json!({"ok": true, "key": key, "pattern": pattern, "damageTypes": dmg}))
    });
    clear_kind_cache();
    Ok(res.into())
}

pub async fn invoke_api_kind_update(req: &mut Req) -> ApiResult<Reply> {
    let key = req.p("key");
    let input = req.body().await?;
    let ex = req.db.row("SELECT key, label, device, name_is_inv, carrier_only, meta_sync FROM item_kinds WHERE key = @k", &params! {"k" => key.clone()}).await?;
    let ex = match ex {
        Some(e) => e,
        None => stop_api!(404, "Grundart nicht gefunden."),
    };
    let by = req.sam();
    let has_sync = !input.v("metaSync").is_null();
    let mut sync = ex.b("metaSync");
    if has_sync {
        sync = get_in_bool(&input, "metaSync");
        if sync && ex.b("device") {
            stop_api!(409, "Für Grundarten für Geräte gibt es keinen Metadaten-Abgleich (keine Katalogquellen).");
        }
    }
    if !has_key(&input, "label") {
        if !has_sync {
            stop_api!(400, "Bitte eine Bezeichnung angeben.");
        }
        let res = tx!(req.db, {
            req.db
                .exec("UPDATE item_kinds SET meta_sync = @s, updated_at = now(), updated_by = @by WHERE key = @k", &params! {"s" => sync, "by" => by.clone(), "k" => key.clone()})
                .await?;
            crate::db::write_audit(req, "kind.update", &key, Some(json!({"label": ex.s("label"), "metaSync": sync})), "").await?;
            Ok(json!({"ok": true}))
        });
        clear_kind_cache();
        return Ok(res.into());
    }
    let v = read_kind_input(&input, &mut req.db, &key, false).await?;
    let mut inv = ex.b("nameIsInv");
    if let Some(x) = v.name_is_inv {
        if ex.b("device") {
            inv = x;
        }
    }
    let co = v.carrier_only.unwrap_or(ex.b("carrierOnly"));
    let res = tx!(req.db, {
        req.db
            .exec(
                "UPDATE item_kinds SET label = @l, label_pl = @lp, icon = @i, creator_label = @c, loan_days = @d, note = @note::text, name_is_inv = @inv,
    carrier_only = @co, meta_sync = @sync, builtin = false, updated_at = now(), updated_by = @by
WHERE key = @k",
                &params! {"k" => key.clone(), "l" => v.label.clone(), "lp" => v.label_pl.clone(), "i" => v.icon.clone(), "c" => v.creator_label.clone(), "d" => v.loan_days as i32,
                "note" => v.note.clone(), "inv" => inv, "co" => co, "sync" => sync, "by" => by.clone()},
            )
            .await?;
        crate::db::write_audit(
            req,
            "kind.update",
            &key,
            Some(json!({"label": v.label, "from": ex.s("label"), "labelPl": v.label_pl, "loanDays": v.loan_days, "nameIsInv": inv, "carrierOnly": co, "metaSync": sync})),
            "",
        )
        .await?;
        Ok(json!({"ok": true}))
    });
    clear_kind_cache();
    Ok(res.into())
}

fn format_kind_count(n: i64, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

pub async fn invoke_api_kind_delete(req: &mut Req) -> ApiResult<Reply> {
    let key = req.p("key");
    let ex = match req.db.row("SELECT key, label FROM item_kinds WHERE key = @k", &params! {"k" => key.clone()}).await? {
        Some(e) => e,
        None => stop_api!(404, "Grundart nicht gefunden."),
    };
    let res = tx!(req.db, {
        req.db.row("SELECT key FROM item_kinds WHERE key = @k FOR UPDATE", &params! {"k" => key.clone()}).await?;
        let u = get_kind_usage(&mut req.db, &key).await?;
        if u.i("items") > 0 || u.i("categories") > 0 || u.i("series") > 0 {
            let mut parts = Vec::new();
            if u.i("items") > 0 {
                parts.push(format_kind_count(u.i("items"), "Medium", "Medien"));
            }
            if u.i("categories") > 0 {
                parts.push(format_kind_count(u.i("categories"), "Kategorie", "Kategorien"));
            }
            if u.i("series") > 0 {
                parts.push(format_kind_count(u.i("series"), "Nummernkreis", "Nummernkreise"));
            }
            stop_api!(409, format!("Die Grundart „{}“ wird noch verwendet: {}. Ändern oder entfernen Sie diese zuerst.", ex.s("label"), parts.join(", ")), "kindinuse");
        }
        req.db
            .exec("DELETE FROM meta_records r WHERE r.item_type = @k AND NOT EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id)", &params! {"k" => key.clone()})
            .await?;
        let gone = req.db.exec("DELETE FROM damage_types WHERE item_types = ARRAY[@k]::text[]", &params! {"k" => key.clone()}).await?;
        req.db.exec("UPDATE damage_types SET item_types = array_remove(item_types, @k) WHERE @k = ANY(item_types)", &params! {"k" => key.clone()}).await?;
        req.db.exec("DELETE FROM inv_patterns WHERE item_type = @k", &params! {"k" => key.clone()}).await?;
        req.db.exec("DELETE FROM item_kinds WHERE key = @k", &params! {"k" => key.clone()}).await?;
        crate::db::write_audit(req, "kind.delete", &key, Some(json!({"label": ex.s("label"), "damageTypesRemoved": gone})), "").await?;
        Ok(json!({"ok": true, "damageTypesRemoved": gone}))
    });
    clear_kind_cache();
    Ok(res.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kind_keys() {
        assert_eq!(convert_to_kind_key("Beamer & Zubehör"), "beamer_zubehoer");
        assert_eq!(convert_to_kind_key("3D-Drucker"), "k_3d_drucker");
        assert_eq!(convert_to_kind_key("!!"), "art");
        assert_eq!(convert_to_kind_key("Café"), "cafe");
        assert_eq!(get_pattern_lead("ta{YY}-{NNNN}"), "TA");
    }
}
