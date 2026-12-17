//! MARC-Modell (Meta.ps1, Abschnitte 2 und 3): MARCXML und ISO 2709 einlesen, MARC21 und UNIMARC auf den einheitlichen
//! Katalogsatz abbilden (Buch, Zeitschrift, CD).

use super::*;
use crate::error::{ApiError, ApiResult};
use crate::util::*;
use serde_json::json;
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Default)]
pub struct MarcField {
    pub tag: String,
    pub i1: String,
    pub i2: String,
    /// Unterfelder (Code, Wert) in Datensatz-Reihenfolge
    pub sub: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct MarcRecord {
    pub leader: String,
    pub control: HashMap<String, String>,
    pub fields: Vec<MarcField>,
}

impl MarcRecord {
    pub fn ctl(&self, tag: &str) -> String {
        self.control.get(tag).cloned().unwrap_or_default()
    }
}

/// Teilstring wie .NET `Substring(start, len)` auf UTF-16-Einheiten (außerhalb → leer)
pub fn sub16(s: &str, start: usize, len: usize) -> String {
    let u: Vec<u16> = s.encode_utf16().collect();
    if start >= u.len() {
        return String::new();
    }
    let end = (start + len).min(u.len());
    String::from_utf16_lossy(&u[start..end])
}

fn char_at16(s: &str, i: usize) -> String {
    sub16(s, i, 1)
}

/// `InnerText` eines XML-Knotens
pub fn inner_text(n: roxmltree::Node) -> String {
    n.descendants().filter(|d| d.is_text()).map(|d| d.text().unwrap_or("")).collect()
}

/// ConvertTo-SafeXml: XML ohne DTD einlesen
pub fn parse_safe_xml(text: &str) -> Result<roxmltree::Document<'_>, roxmltree::Error> {
    roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() })
}

