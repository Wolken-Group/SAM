# 2. Installation unter Ubuntu: install.sh

[← 1. Überblick und Aufbau](01-ueberblick-und-aufbau.md) · [Technische Referenz](../Dokumentation.md) · [3. Windows-Testinstallation →](03-windows-testinstallation.md)

**Auf dieser Seite:** [2.1 Optionen](#21-optionen) · [2.2 Ablauf (Funktion `main`)](#22-ablauf-funktion-main) · [2.3 Feste Pfade und Namen](#23-feste-pfade-und-namen) · [2.4 Deinstallation: uninstall.sh](#24-deinstallation-uninstallsh) · [2.5 Debian-Paket](#25-debian-paket)

Aufruf als root im entpackten Projektordner:

```bash
sudo ./install.sh [Optionen]
```

Das Skript lässt sich wiederholen, z. B. für eine Aktualisierung. Vorhandene Einstellungen, Kennwörter und Daten bleiben erhalten.

## 2.1 Optionen

| Option | Wert | Wirkung |
|---|---|---|
| `--host NAME` | FQDN | Servername für nginx und TLS. Standard: `hostname -f`. Muster: `^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$` |
| `--cert DATEI --key DATEI` | PEM | Vorhandenes Zertifikat samt Schlüssel. Beide sind Pflicht, wenn eine der beiden Optionen angegeben wird. Ohne Angabe wird ein **selbstsigniertes** Zertifikat erzeugt. |
| `--binary DATEI` | Pfad | Dieses Programm `sam` installieren. Ohne Angabe: `bin/sam` des Pakets, sonst `target/release/sam`, sonst wird es mit `cargo build --release --locked` gebaut (als der Benutzer, der `sudo` aufgerufen hat). |
| `--skip-nginx` | – | Richtet nginx nicht ein, z. B. bei einem eigenen Reverse-Proxy |
| `--no-setup-account` | – | Legt bei einer Neuinstallation kein Einrichtungskonto an (später: `sudo sam-admin --new-setup-account` bzw. `sudo sam-setup`) |
| `--package` | – | Paketbetrieb (nur aus dem Debian-Paket, Abschnitt [2.5](#25-debian-paket)): keine Systempakete, kein Kopieren des Programms; eine vorhandene nginx-Site bleibt, solange `--host` fehlt |
| `--auto` | – | Mit `--package` (Aufruf durch `postinst`): eine vorhandene Installation nur aktualisieren (wie `--update`), sonst neu einrichten, dann ohne Einrichtungskonto |
| `-h`, `--help` | – | Zeigt die Hilfe |

**Active Directory:** `install.sh` hat keine AD-Optionen. Das AD wird nur in der Weboberfläche eingerichtet (*Schulträger → Einstellungen → Active Directory*, `Auth.Ad.*`); `install.sh` schreibt keine AD-Einstellungen in `app_settings` und ändert vorhandene nicht. Ohne AD-Angaben arbeitet S.A.M. nur mit lokalen Konten.

**Kennwort des AD-Dienstkontos:**
- Es lässt sich in der Oberfläche nicht eintragen und steht nur in der Umgebungsdatei (`BIBLIOTHEK_AD_PASSWORD`, Name über `Auth.Ad.BindPasswordEnv`).
- Es wird nie als Argument übergeben, sondern nur über die Umgebungsvariable `BIBLIOTHEK_AD_PASSWORD` des Aufrufs übernommen. Das Skript fragt es nicht ab.
- Ohne Wert bleibt ein vorhandener Eintrag unverändert; fehlt er, legt das Skript einen leeren an, den die Serveradministration in der Umgebungsdatei ausfüllt.

## 2.2 Ablauf (Funktion `main`)

1. **`check_system`**: Prüft, dass das Skript als root läuft, die Projektdateien vorhanden sind, Ubuntu 24.04 vorliegt (sonst nur eine Warnung), systemd vorhanden ist und Servername sowie Zertifikat stimmen.
2. **`install_packages`**: Installiert `postgresql openssl curl ca-certificates locales python3 cron` und, außer bei `--skip-nginx`, `nginx`. LDAP, TLS und Archive sind im Programm enthalten; weitere Pakete sind nicht nötig. Ist PostgreSQL älter als 14, gibt es eine Warnung.
3. **`ensure_locale`**: Erzeugt `de_DE.UTF-8` für die deutsche Sortierung.
4. **`find_binary`**: Sucht das Programm (siehe `--binary`) und prüft es mit `sam --version`.
5. **`create_user_and_dirs`**: Legt den Systembenutzer `sam` an. Home ist `/var/lib/sam`, die Shell ist `nologin`.
6. **`deploy_app`**: Kopiert `www`, `db`, `config` nach `/opt/sam` und das Programm nach `/opt/sam/bin/sam` (0755). Eigentümer ist root, die übrigen Dateien haben die Rechte 0644.
7. **`setup_database`**: Legt Rolle und Datenbank `bibliothek` an. Das Kennwort wird beim ersten Lauf zufällig erzeugt und in der Umgebungsdatei gespeichert. Danach wird `db/schema.sql` eingespielt.
8. **`write_config`**: Legt `BIBLIOTHEK_AD_PASSWORD` in der Umgebungsdatei an bzw. übernimmt es aus der Umgebung des Aufrufs. Es werden keine Einstellungen in die Datenbank geschrieben.
9. **`setup_nginx`**: Speichert das Zertifikat unter `/etc/nginx/tls/sam.crt` und `.key`. Die Vorlage wird mit dem Servernamen nach `/etc/nginx/sites-available/sam` geschrieben und verlinkt. Danach laufen `nginx -t` und ein Neuladen. Bei einem Servernamen über 64 Zeichen trägt das selbstsignierte Zertifikat im CN nur den ersten Namensteil (der volle Name steht im `subjectAltName`). Verlangt nginx für einen langen Namen (ab 47 Zeichen) eine größere `server_names_hash_bucket_size`, steht sie danach am Anfang der Site.
10. **`setup_service`**: Richtet die systemd-Unit ein, legt `/etc/cron.daily/sam-backup` an (siehe [11.4](11-sicherung.md#114-tägliche-sicherung-per-cron-nur-linux-durch-installsh)) und den Verwaltungsbefehl `/usr/local/sbin/sam-admin` (ruft `sam` mit `systemd-run --pipe` als Dienstbenutzer mit dessen Umgebung auf, siehe [4](04-serverprogramm.md)).
11. **`create_setup_account`**: Ruft `sam --new-setup-account` als Dienstbenutzer auf (siehe [7.3](07-anmeldung-und-rollen.md#73-temporäres-einrichtungskonto-einrichtung)). Das Einmalkennwort erscheint nur in der Zusammenfassung.
12. **`run_selftest`**: Ruft `sam --self-test` auf. Ein Fehler führt nur zu einer Warnung.
13. **`start_service`**: Startet den Dienst neu und wartet bis zu 20 Sekunden auf die Antwort `401` von `http://127.0.0.1:8080/api/me`.
14. **`summary`**: Zeigt Adresse, Speicherorte und gegebenenfalls die Zugangsdaten des Einrichtungskontos.

## 2.3 Feste Pfade und Namen

| Variable im Skript | Wert |
|---|---|
| `APP_DIR` | `/opt/sam` |
| `CONF_DIR` / `ENV_FILE` | `/etc/sam` / `/etc/sam/sam.env` |
| `STATE_DIR` | `/var/lib/sam` |
| `TLS_DIR` | `/etc/nginx/tls` |
| `SVC_USER` | `sam` |
| `DB_NAME`, `DB_USER` | `bibliothek` |
| `APP_BIN` | `/opt/sam/bin/sam` |
| `ADMIN_CMD` | `/usr/local/sbin/sam-admin` |

## 2.4 Deinstallation: uninstall.sh

Gegenstück zu `install.sh`, als root auszuführen (`sudo ./uninstall.sh`). Namen und Orte sind dieselben wie in `install.sh` (Dienst, Benutzer, Programm `sam`; Datenbank und Datenbankbenutzer `bibliothek`).

| Option | Wirkung |
|---|---|
| (keine) | Entfernt Dienst (`sam.service` samt `sam.service.d`), Programm (`/opt/sam`), nginx-Site (`sites-available/sam`, `sites-enabled/sam`, nginx wird neu geladen), Cron-Sicherung (`/etc/cron.daily/sam-backup`) und `/usr/local/sbin/sam-admin`. Fragt dann, ob auch alle Daten gelöscht werden sollen (Standard: nein). |
| `--purge` | Löscht zusätzlich **alle Daten**: Datenbank `bibliothek` (`DROP DATABASE … WITH (FORCE)`) und Datenbankbenutzer, `/etc/sam`, `/var/lib/sam`, `/var/backups/sam`, das Zertifikat `/etc/nginx/tls/sam.crt/.key` und den Dienstbenutzer `sam`. Fragt nach, außer mit `--yes`. |
| `--yes` | Keine Rückfragen. Ohne `--purge` bleiben die Daten erhalten; ohne Terminal werden Rückfragen mit „nein“ beantwortet. |
| `-h`, `--help` | Zeigt die Hilfe |

Ohne `--purge` übernimmt ein späteres `install.sh` die erhaltenen Daten (Datenbank, Umgebungsdatei, Zertifikat) wieder. PostgreSQL, nginx und die übrigen Systempakete werden nie entfernt. Ist PostgreSQL bei `--purge` nicht erreichbar, bleibt die Datenbank bestehen (mit Hinweis auf den Befehl zum späteren Löschen). Geprüft wurde `uninstall.sh` mit `shellcheck` und in einer Testumgebung mit Attrappen für `systemctl`, `psql` usw. (alle Pfade umgebogen); auf einem echten Server lief es noch nicht.

**Mit dem Debian-Paket:** `uninstall.sh` liegt unter `/opt/sam/uninstall.sh`. Es arbeitet aus einer Kopie weiter (dpkg entfernt das Skript selbst), entfernt zuerst das Paket (`dpkg --remove`, mit `--purge` `dpkg --purge`) und dann wie oben alles Übrige.

## 2.5 Debian-Paket

`tools/package-deb.sh [Programm] [Zielordner]` baut `sam_<Version>_<Architektur>.deb` samt `.sha256` – nur mit `tar`, `gzip` und `ar`, also auch auf einem Runner ohne Debian. Vorabversionen bekommen im Paket eine Tilde (`X.Y.Z-rc.1` → Version `X.Y.Z~rc.1`), der Dateiname behält die Nummer aus `VERSION`.

| Inhalt | Ort |
|---|---|
| Programm, `www`, `db`, `config`, `install.sh`, `uninstall.sh`, `README.md`, `CHANGELOG.md`, `VERSION`, `COMMIT` | `/opt/sam` (wie bei `install.sh`) |
| `sam.service`, `sam-update.service`, `sam-update.path` | `/usr/lib/systemd/system` |
| `sam-admin` (`config/sam-admin`), `sam-setup` (`packaging/deb/sam-setup`) | `/usr/sbin` |

| Feld | Wert |
|---|---|
| `Depends` | Systembibliotheken (mit `dpkg-shlibdeps` ermittelt, sonst die höchste glibc-Version aus dem Programm), `postgresql \| postgresql-client` (für die Neuinstallation der Server; nur die Clientprogramme genügen, wenn die Datenbank auf einem anderen Rechner läuft), `openssl`, `curl`, `ca-certificates`, `locales`, `python3`, `cron \| cron-daemon`, `systemd`, `passwd` |
| `Recommends` | `nginx` (ohne: `apt install --no-install-recommends`, dann richtet das Paket keinen Reverse-Proxy ein) |
| `Maintainer` | Umgebungsvariable `SAM_DEB_MAINTAINER` beim Bau (im Release-Workflow die Repository-Variable `DEB_MAINTAINER`), sonst die GitHub-Organisation des Projekts |

**Skripte des Pakets** (`packaging/deb/`):

| Skript | Wirkung |
|---|---|
| `postinst configure` | `bash /opt/sam/install.sh --package --auto`. Gibt es schon eine eingerichtete Installation (`/etc/sam/sam.env` mit dem Datenbankkennwort – auch eine aus dem ZIP-Paket), läuft nur die Aktualisierung: Schema ergänzen, Dienst und Update-Dienst einrichten, eine abgeschaltete nginx-Site wieder einschalten, Dienst neu starten. Sonst die vollständige Einrichtung ohne Einrichtungskonto. Läuft kein systemd (Bau eines Container-Images), endet das Skript mit einem Hinweis auf `sudo sam-setup`. Ein Fehler (z. B. Datenbank nicht erreichbar) lässt das Paket „nicht fertig eingerichtet“; danach `sudo dpkg --configure sam`. |
| `prerm remove` | Hält den Dienst an und schaltet ihn und `sam-update.path` ab. Bei einer Aktualisierung läuft der Dienst weiter, bis `postinst` ihn neu startet. |
| `postrm remove` | Entfernt `/etc/cron.daily/sam-backup` und `/var/lib/sam-update/ready`, schaltet die nginx-Site ab (die Datei bleibt). Daten und Einstellungen bleiben. |
| `postrm purge` | Entfernt zusätzlich `/etc/sam`, die nginx-Site, `sam.service.d` und den Zustand des Updaters (nicht dessen Sicherungen). **Datenbank, `/var/lib/sam`, `/var/backups/sam`, Zertifikat und Benutzer bleiben**; das Skript nennt die Befehle zum Löschen. Liegt unter `/opt/sam` wieder ein Programm ohne Paket (Installation mit `install.sh`), löscht es nichts. |

Zwei Umgebungsvariablen steuern `postrm`: `SAM_UPDATE_ROLLBACK=1` (setzt der Updater, wenn er nach einer fehlgeschlagenen Umstellung das Paket wieder austrägt – das Skript fasst dann nichts an) und `SAM_UNINSTALL=1` (setzt `uninstall.sh`; der Hinweis auf die erhaltenen Daten entfällt).

**Im Paketbetrieb weicht `install.sh` so ab:** kein `install_packages` und kein `deploy_app` (das erledigt dpkg); `setup_service` kopiert keine Einheiten, sondern entfernt die einer Installation mit `install.sh` (`/etc/systemd/system/sam.service`, `sam-update.service`, `sam-update.path` samt den Verknüpfungen unter `multi-user.target.wants`) und `/usr/local/sbin/sam-admin`; `setup_nginx` lässt eine vorhandene Site unverändert, solange `--host` fehlt, und bricht bei einem (noch) ungültigen `nginx -t` nicht ab (installiert apt nginx im selben Lauf, ist es beim Einrichten von sam unter Umständen noch nicht fertig – nginx lädt die Site dann bei seinem eigenen Start); ohne installiertes nginx entfällt der Schritt. `sudo sam-setup [--host NAME] [--cert DATEI --key DATEI] [--skip-nginx]` ruft `install.sh --package` für die vollständige Einrichtung auf und zeigt bei einer Neuinstallation das Einrichtungskonto.

**Prüfung:** `sudo tools/test-deb.sh erstes.deb naechstes.deb` installiert das Paket auf einem Wegwerf-System mit Ubuntu 24.04 und systemd, richtet es ein, aktualisiert, stuft zurück, entfernt, installiert erneut und löscht am Ende alles (auch die Datenbank). Das zweite Paket ist dasselbe Programm mit höherer Nummer (`SAM_DEB_VERSION=… tools/package-deb.sh`). Im Workflow `ci.yml` läuft das im Job *deb*; ohne ihn gibt es kein Release.

**⚠ Nicht geprüft:** `install.sh` wurde nie vollständig auf einem echten Server ausgeführt. Das Skript wurde mit `shellcheck` geprüft und in einer Sandbox (Programmsuche, Kopieren, zweiter Lauf) ausprobiert; die systemd-Unit mit `systemd-analyze verify` und `systemd-analyze security`.

---

[← 1. Überblick und Aufbau](01-ueberblick-und-aufbau.md) · [Technische Referenz](../Dokumentation.md) · [3. Windows-Testinstallation →](03-windows-testinstallation.md)
