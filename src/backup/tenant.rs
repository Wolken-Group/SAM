//! Sicherung je Schule (TenantBackup.ps1) mit Revisionen: Export, Wiederherstellung (mit Trockenlauf), Aufbewahrung, Prüfsummen.
//!
//! Eine Revision einer Schule ist ein Ordner `bibliothek-<schule>-JJJJMMTT-HHMMSS` unter `<Speicherpfad>/mandanten/<schule>/`:
//! - `data/<teil>.jsonl.gz`: je Tabellenausschnitt eine gzip-komprimierte Datei mit einer JSON-Zeile je Datensatz (row_to_json)
//! - `manifest.json`: format 2, scope "tenant", Schule, Anlass/Beschreibung, Version, Schema, Teile (Zeilen, Spalten), Dateien mit
//!   Größe und SHA-256 sowie "checksum" (SHA-256 über die Dateiliste = Prüfsumme der Revision)
//!
//! Die Revision enthält nur Daten dieser Schule und die gemeinsamen Katalogsätze, auf die ihre Medien verweisen (öffentliche Titeldaten).
//! Nicht enthalten: Daten anderer Schulen, Einstellungen des Schulträgers (Grundarten, Inventarnummern-Muster, Etiketten, Einstellungen,
//! API-Schlüssel), Schulträger-Konten, Mail-Warteschlange.
//!
//! Wiederherstellung (`import_tenant_data`) läuft in EINER Transaktion und berührt ausschließlich Zeilen dieser Schule:
//! 1. alle Teile in temporäre Tabellen laden; jede Zeile muss zur Schule gehören (sonst wird sie verworfen und gemeldet)
//! 2. Titelbilder und gemeinsame Katalogsätze nur ergänzen (vorhandene bleiben unverändert; gleiche Inhalte werden zugeordnet)
//! 3. Zeilen der Schule, die es in der Revision nicht gibt, löschen (Teile mit Modus "sync"), dann Zeilen einfügen bzw. aktualisieren
//!
//! Trockenlauf = derselbe Ablauf mit ROLLBACK am Ende; die Zahlen der Vorschau sind damit genau die der echten Wiederherstellung.

use super::*;
use crate::db::Db;
use crate::error::ApiError;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use std::io::{BufRead, BufReader, Write};

pub const TENANT_REV_RX: &str = r"^bibliothek-(?<t>[a-z0-9][a-z0-9-]{1,38})-(?<d>\d{8}-\d{6})$";
pub const TENANT_ID_RX: &str = r"^[a-z0-9][a-z0-9-]{1,38}$";
pub const TENANT_BACKUP_CONTENT_KEYS: &[&str] = &["catalog", "loans", "images", "audit"];

/// Teil einer Schulsicherung.
/// - mode: `sync` = Zustand der Revision herstellen (fehlende Zeilen der Schule löschen, übrige einfügen/aktualisieren);
///   `upsert` = einfügen/aktualisieren, nie löschen; `insert` = nur fehlende Zeilen ergänzen; `images` = Titelbilder ergänzen (gleicher
///   Inhalt = gleiches Bild), Verweise umschreiben; `shared` = gemeinsame Katalogsätze ergänzen, nie ändern, Verweise umschreiben
/// - scope: Bedingung „gehört zur Schule“ ({a} = Tabellenalias, @t = Schule); gilt beim Export, beim Löschen und für jede Zeile der Revision
/// - check: zusätzliche Bedingung für Zeilen der Revision (Verweise müssen erfüllbar sein); andere Zeilen werden übersprungen
/// - nullify: Verweise, die ins Leere gehen würden, werden geleert (Spalte darf NULL sein)
/// - guard: Löschen nur, wenn die Bedingung gilt (sonst im zweiten Durchgang nach dem Einfügen erneut versucht)
pub struct PartDef {
    pub part: &'static str,
    pub table: &'static str,
    pub content: &'static str,
    pub key: &'static [&'static str],
    pub mode: &'static str,
    pub label: &'static str,
    pub scope: &'static str,
    pub new_scope: &'static str,
    pub nullify: &'static [(&'static str, &'static str)],
    pub check: &'static str,
    pub guard: &'static str,
}

const P0: PartDef = PartDef { part: "", table: "", content: "catalog", key: &["id"], mode: "sync", label: "", scope: "{a}.tenant_id = @t", new_scope: "", nullify: &[], check: "", guard: "" };

/// Get-TenantPartDefs: Teile in Einfüge-Reihenfolge (Eltern vor Kindern; gelöscht wird in umgekehrter Reihenfolge)
pub const TENANT_PART_DEFS: &[PartDef] = &[
    PartDef { part: "tenant", table: "tenants", mode: "upsert", label: "Schule (Stammdaten)", scope: "{a}.id = @t", ..P0 },
    PartDef {
        part: "images",
        table: "images",
        content: "images",
        mode: "images",
        label: "Titelbilder",
        scope: "{a}.id IN (SELECT m.cover_id FROM meta_records m WHERE m.cover_id IS NOT NULL AND (m.tenant_id = @t OR m.id IN (SELECT i.meta_id FROM items i WHERE i.tenant_id = @t)))",
        ..P0
    },
    PartDef {
        part: "meta_shared",
        table: "meta_records",
        mode: "shared",
        label: "Gemeinsame Katalogsätze (nur ergänzt)",
        scope: "{a}.tenant_id IS NULL AND {a}.id IN (SELECT i.meta_id FROM items i WHERE i.tenant_id = @t)",
        new_scope: "{a}.tenant_id IS NULL",
        nullify: &[("cover_id", "EXISTS (SELECT 1 FROM images z WHERE z.id = {a}.cover_id)")],
        ..P0
    },
    PartDef {
        part: "meta_records",
        table: "meta_records",
        label: "Schulinterne Katalogsätze",
        guard: "NOT EXISTS (SELECT 1 FROM items z WHERE z.meta_id = {a}.id)",
        nullify: &[("cover_id", "EXISTS (SELECT 1 FROM images z WHERE z.id = {a}.cover_id)")],
        check: "EXISTS (SELECT 1 FROM item_kinds z WHERE z.key = {a}.item_type)",
        ..P0
    },
    PartDef { part: "item_groups", table: "item_groups", label: "Gruppen und Sets", ..P0 },
    PartDef { part: "categories", table: "categories", label: "Kategorien", nullify: &[("item_type", "EXISTS (SELECT 1 FROM item_kinds z WHERE z.key = {a}.item_type)")], ..P0 },
    PartDef { part: "damage_types", table: "damage_types", label: "Schadenarten", ..P0 },
    PartDef { part: "perm_groups", table: "perm_groups", label: "Benutzergruppen", ..P0 },
    PartDef { part: "perm_grants", table: "perm_grants", label: "Rechte", ..P0 },
    PartDef { part: "mail_settings", table: "mail_settings", key: &["tenant_id", "event"], label: "Benachrichtigungen (Einstellungen)", ..P0 },
    PartDef {
        part: "tenant_kind_days",
        table: "tenant_kind_days",
        key: &["tenant_id", "kind_key"],
        label: "Leihfristen je Grundart",
        check: "EXISTS (SELECT 1 FROM item_kinds z WHERE z.key = {a}.kind_key)",
        ..P0
    },
    PartDef { part: "tenant_logos", table: "tenant_logos", key: &["tenant_id"], label: "Logo der Schule", ..P0 },
    PartDef { part: "users", table: "users", key: &["sam"], mode: "upsert", label: "Benutzer der Schule", ..P0 },
    PartDef {
        part: "local_accounts",
        table: "local_accounts",
        key: &["sam"],
        mode: "insert",
        label: "Lokale Konten der Schule (nur fehlende)",
        scope: "{a}.tenant_id = @t AND {a}.role <> 'admin'",
        check: "EXISTS (SELECT 1 FROM users z WHERE z.sam = {a}.sam AND z.tenant_id = @t)",
        ..P0
    },
    PartDef {
        part: "perm_group_members",
        table: "perm_group_members",
        key: &["group_id", "sam"],
        label: "Mitglieder der Benutzergruppen",
        scope: "{a}.group_id IN (SELECT z.id FROM perm_groups z WHERE z.tenant_id = @t)",
        check: "EXISTS (SELECT 1 FROM users z WHERE z.sam = {a}.sam)",
        ..P0
    },
    PartDef {
        part: "items",
        table: "items",
        key: &["inv_no"],
        label: "Medien und Geräte (Bestand)",
        check: "EXISTS (SELECT 1 FROM item_kinds z WHERE z.key = {a}.item_type) AND EXISTS (SELECT 1 FROM meta_records z WHERE z.id = {a}.meta_id AND (z.tenant_id IS NULL OR z.tenant_id = @t))",
        nullify: &[("group_id", "EXISTS (SELECT 1 FROM item_groups z WHERE z.id = {a}.group_id AND z.tenant_id = @t)")],
        ..P0
    },
    PartDef {
        part: "item_damages",
        table: "item_damages",
        label: "Schäden an Exemplaren",
        scope: "{a}.inv_no IN (SELECT z.inv_no FROM items z WHERE z.tenant_id = @t)",
        nullify: &[("damage_type_id", "EXISTS (SELECT 1 FROM damage_types z WHERE z.id = {a}.damage_type_id AND z.tenant_id = @t)")],
        ..P0
    },
    PartDef {
        part: "loans",
        table: "loans",
        content: "loans",
        label: "Ausleihen",
        check: "EXISTS (SELECT 1 FROM items z WHERE z.inv_no = {a}.inv_no)",
        nullify: &[("borrower_sam", "EXISTS (SELECT 1 FROM users z WHERE z.sam = {a}.borrower_sam)")],
        ..P0
    },
    PartDef {
        part: "reservations",
        table: "reservations",
        content: "loans",
        label: "Vormerkungen",
        check: "EXISTS (SELECT 1 FROM items z WHERE z.inv_no = {a}.inv_no) AND EXISTS (SELECT 1 FROM users z WHERE z.sam = {a}.user_sam)",
        ..P0
    },
    PartDef {
        part: "bookings",
        table: "bookings",
        content: "loans",
        label: "Kalender-Reservierungen",
        check: "EXISTS (SELECT 1 FROM items z WHERE z.inv_no = {a}.inv_no)",
        nullify: &[
            ("user_sam", "EXISTS (SELECT 1 FROM users z WHERE z.sam = {a}.user_sam)"),
            ("item_group_id", "EXISTS (SELECT 1 FROM item_groups z WHERE z.id = {a}.item_group_id AND z.tenant_id = @t)"),
        ],
        ..P0
    },
    PartDef {
        part: "meta_changes",
        table: "meta_changes",
        label: "Änderungsvorschläge der Schule",
        check: "EXISTS (SELECT 1 FROM meta_records z WHERE z.id = {a}.record_id AND (z.tenant_id IS NULL OR z.tenant_id = @t))",
        ..P0
    },
    PartDef {
        part: "meta_change_votes",
        table: "meta_change_votes",
        key: &["change_id", "tenant_id"],
        label: "Bestätigungen der Schule zu Änderungsvorschlägen",
        check: "EXISTS (SELECT 1 FROM meta_changes z WHERE z.id = {a}.change_id)",
        ..P0
    },
    PartDef { part: "audit_log", table: "audit_log", content: "audit", mode: "insert", label: "Protokoll der Schule (nur fehlende Einträge)", ..P0 },
];

