# 7. Anmeldung, Benutzerkonten und Rollen

[← 6. Einstellungen (app_settings) und Oberfläche](06-einstellungen.md) · [Technische Referenz](../Dokumentation.md) · [8. Rechte →](08-rechte.md)

**Auf dieser Seite:** [7.1 Reihenfolge bei der Anmeldung (`POST /api/login`, Felder `username`, `password`)](#71-reihenfolge-bei-der-anmeldung-post-apilogin-felder-username-password) · [7.2 Lokale Benutzerkonten](#72-lokale-benutzerkonten) · [7.3 Temporäres Einrichtungskonto `einrichtung`](#73-temporäres-einrichtungskonto-einrichtung) · [7.4 Rollen und wie sie bestimmt werden](#74-rollen-und-wie-sie-bestimmt-werden) · [7.5 Notfallzugang `notfall` (Rescue-Modus)](#75-notfallzugang-notfall-rescue-modus)

## 7.1 Reihenfolge bei der Anmeldung (`POST /api/login`, Felder `username`, `password`)

0. **Notfallzugang** `notfall`, nur solange er auf dem Server eingeschaltet ist (siehe [7.5](#75-notfallzugang-notfall-rescue-modus))
1. **Einrichtungskonto** `einrichtung`, solange es offen ist
2. **Lokales Konto** (Tabelle `local_accounts`), falls der Name dort steht. Gesperrte Konten werden abgewiesen.
3. **Active Directory**, nur wenn ein Domänencontroller eingetragen ist (`Auth.Ad.Servers` bzw. `Auth.Ad.Host`). Bei mehreren Servern gilt das Fail-Over aus 12.3. Ist keiner erreichbar, antwortet der Server mit 503 („keiner der eingetragenen Domänencontroller antwortet“, mit Hinweis auf den Notfallzugang); lokale Konten, das Einrichtungskonto und der Notfallzugang melden sich weiter an, weil sie vor dem AD geprüft werden und es nie ansprechen.

**Sperre nach Fehlversuchen:** Fehlversuche werden je Benutzername und je IP-Adresse in einem Fenster von 15 Minuten gezählt (Grenzen siehe [6.2](06-einstellungen.md#62-alle-felder-der-oberfläche)).

**Sitzungen:**
- Eine Sitzung endet nach `Server.SessionMinutes` oder nach `Server.SessionIdleMinutes` ohne Aktivität.
- Rolle und Rechte werden bei der Anmeldung bestimmt. Änderungen im AD oder unter *Administratoren* gelten ab der nächsten Anmeldung.

## 7.2 Lokale Benutzerkonten

Verwaltung unter *Schulträger → Benutzerkonten* (nur Schulträger-Administration).

| Feld | Regel |
|---|---|
| Anmeldename (`sam`) | `^[a-z0-9][a-z0-9._-]{1,63}$` (klein, 2–64 Zeichen). Nicht erlaubt: `system`, `gast`, `guest`, `einrichtung`. Nicht erlaubt ist auch ein Name, den es schon als Benutzer gibt, etwa aus dem AD. Mit AD prüft der Server zusätzlich das Verzeichnis. Ist das AD nicht erreichbar, wird das Konto mit Warnung trotzdem angelegt. |
| Anzeigename | Pflicht |
| Mail | optional, für Benachrichtigungen |
| Rolle | `user` (Schülerin/Schüler), `teacher` (Lehrkraft) oder `admin` (Schulträger-Administration) |
| Schule (`tenantId`) | Pflicht außer bei `admin`. Die Schule muss existieren. |
| Kennwort | **Leer** bedeutet: der Server erzeugt eins und zeigt es **einmal** an; der Wechsel ist dann Pflicht. **Festgelegt** bedeutet: 12–256 Zeichen, ohne den Anmeldenamen, ohne führende oder abschließende Leerzeichen; `mustChange` ist Standard `true`. |

**Weitere Funktionen:**

| Funktion | Wirkung |
|---|---|
| Bearbeiten | Anzeigename, Mail, Rolle und Schule ändern. Bei einer Änderung von Rolle oder Schule werden die Sitzungen des Kontos beendet. |
| Sperren / Entsperren | Sperren beendet die Sitzungen sofort. |
| Kennwort zurücksetzen | Erzeugt ein neues Kennwort oder setzt ein festgelegtes. Die Sitzungen werden beendet. |
| Löschen | Nur ohne offene Ausleihen (sonst 409). Entfernt das Konto aus `local_accounts` und `users` sowie eigene Einträge unter *Administratoren*. Frühere Ausleihen und vergangene Buchungen werden als „(Konto gelöscht)“ anonymisiert, Vormerkungen und kommende Buchungen gelöscht (`remove_user_account`, wie bei AD-Konten). |

**Schutzregeln:**
- Man kann sich nicht selbst sperren, löschen oder herabstufen.
- Das letzte aktive lokale Schulträger-Konto kann ohne AD und ohne offenes Einrichtungskonto nicht entfernt werden.

**Ansicht und Filter:** Die Liste lässt sich nach Text (`q`), Rolle, Zustand (`active`, `locked`, `mustchange`) und Schule filtern. Die Kopfzeile zeigt eine Zusammenfassung.

**Kennwortspeicherung:**
- PBKDF2-SHA256 mit 600 000 Runden und Salz, dieselbe Funktion wie beim Einrichtungskonto. Ältere Hashes (310 000 Runden) bleiben gültig und werden bei der nächsten erfolgreichen Anmeldung umgerechnet.
- Kennwörter erscheinen weder im Protokoll noch in der Audit-Tabelle.

**Kennwortwechsel:**
- Solange ein Wechsel aussteht, sind nur `me`, `logout`, `my/password` und `kinds` erlaubt. Alle anderen Anfragen antworten mit 403 und dem Code `local_password`; die Oberfläche zeigt dann die Seite zum Kennwortwechsel.
- Lokale Konten ändern ihr Kennwort jederzeit über „Kennwort“ in der Kopfzeile (`POST /api/my/password`, Felder `current` und `password`).

**Verhältnis zum AD:**
- Lokale Konten werden vom AD-Abgleich und von der AD-Bereinigung nicht angefasst.
- Unter *Benutzer* lassen sie sich nicht löschen, nur unter *Benutzerkonten*.
- Eine lokale Lehrkraft erhält die Rechte, die in ihrer Schule für „alle Lehrkräfte“ vergeben sind. Bibliotheksadmin wird sie wie jedes andere Konto unter *Rechte & Benutzergruppen*.

**Protokoll (Audit):** `local.create`, `local.update`, `local.lock`, `local.unlock`, `local.password.reset`, `local.password.self`, `local.delete`.

## 7.3 Temporäres Einrichtungskonto `einrichtung`

| Eigenschaft | Wert |
|---|---|
| Wer legt es an | Nur `--new-setup-account` auf einer **frischen** Datenbank. Frisch heißt: keine Schulen, keine Benutzer, keine Admin-Zuordnungen, keine lokalen Konten und nie ein Einrichtungskonto. `install.sh` **und** der Windows-Installer tun das immer. |
| Rolle und Gültigkeit | Schulträger-Administration, 7 Tage |
| Erste Anmeldung | Kennwortwechsel ist Pflicht. |
| Schließt sich | bei der ersten Anmeldung eines **anderen** Schulträger-Admins (AD **oder lokales Konto**) oder über „Einrichtung abschließen“ |
| Danach | Kennwort-Hash und Sitzungen werden gelöscht. Das Konto lässt sich nicht wieder öffnen. |
| Datenbank | Tabelle `setup_account`. Zustände: `open`, `closed`, `skipped`. Bestehende Installationen haben `skipped`. |

**Typischer Weg ohne AD:**
1. Mit `einrichtung` anmelden und das Kennwort ändern.
2. Schulen anlegen.
3. Unter *Benutzerkonten* ein lokales Schulträger-Konto anlegen.
4. Mit diesem Konto anmelden. Das schließt das Einrichtungskonto.

## 7.4 Rollen und wie sie bestimmt werden

| Rolle | AD-Konten | Lokale Konten |
|---|---|---|
| `admin` (Schulträger-Administration) | Mitglied von `Auth.Ad.AdminGroupDn` (verschachtelt), eingetragen in `Auth.Ad.AdminUsers` oder unter *Administratoren* (Konto oder AD-Gruppe, Tabelle `admin_grants`) | Rolle `admin` |
| `teacher` (Lehrkraft) | Konto liegt unter der Schul-OU **und** ist Mitglied der Lehrkräfte-Gruppe oder liegt in der Lehrkräfte-OU der Schule | Rolle `teacher` mit Schule |
| `user` (Schülerin/Schüler) | Konto liegt unter der OU einer Schule | Rolle `user` mit Schule |
| `guest` | ohne Anmeldung aus einem freigegebenen Netz der Schule (nur Lesen, nur Stöbern) | – |

Ein AD-Konto, das weder Admin ist noch unter einer Schul-OU liegt, wird abgewiesen. Die Seite *Administratoren* zeigt AD-Einträge und lokale Schulträger-Konten mit der Quelle „lokal“.

## 7.5 Notfallzugang `notfall` (Rescue-Modus)

Wofür: Die Schulträger-Administration meldet sich sonst mit ihrem AD-Konto an. Ist das AD nicht erreichbar (Netz, Domänencontroller, abgelaufenes Kennwort des Dienstkontos) oder unter *Einstellungen → Active Directory* falsch eingetragen, kommt sie nicht mehr in die Oberfläche, um das zu beheben. Der Notfallzugang ist dafür gedacht. Für den Dauerbetrieb ohne AD sind lokale Schulträger-Konten ([7.2](#72-lokale-benutzerkonten)) der bessere Weg.

**Einschalten (nur auf dem Server):**

```bash
sudo sam-admin --rescue-mode --rescue-minutes 60 --rescue-allow-from 10.20.0.0/16 --rescue-reason "DC ausgefallen"
```

(`sam-admin` ruft `/opt/sam/bin/sam` als Dienstbenutzer mit dessen Umgebung auf, siehe Abschnitt [4](04-serverprogramm.md).) Windows-Testinstallation: `powershell -File C:\Bibliothek\Run-Bibliothek.ps1 -RescueMode`. Ein Neustart des Dienstes ist nicht nötig.

| Eigenschaft | Wert |
|---|---|
| Anmeldung | Benutzername `notfall`, Kennwort = Notfallcode aus der Ausgabe (20 Zeichen, zufällig). Es gibt kein Standardkennwort. |
| Speicherung | nur PBKDF2-SHA256-Hash in `rescue_access` (eine Zeile). Der Code steht nie im Protokoll. Beim Beenden wird der Hash gelöscht. |
| Rolle | Schulträger-Administration ohne eigene Schule. Kein Kennwortwechsel nötig, weil der Code nur kurz gilt. |
| Netze | nur aus `--rescue-allow-from` (Standard `privat`). Grundlage ist die Adresse aus `get_client_ip`. Kommt eine Anfrage über nginx, ohne dass `Server.TrustProxy` an ist, ist die echte Adresse unbekannt. Dann wird abgelehnt und im Protokoll darauf hingewiesen. |
| Frist | Standard 60 Minuten, höchstens 24 Stunden. Danach endet der Zugang automatisch (Prüfung jede Minute und bei jeder Anfrage). |
| Raten | übliche Sperre je Benutzername/IP (5 Fehlversuche in 15 Minuten). Zusätzlich endet der Zugang nach **10** falschen Codes ganz. |
| Sitzungen | gelten nur für die Einschaltung, zu der sie gehören, und nur aus erlaubten Netzen. Neu einschalten, beenden oder ablaufen beendet sie sofort. |
| Oberfläche | Rote Leiste über allen Seiten für **alle** Schulträger-Admins mit Ende-Zeit, Anlass, **Zustand der Domänencontroller** und „Notfallzugang beenden“. Die Anmeldeseite zeigt einen Hinweis, aber nur aus einem erlaubten Netz. |
| Unabhängig vom AD | Anmeldung, Sitzungsprüfung und Anzeige des Notfallzugangs bauen **nie** eine Verbindung zum AD auf. Die AD-Angaben in der Leiste (`/api/me` → `rescue.ad`, `GET /api/rescue` → `ad`) stammen aus dem Fail-Over-Zustand im Speicher (`get_ad_server_summary` in `src/ad/servers.rs`): Zahl der Domänencontroller, davon zuletzt erreichbar / ausgefallen / noch nicht geprüft, letzter Fehler mit Server und Port. Nach einem Neustart des Dienstes steht dort „seit dem Start noch nicht geprüft“, bis die Hintergrundprüfung (etwa 5 s nach dem Start; 12.3), eine Anmeldung oder der AD-Abgleich die Server versucht hat. Die AD-Warnleiste erscheint bei eingeschaltetem Notfallzugang nicht zusätzlich. |
| Sicherung | Zustand und Code-Hash (`rescue_access`) werden **nie** gesichert (`--exclude-table-data` – Annahme). Nach einer Wiederherstellung ist der Notfallzugang aus. Der Verlauf steht im Protokoll (`audit_log`) und ist Teil der Sicherung. |
| Beenden | automatisch (Frist, Fehlversuche), über die Leiste oder auf dem Server mit `--rescue-end` (Linux `sudo sam-admin --rescue-end`; Grund im Verlauf: „Auf dem Server beendet (--rescue-end)“). Der Dialog *Notfallzugang beenden* der Oberfläche nennt zum erneuten Einschalten einen Skriptaufruf; gemeint ist `sudo sam-admin --rescue-mode` (Windows: `Run-Bibliothek.ps1 -RescueMode`). |
| Einrichtungskonto | Eine Anmeldung mit `notfall` schließt das Einrichtungskonto **nicht**. |
| Name | `notfall` ist für lokale Konten reserviert. Ein gleichnamiges AD-Konto kann sich nur anmelden, solange der Notfallzugang aus ist. |

**Protokoll:** Jede Einschaltung, Anmeldung (mit Adresse), jeder Fehlversuch und das Ende stehen als Warnung im Serverprotokoll und im Änderungsprotokoll (`audit_log`) mit den Aktionen `rescue.start`, `rescue.login`, `rescue.fail` (`why` = `code` oder `network`), `rescue.end`. Zusätzlich wird die Anmeldung wie jede andere als `login` erfasst.

**Meldung bei AD-Ausfall:** Kann der Server das AD bei einer Anmeldung nicht erreichen, antwortet er mit 503 und weist darauf hin, dass die Serveradministration einen Notfallzugang einschalten kann.

---

[← 6. Einstellungen (app_settings) und Oberfläche](06-einstellungen.md) · [Technische Referenz](../Dokumentation.md) · [8. Rechte →](08-rechte.md)
