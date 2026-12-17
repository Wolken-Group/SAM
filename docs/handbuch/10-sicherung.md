# Sicherung und Wiederherstellung

[← Einstellungen und Erscheinungsbild](09-einstellungen.md) · [Dokumentation](../index.md) · [Betrieb und Sicherheit →](11-betrieb.md)

## Sicherung je Schule

Neben der Gesamtsicherung des Schulträgers (unten) sichert jede Schule ihre Daten als **Revisionen** (*Meine Schule → Sicherung der Schule*, Bibliotheksadmins; der Schulträger für die gewählte Schule): Zeitplan, Aufbewahrung, „Jetzt sichern“ mit Beschreibung, Prüfen, Herunterladen, Löschen. **Wiederherstellen** geht nur nach einer **Vorschau** (Trockenlauf mit genauen Zahlen), betrifft nur diese Schule und läuft im laufenden Betrieb; vorher legt S.A.M. automatisch eine Revision „vor Wiederherstellung“ an. Benutzer, lokale Konten und Protokoll werden dabei nur ergänzt, nie gelöscht. Der Schulträger kann auf der Seite *Sicherung* einstellen, dass jede Gesamtsicherung zusätzlich eine Revision je Schule anlegt. Eine einzelne Schule aus einer Gesamtsicherung holt `sam restore --backup-dir … --extract-tenant <schule>` heraus. Einzelheiten: [technische Referenz, Abschnitt 11](../referenz/11-sicherung.md).

## Automatische Sicherung

Die Schulträger-Administration stellt unter **Schulträger → Sicherung** ein, **wann**, **wohin** und **was** gesichert wird. Die Anwendung erstellt die Sicherungen selbst (mit `pg_dump`), prüft sie und räumt alte Stände auf. Die Seite ist nur für die Schulträger-Administration sichtbar; der Server lehnt alle anderen mit 403 ab.

### Einstellungen der Sicherung

| Einstellung | Bedeutung |
|---|---|
| **Automatische Sicherung** | ein/aus. Voreinstellung: aus; dann läuft nur der Cron-Job von `install.sh` (siehe unten). |
| **Intervall** | *alle N Stunden* (1–168), *täglich um HH:MM* oder *wöchentlich am Wochentag um HH:MM*. Vorbelegt: täglich um 02:00. Die Uhrzeit ist die **Serverzeit** (Zeitzone des Servers). |
| **Speicherpfad** | absoluter Pfad des Ordners, in dem die Sicherungen liegen (je Sicherung ein Unterordner). Leer = Standardpfad: `/var/lib/sam/backups` (Linux) bzw. `<Programmordner>\backups` (Windows). Mit **Pfad prüfen** legt die Anwendung den Ordner an und schreibt eine Testdatei hinein; das Ergebnis nennt auch den freien Speicherplatz. |
| **Anzahl aufbewahrter Sicherungen** | 1–365 (Vorbelegung 14). Ältere Sicherungen werden nach jedem erfolgreichen Lauf gelöscht. |
| **Inhalte** | Auswahl, was in die Sicherung kommt (nächste Tabelle). |

**Jetzt sichern** startet sofort eine Sicherung mit den gespeicherten Einstellungen (auch bei ausgeschalteter automatischer Sicherung). Der Lauf geschieht im Hintergrund; die Seite zeigt Fortschritt und Ergebnis. Eine Sicherung läuft immer nur einzeln (zweiter Start → 409).

### Inhalte

| Inhalt | Enthält | Vorbelegt |
|---|---|---|
| **Stammdaten und Bestand** | Schulen, Benutzer, Rechte, Einstellungen (Tabelle `app_settings`; die API-Schlüssel in `app_secrets` kommen **nie** in die Sicherung), Medien mit Katalogdaten, Kategorien, Gruppen, Schäden, Muster, Änderungsvorschläge. **Grundlage** aller Datenbank-Inhalte | ja |
| **Ausleihen, Vormerkungen, Kalender** | Tabellen `loans`, `reservations`, `bookings` | ja |
| **Titelbilder** | Tabelle `images` (meist der größte Teil) | ja |
| **Protokoll** | Tabelle `audit_log` | ja |
| **Mail-Warteschlange** | Tabelle `mail_outbox` | nein |
| **Einstellungen (Abschrift) und Logo** | `settings.json` (Abschrift der Einstellungen aus der Datenbank, nur zum Nachlesen; Kennwörter und API-Schlüssel werden durch leere Werte ersetzt) und die Logo-Datei | ja |

