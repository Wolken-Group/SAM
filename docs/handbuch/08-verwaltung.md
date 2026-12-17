# Verwaltung durch Bibliotheksadmins und Schulträger

[← Katalogdaten und Titelbilder](07-katalogdaten.md) · [Dokumentation](../index.md) · [Einstellungen und Erscheinungsbild →](09-einstellungen.md)

**Auf dieser Seite:** [Grundarten und Leihfristen](#grundarten-und-leihfristen) · [Grundarten anlegen, bearbeiten und löschen](#grundarten-anlegen-bearbeiten-und-löschen) · [Geräte-Import (Excel)](#geräte-import-excel) · [Inventarnummern nach Muster](#inventarnummern-nach-muster) · [Weitere Nummernkreise](#weitere-nummernkreise) · [Etiketten-Layouts anlegen (Schulträger)](#etiketten-layouts-anlegen-schulträger) · [Variablen in Etiketten-Layouts](#variablen-in-etiketten-layouts) · [Benachrichtigungen per E-Mail](#benachrichtigungen-per-e-mail) · [Benutzerverwaltung](#benutzerverwaltung) · [Statistik und Berichte](#statistik-und-berichte) · [Inventarnummer-Suche und Umsetzen](#inventarnummer-suche-und-umsetzen)

Dieses Kapitel beschreibt die Verwaltungsaufgaben: Grundarten und Inventarnummern, Geräte-Import, Etiketten-Layouts, Benachrichtigungen, Benutzer und Statistik. Die Einrichtung von Schulen, Rechten und Active Directory steht im Kapitel [„Anmeldung, Benutzer und Rechte“](04-anmeldung-benutzer-rechte.md).

## Grundarten und Leihfristen

Es gibt keine „eingebauten“ Grundarten: Auch **Buch, Zeitschrift, CD, Tablet und Arbeitsmittel** bearbeitet der Schulträger unter *Grundarten* vollständig (Bezeichnungen, Symbol, Feld Hersteller, **Leihfrist**, Bemerkung, Metadaten-Abgleich bzw. „Gerätename = Inventarnummer“) und löscht sie, wenn nichts sie verwendet; der technische Schlüssel (`book`, `tablet` …) bleibt fest. Buch, Zeitschrift und CD bleiben **Katalogmedien** (Katalogdaten, Stöbern, Selbstverlängerung); neue Grundarten sind Geräte bzw. Gegenstände. **Leihfrist:** gilt je Grundart für alle Schulen; eine Schule kann je Grundart abweichen (*Schulen → Bearbeiten → Leihfristen dieser Schule*), eine Kategorie der Schule ebenso (Vorrang: Kategorie > Schule > Grundart). **„Neue Medien anlegen: nur der Schulträger“:** Mit diesem Haken legen die Schulen keine Medien dieser Grundart an – auch nicht per CSV-Import oder durch Umstellen der Grundart eines Mediums; bearbeiten und verleihen dürfen sie sie wie gewohnt. Für **Tablet** ist er gesetzt.

## Grundarten anlegen, bearbeiten und löschen

Die *Grundart* eines Mediums bestimmt, wie es sich verhält: Leihfrist, ob es im Stöbern erscheint, ob Katalogdaten abgefragt werden, welche Schadenarten gelten und welches Nummernmuster es bekommt. Vorhanden sind **Buch, Zeitschrift, CD, Tablet und Arbeitsmittel**. Der **Schulträger** (nur die Schulträger-Administration; Zugriffsstufe *admin* an den Routen) legt unter *Schulträger → Grundarten* **weitere** an – bis zu 100:

| Feld | Bedeutung |
|---|---|
| Bezeichnung (Einzahl) / (Mehrzahl) | z. B. *Beamer* / *Beamer*, *Laptopwagen* / *Laptopwagen*; bis 40 Zeichen. Ohne Mehrzahl gilt die Einzahl. Beide müssen sich von **allen** Bezeichnungen der anderen Grundarten (fest und eigen) unterscheiden |
| Symbol | ein Emoji oder Zeichen für Listen, Filter und Karten (Vorgabe 📦) |
| Bezeichnung des Herstellers | wie das Feld *Autor* bei Büchern heißt, z. B. *Hersteller* oder *Marke* (Vorgabe *Hersteller*) |
| Leihfrist (Tage) | 1–365, Vorgabe 14. Gilt für **alle Schulen**; eine Leihfrist an der **Kategorie** einer Schule (*Kategorien*) geht vor |
| Schadenarten übernehmen von | *Tablet*, *Arbeitsmittel* oder *keine*. Beim Anlegen wird die neue Art zu allen Schadenarten aller Schulen hinzugefügt, die für die gewählte Art gelten (z. B. „Display gesprungen“); später ergänzen die Bibliotheksadmins die Matrix wie gewohnt. **Nur beim Anlegen wählbar**, danach nicht änderbar |
| Nummernmuster | Vorschlag aus den ersten Buchstaben der Bezeichnung (`BEA{YY}-{NNNN}`), sofern noch kein anderes Muster und kein Nummernkreis mit demselben Anfang besteht; sonst `K01…`. Beim Anlegen im selben Fenster einstellbar, später unter *Inventarnummern* änderbar |
| Gerätename = Inventarnummer | Häkchen (voreingestellt): Ohne Häkchen vergibt die Anwendung die Nummer nach dem Nummernmuster der Grundart. Nur für neue Geräte; bei **Tablet** und **Arbeitsmittel** ist dies die einzige änderbare Angabe (Schaltfläche *Inventarnummer …*) |
| Bemerkung | bis 300 Zeichen, nur für den Schulträger sichtbar |

*Verhalten.* Eine eigene Grundart ist immer eine **Geräteart**, genau wie Tablet und Arbeitsmittel: keine Abfrage von Katalogdaten (SRU/Z39.50), **nicht im Stöbern**, **keine Selbstverlängerung** (die Bibliothek verlängert); ob ein Exemplar *ausleihbar* und *reservierbar* ist, steht wie bei allen Medien am Exemplar. Sie erscheint **überall, wo Grundarten ausgewählt oder aufgelistet werden**: Bestandsfilter und Medium-Dialog, CSV-Import (Spalte *Grundart*: Schlüssel, Bezeichnung oder Mehrzahl), Kategorien, Schadenmatrix (eine Spalte je Art), Statistik (Aufstellung nach Art), Nummernmuster und Nummernkreise. Die Liste der Arten liefert `GET /api/kinds` an alle Angemeldeten (die Oberfläche lädt sie bei jedem Seitenaufbau); die Schulträger-Administration bekommt zusätzlich die Verwendung je Art.

*Bearbeiten.* Bezeichnung, Mehrzahl, Symbol, Hersteller-Beschriftung, Leihfrist, „Gerätename = Inventarnummer“ und Bemerkung sind änderbar und gelten **sofort** für alle vorhandenen Medien dieser Art (die Leihfrist wirkt auf neue Ausleihen; laufende behalten ihr Fälligkeitsdatum). Der **Schlüssel** (interner Name, aus der Bezeichnung gebildet, z. B. `dokumentenkamera`; Umlaute werden aufgelöst, bei Dopplung `_2`), die **Schadenarten-Vorlage** und die **Eigenschaft „Gerät“** bleiben fest. Die drei Katalogarten (Buch, Zeitschrift, CD) lassen sich weder ändern noch löschen; bei **Tablet** und **Arbeitsmittel** ist nur „Gerätename = Inventarnummer“ änderbar, gelöscht werden können auch sie nicht.

*Löschen.* Nur, solange **kein von Hand angelegtes Medium** (in keiner Schule, auch kein ausgesondertes), **keine Kategorie und kein Nummernkreis** die Art verwenden. Sonst antwortet der Server mit 409 (Code `kindinuse`) und nennt, was noch dranhängt („3 Medien, 1 Nummernkreis“); die Schaltfläche *Löschen* ist dann gesperrt. Beim Löschen entfallen außerdem das Nummernmuster der Art, verwaiste Katalogsätze (ohne Exemplar), Schadenarten, die **nur** für diese Art galten, und die Art in den Listen aller anderen Schadenarten. Das Protokoll hält `kind.create`, `kind.update` und `kind.delete` fest.

*Mehrere Anwendungsprozesse und Zwischenspeicher.* Die Anwendung hält die Liste der Arten bis zu **60 Sekunden** im Speicher und leert sie nach jeder Änderung; ist die Datenbank kurz nicht erreichbar, rechnet sie mit den fünf festen Arten weiter. Ein bereits geöffneter Browser-Tab einer **anderen** Person kennt eine neue Art erst nach dem Neuladen der Seite.

## Geräte-Import (Excel)

*Schulträger → Geräte-Import (Excel)*: Tablets und andere Geräte übernimmt der Schulträger aus einer Excel-Liste (.xlsx; ältere .xls bitte in Excel als .xlsx speichern). 1. **Datei und Ziel:** Grundart (nur Grundarten für Geräte), Schule für alle Zeilen oder je Zeile aus einer Spalte (Kürzel, Kurzname oder Name), vorhandene Geräte überspringen oder aktualisieren, neue Geräte ausleihbar/reservierbar. 2. **Tabelle:** Tabellenblatt und Überschriftenzeile (werden erkannt; Titelzeilen darüber stören nicht), Vorschau. 3. **Spalten zuordnen:** Vorschlag anhand der Überschriften (z. B. „Inventarnummer“, „Modell“, „Hersteller“, „Seriennummer“, „Schule“, „Raum“, „Kaufdatum“); weitere Spalten (IMEI, MDM-Name …) wahlweise als „Überschrift: Wert“ in die Bemerkung. Aus einem Datum wird das Anschaffungsjahr. Leere Zeilen und Summenzeilen ohne Bezeichnung, Hersteller, Seriennummer und Ziffer in der Inventarnummer werden übersprungen. 4. **Prüfen und übernehmen:** Probelauf mit Ergebnis je Zeile (neu, aktualisieren, vorhanden, Fehler mit Grund), dann Übernahme in **einer** Transaktion; mit Fehlern wird nichts übernommen, außer „Zeilen mit Fehlern überspringen“ ist gesetzt. Vorhandene Geräte erkennt der Import an der Inventarnummer, ohne Nummer an der Seriennummer (gleiche Grundart); „aktualisieren“ überschreibt nur Felder, die in der Zeile einen Wert haben, Freigaben bleiben. Geräte anderer Schulen oder anderer Grundarten werden nicht verändert (Fehler mit Hinweis). Ohne Inventarnummer vergibt der Import Nummern nach dem Muster der Grundart bzw. Kategorie; die vergebenen Nummern gibt es danach als CSV (z. B. für Etiketten). Höchstens `Library.MaxImportRows` Zeilen je Import.

## Inventarnummern nach Muster

Der Schulträger legt je Grundart ein Muster fest (*Inventarnummern*, nur für Schulträger-Administratoren; gilt für alle Schulen). Die Nummern bleiben **global eindeutig**.

| Platzhalter | Bedeutung |
|---|---|
| `{YY}` | Anschaffungsjahr zweistellig (2024 → `24`) |
| `{YYYY}` | Anschaffungsjahr vierstellig |
| `{NNNN}` | laufende Nummer, steht **am Ende**; die Anzahl der `N` ist die Mindestzahl der Stellen (`{NNN}` → `007`, ab 1000 wird die Nummer länger) |
| feste Zeichen | `A–Z`, `0–9`, `.` und `-` (alles andere ist nicht erlaubt, weil die Nummern als Code 39 gedruckt werden) |

Beispiele: `TA{YY}-{NNNN}` → `TA24-0001` (Tablet, Anschaffungsjahr 2024), `BU{YY}-{NNNN}` → `BU10-0001` (Buch, Anschaffungsjahr 2010), `AM{YYYY}.{NNN}` → `AM2025.001`. Das Muster darf höchstens 60 Zeichen lang sein, eine erzeugte Nummer höchstens 40, und es darf nicht mit `GR-` beginnen (so heißen die Gruppen-Etiketten). Während der Eingabe zeigt die Maske eine Vorschau („Nächste Nummer“) oder die Fehlermeldung.

* **Je Grundart ein Muster.** Eine Kategorie hat kein eigenes Muster. Wer zwischen „Tablet“ und „Notebook“ unterscheiden will, nutzt dafür Kategorien oder die Typen *Tablet*/*Arbeitsmittel*.
* **Zähler je Präfix.** `TA24-` und `TA25-` zählen getrennt, jeder Zähler beginnt bei 1. Die Vergabe ist atomar (auch bei gleichzeitigem Anlegen aus mehreren Schulen) und lückenlos; beim ersten Gebrauch eines Präfixes beginnt der Zähler hinter der höchsten bereits vorhandenen Nummer mit diesem Präfix. Von Hand eingetragene oder importierte Nummern, die zum Muster passen, werden dabei berücksichtigt; eine Nummer, die es schon gibt, wird übersprungen.
* **Anschaffungsjahr.** Im Medienformular (Feld *Angeschafft*, Voreinstellung: laufendes Jahr). Das Jahr bestimmt `{YY}`/`{YYYY}`; wer 2025 ein 2010 gekauftes Buch nachträgt, trägt 2010 ein und erhält `BU10-…`. Beim Bearbeiten ändert sich die Inventarnummer eines vorhandenen Mediums **nie**.
* **Eigene Nummer – nur Schulträger.** Die Schulträger-Administration kann im Formular (und im CSV-Import) eine feste Inventarnummer eintragen, z. B. für Altbestand mit aufgeklebtem Etikett; sie wird nicht nach dem Muster geprüft. **Die Schulen können Inventarnummern nicht selbst festlegen oder ändern:** Im Formular *Neues Medium* ist das Feld für sie gesperrt (die Vorschau „Nächste Nummer“ bleibt sichtbar), `POST /api/items` mit `invNo` und der CSV-Import mit Nummer antworten mit 403 (Code `owninvno`) bzw. einem Zeilenfehler. Beim Bearbeiten ändert sich die Nummer eines vorhandenen Mediums ohnehin nie.
* **Mehrere Exemplare** (bis zu 200 pro Vorgang) erhalten aufeinanderfolgende Nummern; die Vorschau zeigt bis zu drei davon.
* **Leeres Muster** (Feld leer lassen) = Rückfall auf die fortlaufende Nummer `INV-0000001 …` (`Library.InventoryPrefix`/`InventoryDigits`).
* **Standardmuster** beim ersten Start: `BU{YY}-{NNNN}`, `ZS{YY}-{NNNN}`, `CD{YY}-{NNNN}`, `TA{YY}-{NNNN}`, `AM{YY}-{NNNN}` (Arbeitsmittel). Bitte beim Schulträger prüfen und anpassen, bevor die ersten neuen Medien angelegt werden.
* **Änderung eines Musters** wirkt nur auf *neu* angelegte Medien; vorhandene Nummern bleiben unverändert und gültig.

## Weitere Nummernkreise

Neben dem Muster je Grundart kann der Schulträger unter *Inventarnummern* → *Weitere Nummernkreise* **eigene Kreise** anlegen, z. B. „Neuanschaffung Tablets“ mit `NB{YY}-{NNNN}`. Ein Kreis gehört zu **einer Grundart** und hat Name und Muster (gleiche Platzhalter und Regeln wie oben, mit Live-Vorschau im Dialog). Er greift auf zwei Wegen: **automatisch**, wenn man ihn an eine *Kategorie* bindet (jedes neue Medium dieses Typs mit dieser Kategorie nimmt den Kreis), oder **ausdrücklich** über die Auswahl *Nummernkreis* im Medienformular. Die Nummern bleiben **schulträgerweit eindeutig**: Der Zähler läuft je Präfix, auch wenn zwei Kreise dasselbe Präfix verwenden würden. Ändern oder Löschen eines Kreises betrifft nur künftig vergebene Nummern; vorhandene Medien behalten ihre Nummer. Eine Kategorie kann höchstens einem Kreis je Grundart zugeordnet sein.

## Etiketten-Layouts anlegen (Schulträger)

*Neues Layout* öffnet den Editor:

| Bereich | Inhalt |
|---|---|
| **Name, Bemerkung** | Name bis 80 Zeichen (eindeutig, ohne Rücksicht auf Groß-/Kleinschreibung), Bemerkung bis 300 Zeichen. |
| **Vorlage** | Gängige Formate zum Ausgangspunkt: Etikettenbogen 62 × 31 mm (3 × 9), 70 × 37 mm (3 × 8), 63,5 × 38,1 mm (3 × 7), 99,1 × 38,1 mm (2 × 7), 105 × 48 mm (2 × 6), 38,1 × 21,2 mm (5 × 13); Rollen 62 × 31, 62 × 29, 57 × 32, 29 × 90 mm. Das sind **Richtwerte**; maßgeblich sind die Angaben auf der Packung Ihrer Etiketten. Die vorhandenen Elemente werden im Verhältnis mitgeführt. |
| **Druckart** | *Bogen* oder *Rolle*. Bei *Rolle* ist die Seite so groß wie das Etikett (Rand 0, ein Etikett je Seite). |
| **Papier** (Bogen) | A4, A5, Letter oder *eigene Maße* (Breite 20 bis 1000, Höhe 20 bis 1500 mm). |
| **Etikett** | Breite und Höhe in mm (5 bis 300), Rahmen (ja/nein), Eckenradius (0 bis 10 mm). |
| **Raster** (Bogen) | Rand oben und links bis zum ersten Etikett (0 bis 200 mm), Spalten (1 bis 30), Zeilen (1 bis 60), Abstand der Spalten und Zeilen (0 bis 50 mm). Der Editor zeigt, wie viele Etiketten auf den Bogen passen und wie viel Papier das Raster belegt; passt es nicht aufs Papier, lässt sich das Layout nicht speichern. |
| **Elemente** (bis zu 30) | **Text:** Inhalt mit Variablen (bis 200 Zeichen), Schriftgröße (3 bis 72 pt), fett, kursiv, GROSS, Ausrichtung links/Mitte/rechts, senkrecht oben/Mitte/unten, Schriftart (Sans, Serif, Festbreite), höchstens 1 bis 8 Zeilen, „Schrift verkleinern, bis es passt“. **Barcode:** Code 39, Inhalt mit Variablen (bis 100 Zeichen), Klartext darunter ja/nein mit Schriftgröße. **Linie** (die „Dicke“ ist die Höhe des Elements) und **Rahmen** (Strichstärke 0,1 bis 3 mm). Jedes Element hat Abstand links/oben und Breite/Höhe in mm und muss im Etikett liegen. |

Elemente werden in der Vorschau **angefasst und verschoben** (Rasterschritt 0,5 mm) bzw. an der Ecke in der Größe geändert; mit den Pfeiltasten (0,5 mm; mit Umschalttaste 2 mm) lässt sich ein markiertes Element nachjustieren, *Entf* entfernt es. Der **Testdruck** druckt das Layout mit Beispieldaten, ohne zu speichern. Zusätzlich: *Bearbeiten*, *Duplizieren*, *Als Standard*, *Löschen* in der Liste; der Standard lässt sich nicht löschen.

## Variablen in Etiketten-Layouts

In Texten und Barcodes steht eine Variable in geschweiften Klammern; sie wird je Medium ersetzt:

| Variable | Inhalt |
|---|---|
| `{invNo}` | Inventarnummer |
| `{title}`, `{creator}` | Titel bzw. Bezeichnung, Autor bzw. Hersteller |
| `{tenantName}` | Name der Schule |
| `{kind}`, `{category}` | Grundart, Kategorie |
| `{location}`, `{serialNo}`, `{condition}` | Standort, Seriennummer, Zustand |
| `{groupName}`, `{groupCode}` | Gruppe/Set und deren Kürzel |
| `{acquiredYear}` | Anschaffungsjahr |
| `{isbn}`, `{issn}`, `{ean}`, `{publisher}`, `{pubYear}`, `{edition}`, `{series}`, `{pages}`, `{language}`, `{subjects}` | Katalogangaben des Titels |
| `{date}`, `{year}` | Druckdatum, Jahr des Drucks |
| `{n}`, `{count}` | laufende Nummer im Druck, Gesamtzahl im Druck |

Zusätze nach einem senkrechten Strich: `{title|upper}` (Großbuchstaben), `{title|lower}` (Kleinbuchstaben), `{title|max:30}` (auf 30 Zeichen kürzen, mit „…“); sie lassen sich verketten (`{title|upper|max:20}`). Ist ein Wert leer, bleibt die Stelle leer. **Unbekannte Variablen bleiben unverändert stehen**, damit man Tippfehler im Etikett sieht. Beispiel eines Etiketts: `{tenantName|upper}` (klein, oben), `{title|max:50}` (zwei Zeilen, verkleinern), Barcode `{invNo}`, darunter `{invNo}` in Festbreite.

## Benachrichtigungen per E-Mail

Menüpunkt *Benachrichtigungen* (**Bibliotheksadmins** der Schule und Schulträger; der Schulträger wählt oben die Schule). Je Ereignis entscheiden die Bibliotheksadmins **selbst**, ob es eingeschaltet ist, ob die **betroffene Person** die Mail bekommt und wer **zusätzlich** informiert wird: einzelne Personen, **Benutzergruppen** der Schule oder feste **E-Mail-Adressen** (z. B. `sekretariat@schule.example`). Ohne Einstellung ist ein Ereignis **aus**.

| Ereignis | Wer bekommt die Mail | Auslöser |
|---|---|---|
| Ausleihe bestätigt | Entleiher | beim Verleih (auch ganze Gruppen: eine Mail je Vorgang) |
| Rückgabe bald fällig | Entleiher | täglich ab `DailyRunHour`, *n* Tage vor der Fälligkeit (1–14, Voreinstellung 3), einmal je Ausleihe; mehrere Medien einer Person stehen in einer Mail |
| Medium überfällig (Mahnung) | Entleiher | ab dem Tag nach der Fälligkeit; Wiederholung alle *n* Tage (0 = nur einmal, Voreinstellung 7) |
| Übersicht überfälliger Medien | gewählte Empfänger | täglich oder wöchentlich (Wochentag wählbar), nur wenn etwas überfällig ist |
| Vorgemerktes Medium liegt bereit | vormerkende Person | bei der Rückgabe des vorgemerkten Mediums |
| Reservierung im Kalender bestätigt | buchende Person | beim Reservieren (auch Sets) |
| Reservierung storniert | buchende Person | wenn eine **andere** Person storniert oder die Reservierung entfällt (z. B. Medium defekt); eigene Stornos lösen keine Mail an einen selbst aus |
| Konto im AD entfallen, Medien noch ausgeliehen | gewählte Empfänger | Sammelmail täglich oder wöchentlich, solange solche Konten existieren |

* **Warteschlange statt Direktversand.** Jede Mail wird in derselben Transaktion wie das Ereignis eingetragen und danach im Hintergrund versendet. Fällt der SMTP-Server aus, geht nichts verloren: Es gibt bis zu `MaxAttempts` Versuche mit wachsendem Abstand. Unter *Benachrichtigungen* → *Gesendete Mails* sehen die Bibliotheksadmins Status und Fehlertext (z. B. `550 Mailbox unavailable`) und können fehlgeschlagene Mails *Erneut senden* oder *Abbrechen*. Erinnerungen und Mahnungen werden je Ausleihe und Tag nur **einmal** eingereiht (kein Doppelversand nach Neustart).
* **Testmail.** *Testmail senden* schickt eine Probe an eine frei gewählte Adresse (höchstens 5 je 10 Minuten und Person), um Server und Absender zu prüfen, bevor man Ereignisse einschaltet.
* **Wer bekommt keine Mail?** Konten ohne Adresse (weder im AD noch zugeordnet), Konten mit gesetzter Sperre *keine Benachrichtigungen* (Benutzerverwaltung) und deaktivierte Konten. Ungültige Adressen werden schon beim Eintragen abgelehnt.
* **Inhalt.** Reiner Text, kurz gehalten. Medientitel und Fristen stehen drin, **keine** Klassen- oder Leistungsdaten. Name und Adresse werden gegen Zeilenumbrüche in Kopfzeilen abgesichert. Die Adresse der Bibliothek (`Mail.BaseUrl`) steht am Ende.
* **Betriebsarten.** `Off`: es wird nichts eingereiht. `Pickup`: statt zu senden werden `.eml`-Dateien in `Mail.PickupDirectory` geschrieben (im Windows-Test `C:\Bibliothek\mail-out`, mit Outlook oder Mail-Programm zu öffnen). `Smtp`: Versand über Ihren Mailserver (Port 587 mit STARTTLS oder Port 25). Beispiel:

```json
"Mail": { "Mode": "Smtp", "Host": "mail.schule.example", "Port": 587, "Security": "StartTls",
          "User": "bibliothek@schule.example", "PasswordEnv": "BIBLIOTHEK_SMTP_PASSWORD",
          "From": "bibliothek@schule.example", "FromName": "Bibliothek",
          "BaseUrl": "https://bibliothek.schule.example/" }
```
Das SMTP-Kennwort tragen Sie in `/etc/sam/sam.env` als Zeile `BIBLIOTHEK_SMTP_PASSWORD=…` ein (Rechte 0600) und starten den Dienst neu. Beim Start prüft die Anwendung die Mail-Konfiguration; bei Fehlern (z. B. ungültiger Absender) meldet sie das und startet nicht. *Testmail senden* prüft die Verbindung.

## Benutzerverwaltung

Menüpunkt *Benutzer* (Bibliotheksadmins und Schulträger). Ein Klick auf einen **Namen** klappt seine **aktuellen Ausleihen** auf: Medium (mit Nummer und ggf. Gruppe), **ausgegeben von** und **am**, **fällig am** mit **Restzeit** und die bisherigen Verlängerungen. Wer Ausleihen verwalten darf, verlängert dort direkt – um die Leihfrist des Mediums („+ 28 Tage“, ab heute bzw. ab der bisherigen Fälligkeit) oder auf ein gewähltes Datum (heute bis ein Jahr; ein späteres Datum zählt als Verlängerung, die Höchstzahl der Schule gilt hier nicht). Erinnerungs-Mails gelten danach für die neue Fälligkeit. Die Konten selbst kommen aus dem AD; hier ergänzt man, was dort fehlt. Liste mit Suche und Seiten; Kacheln und Filter zeigen alle Konten, **ohne Mail-Adresse**, **nicht mehr im AD**, **mit Ausleihen** und **deaktivierte**.
* *Bearbeiten:* **Mail-Adresse zuordnen** (hat Vorrang vor der Adresse aus dem AD; typisch für Schüler ohne AD-Adresse oder für Eltern-/Dienstadressen) und *keine automatischen Benachrichtigungen an dieses Konto*.
* **CSV-Import** von Adressen: erste Zeile = Überschriften, benötigt die Spalten `Benutzername` (auch `Konto`, `Anmeldename`, `sAMAccountName`) und `E-Mail` (auch `Mail`); Trennzeichen `;` oder `,`, UTF-8 oder Windows-1252. Der **Probelauf** zeigt vorab, wie viele Adressen übernommen werden, welche Konten unbekannt sind und welche Zeilen Fehler haben (mit Zeilennummer); übernommen wird nur nach Bestätigung. Unbekannte Konten und andere Schulen werden nie angelegt oder verändert.
* *Löschen:* nur für Konten ohne offene Ausleihe, die im AD fehlen oder deaktiviert sind (siehe [„Abgleich und Bereinigung“](04-anmeldung-benutzer-rechte.md#abgleich-und-bereinigung)). Aktive Konten lassen sich nicht löschen.

## Statistik und Berichte

Menüpunkt *Statistik* (Recht *Statistiken ansehen*; Voreinstellung: alle Lehrkräfte). Der Schulträger sieht alle Schulen oder wählt eine (und bekommt zusätzlich den **Vergleich der Schulen**). Zeitraum: letzte 3/6/12/24 Monate, Kalenderjahr, letztes Kalenderjahr oder eigener Zeitraum (höchstens 1830 Tage; Voreinstellung 12 Monate). Alle Zeiten gelten in **Europe/Berlin**.
* **Kennzahlen:** Medien im Bestand (davon defekt), zurzeit ausgeliehen (davon überfällig), Ausleihen und Rückgaben im Zeitraum, durchschnittliche Leihdauer und verspätete Rückgaben, Entleiher im Zeitraum, Verlängerungen, offene Vormerkungen, Kalender-Reservierungen mit Gerätestunden.
* **Diagramme:** Ausleihen und Rückgaben je Monat (Linien), Kalender-Reservierungen je Monat (Säulen), Ausleihen nach Grundart, meistausgeliehene Medien, beliebte Kategorien, meistgebuchte Geräte. Jede Grafik hat eine **Wertetabelle** (aufklappbar), Fadenkreuz/Tooltip bei Mauszeiger oder Pfeiltasten, Legende und eine Dunkelmodus-Variante; auf dem Handy passt sich die Breite an.
* **Hinweise (Kästen oben):** Konten ohne AD-Eintrag mit Ausleihen (mit Namen nur für Personen mit *Ausleihe und Rückgabe*), Konten, die auf die Löschung warten, fehlgeschlagene Mails der letzten 14 Tage (Bibliotheksadmins) und eine Warnung des Abgleichs (z. B. Schutzgrenze ausgelöst; nur Schulträger).
* **CSV-Export** (`;`, UTF-8 mit BOM für Excel, Formel-Injektion abgesichert, Eintrag im Protokoll): Verlauf, Grundarten, Meistausgeliehen, Ausleihen und **Überfällige** (die beiden letzten enthalten Namen und erfordern *Ausleihe und Rückgabe*).
* **Datenschutz und Grenzen:** Kennzahlen und Ranglisten enthalten keine Personen. Entleiher zurückgegebener Ausleihen werden nach `AnonymizeReturnedLoansAfterDays` (365) anonymisiert; die **Zahlen bleiben**, nur die Namen verschwinden. **Reservierungen** werden nach `Library.Booking.KeepDays` (180 Tage) aufgeräumt, die Kalender-Statistik reicht daher höchstens so weit zurück; das steht auch an der Grafik.

## Inventarnummer-Suche und Umsetzen

Die *Inventarnummer-Suche* zeigt, zu welcher Schule ein Medium gehört; Details (Entleiher, Fristen) sieht nur die eigene Schule. Der Schulträger kann nicht ausgeliehene Medien einer anderen Schule zuordnen („umsetzen“); die Nummer bleibt erhalten (Gruppenzugehörigkeit nicht: beim Umsetzen wird das Medium aus seiner Gruppe gelöst).

---

[← Katalogdaten und Titelbilder](07-katalogdaten.md) · [Dokumentation](../index.md) · [Einstellungen und Erscheinungsbild →](09-einstellungen.md)
