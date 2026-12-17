//! Metadaten-Manager: Die Schulträger-Administration übernimmt Abgleichsergebnisse, offene Vorschläge und neue Titelbilder
//! direkt, ohne Zustimmung der Schulen. Bibliotheksadmins reichen weiterhin Vorschläge ein, die alle Schulen mit dem Titel bestätigen.

mod common;
use common::*;
use serde_json::{json, Value};

const PW: &str = "Sehr-Geheimes-Kennwort-42";

/// Zwei Schulen mit je einem Exemplar desselben gemeinsamen Katalogsatzes (Buch, Abgleich eingeschaltet), Abgleichsergebnis mit
/// zwei Unterschieden und zwei Bildern; das Buch hat schon das Titelbild 1.
async fn seed(db: &str) -> i64 {
    let c = db_client(db).await;
    c.batch_execute(
        "INSERT INTO tenants (id, name, short_name) VALUES ('111111', 'Schule Eins', 'Eins'), ('222222', 'Schule Zwei', 'Zwei');
         UPDATE item_kinds SET meta_sync = true WHERE key = 'book';
         INSERT INTO images (sha256, content_type, byte_size, data) VALUES
           (repeat('a', 64), 'image/png', 1, '\\x00'), (repeat('b', 64), 'image/png', 1, '\\x00');",
    )
    .await
    .unwrap();
    let id: i64 = c
        .query_one(
            "INSERT INTO meta_records (item_type, title, creator, isbn, cover_id) VALUES ('book', 'Das Testbuch', 'Erika Muster', '9783161484100', (SELECT min(id) FROM images)) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    c.execute("INSERT INTO items (inv_no, tenant_id, item_type, meta_id) VALUES ('T1-1', '111111', 'book', $1), ('T2-1', '222222', 'book', $1)", &[&id])
        .await
        .unwrap();
    c.execute(
        "INSERT INTO meta_sync_results (record_id, status, fields, sources, sig)
         VALUES ($1, 'diff', '{\"publisher\": {\"current\": null, \"external\": \"Verlag Neu\"}, \"description\": {\"current\": null, \"external\": \"Ein Klappentext.\"}}'::jsonb, '{Testquelle}',
                 md5('{\"publisher\": {\"current\": null, \"external\": \"Verlag Neu\"}, \"description\": {\"current\": null, \"external\": \"Ein Klappentext.\"}}'))",
        &[&id],
    )
    .await
    .unwrap();
    id
}

/// Einrichtungskonto → lokales Schulträger-Konto → angemeldeter Client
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

/// Schalter `AdminVotesForSchools` aus: die Schulträger-Administration darf dann nicht mehr für eine Schule abstimmen
fn no_admin_votes() -> Value {
    json!({ "Library": { "Metadata": { "Sync": { "AdminVotesForSchools": false } } } })
}

async fn text_of(db: &str, sql: &str, id: i64) -> String {
    let c = db_client(db).await;
    let row = c.query_one(sql, &[&id]).await.unwrap();
    row.try_get::<_, Option<String>>(0).unwrap().unwrap_or_default()
}

async fn count(db: &str, sql: &str, id: i64) -> i64 {
    db_client(db).await.query_one(sql, &[&id]).await.unwrap().get(0)
}

/// Die Schulträger-Administration übernimmt Angaben aus dem Abgleich sofort: kein Vorschlag, keine Abstimmung, die übrigen Unterschiede bleiben offen
#[tokio::test(flavor = "multi_thread")]
async fn admin_applies_sync_result_directly() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m10sync").await;
    let mut a = admin(&mut env, no_admin_votes()).await;
    // Erst das Einrichtungskonto anlegen (nur in einer frischen Datenbank), dann die Beispieldaten einspielen
    let id = seed(&env.db).await;

    let r = a.post("/api/meta/sync/propose", json!({"recordId": id, "fields": ["publisher"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["applied"], json!(true), "{}", r.text);
    assert_eq!(r.json["direct"], json!(true), "{}", r.text);
    assert!(r.json["proposalId"].is_null(), "{}", r.text);

    assert_eq!(text_of(&env.db, "SELECT publisher FROM meta_records WHERE id = $1", id).await, "Verlag Neu");
    assert_eq!(count(&env.db, "SELECT version::bigint FROM meta_records WHERE id = $1", id).await, 2);
    assert_eq!(count(&env.db, "SELECT count(*) FROM meta_changes WHERE record_id = $1", id).await, 0, "es darf kein Vorschlag entstehen");
    // Die übernommene Angabe ist aus dem Abgleichsergebnis verschwunden, die andere bleibt
    assert_eq!(count(&env.db, "SELECT count(*) FROM meta_sync_results WHERE record_id = $1 AND status = 'diff' AND fields ? 'publisher'", id).await, 0);
    assert_eq!(count(&env.db, "SELECT count(*) FROM meta_sync_results WHERE record_id = $1 AND status = 'diff' AND fields ? 'description'", id).await, 1);

    // Auch das Rest-Ergebnis lässt sich direkt übernehmen; danach gibt es keine Unterschiede mehr
    let r = a.post("/api/meta/sync/propose", json!({"recordId": id, "fields": ["description"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(text_of(&env.db, "SELECT description FROM meta_records WHERE id = $1", id).await, "Ein Klappentext.");
    assert_eq!(text_of(&env.db, "SELECT status FROM meta_sync_results WHERE record_id = $1", id).await, "same");
    // Nachvollziehbar im Protokoll
    assert_eq!(count(&env.db, "SELECT count(*) FROM audit_log WHERE action = 'meta.update' AND target = $1::bigint::text", id).await, 2);
    env.finish().await;
}

/// Bibliotheksadmins reichen weiterhin einen Vorschlag ein; ein offener Vorschlag lässt sich von der Schulträger-Administration
/// auch ohne Zustimmung der Schulen übernehmen oder ablehnen, selbst wenn sie nicht für Schulen abstimmen darf
#[tokio::test(flavor = "multi_thread")]
async fn library_admin_proposes_and_admin_decides_alone() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m10prop").await;
    let mut a = admin(&mut env, no_admin_votes()).await;
    // Erst das Einrichtungskonto anlegen (nur in einer frischen Datenbank), dann die Beispieldaten einspielen
    let id = seed(&env.db).await;
    let mut l1 = lib_admin(&env, &mut a, "Lehrer.Eins", "111111").await;
    let mut l2 = lib_admin(&env, &mut a, "Lehrer.Zwei", "222222").await;

    let r = l1.post("/api/meta/sync/propose", json!({"recordId": id, "fields": ["publisher"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["applied"], json!(false), "{}", r.text);
    let prop = r.json["proposalId"].as_i64().unwrap_or_else(|| panic!("{}", r.text));
    assert_eq!(text_of(&env.db, "SELECT publisher FROM meta_records WHERE id = $1", id).await, "", "ohne Zustimmung der anderen Schule bleibt alles beim Alten");

    // Die andere Schule darf nicht ohne ihre eigene Zustimmung für alle übernehmen
    let r = l2.post(&format!("/api/meta/changes/{prop}/approve"), json!({"direct": true})).await;
    assert_eq!(r.status, 403, "{}", r.text);
    assert_eq!(count(&env.db, "SELECT count(*) FROM meta_changes WHERE id = $1 AND status = 'pending'", prop).await, 1);

    // Die Schulträger-Administration sieht den Vorschlag zur Entscheidung und übernimmt ihn allein
    let r = a.get("/api/meta/changes?view=review").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let ch = r.json["changes"].as_array().unwrap().iter().find(|c| c["id"].as_i64() == Some(prop)).unwrap_or_else(|| panic!("{}", r.text)).clone();
    assert_eq!(ch["canDecide"], json!(true), "{}", r.text);
    let r = a.post(&format!("/api/meta/changes/{prop}/approve"), json!({"direct": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["applied"], json!(true), "{}", r.text);
    assert_eq!(text_of(&env.db, "SELECT publisher FROM meta_records WHERE id = $1", id).await, "Verlag Neu");
    assert_eq!(text_of(&env.db, "SELECT status FROM meta_changes WHERE id = $1", prop).await, "approved");
    assert!(text_of(&env.db, "SELECT decision_note FROM meta_changes WHERE id = $1", prop).await.contains("ohne Zustimmung der Schulen"));

    // Zweiter Vorschlag: ablehnen darf die Schulträger-Administration ebenfalls
    let r = l1.post("/api/meta/sync/propose", json!({"recordId": id, "fields": ["description"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let prop2 = r.json["proposalId"].as_i64().unwrap_or_else(|| panic!("{}", r.text));
    let r = a.post(&format!("/api/meta/changes/{prop2}/reject"), json!({"note": "nicht gewünscht"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(text_of(&env.db, "SELECT status FROM meta_changes WHERE id = $1", prop2).await, "rejected");
    assert_eq!(text_of(&env.db, "SELECT description FROM meta_records WHERE id = $1", id).await, "");
    env.finish().await;
}

/// Ein offener Vorschlag wird durch eine direkte Änderung der Schulträger-Administration ersetzt
#[tokio::test(flavor = "multi_thread")]
async fn direct_change_supersedes_open_proposal() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m10supers").await;
    let mut a = admin(&mut env, no_admin_votes()).await;
    // Erst das Einrichtungskonto anlegen (nur in einer frischen Datenbank), dann die Beispieldaten einspielen
    let id = seed(&env.db).await;
    let mut l1 = lib_admin(&env, &mut a, "Lehrer.Eins", "111111").await;

    let r = l1.post("/api/meta/sync/propose", json!({"recordId": id, "fields": ["description"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let prop = r.json["proposalId"].as_i64().unwrap_or_else(|| panic!("{}", r.text));
    // Für Bibliotheksadmins gilt: nur ein offener Vorschlag je Titel
    let r = l1.post("/api/meta/sync/propose", json!({"recordId": id, "fields": ["publisher"]})).await;
    assert_eq!(r.status, 409, "{}", r.text);

    let r = a.post("/api/meta/sync/propose", json!({"recordId": id, "fields": ["publisher"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["direct"], json!(true), "{}", r.text);
    assert_eq!(text_of(&env.db, "SELECT status FROM meta_changes WHERE id = $1", prop).await, "superseded");
    assert_eq!(text_of(&env.db, "SELECT publisher FROM meta_records WHERE id = $1", id).await, "Verlag Neu");
    // Die nicht übernommene Angabe bleibt im Abgleichsergebnis
    assert_eq!(count(&env.db, "SELECT count(*) FROM meta_sync_results WHERE record_id = $1 AND status = 'diff' AND fields ? 'description'", id).await, 1);
    env.finish().await;
}

/// Titelbild ersetzen: Schulträger sofort, Bibliotheksadmin als Vorschlag
#[tokio::test(flavor = "multi_thread")]
async fn admin_replaces_cover_directly() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m10cover").await;
    let mut a = admin(&mut env, no_admin_votes()).await;
    // Erst das Einrichtungskonto anlegen (nur in einer frischen Datenbank), dann die Beispieldaten einspielen
    let id = seed(&env.db).await;
    let mut l1 = lib_admin(&env, &mut a, "Lehrer.Eins", "111111").await;
    let img2: i64 = db_client(&env.db).await.query_one("SELECT max(id) FROM images", &[]).await.unwrap().get(0);
    let img1: i64 = db_client(&env.db).await.query_one("SELECT min(id) FROM images", &[]).await.unwrap().get(0);

    // Bibliotheksadmin: Vorschlag, das Bild bleibt
    let r = l1.post("/api/meta/covers/set", json!({"recordId": id, "imageId": img2})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["mode"], json!("proposed"), "{}", r.text);
    assert_eq!(count(&env.db, "SELECT cover_id FROM meta_records WHERE id = $1", id).await, img1);

    // Schulträger: sofort ersetzt, der offene Vorschlag ist erledigt
    let r = a.post("/api/meta/covers/set", json!({"recordId": id, "imageId": img2})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["applied"], json!(true), "{}", r.text);
    assert_eq!(r.json["direct"], json!(true), "{}", r.text);
    assert_eq!(count(&env.db, "SELECT cover_id FROM meta_records WHERE id = $1", id).await, img2);
    assert_eq!(count(&env.db, "SELECT count(*) FROM meta_changes WHERE record_id = $1 AND status = 'pending'", id).await, 0);
    env.finish().await;
}
