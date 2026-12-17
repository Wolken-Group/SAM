# 10. Schnittstelle: Routen (src/http/routes.rs)

[← 9. Menüs und Funktionen der Oberfläche](09-menues-und-funktionen.md) · [Technische Referenz](../Dokumentation.md) · [11. Sicherung und Wiederherstellung →](11-sicherung.md)

Alle Routen liefern JSON. Platzhalter:

| Platzhalter | Format |
|---|---|
| `{inv}` | Inventarnummer, `[A-Za-z0-9][A-Za-z0-9._-]{0,39}` |
| `{gruppe}` | `GR-` mit 4–12 Ziffern oder eine Zahl |
| `{id}` | Zahl |
| `{sam}` | Anmeldename |
| `{key}` | Schlüssel einer Grundart |

**Antworten und Fehler:**
- Fehler kommen als JSON mit HTTP-Status: 400 Eingabe, 401 nicht angemeldet, 403 kein Recht, 404, 405, 409 Konflikt, 503 AD nicht erreichbar.
- Eine unbekannte Methode auf einem bekannten Pfad liefert 405.
- Gast-Routen sind nur mit GET erlaubt.

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/branding` | none | `invoke_api_branding` |
| GET | `/api/guest` | none | `invoke_api_guest` |
| POST | `/api/login` | none | `invoke_api_login` |
| POST | `/api/logout` | user | `invoke_api_logout` |
| GET | `/api/me` | user | `invoke_api_me` |
| GET | `/api/kinds` | user | `invoke_api_kinds` |

**Temporäres Einrichtungskonto (`src/auth/setup.rs`): Kennwortwechsel (nur das Konto selbst), Zustand und Abschließen (Schulträger-Administration)**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| POST | `/api/setup/password` | admin | `invoke_api_setup_password` |
| GET | `/api/setup` | admin | `invoke_api_setup_status` |
| POST | `/api/setup/close` | admin | `invoke_api_setup_close` |
| GET | `/api/rescue/hint` | none | `invoke_api_rescue_hint` |
| GET | `/api/ad/status` | none | `invoke_api_ad_public_status` (nur `ok`/`unreachable`/`notConfigured`, ohne Sitzung und Datenbank, siehe [12.3](12-betrieb.md#123-active-directory)) |
| GET | `/api/rescue` | admin | `invoke_api_rescue_status` |
| POST | `/api/rescue/end` | admin | `invoke_api_rescue_end` |
| POST | `/api/session/tenant` | admin | `invoke_api_set_tenant` |

**Lokale Konten (`src/auth/local_accounts.rs`): eigenes Kennwort ändern (nur lokale Konten); Verwaltung nur Schulträger-Administration**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| POST | `/api/my/password` | user | `invoke_api_my_password` |
| GET | `/api/admin/accounts` | admin | `invoke_api_local_accounts` |
| POST | `/api/admin/accounts` | admin | `invoke_api_local_account_create` |
| PUT | `/api/admin/accounts/{sam}` | admin | `invoke_api_local_account_update` |
| DELETE | `/api/admin/accounts/{sam}` | admin | `invoke_api_local_account_delete` |
| POST | `/api/admin/accounts/{sam}/password` | admin | `invoke_api_local_account_password` |

**Öffentlicher Bereich (Anmeldung erforderlich)**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/catalog` | user | `invoke_api_catalog` |
| GET | `/api/catalog/{inv}` | guest | `invoke_api_catalog_item` |
| GET | `/api/my/loans` | user | `invoke_api_my_loans` |
| POST | `/api/my/loans/{id}/renew` | user | `invoke_api_my_renew` |
| POST | `/api/reservations` | user | `invoke_api_reservation_create` |
| DELETE | `/api/reservations/{id}` | user | `invoke_api_reservation_cancel` |