/// Bytes als XML-Text (BOM/Kodierung aus der XML-Deklaration wie `XmlReader`)
pub fn xml_text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let (enc, _) = encoding_rs::Encoding::for_bom(bytes).unwrap_or((encoding_rs::UTF_8, 0));
        return enc.decode(bytes).0.into_owned();
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_string();
    if let Some(c) = crate::util::rxi(r#"^<\?xml[^>]*encoding\s*=\s*["']([A-Za-z0-9._-]+)["']"#).captures(&head) {
        if let Some(enc) = encoding_rs::Encoding::for_label(c[1].as_bytes()) {
            if enc != encoding_rs::UTF_8 {
                let s = enc.decode(bytes).0.into_owned();
                // die Deklaration passt nicht mehr zum (jetzt UTF-8-)Text: entfernen
                return crate::util::rxi(r"^<\?xml[^>]*\?>").replace(&s, "").into_owned();
            }
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// ConvertFrom-MarcXmlNode
pub fn from_marcxml_node(node: roxmltree::Node) -> MarcRecord {
    let mut rec = MarcRecord::default();
    for c in node.children().filter(|c| c.is_element()) {
        match c.tag_name().name() {
            "leader" => rec.leader = inner_text(c),
            "controlfield" => {
                rec.control.insert(c.attribute("tag").unwrap_or("").to_string(), inner_text(c));
            }
            "datafield" => {
                let mut f = MarcField { tag: c.attribute("tag").unwrap_or("").to_string(), i1: c.attribute("ind1").unwrap_or("").to_string(), i2: c.attribute("ind2").unwrap_or("").to_string(), sub: vec![] };
                for s in c.children().filter(|s| s.is_element() && s.tag_name().name() == "subfield") {
                    f.sub.push((s.attribute("code").unwrap_or("").to_string(), inner_text(s)));
                }
                rec.fields.push(f);
            }
            _ => {}
        }
    }
    rec
}

fn ascii(b: &[u8]) -> String {
    b.iter().map(|&x| if x < 128 { x as char } else { '?' }).collect()
}

fn net_int(s: &str) -> Option<i64> {
    let t = net_trim(s);
    let (neg, d) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if d.is_empty() || !d.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let v: i64 = d.parse().ok()?;
    if v > i32::MAX as i64 {
        return None;
    }
    Some(if neg { -v } else { v })
}

/// ConvertFrom-Iso2709 (Z39.50-Datensätze). Encoding: auto | utf-8 | iso-8859-1
pub fn from_iso2709(bytes: &[u8], encoding: &str) -> ApiResult<MarcRecord> {
    if bytes.len() < 25 {
        return Err(ApiError::msg("Ungültiger MARC-Datensatz (zu kurz)."));
    }
    let leader = ascii(&bytes[..24]);
    if !cmatch(&leader[12..17], r"^[0-9]{5}$") {
        return Err(ApiError::msg("Ungültiger MARC-Datensatz (Leader)."));
    }
    let base: usize = leader[12..17].parse().unwrap_or(0);
    if base < 25 || base > bytes.len() {
        return Err(ApiError::msg("Ungültiger MARC-Datensatz (Basisadresse)."));
    }
    let enc = encoding.to_lowercase();
    let decode = |b: &[u8]| -> String {
        if b.is_empty() {
            return String::new();
        }
        if enc == "iso-8859-1" {
            return b.iter().map(|&x| x as char).collect();
        }
        if enc == "utf-8" {
            return String::from_utf8_lossy(b).into_owned();
        }
        match std::str::from_utf8(b) {
            Ok(s) => s.to_string(),
            Err(_) => b.iter().map(|&x| x as char).collect(),
        }
    };
    let mut rec = MarcRecord { leader: leader.clone(), ..Default::default() };
    let dir_end = base - 1;
    let mut pos = 24usize;
    let ind_count = leader[10..11].parse::<usize>().unwrap_or(2);
    while pos + 12 <= dir_end {
        let tag = ascii(&bytes[pos..pos + 3]);
        let flen = net_int(&ascii(&bytes[pos + 3..pos + 7]));
        let fstart = net_int(&ascii(&bytes[pos + 7..pos + 12]));
        let (Some(flen), Some(fstart)) = (flen, fstart) else {
            return Err(ApiError::msg("Ungültiger MARC-Datensatz (Verzeichnis)."));
        };
        pos += 12;
        let off = base as i64 + fstart;
        if off + flen > bytes.len() as i64 || flen < 1 || off < 0 {
            return Err(ApiError::msg("Ungültiger MARC-Datensatz (Feldlänge)."));
        }
        let (off, flen) = (off as usize, flen as usize);
        let mut dlen = flen;
        if bytes[off + flen - 1] == 0x1E {
            dlen = flen - 1;
        }
        if cmatch(&tag, r"^00[0-9]$") {
            rec.control.insert(tag, decode(&bytes[off..off + dlen]));
            continue;
        }
        if dlen < ind_count {
            continue;
        }
        let mut f = MarcField { tag, i1: (bytes[off] as char).to_string(), i2: String::new(), sub: vec![] };
        if ind_count >= 2 {
            f.i2 = (bytes[off + 1] as char).to_string();
        }
        let mut i = off + ind_count;
        let end = off + dlen;
        while i < end {
            if bytes[i] != 0x1F {
                i += 1;
                continue;
            }
            let code = bytes.get(i + 1).map(|&b| (b as char).to_string()).unwrap_or_default();
            let s = (i + 2).min(end);
            let mut e = s;
            while e < end && bytes[e] != 0x1F {
                e += 1;
            }
            f.sub.push((code, decode(&bytes[s..e])));
            i = e;
        }
        rec.fields.push(f);
    }
    Ok(rec)
}

/// Get-MarcField
pub fn field<'a>(rec: &'a MarcRecord, tag: &str) -> Option<&'a MarcField> {
    rec.fields.iter().find(|f| ps_eq(&f.tag, tag))
}

/// Get-MarcFieldList
pub fn field_list<'a>(rec: &'a MarcRecord, tags: &[&str]) -> Vec<&'a MarcField> {
    rec.fields.iter().filter(|f| ps_in(&f.tag, tags)).collect()
}

/// Get-Sub: erstes Unterfeld mit dem Code
pub fn get_sub(f: Option<&MarcField>, code: &str) -> String {
    let Some(f) = f else { return String::new() };
    f.sub.iter().find(|(c, _)| c == code).map(|(_, v)| v.clone()).unwrap_or_default()
}

/// Get-SubText: alle Unterfelder mit den angegebenen Codes zusammenfügen
pub fn get_sub_text(f: Option<&MarcField>, codes: &str, sep: &str) -> String {
    let Some(f) = f else { return String::new() };
    f.sub.iter().filter(|(c, v)| codes.contains(c.as_str()) && !v.is_empty()).map(|(_, v)| v.clone()).collect::<Vec<_>>().join(sep)
}

