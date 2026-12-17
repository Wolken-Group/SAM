//! E-Mail-Benachrichtigungen (Mail.ps1): Ereigniskatalog, Einstellungen je Schule, Empfänger, Inhalte, Warteschlange,
//! Versand (SMTP mit optional STARTTLS oder Pickup-Ordner), zeitgesteuerte Ereignisse und API.

use crate::config::{cfg_at, cfg_i, cfg_s, get_config_secret};
use crate::db::{write_audit, Db, P};
use crate::error::{ApiError, ApiResult};
use crate::http::{Reply, Req};
use crate::state::cfg;
use crate::util::*;
use chrono::{Datelike, Local, Timelike, Utc};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

// ---------------------------------------------------------------------------
// Ereigniskatalog
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct MailParamDef {
    pub key: &'static str,
    pub label: &'static str,
    /// "int" oder "choice"
    pub kind: &'static str,
    pub min: i64,
    pub max: i64,
    pub default: &'static str,
    pub options: Vec<(&'static str, &'static str)>,
}

impl MailParamDef {
    fn to_json(&self) -> Value {
        if self.kind == "int" {
            json!({ "key": self.key, "label": self.label, "type": "int", "min": self.min, "max": self.max, "default": self.default.parse::<i64>().unwrap_or(0) })
        } else {
            json!({
                "key": self.key, "label": self.label, "type": "choice", "default": self.default,
                "options": self.options.iter().map(|(v, l)| json!({ "value": v, "label": l })).collect::<Vec<_>>()
            })
        }
    }
}

pub struct MailEventDef {
    pub key: &'static str,
    pub label: &'static str,
    pub person: &'static str,
    pub help: &'static str,
    pub params: Vec<MailParamDef>,
}

fn p_frequency() -> MailParamDef {
    MailParamDef { key: "frequency", label: "Versand", kind: "choice", min: 0, max: 0, default: "weekly", options: vec![("daily", "täglich"), ("weekly", "wöchentlich")] }
}

fn p_weekday() -> MailParamDef {
    MailParamDef {
        key: "weekday",
        label: "Wochentag (bei wöchentlich)",
        kind: "choice",
        min: 0,
        max: 0,
        default: "1",
        options: vec![("1", "Montag"), ("2", "Dienstag"), ("3", "Mittwoch"), ("4", "Donnerstag"), ("5", "Freitag"), ("6", "Samstag"), ("7", "Sonntag")],
    }
}

fn p_int(key: &'static str, label: &'static str, min: i64, max: i64, default: &'static str) -> MailParamDef {
    MailParamDef { key, label, kind: "int", min, max, default, options: vec![] }
}

pub static MAIL_EVENTS: Lazy<Vec<MailEventDef>> = Lazy::new(|| {
    vec![
        MailEventDef { key: "loan.created", label: "Ausleihe bestätigt", person: "Entleiher", help: "Bestätigung an die Person, der ein Medium (oder eine ganze Gruppe) ausgeliehen wird.", params: vec![] },
        MailEventDef {
            key: "loan.due_soon",
            label: "Rückgabe bald fällig",
            person: "Entleiher",
            help: "Erinnerung vor dem Fälligkeitsdatum, einmal je Ausleihe. Mehrere Medien einer Person stehen in einer Mail.",
            params: vec![p_int("days", "Tage vor Fälligkeit", 1, 14, "3")],
        },
        MailEventDef {
            key: "loan.overdue",
            label: "Medium überfällig (Mahnung)",
            person: "Entleiher",
            help: "Mahnung, sobald die Frist abgelaufen ist; auf Wunsch regelmäßig wiederholt, solange das Medium nicht zurück ist.",
            params: vec![p_int("repeatDays", "Wiederholen alle … Tage (0 = nur einmal)", 0, 60, "7")],
        },
        MailEventDef {
            key: "digest.overdue",
            label: "Übersicht überfälliger Medien",
            person: "",
            help: "Sammelmail an die gewählten Empfänger mit allen überfälligen Ausleihen der Schule (nur wenn etwas überfällig ist).",
            params: vec![p_frequency(), p_weekday()],
        },
        MailEventDef { key: "reservation.ready", label: "Vorgemerktes Medium liegt bereit", person: "Vormerkende Person", help: "Nachricht an die Person, die ein Medium vorgemerkt hat, sobald es zurückgegeben wurde.", params: vec![] },
        MailEventDef { key: "booking.created", label: "Reservierung im Kalender bestätigt", person: "Buchende Person", help: "Bestätigung an die Person, die Geräte, Medien oder ein Set im Kalender reserviert.", params: vec![] },
        MailEventDef {
            key: "booking.cancelled",
            label: "Reservierung storniert",
            person: "Buchende Person",
            help: "Hinweis an die Person, deren Reservierung eine andere Person storniert hat oder die entfallen ist (z. B. weil das Medium defekt gemeldet wurde).",
            params: vec![],
        },
        MailEventDef {
            key: "account.orphaned",
            label: "Konto im AD entfallen, Medien noch ausgeliehen",
            person: "",
            help: "Sammelmail an die gewählten Empfänger, wenn Personen nicht mehr im Active Directory vorkommen, aber noch Medien ausgeliehen haben (das Konto wird dann nicht gelöscht).",
            params: vec![p_frequency(), p_weekday()],
        },
    ]
});

pub fn get_mail_event_def(key: &str) -> Option<&'static MailEventDef> {
    MAIL_EVENTS.iter().find(|e| ps_eq(e.key, key))
}

// ---------------------------------------------------------------------------
// Konfiguration
// ---------------------------------------------------------------------------

pub fn get_mail_mode() -> String {
    let c = cfg();
    if cfg_at(&c, "Mail").is_null() {
        return "Off".into();
    }
    cfg_s(&c, "Mail.Mode")
}

fn mode_is(m: &str, v: &str) -> bool {
    ps_eq(m, v)
}

