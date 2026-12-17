# 9. Menüs und Funktionen der Oberfläche

[← 8. Rechte](08-rechte.md) · [Technische Referenz](../Dokumentation.md) · [10. Schnittstelle: Routen (src/http/routes.rs) →](10-schnittstelle-routen.md)

Das Menü zeigt nur die Seiten, für die man berechtigt ist. Die Spalte „Sichtbar für“ entspricht dem Feld `need` in `www/app.js`.

| Gruppe | Seite | Sichtbar für | Funktionen |
|---|---|---|---|
| – | Übersicht | mindestens ein Recht | Kennzahlen und Hinweise der Schule (z. B. Konten mit offenen Ausleihen, die im AD fehlen; „Active Directory nicht erreichbar“ für Schulträger und Bibliotheksadmins, siehe [12.3](12-betrieb.md#123-active-directory)) |
| Entdecken | Stöbern | alle, auch Gäste | Virtuelle Bibliothek: Regale, Suche, Vorschläge, ähnliche Medien, Detailansicht, Vormerken |
| Entdecken | Meine Ausleihen | alle Angemeldeten | Eigene Ausleihen und Vormerkungen, Selbstverlängerung (wenn `Library.AllowSelfRenewal`), eigene Kalenderbuchungen |
| Ausleihe | Ausleihe & Rückgabe | `loans.manage` | Person suchen, Medien und ganze Gruppen verleihen, Rückgabe, Verlängern, Fälligkeit ändern, Sammelrückgabe und Sammelverlängerung |
| Ausleihe | Alle Ausleihen | `loans.manage` | Liste mit Filtern |
| Ausleihe | Vormerkungen | `loans.manage` | Vormerkungen der Schule |
| Ausleihe | Kalender & Reservierung | `bookings.create` | Geräte, Medien und Sets für Zeiträume buchen, Konflikte prüfen, stornieren |
| Medien | Bestand | `items.view` | Medienliste, Anlegen und Ändern (`items.edit`), Katalogsuche per ISBN/EAN/ISSN, Bildauswahl, Import und Export, Sammelaktionen (Kategorie, Merkmale, Löschen), Schäden, Verlauf, Umbuchen an eine andere Schule (nur Schulträger) |
| Medien | Inventarnummer-Suche | `items.view` | Nachschlagen per Nummer oder Scanner |
| Medien | Gruppen & Sets | `items.view` | Gruppen und Sets, Mitglieder, Sichtbarkeit, Verleih als Ganzes |
| Medien | Kategorien | `items.view` | Kategorien mit Leihfristen (ändern nur mit `categories.manage`) |
| Medien | Änderungsvorschläge | Schulträger, Bibliotheksadmin oder `items.edit` | Änderungen an gemeinsamen Katalogdaten bestätigen, ablehnen, zurückziehen |
| Medien | Metadaten-Manager | Schulträger oder Bibliotheksadmin | Titel von Hand bearbeiten (mit Vorschlägen der Katalogquellen), Abgleich, Titelbilder, Zwischenspeicher |
| Medien | Schadenarten | Bibliotheksadmin | Schadenarten je Grundart, Vorlage übernehmen |
| Meine Schule | Statistik | `reports.view` | Kennzahlen, Verläufe, Ranglisten, Export |
| Meine Schule | Rechte & Benutzergruppen | Bibliotheksadmin | Rechte vergeben, Benutzergruppen, wirksame Rechte, Verzeichnis-Browser (nur mit AD) |
| Meine Schule | Benutzer | Bibliotheksadmin | Konten der Schule, Mail-Adressen (auch per Import), Ausleihen je Person, Löschen nicht mehr vorhandener AD-Konten. Lokale Konten tragen das Kennzeichen „lokales Konto“. |
| Meine Schule | Benachrichtigungen | Bibliotheksadmin | Mail-Einstellungen der Schule, Testmail, Warteschlange (erneut senden oder abbrechen) |
| Meine Schule | Stöbern ohne Anmeldung | Bibliotheksadmin | Gastzugang aus den Netzen der Schule ein- oder ausschalten. Loopback-Netze sind nie erlaubt. |
| Schulträger | Schulen | Schulträger | Schulen anlegen und ändern, Logo, AD-Abgleich „Jetzt abgleichen“ (nur mit AD) |
| Schulträger | **Benutzerkonten** | Schulträger | lokale Konten (siehe [7.2](07-anmeldung-und-rollen.md#72-lokale-benutzerkonten)) |
| Schulträger | Administratoren | Schulträger | Schulträger-Admins: AD-Konten und AD-Gruppen eintragen oder entfernen (nur mit AD); lokale Admins werden angezeigt. Zustand des Einrichtungskontos, „Einrichtung abschließen“. |
| Schulträger | Protokoll | Schulträger | Audit-Protokoll |
| Schulträger | Updates | Schulträger | Auf Updates prüfen, Änderungen vergleichen, installieren, Einstellungen (siehe [12.4](12-betrieb.md#124-aktualisierung)) |
| Medienregeln | Grundarten | Schulträger | Medienarten anlegen, ändern, löschen |
| Medienregeln | Inventarnummern | Schulträger | Muster und Nummernkreise |
| Medienregeln | Etiketten-Layouts | Schulträger | Druckvorlagen, Standard-Layout |
| Medienregeln | Geräte-Import (Excel) | Schulträger | Geräte aus einer Excel- oder CSV-Liste übernehmen |
| System | Datenquellen | Schulträger | Katalogquellen, Z39.50, Abrufabstände, Cover, Bildersuche, „Verbindung testen“ |
| System | Einstellungen | Schulträger | alle Felder aus Abschnitt [6.2](06-einstellungen.md#62-alle-felder-der-oberfläche) (Seite „Einstellungen“) |
| System | Sicherung | Schulträger | Gesamtsicherung: Zeitplan, Speicherort, Inhalte, Aufbewahrung (Anzahl und Tage), Voreinstellungen für die Schulen, „Jetzt sichern“ mit Beschreibung, Liste mit Prüfsumme, Prüfen, Herunterladen, Löschen; Übersicht der Schulsicherungen aller Schulen |
| Meine Schule | Sicherung der Schule (`#/schulsicherung`) | Bibliotheksadmin (Schulträger für die gewählte Schule) | Revisionen der eigenen Schule: Zeitplan, Aufbewahrung, Inhalte, „Jetzt sichern“ mit Beschreibung, Prüfen, Herunterladen, Löschen, Vorschau (Trockenlauf) und Wiederherstellen |

**Kopfzeile:**
- Name der Schule; Schulträger können die aktive Schule wechseln (`POST /api/session/tenant`).
- **„Kennwort“** (nur lokale Konten) und Abmelden.
- Solange das Einrichtungskonto offen ist, erscheint eine gelbe Leiste.

---

[← 8. Rechte](08-rechte.md) · [Technische Referenz](../Dokumentation.md) · [10. Schnittstelle: Routen (src/http/routes.rs) →](10-schnittstelle-routen.md)
