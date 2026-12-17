//! Etiketten-Layouts (Labels.ps1, Tabelle label_layouts)
//!
//! Der Schulträger legt Layouts für den Etikettendruck an: Bogen- bzw. Rollenformat, Etikettenmaße, Raster und frei platzierte Felder
//! (Text mit Variablen wie {invNo} oder {title}, Barcode, Linie, Rahmen). Alle Maße sind Millimeter. Die Oberfläche (www/app.js) setzt ein
//! Layout beim Druck zu HTML zusammen; hier werden die Maße geprüft und das Layout gespeichert.

use crate::api::public::param_long;
use crate::db::write_audit;
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::util::*;
use serde_json::{json, Value};

const LABEL_PAPERS: &[(&str, f64, f64)] = &[("A4", 210.0, 297.0), ("A5", 148.0, 210.0), ("Letter", 215.9, 279.4)];
pub const LABEL_MAX_ELEMENTS: usize = 30;
pub const LABEL_MAX_LAYOUTS: i64 = 50;

/// `[math]::Round($n, 2)` (.NET: kaufmännisch zur geraden Zahl)
fn round_to(n: f64, digits: i32) -> f64 {
    let p = 10f64.powi(digits);
    round_half_even(n * p) / p
}

fn section(h: &Value, key: &str) -> Value {
    match h.in_get(key) {
        Some(v @ Value::Object(_)) => v,
        _ => json!({}),
    }
}

/// Get-LabelNum
fn get_label_num(h: &Value, key: &str, min: f64, max: f64, default: f64, label: &str) -> ApiResult<f64> {
    let raw = match h {
        Value::Object(_) => h.in_get(key).unwrap_or(Value::Null),
        _ => Value::Null,
    };
    if raw.is_null() || net_trim(&ps_str(&raw)).is_empty() {
        return Ok(round_to(default, 2));
    }
    let txt = net_trim(&ps_str(&raw)).replace(',', ".");
    let n = match txt.parse::<f64>() {
        Ok(n) if !txt.contains('_') => n,
        _ => stop_api!(400, format!("'{label}' muss eine Zahl sein.")),
    };
    if n.is_nan() || n.is_infinite() {
        stop_api!(400, format!("'{label}' muss eine Zahl sein."));
    }
    if n < min || n > max {
        stop_api!(400, format!("'{label}' muss zwischen {} und {} liegen.", fmt_double(min), fmt_double(max)));
    }
    Ok(round_to(n, 2))
}

/// Get-LabelInt
fn get_label_int(h: &Value, key: &str, min: i64, max: i64, default: i64, label: &str) -> ApiResult<i64> {
    Ok(round_half_even(get_label_num(h, key, min as f64, max as f64, default as f64, label)?) as i64)
}

/// Get-LabelBool
fn get_label_bool(h: &Value, key: &str, default: bool) -> bool {
    let v = match h {
        Value::Object(_) => h.in_get(key).unwrap_or(Value::Null),
        _ => Value::Null,
    };
    match v {
        Value::Null => default,
        Value::Bool(b) => b,
        other => ps_in(&ps_str(&other), &["true", "1", "yes", "ja"]),
    }
}

/// Get-LabelChoice (Groß-/Kleinschreibung zählt)
fn get_label_choice(h: &Value, key: &str, allowed: &[&str], default: &str, label: &str) -> ApiResult<String> {
    let mut v = match h.in_get(key) {
        Some(x) if !x.is_null() => net_trim(&ps_str(&x)).to_string(),
        _ => String::new(),
    };
    if v.is_empty() {
        v = default.to_string();
    }
    if !allowed.contains(&v.as_str()) {
        stop_api!(400, format!("'{label}' hat einen ungültigen Wert."));
    }
    Ok(v)
}

