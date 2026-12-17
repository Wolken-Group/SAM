//! Änderungsvorschläge zu gemeinsamen Katalogdaten (Api.MetaChanges.ps1)
//!
//! Wer Katalogdaten ändert, die auch Exemplare anderer Schulen verwenden, ändert den gemeinsamen Satz nicht selbst: es entsteht ein Vorschlag
//! (meta_changes). Ein Bibliotheksadmin einer ANDEREN Schule, die den Satz ebenfalls verwendet, bestätigt oder lehnt ab; die Schulträger-Administration
//! darf jeden Vorschlag entscheiden. Vorschläge aus dem Metadaten-Manager (origin = 'sync') müssen ALLE Schulen mit Exemplaren bestätigen;
//! die Schulträger-Administration kann sie aber auch ohne Zustimmung der Schulen übernehmen (`direct`) und ändert Katalogsätze im
//! Metadaten-Manager (Abgleich, Titelbilder) sofort (`apply_changes_as_admin`).

use crate::api::public::{get_scope_params, param_long};
use crate::auth::permissions::test_library_admin;
use crate::db::{write_audit, Db, Params, P};
use crate::domain::records::{assert_proposal_values, changes_from_json, changes_to_json, find_global_record_id, get_record_ident, get_record_row, update_record_fields, Actor, Changes, RECORD_FIELDS};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::meta::sync::{admin_votes_for_schools, remove_sync_result_fields};
use crate::util::*;
use serde_json::{json, Value};

/// Wer darf Vorschläge entscheiden? None = niemand; all = Schulträger; sonst die Schule des Bibliotheksadmins
struct DecideScope {
    all: bool,
    tenant: String,
}

async fn get_decide_scope(req: &mut Req) -> ApiResult<Option<DecideScope>> {
    if req.role() == "admin" {
        return Ok(Some(DecideScope { all: true, tenant: String::new() }));
    }
    if test_library_admin(req).await? {
        return Ok(Some(DecideScope { all: false, tenant: req.sess().tenant_id.unwrap_or_default() }));
    }
    Ok(None)
}

/// Bedingung für "kann ich entscheiden" (c = meta_changes)
fn get_decide_filter(scope: &Option<DecideScope>) -> (String, Params) {
    match scope {
        None => (" AND false".into(), params! {}),
        Some(s) if s.all => (String::new(), params! {}),
        Some(s) => (
            "
 AND ((c.origin = 'edit' AND c.tenant_id <> @decTenant AND EXISTS (SELECT 1 FROM items di WHERE di.meta_id = c.record_id AND di.tenant_id = @decTenant))
   OR (c.origin = 'sync' AND EXISTS (SELECT 1 FROM items di WHERE di.meta_id = c.record_id AND di.tenant_id = @decTenant AND di.status <> 'retired')
       AND NOT EXISTS (SELECT 1 FROM meta_change_votes dv WHERE dv.change_id = c.id AND dv.tenant_id = @decTenant)))
"
            .into(),
            params! {"decTenant" => s.tenant.as_str()},
        ),
    }
}

/// Get-SyncWaiting: Schulen, die einem Vorschlag aus dem Abgleich noch zustimmen müssen
async fn get_sync_waiting(db: &mut Db, change_id: i64, record_id: i64) -> ApiResult<Vec<Obj>> {
    db.rows(
        "
SELECT x.tenant_id, t.short_name AS tenant_name
FROM (SELECT DISTINCT tenant_id FROM items WHERE meta_id = @r AND status <> 'retired') x
JOIN tenants t ON t.id = x.tenant_id AND t.active
WHERE NOT EXISTS (SELECT 1 FROM meta_change_votes v WHERE v.change_id = @c AND v.tenant_id = x.tenant_id)
ORDER BY t.short_name
",
        &params! {"r" => record_id, "c" => change_id},
    )
    .await
}

