//! Stöbern ohne Anmeldung im Netz der Schule (Guest.ps1)

use crate::db::{write_audit, Db, P};
use crate::error::ApiResult;
use crate::http::{Ctx, Reply, Req};
use crate::state::{Session, SessionRef};
use crate::util::{get_in_bool, net_trim, ps_str, Obj, RowExt};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::Arc;

const GUEST_MAX_SUBNETS: usize = 20;

/// ConvertTo-GuestIp: IPv4 in IPv6 als IPv4, ohne Zonenangabe. Ungültig -> ''.
pub fn convert_to_guest_ip(ip: &str) -> String {
    if ip.is_empty() || crate::log::len_utf16(ip) > 64 {
        return String::new();
    }
    let s = match crate::http::client_ip::parse_ip_net(ip) {
        Some(s) => s,
        None => return String::new(),
    };
    let mut s = match s.split('%').next().unwrap_or("").parse::<std::net::Ipv6Addr>() {
        Ok(a6) => match a6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => s,
        },
        Err(_) => s,
    };
    if let Some(i) = s.find('%') {
        if i > 0 {
            s.truncate(i);
        }
    }
    s
}

/// Get-GuestSession: Gast-Sitzung für diese Anfrage oder `None`
pub async fn get_guest_session(db: &mut Db, ip: &str) -> ApiResult<Option<SessionRef>> {
    let plain = convert_to_guest_ip(ip);
    if plain.is_empty() {
        return Ok(None);
    }
    let tid = db.scalar("SELECT bib_guest_tenant(@ip::inet)", &params! {"ip" => plain.clone()}).await?;
    if tid.is_null() {
        return Ok(None);
    }
    let t = tid.as_str();
    let mut s: Session = crate::auth::session::empty_session();
    s.role = "guest".into();
    s.guest = true;
    s.tenant_id = Some(t.clone());
    s.acting_tenant = Some(t);
    s.ip = plain;
    Ok(Some(Arc::new(Mutex::new(s))))
}

/// Test-SessionCookiePresent
pub fn test_session_cookie_present(ctx: &Ctx) -> bool {
    ctx.cookie(crate::auth::session::BIB_COOKIE).map(|v| !v.is_empty()).unwrap_or(false)
}

/// Test-GuestSession
pub fn test_guest_session(req: &Req) -> bool {
    req.has_session() && req.role() == "guest"
}

/// Get-GuestItemSql: zusätzliche Bedingung für Stöbern/Katalog
pub fn get_guest_item_sql(req: &Req, alias: &str) -> String {
    assert!(crate::util::imatch(alias, "^[a-z]{1,4}$"), "Ungültiger Alias: {alias}");
    let vis = format!("  AND ({alias}.group_id IS NULL OR {alias}.group_id IN (SELECT gv.id FROM item_groups gv WHERE gv.visible))\n");
    if !test_guest_session(req) {
        return vis;
    }
    vis + &format!("  AND {alias}.item_type IN ('book', 'magazine', 'cd') AND {alias}.group_id IN (SELECT gg.id FROM item_groups gg WHERE gg.guest_browse AND gg.tenant_id = {alias}.tenant_id)\n")
}

