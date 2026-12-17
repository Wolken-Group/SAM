//! API der Sicherung (Api.Backup.ps1)
//!
//! Gesamtsicherung (nur Schulträger-Administration):
//! - `GET    /api/admin/backup`                          Einstellungen, Zustand, Verlauf, vorhandene Sicherungen, Inhalte, Werkzeuge, Übersicht der Schulen
//! - `PUT    /api/admin/backup`                          Einstellungen speichern (inkl. Voreinstellungen der Aufbewahrung je Schule)
//! - `GET    /api/admin/backup/status`                   Kurzstatus (zum Abfragen während eines Laufs)
//! - `POST   /api/admin/backup/check`                    Speicherpfad prüfen (legt den Ordner an, schreibt eine Testdatei)
//! - `POST   /api/admin/backup/run`                      Gesamtsicherung jetzt starten ({ description })
//! - `DELETE /api/admin/backup/files/<name>`             eine Gesamtsicherung löschen
//! - `GET    /api/admin/backup/files/<name>/download`    eine Gesamtsicherung als ZIP herunterladen
//! - `POST   /api/admin/backup/files/<name>/verify`      Prüfsummen einer Gesamtsicherung prüfen
//!
//! Sicherung je Schule (Bibliotheksadmin der eigenen Schule; Schulträger für jede Schule über ?tenant=<id> bzw. die oben gewählte Schule):
//! - `GET    /api/backup/school`                         Einstellungen, Revisionen, Verlauf, Zustand der Schule
//! - `PUT    /api/backup/school`                         Zeitplan, Aufbewahrung und Inhalte der Schule speichern
//! - `GET    /api/backup/school/status`                  Kurzstatus und Ergebnis des letzten Auftrags DIESER Schule
//! - `POST   /api/backup/school/run`                     Revision jetzt anlegen ({ description })
//! - `POST   /api/backup/school/revisions/<name>/verify`    Prüfsummen prüfen
//! - `GET    /api/backup/school/revisions/<name>/download`  Revision als ZIP herunterladen
//! - `DELETE /api/backup/school/revisions/<name>`           Revision löschen
//! - `POST   /api/backup/school/revisions/<name>/preview`   Trockenlauf der Wiederherstellung (Hintergrund; Ergebnis über /status)
//! - `POST   /api/backup/school/revisions/<name>/restore`   Wiederherstellen ({ previewId, description }); nur nach einer Vorschau derselben Revision
//!
//! Mandantengrenze: Jede Schul-Route ermittelt die Schule ausschließlich über `get_perm_tenant` (Bibliotheksadmin = eigene Schule, Schulträger =
//! gewählte Schule) und prüft, dass Name UND Manifest der Revision zu dieser Schule gehören. Zustand und Ergebnisse anderer Schulen werden nicht
//! ausgeliefert.

use crate::auth::permissions::get_perm_tenant;
use crate::backup::pgtools::{find_pg_tool, get_pg_major, get_pg_tool_version};
use crate::backup::tenant::{
    get_tenant_backup_content_defs, get_tenant_backup_last_run, get_tenant_backup_settings, get_tenant_revision_dir, get_tenant_revisions, new_revision_zip,
    read_tenant_backup_settings_input, save_tenant_backup_settings, test_revision_files, TENANT_ID_RX,
};
use crate::backup::{
    from_iso_utc, get_backup_default_path, get_backup_files, get_backup_free_space, get_backup_group_sizes, get_backup_last_run, get_backup_settings,
    now_iso, planned_iso, read_backup_manifest, read_backup_settings_input, remove_backup_folder, resolve_backup_path, save_backup_settings,
    start_backup_async, start_backup_job, test_backup_target, BackupSettings, JobSpec, BACKUP_CONTENT_DEFS, BACKUP_NAME_RX, BACKUP_STATE,
};
use crate::config::{cfg_i, cfg_list};
use crate::db::{write_audit, Db};
use crate::error::{ApiError, ApiResult};
use crate::http::{Reply, Req};
use crate::state::cfg;
use crate::util::*;
use chrono::{Duration as CDuration, Utc};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn opt_obj(o: Option<Obj>) -> Value {
    o.map(Value::Object).unwrap_or(Value::Null)
}

