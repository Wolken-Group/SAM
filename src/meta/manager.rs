//! Metadaten-Manager: Katalogsätze von Hand ansehen und ändern, unterstützt durch die Katalogquellen.
//!
//! Der Manager bearbeitet GEMEINSAME Katalogsätze (Bücher, Zeitschriften, CDs), die mehrere Schulen verwenden. Daher gelten dieselben Regeln
//! wie beim Abgleich und bei den Titelbildern:
//!  - Die Schulträger-Administration ändert direkt (ein offener Vorschlag zu diesem Titel gilt dann als ersetzt).
//!  - Eine Bibliotheksadmin-Person reicht die Änderung als Vorschlag ein (origin = 'sync'), den alle Schulen mit Exemplaren bestätigen.
//!    Zu einem Titel kann nur ein Vorschlag aus dem Manager offen sein.
//!
//! Die Quellen (SRU, Z39.50, Open Library, Google Books) liefern dabei Vorschläge je Feld: gleich, füllt eine Lücke oder weicht ab.
//! Kennungen (ISBN, ISSN, EAN) bleiben hier unverändert: die Kennung bestimmt die Identität des Satzes.
//!
//! Das Titelbild lässt sich mit den Angaben zusammen ändern (`fields.coverId`: ein Bild aus der Bildersuche oder ein hochgeladenes).
//! Dafür gelten die Regeln des Reiters „Titelbilder“: Ein erstes Titelbild gilt sofort für alle Schulen (es geht nichts verloren), ein
//! vorhandenes zu ersetzen gehört für Bibliotheksadmins zum Vorschlag.

use super::compare::{field_limit, field_state, identifier_query, FieldState, COMPARE_FIELDS};
use super::http_client::assert_meta_rate;
use super::open::{merge_keys, source_serves_type, source_short_label};
use super::sru::search_meta_source;
use super::sync::assert_sync_scope;
use super::image_search::test_image_search_enabled;
use super::{get_meta_config, get_meta_source, get_meta_sources, limit_text, resolve_meta_mode, src_s};
use crate::api::meta_changes::{apply_changes_as_admin_with, find_open_sync_proposal, submit_sync_proposal};
use crate::api::public::get_scope_params;
use crate::api::staff::assert_image_exists;
use crate::db::{merge_params, write_audit, P};
use crate::domain::records::{
    assert_proposal_values, get_item_field_error, get_record_diff, get_record_row, get_record_usage, update_record_fields, Actor, Changes, GLOBAL_TYPES, RECORD_FIELDS,
};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::util::*;
use serde_json::{json, Value};
use std::collections::HashSet;

/// Wie viele Treffer je Quelle angezeigt werden
const HITS_PER_SOURCE: usize = 8;
/// Das Titelbild im Body von PUT /api/meta/records/{id} (neben den Textfeldern aus COMPARE_FIELDS)
const COVER_FIELD: &str = "coverId";
/// Quelle, die die Oberfläche nennt, wenn das Titelbild aus der Bildersuche stammt (derselbe Name wie beim Reiter „Titelbilder“)
const COVER_SOURCE: &str = "Bildersuche";

fn meta_enabled() -> bool {
    ps_bool(&get_meta_config().in_get("Enabled").unwrap_or_default())
}

fn field_label(key: &str) -> String {
    RECORD_FIELDS.iter().find(|(k, _, _)| *k == key).map(|(_, _, l)| l.to_string()).unwrap_or_else(|| key.to_string())
}

/// Anzeige eines Katalogsatzes (nur Felder, die der Manager zeigt)
fn record_view(r: &Obj) -> Value {
    json!({
        "id": r.i("id"), "itemType": r.s("itemType"), "title": r.s("title"), "creator": r.v("creator"), "isbn": r.v("isbn"), "issn": r.v("issn"), "ean": r.v("ean"),
        "publisher": r.v("publisher"), "pubYear": r.v("pubYear"), "edition": r.v("edition"), "series": r.v("series"), "pages": r.v("pages"),
        "language": r.v("language"), "subjects": r.v("subjects"), "description": r.v("description"), "coverId": r.v("coverId"),
        "metaSource": r.v("metaSource"), "version": r.i("version"), "updatedAt": r.v("updatedAt")
    })
}

