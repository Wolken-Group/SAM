//! Verzeichnis-Browser: Auswahl von OUs, Sicherheitsgruppen und Konten im Active Directory (DirBrowse.ps1).
//!
//! GET /api/admin/directory (Schulträger) und GET /api/perms/directory (Bibliotheksadmins, nur eigener Bereich).

use super::ldap::{invoke_bib_ldap_search_where, new_bib_ldap_service_connection, new_ldap_word_filter, AdError};
use crate::config::{cfg_list, cfg_s, test_ad_enabled};
use crate::db::Db;
use crate::error::{ApiError, ApiResult};
use crate::http::{Reply, Req};
use crate::state::cfg;
use crate::util::*;
use serde_json::{json, Value};
use std::collections::HashSet;

pub const DIR_BROWSE_MAX: usize = 300;

// ---------------------------------------------------------------------------
// DN-Hilfen
// ---------------------------------------------------------------------------

/// Split-Dn: zerlegt einen DN an unmaskierten Kommas
pub fn split_dn(dn: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut sb = String::new();
    let mut esc = false;
    for ch in dn.chars() {
        if esc {
            sb.push(ch);
            esc = false;
            continue;
        }
        if ch == '\\' {
            sb.push(ch);
            esc = true;
            continue;
        }
        if ch == ',' {
            parts.push(net_trim(&sb).to_string());
            sb.clear();
            continue;
        }
        sb.push(ch);
    }
    if !sb.is_empty() || !parts.is_empty() {
        parts.push(net_trim(&sb).to_string());
    }
    parts
}

/// Get-RdnValue: Wert einer RDN ohne Maskierung
pub fn get_rdn_value(rdn: &str) -> String {
    let v = match rdn.find('=') {
        Some(i) => &rdn[i + 1..],
        None => rdn,
    };
    let v = rx(r"\\([0-9a-fA-F]{2})").replace_all(v, |c: &regex::Captures| {
        let n = u32::from_str_radix(&c[1], 16).unwrap_or(255);
        if n < 128 {
            char::from_u32(n).map(|x| x.to_string()).unwrap_or_default()
        } else {
            c[0].to_string()
        }
    });
    rx(r"\\(.)").replace_all(&v, "$1").into_owned()
}

/// Get-DnDisplayName: Domänenwurzel "DC=schule,DC=local" -> "schule.local", sonst Wert der ersten RDN
pub fn get_dn_display_name(dn: &str) -> String {
    let p = split_dn(dn);
    if p.is_empty() {
        return dn.to_string();
    }
    if p.iter().all(|x| rxi(r"^dc=").is_match(x)) {
        return p.iter().map(|x| get_rdn_value(x)).collect::<Vec<_>>().join(".");
    }
    get_rdn_value(&p[0])
}

pub fn get_dn_parent(dn: &str) -> String {
    let p = split_dn(dn);
    if p.len() <= 1 {
        return String::new();
    }
    p[1..].join(",")
}

/// Test-DnInside: liegt dn gleich root oder darunter? (komponentenweise von rechts)
pub fn test_dn_inside(dn: &str, root: &str) -> bool {
    let d = split_dn(&normalize_dn(dn));
    let r = split_dn(&normalize_dn(root));
    if d.is_empty() || r.is_empty() || d.len() < r.len() {
        return false;
    }
    for i in 1..=r.len() {
        if !ps_eq(&d[d.len() - i], &r[r.len() - i]) {
            return false;
        }
    }
    true
}