**Bestand**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/dashboard` | staff | `invoke_api_dashboard` |
| GET | `/api/items` | perm:items.view | `invoke_api_items` |
| POST | `/api/items` | perm:items.edit | `invoke_api_item_create` |
| GET | `/api/items/export` | perm:items.view | `invoke_api_items_export` |
| POST | `/api/items/import` | perm:items.edit | `invoke_api_items_import` |
| PUT | `/api/items/{inv}` | perm:items.edit | `invoke_api_item_update` |
| DELETE | `/api/items/{inv}` | perm:items.edit | `invoke_api_item_delete` |
| GET | `/api/items/{inv}/history` | perm:loans.manage | `invoke_api_item_history` |
| POST | `/api/items/{inv}/transfer` | admin | `invoke_api_item_transfer` |
| GET | `/api/lookup/{inv}` | perm:items.view | `invoke_api_lookup` |

**Ausleihe und Rückgabe**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/users/search` | perm:loans.manage | `invoke_api_users_search` |
| GET | `/api/loans` | perm:loans.manage | `invoke_api_loans` |
| POST | `/api/loans` | perm:loans.manage | `invoke_api_loan_create` |
| POST | `/api/loans/return` | perm:loans.manage | `invoke_api_loan_return` |
| POST | `/api/loans/{id}/renew` | perm:loans.manage | `invoke_api_loan_renew` |
| POST | `/api/loans/{id}/due` | perm:loans.manage | `invoke_api_loan_set_due` |
| POST | `/api/loans/return-many` | perm:loans.manage | `invoke_api_loans_return_many` |
| POST | `/api/loans/renew-many` | perm:loans.manage | `invoke_api_loans_renew_many` |
| GET | `/api/loans/batch/{batch}` | perm:loans.manage | `invoke_api_loan_batch` |
| GET | `/api/reservations` | perm:loans.manage | `invoke_api_reservations` |

**Inventarnummern-Muster, Kategorien, Gruppen**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/inventory/patterns` | perm:items.view | `invoke_api_inv_patterns` |
| GET | `/api/inventory/preview` | perm:items.edit | `invoke_api_inv_preview` |
| GET | `/api/inventory/series` | perm:items.edit | `invoke_api_inv_series` |
| GET | `/api/categories` | perm:items.view | `invoke_api_categories` |
| POST | `/api/categories` | perm:categories.manage | `invoke_api_category_create` |
| PUT | `/api/categories/{id}` | perm:categories.manage | `invoke_api_category_update` |
| DELETE | `/api/categories/{id}` | perm:categories.manage | `invoke_api_category_delete` |
| POST | `/api/items/category` | perm:items.edit | `invoke_api_items_category` |
| POST | `/api/items/flags` | perm:items.edit | `invoke_api_items_flags` |
| POST | `/api/items/delete` | perm:items.edit | `invoke_api_items_delete` |
| GET | `/api/groups` | perm:items.view | `invoke_api_groups` |
| POST | `/api/groups` | perm:groups.manage | `invoke_api_group_create` |
| GET | `/api/groups/{gruppe}` | perm:items.view | `invoke_api_group_get` |
| PUT | `/api/groups/{gruppe}` | perm:groups.manage | `invoke_api_group_update` |
| DELETE | `/api/groups/{gruppe}` | perm:groups.manage | `invoke_api_group_delete` |
| POST | `/api/groups/{gruppe}/members` | perm:groups.manage | `invoke_api_group_members_add` |
| POST | `/api/groups/{gruppe}/members/remove` | perm:groups.manage | `invoke_api_group_members_remove` |
| POST | `/api/groups/{gruppe}/lend` | perm:loans.manage | `invoke_api_group_lend` |

**Katalogdaten (SRU/Z39.50), Bilder, Cover**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/meta/sources` | perm:items.edit | `invoke_api_meta_sources` |
| POST | `/api/meta/search` | perm:items.edit | `invoke_api_meta_search` |
| POST | `/api/meta/cover` | perm:items.edit | `invoke_api_meta_cover` |
| POST | `/api/meta/image-candidates` | perm:items.edit | `invoke_api_image_candidates` |
| GET | `/api/meta/image-candidates/{token}/thumb` | perm:items.edit | `invoke_api_image_candidate_thumb` |
| POST | `/api/meta/image-pick` | perm:items.edit | `invoke_api_image_pick` |
| POST | `/api/images` | perm:items.edit | `invoke_api_image_upload` |
| GET | `/api/images/todo` | admin | `invoke_api_image_normalize_list` |
| POST | `/api/images/{id}/normalize` | admin | `invoke_api_image_normalize` |
| GET | `/api/images/{id}` | guest | `invoke_api_image_get` |