fn record_id_param(req: &Req) -> ApiResult<i64> {
    let id = crate::api::public::param_long(req, "id")?;
    if id < 1 {
        stop_api!(400, "Bitte einen Katalogsatz angeben.");
    }
    Ok(id)
}

/// Katalogsatz, den der Manager bearbeiten darf: gemeinsam und von einer Grundart mit Katalogdaten; sonst 404/409
async fn get_editable_record(req: &mut Req, id: i64, lock: bool) -> ApiResult<Obj> {
    let Some(row) = get_record_row(&mut req.db, id, lock).await? else {
        stop_api!(404, "Katalogsatz nicht gefunden.");
    };
    if !row.is_null("tenantId") {
        stop_api!(409, "Nur gemeinsame Katalogsätze lassen sich hier bearbeiten. Den Satz einer einzelnen Schule ändern Sie beim Medium selbst.");
    }
    if !GLOBAL_TYPES.contains(&row.s("itemType").as_str()) {
        stop_api!(409, "Für diese Grundart gibt es keine gemeinsamen Katalogsätze.");
    }
    Ok(row)
}

fn limits_view() -> Value {
    let mut m = serde_json::Map::new();
    for &k in COMPARE_FIELDS {
        if let Some(l) = field_limit(k) {
            m.insert(k.to_string(), json!(l));
        }
    }
    m.insert("pubYear".into(), json!(4));
    Value::Object(m)
}

// ---------------------------------------------------------------------------
// Liste
// ---------------------------------------------------------------------------

/// Gemeinsame Sätze der Bücher, Zeitschriften und CDs, von denen die Schule (bzw. der Schulträger: jede) Exemplare hat
fn sql_scope() -> String {
    let types = GLOBAL_TYPES.iter().map(|t| format!("'{t}'")).collect::<Vec<_>>().join(", ");
    format!(
        "
FROM meta_records r
LEFT JOIN LATERAL (SELECT c.id FROM meta_changes c WHERE c.record_id = r.id AND c.origin = 'sync' AND c.status = 'pending' ORDER BY c.id LIMIT 1) p ON true
WHERE r.tenant_id IS NULL AND r.item_type IN ({types})
  AND EXISTS (SELECT 1 FROM items i WHERE i.meta_id = r.id AND (@scopeAll OR i.tenant_id = @scopeTenant))
"
    )
}

