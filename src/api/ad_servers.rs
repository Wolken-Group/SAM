//! Api.AdServers.ps1: Domänencontroller (Zustand, Verbindungstest, Zurücksetzen). Die Umsetzung steht in `ad::servers`.

use crate::error::ApiResult;
use crate::http::{Reply, Req};

/// GET /api/admin/ad/servers
pub async fn invoke_api_ad_servers(req: &mut Req) -> ApiResult<Reply> {
    crate::ad::servers::invoke_api_ad_servers(req).await
}

/// POST /api/admin/ad/servers/test
pub async fn invoke_api_ad_server_test(req: &mut Req) -> ApiResult<Reply> {
    crate::ad::servers::invoke_api_ad_server_test(req).await
}

/// POST /api/admin/ad/servers/reset
pub async fn invoke_api_ad_server_reset(req: &mut Req) -> ApiResult<Reply> {
    crate::ad::servers::invoke_api_ad_server_reset(req).await
}