/// Clear-MarcText
pub fn clear_marc_text(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let t = rx("[\u{0088}\u{0089}\u{0098}\u{009C}]").replace_all(text, "");
    let t = t.replace("<<", "").replace(">>", "");
    let t = rx(r"[\x00-\x08\x0B\x0C\x0E-\x1F\x7F]").replace_all(&t, "");
    let t = rx(r"\s+").replace_all(&t, " ");
    net_trim(&t).nfc().collect()
}

/// Remove-IsbdTail: ISBD-Satzzeichen am Ende abschneiden
pub fn remove_isbd_tail(text: &str) -> String {
    net_trim(&rx(r"[\s/:;,=+]+$").replace(&clear_marc_text(text), "")).to_string()
}

const LANG_NAMES: &[(&str, &str)] = &[
    ("ger", "Deutsch"),
    ("eng", "Englisch"),
    ("fre", "Französisch"),
    ("spa", "Spanisch"),
    ("ita", "Italienisch"),
    ("tur", "Türkisch"),
    ("rus", "Russisch"),
    ("lat", "Latein"),
    ("pol", "Polnisch"),
    ("ara", "Arabisch"),
    ("dut", "Niederländisch"),
    ("por", "Portugiesisch"),
    ("gre", "Griechisch"),
    ("chi", "Chinesisch"),
    ("jpn", "Japanisch"),
    ("swe", "Schwedisch"),
    ("dan", "Dänisch"),
    ("nor", "Norwegisch"),
    ("cze", "Tschechisch"),
    ("ukr", "Ukrainisch"),
    ("mul", "mehrsprachig"),
];

/// Get-LanguageName
pub fn language_name(code: &str) -> String {
    let c = net_trim(code).to_lowercase();
    LANG_NAMES.iter().find(|(k, _)| *k == c).map(|(_, v)| v.to_string()).unwrap_or_else(|| net_trim(code).to_string())
}

/// Get-FirstYear
pub fn first_year(text: &str) -> String {
    rx(r"(1[5-9][0-9]{2}|20[0-9]{2})").find(text).map(|m| m.as_str().to_string()).unwrap_or_default()
}

/// Get-MarcKind: book | magazine | cd | other (aus dem Leader)
pub fn marc_kind(rec: &MarcRecord) -> String {
    let l = &rec.leader;
    if crate::log::len_utf16(l) < 8 {
        return "other".into();
    }
    let t = char_at16(l, 6);
    let b = char_at16(l, 7);
    if t == "j" || t == "i" {
        return "cd".into();
    }
    if b == "s" {
        return "magazine".into();
    }
    if t == "a" || t == "t" {
        return "book".into();
    }
    "other".into()
}

/// Format-PersonName
pub fn format_person_name(name: &str, ind1: &str) -> String {
    let n = remove_isbd_tail(name);
    if ind1 == "1" {
        if let Some(m) = rx(r"^([^,]+),\s*(.+)$").captures(&n) {
            return format!("{} {}", net_trim(&m[2]), net_trim(&m[1]));
        }
    }
    n
}

/// Get-RelatorCode: Funktionsbezeichnung aus $4 bzw. $e
pub fn relator_code(f: &MarcField) -> String {
    let r = net_trim(&get_sub(Some(f), "4")).to_lowercase();
    if let Some(m) = rx(r"([a-z]{3})$").captures(&r) {
        return m[1].to_string();
    }
    let e = get_sub(Some(f), "e").to_lowercase();
    if imatch(&e, "hrsg|herausgeber|editor") {
        return "edt".into();
    }
    if imatch(&e, "illustr") {
        return "ill".into();
    }
    if imatch(&e, "übersetz|uebersetz|translat") {
        return "trl".into();
    }
    if imatch(&e, "komponist|composer") {
        return "cmp".into();
    }
    if imatch(&e, "sprecher|vortrag|interpret|sänger|saenger|musiker|dirigent|performer") {
        return "prf".into();
    }
    String::new()
}

struct Cand {
    name: String,
    role: String,
    main: bool,
    corp: bool,
}