**Änderungsvorschläge zu gemeinsamen Katalogdaten (Bestätigung durch Bibliotheksadmins anderer Schulen)**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/meta/changes` | staff | `invoke_api_meta_changes` |
| GET | `/api/meta/changes/count` | staff | `invoke_api_meta_changes_count` |
| POST | `/api/meta/changes/{id}/approve` | libadmin | `invoke_api_meta_change_approve` |
| POST | `/api/meta/changes/{id}/reject` | libadmin | `invoke_api_meta_change_reject` |
| POST | `/api/meta/changes/{id}/withdraw` | perm:items.edit | `invoke_api_meta_change_withdraw` |

**Metadaten-Manager: automatischer Abgleich der Katalogdaten mit externen Quellen**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/meta/sync/status` | libadmin | `invoke_api_meta_sync_status` |
| GET | `/api/meta/sync` | libadmin | `invoke_api_meta_sync_list` |
| POST | `/api/meta/sync/run` | libadmin | `invoke_api_meta_sync_run` |
| POST | `/api/meta/sync/check` | libadmin | `invoke_api_meta_sync_check` |
| POST | `/api/meta/sync/dismiss` | libadmin | `invoke_api_meta_sync_dismiss` |
| POST | `/api/meta/sync/propose` | libadmin | `invoke_api_meta_sync_propose` |

**Schulträger-Administration (Rolle `admin`) im Metadaten-Manager: Änderung ohne Zustimmung der Schulen.**
- `POST /api/meta/sync/propose` erzeugt für die Rolle `admin` **keinen Vorschlag**, sondern ändert den gemeinsamen Katalogsatz sofort (`update_record_fields`) und entfernt die übernommenen Felder aus dem Abgleichsergebnis. Antwort: `{ ok, proposalId: null, applied: true, direct: true, fields }`. Ein offener Vorschlag aus dem Abgleich zu diesem Titel wird als `superseded` abgeschlossen (die nicht übernommenen Felder bleiben im Ergebnis). Bibliotheksadmins reichen weiter einen Vorschlag ein (höchstens einer je Titel, 409 sonst).
- `POST /api/meta/covers/set` ersetzt für die Rolle `admin` ein vorhandenes Titelbild sofort (Antwort `{ ok, mode: "replaced", applied: true, direct: true }`); Bibliotheksadmins stellen einen Vorschlag (`mode: "proposed"`).
- `POST /api/meta/changes/{id}/approve` mit `{ "direct": true }` übernimmt einen offenen Vorschlag aus dem Abgleich sofort für alle Schulen (nur Rolle `admin`, sonst 403; Entscheidungsvermerk „Vom Schulträger ohne Zustimmung der Schulen übernommen.“ bzw. die eigene Anmerkung). Die Rolle `admin` sieht offene Vorschläge aus dem Abgleich immer zur Entscheidung (`canDecide`) und darf sie auch dann ablehnen, wenn `Sync.AdminVotesForSchools` aus ist. Ohne `direct` gilt weiter die Stimme je Schule.
- Alle drei Wege schreiben das Änderungsprotokoll (`meta.update` mit `direct: true` bzw. `meta.approve` mit `direct: true`). Tests: `tests/m10_meta_direct.rs`.

