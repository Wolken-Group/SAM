# 14. Datenbankschema

[← 13. Offene und unklare Punkte](13-offene-punkte.md) · [Technische Referenz](../Dokumentation.md) · [15. Objekte ohne Aufruf aus der Oberfläche →](15-objekte-ohne-aufruf.md)

`db/schema.sql` ist idempotent: Es legt eine neue Datenbank vollständig an und bringt jede ältere auf den neuesten Stand. Jeder Schritt trägt seine Nummer in `schema_version` ein und ändert Daten nur einmal. Neuinstallation und Aktualisierung ergeben dieselbe Struktur (geprüft: `pg_dump -s` einer frischen und einer schrittweise aktualisierten Datenbank sind gleich).

| Schema | Inhalt |
|---|---|
| 1 | Grundtabellen: Schulen, Benutzer, Medien, Ausleihen, Vormerkungen, Protokoll |
| 2 | Zeitschriften/CDs, Katalogdaten (SRU/Z39.50), Cover-Bilder, Kalender-Buchungen |
| 3 | Inventarnummern-Muster, Kategorien, Gruppen (Sets), Sammel-Ausleihen |
| 4 | Rechtesystem (Bibliotheksadmins, Rechte für Benutzer/Gruppen), Reservierung ganzer Gruppen |
| 5 | weitere Nummernkreise, E-Mail-Benachrichtigungen, Benutzerverwaltung, Statistik |
| 6 | Schulträger-Administratoren aus dem AD |
| 7 | Schadenmatrix, Zwischenspeicher für Katalogdaten (durch Schema 8 ersetzt) |
| 8 | Katalogdaten einmal speichern (`meta_records`), Exemplare verknüpfen |
| 9 | Geräte aus dem AD (Tabellen werden nicht mehr genutzt, siehe [15](15-objekte-ohne-aufruf.md)) |
| 10 | „ausleihbar“ und „reservierbar“ getrennt |
| 11 | Automatische Sicherung (`backup_settings`, `backup_runs`) |
| 12 | Frei definierbare Grundarten |
| 13 | Gerätetypen gehen in den Grundarten auf |
| 14 | Etiketten-Layouts |
| 15 | Metadaten-Manager |
| 16 | Erscheinungsbild je Schule, Schlagwörter als Liste |
| 17 | Altersstufen je Schule |
| 18 | Leihfrist je Grundart, Grundarten nur für den Schulträger |
| 19 | Einstellungen in der Datenbank (`app_settings`, `app_secrets`) |
| 20 | Stöbern ohne Anmeldung im Netz der Schule |
| 21 | Gruppen „Sichtbar“; AD-Abgleich der Geräte entfällt |
| 22 | Temporäres Einrichtungskonto |
| 23 | Lokale Benutzerkonten |
| 24 | Notfallzugang: Tabelle `rescue_access` (höchstens eine Zeile) |
| 25 | Fail-Over: Index `audit_ad_server` auf `audit_log` für die Ereignisse der Domänencontroller (keine Datenänderung) |
| 26 | Sicherung je Schule: `backup_settings` + `keep_days`, `tenant_keep_count`, `tenant_keep_days`, `tenant_with_full`; neue Tabelle `backup_tenant_settings`; `backup_runs` + `scope`, `tenant_id`, `operation`, `description`, `checksum`, Art `pre-restore` |

Das Programm verlangt mindestens Schema 26.

---

[← 13. Offene und unklare Punkte](13-offene-punkte.md) · [Technische Referenz](../Dokumentation.md) · [15. Objekte ohne Aufruf aus der Oberfläche →](15-objekte-ohne-aufruf.md)
