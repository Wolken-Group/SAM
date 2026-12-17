//! Z39.50-Client (Z3950.ps1): nur Suche und Abruf, Version 2/3, Bib-1, Typ-1-Anfragen, MARC21/UNIMARC im ISO-2709-Format.
//! Init → Search → Present → Close über TCP (BER-Kodierung). Keine Authentifizierung, kein TLS, keine Scan-/Sort-Dienste.

use super::http_client::wait_host_rate;
use super::marc::from_iso2709;
use super::sru::RawResult;
use super::*;
use crate::error::{ApiError, ApiResult};
use crate::util::*;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

// ---------------------------------------------------------------------------
// BER: Kodieren
// ---------------------------------------------------------------------------
fn tag_bytes(class: u8, constructed: bool, tag: u32) -> Vec<u8> {
    let mut first = class << 6;
    if constructed {
        first |= 0x20;
    }
    if tag < 31 {
        return vec![first | tag as u8];
    }
    let mut out = vec![first | 0x1F];
    let mut stack = vec![(tag & 0x7F) as u8];
    let mut t = tag >> 7;
    while t > 0 {
        stack.push(((t & 0x7F) as u8) | 0x80);
        t >>= 7;
    }
    out.extend(stack.iter().rev());
    out
}

fn length_bytes(len: usize) -> Vec<u8> {
    if len < 128 {
        return vec![len as u8];
    }
    let mut tmp: Vec<u8> = Vec::new();
    let mut l = len;
    while l > 0 {
        tmp.insert(0, (l & 0xFF) as u8);
        l >>= 8;
    }
    tmp.insert(0, 0x80 | tmp.len() as u8);
    tmp
}

/// New-Ber
pub fn ber(class: u8, constructed: bool, tag: u32, content: &[u8]) -> Vec<u8> {
    let mut b = tag_bytes(class, constructed, tag);
    b.extend(length_bytes(content.len()));
    b.extend_from_slice(content);
    b
}

/// ConvertTo-BerIntContent: kürzeste Zweierkomplement-Darstellung
pub fn int_content(v: i64) -> Vec<u8> {
    let bytes = v.to_be_bytes();
    let mut i = 0;
    while i < 7 {
        if (bytes[i] == 0x00 && bytes[i + 1] & 0x80 == 0) || (bytes[i] == 0xFF && bytes[i + 1] & 0x80 != 0) {
            i += 1;
        } else {
            break;
        }
    }
    bytes[i..].to_vec()
}

/// ConvertTo-OidContent
pub fn oid_content(oid: &str) -> Vec<u8> {
    let arcs: Vec<u64> = oid.split('.').map(|x| x.parse().unwrap_or(0)).collect();
    let mut out = vec![(40 * arcs[0] + arcs[1]) as u8];
    for &a in &arcs[2..] {
        let mut stack = vec![(a & 0x7F) as u8];
        let mut v = a >> 7;
        while v > 0 {
            stack.push(((v & 0x7F) as u8) | 0x80);
            v >>= 7;
        }
        out.extend(stack.iter().rev());
    }
    out
}

fn join(parts: &[&[u8]]) -> Vec<u8> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn ctx_int(tag: u32, v: i64) -> Vec<u8> {
    ber(2, false, tag, &int_content(v))
}
fn ctx_string(tag: u32, v: &str) -> Vec<u8> {
    ber(2, false, tag, v.as_bytes())
}
fn ctx_bool(tag: u32, v: bool) -> Vec<u8> {
    ber(2, false, tag, &[if v { 0xFF } else { 0 }])
}
fn ctx_cons(tag: u32, content: &[u8]) -> Vec<u8> {
    ber(2, true, tag, content)
}
fn ctx_oid(tag: u32, oid: &str) -> Vec<u8> {
    ber(2, false, tag, &oid_content(oid))
}

// ---------------------------------------------------------------------------
// BER: Dekodieren
// ---------------------------------------------------------------------------
#[derive(Debug, Clone)]
pub struct Node {
    pub class: u8,
    pub cons: bool,
    pub tag: u32,
    pub off: usize,
    pub len: usize,
    pub next: usize,
    pub kids: Option<Vec<Node>>,
}

fn err(m: &str) -> ApiError {
    ApiError::msg(m)
}