**Metadaten-Manager: Titel von Hand bearbeiten (`src/meta/manager.rs`, Vergleich in `src/meta/compare.rs`)**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/meta/records` | libadmin | `invoke_api_meta_records_list` |
| GET | `/api/meta/records/{id}` | libadmin | `invoke_api_meta_record_get` |
| POST | `/api/meta/records/{id}/suggest` | libadmin | `invoke_api_meta_record_suggest` |
| PUT | `/api/meta/records/{id}` | libadmin | `invoke_api_meta_record_save` |

- **`GET /api/meta/records`** (`view` = `all` \| `nosummary` \| `nocover` \| `noident` \| `proposed`, `kind`, `q`, `page` ab 0; Rolle `admin` zusätzlich `tenant=all`): gemeinsame Katalogsätze (`tenant_id IS NULL`) von Buch, Zeitschrift und CD mit Exemplaren im Geltungsbereich. Antwort `{ view, page, pageSize, total, records[{ id, itemType, title, creator, isbn, issn, ean, publisher, pubYear, coverId, version, updatedAt, hasSummary, proposalId, copies, schools }], kinds, counts{ all, noSummary, noCover, noIdent, proposed } }`.
- **`GET /api/meta/records/{id}`**: `{ record, limits, usage{ copies, ownCopies, schools }, proposal \| null{ id, by, at, fields }, direct, metaEnabled, sources[{ id, label, protocol }], imagesEnabled, query{ mode, query, author } }`. `limits` sind die Feldlängen der Datenbank; `direct` ist `true` für die Rolle `admin`; `imagesEnabled` sagt, ob die Maske *Bild suchen …* anbietet (`Library.Metadata.Images.Enabled`); `query` ist die Vorbelegung der Quellenabfrage (Kennung des Titels, sonst Titel).
- **`POST …/suggest`** `{ source, mode?, query?, author? }` (`mode` = `auto` \| `isbn` \| `issn` \| `ean` \| `title` \| `any`): fragt **eine** Quelle ab (die Oberfläche ruft sie parallel auf, damit jede Quelle ihren eigenen Zustand hat) und gibt höchstens 8 Treffer zurück: `{ source, label, mode, query, author, defaulted, total, hits[{ source, match: "identifier" \| "text", title, creator, isbn, issn, ean, pubYear, itemType, states{ feld: same \| fill \| diff }, values{ feld: Wert }, fill, diff }] }`. Reihenfolge: Kennung stimmt, gleicher Titel, enthaltener Titel, übrige. Die Abfrage zählt zum Abrufgrenzwert (`assert_meta_rate`). `states` und `values` kommen aus `compare::field_state` (dieselbe Regel wie beim Abgleich).
- **`PUT …/{id}`** `{ version, fields{ title, creator, publisher, pubYear, edition, series, pages, language, subjects, description, coverId }, sources[] }`: nur die genannten Felder; ein leerer Text leert das Feld; ISBN, ISSN und EAN werden mit 400 abgelehnt. `coverId` ist die Nummer eines gespeicherten Bildes (aus `POST /api/images`, also aus der Bildersuche der Maske oder hochgeladen) und setzt oder ersetzt das Titelbild; es kann allein oder mit Angaben zusammen stehen; entfernen lässt sich ein Titelbild hier nicht (`null`, `0` oder ein unbekanntes Bild → 400). Für das Titelbild gelten die Regeln von `POST /api/meta/covers/set`: Hat der Satz noch keines, setzt es auch ein Bibliotheksadmin sofort (Protokoll `meta.cover.set` mit `via: manual`, Antwort mit `coverSet: true`; auch neben einem offenen Vorschlag) und nur die übrigen Angaben gehen als Vorschlag weiter (auf der neuen Version des Satzes; ohne weitere Angaben `{ ok, applied: true, direct: false, coverSet: true, fields, record }`). Ein vorhandenes Titelbild zu ersetzen steht mit den Angaben im selben Vorschlag (die Oberfläche nennt dann die Quelle `Bildersuche`). `version` ist die Version des Satzes, auf der die Eingabe beruht (409, Code `meta_changed`, wenn sie sich inzwischen geändert hat). Keine Änderung → `{ ok, unchanged: true, record }`. Rolle `admin`: sofort (`apply_changes_as_admin_with`, `via: manual`, Quellen im Protokoll) → `{ ok, applied: true, direct: true, fields, record }`; ein offener Vorschlag wird `superseded`. Bibliotheksadmin: ein Vorschlag (`origin = 'sync'`, `sources` = `["Manuell", …Quellen]`, Protokoll `metaedit.propose`, die eigene Schule stimmt mit dem Einreichen zu) → `{ ok, applied, direct: false, proposalId, fields, record }`; `applied: true`, wenn keine andere Schule Exemplare hat. 409, wenn zu dem Titel schon ein Vorschlag offen ist, wenn der Titel länger als 300 Zeichen würde oder wenn bei einer Zeitschrift mit nur ISSN der Titelwechsel einen anderen Satz träfe (`ident` enthält dann den Titel). Test: `tests/m14_meta_records.rs`.

**Metadaten-Manager: Titelbilder (Cover-/Bildersuche für gemeinsame Katalogsätze; die Suche selbst nutzt /api/meta/image-candidates)**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/meta/covers/status` | libadmin | `invoke_api_meta_cover_status` |
| GET | `/api/meta/covers` | libadmin | `invoke_api_meta_cover_list` |
| POST | `/api/meta/covers/set` | libadmin | `invoke_api_meta_cover_set` |
| GET | `/api/covers/job` | perm:items.edit | `invoke_api_cover_job_status` |
| POST | `/api/covers/job` | perm:items.edit | `invoke_api_cover_job_start` |

