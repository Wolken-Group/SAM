//! Meilenstein 3: Kernfachlichkeit – Bestand, Ausleihe/Rückgabe, Gruppen und Sets, Kategorien, Schäden,
//! CSV-Import/-Export, Etiketten-Layouts, Berichte, Geräte-Import.

mod common;
use common::*;
use serde_json::{json, Value};

/// Zwei Schulen und drei Benutzer direkt in die Datenbank schreiben (Mandantenverwaltung kommt erst mit M5)
async fn seed(db: &str) {
    let c = db_client(db).await;
    c.batch_execute(
        "INSERT INTO tenants (id, name, short_name) VALUES ('gs-test', 'Grundschule Test', 'GS Test'), ('rs-test', 'Realschule Test', 'RS Test');
         INSERT INTO users (sam, tenant_id, display_name, is_teacher) VALUES
           ('schueler.a', 'gs-test', 'Anna Schüler', false),
           ('schueler.b', 'rs-test', 'Ben Schüler', false),
           ('lehrer.c', 'gs-test', 'Clara Lehrer', true);",
    )
    .await
    .unwrap();
}

/// Einrichtungskonto → lokales Schulträger-Konto → angemeldeter Client
async fn admin(env: &mut TestEnv) -> Client {
    let (code, out) = run_cli(&env.db, &["--new-setup-account"]);
    assert_eq!(code, 0, "{out}");
    let pw = kv(&out, "SAM_SETUP_PASSWORD");
    let srv = env.start(json!({})).await;
    let mut c = srv.client();
    assert_eq!(c.login("einrichtung", &pw).await.status, 200);
    let r = c.post("/api/setup/password", json!({"current": pw, "password": "ein-neues-langes-Kennwort-123"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = c.post("/api/admin/accounts", json!({"sam": "Admin.Lokal", "displayName": "Lokale Administration", "role": "admin", "password": "Sehr-Geheimes-Kennwort-42", "mustChange": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let mut a = srv.client();
    let r = a.login("admin.lokal", "Sehr-Geheimes-Kennwort-42").await;
    assert_eq!(r.status, 200, "{}", r.text);
    a
}

fn err(r: &Resp) -> (u16, String, String) {
    (r.status, r.json["error"].as_str().unwrap_or_default().to_string(), r.json["code"].as_str().unwrap_or_default().to_string())
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().map(|x| x.as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default()
}

async fn count(db: &str, sql: &str) -> i64 {
    db_client(db).await.query_one(sql, &[]).await.unwrap().get(0)
}

fn in_days(d: i64) -> String {
    (chrono::Local::now().date_naive() + chrono::Duration::days(d)).format("%Y-%m-%d").to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn items_and_loans() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m3items").await;
    let mut a = admin(&mut env).await;
    seed(&env.db).await;
    let db = env.db.clone();

    // Ohne gewählten Mandanten darf der Schulträger nichts anlegen
    let r = a.post("/api/items", json!({"itemType": "book", "title": "Ohne Schule"})).await;
    assert_eq!(err(&r), (400, "Bitte wählen Sie oben zuerst einen Mandanten (Schule) aus.".into(), "".into()));
    let r = a.post("/api/session/tenant", json!({"tenantId": "gibt-es-nicht"})).await;
    assert_eq!(err(&r).0, 404);
    let r = a.post("/api/session/tenant", json!({"tenantId": "gs-test"})).await;
    assert_eq!(r.status, 200, "{}", r.text);

    // Anlegen
    let r = a.post("/api/items", json!({"itemType": "kein-typ", "title": "X"})).await;
    assert_eq!(err(&r), (400, "Ungültige Grundart.".into(), "".into()));
    let r = a.post("/api/items", json!({"itemType": "book", "title": ""})).await;
    assert_eq!(r.status, 400, "{}", r.text);
    let r = a.post("/api/items", json!({"itemType": "book", "title": "Die kleine Raupe", "creator": "Eric Carle", "loanable": true, "copies": 2})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["ok"], true);
    assert_eq!(r.json["status"], "active");
    let auto = strs(&r.json["created"]);
    assert_eq!(auto.len(), 2, "{}", r.text);
    assert_ne!(auto[0], auto[1]);
    let r = a.post("/api/items", json!({"itemType": "book", "title": "Zwei mit fester Nummer", "invNo": "TEST-9", "copies": 2})).await;
    assert_eq!(err(&r), (400, "Eine feste Inventarnummer ist nur bei Anzahl 1 möglich.".into(), "".into()));
    let r = a.post("/api/items", json!({"itemType": "book", "title": "Der Grüffelo", "invNo": "test-1", "loanable": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(strs(&r.json["created"]), vec!["TEST-1".to_string()]);
    let r = a.post("/api/items", json!({"itemType": "book", "title": "Doppelt", "invNo": "TEST-1"})).await;
    assert_eq!(err(&r), (409, "Die Inventarnummer TEST-1 ist bereits vergeben (Schule: GS Test).".into(), "".into()));
    let r = a.post("/api/items", json!({"itemType": "book", "title": "Präsenzbestand", "invNo": "TEST-2", "loanable": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);

    // Nachschlagen
    let r = a.get("/api/lookup/test-1").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["invNo"], "TEST-1");
    assert_eq!(r.json["title"], "Der Grüffelo");
    assert_eq!(r.json["own"], true);
    assert_eq!(r.json["canLoans"], true);
    let r = a.get("/api/lookup/NIX-1").await;
    assert_eq!(err(&r), (404, "Zu dieser Inventarnummer gibt es kein Medium.".into(), "".into()));
    let r = a.get("/api/items?q=Raupe").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["total"], 2, "{}", r.text);

    // Ausleihe
    let r = a.post("/api/loans", json!({"invNo": "TEST-1"})).await;
    assert_eq!(err(&r), (400, "Bitte wählen Sie einen Entleiher aus oder geben Sie eine Bezeichnung (z. B. Klasse 7a) ein.".into(), "".into()));
    let r = a.post("/api/loans", json!({"invNo": "TEST-2", "borrowerSam": "schueler.a"})).await;
    assert_eq!(err(&r), (409, "Dieses Medium ist nicht ausleihbar. Die Freigabe „ausleihbar“ wird im Medium gesetzt (Bestand → Bearbeiten).".into(), "notloanable".into()));
    let r = a.post("/api/loans", json!({"invNo": "TEST-1", "borrowerSam": "schueler.b"})).await;
    assert_eq!(err(&r), (409, "Der Entleiher gehört zu einer anderen Schule als das Medium.".into(), "".into()));
    let r = a.post("/api/loans", json!({"invNo": "TEST-1", "borrowerSam": "niemand"})).await;
    assert_eq!(err(&r), (404, "Der Entleiher wurde nicht gefunden oder ist deaktiviert.".into(), "".into()));
    let r = a.post("/api/loans", json!({"invNo": "TEST-1", "borrowerSam": "schueler.a", "dueDate": "1999-01-01"})).await;
    assert_eq!(err(&r), (400, "Das Fälligkeitsdatum muss zwischen heute und einem Jahr in der Zukunft liegen.".into(), "".into()));

    // Vormerkung einer anderen Person blockiert, außer mit ignoreReservation
    db_client(&db).await.batch_execute("INSERT INTO reservations (inv_no, tenant_id, user_sam) VALUES ('TEST-1', 'gs-test', 'lehrer.c')").await.unwrap();
    let r = a.post("/api/loans", json!({"invNo": "TEST-1", "borrowerSam": "schueler.a"})).await;
    assert_eq!(err(&r), (409, "Das Medium ist für Clara Lehrer vorgemerkt.".into(), "reserved".into()));
    let r = a.post("/api/loans", json!({"invNo": "TEST-1", "borrowerSam": "Schueler.A", "ignoreReservation": true, "notes": "mit Lesezeichen"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["invNo"], "TEST-1");
    assert_eq!(r.json["title"], "Der Grüffelo");
    assert_eq!(r.json["borrower"], "Anna Schüler");
    assert_eq!(r.json["dueDate"], in_days(28), "Leihfrist für Bücher: 28 Tage");
    let loan_id = r.json["id"].as_i64().unwrap();
    let r = a.post("/api/loans", json!({"invNo": "TEST-1", "borrowerLabel": "Klasse 7a"})).await;
    assert_eq!(err(&r), (409, "Das Medium ist bereits ausgeliehen an: Anna Schüler".into(), "".into()));

    let r = a.get("/api/loans").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["total"], 1, "{}", r.text);
    assert_eq!(r.json["items"][0]["invNo"], "TEST-1");

    // Löschen mit Ausleihhistorie geht nicht
    let r = a.delete("/api/items/TEST-1").await;
    assert_eq!(err(&r).2, "hasloans");
    let r = a.delete("/api/items/NIX-1").await;
    assert_eq!(err(&r), (404, "Medium nicht gefunden.".into(), "notfound".into()));

    // Verlängern und Fälligkeit setzen
    let r = a.post(&format!("/api/loans/{loan_id}/renew"), json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["dueDate"], in_days(56));
    let r = a.post(&format!("/api/loans/{loan_id}/due"), json!({"dueDate": "2000-01-01"})).await;
    assert_eq!(err(&r), (400, "Das Fälligkeitsdatum darf nicht in der Vergangenheit liegen.".into(), "".into()));
    let r = a.post(&format!("/api/loans/{loan_id}/due"), json!({"dueDate": "morgen"})).await;
    assert_eq!(err(&r), (400, "Bitte ein gültiges Datum angeben (JJJJ-MM-TT).".into(), "".into()));
    let r = a.post(&format!("/api/loans/{loan_id}/due"), json!({"dueDate": in_days(10)})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json, json!({"ok": true, "invNo": "TEST-1", "dueDate": in_days(10)}));
    let r = a.post("/api/loans/999999/renew", json!({})).await;
    assert_eq!(err(&r), (404, "Offene Ausleihe nicht gefunden.".into(), "".into()));

    // Rückgabe
    let r = a.post("/api/loans/return", json!({"invNo": "test-1"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["borrower"], "Anna Schüler");
    assert_eq!(r.json["overdue"], false);
    assert_eq!(r.json["markedDefect"], false);
    assert_eq!(r.json["itemType"], "book");
    assert_eq!(r.json["nextReservation"], "Clara Lehrer");
    let r = a.post("/api/loans/return", json!({"invNo": "TEST-1"})).await;
    assert_eq!(err(&r), (409, "Dieses Medium ist nicht ausgeliehen.".into(), "".into()));

    let r = a.get("/api/items/TEST-1/history").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["invNo"], "TEST-1");
    assert_eq!(r.json["loans"].as_array().unwrap().len(), 1);

    // Ohne Ausleihhistorie lässt sich löschen
    let r = a.delete("/api/items/TEST-2").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json, json!({"ok": true}));

    let r = a.get("/api/dashboard").await;
    assert_eq!(r.status, 200, "{}", r.text);

    assert_eq!(count(&db, "SELECT count(*) FROM audit_log WHERE action = 'loan.create'").await, 1);
    assert_eq!(count(&db, "SELECT count(*) FROM audit_log WHERE action = 'loan.renew'").await, 1);
    assert_eq!(count(&db, "SELECT count(*) FROM audit_log WHERE action = 'item.create'").await, 3);
    env.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn categories_groups_and_batch_loans() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m3groups").await;
    let mut a = admin(&mut env).await;
    seed(&env.db).await;
    let db = env.db.clone();
    assert_eq!(a.post("/api/session/tenant", json!({"tenantId": "gs-test"})).await.status, 200);

    // Kategorien
    let r = a.post("/api/categories", json!({"name": "  Klassen   Tablets ", "itemType": "tablet", "loanDays": 3})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let cat_id = r.json["id"].as_i64().unwrap();
    let r = a.post("/api/categories", json!({"name": "klassen tablets"})).await;
    assert_eq!(err(&r), (409, "Diese Kategorie gibt es schon.".into(), "".into()));
    let r = a.post("/api/categories", json!({"name": "Falsch", "itemType": "kein-typ"})).await;
    assert_eq!(err(&r), (400, "Ungültige Grundart.".into(), "".into()));
    let r = a.get("/api/categories").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let cats = r.json["categories"].as_array().unwrap().clone();
    assert!(cats.iter().any(|c| c["name"] == "Klassen Tablets" && c["id"] == cat_id), "{}", r.text);

    // Drei Tablets in der Kategorie (Leihfrist der Kategorie: 3 Tage)
    let r = a.post("/api/items", json!({"itemType": "tablet", "title": "iPad 10. Generation", "category": "klassen tablets", "copies": 3, "loanable": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let invs = strs(&r.json["created"]);
    assert_eq!(invs.len(), 3);

    // Gruppe (Set)
    let r = a.post("/api/groups", json!({"name": "Tablet-Koffer  1", "description": "Raum 104", "invNos": invs})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["added"], 3);
    let gid = r.json["id"].as_i64().unwrap();
    let code = r.json["code"].as_str().unwrap().to_string();
    assert!(code.starts_with("GR-"), "{code}");
    let r = a.post("/api/groups", json!({"name": "Koffer 2", "invNos": [invs[0]]})).await;
    assert_eq!((r.status, r.json["code"].as_str().unwrap_or_default()), (409, "ingroup"), "{}", r.text);
    let r = a.get(&format!("/api/groups/{code}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["name"], "Tablet-Koffer 1", "{}", r.text);
    let r = a.get("/api/groups").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json["groups"].as_array().unwrap().len(), 1);

    // Ganze Gruppe an eine Klasse verleihen
    let r = a.post(&format!("/api/groups/{gid}/lend"), json!({"borrowerLabel": "Klasse 4b"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["count"], 3);
    assert_eq!(r.json["group"], "Tablet-Koffer 1");
    assert_eq!(r.json["borrower"], "Klasse 4b");
    assert_eq!(r.json["dueDate"], in_days(3));
    let batch = r.json["batchId"].as_str().unwrap().to_string();
    let r = a.get(&format!("/api/loans/batch/{batch}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["openCount"], 3);
    assert_eq!(r.json["groupName"], "Tablet-Koffer 1");
    let ids: Vec<i64> = r.json["loans"].as_array().unwrap().iter().map(|l| l["id"].as_i64().unwrap()).collect();
    assert_eq!(ids.len(), 3);

    let r = a.post("/api/loans/renew-many", json!({"loanIds": []})).await;
    assert_eq!(err(&r), (400, "Bitte wählen Sie mindestens eine Ausleihe aus.".into(), "".into()));
    let r = a.post("/api/loans/renew-many", json!({"loanIds": [ids[0], ids[1], ids[2], 999999]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["renewed"], 3);
    assert_eq!(r.json["skipped"], 1);
    assert_eq!(r.json["dueDate"], in_days(6));

    // Mitglieder lassen sich nicht in eine andere Gruppe verschieben, solange … (move erlaubt es)
    let r = a.post("/api/groups", json!({"name": "Koffer 2"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let gid2 = r.json["id"].as_i64().unwrap();

    // Sammelrückgabe, ein Gerät defekt
    let r = a.post("/api/loans/return-many", json!({"invNos": invs, "defects": [invs[1]]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["returned"], 3);
    assert_eq!(r.json["defect"], 1);
    let r = a.get(&format!("/api/lookup/{}", invs[1])).await;
    assert_eq!(r.json["status"], "defect", "{}", r.text);

    let r = a.post(&format!("/api/groups/{gid2}/members"), json!({"invNos": [invs[2]], "move": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["moved"], 1, "{}", r.text);
    let r = a.post(&format!("/api/groups/{gid}/members/remove"), json!({"invNos": [invs[0]]})).await;
    assert_eq!(r.json, json!({"ok": true, "removed": 1}), "{}", r.text);

    // Freigaben und Kategorie in einem Rutsch
    let r = a.post("/api/items/flags", json!({"invNos": invs, "bookable": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["updated"], 3);
    let r = a.post("/api/items/category", json!({"invNos": [invs[0], "NIX-9"], "category": "Klassen Tablets"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["skipped"], 1);

    let r = a.delete(&format!("/api/groups/{gid}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.delete(&format!("/api/categories/{cat_id}")).await;
    assert_eq!(err(&r), (409, "Die Kategorie wird noch von 3 Medien verwendet. Weisen Sie diesen zuerst eine andere Kategorie zu.".into(), "".into()));
    let r = a.post("/api/items/category", json!({"invNos": invs, "category": ""})).await;
    assert_eq!(r.json, json!({"ok": true, "updated": 3, "skipped": 0, "category": null}), "{}", r.text);
    let r = a.delete(&format!("/api/categories/{cat_id}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(count(&db, "SELECT count(*) FROM loans WHERE return_date IS NULL").await, 0);
    env.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn csv_labels_damages_reports() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m3csv").await;
    let mut a = admin(&mut env).await;
    seed(&env.db).await;
    assert_eq!(a.post("/api/session/tenant", json!({"tenantId": "gs-test"})).await.status, 200);

    // CSV-Import: Probelauf, Fehler, echter Import
    let r = a.post("/api/items/import", json!({"csv": "Titel;Autor\nNur Titel;Jemand\n"})).await;
    assert_eq!(err(&r), (400, "Die Spalten 'Grundart' und 'Titel' werden mindestens benötigt.".into(), "".into()));
    let r = a.post("/api/items/import", json!({"csv": "   "})).await;
    assert_eq!(err(&r), (400, "Die CSV-Datei ist leer.".into(), "".into()));
    let csv = "Grundart;Titel;Autor / Hersteller;Ausleihbar\nBuch;Importiertes Buch;Erika Muster;ja\nBuch;\"Mit; Semikolon\";;nein\n";
    let r = a.post("/api/items/import", json!({"csv": csv, "dryRun": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json, json!({"ok": true, "dryRun": true, "count": 2, "errorCount": 0, "errors": []}));
    let r = a.post("/api/items/import", json!({"csv": csv})).await;
    assert_eq!(r.json, json!({"ok": true, "dryRun": false, "count": 2, "errorCount": 0, "errors": []}), "{}", r.text);
    let r = a.post("/api/items/import", json!({"csv": "Grundart;Titel\nRakete;Zum Mond\n", "dryRun": true})).await;
    assert_eq!(r.json["ok"], false, "{}", r.text);
    assert_eq!(r.json["errorCount"], 1);

    // CSV-Export: UTF-8 mit BOM, Semikolon, Dateiname mit Datum
    let r = a.get("/api/items/export").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.headers["content-type"], "text/csv; charset=utf-8");
    let stamp = chrono::Local::now().format("%Y%m%d").to_string();
    assert_eq!(r.headers["content-disposition"], format!("attachment; filename=\"bestand-{stamp}.csv\"").as_str());
    assert!(r.text.starts_with('\u{FEFF}'), "BOM fehlt");
    assert!(r.text.contains("Importiertes Buch"), "{}", r.text);
    assert!(r.text.contains("\"Mit; Semikolon\""), "{}", r.text);
    assert!(r.text.lines().next().unwrap().contains(';'));

    // Schadenarten und Schäden am Medium
    let r = a.post("/api/damage-types/defaults", json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.json["added"].as_i64().unwrap() > 0, "{}", r.text);
    let r = a.post("/api/damage-types", json!({"label": "Buchrücken gebrochen", "itemTypes": ["book"], "blocksUse": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let dt = r.json["id"].as_i64().unwrap();
    let r = a.post("/api/damage-types", json!({"label": "BUCHRÜCKEN gebrochen", "itemTypes": ["book"]})).await;
    assert_eq!(err(&r), (409, "Diese Schadenart gibt es schon.".into(), "".into()));
    let r = a.get("/api/damage-types").await;
    assert_eq!(r.json["needsTenant"], false, "{}", r.text);
    assert_eq!(r.json["tenantId"], "gs-test");
    let r = a.post("/api/items", json!({"itemType": "book", "title": "Zerlesenes Buch", "invNo": "DMG-1", "loanable": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.put("/api/items/DMG-1/damages", json!({"damageIds": [dt]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["added"], json!(["Buchrücken gebrochen"]));
    assert_eq!(r.json["resolved"], json!([]));
    assert_eq!(r.json["blocking"], true);
    assert_eq!(r.json["statusChanged"], true);
    let r = a.get("/api/items/DMG-1/damages").await;
    assert_eq!(r.json["status"], "defect", "{}", r.text);
    assert_eq!(r.json["open"].as_array().unwrap().len(), 1);
    let r = a.post("/api/loans", json!({"invNo": "DMG-1", "borrowerSam": "schueler.a"})).await;
    assert_eq!(err(&r), (409, "Das Medium hat den Status 'defekt' und kann nicht ausgeliehen werden.".into(), "".into()));

    // Etiketten-Layouts
    let r = a.get("/api/label-layouts").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["max"], 50);
    let start = r.json["layouts"].as_array().unwrap().len();
    let r = a.post("/api/admin/label-layouts", json!({"name": "Schmal", "spec": {"label": {"width": "38", "height": 21.2}}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let l1 = r.json["id"].as_i64().unwrap();
    let r = a.post("/api/admin/label-layouts", json!({"name": "schmal", "spec": {}})).await;
    assert_eq!(err(&r), (409, "Ein Layout mit dem Namen „schmal“ gibt es schon.".into(), "".into()));
    let r = a.post("/api/admin/label-layouts", json!({"name": "Breit", "spec": {}, "isDefault": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let l2 = r.json["id"].as_i64().unwrap();
    let r = a.delete(&format!("/api/admin/label-layouts/{l2}")).await;
    assert_eq!(err(&r), (409, "Das Standard-Layout lässt sich nicht löschen. Bestimmen Sie zuerst ein anderes Layout als Standard.".into(), "".into()));
    let r = a.post(&format!("/api/admin/label-layouts/{l1}/default"), json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.delete(&format!("/api/admin/label-layouts/{l2}")).await;
    assert_eq!(r.json, json!({"ok": true}), "{}", r.text);
    let r = a.get("/api/label-layouts").await;
    let layouts = r.json["layouts"].as_array().unwrap().clone();
    assert_eq!(layouts.len(), start + 1);
    let l = layouts.iter().find(|x| x["id"] == l1).unwrap();
    assert_eq!(l["isDefault"], true, "{l}");
    assert_eq!(l["spec"]["label"]["width"], 38, "{l}");
    let r = a.delete("/api/admin/label-layouts/999999").await;
    assert_eq!(err(&r), (404, "Layout nicht gefunden.".into(), "".into()));

    // Berichte
    let r = a.get("/api/reports/overview").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.get("/api/reports/export?kind=unsinn").await;
    assert_eq!(err(&r), (400, "Unbekannte Auswertung.".into(), "".into()));
    for kind in ["overdue", "loans", "timeline", "top-items", "by-type"] {
        let r = a.get(&format!("/api/reports/export?kind={kind}")).await;
        assert_eq!(r.status, 200, "{kind}: {}", r.text);
        assert_eq!(r.headers["content-type"], "text/csv; charset=utf-8");
        assert!(r.text.starts_with('\u{FEFF}'), "{kind}");
    }

    // Geräte-Import (Schulträger)
    let r = a.post("/api/admin/device-import", json!({"kind": "book", "rows": [{}]})).await;
    assert_eq!(err(&r).0, 400);
    let rows = json!([
        {"tenant": "GS Test", "inv": "IPAD-0001", "serialNo": "SN-1", "title": "iPad", "creator": "Apple"},
        {"tenant": "rs-test", "inv": "IPAD-0002", "serialNo": "SN-2", "title": "iPad", "creator": "Apple"},
        {"tenant": "unbekannt", "inv": "IPAD-0003", "title": "iPad"}
    ]);
    let r = a.post("/api/admin/device-import", json!({"kind": "tablet", "rows": rows, "dryRun": true, "loanable": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["ok"], false, "{}", r.text);
    assert_eq!(r.json["imported"], false);
    let r = a.post("/api/admin/device-import", json!({"kind": "tablet", "rows": rows, "skipErrors": true, "loanable": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["imported"], true, "{}", r.text);
    assert_eq!(r.json["created"], 2, "{}", r.text);
    assert_eq!(count(&env.db, "SELECT count(*) FROM items WHERE inv_no LIKE 'IPAD-%' AND tenant_id = 'rs-test'").await, 1);

    let r = a.get("/api/meta/changes/count").await;
    assert_eq!(r.status, 200, "{}", r.text);
    env.finish().await;
}

/// Eigene Inventarnummern vergibt nur der Schulträger: Lehrkräfte und Bibliotheksadmins der Schulen bekommen beim Anlegen und im
/// CSV-Import 403 bzw. einen Zeilenfehler, sobald sie eine Nummer mitschicken; ohne Nummer wird nach dem Muster vergeben.
#[tokio::test(flavor = "multi_thread")]
async fn schools_cannot_set_own_inv_no() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m3ownino").await;
    let mut a = admin(&mut env).await;
    seed(&env.db).await;
    let r = a.post("/api/admin/accounts", json!({"sam": "lehrer.eigen", "displayName": "Lehrkraft Eigen", "role": "teacher", "tenantId": "gs-test", "password": "Lehrer-Kennwort-12345", "mustChange": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    // Bibliotheksadmin der Schule (darf Medien pflegen, ist aber keine Schulträger-Administration)
    let r = a.post("/api/session/tenant", json!({"tenantId": "gs-test"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.put("/api/perms/subject", json!({"subjectType": "user", "subjectKey": "lehrer.eigen", "permissions": ["library.admin"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let mut t = env.server.as_ref().unwrap().client();
    let r = t.login("lehrer.eigen", "Lehrer-Kennwort-12345").await;
    assert_eq!(r.status, 200, "{}", r.text);

    const DENIED: &str = "Eigene Inventarnummern vergibt nur der Schulträger. Lassen Sie die Inventarnummer leer: Sie wird automatisch nach dem Muster der Grundart vergeben.";

    // Anlegen mit eigener Nummer: abgelehnt, und es entsteht nichts
    let r = t.post("/api/items", json!({"itemType": "book", "title": "Mit eigener Nummer", "invNo": "EIGEN-1"})).await;
    assert_eq!(err(&r), (403, DENIED.into(), "owninvno".into()));
    let r = t.post("/api/items", json!({"itemType": "book", "title": "Mit eigener Nummer", "invNo": "  eigen-2 "})).await;
    assert_eq!(err(&r).2, "owninvno", "{}", r.text);
    assert_eq!(count(&env.db, "SELECT count(*) FROM items WHERE inv_no LIKE 'EIGEN-%'").await, 0);

    // Ohne Nummer (auch leer oder nur Leerzeichen): Nummer nach Muster
    let r = t.post("/api/items", json!({"itemType": "book", "title": "Automatisch", "invNo": ""})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let auto = strs(&r.json["created"]);
    assert_eq!(auto.len(), 1, "{}", r.text);
    assert!(auto[0].starts_with("BU"), "{}", auto[0]);
    let r = t.post("/api/items", json!({"itemType": "book", "title": "Zwei Stück", "invNo": "   ", "copies": 2})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(strs(&r.json["created"]).len(), 2, "{}", r.text);

    // Bearbeiten ändert die Nummer nie, auch nicht mit invNo im Body
    let r = t.put(&format!("/api/items/{}", auto[0]), json!({"itemType": "book", "title": "Automatisch (neu)", "invNo": "EIGEN-3"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(count(&env.db, "SELECT count(*) FROM items WHERE inv_no = 'EIGEN-3'").await, 0);
    assert_eq!(count(&env.db, &format!("SELECT count(*) FROM items WHERE inv_no = '{}' AND tenant_id = 'gs-test'", auto[0])).await, 1);

    // CSV-Import: Zeile mit Nummer ergibt einen Zeilenfehler, nichts wird übernommen
    let csv = "Inventarnummer;Grundart;Titel\nEIGEN-4;Buch;Mit Nummer\n;Buch;Ohne Nummer\n";
    let r = t.post("/api/items/import", json!({"csv": csv, "dryRun": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["ok"], false, "{}", r.text);
    assert_eq!(r.json["errors"][0]["line"], 2, "{}", r.text);
    assert!(r.json["errors"][0]["message"].as_str().unwrap_or_default().contains("nur der Schulträger"), "{}", r.text);
    let r = t.post("/api/items/import", json!({"csv": csv})).await;
    assert_eq!(r.json["ok"], false, "{}", r.text);
    assert_eq!(count(&env.db, "SELECT count(*) FROM items WHERE inv_no = 'EIGEN-4'").await, 0);
    // Ohne Nummern in der Datei (leere Spalte oder keine Spalte) geht der Import durch
    let r = t.post("/api/items/import", json!({"csv": "Inventarnummer;Grundart;Titel\n;Buch;Import A\n;Buch;Import B\n"})).await;
    assert_eq!(r.json["ok"], true, "{}", r.text);
    assert_eq!(r.json["count"], 2, "{}", r.text);

    // Die Schulträger-Administration darf weiterhin eine eigene Nummer festlegen (Altbestand mit Etikett)
    let r = a.post("/api/items", json!({"itemType": "book", "title": "Altbestand", "invNo": "ALT-1"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(strs(&r.json["created"]), vec!["ALT-1".to_string()]);
    let r = a.post("/api/items/import", json!({"csv": "Inventarnummer;Grundart;Titel\nALT-2;Buch;Altbestand per CSV\n"})).await;
    assert_eq!(r.json["ok"], true, "{}", r.text);
    assert_eq!(count(&env.db, "SELECT count(*) FROM items WHERE inv_no = 'ALT-2'").await, 1);

    env.finish().await;
}
