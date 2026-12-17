# 3. Windows-Testinstallation

[← 2. Installation unter Ubuntu: install.sh](02-installation-ubuntu.md) · [Technische Referenz](../Dokumentation.md) · [4. sam (Serverprogramm und Kommandozeile) →](04-serverprogramm.md)

Die Windows-Installation dient **nur zum Testen**, nicht für den Produktivbetrieb:
- Es gibt keinen Dienst und kein nginx.
- Die Anwendung läuft in einem Konsolenfenster unter `http://127.0.0.1:<Port>/`.
- Mails werden als `.eml`-Dateien in `mail-out` abgelegt.
- Anmeldung: mit dem Einrichtungskonto und mit lokalen Konten.

**Start:** Doppelklick auf `Install-Windows.cmd`. Die Datei ruft `windows\Install-Bibliothek.ps1` mit Windows PowerShell 5.1 auf und reicht alle Optionen durch. Das Ablaufprotokoll steht in `%TEMP%\bibliothek-install.log`.

## 3.1 windows/Install-Bibliothek.ps1

| Parameter | Typ | Standard | Wirkung |
|---|---|---|---|
| `-InstallDir` | string | `C:\Bibliothek` | Zielordner |
| `-HttpPort` | int | `8080` | Port der Oberfläche auf 127.0.0.1 |
| `-PgPort` | int | `0` | Port für ein **neu** installiertes PostgreSQL. 0 bedeutet 5432 bzw. den nächsten freien Port. |
| `-PgInstaller` | string | – | Pfad zu einer heruntergeladenen `postgresql-16.x-windows-x64.exe` (offline) |
| `-UseExistingPostgres` | switch | – | Vorhandenen Server verwenden. Das Superuser-Kennwort wird abgefragt oder aus `BIBLIOTHEK_PG_SUPERPASSWORD` gelesen. Auch ohne diesen Schalter wird ein vorhandenes PostgreSQL ab Version 14 erkannt. |
| `-PgBinDir` | string | – | Ordner mit `psql.exe`, falls er nicht gefunden wird |
| `-PgHost` | string | `127.0.0.1` | Host eines vorhandenen Servers |
| `-PgSuperUser` | string | `postgres` | Superuser eines vorhandenen Servers |
| `-SamExe` | string | – | Pfad zu einem fertigen `sam.exe`. Ohne Angabe: `bin\sam.exe` des Pakets, `target\release\sam.exe` (bzw. `target\x86_64-pc-windows-msvc\release`, `…-gnu\release`), sonst Bau mit `cargo build --release --locked`, falls Rust installiert ist. |
| `-NoShortcuts` | switch | – | Keine Verknüpfungen auf dem Desktop und im Startmenü |
| `-NoLaunch` | switch | – | Anwendung am Ende nicht starten |
| `-SetupAccount` | switch | – | **Veraltet, ohne Wirkung.** Das Einrichtungskonto wird bei einer Neuinstallation immer angelegt. |
| `-ForUserSid`, `-Relaunched` | intern | – | Werden beim Selbstneustart mit Administratorrechten gesetzt. Bitte nicht von Hand verwenden. |

**Ablauf:**
1. Voraussetzungen prüfen (Windows PowerShell 5.1 genügt)
2. Programm `sam.exe` finden oder bauen (siehe `-SamExe`)
3. PostgreSQL bereitstellen
4. Anwendung nach `<InstallDir>\app` kopieren, `sam.exe` nach `app\bin`
5. Datenbank anlegen und Schema einspielen
6. Anfangseinstellungen schreiben, aber nur wenn noch keine vorhanden sind (siehe unten)
7. Start- und Beenden-Skripte anlegen
8. Verknüpfungen anlegen
9. Temporäres Einrichtungskonto anlegen (nur bei einer Neuinstallation; das Kennwort erscheint ganz am Ende)
10. Selbsttest

**Anfangseinstellungen:** Sie werden mit `ON CONFLICT DO NOTHING` geschrieben, eine Aktualisierung lässt vorhandene Werte also unverändert.

| Schlüssel | Wert |
|---|---|
| `Server.Prefix` | `http://127.0.0.1:<Port>/` und `http://localhost:<Port>/` |
| `Server.Workers` | 4 |
| `Server.TrustProxy` | `false` |
| `Library.Metadata.UserAgent` | Test-Kennung |
| `Mail.Mode` | `Pickup` |
| `Mail.PickupDirectory` | `<InstallDir>\mail-out` |
| `Mail.From` | `bibliothek@localhost.invalid` |
| `Mail.FromName` | `Bibliothek (Test)` |
| `Mail.BaseUrl` | `http://127.0.0.1:<Port>/` |