/// Read-BerNode
pub fn read_node(buf: &[u8], pos: usize, end: usize, depth: usize) -> ApiResult<Node> {
    if depth > 24 {
        return Err(err("BER: zu tief verschachtelt."));
    }
    if pos >= end {
        return Err(err("BER: unerwartetes Ende der Daten."));
    }
    let b0 = buf[pos];
    let class = b0 >> 6;
    let cons = b0 & 0x20 != 0;
    let mut tag = (b0 & 0x1F) as u32;
    let mut p = pos + 1;
    if tag == 0x1F {
        tag = 0;
        loop {
            if p >= end {
                return Err(err("BER: ungültige Markierung."));
            }
            let x = buf[p];
            p += 1;
            tag = (tag << 7) | (x & 0x7F) as u32;
            if x & 0x80 == 0 {
                break;
            }
        }
    }
    if p >= end {
        return Err(err("BER: ungültige Länge."));
    }
    let lb = buf[p];
    p += 1;
    let mut len = 0usize;
    let mut indef = false;
    if lb < 0x80 {
        len = lb as usize;
    } else if lb == 0x80 {
        indef = true;
    } else {
        let n = (lb & 0x7F) as usize;
        if n > 4 || p + n > end {
            return Err(err("BER: ungültige Länge."));
        }
        for _ in 0..n {
            len = (len << 8) | buf[p] as usize;
            p += 1;
        }
    }
    let mut node = Node { class, cons, tag, off: p, len, next: p + len, kids: None };
    if !indef && p + len > end {
        return Err(err("BER: Länge überschreitet die Daten."));
    }
    if indef {
        if !cons {
            return Err(err("BER: unbestimmte Länge bei einfachem Typ."));
        }
        let mut kids = Vec::new();
        let mut q = p;
        loop {
            if q + 1 >= end {
                return Err(err("BER: fehlendes Endezeichen."));
            }
            if buf[q] == 0 && buf[q + 1] == 0 {
                break;
            }
            let k = read_node(buf, q, end, depth + 1)?;
            q = k.next;
            kids.push(k);
        }
        node.len = q - p;
        node.next = q + 2;
        node.kids = Some(kids);
    }
    Ok(node)
}

/// Get-BerChildren
pub fn children(buf: &[u8], node: &Node) -> ApiResult<Vec<Node>> {
    if let Some(k) = &node.kids {
        return Ok(k.clone());
    }
    let mut kids = Vec::new();
    let mut q = node.off;
    let end = node.off + node.len;
    while q < end {
        let k = read_node(buf, q, end, 0)?;
        q = k.next;
        kids.push(k);
    }
    Ok(kids)
}

/// Find-BerChild
pub fn find_child(buf: &[u8], node: &Node, class: u8, tag: u32) -> ApiResult<Option<Node>> {
    Ok(children(buf, node)?.into_iter().find(|k| k.class == class && k.tag == tag))
}

/// Get-BerInt
pub fn ber_int(buf: &[u8], n: &Node) -> i64 {
    if n.len < 1 || n.len > 8 {
        return 0;
    }
    let mut v: i64 = if buf[n.off] & 0x80 != 0 { -1 } else { 0 };
    for i in 0..n.len {
        v = (v << 8) | buf[n.off + i] as i64;
    }
    v
}

fn ber_bytes(buf: &[u8], n: &Node) -> Vec<u8> {
    buf[n.off..n.off + n.len].to_vec()
}

fn ber_string(buf: &[u8], n: &Node) -> String {
    String::from_utf8_lossy(&buf[n.off..n.off + n.len]).into_owned()
}