Ausleihen, Bilder, Protokoll und Mail-Warteschlange lassen sich nur **zusammen mit „Stammdaten und Bestand“** sichern (sie verweisen darauf); die Oberfläche und der Server erzwingen das. Eine nicht gewählte Gruppe wird **ohne Daten** gesichert (die Tabelle bleibt als Struktur im Archiv, der Inhalt fehlt); das spart Platz, bedeutet aber: nach einer Wiederherstellung ist sie **leer**. Ohne *Titelbilder* lassen sich Cover mit „Cover nachladen“ neu holen, **selbst hochgeladene Fotos gehen verloren**. Ohne *Ausleihen* gehen alle Ausleihen verloren.

### Aufbau einer Sicherung

Jede Sicherung ist ein Ordner `bibliothek-JJJJMMTT-HHMMSS` (Serverzeit) im Speicherpfad:

```
bibliothek-20261203-020000/
    database.dump      PostgreSQL-Archiv (pg_dump -Fc), nur wenn Datenbank-Inhalte gewählt sind
    config/            settings.json (Abschrift der Einstellungen, ohne Kennwörter/Schlüssel) und Logo, wenn „Konfiguration“ gewählt ist
    manifest.json      Version, Schema-Version, Zeitpunkt, Inhalte, ausgenommene Tabellen, je Datei Größe und SHA-256
```

Die Sicherung wird zuerst unter `.partial-…` aufgebaut und erst **am Ende umbenannt**; eine unterbrochene Sicherung taucht daher nie als vollständige auf (liegengebliebene `.partial`-Ordner werden nach 6 Stunden entfernt). Nach dem Dump liest die Anwendung das Archiv mit `pg_restore --list` probeweise ein; erst dann gilt der Lauf als erfolgreich. Beim Aufräumen zählen nur Ordner mit **gültigem Namen und gültigem Manifest**; alles andere im Speicherpfad (eigene Dateien, Ordner anderer Programme) wird **nie angefasst**. Einzelne Sicherungen lassen sich auf der Seite löschen (mit Rückfrage; nur solche Ordner).

### Zeitplan, Nachholen, Wiederholen

* Die Anwendung prüft alle 30 Sekunden, ob eine Sicherung fällig ist. Bezugspunkt ist der **Beginn des letzten Laufs** (automatisch oder von Hand), mindestens aber der Zeitpunkt, an dem Ein/Aus, Intervall, Uhrzeit oder Wochentag zuletzt geändert wurden. Fällig ist die Sicherung, sobald der **erste geplante Termin nach diesem Bezugspunkt** erreicht ist. Beim Stundenintervall **verschiebt** ein manueller Lauf deshalb die nächste Sicherung (Beginn + N Stunden); bei *täglich* und *wöchentlich* ändert er den Termin nicht, ersetzt aber einen verpassten.
* **Verpasste Läufe werden nachgeholt:** War der Dienst zur geplanten Zeit nicht aktiv (Neustart, Wartung), läuft die Sicherung beim nächsten Start **einmal** – nicht mehrfach für jede verpasste Zeit.
* **Fehlgeschlagene automatische Läufe** werden nach `Backup.RetryMinutes` (60) wiederholt, höchstens `Backup.MaxRetries` (3) Mal in Folge; danach wartet die Anwendung auf den nächsten regulären Termin. Fehlgeschlagene **manuelle** Läufe werden nicht wiederholt.
* Nach einem Neustart mitten in einem Lauf wird dieser als „abgebrochen“ im Verlauf markiert.
* Alle Läufe stehen im **Verlauf** der Seite (die letzten 200) und im Protokoll (`backup.run`, `backup.failed`, `backup.start`, `backup.delete`, `backup.settings`; automatische Läufe mit dem Namen `system`).

