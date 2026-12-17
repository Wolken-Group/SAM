//! Einstellungen im Webinterface (Settings.ps1): Felder, Werte aus der Datenbank (app_settings/app_secrets),
//! Gesamtprüfung (Test-BibConfig) und die API der Seiten „Einstellungen“ und „Datenquellen“.
//!
//! Reihenfolge: eingebaute Standardwerte < Datenbank. Database.* kommt nur aus den Umgebungsvariablen BIBLIOTHEK_DB_*.

use crate::config::{cfg_at, cfg_b, cfg_find, cfg_i, cfg_remove, cfg_s, cfg_set, convert_ad_server_list, get_ad_server_edit_list, get_ad_server_list, read_app_config, split_ad_host_port, test_ad_enabled};
use crate::db::Db;
use crate::error::{api, ApiResult};
use crate::http::{Reply, Req};
use crate::log::len_utf16;
use crate::state::st;
use crate::util::*;
use once_cell::sync::Lazy;
use serde_json::{json, Value};
use std::path::Path;

// ---------------------------------------------------------------------------
// Felder
// ---------------------------------------------------------------------------
/// Feld: P = Pfad, T = Typ, L = Bezeichnung, H = Hilfe, R = Neustart nötig, Hd = ausgeblendet, Ro = schreibgeschützt,
/// Min/Max (int; Max = Länge bei string/secret), O = Optionen, Rx = Muster, E = leer erlaubt
#[derive(Debug, Clone)]
pub struct FieldDef {
    pub p: &'static str,
    pub t: &'static str,
    pub l: &'static str,
    pub h: Option<&'static str>,
    pub r: bool,
    pub hd: bool,
    pub ro: bool,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub o: &'static [(&'static str, &'static str)],
    pub rx: Option<&'static str>,
    pub e: bool,
}

impl FieldDef {
    fn h(mut self, h: &'static str) -> Self {
        self.h = Some(h);
        self
    }
    fn r(mut self) -> Self {
        self.r = true;
        self
    }
    fn hd(mut self) -> Self {
        self.hd = true;
        self
    }
    fn ro(mut self) -> Self {
        self.ro = true;
        self
    }
    fn mm(mut self, min: i64, max: i64) -> Self {
        self.min = Some(min);
        self.max = Some(max);
        self
    }
    fn max(mut self, max: i64) -> Self {
        self.max = Some(max);
        self
    }
    fn o(mut self, o: &'static [(&'static str, &'static str)]) -> Self {
        self.o = o;
        self
    }
    fn rx(mut self, rx: &'static str) -> Self {
        self.rx = Some(rx);
        self
    }
    fn e(mut self) -> Self {
        self.e = true;
        self
    }
}

fn f(p: &'static str, t: &'static str, l: &'static str) -> FieldDef {
    FieldDef { p, t, l, h: None, r: false, hd: false, ro: false, min: None, max: None, o: &[], rx: None, e: false }
}

pub struct Section {
    pub id: &'static str,
    pub page: &'static str,
    pub title: &'static str,
    pub note: Option<&'static str>,
    pub fields: Vec<FieldDef>,
}

fn sec(id: &'static str, page: &'static str, title: &'static str, note: Option<&'static str>, fields: Vec<FieldDef>) -> Section {
    Section { id, page, title, note, fields }
}

const RX_ENV: &str = "^[A-Za-z_][A-Za-z0-9_]*$";
const RX_ENV_OPT: &str = "^([A-Za-z_][A-Za-z0-9_]*)?$";
const RX_URL_OPT: &str = r"^(https?://\S+)?$";
const RX_DBNAME: &str = "^[A-Za-z0-9_][A-Za-z0-9_.-]*$";