/// GET /api/meta/records?view=all|nosummary|nocover|noident|proposed&kind=&q=&page=
pub async fn invoke_api_meta_records_list(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let mut view = get_query_choice(req.q("view").as_deref(), &["all", "nosummary", "nocover", "noident", "proposed"]);
    if view.is_empty() {
        view = "all".into();
    }
    let base = sql_scope();
    let mut p = scope.params();
    let mut wh = match view.as_str() {
        "nosummary" => " AND coalesce(r.description, '') = ''".to_string(),
        "nocover" => " AND r.cover_id IS NULL".to_string(),
        "noident" => " AND coalesce(r.isbn, '') = '' AND coalesce(r.issn, '') = '' AND coalesce(r.ean, '') = ''".to_string(),
        "proposed" => " AND p.id IS NOT NULL".to_string(),
        _ => String::new(),
    };
    let kind = req.qs("kind");
    if !kind.is_empty() {
        if !GLOBAL_TYPES.contains(&kind.as_str()) {
            stop_api!(400, "Ungültige Grundart.");
        }
        wh.push_str(" AND r.item_type = @kind");
        p.push(("kind".into(), P::from(kind)));
    }
    let q = net_trim(&req.qs("q")).to_string();
    if !q.is_empty() {
        let sc = get_search_clause("r.search_text", &q, "q");
        wh.push_str(&sc.sql);
        p = merge_params(&[&p, &sc.params]);
    }
    // Zähler der Ansichten (ohne die Ansicht selbst, aber mit Grundart und Suche), damit die Reiter stimmen
    let mut wh_counts = String::new();
    if wh.contains("r.item_type = @kind") {
        wh_counts.push_str(" AND r.item_type = @kind");
    }
    if !q.is_empty() {
        wh_counts.push_str(&get_search_clause("r.search_text", &q, "q").sql);
    }
    let c = req
        .db
        .row(
            &format!(
                "SELECT count(*) AS total, count(*) FILTER (WHERE coalesce(r.description, '') = '') AS no_summary, count(*) FILTER (WHERE r.cover_id IS NULL) AS no_cover, \
count(*) FILTER (WHERE coalesce(r.isbn, '') = '' AND coalesce(r.issn, '') = '' AND coalesce(r.ean, '') = '') AS no_ident, count(*) FILTER (WHERE p.id IS NOT NULL) AS proposed {base}{wh_counts}"
            ),
            &p,
        )
        .await?
        .unwrap_or_default();
    let limit = 50i64;
    let mut page = parse_net_int(&req.qs("page")).filter(|v| *v >= i32::MIN as i64 && *v <= i32::MAX as i64).unwrap_or(0);
    if !(0..=100000).contains(&page) {
        page = 0;
    }
    let total = match view.as_str() {
        "nosummary" => c.i("noSummary"),
        "nocover" => c.i("noCover"),
        "noident" => c.i("noIdent"),
        "proposed" => c.i("proposed"),
        _ => c.i("total"),
    };
    p.push(("limit".into(), P::from(limit as i32)));
    p.push(("offset".into(), P::from((page * limit) as i32)));
    let rows = req
        .db
        .rows(
            &format!(
                "SELECT r.id, r.item_type, r.title, r.creator, r.isbn, r.issn, r.ean, r.publisher, r.pub_year, r.cover_id, r.version, r.updated_at, \
(coalesce(r.description, '') <> '') AS has_summary, p.id AS proposal_id, \
(SELECT count(*) FROM items i WHERE i.meta_id = r.id) AS copies, (SELECT count(DISTINCT i.tenant_id) FROM items i WHERE i.meta_id = r.id) AS schools \
{base}{wh} ORDER BY lower(r.title), r.id LIMIT @limit OFFSET @offset"
            ),
            &p,
        )
        .await?;
    let records: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.i("id"), "itemType": r.s("itemType"), "title": r.s("title"), "creator": r.v("creator"), "isbn": r.v("isbn"), "issn": r.v("issn"), "ean": r.v("ean"),
                "publisher": r.v("publisher"), "pubYear": r.v("pubYear"), "coverId": r.v("coverId"), "version": r.i("version"), "updatedAt": r.v("updatedAt"),
                "hasSummary": r.b("hasSummary"), "proposalId": r.v("proposalId"), "copies": r.i("copies"), "schools": r.i("schools")
            })
        })
        .collect();
    let mut kinds = Vec::new();
    for k in crate::domain::kinds::get_item_kinds(Some(&mut req.db)).await {
        if GLOBAL_TYPES.contains(&k.s("key").as_str()) {
            kinds.push(json!({ "key": k.s("key"), "label": k.s("labelPl") }));
        }
    }
    Ok(json!({
        "view": view, "page": page, "pageSize": limit, "total": total, "records": records, "kinds": kinds,
        "counts": { "all": c.i("total"), "noSummary": c.i("noSummary"), "noCover": c.i("noCover"), "noIdent": c.i("noIdent"), "proposed": c.i("proposed") }
    })
    .into())
}

// ---------------------------------------------------------------------------
// Einzelner Satz
// ---------------------------------------------------------------------------

