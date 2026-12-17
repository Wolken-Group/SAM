# 8. Rechte

[← 7. Anmeldung, Benutzerkonten und Rollen](07-anmeldung-und-rollen.md) · [Technische Referenz](../Dokumentation.md) · [9. Menüs und Funktionen der Oberfläche →](09-menues-und-funktionen.md)

Rechte gelten immer **innerhalb einer Schule**. Sie werden unter *Meine Schule → Rechte & Benutzergruppen* vergeben. Empfänger können sein:
- einzelne Benutzer
- Benutzergruppen der Schule
- AD-Gruppen
- alle Lehrkräfte der Schule

| Schlüssel | Bezeichnung | Umfasst | Bedeutung (aus `src/auth/permissions.rs`) |
|---|---|---|---|
| `items.view` | Bestand ansehen | – | Medienliste, Kategorien und Gruppen ansehen, exportieren, Übersicht |
| `items.edit` | Medien pflegen | items.view | Medien anlegen, ändern, aussondern, löschen; Import, Katalogsuche, Cover |
| `categories.manage` | Kategorien verwalten | items.view | Kategorien anlegen, umbenennen, Leihfristen je Kategorie, löschen |
| `groups.manage` | Gruppen (Sets) verwalten | items.view | Gruppen anlegen, Medien zuordnen, für den Kalender freigeben, löschen |
| `loans.manage` | Ausleihe und Rückgabe | items.view | Medien und Gruppen verleihen, zurücknehmen, verlängern; Vormerkungen einsehen |
| `bookings.create` | Im Kalender reservieren | – | Geräte, Medien und Sets für einen Zeitraum reservieren |
| `bookings.manage` | Fremde Reservierungen stornieren | bookings.create | Reservierungen anderer stornieren |
| `reports.view` | Statistiken ansehen | – | Statistiken und Berichte. Namen und Überfälligkeitslisten nur zusätzlich mit `loans.manage`. |
| `library.admin` | Bibliotheksadmin | alle | Alles in der eigenen Schule. Vergibt die übrigen Rechte. Wird **nur vom Schulträger** und nur an Benutzer oder AD-Gruppen vergeben. |

**Weitere Regeln:**
- Die Schulträger-Administration hat in jeder Schule alle Rechte.
- Eine **neue Schule** gibt ihren Lehrkräften standardmäßig diese Rechte: `items.view`, `items.edit`, `categories.manage`, `groups.manage`, `loans.manage`, `bookings.create`, `reports.view`.

**Zugriffsstufen der Routen** (Spalte „Zugriff“ in Abschnitt [10](10-schnittstelle-routen.md)):

| Stufe | Wer darf |
|---|---|
| `none` | ohne Anmeldung |
| `user` | jede angemeldete Person |
| `guest` | wie `user`, zusätzlich Gäste (nur GET) |
| `staff` | mindestens ein Recht |
| `perm:<recht>` | das Recht in der eigenen Schule |
| `libadmin` | Bibliotheksadmin der Schule oder Schulträger |
| `admin` | nur Schulträger-Administration |

---

[← 7. Anmeldung, Benutzerkonten und Rollen](07-anmeldung-und-rollen.md) · [Technische Referenz](../Dokumentation.md) · [9. Menüs und Funktionen der Oberfläche →](09-menues-und-funktionen.md)
