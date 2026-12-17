//! Get-StaticFiles / Send-StaticFile / Get-BrandLogo

use crate::state::StaticFile;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

pub fn load_static_files(www: &Path) -> anyhow::Result<HashMap<String, Arc<StaticFile>>> {
    let types: [(&str, &str); 4] = [(".html", "text/html; charset=utf-8"), (".js", "text/javascript; charset=utf-8"), (".css", "text/css; charset=utf-8"), (".svg", "image/svg+xml")];
    let mut files = HashMap::new();
    let rd = std::fs::read_dir(www).map_err(|e| anyhow::anyhow!("www/index.html fehlt in {}: {e}", www.display()))?;
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let ext = p.extension().map(|x| format!(".{}", x.to_string_lossy().to_lowercase())).unwrap_or_default();
        let ty = match types.iter().find(|(x, _)| *x == ext) {
            Some((_, t)) => *t,
            None => continue,
        };
        let bytes = std::fs::read(&p)?;
        files.insert(format!("/{name}").to_lowercase(), Arc::new(StaticFile { content_type: ty.to_string(), bytes: bytes.into() }));
    }
    if !files.contains_key("/index.html") {
        anyhow::bail!("www/index.html fehlt in {}", www.display());
    }
    Ok(files)
}

pub fn lookup(path: &str) -> Option<Arc<StaticFile>> {
    let key = if path == "/" { "/index.html".to_string() } else { path.to_lowercase() };
    crate::state::st().static_files.read().get(&key).cloned()
}
