//! Metadaten-Manager: Katalogsätze von Hand bearbeiten (Liste, Einzelansicht, Vorschläge der Quellen, Speichern).
//! Schulträger-Administration ändert direkt; Bibliotheksadmins reichen einen Vorschlag ein, den alle Schulen mit dem Titel bestätigen.
//! Das Titelbild wird mit den Angaben gespeichert (`fields.coverId`); ein erstes Titelbild gilt sofort.

mod common;
use common::*;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PW: &str = "Sehr-Geheimes-Kennwort-42";

/// Katalogsatz im MARCXML-Format, wie ihn eine SRU-Quelle liefert
fn marc(isbn: &str, title: &str, publisher: &str, year: &str, subject: &str, summary: &str) -> String {
    let isbn_f = if isbn.is_empty() { String::new() } else { format!("<datafield tag=\"020\" ind1=\" \" ind2=\" \"><subfield code=\"a\">{isbn}</subfield></datafield>") };
    format!(
        "<record><leader>00000nam a2200000 a 4500</leader>{isbn_f}\
<datafield tag=\"100\" ind1=\"1\" ind2=\" \"><subfield code=\"a\">Muster, Erika</subfield></datafield>\
<datafield tag=\"245\" ind1=\"1\" ind2=\"0\"><subfield code=\"a\">{title}</subfield></datafield>\
<datafield tag=\"264\" ind1=\" \" ind2=\"1\"><subfield code=\"b\">{publisher}</subfield><subfield code=\"c\">{year}</subfield></datafield>\
<datafield tag=\"650\" ind1=\" \" ind2=\"7\"><subfield code=\"a\">{subject}</subfield></datafield>\
<datafield tag=\"520\" ind1=\" \" ind2=\" \"><subfield code=\"a\">{summary}</subfield></datafield></record>"
    )
}

/// Kleiner SRU-Dienst auf 127.0.0.1, der auf jede Anfrage dieselben Sätze liefert; gibt den Port zurück
async fn fake_sru(records: Vec<String>) -> u16 {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><searchRetrieveResponse xmlns=\"http://www.loc.gov/zing/srw/\"><version>1.1</version><numberOfRecords>{}</numberOfRecords><records>{}</records></searchRetrieveResponse>",
        records.len(),
        records.iter().map(|r| format!("<record><recordSchema>marcxml</recordSchema><recordData>{}</recordData></record>", r.replace("<record>", "<record xmlns=\"http://www.loc.gov/MARC21/slim\">"))).collect::<String>()
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { break };
            let body = body.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16384];
                let _ = s.read(&mut buf).await;
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: text/xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                let _ = s.write_all(resp.as_bytes()).await;
                let _ = s.shutdown().await;
            });
        }
    });
    port
}

/// Konfiguration mit der Fake-Quelle `fake` (nur für Bücher) und `mag` (nur für Zeitschriften, derselbe Dienst)
fn sources_cfg(port: u16) -> Value {
    let url = format!("http://127.0.0.1:{port}/sru");
    json!({ "Library": { "Metadata": { "Cache": { "Enabled": false }, "Sources": [
        { "Id": "fake", "Label": "Testkatalog (SRU)", "Protocol": "SRU", "Url": url, "Version": "1.1", "RecordSchema": "marcxml", "Dialect": "k10plus", "Types": ["book"], "Enabled": true },
        { "Id": "mag", "Label": "Zeitschriftenkatalog (SRU)", "Protocol": "SRU", "Url": url, "Version": "1.1", "RecordSchema": "marcxml", "Dialect": "k10plus", "Types": ["magazine"], "Enabled": true }
    ] } } })
}

struct Seed {
    /// gemeinsam, Exemplare in beiden Schulen, mit ISBN
    shared: i64,
    /// gemeinsam, nur Schule Eins, ohne Kennung
    only_one: i64,
    /// Satz einer einzelnen Schule (nicht gemeinsam)
    private: i64,
}

