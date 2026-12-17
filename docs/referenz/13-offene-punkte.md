# 13. Offene und unklare Punkte

[← 12. Betrieb: nginx, systemd, Protokoll, Wartung](12-betrieb.md) · [Technische Referenz](../Dokumentation.md) · [14. Datenbankschema →](14-datenbankschema.md)

| Punkt | Stand |
|---|---|
| Echtes Active Directory | **⚠ Nicht geprüft.** Weder Anmeldung noch Abgleich, Bereinigung oder Verzeichnis-Browser liefen gegen ein echtes AD (nur OpenLDAP-Nachbildung). |
| Fail-Over unter Windows | **⚠ Nicht geprüft:** Ob ein DC, der TCP annimmt und dann hängt, unter Windows (wldap32) vom Anfrage-Zeitlimit abgefangen wird. STARTTLS unter Windows ebenfalls nicht geprüft. |
| AD-Hintergrundprüfung gegen echtes AD | **⚠ Nicht geprüft:** Last und Verhalten bei anonymem Bind (ohne Dienstkonto) gegen ein echtes AD. |
| Notfallzugang über `systemd-run` | auf einem echten Server nicht erprobt (nur direkter Aufruf) |
| Sicherung je Schule mit großen Datenmengen | Laufzeit und Speicher bei vielen Titelbildern, Schreibzugriffe während einer Wiederherstellung (eine Transaktion, `lock_timeout` 30 s) nicht erprobt |
| Ungenutzte Datenbankobjekte | siehe [15](15-objekte-ohne-aufruf.md): Tabellen und Spalten, die das Programm nicht verwendet, bleiben im Schema |
| `install.sh` als Ganzes, Windows-Installer | **⚠ Nicht geprüft** (siehe Handbuch, Kapitel [„Für Entwickler“](../handbuch/13-entwickler.md), Abschnitt [„Teststatus“](../handbuch/13-entwickler.md#teststatus)) |
| SMTP, Z39.50 | **⚠ Nicht geprüft** gegen echte Server |
| `Auth.Ad.AllowInsecure` | ohne Feld in der Oberfläche; unverschlüsselte LDAP-Verbindung nicht erprobt |
| Kennwort des AD-Dienstkontos | Steht nur in der Umgebungsdatei. Es lässt sich nicht über die Oberfläche setzen. |
| Google Custom Search | Der Dienst endet laut Google am 01.01.2027. |
| Unsichtbare Gruppen | Sie werden in *Stöbern* und im Katalog ausgeblendet, im *Bestand* für Personal aber angezeigt. Offen ist, ob sie auch dort verschwinden sollen. |

---

[← 12. Betrieb: nginx, systemd, Protokoll, Wartung](12-betrieb.md) · [Technische Referenz](../Dokumentation.md) · [14. Datenbankschema →](14-datenbankschema.md)
