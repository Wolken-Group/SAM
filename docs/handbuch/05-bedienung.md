# Bedienung im Alltag

[← Anmeldung, Benutzer und Rechte](04-anmeldung-benutzer-rechte.md) · [Dokumentation](../index.md) · [Bestand pflegen →](06-bestand.md)

**Auf dieser Seite:** [Navigation](#navigation) · [Stöbern](#stöbern) · [Stöbern ohne Anmeldung im Schulnetz](#stöbern-ohne-anmeldung-im-schulnetz) · [Karten und Exemplare](#karten-und-exemplare) · [Ausleihe & Rückgabe (Lehrkräfte)](#ausleihe--rückgabe-lehrkräfte) · [Kalender (Lehrkräfte)](#kalender-lehrkräfte) · [Gruppen (Sets) reservieren](#gruppen-sets-reservieren)

Dieses Kapitel beschreibt, was Schülerinnen und Schüler, Lehrkräfte und Ausleihteams täglich tun: stöbern, ausleihen, zurückgeben, reservieren und den Bestand pflegen. Welche Menüpunkte jemand sieht, hängt von den Rechten ab (Kapitel [„Anmeldung, Benutzer und Rechte“](04-anmeldung-benutzer-rechte.md)).

## Navigation

Links stehen die Gruppen *Entdecken* (Stöbern, Meine Ausleihen), *Ausleihe* (Ausleihe & Rückgabe, Alle Ausleihen, Vormerkungen, Kalender & Reservierung), *Medien* (Bestand, Inventarnummer-Suche, Gruppen & Sets, Kategorien, Änderungsvorschläge, Metadaten-Manager, Schadenarten), *Meine Schule* (Statistik, Rechte & Benutzergruppen, Benutzer, Benachrichtigungen) und *Schulträger* (Schulen, Administratoren, Protokoll), *Medienregeln* (Grundarten, Inventarnummern, Etiketten-Layouts, Geräte-Import (Excel)) und *System* (Datenquellen, Einstellungen, Sicherung) – je mit Farbe und Symbolen, auf- und zuklappbar; der Browser merkt sich, welche Gruppen zu sind. Jede Person sieht nur, was sie darf; wer nur eine Gruppe hat (Schülerinnen und Schüler), sieht keine Überschriften. Auf schmalen Bildschirmen liegt das Menü hinter ☰. Der Katalog ist die **Listenansicht im Stöbern** (die Adresse `#/katalog` führt dorthin).

Die **Übersicht** ist die Startseite aller Personen mit mindestens einem Recht (alle anderen landen im Stöbern). Von oben nach unten:
*Schnellzugriffe* (nur, was die Person darf: Ausleihe & Rückgabe, Medium nachschlagen, Reservieren, Statistik) → **Das braucht Aufmerksamkeit**: Karten für überfällige Ausleihen, offene Vormerkungen, defekte Medien, Konten, die im AD fehlen, aber noch Medien haben, und nicht zustellbare Mails – es erscheinen **nur Karten mit etwas zu tun**, sonst steht dort „Alles in Ordnung“; jede Karte führt zur **bereits gefilterten** Liste (z. B. Ausleihen → *Überfällig*, Bestand → *defekt*) → nur Schulträger bei „Alle Schulen“: **Schulen im Überblick** mit *Öffnen ›* zum Wechsel in die Schule → **Heute** (Ausleihen, Rückgaben, Reservierungen, die nächsten Reservierungen des Tages) neben **Bestand** (Balken verfügbar/ausgeliehen/überfällig/defekt mit Zahlen, Aufstellung nach Grundart; Klick auf Legende oder Zeile öffnet den gefilterten Bestand) → die ältesten überfälligen Ausleihen. Namen von Entleihern, Überfälligkeiten, Vormerkungen und Mail-Warnungen sehen nur Personen mit dem passenden Recht.

## Stöbern

Für alle Angemeldeten, mit drei Ansichten:
* **Startseite:** Begrüßung, große Suche mit **Vorschlägen beim Tippen** (Titel, Personen, Themen), Schnellwahl Bücher/Zeitschriften/CDs, **Themen-Kacheln** (die häufigsten Schlagwörter), Regale *Neu eingetroffen*, *Gerade beliebt* (Ausleihen der letzten 180 Tage), *Zufallsfund*, bis zu drei Themen-Regale und die Kategorien.
* **Ergebnisse:** Filter am Rand – *Nur was gerade da ist*, Art, Themen, Kategorien, Sprache, Schule (nur bei schulübergreifendem Katalog bzw. für den Schulträger), Erscheinungsjahr; Sortierung *Passt am besten* (nur bei einer Suche), *Titel A–Z*, *Neu eingetroffen*, *Beliebt*, *Neueste Ausgaben*; Kacheln oder Liste; 30 Titel je Seite. Gesucht wird in Titel, Person, Schlagwörtern, Reihe, Verlag, ISBN/ISSN/EAN, Kategorie, Inventarnummer und Klappentext (jedes Wort muss vorkommen).
* **Titelseite:** Cover, Person, Angaben, Verfügbarkeit, *Vormerken* / *Zurücklegen lassen* / *Im Kalender reservieren*, Klappentext, Schlagwörter (anklickbar), *Wo steht es?* je Schule und Standort, ähnliche Titel.

Alle Filter und die Titelseite stehen in der Adresse; *Zurück* im Browser führt zur vorigen Ansicht. Mehrere Exemplare eines Werks bleiben **eine** Karte.

## Stöbern ohne Anmeldung im Schulnetz

Im Netz einer Schule kann jede Person ohne Anmeldung im Bestand dieser Schule stöbern – etwa am Bibliotheksrechner, auf einem Tablet oder im Klassenraum. Drei Stellen wirken zusammen:

1. **Netze der Schule** (Schulträger → *Schulen* → *Bearbeiten* → *Stöbern ohne Anmeldung – Netze der Schule*): je Zeile eine Adresse oder ein Netz in CIDR-Schreibweise, z. B. `10.20.0.0/16` oder `2001:db8:5::/48`, höchstens 20. Die Netze verschiedener Schulen dürfen sich nicht überschneiden. Zu große Netze werden abgelehnt (IPv4 ab `/8`, IPv6 ab `/24`), ebenso `127.0.0.0/8`/`::1` im AD-Betrieb (siehe unten). Die Liste der Schulen zeigt „🌐 ohne Anmeldung an/aus“.
2. **Ein/Aus** durch die Bibliotheksadmins der Schule (Meine Schule → *Stöbern ohne Anmeldung*). Die Seite zeigt außerdem die Netze, die Adresse des eigenen Geräts („im Netz der Schule“ / „im Netz der Schule …“ / „nicht im Netz“), wie viele Titel Gäste sehen, und eine Liste der Gruppen zum Abhaken. Voreinstellung: aus.
3. **Welche Medien:** In *Gruppen & Sets* hat jede Gruppe den Haken **„Im Stöbern ohne Anmeldung zeigen“** (Voreinstellung: aus). Gäste sehen nur Bücher, Zeitschriften und CDs aus so markierten Gruppen ihrer Schule. Medien ohne Gruppe und Geräte erscheinen ohne Anmeldung nie. Da ein Medium zu höchstens einer Gruppe gehört, legt man z. B. eine Gruppe „Freihandbestand“ an und ordnet ihr im Bestand viele Medien auf einmal zu (auswählen → *Gruppe zuordnen*).

Wer S.A.M. ohne Anmeldung aus dem Netz einer solchen Schule öffnet, landet direkt im Stöbern – mit Schule und Logo in der Kopfzeile, ohne Menü und mit dem Knopf **„Anmelden“**. Auf der Titelseite steht statt *Vormerken* **„Anmelden und vormerken“**: Es öffnet sich ein Anmeldefenster, danach ist man wieder auf derselben Titelseite und kann vormerken. Ein Lesezeichen auf eine Seite, die eine Anmeldung braucht (z. B. *Ausleihe & Rückgabe*), öffnet das Stöbern mit dem Anmeldefenster und führt nach der Anmeldung dorthin. Nach dem *Abmelden* geht es im Schulnetz mit dem Stöbern ohne Anmeldung weiter (gemeinsam genutzte Rechner). Die normale Anmeldeseite bietet im Schulnetz „Ohne Anmeldung stöbern“ an. Gäste sehen Verfügbarkeit, Standort und Zahl der Vormerkungen, aber nie Namen, eigene Ausleihen oder andere Schulen – auch nicht bei schulübergreifendem Katalog (`CrossTenantCatalog`).

**Wichtig hinter nginx:** S.A.M. erkennt das Netz an der Adresse des Geräts. Hinter nginx kommt jede Anfrage von `127.0.0.1`; die echte Adresse übernimmt S.A.M. nur mit `Server.TrustProxy: true` aus `X-Real-IP` (Voreinstellung, so richtet `install.sh` nginx ein). Wird zwischen Schule und Server per NAT umgesetzt (alle Geräte einer Schule erscheinen mit einer Adresse), trägt man diese Adresse als `/32` ein – dann gilt das Stöbern ohne Anmeldung für alle Geräte hinter dieser Adresse. Die Seite *Stöbern ohne Anmeldung* zeigt, welche Adresse der Server sieht.

## Karten und Exemplare

Mehrere Exemplare eines Titels werden zu einer Karte zusammengefasst („2 von 3 verfügbar“); die Detailansicht zeigt Cover und Beschreibung und darunter die Exemplare **je Schule und Standort in einer Zeile**: Überschrift „Exemplare (32, davon 27 verfügbar)“; je Zeile die Verfügbarkeit („26 von 30 verfügbar“, darunter „3 ausgeliehen, früheste Rückgabe 08.12.2026“ und „1 nicht ausleihbar“); Inventarnummern werden dort nicht aufgeführt. Standorte mit verfügbaren Exemplaren stehen oben, dann alphabetisch; Exemplare **ohne Standort** bilden eine eigene Zeile („–“). Die Schulspalte erscheint nur, wenn mehrere Schulen sichtbar sind (`CrossTenantCatalog` oder Schulträger-Administration). Ein Titel mit nur **einem** Exemplar zeigt keine Tabelle. Namen der Entleihenden stehen dort nie. Von dort kann man vormerken. **Alle Karten** (Regale, „Alle anzeigen“, Kategorien, Suche) haben dieselbe feste Größe (Breite 140 Pixel, Titel und Autorzeile reservieren ihre Höhe); das **Titelbild** füllt seinen Rahmen im Seitenverhältnis 2:3 und ist bei jeder Fensterbreite gleich groß (120 × 181 Pixel auf dem Bildschirm); Bilder in anderem Format werden zugeschnitten, nicht verzerrt, Titel ohne Bild zeigen einen Platzhalter im selben Rahmen. Im Raster stehen die Karten linksbündig, mit freiem Platz rechts, statt sich über die Fensterbreite zu dehnen. Je nach Einstellung `CrossTenantCatalog` nur die eigene oder alle Schulen. Tablets, Arbeitsmittel und eigene Grundarten erscheinen nicht im Stöbern.

## Ausleihe & Rückgabe (Lehrkräfte)

Cursor steht im großen Scan-Feld: Inventarnummer scannen (USB-Scanner im Tastaturmodus sendet Enter) oder tippen.
*Ausleihe:* Medium wird angezeigt → Person suchen (Name/Konto) **oder** „Gruppe / Freitext“ (z. B. „Klasse 7a“ für Tablet-Wagen) → Fälligkeitsdatum (Voreinstellung nach Grundart) → *Ausleihen*. Ist das Medium für jemand anderen vorgemerkt, fragt die Anwendung nach.
*Rückgabe:* Reiter *Rückgabe*, scannen – wird sofort verbucht. Optional „als defekt markieren“; wer *Medien pflegen* darf, sieht nach der Rückgabe außerdem **Schaden melden …** (siehe [„Schadenarten und Schäden“](06-bestand.md#schadenarten-und-schäden)). Liegt eine Vormerkung vor, erscheint der Hinweis, für wen das Medium bereitzulegen ist.
*Ganze Gruppe:* Wird ein Medium gescannt, das zu einer Gruppe gehört, weist die Maske darauf hin und bietet „Ganze Gruppe …“ an; siehe [„Gruppen (Sets)“](06-bestand.md#gruppen-sets).

## Kalender (Lehrkräfte)

*Kalender & Reservierung*: Tagesansicht (Geräte × Zeitraster), Wochenansicht je Gerät und *Meine Reservierungen*. Freien Abschnitt anklicken → Dialog (Datum, von/bis, Zweck, mehrere Geräte oder Medien auf einmal, z. B. ein ganzer Tabletsatz). Fremde Reservierungen sind sichtbar (mit Namen), stornieren darf man die eigenen (Schulträger-Admins alle) – einzeln oder den ganzen Vorgang. Welche Medien buchbar sind, bestimmt das Häkchen *Im Kalender buchbar* im Bestand (Voreinstellung: Tablets und Arbeitsmittel ja, Bücher/Zeitschriften/CDs nein; auch per CSV-Spalte *Buchbar*).
Regeln: Eine Reservierung gilt **für einen Tag** im Raster `SlotMinutes` innerhalb `DayStart`–`DayEnd`; Überschneidungen verhindert die Datenbank (Ausschluss-Bedingung, auch bei gleichzeitigen Buchungen). Ein verliehenes Gerät ist bis zur Rückgabe nicht buchbar. Wird ein Gerät, das für andere reserviert ist, ausgeliehen, fragt die Ausleihe nach; wird ein Medium defekt/ausgesondert/nicht mehr buchbar, entfallen die kommenden Reservierungen (mit Hinweis). Mehrtägige Nutzung läuft über die normale Ausleihe.

## Gruppen (Sets) reservieren

Eine Gruppe lässt sich als **Set** im Kalender buchen. Es entscheidet das Häkchen *Im Kalender als Ganzes reservierbar* der **Gruppe** (in *Gruppen & Sets*, Recht *Gruppen verwalten*; Voreinstellung bei neuen und vorhandenen Gruppen: an), nicht das Häkchen der einzelnen Mitglieder. Gebucht wird im Kalender über *Ganze Gruppe reservieren* (bei gewählter Gruppe), im Reservierungsdialog im Feld *Sets* oder in Tages- und Wochenansicht in der Zeile des Sets. Jedes Mitglied bekommt dabei eine eigene Reservierung mit gemeinsamer Vorgangsnummer; im Kalender erscheinen Set-Buchungen mit dem Namen des Sets.
* **Standard: alles oder nichts.** Ist ein Mitglied im Zeitraum nicht frei (reserviert, verliehen, defekt, ausgesondert), wird **nichts** gebucht (HTTP 409, Code `setconflict`, mit Liste der betroffenen Medien). Mit dem Häkchen *Auch reservieren, wenn nicht alle Medien eines Sets frei sind* (`partial`) werden die freien Mitglieder gebucht und die übersprungenen gemeldet.
* **Prüfen vor dem Buchen:** Der Dialog zeigt zum gewählten Termin live, wie viele Mitglieder eines Sets frei sind.
* **Stornieren:** eigene Buchungen jederzeit, fremde nur mit *Fremde Reservierungen stornieren* (Schulträger: alle); *ganzer Vorgang* storniert das ganze Set.
* **Grenzen** je Aufruf: höchstens 60 einzelne Medien, 20 Sets, 250 Medien insgesamt; je Person höchstens 100 offene Vorgänge.
* **Nicht** enthalten: Vormerkungen auf Sets (Vormerkungen gibt es nur für einzelne Medien). Ein Set gehört einer Schule; gebucht wird nur innerhalb der eigenen Schule.

---

[← Anmeldung, Benutzer und Rechte](04-anmeldung-benutzer-rechte.md) · [Dokumentation](../index.md) · [Bestand pflegen →](06-bestand.md)