/// Get-DirPath: Brotkrumen von der Wurzel bis zum aktuellen Container
pub fn get_dir_path(root: &str, dn: &str) -> Vec<Value> {
    let pd = split_dn(dn);
    let rc = split_dn(root).len() as i64;
    let mut out = Vec::new();
    let n = pd.len() as i64;
    let mut k = 0i64;
    while k <= n - rc {
        let start = (n - rc - k).max(0) as usize;
        let sub = pd[start.min(pd.len())..].join(",");
        out.push(json!({ "dn": sub, "name": get_dn_display_name(&sub) }));
        k += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// Bereiche anderer Schulen
// ---------------------------------------------------------------------------

/// Die Bereiche aller **anderen** Schulen im Verzeichnis. Das Kürzel (ID) einer Schule ist ihre Schulnummer, und jede Schule hat eine
/// eigene OU, die wie die Schulnummer heißt. Ein DN gehört deshalb zu einer anderen Schule, wenn er
/// * unter deren in der Datenbank eingetragener Schul-OU (`tenants.ad_user_ou`) liegt oder
/// * eine OU enthält, die wie die Schulnummer (Kürzel) der anderen Schule heißt – auch außerhalb der eingetragenen Schul-OU,
///   z. B. `OU=123456,OU=Gruppen,DC=…` in einer gemeinsamen Gruppen-OU.
///
/// Bibliotheksadmins sehen und wählen nichts aus diesen Bereichen. Die Schulträger-Administration ist nicht beschränkt.
#[derive(Debug, Clone, Default)]
pub struct ForeignSchools {
    /// (Kürzel/Schulnummer in Kleinschreibung, normalisierte Schul-OU oder leer)
    schools: Vec<(String, String)>,
}

impl ForeignSchools {
    /// Aus (Kürzel, Schul-OU)-Paaren der anderen Schulen
    pub fn new<'a>(others: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let schools = others.into_iter().map(|(id, ou)| (net_trim(id).to_lowercase(), normalize_dn(ou))).filter(|(id, ou)| !id.is_empty() || !ou.is_empty()).collect();
        ForeignSchools { schools }
    }

    /// Keine Beschränkung (Schulträger-Administration)
    pub fn none() -> Self {
        ForeignSchools::default()
    }

    /// Kürzel der anderen Schule, in deren Bereich `dn` liegt (sonst `None`)
    pub fn owner_of(&self, dn: &str) -> Option<&str> {
        if self.schools.is_empty() {
            return None;
        }
        let parts = split_dn(&normalize_dn(dn));
        for (id, ou) in &self.schools {
            if !ou.is_empty() && test_dn_inside(dn, ou) {
                return Some(id.as_str());
            }
            if id.is_empty() {
                continue;
            }
            // RDN für RDN: nur „OU=<Schulnummer>“ zählt; ein maskiertes Komma bildet keine eigene RDN
            let named = parts.iter().any(|rdn| {
                let mut kv = rdn.splitn(2, '=');
                let attr = kv.next().unwrap_or("").trim();
                attr.eq_ignore_ascii_case("ou") && get_rdn_value(rdn).trim().to_lowercase() == *id
            });
            if named {
                return Some(id.as_str());
            }
        }
        None
    }

    /// Liegt `dn` im Bereich einer anderen Schule?
    pub fn contains(&self, dn: &str) -> bool {
        self.owner_of(dn).is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.schools.is_empty()
    }
}

/// Bereiche der anderen Schulen aus der Datenbank (alle Schulen außer `own`, auch stillgelegte: ihr Bereich bleibt ihrer)
pub async fn load_foreign_schools(db: &mut Db, own: &str) -> ApiResult<ForeignSchools> {
    let rows = db.rows("SELECT id, ad_user_ou FROM tenants WHERE id <> @t", &params! { "t" => own }).await?;
    let pairs: Vec<(String, String)> = rows.iter().map(|r| (r.s("id"), r.s("adUserOu"))).collect();
    Ok(ForeignSchools::new(pairs.iter().map(|(a, b)| (a.as_str(), b.as_str()))))
}

// ---------------------------------------------------------------------------
// Freigegebene Wurzeln
// ---------------------------------------------------------------------------

/// Get-DirBrowseRoots: freigegebene Wurzeln und – für Bibliotheksadmins – die Bereiche der anderen Schulen, die darunter ausgeblendet werden
pub async fn get_dir_browse_roots(req: &mut Req) -> ApiResult<(Vec<String>, ForeignSchools)> {
    let c = cfg();
    if !test_ad_enabled(&c) {
        stop_api!(409, "Es ist kein Active Directory eingerichtet (Einstellungen → Active Directory). Ohne AD gibt es kein Verzeichnis zum Durchsuchen.");
    }
    let base = cfg_s(&c, "Auth.Ad.BaseDn");
    if base.is_empty() {
        stop_api!(409, "Das Verzeichnis ist nicht konfiguriert (Auth.Ad.BaseDn).");
    }
    if req.role() == "admin" {
        return Ok((vec![base], ForeignSchools::none()));
    }
    let t = crate::auth::permissions::get_perm_tenant(req).await?;
    let foreign = load_foreign_schools(&mut req.db, &t).await?;
    let mut roots: Vec<String> = Vec::new();
    let ou = net_trim(&req.db.scalar_str("SELECT ad_user_ou FROM tenants WHERE id = @t", &params! { "t" => t.as_str() }).await?).to_string();
    if !ou.is_empty() && test_dn_inside(&ou, &base) && !foreign.contains(&ou) {
        roots.push(ou);
    }
    for r in cfg_list(&c, "Auth.Ad.BrowseRoots") {
        let r = net_trim(&r).to_string();
        // Eine Wurzel im Bereich einer anderen Schule entfällt; liegen deren Bereiche nur unter der Wurzel, blendet sie der Browser aus
        if !r.is_empty() && test_dn_inside(&r, &base) && !foreign.contains(&r) {
            roots.push(r);
        }
    }
    // doppelte und ineinander liegende Wurzeln zusammenfassen
    roots.sort_by_key(|r| normalize_dn(r).chars().count());
    let mut fin: Vec<String> = Vec::new();
    for r in roots {
        if !fin.iter().any(|f| test_dn_inside(&r, f)) {
            fin.push(r);
        }
    }
    Ok((fin, foreign))
}

// ---------------------------------------------------------------------------
// Verzeichnis-Zugriff
// ---------------------------------------------------------------------------

/// ConvertTo-DirectoryApiError: bekannte LDAP-Fehler als API-Fehler
fn convert_to_directory_api_error(e: &AdError) -> Option<ApiError> {
    let code = match e {
        AdError::Op { code, .. } => *code,
        _ => return None,
    };
    match code {
        32 => Some(crate::error::api(404, "Dieser Eintrag existiert im Verzeichnis nicht (mehr).")),
        34 | 64 => Some(crate::error::api(400, "Der Pfad (Distinguished Name) ist ungültig.")),
        _ => None,
    }
}

const DIR_CONTAINER: &str = "(|(objectCategory=organizationalUnit)(&(objectCategory=container)(!(|(cn=System)(cn=Program Data)(cn=ForeignSecurityPrincipals)(cn=Managed Service Accounts)(cn=Keys)(cn=TPM Devices)(cn=NTDS Quotas)(cn=LostAndFound)(cn=Infrastructure)))))";
const DIR_GROUP: &str = "(&(objectCategory=group)(groupType:1.2.840.113556.1.4.803:=2147483648))";
const DIR_USER: &str = "(&(objectCategory=person)(objectClass=user)(!(userAccountControl:1.2.840.113556.1.4.803:=2)))";

/// Get-DirFilters
pub fn get_dir_filters(pick: &str, query: &str, level: bool) -> Vec<String> {
    if level {
        return match pick {
            "ou" => vec![DIR_CONTAINER.into()],
            "group" => vec![DIR_CONTAINER.into(), DIR_GROUP.into()],
            _ => vec![DIR_CONTAINER.into(), DIR_USER.into()],
        };
    }
    match pick {
        "ou" => vec![format!("(&{DIR_CONTAINER}{})", new_ldap_word_filter(query, &["ou", "cn", "name"]))],
        "group" => vec![format!("(&{DIR_GROUP}{})", new_ldap_word_filter(query, &["cn", "sAMAccountName"]))],
        _ => vec![format!("(&{DIR_USER}{})", new_ldap_word_filter(query, &["sAMAccountName", "displayName", "cn", "mail"]))],
    }
}

/// Get-DirKind: Art des Eintrags aus objectCategory
pub fn get_dir_kind(category: &str) -> &'static str {
    let first = split_dn(category);
    let name = first.first().map(|f| get_rdn_value(f).to_lowercase()).unwrap_or_default();
    match name.as_str() {
        "organizational-unit" => "ou",
        "group" => "group",
        "person" => "user",
        "computer" => "computer",
        _ => "container",
    }
}

