//! Katalogsätze (Records.ps1): gemeinsame und schulinterne Sätze in meta_records.
//!
//! Die Katalogdaten eines Werks stehen nur EINMAL in meta_records; jedes Exemplar (items) verweist mit meta_id auf seinen Satz.
//!   gemeinsamer Satz   (tenant_id NULL)      Bücher, Zeitschriften, CDs mit Kennung – alle Schulen verwenden denselben Satz
//!   schulinterner Satz (tenant_id = Schule)  Tablets, Arbeitsmittel, Medien ohne Kennung – nur Exemplare dieser Schule
//! Änderungen an einem gemeinsamen Satz, den auch andere Schulen verwenden, werden nur vorgeschlagen (meta_changes).

use crate::config::cfg_at;
use crate::db::{write_audit_db, Db, Params, P};
use crate::error::{ApiError, ApiResult};
use crate::http::Req;
use crate::state::cfg;
use crate::util::*;
use indexmap::IndexMap;
use serde_json::{json, Value};

/// Wer handelt (`$Req.Session` bzw. New-SystemReq): Kennung, Anzeigename, Rolle
#[derive(Debug, Clone, Default)]
pub struct Actor {
    pub sam: String,
    pub name: String,
    pub role: String,
}

impl Actor {
    pub fn of(req: &Req) -> Actor {
        let s = req.sess();
        Actor { sam: s.sam, name: s.name, role: s.role }
    }
    pub fn system(sam: &str) -> Actor {
        Actor { sam: sam.to_string(), name: sam.to_string(), role: "admin".to_string() }
    }
}

/// Felder, die zum Katalogsatz gehören: (JSON-Name, Spalte, Anzeigename)
pub const RECORD_FIELDS: &[(&str, &str, &str)] = &[
    ("title", "title", "Titel"),
    ("creator", "creator", "Autor / Hersteller"),
    ("isbn", "isbn", "ISBN"),
    ("issn", "issn", "ISSN"),
    ("ean", "ean", "EAN"),
    ("publisher", "publisher", "Verlag"),
    ("pubYear", "pub_year", "Erscheinungsjahr"),
    ("edition", "edition", "Auflage"),
    ("series", "series", "Reihe"),
    ("pages", "pages", "Seiten"),
    ("language", "language", "Sprache"),
    ("subjects", "subjects", "Schlagwörter"),
    ("description", "description", "Beschreibung"),
    ("coverId", "cover_id", "Titelbild"),
];

/// Grundarten mit Katalogdaten (`$script:GlobalTypes`)
pub const GLOBAL_TYPES: &[&str] = &["book", "magazine", "cd"];

/// Get-ReviewConfig: Library.Metadata.Review oder Standard { Enabled = true; ExpireDays = 90 }
pub fn get_review_config() -> Value {
    let r = cfg_at(&cfg(), "Library.Metadata.Review");
    if r.is_null() {
        return json!({ "Enabled": true, "ExpireDays": 90 });
    }
    r
}

pub fn review_enabled() -> bool {
    ps_bool(&get_review_config().in_get("Enabled").unwrap_or_default())
}

/// Änderungen: Feld -> { old, new } (Reihenfolge wie RECORD_FIELDS)
pub type Changes = IndexMap<String, (Value, Value)>;

pub fn changes_to_json(c: &Changes) -> Value {
    let mut o = Obj::new();
    for (k, (old, new)) in c {
        o.insert(k.clone(), json!({ "old": old, "new": new }));
    }
    Value::Object(o)
}

pub fn changes_from_json(v: &Value) -> Changes {
    let mut c = Changes::new();
    if let Value::Object(m) = v {
        for (k, e) in m {
            c.insert(k.clone(), (e.in_get("old").unwrap_or(Value::Null), e.in_get("new").unwrap_or(Value::Null)));
        }
    }
    c
}