/// Get-SyncVoteTenants: für welche Schulen darf die Person bei einem Vorschlag aus dem Abgleich bestätigen oder ablehnen?
async fn get_sync_vote_tenants(req: &mut Req, waiting: &[Obj]) -> ApiResult<Vec<Value>> {
    let entry = |w: &Obj| json!({ "tenantId": w.s("tenantId"), "tenantName": w.s("tenantName") });
    if req.role() == "admin" {
        if !admin_votes_for_schools() {
            return Ok(vec![]);
        }
        return Ok(waiting.iter().map(entry).collect());
    }
    if !test_library_admin(req).await? {
        return Ok(vec![]);
    }
    let own = req.sess().tenant_id.unwrap_or_default();
    Ok(waiting.iter().filter(|w| ps_eq(&w.s("tenantId"), &own)).map(entry).collect())
}

async fn test_can_withdraw(req: &mut Req, status: &str, proposed_by: &str, tenant_id: &str) -> ApiResult<bool> {
    if !ps_eq(status, "pending") {
        return Ok(false);
    }
    if req.role() == "admin" {
        return Ok(true);
    }
    if ps_eq(proposed_by, &req.sam()) {
        return Ok(true);
    }
    Ok(test_library_admin(req).await? && ps_eq(&req.sess().tenant_id.unwrap_or_default(), tenant_id))
}

fn parse_changes(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text).ok()
}

/// ConvertTo-ChangeView: Vorschlag für die Oberfläche (Felder mit Bezeichnung, vorgeschlagenem und aktuellem Wert)
async fn convert_to_change_view(req: &mut Req, row: &Obj, can_decide: bool) -> ApiResult<Value> {
    let ch = parse_changes(&row.s("changesJson")).unwrap_or_else(|| json!({}));
    let mut fields: Vec<Value> = Vec::new();
    if let Value::Object(m) = &ch {
        for (k, _, label) in RECORD_FIELDS {
            let Some(e) = m.get(*k) else {
                continue;
            };
            fields.push(json!({ "key": k, "label": label, "old": e.in_get("old").unwrap_or_default(), "new": e.in_get("new").unwrap_or_default(), "current": row.v(k) }));
        }
    }
    let stale = row.i("recordVersion") != row.i("baseVersion");
    let mut origin = row.s("origin");
    if origin.is_empty() {
        origin = "edit".into();
    }
    let mut votes: Vec<Value> = Vec::new();
    let mut vote_for: Vec<Value> = Vec::new();
    let pending = row.s("status") == "pending";
    if origin == "sync" {
        let rows = req
            .db
            .rows(
                "
SELECT t.id AS tenant_id, t.short_name AS tenant_name, v.decided_at, v.decided_by, v.decided_name, v.by_admin, v.note
FROM (SELECT DISTINCT tenant_id FROM items WHERE meta_id = @r AND status <> 'retired') x
JOIN tenants t ON t.id = x.tenant_id AND t.active
LEFT JOIN meta_change_votes v ON v.change_id = @c AND v.tenant_id = x.tenant_id
ORDER BY t.short_name
",
                &params! {"r" => row.i("recordId"), "c" => row.i("id")},
            )
            .await?;
        let mut waiting: Vec<Obj> = Vec::new();
        for v in rows {
            let approved = !v.is_null("decidedAt");
            votes.push(json!({
                "tenantId": v.s("tenantId"), "tenantName": v.s("tenantName"), "approved": approved, "by": v.v("decidedBy"), "byName": v.v("decidedName"),
                "at": v.v("decidedAt"), "byAdmin": v.b("byAdmin"), "note": v.v("note")
            }));
            if !approved {
                waiting.push(v);
            }
        }
        if can_decide && pending {
            vote_for = get_sync_vote_tenants(req, &waiting).await?;
        }
    }
    let src: Vec<String> = as_list(&row.v("sources")).iter().map(ps_str).collect();
    let mut t_name = row.s("tenantName");
    if t_name.is_empty() && row.s("tenantId").is_empty() {
        t_name = "Schulträger".into();
    }
    let mut decide = can_decide && pending;
    if origin == "sync" {
        // Die Schulträger-Administration entscheidet Vorschläge aus dem Abgleich auch ohne Zustimmung der Schulen (übernehmen oder ablehnen)
        decide = !vote_for.is_empty() || (can_decide && pending && req.role() == "admin");
    }
    let can_withdraw = test_can_withdraw(req, &row.s("status"), &row.s("proposedBy"), &row.s("tenantId")).await?;
    Ok(json!({
        "id": row.i("id"), "recordId": row.i("recordId"), "title": row.s("title"), "itemType": row.s("itemType"), "invNo": row.v("invNo"),
        "origin": origin, "sources": src, "votes": votes, "voteFor": vote_for,
        "tenantId": row.s("tenantId"), "tenantName": t_name,
        "proposedBy": row.s("proposedBy"), "proposedName": row.s("proposedName"), "proposedAt": row.v("proposedAt"),
        "status": row.s("status"), "fields": fields, "stale": stale,
        "copies": row.i("copies"), "schools": row.i("schools"),
        "decidedBy": row.v("decidedBy"), "decidedName": row.v("decidedName"), "decidedTenantName": row.v("decidedTenantName"), "decidedAt": row.v("decidedAt"), "decisionNote": row.v("decisionNote"),
        "canDecide": decide, "canWithdraw": can_withdraw
    }))
}

