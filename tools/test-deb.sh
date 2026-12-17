#!/usr/bin/env bash
# Prüft das Debian-Paket auf einem echten System (Ubuntu 24.04 mit systemd, z. B. der CI-Runner oder eine frische VM):
# installieren, einrichten, aktualisieren, zurückstufen, entfernen, erneut installieren, endgültig entfernen.
#
#   sudo tools/test-deb.sh dist/sam_<Version>_amd64.deb dist/sam_<nächste Version>_amd64.deb
#
# ACHTUNG: Das Skript installiert S.A.M. wirklich (PostgreSQL-Datenbank "bibliothek", Dienst sam, nginx-Site) und löscht am
# Ende alles wieder, auch die Datenbank. Nur auf einem Wegwerf-System ausführen – auf einem Rechner mit einer vorhandenen
# Installation von S.A.M. bricht es sofort ab.
# Das zweite Paket ist dasselbe Programm mit höherer Versionsnummer (SAM_DEB_VERSION=… tools/package-deb.sh).
set -Eeuo pipefail
trap 'echo "FEHLER in Zeile $LINENO (Befehl: $BASH_COMMAND)" >&2' ERR

first="${1:?Aufruf: sudo tools/test-deb.sh erstes.deb naechstes.deb}"
next="${2:?Aufruf: sudo tools/test-deb.sh erstes.deb naechstes.deb}"
first="$(readlink -f "$first")"
next="$(readlink -f "$next")"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

step() { printf '\n\033[1m=== %s\033[0m\n' "$*"; }
fail() { printf '\033[31mFEHLGESCHLAGEN: %s\033[0m\n' "$*" >&2; exit 1; }
ok()   { printf '    ok: %s\n' "$*"; }

[[ $EUID -eq 0 ]] || fail "Bitte als root ausführen (sudo)."
[[ -f "$first" && -f "$next" ]] || fail "Paket nicht gefunden."
[[ -d /run/systemd/system ]] || fail "Dieses System läuft nicht mit systemd."
command -v apt-get >/dev/null || fail "apt-get fehlt (kein Debian/Ubuntu)."
for p in /opt/sam /etc/sam /var/lib/sam; do
  [[ ! -e "$p" ]] || fail "$p ist vorhanden – hier gibt es schon eine Installation von S.A.M. Dieses Skript würde sie löschen."
done
if runuser -u postgres -- psql -tAc "SELECT 1 FROM pg_database WHERE datname = 'bibliothek'" 2>/dev/null | grep -q 1; then
  fail "Die Datenbank \"bibliothek\" ist vorhanden – dieses Skript würde sie löschen."
fi

export DEBIAN_FRONTEND=noninteractive NEEDRESTART_SUSPEND=1
field() { dpkg-deb --field "$1" "$2"; }
v1="$(field "$first" Version)"
v2="$(field "$next" Version)"
dpkg --compare-versions "$v2" gt "$v1" || fail "Das zweite Paket ($v2) muss neuer sein als das erste ($v1)."
# nginx lauscht in der mitgelieferten Site auch auf IPv6; ohne IPv6 im Kernel (manche Container) entfällt die Prüfung
with_nginx=1
[[ -e /proc/net/if_inet6 ]] || { with_nginx=0; echo "Hinweis: kein IPv6 – die Prüfungen zu nginx entfallen."; }