async fn seed(db: &str) -> Seed {
    let c = db_client(db).await;
    c.batch_execute("INSERT INTO tenants (id, name, short_name) VALUES ('111111', 'Schule Eins', 'Eins'), ('222222', 'Schule Zwei', 'Zwei');").await.unwrap();
    let shared: i64 = c
        .query_one("INSERT INTO meta_records (item_type, title, creator, isbn, publisher) VALUES ('book', 'Das Testbuch', 'Erika Muster', '9783161484100', 'Alter Verlag') RETURNING id", &[])
        .await
        .unwrap()
        .get(0);
    let only_one: i64 = c.query_one("INSERT INTO meta_records (item_type, title) VALUES ('book', 'Das Testbuch') RETURNING id", &[]).await.unwrap().get(0);
    let private: i64 = c.query_one("INSERT INTO meta_records (tenant_id, item_type, title) VALUES ('111111', 'book', 'Nur für uns') RETURNING id", &[]).await.unwrap().get(0);
    c.execute(
        "INSERT INTO items (inv_no, tenant_id, item_type, meta_id) VALUES ('T1-1', '111111', 'book', $1), ('T2-1', '222222', 'book', $1), ('T1-2', '111111', 'book', $2), ('T1-3', '111111', 'book', $3)",
        &[&shared, &only_one, &private],
    )
    .await
    .unwrap();
    Seed { shared, only_one, private }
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

async fn text_of(db: &str, sql: &str, id: i64) -> String {
    let row = db_client(db).await.query_one(sql, &[&id]).await.unwrap();
    row.try_get::<_, Option<String>>(0).unwrap().unwrap_or_default()
}

async fn count(db: &str, sql: &str, id: i64) -> i64 {
    db_client(db).await.query_one(sql, &[&id]).await.unwrap().get(0)
}

fn ids(r: &Resp) -> Vec<i64> {
    r.json["records"].as_array().unwrap_or_else(|| panic!("{}", r.text)).iter().map(|x| x["id"].as_i64().unwrap()).collect()
}

/// Liste und Einzelansicht zeigen nur gemeinsame Sätze, von denen die Schule Exemplare hat
#[tokio::test(flavor = "multi_thread")]
async fn list_and_get_respect_scope() {
    if !db_available() {
        return;
    }
    let port = fake_sru(vec![]).await;
    let mut env = TestEnv::new("m14scope").await;
    let mut a = admin(&mut env, sources_cfg(port)).await;
    let s = seed(&env.db).await;
    let mut l1 = lib_admin(&env, &mut a, "Lehrer.Eins", "111111").await;
    let mut l2 = lib_admin(&env, &mut a, "Lehrer.Zwei", "222222").await;

    // Schule Eins: beide gemeinsamen Sätze, nicht der eigene (nicht gemeinsame) Satz
    let r = l1.get("/api/meta/records").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let mut got = ids(&r);
    got.sort();
    assert_eq!(got, vec![s.shared, s.only_one]);
    assert_eq!(r.json["counts"]["all"], json!(2), "{}", r.text);
    assert_eq!(r.json["counts"]["noSummary"], json!(2), "{}", r.text);
    assert_eq!(r.json["counts"]["noIdent"], json!(1), "{}", r.text);
    // Schule Zwei: nur den Satz, von dem sie Exemplare hat
    let r = l2.get("/api/meta/records").await;
    assert_eq!(ids(&r), vec![s.shared]);
    // Ansichten und Suche
    let r = l1.get("/api/meta/records?view=noident").await;
    assert_eq!(ids(&r), vec![s.only_one]);
    let r = l1.get("/api/meta/records?q=9783161484100").await;
    assert_eq!(ids(&r), vec![s.shared], "{}", r.text);
    assert_eq!(l1.get("/api/meta/records?kind=nix").await.status, 400);
    // Schulträger sieht mit „alle Schulen“ alles Gemeinsame
    let r = a.get("/api/meta/records?tenant=all").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["total"], json!(2), "{}", r.text);

    // Einzelansicht
    let r = l1.get(&format!("/api/meta/records/{}", s.shared)).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["record"]["title"], json!("Das Testbuch"));
    assert_eq!(r.json["record"]["version"], json!(1));
    assert_eq!(r.json["usage"], json!({"copies": 2, "ownCopies": 1, "schools": 2}), "{}", r.text);
    assert_eq!(r.json["direct"], json!(false));
    assert_eq!(r.json["limits"]["title"], json!(300));
    assert_eq!(r.json["sources"], json!([{"id": "fake", "label": "Testkatalog", "protocol": "SRU"}]), "{}", r.text);
    assert_eq!(r.json["query"]["mode"], json!("isbn"));
    assert_eq!(r.json["query"]["query"], json!("9783161484100"));
    let r = a.get(&format!("/api/meta/records/{}", s.shared)).await;
    assert_eq!(r.json["direct"], json!(true), "{}", r.text);
    // Satz ohne Kennung: Vorgabe ist der Titel
    let r = l1.get(&format!("/api/meta/records/{}", s.only_one)).await;
    assert_eq!(r.json["query"]["mode"], json!("title"), "{}", r.text);

    // Fremder Satz, nicht gemeinsamer Satz, unbekannter Satz
    assert_eq!(l2.get(&format!("/api/meta/records/{}", s.only_one)).await.status, 403);
    assert_eq!(a.get(&format!("/api/meta/records/{}", s.private)).await.status, 403, "Schulträger: ohne Mandant keine Exemplare im Geltungsbereich");
    assert_eq!(l1.get(&format!("/api/meta/records/{}", s.private)).await.status, 409);
    assert_eq!(l1.get("/api/meta/records/999999").await.status, 403);
    env.finish().await;
}