pub struct DirEntry {
    pub dn: String,
    pub name: String,
    pub kind: &'static str,
    pub sam: String,
    pub detail: String,
}

/// Get-AdDirEntries
pub async fn get_ad_dir_entries(bases: &[String], pick: &str, query: &str, level: bool, max: usize, foreign: &ForeignSchools) -> ApiResult<(Vec<DirEntry>, bool)> {
    let filters = get_dir_filters(pick, query, level);
    let attrs = ["name", "objectCategory", "description", "sAMAccountName", "displayName", "mail"];
    let scope = if level { "OneLevel" } else { "Subtree" };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut more = false;
    let r: Result<(), AdError> = async {
        let mut svc = new_bib_ldap_service_connection().await?;
        let res: Result<(), AdError> = async {
            for b in bases {
                for filter in &filters {
                    // Einträge aus Bereichen anderer Schulen werden schon beim Abruf verworfen und zählen nicht zur Obergrenze
                    let rows = invoke_bib_ldap_search_where(&mut svc, b, filter, &attrs, scope, max + 1, &|dn| !foreign.contains(dn)).await?;
                    if rows.len() > max {
                        more = true;
                    }
                    for r in rows {
                        let dn = r.get("dn").cloned().unwrap_or_default();
                        let nd = normalize_dn(&dn);
                        if nd == normalize_dn(b) || !test_dn_inside(&dn, b) || seen.contains(&nd) {
                            continue;
                        }
                        let kind = get_dir_kind(r.get("objectcategory").map(|s| s.as_str()).unwrap_or(""));
                        if kind == "computer" {
                            continue;
                        }
                        seen.insert(nd);
                        let sam = r.get("samaccountname").cloned().unwrap_or_default().to_lowercase();
                        let mut name = r.get("displayname").cloned().unwrap_or_default();
                        if name.is_empty() {
                            name = r.get("name").cloned().unwrap_or_default();
                        }
                        if name.is_empty() {
                            name = get_rdn_value(split_dn(&dn).first().map(|s| s.as_str()).unwrap_or(""));
                        }
                        let mut detail = r.get("description").cloned().unwrap_or_default();
                        if kind == "user" {
                            let mail = r.get("mail").cloned().unwrap_or_default();
                            detail = [sam.as_str(), mail.as_str()].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
                        }
                        out.push(DirEntry { dn, name, kind, sam: if kind == "user" { sam } else { String::new() }, detail });
                    }
                }
            }
            Ok(())
        }
        .await;
        svc.close().await;
        res
    }
    .await;
    if let Err(e) = r {
        if let Some(api) = convert_to_directory_api_error(&e) {
            return Err(api);
        }
        log_error!("AD-Browser: Abfrage fehlgeschlagen: {e}");
        stop_api!(503, "Das Active Directory ist derzeit nicht erreichbar oder lehnt die Abfrage ab. Bitte später erneut versuchen.");
    }
    Ok((out, more))
}