/// Find-BerDeep: Tiefensuche (für die EXTERNAL-Hülle eines Datensatzes)
pub fn find_deep(buf: &[u8], node: &Node, class: u8, tag: u32, depth: usize) -> ApiResult<Option<Node>> {
    if depth > 8 || !node.cons {
        return Ok(None);
    }
    for k in children(buf, node)? {
        if k.class == class && k.tag == tag {
            return Ok(Some(k));
        }
        if let Some(r) = find_deep(buf, &k, class, tag, depth + 1)? {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Netzwerk
// ---------------------------------------------------------------------------
async fn read_exact(st: &mut TcpStream, n: usize, timeout: Duration) -> ApiResult<Vec<u8>> {
    let mut b = vec![0u8; n];
    match tokio::time::timeout(timeout, st.read_exact(&mut b)).await {
        Ok(Ok(_)) => Ok(b),
        Ok(Err(_)) => Err(err("Der Z39.50-Server hat die Verbindung beendet.")),
        Err(_) => Err(err("Zeitüberschreitung bei der Antwort des Z39.50-Servers.")),
    }
}

async fn write_all(st: &mut TcpStream, b: &[u8], timeout: Duration) -> ApiResult<()> {
    match tokio::time::timeout(timeout, st.write_all(b)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) => Err(ApiError::msg(format!("Z39.50: Senden fehlgeschlagen ({e})."))),
        Err(_) => Err(err("Zeitüberschreitung beim Senden an den Z39.50-Server.")),
    }
}

/// Read-BerPdu: genau eine BER-Nachricht (nur bestimmte Länge auf oberster Ebene)
async fn read_pdu(st: &mut TcpStream, timeout: Duration) -> ApiResult<Vec<u8>> {
    const MAX: usize = 16777216;
    let mut hdr = read_exact(st, 1, timeout).await?;
    if hdr[0] & 0x1F == 0x1F {
        loop {
            let c = read_exact(st, 1, timeout).await?;
            hdr.push(c[0]);
            if hdr.len() > 6 {
                return Err(err("Z39.50: ungültige Markierung."));
            }
            if c[0] & 0x80 == 0 {
                break;
            }
        }
    }
    let lb = read_exact(st, 1, timeout).await?[0];
    hdr.push(lb);
    let mut len = 0usize;
    if lb < 0x80 {
        len = lb as usize;
    } else if lb == 0x80 {
        return Err(err("Z39.50: Antworten mit unbestimmter Länge werden nicht unterstützt."));
    } else {
        let n = (lb & 0x7F) as usize;
        if n > 4 {
            return Err(err("Z39.50: ungültige Länge."));
        }
        for b in read_exact(st, n, timeout).await? {
            hdr.push(b);
            len = (len << 8) | b as usize;
        }
    }
    if len > MAX {
        return Err(err("Z39.50: Antwort zu groß."));
    }
    if len > 0 {
        hdr.extend(read_exact(st, len, timeout).await?);
    }
    Ok(hdr)
}

// ---------------------------------------------------------------------------
// Protokoll
// ---------------------------------------------------------------------------
const Z_BIB1: &str = "1.2.840.10003.3.1";

fn syntax_oid(name: &str) -> Option<&'static str> {
    match name {
        "usmarc" | "marc21" => Some("1.2.840.10003.5.10"),
        "unimarc" => Some("1.2.840.10003.5.1"),
        _ => None,
    }
}

/// New-Z3950InitRequest
pub fn init_request() -> Vec<u8> {
    let versions = ber(2, false, 3, &[0x05, 0x60]);
    let options = ber(2, false, 4, &[0x01, 0xC0, 0x00]);
    let content = join(&[&versions, &options, &ctx_int(5, 1048576), &ctx_int(6, 1048576), &ctx_string(111, "Bibliothek")]);
    ctx_cons(20, &content)
}

fn attr(t: i64, v: i64) -> Vec<u8> {
    ber(0, true, 16, &join(&[&ctx_int(120, t), &ctx_int(121, v)]))
}

fn operand(use_attr: i64, term: &str) -> Vec<u8> {
    let attr_list = ctx_cons(44, &attr(1, use_attr));
    let term_ber = ctx_string(45, term);
    let apt = ctx_cons(102, &join(&[&attr_list, &term_ber]));
    ctx_cons(0, &apt)
}

fn combine(left: &[u8], right: &[u8], op: &str) -> Vec<u8> {
    let op_tag = if ps_eq(op, "or") { 1 } else { 0 };
    let operator = ctx_cons(46, &ber(2, false, op_tag, &[]));
    ctx_cons(1, &join(&[left, right, &operator]))
}

/// Get-Z3950Use
fn z_use(src: &Value, mode: &str) -> i64 {
    if let Some(a) = src.in_get("Attributes").filter(|a| a.is_object()) {
        if let Some(v) = a.in_get(mode) {
            return ps_long0(&v);
        }
    }
    match mode {
        "isbn" => 7,
        "issn" => 8,
        "ean" => 1007,
        "title" => 4,
        "author" => 1003,
        "any" => 1016,
        _ => 0,
    }
}

/// New-Z3950Query
pub fn new_query(src: &Value, mode: &str, query: &str, author: &str) -> ApiResult<Vec<u8>> {
    let q = net_trim(&rx(r"[\x00-\x1F]").replace_all(query, " ")).to_string();
    let q = crate::log::truncate_utf16(&q, 200).to_string();
    let rpn = match mode.to_lowercase().as_str() {
        "isbn" => {
            let d = isbn_digits(&q);
            let u = z_use(src, "isbn");
            if test_isbn13(&d) {
                let d10 = to_isbn10(&d);
                let r = operand(u, &d);
                if !d10.is_empty() {
                    combine(&r, &operand(u, &d10), "or")
                } else {
                    r
                }
            } else if test_isbn10(&d) {
                combine(&operand(u, &d), &operand(u, &to_isbn13(&d)), "or")
            } else {
                operand(u, &d)
            }
        }
        "issn" => {
            let mut n = issn_normal(&q);
            if n.is_empty() {
                n = q.clone();
            }
            operand(z_use(src, "issn"), &n)
        }
        "ean" => operand(z_use(src, "ean"), &rx(r"[^0-9]").replace_all(&q, "")),
        _ => {
            if q.is_empty() {
                stop_api!(400, "Bitte geben Sie einen Suchbegriff ein.");
            }
            let u = if ps_eq(mode, "title") { "title" } else { "any" };
            let mut r = operand(z_use(src, u), &q);
            if !author.is_empty() {
                r = combine(&r, &operand(z_use(src, "author"), net_trim(author)), "and");
            }
            r
        }
    };
    let oid = ber(0, false, 6, &oid_content(Z_BIB1));
    let type1 = ctx_cons(1, &join(&[&oid, &rpn]));
    Ok(ctx_cons(21, &type1))
}

fn search_request(src: &Value, mode: &str, query: &str, author: &str, syntax: &str) -> ApiResult<Vec<u8>> {
    let db_names = ctx_cons(18, &ctx_string(105, &src_s(src, "Database")));
    let content = join(&[&ctx_int(13, 0), &ctx_int(14, 1), &ctx_int(15, 0), &ctx_bool(16, true), &ctx_string(17, "default"), &db_names, &ctx_oid(104, syntax), &new_query(src, mode, query, author)?]);
    Ok(ctx_cons(22, &content))
}

fn present_request(start: i64, count: i64, element_set: &str, syntax: &str) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend(ctx_string(31, "default"));
    buf.extend(ctx_int(30, start));
    buf.extend(ctx_int(29, count));
    if !element_set.is_empty() {
        buf.extend(ctx_cons(19, &ctx_string(0, element_set)));
    }
    buf.extend(ctx_oid(104, syntax));
    ctx_cons(24, &buf)
}

