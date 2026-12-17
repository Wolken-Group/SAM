//! Schulbereiche im Verzeichnis: Bibliotheksadmins kommen im Web-UI (Verzeichnis-Browser, Rechtevergabe an AD-Gruppen) nicht an die OU
//! einer anderen Schule. Das Kürzel (ID) einer Schule ist ihre Schulnummer; jede Schule hat eine OU, die wie die Schulnummer heißt.
//! Das AD selbst wird nicht befragt: geprüft werden die Wurzeln, die Sperre beim Navigieren (403) und die Vergabe von AD-Gruppen.

mod common;
use common::*;
use serde_json::{json, Value};

const BASE: &str = "DC=schule,DC=example";
const PW: &str = "Sehr-Geheimes-Kennwort-42";

/// Schulen 111111 (eigene), 222222 (OU eingetragen) und 333333 (keine OU eingetragen, nur Schulnummer)
async fn seed(db: &str) {
    let c = db_client(db).await;
    c.batch_execute(
        "INSERT INTO tenants (id, name, short_name, ad_user_ou) VALUES
           ('111111', 'Schule Eins', 'Eins', 'OU=111111,OU=Schulen,DC=schule,DC=example'),
           ('222222', 'Schule Zwei', 'Zwei', 'OU=222222,OU=Schulen,DC=schule,DC=example'),
           ('333333', 'Schule Drei', 'Drei', '');",
    )
    .await
    .unwrap();
}

