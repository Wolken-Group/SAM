# 6. Einstellungen (app_settings) und Oberfläche

[← 5. Umgebungsvariablen BIBLIOTHEK_*](05-umgebungsvariablen.md) · [Technische Referenz](../Dokumentation.md) · [7. Anmeldung, Benutzerkonten und Rollen →](07-anmeldung-und-rollen.md)

**Auf dieser Seite:** [6.1 Speicherung und Vorrang](#61-speicherung-und-vorrang) · [6.2 Alle Felder der Oberfläche](#62-alle-felder-der-oberfläche) · [6.3 Werte ohne Feld in der Oberfläche](#63-werte-ohne-feld-in-der-oberfläche) · [6.4 Voreingestellte Katalogquellen und Abrufabstände](#64-voreingestellte-katalogquellen-und-abrufabstände) · [6.5 Einstellungen außerhalb von app_settings](#65-einstellungen-außerhalb-von-app_settings)

## 6.1 Speicherung und Vorrang

**Reihenfolge**, von schwach nach stark:
1. eingebaute Standardwerte (`read_app_config`)
2. Datenbank

**Schlüssel und Werte:**
- Jede Einstellung ist eine Zeile in `app_settings`. Der Schlüssel ist ein Punktpfad wie `Mail.Mode`, der Wert JSON.
- Geheimnisse vom Typ `secret` stehen in `app_secrets`. Sie werden nie an die Oberfläche zurückgegeben und nie gesichert.
- „Zurücksetzen“ in der Oberfläche löscht die Zeile. Dann gilt wieder der Standardwert.

**Bearbeitung:**
- Die Seiten *Schulträger → System → Einstellungen* und *→ Datenquellen* sind nur für die Schulträger-Administration.
- Vor dem Speichern läuft dieselbe Gesamtprüfung wie beim Start.
- Die meisten Werte gelten sofort. Werte mit „Neustart nötig“ gelten nach dem nächsten Neustart des Dienstes.
- Der Server lehnt das Leeren von `Auth.Ad.Host` ab, solange kein aktives lokales Schulträger-Konto mit Kennwort besteht.

**Werte außerhalb der Oberfläche:** Der Server liest **alle** Zeilen aus `app_settings`, nicht nur die der Oberfläche. Werte ohne Feld in der Oberfläche ([6.3](#63-werte-ohne-feld-in-der-oberfläche)) lassen sich deshalb per SQL setzen:

```sql
INSERT INTO app_settings (key, value, updated_by) VALUES ('Auth.Ad.AllowInsecure', 'false'::jsonb, 'hand')
ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now();
```

**Typen:**

| Typ | Bedeutung |
|---|---|
| string | Text |
| int | ganze Zahl im angegebenen Bereich |
| bool | `true` oder `false` |
| enum | ein Wert aus der Liste |
| list | eine Zeile je Eintrag |
| multi | mehrere Werte, Reihenfolge wie angehakt |
| time | `HH:MM` |
| secret | Geheimnis (siehe oben) |
| sources | Liste der Katalogquellen |
| hostdelays | Zuordnung von Dienst zu Millisekunden |

## 6.2 Alle Felder der Oberfläche

### Server und Anmeldung (Seite „Einstellungen“)

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Server.Prefix` | list | `http://127.0.0.1:8080/` | Muster `^http://.+/$` | Adressen, an denen der Server lauscht. Eine Adresse je Zeile, z. B. http://127.0.0.1:8080/ (TLS übernimmt nginx). – **Neustart nötig** |
| `Server.Workers` | int | `8` | 1–64 | Gleichzeitige Anfragen (Worker) – **Neustart nötig** |
| `Server.SessionMinutes` | int | `480` | 10–10080 | Höchstdauer einer Anmeldung (Minuten) |
| `Server.SessionIdleMinutes` | int | `60` | 5–1440 | Abmeldung nach Untätigkeit (Minuten) |
| `Server.TrustProxy` | bool | `true` |  | Angaben des Proxys (nginx) zur Client-Adresse vertrauen. Nur einschalten, wenn der Server ausschließlich über nginx auf demselben Rechner erreichbar ist. |
| `Server.LoginMaxFailuresUser` | int | `5` | 3–50 | Fehlversuche je Benutzername bis zur Sperre (15 Minuten) |
| `Server.LoginMaxFailuresIp` | int | `200` | 20–10000 | Fehlversuche je IP-Adresse bis zur Sperre (15 Minuten). Hinter dem NAT einer Schule teilen sich alle Geräte eine Adresse – nicht zu niedrig wählen. |

### Datenbank (Seite „Einstellungen“)

> Diese Angaben braucht der Server, um die Datenbank überhaupt zu erreichen – sie stehen deshalb in Umgebungsvariablen (Umgebungsdatei sam.env bzw. secrets.env: BIBLIOTHEK_DB_HOST, BIBLIOTHEK_DB_PORT, BIBLIOTHEK_DB_NAME, BIBLIOTHEK_DB_USER, BIBLIOTHEK_DB_SSLMODE, BIBLIOTHEK_DB_POOL) und lassen sich hier nicht ändern (Änderung dort, danach Neustart). Das Kennwort steht ebenfalls in der Umgebungsdatei (Name der Variablen unten).

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Database.Host` | string | `127.0.0.1` | max. 255 Zeichen | Server – **Neustart nötig**, *nur über Umgebungsvariable, in der Oberfläche schreibgeschützt* |
| `Database.Port` | int | `5432` | 1–65535 | Port – **Neustart nötig**, *nur über Umgebungsvariable, in der Oberfläche schreibgeschützt* |
| `Database.Name` | string | `bibliothek` | max. 63 Zeichen; Muster `^[A-Za-z0-9_][A-Za-z0-9_.-]*$` | Datenbank – **Neustart nötig**, *nur über Umgebungsvariable, in der Oberfläche schreibgeschützt* |
| `Database.User` | string | `bibliothek` | max. 63 Zeichen; Muster `^[A-Za-z0-9_][A-Za-z0-9_.-]*$` | Benutzer – **Neustart nötig**, *nur über Umgebungsvariable, in der Oberfläche schreibgeschützt* |
| `Database.PasswordEnv` | string | `BIBLIOTHEK_DB_PASSWORD` | max. 100 Zeichen; Muster `^[A-Za-z_][A-Za-z0-9_]*$` | Umgebungsvariable mit dem Kennwort – **Neustart nötig**, *nur über Umgebungsvariable, in der Oberfläche schreibgeschützt* |
| `Database.MaxPoolSize` | int | `40` | 5–500 | Höchstzahl gleichzeitiger Verbindungen – **Neustart nötig**, *nur über Umgebungsvariable, in der Oberfläche schreibgeschützt* |
| `Database.SslMode` | enum | `Prefer` | `Disable` = aus; `Allow` = wenn der Server es verlangt; `Prefer` = wenn möglich (Standard); `Require` = immer; `VerifyCA` = immer, Zertifikat prüfen; `VerifyFull` = immer, Zertifikat und Namen prüfen | Verschlüsselung – **Neustart nötig**, *nur über Umgebungsvariable, in der Oberfläche schreibgeschützt* |

### Active Directory (Seite „Einstellungen“)

> Das Kennwort des Dienstkontos steht in der Umgebungsdatei (Name der Variablen unten). Falsche Angaben verhindern die Anmeldung – nach dem Speichern bitte mit einem zweiten Browser die Anmeldung prüfen, bevor Sie sich abmelden.

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Auth.Ad.Servers` | adservers | (leer) | höchstens 10 Einträge `{ Host, Port, Tls }`; Host = Rechnername, FQDN, IPv4 oder `[IPv6]`; Port 0/leer = `Auth.Ad.Port`; Tls leer = gemeinsam, sonst `Ssl`, `StartTls`, `None` (nur mit `AllowInsecure`); keine doppelten Einträge | **Domänencontroller, Reihenfolge = Priorität**. Leer = `Auth.Ad.Host` gilt. Siehe [12.3](12-betrieb.md#123-active-directory) (Fail-Over). Beim Speichern setzt der Server `Auth.Ad.Host` auf den ersten Eintrag; leere Liste = kein Active Directory. |
| `Auth.Ad.Host` | string | (leer) | max. 1000 Zeichen; in der Oberfläche ausgeblendet | Einzelwert, gilt, solange `Auth.Ad.Servers` leer ist. Darf mehrere Server enthalten, getrennt durch Komma, Semikolon oder Leerzeichen, je `host` oder `host:port` (z. B. `dc1,dc2`). Leer (und keine Liste) = kein Active Directory. |
| `Auth.Ad.Port` | int | `636` | 1–65535 | Gemeinsamer Port für Server ohne eigenen Port. 636 = LDAPS, 389 = LDAP (mit STARTTLS) |
| `Auth.Ad.UseSsl` | bool | `true` |  | LDAPS (gemeinsam für Server ohne eigene Angabe) |
| `Auth.Ad.UseStartTls` | bool | `false` |  | STARTTLS (gemeinsam, bei Port 389) |
| `Auth.Ad.ConnectTimeoutSeconds` | int | `3` | 1–60 | Zeitlimit für den Verbindungsaufbau (TCP, unter Linux auch TLS-Handshake) je Server; danach kommt der nächste Server dran. |
| `Auth.Ad.FailoverHoldSeconds` | int | `300` | 0–3600 | So lange wird ein ausgefallener Server übersprungen; danach wird wieder zuerst der bevorzugte versucht. 0 = nicht merken. |
| `Auth.Ad.HealthCheckSeconds` | int | `120` | 0, 30–3600 | Abstand der Hintergrundprüfung aller Domänencontroller für die Warnleiste ([12.3](12-betrieb.md#123-active-directory)); 0 = aus, 1–29 gilt als 30. Wirkt sofort. |
| `Auth.Ad.BaseDn` | string | (leer) | max. 500 Zeichen; leer erlaubt | Basis-DN |
| `Auth.Ad.BindUser` | string | (leer) | max. 500 Zeichen; leer erlaubt | Dienstkonto (DN) |
| `Auth.Ad.BindPasswordEnv` | string | `BIBLIOTHEK_AD_PASSWORD` | max. 100 Zeichen; Muster `^[A-Za-z_][A-Za-z0-9_]*$` | Umgebungsvariable mit dem Kennwort des Dienstkontos |
| `Auth.Ad.AdminGroupDn` | string | (leer) | max. 500 Zeichen; leer erlaubt | AD-Gruppe der Schulträger-Administration (DN). Weitere Administratoren verwalten Sie unter „Administratoren“. |
| `Auth.Ad.AdminUsers` | list | (leere Liste) | Muster `^[A-Za-z0-9][A-Za-z0-9._@-]{0,63}$` | Feste Schulträger-Administratoren (Anmeldenamen). Ein Anmeldename je Zeile. |
| `Auth.Ad.AdminGroupMaxMembers` | int | `50` | 1–1000 | Höchstzahl Mitglieder einer Administratoren-Gruppe |
| `Auth.Ad.BrowseRoots` | list | (leere Liste) | Muster `^[A-Za-z]+=.+` | Zusätzliche OUs für den Verzeichnis-Browser der Bibliotheksadmins. Ein DN je Zeile, z. B. eine gemeinsame Gruppen-OU. |
| `Auth.Ad.SyncIntervalMinutes` | int | `60` | 5–1440 | AD-Abgleich alle … Minuten |
| `Auth.Ad.TimeoutSeconds` | int | `10` | 1–120 | Zeitlimit je Anfrage (Sekunden) |
| `Auth.Ad.Cleanup.Enabled` | bool | `true` |  | Konten, die im AD fehlen, automatisch löschen (nie mit offenen Ausleihen) |
| `Auth.Ad.Cleanup.GraceDays` | int | `7` | 0–365 | Karenzzeit bis zum Löschen (Tage) |
| `Auth.Ad.Cleanup.MaxRemovalPercent` | int | `25` | 1–100 | Schutzgrenze: höchstens … % der Konten auf einmal |

### E-Mail (Seite „Einstellungen“)

> Das Kennwort des SMTP-Kontos steht in der Umgebungsdatei (Name der Variablen unten).

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Mail.Mode` | enum | `Off` | `Off` = aus; `Smtp` = über einen SMTP-Server; `Pickup` = als Dateien in einen Ordner (zum Ausprobieren) | Versand |
| `Mail.Host` | string | (leer) | max. 255 Zeichen; leer erlaubt | SMTP-Server |
| `Mail.Port` | int | `587` | 1–65535 | Port |
| `Mail.Security` | enum | `StartTls` | `StartTls` = STARTTLS (empfohlen, Port 587); `None` = keine | Verschlüsselung |
| `Mail.User` | string | (leer) | max. 254 Zeichen; leer erlaubt | Benutzer (leer = ohne Anmeldung) |
| `Mail.PasswordEnv` | string | `BIBLIOTHEK_SMTP_PASSWORD` | max. 100 Zeichen; Muster `^[A-Za-z_][A-Za-z0-9_]*$` | Umgebungsvariable mit dem Kennwort |
| `Mail.From` | string | (leer) | max. 254 Zeichen; leer erlaubt | Absenderadresse |
| `Mail.FromName` | string | `Bibliothek` | max. 120 Zeichen; leer erlaubt | Absendername |
| `Mail.ReplyTo` | string | (leer) | max. 254 Zeichen; leer erlaubt | Antwortadresse (optional) |
| `Mail.BaseUrl` | string | (leer) | max. 300 Zeichen; Muster `^(https?://\S+)?$`; leer erlaubt | Adresse von S.A.M. für Links in den Mails |
| `Mail.PickupDirectory` | string | `mail-out` | max. 500 Zeichen; leer erlaubt | Ordner für Mail-Dateien (Versand „Pickup“) |
| `Mail.DailyRunHour` | int | `7` | 0–23 | Erinnerungen täglich ab … Uhr |
| `Mail.MaxAttempts` | int | `5` | 1–20 | Versuche je Mail |
| `Mail.BatchSize` | int | `40` | 1–500 | Mails je Durchgang |
| `Mail.KeepDays` | int | `60` | 1–3650 | Versandprotokoll aufbewahren (Tage) |
| `Mail.TimeoutSeconds` | int | `20` | 5–300 | Zeitlimit je Verbindung (Sekunden) |

### Sicherung (Seite „Einstellungen“)

> Zeitplan und Speicherort der automatischen Sicherung stellen Sie auf der Seite „Sicherung“ ein; hier stehen die Grundeinstellungen.

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Backup.DefaultPath` | string | (leer) | max. 500 Zeichen; leer erlaubt | Speicherpfad, solange auf der Seite „Sicherung“ keiner gesetzt ist |
| `Backup.PgDumpPath` | string | (leer) | max. 500 Zeichen; leer erlaubt | Ordner oder Datei von pg_dump (leer = im Suchpfad) |
| `Backup.AllowedRoots` | list | (leere Liste) |  | Erlaubte Speicherorte. Ein Ordner je Zeile; leer = keine Einschränkung. |
| `Backup.TimeoutMinutes` | int | `120` | 5–1440 | Abbruch von pg_dump nach … Minuten |
| `Backup.RetryMinutes` | int | `60` | 5–1440 | Wiederholung nach Fehlschlag nach … Minuten |
| `Backup.MaxRetries` | int | `3` | 0–10 | Wiederholungen |

### Erscheinungsbild (Seite „Einstellungen“)

> Farbe und Logo der einzelnen Schulen stellen Sie unter „Schulen“ ein.

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Branding.Title` | string | `S.A.M.` | max. 80 Zeichen | Zusätzliche Zeile auf der Anmeldeseite (z. B. Name des Schulträgers). „S.A.M.“ (Vorgabe) zeigt keine zusätzliche Zeile. |
| `Branding.Subtitle` | string | (leer) | max. 80 Zeichen; leer erlaubt | Untertitel (Anmeldeseite, Browser-Tab) |
| `Branding.LogoFile` | string | (leer) | max. 500 Zeichen; leer erlaubt | Logo des Schulträgers (Dateipfad auf dem Server). .svg, .png, .jpg oder .webp, höchstens 512 KB; ersetzt das Buch-Symbol in Kopfzeile und Anmeldeseite. Relativ = zum Programmordner. |

### Ausleihe und Bestand (Seite „Einstellungen“)

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Library.InventoryPrefix` | string | `INV-` | max. 10 Zeichen; Muster `^[A-Z0-9._-]{0,10}$`; leer erlaubt | Präfix fortlaufender Inventarnummern (ohne Muster) |
| `Library.InventoryDigits` | int | `7` | 1–12 | Stellen fortlaufender Inventarnummern |
| `Library.CrossTenantCatalog` | bool | `false` |  | Schulübergreifender Katalog (Stöbern zeigt die Bestände aller Schulen) |
| `Library.AllowSelfRenewal` | bool | `true` |  | Schülerinnen und Schüler dürfen Bücher, Zeitschriften und CDs selbst verlängern |
| `Library.MaxOpenReservationsPerUser` | int | `5` | 0–100 | Offene Vormerkungen je Person |
| `Library.AnonymizeReturnedLoansAfterDays` | int | `365` | 1–3650 | Namen in zurückgegebenen Ausleihen entfernen nach … Tagen |
| `Library.AuditRetentionDays` | int | `730` | 30–3650 | Protokoll aufbewahren (Tage) |
| `Library.MaxImportRows` | int | `5000` | 10–100000 | Höchstzahl Zeilen je Import (CSV, Excel) |
| `Library.ImageFormat.Width` | int | `400` | 100–2000 | Bildbreite (Pixel). Alle gespeicherten Bilder haben diese Größe; vorhandene Bilder bleiben unverändert. |
| `Library.ImageFormat.Height` | int | `600` | 100–3000 | Bildhöhe (Pixel) |
| `Library.ImageFormat.Quality` | int | `85` | 40–100 | JPEG-Qualität (%) |
| `Library.ImageFormat.AutoNormalize` | bool | `true` |  | Bilder in den Metadaten automatisch auf die Standardgröße bringen. Beim Anmelden eines Schulträger-Administrators rechnet der Browser Bilder, die nicht die Standardgröße haben (Cover-Lauf, Abgleich, ältere Bilder), im Hintergrund um. Die Seite muss dabei geöffnet bleiben. |

### Kalender und Reservierung (Seite „Einstellungen“)

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Library.Booking.DayStart` | time | `07:30` |  | Tagesbeginn (HH:MM) |
| `Library.Booking.DayEnd` | time | `17:30` |  | Tagesende (HH:MM) |
| `Library.Booking.SlotMinutes` | int | `15` | 5–120 | Raster (Minuten). Muss 24 Stunden ohne Rest teilen (z. B. 10, 15, 20, 30, 60); Tagesbeginn und -ende müssen dazu passen. |
| `Library.Booking.MaxAdvanceDays` | int | `270` | 1–730 | Reservierung höchstens … Tage im Voraus |
| `Library.Booking.MaxHours` | int | `10` | 1–24 | Längste Reservierung (Stunden) |
| `Library.Booking.KeepDays` | int | `180` | 1–3650 | Vergangene Reservierungen aufbewahren (Tage) |

### Katalogdaten: Zwischenspeicher, Bestätigung, Abgleich (Seite „Einstellungen“)

> Die Quellen selbst (Bibliotheksverbünde, Z39.50, Open Library, Google Books, Bilder) richten Sie unter „Datenquellen“ ein.

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Library.Metadata.Cache.Enabled` | bool | `true` |  | Zwischenspeicher für abgerufene Katalogdaten |
| `Library.Metadata.Cache.TtlDays` | int | `180` | 1–3650 | Zwischenspeicher: Sätze ohne Exemplar verfallen nach … Tagen |
| `Library.Metadata.Cache.MaxEntries` | int | `50000` | 100–1000000 | Zwischenspeicher: höchstens … Sätze |
| `Library.Metadata.Cache.ServeStale` | bool | `true` |  | Zwischenspeicher: abgelaufene Daten nutzen, wenn die Quelle nicht antwortet |
| `Library.Metadata.Review.Enabled` | bool | `true` |  | Änderungen an gemeinsamen Katalogdaten müssen andere Schulen bestätigen |
| `Library.Metadata.Review.ExpireDays` | int | `90` | 0–3650 | Offene Änderungsvorschläge verfallen nach … Tagen (0 = nie) |
| `Library.Metadata.Sync.Enabled` | bool | `true` |  | Metadaten-Manager: nächtlicher Abgleich mit den Katalogquellen |
| `Library.Metadata.Sync.IntervalDays` | int | `90` | 1–3650 | Abgleich je Titel höchstens alle … Tage |
| `Library.Metadata.Sync.MaxPerRun` | int | `100` | 1–2000 | Titel je nächtlichem Lauf |
| `Library.Metadata.Sync.RunHour` | int | `3` | 0–23 | Nächtlicher Lauf ab … Uhr |
| `Library.Metadata.Sync.AdminVotesForSchools` | bool | `true` |  | Schulträger darf für eine Schule bestätigen (Vorschläge aus dem Abgleich, Stimme je Schule). Unabhängig davon übernimmt er solche Vorschläge und Änderungen im Metadaten-Manager ohne Zustimmung der Schulen (siehe [10](10-schnittstelle-routen.md), Metadaten-Manager). |

### Abruf von Katalogdaten (Seite „Datenquellen“)

> Gilt für alle Katalogquellen unten (SRU, Z39.50, Open Library, Google Books).

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Library.Metadata.Enabled` | bool | `true` |  | Katalogdaten per ISBN/EAN/ISSN abrufen |
| `Library.Metadata.UserAgent` | string | `Bibliothek-Schultraeger/2.0 (+mailto:bibliothek@example.org)` | max. 300 Zeichen | Kennung mit Kontaktadresse für die Katalogdienste. Open Library, MusicBrainz & Co. verlangen eine erreichbare Adresse, z. B. S.A.M. (+mailto:medienzentrum@stadt.example). |
| `Library.Metadata.TimeoutSeconds` | int | `12` | 2–120 | Zeitlimit je Abruf (Sekunden) |
| `Library.Metadata.MaxRecords` | int | `10` | 1–50 | Treffer je Abruf |
| `Library.Metadata.RequestsPerUserPer5Min` | int | `60` | 1–1000 | Abrufe je Person in 5 Minuten |

### Katalogquellen und Z39.50-Schnittstellen (Seite „Datenquellen“)

> Die Quellen werden bei einer Suche in dieser Reihenfolge befragt. Je Quelle lässt sich festlegen, für welche Grundarten sie gilt. Neue Quellen testen Sie am besten sofort mit „Verbindung testen“.

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Library.Metadata.Sources` | sources | (7 Einträge, siehe unten) |  | Katalogquellen |

### Abstand der Abrufe je Dienst (Seite „Datenquellen“)

> Freie Dienste erwarten Rücksicht: Zwischen zwei Abrufen am selben Dienst (auch dessen Unterdomänen) vergeht mindestens diese Zeit. 0 = keine Pause.

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Library.Metadata.HostDelaysMs` | hostdelays | (Tabelle, siehe unten) |  | Mindestabstand in Millisekunden |

### Titelbilder (Cover-Lauf) (Seite „Datenquellen“)

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Library.Metadata.Covers.Enabled` | bool | `true` |  | Cover automatisch suchen |
| `Library.Metadata.Covers.Providers` | multi | `openlibrary, googlebooks, musicbrainz, template` | `openlibrary` = Open Library; `googlebooks` = Google Books; `musicbrainz` = MusicBrainz (CDs); `template` = eigener Dienst (Vorlage) | Cover-Quellen (Reihenfolge wie angehakt) |
| `Library.Metadata.Covers.OpenLibrarySize` | enum | `L` | `S` = klein; `M` = mittel; `L` = groß (Vorgabe) | Open Library: Größe der Titelbilder. Größe `M` hat nur rund 180 Pixel Breite und wirkt auf der Standardgröße (400 × 600) unscharf. |
| `Library.Metadata.Covers.GoogleBooksApiKey` | secret | (leer) | max. 300 Zeichen | Google Books: API-Schlüssel (besser über die Umgebungsvariable) – *Geheimnis: Tabelle app_secrets, wird nie angezeigt und nicht gesichert* |
| `Library.Metadata.Covers.GoogleBooksApiKeyEnv` | string | `BIBLIOTHEK_GOOGLEBOOKS_KEY` | max. 100 Zeichen; Muster `^([A-Za-z_][A-Za-z0-9_]*)?$`; leer erlaubt | Umgebungsvariable mit dem Google-Books-Schlüssel (optional) |
| `Library.Metadata.Covers.TemplateUrl` | string | (leer) | max. 500 Zeichen; Muster `^(https?://\S+)?$`; leer erlaubt | Vorlage eines eigenen Cover-Dienstes. z. B. https://cover.example/{isbn}.jpg |
| `Library.Metadata.Covers.AllowedHosts` | list | (leere Liste) | Muster `^[A-Za-z0-9.-]+$` | Zusätzlich erlaubte Bild-Hosts. Ein Hostname je Zeile. |
| `Library.Metadata.Covers.JobMaxPerRun` | int | `150` | 1–5000 | Cover-Lauf: höchstens … Titel |
| `Library.Metadata.Covers.MaxBytes` | int | `2097152` | 65536–8388608 | Größtes Titelbild (Byte) |

### Bildauswahl bei der Aufnahme und Bildersuche (Seite „Datenquellen“)

> Die Google-Bildersuche braucht einen eigenen Zugang (API-Schlüssel) und ist standardmäßig aus.

| Schlüssel | Typ | Standard | Zulässig | Bedeutung |
|---|---|---|---|---|
| `Library.Metadata.Images.Enabled` | bool | `true` |  | Bildauswahl bei der Aufnahme |
| `Library.Metadata.Images.Providers` | multi | `openlibrary, googlebooks, amazon, musicbrainz, template` | `openlibrary` = Open Library; `googlebooks` = Google Books; `amazon` = Amazon; `musicbrainz` = MusicBrainz; `template` = eigener Dienst; `google` = Google-Bildersuche (Schlüssel nötig) | Quellen der Bildauswahl |
| `Library.Metadata.Images.MaxCandidates` | int | `16` | 1–50 | Vorschläge je Suche |
| `Library.Metadata.Images.ThumbMaxBytes` | int | `524288` | 16384–4194304 | Größte Vorschau (Byte) |
| `Library.Metadata.Images.CandidateTtlMinutes` | int | `20` | 1–240 | Vorschläge gelten … Minuten |
| `Library.Metadata.Images.AllowHttp` | bool | `false` |  | Auch unverschlüsselte Bildadressen (http) erlauben |
| `Library.Metadata.Images.AllowPrivateHosts` | bool | `false` |  | Bildadressen im lokalen Netz erlauben (nur für Tests) |
| `Library.Metadata.Images.Google.Enabled` | bool | `false` |  | Google-Bildersuche einschalten |
| `Library.Metadata.Images.Google.ApiKey` | secret | (leer) | max. 300 Zeichen | Google: API-Schlüssel (besser über die Umgebungsvariable) – *Geheimnis: Tabelle app_secrets, wird nie angezeigt und nicht gesichert* |
| `Library.Metadata.Images.Google.ApiKeyEnv` | string | `BIBLIOTHEK_GOOGLE_CSE_KEY` | max. 100 Zeichen; Muster `^([A-Za-z_][A-Za-z0-9_]*)?$`; leer erlaubt | Google: Umgebungsvariable mit dem API-Schlüssel |
| `Library.Metadata.Images.Google.Cx` | string | (leer) | max. 200 Zeichen; leer erlaubt | Google: Suchmaschinen-ID (cx) |
| `Library.Metadata.Images.Google.CxEnv` | string | `BIBLIOTHEK_GOOGLE_CSE_CX` | max. 100 Zeichen; Muster `^([A-Za-z_][A-Za-z0-9_]*)?$`; leer erlaubt | Google: Umgebungsvariable mit der Suchmaschinen-ID |
| `Library.Metadata.Images.Google.Num` | int | `8` | 1–10 | Google: Treffer je Suche |
| `Library.Metadata.Images.Google.Safe` | enum | `active` | `active` = an; `off` = aus | Google: SafeSearch |

**Zusätzliche Regeln aus `test_bib_config`:**
- `Library.Booking.SlotMinutes` muss 1440 ohne Rest teilen.
- `DayStart` und `DayEnd` müssen Vielfache des Rasters sein, und `DayEnd` muss nach `DayStart` liegen.
- `Library.InventoryPrefix` darf nur `A–Z 0–9 . _ -` enthalten, höchstens 10 Zeichen.
- Warnungen gibt es bei:
  - `Mail.Security = None` mit SMTP-Anmeldung
  - leerem `Mail.BaseUrl` bei eingeschaltetem Versand
  - der Beispieladresse `example.org` im `UserAgent`

**Fehlversuchs-Grenzen:** `Server.LoginMaxFailuresUser` 3–50 und `Server.LoginMaxFailuresIp` 20–10000, in der Oberfläche (`src/settings.rs`) und bei der Anmeldung (`get_login_limit`) gleich. Ein gespeicherter Wert außerhalb der Grenzen wird still auf die Grenze gesetzt.

## 6.3 Werte ohne Feld in der Oberfläche

Die folgenden Schlüssel haben Standardwerte in `read_app_config`, aber kein Feld in der Oberfläche. Kennwörter gehören in die Umgebungsdatei, nicht in die Einstellungen.

| Schlüssel | Standard |
|---|---|
| `Auth.Ad.AllowInsecure` | `false` |
| `Auth.Ad.BindPassword` | (leer) |
| `Database.Password` | (leer) |
| `Library.Metadata.Images.Google.Endpoint` | `https://www.googleapis.com/customsearch/v1` |
| `Mail.Password` | (leer) |

`Auth.Ad.AllowInsecure`: Ohne diesen Wert lehnt `new_bib_ldap_connection` eine AD-Verbindung ab, die weder LDAPS (`UseSsl`) noch STARTTLS (`UseStartTls`) nutzt. Mit `true` wäre eine unverschlüsselte Verbindung erlaubt. Das ist nicht empfohlen und nicht erprobt.

## 6.4 Voreingestellte Katalogquellen und Abrufabstände

| Id | Bezeichnung | Protokoll | Adresse | Grundarten | an |
|---|---|---|---|---|---|
| `dnb` | Deutsche Nationalbibliothek (SRU) | SRU | https://services.dnb.de/sru/dnb | book, magazine | True |
| `dnb-dma` | DNB Musikarchiv (SRU, CDs) | SRU | https://services.dnb.de/sru/dnb.dma | cd | True |
| `zdb` | Zeitschriftendatenbank ZDB (SRU) | SRU | https://services.dnb.de/sru/zdb | magazine | True |
| `k10plus` | K10plus (SRU, GBV/SWB) | SRU | https://sru.k10plus.de/k10plus | book, magazine, cd | True |
| `k10plus-z3950` | K10plus (Z39.50) | Z3950 | z3950.k10plus.de:20012/k10plus | book, magazine, cd | False |
| `openlibrary` | Open Library | OpenLibrary | – | book | True |
| `googlebooks` | Google Books | GoogleBooks | – | book, magazine | True |

| Dienst | Mindestabstand (ms) |
|---|---|
| archive.org | 200 |
| books.google.com | 150 |
| coverartarchive.org | 300 |
| covers.openlibrary.org | 150 |
| dnb.de | 300 |
| googleapis.com | 500 |
| k10plus.de | 300 |
| media-amazon.com | 150 |
| musicbrainz.org | 1100 |
| openlibrary.org | 1100 |
| ssl-images-amazon.com | 150 |

## 6.5 Einstellungen außerhalb von app_settings

| Ort | Inhalt |
|---|---|
| Seite *Schulen* (Tabelle `tenants`) | Je Schule: Kennung (`a–z 0–9 -`, 2–39 Zeichen), Name, Kurzname, AD-OU der Schule, AD-Gruppe bzw. OU der Lehrkräfte, Leihfristen, `maxRenewals` (0–20, Standard 2), `maxLoansPerUser` (1–200, Standard 10), aktiv, Farbe, Logo, Netze für „Stöbern ohne Anmeldung“ |
| Seite *Sicherung* (Tabelle `backup_settings`) | siehe Abschnitt [11](11-sicherung.md) |
| Seite *Grundarten* | Medienarten mit Leihfrist, Symbol, Schadenarten-Vorlage, Nummernmuster und Metadaten-Abgleich |
| Seite *Inventarnummern* | Muster und Nummernkreise |
| Seite *Etiketten-Layouts* | Druckvorlagen |
| Seite *Benachrichtigungen* (je Schule) | Mail-Einstellungen der Schule |

---

[← 5. Umgebungsvariablen BIBLIOTHEK_*](05-umgebungsvariablen.md) · [Technische Referenz](../Dokumentation.md) · [7. Anmeldung, Benutzerkonten und Rollen →](07-anmeldung-und-rollen.md)