fn close_request() -> Vec<u8> {
    ctx_cons(48, &ctx_int(211, 0))
}

fn diag_label(c: i64) -> Option<&'static str> {
    Some(match c {
        1 => "dauerhafter Systemfehler",
        2 => "vorübergehender Systemfehler",
        3 => "Suche nicht unterstützt",
        108 => "fehlerhafte Anfrage",
        109 => "Datenbank nicht verfügbar",
        114 => "Suchfeld (Use-Attribut) nicht unterstützt",
        117 => "Vergleichsart nicht unterstützt",
        118 => "Strukturattribut nicht unterstützt",
        119 => "Positionsattribut nicht unterstützt",
        120 => "Trunkierungsattribut nicht unterstützt",
        121 => "Attributsatz nicht unterstützt",
        123 => "Attributkombination nicht unterstützt",
        125 => "fehlerhafter Suchbegriff",
        126 => "unzulässiger Suchbegriff für das Attribut",
        235 => "Datenbank existiert nicht",
        _ => return None,
    })
}

/// Get-Z3950DiagText
fn diag_text(buf: &[u8], d: &Node) -> ApiResult<String> {
    let mut cond = 0i64;
    let mut add = String::new();
    for k in children(buf, d)? {
        if k.class == 0 && k.tag == 2 {
            cond = ber_int(buf, &k);
        } else if k.class == 0 && (k.tag == 26 || k.tag == 27 || k.tag == 4) {
            add = ber_string(buf, &k);
        }
    }
    let mut t = format!("Code {cond}");
    if let Some(l) = diag_label(cond) {
        t.push_str(&format!(" ({l})"));
    }
    if !add.is_empty() {
        t.push_str(&format!(": {}", limit_text(&add, 120)));
    }
    Ok(t)
}