/// Get-TenantBackupContentDefs
pub fn get_tenant_backup_content_defs() -> Vec<Value> {
    vec![
        json!({ "key": "catalog", "label": "Stammdaten und Bestand", "required": true,
            "help": "Schule, Benutzer, Rechte und Gruppen, Medien mit Katalogdaten, Kategorien, Gruppen und Sets, Schadenarten, Benachrichtigungs-Einstellungen. Grundlage aller übrigen Inhalte." }),
        json!({ "key": "loans", "label": "Ausleihen, Vormerkungen und Kalender", "required": false, "help": "Aktuelle und frühere Ausleihen, Vormerkungen und Buchungen der Schule." }),
        json!({ "key": "images", "label": "Titelbilder", "required": false, "help": "Cover und Fotos der Medien der Schule. Meist der größte Teil." }),
        json!({ "key": "audit", "label": "Protokoll", "required": false, "help": "Protokolleinträge der Schule. Beim Zurückspielen werden nur fehlende Einträge ergänzt." }),
    ]
}

/// Expand-TenantSql
pub fn expand_tenant_sql(template: &str, alias: &str) -> String {
    template.replace("{a}", alias)
}

/// Test-DbTableExists
pub async fn test_db_table_exists(db: &mut Db, table: &str) -> ApiResult<bool> {
    Ok(!db.scalar("SELECT to_regclass('public.' || @n)::text", &params! {"n" => table}).await?.is_null())
}

/// Get-DbTableColumns: (alle, einfügbare = ohne berechnete Spalten)
pub async fn get_db_table_columns(db: &mut Db, table: &str) -> ApiResult<(Vec<String>, Vec<String>)> {
    let rows = db
        .rows(
            "SELECT a.attname AS name, a.attgenerated <> '' AS generated\nFROM pg_attribute a WHERE a.attrelid = ('public.' || @n)::regclass AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum",
            &params! {"n" => table},
        )
        .await?;
    let all = rows.iter().map(|r| r.s("name")).collect();
    let ins = rows.iter().filter(|r| !r.b("generated")).map(|r| r.s("name")).collect();
    Ok((all, ins))
}

/// Get-QuotedIdent
pub fn quoted_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

// ---------------------------------------------------------------------------
// Prüfsummen
// ---------------------------------------------------------------------------

/// Reihenfolge der Dateiliste für die Prüfsumme. PowerShell sortiert mit `Sort-Object` kulturabhängig: unter Linux (ICU) stehen
/// Satzzeichen vor Ziffern und Buchstaben in der Reihenfolge der Unicode-Sortierung (`_` vor `-` vor `.` …), unter Windows (NLS)
/// ähnlich der Zeichentabelle. Erzeugt wird in der ICU-Reihenfolge; beim Prüfen gilt jede der Reihenfolgen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NameOrder {
    Icu,
    Nls,
    Ordinal,
}

const ICU_PUNCT: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";

fn primary_weight(c: char, order: NameOrder) -> u32 {
    let l = c.to_ascii_lowercase();
    if c == ' ' {
        return 1;
    }
    if c.is_ascii_digit() {
        return 400 + (c as u32 - '0' as u32);
    }
    if l.is_ascii_lowercase() {
        return 500 + (l as u32 - 'a' as u32);
    }
    if c.is_ascii_punctuation() {
        return match order {
            NameOrder::Icu => 10 + ICU_PUNCT.find(c).unwrap_or(60) as u32,
            _ => 10 + c as u32 - 0x20,
        };
    }
    1000 + c.to_lowercase().next().unwrap_or(c) as u32
}

pub fn name_cmp(a: &str, b: &str, order: NameOrder) -> std::cmp::Ordering {
    if order == NameOrder::Ordinal {
        return a.cmp(b);
    }
    let wa: Vec<u32> = a.chars().map(|c| primary_weight(c, order)).collect();
    let wb: Vec<u32> = b.chars().map(|c| primary_weight(c, order)).collect();
    wa.cmp(&wb).then_with(|| {
        // gleiche Grundform: Kleinbuchstaben vor Großbuchstaben
        let la: String = a.chars().map(|c| if c.is_uppercase() { '1' } else { '0' }).collect();
        let lb: String = b.chars().map(|c| if c.is_uppercase() { '1' } else { '0' }).collect();
        la.cmp(&lb)
    })
}