/// ConvertTo-RecordCompareValue: leer = None; ISBN/ISSN/EAN ohne Trennzeichen; Text mit einfachen Leerzeichen
pub fn record_compare_value(key: &str, v: &Value) -> Option<String> {
    if v.is_null() {
        return None;
    }
    let raw = ps_str(v);
    let s = net_trim(&raw);
    if s.is_empty() {
        return None;
    }
    if key == "coverId" {
        return Some(match parse_net_int(s) {
            Some(n) => n.to_string(),
            None => s.to_string(),
        });
    }
    match key {
        "isbn" => {
            let d: String = rx(r"[^0-9Xx]").replace_all(s, "").to_uppercase();
            if d.len() == 10 && cmatch(&d, r"^[0-9]{9}[0-9X]$") {
                let b: Vec<u32> = d.chars().map(|c| c.to_digit(10).unwrap_or(10)).collect();
                let mut sum = 0u32;
                for (i, x) in b.iter().take(9).enumerate() {
                    sum += (10 - i as u32) * x;
                }
                let cv = b[9];
                if (sum + cv).is_multiple_of(11) {
                    let base = format!("978{}", &d[..9]);
                    let mut s13 = 0u32;
                    for (i, c) in base.chars().enumerate() {
                        let w = if i % 2 == 1 { 3 } else { 1 };
                        s13 += w * c.to_digit(10).unwrap_or(0);
                    }
                    return Some(format!("{}{}", base, (10 - (s13 % 10)) % 10));
                }
            }
            if !d.is_empty() {
                return Some(d);
            }
            Some(s.to_lowercase())
        }
        "issn" => {
            let d: String = rx(r"[^0-9Xx]").replace_all(s, "").to_uppercase();
            if !d.is_empty() {
                Some(d)
            } else {
                Some(s.to_lowercase())
            }
        }
        "ean" => {
            let d: String = rx(r"[^0-9]").replace_all(s, "").to_string();
            if !d.is_empty() {
                Some(d)
            } else {
                Some(s.to_lowercase())
            }
        }
        _ => Some(rx(r"\s+").replace_all(s, " ").to_string()),
    }
}

/// Get-RecordDiff: Mode 'update' (geleertes Feld ist eine Änderung) bzw. 'fill' (leere Eingaben ändern nichts)
pub fn get_record_diff(row: &Obj, item: &Obj, mode: &str) -> Changes {
    let mut diff = Changes::new();
    for (k, _, _) in RECORD_FIELDS {
        let old_raw = oget(row, k);
        let new_raw = oget(item, k);
        let o = record_compare_value(k, &old_raw);
        let n = record_compare_value(k, &new_raw);
        if mode == "fill" && n.is_none() {
            continue;
        }
        if o.is_none() && n.is_none() {
            continue;
        }
        if let (Some(a), Some(b)) = (&o, &n) {
            if a == b {
                continue;
            }
        }
        let nv = if n.is_some() { new_raw } else { Value::Null };
        let ov = if o.is_some() { old_raw } else { Value::Null };
        diff.insert(k.to_string(), (ov, nv));
    }
    diff
}

const RECORD_ROW_SQL: &str = "
SELECT r.id, r.tenant_id, r.item_type, r.title, r.creator, r.isbn, r.issn, r.ean, r.publisher, r.pub_year, r.edition, r.series, r.pages, r.language,
       r.subjects, r.description, r.meta_source, r.cover_id, r.ident, r.sig, r.version, r.fetched_at, r.updated_at
FROM meta_records r WHERE r.id = @id
";

