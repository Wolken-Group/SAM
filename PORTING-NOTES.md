# Arbeitsnotizen zur Portierung (PowerShell → Rust)

Konventionen, damit die Portierung einheitlich bleibt:

- Jeder PowerShell-Handler `Invoke-ApiXyz` wird zur Rust-Funktion `invoke_api_xyz(req: &mut Req) -> ApiResult<Reply>`;
  die Zuordnung Name → Funktion steht in `src/api/mod.rs` (`dispatch`).
- Globaler Zustand (`$global:Bib`): `crate::state::st()`, Konfiguration `crate::state::cfg()` (Arc<Value>),
  Zugriff mit `config::{cfg_s, cfg_i, cfg_b, cfg_list, cfg_at}` (Pfad `A.B.C`, ohne Groß-/Kleinschreibung).
- Datenbank: `req.db.rows/row/scalar/exec(sql, &params!{...})` mit `@name`-Platzhaltern wie Npgsql;
  Ergebnisse als JSON-Objekte mit camelCase-Spalten (`Row = Obj`). Transaktion: `tx!(req.db, { ... })`.
- Fehler: `stop_api!(400, "Text")`, `stop_api!(403, "Text", "code")`, `throw!("Text")` (→ 500 + Protokoll).
- Eingaben: `util::{get_in_str, get_in_int, get_in_bool}` auf dem Body (`req.body().await?`) oder `req.query_obj()`.
- Rückgaben: `Reply::Json(json!({...}))` bzw. `.into()`; Rohdaten `Reply::raw(ct, bytes)`; Dateien `Reply::File`.
- Hintergrundläufe (Runspaces im Original) sind tokio-Tasks; Zustände als `static … : Lazy<Mutex<…>>` im jeweiligen Modul.
- PowerShell-Eigenheiten: `-match` = ohne Groß-/Kleinschreibung (`util::imatch`/`rxi`), `-cmatch` mit (`cmatch`/`rx`),
  `[int]::TryParse` = `util::try_parse_int`, `[string]$x` = `util::ps_str`, `[bool]$x` = `util::ps_bool`.
- `.Length`/`Substring` in .NET zählen UTF-16-Einheiten; wo Grenzen sichtbar sind (Filterlängen, Abschneiden), so nachbilden.
- `src/api/dispatch.rs` wird mit `python3 tools/gen_dispatch.py -v` erzeugt (listet die noch fehlenden Handler).

## Stand der Meilensteine

| Meilenstein | Stand | Tests |
|---|---|---|
| M1 Gerüst, M2 Anmeldung/Rechte | fertig | `tests/m1_m2_auth.rs` |
| M3 Kernfachlichkeit | fertig | `tests/m3_core.rs` |
| M4 Katalogdaten (SRU, Z39.50, Open Library, Google Books, Cache, Cover, Bildsuche, Abgleich, Stöbern) | fertig | `tests/m4_catalog.rs` |
| M5 Verwaltung (Api.Admin: Schulen, Logos, Statistik, Protokoll, AD-Abgleich; Admins, Rechte) | fertig | `tests/m5_admin.rs` |
| M6 Mail/Sicherungen, `sam restore` | fertig | `tests/m6_backup.rs` |
| M7 Installer (Linux/Windows), README, Dokumentation | fertig | shellcheck, `systemd-analyze verify/security`, Sandbox-Lauf von `install.sh`, Windows-Cross-Build |
| M8 Abnahme (API-Vergleich) | fertig (ohne Lauf der PowerShell-Fassung, siehe unten) | `tests/m8_contract.rs`, `tools/api_parity.py`, `tools/api_compare.py` |

Externe Katalogquellen werden in den Tests nicht befragt (kein Netz); geprüft werden Zwischenspeicher, Bilder, Status und Stöbern.

## Installer und Betrieb (M7)

