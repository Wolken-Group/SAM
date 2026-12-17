# Betrieb und Sicherheit

[← Sicherung und Wiederherstellung](10-sicherung.md) · [Dokumentation](../index.md) · [Fehlersuche →](12-fehlersuche.md)

## Programm und Kommandozeile

S.A.M. ist ein **einzelnes Programm** (`/opt/sam/bin/sam`, unter Windows `app\bin\sam.exe`). Es enthält Server, Verwaltungsbefehle und Wiederherstellung; weitere Laufzeitumgebungen sind nicht nötig. Der Installer legt das Programm, den Dienst `sam` und die Pfade `/etc/sam` und `/var/lib/sam` an.


Die Schalter der Kommandozeile:

| Befehl | Wirkung | Ausgabe / Exit-Code |
|---|---|---|
| `sam` (oder `sam serve`) | Server starten | |
| `--self-test` | Selbsttest (Einstellungen, Datenbank, Schema, AD-Bindung, `pg_dump`) | 0 = OK |
| `--ignore-db-settings` | Server ohne die in der Datenbank gespeicherten Einstellungen starten | |
| `--new-setup-account` / `--renew-setup-account` | temporäres Einrichtungskonto anlegen bzw. erneuern | `SAM_SETUP_USER=…`, `SAM_SETUP_PASSWORD=…`, `SAM_SETUP_EXPIRES=…`; 0 = angelegt, 3 = nicht angelegt |
| `--rescue-mode --rescue-minutes --rescue-allow-from --rescue-reason` | Notfallzugang einschalten | `SAM_RESCUE_USER=notfall`, `SAM_RESCUE_CODE=…`, `SAM_RESCUE_EXPIRES=…`, `SAM_RESCUE_ALLOW=…`; 0 / 1 |
| `--rescue-end` / `--rescue-status` | Notfallzugang beenden bzw. Zustand abfragen | 0; 3 = war aus bzw. ist aus |
| `sam restore --backup-dir … --verify-only --dry-run --extract-tenant …` | Sicherung prüfen oder zurückspielen | 0 = OK, 1 = Fehler |
| `sam run-update` | angefordertes Update installieren (als root; ruft `sam-update.service` auf, siehe [*Updates aus GitHub*](03-updates.md)) | 0 = installiert oder nichts angefordert |

Unter Linux ruft man die Verwaltungsbefehle als Dienstbenutzer mit der Umgebung des Dienstes auf; dafür gibt es **`sudo sam-admin …`** (im Debian-Paket `/usr/sbin/sam-admin`, bei einer Installation mit `install.sh` `/usr/local/sbin/sam-admin`; ein Aufruf von `systemd-run --pipe`: Einmalkennwörter und Codes erscheinen nur im Terminal, nicht im Journal). Unter Windows dient `Run-Bibliothek.ps1` (z. B. `-SelfTest`, `-RenewSetupAccount`); das Skript läuft mit der eingebauten Windows PowerShell 5.1.

**Oberfläche:** Im Dialog *Notfallzugang beenden* nennt die Oberfläche „Start-Bibliothek.ps1 -RescueMode“ (gemeint ist `sudo sam-admin --rescue-mode`) und im Hinweis auf der Seite *Sicherung* „Restore-Bibliothek.ps1 … -ExtractTenant“ (gemeint ist `sam restore … --extract-tenant`).

## Betrieb

```bash
systemctl status sam            # Zustand
journalctl -u sam -f            # Protokoll
sudo systemctl restart sam      # nach Konfigurationsänderung / Update
```

### Sicherung