pub async fn get_record_row(db: &mut Db, id: i64, lock: bool) -> ApiResult<Option<Obj>> {
    let mut sql = RECORD_ROW_SQL.to_string();
    if lock {
        sql.push_str(" FOR UPDATE OF r");
    }
    db.row(&sql, &params! {"id" => id}).await
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Usage {
    pub total: i64,
    pub own: i64,
    pub other: i64,
    pub other_schools: i64,
}

/// Get-RecordUsage
pub async fn get_record_usage(db: &mut Db, id: i64, tenant: &str) -> ApiResult<Usage> {
    let u = db
        .row(
            "
SELECT count(*) AS total,
       count(*) FILTER (WHERE tenant_id = @t) AS own,
       count(*) FILTER (WHERE tenant_id <> @t) AS other,
       count(DISTINCT tenant_id) FILTER (WHERE tenant_id <> @t) AS other_schools
FROM items WHERE meta_id = @id
",
            &params! {"id" => id, "t" => tenant},
        )
        .await?;
    Ok(Usage { total: u.i("total"), own: u.i("own"), other: u.i("other"), other_schools: u.i("otherSchools") })
}

/// Test-RecordNeedsReview
pub async fn test_record_needs_review(actor: &Actor, db: &mut Db, row: &Obj, tenant: &str) -> ApiResult<bool> {
    if !row.is_null("tenantId") {
        return Ok(false);
    }
    if !review_enabled() {
        return Ok(false);
    }
    if actor.role == "admin" {
        return Ok(false);
    }
    let u = get_record_usage(db, row.i("id"), tenant).await?;
    Ok(u.other > 0)
}

/// Get-RecordParams
pub fn get_record_params(item: &Obj) -> Params {
    params! {
        "type" => item.s("itemType"), "title" => item.v("title"), "creator" => item.v("creator"), "isbn" => item.v("isbn"),
        "issn" => item.v("issn"), "ean" => item.v("ean"), "publisher" => item.v("publisher"), "pubyear" => item.v("pubYear"),
        "edition" => item.v("edition"), "series" => item.v("series"), "pages" => item.v("pages"), "language" => item.v("language"),
        "subjects" => item.v("subjects"), "description" => item.v("description"), "metasource" => item.v("metaSource"), "cover" => item.v("coverId")
    }
}

fn without(p: Params, names: &[&str]) -> Params {
    p.into_iter().filter(|(k, _)| !names.contains(&k.as_str())).collect()
}

/// Get-RecordIdent: Kennung des Katalogsatzes, None = keine Kennung
pub async fn get_record_ident(db: &mut Db, item: &Obj) -> ApiResult<Option<String>> {
    let v = db
        .scalar(
            "SELECT bib_meta_ident(@type::text, @isbn::text, @ean::text, @issn::text, @title::text)",
            &params! {"type" => item.s("itemType"), "isbn" => item.v("isbn"), "ean" => item.v("ean"), "issn" => item.v("issn"), "title" => item.v("title")},
        )
        .await?;
    if v.is_null() {
        return Ok(None);
    }
    let s = v.as_str();
    if s.is_empty() {
        return Ok(None);
    }
    Ok(Some(s))
}

pub fn test_record_global(item_type: &str, ident: &Option<String>) -> bool {
    GLOBAL_TYPES.iter().any(|t| ps_eq(t, item_type)) && ident.is_some()
}

pub async fn find_global_record_id(db: &mut Db, item_type: &str, ident: &str) -> ApiResult<Option<i64>> {
    let id = db.scalar("SELECT id FROM meta_records WHERE tenant_id IS NULL AND item_type = @t AND ident = @i", &params! {"t" => item_type, "i" => ident}).await?;
    Ok(id.as_opt_i64())
}

/// Find-PrivateRecordId: schulinterner Satz mit denselben Katalogfeldern (gleiche Prüfsumme)
pub async fn find_private_record_id(db: &mut Db, tenant: &str, item: &Obj) -> ApiResult<Option<i64>> {
    let mut p = without(get_record_params(item), &["metasource", "cover"]);
    p.push(("tenant".into(), P::from(tenant)));
    let id = db
        .scalar(
            "
SELECT id FROM meta_records
WHERE tenant_id = @tenant AND item_type = @type
  AND sig = bib_meta_sig(@type::text, @title::text, @creator::text, @isbn::text, @issn::text, @ean::text, @publisher::text, @pubyear::text, @edition::text,
                         @series::text, @pages::text, @language::text, @subjects::text, @description::text)
ORDER BY id LIMIT 1
",
            &p,
        )
        .await?;
    Ok(id.as_opt_i64())
}

/// Add-MetaRecord: legt einen Satz an (gemeinsam: tenant = ''); bei gleichzeitiger Anlage desselben Werks gewinnt der erste
pub async fn add_meta_record(actor: &Actor, db: &mut Db, tenant: &str, item: &Obj, by: &str, ident: Option<String>) -> ApiResult<i64> {
    let mut p = get_record_params(item);
    p.push(("tenant".into(), P::text_or_null(tenant)));
    let by = if by.is_empty() { actor.sam.clone() } else { by.to_string() };
    p.push(("by".into(), P::from(by)));
    let id = db
        .scalar(
            "
INSERT INTO meta_records (tenant_id, item_type, title, creator, isbn, issn, ean, publisher, pub_year, edition, series, pages, language, subjects, description,
                          meta_source, cover_id, created_by, updated_by)
VALUES (@tenant::text, @type, @title, @creator::text, @isbn::text, @issn::text, @ean::text, @publisher::text, @pubyear::text, @edition::text, @series::text,
        @pages::text, @language::text, @subjects::text, @description::text, @metasource::text, @cover::bigint, @by, @by)
ON CONFLICT (item_type, ident) WHERE tenant_id IS NULL AND ident IS NOT NULL DO NOTHING
RETURNING id
",
            &p,
        )
        .await?;
    if let Some(id) = id.as_opt_i64() {
        return Ok(id);
    }
    let ident = match ident {
        Some(i) if !i.is_empty() => Some(i),
        _ => get_record_ident(db, item).await?,
    };
    let ex = find_global_record_id(db, &item.s("itemType"), &ident.unwrap_or_default()).await?;
    match ex {
        Some(id) => Ok(id),
        None => Err(ApiError::msg("Der Katalogsatz konnte nicht angelegt werden.")),
    }
}

/// Remove-RecordIfUnused
pub async fn remove_record_if_unused(db: &mut Db, id: Option<i64>) -> ApiResult<()> {
    let Some(id) = id else {
        return Ok(());
    };
    db.exec(
        "
DELETE FROM meta_records r
WHERE r.id = @id AND NOT EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id)
  AND (r.tenant_id IS NOT NULL OR coalesce(r.meta_source, 'manual') = 'manual')
",
        &params! {"id" => id},
    )
    .await?;
    Ok(())
}

