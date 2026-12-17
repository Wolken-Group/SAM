//! API der Seite „Updates“ (Schulträger): Zustand, Prüfen, Installation anfordern.

use crate::config::{cfg_b, cfg_s};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::state::{cfg, st};
use crate::update;
use serde_json::{json, Value};

fn overview() -> Value {
    let c = cfg();
    let (token, token_source) = update::token(&c);
    let repo = update::repo(&c);
    // Ergebnis der letzten Prüfung nur zeigen, wenn es zur eingestellten Quelle gehört
    let check = update::last_check().filter(|v| v["ok"] != true || repo.as_ref().map(|r| v["repository"] == r.0.as_str()).unwrap_or(false));
    json!({
        "currentVersion": st().app_version.clone(),
        "commit": update::installed_commit(&st().root),
        "repository": repo.as_ref().ok().map(|r| r.0.clone()),
        "repositorySource": repo.as_ref().ok().map(|r| r.1),
        "repositoryError": repo.as_ref().err(),
        "packageKind": if update::method() == update::Method::Deb { "deb" } else { "zip" },
        "tokenSet": !token.is_empty(),
        "tokenSource": token_source,
        "platform": std::env::consts::OS,
        "installReady": update::install_ready(),
        "autoCheck": cfg_b(&c, "Update.AutoCheck"),
        "autoInstall": cfg_b(&c, "Update.AutoInstall"),
        "installTime": cfg_s(&c, "Update.InstallTime"),
        "check": check,
        "request": update::pending_request(),
        "run": update::run_status(),
        "log": update::run_log_tail()
    })
}

/// GET /api/admin/update (ohne Netzzugriff)
pub async fn invoke_api_update(_req: &mut Req) -> ApiResult<Reply> {
    Ok(overview().into())
}

/// POST /api/admin/update/check
pub async fn invoke_api_update_check(_req: &mut Req) -> ApiResult<Reply> {
    update::check_now().await;
    Ok(overview().into())
}

/// POST /api/admin/update/install { version }
pub async fn invoke_api_update_install(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let wanted = input.get("version").and_then(Value::as_str).unwrap_or("").to_string();
    if !update::install_ready() {
        stop_api!(409, "Die Installation aus der Oberfläche ist auf diesem Server nicht eingerichtet (Linux: einmal sudo sam-setup ausführen, bei einer Installation aus dem ZIP-Paket sudo ./install.sh).");
    }
    if update::busy() {
        stop_api!(409, "Es läuft bereits ein Update.");
    }
    // frisch prüfen: installiert wird nur, was gerade als neueste Version angeboten wird
    let check = update::check_now().await;
    if check["ok"] != true {
        stop_api!(409, format!("Die Prüfung ist fehlgeschlagen: {}", check["error"].as_str().unwrap_or("")));
    }
    let (Some(tag), Some(version)) = (check["latest"]["tag"].as_str(), check["latest"]["version"].as_str()) else {
        stop_api!(409, "Es gibt keine neuere Version.");
    };
    if wanted != version {
        stop_api!(409, format!("Inzwischen ist Version {version} die neueste. Bitte die Änderungen ansehen und dann erneut installieren."));
    }
    if check["latest"]["hasPackage"] != true {
        stop_api!(409, format!("Das Release {tag} enthält kein Installationspaket für diesen Server."));
    }
    if let Err(e) = update::write_request(tag, &req.sam()) {
        stop_api!(500, format!("Die Anforderung lässt sich nicht speichern: {e}"));
    }
    crate::db::write_audit(req, "update.install", version, Some(json!({"from": st().app_version.clone()})), "").await?;
    crate::log_info!("Updates: Installation von Version {version} angefordert von {}.", req.sam());
    Ok(overview().into())
}