/// Der offene Vorschlag zu einem Satz in Kurzform (wer, wann, welche Felder)
async fn open_proposal_view(req: &mut Req, record_id: i64) -> ApiResult<Value> {
    let Some(pid) = find_open_sync_proposal(&mut req.db, record_id).await? else {
        return Ok(Value::Null);
    };
    let Some(c) = req.db.row("SELECT id, proposed_name, proposed_by, proposed_at, changes::text AS changes_json, sources FROM meta_changes WHERE id = @id", &params! {"id" => pid}).await? else {
        return Ok(Value::Null);
    };
    let fields: Vec<Value> = match serde_json::from_str::<Value>(&c.s("changesJson")) {
        Ok(Value::Object(m)) => m.keys().map(|k| json!({ "key": k, "label": field_label(k) })).collect(),
        _ => vec![],
    };
    let who = if c.s("proposedName").is_empty() { c.s("proposedBy") } else { c.s("proposedName") };
    Ok(json!({ "id": pid, "by": who, "at": c.v("proposedAt"), "fields": fields }))
}

/// Die für diese Grundart eingerichteten Quellen (Kurzform für die Oberfläche)
fn sources_for(item_type: &str) -> Vec<Value> {
    get_meta_sources()
        .iter()
        .filter(|s| source_serves_type(s, item_type))
        .map(|s| json!({ "id": src_s(s, "Id"), "label": source_short_label(s), "protocol": src_s(s, "Protocol") }))
        .collect()
}

/// Vorgabe für die Abfrage der Quellen: Kennung des Satzes, sonst sein Titel
fn default_query(row: &Obj) -> (String, String) {
    if let Some((m, q)) = identifier_query(row) {
        return (m.to_string(), q);
    }
    ("title".into(), crate::log::truncate_utf16(&row.s("title"), 200).to_string())
}

/// GET /api/meta/records/{id}
pub async fn invoke_api_meta_record_get(req: &mut Req) -> ApiResult<Reply> {
    let id = record_id_param(req)?;
    assert_sync_scope(req, id).await?;
    let row = get_editable_record(req, id, false).await?;
    let scope = get_scope_params(req, "", false);
    let u = get_record_usage(&mut req.db, id, &scope.tenant).await?;
    let schools = req.db.scalar_i64("SELECT count(DISTINCT tenant_id) FROM items WHERE meta_id = @id", &params! {"id" => id}).await?;
    let proposal = open_proposal_view(req, id).await?;
    let (mode, query) = default_query(&row);
    let direct = req.role() == "admin";
    Ok(json!({
        "record": record_view(&row), "limits": limits_view(), "usage": { "copies": u.total, "ownCopies": u.own, "schools": schools },
        "proposal": proposal, "direct": direct, "metaEnabled": meta_enabled(), "sources": if meta_enabled() { sources_for(&row.s("itemType")) } else { vec![] },
        "imagesEnabled": test_image_search_enabled(),
        "query": { "mode": mode, "query": query, "author": "" }
    })
    .into())
}

// ---------------------------------------------------------------------------
// Vorschläge der Quellen
// ---------------------------------------------------------------------------

/// Rang eines Treffers: Kennung stimmt (0), Titel gleich (1), Titel enthält/beginnt (2), sonst (3)
fn hit_rank(identifier: bool, row_title: &str, hit_title: &str) -> u8 {
    if identifier {
        return 0;
    }
    let a = super::compare::loose_key(row_title);
    let b = super::compare::loose_key(hit_title);
    if a.is_empty() || b.is_empty() {
        return 3;
    }
    if a == b {
        1
    } else if a.contains(&b) || b.contains(&a) {
        2
    } else {
        3
    }
}