/// Get-MarcCreator
pub fn marc_creator(rec: &MarcRecord, kind: &str) -> String {
    let mut cand: Vec<Cand> = Vec::new();
    for f in field_list(rec, &["100", "110", "700", "710"]) {
        let name = if ps_in(&f.tag, &["100", "700"]) { format_person_name(&get_sub(Some(f), "a"), &f.i1) } else { remove_isbd_tail(&format!("{} {}", get_sub(Some(f), "a"), get_sub(Some(f), "b"))) };
        if name.is_empty() {
            continue;
        }
        cand.push(Cand { name, role: relator_code(f), main: ps_in(&f.tag, &["100", "110"]), corp: ps_in(&f.tag, &["110", "710"]) });
    }
    let mut pick: Vec<String> = Vec::new();
    let add = |pick: &mut Vec<String>, c: &Cand| {
        if !pick.contains(&c.name) {
            pick.push(c.name.clone());
        }
    };
    if ps_eq(kind, "cd") {
        for c in &cand {
            if ps_in(&c.role, &["prf", "itr", "sng", "cnd", "spk", "mus"]) {
                add(&mut pick, c);
            }
        }
        if pick.is_empty() {
            for c in &cand {
                if c.main || ps_in(&c.role, &["cmp", "aut", "cre", ""]) {
                    add(&mut pick, c);
                }
            }
        }
    } else if ps_eq(kind, "magazine") {
        for c in &cand {
            if c.corp || ps_in(&c.role, &["edt", "isb", "pbl"]) {
                add(&mut pick, c);
            }
        }
    } else {
        for c in &cand {
            if ps_in(&c.role, &["aut", "cre", "aui", ""]) {
                add(&mut pick, c);
            }
        }
        if pick.is_empty() {
            for c in &cand {
                if ps_eq(&c.role, "edt") {
                    add(&mut pick, c);
                }
            }
            if !pick.is_empty() {
                pick[0] = format!("{} (Hrsg.)", pick[0]);
            }
        }
    }
    if pick.is_empty() {
        return String::new();
    }
    let n = pick.len().min(3);
    let mut s = pick[..n].join("; ");
    if pick.len() > 3 {
        s.push_str(" u. a.");
    }
    s
}

/// Get-MarcIsbns: gültige ISBN-13 aus Feld 020
pub fn marc_isbns(rec: &MarcRecord) -> Vec<String> {
    let mut valid: Vec<String> = Vec::new();
    for f in field_list(rec, &["020"]) {
        let a = get_sub(Some(f), "a");
        let Some(m) = rx(r"^\s*([0-9][0-9\- ]{8,}[0-9Xx])").captures(&a) else { continue };
        let d = isbn_digits(&m[1]);
        let n13 = if test_isbn13(&d) {
            d
        } else if test_isbn10(&d) {
            to_isbn13(&d)
        } else {
            String::new()
        };
        if !n13.is_empty() && !valid.contains(&n13) {
            valid.push(n13);
        }
    }
    valid
}

/// Get-MarcSubjects
pub fn marc_subjects(rec: &MarcRecord, tags: &[&str]) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    for f in field_list(rec, tags) {
        let x = get_sub(Some(f), "x");
        let t = remove_isbd_tail(&format!("{}{}", get_sub_text(Some(f), "a", " "), if x.is_empty() { String::new() } else { format!(" – {x}") }));
        if !t.is_empty() && !list.contains(&t) && list.len() < 12 {
            list.push(t);
        }
    }
    list
}

#[allow(clippy::too_many_arguments)]
fn record_obj(kind: &str, title: &str, creator: &str, isbn: &str, issn: &str, ean: &str, publisher: &str, year: &str, edition: &str, series: &str, pages: &str, lang: &str, desc: &str, subjects: &str, source_id: &str, meta_source: &str) -> Obj {
    let v = json!({
        "itemType": kind,
        "title": limit_text(title, 300),
        "creator": limit_text(creator, 200),
        "isbn": isbn,
        "issn": issn,
        "ean": ean,
        "publisher": limit_text(publisher, 200),
        "pubYear": year,
        "edition": limit_text(edition, 120),
        "series": limit_text(series, 200),
        "pages": limit_text(pages, 80),
        "language": limit_text(&if lang.is_empty() { String::new() } else { language_name(lang) }, 40),
        "description": limit_text(desc, 4000),
        "subjects": limit_text(subjects, 500),
        "sourceId": source_id,
        "metaSource": meta_source,
    });
    match v {
        serde_json::Value::Object(o) => o,
        _ => Obj::new(),
    }
}