pub static SETTINGS_SECTIONS: Lazy<Vec<Section>> = Lazy::new(|| {
    vec![
        sec("server", "settings", "Server und Anmeldung", None, vec![
            f("Server.Prefix", "list", "Adressen, an denen der Server lauscht").h("Eine Adresse je Zeile, z. B. http://127.0.0.1:8080/ (TLS übernimmt nginx).").r().rx("^http://.+/$"),
            f("Server.Workers", "int", "Gleichzeitige Anfragen (Worker)").mm(1, 64).r(),
            f("Server.SessionMinutes", "int", "Höchstdauer einer Anmeldung (Minuten)").mm(10, 10080),
            f("Server.SessionIdleMinutes", "int", "Abmeldung nach Untätigkeit (Minuten)").mm(5, 1440),
            f("Server.TrustProxy", "bool", "Angaben des Proxys (nginx) zur Client-Adresse vertrauen").h("Nur einschalten, wenn der Server ausschließlich über nginx auf demselben Rechner erreichbar ist."),
            f("Server.LoginMaxFailuresUser", "int", "Fehlversuche je Benutzername bis zur Sperre (15 Minuten)").mm(3, 50),
            f("Server.LoginMaxFailuresIp", "int", "Fehlversuche je IP-Adresse bis zur Sperre (15 Minuten)").h("Hinter dem NAT einer Schule teilen sich alle Geräte eine Adresse – nicht zu niedrig wählen.").mm(20, 10000),
        ]),
        sec("database", "settings", "Datenbank", Some("Diese Angaben braucht der Server, um die Datenbank überhaupt zu erreichen – sie stehen deshalb in Umgebungsvariablen (Umgebungsdatei bibliothek.env bzw. secrets.env: BIBLIOTHEK_DB_HOST, BIBLIOTHEK_DB_PORT, BIBLIOTHEK_DB_NAME, BIBLIOTHEK_DB_USER, BIBLIOTHEK_DB_SSLMODE, BIBLIOTHEK_DB_POOL) und lassen sich hier nicht ändern (Änderung dort, danach Neustart). Das Kennwort steht ebenfalls in der Umgebungsdatei (Name der Variablen unten)."), vec![
            f("Database.Host", "string", "Server").max(255).r().ro(),
            f("Database.Port", "int", "Port").mm(1, 65535).r().ro(),
            f("Database.Name", "string", "Datenbank").max(63).r().rx(RX_DBNAME).ro(),
            f("Database.User", "string", "Benutzer").max(63).r().rx(RX_DBNAME).ro(),
            f("Database.PasswordEnv", "string", "Umgebungsvariable mit dem Kennwort").max(100).r().rx(RX_ENV).ro(),
            f("Database.MaxPoolSize", "int", "Höchstzahl gleichzeitiger Verbindungen").mm(5, 500).r().ro(),
            f("Database.SslMode", "enum", "Verschlüsselung").r().o(&[("Disable", "aus"), ("Allow", "wenn der Server es verlangt"), ("Prefer", "wenn möglich (Standard)"), ("Require", "immer"), ("VerifyCA", "immer, Zertifikat prüfen"), ("VerifyFull", "immer, Zertifikat und Namen prüfen")]).ro(),
        ]),
        sec("ad", "settings", "Active Directory", Some("Das Kennwort des Dienstkontos steht in der Umgebungsdatei (Name der Variablen unten). Falsche Angaben verhindern die Anmeldung – nach dem Speichern bitte mit einem zweiten Browser die Anmeldung prüfen, bevor Sie sich abmelden."), vec![
            f("Auth.Ad.Host", "string", "Domänencontroller (bis 18.0)").max(1000).e().hd().h("Leer = kein Active Directory. Mehrere Server mit Komma trennen."),
            f("Auth.Ad.Servers", "adservers", "Domänencontroller (Reihenfolge = Priorität)").h("Oben steht der bevorzugte Server. Fällt er aus (keine Verbindung, Zeitüberschreitung, TLS-Fehler), nimmt S.A.M. den nächsten; ein falsches Kennwort führt nie zum Wechsel. Port und Verschlüsselung leer = gemeinsame Werte darunter. Keine Zeile = kein Active Directory: Anmeldung nur mit lokalen Konten (Schulträger → Benutzerkonten)."),
            f("Auth.Ad.Port", "int", "Port (gemeinsam für alle Server ohne eigenen Port)").mm(1, 65535).h("636 = LDAPS, 389 = LDAP (mit STARTTLS)"),
            f("Auth.Ad.UseSsl", "bool", "LDAPS (verschlüsselt ab Verbindungsaufbau; gemeinsam)"),
            f("Auth.Ad.UseStartTls", "bool", "STARTTLS (bei Port 389; gemeinsam)"),
            f("Auth.Ad.ConnectTimeoutSeconds", "int", "Zeitlimit Verbindungsaufbau je Server (Sekunden)").mm(1, 60).h("Antwortet ein Server so lange nicht, kommt der nächste dran. Klein halten (2–5 Sekunden), sonst wartet die Anmeldung bei einem Ausfall entsprechend."),
            f("Auth.Ad.FailoverHoldSeconds", "int", "Ausgefallenen Server überspringen für … Sekunden").mm(0, 3600).h("Danach versucht S.A.M. wieder zuerst den bevorzugten Server. 0 = nicht merken (jede Verbindung beginnt oben)."),
            f("Auth.Ad.HealthCheckSeconds", "int", "Domänencontroller im Hintergrund prüfen alle … Sekunden").mm(0, 3600).h("Für die Warnleiste „Active Directory nicht erreichbar“: S.A.M. prüft jeden Server (Verbindung, Verschlüsselung, Anmeldung des Dienstkontos). 0 = aus (dann zählen nur echte Anmeldungen und der Abgleich); Werte unter 30 gelten als 30."),
            f("Auth.Ad.BaseDn", "string", "Basis-DN").max(500).e(),
            f("Auth.Ad.BindUser", "string", "Dienstkonto (DN)").max(500).e(),
            f("Auth.Ad.BindPasswordEnv", "string", "Umgebungsvariable mit dem Kennwort des Dienstkontos").max(100).rx(RX_ENV),
            f("Auth.Ad.AdminGroupDn", "string", "AD-Gruppe der Schulträger-Administration (DN)").max(500).e().h("Weitere Administratoren verwalten Sie unter „Administratoren“."),
            f("Auth.Ad.AdminUsers", "list", "Feste Schulträger-Administratoren (Anmeldenamen)").h("Ein Anmeldename je Zeile.").rx("^[A-Za-z0-9][A-Za-z0-9._@-]{0,63}$"),
            f("Auth.Ad.AdminGroupMaxMembers", "int", "Höchstzahl Mitglieder einer Administratoren-Gruppe").mm(1, 1000),
            f("Auth.Ad.BrowseRoots", "list", "Zusätzliche OUs für den Verzeichnis-Browser der Bibliotheksadmins").h("Ein DN je Zeile, z. B. eine gemeinsame Gruppen-OU.").rx("^[A-Za-z]+=.+"),
            f("Auth.Ad.SyncIntervalMinutes", "int", "AD-Abgleich alle … Minuten").mm(5, 1440),
            f("Auth.Ad.TimeoutSeconds", "int", "Zeitlimit je Anfrage (Sekunden)").mm(1, 120),
            f("Auth.Ad.Cleanup.Enabled", "bool", "Konten, die im AD fehlen, automatisch löschen (nie mit offenen Ausleihen)"),
            f("Auth.Ad.Cleanup.GraceDays", "int", "Karenzzeit bis zum Löschen (Tage)").mm(0, 365),
            f("Auth.Ad.Cleanup.MaxRemovalPercent", "int", "Schutzgrenze: höchstens … % der Konten auf einmal").mm(1, 100),
        ]),
        sec("mail", "settings", "E-Mail", Some("Das Kennwort des SMTP-Kontos steht in der Umgebungsdatei (Name der Variablen unten)."), vec![
            f("Mail.Mode", "enum", "Versand").o(&[("Off", "aus"), ("Smtp", "über einen SMTP-Server"), ("Pickup", "als Dateien in einen Ordner (zum Ausprobieren)")]),
            f("Mail.Host", "string", "SMTP-Server").max(255).e(),
            f("Mail.Port", "int", "Port").mm(1, 65535),
            f("Mail.Security", "enum", "Verschlüsselung").o(&[("StartTls", "STARTTLS (empfohlen, Port 587)"), ("None", "keine")]),
            f("Mail.User", "string", "Benutzer (leer = ohne Anmeldung)").max(254).e(),
            f("Mail.PasswordEnv", "string", "Umgebungsvariable mit dem Kennwort").max(100).rx(RX_ENV),
            f("Mail.From", "string", "Absenderadresse").max(254).e(),
            f("Mail.FromName", "string", "Absendername").max(120).e(),
            f("Mail.ReplyTo", "string", "Antwortadresse (optional)").max(254).e(),
            f("Mail.BaseUrl", "string", "Adresse von S.A.M. für Links in den Mails").max(300).e().rx(RX_URL_OPT),
            f("Mail.PickupDirectory", "string", "Ordner für Mail-Dateien (Versand „Pickup“)").max(500).e(),
            f("Mail.DailyRunHour", "int", "Erinnerungen täglich ab … Uhr").mm(0, 23),
            f("Mail.MaxAttempts", "int", "Versuche je Mail").mm(1, 20),
            f("Mail.BatchSize", "int", "Mails je Durchgang").mm(1, 500),
            f("Mail.KeepDays", "int", "Versandprotokoll aufbewahren (Tage)").mm(1, 3650),
            f("Mail.TimeoutSeconds", "int", "Zeitlimit je Verbindung (Sekunden)").mm(5, 300),
        ]),
        sec("backup", "settings", "Sicherung", Some("Zeitplan und Speicherort der automatischen Sicherung stellen Sie auf der Seite „Sicherung“ ein; hier stehen die Grundeinstellungen."), vec![
            f("Backup.DefaultPath", "string", "Speicherpfad, solange auf der Seite „Sicherung“ keiner gesetzt ist").max(500).e(),
            f("Backup.PgDumpPath", "string", "Ordner oder Datei von pg_dump (leer = im Suchpfad)").max(500).e(),
            f("Backup.AllowedRoots", "list", "Erlaubte Speicherorte").h("Ein Ordner je Zeile; leer = keine Einschränkung."),
            f("Backup.TimeoutMinutes", "int", "Abbruch von pg_dump nach … Minuten").mm(5, 1440),
            f("Backup.RetryMinutes", "int", "Wiederholung nach Fehlschlag nach … Minuten").mm(5, 1440),
            f("Backup.MaxRetries", "int", "Wiederholungen").mm(0, 10),
        ]),
        sec("branding", "settings", "Erscheinungsbild", Some("Farbe und Logo der einzelnen Schulen stellen Sie unter „Schulen“ ein."), vec![
            f("Branding.Title", "string", "Zusätzliche Zeile auf der Anmeldeseite (z. B. Name des Schulträgers)").max(80).h("„S.A.M.“ (Vorgabe) zeigt keine zusätzliche Zeile."),
            f("Branding.Subtitle", "string", "Untertitel (Anmeldeseite, Browser-Tab)").max(80).e(),
            f("Branding.LogoFile", "string", "Logo des Schulträgers (Dateipfad auf dem Server)").max(500).e().h(".svg, .png, .jpg oder .webp, höchstens 512 KB; ersetzt das Buch-Symbol in Kopfzeile und Anmeldeseite. Relativ = zum Programmordner."),
        ]),
        sec("update", "update", "Einstellungen", None, vec![
            f("Update.Repository", "repo", "GitHub-Repository der Updates (Besitzer/Name)").max(201).h("Aus den Releases dieses Repositorys holt der Server neue Versionen und installiert sie mit root-Rechten – nur ein Repository eintragen, dem Sie vertrauen. Auch die Adresse (https://github.com/Besitzer/Name) wird angenommen. Der Zugriffsschlüssel unten muss Leserecht auf dieses Repository haben. Steht BIBLIOTHEK_UPDATE_REPO in der Umgebungsdatei, gilt dieser Wert und das Feld ist gesperrt."),
            f("Update.AutoCheck", "bool", "Automatisch nach neuen Versionen suchen"),
            f("Update.CheckIntervalHours", "int", "Suchen alle … Stunden").mm(1, 168),
            f("Update.AutoInstall", "bool", "Updates automatisch installieren").h("Eine neue Version wird ohne Rückfrage installiert; der Dienst startet dabei neu. Schlägt das fehl, kommt die vorherige Version zurück und diese Version wird nicht erneut versucht."),
            f("Update.InstallTime", "time", "Automatisch installieren ab … Uhr").h("Innerhalb einer Stunde ab dieser Zeit (Ortszeit des Servers)."),
            f("Update.Prerelease", "bool", "Auch Vorabversionen anbieten"),
            f("Update.Token", "secret", "GitHub-Zugriffsschlüssel (Token)").max(255).rx("^[A-Za-z0-9_.-]+$").h("Fine-grained Personal Access Token, nur für das Update-Repository, Berechtigung „Contents: Read-only“. Wird nie wieder angezeigt und steht nicht in den Sicherungen."),
        ]),
        sec("library", "settings", "Ausleihe und Bestand", None, vec![
            f("Library.InventoryPrefix", "string", "Präfix fortlaufender Inventarnummern (ohne Muster)").max(10).e().rx("^[A-Z0-9._-]{0,10}$"),
            f("Library.InventoryDigits", "int", "Stellen fortlaufender Inventarnummern").mm(1, 12),
            f("Library.CrossTenantCatalog", "bool", "Schulübergreifender Katalog (Stöbern zeigt die Bestände aller Schulen)"),
            f("Library.AllowSelfRenewal", "bool", "Schülerinnen und Schüler dürfen Bücher, Zeitschriften und CDs selbst verlängern"),
            f("Library.MaxOpenReservationsPerUser", "int", "Offene Vormerkungen je Person").mm(0, 100),
            f("Library.AnonymizeReturnedLoansAfterDays", "int", "Namen in zurückgegebenen Ausleihen entfernen nach … Tagen").mm(1, 3650),
            f("Library.AuditRetentionDays", "int", "Protokoll aufbewahren (Tage)").mm(30, 3650),
            f("Library.MaxImportRows", "int", "Höchstzahl Zeilen je Import (CSV, Excel)").mm(10, 100000),
            f("Library.ImageFormat.Width", "int", "Bildbreite (Pixel)").mm(100, 2000).h("Alle gespeicherten Bilder haben diese Größe; vorhandene Bilder bleiben unverändert."),
            f("Library.ImageFormat.Height", "int", "Bildhöhe (Pixel)").mm(100, 3000),
            f("Library.ImageFormat.Quality", "int", "JPEG-Qualität (%)").mm(40, 100),
            f("Library.ImageFormat.AutoNormalize", "bool", "Bilder in den Metadaten automatisch auf die Standardgröße bringen").h("Beim Anmelden eines Schulträger-Administrators rechnet der Browser Bilder, die nicht die Standardgröße haben (Cover-Lauf, Abgleich, ältere Bilder), im Hintergrund um. Die Seite muss dabei geöffnet bleiben."),
        ]),
        sec("booking", "settings", "Kalender und Reservierung", None, vec![
            f("Library.Booking.DayStart", "time", "Tagesbeginn (HH:MM)"),
            f("Library.Booking.DayEnd", "time", "Tagesende (HH:MM)"),
            f("Library.Booking.SlotMinutes", "int", "Raster (Minuten)").mm(5, 120).h("Muss 24 Stunden ohne Rest teilen (z. B. 10, 15, 20, 30, 60); Tagesbeginn und -ende müssen dazu passen."),
            f("Library.Booking.MaxAdvanceDays", "int", "Reservierung höchstens … Tage im Voraus").mm(1, 730),
            f("Library.Booking.MaxHours", "int", "Längste Reservierung (Stunden)").mm(1, 24),
            f("Library.Booking.KeepDays", "int", "Vergangene Reservierungen aufbewahren (Tage)").mm(1, 3650),
        ]),
        sec("metadata", "settings", "Katalogdaten: Zwischenspeicher, Bestätigung, Abgleich", Some("Die Quellen selbst (Bibliotheksverbünde, Z39.50, Open Library, Google Books, Bilder) richten Sie unter „Datenquellen“ ein."), vec![
            f("Library.Metadata.Cache.Enabled", "bool", "Zwischenspeicher für abgerufene Katalogdaten"),
            f("Library.Metadata.Cache.TtlDays", "int", "Zwischenspeicher: Sätze ohne Exemplar verfallen nach … Tagen").mm(1, 3650),
            f("Library.Metadata.Cache.MaxEntries", "int", "Zwischenspeicher: höchstens … Sätze").mm(100, 1000000),
            f("Library.Metadata.Cache.ServeStale", "bool", "Zwischenspeicher: abgelaufene Daten nutzen, wenn die Quelle nicht antwortet"),
            f("Library.Metadata.Review.Enabled", "bool", "Änderungen an gemeinsamen Katalogdaten müssen andere Schulen bestätigen"),
            f("Library.Metadata.Review.ExpireDays", "int", "Offene Änderungsvorschläge verfallen nach … Tagen (0 = nie)").mm(0, 3650),
            f("Library.Metadata.Sync.Enabled", "bool", "Metadaten-Manager: nächtlicher Abgleich mit den Katalogquellen"),
            f("Library.Metadata.Sync.IntervalDays", "int", "Abgleich je Titel höchstens alle … Tage").mm(1, 3650),
            f("Library.Metadata.Sync.MaxPerRun", "int", "Titel je nächtlichem Lauf").mm(1, 2000),
            f("Library.Metadata.Sync.RunHour", "int", "Nächtlicher Lauf ab … Uhr").mm(0, 23),
            f("Library.Metadata.Sync.AdminVotesForSchools", "bool", "Schulträger darf für eine Schule bestätigen"),
        ]),
        sec("src-general", "sources", "Abruf von Katalogdaten", Some("Gilt für alle Katalogquellen unten (SRU, Z39.50, Open Library, Google Books)."), vec![
            f("Library.Metadata.Enabled", "bool", "Katalogdaten per ISBN/EAN/ISSN abrufen"),
            f("Library.Metadata.UserAgent", "string", "Kennung mit Kontaktadresse für die Katalogdienste").max(300).h("Open Library, MusicBrainz & Co. verlangen eine erreichbare Adresse, z. B. S.A.M./16 (+mailto:medienzentrum@stadt.example)."),
            f("Library.Metadata.TimeoutSeconds", "int", "Zeitlimit je Abruf (Sekunden)").mm(2, 120),
            f("Library.Metadata.MaxRecords", "int", "Treffer je Abruf").mm(1, 50),
            f("Library.Metadata.RequestsPerUserPer5Min", "int", "Abrufe je Person in 5 Minuten").mm(1, 1000),
        ]),
        sec("src-list", "sources", "Katalogquellen und Z39.50-Schnittstellen", Some("Die Quellen werden bei einer Suche in dieser Reihenfolge befragt. Je Quelle lässt sich festlegen, für welche Grundarten sie gilt. Neue Quellen testen Sie am besten sofort mit „Verbindung testen“."), vec![
            f("Library.Metadata.Sources", "sources", "Katalogquellen"),
        ]),
        sec("src-delays", "sources", "Abstand der Abrufe je Dienst", Some("Freie Dienste erwarten Rücksicht: Zwischen zwei Abrufen am selben Dienst (auch dessen Unterdomänen) vergeht mindestens diese Zeit. 0 = keine Pause."), vec![
            f("Library.Metadata.HostDelaysMs", "hostdelays", "Mindestabstand in Millisekunden"),
        ]),
        sec("covers", "sources", "Titelbilder (Cover-Lauf)", None, vec![
            f("Library.Metadata.Covers.Enabled", "bool", "Cover automatisch suchen"),
            f("Library.Metadata.Covers.Providers", "multi", "Cover-Quellen (Reihenfolge wie angehakt)").o(&[("openlibrary", "Open Library"), ("googlebooks", "Google Books"), ("musicbrainz", "MusicBrainz (CDs)"), ("template", "eigener Dienst (Vorlage)")]),
            f("Library.Metadata.Covers.OpenLibrarySize", "enum", "Open Library: Größe der Titelbilder").o(&[("S", "klein"), ("M", "mittel"), ("L", "groß (Vorgabe)")]),
            f("Library.Metadata.Covers.GoogleBooksApiKey", "secret", "Google Books: API-Schlüssel (besser über die Umgebungsvariable)").max(300),
            f("Library.Metadata.Covers.GoogleBooksApiKeyEnv", "string", "Umgebungsvariable mit dem Google-Books-Schlüssel (optional)").max(100).e().rx(RX_ENV_OPT),
            f("Library.Metadata.Covers.TemplateUrl", "string", "Vorlage eines eigenen Cover-Dienstes").max(500).e().rx(RX_URL_OPT).h("z. B. https://cover.example/{isbn}.jpg"),
            f("Library.Metadata.Covers.AllowedHosts", "list", "Zusätzlich erlaubte Bild-Hosts").h("Ein Hostname je Zeile.").rx("^[A-Za-z0-9.-]+$"),
            f("Library.Metadata.Covers.JobMaxPerRun", "int", "Cover-Lauf: höchstens … Titel").mm(1, 5000),
            f("Library.Metadata.Covers.MaxBytes", "int", "Größtes Titelbild (Byte)").mm(65536, 8388608),
        ]),
        sec("images", "sources", "Bildauswahl bei der Aufnahme und Bildersuche", Some("Die Google-Bildersuche braucht einen eigenen Zugang (API-Schlüssel) und ist standardmäßig aus."), vec![
            f("Library.Metadata.Images.Enabled", "bool", "Bildauswahl bei der Aufnahme"),
            f("Library.Metadata.Images.Providers", "multi", "Quellen der Bildauswahl").o(&[("openlibrary", "Open Library"), ("googlebooks", "Google Books"), ("amazon", "Amazon"), ("musicbrainz", "MusicBrainz"), ("template", "eigener Dienst"), ("google", "Google-Bildersuche (Schlüssel nötig)")]),
            f("Library.Metadata.Images.MaxCandidates", "int", "Vorschläge je Suche").mm(1, 50),
            f("Library.Metadata.Images.ThumbMaxBytes", "int", "Größte Vorschau (Byte)").mm(16384, 4194304),
            f("Library.Metadata.Images.CandidateTtlMinutes", "int", "Vorschläge gelten … Minuten").mm(1, 240),
            f("Library.Metadata.Images.AllowHttp", "bool", "Auch unverschlüsselte Bildadressen (http) erlauben"),
            f("Library.Metadata.Images.AllowPrivateHosts", "bool", "Bildadressen im lokalen Netz erlauben (nur für Tests)"),
            f("Library.Metadata.Images.Google.Enabled", "bool", "Google-Bildersuche einschalten"),
            f("Library.Metadata.Images.Google.ApiKey", "secret", "Google: API-Schlüssel (besser über die Umgebungsvariable)").max(300),
            f("Library.Metadata.Images.Google.ApiKeyEnv", "string", "Google: Umgebungsvariable mit dem API-Schlüssel").max(100).e().rx(RX_ENV_OPT),
            f("Library.Metadata.Images.Google.Cx", "string", "Google: Suchmaschinen-ID (cx)").max(200).e(),
            f("Library.Metadata.Images.Google.CxEnv", "string", "Google: Umgebungsvariable mit der Suchmaschinen-ID").max(100).e().rx(RX_ENV_OPT),
            f("Library.Metadata.Images.Google.Num", "int", "Google: Treffer je Suche").mm(1, 10),
            f("Library.Metadata.Images.Google.Safe", "enum", "Google: SafeSearch").o(&[("active", "an"), ("off", "aus")]),
        ]),
    ]
});