- Linux: `install.sh` installiert das Programm nach `/opt/bibliothek/bin/sam` (aus `--binary`, `bin/sam`, `target/release/sam`
  oder per `cargo build --release --locked`), entfernt Dateien der PowerShell-Fassung und legt `/usr/local/sbin/sam-admin`
  an (`systemd-run --pipe` als Dienstbenutzer mit `EnvironmentFile`; Einmalkennwörter/Codes nur auf dem Terminal).
  `install.sh` kennt keine AD-Optionen mehr (`--ad-host`, `--ad-base-dn`, `--ad-bind-user`, `--ad-admin-group` werden mit Warnung ignoriert):
  das Active Directory wird nur in der Weboberfläche eingerichtet; das Dienstkonto-Kennwort steht weiter nur in der Umgebungsdatei.
  `uninstall.sh` (Gegenstück zu `install.sh`): entfernt Dienst, Programm, nginx-Site, Cron-Sicherung und `sam-admin`; mit `--purge` auch Datenbank,
  Daten, Sicherungen, Zertifikat und Dienstbenutzer.
- systemd: `ExecStart=/opt/bibliothek/bin/sam`, `SAM_ROOT=/opt/bibliothek`, zusätzlich `MemoryDenyWriteExecute=yes`,
  `ProtectHostname=yes`, `ProtectProc=invisible` (`systemd-analyze security`: 2,8 „OK“).
- Windows: Installer und Skripte laufen mit Windows PowerShell 5.1 (kein PowerShell 7, kein winget, keine DLLs).
  `sam.exe` bindet die Ports selbst, URL-Reservierungen werden nur noch entfernt (Update/Deinstallation).
  Neue Parameter `-SamExe`; `-BinSource` ist ohne Wirkung. Skripte mit UTF-8-BOM und CRLF (nötig für PS 5.1).
- Windows-Build: `cargo build --release --target x86_64-pc-windows-gnu` (Linker `x86_64-w64-mingw32-gcc`) bzw. MSVC unter Windows.
- Texte der Schnittstelle, die frühere Skriptnamen nannten, nennen jetzt die neuen Befehle (siehe „Abweichungen von 1:1
  auf Wunsch des Nutzers“). Unter Windows bleibt S.A.M. wie im Original ein Konsolenprogramm (Testinstallation, kein Dienst).

## Spätere Änderungen an der Oberfläche (`www/app.js`)

Seit dem 09.12.2026 weicht `www/app.js` bewusst von der PowerShell-Fassung ab (`tools/api_parity.py`: `WWW_INTENTIONAL`; alle anderen Dateien in `www/` bleiben Byte für Byte gleich):

* Einstellungsseite: Das Zeichen „in der Oberfläche geändert“ heißt „vom Standard abweichend“; Verweise auf die entfallene Konfigurationsdatei (`file`, `configPath`, „seit 17.0“) sind entfernt; Neustart-Hinweis für Linux nennt den Dienst `sam`.
* Metadaten-Manager (Abgleich, Titelbilder) und Änderungsvorschläge: Die Schulträger-Administration übernimmt Änderungen am gemeinsamen Katalogsatz direkt, ohne Zustimmung der Schulen (Schaltflächen „Änderung übernehmen“, „Ohne Zustimmung der Schulen übernehmen“). API: `POST /api/meta/sync/propose` und `POST /api/meta/covers/set` ändern für die Rolle `admin` sofort (Antwort mit `direct: true`); `POST /api/meta/changes/{id}/approve` kennt für Vorschläge aus dem Abgleich den Parameter `direct` (nur Rolle `admin`); die Rolle `admin` darf solche Vorschläge immer ablehnen und sieht sie immer zur Entscheidung. Bibliotheksadmins reichen weiter Vorschläge ein. Tests: `tests/m10_meta_direct.rs`.

## Abweichungen von 1:1 auf Wunsch des Nutzers

