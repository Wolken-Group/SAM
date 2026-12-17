# S.A.M. – Schul-Ausleih- und Medienverwaltung

S.A.M. verwaltet die Medien aller Schulen eines Schulträgers an einer Stelle: Bücher, Zeitschriften, CDs, Tablets und Arbeitsmittel – und beliebige weitere Gerätearten wie Beamer oder Laptopwagen. Die Anwendung läuft im Browser. Schülerinnen, Schüler und Lehrkräfte melden sich mit ihrem Schulkonto aus dem Active Directory an, alternativ mit einem lokalen Konto.

Jede Schule sieht und verwaltet nur ihren eigenen Bestand.

## Was S.A.M. kann

**Schülerinnen und Schüler**

* Im Bestand der Schule stöbern: Neuzugänge, Beliebtes, Themen und eine Suche mit Vorschlägen beim Tippen.
* Eigene Ausleihen ansehen, Bücher selbst verlängern und Medien vormerken.
* Im Schulnetz auch ohne Anmeldung stöbern, wenn die Schule das einschaltet.

**Lehrkräfte und Ausleihteams**

* Ausleihe und Rückgabe mit dem Barcode-Scanner, auch ganze Sets (zum Beispiel ein Tablet-Koffer) in einem Zug an eine Klasse.
* Ein Kalender zum stundenweisen Reservieren von Geräten, Medien und ganzen Sets.
* Bestand pflegen: Medien mit Katalogdaten und Titelbildern aus Bibliothekskatalogen und Online-Diensten erfassen, CSV-Import und -Export, Etiketten drucken, Schäden vermerken.
* Überfällige Medien, Vormerkungen und Statistiken im Blick behalten.

**Bibliotheksadmins einer Schule**

* Rechte an Personen, Benutzergruppen, AD-Gruppen oder alle Lehrkräfte der Schule vergeben, ohne den Schulträger zu fragen.
* E-Mail-Benachrichtigungen einstellen (Ausleihe, Erinnerung, Mahnung, Vormerkung, Reservierung).
* Die eigene Schule sichern und nach einer Vorschau wiederherstellen.

**Schulträger**

* Schulen anlegen, Bibliotheksadmins ernennen, Active Directory anbinden, lokale Konten verwalten.
* Gerätearten, Inventarnummern-Muster und Etiketten-Layouts festlegen; Geräte aus Excel-Listen übernehmen.
* Katalogdaten schulübergreifend pflegen und abgleichen.
* Automatische Sicherung, Wiederherstellung und Updates direkt aus der Oberfläche.

## Voraussetzungen

* **Server:** Ubuntu 24.04 LTS (64 Bit) mit Administratorrechten. Als Richtwert genügen 2 CPU-Kerne, 4 GB Arbeitsspeicher und 20 GB Festplatte für rund 10.000 Schülerinnen und Schüler und 900 Lehrkräfte (geschätzt, nicht gemessen).
* **Internet:** nur während der Installation für die Ubuntu-Paketquellen. Für Katalogdaten und Titelbilder ist ein Zugang optional; ohne ihn lassen sich Medien von Hand oder per CSV erfassen.
* **Active Directory (optional):** mit LDAPS (Port 636) und einem Dienstkonto mit Leserechten. Ohne Active Directory arbeitet S.A.M. mit lokalen Konten.
* **Zertifikat (optional):** ein TLS-Zertifikat für den Servernamen. Ohne eigenes Zertifikat erzeugt die Installation ein selbstsigniertes; der Browser warnt dann.

PostgreSQL 16 und nginx bringt die Installation aus den Ubuntu-Paketquellen mit.

## Installation

Das Debian-Paket `sam_<Version>_amd64.deb` aus dem neuesten [Release](https://github.com/Wolken-Group/SAM/releases) laden, auf den Server kopieren und installieren.

```bash
sudo apt install ./sam_<Version>_amd64.deb
sudo sam-setup --host sam.schultraeger.example
```

`--host` ist der Servername, unter dem S.A.M. erreichbar sein soll. Bei einer Neuinstallation zeigt `sam-setup` am Ende einmalig das Konto **`einrichtung`** mit einem Einmalkennwort. Danach ist S.A.M. unter `https://<Servername>/` erreichbar.

Weitere Optionen von `sam-setup`: `--cert DATEI --key DATEI` für ein eigenes Zertifikat und `--skip-nginx` für einen eigenen Reverse-Proxy.

### Erste Schritte

1. Im Browser als `einrichtung` anmelden und das Einmalkennwort ändern (mindestens 12 Zeichen). Das Konto gilt 7 Tage.
2. Unter *Schulträger → Benutzerkonten* ein eigenes Konto mit der Rolle *Schulträger-Administration* anlegen und sich damit anmelden. Dabei schließt sich das Einrichtungskonto von selbst. Mit Active Directory legen Sie stattdessen unter *Einstellungen → Active Directory* die Anbindung an und tragen unter *Administratoren* die AD-Gruppe oder AD-Konten der Administratoren ein.
3. Unter *Schulträger → Schulen* die erste Schule anlegen.
4. Für die Schule einen Bibliotheksadmin ernennen: Schule wählen, *Rechte & Benutzergruppen*, *Bibliotheksadmin ernennen*.
5. Medien erfassen: *Bestand → Neues Medium*. Zu einer ISBN sucht S.A.M. Katalogdaten und Titelbild, Sie übernehmen den passenden Treffer. Viele Medien auf einmal kommen per CSV-Import hinein.

### Zum Ausprobieren unter Windows

Das Paket `sam-<Version>-windows-x86_64.zip` aus dem Release entpacken und `Install-Windows.cmd` doppelklicken. Der Installer richtet S.A.M. und, falls nötig, PostgreSQL 16 ein und zeigt am Ende das Einmalkennwort des Kontos `einrichtung`. S.A.M. läuft dann in einem Konsolenfenster unter `http://127.0.0.1:8080/`, E-Mails werden als Dateien abgelegt. Diese Installation ist nur zum Testen gedacht, nicht für den Produktivbetrieb.

## Aktualisieren

* **In der Oberfläche:** *Schulträger → Updates* prüft die Releases bei GitHub, sichert die Datenbank, installiert die neue Version und kehrt bei einem Fehler zur vorherigen zurück.
* **Von Hand:** `sudo apt install ./sam_<neue Version>_amd64.deb`

Einstellungen, Kennwörter und Daten bleiben erhalten. Die installierte Version steht in der Fußzeile jeder Seite.

## Deinstallieren

```bash
sudo apt remove sam                       # Programm und Dienst entfernen, alle Daten bleiben
sudo bash /opt/sam/uninstall.sh --purge   # alles löschen, auch Datenbank und Sicherungen (unwiderruflich, mit Rückfrage)
```

## Dokumentation

* **[Dokumentation (docs/index.md)](docs/index.md):** das Handbuch zu Installation, Einrichtung, Bedienung, Verwaltung, Sicherung, Betrieb und Fehlersuche, aufgeteilt in Kapitel unter `docs/handbuch/`.
* **[Technische Referenz (docs/Dokumentation.md)](docs/Dokumentation.md):** alle Funktionen, Einstellungen, Schnittstellen und das Datenbankschema, aufgeteilt in Kapitel unter `docs/referenz/`.
* **[Änderungsverlauf (CHANGELOG.md)](CHANGELOG.md):** was sich in welcher Version geändert hat.

Verweise auf „README, Abschnitt …“ in der Oberfläche und im Änderungsverlauf meinen die gleichnamigen Abschnitte im Handbuch ([docs/index.md](docs/index.md)).
