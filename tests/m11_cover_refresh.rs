//! „Vorhandene Cover neu abrufen“ (Schulträger): Titelbilder aus Cover-Diensten werden durch größere ersetzt;
//! von Hand hochgeladene Bilder, Titel mit offenem Vorschlag und zu kleine Treffer bleiben unberührt.

mod common;
use common::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PW: &str = "Sehr-Geheimes-Kennwort-42";

/// PNG-Kopf mit den Abmessungen (die Prüfung liest nur Typ und Größe aus den ersten Bytes)
fn png(w: u32, h: u32) -> Vec<u8> {
    let mut b = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
    b
}

/// ISBN-13 mit gültiger Prüfziffer: 978, dann `d`, dann feste Ziffern
fn isbn13(d: u32) -> String {
    let p = format!("978{d}16148410");
    let sum: u32 = p.chars().enumerate().map(|(i, c)| c.to_digit(10).unwrap() * if i % 2 == 0 { 1 } else { 3 }).sum();
    format!("{p}{}", (10 - sum % 10) % 10)
}

/// Kleiner HTTP-Server als „eigener Cover-Dienst“: /<isbn>.jpg liefert ein Bild. Maßgeblich ist die Ziffer nach „978“ (bei der ISBN-10 die erste):
/// 5 = zu kleines Bild, 6 = kein Bild, sonst ein ausreichend großes
async fn cover_service() -> u16 {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { return };
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                let isbn = path.trim_start_matches('/').trim_end_matches(".jpg").to_string();
                let d = if isbn.len() == 13 { isbn.chars().nth(3) } else { isbn.chars().next() };
                let body = if d == Some('6') {
                    None
                } else if d == Some('5') {
                    Some(png(200, 300))
                } else {
                    Some(png(500, 750))
                };
                let resp = match body {
                    Some(b) => {
                        let mut r = format!("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len()).into_bytes();
                        r.extend(b);
                        r
                    }
                    None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                };
                let _ = s.write_all(&resp).await;
                let _ = s.shutdown().await;
            });
        }
    });
    port
}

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
    assert_eq!(a.login("admin.lokal", PW).await.status, 200);
    a
}