/// Die Quelle liefert Treffer, Feld für Feld mit dem Satz verglichen; der Treffer mit passender Kennung steht vorn
#[tokio::test(flavor = "multi_thread")]
async fn suggest_compares_fields_with_source() {
    if !db_available() {
        return;
    }
    let port = fake_sru(vec![
        marc("9780000000002", "Ein ganz anderes Buch", "Fremdverlag", "2001", "Fremd", "Ein anderer Klappentext."),
        marc("9783161484100", "Das Testbuch", "Neuer Verlag", "2010", "Natur; Tiere", "Ein ausführlicher Klappentext."),
    ])
    .await;
    let mut env = TestEnv::new("m14suggest").await;
    let mut a = admin(&mut env, sources_cfg(port)).await;
    let s = seed(&env.db).await;
    let mut l1 = lib_admin(&env, &mut a, "Lehrer.Eins", "111111").await;
    let mut l2 = lib_admin(&env, &mut a, "Lehrer.Zwei", "222222").await;

    // Satz mit ISBN: Standardabfrage über die Kennung; der passende Treffer kommt zuerst, obwohl die Quelle ihn an zweiter Stelle liefert
    let r = l1.post(&format!("/api/meta/records/{}/suggest", s.shared), json!({"source": "fake"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["mode"], json!("isbn"), "{}", r.text);
    assert_eq!(r.json["defaulted"], json!(true));
    let hits = r.json["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 2, "{}", r.text);
    assert_eq!(hits[0]["match"], json!("identifier"), "{}", r.text);
    assert_eq!(hits[0]["title"], json!("Das Testbuch"));
    assert_eq!(hits[0]["source"], json!("Testkatalog"));
    assert_eq!(hits[1]["match"], json!("text"));
    // Vergleich: Titel gleich, Verlag weicht ab, Jahr/Schlagwörter/Beschreibung füllen Lücken, Reihe: nichts von der Quelle
    let st = &hits[0]["states"];
    assert_eq!(st["title"], json!("same"), "{}", r.text);
    assert_eq!(st["publisher"], json!("diff"), "{}", r.text);
    assert_eq!(st["pubYear"], json!("fill"), "{}", r.text);
    assert_eq!(st["subjects"], json!("fill"), "{}", r.text);
    assert_eq!(st["description"], json!("fill"), "{}", r.text);
    assert!(st.get("series").is_none(), "{}", r.text);
    assert_eq!(hits[0]["values"]["publisher"], json!("Neuer Verlag"));
    assert_eq!(hits[0]["values"]["pubYear"], json!("2010"));
    assert_eq!(hits[0]["fill"], json!(3), "{}", r.text);
    assert_eq!(hits[0]["diff"], json!(1), "{}", r.text);

    // Satz ohne Kennung: Abfrage über den Titel; die Treffer haben Kennungen, die der Satz nicht hat → nur Textübereinstimmung,
    // der Treffer mit gleichem Titel steht vor dem mit anderem Titel
    let r = l1.post(&format!("/api/meta/records/{}/suggest", s.only_one), json!({"source": "fake"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["mode"], json!("title"), "{}", r.text);
    let hits = r.json["hits"].as_array().unwrap();
    assert_eq!(hits[0]["title"], json!("Das Testbuch"), "{}", r.text);
    assert_eq!(hits[0]["match"], json!("text"));
    assert_eq!(hits[1]["title"], json!("Ein ganz anderes Buch"));
    // Eigene Abfrage statt der Vorgabe
    let r = l1.post(&format!("/api/meta/records/{}/suggest", s.only_one), json!({"source": "fake", "mode": "title", "query": "Testbuch Muster", "author": "Muster"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["defaulted"], json!(false));
    assert_eq!(r.json["query"], json!("Testbuch Muster"));

    // Fehler
    let p = format!("/api/meta/records/{}/suggest", s.shared);
    assert_eq!(l1.post(&p, json!({"source": "gibtsnicht"})).await.status, 404);
    assert_eq!(l1.post(&p, json!({"source": "mag"})).await.status, 409, "Quelle nur für Zeitschriften");
    assert_eq!(l1.post(&p, json!({})).await.status, 400);
    assert_eq!(l1.post(&p, json!({"source": "fake", "query": "x"})).await.status, 400);
    assert_eq!(l1.post(&p, json!({"source": "fake", "mode": "quatsch", "query": "abc"})).await.status, 400);
    assert_eq!(l2.post(&format!("/api/meta/records/{}/suggest", s.only_one), json!({"source": "fake"})).await.status, 403);
    // Die Abfrage verändert nichts
    assert_eq!(count(&env.db, "SELECT version::bigint FROM meta_records WHERE id = $1", s.shared).await, 1);
    env.finish().await;
}

/// Schulträger-Administration ändert direkt: Version +1, kein Vorschlag, Protokoll mit Quellen; ein offener Vorschlag gilt als ersetzt
#[tokio::test(flavor = "multi_thread")]
async fn admin_saves_directly() {
    if !db_available() {
        return;
    }
    let port = fake_sru(vec![]).await;
    let mut env = TestEnv::new("m14admin").await;
    let mut a = admin(&mut env, sources_cfg(port)).await;
    let s = seed(&env.db).await;
    let mut l1 = lib_admin(&env, &mut a, "Lehrer.Eins", "111111").await;
    let _ = a.post("/api/session/tenant", json!({"tenantId": "all"})).await;
    let url = format!("/api/meta/records/{}", s.shared);

    // Offener Vorschlag der Schule Eins, der durch die direkte Änderung ersetzt wird
    let r = l1.put(&url, json!({"version": 1, "fields": {"edition": "2. Auflage"}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let prop = r.json["proposalId"].as_i64().unwrap_or_else(|| panic!("{}", r.text));

    let r = a
        .put(&url, json!({"version": 1, "fields": {"title": "  Das neue Testbuch ", "publisher": "Neuer Verlag", "pubYear": 2010, "creator": "", "subjects": "Natur; Tiere"}, "sources": ["Testkatalog", "Open Library"]}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["applied"], json!(true));
    assert_eq!(r.json["direct"], json!(true));
    let mut f: Vec<String> = r.json["fields"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
    f.sort();
    assert_eq!(f, vec!["creator", "pubYear", "publisher", "subjects", "title"], "{}", r.text);
    assert_eq!(r.json["record"]["version"], json!(2));
    assert_eq!(text_of(&env.db, "SELECT title FROM meta_records WHERE id = $1", s.shared).await, "Das neue Testbuch");
    assert_eq!(text_of(&env.db, "SELECT publisher FROM meta_records WHERE id = $1", s.shared).await, "Neuer Verlag");
    assert_eq!(text_of(&env.db, "SELECT pub_year FROM meta_records WHERE id = $1", s.shared).await, "2010");
    assert_eq!(count(&env.db, "SELECT count(*) FROM meta_records WHERE id = $1 AND creator IS NULL", s.shared).await, 1, "leer = Feld löschen");
    assert_eq!(text_of(&env.db, "SELECT isbn FROM meta_records WHERE id = $1", s.shared).await, "9783161484100", "Kennung bleibt");
    assert_eq!(text_of(&env.db, "SELECT status FROM meta_changes WHERE id = $1", prop).await, "superseded");
    assert_eq!(count(&env.db, "SELECT count(*) FROM audit_log WHERE action = 'meta.update' AND target = $1::bigint::text AND details::text LIKE '%manual%' AND details::text LIKE '%Open Library%'", s.shared).await, 1);

    // Nichts geändert: kein Versionssprung
    let r = a.put(&url, json!({"version": 2, "fields": {"publisher": "Neuer Verlag", "title": "Das neue Testbuch"}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["unchanged"], json!(true), "{}", r.text);
    assert_eq!(count(&env.db, "SELECT version::bigint FROM meta_records WHERE id = $1", s.shared).await, 2);

    // Veraltete Version → 409 mit Kennung
    let r = a.put(&url, json!({"version": 1, "fields": {"series": "Neue Reihe"}})).await;
    assert_eq!(r.status, 409, "{}", r.text);
    assert_eq!(r.json["code"], json!("meta_changed"), "{}", r.text);

    // Ungültige Eingaben
    for (body, why) in [
        (json!({"version": 2, "fields": {"title": ""}}), "leerer Titel"),
        (json!({"version": 2, "fields": {"pubYear": "99"}}), "Jahr"),
        (json!({"version": 2, "fields": {"isbn": "9783446176454"}}), "Kennung nicht änderbar"),
        (json!({"version": 2, "fields": {"coverId": 987654}}), "Bild nicht vorhanden"),
        (json!({"version": 2, "fields": {"coverId": 0}}), "Titelbild ohne Bild"),
        (json!({"version": 2, "fields": {"coverId": null}}), "Titelbild entfernen"),
        (json!({"version": 2, "fields": {"coverId": "abc"}}), "Titelbild keine Zahl"),
        (json!({"version": 2, "fields": {"subjects": "x".repeat(501)}}), "zu lang"),
        (json!({"version": 2, "fields": {}}), "keine Felder"),
        (json!({"version": 2}), "ohne Felder"),
        (json!({"fields": {"series": "x"}}), "ohne Version"),
        (json!({"version": 2, "fields": {"series": "x"}, "sources": "nein"}), "Quellen ungültig"),
    ] {
        let r = a.put(&url, body).await;
        assert_eq!(r.status, 400, "{why}: {}", r.text);
    }
    assert_eq!(count(&env.db, "SELECT version::bigint FROM meta_records WHERE id = $1", s.shared).await, 2);
    // Nicht gemeinsame Sätze lassen sich hier nicht ändern
    let r = a.put(&format!("/api/meta/records/{}", s.private), json!({"version": 1, "fields": {"series": "x"}})).await;
    assert!(r.status == 403 || r.status == 409, "{}", r.text);
    env.finish().await;
}

/// Bibliotheksadmins reichen einen Vorschlag ein (Quellen mit „Manuell“), den die andere Schule bestätigt; nur ein offener Vorschlag je Titel
#[tokio::test(flavor = "multi_thread")]
async fn library_admin_proposes_edit() {
    if !db_available() {
        return;
    }
    let port = fake_sru(vec![]).await;
    let mut env = TestEnv::new("m14prop").await;
    let mut a = admin(&mut env, sources_cfg(port)).await;
    let s = seed(&env.db).await;
    let mut l1 = lib_admin(&env, &mut a, "Lehrer.Eins", "111111").await;
    let mut l2 = lib_admin(&env, &mut a, "Lehrer.Zwei", "222222").await;
    let url = format!("/api/meta/records/{}", s.shared);

    let r = l1.put(&url, json!({"version": 1, "fields": {"publisher": "Neuer Verlag", "description": "Ein Klappentext."}, "sources": ["Testkatalog"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["applied"], json!(false), "Schule Zwei hat noch nicht bestätigt: {}", r.text);
    assert_eq!(r.json["direct"], json!(false));
    let prop = r.json["proposalId"].as_i64().unwrap_or_else(|| panic!("{}", r.text));
    assert_eq!(r.json["record"]["publisher"], json!("Alter Verlag"), "bis zur Bestätigung gelten die bisherigen Werte");
    assert_eq!(text_of(&env.db, "SELECT origin FROM meta_changes WHERE id = $1", prop).await, "sync");
    assert_eq!(text_of(&env.db, "SELECT array_to_string(sources, '|') FROM meta_changes WHERE id = $1", prop).await, "Manuell|Testkatalog");
    assert_eq!(text_of(&env.db, "SELECT tenant_id FROM meta_changes WHERE id = $1", prop).await, "111111");
    // Die vorschlagende Schule hat mit dem Vorschlag bestätigt
    assert_eq!(count(&env.db, "SELECT count(*) FROM meta_change_votes WHERE change_id = $1 AND tenant_id = '111111'", prop).await, 1);

    // Einzelansicht zeigt den offenen Vorschlag; ein zweiter ist nicht möglich
    let r = l2.get(&url).await;
    assert_eq!(r.json["proposal"]["id"], json!(prop), "{}", r.text);
    assert_eq!(r.json["proposal"]["fields"].as_array().unwrap().len(), 2, "{}", r.text);
    let r = l1.put(&url, json!({"version": 1, "fields": {"series": "Reihe"}})).await;
    assert_eq!(r.status, 409, "{}", r.text);
    let r = l2.put(&url, json!({"version": 1, "fields": {"series": "Reihe"}})).await;
    assert_eq!(r.status, 409, "{}", r.text);
    let r = l1.get("/api/meta/records?view=proposed").await;
    assert_eq!(ids(&r), vec![s.shared], "{}", r.text);

    // Schule Zwei bestätigt → übernommen
    let r = l2.post(&format!("/api/meta/changes/{prop}/approve"), json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["applied"], json!(true), "{}", r.text);
    assert_eq!(text_of(&env.db, "SELECT publisher FROM meta_records WHERE id = $1", s.shared).await, "Neuer Verlag");
    assert_eq!(text_of(&env.db, "SELECT description FROM meta_records WHERE id = $1", s.shared).await, "Ein Klappentext.");
    assert_eq!(count(&env.db, "SELECT version::bigint FROM meta_records WHERE id = $1", s.shared).await, 2);
    // Jetzt ist wieder ein neuer Vorschlag möglich (mit der neuen Version)
    let r = l2.put(&url, json!({"version": 2, "fields": {"series": "Reihe"}})).await;
    assert_eq!(r.status, 200, "{}", r.text);

    // Satz nur einer Schule: gilt sofort, es muss niemand sonst zustimmen
    let r = l1.put(&format!("/api/meta/records/{}", s.only_one), json!({"version": 1, "fields": {"creator": "Erika Muster"}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["applied"], json!(true), "{}", r.text);
    assert_eq!(r.json["record"]["creator"], json!("Erika Muster"));
    assert_eq!(text_of(&env.db, "SELECT creator FROM meta_records WHERE id = $1", s.only_one).await, "Erika Muster");

    // Fremder Satz
    let r = l2.put(&format!("/api/meta/records/{}", s.only_one), json!({"version": 2, "fields": {"series": "x"}})).await;
    assert_eq!(r.status, 403, "{}", r.text);
    env.finish().await;
}

/// Zwei Bilder und zwei weitere gemeinsame Sätze beider Schulen: einer mit Titelbild (Bild 1), einer ohne
struct CoverSeed {
    img1: i64,
    img2: i64,
    with_cover: i64,
    without_cover: i64,
}

async fn seed_covers(db: &str) -> CoverSeed {
    let c = db_client(db).await;
    c.batch_execute("INSERT INTO images (sha256, content_type, byte_size, data) VALUES (repeat('a', 64), 'image/png', 1, '\\x00'), (repeat('b', 64), 'image/png', 1, '\\x00');").await.unwrap();
    let img1: i64 = c.query_one("SELECT min(id) FROM images", &[]).await.unwrap().get(0);
    let img2: i64 = c.query_one("SELECT max(id) FROM images", &[]).await.unwrap().get(0);
    let with_cover: i64 = c.query_one("INSERT INTO meta_records (item_type, title, isbn, cover_id) VALUES ('book', 'Mit Bild', '9783446176454', $1) RETURNING id", &[&img1]).await.unwrap().get(0);
    let without_cover: i64 = c.query_one("INSERT INTO meta_records (item_type, title, isbn) VALUES ('book', 'Ohne Bild', '9783499135996') RETURNING id", &[]).await.unwrap().get(0);
    c.execute(
        "INSERT INTO items (inv_no, tenant_id, item_type, meta_id) VALUES ('C1-1', '111111', 'book', $1), ('C2-1', '222222', 'book', $1), ('C1-2', '111111', 'book', $2), ('C2-2', '222222', 'book', $2)",
        &[&with_cover, &without_cover],
    )
    .await
    .unwrap();
    CoverSeed { img1, img2, with_cover, without_cover }
}

async fn cover_of(db: &str, id: i64) -> Option<i64> {
    db_client(db).await.query_one("SELECT cover_id FROM meta_records WHERE id = $1", &[&id]).await.unwrap().get(0)
}

/// Schulträger-Administration: Das Titelbild wird mit den Angaben gespeichert – setzen und ersetzen gelten sofort
#[tokio::test(flavor = "multi_thread")]
async fn admin_saves_cover_with_fields() {
    if !db_available() {
        return;
    }
    let port = fake_sru(vec![]).await;
    let mut env = TestEnv::new("m14cova").await;
    let mut a = admin(&mut env, sources_cfg(port)).await;
    let s = seed(&env.db).await;
    let cs = seed_covers(&env.db).await;
    let _ = a.post("/api/session/tenant", json!({"tenantId": "all"})).await;
    let url = format!("/api/meta/records/{}", s.shared);

    // Die Einzelansicht nennt, ob die Bildersuche eingeschaltet ist
    let r = a.get(&url).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.json["imagesEnabled"].is_boolean(), "{}", r.text);
    assert!(r.json["record"]["coverId"].is_null(), "{}", r.text);

    // Erstes Titelbild zusammen mit einer Angabe
    let r = a.put(&url, json!({"version": 1, "fields": {"coverId": cs.img1, "series": "Neue Reihe"}, "sources": ["Bildersuche"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["direct"], json!(true), "{}", r.text);
    let mut f: Vec<String> = r.json["fields"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
    f.sort();
    assert_eq!(f, vec!["coverId", "series"], "{}", r.text);
    assert_eq!(r.json["record"]["coverId"], json!(cs.img1), "{}", r.text);
    assert_eq!(r.json["record"]["version"], json!(2), "ein Speichern, eine Version: {}", r.text);
    assert_eq!(cover_of(&env.db, s.shared).await, Some(cs.img1));
    assert_eq!(text_of(&env.db, "SELECT series FROM meta_records WHERE id = $1", s.shared).await, "Neue Reihe");
    assert_eq!(count(&env.db, "SELECT count(*) FROM audit_log WHERE action = 'meta.update' AND target = $1::bigint::text AND details::text LIKE '%coverId%' AND details::text LIKE '%Bildersuche%'", s.shared).await, 1);

    // Dasselbe Bild noch einmal: keine Änderung
    let r = a.put(&url, json!({"version": 2, "fields": {"coverId": cs.img1}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["unchanged"], json!(true), "{}", r.text);

    // Nur das Titelbild ersetzen: sofort, ohne Vorschlag
    let r = a.put(&url, json!({"version": 2, "fields": {"coverId": cs.img2}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["direct"], json!(true), "{}", r.text);
    assert_eq!(cover_of(&env.db, s.shared).await, Some(cs.img2));
    assert_eq!(count(&env.db, "SELECT count(*) FROM meta_changes WHERE record_id = $1", s.shared).await, 0);
    env.finish().await;
}

/// Bibliotheksadmins: Ein erstes Titelbild gilt sofort (auch neben einem offenen Vorschlag und zusammen mit Angaben, die als Vorschlag
/// weitergehen); ein vorhandenes Titelbild zu ersetzen gehört zum Vorschlag, den die andere Schule bestätigt
#[tokio::test(flavor = "multi_thread")]
async fn library_admin_cover_follows_cover_rules() {
    if !db_available() {
        return;
    }
    let port = fake_sru(vec![]).await;
    let mut env = TestEnv::new("m14covl").await;
    let mut a = admin(&mut env, sources_cfg(port)).await;
    let s = seed(&env.db).await;
    let cs = seed_covers(&env.db).await;
    let mut l1 = lib_admin(&env, &mut a, "Lehrer.Eins", "111111").await;
    let mut l2 = lib_admin(&env, &mut a, "Lehrer.Zwei", "222222").await;

    // 1. Nur ein erstes Titelbild: gilt sofort für beide Schulen, kein Vorschlag
    let url = format!("/api/meta/records/{}", cs.without_cover);
    let r = l1.put(&url, json!({"version": 1, "fields": {"coverId": cs.img1}, "sources": ["Bildersuche"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["coverSet"], json!(true), "{}", r.text);
    assert_eq!(r.json["applied"], json!(true), "{}", r.text);
    assert_eq!(r.json["direct"], json!(false), "{}", r.text);
    assert!(r.json["proposalId"].is_null(), "{}", r.text);
    assert_eq!(r.json["record"]["coverId"], json!(cs.img1), "{}", r.text);
    assert_eq!(r.json["record"]["version"], json!(2), "{}", r.text);
    assert_eq!(cover_of(&env.db, cs.without_cover).await, Some(cs.img1));
    assert_eq!(count(&env.db, "SELECT count(*) FROM meta_changes WHERE record_id = $1", cs.without_cover).await, 0);
    assert_eq!(count(&env.db, "SELECT count(*) FROM audit_log WHERE action = 'meta.cover.set' AND target = $1::bigint::text AND tenant_id = '111111' AND details::text LIKE '%manual%'", cs.without_cover).await, 1);

    // 2. Erstes Titelbild und eine Angabe: das Bild gilt sofort, die Angabe geht als Vorschlag weiter (auf der neuen Version)
    let url = format!("/api/meta/records/{}", s.shared);
    let r = l1.put(&url, json!({"version": 1, "fields": {"coverId": cs.img2, "publisher": "Neuer Verlag"}, "sources": ["Bildersuche"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["coverSet"], json!(true), "{}", r.text);
    assert_eq!(r.json["applied"], json!(false), "Schule Zwei hat die Angabe noch nicht bestätigt: {}", r.text);
    let prop = r.json["proposalId"].as_i64().unwrap_or_else(|| panic!("{}", r.text));
    assert_eq!(r.json["record"]["coverId"], json!(cs.img2), "{}", r.text);
    assert_eq!(r.json["record"]["publisher"], json!("Alter Verlag"), "{}", r.text);
    assert_eq!(r.json["record"]["version"], json!(2), "{}", r.text);
    assert!(!text_of(&env.db, "SELECT changes::text FROM meta_changes WHERE id = $1", prop).await.contains("coverId"), "das Bild steht nicht im Vorschlag");
    assert_eq!(count(&env.db, "SELECT base_version::bigint FROM meta_changes WHERE id = $1", prop).await, 2);
    assert_eq!(text_of(&env.db, "SELECT array_to_string(sources, '|') FROM meta_changes WHERE id = $1", prop).await, "Manuell", "die Bildersuche ist keine Quelle des Vorschlags");
    assert_eq!(count(&env.db, "SELECT count(*) FROM audit_log WHERE action = 'metaedit.propose' AND target = $1::bigint::text AND details::text NOT LIKE '%coverId%'", s.shared).await, 1);

    // 3. Offener Vorschlag: das (jetzt vorhandene) Titelbild lässt sich nicht ersetzen – das wäre ein zweiter Vorschlag
    let r = l2.put(&url, json!({"version": 2, "fields": {"coverId": cs.img1}})).await;
    assert_eq!(r.status, 409, "{}", r.text);
    assert_eq!(cover_of(&env.db, s.shared).await, Some(cs.img2));
    let r = l2.post(&format!("/api/meta/changes/{prop}/approve"), json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(text_of(&env.db, "SELECT publisher FROM meta_records WHERE id = $1", s.shared).await, "Neuer Verlag");

    // 4. Offener Vorschlag bei einem Titel ohne Bild: ein erstes Titelbild gilt trotzdem sofort; mit einer Angabe dazu bleibt alles beim Alten
    let url = format!("/api/meta/records/{}", s.only_one);
    let c = db_client(&env.db).await;
    c.execute("INSERT INTO items (inv_no, tenant_id, item_type, meta_id) VALUES ('T2-9', '222222', 'book', $1)", &[&s.only_one]).await.unwrap();
    let r = l1.put(&url, json!({"version": 1, "fields": {"series": "Reihe"}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["applied"], json!(false), "{}", r.text);
    let r = l2.put(&url, json!({"version": 1, "fields": {"coverId": cs.img1, "edition": "2. Auflage"}})).await;
    assert_eq!(r.status, 409, "{}", r.text);
    assert_eq!(cover_of(&env.db, s.only_one).await, None, "abgelehnt heißt: auch das Bild ist nicht gesetzt");
    assert_eq!(count(&env.db, "SELECT version::bigint FROM meta_records WHERE id = $1", s.only_one).await, 1);
    let r = l2.put(&url, json!({"version": 1, "fields": {"coverId": cs.img1}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["coverSet"], json!(true), "{}", r.text);
    assert_eq!(cover_of(&env.db, s.only_one).await, Some(cs.img1));
    assert_eq!(count(&env.db, "SELECT count(*) FROM meta_changes WHERE record_id = $1 AND status = 'pending'", s.only_one).await, 1, "der offene Vorschlag bleibt");

    // 5. Vorhandenes Titelbild ersetzen: Vorschlag mit der Herkunft „Bildersuche“; bis zur Bestätigung gilt das bisherige Bild
    let url = format!("/api/meta/records/{}", cs.with_cover);
    let r = l1.put(&url, json!({"version": 1, "fields": {"coverId": cs.img2, "creator": "Erika Muster"}, "sources": ["Bildersuche"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["applied"], json!(false), "{}", r.text);
    assert_eq!(r.json["coverSet"], json!(false), "{}", r.text);
    let prop = r.json["proposalId"].as_i64().unwrap_or_else(|| panic!("{}", r.text));
    assert_eq!(cover_of(&env.db, cs.with_cover).await, Some(cs.img1));
    assert_eq!(text_of(&env.db, "SELECT array_to_string(sources, '|') FROM meta_changes WHERE id = $1", prop).await, "Manuell|Bildersuche");
    let r = l2.get(&url).await;
    let mut labels: Vec<String> = r.json["proposal"]["fields"].as_array().unwrap_or_else(|| panic!("{}", r.text)).iter().map(|x| x["label"].as_str().unwrap().to_string()).collect();
    labels.sort();
    assert_eq!(labels, vec!["Autor / Hersteller", "Titelbild"], "{}", r.text);
    let r = l2.post(&format!("/api/meta/changes/{prop}/approve"), json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["applied"], json!(true), "{}", r.text);
    assert_eq!(cover_of(&env.db, cs.with_cover).await, Some(cs.img2));
    assert_eq!(text_of(&env.db, "SELECT creator FROM meta_records WHERE id = $1", cs.with_cover).await, "Erika Muster");
    env.finish().await;
}

/// Zeitschriften mit nur einer ISSN unterscheiden sich über den Titel: eine Umbenennung darf keinen anderen Satz treffen
#[tokio::test(flavor = "multi_thread")]
async fn magazine_title_must_stay_unique() {
    if !db_available() {
        return;
    }
    let port = fake_sru(vec![]).await;
    let mut env = TestEnv::new("m14mag").await;
    let mut a = admin(&mut env, sources_cfg(port)).await;
    {
        let c = db_client(&env.db).await;
        c.batch_execute("INSERT INTO tenants (id, name, short_name) VALUES ('111111', 'Schule Eins', 'Eins');").await.unwrap();
    }
    let (m1, m2): (i64, i64) = {
        let c = db_client(&env.db).await;
        let m1: i64 = c.query_one("INSERT INTO meta_records (item_type, title, issn) VALUES ('magazine', 'Heft 1', '1234-5679') RETURNING id", &[]).await.unwrap().get(0);
        let m2: i64 = c.query_one("INSERT INTO meta_records (item_type, title, issn) VALUES ('magazine', 'Heft 2', '1234-5679') RETURNING id", &[]).await.unwrap().get(0);
        c.execute("INSERT INTO items (inv_no, tenant_id, item_type, meta_id) VALUES ('Z1', '111111', 'magazine', $1), ('Z2', '111111', 'magazine', $2)", &[&m1, &m2]).await.unwrap();
        (m1, m2)
    };
    let _ = a.post("/api/session/tenant", json!({"tenantId": "all"})).await;
    let r = a.put(&format!("/api/meta/records/{m2}"), json!({"version": 1, "fields": {"title": "Heft 1"}})).await;
    assert_eq!(r.status, 409, "{}", r.text);
    assert_eq!(text_of(&env.db, "SELECT title FROM meta_records WHERE id = $1", m2).await, "Heft 2");
    let r = a.put(&format!("/api/meta/records/{m2}"), json!({"version": 1, "fields": {"title": "Heft 3"}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let _ = m1;
    env.finish().await;
}
