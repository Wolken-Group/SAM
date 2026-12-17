# 12. Betrieb: nginx, systemd, Protokoll, Wartung

[← 11. Sicherung und Wiederherstellung](11-sicherung.md) · [Technische Referenz](../Dokumentation.md) · [13. Offene und unklare Punkte →](13-offene-punkte.md)

**Auf dieser Seite:** [12.1 systemd (`sam.service`)](#121-systemd-samservice) · [12.2 nginx (`/etc/nginx/sites-available/sam`)](#122-nginx-etcnginxsites-availablesam) · [12.3 Active Directory](#123-active-directory) · [12.4 Aktualisierung](#124-aktualisierung)

## 12.1 systemd (`sam.service`)

| Bereich | Einstellung |
|---|---|
| Benutzer, Arbeitsordner | `User=sam`, `WorkingDirectory=/opt/sam` |
| Umgebung | `EnvironmentFile=/etc/sam/sam.env`, `HOME=/var/lib/sam`, `SAM_ROOT=/opt/sam` |
| Start und Neustart | `ExecStart=/opt/sam/bin/sam`, `Restart=on-failure`, `RestartSec=5`, `TimeoutStopSec=20`, `LimitNOFILE=8192` |
| Schreibrechte | `StateDirectory=sam` (0750), `UMask=0077` |
| Härtung | `ProtectSystem=strict`, `ProtectHome`, `PrivateTmp`, `PrivateDevices`, `NoNewPrivileges`, `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6`, leere Capabilities, `ProtectHostname`, `ProtectProc=invisible`, `ProcSubset=pid`, `MemoryDenyWriteExecute=yes` (ein natives Programm braucht keinen JIT; gilt auch für `pg_dump`/`pg_restore`), `SystemCallFilter=@system-service` ohne `@privileged`/`@resources` (abgelehnte Aufrufe: `EPERM`), `NoExecPaths` für `/var/lib/sam`, `/tmp`, `/var/tmp`, `/dev/shm` (aus dem beschreibbaren Datenordner lässt sich nichts starten), `RemoveIPC`, `PrivateIPC`. `systemd-analyze security` bewertet die Unit mit 1,2 („OK“). |

Befehle:

```
systemctl status|restart|stop sam
journalctl -u sam -f
```

Die Protokollzeilen haben das Format `JJJJ-MM-TT HH:MM:SS [LEVEL] Text` und gehen nach stdout und journald.

## 12.2 nginx (`/etc/nginx/sites-available/sam`)

- Port 80 leitet auf HTTPS um.
- Port 443 nutzt TLS 1.2 und 1.3 mit HTTP/2 und HSTS (1 Jahr). `server_tokens off`.
- Proxy zu `127.0.0.1:8080` mit Keepalive.
- `client_max_body_size 6m`; Timeouts: Verbindung 5 s, Lesen und Senden 60 s.
- Ratenbegrenzung je IP:
  - `/api/login`: 120 Anfragen pro Minute (Burst 60)
  - sonst: 50 Anfragen pro Sekunde (Burst 200)
  - Antwort 429
- Header an die Anwendung: `X-Real-IP`, `X-Forwarded-For`, `X-Forwarded-Proto`. Die Anwendung wertet sie nur mit `Server.TrustProxy = true` aus.
- Zertifikat tauschen: `/etc/nginx/tls/sam.crt` und `.key` ersetzen, dann `systemctl reload nginx`.

## 12.3 Active Directory

- LDAPS auf Port 636 ist Standard, STARTTLS auf Port 389 ist möglich.
- **STARTTLS:** Das Programm (ldap3 mit rustls) handelt STARTTLS beim Verbindungsaufbau aus, bevor Konto und Kennwort gesendet werden; das gilt unter Linux und Windows gleich. Das Kennwort geht also nie unverschlüsselt über die Leitung.
- Das CA-Zertifikat der Domänencontroller muss im Vertrauensspeicher von Ubuntu liegen (das Programm liest ihn beim Verbindungsaufbau; `/usr/local/share/ca-certificates`, dann `update-ca-certificates`; siehe [Handbuch, Abschnitt „Zertifikat“](../handbuch/04-anmeldung-benutzer-rechte.md#zertifikat)).
- AD-Abgleich, Bereinigung und Schutzgrenze: siehe Einstellungen `Auth.Ad.*` in 6.2.

### Mehrere Domänencontroller (Fail-Over)

Alle Server müssen zur **selben Domäne** gehören (gleicher Basis-DN, gleiches Dienstkonto). Eingerichtet unter *Schulträger → Einstellungen → Active Directory → Domänencontroller*: Zeilen hinzufügen, mit ↑/↓ sortieren (oben = bevorzugt), je Server optional eigener Port und eigene Verschlüsselung, Knopf **Verbindung testen** je Zeile. Ein vorhandener Einzelwert `Auth.Ad.Host` erscheint dort als erste Zeile.

Verhalten (`new_bib_ldap_connection` in `src/ad/ldap.rs`; gilt für **alle** LDAP-Zugriffe: Anmeldung, AD-Abgleich, Verzeichnis-Browser, Administratoren- und Gruppenprüfung, `--self-test`):

| Fall | Ergebnis |
|---|---|
| Server nicht erreichbar (TCP abgelehnt, keine Antwort innerhalb `ConnectTimeoutSeconds`), TLS-Fehler, LDAP 51/52/81/85/91 | nächster Server; der ausgefallene wird `FailoverHoldSeconds` lang übersprungen (zuletzt versucht, falls alle anderen auch ausfallen) |
| Falsches Kennwort (LDAP 49) oder andere Antwort des Verzeichnisses (32, 34, 48, 50, 53) | **kein Wechsel** – gilt für die ganze Domäne |
| Server fällt während einer Anmeldung oder eines Abgleichs aus | die Anmeldung bzw. der Abgleich wird einmal mit dem nächsten Server wiederholt; Verzeichnis-Browser/Admin-Suche: Fehler, die nächste Anfrage nimmt den nächsten Server |
| Kennwortprüfung des Benutzers | zuerst derselbe Server wie für das Dienstkonto |
| Merkzeit abgelaufen | der bevorzugte Server wird wieder zuerst versucht (Rückkehr); Protokoll „zurück auf den bevorzugten Domänencontroller“ |

**Statusanzeige** unter der Liste: Zustand je Server (erreichbar / zuletzt Fehler / ausgefallen – übersprungen bis / noch nicht benutzt), welcher Server in Benutzung ist, letzter Fehler, Antwortzeit, die letzten 20 Ereignisse, Knopf *Gemerkte Ausfälle zurücksetzen*. Der Zustand liegt im Speicher (nach einem Neustart leer).

**Protokoll:** Server-Protokoll (journald) mit WARN bei Ausfall und Ausweichen, INFO bei Rückkehr; ein dauerhaft ausgefallener Server wird höchstens alle 15 Minuten erneut gemeldet. Im Protokoll der Oberfläche (`audit_log`, Akteur `system`): `ad.server.down`, `ad.server.up`, `ad.server.switch`; durch Personen: `ad.server.test`, `ad.server.reset`. Beim Start steht die Reihenfolge im Protokoll, `--self-test` prüft jeden Server einzeln (ein ausgefallener Ausweichserver ist nur eine Warnung).

**Zeitlimit:** Das Programm begrenzt Verbindungsaufbau und jede LDAP-Operation mit `ConnectTimeoutSeconds` (unter Linux und Windows); eine Änderung wirkt ab der nächsten Verbindung, ohne Neustart.

**Verbindungstest** (`POST /api/admin/ad/servers/test`, auch für ungespeicherte Angaben): TCP, Verschlüsselung + Anmeldung des Dienstkontos (ohne Dienstkonto anonym), RootDSE (`defaultNamingContext` muss zum Basis-DN passen, sonst Hinweis „andere Domäne?“), Basis-DN lesbar. Der Test ändert den Fail-Over-Zustand nicht.

**Zusammenspiel mit dem Notfallzugang:** Der Notfallzugang ([7.5](07-anmeldung-und-rollen.md#75-notfallzugang-notfall-rescue-modus)) spricht das AD nie an. Seine rote Leiste zeigt den Fail-Over-Zustand aus dem Speicher (wie viele Domänencontroller zuletzt erreichbar bzw. ausgefallen waren und den letzten Fehler), damit die Schulträger-Administration sofort sieht, ob alle Server oder nur einzelne betroffen sind. Ist das AD wieder erreichbar, melden sich die gewohnten Konten wieder an; den Notfallzugang danach beenden.

**⚠ Nicht geprüft:** S.A.M. wurde noch nie gegen ein echtes Active Directory betrieben. Geprüft wurden eine OpenLDAP-Nachbildung (LDAPS und STARTTLS, Fail-Over über mehrere Server) und das Verhalten bei nicht erreichbaren Hosts.

### Warnung bei fehlendem oder unerreichbarem AD

Quelltext: `src/ad/health.rs`. Ein eigener Hintergrundlauf (`start_ad_health_loop`, vom Hauptprogramm am Leben gehalten wie der Mail-Lauf) prüft etwa 5 s nach dem Start und danach alle `Auth.Ad.HealthCheckSeconds` (Standard 120 s, 0 = aus) **jeden** Domänencontroller einzeln mit `open_bib_ldap_server`: TCP mit `ConnectTimeoutSeconds`, Verschlüsselung, Bind des Dienstkontos (ohne Dienstkonto anonym). Ergebnis je Server: erreichbar (`register_ad_server_success` mit `probe` – ändert den benutzten Server nicht) oder ausgefallen (`register_ad_server_failure`, setzt die Merkzeit). Seitenaufrufe lesen nur den Speicher.

| Zustand (`state`) | Bedingung | Leiste | Wer |
|---|---|---|---|
| `off` | kein Domänencontroller eingetragen | gelb „Active Directory ist nicht eingerichtet“, *Ausblenden* (je Browser, `localStorage` `sam.adoff.hidden`) | Schulträger |
| `unknown` | eingetragen, noch nie geprüft | keine | – |
| `ok` | alle zuletzt erreichbar | keine | – |
| `degraded` | mindestens einer aus, mindestens einer erreichbar | gelb „1 von 2 Domänencontrollern nicht erreichbar“ | Schulträger |
| `config` | Server antworten, aber Bind des Dienstkontos scheitert (z. B. LDAP 49), Dienstkonto fehlt, Verschlüsselung nicht eingestellt | rot „Anmeldung über das AD gestört“ | Schulträger (mit Meldung), Bibliotheksadmins (ohne) |
| `down` | **alle** Server zuletzt nicht erreichbar | rot „Active Directory nicht erreichbar“ mit „seit“, letztem Fehler, letzter Prüfung, *Jetzt prüfen*, Link | Schulträger (mit Technik), Bibliotheksadmins (ohne) |

Lehrkräfte, Schülerinnen/Schüler und Gäste sehen keine Leiste (zur Anmeldeseite siehe unten). Bei eingeschaltetem Notfallzugang zeigt nur dessen Leiste den AD-Zustand. Die Oberfläche fragt bei sichtbarem Fenster jede Minute `GET /api/ad/health` (verlängert die Sitzung nicht) und baut nur die Leisten neu auf; die Warnung verschwindet so ohne Neuladen. Die Übersicht zeigt bei `down`/`config` (und für den Schulträger bei `degraded`) eine Karte unter *Das braucht Aufmerksamkeit*.

Antwort von `GET /api/ad/health` (Schulträger): `state`, `total`, `ok`, `down`, `unknown`, `since`, `lastError`, `lastErrorAt`, `lastOkAt`, `checkedAt`, `configError`, `downServers`, `intervalSeconds`, `audience = owner`. Bibliotheksadmins: nur `state`, `since`, `total`, `checkedAt`, `intervalSeconds`, `audience = library` – bei anderen Zuständen `state = hidden`. Lehrkräfte: 403. `POST /api/admin/ad/health/check` stößt sofort eine Prüfung an und wartet höchstens 30 s (Feld `finished`).

**Anmeldeseite.** `GET /api/ad/status` (ohne Anmeldung) liefert ausschließlich `{"status": "…"}`:

| `status` | aus `state` | Hinweis auf der Anmeldeseite |
|---|---|---|
| `ok` | `ok`, `degraded`, `unknown` | keiner |
| `unreachable` | `down`, `config` | rot: „Die Anmeldung über das Active Directory ist derzeit nicht möglich. Anmelden können sich im Moment nur lokale Konten. Bitte versuchen Sie es mit Ihrem Schulkonto später erneut.“ |
| `notConfigured` | `off` | gelb: „Active Directory ist nicht eingerichtet. Die Anmeldung ist nur mit lokalen Konten möglich.“ |

Keine Hostnamen, Ports, Fehlertexte, Zeitpunkte oder Zähler. `update_ad_health_transition` (Hauptprogramm, alle 10 s) legt den Wert im Speicher ab (`convert_to_ad_public_status`); `invoke_api_request` beantwortet die Route vor Sitzungsprüfung und Datenbankverbindung (`get_ad_public_status`), setzt kein Cookie, `Cache-Control: no-store`. Bis zur ersten Ableitung nach dem Start ist der Wert `ok`. Rate-Limit: das allgemeine nginx-Limit `bib_api`. Die Anmeldeseite fragt beim Anzeigen und danach jede Minute, solange das Formular angezeigt wird; bei Fehlern (auch 429) bleibt der Hinweis aus, die Seite wartet nie darauf. Der Hinweis steht unter der Überschrift „Anmelden“, der Notfallhinweis (`/api/rescue/hint`) darüber.

**Protokoll** (`update_ad_health_transition`, Hauptprogramm alle 10 s, nur bei Zustandswechsel): WARN „Keiner der n Domänencontroller ist erreichbar …“ (+ `ad.server.all_down`), stündlich WARN „weiterhin kein Domänencontroller erreichbar (seit … Minuten)“, INFO „Active Directory ist wieder erreichbar (… Ausfall etwa … Minuten)“ (+ `ad.server.recovered`), WARN bei `config` (+ `ad.server.config`), WARN bei Teilausfall, WARN „Active Directory ist nicht eingerichtet“ (einmal je Start). **Mail:** keine – es gibt keinen Mailweg an die Schulträger-Administration.

## 12.4 Aktualisierung

**Linux:**
1. Neuen Stand entpacken.
2. `sudo ./install.sh` aufrufen (die AD-Angaben stehen in der Datenbank und bleiben erhalten).
3. Das Schema wird idempotent eingespielt und der Dienst neu gestartet.

**Windows:** Den Installer erneut ausführen.

Vorher eine Sicherung anlegen.

**Linux mit dem Debian-Paket:** `sudo apt install ./sam_<Version>_amd64.deb`; das Paket ergänzt das Schema und startet den Dienst neu (Abschnitt [2.5](02-installation-ubuntu.md#25-debian-paket)).

**Aus der Oberfläche (Linux):** *Schulträger → Updates* lädt Releases aus dem GitHub-Repository, sichert die Datenbank, installiert das Debian-Paket mit `apt-get` (ohne dpkg das ZIP-Paket mit `install.sh --update`) und kehrt bei einem Fehler zur vorherigen Version zurück. Einstellungen: `Update.Repository` (`Wolken-Group/SAM`; gesperrt, wenn `BIBLIOTHEK_UPDATE_REPO` gesetzt ist), `Update.AutoCheck` (ja), `Update.CheckIntervalHours` (24), `Update.AutoInstall` (nein), `Update.InstallTime` (03:00), `Update.Prerelease` (nein), `Update.Token` (Schlüssel). Einrichtung und Ablauf: Handbuch, Kapitel [*Updates aus GitHub*](../handbuch/03-updates.md).

---

[← 11. Sicherung und Wiederherstellung](11-sicherung.md) · [Technische Referenz](../Dokumentation.md) · [13. Offene und unklare Punkte →](13-offene-punkte.md)