/// Prüfsumme einer Revision in einer bestimmten Reihenfolge der Dateinamen
pub fn get_revision_checksum_ordered(files: &[Value], order: NameOrder) -> String {
    use sha2::{Digest, Sha256};
    let mut list: Vec<(String, String)> = files
        .iter()
        .map(|f| {
            let name = ps_str(&f.v("name"));
            (name.clone(), format!("{} {} {}", name, ps_str(&f.v("sha256")).to_lowercase(), ps_long0(&f.v("bytes"))))
        })
        .collect();
    list.sort_by(|a, b| name_cmp(&a.0, &b.0, order));
    let text = list.into_iter().map(|x| x.1).collect::<Vec<_>>().join("\n");
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// Get-RevisionChecksum: SHA-256 über die nach Namen sortierte Dateiliste ("name sha256 bytes" je Zeile). Gilt auch für Gesamtsicherungen.
pub fn get_revision_checksum(files: &[Value]) -> String {
    get_revision_checksum_ordered(files, NameOrder::Icu)
}

/// Passt die gespeicherte Prüfsumme zur Dateiliste (in einer der Sortierungen)? Liefert die passende berechnete Prüfsumme.
pub fn match_revision_checksum(files: &[Value], stored: &str) -> Option<String> {
    let stored = stored.to_lowercase();
    [NameOrder::Icu, NameOrder::Nls, NameOrder::Ordinal].into_iter().map(|o| get_revision_checksum_ordered(files, o)).find(|c| *c == stored)
}

fn is_path_rooted(rel: &str) -> bool {
    if cfg!(windows) {
        rel.starts_with('\\') || rel.starts_with('/') || imatch(rel, "^[A-Za-z]:")
    } else {
        rel.starts_with('/')
    }
}

/// Test-RevisionFiles: prüft alle Dateien einer Sicherung gegen ihr Manifest. Rückgabe: ok, checked, problems[], checksum
pub async fn test_revision_files(dir: &Path, manifest: &Obj) -> Obj {
    let mut problems: Vec<String> = Vec::new();
    let mut n = 0i64;
    let files = ps_array(&oget(manifest, "files"));
    for f in &files {
        let rel = ps_str(&f.v("name"));
        if imatch(&rel, r"(^|[\\/])\.\.([\\/]|$)") || is_path_rooted(&rel) {
            problems.push(format!("Ungültiger Dateiname im Manifest: {rel}"));
            continue;
        }
        let p = rel_path(dir, &rel);
        if !p.is_file() {
            problems.push(format!("Datei fehlt: {rel}"));
            continue;
        }
        let h = file_sha256(&p).await.unwrap_or_default();
        if h != ps_str(&f.v("sha256")).to_lowercase() {
            problems.push(format!("Prüfsumme stimmt nicht: {rel}"));
        }
        n += 1;
    }
    let mut sum = get_revision_checksum(&files);
    let stored = oget(manifest, "checksum");
    if ps_bool(&stored) {
        match match_revision_checksum(&files, &ps_str(&stored)) {
            Some(c) => sum = c,
            None => problems.push("Die Prüfsumme der Revision passt nicht zur Dateiliste (Manifest verändert).".into()),
        }
    }
    obj! { "ok" => problems.is_empty(), "checked" => n, "problems" => problems, "checksum" => sum }
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

/// Abfragezeitlimit für lange Anweisungen innerhalb einer Transaktion aufheben (Npgsql: `CommandTimeout = 0`); liefert den alten Wert
async fn timeout_off(db: &mut Db) -> ApiResult<String> {
    let old = db.scalar_str("SHOW statement_timeout", &params! {}).await?;
    db.exec("SET LOCAL statement_timeout = 0", &params! {}).await?;
    Ok(old)
}

/// Abfragezeitlimit wiederherstellen
async fn timeout_restore(db: &mut Db, old: &str) {
    let _ = db.exec(&format!("SET LOCAL statement_timeout = '{}'", old.replace('\'', "''")), &params! {}).await;
}

/// Export-TenantData: schreibt die Daten einer Schule nach `<dir>/data/*.jsonl.gz`. Rückgabe: (parts, files)
pub async fn export_tenant_data(db: &mut Db, tenant_id: &str, dir: &Path, contents: &[String]) -> Result<(Vec<Value>, Vec<Value>), String> {
    let data_dir = dir.join("data");
    std::fs::create_dir_all(&data_dir).map_err(|e| io_message(&e, &data_dir))?;
    // Ein Schnappschuss für alle Teile (Medien und Ausleihen passen zueinander)
    db.exec("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY", &params! {}).await.map_err(|e| err_text(&e))?;
    let r = export_parts(db, tenant_id, dir, &data_dir, contents).await;
    let _ = db.exec("COMMIT", &params! {}).await;
    r
}

async fn export_parts(db: &mut Db, tenant_id: &str, dir: &Path, data_dir: &Path, contents: &[String]) -> Result<(Vec<Value>, Vec<Value>), String> {
    let e = |x: ApiError| err_text(&x);
    let mut parts = Vec::new();
    let mut files = Vec::new();
    for def in TENANT_PART_DEFS {
        if !ps_in(def.content, contents) {
            continue;
        }
        if !test_db_table_exists(db, def.table).await.map_err(e)? {
            continue;
        }
        set_phase(format!("Schule sichern: {} …", def.label));
        let (all_cols, _) = get_db_table_columns(db, def.table).await.map_err(e)?;
        let order = def.key.iter().map(|k| format!("x.{}", quoted_ident(k))).collect::<Vec<_>>().join(", ");
        let sql = format!("SELECT row_to_json(x)::text FROM {} x WHERE {} ORDER BY {}", quoted_ident(def.table), expand_tenant_sql(def.scope, "x"), order);
        let rel = format!("data/{}.jsonl.gz", def.part);
        let path = data_dir.join(format!("{}.jsonl.gz", def.part));
        let file = std::fs::File::create(&path).map_err(|x| io_message(&x, &path))?;
        let mut gz = GzEncoder::new(std::io::BufWriter::with_capacity(1 << 16, file), flate2::Compression::default());
        let old = timeout_off(db).await.map_err(e)?;
        let rows = db
            .for_each_text(&sql, &params! {"t" => tenant_id}, |line| {
                gz.write_all(line.as_bytes())?;
                gz.write_all(b"\n")
            })
            .await;
        timeout_restore(db, &old).await;
        let rows = rows.map_err(e)?;
        let mut w = gz.finish().map_err(|x| io_message(&x, &path))?;
        w.flush().map_err(|x| io_message(&x, &path))?;
        drop(w);
        parts.push(json!({ "part": def.part, "table": def.table, "file": rel, "rows": rows, "columns": all_cols }));
        files.push(Value::Object(get_backup_file_entry(dir, &rel).await?));
    }
    Ok((parts, files))
}

// ---------------------------------------------------------------------------
// Wiederherstellung
// ---------------------------------------------------------------------------

/// Import-TenantPartFile: lädt eine Teil-Datei in Stapeln (1000 Zeilen bzw. 8 MB) in die temporäre Tabelle
pub async fn import_tenant_part_file(db: &mut Db, path: &Path, tmp: &str) -> ApiResult<i64> {
    let sql = format!("INSERT INTO {tmp} SELECT * FROM jsonb_populate_recordset(NULL::{tmp}, @j::jsonb)");
    let file = std::fs::File::open(path).map_err(|x| ApiError::msg(io_message(&x, path)))?;
    let mut reader = BufReader::new(GzDecoder::new(file));
    let old = timeout_off(db).await?;
    let r = async {
        let mut n = 0i64;
        let mut sb = String::new();
        let mut cnt = 0usize;
        let mut buf: Vec<u8> = Vec::new();
        loop {
            buf.clear();
            let read = reader.read_until(b'\n', &mut buf).map_err(|x| ApiError::msg(io_message(&x, path)))?;
            if read == 0 {
                break;
            }
            let text = String::from_utf8_lossy(&buf);
            let line = text.trim_end_matches(['\n', '\r']);
            if net_trim(line).is_empty() {
                continue;
            }
            if cnt == 0 {
                sb.clear();
                sb.push('[');
            } else {
                sb.push(',');
            }
            sb.push_str(line);
            cnt += 1;
            n += 1;
            if cnt >= 1000 || sb.len() >= 8 * 1024 * 1024 {
                sb.push(']');
                db.exec(&sql, &params! {"j" => sb.as_str()}).await?;
                cnt = 0;
            }
        }
        if cnt > 0 {
            sb.push(']');
            db.exec(&sql, &params! {"j" => sb.as_str()}).await?;
        }
        Ok::<i64, ApiError>(n)
    }
    .await;
    timeout_restore(db, &old).await;
    r
}

/// Zähler eines Teils im Bericht der Wiederherstellung
#[derive(Clone, Debug, Default)]
struct PartReport {
    part: String,
    label: String,
    table: String,
    mode: String,
    in_backup: bool,
    rows: i64,
    rejected: i64,
    conflicts: i64,
    nullified: i64,
    inserted: i64,
    updated: i64,
    unchanged: i64,
    deleted: i64,
    remapped: i64,
}

impl PartReport {
    fn to_json(&self) -> Value {
        json!({
            "part": self.part, "label": self.label, "table": self.table, "mode": self.mode, "inBackup": self.in_backup, "rows": self.rows,
            "rejected": self.rejected, "conflicts": self.conflicts, "nullified": self.nullified, "inserted": self.inserted, "updated": self.updated,
            "unchanged": self.unchanged, "deleted": self.deleted, "remapped": self.remapped,
        })
    }
}

struct Active {
    def: usize,
    tmp: String,
    cols: Vec<String>,
}

/// PostgreSQL-Fehler in einem Fehler (Get-PgException)
fn pg_db_error(e: &ApiError) -> Option<&tokio_postgres::error::DbError> {
    match e {
        ApiError::Pg(p) => p.as_db_error(),
        ApiError::Other(a) => a.chain().find_map(|c| c.downcast_ref::<tokio_postgres::Error>().and_then(|p| p.as_db_error())),
        _ => None,
    }
}

async fn count(db: &mut Db, sql: &str, p: &crate::db::Params) -> ApiResult<i64> {
    db.scalar_i64(sql, p).await
}

async fn delete_pass(db: &mut Db, active: &[Active], reports: &mut [PartReport], tenant_id: &str) -> ApiResult<()> {
    for a in active.iter().rev() {
        let def = &TENANT_PART_DEFS[a.def];
        if def.mode != "sync" {
            continue;
        }
        let kj = def.key.iter().map(|k| format!("r.{} = x.{}", quoted_ident(k), quoted_ident(k))).collect::<Vec<_>>().join(" AND ");
        let g = if def.guard.is_empty() { String::new() } else { format!(" AND {}", expand_tenant_sql(def.guard, "x")) };
        let sql = format!("DELETE FROM {} x WHERE {} AND NOT EXISTS (SELECT 1 FROM {} r WHERE {kj}){g}", quoted_ident(def.table), expand_tenant_sql(def.scope, "x"), a.tmp);
        reports[a.def].deleted += db.exec(&sql, &params! {"t" => tenant_id}).await? as i64;
    }
    Ok(())
}

async fn import_steps(db: &mut Db, dir: &Path, manifest: &Obj, tenant_id: &str, reports: &mut [PartReport], warnings: &mut Vec<String>) -> ApiResult<()> {
    db.exec("SET LOCAL lock_timeout = '30s'", &params! {}).await?;
    let mut by_part: HashMap<String, Value> = HashMap::new();
    for p in ps_array(&oget(manifest, "parts")) {
        by_part.insert(ps_str(&p.v("part")).to_lowercase(), p);
    }
    let mut active: Vec<Active> = Vec::new();
    // 1. Teile laden
    for (i, def) in TENANT_PART_DEFS.iter().enumerate() {
        let Some(mp) = by_part.get(def.part) else { continue };
        if !test_db_table_exists(db, def.table).await? {
            warnings.push(format!("Tabelle {} gibt es in dieser Version nicht; Teil „{}“ wird übersprungen.", def.table, def.label));
            continue;
        }
        set_phase(format!("Revision laden: {} …", def.label));
        let tmp = format!("_r_{}", def.part);
        db.exec(&format!("CREATE TEMP TABLE {tmp} ON COMMIT DROP AS SELECT * FROM {} WITH NO DATA", quoted_ident(def.table)), &params! {}).await?;
        let file = rel_path(dir, &ps_str(&mp.v("file")));
        reports[i].rows = import_tenant_part_file(db, &file, &tmp).await?;
        db.exec(&format!("ALTER TABLE {tmp} ADD COLUMN _ok boolean NOT NULL DEFAULT false, ADD COLUMN _new bigint"), &params! {}).await?;
        reports[i].in_backup = true;
        let (all, insertable) = get_db_table_columns(db, def.table).await?;
        let bcols: Vec<String> = ps_array(&mp.v("columns")).iter().map(ps_str).collect();
        let use_cols: Vec<String> = insertable.iter().filter(|c| ps_in(c, &bcols)).cloned().collect();
        let missing: Vec<String> = insertable.iter().filter(|c| !ps_in(c, &bcols)).cloned().collect();
        let extra: Vec<String> = bcols.iter().filter(|c| !ps_in(c, &all)).cloned().collect();
        if !extra.is_empty() {
            warnings.push(format!("{}: Spalten aus älterer/neuerer Version werden ignoriert: {}.", def.label, extra.join(", ")));
        }
        if !missing.is_empty() && reports[i].rows > 0 {
            warnings.push(format!("{}: Spalten fehlen in der Revision und erhalten Standardwerte: {}.", def.label, missing.join(", ")));
        }
        active.push(Active { def: i, tmp, cols: use_cols });
    }
    let tmp_of: HashMap<&str, String> = active.iter().map(|a| (TENANT_PART_DEFS[a.def].part, a.tmp.clone())).collect();
    let idx = |part: &str| TENANT_PART_DEFS.iter().position(|d| d.part == part).unwrap_or(0);

    // 2. Titelbilder und gemeinsame Katalogsätze zuordnen (neue Nummern nur, wenn die alte belegt ist)
    if let Some(ti) = tmp_of.get("images") {
        db.exec(&format!("UPDATE {ti} r SET _new = i.id FROM images i WHERE i.sha256 = r.sha256"), &params! {}).await?;
        db.exec(&format!("UPDATE {ti} r SET _new = nextval(pg_get_serial_sequence('images', 'id')) WHERE r._new IS NULL AND EXISTS (SELECT 1 FROM images i WHERE i.id = r.id)"), &params! {}).await?;
        db.exec(&format!("UPDATE {ti} r SET _new = r.id WHERE r._new IS NULL"), &params! {}).await?;
        for dep in ["meta_shared", "meta_records"] {
            if let Some(td) = tmp_of.get(dep) {
                let n = db.exec(&format!("UPDATE {td} m SET cover_id = r._new FROM {ti} r WHERE m.cover_id = r.id AND r._new <> r.id"), &params! {}).await?;
                reports[idx("images")].remapped += n as i64;
            }
        }
    }
    if let Some(tm) = tmp_of.get("meta_shared") {
        db.exec(&format!("UPDATE {tm} r SET _new = r.id WHERE EXISTS (SELECT 1 FROM meta_records m WHERE m.id = r.id AND m.tenant_id IS NULL AND m.item_type = r.item_type AND m.ident IS NOT DISTINCT FROM r.ident)"), &params! {}).await?;
        db.exec(&format!("UPDATE {tm} r SET _new = m.id FROM meta_records m WHERE r._new IS NULL AND r.ident IS NOT NULL AND m.tenant_id IS NULL AND m.item_type = r.item_type AND m.ident = r.ident"), &params! {}).await?;
        db.exec(&format!("UPDATE {tm} r SET _new = nextval(pg_get_serial_sequence('meta_records', 'id')) WHERE r._new IS NULL AND EXISTS (SELECT 1 FROM meta_records m WHERE m.id = r.id)"), &params! {}).await?;
        db.exec(&format!("UPDATE {tm} r SET _new = r.id WHERE r._new IS NULL"), &params! {}).await?;
        if let Some(tit) = tmp_of.get("items") {
            let n = db.exec(&format!("UPDATE {tit} i SET meta_id = r._new FROM {tm} r WHERE i.meta_id = r.id AND r._new <> r.id"), &params! {}).await?;
            reports[idx("meta_shared")].remapped += n as i64;
        }
        if let Some(tc) = tmp_of.get("meta_changes") {
            db.exec(&format!("UPDATE {tc} c SET record_id = r._new FROM {tm} r WHERE c.record_id = r.id AND r._new <> r.id"), &params! {}).await?;
        }
    }

    // 3. Löschen (erster Durchgang, Kinder vor Eltern)
    set_phase("Wiederherstellen: nicht mehr vorhandene Daten entfernen …");
    delete_pass(db, &active, reports, tenant_id).await?;

    // 4. Einfügen/Aktualisieren (Eltern vor Kindern)
    for a in &active {
        let def = &TENANT_PART_DEFS[a.def];
        let tmp = &a.tmp;
        set_phase(format!("Wiederherstellen: {} …", def.label));
        let p = params! {"t" => tenant_id};
        for (col, cond) in def.nullify {
            let c = quoted_ident(col);
            let n = db.exec(&format!("UPDATE {tmp} r SET {c} = NULL WHERE r.{c} IS NOT NULL AND NOT ({})", expand_tenant_sql(cond, "r")), &p).await?;
            reports[a.def].nullified += n as i64;
        }
        let new_scope = if def.new_scope.is_empty() { def.scope } else { def.new_scope };
        // Der Bereich der Schule wird für Zeilen der Revision auf deren eigene Werte angewandt. Ausnahmen, deren Bedingung auf Tabellen
        // verweist, die erst die Revision füllt (Mitglieder, Schäden): dort gilt die Zugehörigkeit über die Elternzeile in der temporären Tabelle.
        let mut scope_r = expand_tenant_sql(new_scope, "r");
        if def.part == "perm_group_members" {
            if let Some(t) = tmp_of.get("perm_groups") {
                scope_r = format!("r.group_id IN (SELECT z.id FROM {t} z WHERE z._ok)");
            }
        }
        if def.part == "item_damages" {
            if let Some(t) = tmp_of.get("items") {
                scope_r = format!("r.inv_no IN (SELECT z.inv_no FROM {t} z WHERE z._ok)");
            }
        }
        if def.part == "images" {
            // Bilder gehören zur Schule, wenn ein Katalogsatz der Revision auf sie verweist (Verweise sind bereits umgeschrieben)
            let refs: Vec<String> = ["meta_shared", "meta_records"].iter().filter_map(|x| tmp_of.get(x)).map(|t| format!("SELECT z.cover_id FROM {t} z")).collect();
            scope_r = if refs.is_empty() { "false".to_string() } else { format!("r._new IN ({})", refs.join(" UNION ALL ")) };
        }
        let chk = if def.check.is_empty() { String::new() } else { format!(" AND ({})", expand_tenant_sql(def.check, "r")) };
        db.exec(&format!("UPDATE {tmp} r SET _ok = coalesce(({scope_r}){chk}, false)"), &p).await?;
        reports[a.def].rejected = count(db, &format!("SELECT count(*) FROM {tmp} WHERE NOT _ok"), &params! {}).await?;
        let tbl = quoted_ident(def.table);
        let id_from_new = def.mode == "images" || def.mode == "shared";
        let src = |c: &str| if id_from_new && c == "id" { "r._new".to_string() } else { format!("r.{}", quoted_ident(c)) };
        let kj_new = def.key.iter().map(|k| format!("x.{} = {}", quoted_ident(k), src(k))).collect::<Vec<_>>().join(" AND ");
        let col_list = a.cols.iter().map(|c| quoted_ident(c)).collect::<Vec<_>>().join(", ");
        let sel_list = a.cols.iter().map(|c| src(c)).collect::<Vec<_>>().join(", ");
        let scope_x = expand_tenant_sql(def.scope, "x");
        if matches!(def.mode, "images" | "shared" | "insert") {
            let existing = count(db, &format!("SELECT count(*) FROM {tmp} r WHERE r._ok AND EXISTS (SELECT 1 FROM {tbl} x WHERE {kj_new})"), &p).await?;
            let ins = db.exec(&format!("INSERT INTO {tbl} ({col_list}) SELECT {sel_list} FROM {tmp} r WHERE r._ok AND NOT EXISTS (SELECT 1 FROM {tbl} x WHERE {kj_new}) ON CONFLICT DO NOTHING"), &p).await? as i64;
            let r = &mut reports[a.def];
            r.inserted = ins;
            r.unchanged = existing;
            r.conflicts = 0.max((r.rows - r.rejected) - existing - ins);
        } else {
            let conflicts = count(db, &format!("SELECT count(*) FROM {tmp} r WHERE r._ok AND EXISTS (SELECT 1 FROM {tbl} x WHERE {kj_new} AND NOT coalesce(({scope_x}), false))"), &p).await?;
            let ins_n = count(db, &format!("SELECT count(*) FROM {tmp} r WHERE r._ok AND NOT EXISTS (SELECT 1 FROM {tbl} x WHERE {kj_new})"), &p).await?;
            let ex_n = count(db, &format!("SELECT count(*) FROM {tmp} r WHERE r._ok AND EXISTS (SELECT 1 FROM {tbl} x WHERE {kj_new} AND coalesce(({scope_x}), false))"), &p).await?;
            let upd: Vec<&String> = a.cols.iter().filter(|c| !ps_in(c, def.key)).collect();
            let conflict_keys = def.key.iter().map(|k| quoted_ident(k)).collect::<Vec<_>>().join(", ");
            let onc = if !upd.is_empty() {
                let set_list = upd.iter().map(|c| format!("{} = EXCLUDED.{}", quoted_ident(c), quoted_ident(c))).collect::<Vec<_>>().join(", ");
                let cmp_x = upd.iter().map(|c| format!("x.{}", quoted_ident(c))).collect::<Vec<_>>().join(", ");
                let cmp_e = upd.iter().map(|c| format!("EXCLUDED.{}", quoted_ident(c))).collect::<Vec<_>>().join(", ");
                format!("ON CONFLICT ({conflict_keys}) DO UPDATE SET {set_list} WHERE ({scope_x}) AND ROW({cmp_x}) IS DISTINCT FROM ROW({cmp_e})")
            } else {
                format!("ON CONFLICT ({conflict_keys}) DO NOTHING")
            };
            let sql = format!("INSERT INTO {tbl} AS x ({col_list}) SELECT {sel_list} FROM {tmp} r WHERE r._ok AND NOT EXISTS (SELECT 1 FROM {tbl} x WHERE {kj_new} AND NOT coalesce(({scope_x}), false)) {onc}");
            let aff = db.exec(&sql, &p).await? as i64;
            let r = &mut reports[a.def];
            r.conflicts = conflicts;
            r.inserted = ins_n;
            r.updated = 0.max(aff - ins_n);
            r.unchanged = 0.max(ex_n - r.updated);
        }
    }

    // 5. Zweiter Lösch-Durchgang (Eltern, die erst jetzt nicht mehr verwendet werden)
    delete_pass(db, &active, reports, tenant_id).await?;

    // 6. Zähler (Sequenzen) nachziehen – nötig, wenn in eine andere Datenbank zurückgespielt wird
    for a in &active {
        if !ps_in("id", &a.cols) {
            continue;
        }
        let def = &TENANT_PART_DEFS[a.def];
        let seq = db.scalar("SELECT pg_get_serial_sequence(@tb, 'id')", &params! {"tb" => format!("public.{}", def.table)}).await?;
        let seq = if seq.is_null() { String::new() } else { seq.as_str() };
        if !seq.is_empty() {
            db.scalar(
                &format!("SELECT setval(@s::regclass, m) FROM (SELECT max(id) AS m FROM {}) q WHERE m IS NOT NULL AND m > (SELECT last_value FROM {seq})", quoted_ident(def.table)),
                &params! {"s" => seq.as_str()},
            )
            .await?;
        }
    }
    Ok(())
}

/// Import-TenantData: spielt eine Revision für EINE Schule zurück. `dry_run`: alles ausführen und am Ende zurückrollen (Vorschau).
/// Rückgabe: Bericht (parts mit Zählern, warnings). Fehler: Meldung (die Transaktion ist dann zurückgerollt).
pub async fn import_tenant_data(db: &mut Db, dir: &Path, manifest: &Obj, tenant_id: &str, dry_run: bool) -> Result<Obj, String> {
    if !ps_eq(&ps_str(&oget(manifest, "scope")), "tenant") || ps_long0(&oget(manifest, "format")) < 2 {
        return Err("Das ist keine Sicherung einer einzelnen Schule.".into());
    }
    let mt = ps_str(&oget(manifest, "tenant").v("id"));
    if !ps_eq(&mt, tenant_id) {
        return Err(format!("Die Revision gehört zur Schule „{mt}“, nicht zu „{tenant_id}“. Eine Revision kann nur in ihre eigene Schule zurückgespielt werden."));
    }
    let exists = !db.scalar("SELECT 1 FROM tenants WHERE id = @t", &params! {"t" => tenant_id}).await.map_err(|e| err_text(&e))?.is_null();
    let has_tenant_part = ps_array(&oget(manifest, "parts")).iter().any(|p| ps_eq(&ps_str(&p.v("part")), "tenant"));
    if !exists && !has_tenant_part {
        return Err("Die Schule ist nicht vorhanden.".into());
    }
    let t0 = std::time::Instant::now();
    let mut reports: Vec<PartReport> = TENANT_PART_DEFS
        .iter()
        .map(|d| PartReport { part: d.part.into(), label: d.label.into(), table: d.table.into(), mode: d.mode.into(), ..Default::default() })
        .collect();
    let mut warnings: Vec<String> = Vec::new();
    db.exec("BEGIN", &params! {}).await.map_err(|e| err_text(&e))?;
    let mut committed = false;
    let res = async {
        import_steps(db, dir, manifest, tenant_id, &mut reports, &mut warnings).await?;
        for x in &reports {
            if x.rejected > 0 {
                warnings.push(format!("{}: {} Zeile(n) übersprungen (gehören nicht zu dieser Schule oder verweisen auf nicht mehr Vorhandenes, z. B. gelöschte Grundart).", x.label, x.rejected));
            }
            if x.conflicts > 0 {
                warnings.push(format!(
                    "{}: {} Zeile(n) übersprungen, weil der Datensatz inzwischen zu einer anderen Schule gehört oder schon vorhanden ist (z. B. umgesetztes Medium, Benutzer mit Schulwechsel).",
                    x.label, x.conflicts
                ));
            }
            if x.nullified > 0 {
                warnings.push(format!("{}: {} Verweis(e) auf nicht mehr Vorhandenes geleert (z. B. Benutzer, Gruppe, Titelbild).", x.label, x.nullified));
            }
        }
        if dry_run {
            db.exec("ROLLBACK", &params! {}).await?;
        } else {
            db.exec("COMMIT", &params! {}).await?;
            committed = true;
        }
        Ok::<(), ApiError>(())
    }
    .await;
    if let Err(e) = res {
        if db.in_tx() {
            let _ = db.exec("ROLLBACK", &params! {}).await;
        }
        if let Some(pg) = pg_db_error(&e) {
            let detail = pg.detail().map(|d| format!(" ({d})")).unwrap_or_default();
            let hint = match pg.code().code() {
                "23503" => " – ein Datensatz wird noch von anderen Daten verwendet, die nicht zu dieser Schule gehören (z. B. ein inzwischen umgesetztes Medium).",
                "23505" => " – ein eindeutiger Wert (z. B. Gerätename, Gruppenkennung) ist inzwischen anderweitig vergeben.",
                "55P03" => " – Daten sind gerade gesperrt; bitte später erneut versuchen.",
                _ => "",
            };
            return Err(format!("Die Wiederherstellung wurde abgebrochen, es wurde nichts geändert: {}{detail}{hint}", pg.message()));
        }
        return Err(err_text(&e));
    }
    let (mut rows, mut inserted, mut updated, mut deleted, mut unchanged, mut skipped) = (0i64, 0i64, 0i64, 0i64, 0i64, 0i64);
    for x in &reports {
        rows += x.rows;
        inserted += x.inserted;
        updated += x.updated;
        deleted += x.deleted;
        unchanged += x.unchanged;
        skipped += x.rejected + x.conflicts;
    }
    let mut out = Obj::new();
    out.insert("tenant".into(), json!(tenant_id));
    out.insert("dryRun".into(), json!(dry_run));
    out.insert("committed".into(), json!(committed));
    out.insert("durationMs".into(), json!(round_half_even(t0.elapsed().as_secs_f64() * 1000.0) as i64));
    out.insert("totals".into(), json!({ "rows": rows, "inserted": inserted, "updated": updated, "deleted": deleted, "unchanged": unchanged, "skipped": skipped }));
    out.insert("parts".into(), Value::Array(reports.iter().filter(|x| x.in_backup).map(|x| x.to_json()).collect()));
    out.insert("missingParts".into(), json!(reports.iter().filter(|x| !x.in_backup).map(|x| x.label.clone()).collect::<Vec<_>>()));
    out.insert("warnings".into(), json!(warnings));
    Ok(out)
}

// ---------------------------------------------------------------------------
// Revisionen im Speicherpfad
// ---------------------------------------------------------------------------

/// Get-TenantBackupRoot
pub fn get_tenant_backup_root(root: &str, tenant_id: &str) -> Result<PathBuf, String> {
    if !imatch(tenant_id, TENANT_ID_RX) {
        return Err("Ungültige Kennung der Schule.".into());
    }
    Ok(Path::new(root).join("mandanten").join(tenant_id))
}

/// Schule aus dem Namen einer Revision (Gruppe `t` von TenantRevRx)
pub fn revision_tenant(name: &str) -> Option<String> {
    rxi(TENANT_REV_RX).captures(name).and_then(|c| c.name("t")).map(|m| m.as_str().to_string())
}

fn manifest_is_tenant(m: &Obj, tenant_id: &str) -> bool {
    ps_eq(&ps_str(&oget(m, "scope")), "tenant") && ps_eq(&ps_str(&oget(m, "tenant").v("id")), tenant_id)
}

/// Get-TenantRevisions: Revisionen einer Schule, neueste zuerst
pub fn get_tenant_revisions(root: &str, tenant_id: &str) -> Result<Vec<Obj>, String> {
    let dir = get_tenant_backup_root(root, tenant_id)?;
    let mut list = Vec::new();
    if !dir.is_dir() {
        return Ok(list);
    }
    for name in list_dirs_matching(&dir, TENANT_REV_RX, false) {
        if !revision_tenant(&name).map(|t| ps_eq(&t, tenant_id)).unwrap_or(false) {
            continue;
        }
        let Some(m) = read_backup_manifest(&dir.join(&name)) else { continue };
        if !manifest_is_tenant(&m, tenant_id) {
            continue;
        }
        let rows: i64 = ps_array(&oget(&m, "parts")).iter().map(|p| ps_long0(&p.v("rows"))).sum();
        let checksum = oget(&m, "checksum");
        list.push(obj! {
            "name" => name, "scope" => "tenant", "tenant" => tenant_id, "createdAt" => manifest_iso(&oget(&m, "createdAt")),
            "kind" => ps_str(&oget(&m, "kind")), "startedBy" => ps_str(&oget(&m, "startedBy")), "description" => ps_str(&oget(&m, "description")),
            "bytes" => manifest_bytes(&m), "rows" => rows, "contents" => ps_array(&oget(&m, "contents")), "version" => ps_str(&oget(&m, "version")),
            "schemaVersion" => oget(&m, "schemaVersion"),
            "checksum" => if ps_bool(&checksum) { ps_str(&checksum) } else { get_revision_checksum(&ps_array(&oget(&m, "files"))) },
        });
    }
    Ok(list)
}

/// Get-TenantRevisionDir: Ordner und Manifest einer Revision dieser Schule
pub fn get_tenant_revision_dir(root: &str, tenant_id: &str, name: &str) -> Result<(PathBuf, Obj), String> {
    if !revision_tenant(name).map(|t| ps_eq(&t, tenant_id)).unwrap_or(false) {
        return Err("Diese Revision gehört nicht zu dieser Schule.".into());
    }
    let dir = get_tenant_backup_root(root, tenant_id)?.join(name);
    match read_backup_manifest(&dir) {
        Some(m) if manifest_is_tenant(&m, tenant_id) => Ok((dir, m)),
        _ => Err("Revision nicht gefunden.".into()),
    }
}

/// Remove-OldTenantRevisions: behält die neuesten `keep`; löscht zusätzlich Revisionen älter als `days` Tage (0 = aus). Die neueste bleibt
/// immer, ebenso die in `protect` genannten (z. B. die Revision, die gerade zurückgespielt wird).
pub fn remove_old_tenant_revisions(root: &str, tenant_id: &str, keep: i64, days: i64, protect: &[String]) -> Result<Vec<String>, String> {
    let mut removed = Vec::new();
    let revs = get_tenant_revisions(root, tenant_id)?;
    let limit = if days > 0 { Some(Utc::now() - CDuration::days(days)) } else { None };
    let troot = get_tenant_backup_root(root, tenant_id)?;
    for (i, r) in revs.iter().enumerate().skip(1) {
        let old = match limit {
            Some(l) => from_iso_utc(&r.s("createdAt")).map(|c| c < l).unwrap_or(false),
            None => false,
        };
        let name = r.s("name");
        if (i as i64 >= keep || old) && !ps_in(&name, protect) {
            match std::fs::remove_dir_all(troot.join(&name)) {
                Ok(()) => removed.push(name),
                Err(e) => crate::log_warn!("Sicherung: Revision {name} konnte nicht gelöscht werden: {e}"),
            }
        }
    }
    if troot.is_dir() {
        remove_stale_partials(&troot, r"^\.partial-bibliothek-");
    }
    Ok(removed)
}

/// New-RevisionZip: packt einen Sicherungsordner (mit Ordnernamen, ohne Kompression) als ZIP in eine temporäre Datei (für den Download)
pub async fn new_revision_zip(dir: &Path) -> Result<PathBuf, String> {
    let dir = dir.to_path_buf();
    tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
        let tmp = std::env::temp_dir().join(format!("sam-download-{}.zip", uuid::Uuid::new_v4().simple()));
        let r = (|| -> Result<(), String> {
            let base = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let file = std::fs::File::create(&tmp).map_err(|e| io_message(&e, &tmp))?;
            let mut zw = zip::ZipWriter::new(std::io::BufWriter::new(file));
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true);
            let mut stack: Vec<(PathBuf, String)> = vec![(dir.clone(), base.clone())];
            while let Some((d, prefix)) = stack.pop() {
                let mut entries: Vec<std::fs::DirEntry> = std::fs::read_dir(&d).map_err(|e| io_message(&e, &d))?.flatten().collect();
                entries.sort_by_key(|e| e.file_name());
                if entries.is_empty() {
                    zw.add_directory(format!("{prefix}/"), opts).map_err(|e| e.to_string())?;
                }
                for e in entries {
                    let p = e.path();
                    let name = format!("{prefix}/{}", e.file_name().to_string_lossy());
                    if p.is_dir() {
                        stack.push((p, name));
                    } else {
                        zw.start_file(name, opts).map_err(|x| x.to_string())?;
                        let mut f = std::fs::File::open(&p).map_err(|x| io_message(&x, &p))?;
                        std::io::copy(&mut f, &mut zw).map_err(|x| io_message(&x, &p))?;
                    }
                }
            }
            zw.finish().map_err(|e| e.to_string())?;
            Ok(())
        })();
        if let Err(e) = r {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(tmp)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// Einstellungen je Schule
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct TenantBackupSettings {
    pub tenant_id: String,
    pub own: bool,
    pub enabled: bool,
    pub mode: String,
    pub every_hours: i64,
    pub at_time: String,
    pub weekday: i64,
    pub keep_count: Option<i64>,
    pub keep_days: Option<i64>,
    pub effective_keep_count: i64,
    pub effective_keep_days: i64,
    pub contents: Vec<String>,
    pub schedule_since: String,
    pub updated_at: String,
    pub updated_by: String,
}

impl TenantBackupSettings {
    pub fn schedule(&self) -> Schedule {
        Schedule { enabled: self.enabled, mode: self.mode.clone(), every_hours: self.every_hours, at_time: self.at_time.clone(), weekday: self.weekday, schedule_since: self.schedule_since.clone() }
    }
    pub fn to_json(&self) -> Value {
        Value::Object(obj! {
            "tenantId" => self.tenant_id, "own" => self.own, "enabled" => self.enabled, "mode" => self.mode, "everyHours" => self.every_hours,
            "atTime" => self.at_time, "weekday" => self.weekday, "keepCount" => self.keep_count, "keepDays" => self.keep_days,
            "effectiveKeepCount" => self.effective_keep_count, "effectiveKeepDays" => self.effective_keep_days, "contents" => self.contents,
            "scheduleSince" => self.schedule_since, "updatedAt" => self.updated_at, "updatedBy" => self.updated_by,
        })
    }
}

/// Get-TenantBackupSettings (ohne eigene Einstellungen: täglich 03:00, alle Inhalte, Aufbewahrung des Schulträgers)
pub async fn get_tenant_backup_settings(db: &mut Db, tenant_id: &str) -> ApiResult<TenantBackupSettings> {
    let g = get_backup_settings(db).await?;
    let r = db
        .row(
            r#"
SELECT enabled, mode, every_hours, at_time, weekday, keep_count, keep_days, contents,
       to_char(schedule_since AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS schedule_since,
       to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS updated_at, updated_by
FROM backup_tenant_settings WHERE tenant_id = @t
"#,
            &params! {"t" => tenant_id},
        )
        .await?;
    let own = r.is_some();
    let mut contents: Vec<String> = if own {
        r.s("contents").split(',').map(|x| net_trim(x).to_string()).filter(|x| ps_in(x, TENANT_BACKUP_CONTENT_KEYS)).collect()
    } else {
        TENANT_BACKUP_CONTENT_KEYS.iter().map(|s| s.to_string()).collect()
    };
    if !ps_in("catalog", &contents) {
        contents.insert(0, "catalog".into());
    }
    let kc = if own && !r.is_null("keepCount") { Some(r.i("keepCount")) } else { None };
    let kd = if own && !r.is_null("keepDays") { Some(r.i("keepDays")) } else { None };
    Ok(TenantBackupSettings {
        tenant_id: tenant_id.to_string(),
        own,
        enabled: own && r.b("enabled"),
        mode: if own { r.s("mode") } else { "daily".into() },
        every_hours: if own { r.i("everyHours") } else { 24 },
        at_time: if own { r.s("atTime") } else { "03:00".into() },
        weekday: if own { r.i("weekday") } else { 1 },
        keep_count: kc,
        keep_days: kd,
        effective_keep_count: kc.unwrap_or(g.tenant_keep_count),
        effective_keep_days: kd.unwrap_or(g.tenant_keep_days),
        contents,
        schedule_since: if own { r.s("scheduleSince") } else { now_iso() },
        updated_at: if own { r.s("updatedAt") } else { String::new() },
        updated_by: if own { r.s("updatedBy") } else { String::new() },
    })
}

#[derive(Clone, Debug)]
pub struct TenantBackupSettingsInput {
    pub enabled: bool,
    pub mode: String,
    pub every_hours: i64,
    pub at_time: String,
    pub weekday: i64,
    pub keep_count: Option<i64>,
    pub keep_days: Option<i64>,
    pub contents: Vec<String>,
}

fn has_value(input: &Obj, key: &str) -> bool {
    match input.in_get(key) {
        None | Some(Value::Null) => false,
        Some(v) => !ps_str(&v).is_empty(),
    }
}

/// Read-TenantBackupSettingsInput (leere Aufbewahrung = Voreinstellung des Schulträgers)
pub fn read_tenant_backup_settings_input(input: &Obj) -> ApiResult<TenantBackupSettingsInput> {
    let enabled = get_in_bool(input, "enabled");
    let mode = get_in_str(input, "mode", 10, true, "Intervall")?;
    if !ps_in(&mode, &["hours", "daily", "weekly"]) {
        stop_api!(400, "Das Intervall muss „alle n Stunden“, „täglich“ oder „wöchentlich“ sein.");
    }
    let every_hours = get_in_int(input, "everyHours", 1, 168, 24, "Stunden zwischen den Sicherungen")?;
    let mut at_time = get_in_str(input, "atTime", 5, false, "Uhrzeit")?;
    if at_time.is_empty() {
        at_time = "03:00".into();
    }
    if !imatch(&at_time, AT_TIME_RX) {
        stop_api!(400, "Die Uhrzeit muss im Format HH:MM angegeben werden (z. B. 03:00).");
    }
    let weekday = get_in_int(input, "weekday", 1, 7, 1, "Wochentag")?;
    let keep_count = if has_value(input, "keepCount") { Some(get_in_int(input, "keepCount", 1, 365, 14, "Anzahl aufbewahrter Revisionen")?) } else { None };
    let keep_days = if has_value(input, "keepDays") { Some(get_in_int(input, "keepDays", 0, 3650, 0, "Aufbewahrung in Tagen")?) } else { None };
    let raw = input.in_get("contents").unwrap_or(Value::Null);
    let items = match as_enumerable(&raw) {
        Some(i) => i,
        None => stop_api!(400, "Bitte wählen Sie die Inhalte der Sicherung aus."),
    };
    let mut set: Vec<String> = Vec::new();
    for x in items {
        let k = net_trim(&ps_str(&x)).to_string();
        if !ps_in(&k, TENANT_BACKUP_CONTENT_KEYS) {
            stop_api!(400, format!("Unbekannter Inhalt '{k}'."));
        }
        if !set.contains(&k) {
            set.push(k);
        }
    }
    if !set.iter().any(|k| k == "catalog") {
        set.insert(0, "catalog".into());
    }
    let contents = TENANT_BACKUP_CONTENT_KEYS.iter().filter(|k| set.iter().any(|s| s == *k)).map(|k| k.to_string()).collect();
    Ok(TenantBackupSettingsInput { enabled, mode, every_hours, at_time, weekday, keep_count, keep_days, contents })
}

/// Save-TenantBackupSettings
pub async fn save_tenant_backup_settings(db: &mut Db, tenant_id: &str, s: &TenantBackupSettingsInput, by: &str) -> ApiResult<()> {
    let cur = get_tenant_backup_settings(db, tenant_id).await?;
    let changed = !cur.own || cur.enabled != s.enabled || !ps_eq(&cur.mode, &s.mode) || cur.every_hours != s.every_hours || !ps_eq(&cur.at_time, &s.at_time) || cur.weekday != s.weekday;
    db.exec(
        r#"
INSERT INTO backup_tenant_settings AS b (tenant_id, enabled, mode, every_hours, at_time, weekday, keep_count, keep_days, contents, schedule_since, updated_at, updated_by)
VALUES (@t, @en, @mode, @eh, @at, @wd, @kc::integer, @kd::integer, @c, now(), now(), @by)
ON CONFLICT (tenant_id) DO UPDATE SET enabled = EXCLUDED.enabled, mode = EXCLUDED.mode, every_hours = EXCLUDED.every_hours, at_time = EXCLUDED.at_time,
    weekday = EXCLUDED.weekday, keep_count = EXCLUDED.keep_count, keep_days = EXCLUDED.keep_days, contents = EXCLUDED.contents,
    schedule_since = CASE WHEN @changed THEN now() ELSE b.schedule_since END, updated_at = now(), updated_by = EXCLUDED.updated_by
"#,
        &params! {
            "t" => tenant_id, "en" => s.enabled, "mode" => s.mode.as_str(), "eh" => s.every_hours as i32, "at" => s.at_time.as_str(), "wd" => s.weekday as i32,
            "kc" => s.keep_count.map(|v| v as i32), "kd" => s.keep_days.map(|v| v as i32), "c" => s.contents.join(","), "changed" => changed, "by" => by,
        },
    )
    .await?;
    Ok(())
}

/// Get-TenantBackupLastRun
pub async fn get_tenant_backup_last_run(db: &mut Db, tenant_id: &str, operation: &str) -> ApiResult<Option<Obj>> {
    db.row(
        r#"
SELECT id, to_char(started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS started_at,
       to_char(finished_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS finished_at,
       kind, started_by, status, message, folder, size_bytes, contents, operation, description, checksum
FROM backup_runs WHERE scope = 'tenant' AND tenant_id = @t AND operation = @op ORDER BY started_at DESC, id DESC LIMIT 1
"#,
        &params! {"t" => tenant_id, "op" => operation},
    )
    .await
}

// ---------------------------------------------------------------------------
// Läufe (im Hintergrund über start_backup_job)
// ---------------------------------------------------------------------------

async fn tenant_audit(db: &mut Db, actor: &str, tenant_id: &str, action: &str, target: Option<&str>, details: Value) -> ApiResult<()> {
    db.exec(
        "INSERT INTO audit_log (actor, tenant_id, action, target, details) VALUES (@a, @t, @ac, @n::text, @d::jsonb)",
        &params! {"a" => actor, "t" => tenant_id, "ac" => action, "n" => target.map(|s| s.to_string()), "d" => crate::http::response::json_text(&details)},
    )
    .await?;
    Ok(())
}

struct TenantRunState {
    run_id: i64,
    partial: Option<PathBuf>,
}

async fn tenant_backup_inner(
    db: &mut Db,
    tenant_id: &str,
    kind: &str,
    started_by: &str,
    description: &str,
    contents: Option<Vec<String>>,
    protect: &[String],
    t0: DateTime<Utc>,
    rs: &mut TenantRunState,
) -> Result<RunResult, String> {
    let e = |x: ApiError| err_text(&x);
    let ten = db.row("SELECT id, name, short_name FROM tenants WHERE id = @t", &params! {"t" => tenant_id}).await.map_err(e)?;
    let Some(ten) = ten else { return Err(format!("Schule '{tenant_id}' nicht gefunden.")) };
    let short = ten.s("shortName");
    let ts = get_tenant_backup_settings(db, tenant_id).await.map_err(e)?;
    let contents = match contents {
        Some(c) if !c.is_empty() => c,
        _ => ts.contents.clone(),
    };
    let g = get_backup_settings(db).await.map_err(e)?;
    rs.run_id = db
        .scalar_i64(
            "INSERT INTO backup_runs (kind, started_by, status, path, contents, scope, tenant_id, operation, description) VALUES (@k, @b, 'running', @p, @c, 'tenant', @t, 'backup', @d) RETURNING id",
            &params! {"k" => kind, "b" => started_by, "p" => g.effective_path.as_str(), "c" => contents.join(","), "t" => tenant_id, "d" => description},
        )
        .await
        .map_err(e)?;
    set_phase(format!("Schule {short}: Speicherpfad prüfen …"));
    let target = test_backup_target(&g.path).await;
    if !target.b("ok") {
        return Err(target.s("message"));
    }
    let target_path = target.s("path");
    let troot = get_tenant_backup_root(&target_path, tenant_id)?;
    std::fs::create_dir_all(&troot).map_err(|x| io_message(&x, &troot))?;
    let name = free_folder_name(&troot, &format!("bibliothek-{tenant_id}-"), &t0.with_timezone(&Local)).await?;
    let final_dir = troot.join(&name);
    let partial = troot.join(format!(".partial-{name}"));
    std::fs::create_dir_all(&partial).map_err(|x| io_message(&x, &partial))?;
    rs.partial = Some(partial.clone());
    let (parts, files) = {
        let mut exp = crate::state::db().await.map_err(e)?;
        export_tenant_data(&mut exp, tenant_id, &partial, &contents).await?
    };
    set_phase(format!("Schule {short}: Prüfsummen und Manifest …"));
    let checksum = get_revision_checksum(&files);
    let schema = db.scalar("SELECT max(version) FROM schema_version", &params! {}).await.map_err(e)?.to_json();
    let mut manifest = obj! { "app" => "Bibliothek", "format" => 2, "scope" => "tenant" };
    manifest.insert("tenant".into(), json!({ "id": tenant_id, "name": ten.s("name"), "shortName": short }));
    manifest.insert("version".into(), json!(st().app_version));
    manifest.insert("schemaVersion".into(), schema);
    manifest.insert("createdAt".into(), json!(to_iso_utc(&t0)));
    manifest.insert("host".into(), json!(host_name()));
    manifest.insert("kind".into(), json!(kind));
    manifest.insert("startedBy".into(), json!(started_by));
    manifest.insert("description".into(), json!(description));
    manifest.insert("contents".into(), json!(contents));
    manifest.insert("parts".into(), Value::Array(parts.clone()));
    manifest.insert("files".into(), Value::Array(files.clone()));
    manifest.insert("checksum".into(), json!(checksum));
    manifest.insert("durationSeconds".into(), json!(elapsed_seconds(&t0)));
    write_manifest(&partial.join("manifest.json"), &Value::Object(manifest))?;
    std::fs::rename(&partial, &final_dir).map_err(|x| io_message(&x, &partial))?;
    rs.partial = None;
    let bytes: i64 = files.iter().map(|f| ps_long0(&f.v("bytes"))).sum();
    let rows: i64 = parts.iter().map(|p| ps_long0(&p.v("rows"))).sum();
    set_phase(format!("Schule {short}: alte Revisionen aufräumen …"));
    let removed = match remove_old_tenant_revisions(&target_path, tenant_id, ts.effective_keep_count, ts.effective_keep_days, protect) {
        Ok(r) => r,
        Err(m) => {
            crate::log_warn!("Sicherung ({tenant_id}): Aufräumen fehlgeschlagen: {m}");
            vec![]
        }
    };
    let mut msg = format!("{rows} Datensätze, {}", format_backup_size(bytes));
    if !removed.is_empty() {
        msg.push_str(&format!("; {} ältere Revision(en) gelöscht", removed.len()));
    }
    db.exec(
        "UPDATE backup_runs SET status = @s, finished_at = now(), message = @m, folder = @f, size_bytes = @b, checksum = @c WHERE id = @id",
        &params! {"s" => "ok", "m" => msg.as_str(), "f" => name.as_str(), "b" => bytes, "c" => checksum.as_str(), "id" => rs.run_id},
    )
    .await
    .map_err(e)?;
    tenant_audit(db, started_by, tenant_id, "backup.tenant.run", Some(&name), json!({ "kind": kind, "bytes": bytes, "contents": contents, "description": description, "checksum": checksum }))
        .await
        .map_err(e)?;
    crate::log_info!("Sicherung der Schule {tenant_id} abgeschlossen: {name} ({msg}).");
    Ok(RunResult { ok: true, folder: name, bytes, message: msg, removed, checksum, report: Value::Null })
}

/// Invoke-TenantBackupRun: sichert eine Schule. Rückgabe: ok, folder, bytes, message, checksum
pub async fn invoke_tenant_backup_run(tenant_id: &str, kind: &str, started_by: &str, description: &str, contents: Option<Vec<String>>, protect: &[String]) -> RunResult {
    let t0 = Utc::now();
    let mut db = match crate::state::db().await {
        Ok(d) => d,
        Err(e) => {
            let m = err_text(&e);
            crate::log_error!("Sicherung der Schule {tenant_id} fehlgeschlagen: {m}");
            return RunResult::fail(m);
        }
    };
    let mut rs = TenantRunState { run_id: 0, partial: None };
    match tenant_backup_inner(&mut db, tenant_id, kind, started_by, description, contents, protect, t0, &mut rs).await {
        Ok(r) => r,
        Err(err) => {
            let err = cut_message(&err, 800);
            if let Some(p) = rs.partial.take() {
                let _ = std::fs::remove_dir_all(p);
            }
            if rs.run_id > 0 {
                let _ = db.exec("UPDATE backup_runs SET status = 'failed', finished_at = now(), message = @m WHERE id = @id", &params! {"m" => err.as_str(), "id" => rs.run_id}).await;
            }
            let _ = tenant_audit(&mut db, started_by, tenant_id, "backup.tenant.failed", None, json!({ "kind": kind, "message": err })).await;
            crate::log_error!("Sicherung der Schule {tenant_id} fehlgeschlagen: {err}");
            RunResult { ok: false, message: err, ..Default::default() }
        }
    }
}

async fn tenant_restore_inner(db: &mut Db, tenant_id: &str, name: &str, started_by: &str, dry_run: bool, description: &str, op: &str, run_id: &mut i64) -> Result<RunResult, String> {
    let e = |x: ApiError| err_text(&x);
    let g = get_backup_settings(db).await.map_err(e)?;
    let root = resolve_backup_path(&g.path)?;
    let (dir, manifest) = get_tenant_revision_dir(&root, tenant_id, name)?;
    let contents: Vec<String> = ps_array(&oget(&manifest, "contents")).iter().map(ps_str).collect();
    *run_id = db
        .scalar_i64(
            "INSERT INTO backup_runs (kind, started_by, status, path, contents, scope, tenant_id, operation, description, folder) VALUES ('manual', @b, 'running', @p, @c, 'tenant', @t, @op, @d, @f) RETURNING id",
            &params! {"b" => started_by, "p" => root.as_str(), "c" => contents.join(","), "t" => tenant_id, "op" => op, "d" => description, "f" => name},
        )
        .await
        .map_err(e)?;
    set_phase("Prüfsummen der Revision prüfen …");
    let chk = test_revision_files(&dir, &manifest).await;
    if !chk.b("ok") {
        let problems: Vec<String> = as_list(&chk.v("problems")).iter().map(ps_str).collect();
        return Err(format!("Die Revision ist beschädigt oder verändert: {}", problems.join("; ")));
    }
    let mut pre_folder = String::new();
    if !dry_run {
        set_phase("Sicherung des aktuellen Stands vor der Wiederherstellung …");
        let created = from_iso_utc(&manifest_iso(&oget(&manifest, "createdAt"))).map(|d| d.with_timezone(&Local).format("%d.%m.%Y %H:%M").to_string()).unwrap_or_default();
        // Die zurückzuspielende Revision darf dabei nicht der Aufbewahrung zum Opfer fallen
        let all: Vec<String> = TENANT_BACKUP_CONTENT_KEYS.iter().map(|s| s.to_string()).collect();
        let pre = invoke_tenant_backup_run(tenant_id, "pre-restore", started_by, &format!("Automatisch vor Wiederherstellung der Revision vom {created}"), Some(all), &[name.to_string()]).await;
        if !pre.ok {
            return Err(format!("Die Sicherung vor der Wiederherstellung ist fehlgeschlagen; es wurde nichts zurückgespielt: {}", pre.message));
        }
        pre_folder = pre.folder;
    }
    let mut rep = {
        let mut work = crate::state::db().await.map_err(e)?;
        import_tenant_data(&mut work, &dir, &manifest, tenant_id, dry_run).await?
    };
    rep.insert("revision".into(), json!(name));
    rep.insert("revisionCreatedAt".into(), json!(manifest_iso(&oget(&manifest, "createdAt"))));
    rep.insert("preRestore".into(), json!(pre_folder));
    let t = oget(&rep, "totals");
    let mut msg = format!(
        "{} neu, {} geändert, {} gelöscht, {} unverändert, {} übersprungen",
        ps_long0(&t.v("inserted")),
        ps_long0(&t.v("updated")),
        ps_long0(&t.v("deleted")),
        ps_long0(&t.v("unchanged")),
        ps_long0(&t.v("skipped"))
    );
    if dry_run {
        msg = format!("Vorschau: {msg}");
    }
    db.exec(
        "UPDATE backup_runs SET status = 'ok', finished_at = now(), message = @m, checksum = @c WHERE id = @id",
        &params! {"m" => msg.as_str(), "c" => chk.s("checksum"), "id" => *run_id},
    )
    .await
    .map_err(e)?;
    let action = if dry_run { "backup.tenant.preview" } else { "backup.tenant.restore" };
    tenant_audit(db, started_by, tenant_id, action, Some(name), json!({ "totals": t, "preRestore": pre_folder, "description": description })).await.map_err(e)?;
    if !dry_run {
        crate::log_info!("Schule {tenant_id} aus Revision {name} wiederhergestellt ({msg}).");
    }
    Ok(RunResult { ok: true, message: msg, report: Value::Object(rep), ..Default::default() })
}

/// Invoke-TenantRestoreRun: Vorschau (`dry_run`) oder Wiederherstellung einer Revision. Vor der echten Wiederherstellung wird automatisch
/// eine Revision des aktuellen Stands angelegt.
pub async fn invoke_tenant_restore_run(tenant_id: &str, name: &str, started_by: &str, dry_run: bool, description: &str) -> RunResult {
    let op = if dry_run { "preview" } else { "restore" };
    let mut db = match crate::state::db().await {
        Ok(d) => d,
        Err(e) => {
            let m = err_text(&e);
            crate::log_error!("Wiederherstellung ({op}) der Schule {tenant_id} aus {name} fehlgeschlagen: {m}");
            return RunResult::fail(m);
        }
    };
    let mut run_id = 0i64;
    match tenant_restore_inner(&mut db, tenant_id, name, started_by, dry_run, description, op, &mut run_id).await {
        Ok(r) => r,
        Err(err) => {
            let err = cut_message(&err, 1200);
            if run_id > 0 {
                let _ = db.exec("UPDATE backup_runs SET status = 'failed', finished_at = now(), message = @m WHERE id = @id", &params! {"m" => err.as_str(), "id" => run_id}).await;
            }
            let _ = tenant_audit(&mut db, started_by, tenant_id, &format!("backup.tenant.{op}.failed"), Some(name), json!({ "message": err })).await;
            crate::log_error!("Wiederherstellung ({op}) der Schule {tenant_id} aus {name} fehlgeschlagen: {err}");
            RunResult { ok: false, message: err, report: Value::Null, ..Default::default() }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(name: &str) -> Value {
        json!({ "name": name, "sha256": "AB", "bytes": 3 })
    }

    #[test]
    fn checksum_orders() {
        let files = vec![f("data/tenant.jsonl.gz"), f("data/tenant_kind_days.jsonl.gz"), f("data/items.jsonl.gz"), f("data/item_groups.jsonl.gz")];
        let icu = get_revision_checksum_ordered(&files, NameOrder::Icu);
        let ord = get_revision_checksum_ordered(&files, NameOrder::Ordinal);
        assert_ne!(icu, ord);
        assert_eq!(match_revision_checksum(&files, &ord.to_uppercase()), Some(ord.clone()));
        assert_eq!(match_revision_checksum(&files, &icu), Some(icu.clone()));
        assert_eq!(match_revision_checksum(&files, "00"), None);
        // ICU: „_“ vor „.“; Satzzeichen vor Buchstaben
        assert_eq!(name_cmp("tenant_kind_days", "tenant.x", NameOrder::Icu), std::cmp::Ordering::Less);
        assert_eq!(name_cmp("item_groups", "items", NameOrder::Icu), std::cmp::Ordering::Less);
        assert_eq!(name_cmp("config/a", "database.dump", NameOrder::Icu), std::cmp::Ordering::Less);
        // Inhalt einer Zeile: „name sha256 bytes“ mit kleingeschriebener Prüfsumme
        use sha2::{Digest, Sha256};
        assert_eq!(get_revision_checksum(&[f("a")]), hex::encode(Sha256::digest(b"a ab 3")));
    }

    #[test]
    fn revision_names() {
        assert_eq!(revision_tenant("bibliothek-gs-nord-20261208-101500").as_deref(), Some("gs-nord"));
        assert_eq!(revision_tenant("bibliothek-20261208-101500"), None);
        assert!(get_tenant_backup_root("/x", "../a").is_err());
        assert_eq!(TENANT_PART_DEFS.len(), 23);
        assert_eq!(expand_tenant_sql(TENANT_PART_DEFS[0].scope, "x"), "x.id = @t");
    }
}
