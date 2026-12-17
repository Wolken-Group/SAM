#!/usr/bin/env bash
# S.A.M. (Bibliothek des Schulträgers) – Deinstallation auf Ubuntu 24.04 LTS (Gegenstück zu install.sh)
#
# Als root ausführen:
#   sudo ./uninstall.sh                 entfernt Dienst, Programm, nginx-Site, Cron-Sicherung und sam-admin;
#                                       fragt, ob auch alle Daten gelöscht werden sollen (Standard: nein)
#   sudo ./uninstall.sh --purge         löscht zusätzlich ALLE Daten (siehe unten)
#   sudo ./uninstall.sh --yes           keine Rückfragen (ohne --purge bleiben die Daten erhalten)
#
# Ohne --purge bleiben erhalten: die PostgreSQL-Datenbank "bibliothek" samt Datenbankbenutzer, /etc/sam (Umgebungsdatei mit
# den Kennwörtern), /var/lib/sam (Logos, Bilder, Sicherungen der Oberfläche), /var/backups/sam (Cron-Sicherungen), das
# TLS-Zertifikat /etc/nginx/tls/sam.*, die Sicherungen vor Updates (/var/lib/sam-update/backups) und der Dienstbenutzer sam. Ein späteres install.sh übernimmt diese Daten wieder.
# Mit --purge werden auch diese gelöscht – unwiderruflich. Wer die Daten noch braucht, sichert vorher:
#   sudo runuser -u postgres -- pg_dump -Fc bibliothek > sam-vor-deinstallation.dump
#
# Die Systempakete (PostgreSQL, nginx, cron, …) und PostgreSQL selbst bleiben installiert; sie können auch andere Programme
# bedienen. Namen und Orte sind dieselben wie in install.sh (alle "sam", Datenbank und Datenbankbenutzer "bibliothek").
#
# Installation als Debian-Paket (ab 19.6): Das Skript liegt unter /opt/sam/uninstall.sh und entfernt zuerst das Paket
# (dpkg --remove bzw. --purge), danach wie oben. Wer nur das Paket entfernen will, nimmt "sudo apt remove sam" (alle Daten
# und Einstellungen bleiben) oder "sudo apt purge sam" (zusätzlich /etc/sam und die nginx-Site; Datenbank und Daten bleiben).
# Alles löschen geht nur mit "sudo bash /opt/sam/uninstall.sh --purge".

set -Eeuo pipefail
trap 'echo "FEHLER in Zeile $LINENO (Befehl: $BASH_COMMAND)" >&2' ERR