/// Ein Treffer der Quelle, Feld für Feld mit dem Katalogsatz verglichen
fn hit_view(row: &Obj, hit: &Obj, own_keys: &HashSet<String>, label: &str) -> (u8, Value) {
    let identifier = merge_keys(hit).iter().any(|k| own_keys.contains(k)) && !own_keys.is_empty();
    let mut states = serde_json::Map::new();
    let mut values = serde_json::Map::new();
    let (mut fill, mut diff) = (0, 0);
    for &k in COMPARE_FIELDS {
        let (st, val) = field_state(k, &row.v(k), &hit.s(k));
        match st {
            FieldState::Fill => fill += 1,
            FieldState::Diff => diff += 1,
            _ => {}
        }
        if st != FieldState::None {
            states.insert(k.to_string(), json!(st.as_str()));
        }
        if let Some(v) = val {
            values.insert(k.to_string(), json!(v));
        }
    }
    let rank = hit_rank(identifier, &row.s("title"), &hit.s("title"));
    (
        rank,
        json!({
            "source": label, "match": if identifier { "identifier" } else { "text" }, "title": hit.s("title"), "creator": hit.v("creator"),
            "isbn": hit.v("isbn"), "issn": hit.v("issn"), "ean": hit.v("ean"), "pubYear": hit.v("pubYear"), "itemType": hit.s("itemType"),
            "states": states, "values": values, "fill": fill, "diff": diff
        }),
    )
}

/// POST /api/meta/records/{id}/suggest { source, mode?, query?, author? }: eine Quelle befragen und die Treffer mit dem Satz vergleichen
pub async fn invoke_api_meta_record_suggest(req: &mut Req) -> ApiResult<Reply> {
    let id = record_id_param(req)?;
    if !meta_enabled() {
        stop_api!(409, "Die Katalogdaten-Abfrage ist nicht aktiviert (Library.Metadata.Enabled).");
    }
    let input = req.body().await?;
    let src_id = get_in_str(&input, "source", 40, true, "Quelle")?;
    let mut mode = get_in_str(&input, "mode", 10, false, "Suchart")?;
    if !mode.is_empty() && !ps_in(&mode, &["auto", "isbn", "issn", "ean", "title", "any"]) {
        stop_api!(400, "Ungültige Suchart.");
    }
    let mut query = get_in_str(&input, "query", 200, false, "Suchbegriff")?;
    let author = get_in_str(&input, "author", 100, false, "Autor")?;
    assert_sync_scope(req, id).await?;
    let row = get_editable_record(req, id, false).await?;
    let item_type = row.s("itemType");
    let Some(src) = get_meta_source(&src_id) else {
        stop_api!(404, "Die Katalogquelle ist nicht vorhanden oder deaktiviert.");
    };
    if !source_serves_type(&src, &item_type) {
        stop_api!(409, "Diese Quelle beantwortet keine Abfragen zu dieser Grundart.");
    }
    let defaulted = query.is_empty();
    if defaulted {
        let (m, q) = default_query(&row);
        mode = m;
        query = q;
    } else if mode.is_empty() {
        mode = "auto".into();
    }
    if crate::log::len_utf16(net_trim(&query)) < 2 {
        stop_api!(400, "Bitte geben Sie mindestens zwei Zeichen ein.");
    }
    let resolved = resolve_meta_mode(&mode, &query);
    assert_meta_rate(&req.sam())?;
    let res = match search_meta_source(&src, &item_type, &resolved, &query, &author).await {
        Ok(r) => r,
        Err(e) if e.is_api() => return Err(e),
        Err(e) => stop_api!(502, limit_text(&e.to_string(), 300)),
    };
    let label = source_short_label(&src);
    let own_keys: HashSet<String> = merge_keys(&row).into_iter().collect();
    let mut hits: Vec<(u8, Value)> = res.records.iter().map(|h| hit_view(&row, h, &own_keys, &label)).collect();
    hits.sort_by_key(|(rank, _)| *rank); // stabil: die Reihenfolge der Quelle bleibt innerhalb eines Rangs
    let hits: Vec<Value> = hits.into_iter().take(HITS_PER_SOURCE).map(|(_, v)| v).collect();
    Ok(json!({ "source": src_id, "label": label, "mode": resolved, "query": query, "author": author, "defaulted": defaulted, "total": res.total, "hits": hits }).into())
}