/// Get-SettingsFieldList
pub fn settings_field_list() -> Vec<&'static FieldDef> {
    SETTINGS_SECTIONS.iter().flat_map(|s| s.fields.iter()).collect()
}

/// Definition zu einem Pfad (wie die PowerShell-Hashtable ohne Groß-/Kleinschreibung)
pub fn field_def(path: &str) -> Option<&'static FieldDef> {
    settings_field_list().into_iter().find(|f| f.p.eq_ignore_ascii_case(path))
}

/// Get-SettingsPageSections
pub fn settings_page_sections(page: &str) -> Vec<&'static Section> {
    SETTINGS_SECTIONS.iter().filter(|s| s.page == page).collect()
}

/// Get-CfgPathValue: (gefunden, Wert)
pub fn cfg_path_value(root: &Value, path: &str) -> (bool, Value) {
    match cfg_find(root, path) {
        Some(v) => (true, v.clone()),
        None => (false, Value::Null),
    }
}

/// Get-CanonText: kanonischer Text (Schlüssel sortiert)
pub fn canon_text(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Object(o) => {
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys.iter().map(|k| format!("{}:{}", serde_json::to_string(k).unwrap_or_default(), canon_text(&o[k.as_str()]))).collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(a) => format!("[{}]", a.iter().map(canon_text).collect::<Vec<_>>().join(",")),
        Value::Bool(b) => if *b { "true" } else { "false" }.into(),
        Value::String(s) => serde_json::to_string(s).unwrap_or_default(),
        Value::Number(_) => ps_str(v),
    }
}

/// Format-CfgCompare: Vergleichstext eines Werts
pub fn format_cfg_compare(t: &str, v: &Value) -> String {
    if v.is_null() {
        return String::new();
    }
    match t {
        "list" | "multi" => as_list(v).iter().map(ps_str).collect::<Vec<_>>().join("\u{1}"),
        "sources" | "hostdelays" | "adservers" => canon_text(v),
        "bool" => if ps_bool(v) { "true" } else { "false" }.into(),
        "int" => {
            let s = ps_str(v);
            match parse_net_int(&s) {
                Some(n) => n.to_string(),
                None => s,
            }
        }
        _ => ps_str(v),
    }
}

// ---------------------------------------------------------------------------
// Datenbank: lesen und schreiben
// ---------------------------------------------------------------------------
pub struct DbSettingsRead {
    pub overrides: Value,
    pub errors: Vec<String>,
}

async fn settings_tables_exist(db: &mut Db) -> ApiResult<bool> {
    db.scalar_bool("SELECT (to_regclass('public.app_settings') IS NOT NULL AND to_regclass('public.app_secrets') IS NOT NULL)", &params! {}).await
}

/// Read-DbSettings
pub async fn read_db_settings(db: &mut Db) -> ApiResult<DbSettingsRead> {
    let mut ov = json!({});
    let mut errors = Vec::new();
    if !settings_tables_exist(db).await? {
        return Ok(DbSettingsRead { overrides: ov, errors });
    }
    for r in db.rows("SELECT key, value::text AS value FROM app_settings ORDER BY key", &params! {}).await? {
        let k = r.s("key");
        match serde_json::from_str::<Value>(&r.s("value")) {
            Ok(v) => cfg_set(&mut ov, &k, v),
            Err(_) => errors.push(k),
        }
    }
    for r in db.rows("SELECT key, value FROM app_secrets ORDER BY key", &params! {}).await? {
        cfg_set(&mut ov, &r.s("key"), json!(r.s("value")));
    }
    Ok(DbSettingsRead { overrides: ov, errors })
}

