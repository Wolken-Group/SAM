//! Zugriff auf die GitHub-API des Update-Repositorys: Releases, Vergleich zweier Stände, Herunterladen der Pakete.
//!
//! Das Repository ist privat; der Zugriffsschlüssel wird nur an die eingestellte API-Adresse gesendet. Beim Herunterladen
//! leitet GitHub auf eine andere Adresse um – dorthin gibt reqwest den Authorization-Kopf nicht weiter.

use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

/// Ein Release des Repositorys (ohne Entwürfe)
#[derive(Clone, Debug)]
pub struct Release {
    pub tag: String,
    pub name: String,
    pub notes: String,
    pub published_at: String,
    pub prerelease: bool,
    pub draft: bool,
    /// (Dateiname, Nummer des Anhangs)
    pub assets: Vec<(String, u64)>,
}

impl Release {
    fn parse(v: &Value) -> Release {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let b = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
        let assets = v
            .get("assets")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| Some((x.get("name")?.as_str()?.to_string(), x.get("id")?.as_u64()?))).collect())
            .unwrap_or_default();
        Release { tag: s("tag_name"), name: s("name"), notes: s("body"), published_at: s("published_at"), prerelease: b("prerelease"), draft: b("draft"), assets }
    }

    pub fn asset(&self, name: &str) -> Option<u64> {
        self.assets.iter().find(|(n, _)| n == name).map(|(_, id)| *id)
    }
}

pub struct GitHub {
    client: reqwest::Client,
    base: String,
    pub repo: String,
    token: String,
}

impl GitHub {
    pub fn new(base: &str, repo: &str, token: &str) -> Result<GitHub, String> {
        // Ohne TLS nur gegen den eigenen Rechner (Tests)
        let local = base.starts_with("http://127.0.0.1:") || base.starts_with("http://localhost:");
        let mut b = reqwest::Client::builder().user_agent("SAM-Update").connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(600));
        b = if local { b.no_proxy() } else { b.https_only(true) };
        let client = b.build().map_err(|e| format!("HTTP-Client: {e}"))?;
        Ok(GitHub { client, base: base.trim_end_matches('/').to_string(), repo: repo.to_string(), token: token.to_string() })
    }

    async fn get(&self, path: &str, accept: &str, timeout: Duration) -> Result<reqwest::Response, String> {
        let url = format!("{}/repos/{}{}", self.base, self.repo, path);
        let mut r = self.client.get(&url).timeout(timeout).header("Accept", accept).header("X-GitHub-Api-Version", "2022-11-28");
        if !self.token.is_empty() {
            r = r.bearer_auth(&self.token);
        }
        let res = r.send().await.map_err(|e| format!("GitHub ist nicht erreichbar (Internetzugang bzw. Proxy des Servers prüfen): {}", error_chain(&e)))?;
        let status = res.status().as_u16();
        if res.status().is_success() {
            return Ok(res);
        }
        let limit = res.headers().get("x-ratelimit-remaining").and_then(|v| v.to_str().ok()) == Some("0");
        Err(match status {
            401 => "GitHub hat den Zugriffsschlüssel abgelehnt (falsch oder abgelaufen).".into(),
            403 | 429 if limit => "Die Abfragegrenze von GitHub ist erreicht – bitte später erneut versuchen.".into(),
            403 => "GitHub verweigert den Zugriff: Der Schlüssel braucht für dieses Repository die Berechtigung „Contents: Read-only“.".into(),
            404 if self.token.is_empty() => format!("Repository {} nicht gefunden. Ist es privat, braucht es einen Zugriffsschlüssel.", self.repo),
            404 => format!("In {} nicht gefunden (HTTP 404) – oder der Zugriffsschlüssel hat kein Leserecht auf das Repository.", self.repo),
            _ => format!("GitHub antwortet mit HTTP {status}."),
        })
    }

    async fn get_json(&self, path: &str) -> Result<Value, String> {
        let res = self.get(path, "application/vnd.github+json", Duration::from_secs(40)).await?;
        let bytes = res.bytes().await.map_err(|e| format!("Antwort von GitHub unvollständig: {}", error_chain(&e)))?;
        serde_json::from_slice(&bytes).map_err(|e| format!("Antwort von GitHub unlesbar: {e}"))
    }

    /// Die neuesten Releases (höchstens 50)
    pub async fn releases(&self) -> Result<Vec<Release>, String> {
        let v = self.get_json("/releases?per_page=50").await?;
        Ok(v.as_array().ok_or("Antwort von GitHub unlesbar (Liste der Releases erwartet).")?.iter().map(Release::parse).collect())
    }

    pub async fn release_by_tag(&self, tag: &str) -> Result<Release, String> {
        Ok(Release::parse(&self.get_json(&format!("/releases/tags/{tag}")).await?))
    }

    /// Vergleich zweier Stände (Commit-Nummer oder Tag)
    pub async fn compare(&self, base: &str, head: &str) -> Result<Value, String> {
        self.get_json(&format!("/compare/{base}...{head}")).await
    }

    /// Anhang eines Releases in eine neue Datei laden
    pub async fn download(&self, asset_id: u64, dest: &Path, max_bytes: u64) -> Result<(), String> {
        let mut res = self.get(&format!("/releases/assets/{asset_id}"), "application/octet-stream", Duration::from_secs(600)).await?;
        let mut f = std::fs::File::create(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        let mut total = 0u64;
        while let Some(chunk) = res.chunk().await.map_err(|e| format!("Herunterladen abgebrochen: {}", error_chain(&e)))? {
            total += chunk.len() as u64;
            if total > max_bytes {
                return Err("Die Datei ist unerwartet groß – Herunterladen abgebrochen.".into());
            }
            f.write_all(&chunk).map_err(|e| format!("{}: {e}", dest.display()))?;
        }
        Ok(())
    }
}

/// Fehlertext samt Ursachen (ohne die Adresse, die bei Umleitungen einen Zugriffsschein enthält)
fn error_chain(e: &reqwest::Error) -> String {
    let mut s = if e.is_timeout() { "Zeitüberschreitung".to_string() } else if e.is_connect() { "keine Verbindung".to_string() } else { "Übertragungsfehler".to_string() };
    let mut src = std::error::Error::source(e);
    while let Some(c) = src {
        s.push_str(&format!(": {c}"));
        src = c.source();
    }
    s
}
