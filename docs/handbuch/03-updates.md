# Updates aus GitHub

[← Installation und Inbetriebnahme](02-installation.md) · [Dokumentation](../index.md) · [Anmeldung, Benutzer und Rechte →](04-anmeldung-benutzer-rechte.md)

**Auf dieser Seite:** [Updates einrichten](#updates-einrichten) · [Ablauf einer Installation](#ablauf-einer-installation) · [Sicherheit der Updates](#sicherheit-der-updates) · [Updates unter Windows](#updates-unter-windows)

Unter **Schulträger → Updates** lässt sich S.A.M. aus den Releases eines (privaten) GitHub-Repositorys aktualisieren (Standard: `Wolken-Group/SAM`): *Auf Updates prüfen*, Vergleich (Beschreibung aller neueren Versionen, Commits und geänderte Dateien), *Version installieren* und die Einstellungen (**Repository**, automatisch suchen, automatisch installieren mit Uhrzeit, Vorabversionen, Zugriffsschlüssel).

**Repository einstellen:** *Schulträger → Updates → Einstellungen → GitHub-Repository der Updates* nimmt `Besitzer/Name` oder die Adresse `https://github.com/Besitzer/Name` (`Update.Repository`). Die Oberfläche fragt vor dem Speichern nach, verwirft das Ergebnis der letzten Prüfung und hält die Änderung mit altem und neuem Wert im Protokoll fest (`update.repository`). Der Zugriffsschlüssel muss Leserecht auf das neue Repository haben. **Steht `BIBLIOTHEK_UPDATE_REPO` in `/etc/sam/sam.env`, gilt dieser Wert**; das Feld ist dann gesperrt (siehe [*Sicherheit der Updates*](#sicherheit-der-updates)). Für ein öffentliches Repository ist kein Schlüssel nötig.

## Updates einrichten

1. **Update-Dienst:** Das Debian-Paket richtet ihn bei der Installation ein (Einheiten `sam-update.path` und `sam-update.service`, Ordner `/var/lib/sam-update`). Bei einer Installation mit `install.sh` richtet das Skript ihn ein.
2. **Zugriffsschlüssel anlegen:** GitHub → *Settings → Developer settings → Fine-grained tokens*, nur für das Update-Repository, Berechtigung **Contents: Read-only**. Unter *Schulträger → Updates → Einstellungen* eintragen (oder als `BIBLIOTHEK_GITHUB_TOKEN` in `/etc/sam/sam.env`). Abgelaufene Schlüssel müssen ersetzt werden.
3. Der Server braucht HTTPS zu `api.github.com` und den Download-Adressen von GitHub (`*.githubusercontent.com`); ein Proxy lässt sich mit `HTTPS_PROXY` in `/etc/sam/sam.env` angeben.

## Ablauf einer Installation

Der Dienst darf das Programm nicht überschreiben. Er legt nur eine Anforderung unter `/var/lib/sam/update/` ab; `sam-update.path` startet dann als root `sam run-update`: Release nachschlagen → Paket laden, Prüfsumme vergleichen → Datenbank sichern (`/var/lib/sam-update/backups`, die letzten 5) → installieren → prüfen, ob die neue Version antwortet.

### Debian/Ubuntu: das Debian-Paket

Der Updater prüft, dass die geladene Datei das Paket `sam` in der erwarteten Version und Architektur ist, und installiert sie mit `apt-get install --no-install-recommends ./sam_<Version>_amd64.deb`: fehlende Abhängigkeiten kommen mit, sonst keine weiteren Pakete; eigene Konfigurationsdateien bleiben, Rückfragen gibt es keine; auf eine gerade laufende Paketverwaltung (z. B. unattended-upgrades) wartet er bis zu zehn Minuten. Das installierte Paket hebt er unter `/var/lib/sam-update/packages` auf.

* **Rückfall:** Schlägt die Installation fehl oder antwortet die neue Version nicht, installiert der Updater das **Paket der vorherigen Version** wieder (aus `packages/`, sonst aus dem Release dieser Version). Ist es nicht zu bekommen, installiert er gar nicht erst – ein Fehlschlag ließe sich sonst nicht zurücknehmen.
* **Installation mit `install.sh`:** Ein Server, der mit `install.sh` eingerichtet wurde und nicht über das Paket, wird beim ersten Update auf das Debian-Paket umgestellt (im Protokoll: „wird jetzt auf das Paket sam umgestellt“). Für diesen einen Schritt hebt der Updater den Programmstand als Dateien auf (`/var/lib/sam-update/previous`, samt den Einheiten unter `/etc/systemd/system` und `/usr/local/sbin/sam-admin`); bei einem Fehlschlag trägt er das Paket bei dpkg wieder aus und spielt diesen Stand zurück.

### Linux ohne dpkg: das ZIP-Paket

Entpacken → Programmstand aufheben → `install.sh --update` aus dem Paket. `--update` erneuert nur Programm, Schema und Dienst-Einheiten; Systempakete, nginx, TLS und `/etc/sam/sam.env` bleiben unberührt. Bei einem Fehlschlag kommt der aufgehobene Programmstand zurück. Mit `SAM_UPDATE_METHOD="zip"` in `/etc/sam/sam.env` bleibt auch ein Server mit Debian/Ubuntu bei diesem Weg (und wird nicht auf das Paket umgestellt).

In beiden Fällen wird die **Datenbank nicht zurückgesetzt** (das Schema ergänzt nur); die Sicherung lässt sich bei Bedarf mit `pg_restore` einspielen. Protokoll: Seite *Updates* bzw. `journalctl -u sam-update`. Beim Neustart müssen sich alle neu anmelden.

## Sicherheit der Updates

* **Wer im Repository Releases veröffentlichen kann, kann auf dem Server Programme als root ausführen.** GitHub-Konten mit Schreibrecht deshalb mit Zwei-Faktor-Anmeldung schützen. Die Prüfsumme stammt aus demselben Release: sie erkennt Übertragungsfehler, keine Manipulation im Repository.
* **Das Repository ist in der Oberfläche einstellbar.** Damit kann die Schulträger-Administration – und jeder, der ihre Anmeldung oder den Dienst samt Datenbank übernimmt – bestimmen, aus welchem Repository der Updater Programme holt und als root installiert. Wer das ausschließen will, legt die Quelle in `/etc/sam/sam.env` fest: `BIBLIOTHEK_UPDATE_REPO="Besitzer/Name"`. Dann gilt dieser Wert, die Oberfläche zeigt ihn gesperrt, und ändern kann ihn nur root. Jede Änderung in der Oberfläche steht im Protokoll (`update.repository`) und im Journal des Dienstes.
* Der Schlüssel liegt in der Datenbank (`app_secrets`, nicht in den Sicherungen der Anwendung, aber in `pg_dump`-Sicherungen) und wird nie ausgeliefert.

## Updates unter Windows

**Windows (Testinstallation):** Prüfen und Vergleichen gehen, die Installation aus der Oberfläche nicht. Zum Aktualisieren das Paket `sam-<Version>-windows-x86_64.zip` aus dem Release laden, entpacken und `Install-Windows.cmd` ausführen.

---

[← Installation und Inbetriebnahme](02-installation.md) · [Dokumentation](../index.md) · [Anmeldung, Benutzer und Rechte →](04-anmeldung-benutzer-rechte.md)
