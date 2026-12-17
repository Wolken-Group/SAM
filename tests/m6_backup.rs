//! Meilenstein 6: Sicherung – Gesamtsicherung (pg_dump) mit Prüfen, Herunterladen und Löschen; Revisionen je Schule mit Vorschau
//! (Trockenlauf) und Wiederherstellung in einer Transaktion; Prüfsummen, Mandantengrenze und Fehlermeldungen.

mod common;
use common::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const PG_BIN: &str = "/usr/lib/postgresql/16/bin";

async fn seed(db: &str) {
    db_client(db)
        .await
        .batch_execute(
            "INSERT INTO tenants (id, name, short_name) VALUES ('gs-test', 'Grundschule Test', 'GS Test'), ('rs-test', 'Realschule Test', 'RS Test');
             INSERT INTO users (sam, tenant_id, display_name, is_teacher) VALUES
               ('schueler.a', 'gs-test', 'Anna Schüler', false),
               ('schueler.b', 'rs-test', 'Ben Schüler', false),
               ('lehrer.c', 'gs-test', 'Clara Lehrer', true);",
        )
        .await
        .unwrap();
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

fn keys(v: &Value) -> Vec<String> {
    v.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default()
}

async fn count(db: &str, sql: &str) -> i64 {
    db_client(db).await.query_one(sql, &[]).await.unwrap().get(0)
}

fn temp_root(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("sam-backup-{tag}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn settings(path: &str, contents: Value) -> Value {
    json!({
        "enabled": false, "mode": "daily", "everyHours": 24, "atTime": "02:00", "weekday": 1, "path": path,
        "keepCount": 14, "keepDays": 0, "tenantKeepCount": 14, "tenantKeepDays": 0, "tenantWithFull": false, "contents": contents,
    })
}

/// Auf das Ende des laufenden Auftrags warten und das Ergebnis liefern
async fn wait_job(c: &mut Client, status_path: &str) -> Value {
    let t0 = Instant::now();
    loop {
        let r = c.get(status_path).await;
        assert_eq!(r.status, 200, "{}", r.text);
        if !r.json["job"]["running"].as_bool().unwrap_or(false) && !r.json["result"].is_null() {
            return r.json["result"].clone();
        }
        assert!(t0.elapsed() < Duration::from_secs(120), "Auftrag endet nicht: {}", r.text);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn full_backup_run_verify_download_delete() {
    if !db_available() {
        return;
    }
    let root = temp_root("full");
    let mut env = TestEnv::new("m6full").await;
    let mut a = admin(&mut env, json!({ "Backup": { "PgDumpPath": PG_BIN } })).await;
    seed(&env.db).await;

    // Übersicht: Schlüssel und Reihenfolge wie im Original
    let r = a.get("/api/admin/backup").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(keys(&r.json), ["settings", "state", "nextRun", "lastRun", "runs", "path", "files", "schools", "contents", "tools", "defaults", "platform", "serverNow", "job"]);
    assert_eq!(keys(&r.json["job"]), ["running", "phase", "started", "type", "tenant", "name", "own"]);
    assert_eq!(keys(&r.json["path"]), ["resolved", "exists", "error", "freeBytes"]);
    assert_eq!(r.json["tools"]["pgDump"], true, "{}", r.json["tools"]);
    assert_eq!(r.json["tools"]["warning"], "");
    assert_eq!(r.json["tools"]["serverMajor"], 16);
    assert_eq!(r.json["schools"].as_array().unwrap().len(), 2);
    assert_eq!(r.json["defaults"]["keepCount"], 14);
    assert_eq!(r.json["platform"], "linux");

    // Speicherpfad prüfen und Einstellungen speichern
    let p = root.to_string_lossy().to_string();
    let r = a.post("/api/admin/backup/check", json!({ "path": p })).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["ok"], true, "{}", r.text);
    let r = a.put("/api/admin/backup", settings(&p, json!(["mailqueue"]))).await;
    assert_eq!(
        err(&r),
        (400, "Ausleihen, Titelbilder, Protokoll und Mail-Warteschlange lassen sich nur zusammen mit „Stammdaten und Bestand“ sichern (sie verweisen darauf).".into())
    );
    let r = a.put("/api/admin/backup", settings(&p, json!(["catalog", "loans", "audit", "config"]))).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["check"], Value::Null);
    assert_eq!(r.json["path"]["resolved"], p.as_str());
    assert_eq!(r.json["settings"]["contents"], json!(["catalog", "loans", "audit", "config"]));

    // Lauf starten und abwarten
    let r = a.post("/api/admin/backup/run", json!({ "description": "Test vor dem Update" })).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json, json!({ "ok": true }));
    let res = wait_job(&mut a, "/api/admin/backup/status").await;
    assert_eq!(res["ok"], true, "{res}\n{}", env.server.as_ref().unwrap().log_text());
    assert_eq!(res["type"], "full");
    let name = res["folder"].as_str().unwrap().to_string();
    assert!(name.starts_with("bibliothek-"), "{name}");

    let r = a.get("/api/admin/backup").await;
    let files = r.json["files"].as_array().unwrap().clone();
    assert_eq!(files.len(), 1, "{}", r.text);
    assert_eq!(files[0]["name"], name.as_str());
    assert_eq!(r.json["lastRun"]["status"], "ok");
    let dir = root.join(&name);
    assert!(dir.join("database.dump").is_file());
    assert!(dir.join("manifest.json").is_file());
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["description"], "Test vor dem Update");
    // Sicherungen enthalten nie Daten von app_secrets oder rescue_access
    let excl = manifest["database"]["excludedData"].to_string();
    assert!(excl.contains("app_secrets") && excl.contains("rescue_access"), "{manifest}");

    // Prüfen
    let r = a.post(&format!("/api/admin/backup/files/{name}/verify"), json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(keys(&r.json), ["ok", "checked", "problems", "checksum"]);
    assert_eq!(r.json["ok"], true, "{}", r.text);
    assert_eq!(r.json["checksum"], manifest["checksum"]);

    // Herunterladen (ZIP ohne Kompression, mit Ordnernamen)
    let resp = a.http.get(format!("{}/api/admin/backup/files/{name}/download", a.base)).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(resp.headers()["content-type"], "application/zip");
    assert_eq!(resp.headers()["content-disposition"].to_str().unwrap(), format!("attachment; filename=\"{name}.zip\""));
    let bytes = resp.bytes().await.unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).unwrap();
    let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
    assert!(names.contains(&format!("{name}/manifest.json")), "{names:?}");
    assert!(names.contains(&format!("{name}/database.dump")), "{names:?}");
    assert_eq!(z.by_name(&format!("{name}/manifest.json")).unwrap().compression(), zip::CompressionMethod::Stored);

    // Manipulierte Datei fällt auf
    std::fs::write(dir.join("database.dump"), b"kaputt").unwrap();
    let r = a.post(&format!("/api/admin/backup/files/{name}/verify"), json!({})).await;
    assert_eq!(r.json["ok"], false);
    assert_eq!(r.json["problems"], json!(["Prüfsumme stimmt nicht: database.dump"]));

    // Löschen; danach nicht mehr vorhanden
    let r = a.delete(&format!("/api/admin/backup/files/{name}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(!dir.exists());
    let r = a.post(&format!("/api/admin/backup/files/{name}/verify"), json!({})).await;
    assert_eq!(err(&r), (404, "Sicherung nicht gefunden.".into()));
    assert!(count(&env.db, "SELECT count(*) FROM audit_log WHERE action IN ('backup.settings','backup.start','backup.verify','backup.download','backup.delete')").await >= 6);

    env.finish().await;
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn tenant_revision_preview_restore() {
    if !db_available() {
        return;
    }
    let root = temp_root("tenant");
    let mut env = TestEnv::new("m6tenant").await;
    let mut a = admin(&mut env, json!({ "Backup": { "PgDumpPath": PG_BIN } })).await;
    seed(&env.db).await;
    let db = env.db.clone();
    let p = root.to_string_lossy().to_string();

    // Ohne gewählte Schule
    let r = a.get("/api/backup/school").await;
    assert_eq!(err(&r), (400, "Bitte wählen Sie oben zuerst eine Schule aus.".into()));
    let r = a.post("/api/session/tenant", json!({"tenantId": "gs-test"})).await;
    assert_eq!(r.status, 200, "{}", r.text);

    // Ohne Speicherpfad: Hinweis, Revision anlegen nicht möglich
    let r = a.put("/api/admin/backup", settings("", json!(["catalog"]))).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.get("/api/backup/school").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        keys(&r.json),
        ["tenant", "settings", "defaults", "contents", "revisions", "runs", "nextRun", "pathOk", "pathError", "job", "result", "serverNow"]
    );
    assert_eq!(r.json["tenant"], json!({"id": "gs-test", "name": "Grundschule Test", "shortName": "GS Test"}));
    assert_eq!(r.json["settings"]["own"], false);
    assert_eq!(r.json["settings"]["contents"], json!(["catalog", "loans", "images", "audit"]));
    assert_eq!(r.json["contents"].as_array().unwrap().len(), 4);

    // Speicherpfad setzen, Bestand anlegen
    let r = a.put("/api/admin/backup", settings(&p, json!(["catalog"]))).await;
    assert_eq!(r.status, 200, "{}", r.text);
    for (inv, title) in [("GS-1", "Die kleine Raupe"), ("GS-2", "Der Grüffelo")] {
        let r = a.post("/api/items", json!({"itemType": "book", "title": title, "invNo": inv, "loanable": true})).await;
        assert_eq!(r.status, 200, "{}", r.text);
    }

    // Einstellungen der Schule
    let r = a.put("/api/backup/school", json!({"enabled": false, "mode": "monthly", "contents": ["loans"]})).await;
    assert_eq!(err(&r), (400, "Das Intervall muss „alle n Stunden“, „täglich“ oder „wöchentlich“ sein.".into()));
    let r = a.put("/api/backup/school", json!({"enabled": false, "mode": "daily", "contents": "loans"})).await;
    assert_eq!(err(&r), (400, "Bitte wählen Sie die Inhalte der Sicherung aus.".into()));
    let r = a.put("/api/backup/school", json!({"enabled": false, "mode": "daily", "keepCount": "", "contents": ["loans", "audit"]})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.json["settings"]["own"], true);
    assert_eq!(r.json["settings"]["keepCount"], Value::Null);
    assert_eq!(r.json["settings"]["effectiveKeepCount"], 14);
    assert_eq!(r.json["settings"]["contents"], json!(["catalog", "loans", "audit"]));

    // Revision anlegen
    let r = a.post("/api/backup/school/run", json!({"description": "Vor der Inventur"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let res = wait_job(&mut a, "/api/backup/school/status").await;
    assert_eq!(res["ok"], true, "{res}\n{}", env.server.as_ref().unwrap().log_text());
    assert_eq!(res["type"], "tenant");
    assert_eq!(res["tenant"], "gs-test");
    let rev = res["folder"].as_str().unwrap().to_string();
    assert!(rev.starts_with("bibliothek-gs-test-"), "{rev}");
    let rdir = root.join("mandanten").join("gs-test").join(&rev);
    let m: Value = serde_json::from_str(&std::fs::read_to_string(rdir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(&keys(&m)[..6], ["app", "format", "scope", "tenant", "version", "schemaVersion"]);
    assert_eq!(m["format"], 2);
    assert_eq!(m["scope"], "tenant");
    assert_eq!(m["description"], "Vor der Inventur");
    let parts: Vec<String> = m["parts"].as_array().unwrap().iter().map(|x| x["part"].as_str().unwrap().to_string()).collect();
    assert!(parts.contains(&"items".to_string()) && parts.contains(&"loans".to_string()) && !parts.contains(&"images".to_string()), "{parts:?}");
    // Nur Daten dieser Schule
    let users = m["parts"].as_array().unwrap().iter().find(|x| x["part"] == "users").unwrap();
    assert_eq!(users["rows"], 2);

    let r = a.get("/api/backup/school").await;
    assert_eq!(r.json["revisions"].as_array().unwrap().len(), 1);
    assert_eq!(r.json["revisions"][0]["name"], rev.as_str());
    assert_eq!(r.json["revisions"][0]["checksum"], m["checksum"]);
    assert_eq!(r.json["runs"][0]["status"], "ok");

    let r = a.post(&format!("/api/backup/school/revisions/{rev}/verify"), json!({})).await;
    assert_eq!(r.json["ok"], true, "{}", r.text);

    // Revision einer anderen Schule ist hier unbekannt
    let other = rev.replace("gs-test", "rs-test");
    let r = a.post(&format!("/api/backup/school/revisions/{other}/verify"), json!({})).await;
    assert_eq!(err(&r), (404, "Diese Revision gehört nicht zu dieser Schule.".into()));

    // Bestand ändern: ein Medium löschen, eines neu, einen Namen ändern
    let c = db_client(&db).await;
    c.batch_execute("DELETE FROM items WHERE inv_no = 'GS-2'; UPDATE users SET display_name = 'Anna Umbenannt' WHERE sam = 'schueler.a';").await.unwrap();
    let r = a.post("/api/items", json!({"itemType": "book", "title": "Neu nach der Sicherung", "invNo": "GS-3"})).await;
    assert_eq!(r.status, 200, "{}", r.text);

    // Wiederherstellen ohne Vorschau ist nicht erlaubt
    let r = a.post(&format!("/api/backup/school/revisions/{rev}/restore"), json!({"previewId": "abc"})).await;
    assert_eq!(err(&r), (409, "Bitte zuerst die Vorschau (Trockenlauf) dieser Revision ansehen; sie ist 30 Minuten gültig.".into()));
    let r = a.post(&format!("/api/backup/school/revisions/{rev}/restore"), json!({})).await;
    assert_eq!(r.status, 400, "{}", r.text);

    // Vorschau: ändert nichts
    let r = a.post(&format!("/api/backup/school/revisions/{rev}/preview"), json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let job_id = r.json["jobId"].as_str().unwrap().to_string();
    let res = wait_job(&mut a, "/api/backup/school/status").await;
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["id"], job_id.as_str());
    assert_eq!(res["report"]["dryRun"], true);
    assert_eq!(res["report"]["committed"], false);
    let items = res["report"]["parts"].as_array().unwrap().iter().find(|x| x["part"] == "items").unwrap().clone();
    assert_eq!((items["inserted"].as_i64(), items["deleted"].as_i64()), (Some(1), Some(1)), "{items}");
    let users = res["report"]["parts"].as_array().unwrap().iter().find(|x| x["part"] == "users").unwrap().clone();
    assert_eq!(users["updated"], 1, "{users}");
    assert!(res["message"].as_str().unwrap().starts_with("Vorschau: "), "{res}");
    assert_eq!(count(&db, "SELECT count(*) FROM items WHERE inv_no = 'GS-3'").await, 1);
    assert_eq!(count(&db, "SELECT count(*) FROM items WHERE inv_no = 'GS-2'").await, 0);

    // Wiederherstellen mit der Vorschau
    let r = a.post(&format!("/api/backup/school/revisions/{rev}/restore"), json!({"previewId": job_id, "description": "Inventur zurück"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let res = wait_job(&mut a, "/api/backup/school/status").await;
    assert_eq!(res["ok"], true, "{res}\n{}", env.server.as_ref().unwrap().log_text());
    assert_eq!(res["type"], "restore");
    assert_eq!(res["report"]["committed"], true);
    assert!(res["report"]["preRestore"].as_str().unwrap().starts_with("bibliothek-gs-test-"));
    assert_eq!(count(&db, "SELECT count(*) FROM items WHERE inv_no = 'GS-3'").await, 0);
    assert_eq!(count(&db, "SELECT count(*) FROM items WHERE inv_no = 'GS-2'").await, 1);
    assert_eq!(count(&db, "SELECT count(*) FROM users WHERE sam = 'schueler.a' AND display_name = 'Anna Schüler'").await, 1);
    // Andere Schule unberührt
    assert_eq!(count(&db, "SELECT count(*) FROM users WHERE sam = 'schueler.b'").await, 1);
    // Die Vorschau gilt nur einmal
    let r = a.post(&format!("/api/backup/school/revisions/{rev}/restore"), json!({"previewId": job_id})).await;
    assert_eq!(err(&r).0, 409);

    // Zwei Revisionen (eigene + vor der Wiederherstellung)
    let r = a.get("/api/backup/school").await;
    let revs = r.json["revisions"].as_array().unwrap();
    assert_eq!(revs.len(), 2, "{}", r.text);
    assert_eq!(revs[0]["kind"], "pre-restore");

    // Manipulation einer Teil-Datei fällt auf; Wiederherstellung bricht dann ab
    std::fs::write(rdir.join("data").join("items.jsonl.gz"), b"x").unwrap();
    let r = a.post(&format!("/api/backup/school/revisions/{rev}/verify"), json!({})).await;
    assert_eq!(r.json["ok"], false);
    assert_eq!(r.json["problems"], json!(["Prüfsumme stimmt nicht: data/items.jsonl.gz"]));
    let r = a.post(&format!("/api/backup/school/revisions/{rev}/preview"), json!({})).await;
    assert_eq!(r.status, 200);
    let res = wait_job(&mut a, "/api/backup/school/status").await;
    assert_eq!(res["ok"], false);
    assert_eq!(res["message"], "Die Revision ist beschädigt oder verändert: Prüfsumme stimmt nicht: data/items.jsonl.gz");

    // Herunterladen und Löschen
    let resp = a.http.get(format!("{}/api/backup/school/revisions/{rev}/download", a.base)).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(resp.headers()["cache-control"], "no-store");
    let r = a.delete(&format!("/api/backup/school/revisions/{rev}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(!rdir.exists());
    let r = a.delete(&format!("/api/backup/school/revisions/{rev}")).await;
    assert_eq!(err(&r), (404, "Revision nicht gefunden.".into()));

    // Übersicht des Schulträgers kennt die Schulen
    let r = a.get("/api/admin/backup").await;
    let gs = r.json["schools"].as_array().unwrap().iter().find(|s| s["id"] == "gs-test").unwrap().clone();
    assert_eq!(gs["revisions"], 1);
    assert_eq!(gs["lastStatus"], "ok");
    assert!(count(&db, "SELECT count(*) FROM audit_log WHERE tenant_id = 'gs-test' AND action LIKE 'backup.tenant.%'").await >= 8);

    env.finish().await;
    let _ = std::fs::remove_dir_all(&root);
}

/// `sam restore` mit Argumenten: (Exit-Code, stdout, stderr)
fn sam_restore(args: &[&str]) -> (i32, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_sam"))
        .arg("restore")
        .args(args)
        .args(["--pg-host", &env("BIBLIOTHEK_DB_HOST", "127.0.0.1"), "--pg-port", &env("BIBLIOTHEK_DB_PORT", "5432"), "--pg-user", &env("BIBLIOTHEK_DB_USER", "bibliothek")])
        .args(["--pg-bin-dir", PG_BIN])
        .env("SAM_ROOT", env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("sam restore starten");
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_restore_full_and_tenant() {
    if !db_available() {
        return;
    }
    let root = temp_root("cli");
    let mut env = TestEnv::new("m6cli").await;
    let mut a = admin(&mut env, json!({ "Backup": { "PgDumpPath": PG_BIN } })).await;
    seed(&env.db).await;
    let db = env.db.clone();
    let p = root.to_string_lossy().to_string();
    let r = a.put("/api/admin/backup", settings(&p, json!(["catalog", "loans", "images", "audit", "config"]))).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.post("/api/session/tenant", json!({"tenantId": "gs-test"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = a.post("/api/items", json!({"itemType": "book", "title": "Momo", "invNo": "GS-10"})).await;
    assert_eq!(r.status, 200, "{}", r.text);

    // Gesamtsicherung und Revision anlegen
    let r = a.post("/api/admin/backup/run", json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let res = wait_job(&mut a, "/api/admin/backup/status").await;
    assert_eq!(res["ok"], true, "{res}");
    let full = root.join(res["folder"].as_str().unwrap());
    let r = a.post("/api/backup/school/run", json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let res = wait_job(&mut a, "/api/backup/school/status").await;
    assert_eq!(res["ok"], true, "{res}");
    let rev = root.join("mandanten").join("gs-test").join(res["folder"].as_str().unwrap());
    let full_s = full.to_string_lossy().to_string();
    let rev_s = rev.to_string_lossy().to_string();

    // Prüfungen der Argumente
    let (code, _, err) = sam_restore(&["--backup-dir", &full_s, "--database", "kein-name!"]);
    assert_eq!(code, 1);
    assert!(err.contains("Der Datenbankname darf nur Buchstaben, Ziffern und Unterstriche enthalten"), "{err}");

    // Gesamtsicherung: nur prüfen, dann in eine neue Datenbank zurückspielen
    let (code, out, err) = sam_restore(&["--backup-dir", &full_s, "--verify-only"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("» Datenbankarchiv ist lesbar."), "{out}");
    assert!(out.contains("» Fertig (nur geprüft, nichts wiederhergestellt)."), "{out}");
    let target = format!("sam_r_{}", std::process::id());
    drop_test_db(&target).await;
    let (code, out, err) = sam_restore(&["--backup-dir", &full_s, "--database", &target]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("» Wiederhergestellt: Medien: 1; Benutzer: 5;"), "{out}");
    assert!(out.contains("Hinweis: Die gesicherte Konfiguration (Unterordner config) wurde NICHT eingespielt"), "{out}");
    assert!(out.contains("Tabelle app_secrets"), "{out}");
    assert!(!out.contains("PGPASSWORD") && !err.contains("PGPASSWORD"), "Kennwort in der Ausgabe");
    // Vorhandene Datenbank nur mit --force
    let (code, _, err) = sam_restore(&["--backup-dir", &full_s, "--database", &target]);
    assert_eq!(code, 1);
    assert!(err.contains(&format!("Die Datenbank '{target}' existiert bereits. Mit --force")), "{err}");

    // Eine Schule aus der Gesamtsicherung herauslösen (Hilfsdatenbank wird ersetzt)
    let out_dir = root.join("extrakt");
    let out_s = out_dir.to_string_lossy().to_string();
    let (code, out, err) = sam_restore(&["--backup-dir", &full_s, "--database", &target, "--force", "--extract-tenant", "gs-test", "--out-dir", &out_s]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("» Revision der Schule 'gs-test' angelegt:"), "{out}");
    let extracted: Vec<_> = std::fs::read_dir(&out_dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(extracted.len(), 1, "{extracted:?}");
    let (code, out, err) = sam_restore(&["--backup-dir", &out_dir.join(&extracted[0]).to_string_lossy(), "--verify-only"]);
    assert_eq!(code, 0, "{out}\n{err}");
    drop_test_db(&target).await;

    // Revision einer Schule: prüfen, Trockenlauf, zurückspielen
    let (code, out, err) = sam_restore(&["--backup-dir", &rev_s, "--verify-only"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("» Revision der Schule 'gs-test' (Grundschule Test); Prüfsumme "), "{out}");
    let (code, _, err) = sam_restore(&["--backup-dir", &rev_s]);
    assert_eq!(code, 1);
    assert!(err.starts_with("Bitte mit --database die Datenbank angeben"), "{err}");
    let (code, _, err) = sam_restore(&["--backup-dir", &rev_s, "--database", &db]);
    assert_eq!(code, 1);
    assert!(err.starts_with("Zum Zurückspielen --force angeben"), "{err}");

    db_client(&db).await.batch_execute("DELETE FROM items WHERE inv_no = 'GS-10'").await.unwrap();
    let (code, out, err) = sam_restore(&["--backup-dir", &rev_s, "--database", &db, "--dry-run"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("» Trockenlauf (es wird nichts geändert) …"), "{out}");
    assert!(out.contains("Medien und Geräte (Bestand)"), "{out}");
    assert!(out.contains("Fertig: Vorschau ohne Änderungen."), "{out}");
    assert_eq!(count(&db, "SELECT count(*) FROM items WHERE inv_no = 'GS-10'").await, 0);
    let (code, out, err) = sam_restore(&["--backup-dir", &rev_s, "--database", &db, "--force"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("» Aktueller Stand der Schule gesichert: bibliothek-gs-test-"), "{out}");
    assert!(out.contains("» Summe: 1 neu,"), "{out}");
    assert_eq!(count(&db, "SELECT count(*) FROM items WHERE inv_no = 'GS-10'").await, 1);
    let revs = std::fs::read_dir(rev.parent().unwrap()).unwrap().flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).count();
    assert_eq!(revs, 2);

    env.finish().await;
    let _ = std::fs::remove_dir_all(&root);
}