Intervall, Speicherpfad und Inhalte lassen sich in der Oberfläche einstellen (Abschnitt [„Automatische Sicherung“](10-sicherung.md#automatische-sicherung)). Unabhängig davon legt `/etc/cron.daily/sam-backup` täglich eine Sicherung nach `/var/backups/sam` (14 Tage). **Wiederherstellung einer Cron-Sicherung** (`sam-JJJJ-MM-TT.dump`): Der Ordner `/var/backups/sam` (Besitzer `root`, 0700) liegt außerhalb der Reichweite des Benutzers `postgres`; deshalb wird der Dump zuerst dorthin kopiert, wo `postgres` lesen darf. Das Vorgehen (in eine **neue** Datenbank, danach prüfen und erst dann umschalten):

```bash
sudo systemctl stop sam
D=/var/backups/sam/sam-JJJJ-MM-TT.dump
sudo install -m 0600 -o postgres "$D" /var/lib/postgresql/zurueck.dump
sudo -u postgres createdb -O bibliothek bibliothek_neu
R="sudo -u postgres pg_restore --exit-on-error -d bibliothek_neu"
$R --section=pre-data /var/lib/postgresql/zurueck.dump
$R --section=data /var/lib/postgresql/zurueck.dump
$R --section=post-data /var/lib/postgresql/zurueck.dump
sudo rm /var/lib/postgresql/zurueck.dump
# Ergebnis ansehen, dann die alte Datenbank umbenennen und die neue an ihre Stelle setzen:
sudo -u postgres psql -c "ALTER DATABASE bibliothek RENAME TO bibliothek_alt" -c "ALTER DATABASE bibliothek_neu RENAME TO bibliothek"
sudo systemctl start sam
```

`sam restore` erledigt die Abschnitte selbst. **Die tatsächliche Wiederherstellbarkeit Ihrer Cron-Sicherungen sollten Sie einmal in eine Probedatenbank ausprobieren.**

Sichern Sie `/var/backups/sam` zusätzlich außerhalb des Servers.

### Aktualisierung

In der Oberfläche (*Schulträger → Updates*) oder von Hand: das neue Debian-Paket auf den Server kopieren und `sudo apt install ./sam_<Version>_amd64.deb` ausführen (Installation aus dem ZIP-Paket: neues Paket entpacken und `sudo ./install.sh` erneut ausführen). Einstellungen, Kennwörter und Daten bleiben erhalten; Programm und Oberfläche werden ersetzt, und `db/schema.sql` wird erneut eingespielt (idempotent, läuft bei jeder Aktualisierung). Legen Sie vorher eine Sicherung an (`/etc/cron.daily/sam-backup` ausführen) und erproben Sie das Schema bei großen Beständen zuerst an einer Kopie der Datenbank (`createdb -T bibliothek bibliothek_probe`, dort `psql -f db/schema.sql`). **Prüfen Sie nach der Aktualisierung einmal: Pfad prüfen → Jetzt sichern → `sam restore --verify-only`.**

Fehlende Werte nehmen die Standardwerte, **den `UserAgent` sollten Sie aber mit einer echten Kontaktadresse setzen** (Einstellungen → Datenquellen). Den E-Mail-Versand richten Sie bei Bedarf unter *Einstellungen → E-Mail* ein.

### Lastverhalten

Jeder Worker bearbeitet eine Anfrage gleichzeitig; Anmeldungen sind die teuerste Operation (zwei LDAP-Vorgänge). Bei Stoßzeiten (Unterrichtsbeginn) `Server.Workers` auf 16 erhöhen und ggf. `Database.MaxPoolSize` anpassen (PostgreSQL-`max_connections` beachten).

## Sicherheit und Datenschutz

* Sitzungscookie `HttpOnly`, `SameSite=Strict`, `Secure` (hinter HTTPS); Leerlauf- und Gesamtablauf.
* CSRF-Schutz (Token-Header bei allen schreibenden Aufrufen), nur JSON-Bodys, strenge CSP ohne Inline-Skripte/-Stile, keine externen Ressourcen.
* Ändernde Aufrufe, die ein Browser von einer **fremden Website** aus sendet (`Sec-Fetch-Site: cross-site`/`same-site`), lehnt der Server mit 403 (Code `origin`) ab – auch die Anmeldung, die noch kein CSRF-Token haben kann. Skripte ohne diese Kopfzeile sind nicht betroffen.
* **Einstellungen geben keine Zugangsdaten preis und starten keine fremden Programme:** Jede Umgebungsvariable mit Zugangsdaten gehört fest zu ihrem Zweck – `Mail.PasswordEnv` kann nicht auf `BIBLIOTHEK_DB_PASSWORD`, `BIBLIOTHEK_AD_PASSWORD` oder `BIBLIOTHEK_GITHUB_TOKEN` zeigen (sonst bekäme ein frei eingetragener Mailserver das Kennwort); neue Namen müssen mit `BIBLIOTHEK_` oder `SAM_` beginnen. `Backup.PgDumpPath` nimmt nur einen lokalen Ordner oder die Datei `pg_dump` an, `Branding.LogoFile` keinen Netzwerkpfad.
* **Schutz vor Überlastung durch offene Verbindungen** (falls der Server ohne nginx erreichbar ist): Frist für die Kopfzeilen (20 Sekunden, auch für untätige Verbindungen; vom eigenen Rechner 5 Minuten), Frist für den Anfragekörper (30 Sekunden je Teil, 180 Sekunden gesamt), höchstens 2048 Verbindungen gleichzeitig und 256 je fremder Adresse, Kopfzeilen höchstens 64 KiB.
* Schutz vor Rate-Missbrauch: nginx begrenzt je IP; die Anwendung sperrt nach 5 Fehlversuchen je Benutzername (200 je IP, beides einstellbar: `Server.LoginMaxFailuresUser`/`LoginMaxFailuresIp`) 15 Minuten. IPv6-Adressen zählen je /64-Netz. Je Konto bestehen höchstens 50 Sitzungen gleichzeitig. Ohne Active Directory kostet ein unbekannter Anmeldename dieselbe Rechenzeit wie ein vorhandenes lokales Konto. LDAP-Filterwerte werden maskiert, SQL nur parametrisiert, Eingaben validiert.
* Rechte gelten je Schule und werden bei **jeder Anfrage** serverseitig geprüft (jede der 165 Routen hat eine Zugriffsstufe); die Oberfläche blendet nur aus, was der Server ohnehin ablehnt. Bibliotheksadmins ernennt allein die Schulträger-Administration. Ausleihe-Daten (Entleiher, Überfälliges, Vormerkungen) liefert der Server nur bei *Ausleihe und Rückgabe*.
* **Bildabruf:** Beim Übernehmen eines Vorschlags ruft der **Server** eine fremde Adresse ab. Dagegen schützt `assert_public_url`: nur `https://` (außer `AllowHttp`), nur Port 80/443, keine Zugangsdaten in der Adresse, keine Hosts ohne Punkt, und nach der Namensauflösung werden **alle** Adressen abgelehnt, die nicht öffentlich sind (Loopback, private Netze, Link-Local, 100.64.0.0/10, ULA, in IPv6 eingebettetes IPv4). Weiterleitungen werden Schritt für Schritt erneut geprüft. Der HTTP-Client dieser Abrufe löst Namen selbst nur zu öffentlichen Adressen auf – ein DNS-Server, der bei der Prüfung eine öffentliche und beim Verbinden eine interne Adresse nennt (DNS-Rebinding), kommt damit nicht durch. Bilder werden nur über Magic-Bytes erkannt (kein SVG), sind auf 3 MB begrenzt und erhalten nie die Rolle eines Skripts. **Rest-Risiko:** Zwischen der Prüfung des Namens und dem Verbindungsaufbau liegt ein kurzes Zeitfenster („DNS-Rebinding“); wer das ausschließen muss, sperrt ausgehenden Verkehr der Anwendung zu internen Netzen in der Firewall.
* Auswahllisten der Bildsuche liegen nur im Arbeitsspeicher des Servers, gehören einer Person (32-stelliges Zufallstoken) und verfallen nach `CandidateTtlMinutes`.
* Mails: Empfängeradressen werden syntaktisch geprüft und gegen Zeilenumbrüche (Header-Einschleusung) abgesichert; die Warteschlange begrenzt Wiederholungen, die Testmail ist ratenbegrenzt; SMTP nur mit STARTTLS oder im internen Netz ohne Verschlüsselung (`Security: None`). Das SMTP-Kennwort gehört in `sam.env`, nicht in die Datenbank.
* Weitere Kopfzeilen: `Permissions-Policy` (keine Kamera, kein Mikrofon, kein Standort, keine Zahlungen), `Cross-Origin-Resource-Policy: same-origin`, `X-Permitted-Cross-Domain-Policies: none`, `Origin-Agent-Cluster: ?1`, hinter HTTPS `Strict-Transport-Security`. Eine Anmeldung beendet eine noch bestehende Sitzung desselben Browsers. Schullogos werden nur als Rasterbild angenommen (kein SVG).
* Mandant und Rolle stammen ausschließlich aus Sitzung/AD, nie aus Client-Angaben. Doppelte Ausleihe verhindert ein eindeutiger Datenbankindex.
* **Stöbern ohne Anmeldung:** Gäste bekommen keine gespeicherte Sitzung, kein Cookie, kein CSRF-Token und keine Rechte; die Gast-„Sitzung“ entsteht je Anfrage aus der Adresse des Geräts und gilt nur für die sieben Routen der Stufe *guest* (Stöbern, Titelseite, ähnliche Titel, Suchvorschläge, Titelbilder, Schullogo) – alle nur lesend (`GET`; eine Gast-Route mit anderer Methode verhindert der Server beim Start). Die Schule kommt aus dem Netz, nie aus Client-Angaben; Daten anderer Schulen und Medien außerhalb freigegebener Gruppen liefert der Server nicht, Felder zur eigenen Person sind leer. Schickt der Browser ein abgelaufenes Sitzungscookie mit, gibt es keine Gast-Sitzung, sondern „Sitzung abgelaufen“. Die Adresse des Geräts ist nur so vertrauenswürdig wie das Netz: Wer sie fälschen oder sich ins Schulnetz einwählen kann, kann stöbern – mehr nicht. Ohne `Server.TrustProxy` hinter nginx sähe S.A.M. für alle Anfragen `127.0.0.1`; deshalb lehnt der Server im AD-Betrieb Loopback-Netze ab.
* Datenminimierung: Es werden nur Anmeldename, Anzeigename, Mailadresse, AD-Distinguished-Name und Schulzuordnung gespeichert. Entleiher zurückgegebener Ausleihen werden nach `AnonymizeReturnedLoansAfterDays` anonymisiert, das Protokoll nach `AuditRetentionDays` gelöscht.
* Datenbank- und AD-Kennwort stehen nur in `/etc/sam/sam.env` (0600, root). Der Dienst läuft als unprivilegierter Benutzer mit systemd-Härtung.
* Für den Produktivbetrieb mit Schülerdaten sollten Sie Verzeichnis der Verarbeitungstätigkeiten und Auftragsverarbeitung mit Ihrem Datenschutzbeauftragten abstimmen.

---

[← Sicherung und Wiederherstellung](10-sicherung.md) · [Dokumentation](../index.md) · [Fehlersuche →](12-fehlersuche.md)