/// ConvertFrom-Marc21Record
pub fn from_marc21(rec: &MarcRecord, source_id: &str) -> Option<Obj> {
    let kind = marc_kind(rec);
    let f245 = field(rec, "245")?;
    let a = remove_isbd_tail(&get_sub(Some(f245), "a"));
    let n = remove_isbd_tail(&get_sub_text(Some(f245), "n", " "));
    let p = remove_isbd_tail(&get_sub_text(Some(f245), "p", " "));
    let b = remove_isbd_tail(&get_sub(Some(f245), "b"));
    let mut title = a;
    if !n.is_empty() {
        title.push(' ');
        title.push_str(&n);
    }
    if !p.is_empty() {
        if !n.is_empty() {
            title.push_str(": ");
        } else {
            title.push(' ');
        }
        title.push_str(&p);
    }
    if !b.is_empty() {
        title.push_str(" : ");
        title.push_str(&b);
    }
    let title = net_trim(&title).to_string();
    if title.is_empty() {
        return None;
    }

    let mut creator = marc_creator(rec, &kind);
    if creator.is_empty() && !ps_eq(&kind, "magazine") {
        let c = remove_isbd_tail(&get_sub(Some(f245), "c"));
        let l = crate::log::len_utf16(&c);
        if l > 0 && l <= 120 {
            creator = c;
        }
    }

    let isbns = marc_isbns(rec);
    let mut issn = String::new();
    for f in field_list(rec, &["022"]) {
        if issn.is_empty() {
            issn = issn_normal(&get_sub(Some(f), "a"));
        }
    }
    let mut ean = String::new();
    for f in field_list(rec, &["024"]) {
        if !ean.is_empty() {
            break;
        }
        let d = rx(r"[^0-9]").replace_all(&get_sub(Some(f), "a"), "").to_string();
        if f.i1 == "3" && d.len() == 13 && test_ean13(&d) {
            ean = d;
        } else if f.i1 == "1" && d.len() == 12 {
            let c13 = format!("0{d}");
            if test_ean13(&c13) {
                ean = c13;
            }
        }
    }

    let mut pub_field = field_list(rec, &["264"]).into_iter().find(|f| f.i2 == "1");
    if pub_field.is_none() {
        pub_field = field(rec, "260");
    }
    if pub_field.is_none() {
        pub_field = field(rec, "264");
    }
    let publisher = remove_isbd_tail(&get_sub(pub_field, "b"));
    let mut year = first_year(&get_sub(pub_field, "c"));
    if year.is_empty() {
        let c008 = rec.ctl("008");
        if crate::log::len_utf16(&c008) >= 11 && imatch(&sub16(&c008, 7, 4), "^[0-9]{4}$") {
            year = sub16(&c008, 7, 4);
        }
    }

    let mut series = String::new();
    for sf in [field(rec, "830"), field(rec, "490")] {
        if !series.is_empty() || sf.is_none() {
            continue;
        }
        let sa = remove_isbd_tail(&get_sub(sf, "a"));
        let sv = remove_isbd_tail(&get_sub(sf, "v"));
        if !sa.is_empty() {
            series = sa;
            if !sv.is_empty() {
                series.push_str(" ; ");
                series.push_str(&sv);
            }
        }
    }

    let mut lang = String::new();
    if let Some(l041) = field(rec, "041") {
        lang = get_sub(Some(l041), "a");
    }
    if lang.is_empty() {
        let c008 = rec.ctl("008");
        if crate::log::len_utf16(&c008) >= 38 {
            lang = net_trim(&sub16(&c008, 35, 3)).to_string();
        }
    }
    if ps_eq(&lang, "und") || ps_eq(&lang, "zxx") {
        lang.clear();
    }

    let mut desc = clear_marc_text(&get_sub_text(field(rec, "520"), "a", " "));
    if desc.is_empty() {
        desc = clear_marc_text(&get_sub_text(field(rec, "505"), "a", " "));
    }
    let subjects = marc_subjects(rec, &["650", "651", "655", "689", "653"]);

    Some(record_obj(
        &kind,
        &title,
        &creator,
        isbns.first().map(|s| s.as_str()).unwrap_or(""),
        &issn,
        &ean,
        &publisher,
        &year,
        &remove_isbd_tail(&get_sub(field(rec, "250"), "a")),
        &series,
        &remove_isbd_tail(&get_sub(field(rec, "300"), "a")),
        &lang,
        &desc,
        &subjects.join("; "),
        net_trim(&rec.ctl("001")),
        source_id,
    ))
}

