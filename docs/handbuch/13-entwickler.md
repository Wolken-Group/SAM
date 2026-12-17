# Für Entwickler

[← Fehlersuche](12-fehlersuche.md) · [Dokumentation](../index.md)

**Auf dieser Seite:** [Programm bauen](#programm-bauen) · [Eine Version veröffentlichen](#eine-version-veröffentlichen) · [Projektstruktur](#projektstruktur) · [Teststatus](#teststatus)

Dieses Kapitel richtet sich an alle, die S.A.M. bauen, weiterentwickeln oder Releases veröffentlichen. Die technische Referenz mit allen Funktionen, Einstellungen, Schnittstellen und dem Datenbankschema steht in [technischen Referenz](../Dokumentation.md).

## Programm bauen

**Programm bauen** (nur, wenn kein fertiges Paket mit `bin/sam` vorliegt): `cargo build --release --locked` im Quellcode-Ordner; `install.sh` findet `target/release/sam` von selbst bzw. baut es, wenn `cargo` installiert ist. Mit `--binary /pfad/sam` lässt sich ein anderswo gebautes Programm angeben.

## Eine Version veröffentlichen

**Automatisch bei jedem Push auf `main`:** Sind alle Prüfungen des Workflows `ci.yml` grün, ruft dessen Job `release` den Release-Workflow auf. Steht in `VERSION` eine Nummer, die noch nicht veröffentlicht ist, erscheint genau diese Version (Beschreibung aus dem Abschnitt in `CHANGELOG.md`); sonst wird die nächste Patch-Version vergeben (x.y.0 → x.y.1 → x.y.2 …) und die Beschreibung aus den Commits seit dem vorigen Release erstellt. Die vergebene Nummer wird nur beim Bau gesetzt (`tools/stamp-version.sh`: `VERSION`, `Cargo.toml`, `Cargo.lock`) und nicht ins Repository zurückgeschrieben; die Datei `COMMIT` im Paket nennt den genauen Stand. **Server mit eingeschaltetem „automatisch installieren“ holen damit jeden Push.** Für eine neue Haupt- oder Nebenversion `VERSION` erhöhen (siehe unten). Ein einzelner Push lässt sich mit `[skip ci]` in der Commit-Nachricht vom Ablauf ausnehmen.

**Von Hand:** `VERSION` und die Version in `Cargo.toml` hochzählen (danach `cargo build`, damit `Cargo.lock` passt), in `CHANGELOG.md` einen Abschnitt `## <Version> – …` anlegen, einchecken und den Tag `v<Version>` pushen (oder *Actions → Release → Run workflow*). Der Workflow `.github/workflows/release.yml` baut drei Pakete samt Prüfsumme (`<Paket>.sha256`) und legt das Release an: das Debian-Paket `sam_<Version>_amd64.deb` (`tools/package-deb.sh`) und das ZIP-Paket `sam-<Version>-linux-x86_64.zip` (`tools/package.sh`) aus demselben Programm, dazu `sam-<Version>-windows-x86_64.zip` unter Windows (`tools/package.ps1`); der CHANGELOG-Abschnitt wird zur Beschreibung. Gibt es das Release schon, ergänzt ein erneuter Lauf nur fehlende Pakete. **Das ZIP-Paket für Linux gehört in jedes Release:** Es ist der Weg für Linux ohne dpkg und für Server mit `SAM_UPDATE_METHOD="zip"`. Vor einem Release installiert der Job *deb* in `ci.yml` das Debian-Paket auf einem frischen Ubuntu 24.04 (Neuinstallation, Aktualisierung, Rückfall, Entfernen; `tools/test-deb.sh`).

## Projektstruktur

```
Cargo.toml, Cargo.lock   Rust-Projekt (Programm „sam“, Bibliothek „sam“ für die Tests)
src/main.rs              Einstiegspunkt: Kommandozeile, Start, Selbsttest, Hauptschleife
src/restore.rs           „sam restore“
src/update/              Updates aus GitHub: Prüfen, Vergleich, Zeitplan; run.rs = „sam run-update“ (root)
src/config.rs, settings.rs, state.rs, log.rs, util.rs, error.rs
                         Standardwerte, Umgebungsvariablen, Einstellungen in der Datenbank, Protokoll, Hilfsfunktionen
src/db.rs                PostgreSQL (tokio-postgres, Pool), Zeilen → JSON, Änderungsprotokoll
src/http/                Server, Routen (196), Antworten, statische Dateien, Sicherheitsheader, Client-IP
src/auth/                Sitzungen, Fehlversuche, Einrichtungskonto, lokale Konten, Notfallzugang, Gastzugang, Rechte
src/ad/                  LDAP/AD (Fail-Over), Abgleich, Zustand, Verzeichnis-Browser, Administratoren
src/domain/              Grundarten, Inventarnummern, Benutzer, Schäden, Etiketten, Berichte, Katalogsätze, Geräte-Import
src/meta/                SRU/MARC, Z39.50, Open Library, Zwischenspeicher, Cover, Metadaten-Abgleich, Bildsuche
src/mail.rs              Ereignisse, Warteschlange, SMTP/Pickup
src/backup/              Gesamtsicherung (pg_dump/pg_restore, Manifest, Prüfsummen, Aufbewahrung), Sicherung je Schule
src/api/                 Handler der Schnittstelle (Namen in snake_case)
src/jobs.rs              Hintergrundarbeiten (Sitzungen, Aufräumen, Mail, Sicherungszeitplan, Abgleich, AD-Zustand)
tests/                   Integrationstests gegen PostgreSQL 16 mit db/schema.sql
docs/index.md            Einstieg in die Dokumentation; docs/handbuch/ enthält das Handbuch (ein Kapitel je Datei)
docs/Dokumentation.md    Einstieg in die technische Referenz; docs/referenz/ enthält alle Funktionen, Parameter,
                         Einstellungen, Routen und das Datenbankschema (ein Kapitel je Datei)
www/                     index.html, app.js (SPA), meta-manager.js (Oberfläche des Metadaten-Managers), style.css, favicon.svg, brand-mark.svg
db/schema.sql            PostgreSQL-Schema (idempotent)
config/                  systemd-Units (Dienst und Update), nginx-Konfiguration, Befehl sam-admin
packaging/deb/           Debian-Paket: postinst, prerm, postrm und der Befehl sam-setup
tools/package-deb.sh     Debian-Paket bauen (Release-Workflow; Installation und Updates unter Debian/Ubuntu)
tools/test-deb.sh        Debian-Paket auf einem Wegwerf-System installieren, aktualisieren und entfernen (CI-Job "deb")
tools/package.sh         ZIP-Paket für Linux (Release-Workflow; Installation und Updates unter Linux ohne dpkg)
tools/package.ps1        Windows-Paket (Release-Workflow)
VERSION, CHANGELOG.md    Versionsnummer und Änderungsverlauf
install.sh               Einrichtung unter Ubuntu 24.04: aus dem ZIP-Paket/Quellcode oder im Debian-Paket (--package, sam-setup)
uninstall.sh             Deinstallation unter Ubuntu 24.04 (mit --purge auch Datenbank und Daten; entfernt auch das Paket)
Install-Windows.cmd      Windows-Testinstallation (Doppelklick) -> windows/Install-Bibliothek.ps1
windows/                 Installer, Start-/Beenden-/Deinstallationsskripte für die Windows-Testinstallation
```

## Teststatus

`cargo build`, `cargo clippy` (ohne Warnungen) und `cargo test` laufen durch: Unit-Tests und Integrationstests gegen **PostgreSQL 16** mit `db/schema.sql` (Anmeldung, Kernfunktionen, Katalog, Verwaltung, Sicherung und Wiederherstellung, Schnittstellenvertrag in `tests/m8_contract.rs`, Härtung in `tests/m13_hardening.rs`, Metadaten-Manager in `tests/m10_meta_direct.rs` und `tests/m14_meta_records.rs`). Jeder Integrationstest startet einen eigenen `sam`-Prozess mit frischer Datenbank (`tests/common/mod.rs`); ohne die Umgebungsvariable `BIBLIOTHEK_DB_HOST` werden die Integrationstests übersprungen.

**Debian-Paket und Updates:** Der Updater ist mit beiden Paketarten in `tests/m12_update.rs` geprüft (GitHub, apt-get und dpkg durch Ersatz-Server bzw. Skripte ersetzt). Zusätzlich wurde alles mit dem echten `apt-get`/`dpkg` in einer Sandbox mit Ubuntu 24.04 durchgespielt – dort **ohne systemd** (`systemctl` war durch ein Skript ersetzt, das PostgreSQL und den Dienst startet) und ohne IPv6 (nginx ließ sich deshalb nicht starten): Neuinstallation, `sam-setup`, Aktualisierung Paket über Paket, Rückfall bei fehlgeschlagener Einrichtung und bei nicht startendem Programm, Umstellung einer Installation aus dem ZIP-Paket samt Rückfall, `apt remove`/erneute Installation/`apt purge` und `uninstall.sh --purge`. Auf einem System **mit** systemd prüft das der Job *deb* in `ci.yml` (`tools/test-deb.sh`).

**Nicht erprobt:** ein Betrieb unter Windows, ein echtes Active Directory, `install.sh` auf einem echten Server und ein Update aus der Oberfläche über das echte GitHub mit dem Debian-Paket.

---

[← Fehlersuche](12-fehlersuche.md) · [Dokumentation](../index.md)