/// Test-MailConfig: prüft die Mail-Konfiguration (Fehlertext bei Fehlern). Wird beim Start aufgerufen.
pub fn test_mail_config(c: &Value) -> Result<(), String> {
    let mode = cfg_s(c, "Mail.Mode");
    if !["off", "smtp", "pickup"].contains(&mode.to_lowercase().as_str()) {
        return Err("Mail.Mode muss 'Off', 'Smtp' oder 'Pickup' sein.".into());
    }
    if mode_is(&mode, "Off") {
        return Ok(());
    }
    if !test_mail_address(&cfg_s(c, "Mail.From")) {
        return Err("Mail.From muss eine gültige Absenderadresse sein (z. B. bibliothek@schule.example).".into());
    }
    if mode_is(&mode, "Smtp") {
        if cfg_s(c, "Mail.Host").is_empty() {
            return Err("Mail.Host (SMTP-Server) ist nicht konfiguriert.".into());
        }
        let port = cfg_i(c, "Mail.Port");
        if !(1..=65535).contains(&port) {
            return Err("Mail.Port muss zwischen 1 und 65535 liegen.".into());
        }
        let sec = cfg_s(c, "Mail.Security").to_lowercase();
        if sec != "none" && sec != "starttls" {
            return Err("Mail.Security muss 'None' oder 'StartTls' sein (Port 465 mit sofortiger TLS-Verbindung wird nicht unterstützt; bitte Port 587 mit StartTls verwenden).".into());
        }
    } else if cfg_s(c, "Mail.PickupDirectory").is_empty() {
        return Err("Mail.PickupDirectory ist nicht konfiguriert (Ordner für die .eml-Dateien).".into());
    }
    let h = cfg_i(c, "Mail.DailyRunHour");
    if !(0..=23).contains(&h) {
        return Err("Mail.DailyRunHour muss zwischen 0 und 23 liegen.".into());
    }
    let a = cfg_i(c, "Mail.MaxAttempts");
    if !(1..=20).contains(&a) {
        return Err("Mail.MaxAttempts muss zwischen 1 und 20 liegen.".into());
    }
    let b = cfg_i(c, "Mail.BatchSize");
    if !(1..=500).contains(&b) {
        return Err("Mail.BatchSize muss zwischen 1 und 500 liegen.".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Adressen
// ---------------------------------------------------------------------------

const MAIL_ADDR_RX: &str = r"^[A-Za-z0-9!#$%&*+/=?^_`{|}~.-]+@[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?)*\.[A-Za-z]{2,}$";

/// Test-MailAddress
pub fn test_mail_address(address: &str) -> bool {
    let a = net_trim(address);
    let len = len_utf16(a);
    if !(6..=254).contains(&len) {
        return false;
    }
    if a.contains('\r') || a.contains('\n') {
        return false;
    }
    let at = match a.rfind('@') {
        Some(i) => len_utf16(&a[..i]),
        None => return false,
    };
    if !(1..=64).contains(&at) {
        return false;
    }
    rx(MAIL_ADDR_RX).is_match(a)
}

/// Remove-LineBreaks: Schutz vor Header-Einschleusung
pub fn remove_line_breaks(text: &str) -> String {
    net_trim(&rx(r"[\r\n\t]+").replace_all(text, " ")).to_string()
}

// ---------------------------------------------------------------------------
// Einstellungen je Schule
// ---------------------------------------------------------------------------

/// ConvertFrom-JsonText
pub fn convert_from_json_text(v: &Value, default: Value) -> Value {
    match v {
        Value::Null => default,
        Value::Object(_) | Value::Array(_) => v.clone(),
        _ => {
            let t = ps_str(v);
            if net_trim(&t).is_empty() {
                return default;
            }
            serde_json::from_str::<Value>(&t).unwrap_or(default)
        }
    }
}

/// Read-MailParams: Parameter eines Ereignisses prüfen und mit Standardwerten auffüllen
pub fn read_mail_params(def: &MailEventDef, input: &Value) -> ApiResult<Obj> {
    let mut out = Obj::new();
    for p in &def.params {
        let mut raw = match input {
            Value::Object(m) => m.in_get(p.key).unwrap_or(Value::Null),
            _ => Value::Null,
        };
        if raw.is_null() || ps_str(&raw).is_empty() {
            raw = Value::String(p.default.to_string());
        }
        if p.kind == "int" {
            match try_parse_int(&ps_str(&raw)) {
                Some(n) if (n as i64) >= p.min && (n as i64) <= p.max => {
                    out.insert(p.key.into(), json!(n));
                }
                _ => stop_api!(400, format!("'{}' muss eine Zahl zwischen {} und {} sein.", p.label, p.min, p.max)),
            }
        } else {
            let s = ps_str(&raw);
            if !p.options.iter().any(|(v, _)| ps_eq(v, &s)) {
                stop_api!(400, format!("Ungültiger Wert für '{}'.", p.label));
            }
            out.insert(p.key.into(), json!(s));
        }
    }
    Ok(out)
}

pub struct MailSetting {
    pub event: String,
    pub enabled: bool,
    pub notify_person: bool,
    pub recipients: Vec<Value>,
    pub params: Obj,
    pub def: &'static MailEventDef,
}

/// Get-MailSetting: ohne Eintrag aus, mit Standardparametern
pub async fn get_mail_setting(db: &mut Db, tenant: &str, event: &str) -> ApiResult<Option<MailSetting>> {
    let Some(def) = get_mail_event_def(event) else { return Ok(None) };
    let row = db
        .row(
            "SELECT enabled, notify_person, recipients::text AS recipients, params::text AS params FROM mail_settings WHERE tenant_id = @t AND event = @e",
            &params! { "t" => tenant, "e" => event },
        )
        .await?;
    let mut params: Option<Obj> = None;
    let mut recips: Vec<Value> = vec![];
    let mut enabled = false;
    let mut notify = true;
    if let Some(r) = &row {
        enabled = r.b("enabled");
        notify = r.b("notifyPerson");
        recips = as_list(&convert_from_json_text(&r.v("recipients"), json!([])));
        let stored = convert_from_json_text(&r.v("params"), json!({}));
        params = read_mail_params(def, &stored).ok();
    }
    let params = match params {
        Some(p) => p,
        None => read_mail_params(def, &json!({}))?,
    };
    if def.person.is_empty() {
        notify = false;
    }
    Ok(Some(MailSetting { event: event.to_string(), enabled, notify_person: notify, recipients: recips, params, def }))
}

// ---------------------------------------------------------------------------
// Empfänger
// ---------------------------------------------------------------------------

/// Wirksame Adresse einer Person: eigene Zuordnung vor der Adresse aus dem AD
pub const SQL_USER_MAIL: &str = "coalesce(nullif(btrim(u.mail_override), ''), nullif(btrim(u.mail), ''))";

#[derive(Debug, Clone)]
pub struct Recipient {
    pub addr: String,
    pub name: String,
    pub sam: String,
}

#[derive(Default)]
struct RecipState {
    list: Vec<Recipient>,
    seen: HashSet<String>,
}

fn add_mail_recipient(st: &mut RecipState, addr: &str, name: &str, sam: &str) -> bool {
    if !test_mail_address(addr) {
        return false;
    }
    let k = net_trim(addr).to_lowercase();
    if !st.seen.insert(k) {
        return true;
    }
    st.list.push(Recipient { addr: net_trim(addr).to_string(), name: remove_line_breaks(name), sam: sam.to_string() });
    true
}

/// Resolve-MailRecipients: (Liste, betroffene Person ohne Adresse)
pub async fn resolve_mail_recipients(db: &mut Db, tenant: &str, setting: &MailSetting, person_sam: &str) -> ApiResult<(Vec<Recipient>, bool)> {
    let mut st = RecipState::default();
    let mut person_no_address = false;
    let mut sams: Vec<String> = vec![];
    if setting.notify_person && !person_sam.is_empty() {
        sams.push(person_sam.to_string());
    }
    let mut extra: Vec<String> = vec![];
    let mut groups: Vec<i64> = vec![];
    let mut addresses: Vec<String> = vec![];
    for r in &setting.recipients {
        let Value::Object(m) = r else { continue };
        let t = ps_str(&oget(m, "type"));
        let k = ps_str(&oget(m, "key"));
        match t.to_lowercase().as_str() {
            "user" => {
                if !k.is_empty() {
                    extra.push(k.to_lowercase());
                }
            }
            "group" => {
                if let Some(g) = parse_net_int(&k) {
                    groups.push(g);
                }
            }
            "address" => addresses.push(k),
            _ => {}
        }
    }
    let all: Vec<String> = sams.iter().chain(extra.iter()).cloned().collect();
    if !all.is_empty() {
        let rows = db
            .rows(
                &format!("SELECT u.sam, u.display_name, {SQL_USER_MAIL} AS addr, u.mail_optout, u.enabled FROM users u WHERE u.tenant_id = @t AND u.sam = ANY(@sams)"),
                &params! { "t" => tenant, "sams" => P::TextArr(all) },
            )
            .await?;
        let mut by_sam: HashMap<String, Obj> = HashMap::new();
        for u in rows {
            by_sam.insert(u.s("sam").to_lowercase(), u);
        }
        for s in &sams {
            let Some(u) = by_sam.get(&s.to_lowercase()) else { continue };
            if !u.b("enabled") || u.b("mailOptout") {
                continue;
            }
            if !add_mail_recipient(&mut st, &u.s("addr"), &u.s("displayName"), s) {
                person_no_address = true;
            }
        }
        for s in &extra {
            let Some(u) = by_sam.get(&s.to_lowercase()) else { continue };
            if !u.b("enabled") || u.b("mailOptout") {
                continue;
            }
            add_mail_recipient(&mut st, &u.s("addr"), &u.s("displayName"), s);
        }
    }
    if !groups.is_empty() {
        let rows = db
            .rows(
                &format!(
                    "
SELECT DISTINCT u.sam, u.display_name, {SQL_USER_MAIL} AS addr
FROM perm_group_members m JOIN perm_groups g ON g.id = m.group_id JOIN users u ON u.sam = m.sam
WHERE g.tenant_id = @t AND g.id = ANY(@gids) AND u.enabled AND NOT u.mail_optout
"
                ),
                &params! { "t" => tenant, "gids" => P::I64Arr(groups) },
            )
            .await?;
        for u in rows {
            add_mail_recipient(&mut st, &u.s("addr"), &u.s("displayName"), &u.s("sam"));
        }
    }
    for a in &addresses {
        add_mail_recipient(&mut st, a, "", "");
    }
    Ok((st.list, person_no_address))
}

// ---------------------------------------------------------------------------
// Inhalte
// ---------------------------------------------------------------------------

fn format_mail_lines(items: &[Value], line: impl Fn(&Value) -> String, max: usize) -> String {
    let mut sb = String::new();
    let mut n = 0;
    for i in items {
        if n >= max {
            break;
        }
        sb.push_str("  - ");
        sb.push_str(&line(i));
        sb.push('\n');
        n += 1;
    }
    let rest = items.len() - n;
    if rest > 0 {
        sb.push_str(&format!("  … und {rest} weitere\n"));
    }
    sb.trim_end().to_string()
}

/// Format-MailDate: 'yyyy-MM-dd' -> 'TT.MM.JJJJ'
pub fn format_mail_date(v: &str) -> String {
    match chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d") {
        Ok(d) if rx(r"^\d{4}-\d{2}-\d{2}$").is_match(v) => d.format("%d.%m.%Y").to_string(),
        _ => v.to_string(),
    }
}

fn f(i: &Value, k: &str) -> String {
    ps_str(&i.in_get(k).unwrap_or(Value::Null))
}

/// New-MailContent: (Betreff, Text)
pub fn new_mail_content(event: &str, tenant: &Obj, data: &Value, to_name: &str, is_person: bool) -> Result<(String, String), String> {
    let school = tenant.s("shortName");
    let tname = tenant.s("name");
    let items = as_list(&data.in_get("items").unwrap_or(Value::Null));
    let mut who = remove_line_breaks(&f(data, "borrower"));
    if who.is_empty() {
        who = "einer Person".into();
    }
    let (subject, intro, mut lines, mut outro);
    outro = String::new();
    match event {
        "loan.created" => {
            subject = "Ausleihe bestätigt".to_string();
            intro = if is_person { "folgende Medien wurden für Sie ausgeliehen:".to_string() } else { format!("folgende Medien wurden an {who} ausgeliehen:") };
            lines = format_mail_lines(&items, |i| format!("{} ({}), Rückgabe bis {}", f(i, "title"), f(i, "inv"), f(i, "due")), 60);
            if is_person {
                outro = "Bitte geben Sie die Medien pünktlich zurück.".into();
            }
        }
        "loan.due_soon" => {
            subject = "Rückgabe bald fällig".into();
            intro = if is_person { "bitte denken Sie an die Rückgabe folgender Medien:".to_string() } else { format!("bei {who} ist die Rückgabe folgender Medien bald fällig:") };
            lines = format_mail_lines(&items, |i| format!("{} ({}), fällig am {}", f(i, "title"), f(i, "inv"), f(i, "due")), 60);
            if is_person {
                outro = "Brauchen Sie mehr Zeit? Fragen Sie in der Bibliothek nach einer Verlängerung.".into();
            }
        }
        "loan.overdue" => {
            subject = "Rückgabe überfällig".into();
            intro = if is_person { "die Leihfrist folgender Medien ist abgelaufen:".to_string() } else { format!("bei {who} ist die Leihfrist folgender Medien abgelaufen:") };
            lines = format_mail_lines(&items, |i| format!("{} ({}), fällig war der {} ({} Tage überfällig)", f(i, "title"), f(i, "inv"), f(i, "due"), f(i, "daysOver")), 60);
            if is_person {
                outro = "Bitte geben Sie die Medien so bald wie möglich zurück.".into();
            }
        }
        "reservation.ready" => {
            subject = "Vorgemerktes Medium liegt bereit".into();
            intro = if is_person {
                "das von Ihnen vorgemerkte Medium wurde zurückgegeben und liegt für Sie bereit:".to_string()
            } else {
                format!("das von {who} vorgemerkte Medium wurde zurückgegeben und liegt bereit:")
            };
            lines = format_mail_lines(&items, |i| format!("{} ({})", f(i, "title"), f(i, "inv")), 60);
            if is_person {
                outro = "Bitte holen Sie es in der Bibliothek ab.".into();
            }
        }
        "booking.created" => {
            subject = "Reservierung bestätigt".into();
            intro = if is_person { "Ihre Reservierung im Kalender wurde angelegt:".to_string() } else { format!("{who} hat im Kalender reserviert:") };
            lines = format_mail_lines(&items, |i| format!("{} ({}): {}", f(i, "title"), f(i, "inv"), f(i, "when")), 60);
            if ps_bool(&data.in_get("setName").unwrap_or(Value::Null)) {
                lines.push_str(&format!("\n\nSet: {}", remove_line_breaks(&f(data, "setName"))));
            }
            if ps_bool(&data.in_get("purpose").unwrap_or(Value::Null)) {
                lines.push_str(&format!("\n\nZweck: {}", remove_line_breaks(&f(data, "purpose"))));
            }
        }
        "booking.cancelled" => {
            subject = "Reservierung storniert".into();
            intro = if is_person { "folgende Reservierung wurde storniert:".to_string() } else { format!("die Reservierung von {who} wurde storniert:") };
            lines = format_mail_lines(&items, |i| format!("{} ({}): {}", f(i, "title"), f(i, "inv"), f(i, "when")), 60);
            let mut why = String::new();
            if ps_bool(&data.in_get("by").unwrap_or(Value::Null)) {
                why.push_str(&format!("Storniert von: {}", remove_line_breaks(&f(data, "by"))));
            }
            if ps_bool(&data.in_get("reason").unwrap_or(Value::Null)) {
                if !why.is_empty() {
                    why.push('\n');
                }
                why.push_str(&format!("Grund: {}", remove_line_breaks(&f(data, "reason"))));
            }
            if !why.is_empty() {
                lines.push_str(&format!("\n\n{why}"));
            }
        }
        "digest.overdue" => {
            subject = format!("Überfällige Medien ({})", f(data, "total"));
            intro = format!("in der Schule '{tname}' sind {} Medien überfällig:", f(data, "total"));
            lines = format_mail_lines(&items, |i| format!("{}: {} ({}), fällig war der {} ({} Tage)", f(i, "borrower"), f(i, "title"), f(i, "inv"), f(i, "due"), f(i, "daysOver")), 100);
        }
        "account.orphaned" => {
            subject = "Konten nicht mehr im AD, Medien noch ausgeliehen".into();
            intro = format!(
                "in der Schule '{tname}' kommen {} Personen nicht mehr im Active Directory vor, haben aber noch Medien ausgeliehen. Die Konten bleiben bestehen, bis alle Medien zurückgegeben sind:",
                f(data, "total")
            );
            lines = format_mail_lines(&items, |i| format!("{} ({}), seit {}, {} Medien", f(i, "name"), f(i, "sam"), f(i, "since"), f(i, "loans")), 100);
            outro = "Nach der Rückgabe wird das Konto beim nächsten Abgleich mit dem AD automatisch gelöscht.".into();
        }
        _ => return Err(format!("Unbekanntes Ereignis '{event}'.")),
    }
    let mut greet = "Guten Tag".to_string();
    if !to_name.is_empty() {
        greet.push(' ');
        greet.push_str(&remove_line_breaks(to_name));
    }
    let base_url = cfg_s(&cfg(), "Mail.BaseUrl");
    let mut sb = String::new();
    sb.push_str(&format!("{greet},\n\n"));
    sb.push_str(&format!("{intro}\n\n"));
    sb.push_str(&format!("{lines}\n"));
    if !outro.is_empty() {
        sb.push_str(&format!("\n{outro}\n"));
    }
    sb.push_str(&format!("\n--\n{tname} · S.A.M. (Schul-Ausleih- und Medienverwaltung)\n"));
    if !base_url.is_empty() {
        sb.push_str(&format!("{base_url}\n"));
    }
    sb.push_str("Diese Nachricht wurde automatisch erzeugt. Bitte antworten Sie nicht darauf.\n");
    Ok((remove_line_breaks(&format!("[{school}] {subject}")), sb.replace('\n', "\r\n")))
}

// ---------------------------------------------------------------------------
// Einreihen
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Clone)]
pub struct PublishResult {
    pub queued: i64,
    pub person_no_address: bool,
    pub enabled: bool,
}