const SQL_CHANGE_SELECT: &str = "
SELECT c.id, c.record_id, c.tenant_id, t.short_name AS tenant_name, c.origin, c.sources, c.inv_no, c.proposed_by, c.proposed_name, c.proposed_at,
       c.changes::text AS changes_json, c.base_version, c.status, c.decided_by, c.decided_name, dt.short_name AS decided_tenant_name, c.decided_at, c.decision_note,
       r.title, r.item_type, r.version AS record_version,
       r.creator, r.isbn, r.issn, r.ean, r.publisher, r.pub_year, r.edition, r.series, r.pages, r.language, r.subjects, r.description, r.cover_id,
       (SELECT count(*) FROM items i WHERE i.meta_id = c.record_id) AS copies,
       (SELECT count(DISTINCT i.tenant_id) FROM items i WHERE i.meta_id = c.record_id) AS schools
FROM meta_changes c
JOIN meta_records r ON r.id = c.record_id
LEFT JOIN tenants t ON t.id = c.tenant_id
LEFT JOIN tenants dt ON dt.id = c.decided_tenant";

/// GET /api/meta/changes?view=review|mine
pub async fn invoke_api_meta_changes(req: &mut Req) -> ApiResult<Reply> {
    let mut view = get_query_choice(req.q("view").as_deref(), &["review", "mine"]);
    if view.is_empty() {
        view = "review".into();
    }
    let dec = get_decide_scope(req).await?;
    if view == "review" {
        if dec.is_none() {
            stop_api!(403, "Dafür fehlt Ihnen die Berechtigung.", "forbidden");
        }
        let (fsql, fp) = get_decide_filter(&dec);
        let rows = req.db.rows(&format!("{SQL_CHANGE_SELECT}\nWHERE c.status = 'pending'{fsql} ORDER BY c.proposed_at, c.id LIMIT 200"), &fp).await?;
        let mut out = Vec::new();
        for r in &rows {
            out.push(convert_to_change_view(req, r, true).await?);
        }
        return Ok(json!({ "view": "review", "changes": out }).into());
    }
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let rows = req
        .db
        .rows(
            &format!("{SQL_CHANGE_SELECT}\nWHERE (@scopeAll OR c.tenant_id = @scopeTenant) AND (c.status = 'pending' OR c.decided_at > now() - interval '60 days') ORDER BY (c.status = 'pending') DESC, coalesce(c.decided_at, c.proposed_at) DESC LIMIT 200"),
            &scope.params(),
        )
        .await?;
    let mut out = Vec::new();
    for r in &rows {
        out.push(convert_to_change_view(req, r, false).await?);
    }
    Ok(json!({ "view": "mine", "changes": out }).into())
}

/// GET /api/meta/changes/count – für Menü und Übersicht
pub async fn invoke_api_meta_changes_count(req: &mut Req) -> ApiResult<Reply> {
    Ok(get_meta_change_counts(req).await?.into())
}

pub async fn get_meta_change_counts(req: &mut Req) -> ApiResult<Value> {
    let mut review = 0;
    let dec = get_decide_scope(req).await?;
    if dec.is_some() {
        let (fsql, fp) = get_decide_filter(&dec);
        review = req.db.scalar_i64(&format!("SELECT count(*) FROM meta_changes c WHERE c.status = 'pending'{fsql}"), &fp).await?;
    }
    let scope = get_scope_params(req, "", false);
    let mine = req.db.scalar_i64("SELECT count(*) FROM meta_changes c WHERE c.status = 'pending' AND (@scopeAll OR c.tenant_id = @scopeTenant)", &scope.params()).await?;
    Ok(json!({ "review": review, "mine": mine }))
}

