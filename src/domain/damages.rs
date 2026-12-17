//! Schadenmatrix (Damages.ps1): Schadenarten je Schule und Grundart, Schäden am Exemplar.
//! Ein Schaden, der das Medium unbrauchbar macht ("blocks_use"), setzt den Status auf "defekt". Behobene Schäden bleiben als Verlauf erhalten.

use crate::api::public::{assert_tenant_access, get_scope_params, param_long};
use crate::auth::permissions::{get_perm_tenant, test_library_admin};
use crate::db::{write_audit, Db};
use crate::domain::kinds::{get_item_kinds, get_kind_keys};
use crate::domain::records::Actor;
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::util::*;
use serde_json::json;

/// Vorschläge, die die Bibliotheksadmins mit einem Klick übernehmen können
const DAMAGE_DEFAULTS: &[(&str, &[&str], bool)] = &[
    ("Einband beschädigt", &["book", "magazine"], false),
    ("Seiten lose oder herausgerissen", &["book", "magazine"], true),
    ("Seiten fehlen", &["book", "magazine"], true),
    ("Eintragungen, Markierungen oder Schmierereien", &["book", "magazine"], false),
    ("Wasserschaden oder Feuchtigkeit", &["book", "magazine", "cd"], false),
    ("Schimmel oder starker Geruch", &["book", "magazine", "cd"], true),
    ("Hülle gebrochen", &["cd"], false),
    ("Booklet fehlt", &["cd"], false),
    ("Disc zerkratzt", &["cd"], true),
    ("Disc fehlt", &["cd"], true),
    ("Display gesprungen", &["tablet"], true),
    ("Touchscreen reagiert nicht", &["tablet"], true),
    ("Schutzhülle fehlt oder beschädigt", &["tablet"], false),
    ("Akku defekt", &["tablet", "equipment"], true),
    ("Ladekabel oder Netzteil fehlt", &["tablet", "equipment"], false),
    ("Gehäuse beschädigt", &["tablet", "equipment"], false),
    ("Zubehör fehlt", &["equipment"], false),
    ("Funktionsstörung", &["equipment"], true),
    ("Verschmutzt", &["book", "magazine", "cd", "tablet", "equipment"], false),
];

// ---------------------------------------------------------------------------
// Hilfen
// ---------------------------------------------------------------------------

/// Get-DamageIdList: IDs aus dem Body (Zahlen oder Zahlen als Text), doppelte entfallen
pub fn get_damage_id_list(input: &Obj, key: &str, max: usize) -> ApiResult<Vec<i64>> {
    let raw = oget(input, key);
    if raw.is_null() {
        return Ok(vec![]);
    }
    let Some(list) = as_enumerable(&raw) else {
        stop_api!(400, "Ungültige Liste der Schadenarten.");
    };
    let mut out: Vec<i64> = Vec::new();
    for x in &list {
        match try_parse_long(x) {
            Some(n) if n >= 1 => {
                if !out.contains(&n) {
                    out.push(n);
                }
            }
            _ => stop_api!(400, "Ungültige Schadenart."),
        }
    }
    if out.len() > max {
        stop_api!(400, format!("Es können höchstens {max} Schäden gleichzeitig gewählt werden."));
    }
    Ok(out)
}

#[derive(Default)]
struct DamageTypeInput {
    label: Option<String>,
    item_types: Option<Vec<String>>,
    blocks_use: Option<bool>,
    active: Option<bool>,
}

impl DamageTypeInput {
    fn keys(&self) -> Vec<&'static str> {
        let mut k = vec![];
        if self.label.is_some() {
            k.push("label");
        }
        if self.item_types.is_some() {
            k.push("itemTypes");
        }
        if self.blocks_use.is_some() {
            k.push("blocksUse");
        }
        if self.active.is_some() {
            k.push("active");
        }
        k
    }
}

async fn read_damage_type_input(input: &Obj, partial: bool) -> ApiResult<DamageTypeInput> {
    let mut d = DamageTypeInput::default();
    if !partial || has_key(input, "label") {
        let l = get_in_str(input, "label", 80, true, "Bezeichnung des Schadens")?;
        d.label = Some(net_trim(&rx(r"\s+").replace_all(&l, " ")).to_string());
    }
    if !partial || has_key(input, "itemTypes") {
        let mut types: Vec<String> = Vec::new();
        let kind_keys = get_kind_keys(None).await;
        let raw = oget(input, "itemTypes");
        if let Some(list) = as_enumerable(&raw) {
            for t in &list {
                let s = ps_str(t);
                if !ps_in(&s, &kind_keys) {
                    stop_api!(400, "Ungültige Grundart.");
                }
                if !types.contains(&s) {
                    types.push(s);
                }
            }
        }
        if types.is_empty() {
            stop_api!(400, "Bitte wählen Sie mindestens eine Grundart, für die der Schaden gilt.");
        }
        d.item_types = Some(types);
    }
    if !partial || has_key(input, "blocksUse") {
        d.blocks_use = Some(get_in_bool(input, "blocksUse"));
    }
    if partial && has_key(input, "active") {
        d.active = Some(get_in_bool(input, "active"));
    }
    Ok(d)
}