Nach der Abnahme (M8) entschieden: Texte, die die alten PowerShell-Skripte und -Schalter nennen, nennen die neuen Befehle
(Tabelle „Rust-Version und Umstieg von PowerShell“ im README). Statuscodes, Fehlercodes und alle übrigen Texte bleiben
gleich; `www/` ist bis auf `www/app.js` unverändert (Byte für Byte; `app.js` siehe oben „Spätere Änderungen an der Oberfläche“). Die Liste steht maschinenlesbar in `tools/api_parity.py`
(`INTENTIONAL_CHANGES`; das Werkzeug prüft: alter Text in der PowerShell-Quelle, neuer in der Rust-Quelle, alter dort nicht
mehr) und für den Vergleich alt ↔ neu in `tools/api_compare_scenario.json` (`expectedDifferences`).

| Wo | alt (PowerShell 19.2) | neu (Rust) |
|---|---|---|
| `src/auth/setup.rs` – Anmeldung mit abgelaufenem Einrichtungskonto (Schnittstelle) | … mit „Start-Bibliothek.ps1 -RenewSetupAccount“ (siehe README). | … mit „sudo sam-admin --renew-setup-account“ (Windows: „Run-Bibliothek.ps1 -RenewSetupAccount“, siehe README). |
| `src/settings.rs` – Hilfetext `Server.Prefix` (Schnittstelle, Einstellungen) | Eine Adresse je Zeile, z. B. http://127.0.0.1:8080/ (TLS übernimmt nginx). Unter Windows muss für jede Adresse eine URL-Reservierung bestehen. | Eine Adresse je Zeile, z. B. http://127.0.0.1:8080/ (TLS übernimmt nginx). |
| `src/config.rs`, `src/settings.rs` – Standardwert `Library.Metadata.Covers.OpenLibrarySize` (Einstellungen, Cover-Lauf; Issue #7) | `M` (mittel, „Vorgabe“) | `L` (groß, „Vorgabe“); `tools/api_parity.py`: `INTENTIONAL_DEFAULTS` |
| `src/settings.rs` – 409 bei unlesbaren gespeicherten Einstellungen (Schnittstelle) | … oder den Server einmal mit -IgnoreDbSettings starten. | … oder den Server einmal mit sam --ignore-db-settings starten. |
| `src/settings.rs` – Hinweis bei fehlendem Basis-DN oder Dienstkonto (Schnittstelle, Einstellungen speichern) | … Bitte ergänzen (Einstellungen → Active Directory, install.sh --ad-base-dn/--ad-bind-user) oder Auth.Ad.Host leeren … | … Bitte ergänzen (Einstellungen → Active Directory) oder Auth.Ad.Host leeren … |
| `src/auth/rescue.rs` – Grund beim Beenden des Notfallzugangs auf dem Server (`endedReason`, Protokoll) | Auf dem Server beendet (-RescueEnd) | Auf dem Server beendet (--rescue-end) |
| `src/auth/rescue.rs` – Kommandozeile, ungültige Dauer | -RescueMinutes muss zwischen … liegen. | --rescue-minutes muss zwischen … liegen. |
| `src/auth/rescue.rs` – Kommandozeile, zu langer Grund | -RescueReason ist zu lang (höchstens 500 Zeichen). | --rescue-reason ist zu lang (höchstens 500 Zeichen). |

Nicht geändert, weil `www/` unverändert bleiben muss: Die Oberfläche nennt in drei Texten noch die alten Skripte
(`www/app.js` Zeile 846 und 847: „Start-Bibliothek.ps1 -RescueMode“ im Dialog *Notfallzugang beenden*; Zeile 4459:
„Restore-Bibliothek.ps1 … -ExtractTenant“ im Hinweis zur Sicherung; dazu der Kommentar in Zeile 281).

Außerdem entfernt: die ungenutzte Abhängigkeit `windows-service` (samt `widestring`) aus `Cargo.toml`/`Cargo.lock`.

Erweitert auf Wunsch des Nutzers (nicht 1:1 zur PowerShell-Fassung): **Bibliotheksadmins kommen im Web-UI nicht an die OU einer anderen
Schule.** Kürzel (ID) = Schulnummer = Name der Schul-OU. `src/ad/dirbrowse.rs` (`ForeignSchools`) lässt Wurzeln, Pfade, Treffer und –
in `src/auth/permissions.rs` (`invoke_api_perm_set`) – neue Rechte an AD-Gruppen aus dem Bereich einer anderen Schule nicht zu;
die Schulträger-Administration ist nicht beschränkt, `www/` bleibt unverändert. Es kommen nur neue 403-Texte hinzu (kein bestehender
Text ändert sich, `api_parity.py` bleibt unberührt); Tests: `tests/m9_school_scope.rs`.

## Abnahme (M8)

PowerShell 7 ließ sich in der Bauumgebung nicht ausführen; der im Plan vorgesehene Parallelbetrieb (alte und neue Fassung,
gleiche Anfragen) steht deshalb noch aus. Statt dessen:

- `tools/api_parity.py --ps-src <PowerShell-Ordner>` – statischer Abgleich mit den Quellen der PowerShell-Fassung:
  Routentabelle (189 Routen: Reihenfolge, Methode, Muster, Zugriff, Handler), 188 Handler als gleichnamige Rust-Funktionen,
  eingebaute Standardwerte (Read-AppConfig), alle 565 Stop-Api-Aufrufe (Status, Texte, Codes), `www/` Byte für Byte,
  242 API-Pfade aus `www/app.js` (184 verschiedene) treffen eine Route. Ergebnis: keine Abweichung.
  `--emit` erzeugt daraus `tests/m8_expected.json` (Beispielpfade, Einstellungen mit Standardwerten, Aufrufe der Oberfläche).
- `tests/m8_contract.rs` – Vertragstest gegen den laufenden Rust-Server mit diesen Erwartungen: jede Route ohne Anmeldung
  (401 `auth` bzw. erreichbar) und mit falscher Methode (405), unbekannte Pfade (404), abgelaufene Sitzung auf Gast-Routen,
  Schulträger-Routen für Lehrkräfte (403 `forbidden`, vor der CSRF-Prüfung), ändernde Anfragen ohne Token (403 `csrf`),
  alle 77 GET-Routen als Schulträger ohne Serverfehler, Sicherheitsheader und Fehlerformat, statische Dateien,
  117 Einstellungen (Abschnitte, Texte, Grenzen, Optionen, Standardwerte). Mit `SAM_PS_SRC` läuft auch `api_parity.py`.
- `tools/api_compare.py` – der eigentliche Vergleich alt ↔ neu für einen Rechner mit PowerShell 7: richtet auf zwei frischen
  Installationen dasselbe Konto ein, führt `tools/api_compare_scenario.json` (55 Schritte plus „alle GET-Routen“: Schulen, Konten, Medien,
  Kategorien, Ausleihe/Rückgabe, Import/Export, Einstellungen, Fehlerfälle) und alle GET-Routen aus und vergleicht Status,
  Content-Type und JSON. Probelauf Rust ↔ Rust: 132 von 132 Antworten gleich (auch mit `--strict-order`).
- Bewusst geänderte Texte (siehe oben): `api_parity.py` prüft sie im Bereich `changes`, `tests/m8_contract.rs`
  (`m8_changed_texts_name_new_commands`) prüft sie am laufenden Server bzw. an der Kommandozeile (Einrichtungskonto
  abgelaufen, `--rescue-end`, `--rescue-minutes`; `Server.Prefix` über den Einstellungsvergleich). Der 409-Text bei
  unlesbaren Einstellungen ist nur statisch geprüft (`app_settings.value` ist `jsonb`, der Fall lässt sich kaum herstellen).
  `api_compare.py` gleicht sie über `expectedDifferences` an; geprüft mit einem Proxy, der in den Antworten eines
  Rust-Servers die alten Texte einsetzt: 132 von 132 gleich (3 angeglichen), mit `--no-expected-differences` 3 Unterschiede.