/// Get-LabelText
fn get_label_text(h: &Value, key: &str, max: usize, label: &str, required: bool) -> ApiResult<String> {
    let mut v = String::new();
    if let Some(raw) = h.in_get(key).filter(|x| !x.is_null()) {
        if is_enumerable(&raw) {
            stop_api!(400, format!("Ungültiger Wert für '{label}'."));
        }
        v = rx(r"[\x00-\x1F]").replace_all(&ps_str(&raw), "").into_owned();
    }
    if len_utf16(&v) > max {
        stop_api!(400, format!("'{label}' ist zu lang (maximal {max} Zeichen)."));
    }
    if required && net_trim(&v).is_empty() {
        stop_api!(400, format!("'{label}' ist erforderlich."));
    }
    Ok(v)
}

/// ConvertTo-LabelSpec: prüft ein Layout und liefert die bereinigte Fassung (nur bekannte Felder, gerundete Maße)
pub fn convert_to_label_spec(spec: &Value) -> ApiResult<Value> {
    if !spec.is_object() {
        stop_api!(400, "Das Layout fehlt.");
    }
    let mode = get_label_choice(spec, "mode", &["sheet", "roll"], "sheet", "Druckart")?;
    let pg = section(spec, "page");
    let gr = section(spec, "grid");
    let lb = section(spec, "label");

    let lw = get_label_num(&lb, "width", 5.0, 300.0, 62.0, "Breite des Etiketts")?;
    let lh = get_label_num(&lb, "height", 5.0, 300.0, 31.0, "Höhe des Etiketts")?;
    let label = json!({ "width": num_f64(lw), "height": num_f64(lh), "border": get_label_bool(&lb, "border", false), "radius": num_f64(get_label_num(&lb, "radius", 0.0, 10.0, 0.0, "Eckenradius")?) });

    let (page, grid);
    if mode == "roll" {
        page = json!({ "paper": "custom", "width": num_f64(lw), "height": num_f64(lh), "marginTop": 0, "marginLeft": 0 });
        grid = json!({ "cols": 1, "rows": 1, "gapX": 0, "gapY": 0 });
    } else {
        let paper = get_label_choice(&pg, "paper", &["A4", "A5", "Letter", "custom"], "A4", "Papierformat")?;
        let (pw, ph) = if paper == "custom" {
            (get_label_num(&pg, "width", 20.0, 1000.0, 210.0, "Papierbreite")?, get_label_num(&pg, "height", 20.0, 1500.0, 297.0, "Papierhöhe")?)
        } else {
            let p = LABEL_PAPERS.iter().find(|(k, _, _)| *k == paper).unwrap();
            (p.1, p.2)
        };
        let mt = get_label_num(&pg, "marginTop", 0.0, 200.0, 0.0, "Rand oben")?;
        let ml = get_label_num(&pg, "marginLeft", 0.0, 200.0, 0.0, "Rand links")?;
        page = json!({ "paper": paper, "width": num_f64(pw), "height": num_f64(ph), "marginTop": num_f64(mt), "marginLeft": num_f64(ml) });
        let cols = get_label_int(&gr, "cols", 1, 30, 1, "Spalten")?;
        let rows = get_label_int(&gr, "rows", 1, 60, 1, "Zeilen")?;
        let gx = get_label_num(&gr, "gapX", 0.0, 50.0, 0.0, "Abstand der Spalten")?;
        let gy = get_label_num(&gr, "gapY", 0.0, 50.0, 0.0, "Abstand der Zeilen")?;
        grid = json!({ "cols": cols, "rows": rows, "gapX": num_f64(gx), "gapY": num_f64(gy) });
        let need_w = ml + cols as f64 * lw + (cols as f64 - 1.0) * gx;
        let need_h = mt + rows as f64 * lh + (rows as f64 - 1.0) * gy;
        if need_w > pw + 0.5 {
            stop_api!(400, format!("Die {cols} Spalten brauchen {} mm Breite (mit Rand und Abstand), das Papier ist aber nur {} mm breit.", fmt_double(round_to(need_w, 1)), fmt_double(pw)));
        }
        if need_h > ph + 0.5 {
            stop_api!(400, format!("Die {rows} Zeilen brauchen {} mm Höhe (mit Rand und Abstand), das Papier ist aber nur {} mm hoch.", fmt_double(round_to(need_h, 1)), fmt_double(ph)));
        }
    }

    let mut els: Vec<Value> = Vec::new();
    let raw = spec.in_get("elements").unwrap_or(Value::Null);
    let list = if raw.is_null() {
        vec![]
    } else {
        match as_enumerable(&raw) {
            Some(l) => l,
            None => stop_api!(400, "Die Elemente des Layouts sind ungültig."),
        }
    };
    for (n, e) in list.iter().enumerate() {
        let i = n + 1;
        if els.len() >= LABEL_MAX_ELEMENTS {
            stop_api!(400, format!("Ein Etikett kann höchstens {LABEL_MAX_ELEMENTS} Elemente enthalten."));
        }
        if !e.is_object() {
            stop_api!(400, format!("Element {i} ist ungültig."));
        }
        let t = get_label_choice(e, "type", &["text", "barcode", "rule", "box"], "", &format!("Art von Element {i}"))?;
        let x = get_label_num(e, "x", 0.0, 300.0, 0.0, &format!("Element {i}: Abstand links"))?;
        let y = get_label_num(e, "y", 0.0, 300.0, 0.0, &format!("Element {i}: Abstand oben"))?;
        let w = get_label_num(e, "w", 0.1, 300.0, 10.0, &format!("Element {i}: Breite"))?;
        let hh = get_label_num(e, "h", 0.1, 300.0, 5.0, &format!("Element {i}: Höhe"))?;
        if x + w > lw + 0.05 {
            stop_api!(400, format!("Element {i} ragt rechts über das Etikett hinaus (Etikett: {} mm breit).", fmt_double(lw)));
        }
        if y + hh > lh + 0.05 {
            stop_api!(400, format!("Element {i} ragt unten über das Etikett hinaus (Etikett: {} mm hoch).", fmt_double(lh)));
        }
        let mut o = Obj::new();
        o.insert("type".into(), json!(t));
        o.insert("x".into(), num_f64(x));
        o.insert("y".into(), num_f64(y));
        o.insert("w".into(), num_f64(w));
        o.insert("h".into(), num_f64(hh));
        match t.as_str() {
            "text" => {
                o.insert("text".into(), json!(get_label_text(e, "text", 200, &format!("Element {i}: Text"), true)?));
                o.insert("size".into(), num_f64(get_label_num(e, "size", 3.0, 72.0, 8.0, &format!("Element {i}: Schriftgröße"))?));
                o.insert("bold".into(), json!(get_label_bool(e, "bold", false)));
                o.insert("italic".into(), json!(get_label_bool(e, "italic", false)));
                o.insert("upper".into(), json!(get_label_bool(e, "upper", false)));
                o.insert("align".into(), json!(get_label_choice(e, "align", &["left", "center", "right"], "left", &format!("Element {i}: Ausrichtung"))?));
                o.insert("valign".into(), json!(get_label_choice(e, "valign", &["top", "middle", "bottom"], "top", &format!("Element {i}: senkrechte Ausrichtung"))?));
                o.insert("font".into(), json!(get_label_choice(e, "font", &["sans", "serif", "mono"], "sans", &format!("Element {i}: Schriftart"))?));
                o.insert("lines".into(), json!(get_label_int(e, "lines", 1, 8, 1, &format!("Element {i}: Zeilen"))?));
                o.insert("fit".into(), json!(get_label_bool(e, "fit", false)));
            }
            "barcode" => {
                o.insert("text".into(), json!(get_label_text(e, "text", 100, &format!("Element {i}: Barcode-Inhalt"), true)?));
                o.insert("size".into(), num_f64(get_label_num(e, "size", 3.0, 24.0, 8.0, &format!("Element {i}: Schriftgröße des Klartextes"))?));
                o.insert("showText".into(), json!(get_label_bool(e, "showText", false)));
            }
            "box" => {
                o.insert("stroke".into(), num_f64(get_label_num(e, "stroke", 0.1, 3.0, 0.3, &format!("Element {i}: Strichstärke"))?));
            }
            _ => {}
        }
        els.push(Value::Object(o));
    }
    Ok(json!({ "v": 1, "mode": mode, "page": page, "grid": grid, "label": label, "elements": els }))
}