/// Get-BackupRunRows
pub async fn get_backup_run_rows(db: &mut Db, limit: i64, tenant_id: &str) -> ApiResult<Value> {
    let wh = if tenant_id.is_empty() { "" } else { "WHERE r.scope = 'tenant' AND r.tenant_id = @t" };
    let sql = format!(
        r#"
SELECT r.id, to_char(r.started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS started_at,
       to_char(r.finished_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS finished_at,
       r.kind, r.started_by, r.status, r.message, r.folder, r.size_bytes, r.contents, r.scope, r.tenant_id, r.operation, r.description, r.checksum,
       t.short_name AS tenant_name
FROM backup_runs r LEFT JOIN tenants t ON t.id = r.tenant_id {wh} ORDER BY r.started_at DESC, r.id DESC LIMIT @n
"#
    );
    let rows = db.rows(&sql, &params! {"n" => limit as i32, "t" => tenant_id}).await?;
    Ok(Value::Array(rows.into_iter().map(Value::Object).collect()))
}

/// Get-BackupSchoolSummary: Übersicht der Schulen für die Schulträger-Seite (Zeitplan, Aufbewahrung, letzte Revision)
pub async fn get_backup_school_summary(db: &mut Db, root: &str) -> ApiResult<Value> {
    let mut list = Vec::new();
    for t in db.rows("SELECT id, name, short_name, active FROM tenants ORDER BY name", &params! {}).await? {
        let tid = t.s("id");
        let ts = get_tenant_backup_settings(db, &tid).await?;
        let revs = if root.is_empty() { Vec::new() } else { get_tenant_revisions(root, &tid).unwrap_or_default() };
        let bytes: i64 = revs.iter().map(|r| ps_long0(&r.v("bytes"))).sum();
        let last = get_tenant_backup_last_run(db, &tid, "backup").await?;
        list.push(Value::Object(obj! {
            "id" => tid, "name" => t.s("name"), "shortName" => t.s("shortName"), "active" => t.b("active"),
            "enabled" => ts.enabled, "mode" => ts.mode, "atTime" => ts.at_time, "everyHours" => ts.every_hours, "weekday" => ts.weekday,
            "keepCount" => ts.effective_keep_count, "keepDays" => ts.effective_keep_days, "ownRetention" => (ts.keep_count.is_some() || ts.keep_days.is_some()),
            "revisions" => revs.len() as i64, "bytes" => bytes, "latest" => revs.first().map(|r| r.v("createdAt")).unwrap_or(Value::Null),
            "lastStatus" => last.as_ref().map(|l| l.s("status")).unwrap_or_default(), "lastMessage" => last.as_ref().map(|l| l.s("message")).unwrap_or_default(),
        }));
    }
    Ok(Value::Array(list))
}

/// Get-BackupJobView: Zustand des laufenden Auftrags; für Bibliotheksadmins ohne Angaben zu anderen Schulen
pub fn get_backup_job_view(req: &Req, tenant_id: &str) -> Obj {
    let is_admin = req.role() == "admin";
    let st = BACKUP_STATE.lock();
    let mut v = obj! { "running" => st.running, "phase" => "", "started" => st.started, "type" => "", "tenant" => "", "name" => "", "own" => false };
    if st.running {
        let jt = st.job.as_ref().map(|j| j.tenant.clone()).unwrap_or_default();
        let own = !tenant_id.is_empty() && ps_eq(&jt, tenant_id);
        if is_admin || own {
            v.insert("phase".into(), json!(st.phase));
            v.insert("type".into(), json!(st.job.as_ref().map(|j| j.ty.clone()).unwrap_or_else(|| "full".into())));
            v.insert("tenant".into(), json!(jt));
            v.insert("name".into(), json!(st.job.as_ref().map(|j| j.name.clone()).unwrap_or_default()));
            v.insert("own".into(), json!(own));
        } else {
            v.insert("phase".into(), json!("Eine andere Sicherung läuft gerade. Bitte kurz warten."));
        }
    }
    v
}

/// Get-BackupJobResultView
pub fn get_backup_job_result_view(req: &Req, tenant_id: &str) -> Value {
    let is_admin = req.role() == "admin";
    let st = BACKUP_STATE.lock();
    let Some(r) = st.result.as_ref() else { return Value::Null };
    if !tenant_id.is_empty() && !ps_eq(&r.tenant, tenant_id) {
        return Value::Null;
    }
    if tenant_id.is_empty() && !is_admin {
        return Value::Null;
    }
    Value::Object(obj! {
        "id" => r.id, "type" => r.ty, "tenant" => r.tenant, "name" => r.name, "by" => r.by, "ok" => r.ok,
        "message" => r.message, "report" => r.report.clone(), "folder" => r.folder, "finishedAt" => r.finished_at,
    })
}

/// Get-BackupToolInfo
pub async fn get_backup_tool_info(db: &mut Db) -> Obj {
    let dump = find_pg_tool("pg_dump");
    let restore = find_pg_tool("pg_restore");
    let dump_ver = match &dump {
        Some(d) => get_pg_tool_version(d).await,
        None => String::new(),
    };
    let mut server_major = 0i64;
    if let Ok(v) = db.scalar("SHOW server_version_num", &params! {}).await {
        if let Ok(n) = net_trim(&ps_str(&v.to_json())).parse::<f64>() {
            // [int]([int]$x / 10000): Rundung auf gerade Zahl wie .NET
            server_major = round_half_even(round_half_even(n) / 10000.0) as i64;
        }
    }
    let mut warn = String::new();
    if dump.is_none() {
        warn = "pg_dump wurde nicht gefunden. Ohne dieses Programm kann die Datenbank nicht gesichert werden (Ubuntu: Paket postgresql-client installieren; Windows: Backup.PgDumpPath in der Konfiguration setzen).".into();
    } else if server_major > 0 && get_pg_major(&dump_ver) > 0 && get_pg_major(&dump_ver) < server_major {
        warn = format!("pg_dump ({dump_ver}) ist älter als der Datenbankserver (Version {server_major}) und bricht deshalb ab. Bitte einen passenden PostgreSQL-Client installieren.");
    }
    obj! { "pgDump" => dump.is_some(), "pgDumpVersion" => dump_ver, "pgRestore" => restore.is_some(), "serverMajor" => server_major, "warning" => warn }
}

/// Get-BackupOverview
pub async fn get_backup_overview(db: &mut Db) -> ApiResult<Obj> {
    let s: BackupSettings = get_backup_settings(db).await?;
    let (running, phase, started) = {
        let st = BACKUP_STATE.lock();
        (st.running, st.phase.clone(), st.started.clone())
    };
    let runs = get_backup_run_rows(db, 15, "").await?;
    let last = get_backup_last_run(db).await?;
    let tools = get_backup_tool_info(db).await;
    let sizes = get_backup_group_sizes(db).await?;

    let mut path = obj! { "resolved" => "", "exists" => false, "error" => "", "freeBytes" => Value::Null };
    let mut files: Vec<Value> = Vec::new();
    match resolve_backup_path(&s.path) {
        Ok(resolved) => {
            let exists = Path::new(&resolved).is_dir();
            path.insert("resolved".into(), json!(resolved));
            path.insert("exists".into(), json!(exists));
            path.insert("freeBytes".into(), json!(get_backup_free_space(&resolved).await));
            if exists {
                files = get_backup_files(&resolved).into_iter().map(Value::Object).collect();
            }
        }
        Err(e) => {
            path.insert("error".into(), json!(e));
        }
    }

    let mut next = Value::Null;
    if s.enabled {
        let last_start = last.as_ref().and_then(|l| from_iso_utc(&l.s("startedAt")));
        next = json!(planned_iso(&s.schedule(), last_start));
    }
    let defs: Vec<Value> = BACKUP_CONTENT_DEFS
        .iter()
        .map(|d| {
            let bytes = match sizes.get(d.key) {
                Some(v) => json!(ps_long0(v)),
                None => Value::Null,
            };
            Value::Object(obj! { "key" => d.key, "label" => d.label, "help" => d.help, "db" => d.db, "default" => d.default, "bytes" => bytes })
        })
        .collect();
    let c = cfg();
    let school_root = if path.b("exists") { path.s("resolved") } else { String::new() };
    let schools = get_backup_school_summary(db, &school_root).await?;
    let allowed: Vec<String> = cfg_list(&c, "Backup.AllowedRoots").into_iter().filter(|a| !a.is_empty()).collect();
    let mut o = Obj::new();
    o.insert("settings".into(), s.to_json());
    o.insert("state".into(), json!({ "running": running, "phase": phase, "started": started }));
    o.insert("nextRun".into(), next);
    o.insert("lastRun".into(), opt_obj(last));
    o.insert("runs".into(), runs);
    o.insert("path".into(), Value::Object(path));
    o.insert("files".into(), Value::Array(files));
    o.insert("schools".into(), schools);
    o.insert("contents".into(), Value::Array(defs));
    o.insert("tools".into(), Value::Object(tools));
    o.insert(
        "defaults".into(),
        json!({
            "path": get_backup_default_path(), "keepCount": 14, "keepDays": 0, "tenantKeepCount": 14, "allowedRoots": allowed,
            "timeoutMinutes": cfg_i(&c, "Backup.TimeoutMinutes"), "retryMinutes": cfg_i(&c, "Backup.RetryMinutes"), "maxRetries": cfg_i(&c, "Backup.MaxRetries"),
        }),
    );
    o.insert("platform".into(), json!(if cfg!(windows) { "windows" } else { "linux" }));
    o.insert("serverNow".into(), json!(now_iso()));
    Ok(o)
}

// ---------------------------------------------------------------------------
// Gesamtsicherung
// ---------------------------------------------------------------------------

/// GET /api/admin/backup
pub async fn invoke_api_backup(req: &mut Req) -> ApiResult<Reply> {
    let mut o = get_backup_overview(&mut req.db).await?;
    o.insert("job".into(), Value::Object(get_backup_job_view(req, "")));
    Ok(o.into())
}

/// GET /api/admin/backup/status
pub async fn invoke_api_backup_status(req: &mut Req) -> ApiResult<Reply> {
    let (running, started) = {
        let st = BACKUP_STATE.lock();
        (st.running, st.started.clone())
    };
    let job = get_backup_job_view(req, "");
    let last = get_backup_last_run(&mut req.db).await?;
    let result = get_backup_job_result_view(req, "");
    Ok(obj! { "running" => running, "phase" => job.s("phase"), "started" => started, "job" => Value::Object(job), "lastRun" => opt_obj(last), "result" => result }.into())
}

/// PUT /api/admin/backup
pub async fn invoke_api_backup_save(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let s = read_backup_settings_input(&input)?;
    let sam = req.sam();
    save_backup_settings(&mut req.db, &s, &sam).await?;
    write_audit(
        req,
        "backup.settings",
        "",
        Some(json!({
            "enabled": s.enabled, "mode": s.mode, "everyHours": s.every_hours, "atTime": s.at_time, "weekday": s.weekday,
            "path": s.path, "keepCount": s.keep_count, "keepDays": s.keep_days, "contents": s.contents,
            "tenantKeepCount": s.tenant_keep_count, "tenantKeepDays": s.tenant_keep_days, "tenantWithFull": s.tenant_with_full,
        })),
        "",
    )
    .await?;
    let mut o = get_backup_overview(&mut req.db).await?;
    // Bei aktivierter Sicherung gleich prüfen, ob der Ordner nutzbar ist (legt ihn bei Bedarf an)
    o.insert("check".into(), Value::Null);
    if s.enabled {
        o.insert("check".into(), Value::Object(test_backup_target(&s.path).await));
        let again = get_backup_overview(&mut req.db).await?;
        o.insert("path".into(), again.v("path"));
    }
    Ok(o.into())
}

/// POST /api/admin/backup/check
pub async fn invoke_api_backup_check(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let path_in = get_in_str(&input, "path", 500, false, "Speicherpfad")?;
    Ok(test_backup_target(&path_in).await.into())
}

/// POST /api/admin/backup/run
pub async fn invoke_api_backup_run(req: &mut Req) -> ApiResult<Reply> {
    let s = get_backup_settings(&mut req.db).await?;
    if s.contents.is_empty() {
        stop_api!(400, "Es sind keine Inhalte für die Sicherung ausgewählt.");
    }
    let db_keys: Vec<&str> = BACKUP_CONTENT_DEFS.iter().filter(|d| d.db).map(|d| d.key).collect();
    if s.contents.iter().any(|c| ps_in(c, &db_keys)) && find_pg_tool("pg_dump").is_none() {
        stop_api!(400, "pg_dump wurde nicht gefunden. Bitte den PostgreSQL-Client installieren (Ubuntu: postgresql-client) oder Backup.PgDumpPath in der Konfiguration setzen.");
    }
    if let Err(e) = resolve_backup_path(&s.path) {
        stop_api!(400, e);
    }
    let input = req.body().await?;
    let desc = get_in_str(&input, "description", 300, false, "Beschreibung")?;
    if !start_backup_async("manual", &req.sam(), &desc) {
        stop_api!(409, "Es läuft bereits eine Sicherung oder Wiederherstellung.");
    }
    write_audit(req, "backup.start", "", Some(json!({ "contents": s.contents, "description": desc })), "").await?;
    Ok(obj! { "ok" => true }.into())
}

/// DELETE /api/admin/backup/files/<name>
pub async fn invoke_api_backup_file_delete(req: &mut Req) -> ApiResult<Reply> {
    let name = req.p("name");
    let s = get_backup_settings(&mut req.db).await?;
    let root = match resolve_backup_path(&s.path) {
        Ok(r) => r,
        Err(e) => stop_api!(400, e),
    };
    if BACKUP_STATE.lock().running {
        stop_api!(409, "Während einer Sicherung kann nichts gelöscht werden.");
    }
    if let Err(e) = remove_backup_folder(&root, &name) {
        stop_api!(404, e);
    }
    write_audit(req, "backup.delete", &name, None, "").await?;
    Ok(obj! { "ok" => true }.into())
}

/// Get-BackupFullDir: Ordner, Manifest und Name einer Gesamtsicherung
async fn get_backup_full_dir(req: &mut Req) -> ApiResult<(PathBuf, Obj, String)> {
    let name = req.p("name");
    let s = get_backup_settings(&mut req.db).await?;
    let root = match resolve_backup_path(&s.path) {
        Ok(r) => r,
        Err(e) => stop_api!(400, e),
    };
    if !imatch(&name, BACKUP_NAME_RX) {
        stop_api!(404, "Sicherung nicht gefunden.");
    }
    let dir = Path::new(&root).join(&name);
    match read_backup_manifest(&dir) {
        Some(m) => Ok((dir, m, name)),
        None => stop_api!(404, "Sicherung nicht gefunden."),
    }
}

/// New-BackupDownloadResult: ZIP eines Sicherungsordners als Download (Datei wird gestreamt und danach gelöscht)
async fn new_backup_download_result(dir: &Path, file_name: &str) -> ApiResult<Reply> {
    let zip = match new_revision_zip(dir).await {
        Ok(z) => z,
        Err(e) => stop_api!(500, format!("Das ZIP-Archiv konnte nicht erstellt werden: {e}")),
    };
    Ok(Reply::File {
        content_type: "application/zip".into(),
        path: zip,
        headers: vec![("Content-Disposition".into(), format!("attachment; filename=\"{file_name}\"")), ("Cache-Control".into(), "no-store".into())],
        delete_after: true,
    })
}

/// GET /api/admin/backup/files/<name>/download
pub async fn invoke_api_backup_file_download(req: &mut Req) -> ApiResult<Reply> {
    let (dir, _, name) = get_backup_full_dir(req).await?;
    write_audit(req, "backup.download", &name, None, "").await?;
    new_backup_download_result(&dir, &format!("{name}.zip")).await
}

/// POST /api/admin/backup/files/<name>/verify
pub async fn invoke_api_backup_file_verify(req: &mut Req) -> ApiResult<Reply> {
    let (dir, manifest, name) = get_backup_full_dir(req).await?;
    if BACKUP_STATE.lock().running {
        stop_api!(409, "Während einer Sicherung bitte später prüfen.");
    }
    let r = test_revision_files(&dir, &manifest).await;
    write_audit(req, "backup.verify", &name, Some(json!({ "ok": r.v("ok"), "problems": r.v("problems") })), "").await?;
    Ok(r.into())
}

// ---------------------------------------------------------------------------
// Sicherung je Schule
// ---------------------------------------------------------------------------

/// Get-SchoolBackupContext
struct SchoolCtx {
    tenant: String,
    tenant_row: Obj,
    root: String,
    path_error: String,
    global: BackupSettings,
}

async fn get_school_backup_context(req: &mut Req) -> ApiResult<SchoolCtx> {
    let tid = get_perm_tenant(req).await?;
    if tid.is_empty() || !imatch(&tid, TENANT_ID_RX) {
        stop_api!(400, "Bitte wählen Sie oben zuerst eine Schule aus.");
    }
    let Some(t) = req.db.row("SELECT id, name, short_name FROM tenants WHERE id = @t", &params! {"t" => tid.as_str()}).await? else {
        stop_api!(404, "Schule nicht gefunden.");
    };
    let g = get_backup_settings(&mut req.db).await?;
    let (root, err) = match resolve_backup_path(&g.path) {
        Ok(r) => (r, String::new()),
        Err(e) => (String::new(), e),
    };
    Ok(SchoolCtx { tenant: tid, tenant_row: t, root, path_error: err, global: g })
}

/// Get-SchoolRevision: Ordner und Manifest der Revision `<name>` dieser Schule
fn get_school_revision(req: &Req, ctx: &SchoolCtx) -> ApiResult<(PathBuf, Obj)> {
    if ctx.root.is_empty() {
        stop_api!(400, format!("Der Speicherpfad der Sicherung ist nicht nutzbar: {}", ctx.path_error));
    }
    match get_tenant_revision_dir(&ctx.root, &ctx.tenant, &req.p("name")) {
        Ok(r) => Ok(r),
        Err(e) => stop_api!(404, e),
    }
}

/// GET /api/backup/school
pub async fn invoke_api_school_backup(req: &mut Req) -> ApiResult<Reply> {
    let ctx = get_school_backup_context(req).await?;
    school_backup_view(req, &ctx).await.map(Reply::from)
}

async fn school_backup_view(req: &mut Req, ctx: &SchoolCtx) -> ApiResult<Obj> {
    let revs: Vec<Value> = if ctx.root.is_empty() {
        Vec::new()
    } else {
        get_tenant_revisions(&ctx.root, &ctx.tenant).map_err(ApiError::msg)?.into_iter().map(Value::Object).collect()
    };
    let ts = get_tenant_backup_settings(&mut req.db, &ctx.tenant).await?;
    let mut next = Value::Null;
    if ts.enabled {
        let last = get_tenant_backup_last_run(&mut req.db, &ctx.tenant, "backup").await?;
        let ls = last.as_ref().and_then(|l| from_iso_utc(&l.s("startedAt")));
        next = json!(planned_iso(&ts.schedule(), ls));
    }
    let runs = get_backup_run_rows(&mut req.db, 20, &ctx.tenant).await?;
    let path_error = if req.role() == "admin" {
        ctx.path_error.clone()
    } else if !ctx.path_error.is_empty() {
        "Der Speicherort der Sicherung ist nicht eingerichtet. Bitte wenden Sie sich an den Schulträger.".to_string()
    } else {
        String::new()
    };
    let mut o = Obj::new();
    o.insert("tenant".into(), json!({ "id": ctx.tenant, "name": ctx.tenant_row.s("name"), "shortName": ctx.tenant_row.s("shortName") }));
    o.insert("settings".into(), ts.to_json());
    o.insert("defaults".into(), json!({ "keepCount": ctx.global.tenant_keep_count, "keepDays": ctx.global.tenant_keep_days, "withFull": ctx.global.tenant_with_full }));
    o.insert("contents".into(), Value::Array(get_tenant_backup_content_defs()));
    o.insert("revisions".into(), Value::Array(revs));
    o.insert("runs".into(), runs);
    o.insert("nextRun".into(), next);
    o.insert("pathOk".into(), json!(!ctx.root.is_empty()));
    o.insert("pathError".into(), json!(path_error));
    o.insert("job".into(), Value::Object(get_backup_job_view(req, &ctx.tenant)));
    o.insert("result".into(), get_backup_job_result_view(req, &ctx.tenant));
    o.insert("serverNow".into(), json!(now_iso()));
    Ok(o)
}

/// GET /api/backup/school/status
pub async fn invoke_api_school_backup_status(req: &mut Req) -> ApiResult<Reply> {
    let ctx = get_school_backup_context(req).await?;
    Ok(obj! { "job" => Value::Object(get_backup_job_view(req, &ctx.tenant)), "result" => get_backup_job_result_view(req, &ctx.tenant) }.into())
}

/// PUT /api/backup/school
pub async fn invoke_api_school_backup_save(req: &mut Req) -> ApiResult<Reply> {
    let ctx = get_school_backup_context(req).await?;
    let input = req.body().await?;
    let s = read_tenant_backup_settings_input(&input)?;
    let sam = req.sam();
    save_tenant_backup_settings(&mut req.db, &ctx.tenant, &s, &sam).await?;
    write_audit(
        req,
        "backup.tenant.settings",
        &ctx.tenant,
        Some(json!({
            "enabled": s.enabled, "mode": s.mode, "everyHours": s.every_hours, "atTime": s.at_time, "weekday": s.weekday,
            "keepCount": s.keep_count, "keepDays": s.keep_days, "contents": s.contents,
        })),
        &ctx.tenant,
    )
    .await?;
    // Invoke-ApiSchoolBackup ermittelt die Schule erneut
    let ctx = get_school_backup_context(req).await?;
    school_backup_view(req, &ctx).await.map(Reply::from)
}

/// POST /api/backup/school/run
pub async fn invoke_api_school_backup_run(req: &mut Req) -> ApiResult<Reply> {
    let ctx = get_school_backup_context(req).await?;
    if ctx.root.is_empty() {
        stop_api!(400, format!("Der Speicherpfad der Sicherung ist nicht nutzbar: {}", ctx.path_error));
    }
    let input = req.body().await?;
    let desc = get_in_str(&input, "description", 300, false, "Beschreibung")?;
    let spec = JobSpec { ty: "tenant".into(), tenant: ctx.tenant.clone(), kind: "manual".into(), by: req.sam(), description: desc.clone(), ..Default::default() };
    if start_backup_job(spec).is_none() {
        stop_api!(409, "Es läuft bereits eine Sicherung oder Wiederherstellung. Bitte kurz warten.");
    }
    write_audit(req, "backup.tenant.start", &ctx.tenant, Some(json!({ "description": desc })), &ctx.tenant).await?;
    Ok(obj! { "ok" => true }.into())
}

/// POST /api/backup/school/revisions/<name>/verify
pub async fn invoke_api_school_revision_verify(req: &mut Req) -> ApiResult<Reply> {
    let ctx = get_school_backup_context(req).await?;
    let (dir, manifest) = get_school_revision(req, &ctx)?;
    let r = test_revision_files(&dir, &manifest).await;
    let name = req.p("name");
    write_audit(req, "backup.tenant.verify", &name, Some(json!({ "ok": r.v("ok"), "problems": r.v("problems") })), &ctx.tenant).await?;
    Ok(r.into())
}

/// GET /api/backup/school/revisions/<name>/download
pub async fn invoke_api_school_revision_download(req: &mut Req) -> ApiResult<Reply> {
    let ctx = get_school_backup_context(req).await?;
    let (dir, _) = get_school_revision(req, &ctx)?;
    let name = req.p("name");
    write_audit(req, "backup.tenant.download", &name, None, &ctx.tenant).await?;
    new_backup_download_result(&dir, &format!("{name}.zip")).await
}

/// DELETE /api/backup/school/revisions/<name>
pub async fn invoke_api_school_revision_delete(req: &mut Req) -> ApiResult<Reply> {
    let ctx = get_school_backup_context(req).await?;
    let (dir, _) = get_school_revision(req, &ctx)?;
    let busy = {
        let st = BACKUP_STATE.lock();
        st.running && st.job.as_ref().map(|j| ps_eq(&j.tenant, &ctx.tenant)).unwrap_or(false)
    };
    if busy {
        stop_api!(409, "Während eines Auftrags dieser Schule kann nichts gelöscht werden.");
    }
    std::fs::remove_dir_all(&dir).map_err(|e| ApiError::msg(crate::backup::io_message(&e, &dir)))?;
    let name = req.p("name");
    write_audit(req, "backup.tenant.delete", &name, None, &ctx.tenant).await?;
    Ok(obj! { "ok" => true }.into())
}

/// POST /api/backup/school/revisions/<name>/preview
pub async fn invoke_api_school_revision_preview(req: &mut Req) -> ApiResult<Reply> {
    let ctx = get_school_backup_context(req).await?;
    get_school_revision(req, &ctx)?;
    let name = req.p("name");
    let spec = JobSpec { ty: "preview".into(), tenant: ctx.tenant.clone(), name, by: req.sam(), ..Default::default() };
    let Some(job_id) = start_backup_job(spec) else {
        stop_api!(409, "Es läuft bereits eine Sicherung oder Wiederherstellung. Bitte kurz warten.");
    };
    Ok(obj! { "ok" => true, "jobId" => job_id }.into())
}

/// POST /api/backup/school/revisions/<name>/restore
pub async fn invoke_api_school_revision_restore(req: &mut Req) -> ApiResult<Reply> {
    let ctx = get_school_backup_context(req).await?;
    get_school_revision(req, &ctx)?;
    let name = req.p("name");
    let input = req.body().await?;
    let preview_id = get_in_str(&input, "previewId", 40, true, "Vorschau")?;
    let desc = get_in_str(&input, "description", 300, false, "Anlass")?;
    // Die Liste der Vorschauen ist eine PowerShell-Hashtable: Schlüssel ohne Beachtung der Groß-/Kleinschreibung
    let key = {
        let st = BACKUP_STATE.lock();
        let limit = Utc::now() - CDuration::minutes(30);
        st.previews
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&preview_id))
            .filter(|(_, pv)| ps_eq(&pv.tenant, &ctx.tenant) && ps_eq(&pv.name, &name) && pv.at >= limit)
            .map(|(k, _)| k.clone())
    };
    let Some(key) = key else {
        stop_api!(409, "Bitte zuerst die Vorschau (Trockenlauf) dieser Revision ansehen; sie ist 30 Minuten gültig.");
    };
    let spec = JobSpec { ty: "restore".into(), tenant: ctx.tenant.clone(), name: name.clone(), by: req.sam(), description: desc.clone(), ..Default::default() };
    let Some(job_id) = start_backup_job(spec) else {
        stop_api!(409, "Es läuft bereits eine Sicherung oder Wiederherstellung. Bitte kurz warten.");
    };
    BACKUP_STATE.lock().previews.remove(&key);
    write_audit(req, "backup.tenant.restore.start", &name, Some(json!({ "description": desc })), &ctx.tenant).await?;
    Ok(obj! { "ok" => true, "jobId" => job_id }.into())
}