/// Update-RecordFields: schreibt die geänderten Felder (Version +1)
pub async fn update_record_fields(actor: &Actor, db: &mut Db, id: i64, changes: &Changes, by: &str) -> ApiResult<()> {
    if changes.is_empty() {
        return Ok(());
    }
    let by = if by.is_empty() { actor.sam.clone() } else { by.to_string() };
    let mut sets: Vec<String> = Vec::new();
    let mut p: Params = params! {"id" => id, "by" => by};
    let mut cleared = false;
    for (k, col, _) in RECORD_FIELDS {
        let Some((_, v)) = changes.get(*k) else {
            continue;
        };
        let pn = format!("v_{}", k.to_lowercase());
        let mut cast = "text";
        if *k == "coverId" {
            cast = "bigint";
            if v.is_null() {
                cleared = true;
            }
        }
        sets.push(format!("{col} = @{pn}::{cast}"));
        let pv = if *k == "coverId" {
            match v {
                Value::Null => P::Null,
                x => match parse_net_int(&ps_str(x)) {
                    Some(n) => P::I64(n),
                    None => P::from(x),
                },
            }
        } else {
            match v {
                Value::Null => P::Null,
                x => P::Text(ps_str(x)),
            }
        };
        p.push((pn, pv));
    }
    if cleared {
        sets.push("cover_checked_at = now()".into());
    }
    let sql = format!("UPDATE meta_records SET {}, version = version + 1, fetched_at = now(), updated_at = now(), updated_by = @by WHERE id = @id", sets.join(", "));
    db.exec(&sql, &p).await?;
    Ok(())
}

