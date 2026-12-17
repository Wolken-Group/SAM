# 15. Objekte ohne Aufruf aus der Oberfläche

[← 14. Datenbankschema](14-datenbankschema.md) · [Technische Referenz](../Dokumentation.md)

Die folgenden Routen, Einstellungen und Datenbankobjekte werden von der Oberfläche oder vom Programm nicht aufgerufen, sind aber bewusst vorhanden.

| Objekt | Grund |
|---|---|
| Route `GET /api/catalog` | von der Oberfläche nicht aufgerufen (sie nutzt *Stöbern* und `GET /api/catalog/{inv}`), aber eine vollständige, berechtigungsgeprüfte Katalogabfrage für Skripte |
| Route `DELETE /api/items/{inv}` | die Oberfläche löscht über `POST /api/items/delete` (mehrere), die Einzelroute bleibt als Schnittstelle |
| Route `GET /api/rescue` | von der Oberfläche nicht aufgerufen (die Leiste nutzt `/api/me`), aber Zustand und Ereignisse des Notfallzugangs für Überwachung/Skripte |
| `Auth.Ad.Host` | in der Oberfläche ausgeblendet, aber gültig (Einzelwert; die Liste `Auth.Ad.Servers` hat Vorrang) |
| Tabellen `device_prefixes`, `device_sync_state`, Spalten `items.ad_name`, `ad_dn`, `ad_data`, `ad_last_sync`, `ad_missing_since`, `ad_auto_retired`, `tenants.loan_days_book/_tablet/_equipment` | Das Programm verwendet sie nicht (leer bzw. ungenutzt). Schritte von `schema.sql` (Schema 9, 13, 18, 21) setzen sie voraus; sie bleiben deshalb im Schema. |
| `perm_grants.granted_at`, `schema_version.applied_at` | nur zur Nachvollziehbarkeit (im Programm nicht gelesen) |
| SQL-Funktionen `bib_isbn13_ok`, `bib_isbn10_ok`, `bib_isbn10_to_13`, `bib_ean13_ok`, `bib_issn_norm`, `bib_subject_keys` | werden nicht aus dem Programm, aber von berechneten Spalten und Indizes in `schema.sql` verwendet |

---

[← 14. Datenbankschema](14-datenbankschema.md) · [Technische Referenz](../Dokumentation.md)
