# S.A.M. – Dokumentation

S.A.M. (Schul-Ausleih- und Medienverwaltung) ist eine Webanwendung, mit der ein Schulträger die Medien seiner Schulen zentral verwaltet. Diese Dokumentation beschreibt die jeweils aktuelle Version im Repository (Datei `VERSION`). Die installierte Version steht in der Fußzeile jeder Seite, auch auf der Anmeldeseite. Eine Kurzfassung steht in der [README](../README.md).

Die Dokumentation besteht aus zwei Teilen: dem **Handbuch** (installieren, einrichten, bedienen und betreiben; ein Kapitel je Datei im Ordner `handbuch/`) und der **[technischen Referenz](Dokumentation.md)** (alle Funktionen, Einstellungen, Routen und das Datenbankschema; Ordner `referenz/`).

**Wer liest was?**

| Sie sind … | Lesen Sie … |
|---|---|
| Schülerin oder Schüler | im Kapitel [Bedienung im Alltag](handbuch/05-bedienung.md) die Abschnitte [Stöbern](handbuch/05-bedienung.md#stöbern) und [Stöbern ohne Anmeldung im Schulnetz](handbuch/05-bedienung.md#stöbern-ohne-anmeldung-im-schulnetz) |
| Lehrkraft oder Mitglied eines Ausleihteams | [Bedienung im Alltag](handbuch/05-bedienung.md) und [Bestand pflegen](handbuch/06-bestand.md) |
| Bibliotheksadmin einer Schule | zusätzlich [Katalogdaten und Titelbilder](handbuch/07-katalogdaten.md), [Verwaltung durch Bibliotheksadmins und Schulträger](handbuch/08-verwaltung.md) und im Kapitel [Anmeldung, Benutzer und Rechte](handbuch/04-anmeldung-benutzer-rechte.md) den Abschnitt [Rechte und Bibliotheksadmins](handbuch/04-anmeldung-benutzer-rechte.md#rechte-und-bibliotheksadmins) |
| Schulträger-Administration | alle Kapitel, besonders [Installation und Inbetriebnahme](handbuch/02-installation.md), [Anmeldung, Benutzer und Rechte](handbuch/04-anmeldung-benutzer-rechte.md) und [Einstellungen und Erscheinungsbild](handbuch/09-einstellungen.md) |
| Serveradministration | [Installation und Inbetriebnahme](handbuch/02-installation.md), [Updates aus GitHub](handbuch/03-updates.md), [Sicherung und Wiederherstellung](handbuch/10-sicherung.md), [Betrieb und Sicherheit](handbuch/11-betrieb.md) und [Fehlersuche](handbuch/12-fehlersuche.md) |
| Entwicklerin oder Entwickler | [Für Entwickler](handbuch/13-entwickler.md) und die [technische Referenz](Dokumentation.md) |

**Schreibweisen:** *Kursiv* stehen Menüpunkte, Schaltflächen und Seitennamen; Pfeile zeigen den Weg durch die Menüs, etwa *Schulträger → Schulen*. In `Festbreite` stehen Befehle, Dateien, Pfade und Einstellungsschlüssel wie `Mail.Mode`.

## Handbuch

1. **[Überblick](handbuch/01-ueberblick.md)** – Was S.A.M. ist, Begriffe, Rollen, Funktionen und Architektur
   * [Was S.A.M. ist](handbuch/01-ueberblick.md#was-sam-ist)
   * [Begriffe](handbuch/01-ueberblick.md#begriffe)
   * [Rollen im Überblick](handbuch/01-ueberblick.md#rollen-im-überblick)
   * [Funktionen im Überblick](handbuch/01-ueberblick.md#funktionen-im-überblick)
   * [Architektur](handbuch/01-ueberblick.md#architektur)
2. **[Installation und Inbetriebnahme](handbuch/02-installation.md)** – Voraussetzungen, Installation unter Ubuntu, Einrichtungskonto, erste Schritte, Windows-Testinstallation, Deinstallation
   * [Voraussetzungen](handbuch/02-installation.md#voraussetzungen)
   * [Installation mit dem Debian-Paket (Ubuntu 24.04, der übliche Weg)](handbuch/02-installation.md#installation-mit-dem-debian-paket-ubuntu-2404-der-übliche-weg)
   * [Installation mit install.sh (ZIP-Paket oder Quellcode; Linux ohne dpkg)](handbuch/02-installation.md#installation-mit-installsh-zip-paket-oder-quellcode-linux-ohne-dpkg)
   * [Temporäres Einrichtungskonto](handbuch/02-installation.md#temporäres-einrichtungskonto)
   * [Erste Schritte nach der Installation](handbuch/02-installation.md#erste-schritte-nach-der-installation)
   * [Windows-Testinstallation](handbuch/02-installation.md#windows-testinstallation)
   * [Deinstallation (Linux)](handbuch/02-installation.md#deinstallation-linux)
3. **[Updates aus GitHub](handbuch/03-updates.md)** – Updates einrichten, Ablauf einer Installation, Sicherheit der Updates
   * [Updates einrichten](handbuch/03-updates.md#updates-einrichten)
   * [Ablauf einer Installation](handbuch/03-updates.md#ablauf-einer-installation)
   * [Sicherheit der Updates](handbuch/03-updates.md#sicherheit-der-updates)
   * [Updates unter Windows](handbuch/03-updates.md#updates-unter-windows)
4. **[Anmeldung, Benutzer und Rechte](handbuch/04-anmeldung-benutzer-rechte.md)** – Lokale Konten, Active Directory, Schulträger-Administratoren, Rechte, Notfallzugang
   * [Lokale Benutzerkonten](handbuch/04-anmeldung-benutzer-rechte.md#lokale-benutzerkonten)
   * [Active Directory](handbuch/04-anmeldung-benutzer-rechte.md#active-directory)
   * [Verzeichnis-Browser: OUs, Gruppen und Konten auswählen](handbuch/04-anmeldung-benutzer-rechte.md#verzeichnis-browser-ous-gruppen-und-konten-auswählen)
   * [Schulträger-Administratoren aus dem AD verwalten](handbuch/04-anmeldung-benutzer-rechte.md#schulträger-administratoren-aus-dem-ad-verwalten)
   * [Rechte und Bibliotheksadmins](handbuch/04-anmeldung-benutzer-rechte.md#rechte-und-bibliotheksadmins)
   * [Notfallzugang](handbuch/04-anmeldung-benutzer-rechte.md#notfallzugang)
   * [Mehrere Domänencontroller](handbuch/04-anmeldung-benutzer-rechte.md#mehrere-domänencontroller)
   * [Warnung bei fehlendem oder unerreichbarem AD](handbuch/04-anmeldung-benutzer-rechte.md#warnung-bei-fehlendem-oder-unerreichbarem-ad)
5. **[Bedienung im Alltag](handbuch/05-bedienung.md)** – Stöbern, Ausleihe und Rückgabe, Kalender, Gruppen reservieren
   * [Navigation](handbuch/05-bedienung.md#navigation)
   * [Stöbern](handbuch/05-bedienung.md#stöbern)
   * [Stöbern ohne Anmeldung im Schulnetz](handbuch/05-bedienung.md#stöbern-ohne-anmeldung-im-schulnetz)
   * [Karten und Exemplare](handbuch/05-bedienung.md#karten-und-exemplare)
   * [Ausleihe & Rückgabe (Lehrkräfte)](handbuch/05-bedienung.md#ausleihe--rückgabe-lehrkräfte)
   * [Kalender (Lehrkräfte)](handbuch/05-bedienung.md#kalender-lehrkräfte)
   * [Gruppen (Sets) reservieren](handbuch/05-bedienung.md#gruppen-sets-reservieren)
6. **[Bestand pflegen](handbuch/06-bestand.md)** – Bestand, Kategorien, Gruppen, CSV-Import und -Export, Etiketten, Schäden
   * [Bestand](handbuch/06-bestand.md#bestand)
   * [Ausleihbar und reservierbar](handbuch/06-bestand.md#ausleihbar-und-reservierbar)
   * [Kategorien](handbuch/06-bestand.md#kategorien)
   * [Gruppen (Sets)](handbuch/06-bestand.md#gruppen-sets)
   * [CSV-Import/-Export](handbuch/06-bestand.md#csv-import-export)
   * [Etiketten](handbuch/06-bestand.md#etiketten)
   * [Schadenarten und Schäden](handbuch/06-bestand.md#schadenarten-und-schäden)
7. **[Katalogdaten und Titelbilder](handbuch/07-katalogdaten.md)** – Katalogquellen, Titelbilder, gemeinsame Katalogsätze, Metadaten-Manager
   * [Katalogisierung mit Katalogdaten (SRU / Z39.50)](handbuch/07-katalogdaten.md#katalogisierung-mit-katalogdaten-sru--z3950)
   * [Titelbilder](handbuch/07-katalogdaten.md#titelbilder)
   * [Amazon (nur Cover)](handbuch/07-katalogdaten.md#amazon-nur-cover)
   * [Bildauswahl bei der Katalogisierung](handbuch/07-katalogdaten.md#bildauswahl-bei-der-katalogisierung)
   * [Optional: Google-Bildersuche (nur mit eigenem Schlüssel)](handbuch/07-katalogdaten.md#optional-google-bildersuche-nur-mit-eigenem-schlüssel)
   * [Einheitliche Bildgröße](handbuch/07-katalogdaten.md#einheitliche-bildgröße)
   * [Katalogdaten nur einmal – Katalogsätze und Zwischenspeicher](handbuch/07-katalogdaten.md#katalogdaten-nur-einmal--katalogsätze-und-zwischenspeicher)
   * [Änderungen an gemeinsamen Katalogdaten bestätigen](handbuch/07-katalogdaten.md#änderungen-an-gemeinsamen-katalogdaten-bestätigen)
   * [Metadaten-Manager: Katalogdaten abgleichen und Zusammenfassungen erfassen](handbuch/07-katalogdaten.md#metadaten-manager-katalogdaten-abgleichen-und-zusammenfassungen-erfassen)
8. **[Verwaltung durch Bibliotheksadmins und Schulträger](handbuch/08-verwaltung.md)** – Grundarten, Geräte-Import, Inventarnummern, Etiketten-Layouts, Benachrichtigungen, Statistik
   * [Grundarten und Leihfristen](handbuch/08-verwaltung.md#grundarten-und-leihfristen)
   * [Grundarten anlegen, bearbeiten und löschen](handbuch/08-verwaltung.md#grundarten-anlegen-bearbeiten-und-löschen)
   * [Geräte-Import (Excel)](handbuch/08-verwaltung.md#geräte-import-excel)
   * [Inventarnummern nach Muster](handbuch/08-verwaltung.md#inventarnummern-nach-muster)
   * [Weitere Nummernkreise](handbuch/08-verwaltung.md#weitere-nummernkreise)
   * [Etiketten-Layouts anlegen (Schulträger)](handbuch/08-verwaltung.md#etiketten-layouts-anlegen-schulträger)
   * [Variablen in Etiketten-Layouts](handbuch/08-verwaltung.md#variablen-in-etiketten-layouts)
   * [Benachrichtigungen per E-Mail](handbuch/08-verwaltung.md#benachrichtigungen-per-e-mail)
   * [Benutzerverwaltung](handbuch/08-verwaltung.md#benutzerverwaltung)
   * [Statistik und Berichte](handbuch/08-verwaltung.md#statistik-und-berichte)
   * [Inventarnummer-Suche und Umsetzen](handbuch/08-verwaltung.md#inventarnummer-suche-und-umsetzen)
9. **[Einstellungen und Erscheinungsbild](handbuch/09-einstellungen.md)** – Alle Einstellungen der Oberfläche, Erscheinungsbild und altersgerechte Darstellung
   * [Einstellungen](handbuch/09-einstellungen.md#einstellungen)
   * [Erscheinungsbild](handbuch/09-einstellungen.md#erscheinungsbild)
10. **[Sicherung und Wiederherstellung](handbuch/10-sicherung.md)** – Sicherung je Schule, automatische Gesamtsicherung, Wiederherstellung
   * [Sicherung je Schule](handbuch/10-sicherung.md#sicherung-je-schule)
   * [Automatische Sicherung](handbuch/10-sicherung.md#automatische-sicherung)
11. **[Betrieb und Sicherheit](handbuch/11-betrieb.md)** – Kommandozeile, Betrieb und Wartung, Sicherheit und Datenschutz
   * [Programm und Kommandozeile](handbuch/11-betrieb.md#programm-und-kommandozeile)
   * [Betrieb](handbuch/11-betrieb.md#betrieb)
   * [Sicherheit und Datenschutz](handbuch/11-betrieb.md#sicherheit-und-datenschutz)
12. **[Fehlersuche](handbuch/12-fehlersuche.md)** – Typische Probleme und ihre Behebung
13. **[Für Entwickler](handbuch/13-entwickler.md)** – Programm bauen, Version veröffentlichen, Projektstruktur, Teststatus
   * [Programm bauen](handbuch/13-entwickler.md#programm-bauen)
   * [Eine Version veröffentlichen](handbuch/13-entwickler.md#eine-version-veröffentlichen)
   * [Projektstruktur](handbuch/13-entwickler.md#projektstruktur)
   * [Teststatus](handbuch/13-entwickler.md#teststatus)

## Technische Referenz

Die [technische Referenz](Dokumentation.md) beschreibt alle Funktionen, Parameter, Einstellungen, Routen der Schnittstelle und das Datenbankschema. Sie ist für alle gedacht, die genau wissen müssen, was das Programm tut.

## Weitere Dokumente

* [README](../README.md): Kurzfassung für Anwender mit Funktionen und Installation
* [Änderungsverlauf](../CHANGELOG.md): was sich in welcher Version geändert hat
