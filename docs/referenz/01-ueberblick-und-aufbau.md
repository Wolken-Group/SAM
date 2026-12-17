# 1. Überblick und Aufbau

[Technische Referenz](../Dokumentation.md) · [2. Installation unter Ubuntu: install.sh →](02-installation-ubuntu.md)

| Pfad | Inhalt |
|---|---|
| `bin/sam` (Windows `bin\sam.exe`) | Das Programm: HTTP-Server, Hintergrundläufe, Selbsttest, Einrichtungskonto, Notfallzugang, `sam restore`. Gebaut mit `cargo build --release --locked` aus `Cargo.toml` und `src/`. |
| `src/main.rs`, `src/restore.rs` | Kommandozeile, Start, Selbsttest, Hauptschleife; `sam restore` |
| `install.sh` | Einrichtung und Aktualisierung unter Ubuntu 24.04: aus dem ZIP-Paket bzw. Quellcode, im Debian-Paket als `/opt/sam/install.sh --package` (Abschnitt [2.5](02-installation-ubuntu.md#25-debian-paket)) |
| `uninstall.sh` | Deinstallation unter Ubuntu 24.04 (Gegenstück zu `install.sh`; entfernt auch das Debian-Paket) |
| `packaging/deb/`, `tools/package-deb.sh`, `tools/test-deb.sh` | Debian-Paket `sam_<Version>_<Architektur>.deb`: Skripte des Pakets (`postinst`, `prerm`, `postrm`), Befehl `sam-setup`, Bau und Prüfung (Abschnitt [2.5](02-installation-ubuntu.md#25-debian-paket)) |
| `Install-Windows.cmd`, `windows/*.ps1` | Windows-Testinstallation: Installer, Start, Beenden, Deinstallation |
| `config/sam.service` | Vorlage für die systemd-Unit |
| `config/nginx-sam.conf` | Vorlage für den nginx-Server (TLS, Ratenbegrenzung) |
| `db/schema.sql` | Datenbankschema. Es ist idempotent und wird bei jeder Aktualisierung vollständig eingespielt. |
| `src/**/*.rs` | Programmteile: `config.rs`/`settings.rs` (Konfiguration, Einstellungen), `db.rs` (Datenbank), `http/` (HTTP-Server, Routen), `auth/` (Anmeldung, lokale Konten, Notfallzugang, Einrichtungskonto), `ad/` (Active Directory: Anbindung, Abgleich, Fail-Over, Prüfung), `domain/` (Bestand, Benutzer, Berichte), `meta/` (Katalogdaten, Cover, Z39.50), `mail.rs`, `backup/` (Gesamt- und Schulsicherung), `api/` (Handler der Routen), `jobs.rs` (Hintergrundläufe) |
| `tests/` | Integrationstests gegen PostgreSQL 16 mit `db/schema.sql` |
| `www/` | Oberfläche: `index.html`, `app.js` (Single-Page-App), `meta-manager.js` (Oberfläche des Metadaten-Managers, wird von `app.js` bei Bedarf eingebunden), `style.css` |
| `VERSION`, `CHANGELOG.md`, `README.md` | Versionsnummer, Änderungsverlauf, Kurzbeschreibung für Anwender |

**Datenhaltung:**
- Alle Daten und Einstellungen liegen in PostgreSQL. Einstellungen stehen in `app_settings`, direkt eingetragene API-Schlüssel in `app_secrets`.
- Die Zugangsdaten zur Datenbank und die Kennwörter liegen in einer Umgebungsdatei:
  - Linux: `/etc/sam/sam.env`, Rechte 0600
  - Windows: `<Installationsordner>\config\secrets.env`
- Eine Konfigurationsdatei braucht es nicht: alle Einstellungen stehen in der Datenbank.

**Rollen im Überblick** (Einzelheiten in Abschnitt [7](07-anmeldung-und-rollen.md)):
- **Schulträger-Administration** (`admin`) ist für alle Schulen zuständig.
- **Bibliotheksadmin** ist das Recht `library.admin` in einer Schule.
- **Lehrkraft** (`teacher`) und **Schülerin/Schüler** (`user`) erhalten ihre Rechte je Schule.
- **Gast** ist das Stöbern ohne Anmeldung im Schulnetz.

---

[Technische Referenz](../Dokumentation.md) · [2. Installation unter Ubuntu: install.sh →](02-installation-ubuntu.md)