// ---------------------------------------------------------------------------
// Layouts lesen, anlegen, ändern, löschen
// ---------------------------------------------------------------------------

fn convert_to_label_layout_view(row: &Obj) -> Value {
    let spec = serde_json::from_str::<Value>(&row.s("specJson")).unwrap_or_else(|_| json!({}));
    json!({ "id": row.i("id"), "name": row.s("name"), "note": row.v("note"), "isDefault": row.b("isDefault"), "spec": spec, "updatedAt": row.v("updatedAt"), "updatedBy": row.v("updatedBy") })
}

/// GET /api/label-layouts – alle Layouts (für den Druckdialog und die Verwaltung)
pub async fn invoke_api_label_layouts(req: &mut Req) -> ApiResult<Reply> {
    let rows = req.db.rows("SELECT id, name, note, is_default, spec::text AS spec_json, updated_at, updated_by FROM label_layouts ORDER BY is_default DESC, lower(name), id", &params! {}).await?;
    let out: Vec<Value> = rows.iter().map(convert_to_label_layout_view).collect();
    Ok(json!({ "layouts": out, "max": LABEL_MAX_LAYOUTS }).into())
}

struct LayoutInput {
    name: String,
    note: Option<String>,
    spec_json: String,
}

async fn read_label_layout_input(req: &mut Req, input: &Obj, except_id: i64) -> ApiResult<LayoutInput> {
    let name = net_trim(&rx(r"\s+").replace_all(&get_in_str(input, "name", 80, true, "Name")?, " ")).to_string();
    if name.is_empty() {
        stop_api!(400, "Bitte einen Namen angeben.");
    }
    let note = get_in_str(input, "note", 300, false, "Hinweis")?;
    let clean = convert_to_label_spec(&oget(input, "spec"))?;
    let dup = req.db.scalar("SELECT 1 FROM label_layouts WHERE lower(name) = lower(@n) AND id <> @id", &params! {"n" => name.as_str(), "id" => except_id}).await?;
    if !dup.is_null() {
        stop_api!(409, format!("Ein Layout mit dem Namen „{name}“ gibt es schon."));
    }
    Ok(LayoutInput { name, note: null_if_empty(&note), spec_json: clean.to_string() })
}

