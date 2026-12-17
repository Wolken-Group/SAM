# 4. sam (Serverprogramm und Kommandozeile)

[← 3. Windows-Testinstallation](03-windows-testinstallation.md) · [Technische Referenz](../Dokumentation.md) · [5. Umgebungsvariablen BIBLIOTHEK_* →](05-umgebungsvariablen.md)

Ein einzelnes Programm ohne Laufzeitumgebung. Ohne Schalter (oder mit `serve`) startet es den Server. Unter Linux startet die systemd-Unit es so:

```
/opt/sam/bin/sam
```

Den Programmordner (mit `www/`, `db/`) findet es über `SAM_ROOT`, sonst neben bzw. über der Programmdatei (`/opt/sam/bin/sam` → `/opt/sam`), sonst im aktuellen Verzeichnis. `sam --version` zeigt die Version, `sam --help` alle Schalter.

| Schalter | Typ | Wirkung |
|---|---|---|
| `--ignore-db-settings` | switch | Startet nur mit den Standardwerten (und `Database.*` aus den Umgebungsvariablen) und ignoriert `app_settings`. Das hilft, wenn gespeicherte Einstellungen den Start verhindern. Die Werte in der Datenbank bleiben unverändert. |
| `--self-test` | switch | Prüft Konfiguration, Datenbank (Schema-Version, Anzahl Mandanten, lokale Konten), AD (nur wenn ein Domänencontroller eingetragen ist: Bind des Dienstkontos und Basis-DN über das Fail-Over, danach **jeder Domänencontroller einzeln**; ein ausgefallener Ausweichserver ist nur eine Warnung) und `pg_dump`. **Exit-Code 0** bedeutet OK, **1** einen Fehler. |
| `--new-setup-account` | switch | Nur auf einer frischen Datenbank: legt das Einrichtungskonto `einrichtung` an und gibt `SAM_SETUP_USER=…`, `SAM_SETUP_PASSWORD=…` und `SAM_SETUP_EXPIRES=…` auf der Standardausgabe aus (nicht im Protokoll). **Exit-Code 0** bedeutet angelegt, **3** keine Neuinstallation (nichts geändert), **1** einen Fehler. |
| `--renew-setup-account` | switch | Vergibt für ein noch **offenes** Einrichtungskonto ein neues Einmalkennwort und eine neue Frist von 7 Tagen und beendet seine Sitzungen. Die Exit-Codes sind dieselben. |
| `--rescue-mode` | switch | Schaltet den **Notfallzugang** ein (siehe [7.5](07-anmeldung-und-rollen.md#75-notfallzugang-notfall-rescue-modus)) und gibt `SAM_RESCUE_USER=notfall`, `SAM_RESCUE_CODE=…`, `SAM_RESCUE_EXPIRES=…` und `SAM_RESCUE_ALLOW=…` auf der Standardausgabe aus. Erneuter Aufruf: neuer Code, neue Frist, alte Notfall-Sitzungen enden. Der laufende Dienst braucht keinen Neustart. **Exit-Code 0** = eingeschaltet, **1** = Fehler. |
| `--rescue-minutes` | int | Dauer in Minuten, Standard **60**, erlaubt 5 bis 1440 |
| `--rescue-allow-from` | string, mehrfach oder mit Komma | Erlaubte Netze: `privat` (Standard: 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, fc00::/7 und Loopback), `lokal` (nur Loopback, z. B. per SSH-Tunnel) oder Adressen/Netze. IPv4 mindestens /8, IPv6 mindestens /7, höchstens 20 Einträge. |
| `--rescue-reason` | string | Anlass (höchstens 500 Zeichen), erscheint in der roten Leiste und im Protokoll |
| `--rescue-end` | switch | Beendet den Notfallzugang sofort. **Exit-Code 0** = beendet, **3** = war nicht eingeschaltet |
| `--rescue-status` | switch | Zeigt den Zustand. **Exit-Code 0** = eingeschaltet, **3** = aus |
| `restore …` | Unterbefehl | Sicherung zurückspielen (siehe [11.3](11-sicherung.md#113-sam-restore)) |

**Aufruf unter Linux** (als Dienstbenutzer, mit dessen Umgebung): `install.sh` legt dafür `sam-admin` an, z. B.

```bash
sudo sam-admin --renew-setup-account
```

Das entspricht

```bash
sudo systemd-run --quiet --wait --pipe --collect -p User=sam \
  -p EnvironmentFile=/etc/sam/sam.env -p Environment=HOME=/var/lib/sam \
  -p Environment=SAM_ROOT=/opt/sam -p WorkingDirectory=/opt/sam \
  /opt/sam/bin/sam --renew-setup-account
```

## 4.1 Startablauf

1. Kommandozeile auswerten, Programmordner bestimmen.
2. Stammkonfiguration aus Standardwerten und den Umgebungsvariablen `BIBLIOTHEK_DB_*` bilden.
3. Bei `--new-setup-account` oder `--renew-setup-account`: ausführen und beenden.
4. Prüfen, ob das Einrichtungskonto offen ist. Ist es abgelaufen, erscheint eine Warnung mit Hinweis auf `--renew-setup-account`.
5. Einstellungen aus der Datenbank laden, außer bei `--ignore-db-settings`. Sind sie ungültig, gilt die Stammkonfiguration und ein Fehler wird protokolliert.
6. Gesamtprüfung `test_bib_config`:
   - Ist ein AD-Host eingetragen, sind `Auth.Ad.BaseDn` und `Auth.Ad.BindUser` Pflicht. Ausnahme: Solange das Einrichtungskonto offen ist, gibt es nur eine Warnung.
   - Ohne AD-Host erscheint nur der Hinweis „nur lokale Konten“.
7. Mit AD: die Reihenfolge der Domänencontroller ins Protokoll schreiben (die LDAP-Anbindung ist im Programm enthalten).
8. Bei `--self-test`: Prüfungen ausführen und beenden.
9. Statische Dateien aus `www/` laden. Eine Änderung an `app.js` oder `meta-manager.js` wirkt deshalb erst nach einem Neustart.
10. Schema prüfen: **mindestens 26**, sonst Abbruch mit Hinweis auf `db/schema.sql`.
10a. Notfallzugang: ein abgelaufener wird beendet, ein eingeschalteter als WARN gemeldet (`stop_expired_rescue`, `test_rescue_active`).
11. Die Adressen aus `Server.Prefix` öffnen (der Server bindet die Ports selbst; unter Windows ist keine URL-Reservierung nötig). Gelingt das mit den Adressen aus der Datenbank nicht, versucht der Server die Adressen der Stammkonfiguration.
12. Anfragen bearbeiten: höchstens `Server.Workers` gleichzeitig, weitere warten. Ein Fehler in einer Anfrage beendet nur diese Anfrage (Antwort 500), nicht den Server.

## 4.2 Hintergrundläufe der Hauptschleife

| Lauf | Häufigkeit | Bedingung |
|---|---|---|
| Abgelaufene Sitzungen entfernen; Notfallzugang nach Ablauf der Frist beenden (`stop_expired_rescue`) | alle 60 s | – |
| Wartung (`invoke_housekeeping`) | alle 6 h | – |
| Mail-Versand (eigene Aufgabe, wird bei Ausfall neu gestartet) | Prüfung alle 30 s | `Mail.Mode` ≠ `Off` |
| Zeitplan der automatischen Sicherung (`invoke_backup_scheduler_tick`) | alle 30 s | Sicherung eingeschaltet (Seite *Sicherung*) |
| Zeitplan der Sicherungen je Schule (`invoke_tenant_backup_scheduler_tick`) | alle 30 s | Zeitplan der Schule eingeschaltet (Seite *Sicherung der Schule*) |
| Metadaten-Abgleich (nächtlich ab `Library.Metadata.Sync.RunHour`) | Prüfung alle 60 s | `Library.Metadata.Sync.Enabled` |
| Updates: neue Versionen suchen (alle `Update.CheckIntervalHours`), automatisch installieren (ab `Update.InstallTime`) | Prüfung alle 60 s | `Update.AutoCheck` bzw. `Update.AutoInstall`; mit dem voreingestellten (privaten) Repository nur, wenn ein Zugriffsschlüssel hinterlegt ist |
| AD-Abgleich der Konten | alle `Auth.Ad.SyncIntervalMinutes` | **nur mit AD** (`Auth.Ad.Host` gesetzt) |

Die Wartung erledigt Folgendes:
- Zurückgegebene Ausleihen werden nach `Library.AnonymizeReturnedLoansAfterDays` anonymisiert.
- Das Protokoll wird nach `Library.AuditRetentionDays` gelöscht.
- Geschlossene Vormerkungen werden nach 90 Tagen gelöscht.
- Vergangene Kalenderbuchungen werden nach `Library.Booking.KeepDays` gelöscht, stornierte nach 30 Tagen.
- Die Mail-Warteschlange wird nach `Mail.KeepDays` geleert.
- Der Zwischenspeicher der Katalogdaten wird aufgeräumt.
- Bilder, die nicht mehr verwendet werden, werden nach einem Tag gelöscht.

---

[← 3. Windows-Testinstallation](03-windows-testinstallation.md) · [Technische Referenz](../Dokumentation.md) · [5. Umgebungsvariablen BIBLIOTHEK_* →](05-umgebungsvariablen.md)