# Liegt dieses Skript im Programmordner (Paket), entfernt dpkg es beim Deinstallieren: aus einer Kopie weiterarbeiten
if [[ -z "${SAM_UNINSTALL_COPY:-}" ]]; then
  self="$(readlink -f "${BASH_SOURCE[0]}" 2>/dev/null || true)"
  if [[ "$self" == /opt/sam/* && -f "$self" ]]; then
    copy="$(mktemp)"
    cp "$self" "$copy"
    SAM_UNINSTALL_COPY="$copy" exec bash "$copy" "$@"
  fi
else
  trap 'if [[ -f "$SAM_UNINSTALL_COPY" ]]; then unlink "$SAM_UNINSTALL_COPY"; fi' EXIT
fi

cd /   # runuser/postgres darf nicht im (evtl. nicht lesbaren) Startverzeichnis arbeiten

APP_NAME=sam
APP_DIR=/opt/$APP_NAME
CONF_DIR=/etc/$APP_NAME
STATE_DIR=/var/lib/$APP_NAME
BACKUP_DIR=/var/backups/$APP_NAME
NGINX_DIR=/etc/nginx
TLS_DIR="$NGINX_DIR/tls"
UNIT_DIR=/etc/systemd/system
CRON_DIR=/etc/cron.daily
ADMIN_CMD=/usr/local/sbin/sam-admin
UPDATE_DIR=/var/lib/sam-update
SVC_NAME=$APP_NAME
SVC_USER=$APP_NAME
# Name des Debian-Pakets (Installation mit apt statt mit install.sh)
PKG_NAME=sam
# Datenbank und Datenbankbenutzer behalten in S.A.M. ihren Namen (siehe install.sh)
DB_NAME=bibliothek
DB_USER=bibliothek

# Frühere Namen (Installation vor der Umbenennung); werden nicht angefasst, nur gemeldet
OLD_NAME=bibliothek

PURGE=0
ASSUME_YES=0

log()  { printf '\n\033[1m==> %s\033[0m\n' "$*"; }
info() { printf '    %s\n' "$*"; }
warn() { printf '\033[33mWARNUNG: %s\033[0m\n' "$*" >&2; }
die()  { printf '\033[31mFEHLER: %s\033[0m\n' "$*" >&2; exit 1; }

usage() {
  cat <<'EOF'
Verwendung: sudo ./uninstall.sh [Optionen]

  --purge      auch alle Daten löschen (Datenbank "bibliothek" samt Datenbankbenutzer, /etc/sam, /var/lib/sam,
               /var/backups/sam, /var/lib/sam-update, TLS-Zertifikat /etc/nginx/tls/sam.*, Dienstbenutzer sam) – unwiderruflich
  --yes        keine Rückfragen. Ohne --purge bleiben die Daten erhalten.
  -h, --help   diese Hilfe

Ohne --purge werden nur Dienst, Programm (/opt/sam), nginx-Site, Cron-Sicherung und der Befehl sam-admin entfernt;
Datenbank, Umgebungsdatei, Daten, Sicherungen und Zertifikat bleiben für eine spätere Installation erhalten.
Die Systempakete (PostgreSQL, nginx, …) werden nie entfernt.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --purge)    PURGE=1; shift ;;
    --yes|-y)   ASSUME_YES=1; shift ;;
    -h|--help)  usage; exit 0 ;;
    *)          usage >&2; die "Unbekannte Option: $1" ;;
  esac
done

# Datei, Ordner oder (auch ins Leere zeigender) Symlink vorhanden?
exists() { [[ -e "$1" || -L "$1" ]]; }

# Ja/Nein-Frage (Standard: nein); mit --yes gilt die Standardantwort
confirm() {   # Frage
  local a
  (( ASSUME_YES )) && return 1
  if [[ ! -t 0 ]]; then
    warn "Keine Eingabe möglich (kein Terminal) – Frage übersprungen: $1 (Antwort: nein)"
    return 1
  fi
  read -r -p "$1 [j/N] " a
  case "${a,,}" in j|ja|y|yes) return 0 ;; *) return 1 ;; esac
}

# --------------------------------------------------------------------------- Voraussetzungen
check_system() {
  [[ $EUID -eq 0 ]] || die "Bitte als root ausführen (sudo ./uninstall.sh)."
  command -v systemctl >/dev/null || die "systemd wird benötigt."
  local found=0 p
  for p in "$UNIT_DIR/$SVC_NAME.service" "$APP_DIR" "$CONF_DIR" "$STATE_DIR" "$BACKUP_DIR" "$UPDATE_DIR" "$ADMIN_CMD" \
           "$CRON_DIR/$APP_NAME-backup" "$NGINX_DIR/sites-available/$APP_NAME" "$NGINX_DIR/sites-enabled/$APP_NAME"; do
    if exists "$p"; then found=1; break; fi
  done
  (( found )) || { info "S.A.M. ist nicht installiert (nichts zu entfernen)."; exit 0; }
}

# Alte Installation unter dem Namen "bibliothek" (vor der Umbenennung): nicht Teil dieser Deinstallation
warn_legacy() {
  local p left=()
  for p in "$UNIT_DIR/$OLD_NAME.service" "/opt/$OLD_NAME" "/etc/$OLD_NAME" "/var/lib/$OLD_NAME" "/var/backups/$OLD_NAME" \
           "$CRON_DIR/$OLD_NAME-backup" "$NGINX_DIR/sites-available/$OLD_NAME" "$NGINX_DIR/sites-enabled/$OLD_NAME"; do
    if exists "$p"; then left+=("$p"); fi
  done
  if (( ${#left[@]} )); then
    warn "Reste einer früheren Installation unter dem Namen \"$OLD_NAME\" wurden nicht angefasst: ${left[*]}"
    warn "install.sh stellt sie auf \"$APP_NAME\" um; sonst bitte von Hand entfernen."
  fi
}

# --------------------------------------------------------------------------- Anwendung entfernen
# Zustand des Debian-Pakets bei dpkg: leer = unbekannt; zweites Zeichen n = nicht installiert, c = nur Einstellungen
package_state() {
  command -v dpkg-query >/dev/null || return 0
  dpkg-query -W -f='${db:Status-Abbrev}' "$PKG_NAME" 2>/dev/null || true
}

# Installation als Paket: dpkg entfernt Dienst, Programm und Befehle (mit --purge auch /etc/sam und die nginx-Site).
# Was install.sh darüber hinaus angelegt hat, räumen die Schritte danach ab.
remove_package() {
  local state
  state="$(package_state)"
  [[ -n "$state" && "${state:1:1}" != "n" ]] || return 0
  log "Paket $PKG_NAME entfernen (dpkg)"
  # SAM_UNINSTALL: das Paket verzichtet auf seinen Hinweis, welche Daten erhalten bleiben (das meldet dieses Skript)
  if (( PURGE )); then
    SAM_UNINSTALL=1 dpkg --purge "$PKG_NAME" || die "dpkg --purge $PKG_NAME ist fehlgeschlagen – es wurden keine Daten gelöscht."
  elif [[ "${state:1:1}" != "c" ]]; then
    SAM_UNINSTALL=1 dpkg --remove "$PKG_NAME" || die "dpkg --remove $PKG_NAME ist fehlgeschlagen."
  fi
}

remove_service() {
  log "Dienst anhalten und entfernen"
  if [[ -f "$UNIT_DIR/$SVC_NAME.service" ]] || systemctl cat "$SVC_NAME" >/dev/null 2>&1; then
    systemctl disable --now "$SVC_NAME" >/dev/null 2>&1 || true
  fi
  if [[ -f "$UNIT_DIR/$SVC_NAME.service" ]]; then
    rm -f "$UNIT_DIR/$SVC_NAME.service"
    info "entfernt: $UNIT_DIR/$SVC_NAME.service"
  fi
  # Eigene Anpassungen (systemctl edit sam)
  if [[ -d "$UNIT_DIR/$SVC_NAME.service.d" ]]; then
    rm -rf "${UNIT_DIR:?}/$SVC_NAME.service.d"
    info "entfernt: $UNIT_DIR/$SVC_NAME.service.d"
  fi
  # Update-Dienst; die Sicherungen vor Updates ($UPDATE_DIR/backups) bleiben ohne --purge erhalten
  if [[ -f "$UNIT_DIR/sam-update.path" ]]; then systemctl disable --now sam-update.path >/dev/null 2>&1 || true; fi
  local u
  for u in sam-update.path sam-update.service; do
    if [[ -f "$UNIT_DIR/$u" ]]; then rm -f "$UNIT_DIR/$u"; info "entfernt: $UNIT_DIR/$u"; fi
  done
  if [[ -d "$UPDATE_DIR" ]]; then
    rm -rf "${UPDATE_DIR:?}/previous" "${UPDATE_DIR:?}/work" "${UPDATE_DIR:?}/packages"
    rm -f "$UPDATE_DIR/ready" "$UPDATE_DIR/status.json" "$UPDATE_DIR/update.log"
    rmdir "$UPDATE_DIR" 2>/dev/null || true
  fi
  systemctl daemon-reload
  systemctl reset-failed "$SVC_NAME" >/dev/null 2>&1 || true
}

remove_commands() {
  log "Verwaltungsbefehl und Cron-Sicherung entfernen"
  local f
  for f in "$ADMIN_CMD" "$CRON_DIR/$APP_NAME-backup"; do
    if exists "$f"; then rm -f "$f"; info "entfernt: $f"; fi
  done
}

remove_nginx_site() {
  log "nginx-Site entfernen"
  local changed=0 f
  for f in "$NGINX_DIR/sites-enabled/$APP_NAME" "$NGINX_DIR/sites-available/$APP_NAME"; do
    if exists "$f"; then rm -f "$f"; info "entfernt: $f"; changed=1; fi
  done
  if (( changed )) && systemctl is-active --quiet nginx 2>/dev/null; then
    if nginx -t >/dev/null 2>&1; then
      systemctl reload nginx && info "nginx neu geladen."
    else
      warn "Die nginx-Konfiguration ist ungültig (nginx -t) – nginx wurde nicht neu geladen."
    fi
  fi
}

remove_app() {
  log "Programm entfernen"
  if exists "$APP_DIR"; then
    rm -rf "${APP_DIR:?}"
    info "entfernt: $APP_DIR"
  fi
}

# --------------------------------------------------------------------------- Daten löschen (nur mit --purge)
drop_database() {
  log "PostgreSQL: Datenbank und Benutzer löschen"
  if ! command -v psql >/dev/null; then
    warn "psql ist nicht installiert – Datenbank \"$DB_NAME\" und Benutzer \"$DB_USER\" wurden nicht gelöscht."
    return 0
  fi
  if ! runuser -u postgres -- pg_isready -q 2>/dev/null; then
    systemctl start postgresql >/dev/null 2>&1 || true
    for _ in $(seq 1 15); do runuser -u postgres -- pg_isready -q 2>/dev/null && break; sleep 1; done
  fi
  if ! runuser -u postgres -- pg_isready -q 2>/dev/null; then
    warn "PostgreSQL läuft nicht – Datenbank \"$DB_NAME\" und Benutzer \"$DB_USER\" wurden NICHT gelöscht. Später von Hand: \
sudo -u postgres psql -c 'DROP DATABASE $DB_NAME WITH (FORCE)' -c 'DROP ROLE $DB_USER'"
    return 0
  fi
  # Nicht im Namen der Datenbank oder des Benutzers etwas Fremdes löschen: die Namen sind feste Werte dieses Skripts
  runuser -u postgres -- psql -X -q -v ON_ERROR_STOP=1 -d postgres <<SQL
DROP DATABASE IF EXISTS $DB_NAME WITH (FORCE);
DROP ROLE IF EXISTS $DB_USER;
SQL
  info "Datenbank \"$DB_NAME\" und Benutzer \"$DB_USER\" gelöscht."
}

remove_data() {
  log "Daten löschen"
  local d f
  for d in "$CONF_DIR" "$STATE_DIR" "$BACKUP_DIR" "$UPDATE_DIR"; do
    if exists "$d"; then rm -rf "${d:?}"; info "entfernt: $d"; fi
  done
  for f in "$TLS_DIR/$APP_NAME.crt" "$TLS_DIR/$APP_NAME.key"; do
    if exists "$f"; then rm -f "$f"; info "entfernt: $f"; fi
  done
  if id -u "$SVC_USER" >/dev/null 2>&1; then
    local home
    home="$(getent passwd "$SVC_USER" | cut -d: -f6)"
    if [[ "$home" == "$STATE_DIR" ]]; then
      if pgrep -u "$SVC_USER" >/dev/null 2>&1; then
        warn "Es laufen noch Prozesse des Benutzers $SVC_USER – er wurde nicht gelöscht (danach: userdel $SVC_USER)."
      else
        userdel "$SVC_USER" >/dev/null
        if getent group "$SVC_USER" >/dev/null; then groupdel "$SVC_USER" >/dev/null 2>&1 || true; fi
        info "Dienstbenutzer $SVC_USER gelöscht."
      fi
    else
      warn "Der Benutzer \"$SVC_USER\" (Home $home) sieht nicht nach dem Dienstkonto von S.A.M. aus und wurde nicht gelöscht."
    fi
  fi
}

summary() {
  cat <<EOF

================================================================================
 S.A.M. wurde deinstalliert.
EOF
  if (( PURGE )); then
    cat <<EOF
   Alle Daten wurden gelöscht (Datenbank, Umgebungsdatei, Dateien, Sicherungen, Zertifikat, Dienstbenutzer).
EOF
  else
    cat <<EOF
   Erhalten geblieben: Datenbank "$DB_NAME" (Benutzer "$DB_USER"), $CONF_DIR, $STATE_DIR, $BACKUP_DIR,
   Zertifikat $TLS_DIR/$APP_NAME.crt/.key, Sicherungen vor Updates ($UPDATE_DIR/backups) und der Dienstbenutzer $SVC_USER.
   Neu installieren (übernimmt diese Daten): sudo apt install ./sam_<Version>_amd64.deb   (ZIP-Paket: sudo ./install.sh)
   Alles löschen:                          sudo ./uninstall.sh --purge   (aus dem ZIP-Paket bzw. vor dem Entfernen des Pakets)
EOF
  fi
  cat <<EOF
   Die Systempakete (PostgreSQL, nginx, …) wurden nicht entfernt.
================================================================================
EOF
}

main() {
  check_system

  if (( ! PURGE )); then
    if confirm "Auch ALLE Daten löschen (Datenbank, Bilder, Sicherungen, Kennwörter, Zertifikat)? Das lässt sich nicht rückgängig machen."; then
      PURGE=1
    fi
  fi
  if (( PURGE )); then
    # Mit --purge ausdrücklich bestätigen lassen (außer mit --yes)
    if (( ! ASSUME_YES )); then
      info "Es werden gelöscht: Datenbank \"$DB_NAME\" und Benutzer \"$DB_USER\", $CONF_DIR, $STATE_DIR, $BACKUP_DIR, $UPDATE_DIR, $TLS_DIR/$APP_NAME.*, Benutzer $SVC_USER."
      confirm "Wirklich alles löschen?" || die "Abgebrochen – es wurde nichts gelöscht."
    fi
  fi

  remove_package
  remove_service
  remove_commands
  remove_nginx_site
  remove_app
  if (( PURGE )); then
    drop_database
    remove_data
  fi
  warn_legacy
  summary
}
main