/// Read-GuestSubnets: normalisierte Netze (sortiert, ohne Doppelte)
pub async fn read_guest_subnets(db: &mut Db, input: &Obj, key: &str) -> ApiResult<Vec<String>> {
    let raw = crate::util::oget(input, key);
    let mut list: Vec<String> = Vec::new();
    if !raw.is_null() {
        let items: Vec<Value> = match &raw {
            Value::String(s) => crate::util::rx(r"[\s,;]+").split(s).map(|x| Value::String(x.to_string())).collect(),
            Value::Array(a) => a.clone(),
            _ => stop_api!(400, "Die Netze der Schule müssen als Liste angegeben werden."),
        };
        for x in items {
            if x.is_null() {
                continue;
            }
            if x.is_array() || x.is_object() {
                stop_api!(400, "Ungültiger Eintrag in den Netzen der Schule.");
            }
            let v = net_trim(&ps_str(&x)).to_string();
            if v.is_empty() {
                continue;
            }
            if crate::log::len_utf16(&v) > 50 {
                stop_api!(400, "Ein Netz darf höchstens 50 Zeichen lang sein.");
            }
            list.push(v);
        }
    }
    if list.len() > GUEST_MAX_SUBNETS {
        stop_api!(400, format!("Es sind höchstens {GUEST_MAX_SUBNETS} Netze je Schule möglich."));
    }
    if list.is_empty() {
        return Ok(vec![]);
    }
    let rows = db
        .rows(
            r#"SELECT x.raw, n::text AS net, family(n) AS fam, masklen(n) AS len,
       (n IS NOT NULL AND (n && '127.0.0.0/8'::cidr OR n && '::1/128'::cidr)) AS loopback,
       (n IS NOT NULL AND family(n) = 6 AND n <<= '::ffff:0.0.0.0/96'::cidr) AS mapped
FROM unnest(@nets::text[]) WITH ORDINALITY AS x(raw, ord)
LEFT JOIN LATERAL (SELECT bib_try_cidr(x.raw) AS n) c ON true
ORDER BY x.ord"#,
            &params! {"nets" => list},
        )
        .await?;
    let mut set = std::collections::BTreeSet::new();
    for r in rows {
        let what = r.s("raw");
        if r.is_null("net") {
            stop_api!(400, format!("„{what}“ ist keine gültige Adresse und kein gültiges Netz (Beispiele: 10.20.0.0/16, 192.168.5.0/24, 2001:db8:5::/48)."));
        }
        if r.b("mapped") {
            stop_api!(400, format!("„{what}“: Bitte die IPv4-Adresse ohne ::ffff: angeben (z. B. 10.20.0.0/16)."));
        }
        let min = if r.i("fam") == 6 { 24 } else { 8 };
        if r.i("len") < min {
            stop_api!(400, format!("„{what}“ ist zu groß. Ein Schulnetz muss mindestens /{min} sein (IPv4 ab /8, IPv6 ab /24)."));
        }
        if r.b("loopback") {
            stop_api!(400, format!("„{what}“: Die eigene Adresse des Servers (127.0.0.0/8, ::1) ist nicht erlaubt. Hinter nginx muss Server.TrustProxy eingeschaltet sein; eingetragen wird das Netz der Schule."));
        }
        set.insert(r.s("net"));
    }
    Ok(set.into_iter().collect())
}

/// Assert-NoSubnetOverlap
pub async fn assert_no_subnet_overlap(db: &mut Db, id: &str, nets: &[String]) -> ApiResult<()> {
    if nets.is_empty() {
        return Ok(());
    }
    let hit = db
        .row(
            r#"SELECT t.name, o.net::text AS other, n.net::text AS mine
FROM tenants t, unnest(t.guest_subnets) AS o(net), unnest(@nets::cidr[]) AS n(net)
WHERE t.id <> @id AND o.net && n.net
ORDER BY t.name
LIMIT 1"#,
            &params! {"id" => id, "nets" => nets.to_vec()},
        )
        .await?;
    if let Some(h) = hit {
        stop_api!(409, format!("Das Netz {} überschneidet sich mit {} der Schule „{}“. Die Netze der Schulen müssen getrennt sein.", h.s("mine"), h.s("other"), h.s("name")));
    }
    Ok(())
}

/// GET /api/guest
pub async fn invoke_api_guest(req: &mut Req) -> ApiResult<Reply> {
    // Ein veraltetes Sitzungscookie würde die Gast-Routen blockieren (401) – deshalb hier löschen
    if !req.has_session() && test_session_cookie_present(&req.ctx) {
        crate::auth::session::set_session_cookie(&mut req.ctx, "", true);
    }
    let ip = req.ip.clone();
    let gs = match get_guest_session(&mut req.db, &ip).await? {
        Some(g) => g,
        None => return Ok(json!({ "available": false }).into()),
    };
    let tid = gs.lock().tenant_id.clone().unwrap_or_default();
    let t = req
        .db
        .rows(
            r#"SELECT t.id, t.name, t.short_name, t.brand_color, left(lg.sha256, 16) AS logo, t.age_groups
FROM tenants t LEFT JOIN tenant_logos lg ON lg.tenant_id = t.id
WHERE t.id = @id"#,
            &params! {"id" => tid.clone()},
        )
        .await?;
    let school = crate::api::public::get_school_brand(&t, &tid);
    let kinds = crate::domain::kinds::get_kind_views(&mut req.db).await;
    Ok(json!({
        "available": true,
        "school": school,
        "kinds": kinds,
        "settings": { "crossTenantCatalog": false, "authMode": crate::config::auth_mode_label(&crate::state::cfg()) }
    })
    .into())
}