// ---------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------

pub async fn invoke_api_directory_browse(req: &mut Req) -> ApiResult<Reply> {
    let pick_raw = req.qs("pick");
    let pick = pick_raw.to_lowercase();
    if !["ou", "group", "user"].contains(&pick.as_str()) {
        stop_api!(400, "Bitte angeben, was ausgewählt werden soll (ou, group oder user).");
    }
    let mut dn = net_trim(&req.qs("dn")).to_string();
    let mut q = net_trim(&req.qs("q")).to_string();
    if len_utf16(&dn) > 500 || rx(r"[\x00-\x1F]").is_match(&dn) {
        stop_api!(400, "Der Pfad ist ungültig.");
    }
    if len_utf16(&q) > 100 || rx(r"[\x00-\x1F]").is_match(&q) {
        stop_api!(400, "Der Suchbegriff ist zu lang.");
    }
    let ad_mode = test_ad_enabled(&cfg());
    let (roots, foreign) = get_dir_browse_roots(req).await?;
    if roots.is_empty() {
        stop_api!(409, "Für diese Schule ist noch keine AD-OU eingetragen, deshalb gibt es hier nichts zum Durchsuchen. Tragen Sie den Pfad von Hand ein.");
    }
    let multi = roots.len() > 1;
    let max = DIR_BROWSE_MAX;
    let mut root = String::new();
    if dn.is_empty() && !multi {
        dn = roots[0].clone();
    }
    if !dn.is_empty() {
        if let Some(r) = roots.iter().find(|r| test_dn_inside(&dn, r)) {
            root = r.clone();
        }
        if root.is_empty() {
            stop_api!(403, "Dieser Bereich des Verzeichnisses ist nicht freigegeben.");
        }
        if foreign.contains(&dn) {
            stop_api!(403, "Dieser Bereich des Verzeichnisses gehört zu einer anderen Schule und ist nicht freigegeben.");
        }
    }
    let mut searching = len_utf16(&q) >= 2;
    if len_utf16(&q) == 1 {
        q.clear();
        searching = false;
    }
    let bases: Vec<String> = if !dn.is_empty() { vec![dn.clone()] } else { roots.clone() };
    let mut items: Vec<Value> = Vec::new();
    let mut more = false;
    if dn.is_empty() && !searching {
        for r in &roots {
            items.push(json!({ "dn": r, "name": get_dn_display_name(r), "kind": "ou", "open": true, "selectable": pick == "ou", "sam": "", "detail": "", "where": "" }));
        }
    }
    if !dn.is_empty() || searching {
        let (mut entries, m) = get_ad_dir_entries(&bases, &pick, &q, !searching, max, &foreign).await?;
        more = m;
        let rank = |k: &str| match k {
            "ou" => 0,
            "container" => 1,
            _ => 2,
        };
        entries.sort_by(|a, b| rank(a.kind).cmp(&rank(b.kind)).then_with(|| culture_cmp(&a.name, &b.name)).then_with(|| culture_cmp(&a.dn, &b.dn)));
        for e in entries.iter().take(max) {
            let is_container = e.kind == "ou" || e.kind == "container";
            let mut where_ = String::new();
            if searching {
                let mut reference = dn.clone();
                if reference.is_empty() {
                    if let Some(x) = roots.iter().find(|x| test_dn_inside(&e.dn, x)) {
                        reference = x.clone();
                    }
                }
                let parent = get_dn_parent(&e.dn);
                if !reference.is_empty() && test_dn_inside(&parent, &reference) {
                    let mut names: Vec<String> = get_dir_path(&reference, &parent).iter().map(|x| ps_str(&x["name"])).collect();
                    if !dn.is_empty() {
                        names = names.into_iter().skip(1).collect();
                    }
                    where_ = names.join(" › ");
                }
            }
            let selectable = (pick == "ou" && is_container) || (pick == "group" && e.kind == "group") || (pick == "user" && e.kind == "user");
            items.push(json!({ "dn": e.dn, "name": e.name, "kind": e.kind, "open": is_container, "selectable": selectable, "sam": e.sam, "detail": e.detail, "where": where_ }));
        }
    }
    let mut path: Vec<Value> = Vec::new();
    let mut current = Value::Null;
    if !dn.is_empty() {
        path = get_dir_path(&root, &dn);
        current = json!({ "dn": dn, "name": get_dn_display_name(&dn), "selectable": pick == "ou" });
    }
    Ok(json!({
        "pick": pick_raw, "adMode": ad_mode, "multiRoot": multi, "searching": searching, "query": q,
        "current": current, "path": path, "items": items, "more": more, "max": max
    })
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dn_helpers() {
        assert_eq!(split_dn(r"CN=a\, b,OU=x,DC=y"), vec![r"CN=a\, b", "OU=x", "DC=y"]);
        assert_eq!(get_rdn_value(r"CN=Mustermann\, Max"), "Mustermann, Max");
        assert_eq!(get_rdn_value(r"CN=a\2Cb"), "a,b");
        assert_eq!(get_dn_display_name("DC=schule,DC=local"), "schule.local");
        assert_eq!(get_dn_display_name("OU=Lehrer,DC=schule,DC=local"), "Lehrer");
        assert!(test_dn_inside("OU=a,OU=Schule,DC=x", "ou=schule, dc=x"));
        assert!(!test_dn_inside(r"CN=x\,OU=Schule,DC=x", "OU=Schule,DC=x"));
        let p = get_dir_path("DC=x", "OU=b,OU=a,DC=x");
        assert_eq!(p.len(), 3);
        assert_eq!(p[0]["dn"], "DC=x");
        assert_eq!(p[2]["dn"], "OU=b,OU=a,DC=x");
        assert_eq!(get_dir_kind("CN=Organizational-Unit,CN=Schema,CN=Configuration,DC=x"), "ou");
    }

    fn others() -> ForeignSchools {
        // eigene Schule 111111; andere: 222222 (Schul-OU eingetragen) und 333333 (nur Schulnummer bekannt)
        ForeignSchools::new([("222222", "OU=222222,OU=Schulen,DC=x"), ("333333", "")])
    }

    #[test]
    fn foreign_schools_by_registered_ou() {
        let f = others();
        assert_eq!(f.owner_of("OU=222222,OU=Schulen,DC=x"), Some("222222"));
        assert_eq!(f.owner_of("OU=Lehrer,OU=222222,OU=Schulen,DC=x"), Some("222222"));
        assert_eq!(f.owner_of("cn=Lehrer, ou=222222 , ou=schulen ,dc=X"), Some("222222"));
        // eigene Schule, Eltern-OU und Fremdes mit ähnlichem Namen
        assert_eq!(f.owner_of("OU=111111,OU=Schulen,DC=x"), None);
        assert_eq!(f.owner_of("OU=Lehrer,OU=111111,OU=Schulen,DC=x"), None);
        assert_eq!(f.owner_of("OU=Schulen,DC=x"), None);
        assert_eq!(f.owner_of("DC=x"), None);
        assert_eq!(f.owner_of("OU=2222222,OU=Schulen,DC=x"), None);
    }

    #[test]
    fn foreign_schools_by_school_number_ou() {
        let f = others();
        // OU, die wie die Schulnummer einer anderen Schule heißt – auch außerhalb von deren eingetragener OU
        assert_eq!(f.owner_of("OU=333333,OU=Gruppen,DC=x"), Some("333333"));
        assert_eq!(f.owner_of("CN=Lehrer,OU=333333,OU=Gruppen,DC=x"), Some("333333"));
        assert_eq!(f.owner_of("CN=Lehrer,ou=222222,OU=Gruppen,DC=x"), Some("222222"));
        assert_eq!(f.owner_of("OU=Gruppen,DC=x"), None);
        assert_eq!(f.owner_of("OU=111111,OU=Gruppen,DC=x"), None);
        // nur eine OU zählt: ein CN oder ein Teilstück des Namens nicht
        assert_eq!(f.owner_of("CN=333333,OU=Gruppen,DC=x"), None);
        assert_eq!(f.owner_of("OU=333333-alt,OU=Gruppen,DC=x"), None);
        assert_eq!(f.owner_of(r"CN=a\,OU=333333,OU=Gruppen,DC=x"), None);
        assert_eq!(f.owner_of(r"OU=a\,OU=333333,OU=Gruppen,DC=x"), None);
    }

    #[test]
    fn foreign_schools_none_blocks_nothing() {
        assert!(ForeignSchools::none().is_empty());
        assert!(!ForeignSchools::none().contains("OU=222222,OU=Schulen,DC=x"));
        assert!(others().contains("OU=222222,OU=Schulen,DC=x"));
    }
}