/// ConvertFrom-UnimarcRecord
pub fn from_unimarc(rec: &MarcRecord, source_id: &str) -> Option<Obj> {
    let l = &rec.leader;
    let mut kind = "other";
    if crate::log::len_utf16(l) >= 8 {
        let t = char_at16(l, 6);
        let b = char_at16(l, 7);
        if t == "j" || t == "i" {
            kind = "cd";
        } else if b == "s" {
            kind = "magazine";
        } else if t == "a" {
            kind = "book";
        }
    }
    let f200 = field(rec, "200")?;
    let mut title = remove_isbd_tail(&get_sub(Some(f200), "a"));
    let h = remove_isbd_tail(&get_sub(Some(f200), "h"));
    let i = remove_isbd_tail(&get_sub(Some(f200), "i"));
    let e = remove_isbd_tail(&get_sub(Some(f200), "e"));
    if !h.is_empty() {
        title = format!("{title} {h}");
    }
    if !i.is_empty() {
        title = format!("{title}: {i}");
    }
    if !e.is_empty() {
        title = format!("{title} : {e}");
    }
    let title = net_trim(&title).to_string();
    if title.is_empty() {
        return None;
    }
    let mut names: Vec<String> = Vec::new();
    for f in field_list(rec, &["700", "701", "702", "710", "711", "712"]) {
        let nm = if ps_in(&f.tag, &["700", "701", "702"]) {
            let fore = remove_isbd_tail(&get_sub(Some(f), "b"));
            let sur = remove_isbd_tail(&get_sub(Some(f), "a"));
            net_trim(&format!("{fore} {sur}")).to_string()
        } else {
            remove_isbd_tail(&get_sub(Some(f), "a"))
        };
        if !nm.is_empty() && !names.contains(&nm) {
            names.push(nm);
        }
    }
    let creator = if names.is_empty() { String::new() } else { names[..names.len().min(3)].join("; ") };
    let mut isbn = String::new();
    for f in field_list(rec, &["010"]) {
        let d = isbn_digits(&get_sub(Some(f), "a"));
        if isbn.is_empty() {
            if test_isbn13(&d) {
                isbn = d;
            } else if test_isbn10(&d) {
                isbn = to_isbn13(&d);
            }
        }
    }
    let mut issn = String::new();
    for f in field_list(rec, &["011"]) {
        if issn.is_empty() {
            issn = issn_normal(&get_sub(Some(f), "a"));
        }
    }
    let mut ean = String::new();
    for f in field_list(rec, &["073"]) {
        let d = rx(r"[^0-9]").replace_all(&get_sub(Some(f), "a"), "").to_string();
        if ean.is_empty() && test_ean13(&d) {
            ean = d;
        }
    }
    let f210 = field(rec, "210");
    let mut subjects: Vec<String> = Vec::new();
    for f in field_list(rec, &["606", "607", "610"]) {
        let t = remove_isbd_tail(&get_sub(Some(f), "a"));
        if !t.is_empty() && !subjects.contains(&t) && subjects.len() < 12 {
            subjects.push(t);
        }
    }
    let f225 = field(rec, "225");
    let mut series = remove_isbd_tail(&get_sub(f225, "a"));
    if !series.is_empty() && !get_sub(f225, "v").is_empty() {
        series = format!("{series} ; {}", remove_isbd_tail(&get_sub(f225, "v")));
    }
    let lang = get_sub(field(rec, "101"), "a");
    Some(record_obj(
        kind,
        &title,
        &creator,
        &isbn,
        &issn,
        &ean,
        &remove_isbd_tail(&get_sub(f210, "c")),
        &first_year(&get_sub(f210, "d")),
        &remove_isbd_tail(&get_sub(field(rec, "205"), "a")),
        &series,
        &remove_isbd_tail(&get_sub(field(rec, "215"), "a")),
        &lang,
        &clear_marc_text(&get_sub(field(rec, "330"), "a")),
        &subjects.join("; "),
        net_trim(&rec.ctl("001")),
        source_id,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iso(fields: &[(&str, &str)]) -> Vec<u8> {
        // kleiner ISO-2709-Satz zum Test
        let mut dir = String::new();
        let mut data: Vec<u8> = Vec::new();
        for (tag, body) in fields {
            let mut b = body.replace('$', "\u{1F}").into_bytes();
            b.push(0x1E);
            dir.push_str(&format!("{tag}{:04}{:05}", b.len(), data.len()));
            data.extend(b);
        }
        dir.push('\u{1E}');
        let base = 24 + dir.len();
        let total = base + data.len() + 1;
        let leader = format!("{:05}nam a22{:05} a 4500", total, base);
        let mut out = leader.into_bytes();
        out.extend(dir.into_bytes());
        out.extend(data);
        out.push(0x1D);
        out
    }

    #[test]
    fn marc21_mapping() {
        let raw = iso(&[
            ("001", "123456"),
            ("008", "991231s2001    gw            000 0 ger d"),
            ("020", "  $a3-446-17645-4 (Gb.)"),
            ("100", "1 $aCarle, Eric$4aut"),
            ("245", "10$a<<Die>> kleine Raupe Nimmersatt /$cEric Carle"),
            ("250", "  $a35. Aufl."),
            ("264", " 1$aHildesheim :$bGerstenberg,$c2001"),
            ("300", "  $a24 S. :"),
            ("650", " 7$aRaupe$xBilderbuch"),
            ("700", "1 $aMeier, Hans$4trl"),
        ]);
        let rec = from_iso2709(&raw, "auto").unwrap();
        assert_eq!(rec.ctl("001"), "123456");
        let o = from_marc21(&rec, "dnb").unwrap();
        assert_eq!(o["itemType"], "book");
        assert_eq!(o["title"], "Die kleine Raupe Nimmersatt");
        assert_eq!(o["creator"], "Eric Carle");
        assert_eq!(o["isbn"], "9783446176454");
        assert_eq!(o["publisher"], "Gerstenberg");
        assert_eq!(o["pubYear"], "2001");
        assert_eq!(o["edition"], "35. Aufl.");
        assert_eq!(o["pages"], "24 S.");
        assert_eq!(o["language"], "Deutsch");
        assert_eq!(o["subjects"], "Raupe – Bilderbuch");
        assert_eq!(o["sourceId"], "123456");
        assert_eq!(o["metaSource"], "dnb");
        let keys: Vec<&String> = o.keys().collect();
        assert_eq!(keys[0], "itemType");
        assert_eq!(keys[15], "metaSource");
    }

    #[test]
    fn marcxml_and_latin1() {
        let x = r#"<record xmlns="http://www.loc.gov/MARC21/slim"><leader>00000njm a2200000 c 4500</leader><controlfield tag="001">X1</controlfield><datafield tag="245" ind1="0" ind2="0"><subfield code="a">Lieder :</subfield><subfield code="b">für Kinder</subfield></datafield><datafield tag="700" ind1="1" ind2=" "><subfield code="a">Zuckowski, Rolf</subfield><subfield code="4">prf</subfield></datafield><datafield tag="024" ind1="3" ind2=" "><subfield code="a">4006381333931</subfield></datafield></record>"#;
        let doc = parse_safe_xml(x).unwrap();
        let rec = from_marcxml_node(doc.root_element());
        let o = from_marc21(&rec, "dnb-dma").unwrap();
        assert_eq!(o["itemType"], "cd");
        assert_eq!(o["title"], "Lieder : für Kinder");
        assert_eq!(o["creator"], "Rolf Zuckowski");
        assert_eq!(o["ean"], "4006381333931");
        assert!(parse_safe_xml("<!DOCTYPE x [<!ENTITY a 'b'>]><x>&a;</x>").is_err());
        // Latin-1-Rückfall bei ungültigem UTF-8
        let mut raw = iso(&[("245", "00$aM\u{fc}ller")]);
        let p = raw.windows(2).position(|w| w == [0xC3, 0xBC]).unwrap();
        raw.splice(p..p + 2, [0xFCu8, b' ']);
        let rec = from_iso2709(&raw, "auto").unwrap();
        assert_eq!(get_sub(field(&rec, "245"), "a"), "Mü ller");
    }
}