/// Get-SchoolGuestInfo
async fn get_school_guest_info(req: &mut Req, tenant: &str) -> ApiResult<Value> {
    let db = &mut req.db;
    let t = match db.row("SELECT id, name, short_name, active, guest_browse, guest_subnets::text[] AS subnets FROM tenants WHERE id = @t", &params! {"t" => tenant}).await? {
        Some(t) => t,
        None => stop_api!(404, "Schule nicht gefunden."),
    };
    let ip = convert_to_guest_ip(&req.ip);
    let mut in_net = false;
    let mut other = Value::Null;
    if !ip.is_empty() {
        in_net = db.scalar("SELECT EXISTS (SELECT 1 FROM tenants t, unnest(t.guest_subnets) n(net) WHERE t.id = @t AND bib_plain_ip(@ip::inet) <<= n.net)", &params! {"t" => tenant, "ip" => ip.clone()}).await?.as_bool();
        if !in_net {
            other = db.scalar("SELECT t.short_name FROM tenants t, unnest(t.guest_subnets) n(net) WHERE t.id <> @t AND bib_plain_ip(@ip::inet) <<= n.net ORDER BY masklen(n.net) DESC LIMIT 1", &params! {"t" => tenant, "ip" => ip.clone()}).await?.to_json();
        }
    }
    let groups = db
        .rows(
            r#"SELECT g.id, g.code, g.name, g.guest_browse,
       count(i.inv_no) FILTER (WHERE i.status = 'active') AS member_count,
       count(i.inv_no) FILTER (WHERE i.status = 'active' AND i.item_type IN ('book', 'magazine', 'cd')) AS media_count
FROM item_groups g
LEFT JOIN items i ON i.group_id = g.id
WHERE g.tenant_id = @t AND g.visible
GROUP BY g.id
ORDER BY g.guest_browse DESC, lower(g.name), g.id
LIMIT 500"#,
            &params! {"t" => tenant},
        )
        .await?;
    let types = db
        .rows(
            r#"SELECT i.item_type AS key, count(DISTINCT i.work_key) AS n
FROM item_full i
JOIN item_groups g ON g.id = i.group_id AND g.guest_browse AND g.visible AND g.tenant_id = i.tenant_id
WHERE i.tenant_id = @t AND i.status = 'active' AND i.item_type IN ('book', 'magazine', 'cd')
GROUP BY i.item_type
ORDER BY count(DISTINCT i.work_key) DESC"#,
            &params! {"t" => tenant},
        )
        .await?;
    let works: i64 = types.iter().map(|x| x.i("n")).sum();
    let subnets: Vec<Value> = match t.v("subnets") {
        Value::Array(a) => a.iter().map(|x| Value::String(ps_str(x))).collect(),
        Value::Null => vec![],
        v => vec![Value::String(ps_str(&v))],
    };
    Ok(json!({
        "tenantId": t.s("id"),
        "tenantName": t.s("name"),
        "active": t.b("active"),
        "enabled": t.b("guestBrowse"),
        "subnets": subnets,
        "clientIp": ip,
        "clientInSubnet": in_net,
        "clientOtherSchool": other,
        "trustProxy": crate::config::cfg_b(&crate::state::cfg(), "Server.TrustProxy"),
        "groups": groups,
        "types": types,
        "visibleWorks": works
    }))
}

/// GET /api/school/guest
pub async fn invoke_api_school_guest(req: &mut Req) -> ApiResult<Reply> {
    let t = crate::auth::permissions::get_perm_tenant(req).await?;
    Ok(get_school_guest_info(req, &t).await?.into())
}

/// PUT /api/school/guest
pub async fn invoke_api_school_guest_save(req: &mut Req) -> ApiResult<Reply> {
    let tenant = crate::auth::permissions::get_perm_tenant(req).await?;
    let input = req.body().await?;
    if crate::util::oget(&input, "enabled").is_null() {
        stop_api!(400, "Bitte „enabled“ (an/aus) angeben.");
    }
    let on = get_in_bool(&input, "enabled");
    let old = req.db.scalar("SELECT guest_browse FROM tenants WHERE id = @t", &params! {"t" => tenant.clone()}).await?;
    if old.is_null() {
        stop_api!(404, "Schule nicht gefunden.");
    }
    if old.as_bool() != on {
        req.db.exec("UPDATE tenants SET guest_browse = @on WHERE id = @t", &params! {"on" => on, "t" => tenant.clone()}).await?;
        write_audit(req, "guest.settings", &tenant, Some(json!({ "enabled": on })), &tenant).await?;
    }
    let _ = P::Null;
    Ok(get_school_guest_info(req, &tenant).await?.into())
}