/// Resolve-DamageSelection: gewählte Schadenarten gegen Schule und Grundart prüfen
pub async fn resolve_damage_selection(db: &mut Db, tenant: &str, item_type: &str, ids: &[i64], keep_ids: &[i64]) -> ApiResult<Vec<Obj>> {
    let mut rows = Vec::new();
    if ids.is_empty() {
        return Ok(rows);
    }
    let found = db
        .rows("SELECT id, label, blocks_use, active, item_types FROM damage_types WHERE tenant_id = @t AND id = ANY(@ids)", &params! {"t" => tenant, "ids" => ids.to_vec()})
        .await?;
    for id in ids {
        let Some(r) = found.iter().find(|f| f.i("id") == *id) else {
            stop_api!(400, "Eine gewählte Schadenart gibt es nicht (mehr). Bitte laden Sie die Seite neu.");
        };
        if !keep_ids.contains(id) {
            if !r.b("active") {
                stop_api!(400, format!("Die Schadenart {} steht nicht mehr zur Auswahl.", r.s("label")));
            }
            let types: Vec<String> = as_list(&r.v("itemTypes")).iter().map(ps_str).collect();
            if !ps_in(item_type, &types) {
                stop_api!(400, format!("Die Schadenart {} gilt nicht für diese Grundart.", r.s("label")));
            }
        }
        rows.push(r.clone());
    }
    Ok(rows)
}

/// Add-DamageRows: trägt Schäden ein (ohne offene doppelt anzulegen); liefert die Bezeichnungen der neuen Einträge
pub async fn add_damage_rows(actor: &Actor, db: &mut Db, inv: &str, rows: &[Obj], source: &str) -> ApiResult<Vec<String>> {
    let mut added = Vec::new();
    for r in rows {
        let n = db
            .exec(
                "
INSERT INTO item_damages (inv_no, damage_type_id, label, blocks_use, source, reported_by)
VALUES (@inv, @type, @label, @blocks, @src, @by)
ON CONFLICT (inv_no, damage_type_id) WHERE resolved_at IS NULL AND damage_type_id IS NOT NULL DO NOTHING
",
                &params! {"inv" => inv, "type" => r.i("id"), "label" => r.s("label"), "blocks" => r.b("blocksUse"), "src" => source, "by" => actor.sam.as_str()},
            )
            .await?;
        if n > 0 {
            added.push(r.s("label"));
        }
    }
    Ok(added)
}

pub struct DamageSetResult {
    pub added: Vec<String>,
    pub resolved: Vec<String>,
    pub blocking: bool,
}

/// Set-ItemDamages: Schäden eines Exemplars auf genau die Auswahl setzen (abgewählte gelten als behoben)
#[allow(clippy::too_many_arguments)]
pub async fn set_item_damages(actor: &Actor, db: &mut Db, inv: &str, tenant: &str, item_type: &str, ids: &[i64], source: &str) -> ApiResult<DamageSetResult> {
    let open = db.rows("SELECT id, damage_type_id, label FROM item_damages WHERE inv_no = @inv AND resolved_at IS NULL", &params! {"inv" => inv}).await?;
    let open_type_ids: Vec<i64> = open.iter().filter(|o| !o.is_null("damageTypeId")).map(|o| o.i("damageTypeId")).collect();
    let mut want: Vec<i64> = Vec::new();
    for i in ids {
        if !want.contains(i) {
            want.push(*i);
        }
    }
    let sel = resolve_damage_selection(db, tenant, item_type, &want, &open_type_ids).await?;
    let fresh: Vec<Obj> = sel.into_iter().filter(|s| !open_type_ids.contains(&s.i("id"))).collect();
    let added = add_damage_rows(actor, db, inv, &fresh, source).await?;
    let mut resolved = Vec::new();
    for o in &open {
        if !o.is_null("damageTypeId") && !want.contains(&o.i("damageTypeId")) {
            db.exec("UPDATE item_damages SET resolved_at = now(), resolved_by = @by WHERE id = @id AND resolved_at IS NULL", &params! {"id" => o.i("id"), "by" => actor.sam.as_str()}).await?;
            resolved.push(o.s("label"));
        }
    }
    let blocking = db.scalar_bool("SELECT EXISTS (SELECT 1 FROM item_damages WHERE inv_no = @inv AND resolved_at IS NULL AND blocks_use)", &params! {"inv" => inv}).await?;
    Ok(DamageSetResult { added, resolved, blocking })
}

