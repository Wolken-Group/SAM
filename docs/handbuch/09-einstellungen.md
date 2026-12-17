# Einstellungen und Erscheinungsbild

[← Verwaltung durch Bibliotheksadmins und Schulträger](08-verwaltung.md) · [Dokumentation](../index.md) · [Sicherung und Wiederherstellung →](10-sicherung.md)

## Einstellungen

### Es gibt keine Konfigurationsdatei

Alle Werte der Tabelle unten stehen in der **Datenbank** (Tabelle `app_settings`; Schlüssel = Pfad des Werts, z. B. `Library.Booking.DayStart`; Wert als JSON; direkt eingetragene API-Schlüssel getrennt in `app_secrets`) und werden in der Oberfläche bearbeitet: *Schulträger → Einstellungen* und *Schulträger → Datenquellen*. Reihenfolge: eingebaute Standardwerte < Datenbank. „Zurücksetzen“ löscht den Wert in der Datenbank. Die Datenbank sichert die Einstellungen mit.

* **Datenbank-Angaben** (die der Server braucht, bevor er die Datenbank erreicht) stehen in **Umgebungsvariablen**, unter Linux in `/etc/sam/sam.env`, unter Windows in `config\secrets.env`: `BIBLIOTHEK_DB_HOST` (127.0.0.1), `BIBLIOTHEK_DB_PORT` (5432), `BIBLIOTHEK_DB_NAME` (bibliothek), `BIBLIOTHEK_DB_USER` (bibliothek), `BIBLIOTHEK_DB_SSLMODE` (Prefer), `BIBLIOTHEK_DB_POOL` (40) und das Kennwort `BIBLIOTHEK_DB_PASSWORD`. Die Oberfläche zeigt sie nur an. Kennwörter (AD, SMTP) stehen ebenfalls nur in der Umgebungsdatei; die Oberfläche kennt nur die **Namen** der Variablen.
* **Erste Einrichtung:** Die AD-Angaben trägt die Schulträger-Administration in der Oberfläche ein (`install.sh` hat keine AD-Optionen mehr); der Windows-Installer legt Anfangswerte dort an. Das AD ist optional: ohne `Auth.Ad.Host` startet der Server und meldet nur lokale Konten an; ist ein Host eingetragen, müssen `BaseDn` und `BindUser` stimmen (sonst Abbruch mit Hinweis).
* **Wiederherstellung:** `sam --ignore-db-settings` startet nur mit den Standardwerten. Alle Werte löschen: `DELETE FROM app_settings; DELETE FROM app_secrets;`.

Werte mit Neustart (Adresse, Worker) gelten nach `sudo systemctl restart sam`, alle anderen sofort. Alle nicht genannten Werte haben Standardwerte.