/// New-MetaProposal: Vorschlag zur Änderung eines gemeinsamen Satzes (ein früherer offener Vorschlag derselben Schule wird ersetzt)
pub async fn new_meta_proposal(actor: &Actor, db: &mut Db, row: &Obj, tenant: &str, inv: &str, changes: &Changes) -> ApiResult<i64> {
    db.exec(
        "UPDATE meta_changes SET status = 'superseded', decided_at = now(), decided_by = @by WHERE record_id = @r AND tenant_id = @t AND status = 'pending' AND origin = 'edit'",
        &params! {"r" => row.i("id"), "t" => tenant, "by" => actor.sam.as_str()},
    )
    .await?;
    let json = crate::http::response::json_text(&changes_to_json(changes));
    let id = db
        .scalar_i64(
            "
INSERT INTO meta_changes (record_id, tenant_id, inv_no, proposed_by, proposed_name, changes, base_version)
VALUES (@r, @t, @inv::text, @by, @name::text, @ch::jsonb, @v)
RETURNING id
",
            &params! {"r" => row.i("id"), "t" => tenant, "inv" => null_if_empty(inv), "by" => actor.sam.as_str(), "name" => null_if_empty(&actor.name), "ch" => json, "v" => row.i("version") as i32},
        )
        .await?;
    let fields: Vec<&String> = changes.keys().collect();
    write_audit_db(db, &actor.sam, "meta.propose", &row.s("id"), Some(json!({ "proposal": id, "title": row.s("title"), "fields": fields, "inv": inv })), tenant).await?;
    Ok(id)
}

/// Ergebnis der Katalogsatz-Bestimmung (`@{ Id; Mode; ProposalId; Fields; Copies }`)
#[derive(Debug, Clone, Default)]
pub struct RecordResult {
    pub id: i64,
    pub mode: String,
    pub proposal_id: Option<i64>,
    pub fields: Vec<String>,
    pub copies: Option<i64>,
}

impl RecordResult {
    fn new(id: i64, mode: &str) -> Self {
        RecordResult { id, mode: mode.to_string(), proposal_id: None, fields: vec![], copies: None }
    }
    /// ConvertTo-MetaResult
    pub fn to_json(&self) -> Value {
        json!({ "mode": self.mode, "recordId": self.id, "proposalId": self.proposal_id, "fields": self.fields, "copies": self.copies })
    }
}

/// Set-RecordFromInput: direkt ändern oder als Vorschlag; Mode unchanged | updated | proposed
pub async fn set_record_from_input(actor: &Actor, db: &mut Db, row: &Obj, item: &Obj, tenant: &str, inv: &str, mode: &str) -> ApiResult<RecordResult> {
    let diff = get_record_diff(row, item, mode);
    let id = row.i("id");
    if diff.is_empty() {
        return Ok(RecordResult::new(id, "unchanged"));
    }
    let fields: Vec<String> = diff.keys().cloned().collect();
    if test_record_needs_review(actor, db, row, tenant).await? {
        let prop = new_meta_proposal(actor, db, row, tenant, inv, &diff).await?;
        return Ok(RecordResult { id, mode: "proposed".into(), proposal_id: Some(prop), fields, copies: None });
    }
    update_record_fields(actor, db, id, &diff, "").await?;
    write_audit_db(db, &actor.sam, "meta.update", &row.s("id"), Some(json!({ "title": row.s("title"), "fields": fields, "inv": inv })), tenant).await?;
    Ok(RecordResult { id, mode: "updated".into(), proposal_id: None, fields, copies: None })
}

/// Resolve-NewItemRecord: Katalogsatz für ein NEUES Exemplar (keep_existing: vorhandene Sätze nie verändern, Import)
pub async fn resolve_new_item_record(actor: &Actor, db: &mut Db, tenant: &str, item: &Obj, inv: &str, keep_existing: bool) -> ApiResult<RecordResult> {
    let ident = get_record_ident(db, item).await?;
    let item_type = item.s("itemType");
    if test_record_global(&item_type, &ident) {
        let ident_s = ident.clone().unwrap_or_default();
        if let Some(id) = find_global_record_id(db, &item_type, &ident_s).await? {
            let row = get_record_row(db, id, true).await?.unwrap_or_default();
            if keep_existing {
                return Ok(RecordResult::new(id, "linked"));
            }
            let r = set_record_from_input(actor, db, &row, item, tenant, inv, "fill").await?;
            let mode = if r.mode != "unchanged" { r.mode.clone() } else { "linked".to_string() };
            return Ok(RecordResult { id, mode, proposal_id: r.proposal_id, fields: r.fields, copies: None });
        }
        let new = add_meta_record(actor, db, "", item, "", ident).await?;
        return Ok(RecordResult::new(new, "created"));
    }
    if let Some(priv_id) = find_private_record_id(db, tenant, item).await? {
        let row = get_record_row(db, priv_id, true).await?.unwrap_or_default();
        let mut mode = "linked";
        if !keep_existing {
            let diff = get_record_diff(&row, item, "fill");
            if !diff.is_empty() {
                update_record_fields(actor, db, priv_id, &diff, "").await?;
                mode = "updated";
            }
        }
        return Ok(RecordResult::new(priv_id, mode));
    }
    let new = add_meta_record(actor, db, tenant, item, "", None).await?;
    Ok(RecordResult::new(new, "created"))
}

