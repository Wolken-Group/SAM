//! Get-Body: JSON-Body lesen (nur application/json, Größenlimit) und als Tabelle liefern.

use super::Ctx;
use crate::error::{api, ApiResult};
use crate::util::Obj;
use bytes::Bytes;
use http_body_util::BodyExt;
use serde_json::Value;

/// Höchste Pause zwischen zwei Teilen des Anfragekörpers
const BODY_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// Höchstdauer für den gesamten Anfragekörper (größte Anfragen: CSV-Import und Bilder mit wenigen MiB)
const BODY_TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

pub enum BodySource {
    Incoming(Option<hyper::body::Incoming>),
    Bytes(Option<Bytes>),
}

impl BodySource {
    /// Rohdaten mit Größenlimit lesen (413 bei Überschreitung)
    pub async fn read_limited(&mut self, max: usize) -> ApiResult<Vec<u8>> {
        match self {
            BodySource::Bytes(b) => {
                let b = b.take().unwrap_or_default();
                if b.len() > max {
                    return Err(api(413, "Die Anfrage ist zu groß."));
                }
                Ok(b.to_vec())
            }
            BodySource::Incoming(inc) => {
                let mut out: Vec<u8> = Vec::new();
                if let Some(mut body) = inc.take() {
                    // Der Körper muss zügig ankommen: sonst hielte eine tröpfelnde Anfrage einen Worker beliebig lange fest
                    let deadline = tokio::time::Instant::now() + BODY_TOTAL_TIMEOUT;
                    loop {
                        let wait = BODY_IDLE_TIMEOUT.min(deadline.saturating_duration_since(tokio::time::Instant::now()));
                        let frame = match tokio::time::timeout(wait, body.frame()).await {
                            Ok(Some(f)) => f,
                            Ok(None) => break,
                            Err(_) => return Err(api(408, "Die Anfrage wurde nicht rechtzeitig vollständig übertragen.")),
                        };
                        let frame = match frame {
                            Ok(f) => f,
                            // abgebrochene Übertragung: Fehler des Clients, kein Eintrag im Fehlerprotokoll
                            Err(_) => return Err(api(400, "Die Anfrage wurde nicht vollständig übertragen.")),
                        };
                        if let Ok(data) = frame.into_data() {
                            if out.len() + data.len() > max {
                                return Err(api(413, "Die Anfrage ist zu groß."));
                            }
                            out.extend_from_slice(&data);
                        }
                    }
                }
                Ok(out)
            }
        }
    }

    pub async fn read_json(&mut self, ctx: &Ctx, max: usize) -> ApiResult<Obj> {
        let ct = ctx.header("content-type");
        if !ct.to_ascii_lowercase().starts_with("application/json") {
            return Err(api(415, "Content-Type application/json erforderlich."));
        }
        let cl = ctx.header("content-length");
        if let Ok(n) = cl.trim().parse::<u64>() {
            if n > max as u64 {
                return Err(api(413, "Die Anfrage ist zu groß."));
            }
        }
        let raw = self.read_limited(max).await?;
        let text = String::from_utf8_lossy(&raw);
        let text = text.trim_start_matches('\u{FEFF}');
        if text.trim().is_empty() {
            return Ok(Obj::new());
        }
        let v: Value = match parse_json_lenient(text) {
            Some(v) => v,
            None => return Err(api(400, "Ungültiges JSON.")),
        };
        match v {
            Value::Object(o) => Ok(o),
            _ => Err(api(400, "Ein JSON-Objekt wird erwartet.")),
        }
    }
}

/// ConvertFrom-Json -AsHashtable: Bei doppelten Schlüsseln (auch nur in der Schreibweise verschieden) bricht PowerShell ab.
/// Ansonsten entspricht die Auswertung dem üblichen JSON; Kommentare und nachgestellte Kommas akzeptiert PowerShell ebenfalls nicht zuverlässig.
pub fn parse_json_lenient(text: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(text).ok()?;
    if has_dup_keys(&v) {
        return None;
    }
    Some(v)
}

fn has_dup_keys(v: &Value) -> bool {
    match v {
        Value::Object(o) => {
            let mut seen = std::collections::HashSet::new();
            for (k, x) in o {
                if !seen.insert(k.to_lowercase()) {
                    return true;
                }
                if has_dup_keys(x) {
                    return true;
                }
            }
            false
        }
        Value::Array(a) => a.iter().any(has_dup_keys),
        _ => false,
    }
}