state() { dpkg-query -W -f='${db:Status-Abbrev}' sam 2>/dev/null || true; }
running_version() {
  local v=""
  for _ in $(seq 1 40); do
    v="$(curl -s -m 3 http://127.0.0.1:8080/api/branding | sed -n 's/.*"version":"\([^"]*\)".*/\1/p' || true)"
    [[ -n "$v" ]] && break
    sleep 1
  done
  printf '%s' "$v"
}
expect_running() {   # Version
  [[ "$(state)" == "ii " ]] || fail "dpkg meldet für sam den Zustand '$(state)' statt 'ii'."
  systemctl is-active --quiet sam || { journalctl -u sam -n 40 --no-pager || true; fail "Der Dienst sam läuft nicht."; }
  local v
  v="$(running_version)"
  [[ "$v" == "$1" ]] || { journalctl -u sam -n 40 --no-pager || true; fail "Der Dienst antwortet mit Version '$v' statt '$1'."; }
  systemctl is-enabled --quiet sam || fail "Der Dienst sam ist nicht aktiviert."
  systemctl is-active --quiet sam-update.path || fail "sam-update.path läuft nicht."
  [[ -f /var/lib/sam-update/ready ]] || fail "/var/lib/sam-update/ready fehlt."
  ok "sam $1 läuft, Paket eingerichtet, Update-Dienst bereit"
}

step "1. Neuinstallation: apt-get install $(basename "$first")"
apt-get update -qq
apt-get install -y -q "$first"
expect_running "$v1"
[[ "$(systemctl show -p FragmentPath --value sam)" == /usr/lib/systemd/system/sam.service ]] || fail "sam.service kommt nicht aus dem Paket: $(systemctl show -p FragmentPath --value sam)"
[[ -x /usr/sbin/sam-admin && -x /usr/sbin/sam-setup && -x /etc/cron.daily/sam-backup ]] || fail "sam-admin, sam-setup oder die Cron-Sicherung fehlen."
[[ "$(stat -c '%a %U' /etc/sam/sam.env)" == "600 root" ]] || fail "Rechte der Umgebungsdatei: $(stat -c '%a %U' /etc/sam/sam.env)"
[[ "$(stat -c '%U' /opt/sam/bin/sam)" == root ]] || fail "Das Programm gehört nicht root."
runuser -u sam -- test ! -w /opt/sam/bin/sam || fail "Der Dienstbenutzer darf das Programm überschreiben."
sam-admin --self-test >/dev/null || fail "sam-admin --self-test meldet einen Fehler."
ok "Befehle, Rechte und Selbsttest"
if (( with_nginx )); then
  nginx -t >/dev/null 2>&1 || { nginx -t || true; fail "nginx -t meldet einen Fehler."; }
  [[ -L /etc/nginx/sites-enabled/sam ]] || fail "Die nginx-Site ist nicht eingeschaltet."
  # Das selbstsignierte Zertifikat muss den Servernamen der Site im subjectAltName tragen – auch bei einem Rechnernamen
  # mit mehr als 64 Zeichen (dann ist nur der CN gekürzt)
  site_name="$(sed -n 's/^[[:space:]]*server_name[[:space:]]\{1,\}\([^;[:space:]]*\).*/\1/p' /etc/nginx/sites-available/sam | head -n 1)"
  [[ -n "$site_name" ]] || fail "Die nginx-Site nennt keinen Servernamen."
  openssl x509 -in /etc/nginx/tls/sam.crt -noout -ext subjectAltName | grep -qF "$site_name" \
    || fail "Das Zertifikat nennt den Servernamen $site_name nicht im subjectAltName."
  code="$(curl -sk -m 5 -o /dev/null -w '%{http_code}' https://127.0.0.1/api/branding || true)"
  [[ "$code" == 200 ]] || { systemctl status nginx --no-pager -n 30 || true; fail "nginx liefert S.A.M. nicht aus (HTTP $code)."; }
  ok "nginx liefert S.A.M. über TLS aus, Zertifikat für $site_name (${#site_name} Zeichen)"
fi

step "2. sam-setup --host: Servername ändern, Einrichtungskonto anzeigen"
out="$(sam-setup --host sam.ci.example 2>&1)" || { grep -v "Einmalkennwort" <<<"$out" | tail -n 60; fail "sam-setup ist fehlgeschlagen."; }
grep -q "Einmalkennwort:" <<<"$out" || { grep -v "Einmalkennwort" <<<"$out" | tail -n 40; fail "sam-setup zeigt bei der Neuinstallation kein Einrichtungskonto."; }
if (( with_nginx )); then
  grep -q "server_name sam.ci.example;" /etc/nginx/sites-available/sam || fail "Der Servername steht nicht in der nginx-Site."
fi
expect_running "$v1"

step "3. Aktualisierung: apt-get install $(basename "$next")"
apt-get install -y -q "$next"
expect_running "$v2"
if (( with_nginx )); then
  grep -q "server_name sam.ci.example;" /etc/nginx/sites-available/sam || fail "Die Aktualisierung hat den Servername der nginx-Site überschrieben."
  ok "die nginx-Site des Betreibers ist unverändert"
fi

step "4. Rückfall wie beim Updater: apt-get install --allow-downgrades $(basename "$first")"
apt-get install -y -q --allow-downgrades "$first"
expect_running "$v1"

step "5. apt-get remove: Programm weg, Daten und Einstellungen bleiben"
apt-get remove -y -q sam
[[ "$(state)" == "rc " ]] || fail "Zustand nach remove: '$(state)'"
if systemctl is-active --quiet sam; then fail "Der Dienst läuft nach remove noch."; fi
[[ ! -e /opt/sam/bin/sam && ! -e /usr/sbin/sam-admin && ! -e /etc/cron.daily/sam-backup ]] || fail "Programm, sam-admin oder Cron-Sicherung sind noch da."
[[ -f /etc/sam/sam.env && -d /var/lib/sam ]] || fail "Umgebungsdatei oder Daten sind weg."
runuser -u postgres -- psql -tAc "SELECT 1 FROM pg_database WHERE datname = 'bibliothek'" | grep -q 1 || fail "Die Datenbank ist weg."
[[ ! -e /etc/nginx/sites-enabled/sam ]] || fail "Die nginx-Site ist noch eingeschaltet."
ok "entfernt; Datenbank, /etc/sam und /var/lib/sam sind erhalten"

step "6. Erneut installieren: übernimmt die vorhandenen Einstellungen"
apt-get install -y -q "$next"
expect_running "$v2"
if (( with_nginx )); then
  [[ -L /etc/nginx/sites-enabled/sam ]] || fail "Die nginx-Site wurde nicht wieder eingeschaltet."
  ok "die nginx-Site ist wieder eingeschaltet"
fi

step "7. apt-get purge: Einstellungen weg, Datenbank und Daten bleiben"
apt-get purge -y -q sam
[[ -z "$(state)" || "$(state)" == "un " ]] || fail "Zustand nach purge: '$(state)'"
[[ ! -e /etc/sam && ! -e /etc/nginx/sites-available/sam ]] || fail "/etc/sam oder die nginx-Site sind noch da."
[[ -d /var/lib/sam ]] || fail "/var/lib/sam ist weg."
runuser -u postgres -- psql -tAc "SELECT 1 FROM pg_database WHERE datname = 'bibliothek'" | grep -q 1 || fail "apt purge hat die Datenbank gelöscht."
ok "Einstellungen entfernt; Datenbank und /var/lib/sam sind erhalten"

step "8. Aufräumen: uninstall.sh --purge --yes (löscht auch Datenbank und Daten)"
bash "$root/uninstall.sh" --purge --yes
for p in /opt/sam /etc/sam /var/lib/sam /var/lib/sam-update /var/backups/sam; do
  [[ ! -e "$p" ]] || fail "$p ist noch vorhanden."
done
if runuser -u postgres -- psql -tAc "SELECT 1 FROM pg_database WHERE datname = 'bibliothek'" | grep -q 1; then fail "Die Datenbank ist noch vorhanden."; fi
if id -u sam >/dev/null 2>&1; then fail "Der Benutzer sam ist noch vorhanden."; fi
ok "alles entfernt"

printf '\n\033[1mDas Debian-Paket hat alle Prüfungen bestanden (%s, %s).\033[0m\n' "$v1" "$v2"