**`POST /api/covers/job`:** Ohne Eingabe sucht der Lauf Titelbilder für Titel ohne Bild. Mit `{ "refresh": true }` (nur Rolle `admin`, sonst 403) ruft er stattdessen die vorhandenen Titelbilder erneut ab (`cover_refresh_inner`): berücksichtigt werden Katalogsätze von Büchern und CDs mit ISBN/EAN und aktivem Exemplar im Geltungsbereich, deren Bild von einem Cover-Dienst stammt (`images.created_by` = `cover-job`/`cover-refresh` oder `source` = `normalized`, `source` ein Cover-Dienst) und die keinen offenen Änderungsvorschlag haben; Titel, die in den letzten 30 Tagen (bzw. nach dem 2026-12-10) abgefragt wurden, entfallen. Ein neues Bild ersetzt das alte nur, wenn es mindestens 300 Pixel breit ist (`REFRESH_MIN_WIDTH`); es wird als `cover-refresh` gespeichert, der Katalogsatz bekommt eine neue Version (`updated_by` = `cover-refresh`). Alte Bilder ohne Verweis löscht die tägliche Aufräumarbeit. `POST /api/images/{id}/normalize` behält seitdem `source` und `created_by` des umgerechneten Bildes (früher `normalized`). Antwort von `GET /api/covers/job` unverändert (`found` = ersetzte Cover). Test: `tests/m11_cover_refresh.rs`.

**Virtuelle Bibliothek (Stöbern)**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/browse` | guest | `invoke_api_browse` |
| GET | `/api/browse/search` | guest | `invoke_api_browse_search` |
| GET | `/api/browse/suggest` | guest | `invoke_api_browse_suggest` |
| GET | `/api/browse/similar/{inv}` | guest | `invoke_api_browse_similar` |

**Kalender / Reservierungen (Geräte, Medien und ganze Sets)**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/bookings/items` | perm:bookings.create | `invoke_api_booking_items` |
| GET | `/api/bookings/set-check` | perm:bookings.create | `invoke_api_booking_set_check` |
| GET | `/api/bookings/mine` | user | `invoke_api_bookings_mine` |
| GET | `/api/bookings` | perm:bookings.create | `invoke_api_bookings` |
| POST | `/api/bookings` | perm:bookings.create | `invoke_api_booking_create` |
| DELETE | `/api/bookings/{id}` | user | `invoke_api_booking_cancel` |