**Angelegte Dateien:**

| Datei oder Ordner | Inhalt |
|---|---|
| `<InstallDir>\app\` | Programm (`bin\sam.exe`), `www`, `db`, `config` |
| `config\secrets.env` | `BIBLIOTHEK_DB_PASSWORD`, `BIBLIOTHEK_AD_PASSWORD`, `BIBLIOTHEK_DB_HOST`, `BIBLIOTHEK_DB_PORT`, `BIBLIOTHEK_DB_SSLMODE=Disable`, `BIBLIOTHEK_HTTP_PORT`, gegebenenfalls `BIBLIOTHEK_SMTP_PASSWORD` |
| `logs\bibliothek.log` | Protokoll |
| `mail-out\` | Mail-Dateien |
| `install-state.json` | Zustand der Installation (`sam`, `version`, `prefixes`) |
| `Run-Bibliothek.ps1`, `Stop-Bibliothek.ps1`, `Uninstall-Bibliothek.ps1` | Skripte |
| `Bibliothek-Starten.cmd`, `Bibliothek-Beenden.cmd`, `Bibliothek-Protokoll.cmd`, `Bibliothek-Deinstallieren.cmd` | Aufrufe der Skripte |
| Desktop „Bibliothek starten“, Startmenü-Ordner „Bibliothek“ | Verknüpfungen |

## 3.2 Run-Bibliothek.ps1 (im Installationsordner)

Das Skript läuft mit Windows PowerShell 5.1 (oder neuer). Es lädt `config\secrets.env`, setzt `SAM_ROOT=<InstallDir>\app` und `BIBLIOTHEK_LOGFILE=logs\bibliothek.log` (wird ab 5 MB umbenannt). Dann startet es `app\bin\sam.exe` im selben Fenster und öffnet den Browser, sobald die Anwendung antwortet. Die Schalter unten reicht es als `--self-test`, `--new-setup-account` usw. an `sam.exe` weiter.

| Parameter | Wirkung |
|---|---|
| `-SelfTest` | Selbsttest. Exit-Code 0 bedeutet OK. |
| `-NoBrowser` | Browser nicht öffnen |
| `-NewSetupAccount` | Einrichtungskonto auf einer frischen Datenbank anlegen (wird vom Installer genutzt) |
| `-RenewSetupAccount` | Neues Einmalkennwort und neue Frist für ein noch offenes Einrichtungskonto |
| `-RescueMode` (mit `-RescueMinutes`, `-RescueAllowFrom`, `-RescueReason`), `-RescueEnd`, `-RescueStatus` | Notfallzugang ein- und ausschalten bzw. anzeigen (siehe [7.5](07-anmeldung-und-rollen.md#75-notfallzugang-notfall-rescue-modus)). Der Code erscheint nur im Fenster, nicht in `logs\bibliothek.log`. |

## 3.3 Stop-Bibliothek.ps1 und Uninstall-Bibliothek.ps1

**`Stop-Bibliothek.ps1`** hat keine Parameter. Es beendet alle Prozesse `app\bin\sam.exe` dieser Installation.

**`Uninstall-Bibliothek.ps1`** beendet die Anwendung und entfernt Verknüpfungen und den Installationsordner. Auf Wunsch löscht es auch Datenbank und Datenbankbenutzer.

| Parameter | Wirkung |
|---|---|
| `-Yes` | Keine Rückfragen. Anwendung und Datenbank werden entfernt, PostgreSQL bleibt (außer mit `-RemovePostgres`). |
| `-RemovePostgres` | Auch den vom Installer eingerichteten PostgreSQL-Server deinstallieren |
| `-KeepDatabase` | Datenbank und Datenbankbenutzer behalten |
| `-Relaunched` | intern |

**⚠ Nicht geprüft:** Keines der Windows-Skripte lief unter echtem Windows. Die Skripte wurden nur mit einer einfachen Prüfung auf Klammern und Anführungszeichen kontrolliert, nicht mit einem PowerShell-Parser. `sam.exe` ließ sich für Windows bauen (`x86_64-pc-windows-gnu`), lief aber noch nicht unter Windows.

---

[← 2. Installation unter Ubuntu: install.sh](02-installation-ubuntu.md) · [Technische Referenz](../Dokumentation.md) · [4. sam (Serverprogramm und Kommandozeile) →](04-serverprogramm.md)
