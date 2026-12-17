//! Meilenstein 5: Verwaltung – Mandanten (Schulen) anlegen und ändern, Leihfristen je Grundart, Altersstufen, Farbe,
//! Netze für das Stöbern ohne Anmeldung, Logo, Statistik, Protokoll und AD-Abgleich (ohne AD: nur Status und Start).

mod common;
use common::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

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

fn tenant<'a>(list: &'a Value, id: &str) -> &'a Value {
    list["tenants"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap_or_else(|| panic!("Mandant {id} fehlt: {list}"))
}

fn fake_png(w: u32, h: u32) -> Vec<u8> {
    let mut b = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    b.extend(std::iter::repeat_n(7u8, 512));
    b
}

fn b64(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(b)
}

#[tokio::test(flavor = "multi_thread")]
async fn tenants_create_update_validate() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m5tenants").await;
    let mut a = admin(&mut env).await;

    // Prüfungen beim Anlegen (Reihenfolge wie im Original)
    let r = a.post("/api/admin/tenants", json!({"id": "GS Nord", "name": "Grundschule Nord"})).await;
    assert_eq!(err(&r), (400, "Das Kürzel darf nur Kleinbuchstaben, Ziffern und Bindestriche enthalten (2–39 Zeichen).".into()));
    let r = a.post("/api/admin/tenants", json!({"id": "gs-nord", "name": "G"})).await;
    assert_eq!(err(&r), (400, "Der Name ist zu kurz.".into()));
    let r = a.post("/api/admin/tenants", json!({"id": "gs-nord", "name": "Grundschule Nord", "adUserOu": "Schule Nord"})).await;
    assert_eq!(err(&r), (400, "Der Wert für 'adUserOu' ist kein gültiger Distinguished Name (z. B. OU=Schule1,OU=Schulen,DC=schule,DC=example).".into()));
    let r = a.post("/api/admin/tenants", json!({"id": "gs-nord", "name": "Grundschule Nord", "loanDays": {"xyz": 5}})).await;
    assert_eq!(err(&r), (400, "Unbekannte Grundart 'xyz'.".into()));
    let r = a.post("/api/admin/tenants", json!({"id": "gs-nord", "name": "Grundschule Nord", "loanDays": {"book": 400}})).await;
    assert_eq!(err(&r), (400, "Die Leihfrist für „Buch“ muss zwischen 1 und 365 Tagen liegen.".into()));
    let r = a.post("/api/admin/tenants", json!({"id": "gs-nord", "name": "Grundschule Nord", "loanDays": [1]})).await;
    assert_eq!(err(&r), (400, "Die Leihfristen je Grundart müssen als Zuordnung Grundart → Tage angegeben werden.".into()));
    let r = a.post("/api/admin/tenants", json!({"id": "gs-nord", "name": "Grundschule Nord", "maxRenewals": 21})).await;
    assert_eq!(r.status, 400, "{}", r.text);
    let r = a.post("/api/admin/tenants", json!({"id": "gs-nord", "name": "Grundschule Nord", "brandColor": "blau"})).await;
    assert_eq!(err(&r), (400, "Die Farbe der Schule muss im Format #rrggbb angegeben werden (z. B. #1f6fd1).".into()));
    let r = a.post("/api/admin/tenants", json!({"id": "gs-nord", "name": "Grundschule Nord", "ageGroups": "gs"})).await;
    assert_eq!(err(&r), (400, "Die Altersstufen müssen als Liste angegeben werden.".into()));
    let r = a.post("/api/admin/tenants", json!({"id": "gs-nord", "name": "Grundschule Nord", "ageGroups": ["xx"]})).await;
    assert_eq!(err(&r), (400, "Unbekannte Altersstufe 'xx' (erlaubt: gs, os, gy).".into()));
    let r = a.post("/api/admin/tenants", json!({"id": "gs-nord", "name": "Grundschule Nord", "guestSubnets": ["kein netz"]})).await;
    assert_eq!(r.status, 400, "{}", r.text);

    // Anlegen
    let r = a
        .post(
            "/api/admin/tenants",
            json!({"id": "GS-Nord", "name": "Grundschule Nord", "adUserOu": "OU=Nord, OU=Schulen,DC=schule,DC=example", "loanDays": {"book": 21, "cd": "", "magazine": null},
                   "maxRenewals": 3, "brandColor": "#1F6FD1", "ageGroups": ["os", "gs", "os"], "guestSubnets": ["10.20.0.0/16", "10.10.0.0/16"]}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json, json!({"ok": true, "id": "gs-nord"}));
    let r = a.post("/api/admin/tenants", json!({"id": "rs-sued", "name": "Realschule Süd", "shortName": "RS Süd"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    // Doppeltes Kürzel: Fehler der Datenbank
    let r = a.post("/api/admin/tenants", json!({"id": "rs-sued", "name": "Noch einmal"})).await;
    assert!(r.status >= 400, "{}", r.text);
    // Überschneidende OU und Netze
    let r = a.post("/api/admin/tenants", json!({"id": "gs-nord-2", "name": "Außenstelle", "adUserOu": "OU=Klasse1,OU=Nord,OU=Schulen,DC=schule,DC=example"})).await;
    assert_eq!(err(&r), (409, "Die OU überschneidet sich mit der Schule 'Grundschule Nord'. Jede Schul-OU muss getrennt sein.".into()));
    let r = a.post("/api/admin/tenants", json!({"id": "gs-west", "name": "Grundschule West", "guestSubnets": ["10.20.5.0/24"]})).await;
    assert_eq!(r.status, 409, "{}", r.text);
    assert!(err(&r).1.contains("Grundschule Nord"), "{}", r.text);

    let r = a.get("/api/admin/tenants").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let ids: Vec<&str> = r.json["tenants"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["gs-nord", "rs-sued"], "sortiert nach Name");
    let t = tenant(&r.json, "gs-nord");
    let keys: Vec<&str> = t.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(
        keys,
        ["id", "name", "shortName", "adUserOu", "adTeacherGroup", "adTeacherOu", "maxRenewals", "maxLoansPerUser", "active", "brandColor", "logo", "ageGroups", "guestSubnets", "guestBrowse", "guestGroups", "itemCount", "userCount", "loanDays"]
    );
    assert_eq!(t["shortName"], "Grundschule Nord");
    assert_eq!(t["adTeacherGroup"], Value::Null);
    assert_eq!(t["maxRenewals"], 3);
    assert_eq!(t["maxLoansPerUser"], 10);
    assert_eq!(t["brandColor"], "#1f6fd1");
    assert_eq!(t["ageGroups"], json!(["gs", "os"]));
    assert_eq!(t["guestSubnets"], json!(["10.10.0.0/16", "10.20.0.0/16"]));
    assert_eq!(t["loanDays"], json!({"book": 21}));
    assert_eq!(tenant(&r.json, "rs-sued")["loanDays"], json!({}));
    assert_eq!(tenant(&r.json, "rs-sued")["shortName"], "RS Süd");
    // Standardrechte der neuen Schule
    let grants: i64 = db_client(&env.db).await.query_one("SELECT count(*) FROM perm_grants WHERE tenant_id = 'gs-nord'", &[]).await.unwrap().get(0);
    assert!(grants > 0, "Standardrechte fehlen");

    // Ändern: fehlende Schlüssel lassen Farbe, Altersstufen, Netze und Leihfristen unverändert
    let r = a.put("/api/admin/tenants/gs-nord", json!({"name": "Grundschule Nord (neu)", "adUserOu": "OU=Nord,OU=Schulen,DC=schule,DC=example", "active": false})).await;
    assert_eq!(r.json, json!({"ok": true}), "{}", r.text);
    let r = a.get("/api/admin/tenants").await;
    let t = tenant(&r.json, "gs-nord");
    assert_eq!(t["name"], "Grundschule Nord (neu)");
    assert_eq!(t["active"], false);
    assert_eq!(t["maxRenewals"], 2, "fehlender Wert → Standard");
    assert_eq!(t["brandColor"], "#1f6fd1");
    assert_eq!(t["ageGroups"], json!(["gs", "os"]));
    assert_eq!(t["guestSubnets"], json!(["10.10.0.0/16", "10.20.0.0/16"]));
    assert_eq!(t["loanDays"], json!({"book": 21}));
    // … und mit Schlüssel werden sie geleert
    let r = a.put("/api/admin/tenants/gs-nord", json!({"name": "Grundschule Nord", "adUserOu": "OU=Nord,OU=Schulen,DC=schule,DC=example", "brandColor": "", "ageGroups": [], "guestSubnets": [], "loanDays": {}})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.get("/api/admin/tenants").await;
    let t = tenant(&r.json, "gs-nord");
    assert_eq!((t["brandColor"].clone(), t["ageGroups"].clone(), t["guestSubnets"].clone(), t["loanDays"].clone()), (Value::Null, json!([]), json!([]), json!({})));
    assert_eq!(t["active"], true);
    let r = a.put("/api/admin/tenants/gibt-es-nicht", json!({"name": "Niemand"})).await;
    assert_eq!(err(&r), (404, "Mandant nicht gefunden.".into()));
    // Eigene OU darf beim Ändern gleich bleiben, fremde nicht; ohne adUserOu wird die OU geleert
    let r = a.put("/api/admin/tenants/rs-sued", json!({"name": "Realschule Süd", "adUserOu": "OU=Nord,OU=Schulen,DC=schule,DC=example"})).await;
    assert_eq!(r.status, 409, "{}", r.text);

    // Statistik
    let r = a.get("/api/admin/stats").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let s = tenant(&r.json, "gs-nord");
    let keys: Vec<&str> = s.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(keys, ["id", "name", "shortName", "active", "items", "loaned", "overdue", "users", "teachers"]);
    assert_eq!(s["items"], 0);

    // Protokoll mit Suche und Seiten
    let r = a.get("/api/admin/audit?q=tenant.create").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["total"], 2, "{}", r.text);
    assert_eq!(r.json["pageSize"], 50);
    let first = &r.json["items"][0];
    assert_eq!(first["action"], "tenant.create");
    assert_eq!(first["target"], "rs-sued", "neueste zuerst");
    assert_eq!(first["actor"], "admin.lokal");
    let det: Value = serde_json::from_str(first["details"].as_str().unwrap()).unwrap();
    assert_eq!(det["name"], "Realschule Süd");
    let r = a.get("/api/admin/audit?q=tenant.update%20gs-nord&pageSize=1").await;
    assert_eq!(r.json["total"], 2);
    assert_eq!(r.json["items"].as_array().unwrap().len(), 1);
    let det: Value = serde_json::from_str(r.json["items"][0]["details"].as_str().unwrap()).unwrap();
    assert_eq!(det["loanDays"], 0);
    assert_eq!(det["guestSubnets"], json!([]));

    env.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tenant_logo_and_ad_sync() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m5logo").await;
    let mut a = admin(&mut env).await;
    let r = a.post("/api/admin/tenants", json!({"id": "gs-nord", "name": "Grundschule Nord"})).await;
    assert_eq!(r.status, 200, "{}", r.text);

    // Logo
    let r = a.get("/api/tenants/gs-nord/logo").await;
    assert_eq!(err(&r), (404, "Kein Logo hinterlegt.".into()));
    let r = a.post("/api/admin/tenants/gs-nord/logo", json!({})).await;
    assert_eq!(err(&r), (400, "Es wurde kein Bild übermittelt.".into()));
    let r = a.post("/api/admin/tenants/gs-nord/logo", json!({"data": b64(&fake_png(2400, 100))})).await;
    assert_eq!(r.status, 422, "{}", r.text);
    let png = fake_png(120, 60);
    let r = a.post("/api/admin/tenants/gibt-es-nicht/logo", json!({"data": b64(&png)})).await;
    assert_eq!(err(&r), (404, "Schule nicht gefunden.".into()));
    let r = a.post("/api/admin/tenants/gs-nord/logo", json!({"data": format!("data:image/png;base64,{}", b64(&png))})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let logo = r.json["logo"].as_str().unwrap().to_string();
    assert_eq!(logo.len(), 16);
    let r = a.get("/api/tenants/gs-nord/logo").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.headers["content-type"], "image/png");
    assert_eq!(r.headers["cache-control"], "private, max-age=86400");
    let etag = r.headers["etag"].to_str().unwrap().to_string();
    assert!(etag.starts_with(&format!("\"{logo}")), "{etag}");
    let res = a.http.get(format!("{}/api/tenants/gs-nord/logo", a.base)).header("If-None-Match", etag.clone()).send().await.unwrap();
    assert_eq!(res.status().as_u16(), 304);
    let r = a.get("/api/admin/tenants").await;
    assert_eq!(tenant(&r.json, "gs-nord")["logo"], logo);
    let r = a.delete("/api/admin/tenants/gs-nord/logo").await;
    assert_eq!(r.json, json!({"ok": true}));
    let r = a.delete("/api/admin/tenants/gs-nord/logo").await;
    assert_eq!(r.json, json!({"ok": true}), "auch ohne Logo");
    let n: i64 = db_client(&env.db).await.query_one("SELECT count(*) FROM audit_log WHERE action = 'tenant.logo.delete'", &[]).await.unwrap().get(0);
    assert_eq!(n, 1, "nur tatsächliches Löschen wird protokolliert");
    let r = a.get("/api/tenants/gs-nord/logo").await;
    assert_eq!(r.status, 404);

    // AD-Abgleich ohne AD: Status „Local“, Start läuft im Hintergrund und endet
    let r = a.get("/api/admin/sync").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let keys: Vec<&str> = r.json.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(keys, ["mode", "running", "lastStart", "lastEnd", "lastOk", "message"]);
    assert_eq!(r.json["mode"], "Local");
    assert_eq!(r.json["running"], false);
    let r = a.post("/api/admin/sync", json!({})).await;
    assert!(r.status == 200 || r.status == 409, "{}", r.text);
    let t0 = Instant::now();
    loop {
        let r = a.get("/api/admin/sync").await;
        if r.json["running"] == false && !r.json["lastEnd"].is_null() {
            assert!(r.json["lastStart"].is_string());
            assert!(r.json["lastOk"].is_boolean(), "{}", r.text);
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "AD-Abgleich endet nicht: {}", r.text);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let n: i64 = db_client(&env.db).await.query_one("SELECT count(*) FROM audit_log WHERE action = 'ad.sync.start'", &[]).await.unwrap().get(0);
    assert!(n >= 1);

    env.finish().await;
}