// ---------------------------------------------------------------------------
// Speichern
// ---------------------------------------------------------------------------

/// Quellen, aus denen Angaben übernommen wurden (für Vorschlag und Protokoll): „Manuell“ zuerst, höchstens 6, je höchstens 60 Zeichen
fn clean_sources(input: &Obj) -> ApiResult<Vec<String>> {
    let mut out = vec!["Manuell".to_string()];
    match input.in_get("sources") {
        None | Some(Value::Null) => {}
        Some(Value::Array(a)) => {
            for v in a {
                if is_enumerable(&v) {
                    stop_api!(400, "Die Quellen sind ungültig.");
                }
                let s = strip_ctrl(net_trim(&ps_str(&v)));
                if s.is_empty() || out.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
                    continue;
                }
                if out.len() >= 6 {
                    break;
                }
                out.push(crate::log::truncate_utf16(&s, 60).to_string());
            }
        }
        Some(_) => stop_api!(400, "Die Quellen sind ungültig."),
    }
    Ok(out)
}

/// Neue Werte aus dem Body: nur die genannten Felder; leer = löschen. Rückgabe: Feld → Text oder Null.
/// `coverId` (Nummer eines gespeicherten Bildes) setzt oder ersetzt das Titelbild; entfernen lässt es sich hier nicht.
fn parse_fields(input: &Obj) -> ApiResult<Obj> {
    let Some(Value::Object(f)) = input.in_get("fields") else {
        stop_api!(400, "Bitte die Felder angeben, die geändert werden sollen.");
    };
    let mut out = Obj::new();
    for (k, _) in f.iter() {
        if k != COVER_FIELD && !COMPARE_FIELDS.contains(&k.as_str()) {
            stop_api!(400, format!("Das Feld '{k}' lässt sich hier nicht ändern."));
        }
    }
    for &k in COMPARE_FIELDS {
        if !f.contains_key(k) {
            continue;
        }
        let max = field_limit(k).unwrap_or(4);
        let v = get_in_str(&f, k, max, false, &field_label(k))?;
        out.insert(k.to_string(), if v.is_empty() { Value::Null } else { json!(v) });
    }
    if let Some(v) = f.get(COVER_FIELD) {
        // nur die Nummer eines Bildes (Zahl oder Ziffernfolge); Listen, Kommazahlen und „kein Bild“ sind keine Eingabe
        let img = match v {
            Value::Number(n) => n.as_i64().unwrap_or(0),
            Value::String(t) if cmatch(t, r"^[0-9]{1,10}$") => t.parse::<i64>().unwrap_or(0),
            _ => 0,
        };
        if !(1..=2147483647).contains(&img) {
            stop_api!(400, "Bitte ein Bild für das Titelbild angeben. Entfernen lässt sich ein Titelbild hier nicht.");
        }
        out.insert(COVER_FIELD.to_string(), json!(img));
    }
    if out.is_empty() {
        stop_api!(400, "Bitte die Felder angeben, die geändert werden sollen.");
    }
    if out.contains_key("title") && out["title"].is_null() {
        stop_api!(400, "Der Titel darf nicht leer sein.");
    }
    let err = get_item_field_error(&out);
    if !err.is_empty() {
        stop_api!(400, err);
    }
    Ok(out)
}

