//! Send-Response / Send-Json / Send-FileResponse

use super::security::{HSTS, SECURITY_HEADERS};
use bytes::Bytes;
use futures_util::TryStreamExt;
use http_body_util::{combinators::BoxBody, BodyExt, Full, StreamBody};
use hyper::body::Frame;
use hyper::{Response, StatusCode};
use serde_json::Value;

pub type Body = BoxBody<Bytes, std::io::Error>;

pub fn full(b: impl Into<Bytes>) -> Body {
    Full::new(b.into()).map_err(|never| match never {}).boxed()
}

fn base(status: u16, content_type: &str, https: bool, headers: &[(String, String)], extra: &[(String, String)]) -> hyper::http::response::Builder {
    let mut b = Response::builder().status(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR));
    b = b.header("Content-Type", content_type);
    for (k, v) in SECURITY_HEADERS {
        b = b.header(*k, *v);
    }
    if https {
        b = b.header(HSTS.0, HSTS.1);
    }
    for (k, v) in extra {
        b = b.header(k.as_str(), v.as_str());
    }
    for (k, v) in headers {
        b = b.header(k.as_str(), v.as_str());
    }
    b
}

pub fn send_response(status: u16, content_type: &str, bytes: Vec<u8>, https: bool, headers: &[(String, String)], extra: &[(String, String)], head_only: bool) -> Response<Body> {
    let len = bytes.len();
    let b = base(status, content_type, https, headers, extra).header("Content-Length", len.to_string());
    let body = if head_only { full(Bytes::new()) } else { full(bytes) };
    b.body(body).unwrap_or_else(|_| Response::new(full(Bytes::new())))
}

/// ConvertTo-JsonText (kompakt)
pub fn json_text(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "null".into())
}

pub fn send_json(status: u16, v: &Value, https: bool, extra: &[(String, String)]) -> Response<Body> {
    send_response(status, "application/json; charset=utf-8", json_text(v).into_bytes(), https, &[("Cache-Control".into(), "no-store".into())], extra, false)
}

struct DeleteOnDrop(Option<std::path::PathBuf>);
impl Drop for DeleteOnDrop {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Große Dateien (Download einer Sicherung) werden gestreamt statt in den Speicher geladen
pub async fn send_file(content_type: &str, path: &std::path::Path, https: bool, headers: &[(String, String)], extra: &[(String, String)], delete_after: bool) -> Response<Body> {
    let guard = DeleteOnDrop(if delete_after { Some(path.to_path_buf()) } else { None });
    let f = match tokio::fs::File::open(path).await {
        Ok(f) => f,
        Err(e) => {
            crate::log_error!("Unbehandelter Fehler: {e}");
            drop(guard);
            return send_response(500, "text/plain; charset=utf-8", vec![], https, &[], &[], false);
        }
    };
    let len = f.metadata().await.map(|m| m.len()).unwrap_or(0);
    let stream = tokio_util::io::ReaderStream::with_capacity(f, 1 << 20).map_ok(Frame::data);
    let stream = futures_util::stream::StreamExt::map(stream, move |x| {
        let _keep = &guard;
        x
    });
    let body = BodyExt::boxed(StreamBody::new(stream));
    base(200, content_type, https, headers, extra).header("Content-Length", len.to_string()).body(body).unwrap_or_else(|_| Response::new(full(Bytes::new())))
}
