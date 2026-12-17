//! Feldvergleich zwischen einem Katalogsatz und dem Satz einer Quelle.
//!
//! Gemeinsame Grundlage für den automatischen Abgleich (`sync`) und den Quellen-Assistenten beim händischen Bearbeiten (`manager`):
//! beide beurteilen Feld für Feld, ob ein Wert der Quelle schon vorhanden ist, eine Lücke füllt oder vom vorhandenen abweicht.

use super::limit_text;
use crate::util::*;
use serde_json::{json, Value};
use std::collections::HashSet;

/// Felder, die verglichen und von Hand bearbeitet werden (Kennungen und Titelbild gehören nicht dazu)
pub const COMPARE_FIELDS: &[&str] = &["title", "creator", "publisher", "pubYear", "edition", "series", "pages", "language", "subjects", "description"];

/// Obergrenzen wie in der Datenbank (längere Werte aus den Quellen werden gekürzt)
pub fn field_limit(k: &str) -> Option<usize> {
    Some(match k {
        "title" => 300,
        "creator" => 200,
        "publisher" => 200,
        "edition" => 120,
        "series" => 200,
        "pages" => 80,
        "language" => 40,
        "subjects" => 500,
        "description" => 4000,
        _ => return None,
    })
}

/// Get-SyncLooseKey: Kleinbuchstaben, nur Buchstaben und Ziffern
pub fn loose_key(v: &str) -> String {
    rx(r"[^\p{L}\p{N}]+").replace_all(&v.to_lowercase(), "").to_string()
}

/// Test-SyncSubjectsKnown: kein Unterschied, wenn jedes Schlagwort der Quelle schon in den vorhandenen steht
pub fn subjects_known(current: &str, external: &str) -> bool {
    let have: HashSet<String> = rx("[;,]").split(current).map(loose_key).filter(|k| !k.is_empty()).collect();
    let mut n = 0;
    for t in rx("[;,]").split(external) {
        let k = loose_key(t);
        if k.is_empty() {
            continue;
        }
        n += 1;
        if !have.contains(&k) {
            return false;
        }
    }
    n > 0
}

/// Wie sich der Wert einer Quelle zum vorhandenen Wert verhält
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldState {
    /// die Quelle hat nichts (oder nichts Brauchbares) zu diesem Feld
    None,
    /// vorhanden und gleichwertig (Schreibweise, Satzzeichen, schon bekannte Schlagwörter)
    Same,
    /// das Feld ist leer, die Quelle liefert einen Wert
    Fill,
    /// das Feld hat einen anderen Wert als die Quelle
    Diff,
}

impl FieldState {
    pub fn as_str(self) -> &'static str {
        match self {
            FieldState::None => "none",
            FieldState::Same => "same",
            FieldState::Fill => "fill",
            FieldState::Diff => "diff",
        }
    }
}

/// Wert einer Quelle für ein Feld: gekürzt auf die Grenze; leer bzw. kein vierstelliges Jahr → None
pub fn clean_external(k: &str, ext: &str) -> Option<String> {
    let mut new = net_trim(ext).to_string();
    if new.is_empty() {
        return None;
    }
    if let Some(l) = field_limit(k) {
        new = limit_text(&new, l);
    }
    if k == "pubYear" && !cmatch(&new, "^[0-9]{4}$") {
        return None;
    }
    Some(new)
}

/// Beurteilt ein Feld: Zustand und der bereinigte Wert der Quelle
pub fn field_state(k: &str, current: &Value, ext: &str) -> (FieldState, Option<String>) {
    let Some(new) = clean_external(k, ext) else {
        return (FieldState::None, None);
    };
    let old = net_trim(&ps_str(current)).to_string();
    if old.is_empty() {
        return (FieldState::Fill, Some(new));
    }
    if loose_key(&old) == loose_key(&new) || (k == "subjects" && subjects_known(&old, &new)) {
        return (FieldState::Same, Some(new));
    }
    (FieldState::Diff, Some(new))
}

/// Get-SyncQuery: Suchart und Suchbegriff zu den Kennungen (ISBN vor EAN vor ISSN)
pub fn identifier_query(row: &Obj) -> Option<(&'static str, String)> {
    for (m, k) in [("isbn", "isbn"), ("ean", "ean"), ("issn", "issn")] {
        let v = row.s(k);
        if !v.is_empty() {
            return Some((m, v));
        }
    }
    None
}

/// Get-SyncDiff: Unterschiede zwischen Katalogsatz und dem Satz der Quellen (feld → { current, external })
pub fn get_sync_diff(row: &Obj, ext: &Obj) -> Obj {
    let mut diff = Obj::new();
    for &k in COMPARE_FIELDS {
        let cur = row.v(k);
        let (st, new) = field_state(k, &cur, &ext.s(k));
        match (st, new) {
            (FieldState::Fill, Some(n)) => {
                diff.insert(k.to_string(), json!({ "current": null, "external": n }));
            }
            (FieldState::Diff, Some(n)) => {
                diff.insert(k.to_string(), json!({ "current": cur, "external": n }));
            }
            _ => {}
        }
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff() {
        let row: Obj = serde_json::from_value(json!({ "title": "Die kleine Raupe Nimmersatt", "creator": null, "subjects": "Tiere; Natur", "pubYear": "1969", "publisher": "Gerstenberg" })).unwrap();
        let ext: Obj = serde_json::from_value(json!({ "title": "Die kleine Raupe - Nimmersatt", "creator": "Carle, Eric", "subjects": "tiere", "pubYear": "ca. 1970", "publisher": "Hildesheim : Gerstenberg" })).unwrap();
        let d = get_sync_diff(&row, &ext);
        assert_eq!(d.keys().collect::<Vec<_>>(), vec!["creator", "publisher"]);
        assert_eq!(d["creator"], json!({ "current": null, "external": "Carle, Eric" }));
        assert_eq!(d["publisher"]["current"], "Gerstenberg");
        assert!(subjects_known("Tiere; Natur", "natur, TIERE"));
        assert!(!subjects_known("Tiere", ""));
    }

    #[test]
    fn states() {
        assert_eq!(field_state("title", &json!("Raupe"), "  Raupe!  ").0, FieldState::Same);
        assert_eq!(field_state("title", &json!("Raupe"), "Die Raupe").0, FieldState::Diff);
        assert_eq!(field_state("creator", &Value::Null, "Carle, Eric"), (FieldState::Fill, Some("Carle, Eric".into())));
        assert_eq!(field_state("creator", &json!("X"), "   ").0, FieldState::None);
        assert_eq!(field_state("pubYear", &json!(""), "ca. 1970").0, FieldState::None);
        assert_eq!(field_state("pubYear", &json!("1969"), "1970").0, FieldState::Diff);
        assert_eq!(field_state("subjects", &json!("Tiere; Natur"), "natur").0, FieldState::Same);
        assert_eq!(field_state("subjects", &json!("Tiere"), "Tiere; Farben").0, FieldState::Diff);
        // lange Werte werden auf die Grenze gekürzt, der Vergleich läuft danach
        let long = "x".repeat(500);
        let (st, v) = field_state("series", &Value::Null, &long);
        assert_eq!(st, FieldState::Fill);
        assert!(crate::log::len_utf16(&v.unwrap()) <= 200);
    }
}
