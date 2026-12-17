# Überblick

[Dokumentation](../index.md) · [Installation und Inbetriebnahme →](02-installation.md)

**Auf dieser Seite:** [Was S.A.M. ist](#was-sam-ist) · [Begriffe](#begriffe) · [Rollen im Überblick](#rollen-im-überblick) · [Funktionen im Überblick](#funktionen-im-überblick) · [Architektur](#architektur)

## Was S.A.M. ist

S.A.M. ist ein eigenständiges Programm (`sam`, geschrieben in Rust) mit einer Weboberfläche und der Datenbank PostgreSQL 16. Es verwaltet die Medien mehrerer Schulen zentral: Bücher, Zeitschriften, CDs, Tablets und Arbeitsmittel sowie beliebige weitere Gerätearten, die der Schulträger selbst festlegt. Benutzer kommen aus dem Active Directory, sind lokale Konten, die der Schulträger in der Oberfläche anlegt, oder beides.

Der Produktivbetrieb ist für Ubuntu 24.04 LTS vorgesehen. Zum Ausprobieren gibt es einen Installer für Windows.

Jede Schule sieht und verwaltet nur ihren eigenen Bestand. Die Inventarnummer ist im ganzen Schulträger eindeutig; jede Lehrkraft kann sie schulübergreifend nachschlagen.

**Technische Namen:** Programm, Dienst, Dienstbenutzer und Pfade heißen `sam` (zum Beispiel `/opt/sam`, `/etc/sam/sam.env`, `/var/lib/sam`). Datenbank und Datenbankbenutzer heißen `bibliothek`, die Umgebungsvariablen beginnen mit `BIBLIOTHEK_`, und unter Windows liegt die Installation in `C:\Bibliothek`.

## Begriffe

| Begriff | Bedeutung |
|---|---|
| Schulträger | Der Träger aller Schulen, der S.A.M. betreibt. Seine Administration (Rolle *Schulträger-Administration*) darf alles. |
| Schule (Mandant) | Eine Schule mit eigenem Bestand, eigenen Rechten und eigenem Erscheinungsbild. Eine Schule sieht die Daten anderer Schulen nicht. |
| Grundart | Die Art eines Mediums: Buch, Zeitschrift, CD, Tablet, Arbeitsmittel oder eine vom Schulträger angelegte wie *Beamer*. Sie bestimmt Leihfrist, Nummernmuster und Schadenarten. |
| Medium, Exemplar | Ein einzelnes Stück im Bestand mit eigener Inventarnummer. |
| Katalogsatz | Titel, Autor, ISBN, Beschreibung und Titelbild eines Werks. Sie stehen in der Datenbank nur einmal; die Exemplare der Schulen verweisen darauf. |
| Kategorie | Eine frei benannte Einteilung der Medien einer Schule. Sie kann eine eigene Leihfrist haben. |
| Gruppe (Set) | Mehrere Medien, die zusammen verliehen und reserviert werden, zum Beispiel ein Tablet-Koffer. Ein Medium gehört zu höchstens einer Gruppe. |
| Ausleihbar, reservierbar | Zwei unabhängige Häkchen am Medium: Ausleihen und Vormerken einerseits, stundenweises Reservieren im Kalender andererseits. |
| Inventarnummer | Die schulträgerweit eindeutige Nummer eines Mediums, vergeben nach einem Muster je Grundart (zum Beispiel `TA24-0001`). |
| Bibliotheksadmin | Eine vom Schulträger ernannte Person mit allen Rechten ihrer Schule, die Rechte an andere vergibt. |
| Einrichtungskonto | Das temporäre lokale Konto `einrichtung` für die erste Einrichtung nach einer Neuinstallation. |
| Notfallzugang | Ein zeitlich begrenzter Zugang für die Schulträger-Administration, wenn das Active Directory nicht erreichbar ist. |

## Rollen im Überblick

| Rolle | Woher | Darf in der Voreinstellung |
|---|---|---|
| Gast | Gerät im Netz einer Schule, die *Stöbern ohne Anmeldung* eingeschaltet hat | nur stöbern, und nur Medien aus dafür freigegebenen Gruppen |
| Benutzer (Schülerin, Schüler) | Konto in der AD-OU einer Schule, oder lokales Konto | stöbern, Katalog, eigene Ausleihen, verlängern, vormerken |
| Lehrkraft | Mitglied der Lehrkräfte-Gruppe oder -OU der Schule, oder lokales Konto mit der Rolle *Lehrkraft* | zusätzlich, was die Schule vergibt; in neuen Schulen haben alle Lehrkräfte die Rechte *Bestand ansehen*, *Medien pflegen*, *Kategorien*, *Gruppen*, *Ausleihe*, *Im Kalender reservieren* und *Statistiken ansehen* |
| Bibliotheksadmin | von der Schulträger-Administration ernannt | alle Rechte der Schule und das Vergeben der übrigen Rechte |
| Schulträger-Administration | AD-Gruppe oder AD-Konten, oder lokales Konto mit der Rolle *Schulträger-Administration* | alles, in allen Schulen |

Die Rolle kommt aus dem Active Directory oder vom Konto und ist grob. Was jemand in seiner Schule tatsächlich darf, bestimmen die Rechte (Abschnitt [„Rechte und Bibliotheksadmins“](04-anmeldung-benutzer-rechte.md#rechte-und-bibliotheksadmins)). Dazu kommen zwei zeitlich begrenzte Zugänge für die Schulträger-Administration: das *Einrichtungskonto* und der *Notfallzugang*.

## Funktionen im Überblick

* **Öffentlicher Bereich (nach Anmeldung; Stöbern im Schulnetz auch ohne):** *Virtuelle Bibliothek* zum Stöbern (Neuzugänge, Beliebtes, Zufallsfunde, Kategorien, Titelbilder), Katalog, eigene Ausleihen, Verlängern, Vormerken.
* **Lehrkräfte (und alle, denen die Schule entsprechende Rechte gibt):** Ausleihe und Rückgabe (Barcode-Scanner), Bestandspflege mit **Katalogdaten aus SRU-/Z39.50-Servern** und **Titelbildern**, CSV-Import/-Export, Etikettendruck, Vormerkungen, Übersicht der überfälligen Medien, **Kalender zum stundenweisen Reservieren von Geräten und Medien**, **Kategorien** und **Gruppen (Sets)**, die in einem Zug an eine Klasse verliehen, zurückgenommen und **als Ganzes im Kalender reserviert** werden (z. B. ein Tablet-Koffer mit 16 Geräten).
* **Rechte je Schule:** Der Schulträger bestimmt je Schule **Bibliotheksadmins**. Diese vergeben die einzelnen Rechte (Bestand ansehen/pflegen, Kategorien, Gruppen, Ausleihe, Reservieren, fremde Reservierungen stornieren) an einzelne Personen, **Benutzergruppen** der Schule, AD-Gruppen oder alle Lehrkräfte – ohne Zutun des Schulträgers.
* **Schulträger-Administration:** Schulen (Mandanten) anlegen, **Bibliotheksadmins je Schule festlegen**, AD-Zuordnung, Medien zwischen Schulen umsetzen, **Muster für Inventarnummern** je Grundart (z. B. `TA24-0001` = Tablet, Anschaffungsjahr 2024), Protokoll. Schulträger-Administratoren lassen sich aus dem AD verwalten (*Schulträger → Administratoren*: **AD-Sicherheitsgruppe** oder **einzelne AD-Konten**, mit Suche im AD).
* **Verwaltung und Auswertung:** weitere **Nummernkreise** für Inventarnummern, **E-Mail-Benachrichtigungen** zu Ereignissen (je Schule von den Bibliotheksadmins eingestellt: welches Ereignis, an wen), **Benutzerverwaltung** (Mail-Adressen zuordnen, Konten ohne AD-Eintrag), **Statistik und Berichte** (Kennzahlen, Verläufe, Ranglisten, CSV-Export) und die **automatische Bereinigung** von Konten, die im AD nicht mehr existieren (nie mit offenen Ausleihen; die Meldung dazu steht in der Statistik und auf der Übersicht). Die Übersicht bietet Schnellzugriffe, „Das braucht Aufmerksamkeit“, Heute, Bestand und bei Schulträgern einen Überblick je Schule; die Navigation hat ein Menü für schmale Bildschirme.
* **Erscheinungsbild:** buntes, kindgerechtes Erscheinungsbild in den Farben der Stadt Brandenburg an der Havel, **Logo und Akzentfarbe je Schule**, **altersgerechte Darstellung** je Schule (Grundschule verspielt mit großer Schrift, Oberschule bunt, Oberstufe sachlich mit „Sie“; Altersstufen im Mandanten, Umschalter bei mehreren Stufen). Die Programmversion steht in der Fußzeile jeder Seite (auch auf der Anmeldeseite); sie stammt aus der Datei `VERSION` und kommt mit `GET /api/branding` (Feld `version`) in den Browser.
* **Stöbern:** Themen-Kacheln, Regale, Suchvorschläge beim Tippen, Ergebnisse mit Filtern am Rand, ausführliche Titelseite mit Schlagwörtern und ähnlichen Titeln, „du“ für Schülerinnen und Schüler; die Suche erfasst auch Schlagwörter und Klappentext. Der Detaildialog eines Titels zeigt **eine Zeile je Schule und Standort** („26 von 30 verfügbar“, wie viele ausgeliehen sind samt **frühester Rückgabe**, wie viele nicht ausleihbar sind; keine Inventarnummern), und alle Titelbilder haben überall dieselbe Größe. **Stöbern ohne Anmeldung im Schulnetz:** Der Schulträger trägt je Schule ihre Netze ein (z. B. `10.20.0.0/16`), die Bibliotheksadmins schalten es ein oder aus (*Meine Schule → Stöbern ohne Anmeldung*), und in *Gruppen & Sets* legt der Haken **„Im Stöbern ohne Anmeldung zeigen“** fest, welche Medien Gäste sehen.
* **Grundarten:** Neben Buch, Zeitschrift, CD, Tablet und Arbeitsmittel legt der Schulträger unter *Schulträger → Grundarten* eigene an (z. B. *Beamer*, *Laptopwagen*, *Dokumentenkamera*), mit Bezeichnung (Einzahl/Mehrzahl), Symbol, Beschriftung des Herstellerfeldes, **Leihfrist je Grundart und Abweichung je Schule**, Nummernmuster, dem Haken **„nur der Schulträger legt an“** und der Wahl, **von welcher Art die Schadenarten übernommen werden**. Es gibt keine „eingebauten“ Grundarten; alle sind bearbeitbar. Die Angabe „Gerätename = Inventarnummer“ ist eine Eigenschaft der Grundart.
* **Geräte-Import (Excel)** für Tablets und andere Geräte ohne AD-Konto (Assistent mit Spaltenzuordnung, Probelauf und Übernahme).
* **Ausleihbar und reservierbar sind getrennt:** *Ausleihbar* heißt, das Medium darf ausgeliehen (Scan an der Ausleihe, Gruppen-Ausleihe) und vorgemerkt werden; *reservierbar* heißt, es lässt sich im Kalender stundenweise reservieren. Beides sind **zwei Häkchen** am Medium, die unabhängig voneinander gelten; **neue Medien haben keines der beiden Häkchen**. Im Bestand gibt es dazu Kennzeichen, Filter und die Sammelaktion *Freigaben …* (Abschnitt [„Ausleihbar und reservierbar“](06-bestand.md#ausleihbar-und-reservierbar)).
* **Löschen im Bestand:** je Zeile die Schaltfläche **Löschen** und für angekreuzte Medien **Auswahl löschen …**, jeweils mit Rückfrage, für alle mit dem Recht *Medien pflegen* und für die Schulträger-Administration. **Geschützt** sind Medien mit Ausleihhistorie (auch eine offene Ausleihe); sie werden übersprungen und mit Grund aufgelistet – dort bleibt nur *ausgesondert*.
* **Etiketten-Layouts:** Der Schulträger legt unter *Schulträger → Etiketten-Layouts* Layouts für den Etikettendruck an: Bogen (Raster auf A4, A5, Letter oder eigenem Papier) oder Rolle, **Maße in Millimetern** (Etikett, Rand, Spalten, Zeilen, Abstände), frei platzierbare **Text-, Barcode-, Linien- und Rahmen-Elemente** mit **Variablen** wie `{invNo}`, `{title}`, `{tenantName}`, `{location}` (Zusätze `|upper`, `|lower`, `|max:30`), Vorlagen für gängige Formate, Testdruck und einen Standard. Beim Drucken im Bestand wählt man Layout, Anzahl je Medium und Startposition auf dem Bogen.
* **Schadenmatrix:** Die Bibliotheksadmins legen je Schule fest, welche Schäden es bei welcher Grundart geben kann (z. B. „Einband beschädigt“ bei Büchern, „Display gesprungen“ bei Tablets); am einzelnen Exemplar werden die zutreffenden Schäden **per Häkchen** gesetzt, auch direkt nach der Rückgabe.
* **Katalogdaten und Titelbilder:** Titel, Autor, ISBN, Beschreibung und Bild eines Werks stehen in der Datenbank nur **einmal** (Katalogsatz); die Exemplare der Schulen verweisen darauf. Ändert eine Schule Katalogdaten, die auch Exemplare **anderer Schulen** verwenden, wird die Änderung nur vorgeschlagen und gilt erst, wenn ein Bibliotheksadmin einer dieser Schulen sie bestätigt (*Medien → Änderungsvorschläge*). Alle Titelbilder haben dieselbe Größe (Standard 400 × 600 Pixel, Hochformat). Die Bildauswahl bietet **mehrere Vorschläge** aus **Open Library**, **Google Books** und **Amazon** (nur Cover) an, ohne Zugangsschlüssel; die Google-Bildersuche ist optional und standardmäßig aus. Die Katalogsuche hat die Quellen SRU, Z39.50, **Open Library** und **Google Books** und eine **Sammelsuche „Alle Quellen (zusammengeführt)“**. Abgerufene und erfasste Katalogdaten werden zwischengespeichert, damit Titel nicht erneut eingegeben werden müssen. Der **Koha-Import** ist ein eigenes Werkzeug und **nicht Teil** von S.A.M. (eigenes Paket `Koha-Import`).
* **Metadaten-Manager** (*Medien → Metadaten-Manager*): gleicht die gemeinsamen Katalogdaten regelmäßig mit Open Library und Google Books ab (optional je Grundart: Buch, Zeitschrift, CD), zeigt **Unterschiede einzeln** an und macht aus gewählten Angaben einen **Vorschlag, den alle Schulen bestätigen müssen, die den Titel besitzen** (die **Schulträger-Administration übernimmt Angaben dagegen sofort, ohne Zustimmung der Schulen**). **Zusammenfassungen (Klappentexte)** werden im Feld *Zusammenfassung / Klappentext* erfasst und vom Abgleich nachgeliefert. Der Reiter **Titelbilder** bietet Cover- und Bildersuche für die gemeinsamen Katalogsätze (Titel ohne Bild, Bildvorschläge, Hochladen, Cover-Lauf); ein Bild für einen Titel ohne Titelbild gilt sofort, ein vorhandenes Titelbild zu ersetzen müssen alle Schulen mit Exemplaren des Titels bestätigen (die Schulträger-Administration ersetzt es sofort). Der Reiter **Titel bearbeiten** (zuerst sichtbar) ändert Katalogsätze von Hand – Angaben und Titelbild – und holt sich dafür Vorschläge aus den Katalogquellen und Bilder aus derselben Bildersuche. Der *Katalog-Zwischenspeicher* ist ebenfalls ein Reiter des Metadaten-Managers.
* **Sicherung:** **Automatische Sicherung, einstellbar in der Oberfläche** (Schulträger → *Sicherung*): Intervall (alle N Stunden, täglich, wöchentlich), Speicherpfad und **Auswahl der Inhalte** (Stammdaten und Bestand, Ausleihen, Titelbilder, Protokoll, Mail-Warteschlange, Konfiguration), dazu *Jetzt sichern*, Verlauf, Aufbewahrung nach Anzahl, Prüfsummen je Sicherung und `sam restore` zum Zurückspielen (Abschnitt [„Automatische Sicherung“](10-sicherung.md#automatische-sicherung)). Dazu die **Sicherung je Schule mit Revisionen** (*Meine Schule → Sicherung der Schule*: Bibliotheksadmins sichern ihre Schule und spielen sie nach einer Vorschau zurück, ohne andere Schulen zu berühren).
* **AD-Browser für alle Pfad-Felder:** Überall, wo ein Distinguished Name (OU oder AD-Gruppe) eingegeben wird, öffnet **Durchsuchen …** ein Fenster zum Durchklicken des Verzeichnisses (Pfadleiste, Suche, *Auswählen*). Schulträger sehen das ganze Verzeichnis, Bibliotheksadmins nur den Bereich ihrer Schule (Abschnitt [„Verzeichnis-Browser“](04-anmeldung-benutzer-rechte.md#verzeichnis-browser-ous-gruppen-und-konten-auswählen)).
* **Anmeldung und Zugang:** **Lokale Benutzerkonten** – der Schulträger legt bei Bedarf Konten direkt in der Weboberfläche an (*Schulträger → Benutzerkonten*: Anmeldename, Anzeigename, Mail, Rolle Schülerin/Schüler, Lehrkraft oder Schulträger-Administration, Schule, Kennwort erzeugen oder festlegen, zurücksetzen, sperren, löschen); sie melden sich neben AD-Konten an, auch ganz ohne AD. Nach der Erstinstallation gibt es ein **temporäres Einrichtungskonto**. Der **Notfallzugang** für die Schulträger-Administration gilt, wenn das AD nicht erreichbar oder falsch eingestellt ist (auf dem Server mit `sudo sam-admin --rescue-mode` eingeschaltet, zeitlich und auf Netze begrenzt, Anmeldung `notfall` + Einmalcode). **Mehrere Domänencontroller mit Fail-Over** (*Einstellungen → Active Directory*: Liste mit Priorität, Verbindungstest, Zustand) und eine **Warnung**, wenn das AD fehlt oder nicht erreichbar ist.
* **Einstellungen:** Alle Einstellungen stehen in der Datenbank und werden in der Oberfläche bearbeitet (*Schulträger → Einstellungen* und *Datenquellen*); die Datenbank-Angaben stehen in Umgebungsvariablen. Unter *Datenquellen* liegen die **Katalogquellen (SRU, Z39.50, Open Library, Google Books)**, die **Abrufpausen je Dienst** und die **Titelbild-Anbieter**, mit Knopf **„Verbindung testen“**. Das Schulträger-Menü ist in *Schulträger*, *Medienregeln* und *System* gegliedert. **Gruppen haben die Option „Sichtbar“**: nicht sichtbare Gruppen sind reine Funktionsgruppen (ihre Medien erscheinen weder im Stöbern noch im Katalog, die Gruppe nicht im Bestand).
* **Mandantenfähig:** Jede Schule sieht und verwaltet nur ihren Bestand. Die **Inventarnummer ist global eindeutig** (eine Nummer gibt es im ganzen Schulträger nur einmal) und kann von jeder Lehrkraft schulübergreifend nachgeschlagen werden.

## Architektur

```
Browser ──HTTPS──▶ nginx (TLS, HSTS, Rate-Limit)
                      │  http://127.0.0.1:8080
                      ▼
          sam (Rust, tokio/hyper, 8 Worker)  ──LDAPS──▶ Active Directory
                      │  tokio-postgres
                      ▼
               PostgreSQL 16 (Datenbank "bibliothek")
```

* Die Anwendung lauscht nur auf `127.0.0.1`. TLS übernimmt nginx (der Server spricht selbst nur HTTP).
* Frontend: eine Single-Page-Oberfläche ohne externe Ressourcen (Schrift, Skripte und Stile kommen vom eigenen Server; strenge Content-Security-Policy).
* Für Katalogdaten und Titelbilder baut **der Server** (nicht der Browser) ausgehende Verbindungen zu den Katalogdiensten auf (siehe [„Katalogdaten und Titelbilder“](07-katalogdaten.md)). Der Browser lädt Bilder ausschließlich vom eigenen Server (`/api/images/…`); es fließen keine Daten von Benutzern an Dritte.
* Die Mandantentrennung erfolgt in der Anwendungsschicht: Der Mandant wird aus der AD-OU des Benutzers bestimmt, in der Sitzung gespeichert und bei jeder Abfrage erzwungen (nie aus Client-Eingaben).

---

[Dokumentation](../index.md) · [Installation und Inbetriebnahme →](02-installation.md)