async fn record_sig(db: &mut Db, item: &Obj) -> ApiResult<String> {
    let p = without(get_record_params(item), &["metasource", "cover"]);
    db.scalar_str(
        "SELECT bib_meta_sig(@type::text, @title::text, @creator::text, @isbn::text, @issn::text, @ean::text, @publisher::text, @pubyear::text, @edition::text, @series::text, @pages::text, @language::text, @subjects::text, @description::text)",
        &p,
    )
    .await
}

/// Resolve-UpdatedItemRecord: Katalogsatz für ein BEARBEITETES Exemplar (Scope 'all' | 'single')
#[allow(clippy::too_many_arguments)]
pub async fn resolve_updated_item_record(actor: &Actor, db: &mut Db, tenant: &str, item: &Obj, inv: &str, cur_id: i64, scope: &str, meta_version: Option<i64>) -> ApiResult<RecordResult> {
    let Some(cur) = get_record_row(db, cur_id, true).await? else {
        return Err(ApiError::msg("Der Katalogsatz des Exemplars fehlt."));
    };
    if let Some(mv) = meta_version {
        if cur.i("version") != mv {
            stop_api!(409, "Die Katalogdaten dieses Mediums wurden inzwischen geändert. Bitte laden Sie die Seite neu und wiederholen Sie die Änderung.", "meta_changed");
        }
    }
    let item_type = item.s("itemType");
    let ident = get_record_ident(db, item).await?;
    let new_global = test_record_global(&item_type, &ident);
    let cur_global = cur.is_null("tenantId");
    let same_type = ps_eq(&cur.s("itemType"), &item_type);
    let usage = get_record_usage(db, cur_id, tenant).await?;
    let ident_s = ident.clone().unwrap_or_default();

    let mut same_work = cur_global && new_global && same_type && cur.s("ident") == ident_s;
    if cur_global && new_global && same_type && !same_work && !ps_eq(&item_type, "magazine") {
        let overlap = db
            .scalar(
                "
SELECT 1 FROM unnest(bib_meta_keys(@isbn::text, @ean::text, @issn::text)) k
WHERE k NOT LIKE 'issn:%' AND EXISTS (SELECT 1 FROM meta_records m WHERE m.id = @cur AND k = ANY (m.cache_keys))
LIMIT 1
",
                &params! {"isbn" => item.v("isbn"), "ean" => item.v("ean"), "issn" => item.v("issn"), "cur" => cur_id},
            )
            .await?;
        if !overlap.is_null() {
            let other = find_global_record_id(db, &item_type, &ident_s).await?;
            if other.is_none() || other == Some(cur_id) {
                same_work = true;
            }
        }
    }

    // a) gemeinsamer Satz bleibt derselbe Satz
    if same_work {
        let r = set_record_from_input(actor, db, &cur, item, tenant, inv, "update").await?;
        return Ok(RecordResult { id: cur_id, mode: r.mode.clone(), proposal_id: r.proposal_id, fields: r.fields, copies: Some(usage.total) });
    }

    // b) schulinterner Satz bleibt schulintern
    if !cur_global && !new_global && same_type {
        let sig_new = record_sig(db, item).await?;
        let diff = get_record_diff(&cur, item, "update");
        if diff.is_empty() {
            return Ok(RecordResult { id: cur_id, mode: "unchanged".into(), proposal_id: None, fields: vec![], copies: Some(usage.total) });
        }
        let mut target_id = None;
        if sig_new != cur.s("sig") {
            target_id = find_private_record_id(db, tenant, item).await?;
        }
        let shared = usage.total > 1;
        if target_id.is_none() && (!shared || scope != "single") {
            update_record_fields(actor, db, cur_id, &diff, "").await?;
            return Ok(RecordResult { id: cur_id, mode: "updated".into(), proposal_id: None, fields: diff.keys().cloned().collect(), copies: Some(usage.total) });
        }
        let target_id = match target_id {
            Some(t) => t,
            None => add_meta_record(actor, db, tenant, item, "", None).await?,
        };
        if scope != "single" {
            db.exec("UPDATE items SET meta_id = @n WHERE meta_id = @o AND tenant_id = @t", &params! {"n" => target_id, "o" => cur_id, "t" => tenant}).await?;
        } else {
            db.exec("UPDATE items SET meta_id = @n WHERE inv_no = @inv", &params! {"n" => target_id, "inv" => inv}).await?;
        }
        remove_record_if_unused(db, Some(cur_id)).await?;
        return Ok(RecordResult { id: target_id, mode: "linked".into(), proposal_id: None, fields: vec![], copies: Some(usage.total) });
    }

    // c) schulinterner Satz bekommt eine Kennung und wird gemeinsam
    if !cur_global && new_global && same_type && (scope != "single" || usage.total <= 1) {
        let existing = find_global_record_id(db, &item_type, &ident_s).await?;
        if existing.is_none() {
            let mut p = without(get_record_params(item), &["type", "metasource"]);
            p.push(("id".into(), P::I64(cur_id)));
            p.push(("by".into(), P::from(actor.sam.as_str())));
            db.exec(
                "
UPDATE meta_records SET tenant_id = NULL, title = @title, creator = @creator::text, isbn = @isbn::text, issn = @issn::text, ean = @ean::text,
    publisher = @publisher::text, pub_year = @pubyear::text, edition = @edition::text, series = @series::text, pages = @pages::text,
    language = @language::text, subjects = @subjects::text, description = @description::text, cover_id = @cover::bigint,
    version = version + 1, fetched_at = now(), updated_at = now(), updated_by = @by
WHERE id = @id
",
                &p,
            )
            .await?;
            write_audit_db(db, &actor.sam, "meta.update", &cur_id.to_string(), Some(json!({ "title": item.s("title"), "promoted": true, "inv": inv })), tenant).await?;
            return Ok(RecordResult { id: cur_id, mode: "updated".into(), proposal_id: None, fields: vec![], copies: Some(usage.total) });
        }
    }

    // d) anderer Satz: vorhandenen verwenden oder neu anlegen
    let mut r = resolve_new_item_record(actor, db, tenant, item, inv, false).await?;
    let move_all = !cur_global && same_type && scope != "single" && usage.total > 1;
    if move_all {
        db.exec("UPDATE items SET meta_id = @n WHERE meta_id = @o AND tenant_id = @t", &params! {"n" => r.id, "o" => cur_id, "t" => tenant}).await?;
    } else {
        db.exec("UPDATE items SET meta_id = @n WHERE inv_no = @inv", &params! {"n" => r.id, "inv" => inv}).await?;
    }
    remove_record_if_unused(db, Some(cur_id)).await?;
    r.copies = Some(usage.total);
    Ok(r)
}

