# Anmeldung, Benutzer und Rechte

[← Updates aus GitHub](03-updates.md) · [Dokumentation](../index.md) · [Bedienung im Alltag →](05-bedienung.md)

**Auf dieser Seite:** [Lokale Benutzerkonten](#lokale-benutzerkonten) · [Active Directory](#active-directory) · [Verzeichnis-Browser: OUs, Gruppen und Konten auswählen](#verzeichnis-browser-ous-gruppen-und-konten-auswählen) · [Schulträger-Administratoren aus dem AD verwalten](#schulträger-administratoren-aus-dem-ad-verwalten) · [Rechte und Bibliotheksadmins](#rechte-und-bibliotheksadmins) · [Notfallzugang](#notfallzugang) · [Mehrere Domänencontroller](#mehrere-domänencontroller) · [Warnung bei fehlendem oder unerreichbarem AD](#warnung-bei-fehlendem-oder-unerreichbarem-ad)

## Lokale Benutzerkonten

Der Schulträger kann **bei Bedarf Konten in der Weboberfläche anlegen** (*Schulträger → Benutzerkonten*), zusätzlich zum Active Directory oder ganz ohne AD – z. B. für Vertretungs- oder Honorarkräfte, Dienstleister, ein Notfallkonto der Administration oder Schulen ohne AD-Anbindung.

* **Angaben:** Anmeldename (2–64 Zeichen, `a–z`, Ziffern, `.`, `-`, `_`; nicht änderbar; nicht `einrichtung`, `system`, `gast`, `guest`; nicht schon als Konto vorhanden und – wenn ein AD eingerichtet und erreichbar ist – nicht im AD), Anzeigename, Mail (optional), **Rolle** (*Schülerin/Schüler*, *Lehrkraft*, *Schulträger-Administration*) und **Schule** (Pflicht außer bei der Schulträger-Administration).
* **Kennwort:** vom Server erzeugt (20 Zeichen, wird **einmal** angezeigt) oder selbst festgelegt; mindestens 12 Zeichen, darf den Anmeldenamen nicht enthalten. Gespeichert wird nur ein PBKDF2-SHA256-Hash mit 600 000 Runden (wie beim Einrichtungskonto; ältere Hashes werden bei der nächsten Anmeldung umgerechnet). Beim Anlegen und Zurücksetzen ist „bei der nächsten Anmeldung ändern“ voreingestellt (bei erzeugten Kennwörtern immer); bis dahin lässt der Server nur den Kennwortwechsel zu. Angemeldete lokale Konten ändern ihr Kennwort über **Kennwort** in der Kopfzeile.
* **Sperren, Rolle/Schule ändern, Kennwort zurücksetzen, Löschen:** beenden laufende Sitzungen des Kontos sofort. Gelöscht wird nur ohne offene Ausleihen; frühere Ausleihen bleiben anonymisiert. Das eigene Konto lässt sich nicht sperren, löschen oder herabstufen; ohne AD verhindert der Server, dass das letzte aktive Schulträger-Konto wegfällt (und dass das AD abgeschaltet wird, solange es kein aktives lokales Schulträger-Konto gibt).
* **Anmeldung:** Reihenfolge Einrichtungskonto → lokales Konto → AD. Lokale Konten erscheinen wie AD-Konten unter *Meine Schule → Benutzer* (Kennzeichen „lokales Konto“) und bekommen Rechte über *Rechte & Benutzergruppen*. Der AD-Abgleich und die Bereinigung („im AD entfallen“) lassen sie unberührt; ein gleichnamiges AD-Konto wird nicht übernommen (Warnung im Abgleich).
* **Ohne Active Directory:** `Auth.Ad.Host` leer lassen. Dann melden sich nur lokale Konten (und das Einrichtungskonto) an; AD-Abgleich, Verzeichnis-Browser und AD-Gruppen sind aus.
* **Protokoll:** `local.create`, `local.update`, `local.lock`/`local.unlock`, `local.password.reset`, `local.password.self`, `local.delete`.

## Active Directory

### Anmeldung

Benutzer melden sich mit dem Anmeldenamen an (`mmuster`, `SCHULE\mmuster` oder `mmuster@schule.example` werden alle als `mmuster` verstanden). Ablauf: Das Dienstkonto sucht das Konto, danach wird das Kennwort durch eine Bindung als Benutzer geprüft. Kennwörter werden nicht gespeichert.

### Dienstkonto

Ein normales Domänenkonto genügt, es braucht nur Leserechte auf die Schul-OUs und die Gruppen. Das Kennwort steht nur in `/etc/sam/sam.env` (`BIBLIOTHEK_AD_PASSWORD`).

### Zertifikat

Die Verbindung erfolgt per LDAPS (oder StartTLS). Das CA-Zertifikat der Domänencontroller muss im Ubuntu-Vertrauensspeicher liegen:

```bash
sudo cp ca-schule.crt /usr/local/share/ca-certificates/ca-schule.crt
sudo update-ca-certificates
sudo systemctl restart sam
```

### Zuordnung zu Schulen

Pro Schule wird in der Oberfläche (Schulträger → *Schulen (Mandanten)*) eingetragen:

| Feld | Bedeutung |
|---|---|
| AD-OU der Schule | Alle Konten unterhalb dieser OU gehören zur Schule. Bei verschachtelten OUs gewinnt die tiefste Übereinstimmung; überlappende Schul-OUs werden abgelehnt. |
| AD-Gruppe der Lehrkräfte | Mitglieder (auch verschachtelt) sind Lehrkräfte dieser Schule. |
| oder AD-OU der Lehrkräfte | Alternative zur Gruppe. |

### Rollen


| Rolle | Wie bestimmt | Darf |
|---|---|---|
| Benutzer | Konto liegt in einer Schul-OU | Stöbern, Katalog, eigene Ausleihen, verlängern, vormerken |
| Lehrkraft | Mitglied der Lehrkräfte-Gruppe bzw. in der Lehrkräfte-OU der eigenen Schule | zusätzlich: Ausleihe/Rückgabe, Bestand (inkl. Katalogdaten, Cover), Vormerkungen, Kalender der eigenen Schule |
| Admin (Schulträger) | Mitglied von `Auth.Ad.AdminGroupDn` (auch verschachtelt), in `Auth.Ad.AdminUsers` **oder in der Oberfläche eingetragen** (Gruppe oder Konto, siehe unten) | alles, alle Schulen, Schulen anlegen, Medien umsetzen, Administratoren verwalten, Protokoll |

Konten ohne Schulzuordnung (und keine Admins) werden mit einer verständlichen Meldung abgewiesen.

## Verzeichnis-Browser: OUs, Gruppen und Konten auswählen

Ein Distinguished Name von Hand einzutippen ist fehleranfällig. Deshalb steht neben jedem Feld, das einen DN aufnimmt, die Schaltfläche **Durchsuchen …**. Das Fenster zeigt das Verzeichnis zum Durchklicken: oben die **Pfadleiste** (Klick auf einen Teil springt dorthin), darunter ein **Suchfeld** (ab zwei Zeichen, sucht unterhalb des aktuellen Containers) und die Liste. Eine **OU** öffnen Sie mit einem Klick auf ihren Namen; **Auswählen** übernimmt den Eintrag in das Feld und schließt das Fenster. Bei der OU-Auswahl übernimmt **Diese OU übernehmen** die OU, in der Sie gerade sind. Das Feld bleibt immer von Hand bearbeitbar; der Browser trägt nur ein.

| Wo | Was wird gewählt |
|---|---|
| Schulen → *AD-OU der Schule* | eine OU |
| Schulen → *AD-Gruppe der Lehrkräfte* | eine Sicherheitsgruppe |
| Schulen → *oder: AD-OU der Lehrkräfte* | eine OU |
| Rechte & Benutzergruppen → *Rechte vergeben …* → AD-Gruppe | eine Sicherheitsgruppe |
| Rechte & Benutzergruppen → *Bibliotheksadmin ernennen* → AD-Gruppe | eine Sicherheitsgruppe |
| Administratoren → *Verzeichnis durchsuchen …* | eine Sicherheitsgruppe oder ein einzelnes AD-Konto (danach die übliche Rückfrage) |

### Was angezeigt wird

Container (OUs und CN-Container wie `Users`; technische Standard-Container wie `System` oder `Program Data` bleiben verborgen), **Sicherheitsgruppen** (keine Verteilerlisten) und **aktive Konten** (keine deaktivierten, keine Computer). Je nach Auswahl sind nur OUs, nur Gruppen oder nur Konten wählbar; die übrigen Container dienen dem Navigieren. Es werden höchstens 300 Einträge je Ansicht gezeigt (Container zuerst); bei mehr verweist das Fenster auf die Suche. Beim Konto wird der **Anmeldename** übernommen, bei OU und Gruppe der **DN**.

### Wer sieht was


| Rolle | Sichtbarer Bereich |
|---|---|
| Schulträger-Administration | das ganze Verzeichnis unterhalb von `Auth.Ad.BaseDn` |
| Bibliotheksadmin | nur die **OU der eigenen Schule** (Feld *AD-OU der Schule*) und zusätzlich die OUs aus `Auth.Ad.BrowseRoots` – **nie der Bereich einer anderen Schule** (siehe unten) |
| alle anderen | nichts (403) |

Die Begrenzung gilt auf dem Server: Pfade außerhalb des erlaubten Bereichs beantwortet er mit 403, auch bei selbst gebauten Anfragen; der Vergleich arbeitet RDN für RDN (ein maskiertes Komma täuscht keinen Unterordner vor). Hat eine Schule noch keine OU eingetragen und gibt es keine `BrowseRoots`, steht im Fenster, dass es nichts zum Durchsuchen gibt und der Pfad von Hand einzutragen ist. `BrowseRoots` (`Auth.Ad.BrowseRoots` in den Einstellungen) ist eine Liste von DNs, z. B. `"BrowseRoots": ["OU=Gruppen,DC=schule,DC=example"]`, wenn Bibliotheksadmins Gruppen aus einer gemeinsamen OU wählen sollen; Einträge außerhalb von `BaseDn` werden ignoriert. Sind es mehrere Bereiche, steht zuerst eine Liste der Bereiche.

### Keine OUs anderer Schulen

Das Kürzel (ID) einer Schule ist ihre Schulnummer, und jede Schule hat eine eigene OU, die wie die Schulnummer heißt (z. B. Kürzel `123456`, OU `OU=123456,OU=Schulen,DC=schule,DC=example`). Bibliotheksadmins kommen deshalb nie in den Bereich einer **anderen** Schule – weder durch Klicken noch durch selbst gebaute Anfragen. Als Bereich einer anderen Schule gilt ein DN, wenn er

* unter der bei dieser Schule eingetragenen *AD-OU der Schule* liegt **oder**
* eine OU enthält, die wie die Schulnummer (das Kürzel) einer anderen Schule heißt – auch außerhalb von deren eingetragener OU, etwa `OU=654321,OU=Gruppen,DC=schule,DC=example` in einer gemeinsamen Gruppen-OU. Verglichen wird der Name der OU (ohne Groß-/Kleinschreibung), nicht ein Teil davon; `CN=654321` oder `OU=654321-alt` zählen nicht.

Das wirkt an drei Stellen: **Wurzeln** (eine Wurzel aus `Auth.Ad.BrowseRoots` im Bereich einer anderen Schule entfällt), **Navigieren und Suchen** (der Pfad ist mit 403 „Dieser Bereich des Verzeichnisses gehört zu einer anderen Schule und ist nicht freigegeben.“ gesperrt; Bereiche anderer Schulen unterhalb einer gemeinsamen Wurzel werden in Listen und Suchergebnissen ausgeblendet und zählen nicht zu den 300 Einträgen) und **Rechte & Benutzergruppen → AD-Gruppe**: Eine AD-Gruppe aus dem Bereich einer anderen Schule lehnt der Server auch bei Handeingabe mit 403 (`forbidden`) ab. Die Schulträger-Administration ist nicht beschränkt. Neue Rechte an eine solche Gruppe vergibt nur die Schulträger-Administration; bereits vergebene Rechte bleiben bestehen (sie wirken nur für Konten der Schule selbst), und Bibliotheksadmins können sie weiter einsehen und entziehen. Damit die Sperre greift, muss das Kürzel der Schule ihre Schulnummer sein; eine Schule mit anderem Kürzel ist nur über ihre eingetragene OU geschützt.

### Zugriff auf das Verzeichnis

Der Zugriff erfolgt über das Dienstkonto, das nur **lesen** darf; der Browser ändert nichts im AD. Je Ansicht und Bereich gibt es eine bis zwei LDAP-Abfragen (eine Ebene bzw. ein Teilbaum, mit Seitenweise-Abruf und Obergrenze). Ist das AD nicht erreichbar, zeigt das Fenster die Meldung und **Erneut versuchen**; die Handeingabe bleibt möglich.

**Ohne AD** (`Auth.Ad.Host` leer) gibt es nichts zu durchsuchen; das Fenster meldet das, die Handeingabe bleibt möglich.

## Schulträger-Administratoren aus dem AD verwalten

Menüpunkt **Schulträger → Administratoren** (nur für die Schulträger-Administration). Zwei Wege, die sich ergänzen:

* **Feste Einträge in den Einstellungen** (`Auth.Ad.AdminGroupDn`, `Auth.Ad.AdminUsers`): fester Zugang. Diese Einträge erscheinen in der Liste, lassen sich dort aber **nicht entfernen** – so bleibt immer ein Weg in die Verwaltung, auch wenn in der Oberfläche etwas falsch eingetragen wird.
* **Oberfläche:** Reiter *AD-Sicherheitsgruppe* oder *Einzelnes AD-Konto*, mindestens zwei Zeichen suchen, Treffer wählen, bestätigen. Bei Gruppen zählen **alle Mitglieder (auch verschachtelt)**; in der Liste lassen sich die Mitglieder einer Gruppe einsehen. Eintragen und Entfernen stehen im Protokoll (`admin.add`, `admin.remove`).

Schutzmaßnahmen:

| Fall | Verhalten |
|---|---|
| Verteilerliste statt Sicherheitsgruppe | wird abgelehnt (Verteilerlisten vergeben keine Rechte) |
| Gruppe mit mehr als 50 Mitgliedern | wird abgelehnt – Schutz davor, versehentlich z. B. „Domänen-Benutzer“ zu Administratoren zu machen. Besser eine kleine, eigene Gruppe anlegen. Grenze: `Auth.Ad.AdminGroupMaxMembers` (1–1000) |
| deaktiviertes oder unbekanntes Konto | wird abgelehnt |
| Eintrag steht schon in der Konfiguration oder in der Liste | wird abgelehnt (409) |
| Entfernen, wodurch man selbst kein Administrator mehr wäre | wird abgelehnt – ein anderer Administrator muss das tun |
| AD nicht erreichbar | Suche und Eintragen melden das verständlich (503); in der Liste fehlen dann die Mitglieder der Gruppen, der Hinweis steht an der Gruppe |

**Wann wirkt es?** Die Rolle wird bei der Anmeldung bestimmt: Ein neu Eingetragener ist ab **seiner nächsten Anmeldung** Administrator. Beim **Entfernen** werden die Sitzungen der anderen angemeldeten Administratoren beendet (sie melden sich neu an und werden neu bewertet); wer entfernt, bleibt angemeldet. Änderungen im AD selbst (Gruppenmitgliedschaft) gelten ebenfalls ab der nächsten Anmeldung. Hier erscheinen auch **lokale Schulträger-Konten** (Quelle „lokal“); sie werden unter *Benutzerkonten* verwaltet.

## Rechte und Bibliotheksadmins

Die **Rolle** (Benutzer, Lehrkraft, Admin) kommt aus dem AD und ist grob. Was jemand **in seiner Schule** tatsächlich darf, bestimmen **Rechte**. Ein Recht gilt immer nur in einer Schule; die Schulträger-Administration hat in allen Schulen alle Rechte.

| Recht | Erlaubt |
|---|---|
| Bestand ansehen | Medienliste, Kategorien und Gruppen der Schule ansehen, exportieren, Übersicht (Startseite) |
| Medien pflegen | Medien anlegen, ändern, aussondern, löschen; Import, Katalogsuche (SRU/Z39.50), Titelbilder (umfasst *Bestand ansehen*) |
| Kategorien verwalten | Kategorien anlegen, umbenennen, Leihfristen, löschen (umfasst *Bestand ansehen*) |
| Gruppen (Sets) verwalten | Gruppen anlegen, Medien zuordnen, **für den Kalender freigeben**, löschen (umfasst *Bestand ansehen*) |
| Ausleihe und Rückgabe | verleihen, zurücknehmen, verlängern, Ausleihlisten, Überfälliges und Vormerkungen der Schule (umfasst *Bestand ansehen*) |
| Im Kalender reservieren | Geräte, Medien und ganze Sets reservieren, eigene Reservierungen stornieren |
| Fremde Reservierungen stornieren | Reservierungen anderer Personen der Schule stornieren (umfasst *Im Kalender reservieren*) |
| Statistiken ansehen | Statistik der Schule: Kennzahlen, Verläufe, Ranglisten, CSV-Export. **Namen** und die Überfälligkeitsliste nur zusätzlich mit *Ausleihe und Rückgabe* |
| **Bibliotheksadmin** | alle Rechte der Schule und das Vergeben der übrigen Rechte; **nur der Schulträger** setzt oder entzieht es |

* **Wer bekommt Rechte?** Einzelne Personen (Anmeldename), **Benutzergruppen** (frei gebildet je Schule, mit Mitgliedern aus dem Personenverzeichnis der Schule), **AD-Gruppen** (nur im AD-Betrieb; die Mitgliedschaft wird bei der Anmeldung und beim stündlichen Abgleich übernommen, Änderungen im AD wirken also erst dann) und **alle Lehrkräfte der Schule**. Auch Benutzer ohne Lehrer-Rolle (z. B. eine Schüler-Bibliotheksgruppe, die nur Ausleihen verbucht) können Rechte erhalten.
* **Schulträger → Bibliotheksadmins.** Oben die Schule wählen, dann *Rechte & Benutzergruppen* → Reiter *Berechtigte* → *+ Bibliotheksadmin ernennen* (einzelne Person; im AD-Betrieb auch eine AD-Gruppe). Entziehen: in der Liste *Ändern …*. Eine Schule darf mehrere haben.
* **Bibliotheksadmins → Rechte.** Menüpunkt *Rechte & Benutzergruppen* (nur für Bibliotheksadmins und den Schulträger sichtbar), drei Reiter: *Berechtigte* (mit *+ Rechte vergeben an …* Personen, Benutzergruppen, AD-Gruppen oder „Alle Lehrkräfte“ einzelne Rechte geben oder entziehen), *Benutzergruppen* (anlegen, Mitglieder aus dem Personenverzeichnis der Schule, Rechte der Gruppe) und **„Wer darf was?“** (zeigt für eine Person die wirksamen Rechte samt Herkunft: direkt, über eine Gruppe, über „Alle Lehrkräfte“, „enthalten in …“). Bibliotheksadmins können **keine** Bibliotheksadmins ernennen oder entfernen (HTTP 403).
* **Wirkung sofort.** Rechte werden bei jeder Anfrage neu bestimmt: Entzogene Rechte gelten ab dem nächsten Klick, eine neue Anmeldung ist nicht nötig. Menüpunkte, Schaltflächen und Startseite richten sich nach den Rechten; der Server prüft sie bei jedem Aufruf unabhängig von der Oberfläche.
* **Voreinstellung.** Neue Schulen (über die Oberfläche des Schulträgers) geben **allen Lehrkräften** die Rechte *Bestand ansehen, Medien pflegen, Kategorien, Gruppen, Ausleihe, Im Kalender reservieren* und *Statistiken ansehen*. *Fremde Reservierungen stornieren* und *Bibliotheksadmin* sind nie voreingestellt. Wer das Verhalten einschränken will, nimmt im Reiter *Berechtigte* bei „Alle Lehrkräfte“ einzelne Rechte weg und vergibt sie gezielt.
* **Datenschutz.** Wer nur *Bestand ansehen* oder *Reservieren* hat, sieht keine Entleiher, keine Überfälligkeiten und keine Vormerkungen; diese Angaben erfordern *Ausleihe und Rückgabe*. Im Kalender sind Namen fremder Reservierungen für alle mit dem Recht *Im Kalender reservieren* sichtbar.

### Abgleich und Bereinigung

Stündlich (`SyncIntervalMinutes`) und auf Knopfdruck (Schulträger, *Schulen*; nur mit AD) liest die Anwendung die Konten jeder Schule (für die Personensuche bei der Ausleihe). Kommt ein Konto im Verzeichnis nicht mehr vor, wird es **sofort deaktiviert und mit Datum markiert**. Nach `Auth.Ad.Cleanup.GraceDays` (7) Tagen löscht der nächste Abgleich es – **aber nie, solange noch Medien ausgeliehen sind**. Solche Konten bleiben bestehen und erscheinen mit Namen, Schule, Datum und den ausgeliehenen Medien in der **Statistik** (Kasten oben), als Zahl auf der **Übersicht** (Hinweis mit Verweis auf die Statistik) und in der Benutzerverwaltung (Anzeige „nicht mehr im AD seit …“, ohne Löschen-Knopf). Sobald alles zurückgegeben ist, wird das Konto beim nächsten Abgleich entfernt. Taucht ein Konto im AD wieder auf (oder meldet sich die Person an), verschwindet die Markierung.
* **Was beim Löschen passiert:** Mail-Zuordnung, Vormerkungen, Berechtigungen, Eintragungen als Mail-Empfänger und noch wartende Mails des Kontos entfallen, kommende Kalender-Reservierungen werden storniert. Erledigte Ausleihen und Buchungen bleiben **ohne Namen** („(Konto gelöscht)“) für die Statistik erhalten.
* **Schutz vor Fehlkonfiguration:** Verschwinden auf einmal mehr als `MaxRemovalPercent` (25 %) der Konten einer Schule (ab 20 Konten) – etwa weil das AD nicht erreichbar war oder die Suchbasis falsch ist –, wird **nichts** deaktiviert, markiert oder gelöscht (auch dann nicht, wenn das Verzeichnis gar keine Konten liefert) und die Schulträger-Administration erhält eine Warnung in der Statistik.
* **Ausschalten:** `Auth.Ad.Cleanup.Enabled: false` (Konten werden dann nur deaktiviert und markiert; in der Benutzerverwaltung lassen sie sich einzeln löschen, sofern sie keine Medien haben).

## Notfallzugang

Kommt die Schulträger-Administration nicht mehr in die Oberfläche, weil das Active Directory nicht erreichbar oder falsch eingetragen ist, schaltet die Serveradministration auf dem Server einen **zeitlich begrenzten Notfallzugang** ein:

```bash
sudo sam-admin --rescue-mode --rescue-reason "DC ausgefallen"
# ausgeschrieben:
sudo systemd-run --quiet --wait --pipe --collect -p User=sam \
  -p EnvironmentFile=/etc/sam/sam.env -p Environment=HOME=/var/lib/sam \
  -p WorkingDirectory=/opt/sam \
  /opt/sam/bin/sam --rescue-mode --rescue-reason "DC ausgefallen"
```

Die Ausgabe enthält `SAM_RESCUE_USER=notfall` und `SAM_RESCUE_CODE=…`. Damit meldet man sich in der Oberfläche an. Der Zugang endet nach 60 Minuten (`--rescue-minutes`, höchstens 1440), nach 10 falschen Codes, mit „Notfallzugang beenden“ in der roten Leiste oder mit `sudo sam-admin --rescue-end` (Zustand: `--rescue-status`). Erlaubt sind nur private Netze (`--rescue-allow-from privat`, Standard), mit `lokal` nur der Server selbst oder eigene Netze. Die rote Leiste zeigt auch, wie viele Domänencontroller zuletzt erreichbar waren und den letzten Fehler. Der Notfallzugang spricht das AD nie an. Alles Weitere: [technische Referenz, Abschnitt 7.5](../referenz/07-anmeldung-und-rollen.md#75-notfallzugang-notfall-rescue-modus).

## Mehrere Domänencontroller

Unter *Schulträger → Einstellungen → Active Directory → Domänencontroller* lassen sich bis zu 10 Server **derselben Domäne** eintragen (oben = bevorzugt, ↑/↓ zum Sortieren, Port und Verschlüsselung je Server oder gemeinsam, Knopf *Verbindung testen*). Fällt ein Server aus (keine Verbindung, Zeitüberschreitung nach `ConnectTimeoutSeconds`, TLS-Fehler), nimmt S.A.M. den nächsten und überspringt den ausgefallenen `FailoverHoldSeconds` lang; ein falsches Kennwort führt nie zum Wechsel. Ein in `Auth.Ad.Host` eingetragener einzelner Server erscheint als erste Zeile. Einzelheiten: [technische Referenz, Abschnitt 12.3](../referenz/12-betrieb.md#123-active-directory).

## Warnung bei fehlendem oder unerreichbarem AD

S.A.M. prüft im Hintergrund alle eingetragenen Domänencontroller (alle `Auth.Ad.HealthCheckSeconds`, Standard 120 s; 0 = aus) und zeigt oben eine Leiste:

| Zustand | Wer sieht es | Darstellung |
|---|---|---|
| kein Domänencontroller erreichbar | Schulträger (mit Fehler, *Jetzt prüfen*, Link zu den Einstellungen) und Bibliotheksadmins (ohne Technik) | rot, verschwindet von selbst bei Wiederherstellung; Karte auf der Übersicht |
| Server antworten, Dienstkonto abgewiesen/fehlt | Schulträger (mit Meldung) und Bibliotheksadmins | rot |
| einzelne Server aus (Fail-Over greift) | nur Schulträger | dezent (gelb) |
| AD nicht eingerichtet (nur lokale Konten) | nur Schulträger | gelb, je Browser ausblendbar |

Lehrkräfte und Schülerinnen/Schüler sehen keine Leiste. Bei eingeschaltetem Notfallzugang zeigt dessen Leiste den AD-Zustand.

**Anmeldeseite:** Ist kein Domänencontroller erreichbar oder wird das Dienstkonto abgewiesen, steht über dem Anmeldeformular „Die Anmeldung über das Active Directory ist derzeit nicht möglich“ (rot); ist kein AD eingetragen, „Active Directory ist nicht eingerichtet, Anmeldung nur mit lokalen Konten“ (gelb). Die Seite zeigt keine technischen Einzelheiten und fragt jede Minute `GET /api/ad/status` (nur `ok`/`unreachable`/`notConfigured`, ohne Anmeldung, aus dem Speicher); der Hinweis verschwindet von selbst. Ausfall und Wiederherstellung stehen im Server-Protokoll (WARN/INFO) und unter *Einstellungen → Active Directory → Letzte Ereignisse*. Einzelheiten: [technische Referenz, Abschnitt 12.3](../referenz/12-betrieb.md#123-active-directory).

---

[← Updates aus GitHub](03-updates.md) · [Dokumentation](../index.md) · [Bedienung im Alltag →](05-bedienung.md)