### Regeln für den Speicherpfad

* absoluter Pfad, höchstens 500 Zeichen, ohne `..` und ohne Steuerzeichen; nicht das Wurzelverzeichnis (`/`, `C:\`); **nicht der Programmordner** und nicht `www`, `lib`, `db`, `bin`, `config`, `windows` darin;
* Windows: `D:\Sicherung` oder ein Netzpfad `\\server\freigabe\bibliothek`;
* mit `Backup.AllowedRoots` (Liste) in der Konfiguration lässt sich der Schulträger-Oberfläche vorschreiben, in welchen Bereichen Pfade liegen dürfen (z. B. `["/mnt/sicherung"]`); dann werden alle anderen abgelehnt;
* der Dienst muss in den Ordner **schreiben** dürfen (Testdatei bei „Pfad prüfen“ und vor jedem Lauf).
* **Windows-Testinstallation:** Der Standardordner liegt im Programmordner (`<Installationsordner>\app\backups`), und die **Deinstallation löscht den ganzen Installationsordner** samt Sicherungen. Für Daten, die erhalten bleiben sollen, einen Pfad außerhalb wählen.

**Ubuntu / systemd:** Der Dienst darf wegen der Härtung (`ProtectSystem=strict`) nur unter `/var/lib/sam` schreiben. Der **Standardpfad funktioniert ohne Änderung.** Für einen anderen Ordner (eingehängtes Laufwerk, NFS) muss er freigegeben werden, sonst meldet „Pfad prüfen“ einen Schreibschutz:

```bash
sudo systemctl edit sam
#   [Service]
#   ReadWritePaths=/mnt/sicherung
sudo systemctl restart sam
```

Der Ordner muss dem Dienstbenutzer `sam` gehören (`chown sam: /mnt/sicherung/sam`), und das Laufwerk muss beim Start des Dienstes bereits eingehängt sein.

### Voraussetzung: pg_dump

Die Anwendung ruft `pg_dump` und `pg_restore` auf. Auf Ubuntu bringt das Paket `postgresql` (von `install.sh` installiert) beides mit. Gesucht wird in `Backup.PgDumpPath` (Ordner oder Datei), sonst im `PATH`, sonst unter `/usr/lib/postgresql/<Version>/bin` bzw. `C:\Program Files\PostgreSQL\<Version>\bin`. Die Seite zeigt, welches Programm in welcher Version gefunden wurde, und **warnt, wenn `pg_dump` älter ist als der Datenbankserver** (pg_dump verweigert das). Fehlt das Programm, lassen sich Datenbank-Inhalte nicht sichern; „Konfiguration und Logo“ geht auch ohne.

### Wiederherstellung

Dafür gibt es den Unterbefehl **`sam restore`**. Er spielt eine Sicherung in eine **neue Datenbank** zurück; die laufende Anwendung und ihre Konfiguration werden **nicht angetastet**. Die Befehle unten laufen als root (`sudo -i`).

```bash
# 1. Nur prüfen: Prüfsummen aller Dateien und Lesbarkeit des Archivs (ändert nichts)
/opt/sam/bin/sam restore \
     --backup-dir /var/lib/sam/backups/bibliothek-20261203-020000 --verify-only

# 2. In eine NEUE Datenbank zurückspielen und ansehen (Standardname: bibliothek_wiederherstellung)
set -a; . /etc/sam/sam.env; set +a
sudo -u postgres psql -c 'ALTER ROLE bibliothek CREATEDB'
/opt/sam/bin/sam restore --backup-dir /var/lib/sam/backups/bibliothek-20261203-020000
```

Für den Ernstfall (die **echte** Datenbank ersetzen):

```bash
systemctl stop sam
set -a; . /etc/sam/sam.env; set +a
/opt/sam/bin/sam restore --backup-dir <Sicherungsordner> --database bibliothek --force
sudo -u postgres psql -c 'ALTER ROLE bibliothek NOCREATEDB'
systemctl start sam
```

Der Befehl prüft zuerst alle Prüfsummen und ob das Archiv lesbar ist, legt dann die Datenbank neu an (eine vorhandene nur mit `--force`), spielt in drei Abschnitten zurück (Struktur, Daten, Indizes/Fremdschlüssel) und meldet am Ende die Zahl der Medien, Benutzer, Ausleihen, Bilder und Protokolleinträge. Stammt die Sicherung von einer **älteren Programmversion**, bringt anschließend `sudo ./install.sh` (Aktualisierung, spielt `db/schema.sql` ein) die Datenbank auf den aktuellen Stand; die Anwendung selbst ändert das Schema nicht. Weitere Schalter: `--pg-host`, `--pg-port`, `--pg-user` (Besitzer der Datenbank, Standard `bibliothek`), `--pg-admin-user` (legt die Datenbank an, braucht `CREATEDB`; Standard wie `--pg-user`), `--pg-password-env`/`--pg-admin-password-env` (Namen der Umgebungsvariablen mit den Kennwörtern; die Kennwörter gehen nur über `PGPASSWORD` an `pg_restore`/`psql`, nie über die Kommandozeile), `--pg-bin-dir`, bei Revisionen `--dry-run`, bei Gesamtsicherungen `--extract-tenant <schule>` (mit `--out-dir`). `sam restore --help` zeigt alle. Unter Windows: `C:\Bibliothek\app\bin\sam.exe restore …` (die Kennwörter aus `config\secrets.env` vorher als Umgebungsvariablen setzen).

* **Konfiguration:** Die gesicherte `settings.json` (Abschrift) wird **nie automatisch** eingespielt; die Einstellungen selbst kommen mit dem Datenbank-Dump zurück. Sie enthält keine Kennwörter und keine API-Schlüssel; diese stehen auf dem Server in `/etc/sam/sam.env` (bzw. `secrets.env`) und werden **nicht** gesichert. Bewahren Sie sie getrennt auf.
* **Ohne Titelbilder gesichert:** Verweise auf nicht gesicherte Cover werden beim Zurückspielen entfernt und über „Cover nachladen“ neu geholt.
* Mit `pg_restore` von Hand geht es auch (`pg_restore --no-owner --no-privileges -d <Datenbank> database.dump`); das Skript nimmt Ihnen die Reihenfolge und die Prüfungen ab.

### Verhältnis zum Cron-Job von `install.sh`

`install.sh` richtet `/etc/cron.daily/sam-backup` ein (tägliches `pg_dump` nach `/var/backups/sam`, 14 Tage). Diese Sicherung ist **unabhängig** von der Sicherung der Anwendung: ein zweites, vollständiges Netz ohne Abhängigkeit von der Anwendung. Wer sie nicht braucht, entfernt die Datei von Hand. Beide Verfahren vertragen sich; sie nutzen verschiedene Ordner und Namen.

### Datenschutz und Grenzen

* **Sicherungen enthalten personenbezogene Daten** (Benutzer, Ausleihen, Protokoll). Der Zielordner muss entsprechend geschützt sein (Rechte `0700`/`0750`, Datenträger gesichert, Zugriff beschränkt). Unter systemd legt der Dienst Dateien mit `UMask=0077` an (nur für den Besitzer lesbar).
* Die Sicherung liegt **auf demselben Server**, solange der Speicherpfad dort liegt. Ein Festplattenausfall oder Einbruch betrifft dann Anwendung **und** Sicherung. Wählen Sie ein anderes Laufwerk oder eine Freigabe, **oder kopieren Sie den Ordner regelmäßig an einen anderen Ort** (z. B. mit der vorhandenen Datensicherung des Servers).
* **Nicht enthalten:** Verschlüsselung der Sicherungen, Herunterladen von Sicherungen über die Weboberfläche, automatische Kopie an einen entfernten Ort, E-Mail-Benachrichtigung bei fehlgeschlagener Sicherung (Fehler stehen im Verlauf, im Protokoll und im Dienstprotokoll `journalctl`).

---

[← Einstellungen und Erscheinungsbild](09-einstellungen.md) · [Dokumentation](../index.md) · [Betrieb und Sicherheit →](11-betrieb.md)