/// POST /api/admin/label-layouts  { name, note, spec, isDefault }
pub async fn invoke_api_label_layout_create(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body().await?;
    let by = req.sam();
    let want_default = get_in_bool(&input, "isDefault");
    let v = read_label_layout_input(req, &input, 0).await?;
    let r = tx!(req.db, {
        let n = req.db.scalar_i64("SELECT count(*) FROM label_layouts", &params! {}).await?;
        if n >= LABEL_MAX_LAYOUTS {
            stop_api!(409, format!("Es sind höchstens {LABEL_MAX_LAYOUTS} Layouts möglich."));
        }
        let make_default = want_default || n == 0;
        if make_default {
            req.db.exec("UPDATE label_layouts SET is_default = false WHERE is_default", &params! {}).await?;
        }
        let id = req
            .db
            .scalar_i64(
                "
INSERT INTO label_layouts (name, note, is_default, spec, created_by, updated_by)
VALUES (@n, @note::text, @d, @s::jsonb, @by, @by)
RETURNING id
",
                &params! {"n" => v.name.as_str(), "note" => v.note.clone(), "d" => make_default, "s" => v.spec_json.as_str(), "by" => by.as_str()},
            )
            .await?;
        write_audit(req, "label.create", &id.to_string(), Some(json!({ "name": v.name, "isDefault": make_default })), "").await?;
        Ok(json!({ "ok": true, "id": id }))
    });
    Ok(r.into())
}