/// Get-ChangeForDecision: sperrt einen offenen Vorschlag samt Katalogsatz
async fn get_change_for_decision(db: &mut Db, id: i64) -> ApiResult<Obj> {
    let c = db
        .row(
            "
SELECT c.id, c.record_id, c.tenant_id, c.origin, c.inv_no, c.proposed_by, c.changes::text AS changes_json, c.base_version, c.status, r.tenant_id AS rec_tenant, r.title, r.item_type, r.version AS record_version
FROM meta_changes c JOIN meta_records r ON r.id = c.record_id
WHERE c.id = @id FOR UPDATE OF c, r
",
            &params! {"id" => id},
        )
        .await?;
    let Some(c) = c else {
        stop_api!(404, "Änderungsvorschlag nicht gefunden.");
    };
    if c.s("status") != "pending" {
        stop_api!(409, "Dieser Vorschlag wurde bereits bearbeitet oder zurückgezogen.");
    }
    Ok(c)
}

async fn assert_can_decide(req: &mut Req, c: &Obj) -> ApiResult<()> {
    if c.s("origin") == "sync" {
        stop_api!(409, "Vorschläge aus dem Metadaten-Abgleich bestätigt jede beteiligte Schule einzeln.");
    }
    let Some(dec) = get_decide_scope(req).await? else {
        stop_api!(403, "Dafür fehlt Ihnen die Berechtigung.", "forbidden");
    };
    if dec.all {
        return Ok(());
    }
    if ps_eq(&dec.tenant, &c.s("tenantId")) {
        stop_api!(403, "Änderungen der eigenen Schule bestätigt eine andere Schule.", "forbidden");
    }
    let has = req.db.scalar("SELECT 1 FROM items WHERE meta_id = @r AND tenant_id = @t LIMIT 1", &params! {"r" => c.i("recordId"), "t" => dec.tenant.as_str()}).await?;
    if has.is_null() {
        stop_api!(403, "Nur Bibliotheksadmins einer Schule, die dieses Medium ebenfalls besitzt, dürfen diese Änderung entscheiden.", "forbidden");
    }
    Ok(())
}

async fn set_change_decision(req: &mut Req, id: i64, status: &str, note: &str) -> ApiResult<()> {
    let s = req.sess();
    let tenant = if s.role == "admin" { s.acting_tenant.clone().unwrap_or_default() } else { s.tenant_id.clone().unwrap_or_default() };
    req.db
        .exec(
            "UPDATE meta_changes SET status = @st, decided_by = @by, decided_name = @name::text, decided_tenant = @t::text, decided_at = now(), decision_note = @note::text WHERE id = @id",
            &params! {"id" => id, "st" => status, "by" => s.sam.as_str(), "name" => null_if_empty(&s.name), "t" => null_if_empty(&tenant), "note" => null_if_empty(note)},
        )
        .await?;
    Ok(())
}

fn changes_of(c: &Obj) -> Changes {
    changes_from_json(&parse_changes(&c.s("changesJson")).unwrap_or(Value::Null))
}