enum RecBytes {
    Bytes(Vec<u8>),
    Error(#[allow(dead_code)] String),
}

/// Get-Z3950RecordBytes: Nutzdaten (ISO 2709) aus der EXTERNAL-Hülle
fn record_bytes(buf: &[u8], npr: &Node) -> ApiResult<Option<RecBytes>> {
    let Some(ext) = find_deep(buf, npr, 0, 8, 0)? else {
        if let Some(d) = find_deep(buf, npr, 2, 2, 0)? {
            return Ok(Some(RecBytes::Error(diag_text(buf, &d)?)));
        }
        return Ok(None);
    };
    for k in children(buf, &ext)? {
        if k.class == 2 && k.tag == 1 && !k.cons {
            return Ok(Some(RecBytes::Bytes(ber_bytes(buf, &k))));
        }
        if k.class == 2 && k.tag == 0 && k.cons {
            if let Some(os) = find_deep(buf, &k, 0, 4, 0)? {
                if !os.cons {
                    return Ok(Some(RecBytes::Bytes(ber_bytes(buf, &os))));
                }
            }
            for kk in children(buf, &k)? {
                if kk.class == 0 && kk.tag == 4 {
                    return Ok(Some(RecBytes::Bytes(ber_bytes(buf, &kk))));
                }
            }
        }
        if k.class == 0 && k.tag == 4 && !k.cons {
            return Ok(Some(RecBytes::Bytes(ber_bytes(buf, &k))));
        }
    }
    Ok(None)
}

/// Invoke-Z3950Search
pub async fn z3950_search(src: &Value, mode: &str, query: &str, author: &str, max_records: i64) -> ApiResult<RawResult> {
    let host = src_s(src, "Host");
    let port = ps_long0(&src.in_get("Port").unwrap_or_default());
    if host.is_empty() || !(1..=65535).contains(&port) {
        crate::throw!("Z39.50-Quelle: Host oder Port fehlt in der Konfiguration.");
    }
    if src_s(src, "Database").is_empty() {
        crate::throw!("Z39.50-Quelle: Datenbankname fehlt in der Konfiguration.");
    }
    let mode = resolve_meta_mode(mode, query);
    let mut syntax_name = src_s(src, "RecordSyntax").to_lowercase();
    if syntax_name.is_empty() {
        syntax_name = "usmarc".into();
    }
    let Some(syntax) = syntax_oid(&syntax_name) else {
        crate::throw!("Z39.50-Quelle: unbekannte Satzsyntax '{syntax_name}' (erlaubt: usmarc, marc21, unimarc).");
    };
    let mut enc = src_s(src, "Encoding");
    if enc.is_empty() {
        enc = "auto".into();
    }
    let element_set = if src.in_has("ElementSet") { src_s(src, "ElementSet") } else { "F".to_string() };
    let timeout = Duration::from_millis((ps_long0(&get_meta_config().in_get("TimeoutSeconds").unwrap_or_default()) * 1000).max(1) as u64);

    wait_host_rate(&host, 8000).await?;
    let mut st = match tokio::time::timeout(timeout, TcpStream::connect((host.as_str(), port as u16))).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => crate::throw!("Verbindung zu {host}:{port} fehlgeschlagen ({e})."),
        Err(_) => crate::throw!("Zeitüberschreitung beim Verbinden mit {host}:{port}."),
    };

    // 1. Init
    write_all(&mut st, &init_request(), timeout).await?;
    let resp = read_pdu(&mut st, timeout).await?;
    let root = read_node(&resp, 0, resp.len(), 0)?;
    if root.class != 2 || root.tag != 21 {
        crate::throw!("Der Z39.50-Server hat die Verbindung nicht bestätigt.");
    }
    let result = find_child(&resp, &root, 2, 12)?;
    if result.as_ref().map(|r| resp.get(r.off).copied().unwrap_or(0) == 0).unwrap_or(true) {
        crate::throw!("Der Z39.50-Server hat die Verbindung abgelehnt (Init).");
    }