/// Write-DbSettings: Werte der genannten Pfade eintragen (vorhanden) bzw. löschen (fehlt). Aufruf innerhalb einer Transaktion.
pub async fn write_db_settings(db: &mut Db, ov: &Value, paths: &[String], by: &str) -> ApiResult<()> {
    for p in paths {
        let is_secret = field_def(p).map(|d| d.t == "secret").unwrap_or(false);
        let (found, val) = cfg_path_value(ov, p);
        if is_secret {
            if found {
                db.exec("INSERT INTO app_secrets (key, value, updated_by) VALUES (@k, @v, @by) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now(), updated_by = EXCLUDED.updated_by", &params! {"k" => p.as_str(), "v" => ps_str(&val), "by" => by}).await?;
            } else {
                db.exec("DELETE FROM app_secrets WHERE key = @k", &params! {"k" => p.as_str()}).await?;
            }
        } else if found {
            let js = serde_json::to_string(&val).unwrap_or_else(|_| "null".into());
            db.exec("INSERT INTO app_settings (key, value, updated_by) VALUES (@k, @v::jsonb, @by) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now(), updated_by = EXCLUDED.updated_by", &params! {"k" => p.as_str(), "v" => js, "by" => by}).await?;
        } else {
            db.exec("DELETE FROM app_settings WHERE key = @k", &params! {"k" => p.as_str()}).await?;
        }
    }
    Ok(())
}

/// Get-DbSettingsConfig: Standardwerte + Werte aus der Datenbank; `None` = es gelten die Standardwerte allein
pub async fn get_db_settings_config(root: &Path) -> Option<Value> {
    let r = async {
        let mut c = crate::state::db().await?;
        read_db_settings(&mut c).await
    }
    .await;
    let mut r = match r {
        Ok(r) => r,
        Err(e) => {
            crate::log_warn!("Einstellungen aus der Datenbank konnten nicht gelesen werden, es gelten die Standardwerte: {e}");
            return None;
        }
    };
    for k in &r.errors {
        crate::log_error!("Die Einstellung {k} in der Datenbank ist unlesbar und wird nicht verwendet.");
    }
    if let Value::Object(o) = &mut r.overrides {
        let keys: Vec<String> = o.keys().filter(|k| k.eq_ignore_ascii_case("Database")).cloned().collect();
        if !keys.is_empty() {
            for k in keys {
                o.remove(&k);
            }
            crate::log_warn!("Eintrag Database.* in der Datenbank wird ignoriert: diese Angaben gelten nur aus den Umgebungsvariablen BIBLIOTHEK_DB_*.");
        }
        if o.is_empty() {
            return None;
        }
    }
    let cand = match read_app_config(Some(&r.overrides)) {
        Ok(c) => c,
        Err(e) => {
            crate::log_error!("Die Einstellungen aus der Datenbank sind ungültig und werden NICHT verwendet (es gelten die Standardwerte): {e}");
            return None;
        }
    };
    if let Err(e) = test_bib_config(&cand, root) {
        crate::log_error!("Die Einstellungen aus der Datenbank sind ungültig und werden NICHT verwendet (es gelten die Standardwerte): {e}");
        return None;
    }
    Some(cand)
}

// ---------------------------------------------------------------------------
// Werte aus der Oberfläche prüfen
// ---------------------------------------------------------------------------
const META_SOURCE_PROTOCOLS: &[(&str, &str)] = &[("sru", "SRU"), ("z3950", "Z3950"), ("openlibrary", "OpenLibrary"), ("googlebooks", "GoogleBooks")];
pub const Z3950_ATTR_KEYS: &[&str] = &["isbn", "issn", "ean", "title", "author", "any"];

fn in_present(input: &Obj, key: &str) -> Option<Value> {
    input.in_get(key).filter(|v| !v.is_null())
}

/// ConvertTo-MetaSourceEntry
pub fn convert_to_meta_source_entry(raw: &Value) -> ApiResult<Obj> {
    let input = match raw {
        Value::Object(o) => o.clone(),
        _ => stop_api!(400, "Ungültige Angaben zu einer Quelle."),
    };
    let id = get_in_str(&input, "Id", 30, true, "Kennung")?.to_lowercase();
    if !cmatch(&id, "^[a-z0-9][a-z0-9_-]{0,29}$") {
        stop_api!(400, format!("Die Kennung „{id}“ ist ungültig (erlaubt: a–z, 0–9, Minus und Unterstrich, höchstens 30 Zeichen)."));
    }
    let label = get_in_str(&input, "Label", 80, true, "Bezeichnung")?;
    let pn = get_in_str(&input, "Protocol", 20, true, "Protokoll")?.to_lowercase();
    let proto = match META_SOURCE_PROTOCOLS.iter().find(|(k, _)| *k == pn) {
        Some((_, p)) => *p,
        None => stop_api!(400, format!("Quelle „{label}“: unbekanntes Protokoll (erlaubt: SRU, Z3950, OpenLibrary, GoogleBooks).")),
    };
    let mut out = obj! {"Id" => id, "Label" => label, "Protocol" => proto};
    let mut enabled = true;
    if in_present(&input, "Enabled").is_some() {
        enabled = get_in_bool(&input, "Enabled");
    }
    out.insert("Enabled".into(), json!(enabled));
    let catalog = crate::domain::records::GLOBAL_TYPES;
    let mut types: Vec<String> = Vec::new();
    if let Some(tv) = in_present(&input, "Types") {
        for t in as_list(&tv) {
            let tt = net_trim(&ps_str(&t)).to_string();
            if tt.is_empty() {
                continue;
            }
            if !catalog.contains(&tt.as_str()) {
                stop_api!(400, format!("Quelle „{label}“: Die Grundart „{tt}“ hat keine Katalogdaten (möglich: {}).", catalog.join(", ")));
            }
            if !types.contains(&tt) {
                types.push(tt);
            }
        }
    }
    out.insert("Types".into(), json!(types));
    if let Some(mr) = in_present(&input, "MaxRecords") {
        if !net_trim(&ps_str(&mr)).is_empty() {
            out.insert("MaxRecords".into(), json!(get_in_int(&input, "MaxRecords", 1, 25, 10, "Höchstzahl Treffer")?));
        }
    }
    if proto == "SRU" {
        let url = get_in_str(&input, "Url", 300, true, "Adresse (URL)")?;
        let ok = match reqwest::Url::parse(&url) {
            Ok(u) => (u.scheme() == "http" || u.scheme() == "https") && u.host_str().map(|h| !h.is_empty()).unwrap_or(false) && u.username().is_empty() && u.password().is_none(),
            Err(_) => false,
        };
        if !ok {
            stop_api!(400, format!("Quelle „{label}“: Die Adresse muss mit http:// oder https:// beginnen und darf keine Zugangsdaten enthalten."));
        }
        out.insert("Url".into(), json!(url));
        let mut ver = get_in_str(&input, "Version", 5, false, "SRU-Version")?;
        if ver.is_empty() {
            ver = "1.1".into();
        }
        if !["1.1", "1.2", "2.0"].contains(&ver.as_str()) {
            stop_api!(400, format!("Quelle „{label}“: SRU-Version 1.1, 1.2 oder 2.0 erwartet."));
        }
        out.insert("Version".into(), json!(ver));
        let mut schema = get_in_str(&input, "RecordSchema", 60, false, "Datensatzschema")?;
        if schema.is_empty() {
            schema = "marcxml".into();
        }
        if !cmatch(&schema, "^[A-Za-z0-9][A-Za-z0-9._:-]{0,59}$") {
            stop_api!(400, format!("Quelle „{label}“: Das Datensatzschema enthält unzulässige Zeichen."));
        }
        out.insert("RecordSchema".into(), json!(schema));
        let mut dialect = get_in_str(&input, "Dialect", 20, false, "Dialekt")?.to_lowercase();
        if dialect.is_empty() {
            dialect = "generic".into();
        }
        if crate::meta::cql_dialect(&dialect).is_none() {
            let names: Vec<&str> = crate::meta::CQL_DIALECTS.iter().map(|(k, _)| *k).collect();
            stop_api!(400, format!("Quelle „{label}“: Unbekannter Dialekt (erlaubt: {}).", names.join(", ")));
        }
        out.insert("Dialect".into(), json!(dialect));
        let syn = get_in_str(&input, "RecordSyntax", 10, false, "Satzsyntax")?.to_lowercase();
        if !syn.is_empty() && !["marc21", "usmarc", "unimarc"].contains(&syn.as_str()) {
            stop_api!(400, format!("Quelle „{label}“: Satzsyntax marc21 oder unimarc erwartet."));
        }
        if syn == "unimarc" {
            out.insert("RecordSyntax".into(), json!("unimarc"));
        }
        if let Some(Value::Object(ixs)) = input.in_get("Indexes") {
            let mut ix = Obj::new();
            for (k, v) in &ixs {
                let kk = net_trim(k).to_string();
                let vv = net_trim(&ps_str(v)).to_string();
                if vv.is_empty() {
                    continue;
                }
                if !Z3950_ATTR_KEYS.contains(&kk.as_str()) {
                    stop_api!(400, format!("Quelle „{label}“: Unbekanntes Suchfeld „{kk}“ (erlaubt: {}).", Z3950_ATTR_KEYS.join(", ")));
                }
                if !cmatch(&vv, "^[A-Za-z0-9][A-Za-z0-9._-]{0,59}$") {
                    stop_api!(400, format!("Quelle „{label}“: Der Indexname für „{kk}“ enthält unzulässige Zeichen."));
                }
                ix.insert(kk, json!(vv));
            }
            if !ix.is_empty() {
                out.insert("Indexes".into(), Value::Object(ix));
            }
        }
    } else if ps_eq(proto, "Z3950") {
        let hn = get_in_str(&input, "Host", 253, true, "Server (Host)")?.to_lowercase();
        if !cmatch(&hn, "^[a-z0-9]([a-z0-9.-]{0,251}[a-z0-9])?$") {
            stop_api!(400, format!("Quelle „{label}“: Der Servername enthält unzulässige Zeichen."));
        }
        out.insert("Host".into(), json!(hn));
        out.insert("Port".into(), json!(get_in_int(&input, "Port", 1, 65535, 210, "Port")?));
        let dbn = get_in_str(&input, "Database", 100, true, "Datenbankname")?;
        if !cmatch(&dbn, "^[A-Za-z0-9][A-Za-z0-9 ._:/-]{0,99}$") {
            stop_api!(400, format!("Quelle „{label}“: Der Datenbankname enthält unzulässige Zeichen."));
        }
        out.insert("Database".into(), json!(dbn));
        let mut syn = get_in_str(&input, "RecordSyntax", 10, false, "Satzsyntax")?.to_lowercase();
        if syn.is_empty() {
            syn = "usmarc".into();
        }
        if !["usmarc", "marc21", "unimarc"].contains(&syn.as_str()) {
            stop_api!(400, format!("Quelle „{label}“: Satzsyntax usmarc, marc21 oder unimarc erwartet."));
        }
        out.insert("RecordSyntax".into(), json!(syn));
        let mut enc = get_in_str(&input, "Encoding", 12, false, "Zeichensatz")?.to_lowercase();
        if enc.is_empty() {
            enc = "auto".into();
        }
        if !["auto", "utf-8", "iso-8859-1"].contains(&enc.as_str()) {
            stop_api!(400, format!("Quelle „{label}“: Zeichensatz auto, utf-8 oder iso-8859-1 erwartet."));
        }
        out.insert("Encoding".into(), json!(enc));
        let mut es = get_in_str(&input, "ElementSet", 10, false, "Elementsatz")?;
        if es.is_empty() {
            es = "F".into();
        }
        if !cmatch(&es, "^[A-Za-z0-9]{1,10}$") {
            stop_api!(400, format!("Quelle „{label}“: Der Elementsatz enthält unzulässige Zeichen."));
        }
        out.insert("ElementSet".into(), json!(es));
        if let Some(Value::Object(ats)) = input.in_get("Attributes") {
            let mut at = Obj::new();
            for (k, v) in &ats {
                let kk = net_trim(k).to_string();
                let raw = net_trim(&ps_str(v)).to_string();
                if raw.is_empty() {
                    continue;
                }
                if !Z3950_ATTR_KEYS.contains(&kk.as_str()) {
                    stop_api!(400, format!("Quelle „{label}“: Unbekanntes Suchfeld „{kk}“ (erlaubt: {}).", Z3950_ATTR_KEYS.join(", ")));
                }
                match try_parse_int(&raw) {
                    Some(n) if (1..=99999).contains(&n) => {
                        at.insert(kk, json!(n));
                    }
                    _ => stop_api!(400, format!("Quelle „{label}“: Das Use-Attribut für „{kk}“ muss eine Zahl zwischen 1 und 99999 sein.")),
                }
            }
            if !at.is_empty() {
                out.insert("Attributes".into(), Value::Object(at));
            }
        }
    }
    Ok(out)
}