/// POST /api/meta/changes/<id>/approve
pub async fn invoke_api_meta_change_approve(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let input = req.body().await?;
    let note = get_in_str(&input, "note", 500, false, "Anmerkung")?;
    let req_tenant = get_in_str(&input, "tenant", 40, false, "Schule")?;
    let direct = get_in_bool(&input, "direct");
    let r = tx!(req.db, {
        let c = get_change_for_decision(&mut req.db, id).await?;
        if c.s("origin") == "sync" {
            if direct {
                return apply_sync_proposal_directly(req, &c, &note).await;
            }
            return add_sync_vote(req, &c, &req_tenant, &note).await;
        }
        assert_can_decide(req, &c).await?;
        if !c.is_null("recTenant") {
            stop_api!(409, "Der Katalogsatz gehört inzwischen nur noch einer Schule; der Vorschlag ist hinfällig.");
        }
        let ch = changes_of(&c);
        assert_proposal_values(&mut req.db, &ch).await?;
        // Die geänderten Kennungen dürfen keinen anderen gemeinsamen Satz treffen
        let cur = get_record_row(&mut req.db, c.i("recordId"), false).await?.unwrap_or_default();
        let mut merged = Obj::new();
        merged.insert("itemType".into(), json!(cur.s("itemType")));
        for (k, _, _) in RECORD_FIELDS {
            merged.insert(k.to_string(), cur.v(k));
        }
        for (k, (_, new)) in &ch {
            merged.insert(k.clone(), new.clone());
        }
        let ident = get_record_ident(&mut req.db, &merged).await?;
        if let Some(ident) = &ident {
            if *ident != cur.s("ident") {
                if let Some(other) = find_global_record_id(&mut req.db, &cur.s("itemType"), ident).await? {
                    if other != cur.i("id") {
                        stop_api!(409, "Mit den geänderten Kennungen gibt es bereits einen anderen Katalogsatz. Bitte lehnen Sie den Vorschlag ab; das Exemplar kann dem vorhandenen Satz zugeordnet werden.");
                    }
                }
            }
        }
        let actor = Actor::of(req);
        update_record_fields(&actor, &mut req.db, c.i("recordId"), &ch, &c.s("proposedBy")).await?;
        set_change_decision(req, id, "approved", &note).await?;
        let keys: Vec<&String> = ch.keys().collect();
        write_audit(req, "meta.approve", &c.s("recordId"), Some(json!({ "proposal": id, "title": c.s("title"), "from": c.s("tenantId"), "fields": keys })), &c.s("tenantId")).await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r.into())
}

/// POST /api/meta/changes/<id>/reject
pub async fn invoke_api_meta_change_reject(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let input = req.body().await?;
    let note = get_in_str(&input, "note", 500, false, "Begründung")?;
    let r = tx!(req.db, {
        let c = get_change_for_decision(&mut req.db, id).await?;
        let sync = c.s("origin") == "sync";
        if sync {
            let w = get_sync_waiting(&mut req.db, id, c.i("recordId")).await?;
            let may = get_sync_vote_tenants(req, &w).await?;
            // Die Schulträger-Administration darf einen Vorschlag aus dem Abgleich immer ablehnen
            if may.is_empty() && req.role() != "admin" {
                stop_api!(403, "Dafür fehlt Ihnen die Berechtigung: Ablehnen dürfen die Bibliotheksadmins einer beteiligten Schule, die noch nicht entschieden hat.", "forbidden");
            }
        } else {
            assert_can_decide(req, &c).await?;
        }
        set_change_decision(req, id, "rejected", &note).await?;
        if sync {
            // Das Abgleichsergebnis gilt als verworfen, bis die Quellen etwas anderes liefern (sonst käme derselbe Vorschlag sofort wieder)
            req.db
                .exec(
                    "UPDATE meta_sync_results SET dismissed_at = now(), dismissed_by = @by, dismissed_sig = sig WHERE record_id = @r AND status = 'diff' AND dismissed_at IS NULL",
                    &params! {"r" => c.i("recordId"), "by" => req.sam()},
                )
                .await?;
        }
        write_audit(req, "meta.reject", &c.s("recordId"), Some(json!({ "proposal": id, "title": c.s("title"), "from": c.s("tenantId") })), &c.s("tenantId")).await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r.into())
}

/// POST /api/meta/changes/<id>/withdraw – der Vorschlagende (oder Bibliotheksadmin seiner Schule) zieht den Vorschlag zurück
pub async fn invoke_api_meta_change_withdraw(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let r = tx!(req.db, {
        let c = get_change_for_decision(&mut req.db, id).await?;
        if !test_can_withdraw(req, "pending", &c.s("proposedBy"), &c.s("tenantId")).await? {
            stop_api!(403, "Diesen Vorschlag dürfen nur die Person, die ihn gemacht hat, oder die Bibliotheksadmins ihrer Schule zurückziehen.", "forbidden");
        }
        set_change_decision(req, id, "withdrawn", "").await?;
        write_audit(req, "meta.withdraw", &c.s("recordId"), Some(json!({ "proposal": id, "title": c.s("title") })), &c.s("tenantId")).await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r.into())
}

// ---------------------------------------------------------------------------
// Vorschläge aus dem Abgleich: Bestätigung durch alle beteiligten Schulen
// ---------------------------------------------------------------------------

/// Übernimmt einen offenen Vorschlag aus dem Abgleich sofort, ohne die Zustimmung der Schulen (nur Schulträger-Administration).
/// Schon abgegebene Bestätigungen bleiben als Verlauf stehen; der Vorschlag gilt als bestätigt.
async fn apply_sync_proposal_directly(req: &mut Req, c: &Obj, note: &str) -> ApiResult<Value> {
    if req.role() != "admin" {
        stop_api!(403, "Ohne Zustimmung der Schulen übernehmen darf nur die Schulträger-Administration.", "forbidden");
    }
    if !c.is_null("recTenant") {
        stop_api!(409, "Der Katalogsatz gehört inzwischen nur noch einer Schule; der Vorschlag ist hinfällig.");
    }
    let id = c.i("id");
    let ch = changes_of(c);
    assert_proposal_values(&mut req.db, &ch).await?;
    let actor = Actor::of(req);
    update_record_fields(&actor, &mut req.db, c.i("recordId"), &ch, &c.s("proposedBy")).await?;
    let note = if note.is_empty() { "Vom Schulträger ohne Zustimmung der Schulen übernommen." } else { note };
    set_change_decision(req, id, "approved", note).await?;
    let keys: Vec<String> = ch.keys().cloned().collect();
    remove_sync_result_fields(&mut req.db, c.i("recordId"), &keys).await?;
    write_audit(req, "meta.approve", &c.s("recordId"), Some(json!({ "proposal": id, "title": c.s("title"), "origin": "sync", "fields": keys, "direct": true })), &c.s("tenantId")).await?;
    Ok(json!({ "ok": true, "applied": true, "direct": true, "waiting": 0 }))
}

/// Die Schulträger-Administration ändert einen gemeinsamen Katalogsatz im Metadaten-Manager (Abgleich, Titelbilder) sofort, ohne dass
/// die Schulen zustimmen müssen. Ein offener Vorschlag aus dem Abgleich zu diesem Titel wird als ersetzt abgeschlossen (die nicht
/// übernommenen Felder bleiben im Abgleichsergebnis und lassen sich später übernehmen).
pub async fn apply_changes_as_admin(req: &mut Req, record_id: i64, title: &str, ch: &Changes, via: &str) -> ApiResult<()> {
    apply_changes_as_admin_with(req, record_id, title, ch, via, Value::Null).await
}

/// Wie `apply_changes_as_admin`; `extra` (ein JSON-Objekt, z. B. die genutzten Quellen) ergänzt den Protokolleintrag.
pub async fn apply_changes_as_admin_with(req: &mut Req, record_id: i64, title: &str, ch: &Changes, via: &str, extra: Value) -> ApiResult<()> {
    let actor = Actor::of(req);
    req.db
        .exec(
            "UPDATE meta_changes SET status = 'superseded', decided_by = @by, decided_name = @name::text, decided_at = now(), decision_note = 'Der Schulträger hat den Katalogsatz direkt geändert.' WHERE record_id = @r AND origin = 'sync' AND status = 'pending'",
            &params! {"r" => record_id, "by" => actor.sam.as_str(), "name" => null_if_empty(&actor.name)},
        )
        .await?;
    update_record_fields(&actor, &mut req.db, record_id, ch, "").await?;
    let keys: Vec<String> = ch.keys().cloned().collect();
    remove_sync_result_fields(&mut req.db, record_id, &keys).await?;
    let mut detail = json!({ "title": title, "fields": keys, "direct": true, "via": via });
    if let (Value::Object(d), Value::Object(e)) = (&mut detail, extra) {
        d.extend(e);
    }
    write_audit(req, "meta.update", &record_id.to_string(), Some(detail), "").await?;
    Ok(())
}

/// Der offene Vorschlag aus dem Metadaten-Manager zu einem Katalogsatz (höchstens einer je Satz), falls vorhanden
pub async fn find_open_sync_proposal(db: &mut Db, record_id: i64) -> ApiResult<Option<i64>> {
    let v = db.scalar("SELECT c.id FROM meta_changes c WHERE c.record_id = @id AND c.origin = 'sync' AND c.status = 'pending' LIMIT 1", &params! {"id" => record_id}).await?;
    Ok(if v.is_null() { None } else { Some(v.as_i64()) })
}

/// Ergebnis von `submit_sync_proposal`
pub struct SubmittedProposal {
    pub id: i64,
    /// alle Schulen haben bereits bestätigt (z. B. nur die eigene Schule beteiligt): die Änderung ist übernommen
    pub applied: bool,
}

/// Reicht eine Bibliotheksadmin-Änderung am gemeinsamen Katalogsatz als Vorschlag ein (origin = 'sync'), den alle Schulen mit Exemplaren
/// bestätigen müssen. Die vorschlagende Schule bestätigt mit dem Vorschlag selbst. Gemeinsame Grundlage für Abgleich, Titelbild und
/// händische Bearbeitung; der Aufrufer prüft vorher Rechte, offenen Vorschlag und Werte (in der Transaktion, in der er den Satz sperrt).
/// `audit` ist der Name des Protokolleintrags, `detail` ergänzt ihn um Angaben des Aufrufers.
pub async fn submit_sync_proposal(req: &mut Req, row: &Obj, changes: &Changes, sources: &[String], audit: &str, detail: Value) -> ApiResult<SubmittedProposal> {
    let s = req.sess();
    let tenant = if s.role != "admin" { s.tenant_id.clone().unwrap_or_default() } else { String::new() };
    let record_id = row.i("id");
    let text = crate::http::response::json_text(&changes_to_json(changes));
    let id = req
        .db
        .scalar_i64(
            "
INSERT INTO meta_changes (record_id, tenant_id, inv_no, proposed_by, proposed_name, changes, base_version, origin, sources)
VALUES (@r, @t::text, NULL, @by, @name::text, @ch::jsonb, @v, 'sync', @src::text[])
RETURNING id
",
            &params! {"r" => record_id, "t" => P::text_or_null(&tenant), "by" => s.sam.clone(), "name" => P::text_or_null(&s.name), "ch" => text, "v" => row.i("version") as i32, "src" => sources.to_vec()},
        )
        .await?;
    let mut d = match detail {
        Value::Object(m) => m,
        _ => Obj::new(),
    };
    d.insert("proposal".into(), json!(id));
    d.insert("title".into(), json!(row.s("title")));
    write_audit(req, audit, &record_id.to_string(), Some(Value::Object(d)), &tenant).await?;
    // Die vorschlagende Schule hat mit dem Vorschlag bestätigt; sind keine anderen Schulen beteiligt, gilt die Änderung sofort
    if !tenant.is_empty() {
        let has = req.db.scalar("SELECT 1 FROM items WHERE meta_id = @r AND tenant_id = @t LIMIT 1", &params! {"r" => record_id, "t" => tenant.clone()}).await?;
        if !has.is_null() {
            req.db
                .exec(
                    "INSERT INTO meta_change_votes (change_id, tenant_id, decided_by, decided_name, note, by_admin) VALUES (@c, @t, @by, @name::text, 'Vorschlagende Schule', false) ON CONFLICT DO NOTHING",
                    &params! {"c" => id, "t" => tenant.clone(), "by" => s.sam.clone(), "name" => P::text_or_null(&s.name)},
                )
                .await?;
        }
    }
    let applied = complete_sync_proposal_if_approved(req, id, "").await?;
    Ok(SubmittedProposal { id, applied })
}

/// Add-SyncVote: gibt eine Stimme ab (in der Transaktion) und übernimmt die Änderung, sobald keine Schule mehr aussteht.
/// `requested`: Schule, für die die Schulträger-Administration bestätigt (sonst die eigene Schule der Bibliotheksadmin-Person)
async fn add_sync_vote(req: &mut Req, c: &Obj, requested: &str, note: &str) -> ApiResult<Value> {
    if !c.is_null("recTenant") {
        stop_api!(409, "Der Katalogsatz gehört inzwischen nur noch einer Schule; der Vorschlag ist hinfällig.");
    }
    let id = c.i("id");
    let waiting = get_sync_waiting(&mut req.db, id, c.i("recordId")).await?;
    let may = get_sync_vote_tenants(req, &waiting).await?;
    let is_admin = req.role() == "admin";
    if may.is_empty() {
        if is_admin && !admin_votes_for_schools() {
            stop_api!(403, "Die Bestätigung für eine Schule geben deren Bibliotheksadmins ab (Library.Metadata.Sync.AdminVotesForSchools ist ausgeschaltet).", "forbidden");
        }
        stop_api!(403, "Dafür fehlt Ihnen die Berechtigung: Bestätigen dürfen die Bibliotheksadmins einer beteiligten Schule, die noch nicht bestätigt hat.", "forbidden");
    }
    let tenant = if is_admin {
        if !requested.is_empty() {
            let hit = may.iter().map(|t| ps_str(&t["tenantId"])).find(|t| t == requested);
            match hit {
                Some(t) => t,
                None => stop_api!(409, "Diese Schule hat schon bestätigt oder hat keine Exemplare dieses Titels."),
            }
        } else if may.len() == 1 {
            ps_str(&may[0]["tenantId"])
        } else {
            stop_api!(400, "Bitte wählen Sie die Schule, für die Sie bestätigen.");
        }
    } else {
        ps_str(&may[0]["tenantId"])
    };
    let s = req.sess();
    req.db
        .exec(
            "INSERT INTO meta_change_votes (change_id, tenant_id, decided_by, decided_name, note, by_admin) VALUES (@c, @t, @by, @name::text, @note::text, @adm)",
            &params! {"c" => id, "t" => tenant.as_str(), "by" => s.sam.as_str(), "name" => null_if_empty(&s.name), "note" => null_if_empty(note), "adm" => is_admin},
        )
        .await?;
    write_audit(req, "meta.sync.vote", &c.s("recordId"), Some(json!({ "proposal": id, "title": c.s("title"), "school": tenant, "byAdmin": is_admin })), &tenant).await?;
    let applied = complete_sync_proposal_if_approved(req, id, &tenant).await?;
    let mut left = 0;
    if !applied {
        left = get_sync_waiting(&mut req.db, id, c.i("recordId")).await?.len();
    }
    Ok(json!({ "ok": true, "applied": applied, "waiting": left }))
}

/// Complete-SyncProposalIfApproved: übernimmt einen Vorschlag aus dem Abgleich, wenn alle beteiligten Schulen bestätigt haben
pub async fn complete_sync_proposal_if_approved(req: &mut Req, change_id: i64, last_tenant: &str) -> ApiResult<bool> {
    let c = req
        .db
        .row(
            "
SELECT c.id, c.record_id, c.tenant_id, c.proposed_by, c.changes::text AS changes_json, c.status, r.tenant_id AS rec_tenant, r.title
FROM meta_changes c JOIN meta_records r ON r.id = c.record_id
WHERE c.id = @id FOR UPDATE OF c, r
",
            &params! {"id" => change_id},
        )
        .await?;
    let Some(c) = c.filter(|c| c.s("status") == "pending") else {
        return Ok(false);
    };
    let waiting = get_sync_waiting(&mut req.db, change_id, c.i("recordId")).await?;
    if !waiting.is_empty() || !c.is_null("recTenant") {
        return Ok(false);
    }
    let ch = changes_of(&c);
    assert_proposal_values(&mut req.db, &ch).await?;
    let actor = Actor::of(req);
    update_record_fields(&actor, &mut req.db, c.i("recordId"), &ch, &c.s("proposedBy")).await?;
    req.db
        .exec(
            "UPDATE meta_changes SET status = 'approved', decided_by = @by, decided_name = @name::text, decided_tenant = @t::text, decided_at = now(), decision_note = 'Alle beteiligten Schulen haben bestätigt.' WHERE id = @id",
            &params! {"id" => change_id, "by" => actor.sam.as_str(), "name" => null_if_empty(&actor.name), "t" => null_if_empty(last_tenant)},
        )
        .await?;
    let keys: Vec<String> = ch.keys().cloned().collect();
    remove_sync_result_fields(&mut req.db, c.i("recordId"), &keys).await?;
    write_audit(req, "meta.approve", &c.s("recordId"), Some(json!({ "proposal": change_id, "title": c.s("title"), "origin": "sync", "fields": keys })), &c.s("tenantId")).await?;
    Ok(true)
}