/// PUT /api/admin/label-layouts/<id>  { name, note, spec }
pub async fn invoke_api_label_layout_update(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let input = req.body().await?;
    let by = req.sam();
    let Some(ex) = req.db.row("SELECT id, name FROM label_layouts WHERE id = @id", &params! {"id" => id}).await? else {
        stop_api!(404, "Layout nicht gefunden.");
    };
    let v = read_label_layout_input(req, &input, id).await?;
    let r = tx!(req.db, {
        req.db
            .exec(
                "UPDATE label_layouts SET name = @n, note = @note::text, spec = @s::jsonb, updated_at = now(), updated_by = @by WHERE id = @id",
                &params! {"n" => v.name.as_str(), "note" => v.note.clone(), "s" => v.spec_json.as_str(), "by" => by.as_str(), "id" => id},
            )
            .await?;
        write_audit(req, "label.update", &id.to_string(), Some(json!({ "name": v.name, "from": ex.s("name") })), "").await?;
        Ok(json!({ "ok": true, "id": id }))
    });
    Ok(r.into())
}

/// POST /api/admin/label-layouts/<id>/default
pub async fn invoke_api_label_layout_default(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let Some(ex) = req.db.row("SELECT id, name FROM label_layouts WHERE id = @id", &params! {"id" => id}).await? else {
        stop_api!(404, "Layout nicht gefunden.");
    };
    let r = tx!(req.db, {
        req.db.exec("UPDATE label_layouts SET is_default = false WHERE is_default AND id <> @id", &params! {"id" => id}).await?;
        req.db.exec("UPDATE label_layouts SET is_default = true WHERE id = @id", &params! {"id" => id}).await?;
        write_audit(req, "label.default", &id.to_string(), Some(json!({ "name": ex.s("name") })), "").await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r.into())
}

/// DELETE /api/admin/label-layouts/<id> – das Standard-Layout und das letzte Layout bleiben
pub async fn invoke_api_label_layout_delete(req: &mut Req) -> ApiResult<Reply> {
    let id = param_long(req, "id")?;
    let Some(ex) = req.db.row("SELECT id, name, is_default FROM label_layouts WHERE id = @id", &params! {"id" => id}).await? else {
        stop_api!(404, "Layout nicht gefunden.");
    };
    if ex.b("isDefault") {
        stop_api!(409, "Das Standard-Layout lässt sich nicht löschen. Bestimmen Sie zuerst ein anderes Layout als Standard.");
    }
    let r = tx!(req.db, {
        req.db.exec("DELETE FROM label_layouts WHERE id = @id AND NOT is_default", &params! {"id" => id}).await?;
        write_audit(req, "label.delete", &id.to_string(), Some(json!({ "name": ex.s("name") })), "").await?;
        Ok(json!({ "ok": true }))
    });
    Ok(r.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_defaults_and_checks() {
        let s = convert_to_label_spec(&json!({ "elements": [{ "type": "text", "text": "{invNo}", "x": "1,5", "w": 20 }] })).unwrap();
        assert_eq!(s["page"]["paper"], json!("A4"));
        assert_eq!(s["label"]["width"].to_string(), "62");
        assert_eq!(s["elements"][0]["x"].to_string(), "1.5");
        let e = convert_to_label_spec(&json!({ "grid": { "cols": 4 } })).unwrap_err();
        assert_eq!(e.to_string(), "Die 4 Spalten brauchen 248 mm Breite (mit Rand und Abstand), das Papier ist aber nur 210 mm breit.");
        let e = convert_to_label_spec(&json!({ "label": { "width": "x" } })).unwrap_err();
        assert_eq!(e.to_string(), "'Breite des Etiketts' muss eine Zahl sein.");
        let e = convert_to_label_spec(&json!({ "elements": [{ "type": "rule", "w": 0.05 }] })).unwrap_err();
        assert_eq!(e.to_string(), "'Element 1: Breite' muss zwischen 0.1 und 300 liegen.");
        assert!(convert_to_label_spec(&json!("x")).is_err());
    }
}
