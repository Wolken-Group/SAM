# S.A.M. – Dokumentation aller Funktionen und Parameter

[← Dokumentation](index.md)

S.A.M. (Schul-Ausleih- und Medienverwaltung) ist eine Webanwendung für die Schulen eines Schulträgers. Sie ist ein eigenständiges Programm in Rust (`sam`) und nutzt PostgreSQL 16. Der Server läuft auf Ubuntu 24.04 hinter nginx als systemd-Dienst. Zum Ausprobieren gibt es eine Windows-Installation. Technische Namen: Programm, Dienst, Dienstbenutzer und Ordner heißen `sam` (zum Beispiel `/opt/sam`, `/etc/sam/sam.env`, `/var/lib/sam`); Datenbank und Datenbankbenutzer heißen `bibliothek`, die Umgebungsvariablen beginnen mit `BIBLIOTHEK_`.

Grundlage dieser Dokumentation ist der Quelltext dieser Version. Die Tabellen der Einstellungen und Routen entsprechen `src/settings.rs`, `src/config.rs` und `src/http/routes.rs`.

Funktionsnamen wie `invoke_housekeeping` bezeichnen Funktionen im Quelltext (snake_case); welche Datei welchen Teil enthält, steht in Abschnitt [1](referenz/01-ueberblick-und-aufbau.md). Die Kommandozeile nutzt `--schalter` (Abschnitt [4](referenz/04-serverprogramm.md)). Stellen, die der Code nicht eindeutig belegt oder die nicht erprobt sind, tragen den Hinweis **⚠ Unklar** bzw. **⚠ Nicht geprüft**. Der Abschnitt [„Teststatus“](handbuch/13-entwickler.md#teststatus) im Handbuch (Kapitel [„Für Entwickler“](handbuch/13-entwickler.md)) ergänzt diese Datei.

## Inhalt

1. [Überblick und Aufbau](referenz/01-ueberblick-und-aufbau.md)
2. [Installation unter Ubuntu: install.sh](referenz/02-installation-ubuntu.md)
   * [2.1 Optionen](referenz/02-installation-ubuntu.md#21-optionen)
   * [2.2 Ablauf (Funktion `main`)](referenz/02-installation-ubuntu.md#22-ablauf-funktion-main)
   * [2.3 Feste Pfade und Namen](referenz/02-installation-ubuntu.md#23-feste-pfade-und-namen)
   * [2.4 Deinstallation: uninstall.sh](referenz/02-installation-ubuntu.md#24-deinstallation-uninstallsh)
   * [2.5 Debian-Paket](referenz/02-installation-ubuntu.md#25-debian-paket)
3. [Windows-Testinstallation](referenz/03-windows-testinstallation.md)
   * [3.1 windows/Install-Bibliothek.ps1](referenz/03-windows-testinstallation.md#31-windowsinstall-bibliothekps1)
   * [3.2 Run-Bibliothek.ps1 (im Installationsordner)](referenz/03-windows-testinstallation.md#32-run-bibliothekps1-im-installationsordner)
   * [3.3 Stop-Bibliothek.ps1 und Uninstall-Bibliothek.ps1](referenz/03-windows-testinstallation.md#33-stop-bibliothekps1-und-uninstall-bibliothekps1)
4. [sam (Serverprogramm und Kommandozeile)](referenz/04-serverprogramm.md)
   * [4.1 Startablauf](referenz/04-serverprogramm.md#41-startablauf)
   * [4.2 Hintergrundläufe der Hauptschleife](referenz/04-serverprogramm.md#42-hintergrundläufe-der-hauptschleife)
5. [Umgebungsvariablen BIBLIOTHEK_\*](referenz/05-umgebungsvariablen.md)
6. [Einstellungen (app_settings) und Oberfläche](referenz/06-einstellungen.md)
   * [6.1 Speicherung und Vorrang](referenz/06-einstellungen.md#61-speicherung-und-vorrang)
   * [6.2 Alle Felder der Oberfläche](referenz/06-einstellungen.md#62-alle-felder-der-oberfläche)
   * [6.3 Werte ohne Feld in der Oberfläche](referenz/06-einstellungen.md#63-werte-ohne-feld-in-der-oberfläche)
   * [6.4 Voreingestellte Katalogquellen und Abrufabstände](referenz/06-einstellungen.md#64-voreingestellte-katalogquellen-und-abrufabstände)
   * [6.5 Einstellungen außerhalb von app_settings](referenz/06-einstellungen.md#65-einstellungen-außerhalb-von-app_settings)
7. [Anmeldung, Benutzerkonten und Rollen](referenz/07-anmeldung-und-rollen.md)
   * [7.1 Reihenfolge bei der Anmeldung (`POST /api/login`, Felder `username`, `password`)](referenz/07-anmeldung-und-rollen.md#71-reihenfolge-bei-der-anmeldung-post-apilogin-felder-username-password)
   * [7.2 Lokale Benutzerkonten](referenz/07-anmeldung-und-rollen.md#72-lokale-benutzerkonten)
   * [7.3 Temporäres Einrichtungskonto `einrichtung`](referenz/07-anmeldung-und-rollen.md#73-temporäres-einrichtungskonto-einrichtung)
   * [7.4 Rollen und wie sie bestimmt werden](referenz/07-anmeldung-und-rollen.md#74-rollen-und-wie-sie-bestimmt-werden)
   * [7.5 Notfallzugang `notfall` (Rescue-Modus)](referenz/07-anmeldung-und-rollen.md#75-notfallzugang-notfall-rescue-modus)
8. [Rechte](referenz/08-rechte.md)
9. [Menüs und Funktionen der Oberfläche](referenz/09-menues-und-funktionen.md)
10. [Schnittstelle: Routen (src/http/routes.rs)](referenz/10-schnittstelle-routen.md)
11. [Sicherung und Wiederherstellung](referenz/11-sicherung.md)
   * [11.1 Gesamtsicherung (Seite *Sicherung*, Tabelle `backup_settings`)](referenz/11-sicherung.md#111-gesamtsicherung-seite-sicherung-tabelle-backup_settings)
   * [11.2 Sicherung je Schule mit Revisionen](referenz/11-sicherung.md#112-sicherung-je-schule-mit-revisionen)
   * [11.3 sam restore](referenz/11-sicherung.md#113-sam-restore)
   * [11.4 Tägliche Sicherung per cron (nur Linux, durch install.sh)](referenz/11-sicherung.md#114-tägliche-sicherung-per-cron-nur-linux-durch-installsh)
12. [Betrieb: nginx, systemd, Protokoll, Wartung](referenz/12-betrieb.md)
   * [12.1 systemd (`sam.service`)](referenz/12-betrieb.md#121-systemd-samservice)
   * [12.2 nginx (`/etc/nginx/sites-available/sam`)](referenz/12-betrieb.md#122-nginx-etcnginxsites-availablesam)
   * [12.3 Active Directory](referenz/12-betrieb.md#123-active-directory)
   * [12.4 Aktualisierung](referenz/12-betrieb.md#124-aktualisierung)
13. [Offene und unklare Punkte](referenz/13-offene-punkte.md)
14. [Datenbankschema](referenz/14-datenbankschema.md)
15. [Objekte ohne Aufruf aus der Oberfläche](referenz/15-objekte-ohne-aufruf.md)

Zurück zur [Dokumentation](index.md).
