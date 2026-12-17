# Installation und Inbetriebnahme

[← Überblick](01-ueberblick.md) · [Dokumentation](../index.md) · [Updates aus GitHub →](03-updates.md)

**Auf dieser Seite:** [Voraussetzungen](#voraussetzungen) · [Installation mit dem Debian-Paket (Ubuntu 24.04, der übliche Weg)](#installation-mit-dem-debian-paket-ubuntu-2404-der-übliche-weg) · [Installation mit install.sh (ZIP-Paket oder Quellcode; Linux ohne dpkg)](#installation-mit-installsh-zip-paket-oder-quellcode-linux-ohne-dpkg) · [Temporäres Einrichtungskonto](#temporäres-einrichtungskonto) · [Erste Schritte nach der Installation](#erste-schritte-nach-der-installation) · [Windows-Testinstallation](#windows-testinstallation) · [Deinstallation (Linux)](#deinstallation-linux)

## Voraussetzungen

* Ubuntu 24.04 LTS (Server), root-Zugriff, ca. 2 vCPU / 4 GB RAM / 20 GB Platte reichen für ca. 10.000 Schüler und 900 Lehrkräfte aus (Schätzung, nicht gemessen).
* Internetzugang nur für die Ubuntu-Paketquellen (PostgreSQL, nginx) während der Installation. Das Programm `sam` liegt dem Paket bei (`bin/sam`); nur wer aus dem Quellcode baut, braucht Rust (`rustup`) und Zugriff auf crates.io.
* Active Directory mit **LDAPS (Port 636)** oder StartTLS; ein **Dienstkonto mit Leserechten**.
* Ein TLS-Zertifikat für den Servernamen (sonst wird ein selbstsigniertes erzeugt).
* **Ausgehender Zugriff (nur für Katalogdaten/Cover, optional):** HTTPS (443) zu `services.dnb.de`, `sru.k10plus.de`, `openlibrary.org`, `covers.openlibrary.org`, `archive.org` (Weiterleitung der Cover), `www.googleapis.com`, `books.google.com`, `m.media-amazon.com`, `images-na.ssl-images-amazon.com` (Amazon-Cover), `musicbrainz.org`, `coverartarchive.org`; für Z39.50 (standardmäßig aus) TCP `z3950.k10plus.de:20012`. Hinter einem Proxy `HTTPS_PROXY=http://proxy:3128` in `/etc/sam/sam.env` eintragen (gilt für HTTP/SRU und Cover; **Z39.50 ist rohes TCP und geht nicht über HTTP-Proxys**). Ohne Internetzugang bleibt alles andere voll nutzbar; Katalogdaten lassen sich dann von Hand oder per CSV erfassen, Bilder hochladen.
* PostgreSQL-Erweiterungen `pg_trgm` und `btree_gist` (beide in den Ubuntu-Paketen enthalten und „trusted“, d. h. der Datenbankbesitzer darf sie anlegen).

**Offline-Installation:** Das Paket mit `bin/sam` braucht außer den Ubuntu-Paketen nichts aus dem Internet.

## Installation mit dem Debian-Paket (Ubuntu 24.04, der übliche Weg)

Das Paket `sam_<Version>_amd64.deb` aus dem Release bei GitHub laden, auf den Server kopieren und installieren:

```bash
sudo apt install ./sam_<Version>_amd64.deb
sudo sam-setup --host sam.schultraeger.example   # Servername für nginx/TLS; zeigt bei einer Neuinstallation das Einrichtungskonto
```

* `apt` installiert die nötigen Systempakete mit (PostgreSQL, openssl, curl, python3, locales, cron; nginx als empfohlenes Paket) und richtet danach alles ein: dieselben Schritte wie im Abschnitt [„Installation mit install.sh“](#installation-mit-installsh-zip-paket-oder-quellcode-linux-ohne-dpkg) unter „Was es tut“, ausgeführt von `/opt/sam/install.sh --package`.
* Der Lauf von `apt` nimmt als Servernamen den Rechnernamen und legt **kein Einrichtungskonto** an, weil apt seine Ausgabe mitschreibt (`/var/log/apt/term.log`). Beides erledigt **`sudo sam-setup --host NAME`**; das Einmalkennwort erscheint dann nur im Terminal. Weitere Optionen: `--cert DATEI --key DATEI` (eigenes Zertifikat), `--skip-nginx` (eigener Reverse-Proxy). `sam-setup` ist wiederholbar; ohne `--host` bleibt eine vorhandene nginx-Site unverändert.
* **Ohne nginx** (eigener Reverse-Proxy): `sudo apt install --no-install-recommends ./sam_….deb`. S.A.M. antwortet dann nur auf `http://127.0.0.1:8080/`.
* **Das Paket bringt mit:** Programm, Oberfläche, Schema, README und Änderungsverlauf unter `/opt/sam`, die Einheiten `sam.service`, `sam-update.service` und `sam-update.path` unter `/usr/lib/systemd/system` und die Befehle `/usr/sbin/sam-admin` und `/usr/sbin/sam-setup`. Beim Einrichten entstehen `/etc/sam/sam.env`, `/var/lib/sam`, die Datenbank `bibliothek`, die nginx-Site `sam`, `/etc/cron.daily/sam-backup` und `/var/lib/sam-update`.
* **Aktualisieren:** in der Oberfläche (*Schulträger → Updates*, siehe [*Updates aus GitHub*](03-updates.md)) oder von Hand mit `sudo apt install ./sam_<neue Version>_amd64.deb`. Einstellungen, Kennwörter, Daten und die nginx-Site bleiben; das Paket ergänzt das Datenbankschema und startet den Dienst neu. Schlägt das Einrichten fehl (z. B. läuft PostgreSQL nicht), bleibt das Paket „nicht fertig eingerichtet“: Ursache beheben, dann `sudo dpkg --configure sam`.
* **Paket selbst bauen:** `cargo build --release --locked && tools/package-deb.sh` (braucht nur `tar`, `gzip` und `ar`); geprüft wird es mit `sudo tools/test-deb.sh` auf einem Wegwerf-System (so auch im Workflow `ci.yml`, Job *deb*).

## Installation mit install.sh (ZIP-Paket oder Quellcode; Linux ohne dpkg)

Projektordner auf den Server kopieren und als root ausführen:

```bash
sudo ./install.sh --host sam.schultraeger.example
```

Das **Active Directory wird nicht beim Installieren eingerichtet**, sondern nur in der Weboberfläche (*Schulträger → Einstellungen → Active Directory*, erste Anmeldung mit dem Einrichtungskonto, siehe unten). `install.sh` kennt dafür keine Optionen. Das **Kennwort des Dienstkontos** lässt sich in der Oberfläche nicht eintragen; es steht in der Umgebungsdatei `/etc/sam/sam.env` (`BIBLIOTHEK_AD_PASSWORD`), von Hand oder über die Umgebungsvariable `BIBLIOTHEK_AD_PASSWORD` beim Aufruf von `install.sh` (nie als Argument). Weitere Optionen: `./install.sh --help` (u. a. `--cert/--key` für ein vorhandenes Zertifikat, `--binary` für ein anderswo gebautes Programm `sam`, `--skip-nginx`).

Das Skript ist wiederholbar und dient auch zur **Aktualisierung**: Einstellungen, Kennwörter und Daten bleiben erhalten, Code und Schema werden erneuert.

Was es tut:

1. Installiert PostgreSQL, nginx u. a. aus den Ubuntu-Paketquellen.
2. Legt den Systembenutzer `sam` an; Programm und Oberfläche unter `/opt/sam` gehören root (für den Dienst schreibgeschützt).
3. Kopiert das Programm nach `/opt/sam/bin/sam` (aus `bin/sam` des Pakets, sonst `target/release/sam`, sonst mit `cargo` gebaut).
4. Legt Datenbank (Gebietsschema `de_DE.UTF-8`, deutsche Sortierung) und Datenbankbenutzer mit zufälligem Kennwort an und spielt `db/schema.sql` ein.
5. Schreibt `/etc/sam/sam.env` (Kennwörter, Rechte 0600) und legt das AD-Kennwort-Feld an (die AD-Angaben selbst stehen nur in der Oberfläche bzw. Datenbank; es gibt keine Konfigurationsdatei).
6. Richtet nginx mit TLS ein, installiert den systemd-Dienst `sam` (gehärtet, u. a. `MemoryDenyWriteExecute=yes`), den Verwaltungsbefehl `sam-admin` und eine tägliche Datenbanksicherung.
7. Legt bei einer **Neuinstallation** das temporäre Einrichtungskonto an (siehe unten), führt einen Selbsttest aus (`sam --self-test`: Einstellungen, Datenbank, Schema, AD-Bindung, `pg_dump`) und startet den Dienst.

## Temporäres Einrichtungskonto

Bei einer **Neuinstallation** (Datenbank ohne Schulen, Benutzer und Admin-Zuordnungen) legt `install.sh` ein lokales Konto **`einrichtung`** mit einem zufälligen **Einmalkennwort** an und zeigt beides **einmal** am Ende der Ausgabe (mit Ablaufdatum). Damit kann sich die Schulträger-Administration anmelden, auch wenn das AD noch gar nicht oder falsch eingetragen ist, und die erstmalige Einrichtung vornehmen: *Einstellungen → Active Directory*, *Schulen*, *Administratoren* (AD-Gruppe oder -Konten der echten Administratoren).

* **Kennwort:** nur als PBKDF2-SHA256-Hash in der Datenbank (Tabelle `setup_account`), nie im Protokoll, im Journal oder in einer Datei. Bei der **ersten Anmeldung muss es geändert werden** (mindestens 12 Zeichen); bis dahin lässt der Server nur den Kennwortwechsel und das Abmelden zu. Der Wechsel beendet andere Sitzungen des Kontos.
* **Rechte:** Schulträger-Administration (wie ein Admin ohne eigene Schule). Eine gelbe Leiste über allen Seiten weist auf das Konto hin.
* **Ende:** Das Konto wird **automatisch geschlossen**, sobald sich ein anderer Schulträger-Administrator erfolgreich anmeldet (aus `Auth.Ad.AdminUsers`/`AdminGroupDn`, der Seite *Administratoren* oder ein lokales Konto mit der Rolle *Schulträger-Administration*), oder von Hand mit **„Einrichtung abschließen“** (Leiste oder Seite *Administratoren*). Dabei werden Kennwort-Hash und alle Sitzungen gelöscht; ein geschlossenes Konto lässt sich nicht wieder öffnen. Die Anmeldung einer Lehrkraft oder eines Schülers schließt es nicht.
* **Frist:** 7 Tage ab dem Anlegen. Läuft sie vor dem Ende der Einrichtung ab, meldet die Anmeldung das; ein neues Einmalkennwort und eine neue Frist gibt es nur auf dem Server, solange das Konto nicht geschlossen ist:
  ```bash
  sudo sam-admin --renew-setup-account
  sudo systemctl restart sam
  ```
  `sam-admin` steht für `systemd-run --quiet --wait --pipe --collect -p User=sam -p EnvironmentFile=/etc/sam/sam.env … /opt/sam/bin/sam`. (Windows-Testinstallation: `powershell -File C:\Bibliothek\Run-Bibliothek.ps1 -RenewSetupAccount`.) Die Anmeldeseite nennt diesen Befehl, wenn die Frist abgelaufen ist.
* **Ohne AD-Angaben:** Das AD ist ohnehin optional (`Auth.Ad.Host` leer = nur lokale Konten). Ist ein Host eingetragen, aber `BaseDn`/`BindUser` fehlen noch, startet der Dienst, solange das Einrichtungskonto offen ist, trotzdem (Warnung im Protokoll). Das **Kennwort des AD-Dienstkontos** steht nur in der Umgebungsdatei (`BIBLIOTHEK_AD_PASSWORD`).
* **Updates:** Bestehende Installationen bekommen **nie** ein Einrichtungskonto. Bei vorhandenen Daten steht ein Merker `skipped` in der Datenbank, und `sam --new-setup-account` (das `install.sh` bei jedem Lauf aufruft) legt nur auf einer frischen Datenbank an; vorhandene Daten bleiben unverändert.
* Ein AD-Konto, das zufällig `einrichtung` heißt, kann sich erst anmelden, wenn das Einrichtungskonto geschlossen ist.

## Erste Schritte nach der Installation

Nach einer Neuinstallation richtet die Schulträger-Administration S.A.M. in dieser Reihenfolge ein.

1. **Anmelden und Kennwort ändern.** Im Browser `https://<Servername>/` öffnen und sich als `einrichtung` mit dem Einmalkennwort anmelden, das die Installation einmal angezeigt hat. Der Server verlangt sofort ein neues Kennwort mit mindestens 12 Zeichen. Das Konto gilt 7 Tage; ein neues Einmalkennwort gibt es nur auf dem Server (Abschnitt [„Temporäres Einrichtungskonto“](#temporäres-einrichtungskonto)).
2. **Ein eigenes Administratorkonto schaffen.** Entweder unter *Schulträger → Benutzerkonten* ein lokales Konto mit der Rolle *Schulträger-Administration* anlegen und sich damit anmelden. Oder unter *Einstellungen → Active Directory* das AD anbinden und unter *Schulträger → Administratoren* eine AD-Sicherheitsgruppe oder einzelne AD-Konten eintragen. Sobald sich ein anderer Schulträger-Administrator erfolgreich angemeldet hat, schließt sich das Einrichtungskonto selbst.
3. **Schulen anlegen.** Unter *Schulträger → Schulen*, immer über die Oberfläche, damit die Voreinstellungen für die Rechte entstehen. Mit Active Directory gehören dazu die AD-OU der Schule und die Gruppe oder OU der Lehrkräfte (Abschnitt [„Active Directory“](04-anmeldung-benutzer-rechte.md#active-directory)).
4. **Bibliotheksadmins ernennen.** Oben die Schule wählen, dann *Rechte & Benutzergruppen*, Reiter *Berechtigte*, *+ Bibliotheksadmin ernennen*. Ab dann vergeben die Bibliotheksadmins die Rechte ihrer Schule selbst.
5. **Medienregeln prüfen, bevor Medien angelegt werden.** Unter *Grundarten* die Leihfristen und eigene Arten, unter *Inventarnummern* die Muster je Grundart (die Standardmuster sind `BU{YY}-{NNNN}`, `ZS{YY}-{NNNN}`, `CD{YY}-{NNNN}`, `TA{YY}-{NNNN}` und `AM{YY}-{NNNN}`) und unter *Etiketten-Layouts* die Etiketten. Die Standardgröße der Titelbilder (`Library.ImageFormat`, 400 × 600 Pixel) legt man vor dem Einsatz fest und ändert sie danach nicht mehr.
6. **Dienste einstellen.** Unter *Schulträger → Datenquellen* im `UserAgent` eine echte Kontaktadresse eintragen, weil Open Library und andere Dienste sie verlangen. Unter *Einstellungen → E-Mail* den Mailversand einrichten, wenn Benachrichtigungen gewünscht sind. Unter *Schulträger → Sicherung* Intervall, Speicherpfad und Inhalte der Sicherung festlegen. Unter *Schulträger → Updates* die Updates einrichten (Abschnitt [„Updates aus GitHub“](03-updates.md)).
7. **Medien erfassen.** Unter *Bestand → Neues Medium* einzeln mit Katalogdaten oder viele auf einmal per CSV-Import. Neue Medien sind weder ausleihbar noch reservierbar; die Häkchen setzt man am Medium oder gesammelt mit *Freigaben …* (Abschnitt [„Ausleihbar und reservierbar“](06-bestand.md#ausleihbar-und-reservierbar)). Geräte ohne AD-Konto wie Tablets kommen über den *Geräte-Import (Excel)*.

## Windows-Testinstallation

Nur zum **Testen** auf einem Windows-Rechner (Windows 10/11 oder Server 2019 und neuer, 64 Bit), nicht für den Produktivbetrieb. Es gibt keinen Dienst und kein nginx/TLS: Die Anwendung läuft in einem Konsolenfenster, ist nur über `http://127.0.0.1:8080/` erreichbar und meldet **lokale Konten** an (keine Active-Directory-Anbindung nötig). Benachrichtigungs-Mails werden dort **nicht versendet**, sondern als `.eml`-Dateien in `C:\Bibliothek\mail-out` abgelegt (`Mail.Mode: Pickup`, nur bei einer **neuen** Installation ohne gespeicherte Einstellungen; bei einer Aktualisierung bleiben die Einstellungen in der Datenbank unverändert).

### Installation

Das Paket `sam-<Version>-windows-x86_64.zip` aus dem GitHub-Release entpacken (oder den vollständigen Projektordner auf den Rechner kopieren) und `Install-Windows.cmd` doppelklicken. Der Installer bittet per Windows-Abfrage um Administratorrechte und richtet ein (Dauer je nach Download einige Minuten, Internetzugang nötig, sofern nichts vorhanden ist):

1. Das Programm **`sam.exe`** (aus `bin\sam.exe` des Pakets, sonst `target\release\sam.exe`; im Quellcode-Ordner baut der Installer es mit `cargo`, falls Rust installiert ist). Der Installer und die Start-Skripte laufen mit der eingebauten Windows PowerShell 5.1.
2. **PostgreSQL 16** (EnterpriseDB-Installer 16.8, Prüfsumme wird kontrolliert, still, Windows-Dienst `postgresql-x64-16`, ohne pgAdmin). Ist bereits ein PostgreSQL ab Version 14 installiert, wird **dieser** verwendet; dann fragt der Installer nach dem Kennwort des Benutzers `postgres`.
3. Kopiert `sam.exe` nach `C:\Bibliothek\app\bin`.
4. Datenbank `bibliothek` und Benutzer `bibliothek` (zufälliges Kennwort), danach das Schema.
5. Die Anwendung nach `C:\Bibliothek`, Anfangseinstellungen (nur localhost, Test-Mails als Dateien), bei einer Neuinstallation das **temporäre Einrichtungskonto** `einrichtung`, Start- und Beenden-Skripte, Verknüpfungen (Desktop „Bibliothek starten“, Startmenü-Ordner „Bibliothek“) und einen Selbsttest.

Am Ende erscheint – nur bei einer Neuinstallation und nur dieses eine Mal, nach dem Ablaufprotokoll – das **Einmalkennwort des Einrichtungskontos** `einrichtung`, und die Anwendung wird gestartet. Danach: im Browser als `einrichtung` anmelden, das Einmalkennwort ersetzen, unter *Schulträger → Benutzerkonten* ein eigenes Konto mit der Rolle *Schulträger-Administration* anlegen und sich damit anmelden (das schließt das Einrichtungskonto), unter *Schulen* eine Schule anlegen (**über die Oberfläche**, damit die Voreinstellungen für die Rechte entstehen) und unter *Benutzerkonten* Lehrkräfte und Schülerinnen/Schüler dieser Schule anlegen.
Das **Rechtesystem** probieren Sie so aus (die Konten dafür legt der Schulträger unter *Benutzerkonten* an): als Schulträger oben die Schule wählen und unter *Rechte & Benutzergruppen* eine Lehrkraft zum Bibliotheksadmin ernennen; als diese Lehrkraft eine Benutzergruppe „Ausleihteam“ mit einem Schülerkonto anlegen und ihr nur *Ausleihe und Rückgabe* geben; als Schülerin/Schüler (Seite neu laden) sehen, dass nur die Ausleihe erscheint; zuletzt bei „Alle Lehrkräfte“ das Recht *Ausleihe und Rückgabe* entziehen und mit einer anderen Lehrkraft den Effekt prüfen. Zum Set-Reservieren: Gruppe mit Tablets anlegen, *Im Kalender buchbar* setzen, im Kalender *Ganze Gruppe reservieren*.

| Datei / Ordner in `C:\Bibliothek` | Zweck |
|---|---|
| `Bibliothek-Starten.cmd` | startet die Anwendung im Vordergrund und öffnet den Browser; Fenster offen lassen, `Strg+C` beendet |
| `Bibliothek-Beenden.cmd`, `Bibliothek-Protokoll.cmd` | Anwendung beenden bzw. Protokoll öffnen |
| `Bibliothek-Deinstallieren.cmd` | Deinstallation (siehe unten) |
| `config\secrets.env` | Zugangsdaten und Datenbank-Angaben als Umgebungsvariablen (`BIBLIOTHEK_DB_*`, `BIBLIOTHEK_HTTP_PORT`); die übrigen Einstellungen stehen in der Datenbank (Oberfläche) |
| `config\secrets.env` | Datenbankkennwort (nur für Administratoren und den Installationsbenutzer lesbar) |
| `logs\bibliothek.log` | Protokoll (ab 5 MB wird rotiert) |
| `app\` | Anwendung: `app\bin\sam.exe`, `www`, `db` (wird bei einer Aktualisierung ersetzt; `config\` bleibt) |

**Einrichtungskonto:** Der Windows-Installer legt bei einer Neuinstallation das temporäre Einrichtungskonto `einrichtung` **immer** an (siehe [„Temporäres Einrichtungskonto“](#temporäres-einrichtungskonto)) und zeigt sein Einmalkennwort ganz am Ende – nach dem Ablaufprotokoll, also in keiner Datei. Der Schalter `-SetupAccount` ist ohne Wirkung. Bei Updates entsteht nie eines.

**Optionen** (an `Install-Windows.cmd` anhängen): `-InstallDir D:\Bibliothek`, `-HttpPort 8081`, `-PgPort 5433` (Port eines neu installierten PostgreSQL), `-UseExistingPostgres` (vorhandenen Server erzwingen; `-PgHost`, `-PgSuperUser`, `-PgBinDir`; das Kennwort kommt aus der Abfrage oder der Umgebungsvariablen `BIBLIOTHEK_PG_SUPERPASSWORD`), `-PgInstaller "C:\pfad\postgresql-16.x-1-windows-x64.exe"` für die Installation ohne Internet, `-SamExe "C:\pfad\sam.exe"` für ein anderswo gebautes Programm, `-NoShortcuts`, `-NoLaunch` (`-BinSource` ist ohne Wirkung). Hinter einem Proxy verwenden die Downloads die Systemeinstellungen mit den Windows-Anmeldedaten des Benutzers.

### Aktualisieren

Neue Projektversion bereitstellen und `Install-Windows.cmd` erneut ausführen: Konfiguration, Kennwörter und Datenbank bleiben erhalten, das Schema wird erneut eingespielt (idempotent). Vorher bei wichtigen Testdaten eine Sicherung ziehen (`pg_dump -Fc -h 127.0.0.1 -U bibliothek bibliothek`).

### Active Directory unter Windows ausprobieren

In der Oberfläche unter *Schulträger → Einstellungen → Active Directory* Host, Basis-DN, Dienstkonto und Administratorengruppe eintragen (siehe [„Active Directory“](04-anmeldung-benutzer-rechte.md#active-directory)), das Dienstkonto-Kennwort in `config\secrets.env` bei `BIBLIOTHEK_AD_PASSWORD=` ergänzen, Anwendung neu starten. Das Zertifikat der Domänencontroller muss im Windows-Zertifikatspeicher vertraut sein (auf domänenverbundenen Rechnern meist der Fall). Lokale Konten melden sich weiter an.

### Deinstallieren

`Bibliothek-Deinstallieren.cmd` (oder Startmenü): beendet die Anwendung, entfernt Verknüpfungen und den Ordner `C:\Bibliothek`; fragt, ob die Datenbank `bibliothek` gelöscht und, falls der Installer ihn eingerichtet hat, auch der PostgreSQL-Server deinstalliert werden soll (der Datenordner `C:\Program Files\PostgreSQL\16\data` bleibt dabei meist bestehen).

| Symptom | Ursache / Abhilfe |
|---|---|
| Fenster schließt sich nach dem Start sofort | `C:\Bibliothek\logs\bibliothek.log` bzw. das Fenster von `Bibliothek-Starten.cmd` lesen; Selbsttest: `powershell -File C:\Bibliothek\Run-Bibliothek.ps1 -SelfTest` |
| „Adresse http://127.0.0.1:8080/ lässt sich nicht öffnen“ beim Start | Der Port ist belegt (läuft S.A.M. schon? `Bibliothek-Beenden.cmd`) oder ein anderes Programm nutzt ihn; Installer mit `-HttpPort` erneut ausführen |
| `sam.exe` wird von Windows blockiert (SmartScreen, „Zugriff verweigert“) | Das Programm ist nicht signiert: Eigenschaften der Datei → „Zulassen“, bzw. den Installer erneut ausführen (er entfernt die Zonenkennung aus dem Internet) |
| Port 8080 oder 5432 belegt | Installer mit `-HttpPort` bzw. `-PgPort` starten |
| PostgreSQL-Installation scheitert | Protokoll `%TEMP%\install-postgresql.log`; bei gesperrter lokaler Benutzerverwaltung (Gruppenrichtlinie) einen vorhandenen Server mit `-UseExistingPostgres` verwenden |
| Download nicht möglich (Proxy/Firewall) | PostgreSQL-Installer manuell holen und mit `-PgInstaller` angeben |
| Abfrage der Benutzerkontensteuerung abgelehnt | Installer erneut starten und bestätigen |
| Der Installer meldet einen Fehler | Ablaufprotokoll: `%TEMP%\bibliothek-install.log` |

## Deinstallation (Linux)

**Debian-Paket:**

```bash
sudo apt remove sam                        # Dienst, Programm und Befehle entfernen; ALLE Daten und Einstellungen bleiben
sudo apt purge sam                         # zusätzlich /etc/sam (Kennwörter) und die nginx-Site; Datenbank und Daten bleiben
sudo bash /opt/sam/uninstall.sh --purge    # alles löschen, auch Datenbank und Daten (unwiderruflich, mit Rückfrage)
```

`apt remove` schaltet die nginx-Site nur ab (die Datei mit dem Servernamen bleibt) und entfernt die tägliche Cron-Sicherung; eine spätere Installation des Pakets übernimmt Datenbank, Umgebungsdatei, Zertifikat und nginx-Site wieder. **`apt purge` löscht bewusst weder die Datenbank noch `/var/lib/sam` oder die Sicherungen** – die Paketverwaltung soll keine Bibliothek löschen; das Paket nennt am Ende die Befehle dafür. Wer wirklich alles entfernen will, ruft vor dem Entfernen `uninstall.sh --purge` auf (es entfernt auch das Paket).

**Installation mit `install.sh`** (dasselbe Skript liegt im ZIP-Paket):

```bash
sudo ./uninstall.sh            # Dienst, Programm, nginx-Site, Cron-Sicherung und sam-admin entfernen; fragt, ob auch alle Daten gelöscht werden
sudo ./uninstall.sh --purge    # zusätzlich ALLE Daten löschen (unwiderruflich, mit Rückfrage)
sudo ./uninstall.sh --yes      # keine Rückfragen (ohne --purge bleiben die Daten erhalten)
```

* **Ohne `--purge`** bleiben die Datenbank `bibliothek` samt Datenbankbenutzer, `/etc/sam` (Umgebungsdatei mit den Kennwörtern), `/var/lib/sam` (Logos, Bilder, Sicherungen der Oberfläche), `/var/backups/sam` (Cron-Sicherungen), das TLS-Zertifikat `/etc/nginx/tls/sam.*` und der Dienstbenutzer `sam` erhalten. Ein späteres `./install.sh` übernimmt diese Daten wieder.
* **Mit `--purge`** werden auch sie gelöscht. Wer die Daten noch braucht, sichert vorher: `sudo runuser -u postgres -- pg_dump -Fc bibliothek > sam-vor-deinstallation.dump`.
* Die Systempakete (PostgreSQL, nginx, cron …) bleiben installiert.
* Die Windows-Testinstallation wird mit `Bibliothek-Deinstallieren.cmd` entfernt (siehe [*Windows-Testinstallation*](#windows-testinstallation)).

---

[← Überblick](01-ueberblick.md) · [Dokumentation](../index.md) · [Updates aus GitHub →](03-updates.md)