/// ConvertTo-MetaSourceList
pub fn convert_to_meta_source_list(raw: &Value) -> ApiResult<Vec<Value>> {
    let items = match raw {
        Value::Null => vec![],
        Value::Array(a) => a.clone(),
        _ => stop_api!(400, "Ungültige Angaben zu den Katalogquellen."),
    };
    if items.len() > 30 {
        stop_api!(400, "Es sind höchstens 30 Katalogquellen möglich.");
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for x in &items {
        let e = convert_to_meta_source_entry(x)?;
        let id = e.s("Id");
        if !seen.insert(id.clone()) {
            stop_api!(400, format!("Die Kennung „{id}“ kommt mehrfach vor."));
        }
        out.push(Value::Object(e));
    }
    Ok(out)
}

/// ConvertTo-HostDelayMap
pub fn convert_to_host_delay_map(raw: &Value) -> ApiResult<Obj> {
    let m = match raw {
        Value::Object(o) => o,
        _ => stop_api!(400, "Ungültige Angaben zu den Abrufpausen."),
    };
    let mut out = Obj::new();
    for (k, v) in m {
        let hn = net_trim(k).to_lowercase();
        if hn.is_empty() {
            continue;
        }
        if !cmatch(&hn, "^[a-z0-9]([a-z0-9.-]{0,251}[a-z0-9])?$") {
            stop_api!(400, format!("Der Dienstname „{hn}“ enthält unzulässige Zeichen."));
        }
        match try_parse_int(net_trim(&ps_str(v))) {
            Some(n) if (0..=60000).contains(&n) => {
                out.insert(hn, json!(n));
            }
            _ => stop_api!(400, format!("Die Pause für „{hn}“ muss zwischen 0 und 60000 Millisekunden liegen.")),
        }
    }
    if out.len() > 100 {
        stop_api!(400, "Es sind höchstens 100 Dienste mit Abrufpause möglich.");
    }
    Ok(out)
}

/// ConvertTo-SettingValue: prüft und vereinheitlicht einen Wert aus der Oberfläche
pub fn convert_to_setting_value(def: &FieldDef, raw: &Value) -> ApiResult<Value> {
    let label = def.l;
    match def.t {
        "bool" => {
            if let Value::Bool(b) = raw {
                return Ok(json!(*b));
            }
            let s = ps_str(raw).to_lowercase();
            if s == "true" || s == "1" {
                return Ok(json!(true));
            }
            if s == "false" || s == "0" || s.is_empty() {
                return Ok(json!(false));
            }
            stop_api!(400, format!("„{label}“: ja oder nein erwartet."))
        }
        "int" => {
            let n = if raw.is_null() { None } else { parse_net_int(net_trim(&ps_str(raw))) };
            let n = match n {
                Some(n) => n,
                None => stop_api!(400, format!("„{label}“ muss eine ganze Zahl sein.")),
            };
            let (mn, mx) = (def.min.unwrap_or(0), def.max.unwrap_or(0));
            if n < mn || n > mx {
                stop_api!(400, format!("„{label}“ muss zwischen {mn} und {mx} liegen."));
            }
            Ok(json!(n as i32))
        }
        "enum" => {
            let v = net_trim(&ps_str(raw)).to_string();
            if def.o.iter().any(|(k, _)| *k == v) {
                return Ok(json!(v));
            }
            stop_api!(400, format!("„{label}“: ungültige Auswahl."))
        }
        "time" => {
            let v = net_trim(&ps_str(raw)).to_string();
            if !imatch(&v, "^([01][0-9]|2[0-3]):[0-5][0-9]$") {
                stop_api!(400, format!("„{label}“ bitte als HH:MM angeben (z. B. 07:30)."));
            }
            Ok(json!(v))
        }
        "repo" => match crate::update::normalize_repo(&ps_str(raw)) {
            Some(r) => Ok(json!(r)),
            None => stop_api!(400, format!("„{label}“: bitte als Besitzer/Name angeben, z. B. {} (oder die Adresse https://github.com/Besitzer/Name).", crate::update::DEFAULT_REPO)),
        },
        "sources" => Ok(Value::Array(convert_to_meta_source_list(raw)?)),
        "hostdelays" => Ok(Value::Object(convert_to_host_delay_map(raw)?)),
        "adservers" => match convert_ad_server_list(raw) {
            Ok(l) => Ok(Value::Array(l.iter().map(|e| e.to_value()).collect())),
            Err(m) => stop_api!(400, format!("„{label}“: {m}")),
        },
        "list" | "multi" => {
            let items: Vec<Value> = match raw {
                Value::Null => vec![],
                Value::String(s) => rx(r"\r?\n").split(s).map(|x| json!(x)).collect(),
                Value::Array(a) => a.clone(),
                Value::Object(_) => vec![raw.clone()],
                _ => stop_api!(400, format!("„{label}“: Liste erwartet.")),
            };
            let mut out: Vec<String> = Vec::new();
            for x in &items {
                if x.is_null() || x.is_array() || x.is_object() {
                    continue;
                }
                let s = net_trim(&ps_str(x)).to_string();
                if s.is_empty() {
                    continue;
                }
                if len_utf16(&s) > 500 {
                    stop_api!(400, format!("„{label}“: ein Eintrag ist zu lang (höchstens 500 Zeichen)."));
                }
                if def.t == "multi" {
                    if !def.o.iter().any(|(k, _)| *k == s) {
                        stop_api!(400, format!("„{label}“: unbekannter Eintrag „{s}“."));
                    }
                } else if let Some(r) = def.rx {
                    if !imatch(&s, r) {
                        stop_api!(400, format!("„{label}“: ungültiger Eintrag „{s}“."));
                    }
                }
                if !out.contains(&s) {
                    out.push(s);
                }
            }
            if out.len() > 100 {
                stop_api!(400, format!("„{label}“: höchstens 100 Einträge."));
            }
            Ok(json!(out))
        }
        _ => {
            // string, secret
            let v = net_trim(&rx(r"[\x00-\x1F]").replace_all(&ps_str(raw), "")).to_string();
            let max = def.max.unwrap_or(500) as usize;
            if len_utf16(&v) > max {
                stop_api!(400, format!("„{label}“ ist zu lang (höchstens {max} Zeichen)."));
            }
            if v.is_empty() && def.t == "string" && !def.e {
                stop_api!(400, format!("„{label}“ darf nicht leer sein."));
            }
            if let Some(r) = def.rx {
                if !v.is_empty() && !imatch(&v, r) {
                    stop_api!(400, format!("„{label}“ hat ein ungültiges Format."));
                }
            }
            Ok(json!(v))
        }
    }
}

/// Zusätzliche Prüfung beim Speichern in der Oberfläche: neu eingetragene Werte, über die sich Zugangsdaten des Servers
/// abgreifen oder fremde Programme starten ließen. Geprüft wird nur, was sich gegenüber `running` ändert – ein bestehender
/// Eintrag hält weder den Start noch das Speichern anderer Einstellungen auf (beim Lesen greift der Schutz ohnehin).
pub fn test_sensitive_changes(running: &Value, cand: &Value) -> Result<(), String> {
    for p in crate::config::SECRET_ENV_SETTINGS {
        let v = cfg_s(cand, p);
        if v.is_empty() || v == cfg_s(running, p) {
            continue;
        }
        let label = field_def(p).map(|d| d.l).unwrap_or(p);
        if !cmatch(&v, "^(BIBLIOTHEK|SAM)_[A-Za-z0-9_]{1,90}$") {
            return Err(format!("„{label}“: Der Name der Umgebungsvariablen muss mit BIBLIOTHEK_ oder SAM_ beginnen."));
        }
        if !crate::config::secret_env_allowed(p, &v) {
            return Err(format!("„{label}“: {v} enthält Zugangsdaten für einen anderen Zweck und darf hier nicht eingetragen werden."));
        }
    }
    let pg = cfg_s(cand, "Backup.PgDumpPath");
    if pg != cfg_s(running, "Backup.PgDumpPath") {
        if let Some(problem) = crate::backup::pgtools::pg_tool_path_problem(&pg, true) {
            return Err(problem);
        }
    }
    let logo = cfg_s(cand, "Branding.LogoFile");
    if logo != cfg_s(running, "Branding.LogoFile") && crate::backup::pgtools::is_network_path(&logo) {
        return Err("Branding.LogoFile: Netzwerkpfade sind nicht erlaubt (die Datei muss auf diesem Rechner liegen).".into());
    }
    Ok(())
}

/// Test-BibConfig: Gesamtprüfung einer Konfiguration (beim Start und vor dem Speichern). Fehler = Text.
pub fn test_bib_config(c: &Value, root: &Path) -> Result<(), String> {
    if !cmatch(&cfg_s(c, "Library.InventoryPrefix"), "^[A-Z0-9._-]{0,10}$") {
        return Err("Library.InventoryPrefix darf nur A-Z, 0-9, Punkt und Minus enthalten (max. 10 Zeichen).".into());
    }
    let digits = cfg_i(c, "Library.InventoryDigits");
    if !(1..=12).contains(&digits) {
        return Err("Library.InventoryDigits muss zwischen 1 und 12 liegen.".into());
    }
    let workers = cfg_i(c, "Server.Workers");
    if !(1..=64).contains(&workers) {
        return Err("Server.Workers muss zwischen 1 und 64 liegen.".into());
    }
    let prefixes = as_list(&cfg_at(c, "Server.Prefix"));
    if prefixes.is_empty() {
        return Err("Server.Prefix: mindestens eine Adresse angeben.".into());
    }
    for p in &prefixes {
        let ps = ps_str(p);
        if !imatch(&ps, "^http://.+/$") {
            return Err(format!("Server.Prefix '{ps}' ist ungültig (Format: http://127.0.0.1:8080/ – TLS übernimmt nginx)."));
        }
    }
    let slot = cfg_i(c, "Library.Booking.SlotMinutes");
    if !(5..=120).contains(&slot) || 1440 % slot != 0 {
        return Err("Library.Booking.SlotMinutes muss zwischen 5 und 120 liegen und 24 Stunden ohne Rest teilen (z. B. 10, 15, 20, 30, 60).".into());
    }
    let mut mins = Vec::new();
    for k in ["DayStart", "DayEnd"] {
        let s = cfg_s(c, &format!("Library.Booking.{k}"));
        let caps = match rx("^([01][0-9]|2[0-3]):([0-5][0-9])$").captures(&s) {
            Some(m) => m,
            None => return Err(format!("Library.Booking.{k} muss im Format HH:MM angegeben werden.")),
        };
        let v: i64 = caps[1].parse::<i64>().unwrap_or(0) * 60 + caps[2].parse::<i64>().unwrap_or(0);
        if v % slot != 0 {
            return Err(format!("Library.Booking.{k} muss ein Vielfaches von SlotMinutes ({slot}) sein."));
        }
        mins.push(v);
    }
    if mins[1] <= mins[0] {
        return Err("Library.Booking.DayEnd muss nach DayStart liegen.".into());
    }
    let mh = cfg_i(c, "Library.Booking.MaxHours");
    if !(1..=24).contains(&mh) {
        return Err("Library.Booking.MaxHours muss zwischen 1 und 24 liegen.".into());
    }
    if cfg_b(c, "Library.Metadata.Enabled") && imatch(&cfg_s(c, "Library.Metadata.UserAgent"), r"example\.org") {
        crate::log_warn!("Library.Metadata.UserAgent enthält noch die Beispiel-Kontaktadresse. Bitte eine erreichbare Adresse eintragen (Open Library, MusicBrainz & Co. verlangen das).");
    }
    crate::mail::test_mail_config(c)?;
    crate::api::public::test_branding_config(c, root)?;
    if cfg_s(c, "Mail.Mode") == "Smtp" && cfg_s(c, "Mail.Security") == "None" && !cfg_s(c, "Mail.User").is_empty() {
        crate::log_warn!("Mail.Security = None mit Anmeldung am SMTP-Server: Zugangsdaten würden unverschlüsselt übertragen. Bitte StartTls verwenden.");
    }
    if cfg_s(c, "Mail.Mode") != "Off" && cfg_s(c, "Mail.BaseUrl").is_empty() {
        crate::log_warn!("Mail.BaseUrl ist leer: Die Mails enthalten dann keinen Link zu S.A.M.");
    }
    let tm = cfg_i(c, "Backup.TimeoutMinutes");
    if !(5..=1440).contains(&tm) {
        return Err("Backup.TimeoutMinutes muss zwischen 5 und 1440 liegen.".into());
    }
    let rm = cfg_i(c, "Backup.RetryMinutes");
    if !(5..=1440).contains(&rm) {
        return Err("Backup.RetryMinutes muss zwischen 5 und 1440 liegen.".into());
    }
    let mr = cfg_i(c, "Backup.MaxRetries");
    if !(0..=10).contains(&mr) {
        return Err("Backup.MaxRetries muss zwischen 0 und 10 liegen.".into());
    }
    let gd = cfg_i(c, "Auth.Ad.Cleanup.GraceDays");
    if !(0..=365).contains(&gd) {
        return Err("Auth.Ad.Cleanup.GraceDays muss zwischen 0 und 365 liegen.".into());
    }
    let mp = cfg_i(c, "Auth.Ad.Cleanup.MaxRemovalPercent");
    if !(1..=100).contains(&mp) {
        return Err("Auth.Ad.Cleanup.MaxRemovalPercent muss zwischen 1 und 100 liegen.".into());
    }
    let gm = cfg_i(c, "Auth.Ad.AdminGroupMaxMembers");
    if !(1..=1000).contains(&gm) {
        return Err("Auth.Ad.AdminGroupMaxMembers muss zwischen 1 und 1000 liegen.".into());
    }
    let servers: Vec<Value> = as_list(&cfg_at(c, "Auth.Ad.Servers")).into_iter().filter(|v| !v.is_null()).collect();
    if !servers.is_empty() {
        if let Err(m) = convert_ad_server_list(&Value::Array(servers)) {
            return Err(format!("Auth.Ad.Servers: {m}"));
        }
        for srv in get_ad_server_list(c) {
            if !srv.ssl && !srv.start_tls && !cfg_b(c, "Auth.Ad.AllowInsecure") {
                return Err(format!("Auth.Ad.Servers: {} wäre unverschlüsselt. Bitte LDAPS oder STARTTLS wählen (unverschlüsselt nur mit Auth.Ad.AllowInsecure).", srv.label));
            }
        }
    } else {
        let host = net_trim(&cfg_s(c, "Auth.Ad.Host")).to_string();
        if !host.is_empty() {
            for hp in rx(r"[,;\s]+").split(&host).filter(|x| !x.is_empty()) {
                if let Err(m) = split_ad_host_port(hp) {
                    return Err(format!("Auth.Ad.Host: {m}"));
                }
            }
        }
    }
    if test_ad_enabled(c) {
        let mut missing: Vec<&str> = ["BaseDn", "BindUser"].into_iter().filter(|k| cfg_s(c, &format!("Auth.Ad.{k}")).is_empty()).collect();
        if !missing.is_empty() && crate::state::try_st().map(|s| s.setup_open()).unwrap_or(false) {
            crate::log_warn!("Active Directory ist noch nicht vollständig eingerichtet (fehlt: {}). Bis dahin melden sich nur lokale Konten und das temporäre Einrichtungskonto an.", missing.iter().map(|k| format!("Auth.Ad.{k}")).collect::<Vec<_>>().join(", "));
            missing.clear();
        }
        if let Some(k) = missing.first() {
            return Err(format!("Auth.Ad.{k} ist nicht konfiguriert, obwohl ein Domänencontroller (Auth.Ad.Host) eingetragen ist. Bitte ergänzen (Einstellungen → Active Directory) oder Auth.Ad.Host leeren, um ohne AD nur mit lokalen Konten zu arbeiten."));
        }
    } else {
        crate::log_info!("Kein Active Directory eingerichtet (Auth.Ad.Host leer): Anmeldung nur mit lokalen Konten (Schulträger → Benutzerkonten) bzw. dem temporären Einrichtungskonto.");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------
/// Einstellungen, die die Umgebungsdatei festlegen kann: Ist die Variable gesetzt, gilt ihr Wert und die Oberfläche kann
/// ihn nicht ändern (nur root ändert die Umgebungsdatei). Ergebnis: (Name der Variablen, Wert).
pub fn env_locked_value(path: &str) -> Option<(&'static str, String)> {
    if path.eq_ignore_ascii_case("Update.Repository") {
        return crate::update::env_repo().map(|r| ("BIBLIOTHEK_UPDATE_REPO", r));
    }
    None
}

pub struct SettingsState {
    pub overrides: Value,
    pub overrides_error: String,
    /// eingebaute Standardwerte (mit Database.* aus der Umgebung): Vergleichsbasis für „Standard“ und „Zurücksetzen“
    pub base: Value,
    pub saved: Value,
}

/// Get-SettingsState
pub async fn get_settings_state(db: &mut Db) -> ApiResult<SettingsState> {
    let r = read_db_settings(db).await?;
    let base = read_app_config(None).map_err(|e| crate::error::ApiError::msg(e.to_string()))?;
    let saved = read_app_config(Some(&r.overrides)).map_err(|e| crate::error::ApiError::msg(e.to_string()))?;
    Ok(SettingsState { overrides: r.overrides, overrides_error: r.errors.join(", "), base, saved })
}

/// GET /api/admin/settings[?page=sources|update]
pub async fn invoke_api_settings(req: &mut Req) -> ApiResult<Reply> {
    let mut page = get_query_choice(req.q("page").as_deref(), &["settings", "sources", "update"]);
    if page.is_empty() {
        page = "settings".into();
    }
    let s = get_settings_state(&mut req.db).await?;
    let running = crate::state::cfg();
    let mut sections = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    for sc in settings_page_sections(&page) {
        let mut fields = Vec::new();
        for fd in &sc.fields {
            if fd.hd {
                continue;
            }
            let path = fd.p;
            let mut val = cfg_path_value(&s.saved, path).1;
            let src = if cfg_path_value(&s.overrides, path).0 { "ui" } else { "standard" };
            let locked = env_locked_value(path);
            if let Some((_, v)) = &locked {
                val = json!(v);
            }
            let mut o = obj! {"path" => path, "type" => fd.t, "label" => fd.l, "help" => fd.h, "restart" => fd.r, "source" => src, "readonly" => fd.ro || locked.is_some()};
            if fd.t == "int" {
                o.insert("min".into(), json!(fd.min.unwrap_or(0)));
                o.insert("max".into(), json!(fd.max.unwrap_or(0)));
            }
            if !fd.o.is_empty() {
                o.insert("options".into(), Value::Array(fd.o.iter().map(|(v, l)| Value::Object(obj! {"value" => v, "label" => l})).collect()));
            }
            match fd.t {
                "secret" => {
                    o.insert("value".into(), Value::Null);
                    o.insert("isSet".into(), json!(!ps_str(&val).is_empty()));
                }
                "list" | "multi" => {
                    let l: Vec<String> = as_list(&val).iter().filter(|v| !v.is_null()).map(ps_str).collect();
                    o.insert("value".into(), json!(l));
                }
                "sources" => {
                    let l: Vec<Value> = as_list(&val).into_iter().filter(|v| v.is_object()).collect();
                    o.insert("value".into(), Value::Array(l));
                }
                "adservers" => {
                    let edit = get_ad_server_edit_list(&s.saved);
                    let raw_count = as_list(&val).iter().filter(|v| !v.is_null()).count();
                    let from_host = raw_count == 0 && !edit.is_empty();
                    o.insert("value".into(), Value::Array(edit));
                    if from_host {
                        o.insert("fromHost".into(), json!(true));
                    }
                    o.insert(
                        "shared".into(),
                        Value::Object(obj! {"port" => cfg_i(&s.saved, "Auth.Ad.Port"), "ssl" => cfg_b(&s.saved, "Auth.Ad.UseSsl"), "startTls" => cfg_b(&s.saved, "Auth.Ad.UseStartTls"), "allowInsecure" => cfg_b(&s.saved, "Auth.Ad.AllowInsecure")}),
                    );
                }
                _ => {
                    o.insert("value".into(), val.clone());
                }
            }
            if fd.r {
                let run = cfg_path_value(&running, path).1;
                if format_cfg_compare(fd.t, &run) != format_cfg_compare(fd.t, &val) {
                    o.insert("pending".into(), json!(true));
                    pending.push(path.to_string());
                }
            }
            fields.push(Value::Object(o));
        }
        sections.push(Value::Object(obj! {"id" => sc.id, "title" => sc.title, "note" => sc.note, "fields" => fields}));
    }
    let mut res = obj! {
        "sections" => sections, "editable" => true,
        "overridesError" => null_if_empty(&s.overrides_error), "pending" => pending,
        "authMode" => crate::config::auth_mode_label(&running)
    };
    if page == "sources" {
        let kinds: Vec<Value> = crate::domain::kinds::get_item_kinds(Some(&mut req.db))
            .await
            .into_iter()
            .filter(|k| crate::domain::records::GLOBAL_TYPES.contains(&k.s("key").as_str()))
            .map(|k| Value::Object(obj! {"key" => k.s("key"), "label" => k.s("labelPl")}))
            .collect();
        res.insert("kinds".into(), Value::Array(kinds));
        let names: Vec<&str> = crate::meta::CQL_DIALECTS.iter().map(|(k, _)| *k).collect();
        res.insert("dialects".into(), json!(names));
        res.insert("z3950Defaults".into(), Value::Object(obj! {"isbn" => 7, "issn" => 8, "ean" => 1007, "title" => 4, "author" => 1003, "any" => 1016}));
        let mut cd = Obj::new();
        for (k, m) in crate::meta::CQL_DIALECTS {
            let mut mo = Obj::new();
            for (a, b) in m.iter() {
                mo.insert(a.to_string(), json!(b));
            }
            cd.insert(k.to_string(), Value::Object(mo));
        }
        res.insert("cqlDialects".into(), Value::Object(cd));
    }
    Ok(Reply::from(res))
}

/// POST /api/admin/settings { values: {Pfad: Wert}, reset: [Pfad], clear: [Pfad eines Schlüssels] }
pub async fn invoke_api_settings_save(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body_max(524288).await?;
    let s = get_settings_state(&mut req.db).await?;
    if !s.overrides_error.is_empty() {
        stop_api!(409, format!("Gespeicherte Einstellungen sind unlesbar ({}). Bitte die betroffenen Zeilen in der Tabelle app_settings entfernen (psql: DELETE FROM app_settings WHERE key = ...) oder den Server einmal mit sam --ignore-db-settings starten.", s.overrides_error));
    }
    let mut ov = s.overrides.clone();
    let base_cfg = &s.base;
    let mut changed: Vec<String> = Vec::new();
    let values = input.in_get("values").filter(|v| !v.is_null());
    if let Some(values) = &values {
        let vm = match values {
            Value::Object(m) => m,
            _ => stop_api!(400, "Ungültige Angaben."),
        };
        for (k, raw) in vm {
            let def = match field_def(k) {
                Some(d) => d,
                None => stop_api!(400, format!("Unbekannte Einstellung '{k}'.")),
            };
            if def.hd {
                stop_api!(400, format!("'{k}' lässt sich hier nicht ändern."));
            }
            if def.ro {
                stop_api!(400, format!("„{}“ steht nur in der Umgebungsdatei (der Server braucht sie, bevor er die Datenbank erreicht) und lässt sich hier nicht ändern.", def.l));
            }
            if let Some((var, _)) = env_locked_value(def.p) {
                stop_api!(400, format!("„{}“ ist in der Umgebungsdatei festgelegt ({var}) und lässt sich hier nicht ändern.", def.l));
            }
            let path = def.p;
            if def.t == "secret" && (raw.is_null() || net_trim(&ps_str(raw)).is_empty()) {
                continue;
            }
            let mut v = convert_to_setting_value(def, raw)?;
            let mut base_val = cfg_path_value(base_cfg, path).1;
            if def.t == "hostdelays" {
                if let (Value::Object(fm), Value::Object(vmut)) = (&base_val, &mut v) {
                    for hk in fm.keys() {
                        if !vmut.contains_key(hk) {
                            vmut.insert(hk.clone(), json!(0));
                        }
                    }
                }
            } else if def.t == "sources" {
                if let Ok(l) = convert_to_meta_source_list(&base_val) {
                    base_val = Value::Array(l);
                }
            }
            if format_cfg_compare(def.t, &v) == format_cfg_compare(def.t, &base_val) {
                cfg_remove(&mut ov, path);
            } else {
                cfg_set(&mut ov, path, v);
            }
            changed.push(path.to_string());
        }
    }
    for p in as_list(&input.in_get("clear").unwrap_or(Value::Null)) {
        if p.is_null() {
            continue;
        }
        let path = ps_str(&p);
        let def = match field_def(&path) {
            Some(d) if d.t == "secret" => d,
            _ => stop_api!(400, format!("'{path}' ist kein Schlüsselfeld.")),
        };
        cfg_set(&mut ov, def.p, json!(""));
        changed.push(def.p.to_string());
    }
    for p in as_list(&input.in_get("reset").unwrap_or(Value::Null)) {
        if p.is_null() {
            continue;
        }
        let path = ps_str(&p);
        let def = match field_def(&path) {
            Some(d) => d,
            None => stop_api!(400, format!("Unbekannte Einstellung '{path}'.")),
        };
        if def.ro || env_locked_value(def.p).is_some() {
            stop_api!(400, "Diese Einstellung steht nur in der Umgebungsdatei.");
        }
        cfg_remove(&mut ov, def.p);
        changed.push(def.p.to_string());
    }
    if changed.is_empty() {
        stop_api!(400, "Es wurde nichts geändert.");
    }
    if let Some(Value::Object(vm)) = &values {
        if let Some(list_raw) = vm.in_get("Auth.Ad.Servers") {
            let new_list = convert_ad_server_list(&list_raw).map_err(|m| api(400, m))?;
            let host_val = new_list.first().map(|e| e.host.clone()).unwrap_or_default();
            if host_val != ps_str(&cfg_path_value(base_cfg, "Auth.Ad.Host").1) {
                cfg_set(&mut ov, "Auth.Ad.Host", json!(host_val));
            } else {
                cfg_remove(&mut ov, "Auth.Ad.Host");
            }
            changed.push("Auth.Ad.Host".into());
        }
    }

    let root = st().root.clone();
    let mut cand = match read_app_config(Some(&ov)) {
        Ok(c) => c,
        Err(e) => stop_api!(400, format!("Die Einstellungen passen nicht zusammen: {e}")),
    };
    // zuerst: die Gesamtprüfung fasst Dateien an (Logo) – ein Netzwerkpfad soll gar nicht erst geöffnet werden
    let running = crate::state::cfg();
    if let Err(e) = test_sensitive_changes(&running, &cand) {
        stop_api!(400, e);
    }
    if let Err(e) = test_bib_config(&cand, &root) {
        stop_api!(400, format!("Die Einstellungen passen nicht zusammen: {e}"));
    }
    if test_ad_enabled(&running) && !test_ad_enabled(&cand) {
        let local_admins = req.db.scalar_i64("SELECT count(*) FROM local_accounts WHERE role = 'admin' AND NOT locked AND password_hash IS NOT NULL", &params! {}).await?;
        if local_admins == 0 {
            stop_api!(400, "Ohne Active Directory könnte sich niemand mehr als Schulträger-Administration anmelden. Legen Sie zuerst unter „Benutzerkonten“ ein lokales Konto mit der Rolle „Schulträger-Administration“ an.");
        }
    }

    let by = req.sam();
    let mut paths: Vec<String> = Vec::new();
    for p in &changed {
        if !paths.contains(p) {
            paths.push(p.clone());
        }
    }
    let db = &mut req.db;
    tx!(db, {
        write_db_settings(db, &ov, &paths, &by).await?;
        Ok(())
    });

    let mut restart: Vec<String> = Vec::new();
    for fd in settings_field_list() {
        if !fd.r {
            continue;
        }
        let run_val = cfg_path_value(&running, fd.p).1;
        if format_cfg_compare(fd.t, &run_val) != format_cfg_compare(fd.t, &cfg_path_value(&cand, fd.p).1) {
            restart.push(fd.p.to_string());
        }
        cfg_set(&mut cand, fd.p, run_val);
    }
    // Quelle der Updates: (vorher, nachher), wenn sich das Repository ändert
    let repo_change = match (crate::update::repo(&running), crate::update::repo(&cand)) {
        (a, Ok((b, _))) if a.as_ref().map(|x| &x.0).ok() != Some(&b) => Some((a.map(|x| x.0).unwrap_or_default(), b)),
        _ => None,
    };
    let update_source_changed = repo_change.is_some() || paths.iter().any(|p| p == "Update.Token");
    let ua_changed = cfg_s(&running, "Library.Metadata.UserAgent") != cfg_s(&cand, "Library.Metadata.UserAgent") || ps_str(&cfg_at(&running, "Library.Metadata.TimeoutSeconds")) != ps_str(&cfg_at(&cand, "Library.Metadata.TimeoutSeconds"));
    let logo_changed = cfg_s(&running, "Branding.LogoFile") != cfg_s(&cand, "Branding.LogoFile");
    st().set_config(cand.clone());
    if update_source_changed {
        // das Ergebnis der letzten Prüfung gehört zur bisherigen Quelle
        crate::update::reset_check();
    }
    if ua_changed {
        crate::meta::reset_http_client();
    }
    if logo_changed {
        reload_brand_logo(&cand, &root);
    }
    let secret_paths: Vec<&str> = settings_field_list().iter().filter(|d| d.t == "secret").map(|d| d.p).collect();
    let shown: Vec<String> = paths.iter().map(|p| if secret_paths.contains(&p.as_str()) { format!("{p} (Schlüssel)") } else { p.clone() }).collect();
    crate::db::write_audit(req, "settings.update", "", Some(json!({"changed": shown, "restart": restart})), "").await?;
    crate::log_info!("Einstellungen geändert von {}: {}", req.sam(), shown.join(", "));
    if let Some((from, to)) = &repo_change {
        // eigener Eintrag: Aus dieser Quelle installiert der Updater Programme als root
        crate::db::write_audit(req, "update.repository", to, Some(json!({"from": from, "to": to})), "").await?;
        crate::log_warn!("Updates: Repository geändert von {}: {from} → {to}", req.sam());
    }
    Ok(Reply::from(obj! {"ok" => true, "changed" => shown.len(), "restart" => restart}))
}

/// Logo des Schulträgers neu laden (`/brand-logo` in den statischen Dateien)
pub fn reload_brand_logo(c: &Value, root: &Path) {
    let mut map = st().static_files.write();
    map.remove("/brand-logo");
    match crate::api::public::get_brand_logo(c, root) {
        Ok(Some((ct, bytes))) => {
            map.insert("/brand-logo".into(), std::sync::Arc::new(crate::state::StaticFile { content_type: ct, bytes: bytes.into() }));
        }
        Ok(None) => {}
        Err(e) => crate::log_warn!("Logo des Schulträgers: {e}"),
    }
}

/// POST /api/settings/source-test: eine (auch noch nicht gespeicherte) Katalogquelle mit einer Probesuche testen
pub async fn invoke_api_source_test(req: &mut Req) -> ApiResult<Reply> {
    let input = req.body_max(65536).await?;
    let mut src = convert_to_meta_source_entry(&input.get("source").cloned().unwrap_or(Value::Null))?;
    let mut q = get_in_str(&input, "query", 100, false, "Suchbegriff")?;
    if q.is_empty() {
        q = "Goethe Faust".into();
    }
    let mut mode = crate::meta::resolve_meta_mode("auto", &q);
    if mode == "any" {
        mode = "title".into();
    }
    src.insert("MaxRecords".into(), json!(3));
    let srcv = Value::Object(src);
    let target = crate::meta::src_s(&srcv, "Id");
    let proto = crate::meta::src_s(&srcv, "Protocol");
    let wh = if ps_eq(&proto, "SRU") {
        crate::meta::src_s(&srcv, "Url")
    } else if ps_eq(&proto, "Z3950") {
        format!("{}:{}", crate::meta::src_s(&srcv, "Host"), crate::meta::src_s(&srcv, "Port"))
    } else {
        String::new()
    };
    crate::db::write_audit(req, "sources.test", &target, Some(json!({ "protocol": proto, "target": wh })), "").await?;
    let sw = std::time::Instant::now();
    match crate::meta::sru::search_meta_source(&srcv, "", &mode, &q, "").await {
        Ok(r) => {
            let first = r.records.first().map(|f| json!({ "title": f.s("title"), "creator": f.s("creator"), "isbn": f.s("isbn"), "year": f.s("pubYear") }));
            Ok(json!({ "ok": true, "ms": sw.elapsed().as_millis() as i64, "mode": mode, "total": r.total, "count": r.records.len(), "first": first }).into())
        }
        Err(e) => {
            let mut msg = e.to_string();
            if len_utf16(&msg) > 400 {
                msg = format!("{} …", crate::log::truncate_utf16(&msg, 400));
            }
            Ok(json!({ "ok": false, "ms": sw.elapsed().as_millis() as i64, "mode": mode, "message": msg }).into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values() {
        let d = field_def("server.workers").unwrap();
        assert_eq!(convert_to_setting_value(d, &json!(" 8 ")).unwrap(), json!(8));
        assert!(convert_to_setting_value(d, &json!(65)).is_err());
        let d = field_def("Server.Prefix").unwrap();
        assert_eq!(convert_to_setting_value(d, &json!("HTTP://a/\nhttp://a/\n\nhttp://b/")).unwrap(), json!(["HTTP://a/", "http://a/", "http://b/"]));
        let d = field_def("Library.Metadata.Covers.Providers").unwrap();
        assert!(convert_to_setting_value(d, &json!(["x"])).is_err());
        let d = field_def("Library.Booking.DayStart").unwrap();
        assert!(convert_to_setting_value(d, &json!("7:30")).is_err());
        let d = field_def("Update.Repository").unwrap();
        assert_eq!(convert_to_setting_value(d, &json!(" https://github.com/acme/sam.git ")).unwrap(), json!("acme/sam"));
        assert!(convert_to_setting_value(d, &json!("acme")).is_err());
        assert!(convert_to_setting_value(d, &json!("")).is_err());
        assert_eq!(format_cfg_compare("int", &json!("007")), "7");
        assert_eq!(canon_text(&json!({"b": 1, "a": [true, "x"]})), r#"{"a":[true,"x"],"b":1}"#);
    }

    #[test]
    fn sensitive_changes() {
        let base = read_app_config(None).unwrap();
        let with = |path: &str, v: &str| {
            let mut c = base.clone();
            cfg_set(&mut c, path, json!(v));
            c
        };
        assert!(test_sensitive_changes(&base, &base).is_ok());
        // Zugangsdaten eines anderen Zwecks lassen sich nicht umleiten
        assert!(test_sensitive_changes(&base, &with("Mail.PasswordEnv", "BIBLIOTHEK_DB_PASSWORD")).is_err());
        assert!(test_sensitive_changes(&base, &with("Auth.Ad.BindPasswordEnv", "BIBLIOTHEK_GITHUB_TOKEN")).is_err());
        assert!(test_sensitive_changes(&base, &with("Library.Metadata.Images.Google.ApiKeyEnv", "BIBLIOTHEK_SMTP_PASSWORD")).is_err());
        // beliebige Variablen des Dienstes ebenfalls nicht
        assert!(test_sensitive_changes(&base, &with("Mail.PasswordEnv", "PGPASSWORD")).is_err());
        assert!(test_sensitive_changes(&base, &with("Mail.PasswordEnv", "HOME")).is_err());
        assert!(test_sensitive_changes(&base, &with("Mail.PasswordEnv", "BIBLIOTHEK_SMTP_PASSWORD_2")).is_ok());
        assert!(test_sensitive_changes(&base, &with("Mail.PasswordEnv", "SAM_MAIL_PW")).is_ok());
        // ein bestehender Eintrag blockiert das Speichern nicht
        let legacy = with("Mail.PasswordEnv", "SMTP_PW");
        assert!(test_sensitive_changes(&legacy, &legacy).is_ok());
        // Programme und Logo nur von diesem Rechner
        assert!(test_sensitive_changes(&base, &with("Backup.PgDumpPath", "//fremd/freigabe/pg_dump")).is_err());
        assert!(test_sensitive_changes(&base, &with("Backup.PgDumpPath", "relativ/bin")).is_err());
        assert!(test_sensitive_changes(&base, &with("Branding.LogoFile", "\\\\fremd\\freigabe\\logo.png")).is_err());
        // beim Lesen: fremde Zugangsdaten bleiben leer
        assert!(!crate::config::secret_env_allowed("Mail.PasswordEnv", "bibliothek_db_password"));
        assert!(crate::config::secret_env_allowed("Database.PasswordEnv", "BIBLIOTHEK_DB_PASSWORD"));
        assert_eq!(crate::config::read_secret_env("Mail.PasswordEnv", "BIBLIOTHEK_DB_PASSWORD"), "");
    }

    #[test]
    fn sources() {
        let l = convert_to_meta_source_list(&json!([{"id": "DNB", "label": "D", "protocol": "sru", "url": "https://x.example/sru", "dialect": "DNB", "types": "book"}])).unwrap();
        assert_eq!(l[0]["Id"], "dnb");
        assert_eq!(l[0]["Protocol"], "SRU");
        assert_eq!(l[0]["Dialect"], "dnb");
        assert_eq!(l[0]["Types"], json!(["book"]));
        assert!(convert_to_meta_source_list(&json!([{"id": "a", "label": "A", "protocol": "sru", "url": "https://u:p@x/"}])).is_err());
        let m = convert_to_host_delay_map(&json!({" OpenLibrary.org ": "1100"})).unwrap();
        assert_eq!(m["openlibrary.org"], json!(1100));
    }

    #[test]
    fn bib_config() {
        let c = read_app_config(None).unwrap();
        assert!(test_bib_config(&c, Path::new(".")).is_ok());
        let c = read_app_config(Some(&json!({"Library": {"Booking": {"SlotMinutes": 7}}}))).unwrap();
        assert!(test_bib_config(&c, Path::new(".")).unwrap_err().contains("SlotMinutes"));
    }
}