**Schadenmatrix: Schadenarten je Grundart (Bibliotheksadmin der Schule) und Schäden am Exemplar**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/damage-types` | perm:items.view | `invoke_api_damage_types` |
| POST | `/api/damage-types` | libadmin | `invoke_api_damage_type_create` |
| POST | `/api/damage-types/defaults` | libadmin | `invoke_api_damage_type_defaults` |
| PUT | `/api/damage-types/{id}` | libadmin | `invoke_api_damage_type_update` |
| DELETE | `/api/damage-types/{id}` | libadmin | `invoke_api_damage_type_delete` |
| GET | `/api/items/{inv}/damages` | perm:items.view | `invoke_api_item_damages` |
| PUT | `/api/items/{inv}/damages` | perm:items.edit | `invoke_api_item_damages_set` |

**Rechte und Benutzergruppen einer Schule (Bibliotheksadmin der Schule oder Schulträger)**

*Schulbereiche im Verzeichnis (`ForeignSchools` in `src/ad/dirbrowse.rs`).* Das Kürzel (ID) einer Schule ist ihre Schulnummer, jede Schule hat eine OU, die wie die Schulnummer heißt. Für Bibliotheksadmins gehört ein DN zu einer **anderen** Schule, wenn er unter deren `tenants.ad_user_ou` liegt oder eine OU (`OU=<Kürzel>`, RDN für RDN, ohne Groß-/Kleinschreibung) enthält, die so heißt wie das Kürzel einer anderen Schule. Wirkung: `GET /api/perms/directory` lässt solche Wurzeln (`Auth.Ad.BrowseRoots`) weg, beantwortet `dn` in so einem Bereich mit 403 („… gehört zu einer anderen Schule und ist nicht freigegeben.“) und verwirft Treffer daraus schon beim LDAP-Abruf (`invoke_bib_ldap_search_where`; sie zählen nicht zur Obergrenze von 300); `PUT /api/perms/subject` lehnt **neue** Rechte an eine AD-Gruppe (`adgroup`) aus so einem Bereich mit 403 `forbidden` ab (nach der Prüfung des DN-Formats, vor jeder Änderung; vorhandene Rechte entziehen darf der Bibliotheksadmin weiter). Die Schulträger-Administration (`/api/admin/directory`, Rolle `admin`) ist nicht beschränkt. Tests: `tests/m9_school_scope.rs`, dazu Unit-Tests in `src/ad/dirbrowse.rs`.

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/perms/catalog` | libadmin | `invoke_api_perm_catalog` |
| GET | `/api/perms/overview` | libadmin | `invoke_api_perm_overview` |
| PUT | `/api/perms/subject` | libadmin | `invoke_api_perm_set` |
| GET | `/api/perms/users` | libadmin | `invoke_api_perm_users` |
| GET | `/api/perms/directory` | libadmin | `invoke_api_directory_browse` |
| GET | `/api/perms/effective` | libadmin | `invoke_api_perm_effective` |
| GET | `/api/perms/groups` | libadmin | `invoke_api_perm_groups` |
| POST | `/api/perms/groups` | libadmin | `invoke_api_perm_group_create` |
| GET | `/api/perms/groups/{id}` | libadmin | `invoke_api_perm_group_get` |
| PUT | `/api/perms/groups/{id}` | libadmin | `invoke_api_perm_group_update` |
| DELETE | `/api/perms/groups/{id}` | libadmin | `invoke_api_perm_group_delete` |
| POST | `/api/perms/groups/{id}/members` | libadmin | `invoke_api_perm_group_members_add` |
| POST | `/api/perms/groups/{id}/members/remove` | libadmin | `invoke_api_perm_group_members_remove` |

**Mail-Benachrichtigungen einer Schule (Bibliotheksadmin der Schule oder Schulträger)**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|