/// Katalogfelder eines Satzes als Eingabe-Objekt (für Kopien)
pub fn record_row_to_item(cur: &Obj) -> Obj {
    let mut item = Obj::new();
    item.insert("itemType".into(), json!(cur.s("itemType")));
    for k in ["title", "creator", "isbn", "issn", "ean", "publisher", "pubYear", "edition", "series", "pages", "language", "subjects", "description", "metaSource", "coverId"] {
        item.insert(k.into(), cur.v(k));
    }
    item
}

/// Move-ItemRecordToTenant: schulinterne Sätze werden für die Zielschule übernommen
pub async fn move_item_record_to_tenant(actor: &Actor, db: &mut Db, inv: &str, cur_id: i64, target: &str) -> ApiResult<()> {
    let Some(cur) = get_record_row(db, cur_id, true).await? else {
        return Ok(());
    };
    if cur.is_null("tenantId") {
        return Ok(());
    }
    let item = record_row_to_item(&cur);
    let new_id = match find_private_record_id(db, target, &item).await? {
        Some(id) => id,
        None => add_meta_record(actor, db, target, &item, "", None).await?,
    };
    db.exec("UPDATE items SET meta_id = @n WHERE inv_no = @inv", &params! {"n" => new_id, "inv" => inv}).await?;
    remove_record_if_unused(db, Some(cur_id)).await?;
    Ok(())
}

