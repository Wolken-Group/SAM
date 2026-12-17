//! Meilenstein 4: Katalogdaten – Stöbern (Regale, Suche, Facetten, Vorschläge, ähnliche Titel), Bilder,
//! Metadaten-Zwischenspeicher, Abgleich und Cover-Status. Externe Katalogquellen werden nicht befragt (kein Netz im Test).

mod common;
use common::*;
use serde_json::{json, Value};

async fn seed(db: &str) {
    let c = db_client(db).await;
    c.batch_execute(
        "INSERT INTO tenants (id, name, short_name) VALUES ('gs-test', 'Grundschule Test', 'GS Test'), ('rs-test', 'Realschule Test', 'RS Test');
         INSERT INTO users (sam, tenant_id, display_name, is_teacher) VALUES
           ('schueler.a', 'gs-test', 'Anna Schüler', false),
           ('lehrer.c', 'gs-test', 'Clara Lehrer', true);",
    )
    .await
    .unwrap();
}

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

fn err(r: &Resp) -> (u16, String) {
    (r.status, r.json["error"].as_str().unwrap_or_default().to_string())
}

fn titles(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().map(|x| x["title"].as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default()
}

fn find<'a>(list: &'a Value, key: &str, val: &str) -> Option<&'a Value> {
    list.as_array().and_then(|a| a.iter().find(|x| x[key].as_str() == Some(val)))
}

/// Kleines PNG mit gültigem Kopf (IHDR) in der gewünschten Größe; der Inhalt wird nicht dekodiert
fn fake_png(w: u32, h: u32) -> Vec<u8> {
    let mut b = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    b.extend(std::iter::repeat_n(0u8, 2048));
    b
}