    // 2. Search
    write_all(&mut st, &search_request(src, &mode, query, author, syntax)?, timeout).await?;
    let resp = read_pdu(&mut st, timeout).await?;
    let root = read_node(&resp, 0, resp.len(), 0)?;
    if root.class != 2 || root.tag != 23 {
        crate::throw!("Unerwartete Antwort des Z39.50-Servers auf die Suche.");
    }
    let status = find_child(&resp, &root, 2, 22)?;
    let total = find_child(&resp, &root, 2, 23)?.map(|c| ber_int(&resp, &c)).unwrap_or(0);
    if let Some(s) = status {
        if resp.get(s.off).copied().unwrap_or(0) == 0 {
            let msg = match find_child(&resp, &root, 2, 130)? {
                Some(d) => format!("Der Z39.50-Server meldet: {}", diag_text(&resp, &d)?),
                None => "Die Suche wurde vom Z39.50-Server abgelehnt.".to_string(),
            };
            return Err(ApiError::msg(msg));
        }
    }

    // 3. Present
    let mut records = Vec::new();
    let want = total.min(max_records);
    let mut next = 1i64;
    let mut guard = 0;
    while (records.len() as i64) < want && guard < 10 {
        guard += 1;
        let n = 10.min(want - records.len() as i64);
        write_all(&mut st, &present_request(next, n, &element_set, syntax), timeout).await?;
        let resp = read_pdu(&mut st, timeout).await?;
        let root = read_node(&resp, 0, resp.len(), 0)?;
        if root.class != 2 || root.tag != 25 {
            crate::throw!("Unerwartete Antwort des Z39.50-Servers beim Abruf der Datensätze.");
        }
        if let Some(d) = find_child(&resp, &root, 2, 130)? {
            crate::throw!("Der Z39.50-Server meldet: {}", diag_text(&resp, &d)?);
        }
        let Some(recs) = find_child(&resp, &root, 2, 28)? else { break };
        let mut got = 0i64;
        for npr in children(&resp, &recs)? {
            got += 1;
            match record_bytes(&resp, &npr)? {
                Some(RecBytes::Bytes(b)) => match from_iso2709(&b, &enc) {
                    Ok(r) => records.push(r),
                    Err(e) => crate::log_warn!("Z39.50-Datensatz nicht lesbar: {e}"),
                },
                _ => continue,
            }
        }
        if got == 0 {
            break;
        }
        next += got;
    }
    let _ = write_all(&mut st, &close_request(), timeout).await;
    Ok(RawResult { total, records })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ber_encoding() {
        assert_eq!(int_content(0), vec![0]);
        assert_eq!(int_content(127), vec![0x7F]);
        assert_eq!(int_content(128), vec![0, 0x80]);
        assert_eq!(int_content(-1), vec![0xFF]);
        assert_eq!(int_content(1048576), vec![0x10, 0, 0]);
        assert_eq!(oid_content("1.2.840.10003.3.1"), vec![0x2A, 0x86, 0x48, 0xCE, 0x13, 3, 1]);
        assert_eq!(tag_bytes(2, true, 111), vec![0xBF, 0x6F]);
        assert_eq!(length_bytes(300), vec![0x82, 0x01, 0x2C]);
        let init = init_request();
        let n = read_node(&init, 0, init.len(), 0).unwrap();
        assert_eq!((n.class, n.cons, n.tag, n.next), (2, true, 20, init.len()));
        let kids = children(&init, &n).unwrap();
        assert_eq!(kids.len(), 5);
        assert_eq!(ber_int(&init, &kids[2]), 1048576);
        assert_eq!(ber_string(&init, &kids[4]), "Bibliothek");
        // unbestimmte Länge
        let indef = [0xA1, 0x80, 0x80, 0x01, 0x05, 0x00, 0x00];
        let n = read_node(&indef, 0, indef.len(), 0).unwrap();
        assert_eq!(n.next, 7);
        assert_eq!(ber_int(&indef, &children(&indef, &n).unwrap()[0]), 5);
        let q = new_query(&serde_json::json!({}), "isbn", "3446176454", "").unwrap();
        let n = read_node(&q, 0, q.len(), 0).unwrap();
        assert_eq!(n.tag, 21);
    }
}