| Abschnitt / Schlüssel | Bedeutung | Standard |
|---|---|---|
| `Server.Prefix` | Lauschadresse (nur `http://`, hinter nginx) | `http://127.0.0.1:8080/` |
| `Server.Workers` | gleichzeitig bearbeitete Anfragen (1–64) | 8 |
| `Server.SessionMinutes` / `SessionIdleMinutes` | absolute / Leerlauf-Sitzungsdauer | 480 / 60 |
| `Server.TrustProxy` | `X-Real-IP`/`X-Forwarded-Proto` von nginx beachten | true |
| `Server.LoginMaxFailuresUser` / `LoginMaxFailuresIp` | Fehlversuche in 15 Minuten, nach denen ein Benutzername bzw. eine IP-Adresse 15 Minuten gesperrt wird. Die IP-Grenze muss so hoch sein, dass Tippfehler einer ganzen Schule hinter einem gemeinsamen NAT nicht alle aussperren | 5 / 200 |
| `Database.*` | Host, Port, Name, User, `PasswordEnv`, `MaxPoolSize`, `SslMode` | lokal, Pool 40 |
| `Auth.Ad.Host/Port/UseSsl/UseStartTls/BaseDn/BindUser/BindPasswordEnv` | AD-Anbindung; `Host` leer = **kein AD**, nur lokale Konten | Port 636, LDAPS |
| `Auth.Ad.AdminGroupDn` / `AdminUsers` | Schulträger-Administratoren (fester Zugang; weitere über die Oberfläche, siehe [„Schulträger-Administratoren aus dem AD verwalten“](04-anmeldung-benutzer-rechte.md#schulträger-administratoren-aus-dem-ad-verwalten)). Im AD-Betrieb ohne **jeden** dieser Einträge warnt der Start | – |
| `Auth.Ad.AdminGroupMaxMembers` | größte zulässige Mitgliederzahl einer in der Oberfläche eingetragenen Administratorengruppe (1–1000) | 50 |
| `Auth.Ad.BrowseRoots` | OUs (DNs), die der Verzeichnis-Browser **zusätzlich** zur Schul-OU auch Bibliotheksadmins zeigt, z. B. eine gemeinsame Gruppen-OU (die Schulträger-Administration sieht ohnehin alles unter `BaseDn`). Bereiche anderer Schulen darin (eingetragene Schul-OU oder OU mit dem Namen der Schulnummer) bleiben Bibliotheksadmins verborgen. Nur hier einstellbar | leer |
| `Auth.Ad.Cleanup.Enabled` / `GraceDays` / `MaxRemovalPercent` | Löschen von Konten, die im AD fehlen: ein/aus, Karenzzeit in Tagen, Schutzgrenze in Prozent (siehe [„Abgleich und Bereinigung“](04-anmeldung-benutzer-rechte.md#abgleich-und-bereinigung)) | true / 7 / 25 |
| `Mail.Mode` | `Off` (keine Mails), `Smtp` (SMTP-Server) oder `Pickup` (statt Versand `.eml`-Dateien in einen Ordner, zum Ausprobieren) | `Off` |
| `Mail.Host` / `Port` / `Security` | SMTP-Server, Port (587 oder 25), `StartTls` oder `None`. **Port 465 mit sofortiger TLS-Verbindung wird nicht unterstützt** | – / 587 / `StartTls` |
| `Mail.User` / `PasswordEnv` | Anmeldung am SMTP-Server (leer = ohne Anmeldung); das Kennwort steht in der Umgebungsvariablen, z. B. in `/etc/sam/sam.env`. Der Name muss mit `BIBLIOTHEK_` oder `SAM_` beginnen und darf keine Variable eines anderen Zwecks sein (Datenbank, AD, GitHub; gilt ebenso für `Auth.Ad.BindPasswordEnv` und die Google-Schlüssel) | `BIBLIOTHEK_SMTP_PASSWORD` |
| `Mail.From` / `FromName` / `ReplyTo` | Absender; `From` muss eine gültige Adresse sein, sonst startet der Dienst nicht | – / `Bibliothek` |
| `Mail.BaseUrl` | Adresse der Bibliothek, die am Ende jeder Mail steht (z. B. `https://bibliothek.schule.example/`) | leer |
| `Mail.PickupDirectory` | Ordner für `.eml`-Dateien bei `Mode: Pickup` (relativ zum Programmordner oder absolut) | `mail-out` |
| `Mail.DailyRunHour` | ab dieser Uhrzeit (0–23) werden Erinnerungen, Mahnungen und Sammelmails eingeplant | 7 |
| `Mail.MaxAttempts` / `BatchSize` / `KeepDays` / `TimeoutSeconds` | Versuche je Mail / Mails je Lauf (alle 15 Sekunden) / Aufbewahrung versendeter Mails in Tagen / Zeitlimit des SMTP-Servers | 5 / 40 / 60 / 20 |
| `Branding.Title` | Zusätzliche Zeile auf der Anmeldeseite, z. B. der Name des Schulträgers (höchstens 80 Zeichen). Kopfzeile und Browser-Tab zeigen immer „S.A.M.“. | `S.A.M.` |
| `Branding.Subtitle` | Zeile unter dem Titel auf der Anmeldeseite und im Tab-Titel (höchstens 80 Zeichen, darf leer sein) | leer |
| `Branding.LogoFile` | Logo des Schulträgers: Pfad (absolut oder relativ zum Programmordner) zu einer `.svg`-, `.png`-, `.jpg`- oder `.webp`-Datei bis 512 KB. Leer = das mitgelieferte Zeichen (Buch mit Lesezeichen). Eine falsche Angabe verhindert den Start mit einer klaren Meldung | leer |
| `Library.InventoryPrefix` / `InventoryDigits` | Rückfall: Nummern für Grundarten, für die **kein Muster** eingetragen ist (z. B. `INV-0000123`). Die Muster selbst pflegt der Schulträger in der Oberfläche (*Inventarnummern*), nicht in der Konfiguration | `INV-`, 7 |
| `Library.CrossTenantCatalog` | Katalog zeigt Medien aller Schulen (Ausleihe bleibt je Schule) | false |
| `Library.AllowSelfRenewal` | Benutzer dürfen Bücher selbst verlängern | true |
| `Library.MaxOpenReservationsPerUser` | offene Vormerkungen je Person | 5 |
| `Library.AnonymizeReturnedLoansAfterDays` | Entleiher zurückgegebener Ausleihen wird anonymisiert (0 = nie) | 365 |
| `Library.AuditRetentionDays` | Aufbewahrung des Protokolls (0 = unbegrenzt) | 730 |
| `Library.MaxImportRows` | Zeilen je CSV-Import | 5000 |
| `Library.ImageFormat.AutoNormalize` | Bilder in den Metadaten, die nicht Standardgröße haben (Cover-Lauf, Abgleich, ältere), rechnet die Oberfläche eines angemeldeten Schulträger-Administrators selbsttätig um (der Server hat keine Bildbibliothek, der Browser rechnet, die Seite muss offen bleiben) | true |
| `Library.ImageFormat.Width` / `Height` / `Quality` | Standardgröße aller Titelbilder in Pixel (Breite 100–2000, Höhe 100–3000) und JPEG-Qualität (40–100) – siehe [„Einheitliche Bildgröße“](07-katalogdaten.md#einheitliche-bildgröße). **Vor dem Einsatz festlegen** | 400 / 600 / 85 |
| `Library.Metadata.Review.Enabled` | Änderungen an gemeinsamen Katalogdaten müssen von einer anderen Schule bestätigt werden; `false` = alle Änderungen gelten sofort | true |
| `Library.Metadata.Review.ExpireDays` | nach so vielen Tagen verfällt ein offener Änderungsvorschlag (0 = nie) | 90 |
| `Library.Metadata.Sync.Enabled` | Metadaten-Abgleich (Metadaten-Manager) insgesamt ein/aus; zusätzlich muss er je Grundart eingeschaltet sein (Seite *Grundarten*) und `Library.Metadata.Enabled` an sein | true |
| `Library.Metadata.Sync.IntervalDays` | ein Titel wird höchstens alle so viele Tage geprüft (1–3650) | 90 |
| `Library.Metadata.Sync.MaxPerRun` | so viele Titel prüft ein Lauf höchstens (1–2000) | 100 |
| `Library.Metadata.Sync.RunHour` | Uhrzeit (Serverzeit, 0–23), ab der der nächtliche Lauf einmal am Tag startet | 3 |
| `Library.Metadata.Sync.AdminVotesForSchools` | die Schulträger-Administration darf Vorschläge aus dem Abgleich **für eine Schule** bestätigen; `false` = nur die Bibliotheksadmins der Schulen | true |
| `Library.Metadata.Enabled` | Katalogdaten- und Cover-Suche insgesamt ein/aus | true |
| `Library.Metadata.UserAgent` | **Bitte anpassen:** Kontaktadresse im User-Agent; Open Library, MusicBrainz u. a. verlangen eine erreichbare Adresse | Platzhalter |
| `Library.Metadata.TimeoutSeconds` / `MaxRecords` | Zeitlimit je Anfrage / Treffer je Suche | 12 / 10 |
| `Library.Metadata.RequestsPerUserPer5Min` | Begrenzung je Lehrkraft (Schutz vor Missbrauch und vor Sperren der Dienste) | 60 |
| `Library.Metadata.HostDelaysMs` | Mindestabstand in Millisekunden zwischen zwei Anfragen je Dienst (Fair-Use; gilt für den Host und seine Unterdomänen) | je Dienst (u. a. `openlibrary.org` 1100) |
| `Library.Metadata.Sources` | Liste der Katalogquellen (ersetzt die Standardliste **vollständig**, wenn angegeben); `Protocol` `SRU`, `Z3950`, `OpenLibrary` oder `GoogleBooks` | siehe unten; bearbeitbar unter *Schulträger → Datenquellen* |
| `Library.Metadata.Covers.Enabled` / `Providers` | Cover-Suche; Reihenfolge der Anbieter: `openlibrary`, `googlebooks`, `musicbrainz`, `template` | an |
| `Library.Metadata.Covers.GoogleBooksApiKeyEnv` | Name der Umgebungsvariablen mit einem optionalen Google-API-Schlüssel (höheres Kontingent) | `BIBLIOTHEK_GOOGLEBOOKS_KEY` |
| `Library.Metadata.Covers.TemplateUrl` / `AllowedHosts` | eigener Bilddienst, z. B. `https://bilder.example/cover/{isbn}.jpg` (`{isbn}`/`{ean}`); der Host wird automatisch freigegeben | leer |
| `Library.Metadata.Covers.JobMaxPerRun` | Cover je Lauf von „Cover nachladen“ | 150 |
| `Library.Metadata.Cache.Enabled` | Zwischenspeicher für abgerufene Katalogdaten (als Katalogsätze ohne Exemplar) ein/aus | an |
| `Library.Metadata.Cache.TtlDays` | wie lange **abgerufene** Katalogdaten ohne Exemplar als aktuell gelten (0 = unbegrenzt); danach werden sie als „evtl. veraltet“ angeboten und beim nächsten Abruf erneuert, nach der **doppelten** Frist beim täglichen Aufräumen gelöscht. Katalogsätze **mit Exemplaren** laufen nie ab | 180 |
| `Library.Metadata.Cache.MaxEntries` | höchstens so viele **abgerufene** Katalogsätze ohne Exemplar; die am längsten unbenutzten werden beim täglichen Aufräumen entfernt (Sätze mit Exemplaren zählen nicht mit) | 50000 |
| `Library.Metadata.Cache.ServeStale` | bei nicht erreichbarem Katalog auch abgelaufene Einträge anbieten | true |
| `Library.Metadata.Images.Enabled` | Bildauswahl (Vorschläge beim Katalogisieren) ein/aus; aus = nur „Cover suchen“ | an |
| `Library.Metadata.Images.Providers` | Bildquellen in dieser Reihenfolge: `openlibrary`, `googlebooks`, `amazon` (ohne Schlüssel), `musicbrainz` (CDs), `template`; optional `google` (nur mit eigenem Schlüssel). Die Vorschläge werden reihum aus den Quellen entnommen. Nicht verfügbare Quellen werden übersprungen | `openlibrary`, `googlebooks`, `amazon`, `musicbrainz`, `template` |
| `Library.Metadata.Images.MaxCandidates` / `ThumbMaxBytes` / `CandidateTtlMinutes` | Vorschläge je Suche (höchstens 30) / größte Vorschaugröße in Bytes / wie lange eine Auswahlliste auf dem Server bleibt | 16 / 524288 / 20 |
| `Library.Metadata.Images.AllowHttp` / `AllowPrivateHosts` | Abruf auch über `http://` bzw. von Adressen im eigenen Netz erlauben. **Nur zum Testen ändern** (Schutz vor Server-seitigen Anfragen auf interne Adressen, siehe [„Sicherheit“](11-betrieb.md#sicherheit-und-datenschutz)) | false / false |
| `Library.Metadata.Images.Google.Enabled` / `ApiKey` / `ApiKeyEnv` / `Cx` / `CxEnv` / `Num` / `Safe` | Google-Bildersuche (Custom Search JSON API): Schlüssel und Suchmaschinen-ID bevorzugt aus den Umgebungsvariablen `BIBLIOTHEK_GOOGLE_CSE_KEY` und `BIBLIOTHEK_GOOGLE_CSE_CX` (Namen einstellbar), sonst aus `ApiKey`/`Cx`; `Num` Ergebnisse je Anfrage (1–10), `Safe` = `active` oder `off` | **aus** / – / 8 / `active` |
| `Library.Booking.DayStart` / `DayEnd` | Zeitfenster des Kalenders je Tag | 07:30 / 17:30 |
| `Library.Booking.SlotMinutes` | Raster der Reservierungen, 5–120 Minuten und ein Teiler von 24 Stunden (z. B. 10, 15, 20, 30, 60); `DayStart`/`DayEnd` müssen Vielfache davon sein (sonst startet der Dienst nicht) | 15 |
| `Library.Booking.MaxHours` / `MaxAdvanceDays` | längste Reservierung / wie weit im Voraus | 10 / 270 |
| `Library.Booking.KeepDays` | Aufbewahrung beendeter Reservierungen in Tagen (stornierte werden nach 30 Tagen gelöscht; 0 = nie) | 180 |
| `Backup.DefaultPath` | Speicherpfad, der gilt, solange in der Oberfläche keiner eingetragen ist. Leer = `/var/lib/sam/backups` bzw. `<Programmordner>\backups` | leer |
| `Backup.PgDumpPath` | Ordner mit `pg_dump`/`pg_restore` oder Pfad von `pg_dump`, falls nicht im `PATH` (Ubuntu: nicht nötig). Ein falscher Pfad wird **nicht** durch die Suche ersetzt, sondern gemeldet. Nur ein lokaler Ordner oder die Datei `pg_dump` selbst – kein Netzwerkpfad, kein anderes Programm | leer |
| `Backup.AllowedRoots` | Liste von Ordnern, unter denen der Speicherpfad liegen muss (z. B. `["/mnt/sicherung"]`); leer = keine Einschränkung | `[]` |
| `Backup.TimeoutMinutes` | Zeitlimit eines Sicherungslaufs (5–1440) | 120 |
| `Backup.RetryMinutes` / `MaxRetries` | Wartezeit (5–1440) und Höchstzahl (0–10) der Wiederholungen nach einem fehlgeschlagenen **automatischen** Lauf | 60 / 3 |

Leihfristen, maximale Verlängerungen und maximale Ausleihen je Person stellt der Schulträger **je Schule** in der Oberfläche ein. **Intervall, Speicherpfad, Aufbewahrung und Inhalte der Sicherung** stehen **nicht** in dieser Datei, sondern in der Datenbank (Schulträger → *Sicherung*); die `Backup.*`-Schlüssel oben sind nur die technischen Grenzen dazu.

## Erscheinungsbild

Die Oberfläche ist **bunt und kindgerecht**: Grundfarben aus der **Stadtflagge** von Brandenburg an der Havel (Blau = Neustadt, Weiß = Havel, Grün = Altstadt) und dem **roten Stadttor** aus dem Wappen, dazu fröhliche Akzente (Gelb, Orange, Lila, Türkis). Alle Farben stehen als Variablen am Anfang von `www/style.css`.

| Rolle | Wert | Verwendung |
|---|---|---|
| Havelblau | `#1f6fd1` | Schaltflächen, Links, Bildmarke, erste Diagrammreihe |
| Altstadtgrün | `#1d8a4b` / hell `#2fb36a` | Havel-Welle der Bildmarke, Gruppe *Entdecken*, „verfügbar“ |
| Stadttor-Rot | `#c8372d` | Lesezeichen der Bildmarke, Gruppe *Schulträger*, Zähler im Menü |
| Akzente | Gelb `#ffc21a`, Orange `#d2550f`, Lila `#7a43c9`, Türkis `#0e7f8c` | Farbband unter der Kopfzeile, Themen-Kacheln, Menügruppen |
| Schulfarbe | je Schule (`tenants.brand_color`) | Schulzeichen in der Kopfzeile, Begrüßungsfläche im Stöbern |

* **Logo und Farbe je Schule.** Schulträger → *Schulen* → *Bearbeiten* → *Erscheinungsbild in S.A.M.*: Farbvorschläge (alle mit weißer Schrift gut lesbar) oder eine eigene Farbe; Logo als PNG, JPEG, WebP oder GIF (der Browser verkleinert auf 480 Pixel, der Server nimmt höchstens 256 KB an; **kein SVG**). Personen sehen Farbe und Logo **ihrer** Schule; der Schulträger sieht die oben gewählte Schule (bei „Alle Schulen“ die Standardfarbe). Ist die Schulfarbe hell, wird die Schrift darauf automatisch dunkel.
* **Bildmarke und Wortmarke.** `www/brand-mark.svg` (= `favicon.svg`): offenes Buch über der Havel-Welle mit rotem Lesezeichen und gelber Sonne; daneben die Wortmarke **„S.A.M.“** in den Stadtfarben (S Havelblau, A Altstadtgrün, M Stadttor-Rot, die Punkte Sonnengelb), darunter „Schul-Ausleih- und Medienverwaltung“ (in der Kopfzeile erst ab 1100 Pixel Fensterbreite, auf der Anmeldeseite immer). Ein Logo des Schulträgers (`Branding.LogoFile`) ersetzt die Bildmarke.
* **Ansprache.** Schülerinnen und Schüler (keine Lehrkraft, keine Rechte) werden im Stöbern und unter *Meine Ausleihen* mit „du“ angesprochen, alle anderen mit „Sie“.
* **Logo des Schulträgers.** Mit `Branding.LogoFile` erscheint das Logo des Schulträgers anstelle der Bildmarke, in der Kopfzeile und auf der Anmeldeseite auf einer **weißen Kachel**, damit auch Logos mit dunkler oder farbiger Schrift lesbar bleiben. Die Datei wird beim Start eingelesen und aus dem Speicher ausgeliefert; nach einem Austausch ist ein Neustart nötig (`sudo systemctl restart sam`). Das Favicon im Tab bleibt das mitgelieferte Zeichen.
* **Das Wappen der Stadt ist nicht enthalten.** Wappen und Stadtlogo sind amtliche Zeichen; ich habe sie weder nachgezeichnet noch aus dem Netz geladen. Wenn die Stadt oder der Schulträger die Nutzung erlaubt, legen Sie die offizielle Datei (am besten als SVG) auf den Server und tragen den Pfad bei `Branding.LogoFile` ein.
* **Titel.** `Branding.Title` und `Subtitle` werden ausschließlich als Text dargestellt (keine HTML-Auszeichnung).
* **Programmversion.** Die Fußzeile nennt hinter der Urheberzeile die Programmversion (`Version <Nummer>`); mit dem Mauszeiger darüber erscheint „Programmversion“. Sie ist die erste Angabe, die Sie bei einer Fehlermeldung oder Rückfrage nennen sollten. Die Zahl steht in der Datei `VERSION` (eine Zeile) im Programmordner; Sicherungen tragen dieselbe Zahl im Manifest (Seite *Sicherung*, Spalte *Version*).

### Altersgerechte Darstellung

Der Schulträger legt je Schule die **Altersstufen** fest (*Schulen* → *Bearbeiten* → *Altersstufen der Schule*). Danach richtet sich das Aussehen von Stöbern, Titelseite und *Meine Ausleihen*:

| Stufe | Klassen | Darstellung |
|---|---|---|
| Grundschule (`gs`) | 1–6 | verspielt: größere Schrift (nur für Schülerinnen und Schüler, 17,5 statt 16 Pixel), runde Formen, große Karten und höchstens acht Themen-Kacheln, einfache Wörter; für Kinder ohne die Filter *Sprache* und *Erscheinungsjahr* |
| Oberschule / Sek. I (`os`) | 7–10 | bunt (Standarddarstellung) – gilt auch für Schulen **ohne** Angabe und für „Alle Schulen“ |
| Gymnasiale Oberstufe / Sek. II (`gy`) | 11–13 | sachlich: kleine Rundungen, Themen als ruhige Liste ohne Symbole, keine Dekoration, Anrede mit „Sie“, auf der Titelseite alle Angaben aufgeklappt |

* **Mehrere Stufen** (z. B. Gymnasium mit Klasse 7–13 oder eine Gesamtschule): Im Stöbern erscheint *Darstellung:* mit einem Knopf je Stufe. Jede Person wählt selbst; der Browser merkt sich die Wahl je Schule (`localStorage`, Schlüssel `leihma.age.<Schule>`). Voreingestellt ist die jüngste Stufe. Die Wahl ändert nur das Aussehen, nicht, was jemand sieht oder darf.
* **Lehrkräfte und Verwaltung** sehen die Formen ihrer Schule, aber keine größere Grundschrift und alle Filter; sie werden immer mit „Sie“ angesprochen.
* Die Stufen stehen in `tenants.age_groups` (Werte `gs`, `os`, `gy`; Prüfregel in der Datenbank). Die Darstellung steuert das Attribut `data-age` am `html`-Element; die Regeln stehen in `www/style.css` im Abschnitt [„Altersgerechte Darstellung“](#altersgerechte-darstellung).

---

[← Verwaltung durch Bibliotheksadmins und Schulträger](08-verwaltung.md) · [Dokumentation](../index.md) · [Sicherung und Wiederherstellung →](10-sicherung.md)