/// PUT /api/meta/records/{id} { version, fields: { feld: wert, coverId?: Bild }, sources: [..] }
pub async fn invoke_api_meta_record_save(req: &mut Req) -> ApiResult<Reply> {
    let id = record_id_param(req)?;
    let input = req.body().await?;
    let version = get_in_int(&input, "version", 1, 2147483647, 0, "Version")?;
    if version < 1 {
        stop_api!(400, "Die Version des Katalogsatzes fehlt. Bitte laden Sie den Satz neu.");
    }
    let new_values = parse_fields(&input)?;
    let sources = clean_sources(&input)?;
    assert_sync_scope(req, id).await?;
    let s = req.sess();
    let is_admin = s.role == "admin";
    let tenant = if is_admin { String::new() } else { s.tenant_id.clone().unwrap_or_default() };
    let r = tx!(req.db, {
        let mut row = get_editable_record(req, id, true).await?;
        if row.i("version") != version {
            stop_api!(409, "Der Katalogsatz wurde inzwischen geändert. Bitte laden Sie ihn neu und prüfen Sie Ihre Änderungen.", "meta_changed");
        }
        if let Some(img) = new_values.get(COVER_FIELD) {
            assert_image_exists(&mut req.db, img).await?;
        }
        // Zeile mit den neuen Werten überlagern: nur die genannten Felder können sich ändern
        let mut item = row.clone();
        for (k, v) in &new_values {
            item.insert(k.clone(), v.clone());
        }
        let mut changes: Changes = get_record_diff(&row, &item, "update");
        if changes.is_empty() {
            return Ok(json!({ "ok": true, "unchanged": true, "record": record_view(&row) }));
        }
        assert_proposal_values(&mut req.db, &changes).await?;
        if changes.contains_key("title") {
            let t = changes["title"].1.clone();
            if crate::log::len_utf16(&ps_str(&t)) > 300 {
                stop_api!(409, "'Titel' ist zu lang (maximal 300 Zeichen).");
            }
            // Zeitschriften ohne eigene Kennung unterscheiden sich nur über den Titel: er darf keinen anderen Satz treffen
            let clash = req
                .db
                .scalar(
                    "SELECT id FROM meta_records WHERE tenant_id IS NULL AND item_type = @t AND id <> @id AND ident IS NOT NULL \
AND ident = bib_meta_ident(@t::text, @isbn::text, @ean::text, @issn::text, @title::text) LIMIT 1",
                    &params! {"t" => row.s("itemType"), "id" => id, "isbn" => P::text_or_null(&row.s("isbn")), "ean" => P::text_or_null(&row.s("ean")), "issn" => P::text_or_null(&row.s("issn")), "title" => ps_str(&t)},
                )
                .await?;
            if !clash.is_null() {
                stop_api!(409, "Ein anderer gemeinsamer Katalogsatz hat bereits diese Kennung mit diesem Titel.");
            }
        }
        let fields: Vec<String> = changes.keys().cloned().collect();
        // Schulträger-Administration: sofort übernehmen; ein offener Vorschlag zu diesem Titel gilt als ersetzt
        if is_admin {
            apply_changes_as_admin_with(req, id, &row.s("title"), &changes, "manual", json!({ "sources": sources })).await?;
            let now = get_record_row(&mut req.db, id, false).await?.unwrap_or_default();
            return Ok(json!({ "ok": true, "applied": true, "direct": true, "fields": fields, "record": record_view(&now) }));
        }
        // Ein erstes Titelbild gilt sofort für alle Schulen, auch neben einem offenen Vorschlag (wie im Reiter „Titelbilder“: es geht
        // nichts verloren). Die übrigen Angaben gehen danach als Vorschlag weiter, mit der neuen Version des Satzes als Grundlage.
        let mut cover_set = false;
        if row.is_null(COVER_FIELD) {
            if let Some(cover) = changes.shift_remove(COVER_FIELD) {
                let image_id = cover.1.clone();
                let mut only = Changes::new();
                only.insert(COVER_FIELD.to_string(), cover);
                let actor = Actor::of(req);
                update_record_fields(&actor, &mut req.db, id, &only, "").await?;
                write_audit(req, "meta.cover.set", &id.to_string(), Some(json!({ "title": row.s("title"), "imageId": image_id, "via": "manual" })), &tenant).await?;
                cover_set = true;
                row = get_record_row(&mut req.db, id, true).await?.unwrap_or_default();
                if changes.is_empty() {
                    return Ok(json!({ "ok": true, "applied": true, "direct": false, "coverSet": true, "fields": fields, "record": record_view(&row) }));
                }
            }
        }
        if find_open_sync_proposal(&mut req.db, id).await?.is_some() {
            stop_api!(409, "Zu diesem Titel liegt bereits ein offener Vorschlag aus dem Metadaten-Manager vor. Bitte entscheiden Sie zuerst darüber (Seite „Änderungsvorschläge“).");
        }
        let proposed: Vec<String> = changes.keys().cloned().collect();
        // Steht das Bild nicht (mehr) im Vorschlag, nennt er auch die Bildersuche nicht als Quelle
        let sources: Vec<String> = sources.iter().filter(|x| changes.contains_key(COVER_FIELD) || x.as_str() != COVER_SOURCE).cloned().collect();
        let sub = submit_sync_proposal(req, &row, &changes, &sources, "metaedit.propose", json!({ "fields": proposed, "sources": sources })).await?;
        let now = get_record_row(&mut req.db, id, false).await?.unwrap_or_default();
        Ok(json!({ "ok": true, "applied": sub.applied, "direct": false, "proposalId": sub.id, "coverSet": cover_set, "fields": fields, "record": record_view(&now) }))
    });
    Ok(r.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranking() {
        assert_eq!(hit_rank(true, "A", "B"), 0);
        assert_eq!(hit_rank(false, "Die kleine Raupe", "Die kleine Raupe!"), 1);
        assert_eq!(hit_rank(false, "Die kleine Raupe Nimmersatt", "Die kleine Raupe"), 2);
        assert_eq!(hit_rank(false, "Die kleine Raupe", "Ganz anderes Buch"), 3);
        assert_eq!(hit_rank(false, "", "x"), 3);
    }

    #[test]
    fn sources_are_cleaned() {
        let i: Obj = serde_json::from_value(json!({ "sources": ["Deutsche Nationalbibliothek", "manuell", " ", "Open Library", "Deutsche Nationalbibliothek", "a", "b", "c", "d"] })).unwrap();
        let s = clean_sources(&i).unwrap();
        assert_eq!(s, vec!["Manuell", "Deutsche Nationalbibliothek", "Open Library", "a", "b", "c"]);
        let bad: Obj = serde_json::from_value(json!({ "sources": "x" })).unwrap();
        assert!(clean_sources(&bad).is_err());
    }

    #[test]
    fn fields_are_parsed() {
        let ok: Obj = serde_json::from_value(json!({ "fields": { "title": "  Neu  ", "creator": "", "pubYear": 1999 } })).unwrap();
        let f = parse_fields(&ok).unwrap();
        assert_eq!(f["title"], "Neu");
        assert!(f["creator"].is_null());
        assert_eq!(f["pubYear"], "1999");
        // Titelbild: allein oder zusammen mit Angaben; nur die Nummer eines Bildes
        let cover: Obj = serde_json::from_value(json!({ "fields": { "coverId": 7 } })).unwrap();
        assert_eq!(parse_fields(&cover).unwrap()["coverId"], 7);
        let both: Obj = serde_json::from_value(json!({ "fields": { "coverId": "12", "series": "Reihe" } })).unwrap();
        let f = parse_fields(&both).unwrap();
        assert_eq!((f["coverId"].clone(), f["series"].clone()), (json!(12), json!("Reihe")));
        for bad in [
            json!({ "fields": { "isbn": "9783446176454" } }),
            json!({ "fields": { "title": "" } }),
            json!({ "fields": { "pubYear": "99" } }),
            json!({ "fields": {} }),
            json!({}),
            json!({ "fields": { "coverId": null } }),
            json!({ "fields": { "coverId": 0 } }),
            json!({ "fields": { "coverId": "x" } }),
            json!({ "fields": { "coverId": [3] } }),
            json!({ "fields": { "coverId": 1.5 } }),
        ] {
            let o: Obj = serde_json::from_value(bad).unwrap();
            assert!(parse_fields(&o).is_err());
        }
    }
}
