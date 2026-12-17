# Fehlersuche

[← Betrieb und Sicherheit](11-betrieb.md) · [Dokumentation](../index.md) · [Für Entwickler →](13-entwickler.md)

| Symptom | Ursache / Abhilfe |
|---|---|
| „Der Anmeldeserver (Active Directory) ist derzeit nicht erreichbar.“ | Host/Port, Firewall (636), CA-Zertifikat im Vertrauensspeicher, Dienstkonto-Kennwort in der `.env`; Details: `journalctl -u sam` |
| Schulträger kommt wegen AD-Ausfall nicht mehr in die Oberfläche | Notfallzugang einschalten (`sudo sam-admin --rescue-mode`, Abschnitt [„Notfallzugang“](04-anmeldung-benutzer-rechte.md#notfallzugang)), dann unter *Einstellungen → Active Directory* die Domänencontroller prüfen |
| STARTTLS: „LDAP 81: The LDAP server is unavailable“ | Port 389 und Firewall prüfen |
| „Ihr Konto ist keiner Schule (Mandant) zugeordnet.“ | Schule mit passender AD-OU anlegen; DN-Schreibweise prüfen |
| Lehrkraft sieht keine Verwaltung | Gruppen-DN/OU der Lehrkräfte je Schule eintragen; AD-Abgleich/Neuanmeldung |
| Ein Menüpunkt oder eine Schaltfläche fehlt, Aufrufe liefern „Keine Berechtigung“ (403) | Das Recht fehlt in dieser Schule: *Rechte & Benutzergruppen* → *Wer darf was?* zeigt die wirksamen Rechte und woher sie kommen; Rechte wirken sofort, rechte aus **AD-Gruppen** erst nach Anmeldung bzw. Abgleich |
| Niemand kann Rechte vergeben | Für die Schule ist noch kein Bibliotheksadmin ernannt (Schulträger: Schule wählen → *Rechte & Benutzergruppen* → *+ Bibliotheksadmin ernennen*) |
| Lehrkräfte einer **per SQL angelegten** Schule haben keine Rechte | Die Voreinstellungen entstehen nur beim Anlegen über die Oberfläche. Bei Schulen, die anders angelegt wurden, bei „Alle Lehrkräfte“ die gewünschten Rechte vergeben |
| Set lässt sich nicht buchen („nicht frei“, Code `setconflict`) | Mindestens ein Mitglied ist zum Termin reserviert, verliehen, defekt oder ausgesondert; die Meldung nennt Beispiele. Anderen Termin wählen oder *Auch reservieren, wenn nicht alle Medien eines Sets frei sind* |
| „Dieses Medium ist nicht ausleihbar“ (409, Code `notloanable`) bei Ausleihe oder Vormerken | Das Häkchen *Ausleihbar* fehlt am Medium (neue Medien starten ohne): *Bestand → Bearbeiten* oder mehrere Medien markieren → *Freigaben …* |
| Medium fehlt im Kalender | Das Häkchen *Reservierbar* fehlt (unabhängig von *Ausleihbar*) oder das Medium hat nicht den Status *aktiv* |
| Gruppe fehlt bei den Sets im Kalender | Häkchen *Im Kalender als Ganzes reservierbar* an der Gruppe fehlt oder die Gruppe hat keine Mitglieder |
| `systemctl status sam` zeigt `status=203/EXEC` | `/opt/sam/bin/sam` fehlt oder passt nicht zur Architektur (`uname -m`): `sudo ./install.sh` mit dem passenden Paket erneut ausführen |
| 429 beim Anmelden | Rate-Limit oder Sperre nach Fehlversuchen (15 Minuten) |
| Oberfläche zeigt nach Update altes Verhalten | Dienst neu starten (Programm und Oberfläche werden beim Start geladen), Browser-Cache leeren |
| Katalogsuche meldet „Dienst nicht erreichbar“ / Zeitüberschreitung | Ausgehende Firewall bzw. `HTTPS_PROXY` prüfen (Hosts siehe Voraussetzungen); `journalctl -u sam`; andere Quelle wählen. Z39.50 geht nicht über HTTP-Proxys |
| Katalogsuche ohne Treffer, obwohl der Titel existiert | ISBN ohne Bindestriche versuchen, Quelle wechseln (DNB: deutsche Titel, K10plus: breiter), bei Titelsuche weniger Wörter |
| „Zu viele Suchanfragen“ (429/Meldung) | Begrenzung `RequestsPerUserPer5Min` je Lehrkraft; kurz warten |
| Bildauswahl zeigt nur Open Library/Google Books o. Ä., kein Google | Google hat keinen Schlüssel (Umgebungsvariablen `BIBLIOTHEK_GOOGLE_CSE_KEY`/`…_CX` in `sam.env`, Dienst neu starten) oder ist abgeschaltet. Google: Zugang für Neukunden geschlossen, Einstellung zum 1. Januar 2027, siehe [„Optional: Google-Bildersuche (nur mit eigenem Schlüssel)“](07-katalogdaten.md#optional-google-bildersuche-nur-mit-eigenem-schlüssel) |
| „Google lehnt die Anfrage ab …“ | Tageskontingent erschöpft, Schlüssel oder Suchmaschinen-ID ungültig, oder die Programmable Search Engine hat die Bildersuche nicht eingeschaltet |
| Bild lässt sich nicht übernehmen („konnte nicht geladen werden“) | Der Server des Bildes antwortet nicht, liefert kein Bild oder liegt in einem nicht erlaubten Netz (nur öffentliche `https`-Adressen). Anderen Vorschlag wählen oder Bild hochladen; ist nur die Vorschau erreichbar, wird sie verwendet |
| „Dieser Bildvorschlag ist abgelaufen. Bitte suchen Sie erneut.“ | Auswahllisten gelten `CandidateTtlMinutes` (20) Minuten; *Bilder vorschlagen …* erneut aufrufen |
| Titeldaten erscheinen „evtl. veraltet“ oder nicht aktuell | Sie stammen aus dem Zwischenspeicher: *Erneut beim Katalog abrufen* oder (Schulträger) *Metadaten-Manager → Zwischenspeicher → Abgerufene Daten leeren* |
| Schadenart fehlt im Medienformular | Sie ist für die Grundart nicht angehakt oder nicht *Aktiv* (*Medien → Schadenarten*; Bibliotheksadmin) |
| Medium wurde durch einen Schaden auf „defekt“ gesetzt | Die Schadenart ist mit *Unbrauchbar* markiert; Häkchen entfernen (Schaden behoben) und den Status wieder auf *aktiv* stellen – der Status wird beim Beheben **nicht** automatisch zurückgesetzt |
| Kein Cover gefunden | Nicht jeder Titel hat eines (v. a. Zeitschriften, Schulbücher, ältere Ausgaben); „auch nach Titel suchen“ oder Bild hochladen |
| Reservierung abgelehnt („nur im …-Minuten-Raster“, „zwischen … Uhr“) | Raster und Tageszeitfenster stehen in `Library.Booking`; mehrtägig = Ausleihe |
| Gerät im Kalender grau/gesperrt | Es ist verliehen (bis zur Rückgabe) oder der Abschnitt liegt in der Vergangenheit |
| Speichern eines Musters wird abgelehnt („…muss am Ende stehen“, „Ungültiges Zeichen“, „länger als 40 Zeichen“) | Syntax siehe [„Inventarnummern nach Muster“](08-verwaltung.md#inventarnummern-nach-muster); Kleinbuchstaben werden zu Großbuchstaben, Unterstrich und Leerzeichen sind nicht erlaubt, `{NNNN}` steht immer am Ende |
| Neue Medien bekommen `INV-…` statt einer Nummer nach Muster | Für die Grundart ist das Muster leer (*Inventarnummern* → Muster eintragen) |
| Neue Nummer beginnt nicht bei 1 | Ein Zähler beginnt hinter der höchsten schon vorhandenen Nummer mit gleichem Präfix (auch von Hand eingetragene oder importierte) |
| Medium lässt sich keiner Gruppe zuordnen („bereits in Gruppe …“) | Ein Medium gehört zu höchstens einer Gruppe; in der Rückfrage *Umhängen* bestätigen oder es zuvor aus der anderen Gruppe entfernen |
| Medium lässt sich nicht löschen („Ausleihhistorie“ / „noch im AD vorhanden“) | Medien mit Ausleihhistorie und Geräte, die im AD noch stehen, sind geschützt; Status auf *ausgesondert* setzen. Ein Gerät, das im AD **fehlt** und nie ausgeliehen war, lässt sich löschen |
| Gruppe lässt sich nicht löschen | Es sind noch Medien der Gruppe ausgeliehen; erst zurücknehmen |
| Kategorie lässt sich nicht löschen | Mindestens ein Medium verwendet sie (Filter im Bestand: *Kategorie*); erst umkategorisieren (*Kategorie setzen*) |
| Gruppen-Ausleihe fragt nach „vorgemerkt“ / „im Kalender reserviert“ | Ein Mitglied ist für jemand anderen vorgemerkt bzw. gerade reserviert; nach Rückfrage verleihen oder das Medium abwählen |

---

[← Betrieb und Sicherheit](11-betrieb.md) · [Dokumentation](../index.md) · [Für Entwickler →](13-entwickler.md)
