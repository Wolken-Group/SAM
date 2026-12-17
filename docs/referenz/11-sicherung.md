# 11. Sicherung und Wiederherstellung

[← 10. Schnittstelle: Routen (src/http/routes.rs)](10-schnittstelle-routen.md) · [Technische Referenz](../Dokumentation.md) · [12. Betrieb: nginx, systemd, Protokoll, Wartung →](12-betrieb.md)

**Auf dieser Seite:** [11.1 Gesamtsicherung (Seite *Sicherung*, Tabelle `backup_settings`)](#111-gesamtsicherung-seite-sicherung-tabelle-backup_settings) · [11.2 Sicherung je Schule mit Revisionen](#112-sicherung-je-schule-mit-revisionen) · [11.3 sam restore](#113-sam-restore) · [11.4 Tägliche Sicherung per cron (nur Linux, durch install.sh)](#114-tägliche-sicherung-per-cron-nur-linux-durch-installsh)

Es gibt zwei Arten von Sicherungen:

| | Gesamtsicherung | Sicherung je Schule (Revision) |
|---|---|---|
| Inhalt | ganze Datenbank (pg_dump) und Abschrift der Einstellungen | Daten **einer** Schule als JSON-Zeilen |
| Zuständig | Schulträger (Seite *Sicherung*) | Bibliotheksadmin der Schule (Seite *Sicherung der Schule*), Schulträger für jede Schule |
| Ordner | `<Speicherpfad>/bibliothek-JJJJMMTT-HHMMSS/` | `<Speicherpfad>/mandanten/<schule>/bibliothek-<schule>-JJJJMMTT-HHMMSS/` |
| Zurückspielen | `sam restore` (ganze Datenbank, Dienst beenden) | in der Oberfläche nach Vorschau, nur diese Schule, im laufenden Betrieb; oder `sam restore --database …` |

Es läuft immer nur **ein** Sicherungsauftrag gleichzeitig (Gesamt, Schule, Vorschau oder Wiederherstellung; `start_backup_job` in `src/backup/mod.rs`). Ein zweiter Auftrag wird mit 409 abgewiesen.

## 11.1 Gesamtsicherung (Seite *Sicherung*, Tabelle `backup_settings`)

| Feld | Standard | Zulässig |
|---|---|---|
| `enabled` | `false` | ein/aus |
| `mode` | `daily` | `hours` (alle n Stunden), `daily`, `weekly` |
| `everyHours` | 24 | 1–168 |
| `atTime` | `02:00` | `HH:MM` |
| `weekday` | 1 | 1 = Montag … 7 = Sonntag (ISO, `BACKUP_WEEKDAYS` in `app.js`, Berechnung in `get_backup_planned_time`) |
| `path` | leer: `Backup.DefaultPath`, sonst `/var/lib/bibliothek/backups` bzw. `<Programmordner>\backups` | höchstens 500 Zeichen, unter `Backup.AllowedRoots`, falls gesetzt |
| `keepCount` | 14 | 1–365 aufbewahrte Gesamtsicherungen |
| `keepDays` | 0 | 0–3650; 0 = keine Grenze nach Alter. Sonst werden ältere Sicherungen gelöscht, die neueste bleibt immer. |
| `contents` | `catalog,loans,images,audit,config` | siehe unten |
| `tenantWithFull` | `false` | „Jede Schule mit sichern“: nach jeder Gesamtsicherung zusätzlich eine Revision je aktiver Schule (Art `manual` bzw. `auto`, Beschreibung „Mit Gesamtsicherung …“) |
| `tenantKeepCount` | 14 | 1–365, Voreinstellung „Revisionen je Schule behalten“ |
| `tenantKeepDays` | 0 | 0–3650, Voreinstellung „Revisionen je Schule höchstens … Tage“ |

„Jetzt sichern“ nimmt eine **Beschreibung** (höchstens 300 Zeichen, `POST /api/admin/backup/run` mit `{description}`), die im Manifest und in der Liste steht.

**Inhalte:**

| Schlüssel | Bezeichnung | Standard |
|---|---|---|
| `catalog` | Stammdaten und Bestand: Schulen, Benutzer, **lokale Konten**, Rechte, Einstellungen, Grundarten, Medien, Kategorien, Gruppen, Schäden, Muster, Änderungsvorschläge. Ist Voraussetzung für alle anderen Datenbank-Inhalte. | ja |
| `loans` | Ausleihen, Vormerkungen, Kalender | ja |
| `images` | Titelbilder und Fotos | ja |
| `audit` | Protokoll | ja |
| `mailqueue` | Mail-Warteschlange | nein |
| `config` | Abschrift der Einstellungen (`settings.json`, ohne Kennwörter und Schlüssel) und Logo | ja |

**Aufbau einer Gesamtsicherung:** ein Ordner `bibliothek-JJJJMMTT-HHMMSS` mit:
- `database.dump` (pg_dump im Custom-Format)
- `config/` (falls gewählt)
- `manifest.json`: `scope: "all"`, Version, Schema, Art, Beschreibung, Inhalte, Größe und SHA-256 jeder Datei, `checksum` (SHA-256 über die sortierte Dateiliste), `database.excludedData` (ohne Daten gesicherte Tabellen)

**Prüfen und Herunterladen:** *Prüfen* rechnet die SHA-256-Prüfsummen aller Dateien und die Gesamtprüfsumme nach (`test_revision_files`); die Lesbarkeit des Archivs (`pg_restore --list`) prüft bereits jeder Lauf direkt nach dem Sichern (`verified` im Manifest). *Herunterladen* liefert den Ordner als ZIP (unkomprimiert, die Daten sind bereits gepackt). Sicherungen ohne `checksum`/`scope` im Manifest werden weiter gelistet, geprüft und zurückgespielt.

**Ablauf eines Laufs:**
- Ein Lauf schreibt zuerst in `.partial-…` und benennt erst am Ende um.
- Bei einem Fehler wiederholt er nach `Backup.RetryMinutes`, höchstens `Backup.MaxRetries` Mal.
- pg_dump wird nach `Backup.TimeoutMinutes` abgebrochen.

**Was nicht gesichert wird (Struktur ja, Daten nein):**
- `app_secrets` (direkt eingetragene API-Schlüssel) und die Umgebungsdatei. Kennwörter und API-Schlüssel müssen Sie selbst aufbewahren.
- **`rescue_access`:** Zustand und Code-Hash des Notfallzugangs. Eine Wiederherstellung darf keinen früheren Notfallcode wieder gültig machen; nach dem Zurückspielen ist der Notfallzugang aus. *Annahme.*
- `mail_outbox`, wenn der Inhalt `mailqueue` nicht gewählt ist.

**Außerdem gesichert werden** der Verlauf des Notfallzugangs und die Ereignisse der Domänencontroller (`rescue.*`, `ad.server.*` in `audit_log`, Inhalt `audit`), `backup_runs` (Verlauf aller Läufe) und `backup_tenant_settings` (Zeitpläne der Schulen). Der Fail-Over-Zustand der Domänencontroller liegt nur im Speicher und gehört nicht zur Sicherung.

**Linux:** Ein anderer Zielordner muss in systemd freigegeben werden:

```
sudo systemctl edit bibliothek
[Service]
ReadWritePaths=/mnt/sicherung
```

## 11.2 Sicherung je Schule mit Revisionen

Jede Schule kann ihre Daten unabhängig sichern und zurückspielen. Eine **Revision** ist ein Stand der Schule zu einem Zeitpunkt. Speicherpfad, Voreinstellungen und Gesamtsicherung bleiben beim Schulträger.

| Feld (`PUT /api/backup/school`) | Standard | Zulässig |
|---|---|---|
| `enabled` | `false` | Zeitplan der Schule ein/aus |
| `mode` | `daily` | `hours`, `daily`, `weekly` |
| `everyHours` | 24 | 1–168 |
| `atTime` | `03:00` | `HH:MM` |
| `weekday` | 1 | 1–7 |
| `keepCount` | leer = Voreinstellung (`tenantKeepCount`) | 1–365 |
| `keepDays` | leer = Voreinstellung (`tenantKeepDays`) | 0–3650 |
| `contents` | `catalog,loans,images,audit` | `catalog` ist immer dabei |

**Inhalt einer Revision** (Teile in `src/backup/tenant.rs`): Schule (Stammdaten), Titelbilder, gemeinsame Katalogsätze der Schule (nur ergänzt), schulinterne Katalogsätze, Gruppen und Sets, Kategorien, Schadenarten, Benutzergruppen und Mitglieder, Rechte, Benachrichtigungs-Einstellungen, Leihfristen je Grundart, Logo, Benutzer der Schule, lokale Konten der Schule (ohne Schulträger-Konten, nur ergänzt), Medien und Geräte, Schäden an Exemplaren, Ausleihen, Vormerkungen, Kalender-Reservierungen, Änderungsvorschläge und Bestätigungen der Schule, Protokoll der Schule (nur ergänzt).

**Nicht in einer Revision:** Mail-Warteschlange (würde alte Mails erneut senden), Einstellungen, Grundarten, Inventarnummern-Muster und Etiketten des Schulträgers, Notfallzugang, Zeitplan der Schule selbst (`backup_tenant_settings`; eine Wiederherstellung ändert den Zeitplan nicht), Ereignisse ohne Schule (z. B. `ad.server.*`).

**Aufbau:** `bibliothek-<schule>-JJJJMMTT-HHMMSS/` mit `data/<teil>.jsonl.gz` (eine JSON-Zeile je Datensatz, `row_to_json`) und `manifest.json` (`format: 2`, `scope: "tenant"`, Schule, Art `manual` | `auto` | `pre-restore`, Beschreibung, Version, Schema, Teile mit Zeilen und Spalten, Dateien mit SHA-256, `checksum`).

**Wiederherstellen (nur nach Vorschau):**
1. *Vorschau* (`…/preview`): Trockenlauf in derselben Transaktion wie die echte Wiederherstellung, am Ende `ROLLBACK`. Zeigt je Teil neu / geändert / gelöscht / unverändert / übersprungen. Die Vorschau ist **30 Minuten** gültig und nur einmal verwendbar.
2. *Wiederherstellen* (`…/restore` mit `previewId` und optionalem Anlass): vorher legt der Server automatisch eine Revision `pre-restore` an (die zurückzuspielende Revision ist dabei vor der Aufbewahrung geschützt). Dann wird die Schule in **einer** Transaktion (`lock_timeout` 30 s) auf den Stand der Revision gebracht.

**Regeln beim Zurückspielen:**
- Nur Zeilen der Schule werden gelöscht oder geändert. Jede Zeile der Revision wird vor dem Schreiben gegen die Schulbedingung geprüft; fremde Zeilen werden verworfen und gemeldet.
- Benutzer werden nur ergänzt oder aktualisiert, nie gelöscht (AD bzw. Kontenverwaltung ist führend). Lokale Konten werden nur ergänzt (Kennwörter werden nicht zurückgedreht). Protokoll, gemeinsame Katalogsätze und Bilder werden nur ergänzt.
- Inzwischen an eine andere Schule umgesetzte Medien (und deren Ausleihen) werden übersprungen und gemeldet.
- Sequenzen werden nachgezogen.

**Mandantengrenzen:** Bibliotheksadmins sehen nur Revisionen, Status und Ergebnisse ihrer Schule; Name und Manifest einer Revision müssen zur Schule passen, sonst 404. Die Routen der Gesamtsicherung sind für sie gesperrt (403).

**Protokoll:** `backup.tenant.*` (Lauf, Einstellungen, Vorschau, Wiederherstellung, Fehler) mit der Schule in `audit_log`; jeder Lauf steht in `backup_runs` (`scope = 'tenant'`, `tenant_id`, `operation` = `backup` | `restore` | `preview`, `description`, `checksum`).

## 11.3 sam restore

```
sam restore --backup-dir <Ordner> [--database <Name>] [--force] [--verify-only] [--dry-run] [--extract-tenant <schule> [--out-dir <Ordner>]] …
```

Kennwörter gehen nur über `PGPASSWORD` an `pg_restore`/`psql`, nie über die Kommandozeile. Exit-Code 0 = OK, 1 = Fehler.

| Parameter | Standard | Wirkung |
|---|---|---|
| `--backup-dir` | – | Ordner einer Gesamtsicherung (`manifest.json`, `database.dump`) **oder** einer Revision (`manifest.json`, `data/`) |
| `--database` | `bibliothek_wiederherstellung` | Zieldatenbank. Gesamtsicherung: wird neu angelegt (bewusst nicht die laufende). Revision: **vorhandene** Datenbank, in der nur diese Schule zurückgespielt wird. |
| `--pg-host` / `--pg-port` | `127.0.0.1` / `5432` | Datenbankserver |
| `--pg-user` | `bibliothek` | Eigentümer der zurückgespielten Objekte |
| `--pg-admin-user` | wie `--pg-user` | legt die Datenbank an und löscht sie (braucht CREATEDB) |
| `--pg-password-env` | `BIBLIOTHEK_DB_PASSWORD` | Variable mit dem Kennwort von `--pg-user`. Ist sie nicht gesetzt, wird ohne Kennwort verbunden (`.pgpass` oder `trust`). |
| `--pg-admin-password-env` | wie `--pg-password-env` | Kennwort von `--pg-admin-user` |
| `--pg-bin-dir` | – | Ordner mit `pg_restore` und `psql` |
| `--force` | – | Gesamtsicherung: vorhandene Datenbank gleichen Namens ersetzen. Revision: ohne Rückfrage zurückspielen. |
| `--verify-only` | – | Nur Prüfsummen und Lesbarkeit prüfen |
| `--dry-run` | – | Nur bei Revisionen: Vorschau, nichts wird geändert |
| `--extract-tenant` | – | Nur bei Gesamtsicherungen: spielt die Sicherung in eine Hilfsdatenbank (`--database`, Standard `bibliothek_wiederherstellung`) und löst daraus eine Revision der genannten Schule heraus. Sie lässt sich danach in der Oberfläche (unter `mandanten/<schule>/` im Speicherpfad) mit Vorschau zurückspielen. |
| `--out-dir` | `<Speicherpfad>/mandanten/<schule>` | Zielordner für `--extract-tenant` |

**Ablauf (Gesamtsicherung):**
1. Prüfsummen und Archiv prüfen.
2. Datenbank neu anlegen.
3. Struktur zurückspielen.
4. Daten zurückspielen.
5. Verweise auf nicht gesicherte Titelbilder entfernen.
6. Indizes und Fremdschlüssel anlegen.
7. Hinweis auf ohne Daten gesicherte Tabellen (z. B. `app_secrets`, `rescue_access`).

**In die echte Datenbank zurückspielen:**
1. Den Dienst beenden.
2. `--database bibliothek --force` verwenden.
3. Den Dienst starten. Das Schema wird beim nächsten `install.sh` bzw. beim Start geprüft.

**Einzelne Schule aus einer Gesamtsicherung:** `--extract-tenant <schule>` (braucht eine Hilfsdatenbank, also CREATEDB), danach in der Oberfläche *Sicherung der Schule* → Vorschau → Wiederherstellen.

**⚠ Hinweis:** Hat eine Sicherung ein älteres Schema, als das Programm verlangt (mindestens Schema 26), muss nach dem Zurückspielen `db/schema.sql` eingespielt werden, sonst verweigert der Server den Start mit „Schema < 26“. **⚠ Nicht geprüft:** dieser Weg mit einer echten Sicherung eines älteren Schemas.

## 11.4 Tägliche Sicherung per cron (nur Linux, durch install.sh)

`/etc/cron.daily/sam-backup`:
- führt `pg_dump -Fc bibliothek` nach `/var/backups/sam/sam-JJJJ-MM-TT.dump` aus
- bewahrt 14 Tage auf
- läuft **zusätzlich** zur Sicherung der Oberfläche

Zurückspielen mit `pg_restore`. `sam restore` erwartet dagegen das Ordnerformat der Oberfläche.

---

[← 10. Schnittstelle: Routen (src/http/routes.rs)](10-schnittstelle-routen.md) · [Technische Referenz](../Dokumentation.md) · [12. Betrieb: nginx, systemd, Protokoll, Wartung →](12-betrieb.md)