/// Update-StatusForDamage: unbrauchbar machender Schaden setzt ein aktives, nicht ausgeliehenes Medium auf "defekt"
pub async fn update_status_for_damage(req: &mut Req, inv: &str) -> ApiResult<(bool, i64)> {
    let st = req.db.scalar_str("SELECT status FROM items WHERE inv_no = @inv", &params! {"inv" => inv}).await?;
    if st != "active" {
        return Ok((false, 0));
    }
    let loaned = req.db.scalar("SELECT 1 FROM loans WHERE inv_no = @inv AND return_date IS NULL", &params! {"inv" => inv}).await?;
    if !loaned.is_null() {
        return Ok((false, 0));
    }
    let by = req.sam();
    req.db.exec("UPDATE items SET status = 'defect', updated_at = now(), updated_by = @by WHERE inv_no = @inv", &params! {"inv" => inv, "by" => by.as_str()}).await?;
    req.db.exec("UPDATE reservations SET status = 'cancelled', closed_at = now() WHERE inv_no = @inv AND status = 'open'", &params! {"inv" => inv}).await?;
    let reason = format!("Medium nicht verfügbar (Status: {})", crate::api::staff::get_status_label("defect"));
    let n = crate::api::booking::stop_future_bookings_req(req, inv, &reason, &by).await?;
    Ok((true, n))
}

// ---------------------------------------------------------------------------
// API: Schadenarten (die Matrix)
// ---------------------------------------------------------------------------

async fn get_damage_type_rows(db: &mut Db, tenant: &str, item_type: &str, include_inactive: bool) -> ApiResult<Vec<Obj>> {
    db.rows(
        "
SELECT d.id, d.label, d.item_types, d.blocks_use, d.active,
       (SELECT count(DISTINCT x.inv_no) FROM item_damages x WHERE x.damage_type_id = d.id AND x.resolved_at IS NULL) AS open_count
FROM damage_types d
WHERE d.tenant_id = @tenant AND (@all OR d.active) AND (@type = '' OR @type = ANY(d.item_types))
ORDER BY lower(d.label), d.id
LIMIT 500
",
        &params! {"tenant" => tenant, "all" => include_inactive, "type" => item_type},
    )
    .await
}

pub async fn invoke_api_damage_types(req: &mut Req) -> ApiResult<Reply> {
    let scope = get_scope_params(req, &req.qs("tenant"), false);
    let keys = get_kind_keys(Some(&mut req.db)).await;
    let keys_ref: Vec<&str> = keys.iter().map(|s| s.as_str()).collect();
    let t = get_query_choice(req.q("type").as_deref(), &keys_ref);
    if scope.all {
        return Ok(json!({ "types": [], "needsTenant": true }).into());
    }
    let all = req.qs("all") == "1" && test_library_admin(req).await?;
    let rows = get_damage_type_rows(&mut req.db, &scope.tenant, &t, all).await?;
    Ok(json!({ "types": rows, "needsTenant": false, "tenantId": scope.tenant }).into())
}

pub async fn invoke_api_damage_type_create(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let tenant = get_perm_tenant(req).await?;
    let d = read_damage_type_input(&input, false).await?;
    let label = d.label.clone().unwrap_or_default();
    let types = d.item_types.clone().unwrap_or_default();
    let blocks = d.blocks_use.unwrap_or(false);
    let dup = req.db.scalar("SELECT 1 FROM damage_types WHERE tenant_id = @t AND lower(label) = lower(@l)", &params! {"t" => tenant.as_str(), "l" => label.as_str()}).await?;
    if !dup.is_null() {
        stop_api!(409, "Diese Schadenart gibt es schon.");
    }
    let sam = req.sam();
    let id = req
        .db
        .scalar_i64(
            "INSERT INTO damage_types (tenant_id, label, item_types, blocks_use, created_by, updated_by) VALUES (@t, @l, @types::text[], @b, @by, @by) RETURNING id",
            &params! {"t" => tenant.as_str(), "l" => label.as_str(), "types" => types.clone(), "b" => blocks, "by" => sam},
        )
        .await?;
    write_audit(req, "damagetype.create", &label, Some(json!({ "id": id, "types": types, "blocksUse": blocks })), &tenant).await?;
    Ok(json!({ "ok": true, "id": id }).into())
}