**Stöbern ohne Anmeldung im Schulnetz: ein-/ausschalten (Bibliotheksadmin der Schule oder Schulträger)**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/school/guest` | libadmin | `invoke_api_school_guest` |
| PUT | `/api/school/guest` | libadmin | `invoke_api_school_guest_save` |
| GET | `/api/mail/settings` | libadmin | `invoke_api_mail_settings` |
| PUT | `/api/mail/settings` | libadmin | `invoke_api_mail_settings_save` |
| POST | `/api/mail/test` | libadmin | `invoke_api_mail_test` |
| GET | `/api/mail/outbox` | libadmin | `invoke_api_mail_outbox` |
| POST | `/api/mail/outbox/{id}/{action}` | libadmin | `invoke_api_mail_outbox_action` |

**Benutzerverwaltung einer Schule (Mail-Adressen zuordnen, nicht mehr vorhandene Konten entfernen)**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/users` | libadmin | `invoke_api_users` |
| POST | `/api/users/mail-import` | libadmin | `invoke_api_users_mail_import` |
| GET | `/api/users/{sam}/loans` | libadmin | `invoke_api_user_loans` |
| PUT | `/api/users/{sam}` | libadmin | `invoke_api_user_update` |
| DELETE | `/api/users/{sam}` | libadmin | `invoke_api_user_delete` |

**Statistik und Berichte**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/reports/overview` | perm:reports.view | `invoke_api_report_overview` |
| GET | `/api/reports/export` | perm:reports.view | `invoke_api_report_export` |

**Schulträger-Administration**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/admin/tenants` | admin | `invoke_api_tenants` |
| POST | `/api/admin/tenants` | admin | `invoke_api_tenant_create` |
| PUT | `/api/admin/tenants/{id}` | admin | `invoke_api_tenant_update` |
| POST | `/api/admin/tenants/{id}/logo` | admin | `invoke_api_tenant_logo_set` |
| DELETE | `/api/admin/tenants/{id}/logo` | admin | `invoke_api_tenant_logo_delete` |
| GET | `/api/tenants/{id}/logo` | guest | `invoke_api_tenant_logo` |
| PUT | `/api/admin/inventory-patterns` | admin | `invoke_api_inv_patterns_save` |
| POST | `/api/admin/inventory-series` | admin | `invoke_api_inv_series_create` |
| PUT | `/api/admin/inventory-series/{id}` | admin | `invoke_api_inv_series_update` |
| DELETE | `/api/admin/inventory-series/{id}` | admin | `invoke_api_inv_series_delete` |
| GET | `/api/admin/stats` | admin | `invoke_api_admin_stats` |
| GET | `/api/admin/admins` | admin | `invoke_api_admin_list` |
| GET | `/api/admin/admins/search` | admin | `invoke_api_admin_search` |
| GET | `/api/admin/directory` | admin | `invoke_api_directory_browse` |
| POST | `/api/admin/admins` | admin | `invoke_api_admin_add` |
| DELETE | `/api/admin/admins/{id}` | admin | `invoke_api_admin_remove` |
| GET | `/api/admin/meta-cache` | admin | `invoke_api_meta_cache_status` |
| DELETE | `/api/admin/meta-cache` | admin | `invoke_api_meta_cache_clear` |
| GET | `/api/admin/audit` | admin | `invoke_api_audit` |
| GET | `/api/admin/sync` | admin | `invoke_api_sync_status` |
| POST | `/api/admin/sync` | admin | `invoke_api_sync_start` |
| GET | `/api/admin/ad/servers` | admin | `invoke_api_ad_servers` |
| POST | `/api/admin/ad/servers/test` | admin | `invoke_api_ad_server_test` |
| POST | `/api/admin/ad/servers/reset` | admin | `invoke_api_ad_server_reset` |
| GET | `/api/ad/health` | libadmin | `invoke_api_ad_health` (verlängert die Sitzung nicht) |
| POST | `/api/admin/ad/health/check` | admin | `invoke_api_ad_health_check` |