/// Get-ItemFieldError (Api.Staff.ps1): Katalogfelder gegen die Grenzen der Datenbank
pub fn get_item_field_error(item: &Obj) -> String {
    let limits: &[(&str, usize, &str)] = &[
        ("creator", 200, "Autor / Hersteller"),
        ("issn", 20, "ISSN"),
        ("ean", 20, "EAN"),
        ("publisher", 200, "Verlag"),
        ("edition", 120, "Auflage"),
        ("series", 200, "Reihe"),
        ("pages", 80, "Seiten"),
        ("language", 40, "Sprache"),
        ("subjects", 500, "Schlagwörter"),
        ("description", 4000, "Beschreibung"),
        ("metaSource", 60, "Quelle der Katalogdaten"),
    ];
    for (k, max, label) in limits {
        let v = match oget(item, k) {
            Value::Null => String::new(),
            x => ps_str(&x),
        };
        if len_utf16(&v) > *max {
            return format!("'{label}' ist zu lang (maximal {max} Zeichen).");
        }
    }
    let py = oget(item, "pubYear");
    if ps_bool(&py) && !cmatch(&ps_str(&py), r"^[0-9]{4}$") {
        return "Das Erscheinungsjahr muss vierstellig sein.".into();
    }
    let ean = oget(item, "ean");
    if ps_bool(&ean) && !cmatch(&ps_str(&ean), r"^[0-9]{8,14}$") {
        return "Die EAN darf nur Ziffern enthalten (8 bis 14 Stellen).".into();
    }
    String::new()
}

/// Assert-ProposalValues: geprüfte Vorschläge (Länge/Format wie bei der Eingabe eines Mediums)
pub async fn assert_proposal_values(db: &mut Db, changes: &Changes) -> ApiResult<()> {
    let mut probe = Obj::new();
    for (k, (_, new)) in changes {
        probe.insert(k.clone(), new.clone());
    }
    let err = get_item_field_error(&probe);
    if !err.is_empty() {
        stop_api!(409, format!("Der Vorschlag enthält ungültige Werte: {err}"));
    }
    if probe.contains_key("title") && net_trim(&in_text(&probe, "title")).is_empty() {
        stop_api!(409, "Der Titel darf nicht leer sein.");
    }
    if let Some(c) = probe.get("coverId") {
        if !c.is_null() {
            let id = parse_net_int(&ps_str(c)).unwrap_or(0);
            let ok = db.scalar("SELECT 1 FROM images WHERE id = @id", &params! {"id" => id}).await?;
            if ok.is_null() {
                stop_api!(409, "Das vorgeschlagene Bild existiert nicht mehr.");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_values() {
        // ISBN-10 3-499-13599-X (gültig) -> ISBN-13 9783499135996
        assert_eq!(record_compare_value("isbn", &json!("3-499-13599-X")).as_deref(), Some("9783499135996"));
        assert_eq!(record_compare_value("isbn", &json!("978-3-499-13599-6")).as_deref(), Some("9783499135996"));
        assert_eq!(record_compare_value("title", &json!("  Ein   Titel ")).as_deref(), Some("Ein Titel"));
        assert_eq!(record_compare_value("ean", &json!(" ")), None);
        assert_eq!(record_compare_value("coverId", &json!(12)).as_deref(), Some("12"));
    }

    #[test]
    fn diff_modes() {
        let row = obj! {"title" => "A", "isbn" => "3-499-13599-X", "creator" => "X"};
        let item = obj! {"title" => "A", "isbn" => "9783499135996", "creator" => Value::Null};
        let d = get_record_diff(&row, &item, "update");
        assert_eq!(d.keys().collect::<Vec<_>>(), vec!["creator"]);
        let d = get_record_diff(&row, &item, "fill");
        assert!(d.is_empty());
    }
}