async fn wait_job(a: &mut Client) -> Value {
    let t = Instant::now();
    loop {
        let r = a.get("/api/covers/job").await;
        assert_eq!(r.status, 200, "{}", r.text);
        if r.json["running"] == json!(false) && !r.json["ended"].is_null() {
            return r.json;
        }
        assert!(t.elapsed() < Duration::from_secs(60), "Cover-Lauf endet nicht: {}", r.text);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn refresh_replaces_only_service_covers() {
    if !db_available() {
        return;
    }
    let port = cover_service().await;
    let cfg = json!({ "Library": { "Metadata": {
        "Images": { "AllowHttp": true, "AllowPrivateHosts": true },
        "Covers": { "Providers": ["template"], "TemplateUrl": format!("http://127.0.0.1:{port}/{{isbn}}.jpg") } } } });
    let mut env = TestEnv::new("m11refresh").await;
    let mut a = admin(&mut env, cfg).await;

    // Titel: A (Cover-Dienst, wird ersetzt), B (von Hand hochgeladen), C (Cover-Dienst, aber offener Vorschlag), D (Dienst liefert nur ein kleines Bild),
    // E (Dienst kennt den Titel nicht), F (über die Bildersuche gewählt)
    let c = db_client(&env.db).await;
    c.batch_execute(
        "INSERT INTO tenants (id, name, short_name) VALUES ('111111', 'Schule Eins', 'Eins');
         INSERT INTO images (sha256, content_type, byte_size, data, source, created_by, normalized) VALUES
           (repeat('1', 64), 'image/png', 1, '\\x00', 'openlibrary', 'cover-job', false),
           (repeat('2', 64), 'image/png', 1, '\\x00', 'upload', 'lehrer', true),
           (repeat('3', 64), 'image/png', 1, '\\x00', 'normalized', 'admin.lokal', true),
           (repeat('4', 64), 'image/png', 1, '\\x00', 'openlibrary', 'cover-job', true),
           (repeat('5', 64), 'image/png', 1, '\\x00', 'googlebooks', 'cover-job', true),
           (repeat('6', 64), 'image/png', 1, '\\x00', 'googlebooks', 'lehrer', true);",
    )
    .await
    .unwrap();
    let mut ids = Vec::new();
    for (i, (isbn, sha)) in [(isbn13(1), '1'), (isbn13(2), '2'), (isbn13(3), '3'), (isbn13(5), '4'), (isbn13(6), '5'), (isbn13(4), '6')].iter().enumerate() {
        let id: i64 = c
            .query_one(
                &format!("INSERT INTO meta_records (item_type, title, isbn, cover_id, cover_checked_at) VALUES ('book', $1, $2, (SELECT id FROM images WHERE sha256 = repeat('{sha}', 64)), now() - interval '40 days') RETURNING id"),
                &[&format!("Titel {}", (b'A' + i as u8) as char), isbn],
            )
            .await
            .unwrap()
            .get(0);
        c.execute("INSERT INTO items (inv_no, tenant_id, item_type, meta_id) VALUES ($1, '111111', 'book', $2)", &[&format!("T-{i}"), &id]).await.unwrap();
        ids.push(id);
    }
    let (ra, rb, rc, rd, re, rf) = (ids[0], ids[1], ids[2], ids[3], ids[4], ids[5]);
    c.execute("INSERT INTO meta_changes (record_id, tenant_id, proposed_by, changes, base_version, origin) VALUES ($1, '111111', 'x', '{\"publisher\": {\"old\": null, \"new\": \"V\"}}'::jsonb, 1, 'edit')", &[&rc]).await.unwrap();
    let cover = |id: i64| {
        let db = env.db.clone();
        async move { db_client(&db).await.query_one("SELECT cover_id, version::bigint FROM meta_records WHERE id = $1", &[&id]).await.map(|r| (r.get::<_, Option<i64>>(0), r.get::<_, i64>(1))).unwrap() }
    };
    let before: Vec<_> = futures_util::future::join_all(ids.iter().map(|i| cover(*i))).await;

    // Nur die Schulträger-Administration darf erneuern
    let r = a.post("/api/covers/job", json!({"refresh": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let end = wait_job(&mut a).await;
    assert_eq!(end["ok"], json!(true), "{end}");
    assert_eq!(end["found"], json!(1), "genau ein Titel wird ersetzt: {end}");

    let after: Vec<_> = futures_util::future::join_all(ids.iter().map(|i| cover(*i))).await;
    assert_ne!(after[0].0, before[0].0, "Titel A bekommt das neue Bild");
    assert_eq!(after[0].1, before[0].1 + 1);
    let a_src: (String, String) = {
        let r = db_client(&env.db).await.query_one("SELECT source, created_by FROM images WHERE id = $1", &[&after[0].0.unwrap()]).await.unwrap();
        (r.get(0), r.get(1))
    };
    assert_eq!(a_src, ("template".to_string(), "cover-refresh".to_string()));
    for (i, name) in [(1, "B (hochgeladen)"), (2, "C (offener Vorschlag)"), (3, "D (nur kleines Bild)"), (4, "E (kein Bild beim Dienst)"), (5, "F (Bildersuche)")] {
        assert_eq!(after[i], before[i], "Titel {name} bleibt unverändert");
    }
    let _ = (rb, rc, rd, re, rf, ra);

    // Zweiter Lauf: Titel A ist soeben geprüft, D und E zählen ebenfalls als geprüft; B, C und F kommen nie in Frage
    let r = a.post("/api/covers/job", json!({"refresh": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let end = wait_job(&mut a).await;
    assert_eq!(end["total"], json!(0), "nichts mehr zu prüfen: {end}");
}

#[tokio::test(flavor = "multi_thread")]
async fn refresh_is_for_the_school_authority_only() {
    if !db_available() {
        return;
    }
    let mut env = TestEnv::new("m11refreshperm").await;
    let mut a = admin(&mut env, json!({})).await;
    db_client(&env.db).await.batch_execute("INSERT INTO tenants (id, name, short_name) VALUES ('111111', 'Schule Eins', 'Eins')").await.unwrap();
    let r = a.post("/api/admin/accounts", json!({"sam": "lehrer.eins", "displayName": "Lehrkraft", "role": "teacher", "tenantId": "111111", "password": PW, "mustChange": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.post("/api/session/tenant", json!({"tenantId": "111111"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.put("/api/perms/subject", json!({"subjectType": "user", "subjectKey": "lehrer.eins", "permissions": ["items.edit"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let mut t = env.server.as_ref().unwrap().client();
    assert_eq!(t.login("lehrer.eins", PW).await.status, 200);
    let r = t.post("/api/covers/job", json!({"refresh": true})).await;
    assert_eq!(r.status, 403, "{}", r.text);
}