**Grundarten: nur Schulträger; lesen dürfen alle Angemeldeten (GET /api/kinds)**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| POST | `/api/admin/kinds` | admin | `invoke_api_kind_create` |
| POST | `/api/admin/device-import` | admin | `invoke_api_device_import` |
| GET | `/api/admin/settings` | admin | `invoke_api_settings` |
| PUT | `/api/admin/settings` | admin | `invoke_api_settings_save` |
| POST | `/api/admin/sources/test` | admin | `invoke_api_source_test` |
| GET | `/api/admin/update` | admin | `invoke_api_update` (Stand, letzte Prüfung, letzter Lauf; `repository` mit `repositorySource` = `env`, `ui` oder `standard`, `packageKind` = `deb` oder `zip`) |
| POST | `/api/admin/update/check` | admin | `invoke_api_update_check` |
| POST | `/api/admin/update/install` | admin | `invoke_api_update_install` (`{version}`, nur die neueste) |
| PUT | `/api/admin/kinds/{key}` | admin | `invoke_api_kind_update` |
| DELETE | `/api/admin/kinds/{key}` | admin | `invoke_api_kind_delete` |

**Etiketten-Layouts: anlegen und ändern nur Schulträger; lesen (für den Druck) alle mit einem Recht**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/label-layouts` | staff | `invoke_api_label_layouts` |
| POST | `/api/admin/label-layouts` | admin | `invoke_api_label_layout_create` |
| PUT | `/api/admin/label-layouts/{id}` | admin | `invoke_api_label_layout_update` |
| POST | `/api/admin/label-layouts/{id}/default` | admin | `invoke_api_label_layout_default` |
| DELETE | `/api/admin/label-layouts/{id}` | admin | `invoke_api_label_layout_delete` |

**Automatische Sicherung (nur Schulträger): Einstellungen, Pfadprüfung, Sicherung jetzt, vorhandene Sicherungen**

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/admin/backup` | admin | `invoke_api_backup` |
| PUT | `/api/admin/backup` | admin | `invoke_api_backup_save` |
| GET | `/api/admin/backup/status` | admin | `invoke_api_backup_status` |
| POST | `/api/admin/backup/check` | admin | `invoke_api_backup_check` |
| POST | `/api/admin/backup/run` | admin | `invoke_api_backup_run` |
| DELETE | `/api/admin/backup/files/{name}` | admin | `invoke_api_backup_file_delete` |
| GET | `/api/admin/backup/files/{name}/download` | admin | `invoke_api_backup_file_download` |
| POST | `/api/admin/backup/files/{name}/verify` | admin | `invoke_api_backup_file_verify` |

**Sicherung je Schule (`src/backup/tenant.rs`, `src/api/backup.rs`).** Die Schule kommt nur aus der Sitzung (`get_perm_tenant`): Bibliotheksadmins ihre eigene, die Schulträger-Administration die gewählte Schule bzw. `?tenant=<id>`. `{rev}` = `bibliothek-<schule>-JJJJMMTT-HHMMSS`; Name **und** Manifest müssen zur Schule passen, sonst 404.

| Methode | Pfad | Zugriff | Handler |
|---|---|---|---|
| GET | `/api/backup/school` | libadmin | `invoke_api_school_backup` |
| PUT | `/api/backup/school` | libadmin | `invoke_api_school_backup_save` |
| GET | `/api/backup/school/status` | libadmin | `invoke_api_school_backup_status` |
| POST | `/api/backup/school/run` | libadmin | `invoke_api_school_backup_run` |
| POST | `/api/backup/school/revisions/{rev}/verify` | libadmin | `invoke_api_school_revision_verify` |
| GET | `/api/backup/school/revisions/{rev}/download` | libadmin | `invoke_api_school_revision_download` |
| DELETE | `/api/backup/school/revisions/{rev}` | libadmin | `invoke_api_school_revision_delete` |
| POST | `/api/backup/school/revisions/{rev}/preview` | libadmin | `invoke_api_school_revision_preview` |
| POST | `/api/backup/school/revisions/{rev}/restore` | libadmin | `invoke_api_school_revision_restore` |

Downloads (`…/download`) liefern eine ZIP-Datei; der Server streamt sie aus einer temporären Datei (Antworttyp `_file`, `send_file`) und löscht diese danach.

---

[← 9. Menüs und Funktionen der Oberfläche](09-menues-und-funktionen.md) · [Technische Referenz](../Dokumentation.md) · [11. Sicherung und Wiederherstellung →](11-sicherung.md)