/// Publish-MailEvent: löst nie einen Fehler aus
pub async fn publish_mail_event(db: &mut Db, tenant: &str, event: &str, person_sam: &str, data: &Value, dedupe_key: &str) -> PublishResult {
    let mut res = PublishResult::default();
    let r: Result<(), String> = async {
        if mode_is(&get_mail_mode(), "Off") || tenant.is_empty() {
            return Ok(());
        }
        let set = get_mail_setting(db, tenant, event).await.map_err(|e| e.to_string())?;
        let Some(set) = set else { return Ok(()) };
        if !set.enabled {
            return Ok(());
        }
        res.enabled = true;
        let (list, pna) = resolve_mail_recipients(db, tenant, &set, person_sam).await.map_err(|e| e.to_string())?;
        res.person_no_address = pna;
        if list.is_empty() {
            return Ok(());
        }
        let ten = db.row("SELECT name, short_name FROM tenants WHERE id = @t", &params! { "t" => tenant }).await.map_err(|e| e.to_string())?;
        let Some(ten) = ten else { return Ok(()) };
        for r in list {
            let is_person = !person_sam.is_empty() && ps_eq(&r.sam, person_sam);
            let (subject, body) = new_mail_content(event, &ten, data, &r.name, is_person)?;
            let key = if dedupe_key.is_empty() { None } else { Some(format!("{dedupe_key}|{}", r.addr.to_lowercase())) };
            let n = db
                .exec(
                    "
INSERT INTO mail_outbox (tenant_id, event, to_addr, to_name, to_sam, subject, body, dedupe_key)
VALUES (@t, @e, @addr, @name::text, @sam::text, @subject, @body, @key::text)
ON CONFLICT DO NOTHING
",
                    &params! {
                        "t" => tenant, "e" => event, "addr" => r.addr.as_str(), "name" => null_if_empty(&r.name), "sam" => null_if_empty(&r.sam),
                        "subject" => subject, "body" => body, "key" => key
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
            res.queued += n as i64;
        }
        Ok(())
    }
    .await;
    if let Err(e) = r {
        log_error!("Mail-Ereignis '{event}' konnte nicht eingereiht werden: {e}");
    }
    res
}

/// Add-MailAfterCommit: Ereignis erst nach erfolgreichem Abschluss der Anfrage veröffentlichen
pub fn add_mail_after_commit(req: &mut Req, tenant: &str, event: &str, person_sam: &str, data: Value) {
    if mode_is(&get_mail_mode(), "Off") {
        return;
    }
    req.mail_queue.push(json!({ "tenant": tenant, "event": event, "sam": person_sam, "data": data }));
}

/// Publish-QueuedMails
pub async fn publish_queued_mails(req: &mut Req) -> ApiResult<()> {
    let q = std::mem::take(&mut req.mail_queue);
    for m in q {
        publish_mail_event(&mut req.db, &ps_str(&m["tenant"]), &ps_str(&m["event"]), &ps_str(&m["sam"]), &m["data"], "").await;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Versand
// ---------------------------------------------------------------------------

/// Fehler beim Versand: Text und ob dauerhaft (keine Wiederholung)
#[derive(Debug)]
pub struct SendError {
    pub message: String,
    pub permanent: bool,
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

pub enum MailClient {
    Smtp(lettre::AsyncSmtpTransport<lettre::Tokio1Executor>),
    Pickup(std::path::PathBuf),
}

/// New-BibMailClient
pub fn new_bib_mail_client() -> Result<MailClient, String> {
    use lettre::transport::smtp::authentication::Credentials;
    use lettre::transport::smtp::client::{Tls, TlsParameters};
    let c = cfg();
    let timeout = std::time::Duration::from_secs(cfg_i(&c, "Mail.TimeoutSeconds").max(1) as u64);
    if mode_is(&cfg_s(&c, "Mail.Mode"), "Pickup") {
        let mut dir = std::path::PathBuf::from(cfg_s(&c, "Mail.PickupDirectory"));
        if !dir.is_absolute() {
            dir = crate::state::st().root.join(dir);
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("Der Ordner '{}' konnte nicht angelegt werden: {e}", dir.display()))?;
        return Ok(MailClient::Pickup(dir));
    }
    let host = cfg_s(&c, "Mail.Host");
    let mut b = lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::builder_dangerous(host.as_str()).port(cfg_i(&c, "Mail.Port") as u16).timeout(Some(timeout));
    if ps_eq(&cfg_s(&c, "Mail.Security"), "StartTls") {
        let tp = TlsParameters::new(host.clone()).map_err(|e| e.to_string())?;
        b = b.tls(Tls::Required(tp));
    } else {
        b = b.tls(Tls::None);
    }
    let user = cfg_s(&c, "Mail.User");
    if !user.is_empty() {
        let pw = get_config_secret("Mail.PasswordEnv", &cfg_at(&c, "Mail"), "PasswordEnv", "Password");
        b = b.credentials(Credentials::new(user, pw));
    }
    Ok(MailClient::Smtp(b.build()))
}

/// New-BibMailMessage
pub fn new_bib_mail_message(to: &str, to_name: &str, subject: &str, body: &str) -> Result<lettre::Message, SendError> {
    use lettre::message::{header::ContentType, Mailbox};
    let c = cfg();
    let perm = |e: String| SendError { message: e, permanent: true };
    let from_addr = cfg_s(&c, "Mail.From").parse().map_err(|e: lettre::address::AddressError| perm(format!("Die Absenderadresse ist ungültig: {e}")))?;
    let from_name = remove_line_breaks(&cfg_s(&c, "Mail.FromName"));
    let mut mb = lettre::Message::builder().from(Mailbox::new(if from_name.is_empty() { None } else { Some(from_name) }, from_addr));
    let reply = cfg_s(&c, "Mail.ReplyTo");
    if !reply.is_empty() {
        let ra = reply.parse().map_err(|e: lettre::address::AddressError| perm(format!("Die Antwortadresse ist ungültig: {e}")))?;
        mb = mb.reply_to(Mailbox::new(None, ra));
    }
    let to_addr = net_trim(to).parse().map_err(|e: lettre::address::AddressError| perm(format!("Die Empfängeradresse ist ungültig: {e}")))?;
    let tn = remove_line_breaks(to_name);
    mb = mb.to(Mailbox::new(if tn.is_empty() { None } else { Some(tn) }, to_addr));
    mb = mb.subject(remove_line_breaks(subject));
    mb = mb.header(AutoSubmitted).header(AutoResponseSuppress);
    mb.header(ContentType::TEXT_PLAIN).body(body.to_string()).map_err(|e| perm(e.to_string()))
}

#[derive(Clone)]
struct AutoSubmitted;
impl lettre::message::header::Header for AutoSubmitted {
    fn name() -> lettre::message::header::HeaderName {
        lettre::message::header::HeaderName::new_from_ascii_str("Auto-Submitted")
    }
    fn parse(_s: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(AutoSubmitted)
    }
    fn display(&self) -> lettre::message::header::HeaderValue {
        lettre::message::header::HeaderValue::new(Self::name(), "auto-generated".into())
    }
}

#[derive(Clone)]
struct AutoResponseSuppress;
impl lettre::message::header::Header for AutoResponseSuppress {
    fn name() -> lettre::message::header::HeaderName {
        lettre::message::header::HeaderName::new_from_ascii_str("X-Auto-Response-Suppress")
    }
    fn parse(_s: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(AutoResponseSuppress)
    }
    fn display(&self) -> lettre::message::header::HeaderValue {
        lettre::message::header::HeaderValue::new(Self::name(), "All".into())
    }
}

/// Mail verschicken (SMTP oder Pickup-Ordner)
pub async fn send_mail(client: &MailClient, msg: lettre::Message) -> Result<(), SendError> {
    use lettre::AsyncTransport;
    match client {
        MailClient::Pickup(dir) => {
            let path = dir.join(format!("{}.eml", uuid::Uuid::new_v4()));
            tokio::fs::write(&path, msg.formatted()).await.map_err(|e| SendError { message: format!("Fehler beim Senden der E-Mail. | {e}"), permanent: false })
        }
        MailClient::Smtp(t) => match t.send(msg).await {
            Ok(_) => Ok(()),
            Err(e) => {
                let code = e.status().map(|c| c.to_string().parse::<u16>().unwrap_or(0)).unwrap_or(0);
                let permanent = e.is_permanent() && [500, 501, 502, 503, 550, 551, 552, 553, 554].contains(&code);
                let mut text = "Fehler beim Senden der E-Mail.".to_string();
                text.push_str(&format!(" | {e}"));
                Err(SendError { message: text, permanent })
            }
        },
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct BatchStat {
    pub sent: i64,
    pub failed: i64,
    pub retry: i64,
}

fn cut500(s: &str) -> String {
    truncate_utf16(s, 500).to_string()
}

/// Send-MailBatch: verschickt bis zu BatchSize fällige Mails der Warteschlange
pub async fn send_mail_batch(db: &mut Db) -> ApiResult<BatchStat> {
    let c = cfg();
    let mut stat = BatchStat::default();
    db.exec("UPDATE mail_outbox SET status = 'pending', next_attempt = now() WHERE status = 'sending' AND locked_at < now() - interval '10 minutes'", &params! {}).await?;
    let rows = db
        .rows(
            "
UPDATE mail_outbox SET status = 'sending', locked_at = now(), attempts = attempts + 1
WHERE id IN (SELECT id FROM mail_outbox WHERE status = 'pending' AND next_attempt <= now() ORDER BY next_attempt, id LIMIT @n FOR UPDATE SKIP LOCKED)
RETURNING id, to_addr, to_name, subject, body, attempts
",
            &params! { "n" => cfg_i(&c, "Mail.BatchSize") as i32 },
        )
        .await?;
    if rows.is_empty() {
        return Ok(stat);
    }
    let client = match new_bib_mail_client() {
        Ok(cl) => cl,
        Err(why) => {
            let ids: Vec<i64> = rows.iter().map(|r| r.i("id")).collect();
            db.exec(
                "UPDATE mail_outbox SET status = 'pending', locked_at = NULL, attempts = GREATEST(attempts - 1, 0), next_attempt = now() + interval '5 minutes', last_error = @e WHERE id = ANY(@ids)",
                &params! { "ids" => P::I64Arr(ids), "e" => cut500(&why) },
            )
            .await?;
            return Err(ApiError::msg(why));
        }
    };
    let max_attempts = cfg_i(&c, "Mail.MaxAttempts");
    for r in rows {
        let id = r.i("id");
        let res = match new_bib_mail_message(&r.s("toAddr"), &r.s("toName"), &r.s("subject"), &r.s("body")) {
            Ok(msg) => send_mail(&client, msg).await,
            Err(e) => Err(e),
        };
        match res {
            Ok(()) => {
                db.exec("UPDATE mail_outbox SET status = 'sent', sent_at = now(), last_error = NULL, locked_at = NULL WHERE id = @id", &params! { "id" => id }).await?;
                stat.sent += 1;
            }
            Err(e) => {
                let text = cut500(&e.message);
                let attempts = r.i("attempts");
                if e.permanent || attempts >= max_attempts {
                    db.exec("UPDATE mail_outbox SET status = 'failed', last_error = @e, locked_at = NULL WHERE id = @id", &params! { "id" => id, "e" => text.as_str() }).await?;
                    stat.failed += 1;
                } else {
                    let delays = [5, 30, 120, 360, 720, 1440];
                    let mins = delays[((attempts - 1).max(0) as usize).min(delays.len() - 1)];
                    db.exec(
                        "UPDATE mail_outbox SET status = 'pending', last_error = @e, locked_at = NULL, next_attempt = now() + make_interval(mins => @m) WHERE id = @id",
                        &params! { "id" => id, "e" => text.as_str(), "m" => mins },
                    )
                    .await?;
                    stat.retry += 1;
                }
                log_warn!("Mail an Eintrag {id} nicht zugestellt (Versuch {attempts}): {text}");
            }
        }
    }
    Ok(stat)
}

/// Clear-MailOutbox
pub async fn clear_mail_outbox(db: &mut Db) -> ApiResult<i64> {
    let keep = cfg_i(&cfg(), "Mail.KeepDays");
    if keep < 1 {
        return Ok(0);
    }
    Ok(db
        .exec("DELETE FROM mail_outbox WHERE status IN ('sent', 'failed', 'cancelled') AND created_at < now() - make_interval(days => @d)", &params! { "d" => keep as i32 })
        .await? as i64)
}

// ---------------------------------------------------------------------------
// Zeitgesteuerte Ereignisse
// ---------------------------------------------------------------------------

pub fn test_mail_digest_due(params: &Obj) -> bool {
    if ps_eq(&ps_str(&oget(params, "frequency")), "daily") {
        return true;
    }
    let dow = Local::now().weekday().number_from_monday() as i64;
    dow == ps_long0(&oget(params, "weekday"))
}

pub async fn invoke_mail_scheduler_tenant(db: &mut Db, tenant: &str) -> ApiResult<i64> {
    let mut made = 0i64;

    // Rückgabe bald fällig
    if let Some(set) = get_mail_setting(db, tenant, "loan.due_soon").await? {
        if set.enabled {
            let days = ps_long0(&oget(&set.params, "days")) as i32;
            let persons = db
                .rows(
                    "
SELECT DISTINCT l.borrower_sam AS sam FROM loans l
WHERE l.tenant_id = @t AND l.return_date IS NULL AND l.borrower_sam IS NOT NULL AND l.due_notified_on IS NULL
  AND l.due_date >= current_date AND l.due_date <= current_date + @d
",
                    &params! { "t" => tenant, "d" => days },
                )
                .await?;
            for p in persons {
                let loans = db
                    .rows(
                        "
SELECT l.id, l.inv_no, i.title, l.borrower_label AS borrower, to_char(l.due_date, 'DD.MM.YYYY') AS due
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no
WHERE l.tenant_id = @t AND l.borrower_sam = @s AND l.return_date IS NULL AND l.due_notified_on IS NULL AND l.due_date >= current_date AND l.due_date <= current_date + @d
ORDER BY l.due_date, i.title
",
                        &params! { "t" => tenant, "s" => p.s("sam"), "d" => days },
                    )
                    .await?;
                if loans.is_empty() {
                    continue;
                }
                let items: Vec<Value> = loans.iter().map(|l| json!({ "title": l.s("title"), "inv": l.s("invNo"), "due": l.s("due") })).collect();
                let r = publish_mail_event(db, tenant, "loan.due_soon", &p.s("sam"), &json!({ "borrower": loans[0].s("borrower"), "items": items }), "").await;
                if r.queued > 0 {
                    let ids: Vec<i64> = loans.iter().map(|l| l.i("id")).collect();
                    db.exec("UPDATE loans SET due_notified_on = current_date WHERE id = ANY(@ids)", &params! { "ids" => P::I64Arr(ids) }).await?;
                    made += r.queued;
                }
            }
        }
    }

    // überfällig
    if let Some(set) = get_mail_setting(db, tenant, "loan.overdue").await? {
        if set.enabled {
            let rep = ps_long0(&oget(&set.params, "repeatDays")) as i32;
            let persons = db
                .rows(
                    "
SELECT DISTINCT l.borrower_sam AS sam FROM loans l
WHERE l.tenant_id = @t AND l.return_date IS NULL AND l.borrower_sam IS NOT NULL AND l.due_date < current_date
  AND (l.overdue_notified_on IS NULL OR (@rep > 0 AND l.overdue_notified_on <= current_date - @rep))
",
                    &params! { "t" => tenant, "rep" => rep },
                )
                .await?;
            for p in persons {
                let loans = db
                    .rows(
                        "
SELECT l.id, l.inv_no, i.title, l.borrower_label AS borrower, to_char(l.due_date, 'DD.MM.YYYY') AS due, (current_date - l.due_date) AS days_over
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no
WHERE l.tenant_id = @t AND l.borrower_sam = @s AND l.return_date IS NULL AND l.due_date < current_date
ORDER BY l.due_date, i.title
",
                        &params! { "t" => tenant, "s" => p.s("sam") },
                    )
                    .await?;
                if loans.is_empty() {
                    continue;
                }
                let items: Vec<Value> = loans.iter().map(|l| json!({ "title": l.s("title"), "inv": l.s("invNo"), "due": l.s("due"), "daysOver": l.i("daysOver") })).collect();
                let r = publish_mail_event(db, tenant, "loan.overdue", &p.s("sam"), &json!({ "borrower": loans[0].s("borrower"), "items": items }), "").await;
                if r.queued > 0 {
                    let ids: Vec<i64> = loans.iter().map(|l| l.i("id")).collect();
                    db.exec("UPDATE loans SET overdue_notified_on = current_date WHERE id = ANY(@ids)", &params! { "ids" => P::I64Arr(ids) }).await?;
                    made += r.queued;
                }
            }
        }
    }

    // Übersicht überfälliger Medien
    if let Some(set) = get_mail_setting(db, tenant, "digest.overdue").await? {
        if set.enabled && test_mail_digest_due(&set.params) {
            let rows = db
                .rows(
                    "
SELECT l.borrower_label AS borrower, l.inv_no, i.title, to_char(l.due_date, 'DD.MM.YYYY') AS due, (current_date - l.due_date) AS days_over
FROM loans l JOIN item_full i ON i.inv_no = l.inv_no
WHERE l.tenant_id = @t AND l.return_date IS NULL AND l.due_date < current_date
ORDER BY l.due_date, l.borrower_label LIMIT 500
",
                    &params! { "t" => tenant },
                )
                .await?;
            if !rows.is_empty() {
                let total = db.scalar_i64("SELECT count(*) FROM loans WHERE tenant_id = @t AND return_date IS NULL AND due_date < current_date", &params! { "t" => tenant }).await?;
                let items: Vec<Value> = rows
                    .iter()
                    .map(|l| json!({ "borrower": l.s("borrower"), "title": l.s("title"), "inv": l.s("invNo"), "due": l.s("due"), "daysOver": l.i("daysOver") }))
                    .collect();
                let key = format!("digest.overdue:{}", Local::now().format("%Y-%m-%d"));
                made += publish_mail_event(db, tenant, "digest.overdue", "", &json!({ "items": items, "total": total }), &key).await.queued;
            }
        }
    }

    // Konten, die im AD fehlen, aber noch Medien haben
    if let Some(set) = get_mail_setting(db, tenant, "account.orphaned").await? {
        if set.enabled && test_mail_digest_due(&set.params) {
            let rows = crate::domain::users::get_orphaned_accounts(db, tenant).await?;
            if !rows.is_empty() {
                let items: Vec<Value> = rows
                    .iter()
                    .map(|r| json!({ "name": r.s("displayName"), "sam": r.s("sam"), "since": r.s("since"), "loans": r.i("openLoans") }))
                    .collect();
                let key = format!("account.orphaned:{}", Local::now().format("%Y-%m-%d"));
                made += publish_mail_event(db, tenant, "account.orphaned", "", &json!({ "items": items, "total": rows.len() }), &key).await.queued;
            }
        }
    }
    Ok(made)
}

pub async fn invoke_mail_scheduler(db: &mut Db) -> ApiResult<i64> {
    if (Local::now().hour() as i64) < cfg_i(&cfg(), "Mail.DailyRunHour") {
        return Ok(0);
    }
    let mut made = 0;
    let tenants = db.rows("SELECT DISTINCT s.tenant_id FROM mail_settings s JOIN tenants t ON t.id = s.tenant_id WHERE s.enabled AND t.active", &params! {}).await?;
    for t in tenants {
        let tid = t.s("tenantId");
        match invoke_mail_scheduler_tenant(db, &tid).await {
            Ok(n) => made += n,
            Err(e) => log_error!("Mail-Planung für Schule {tid} fehlgeschlagen: {e}"),
        }
    }
    Ok(made)
}

// ---------------------------------------------------------------------------
// Hintergrundlauf
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Clone)]
pub struct MailState {
    pub last_run: String,
    pub last_sent: String,
    pub last_error: String,
    pub sent: i64,
    pub failed: i64,
}

pub static MAIL_STATE: Lazy<Mutex<MailState>> = Lazy::new(|| Mutex::new(MailState::default()));

/// Start-MailLoop: Planung alle 15 Minuten, Versand alle 15 Sekunden
pub fn start_mail_loop(running: std::sync::Arc<std::sync::atomic::AtomicBool>) -> tokio::task::JoinHandle<()> {
    use std::sync::atomic::Ordering;
    tokio::spawn(async move {
        let mut last_sched: Option<chrono::DateTime<Local>> = None;
        while running.load(Ordering::SeqCst) {
            if !mode_is(&get_mail_mode(), "Off") {
                let r: ApiResult<()> = async {
                    let mut db = crate::state::db().await?;
                    let res: ApiResult<()> = async {
                        let now = Local::now();
                        if last_sched.map(|l| (now - l).num_seconds() >= 15 * 60).unwrap_or(true) {
                            let made = invoke_mail_scheduler(&mut db).await?;
                            last_sched = Some(now);
                            if made > 0 {
                                log_info!("Mail-Planung: {made} Mails eingereiht.");
                            }
                        }
                        let r = send_mail_batch(&mut db).await?;
                        let mut st = MAIL_STATE.lock();
                        st.last_run = iso_utc(&Utc::now());
                        if r.sent > 0 {
                            st.sent += r.sent;
                            st.last_sent = st.last_run.clone();
                            log_info!("Mail: {} Mails verschickt.", r.sent);
                        }
                        if r.failed > 0 {
                            st.failed += r.failed;
                        }
                        st.last_error.clear();
                        Ok(())
                    }
                    .await;
                    db.finish().await;
                    res
                }
                .await;
                if let Err(e) = r {
                    MAIL_STATE.lock().last_error = e.to_string();
                    log_error!("Mail-Lauf fehlgeschlagen: {e}");
                }
            }
            for _ in 0..15 {
                if !running.load(Ordering::SeqCst) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        }
    })
}

// ---------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------

pub async fn get_mail_queue_counts(db: &mut Db, tenant: &str) -> ApiResult<Value> {
    let r = db
        .row(
            "
SELECT count(*) FILTER (WHERE status IN ('pending', 'sending')) AS pending,
       count(*) FILTER (WHERE status = 'failed' AND created_at > now() - interval '14 days') AS failed,
       count(*) FILTER (WHERE status = 'sent' AND sent_at > now() - interval '7 days') AS sent7
FROM mail_outbox WHERE tenant_id = @t
",
            &params! { "t" => tenant },
        )
        .await?;
    Ok(json!({ "pending": r.i("pending"), "failed": r.i("failed"), "sent7": r.i("sent7") }))
}

pub async fn get_mail_recipient_labels(db: &mut Db, tenant: &str, list: &[Value]) -> ApiResult<Vec<Value>> {
    let mut sams: Vec<String> = vec![];
    let mut gids: Vec<i64> = vec![];
    for r in list {
        if let Value::Object(m) = r {
            let t = ps_str(&oget(m, "type"));
            if ps_eq(&t, "user") {
                sams.push(ps_str(&oget(m, "key")));
            } else if ps_eq(&t, "group") {
                if let Some(g) = parse_net_int(&ps_str(&oget(m, "key"))) {
                    gids.push(g);
                }
            }
        }
    }
    let mut names: HashMap<String, String> = HashMap::new();
    if !sams.is_empty() {
        for u in db.rows("SELECT sam, display_name FROM users WHERE tenant_id = @t AND sam = ANY(@s)", &params! { "t" => tenant, "s" => P::TextArr(sams) }).await? {
            names.insert(format!("user|{}", u.s("sam")).to_lowercase(), u.s("displayName"));
        }
    }
    if !gids.is_empty() {
        for g in db.rows("SELECT id, name FROM perm_groups WHERE tenant_id = @t AND id = ANY(@g)", &params! { "t" => tenant, "g" => P::I64Arr(gids) }).await? {
            names.insert(format!("group|{}", g.s("id")).to_lowercase(), g.s("name"));
        }
    }
    let mut out = vec![];
    for r in list {
        let Value::Object(m) = r else { continue };
        let t = ps_str(&oget(m, "type"));
        let k = ps_str(&oget(m, "key"));
        let label = names.get(&format!("{t}|{k}").to_lowercase()).cloned().unwrap_or_else(|| k.clone());
        out.push(json!({ "type": t, "key": k, "label": label }));
    }
    Ok(out)
}

pub async fn invoke_api_mail_settings(req: &mut Req) -> ApiResult<Reply> {
    let tenant = crate::auth::permissions::get_perm_tenant(req).await?;
    let tn = req.db.row("SELECT name FROM tenants WHERE id = @t", &params! { "t" => tenant.as_str() }).await?;
    let c = cfg();
    let mode = cfg_s(&c, "Mail.Mode");
    let mut events = vec![];
    for def in MAIL_EVENTS.iter() {
        let s = get_mail_setting(&mut req.db, &tenant, def.key).await?.expect("Ereignis bekannt");
        let recips = get_mail_recipient_labels(&mut req.db, &tenant, &s.recipients).await?;
        events.push(json!({
            "key": def.key, "label": def.label, "help": def.help, "person": def.person,
            "params": def.params.iter().map(|p| p.to_json()).collect::<Vec<_>>(), "enabled": s.enabled, "notifyPerson": s.notify_person,
            "recipients": recips, "values": s.params
        }));
    }
    let st = MAIL_STATE.lock().clone();
    let no_addr = req
        .db
        .scalar_i64(&format!("SELECT count(*) FROM users u WHERE u.tenant_id = @t AND u.enabled AND {SQL_USER_MAIL} IS NULL"), &params! { "t" => tenant.as_str() })
        .await?;
    let queue = get_mail_queue_counts(&mut req.db, &tenant).await?;
    let off = mode_is(&mode, "Off");
    Ok(json!({
        "tenantId": tenant, "tenantName": match &tn { Some(t) => t.v("name"), None => json!(tenant) },
        "mode": mode, "configured": !off,
        "from": if off { String::new() } else { cfg_s(&c, "Mail.From") },
        "pickup": mode_is(&mode, "Pickup"),
        "runtime": { "lastRun": st.last_run, "lastSent": st.last_sent, "lastError": st.last_error },
        "queue": queue,
        "usersWithoutAddress": no_addr,
        "events": events
    })
    .into())
}

/// Read-MailRecipientsInput
pub async fn read_mail_recipients_input(db: &mut Db, tenant: &str, list: &Value) -> ApiResult<Vec<Value>> {
    let arr = match list {
        Value::Null => return Ok(vec![]),
        Value::Array(a) => a.clone(),
        Value::Object(_) => vec![list.clone()],
        _ => stop_api!(400, "Ungültige Empfängerliste."),
    };
    if arr.len() > 30 {
        stop_api!(400, "Es sind höchstens 30 weitere Empfänger je Ereignis möglich.");
    }
    let mut out = vec![];
    let mut seen = HashSet::new();
    for r in arr {
        let Value::Object(m) = &r else { stop_api!(400, "Ungültiger Empfänger.") };
        let t = ps_str(&oget(m, "type"));
        let mut k = net_trim(&ps_str(&oget(m, "key"))).to_string();
        match t.to_lowercase().as_str() {
            "user" => {
                let sam = k.to_lowercase();
                let u = db.row("SELECT sam FROM users WHERE sam = @s AND tenant_id = @t", &params! { "s" => sam.as_str(), "t" => tenant }).await?;
                if u.is_none() {
                    stop_api!(404, format!("Die Person '{k}' gehört nicht zu dieser Schule (oder ist unbekannt)."));
                }
                k = sam;
            }
            "group" => {
                let Some(gid) = parse_net_int(&k) else { stop_api!(400, "Ungültige Benutzergruppe.") };
                let g = db.row("SELECT id FROM perm_groups WHERE id = @g AND tenant_id = @t", &params! { "g" => gid, "t" => tenant }).await?;
                if g.is_none() {
                    stop_api!(404, "Die Benutzergruppe gehört nicht zu dieser Schule (oder ist unbekannt).");
                }
                k = gid.to_string();
            }
            "address" => {
                if !test_mail_address(&k) {
                    stop_api!(400, format!("Ungültige Mail-Adresse: {k}"));
                }
            }
            _ => stop_api!(400, "Ungültiger Empfängertyp."),
        }
        if seen.insert(format!("{t}|{}", k.to_lowercase())) {
            out.push(json!({ "type": t, "key": k }));
        }
    }
    Ok(out)
}

pub async fn invoke_api_mail_settings_save(req: &mut Req) -> ApiResult<Reply> {
    let tenant = crate::auth::permissions::get_perm_tenant(req).await?;
    let input = req.body().await?;
    let ev = get_in_str(&input, "event", 40, true, "Ereignis")?;
    let Some(def) = get_mail_event_def(&ev) else { stop_api!(400, "Unbekanntes Ereignis.") };
    let enabled = get_in_bool(&input, "enabled");
    let mut notify = true;
    if has_key(&input, "notifyPerson") {
        notify = get_in_bool(&input, "notifyPerson");
    }
    if def.person.is_empty() {
        notify = false;
    }
    let recips = read_mail_recipients_input(&mut req.db, &tenant, &oget(&input, "recipients")).await?;
    let params_v = read_mail_params(def, &oget(&input, "params"))?;
    if enabled && !notify && recips.is_empty() {
        if def.person.is_empty() {
            stop_api!(400, "Bitte wählen Sie mindestens einen Empfänger für dieses Ereignis.");
        }
        stop_api!(400, "Bitte wählen Sie, wer die Mail bekommt: die betroffene Person und/oder weitere Empfänger.");
    }
    let by = req.sam();
    let rj = crate::http::response::json_text(&Value::Array(recips.clone()));
    let pj = crate::http::response::json_text(&Value::Object(params_v.clone()));
    let out = tx!(req.db, {
        req.db
            .exec(
                "
INSERT INTO mail_settings (tenant_id, event, enabled, notify_person, recipients, params, updated_by)
VALUES (@t, @e, @en, @np, @r::jsonb, @p::jsonb, @by)
ON CONFLICT (tenant_id, event) DO UPDATE SET enabled = EXCLUDED.enabled, notify_person = EXCLUDED.notify_person, recipients = EXCLUDED.recipients,
    params = EXCLUDED.params, updated_at = now(), updated_by = EXCLUDED.updated_by
",
                &params! { "t" => tenant.as_str(), "e" => ev.as_str(), "en" => enabled, "np" => notify, "r" => rj, "p" => pj, "by" => by },
            )
            .await?;
        write_audit(req, "mail.settings", &ev, Some(json!({ "enabled": enabled, "notifyPerson": notify, "recipients": recips.len(), "params": params_v })), &tenant).await?;
        Ok(json!({ "ok": true }))
    });
    Ok(out.into())
}

pub async fn invoke_api_mail_outbox(req: &mut Req) -> ApiResult<Reply> {
    let tenant = crate::auth::permissions::get_perm_tenant(req).await?;
    let status = get_query_choice(req.q("status").as_deref(), &["pending", "sent", "failed"]);
    let filter = if status == "pending" {
        "AND status IN ('pending', 'sending')".to_string()
    } else if !status.is_empty() {
        format!("AND status = '{status}'")
    } else {
        String::new()
    };
    let mut rows = req
        .db
        .rows(
            &format!(
                "
SELECT id, event, to_addr, to_name, subject, status, attempts, last_error, created_at, sent_at, next_attempt
FROM mail_outbox WHERE tenant_id = @t {filter} ORDER BY id DESC LIMIT 100
"
            ),
            &params! { "t" => tenant.as_str() },
        )
        .await?;
    for r in rows.iter_mut() {
        let ev = r.s("event");
        let label = get_mail_event_def(&ev).map(|d| d.label.to_string()).unwrap_or(ev);
        r.insert("eventLabel".into(), json!(label));
    }
    Ok(json!({ "mails": rows }).into())
}

pub async fn invoke_api_mail_outbox_action(req: &mut Req) -> ApiResult<Reply> {
    let tenant = crate::auth::permissions::get_perm_tenant(req).await?;
    let id = parse_net_int(&req.p("id")).unwrap_or(0);
    let act = req.p("action");
    let n = if ps_eq(&act, "retry") {
        req.db
            .exec(
                "UPDATE mail_outbox SET status = 'pending', attempts = 0, next_attempt = now(), last_error = NULL WHERE id = @id AND tenant_id = @t AND status = 'failed'",
                &params! { "id" => id, "t" => tenant.as_str() },
            )
            .await?
    } else {
        req.db
            .exec("UPDATE mail_outbox SET status = 'cancelled' WHERE id = @id AND tenant_id = @t AND status = 'pending'", &params! { "id" => id, "t" => tenant.as_str() })
            .await?
    };
    if n == 0 {
        stop_api!(404, "Die Mail wurde nicht gefunden oder hat einen anderen Status.");
    }
    Ok(json!({ "ok": true }).into())
}

static MAIL_TEST_RATE: Lazy<Mutex<HashMap<String, Vec<chrono::DateTime<Utc>>>>> = Lazy::new(|| Mutex::new(HashMap::new()));

pub async fn invoke_api_mail_test(req: &mut Req) -> ApiResult<Reply> {
    let c = cfg();
    if mode_is(&get_mail_mode(), "Off") {
        stop_api!(409, "Der Mail-Versand ist nicht eingerichtet (Mail.Mode in der Konfiguration ist \"Off\").");
    }
    let input = req.body().await?;
    let mut addr = get_in_str(&input, "address", 254, false, "Adresse")?;
    let me = req
        .db
        .row(&format!("SELECT display_name, {SQL_USER_MAIL} AS addr FROM users u WHERE u.sam = @s"), &params! { "s" => req.sam() })
        .await?;
    let name = req.sess().name;
    if addr.is_empty() {
        if let Some(m) = &me {
            addr = m.s("addr");
        }
    }
    if addr.is_empty() {
        stop_api!(400, "Bitte geben Sie eine Adresse für die Testmail an (zu Ihrem Konto ist keine Adresse hinterlegt).");
    }
    if !test_mail_address(&addr) {
        stop_api!(400, "Ungültige Mail-Adresse.");
    }
    {
        let key = req.sam();
        let now = Utc::now();
        let mut rate = MAIL_TEST_RATE.lock();
        let hist: Vec<_> = rate.get(&key).map(|h| h.iter().filter(|t| (now - **t).num_milliseconds() < 10 * 60 * 1000).cloned().collect()).unwrap_or_default();
        if hist.len() >= 5 {
            stop_api!(429, "Zu viele Testmails. Bitte warten Sie einige Minuten.");
        }
        let mut h = hist;
        h.push(now);
        rate.insert(key, h);
    }
    let mode = cfg_s(&c, "Mail.Mode");
    let via = if mode_is(&mode, "Pickup") { "Ordner (Pickup)".to_string() } else { format!("{}:{}", cfg_s(&c, "Mail.Host"), cfg_i(&c, "Mail.Port")) };
    let body = format!(
        "Guten Tag {name},\r\n\r\ndies ist eine Testmail von S.A.M. (Schul-Ausleih- und Medienverwaltung). Der Mail-Versand ist eingerichtet.\r\n\r\nVersand über: {via}\r\n"
    );
    let r: Result<(), String> = async {
        let client = new_bib_mail_client()?;
        let msg = new_bib_mail_message(&addr, &name, "Testmail von S.A.M.", &body).map_err(|e| e.message)?;
        send_mail(&client, msg).await.map_err(|e| e.message)
    }
    .await;
    if let Err(t) = r {
        log_warn!("Testmail fehlgeschlagen: {t}");
        stop_api!(502, format!("Die Testmail konnte nicht gesendet werden: {t}"));
    }
    write_audit(req, "mail.test", &addr, Some(json!({ "mode": mode })), "").await?;
    Ok(json!({ "ok": true, "address": addr, "pickup": mode_is(&mode, "Pickup") }).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert!(test_mail_address("a.b@schule.example"));
        assert!(test_mail_address(" max@x.de "));
        assert!(!test_mail_address("a@b.c"));
        assert!(!test_mail_address("ohne-at.example"));
        assert!(!test_mail_address("x@y\n.de"));
    }

    #[test]
    fn dates_and_lines() {
        assert_eq!(format_mail_date("2024-03-05"), "05.03.2024");
        assert_eq!(format_mail_date("05.03.2024"), "05.03.2024");
        let items: Vec<Value> = (0..3).map(|i| json!({ "t": i })).collect();
        assert_eq!(format_mail_lines(&items, |i| ps_str(&i["t"]), 2), "  - 0\n  - 1\n  … und 1 weitere");
    }
}