#[tokio::test(flavor = "multi_thread")]
async fn browse_shelves_search_suggest_similar() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m4browse").await;
    let mut a = admin(&mut env).await;
    seed(&env.db).await;
    let r = a.post("/api/session/tenant", json!({"tenantId": "gs-test"})).await;
    assert_eq!(r.status, 200, "{}", r.text);

    for body in [
        json!({"itemType": "book", "title": "Die kleine Raupe Nimmersatt", "creator": "Eric Carle", "invNo": "RAU-1", "loanable": true, "pubYear": "1969", "language": "de", "subjects": "Tiere; Natur; Essen"}),
        json!({"itemType": "book", "title": "Der Grüffelo", "creator": "Axel Scheffler", "invNo": "GRU-1", "loanable": true, "pubYear": "1999", "language": "de", "series": "Grüffelo", "subjects": "Tiere; Wald"}),
        json!({"itemType": "book", "title": "Das Grüffelokind", "creator": "Axel Scheffler", "invNo": "GRU-2", "loanable": true, "pubYear": "2004", "language": "de", "series": "Grüffelo"}),
        json!({"itemType": "book", "title": "Rechnen mit 50% Spaß", "creator": "Mara Mathe", "invNo": "MAT-1", "loanable": true, "pubYear": "2020", "language": "en", "subjects": "Mathematik"}),
        json!({"itemType": "book", "title": "Präsenzlexikon", "creator": "Redaktion", "invNo": "LEX-1", "loanable": false, "pubYear": "2010", "subjects": "Natur"}),
    ] {
        let r = a.post("/api/items", body).await;
        assert_eq!(r.status, 200, "{}", r.text);
    }
    // Zweites Exemplar desselben Werks: Katalogsatz übernehmen
    let r = a.post("/api/items", json!({"itemType": "book", "title": "Die kleine Raupe Nimmersatt", "creator": "Eric Carle", "invNo": "RAU-2", "loanable": true, "pubYear": "1969", "language": "de", "subjects": "Tiere; Natur; Essen"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let wk: Vec<String> = {
        let c = db_client(&env.db).await;
        c.query("SELECT work_key FROM item_full WHERE inv_no IN ('RAU-1', 'RAU-2') ORDER BY inv_no", &[]).await.unwrap().iter().map(|r| r.get::<_, String>(0)).collect()
    };
    let same_work = wk.len() == 2 && wk[0] == wk[1];
    assert!(same_work, "gleicher Katalogsatz → gleiches Werk");
    let r = a.post("/api/loans", json!({"invNo": "RAU-1", "borrowerSam": "schueler.a"})).await;
    assert_eq!(r.status, 200, "{}", r.text);

    // Startseite
    let r = a.get("/api/browse").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let keys: Vec<&str> = r.json.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(keys, ["shelves", "themes", "categories", "types", "total"]);
    let shelves = r.json["shelves"].as_array().unwrap();
    let ids: Vec<&str> = shelves.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(&ids[..3], ["new", "popular", "random"], "{}", r.text);
    let new = &shelves[0];
    assert_eq!(new["title"], "Neu eingetroffen");
    assert!(new["items"][0].get("total").is_none(), "total darf in Regalen nicht stehen");
    let item_keys: Vec<&str> = new["items"][0].as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(
        item_keys,
        ["invNo", "tenantId", "tenantName", "itemType", "title", "creator", "category", "pubYear", "language", "blurb", "coverId", "copies", "availableCopies", "loanableCopies", "schools"]
    );
    let popular = &shelves[1];
    assert_eq!(titles(&popular["items"]), ["Die kleine Raupe Nimmersatt"]);
    if same_work {
        assert_eq!(popular["items"][0]["copies"], 2);
        assert_eq!(popular["items"][0]["availableCopies"], 1);
        // Das verfügbare Exemplar vertritt das Werk
        assert_eq!(popular["items"][0]["invNo"], "RAU-2");
    }
    let total_works = if same_work { 5 } else { 6 };
    assert_eq!(r.json["total"], total_works);
    assert_eq!(r.json["types"], json!([{"key": "book", "n": total_works}]));
    let tiere = find(&r.json["themes"], "key", "tiere").expect("Thema Tiere");
    assert_eq!(tiere["label"], "Tiere");
    assert_eq!(tiere["n"], 2);
    // Gleicher Startwert → gleiche Zufallsreihenfolge
    let r1 = a.get("/api/browse/search?sort=random&seed=abc").await;
    let r2 = a.get("/api/browse/search?sort=random&seed=abc").await;
    assert_eq!(titles(&r1.json["items"]), titles(&r2.json["items"]));

    // Suche mit Relevanz: gleicher Rang (Titel + Reihe) → nach Titel; Titelanfang zählt extra
    let r = a.get("/api/browse/search?q=Gr%C3%BCffelo").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["sort"], "relevance");
    assert_eq!(r.json["total"], 2);
    assert_eq!(titles(&r.json["items"]), ["Das Grüffelokind", "Der Grüffelo"]);
    assert_eq!(r.json["page"], 1);
    assert_eq!(r.json["pageSize"], 30);
    let fk: Vec<&str> = r.json["facets"].as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(fk, ["types", "categories", "total", "languages", "years", "subjects", "schools"]);
    assert_eq!(r.json["facets"]["years"], json!({"min": "1999", "max": "2004"}));
    assert_eq!(r.json["facets"]["schools"], json!([]));
    let r = a.get("/api/browse/search?q=natur").await;
    assert_eq!(titles(&r.json["items"]), ["Die kleine Raupe Nimmersatt", "Präsenzlexikon"]);
    let r = a.get("/api/browse/search?q=rechnen").await;
    assert_eq!(titles(&r.json["items"]), ["Rechnen mit 50% Spaß"]);
    // Mehrere Wörter: jedes muss vorkommen
    let r = a.get("/api/browse/search?q=raupe%20carle").await;
    assert_eq!(titles(&r.json["items"]), ["Die kleine Raupe Nimmersatt"]);
    let r = a.get("/api/browse/search?q=raupe%20scheffler").await;
    assert_eq!(r.json["total"], 0);
    // % wird wörtlich gesucht
    let r = a.get("/api/browse/search?q=50%25").await;
    assert_eq!(titles(&r.json["items"]), ["Rechnen mit 50% Spaß"]);
    let r = a.get("/api/browse/search?q=%25").await;
    assert_eq!(titles(&r.json["items"]), ["Rechnen mit 50% Spaß"]);
    // Ohne Suchwort wird nach Titel sortiert, auch wenn Relevanz verlangt ist
    let r = a.get("/api/browse/search?sort=relevance").await;
    assert_eq!(r.json["sort"], "title");
    assert_eq!(r.json["items"][0]["title"], "Das Grüffelokind");

    // Filter
    let r = a.get("/api/browse/search?subject=TIERE").await;
    assert_eq!(r.json["total"], 2, "{}", r.text);
    let r = a.get("/api/browse/search?lang=EN").await;
    assert_eq!(titles(&r.json["items"]), ["Rechnen mit 50% Spaß"]);
    let r = a.get("/api/browse/search?yearFrom=2000&yearTo=2015&sort=year").await;
    assert_eq!(titles(&r.json["items"]), ["Präsenzlexikon", "Das Grüffelokind"]);
    let r = a.get("/api/browse/search?yearFrom=20&sort=year").await;
    assert_eq!(r.json["total"], total_works, "ungültige Jahreszahl wird ignoriert");
    let r = a.get("/api/browse/search?creator=axel%20scheffler").await;
    assert_eq!(r.json["total"], 2);
    let r = a.get("/api/browse/search?type=cd").await;
    assert_eq!(r.json["total"], 0);
    let r = a.get("/api/browse/search?type=unbekannt").await;
    assert_eq!(r.json["total"], total_works);
    let r = a.get("/api/browse/search?available=1&q=raupe").await;
    if same_work {
        assert_eq!(r.json["items"][0]["availableCopies"], 1);
    }
    let r = a.get("/api/browse/search?available=1&q=lexikon").await;
    assert_eq!(r.json["total"], 0, "Präsenzbestand ist nie verfügbar");
    let r = a.get("/api/browse/search?sort=popular&shelf=popular").await;
    assert_eq!(titles(&r.json["items"]), ["Die kleine Raupe Nimmersatt"]);
    let r = a.get(&format!("/api/browse/search?category={}", "x".repeat(101))).await;
    assert_eq!(err(&r), (400, "Ungültiger Filter.".into()));
    let r = a.get("/api/browse/search?pageSize=2&page=2&sort=title").await;
    assert_eq!(r.json["page"], 2);
    assert_eq!(r.json["items"].as_array().unwrap().len(), 2);
    assert_eq!(r.json["total"], total_works);
    // Schulfilter gilt nur bei schulübergreifender Sicht
    let r = a.get("/api/browse/search?school=rs-test").await;
    assert_eq!(r.json["total"], total_works);

    // Vorschläge
    let r = a.get("/api/browse/suggest?q=g").await;
    assert_eq!(r.json, json!({"titles": [], "creators": [], "subjects": []}));
    let r = a.get("/api/browse/suggest?q=gr%C3%BC").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(titles(&r.json["titles"]), ["Das Grüffelokind", "Der Grüffelo"]);
    assert_eq!(r.json["creators"], json!([]));
    let r = a.get("/api/browse/suggest?q=SCHEFF").await;
    assert_eq!(r.json["creators"], json!([{"name": "Axel Scheffler", "n": 2}]));
    let r = a.get("/api/browse/suggest?q=tie").await;
    assert_eq!(r.json["subjects"], json!([{"name": "Tiere", "n": 2}]));
    let r = a.get("/api/browse/suggest?q=at").await;
    let subj: Vec<&str> = r.json["subjects"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert_eq!(subj, ["Natur", "Mathematik"], "mehr Werke zuerst");

    // Ähnliche Titel: gleiche Reihe + gleiche Person (6) vor gemeinsamem Schlagwort (2)
    let r = a.get("/api/browse/similar/GRU-1").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(titles(&r.json["items"]), ["Das Grüffelokind", "Die kleine Raupe Nimmersatt"]);
    assert!(r.json["items"][0].get("total").is_none());
    let r = a.get("/api/browse/similar/gru-2").await;
    assert_eq!(titles(&r.json["items"]), ["Der Grüffelo"]);
    let r = a.get("/api/browse/similar/NICHT-DA").await;
    assert_eq!(err(&r), (404, "Medium nicht gefunden.".into()));

    // Ohne Anmeldung kein Stöbern (Gastzugang ist aus)
    let mut anon = env.server.as_ref().unwrap().client();
    let r = anon.get("/api/browse").await;
    assert_eq!(r.status, 401);

    env.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn images_cache_sync_covers() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m4meta").await;
    let mut a = admin(&mut env).await;
    seed(&env.db).await;
    let b64 = |b: &[u8]| {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(b)
    };

    // Quellen
    let r = a.get("/api/meta/sources").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let k: Vec<&str> = r.json.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(k, ["enabled", "sources", "cacheEnabled", "coversEnabled", "imagesEnabled"]);

    // Bilder: falsche Größe, kein Bild, Standardgröße
    let r = a.post("/api/images", json!({"data": b64(&fake_png(300, 300))})).await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert!(err(&r).1.starts_with("Das Bild muss genau 400 × 600 Pixel groß sein (ist 300 × 300)."), "{}", r.text);
    let r = a.post("/api/images", json!({"data": b64(b"kein bild, aber lang genug fuer den kopf")})).await;
    assert_eq!(err(&r), (400, "Nur JPEG-, PNG-, GIF- und WebP-Bilder werden unterstützt.".into()));
    let png = fake_png(400, 600);
    let r = a.post("/api/images", json!({"data": b64(&png), "source": "test:upload"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["width"], 400);
    assert_eq!(r.json["height"], 600);
    let id = r.json["imageId"].as_i64().unwrap();
    // Dasselbe Bild noch einmal: gleiche ID
    let r = a.post("/api/images", json!({"data": b64(&png)})).await;
    assert_eq!(r.json["imageId"].as_i64(), Some(id), "{}", r.text);
    let r = a.get(&format!("/api/images/{id}")).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.headers["content-type"], "image/png");
    assert!(r.headers["etag"].to_str().unwrap().starts_with('"'));
    let r = a.get("/api/images/999999").await;
    assert_eq!(err(&r), (404, "Bild nicht gefunden.".into()));
    let r = a.get("/api/images/todo").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!((r.json["width"].as_i64(), r.json["height"].as_i64()), (Some(400), Some(600)));

    // Zwischenspeicher
    let r = a.get("/api/admin/meta-cache").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["images"]["total"], 1);
    assert_eq!(r.json["images"]["normalized"], 1);
    assert_eq!(r.json["pendingChanges"], 0);
    let r = a.delete("/api/admin/meta-cache").await;
    assert_eq!(err(&r), (400, "Bitte geben Sie an, was geleert werden soll (expired, unused).".into()));
    {
        let c = db_client(&env.db).await;
        c.batch_execute("INSERT INTO meta_records (tenant_id, item_type, title, created_by, updated_by) VALUES (NULL, 'book', 'Nur im Zwischenspeicher', 'test', 'test')").await.unwrap();
    }
    let r = a.get("/api/admin/meta-cache").await;
    assert_eq!(r.json["records"]["cacheOnly"], 1, "{}", r.text);
    let r = a.delete("/api/admin/meta-cache?kind=unused").await;
    assert_eq!(r.json, json!({"ok": true, "deleted": 1}));

    // Abgleich und Cover: Status ohne laufenden Hintergrundlauf
    let r = a.get("/api/meta/sync/status").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["job"]["running"], false);
    let ck: Vec<&str> = r.json["counts"].as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(ck, ["eligible", "unchecked", "open", "proposed", "dismissed", "noSummary"]);
    let r = a.get("/api/meta/sync").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.get("/api/meta/sync?kind=unbekannt").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.get("/api/meta/sync?kind=Buch").await;
    assert_eq!(err(&r), (400, "Ungültige Grundart.".into()));
    let r = a.get("/api/meta/covers/status").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let ck: Vec<&str> = r.json["counts"].as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(ck, ["eligible", "missing", "withCover", "proposed", "jobable"]);
    let r = a.get("/api/covers/job").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["running"], false);

    env.finish().await;
}