/// Einrichtungskonto → lokales Schulträger-Konto → angemeldeter Client (Server mit Einstellungen `cfg`)
async fn admin(env: &mut TestEnv, cfg: Value) -> Client {
    let (code, out) = run_cli(&env.db, &["--new-setup-account"]);
    assert_eq!(code, 0, "{out}");
    let pw = kv(&out, "SAM_SETUP_PASSWORD");
    let srv = env.start(cfg).await;
    let mut c = srv.client();
    assert_eq!(c.login("einrichtung", &pw).await.status, 200);
    let r = c.post("/api/setup/password", json!({"current": pw, "password": "ein-neues-langes-Kennwort-123"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = c.post("/api/admin/accounts", json!({"sam": "Admin.Lokal", "displayName": "Lokale Administration", "role": "admin", "password": PW, "mustChange": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let mut a = srv.client();
    let r = a.login("admin.lokal", PW).await;
    assert_eq!(r.status, 200, "{}", r.text);
    a
}

/// Lehrkraft der Schule `tenant` anlegen, zum Bibliotheksadmin machen und anmelden
async fn lib_admin(env: &TestEnv, a: &mut Client, sam: &str, tenant: &str) -> Client {
    let r = a.post("/api/admin/accounts", json!({"sam": sam, "displayName": "Bibliotheksadmin", "role": "teacher", "tenantId": tenant, "password": PW, "mustChange": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.post("/api/session/tenant", json!({"tenantId": tenant})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.put("/api/perms/subject", json!({"subjectType": "user", "subjectKey": sam, "permissions": ["library.admin"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let mut c = env.server.as_ref().unwrap().client();
    let r = c.login(sam, PW).await;
    assert_eq!(r.status, 200, "{}", r.text);
    c
}

fn err(r: &Resp) -> (u16, String, String) {
    (r.status, r.json["error"].as_str().unwrap_or_default().to_string(), r.json["code"].as_str().unwrap_or_default().to_string())
}

fn dns(r: &Resp) -> Vec<String> {
    r.json["items"].as_array().map(|a| a.iter().map(|x| x["dn"].as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default()
}

const NOT_FREE: &str = "Dieser Bereich des Verzeichnisses ist nicht freigegeben.";
const OTHER_SCHOOL: &str = "Dieser Bereich des Verzeichnisses gehört zu einer anderen Schule und ist nicht freigegeben.";
const OTHER_GROUP: &str = "Diese AD-Gruppe liegt im Verzeichnisbereich einer anderen Schule und kann hier nicht verwendet werden.";

fn ad(browse_roots: Value) -> Value {
    json!({ "Auth": { "Ad": { "Host": "127.0.0.1", "BaseDn": BASE, "BrowseRoots": browse_roots } } })
}

/// Zusätzliche Wurzeln, die eine andere Schule betreffen, kommen nicht in die Liste der Bereiche
#[tokio::test(flavor = "multi_thread")]
async fn browse_roots_leave_out_other_schools() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m9roots").await;
    let roots = json!([
        "OU=Gruppen,DC=schule,DC=example",
        "OU=222222,OU=Schulen,DC=schule,DC=example",
        "OU=333333,OU=Verwaltung,DC=schule,DC=example"
    ]);
    let mut a = admin(&mut env, ad(roots)).await;
    seed(&env.db).await;
    let mut eins = lib_admin(&env, &mut a, "bib.eins", "111111").await;
    let mut zwei = lib_admin(&env, &mut a, "bib.zwei", "222222").await;

    // Schule 111111: eigene OU und die gemeinsame Gruppen-OU – nicht die OU von 222222 und nicht die „333333“-OU
    let r = eins.get("/api/perms/directory?pick=ou").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["multiRoot"], true, "{}", r.text);
    let mut got = dns(&r);
    got.sort();
    assert_eq!(got, vec!["OU=111111,OU=Schulen,DC=schule,DC=example".to_string(), "OU=Gruppen,DC=schule,DC=example".to_string()], "{}", r.text);

    // Schule 222222: ihre eigene OU, auch wenn sie bei 111111 als Wurzel entfällt
    let r = zwei.get("/api/perms/directory?pick=ou").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let got = dns(&r);
    assert!(got.contains(&"OU=222222,OU=Schulen,DC=schule,DC=example".to_string()), "{}", r.text);
    assert!(!got.iter().any(|d| d.contains("OU=111111")), "{}", r.text);

    env.finish().await;
}

/// Navigieren in den Bereich einer anderen Schule: 403 – unabhängig davon, ob deren OU eingetragen ist oder nur wie die Schulnummer heißt
#[tokio::test(flavor = "multi_thread")]
async fn browse_navigation_blocks_other_schools() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m9nav").await;
    // „Schulen“ enthält alle Schul-OUs, „Gruppen“ eine OU je Schulnummer
    let mut a = admin(&mut env, ad(json!(["OU=Schulen,DC=schule,DC=example", "OU=Gruppen,DC=schule,DC=example"]))).await;
    seed(&env.db).await;
    let mut eins = lib_admin(&env, &mut a, "bib.eins", "111111").await;

    let q = |dn: &str, extra: &str| format!("/api/perms/directory?pick=ou&dn={}{extra}", percent_encoding::utf8_percent_encode(dn, percent_encoding::NON_ALPHANUMERIC));

    // Eingetragene Schul-OU einer anderen Schule, ihre Unterordner, auch mit anderer Schreibweise und Suche darin
    for dn in [
        "OU=222222,OU=Schulen,DC=schule,DC=example",
        "OU=Lehrer,OU=222222,OU=Schulen,DC=schule,DC=example",
        "ou=222222, ou=schulen, dc=SCHULE, dc=example",
    ] {
        let r = eins.get(&q(dn, "")).await;
        assert_eq!(err(&r), (403, OTHER_SCHOOL.into(), "".into()), "{dn}");
        let r = eins.get(&q(dn, "&q=lehrer")).await;
        assert_eq!(err(&r).0, 403, "{dn}");
    }
    // OU, die wie die Schulnummer einer anderen Schule heißt (auch für die Schule ohne eingetragene OU), in der gemeinsamen Gruppen-OU
    for dn in ["OU=222222,OU=Gruppen,DC=schule,DC=example", "OU=333333,OU=Gruppen,DC=schule,DC=example", "OU=Lehrer,OU=333333,OU=Gruppen,DC=schule,DC=example"] {
        let r = eins.get(&q(dn, "")).await;
        assert_eq!(err(&r), (403, OTHER_SCHOOL.into(), "".into()), "{dn}");
    }
    // Außerhalb aller freigegebenen Bereiche bleibt es bei der bisherigen Meldung
    let r = eins.get(&q("OU=Verwaltung,DC=schule,DC=example", "")).await;
    assert_eq!(err(&r), (403, NOT_FREE.into(), "".into()));

    // Eigene OU, die gemeinsame Gruppen-OU und die OU der eigenen Schulnummer darin: die Sperre greift nicht; erst das (hier nicht
    // erreichbare) AD antwortet – mit 503 statt 403
    for dn in [
        "OU=111111,OU=Schulen,DC=schule,DC=example",
        "OU=Lehrer,OU=111111,OU=Schulen,DC=schule,DC=example",
        "OU=Gruppen,DC=schule,DC=example",
        "OU=111111,OU=Gruppen,DC=schule,DC=example",
    ] {
        let r = eins.get(&q(dn, "")).await;
        assert_eq!(r.status, 503, "{dn}: {}", r.text);
    }

    // Die Schulträger-Administration ist nicht beschränkt (hier ebenfalls erst das AD: 503)
    let r = a.get(&q("OU=222222,OU=Schulen,DC=schule,DC=example", "").replace("/api/perms/", "/api/admin/")).await;
    assert_eq!(r.status, 503, "{}", r.text);

    env.finish().await;
}

/// AD-Gruppen aus dem Bereich einer anderen Schule können Bibliotheksadmins nicht berechtigen (auch nicht per Handeingabe)
#[tokio::test(flavor = "multi_thread")]
async fn adgroup_of_other_school_is_refused() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m9adgroup").await;
    let mut a = admin(&mut env, ad(json!(["OU=Gruppen,DC=schule,DC=example"]))).await;
    seed(&env.db).await;
    let mut eins = lib_admin(&env, &mut a, "bib.eins", "111111").await;
    let body = |dn: &str| json!({"subjectType": "adgroup", "subjectKey": dn, "permissions": ["items.view"]});

    for dn in [
        "CN=Lehrer,OU=222222,OU=Schulen,DC=schule,DC=example",
        "cn=Lehrer, ou=222222 ,ou=Schulen,dc=schule,dc=example",
        "CN=Lehrer,OU=333333,OU=Gruppen,DC=schule,DC=example",
    ] {
        let r = eins.put("/api/perms/subject", body(dn)).await;
        assert_eq!(err(&r), (403, OTHER_GROUP.into(), "forbidden".into()), "{dn}");
    }
    // Weiter wie bisher: Format-Prüfung zuerst
    let r = eins.put("/api/perms/subject", body("Lehrer")).await;
    assert_eq!(r.status, 400, "{}", r.text);
    // Eigene Schule und gemeinsame Gruppen-OU gehen
    for dn in ["CN=Lehrer,OU=111111,OU=Schulen,DC=schule,DC=example", "CN=Medien,OU=Gruppen,DC=schule,DC=example", "CN=Eltern,OU=111111,OU=Gruppen,DC=schule,DC=example"] {
        let r = eins.put("/api/perms/subject", body(dn)).await;
        assert_eq!(r.status, 200, "{dn}: {}", r.text);
        assert_eq!(r.json["added"], 1, "{}", r.text);
    }
    // Die Schulträger-Administration ist nicht beschränkt
    let foreign_dn = "CN=Lehrer,OU=222222,OU=Schulen,DC=schule,DC=example";
    let r = a.put("/api/perms/subject", body(foreign_dn)).await;
    assert_eq!(r.status, 200, "{}", r.text);

    let n: i64 = db_client(&env.db).await.query_one("SELECT count(*) FROM perm_grants WHERE subject_type = 'adgroup'", &[]).await.unwrap().get(0);
    assert_eq!(n, 4, "verweigerte Gruppen dürfen nicht gespeichert sein");
    let foreign_grants = "SELECT count(*) FROM perm_grants WHERE subject_type = 'adgroup' AND tenant_id = '111111' AND subject_key LIKE '%ou=222222%'";
    let n: i64 = db_client(&env.db).await.query_one(foreign_grants, &[]).await.unwrap().get(0);
    assert_eq!(n, 1, "nur die Eintragung der Schulträger-Administration");

    // Eine solche Gruppe darf der Bibliotheksadmin nicht um Rechte erweitern (auch nicht zusammen mit einem Entzug) – wohl aber entziehen
    let r = eins.put("/api/perms/subject", json!({"subjectType": "adgroup", "subjectKey": foreign_dn, "permissions": ["items.view", "items.edit"]})).await;
    assert_eq!(err(&r), (403, OTHER_GROUP.into(), "forbidden".into()));
    let r = eins.put("/api/perms/subject", json!({"subjectType": "adgroup", "subjectKey": foreign_dn, "permissions": ["reports.view"]})).await;
    assert_eq!(err(&r), (403, OTHER_GROUP.into(), "forbidden".into()));
    let n: i64 = db_client(&env.db).await.query_one(foreign_grants, &[]).await.unwrap().get(0);
    assert_eq!(n, 1, "abgelehnte Änderung darf nichts ändern");
    let r = eins.put("/api/perms/subject", json!({"subjectType": "adgroup", "subjectKey": foreign_dn, "permissions": []})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!((r.json["added"].as_i64(), r.json["removed"].as_i64()), (Some(0), Some(1)), "{}", r.text);
    let n: i64 = db_client(&env.db).await.query_one(foreign_grants, &[]).await.unwrap().get(0);
    assert_eq!(n, 0);

    env.finish().await;
}