/// Assert-LibAdminTenant
fn assert_lib_admin_tenant(req: &Req, tenant_id: &str) -> ApiResult<()> {
    let s = req.sess();
    if s.role == "admin" {
        return Ok(());
    }
    if !ps_eq(&s.tenant_id.unwrap_or_default(), tenant_id) {
        stop_api!(403, "Diese Schadenart gehört zu einer anderen Schule.");
    }
    Ok(())
}

pub async fn invoke_api_damage_type_update(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let input = req.body().await?;
    let d = read_damage_type_input(&input, true).await?;
    let types_param = d.item_types.clone().unwrap_or_default();
    let sam = req.sam();
    let r = tx!(req.db, {
        let Some(cur) = req.db.row("SELECT id, tenant_id, label FROM damage_types WHERE id = @id FOR UPDATE", &params! {"id" => id}).await? else {
            stop_api!(404, "Schadenart nicht gefunden.");
        };
        assert_lib_admin_tenant(req, &cur.s("tenantId"))?;
        if let Some(l) = &d.label {
            let dup = req.db.scalar("SELECT 1 FROM damage_types WHERE tenant_id = @t AND lower(label) = lower(@l) AND id <> @id", &params! {"t" => cur.s("tenantId"), "l" => l.as_str(), "id" => id}).await?;
            if !dup.is_null() {
                stop_api!(409, "Diese Schadenart gibt es schon.");
            }
        }
        req.db
            .exec(
                "
UPDATE damage_types SET label = CASE WHEN @hasl THEN @l ELSE label END,
    item_types = CASE WHEN @hast THEN @types::text[] ELSE item_types END,
    blocks_use = CASE WHEN @hasb THEN @b ELSE blocks_use END,
    active = CASE WHEN @hasa THEN @a ELSE active END,
    updated_at = now(), updated_by = @by
WHERE id = @id
",
                &params! {
                    "id" => id, "by" => sam.as_str(),
                    "hasl" => d.label.is_some(), "l" => d.label.clone().unwrap_or_default(),
                    "hast" => d.item_types.is_some(), "types" => types_param.clone(),
                    "hasb" => d.blocks_use.is_some(), "b" => d.blocks_use.unwrap_or(false),
                    "hasa" => d.active.is_some(), "a" => d.active.unwrap_or(false)
                },
            )
            .await?;
        if let Some(l) = &d.label {
            req.db.exec("UPDATE item_damages SET label = @l WHERE damage_type_id = @id AND resolved_at IS NULL", &params! {"l" => l.as_str(), "id" => id}).await?;
        }
        write_audit(req, "damagetype.update", &cur.s("label"), Some(json!({ "id": id, "changes": d.keys() })), &cur.s("tenantId")).await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r.into())
}

pub async fn invoke_api_damage_type_delete(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let r = tx!(req.db, {
        let Some(cur) = req.db.row("SELECT id, tenant_id, label FROM damage_types WHERE id = @id FOR UPDATE", &params! {"id" => id}).await? else {
            stop_api!(404, "Schadenart nicht gefunden.");
        };
        assert_lib_admin_tenant(req, &cur.s("tenantId"))?;
        let open = req.db.scalar_i64("SELECT count(DISTINCT inv_no) FROM item_damages WHERE damage_type_id = @id AND resolved_at IS NULL", &params! {"id" => id}).await?;
        if open > 0 {
            stop_api!(409, format!("Diese Schadenart ist bei {open} Medium/Medien als aktueller Schaden erfasst. Bitte beheben Sie die Schäden zuerst oder deaktivieren Sie die Schadenart."));
        }
        req.db.exec("DELETE FROM damage_types WHERE id = @id", &params! {"id" => id}).await?;
        write_audit(req, "damagetype.delete", &cur.s("label"), Some(json!({ "id": id })), &cur.s("tenantId")).await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r.into())
}

pub async fn invoke_api_damage_type_defaults(req: &mut Req) -> ApiResult<Reply> {
    let tenant = get_perm_tenant(req).await?;
    let by = req.sam();
    let mut added: u64 = 0;
    let custom: Vec<Obj> = get_item_kinds(Some(&mut req.db)).await.into_iter().filter(|k| !k.b("builtin") && k.b("likeType")).collect();
    for (label, def_types, blocks) in DAMAGE_DEFAULTS {
        let mut types: Vec<String> = def_types.iter().map(|t| t.to_string()).collect();
        for k in &custom {
            if ps_in(&k.s("likeType"), def_types) && !types.contains(&k.s("key")) {
                types.push(k.s("key"));
            }
        }
        let n = req
            .db
            .exec(
                "
INSERT INTO damage_types (tenant_id, label, item_types, blocks_use, created_by, updated_by)
VALUES (@t, @l, @types::text[], @b, @by, @by)
ON CONFLICT (tenant_id, lower(label)) DO NOTHING
",
                &params! {"t" => tenant.as_str(), "l" => *label, "types" => types, "b" => *blocks, "by" => by.as_str()},
            )
            .await?;
        added += n;
    }
    write_audit(req, "damagetype.defaults", "", Some(json!({ "added": added })), &tenant).await?;
    Ok(json!({ "ok": true, "added": added }).into())
}

// ---------------------------------------------------------------------------
// API: Schäden eines Exemplars
// ---------------------------------------------------------------------------

pub async fn invoke_api_item_damages(req: &mut Req) -> ApiResult<Reply> {
    let inv = format_inv_no(&req.p("inv"));
    let Some(it) = req.db.row("SELECT inv_no, tenant_id, item_type, status FROM items WHERE inv_no = @inv", &params! {"inv" => inv.as_str()}).await? else {
        stop_api!(404, "Medium nicht gefunden.");
    };
    assert_tenant_access(req, &it.s("tenantId"))?;
    let open = req
        .db
        .rows(
            "
SELECT id, damage_type_id, label, blocks_use, source, reported_at, reported_by
FROM item_damages WHERE inv_no = @inv AND resolved_at IS NULL ORDER BY label
",
            &params! {"inv" => inv.as_str()},
        )
        .await?;
    let history = req
        .db
        .rows(
            "
SELECT id, label, blocks_use, source, reported_at, reported_by, resolved_at, resolved_by
FROM item_damages WHERE inv_no = @inv AND resolved_at IS NOT NULL ORDER BY resolved_at DESC LIMIT 50
",
            &params! {"inv" => inv.as_str()},
        )
        .await?;
    let options = req
        .db
        .rows(
            "
SELECT d.id, d.label, d.item_types, d.blocks_use, d.active
FROM damage_types d
WHERE d.tenant_id = @tenant
  AND ((d.active AND @type = ANY(d.item_types))
       OR d.id IN (SELECT x.damage_type_id FROM item_damages x WHERE x.inv_no = @inv AND x.resolved_at IS NULL AND x.damage_type_id IS NOT NULL))
ORDER BY lower(d.label), d.id
",
            &params! {"tenant" => it.s("tenantId"), "type" => it.s("itemType"), "inv" => inv.as_str()},
        )
        .await?;
    Ok(json!({ "invNo": inv, "itemType": it.s("itemType"), "status": it.s("status"), "options": options, "open": open, "history": history }).into())
}

pub async fn invoke_api_item_damages_set(req: &mut Req) -> ApiResult<Reply> {
    let inv = format_inv_no(&req.p("inv"));
    let input = req.body().await?;
    let ids = get_damage_id_list(&input, "damageIds", 100)?;
    let actor = Actor::of(req);
    let r = tx!(req.db, {
        let Some(it) = req.db.row("SELECT inv_no, tenant_id, item_type FROM items WHERE inv_no = @inv FOR UPDATE", &params! {"inv" => inv.as_str()}).await? else {
            stop_api!(404, "Medium nicht gefunden.");
        };
        assert_tenant_access(req, &it.s("tenantId"))?;
        let res = set_item_damages(&actor, &mut req.db, &inv, &it.s("tenantId"), &it.s("itemType"), &ids, "item").await?;
        let mut changed = false;
        let mut cancelled = 0i64;
        if res.blocking {
            let (c, n) = update_status_for_damage(req, &inv).await?;
            changed = c;
            cancelled = n;
        }
        if !res.added.is_empty() || !res.resolved.is_empty() {
            write_audit(req, "item.damage", &inv, Some(json!({ "added": res.added, "resolved": res.resolved, "statusChanged": changed, "cancelledBookings": cancelled })), &it.s("tenantId")).await?;
        }
        Ok(json!({ "ok": true, "added": res.added, "resolved": res.resolved, "blocking": res.blocking, "statusChanged": changed, "cancelledBookings": cancelled }))
    });
    Ok(r.into())
}
