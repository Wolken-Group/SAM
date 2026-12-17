# 5. Umgebungsvariablen BIBLIOTHEK_*

[← 4. sam (Serverprogramm und Kommandozeile)](04-serverprogramm.md) · [Technische Referenz](../Dokumentation.md) · [6. Einstellungen (app_settings) und Oberfläche →](06-einstellungen.md)

| Variable | Gelesen von | Bedeutung |
|---|---|---|
| `BIBLIOTHEK_DB_HOST` | `read_app_config` | Datenbankserver (Standard `127.0.0.1`) |
| `BIBLIOTHEK_DB_PORT` | `read_app_config` | Port (Standard `5432`). Muss eine Zahl sein. |
| `BIBLIOTHEK_DB_NAME` | `read_app_config` | Datenbank (Standard `bibliothek`) |
| `BIBLIOTHEK_DB_USER` | `read_app_config` | Benutzer (Standard `bibliothek`) |
| `BIBLIOTHEK_DB_SSLMODE` | `read_app_config` | `Disable`, `Allow`, `Prefer` (Standard), `Require`, `VerifyCA` oder `VerifyFull` |
| `BIBLIOTHEK_DB_POOL` | `read_app_config` | Höchstzahl Verbindungen (Standard 40). Muss eine Zahl sein. |
| `BIBLIOTHEK_DB_PASSWORD` | Datenbankzugriff, `sam restore` | Kennwort der Datenbank. Der Variablenname ist über `Database.PasswordEnv` festgelegt. |
| `BIBLIOTHEK_AD_PASSWORD` | AD-Zugriff | Kennwort des AD-Dienstkontos (Name über `Auth.Ad.BindPasswordEnv`) |
| `BIBLIOTHEK_SMTP_PASSWORD` | Mail-Versand | Kennwort des SMTP-Kontos (Name über `Mail.PasswordEnv`) |
| `BIBLIOTHEK_UPDATE_REPO` | Updates | Repository der Releases, `Besitzer/Name`. Gesetzt: legt die Quelle fest, die Einstellung `Update.Repository` der Oberfläche ist dann gesperrt. Nicht gesetzt: es gilt `Update.Repository` (Standard `Wolken-Group/SAM`) |
| `SAM_UPDATE_METHOD` | Updates | `deb` oder `zip`: Art des Pakets, das der Updater installiert. Ohne Angabe `deb` auf Systemen mit dpkg und apt-get, sonst `zip` |
| `BIBLIOTHEK_GITHUB_TOKEN` | Updates | GitHub-Zugriffsschlüssel; hat Vorrang vor `Update.Token` aus der Oberfläche |
| `BIBLIOTHEK_GOOGLEBOOKS_KEY` | Katalogdaten, Cover | Optionaler Google-Books-Schlüssel (Name über `Library.Metadata.Covers.GoogleBooksApiKeyEnv`) |
| `BIBLIOTHEK_GOOGLE_CSE_KEY`, `BIBLIOTHEK_GOOGLE_CSE_CX` | Bildersuche | Google Custom Search. **Der Dienst endet laut Google am 01.01.2027.** |
| `BIBLIOTHEK_LOGFILE` | `write_log` | Optionale Protokolldatei zusätzlich zur Standardausgabe. Wird unter Windows von `Run-Bibliothek.ps1` gesetzt. |
| `BIBLIOTHEK_HTTP_PORT` | `windows/Run-Bibliothek.ps1` | Nur Windows: Port zum Öffnen des Browsers |
| `SAM_ROOT` | `sam` | Programmordner mit `www/` und `db/`. Gesetzt von der systemd-Unit (`/opt/sam`) und von `Run-Bibliothek.ps1`; ohne Angabe sucht das Programm neben bzw. über seiner Programmdatei. |
| `BIBLIOTHEK_PG_SUPERPASSWORD` | `windows/Install-Bibliothek.ps1` | Nur Windows-Installer: Kennwort des PostgreSQL-Superusers bei `-UseExistingPostgres` |

**Vorrang:**
- `BIBLIOTHEK_DB_*` hat Vorrang vor den Standardwerten; `Database.*` gibt es nur dort.
- `Database.*`-Einträge in `app_settings` werden immer ignoriert, damit sich der Server nicht selbst aussperren kann.

**Kennwörter:** Kennwörter stehen nie in der Datenbank, sondern nur ihre Variablennamen.

---

[← 4. sam (Serverprogramm und Kommandozeile)](04-serverprogramm.md) · [Technische Referenz](../Dokumentation.md) · [6. Einstellungen (app_settings) und Oberfläche →](06-einstellungen.md)
