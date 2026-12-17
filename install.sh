#!/usr/bin/env bash
# S.A.M. (Bibliothek des Schulträgers) – Installation und Aktualisierung auf Ubuntu 24.04 LTS (Rust-Version)
#
# Als root ausführen, im entpackten Projektordner (Paket mit bin/sam oder Quellcode mit Cargo.toml):
#   sudo ./install.sh --host sam.schultraeger.example
#
# Das Active Directory wird NICHT per Installationsparameter eingerichtet, sondern nur in der Weboberfläche
# (Schulträger -> Einstellungen -> Active Directory; erste Anmeldung mit dem temporären Einrichtungskonto).
#
# Namen und Orte (alle "sam"):
#   Dienst sam.service, Benutzer sam, Programm /opt/sam, Umgebungsdatei /etc/sam/sam.env, Daten /var/lib/sam,
#   Cron-Sicherung /var/backups/sam, nginx-Site "sam", Zertifikat /etc/nginx/tls/sam.crt/.key, Befehl sam-admin.
# Unverändert "bibliothek": die PostgreSQL-Datenbank samt Datenbankbenutzer und die Umgebungsvariablen BIBLIOTHEK_*
#   (so liest sie das Programm; eine Umbenennung wäre eine Änderung am Programm und an den Daten).
#
# Das Skript ist wiederholbar (Aktualisierung): vorhandene Einstellungen, Kennwörter und Daten bleiben erhalten.
# Es gibt keine Konfigurationsdatei: Einstellungen stehen in der Datenbank (Tabelle app_settings, Oberfläche:
# Schulträger -> Einstellungen), Datenbank-Zugang und Kennwörter in /etc/sam/sam.env.
# Updates aus der Oberfläche (Schulträger -> Updates): Die Einheit sam-update ruft install.sh aus dem geladenen Paket
# mit --update auf. Dabei bleiben Systempakete, nginx/TLS, die Umgebungsdatei und das Einrichtungskonto unberührt.
# Eine frühere Installation unter dem Namen "bibliothek" (Dienst, Benutzer, Ordner; auch die PowerShell-Version
# bis 19.2) wird auf "sam" umgestellt; Daten, Kennwörter und das TLS-Zertifikat werden übernommen.
#
# Paketbetrieb (ab 19.6): Unter Debian/Ubuntu wird S.A.M. als Paket installiert (sudo apt install ./sam_<Version>_amd64.deb).
# Das Paket bringt Programm, Oberfläche, systemd-Einheiten und die Befehle sam-admin und sam-setup mit; sein postinst ruft
# dieses Skript als /opt/sam/install.sh --package --auto auf, "sudo sam-setup [--host …]" ruft es mit --package auf.
# Im Paketbetrieb installiert das Skript keine Systempakete (das regeln die Abhängigkeiten des Pakets) und kopiert keine
# Programmdateien; es richtet Datenbank, Umgebungsdatei, nginx/TLS und Dienst ein bzw. ergänzt Schema und Dienst.
# Eine Installation aus dem ZIP-Paket wird dabei übernommen: Daten und Einstellungen bleiben, die von install.sh
# angelegten Einheiten unter /etc/systemd/system und /usr/local/sbin/sam-admin ersetzt das Paket.

set -Eeuo pipefail
trap 'echo "FEHLER in Zeile $LINENO (Befehl: $BASH_COMMAND)" >&2' ERR

SRC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd /   # runuser/postgres darf nicht im (evtl. nicht lesbaren) Startverzeichnis arbeiten

APP_NAME=sam
APP_DIR=/opt/$APP_NAME
APP_BIN="$APP_DIR/bin/sam"
CONF_DIR=/etc/$APP_NAME
ENV_FILE="$CONF_DIR/$APP_NAME.env"
STATE_DIR=/var/lib/$APP_NAME
BACKUP_DIR=/var/backups/$APP_NAME
NGINX_DIR=/etc/nginx
TLS_DIR="$NGINX_DIR/tls"
UNIT_DIR=/etc/systemd/system
CRON_DIR=/etc/cron.daily
ADMIN_CMD=/usr/local/sbin/sam-admin
UPDATE_DIR=/var/lib/sam-update
# Orte der Dateien, die das Debian-Paket selbst mitbringt (Paketbetrieb)
PKG_UNIT_DIR=/usr/lib/systemd/system
PKG_ADMIN_CMD=/usr/sbin/sam-admin
SVC_NAME=$APP_NAME
SVC_USER=$APP_NAME
# Datenbank und Datenbankbenutzer behalten ihren Namen (das Programm erwartet ihn als Standard)
DB_NAME=bibliothek
DB_USER=bibliothek

# Frühere Namen, unter denen S.A.M. bis zur Umbenennung installiert wurde
OLD_NAME=bibliothek
OLD_APP_DIR=/opt/$OLD_NAME
OLD_CONF_DIR=/etc/$OLD_NAME
OLD_STATE_DIR=/var/lib/$OLD_NAME
OLD_BACKUP_DIR=/var/backups/$OLD_NAME

SERVER_NAME=""
AD_BIND_PASSWORD="${BIBLIOTHEK_AD_PASSWORD:-}"   # bewusst nicht als Argument (wäre in "ps" sichtbar); nur über die Umgebung des Aufrufs
CERT_FILE=""
KEY_FILE=""
SAM_BIN=""
SKIP_NGINX=0
UPDATE_MODE=0
FROM_POWERSHELL=0
PACKAGE_MODE=0      # --package: Aufruf aus dem Debian-Paket (postinst, sam-setup)
AUTO_MODE=0         # --auto: vorhandene Installation aktualisieren, sonst neu einrichten (postinst)
NO_SETUP_ACCOUNT=0  # --no-setup-account: kein Einrichtungskonto anlegen und anzeigen
HOST_GIVEN=0

log()  { printf '\n\033[1m==> %s\033[0m\n' "$*"; }
info() { printf '    %s\n' "$*"; }
warn() { printf '\033[33mWARNUNG: %s\033[0m\n' "$*" >&2; }
die()  { printf '\033[31mFEHLER: %s\033[0m\n' "$*" >&2; exit 1; }

usage() {
  cat <<'EOF'
Verwendung: sudo ./install.sh [Optionen]

  --host NAME             Servername (FQDN) für nginx/TLS (Standard: hostname -f)
  --cert DATEI --key DATEI  vorhandenes TLS-Zertifikat samt Schlüssel (PEM) verwenden;
                            ohne Angabe wird ein selbstsigniertes Zertifikat erzeugt
  --binary DATEI          dieses Programm "sam" installieren (Standard: bin/sam im Paket, sonst
                          target/release/sam; im Quellcode-Ordner wird es mit cargo gebaut)
  --skip-nginx            nginx nicht einrichten (eigener Reverse-Proxy)
  --update                nur Programm, Datenbankschema und Dienst aktualisieren (nutzt die Update-Funktion der
                          Oberfläche): keine Systempakete, kein nginx/TLS, keine Änderung an der Umgebungsdatei
  --no-setup-account      bei einer Neuinstallation kein Einrichtungskonto anlegen (später: sudo sam-admin --new-setup-account)
  -h, --help              diese Hilfe

Nur für das Debian-Paket (Aufruf durch das Paket bzw. als "sudo sam-setup"):
  --package               Paketbetrieb: Programm und Einheiten liegen schon unter /opt/sam bzw. /usr/lib/systemd/system;
                          keine Systempakete, kein Kopieren. Eine vorhandene nginx-Site bleibt, solange --host fehlt.
  --auto                  mit --package: vorhandene Installation nur aktualisieren (wie --update), sonst neu einrichten

Das Active Directory (Domänencontroller, Basis-DN, Dienstkonto, Administratorengruppe) wird nicht hier,
sondern nur in der Weboberfläche eingerichtet: Schulträger -> Einstellungen -> Active Directory.
Das Kennwort des AD-Dienstkontos kann dort nicht eingegeben werden; es steht in /etc/sam/sam.env
(BIBLIOTHEK_AD_PASSWORD, Rechte 0600) und wird beim Aufruf nur übernommen, wenn die Umgebungsvariable
BIBLIOTHEK_AD_PASSWORD gesetzt ist. Sonst bleibt ein vorhandener Eintrag unverändert.

Eine frühere Installation unter dem Namen "bibliothek" wird dabei auf "sam" umgestellt.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --host)           SERVER_NAME="${2:?}"; HOST_GIVEN=1; shift 2 ;;
    --ad-host|--ad-base-dn|--ad-bind-user|--ad-admin-group)
                      warn "$1 ist entfallen und ohne Wirkung: Das Active Directory wird nur noch in der Weboberfläche eingerichtet (Schulträger -> Einstellungen -> Active Directory)."
                      shift; [[ $# -eq 0 || "$1" == -* ]] || shift ;;
    --cert)          CERT_FILE="${2:?}"; shift 2 ;;
    --key)            KEY_FILE="${2:?}"; shift 2 ;;
    --binary)         SAM_BIN="${2:?}"; shift 2 ;;
    --pwsh)           warn "--pwsh ist ohne Wirkung: S.A.M. braucht keine PowerShell mehr."; shift; [[ $# -eq 0 || "$1" == -* ]] || shift ;;
    --skip-nginx)     SKIP_NGINX=1; shift ;;
    --update)         UPDATE_MODE=1; SKIP_NGINX=1; shift ;;
    --package)        PACKAGE_MODE=1; shift ;;
    --auto)           AUTO_MODE=1; shift ;;
    --no-setup-account) NO_SETUP_ACCOUNT=1; shift ;;
    -h|--help)        usage; exit 0 ;;
    *)                usage >&2; die "Unbekannte Option: $1" ;;
  esac
done

# Relative Pfade vor dem Wechsel nach / auflösen
ORIG_PWD="${OLDPWD:-/}"
abspath() { case "$1" in /*) printf '%s' "$1" ;; *) printf '%s/%s' "$ORIG_PWD" "$1" ;; esac; }

# Datei, Ordner oder (auch ins Leere zeigender) Symlink vorhanden?
exists() { [[ -e "$1" || -L "$1" ]]; }

# Wert aus der Umgebungsdatei (leer, wenn es die Datei oder den Eintrag nicht gibt)
env_value() {
  if [[ -f "$ENV_FILE" ]]; then grep -oP "^$1=\"\\K[^\"]*" "$ENV_FILE" || true; fi
}

# Datenbank-Angabe: Umgebung des Aufrufs (der Update-Dienst lädt die Umgebungsdatei), sonst Umgebungsdatei, sonst Standard
db_setting() {   # Variable Standardwert
  local v="${!1:-}"
  [[ -n "$v" ]] || v="$(env_value "$1")"
  printf '%s' "${v:-$2}"
}

# Läuft systemd auf diesem System (nicht beim Bau eines Container-Images oder in einem chroot)?
systemd_running() { [[ -d /run/systemd/system ]]; }

# Gibt es schon eine eingerichtete Installation (Umgebungsdatei mit dem Datenbankkennwort)?
existing_installation() { [[ -f "$ENV_FILE" && -n "$(env_value BIBLIOTHEK_DB_PASSWORD)" ]]; }

# psql als Anwendungsbenutzer gegen die Anwendungsdatenbank (SQL über Standardeingabe oder weitere Argumente)
db_psql() {
  PGPASSWORD="$(env_value BIBLIOTHEK_DB_PASSWORD)" psql -X -q -h 127.0.0.1 -U "$DB_USER" -d "$DB_NAME" -v ON_ERROR_STOP=1 "$@"
}

# --------------------------------------------------------------------------- Voraussetzungen
check_system() {
  if (( PACKAGE_MODE )); then
    [[ $EUID -eq 0 ]] || die "Bitte als root ausführen (sudo sam-setup)."
    [[ "$SRC_DIR" == "$APP_DIR" ]] || die "--package gilt nur für das installierte Paket (Aufruf: sudo sam-setup)."
    if ! systemd_running; then
      # z. B. beim Bau eines Container-Images: Das Paket ist entpackt, einrichten lässt es sich erst auf dem laufenden System
      warn "systemd läuft hier nicht – S.A.M. ist entpackt, aber noch nicht eingerichtet. Auf dem laufenden System: sudo sam-setup"
      exit 0
    fi
  elif (( AUTO_MODE )); then
    die "--auto gibt es nur zusammen mit --package."
  fi
  [[ $EUID -eq 0 ]] || die "Bitte als root ausführen (sudo ./install.sh)."
  [[ -z "$CERT_FILE" ]] || CERT_FILE="$(abspath "$CERT_FILE")"
  [[ -z "$KEY_FILE" ]] || KEY_FILE="$(abspath "$KEY_FILE")"
  [[ -z "$SAM_BIN" ]] || SAM_BIN="$(abspath "$SAM_BIN")"
  [[ -f "$SRC_DIR/www/index.html" && -f "$SRC_DIR/db/schema.sql" && -f "$SRC_DIR/config/$SVC_NAME.service" ]] \
    || die "www/, db/schema.sql und config/$SVC_NAME.service fehlen neben install.sh."
  if (( ! SKIP_NGINX )); then
    [[ -f "$SRC_DIR/config/nginx-$APP_NAME.conf" ]] || die "config/nginx-$APP_NAME.conf fehlt neben install.sh."
  fi
  if [[ -r /etc/os-release ]]; then
    # shellcheck disable=SC1091
    . /etc/os-release
    if [[ "${ID:-}" != "ubuntu" || "${VERSION_ID:-}" != "24.04" ]]; then
      warn "Getestet ist nur Ubuntu 24.04 LTS – gefunden: ${PRETTY_NAME:-unbekannt}."
    fi
  fi
  command -v systemctl >/dev/null || die "systemd wird benötigt."
  if [[ -z "$SERVER_NAME" ]]; then
    SERVER_NAME="$(hostname -f 2>/dev/null || hostname 2>/dev/null || true)"
    # Die Paketinstallation fragt nichts ab: Ein unbrauchbarer Rechnername darf sie nicht abbrechen.
    if (( AUTO_MODE )) && [[ ! "$SERVER_NAME" =~ ^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$ ]]; then
      warn "Der Rechnername '$SERVER_NAME' eignet sich nicht als Servername – verwendet wird 'localhost'. Ändern: sudo sam-setup --host NAME"
      SERVER_NAME="localhost"
    fi
  fi
  [[ "$SERVER_NAME" =~ ^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$ ]] || die "Ungültiger Servername: $SERVER_NAME"
  if [[ -n "$CERT_FILE" || -n "$KEY_FILE" ]]; then
    [[ -r "$CERT_FILE" && -r "$KEY_FILE" ]] || die "--cert und --key müssen beide angegeben und lesbar sein."
  fi
}

install_packages() {
  log "Systempakete installieren"
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  # postgresql bringt pg_dump/pg_restore/psql mit (Sicherung, "sam restore"); python3 für die Umgebungsdatei und die Einstellungen
  local pkgs=(postgresql openssl curl ca-certificates locales python3 cron)
  if (( ! SKIP_NGINX )); then pkgs+=(nginx); fi
  apt-get install -y -qq "${pkgs[@]}"
  local pgmajor
  pgmajor="$(psql --version | sed -E 's/[^0-9]*([0-9]+).*/\1/')"
  if (( pgmajor < 14 )); then warn "PostgreSQL $pgmajor gefunden – getestet/vorgesehen ist 16."; fi
  info "PostgreSQL $pgmajor"
}

ensure_locale() {
  if ! locale -a | grep -qiE '^de_DE\.utf-?8$'; then
    log "Gebietsschema de_DE.UTF-8 erzeugen (korrekte deutsche Sortierung in der Datenbank)"
    sed -i 's/^# *\(de_DE.UTF-8 UTF-8\)/\1/' /etc/locale.gen
    grep -q '^de_DE.UTF-8 UTF-8' /etc/locale.gen || echo 'de_DE.UTF-8 UTF-8' >> /etc/locale.gen
    locale-gen de_DE.UTF-8 >/dev/null
    # PostgreSQL liest die verfügbaren Gebietsschemata beim Start
    systemctl restart postgresql 2>/dev/null || true
  fi
}

# Baut "sam" aus dem Quellcode (nur, wenn kein fertiges Programm beiliegt). cargo läuft als der Benutzer, der sudo aufgerufen hat,
# damit target/ ihm gehört und seine rustup-Installation (~/.cargo) benutzt wird.
build_binary() {
  local builder="${SUDO_USER:-root}" home cargo=""
  home="$(getent passwd "$builder" | cut -d: -f6)"
  if [[ -n "$home" && -x "$home/.cargo/bin/cargo" ]]; then cargo="$home/.cargo/bin/cargo"
  elif command -v cargo >/dev/null; then cargo="$(command -v cargo)"; fi
  [[ -n "$cargo" ]] || return 1
  info "Baue sam aus dem Quellcode mit $cargo (als $builder, das dauert einige Minuten) …"
  runuser -u "$builder" -- env HOME="$home" PATH="$(dirname "$cargo"):/usr/local/bin:/usr/bin:/bin" \
    "$cargo" build --release --locked --manifest-path "$SRC_DIR/Cargo.toml" \
    || die "Der Build ist fehlgeschlagen (Meldung siehe oben). Benötigt werden ein aktuelles stabiles Rust (rustup) und Zugriff auf crates.io."
  [[ -x "$SRC_DIR/target/release/sam" ]] || die "Nach dem Build fehlt target/release/sam."
  SAM_BIN="$SRC_DIR/target/release/sam"
}

find_binary() {
  log "Programm sam"
  if [[ -z "$SAM_BIN" ]]; then
    local c
    for c in "$SRC_DIR/bin/sam" "$SRC_DIR/target/release/sam"; do
      if [[ -f "$c" && -x "$c" ]]; then SAM_BIN="$c"; break; fi
    done
  fi
  if [[ -z "$SAM_BIN" ]]; then
    [[ -f "$SRC_DIR/Cargo.toml" ]] || die "bin/sam fehlt neben install.sh (Paket unvollständig?) – oder mit --binary den Pfad angeben."
    build_binary || die "Kein fertiges Programm gefunden und cargo ist nicht installiert. Entweder das fertige Paket (mit bin/sam) verwenden, \
mit --binary den Pfad angeben oder Rust installieren (https://rustup.rs) und install.sh erneut aufrufen."
  fi
  [[ -f "$SAM_BIN" && -x "$SAM_BIN" ]] || die "Programm nicht ausführbar: $SAM_BIN"
  local ver
  ver="$("$SAM_BIN" --version 2>/dev/null)" || die "$SAM_BIN lässt sich nicht starten (falsche Architektur? Erwartet: $(uname -m))."
  info "$ver ($SAM_BIN)"
}

# --------------------------------------------------------------------------- Umstellung "bibliothek" -> "sam"
# Verschiebt Ordner, Datei oder Symlink. Ein vorhandenes Ziel bleibt unangetastet (nur ein leerer Ordner wird ersetzt).
move_path() {   # alt neu
  local from="$1" to="$2"
  exists "$from" || return 0
  if [[ -d "$to" && ! -L "$to" ]]; then rmdir "$to" 2>/dev/null || true; fi
  if exists "$to"; then
    warn "$to ist schon vorhanden – $from wird nicht verschoben (Inhalt bitte von Hand prüfen und zusammenführen)."
    return 0
  fi
  if [[ -d "$from" && ! -L "$from" ]] && mountpoint -q "$from" 2>/dev/null; then
    die "$from ist ein eigener Einhängepunkt und lässt sich nicht verschieben. Bitte den Einhängepunkt auf $to ändern (fstab/mount) und install.sh erneut ausführen."
  fi
  mv "$from" "$to"
  info "verschoben: $from -> $to"
}

# Dienstbenutzer (und seine Gruppe) umbenennen; Dateien behalten ihre Eigentümer, weil sie an der Nummer hängen
migrate_service_user() {
  id -u "$OLD_NAME" >/dev/null 2>&1 || return 0
  if id -u "$SVC_USER" >/dev/null 2>&1; then
    warn "Der Benutzer \"$OLD_NAME\" bleibt bestehen, weil es den Benutzer \"$SVC_USER\" schon gibt. Nach der Prüfung kann er mit 'userdel $OLD_NAME' entfernt werden."
    return 0
  fi
  local home
  home="$(getent passwd "$OLD_NAME" | cut -d: -f6)"
  if [[ "$home" != "$OLD_STATE_DIR" && "$home" != "$STATE_DIR" ]]; then
    warn "Der Benutzer \"$OLD_NAME\" (Home $home) sieht nicht nach dem Dienstkonto von S.A.M. aus und wird nicht umbenannt; es wird ein neuer Benutzer \"$SVC_USER\" angelegt."
    return 0
  fi
  if pgrep -u "$OLD_NAME" >/dev/null 2>&1; then
    die "Es laufen noch Prozesse des Benutzers $OLD_NAME (ps -u $OLD_NAME). Bitte beenden und install.sh erneut ausführen."
  fi
  usermod --login "$SVC_USER" --home "$STATE_DIR" "$OLD_NAME"
  if getent group "$OLD_NAME" >/dev/null && ! getent group "$SVC_USER" >/dev/null; then
    groupmod --new-name "$SVC_USER" "$OLD_NAME"
  fi
  info "Dienstbenutzer umbenannt: $OLD_NAME -> $SVC_USER"
}

# Cron-Sicherungen: Ordner verschieben und die Dateien von bibliothek-*.dump in sam-*.dump umbenennen, damit die
# Aufbewahrung (14 Tage) des neuen Cron-Auftrags sie weiter erfasst. (Die Sicherungen der Anwendung selbst heißen
# weiter bibliothek-JJJJMMTT-HHMMSS; diesen Namen erwartet das Programm.)
migrate_cron_backups() {
  if [[ -d "$OLD_BACKUP_DIR" && ! -L "$OLD_BACKUP_DIR" ]]; then
    install -d -m 0700 "$BACKUP_DIR"
    local f b
    for f in "$OLD_BACKUP_DIR"/*; do
      exists "$f" || continue
      b="$(basename "$f")"
      # mv -n meldet ab coreutils 9.2 einen Fehlercode, wenn es wegen eines vorhandenen Ziels nichts tut
      mv -n "$f" "$BACKUP_DIR/${b/#"$OLD_NAME"-/$APP_NAME-}" || true
    done
    if rmdir "$OLD_BACKUP_DIR" 2>/dev/null; then
      info "verschoben: $OLD_BACKUP_DIR -> $BACKUP_DIR"
    else
      warn "In $OLD_BACKUP_DIR sind Dateien übrig geblieben (gleichnamige Dateien in $BACKUP_DIR?) – bitte prüfen."
    fi
  else
    move_path "$OLD_BACKUP_DIR" "$BACKUP_DIR"
  fi
  if [[ -f "$CRON_DIR/$OLD_NAME-backup" ]]; then
    rm -f "$CRON_DIR/$OLD_NAME-backup"
    info "alter Cron-Auftrag entfernt: $CRON_DIR/$OLD_NAME-backup (ersetzt durch $CRON_DIR/$APP_NAME-backup)"
  fi
}

migrate_legacy_layout() {
  local legacy=0 p
  for p in "$UNIT_DIR/$OLD_NAME.service" "$OLD_APP_DIR" "$OLD_CONF_DIR" "$OLD_STATE_DIR" "$OLD_BACKUP_DIR" \
           "$CRON_DIR/$OLD_NAME-backup" "$NGINX_DIR/sites-available/$OLD_NAME" "$NGINX_DIR/sites-enabled/$OLD_NAME"; do
    if exists "$p"; then legacy=1; break; fi
  done
  (( legacy )) || return 0
  log "Frühere Installation (\"$OLD_NAME\") auf \"$APP_NAME\" umstellen"

  # 1. Alten Dienst anhalten und entfernen (der neue Dienst heißt sam und läuft auf demselben Port)
  if [[ -f "$UNIT_DIR/$OLD_NAME.service" ]]; then
    if grep -qE 'pwsh|Start-Bibliothek\.ps1' "$UNIT_DIR/$OLD_NAME.service"; then FROM_POWERSHELL=1; fi
    systemctl disable --now "$OLD_NAME" >/dev/null 2>&1 || true
    rm -f "$UNIT_DIR/$OLD_NAME.service"
    systemctl daemon-reload
    systemctl reset-failed "$OLD_NAME" >/dev/null 2>&1 || true
    info "alter Dienst $OLD_NAME angehalten und entfernt (der neue Dienst heißt $SVC_NAME)"
  fi

  # 2. Ordner und Umgebungsdatei
  move_path "$OLD_APP_DIR" "$APP_DIR"
  if exists "$APP_DIR" && ! exists "$OLD_APP_DIR"; then
    # install.sh lief aus dem alten Programmordner: Pfade auf den neuen Ort umbiegen
    if [[ "$SRC_DIR" == "$OLD_APP_DIR" || "$SRC_DIR" == "$OLD_APP_DIR"/* ]]; then SRC_DIR="$APP_DIR${SRC_DIR#"$OLD_APP_DIR"}"; fi
    if [[ "$SAM_BIN" == "$OLD_APP_DIR"/* ]]; then SAM_BIN="$APP_DIR${SAM_BIN#"$OLD_APP_DIR"}"; fi
  fi
  move_path "$OLD_CONF_DIR" "$CONF_DIR"
  if ! exists "$ENV_FILE"; then
    local oldenv
    for oldenv in "$CONF_DIR/$OLD_NAME.env" "$OLD_CONF_DIR/$OLD_NAME.env"; do
      if [[ -f "$oldenv" ]]; then
        install -d -m 0750 -o root -g root "$CONF_DIR"
        mv "$oldenv" "$ENV_FILE"
        info "verschoben: $oldenv -> $ENV_FILE"
        break
      fi
    done
  fi
  move_path "$OLD_STATE_DIR" "$STATE_DIR"
  migrate_service_user
  migrate_cron_backups

  # 3. TLS-Zertifikat (das eigene Zertifikat des Betreibers bleibt erhalten) und alte nginx-Site
  if (( ! SKIP_NGINX )); then
    local ext
    for ext in crt key; do
      if [[ -f "$TLS_DIR/$OLD_NAME.$ext" ]] && ! exists "$TLS_DIR/$APP_NAME.$ext"; then
        mv "$TLS_DIR/$OLD_NAME.$ext" "$TLS_DIR/$APP_NAME.$ext"
        info "verschoben: $TLS_DIR/$OLD_NAME.$ext -> $TLS_DIR/$APP_NAME.$ext"
      fi
    done
    rm -f "$NGINX_DIR/sites-enabled/$OLD_NAME" "$NGINX_DIR/sites-available/$OLD_NAME"
  fi
  info "Die Datenbank \"$DB_NAME\" (Benutzer \"$DB_USER\") und die Variablen BIBLIOTHEK_* behalten ihren Namen."
}

# --------------------------------------------------------------------------- Anwendung
create_user_and_dirs() {
  log "Dienstbenutzer und Verzeichnisse"
  if id -u "$SVC_USER" >/dev/null 2>&1; then
    local home
    home="$(getent passwd "$SVC_USER" | cut -d: -f6)"
    [[ "$home" == "$STATE_DIR" ]] \
      || die "Der Benutzer \"$SVC_USER\" existiert schon, ist aber nicht das Dienstkonto von S.A.M. (Home $home statt $STATE_DIR). Der Dienst soll nicht unter einem fremden Konto laufen – bitte das Konto umbenennen oder entfernen."
  else
    useradd --system --home-dir "$STATE_DIR" --shell /usr/sbin/nologin "$SVC_USER"
  fi
  install -d -m 0750 -o "$SVC_USER" -g "$SVC_USER" "$STATE_DIR"
  # Nach einer Umstellung gehören die Dateien unter Umständen noch einer anderen Benutzernummer
  if [[ "$(stat -c %U "$STATE_DIR")" != "$SVC_USER" || -n "$(find "$STATE_DIR" ! -user "$SVC_USER" -print -quit)" ]]; then
    chown -R "$SVC_USER:$SVC_USER" "$STATE_DIR"
  fi
  install -d -m 0750 -o root -g "$SVC_USER" "$CONF_DIR"
}

# Dateien der PowerShell-Version (bis 19.2), die das Programm sam ersetzt
remove_legacy_files() {
  local removed=0 f
  for f in lib Start-Bibliothek.ps1 Restore-Bibliothek.ps1; do
    if [[ -e "$APP_DIR/$f" ]]; then rm -rf "${APP_DIR:?}/$f"; removed=1; fi
  done
  for f in "$APP_DIR"/bin/*.dll; do
    if [[ -e "$f" ]]; then rm -f "$f"; removed=1; fi
  done
  if (( removed )); then info "Dateien der PowerShell-Version entfernt (lib/, *.ps1, bin/*.dll)."; fi
  if (( FROM_POWERSHELL )); then
    info "Der Dienst wurde von PowerShell auf das Programm sam umgestellt (PowerShell selbst bleibt installiert und kann entfernt werden: apt-get remove powershell)."
  fi
}

# Commit, aus dem das Programm stammt: Grundlage für den Vergleich auf der Seite "Updates"
record_commit() {
  rm -f "$APP_DIR/COMMIT"
  if [[ -f "$SRC_DIR/COMMIT" ]]; then
    install -m 0644 "$SRC_DIR/COMMIT" "$APP_DIR/COMMIT"
  elif [[ -d "$SRC_DIR/.git" ]] && command -v git >/dev/null; then
    local sha
    sha="$(runuser -u "${SUDO_USER:-root}" -- git -C "$SRC_DIR" rev-parse HEAD 2>/dev/null || true)"
    if [[ "$sha" =~ ^[0-9a-f]{40}$ ]]; then printf '%s\n' "$sha" > "$APP_DIR/COMMIT"; fi
  fi
}

deploy_app() {
  if (( PACKAGE_MODE )); then
    # Programm und Oberfläche hat dpkg entpackt (Eigentümer und Rechte kommen aus dem Paket)
    remove_legacy_files
    return 0
  fi
  log "Anwendung nach $APP_DIR kopieren"
  install -d -m 0755 "$APP_DIR" "$APP_DIR/bin"
  if [[ "$SRC_DIR" != "$APP_DIR" ]]; then
    for d in www db config; do
      rm -rf "${APP_DIR:?}/$d"
      cp -a "$SRC_DIR/$d" "$APP_DIR/$d"
    done
    for f in README.md VERSION CHANGELOG.md; do
      if [[ -f "$SRC_DIR/$f" ]]; then install -m 0644 "$SRC_DIR/$f" "$APP_DIR/$f"; fi
    done
    record_commit
  fi
  remove_legacy_files
  # Programm über eine temporäre Datei ersetzen: ein laufender Dienst behält die alte Datei bis zum Neustart
  if [[ "$SAM_BIN" != "$APP_BIN" ]]; then
    install -m 0755 "$SAM_BIN" "$APP_BIN.new"
    mv -f "$APP_BIN.new" "$APP_BIN"
  fi
  # Der Anwendungscode gehört root und ist für den Dienstbenutzer nur lesbar
  chown -R root:root "$APP_DIR"
  find "$APP_DIR" -type d -exec chmod 0755 {} +
  find "$APP_DIR" -type f -exec chmod 0644 {} +
  chmod 0755 "$APP_BIN"
}

# --------------------------------------------------------------------------- Konfiguration
# Schreibt/ersetzt KEY="WERT" in der systemd-EnvironmentFile (Rechte 0600, Eigentümer root).
set_env() {
  python3 - "$ENV_FILE" "$1" "$2" <<'PY'
import os, re, sys
path, key, val = sys.argv[1:4]
lines = open(path, encoding='utf-8').read().splitlines() if os.path.exists(path) else []
new = '%s="%s"' % (key, val.replace('\\', '\\\\').replace('"', '\\"'))
for i, line in enumerate(lines):
    if re.match(r'^%s=' % re.escape(key), line):
        lines[i] = new
        break
else:
    lines.append(new)
fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
with os.fdopen(fd, 'w', encoding='utf-8') as f:
    f.write('\n'.join(lines) + '\n')
os.chmod(path, 0o600)
PY
}

setup_database() {
  log "PostgreSQL: Datenbank und Benutzer einrichten"
  systemctl enable --now postgresql >/dev/null
  for _ in $(seq 1 30); do runuser -u postgres -- pg_isready -q && break; sleep 1; done
  runuser -u postgres -- pg_isready -q || die "PostgreSQL startet nicht."

  local pw
  pw="$(env_value BIBLIOTHEK_DB_PASSWORD)"
  [[ -n "$pw" ]] || pw="$(openssl rand -hex 24)"
  set_env BIBLIOTHEK_DB_PASSWORD "$pw"

  runuser -u postgres -- psql -X -q -v ON_ERROR_STOP=1 -v pw="$pw" -d postgres <<'SQL'
SELECT format('CREATE ROLE %I LOGIN PASSWORD %L', 'bibliothek', :'pw')
 WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'bibliothek') \gexec
SELECT format('ALTER ROLE %I PASSWORD %L', 'bibliothek', :'pw')
 WHERE EXISTS (SELECT FROM pg_roles WHERE rolname = 'bibliothek') \gexec
SELECT 'CREATE DATABASE bibliothek OWNER bibliothek TEMPLATE template0 ENCODING ''UTF8'' LC_COLLATE ''de_DE.UTF-8'' LC_CTYPE ''de_DE.UTF-8'''
 WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = 'bibliothek') \gexec
SQL

  info "Schema einspielen (idempotent)"
  db_psql -f "$APP_DIR/db/schema.sql" \
    || die "Schema konnte nicht eingespielt werden (Anmeldung per TCP/scram an 127.0.0.1 prüfen: pg_hba.conf)."
}

# Ordner, die in der Datenbank stehen: Das Programm kennt als Standard-Speicherpfad der Sicherung fest
# /var/lib/bibliothek/backups. Der Dienst darf aber nur unter /var/lib/sam schreiben (StateDirectory), darum
#  1. werden Pfade der alten Ordner (Einstellungen, Seite "Sicherung") auf die neuen umgeschrieben und
#  2. wird Backup.DefaultPath auf /var/lib/sam/backups gesetzt, solange dort nichts (oder nichts Brauchbares) steht.
setup_db_paths() {
  local out n_settings=0 n_backup=0
  out="$(db_psql -t -A -v old_state="$OLD_STATE_DIR" -v new_state="$STATE_DIR" -v old_app="$OLD_APP_DIR" -v new_app="$APP_DIR" \
                 -v old_conf="$OLD_CONF_DIR" -v new_conf="$CONF_DIR" <<'SQL'
WITH s AS (
  UPDATE app_settings
     SET value = replace(replace(replace(value::text, :'old_state', :'new_state'), :'old_app', :'new_app'), :'old_conf', :'new_conf')::jsonb,
         updated_at = now(), updated_by = 'install.sh'
   WHERE strpos(value::text, :'old_state') > 0 OR strpos(value::text, :'old_app') > 0 OR strpos(value::text, :'old_conf') > 0
  RETURNING 1),
b AS (
  UPDATE backup_settings
     SET path = replace(path, :'old_state', :'new_state')
   WHERE strpos(path, :'old_state') = 1
  RETURNING 1)
SELECT (SELECT count(*) FROM s) || ' ' || (SELECT count(*) FROM b);
SQL
)"
  read -r n_settings n_backup <<<"$out"
  if (( ${n_settings:-0} > 0 )); then info "Pfade in ${n_settings} Einstellung(en) auf die neuen Ordner umgestellt."; fi
  if (( ${n_backup:-0} > 0 )); then info "Speicherpfad der Sicherung auf $STATE_DIR umgestellt."; fi

  db_psql -v p="$STATE_DIR/backups" <<'SQL'
INSERT INTO app_settings (key, value, updated_by) VALUES ('Backup.DefaultPath', to_jsonb(:'p'::text), 'install.sh')
ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now(), updated_by = EXCLUDED.updated_by
 WHERE app_settings.value = '""'::jsonb;
SQL
}

# Es gibt keine Konfigurationsdatei: Einstellungen stehen in der Datenbank (Oberfläche: Schulträger -> Einstellungen),
# Datenbank-Angaben und Kennwörter in $ENV_FILE.
# Das Active Directory wird nicht hier, sondern nur in der Weboberfläche eingerichtet; install.sh schreibt dafür
# keine Einstellungen in die Datenbank und ändert vorhandene Werte nicht.
write_config() {
  log "Geheimnisse ($ENV_FILE)"
  # Kennwort des AD-Dienstkontos: nur aus der Umgebung des Aufrufs (BIBLIOTHEK_AD_PASSWORD) übernehmen, sonst vorhandenen
  # Eintrag behalten bzw. einen leeren anlegen (die Oberfläche kennt dieses Kennwort nicht, es steht nur in der Umgebungsdatei).
  if [[ -n "$AD_BIND_PASSWORD" ]]; then
    set_env BIBLIOTHEK_AD_PASSWORD "$AD_BIND_PASSWORD"
  elif ! grep -q '^BIBLIOTHEK_AD_PASSWORD=' "$ENV_FILE"; then
    set_env BIBLIOTHEK_AD_PASSWORD ""
  fi
  chown root:root "$ENV_FILE"; chmod 0600 "$ENV_FILE"
}

# --------------------------------------------------------------------------- nginx / TLS
# Servername aus einer vorhandenen nginx-Site (erste Angabe server_name)
site_server_name() {
  sed -n 's/^[[:space:]]*server_name[[:space:]]\{1,\}\([^;[:space:]]*\).*/\1/p' "$1" 2>/dev/null | head -n 1
}

# Schreibt die nginx-Site aus der Vorlage; mit einer Größe über 0 steht davor server_names_hash_bucket_size (die Site wird
# im http-Block von nginx eingebunden, die Angabe gilt also für nginx insgesamt). Siehe nginx_site_test.
write_nginx_site() {   # Datei, Größe
  {
    if (( $2 > 0 )); then
      printf '%s\n' "# Von install.sh eingetragen: Der Servername ist länger, als nginx in der Standardeinstellung verwaltet." \
        "# Steht die Angabe auch in nginx.conf, gehört sie hier gelöscht (nginx meldet sie sonst als doppelt)." \
        "server_names_hash_bucket_size $2;" ""
    fi
    sed "s/__SERVER_NAME__/$SERVER_NAME/g" "$SRC_DIR/config/nginx-$APP_NAME.conf"
  } > "$1"
}

# Prüft die nginx-Konfiguration (nginx -t); die Ausgabe steht danach in NGINX_TEST_OUT. Ein langer Servername braucht eine
# größere server_names_hash_bucket_size: Mit dem Standard (auf x86-64 sind das 64) verwaltet nginx Namen bis 46 Zeichen und
# lehnt sonst die gesamte Konfiguration ab. Verlangt nginx die Angabe, wird die Site damit neu geschrieben und noch einmal
# geprüft. Zweites Argument: 1 = die Site stammt aus diesem Lauf und darf neu geschrieben werden.
NGINX_TEST_OUT=""
nginx_site_test() {   # Datei, neu schreiben erlaubt
  local size=128 first
  while (( ${#SERVER_NAME} + 32 > size && size < 1024 )); do size=$(( size * 2 )); done
  if NGINX_TEST_OUT="$(nginx -t 2>&1)"; then return 0; fi
  (( $2 )) || return 1
  if [[ "$NGINX_TEST_OUT" == *server_names_hash_bucket_size* ]]; then
    first="$NGINX_TEST_OUT"
    write_nginx_site "$1" "$size"
    if NGINX_TEST_OUT="$(nginx -t 2>&1)"; then
      info "nginx verlangt für den Servernamen (${#SERVER_NAME} Zeichen) eine größere server_names_hash_bucket_size: $size in der Site eingetragen."
      return 0
    fi
    # Hat nicht geholfen (z. B. steht die Angabe schon in nginx.conf): zurück zur Site ohne die Angabe, erste Meldung zeigen
    write_nginx_site "$1" 0
    NGINX_TEST_OUT="$first"
  elif [[ ! -f "$NGINX_DIR/nginx.conf" ]] && (( ${#SERVER_NAME} > 46 )); then
    # nginx ist noch nicht eingerichtet (apt richtet es im selben Lauf erst nach S.A.M. ein) und lässt sich nicht befragen.
    # Seine mitgelieferte nginx.conf setzt die Angabe nicht – ohne sie würde nginx mit diesem Namen gar nicht starten.
    write_nginx_site "$1" "$size"
  fi
  return 1
}

setup_nginx() {
  if (( SKIP_NGINX )); then info "nginx wird übersprungen (--skip-nginx)."; return; fi
  if (( PACKAGE_MODE )) && ! command -v nginx >/dev/null; then
    info "nginx ist nicht installiert – kein Reverse-Proxy eingerichtet. S.A.M. antwortet auf http://127.0.0.1:8080/;"
    info "entweder einen eigenen Reverse-Proxy davorsetzen oder: sudo apt install nginx && sudo sam-setup --host NAME"
    return
  fi
  log "nginx und TLS einrichten"
  local site="$NGINX_DIR/sites-available/$APP_NAME" keep_site=0 existing
  # Paketbetrieb: Eine vorhandene Site (mit dem Servernamen des Betreibers) bleibt, solange --host nicht angegeben ist
  if (( PACKAGE_MODE && ! HOST_GIVEN )) && [[ -f "$site" ]]; then
    keep_site=1
    existing="$(site_server_name "$site")"
    if [[ "$existing" =~ ^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$ ]]; then SERVER_NAME="$existing"; fi
  fi
  install -d -m 0755 "$TLS_DIR" "$NGINX_DIR/sites-available" "$NGINX_DIR/sites-enabled"
  if [[ -n "$CERT_FILE" ]]; then
    install -m 0644 "$CERT_FILE" "$TLS_DIR/$APP_NAME.crt"
    install -m 0600 "$KEY_FILE" "$TLS_DIR/$APP_NAME.key"
    info "Vorhandenes Zertifikat übernommen."
  elif [[ ! -f "$TLS_DIR/$APP_NAME.crt" || ! -f "$TLS_DIR/$APP_NAME.key" ]]; then
    # Der CN eines Zertifikats fasst höchstens 64 Zeichen. Maßgeblich für Browser ist der subjectAltName, und der trägt
    # immer den vollen Namen; ein längerer Name (z. B. der FQDN einer Cloud-VM) bekommt als CN seinen ersten Namensteil.
    local san="DNS:$SERVER_NAME" cn="$SERVER_NAME" openssl_out
    if [[ "$SERVER_NAME" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]]; then san="IP:$SERVER_NAME"; fi
    if (( ${#cn} > 64 )); then cn="${cn%%.*}"; cn="${cn:0:64}"; fi
    if ! openssl_out="$(openssl req -x509 -newkey rsa:3072 -nodes -days 825 -subj "/CN=$cn" -addext "subjectAltName=$san" \
        -keyout "$TLS_DIR/$APP_NAME.key" -out "$TLS_DIR/$APP_NAME.crt" 2>&1)"; then
      # Ohne die Fortschrittszeilen der Schlüsselerzeugung (nur Punkte, Plus, Sterne, Striche)
      printf '%s\n' "$openssl_out" | grep -v '^[.+*-]*$' >&2 || true
      die "Das selbstsignierte Zertifikat für '$SERVER_NAME' ließ sich nicht erzeugen (Meldung von openssl siehe oben). Abhilfe: ein eigenes Zertifikat mit --cert/--key übergeben oder mit --host einen anderen Servernamen wählen."
    fi
    chmod 0600 "$TLS_DIR/$APP_NAME.key"
    warn "Es wurde ein SELBSTSIGNIERTES Zertifikat erzeugt. Für den Produktivbetrieb bitte ein Zertifikat Ihrer CA einspielen ($TLS_DIR/$APP_NAME.crt/.key) und 'systemctl reload nginx' ausführen."
  fi
  if (( keep_site )); then
    info "Die vorhandene nginx-Site bleibt unverändert ($site, Servername $SERVER_NAME). Ändern: sudo sam-setup --host NAME"
  else
    write_nginx_site "$site" 0
  fi
  ln -sfn "../sites-available/$APP_NAME" "$NGINX_DIR/sites-enabled/$APP_NAME"
  if (( PACKAGE_MODE )); then
    # Installiert apt nginx im selben Lauf, ist es hier unter Umständen noch nicht fertig eingerichtet. Die Site liegt dann
    # schon bereit, und nginx lädt sie bei seinem eigenen Start.
    if nginx_site_test "$site" $(( ! keep_site )); then
      systemctl enable --now nginx >/dev/null 2>&1 || true
      systemctl reload nginx 2>/dev/null || warn "nginx ließ sich nicht neu laden – bitte prüfen: systemctl status nginx"
    else
      printf '%s\n' "$NGINX_TEST_OUT" | sed 's/^/    /' >&2
      warn "nginx meldet (noch) eine ungültige Konfiguration (nginx -t, Meldung siehe oben). Die Site ist angelegt; danach: sudo systemctl reload nginx"
    fi
    return
  fi
  nginx_site_test "$site" 1 || { printf '%s\n' "$NGINX_TEST_OUT" >&2; die "nginx-Konfiguration ungültig."; }
  systemctl enable --now nginx >/dev/null
  systemctl reload nginx
}

# Paketbetrieb, Aktualisierung: eine vorhandene, abgeschaltete nginx-Site wieder einschalten (nach "apt remove sam" bleibt
# die Datei, nur die Verknüpfung unter sites-enabled entfällt). Sonst bleibt nginx unberührt.
reenable_nginx_site() {
  local site="$NGINX_DIR/sites-available/$APP_NAME" link="$NGINX_DIR/sites-enabled/$APP_NAME"
  [[ -f "$site" && -d "$NGINX_DIR/sites-enabled" ]] || return 0
  if exists "$link"; then return 0; fi
  command -v nginx >/dev/null || return 0
  [[ -f "$TLS_DIR/$APP_NAME.crt" && -f "$TLS_DIR/$APP_NAME.key" ]] || return 0
  ln -sfn "../sites-available/$APP_NAME" "$link"
  if nginx -t >/dev/null 2>&1; then
    systemctl reload nginx 2>/dev/null || true
    info "nginx-Site wieder eingeschaltet ($site)."
  else
    unlink "$link"
    warn "Die vorhandene nginx-Site $site passt nicht mehr zur nginx-Konfiguration und bleibt abgeschaltet (sudo sam-setup --host NAME legt sie neu an)."
  fi
}

# --------------------------------------------------------------------------- Dienst
# Paketbetrieb: Einheiten und sam-admin einer früheren Installation mit install.sh entfernen – das Paket bringt sie unter
# $PKG_UNIT_DIR bzw. $PKG_ADMIN_CMD mit, und eine Einheit unter /etc/systemd/system würde die des Pakets verdecken.
# Eigene Anpassungen (systemctl edit sam -> sam.service.d) bleiben.
remove_classic_leftovers() {
  local u removed=0
  for u in sam.service sam-update.service sam-update.path; do
    if [[ -f "/etc/systemd/system/$u" && ! -L "/etc/systemd/system/$u" ]]; then
      unlink "/etc/systemd/system/$u"
      removed=1
    fi
  done
  if (( removed )); then
    # Verknüpfungen von "systemctl enable" zeigen noch auf die entfernten Dateien; enable legt sie unten neu an
    for u in sam.service sam-update.path; do
      if [[ -L "/etc/systemd/system/multi-user.target.wants/$u" ]]; then unlink "/etc/systemd/system/multi-user.target.wants/$u"; fi
    done
    info "Einheiten der Installation mit install.sh entfernt ($UNIT_DIR); es gelten die des Pakets ($PKG_UNIT_DIR)."
  fi
  if [[ -f /usr/local/sbin/sam-admin && ! -L /usr/local/sbin/sam-admin ]] && grep -q "$APP_BIN" /usr/local/sbin/sam-admin 2>/dev/null; then
    unlink /usr/local/sbin/sam-admin
    info "entfernt: $ADMIN_CMD (das Paket bringt $PKG_ADMIN_CMD mit)"
  fi
}

setup_service() {
  log "systemd-Dienst einrichten"
  if (( PACKAGE_MODE )); then
    [[ -f "$PKG_UNIT_DIR/$SVC_NAME.service" ]] || die "$PKG_UNIT_DIR/$SVC_NAME.service fehlt (Paket unvollständig?)."
    remove_classic_leftovers
  else
    install -m 0644 "$SRC_DIR/config/$SVC_NAME.service" "$UNIT_DIR/$SVC_NAME.service"
  fi
  systemctl daemon-reload
  systemctl enable "$SVC_NAME" >/dev/null 2>&1

  cat > "$CRON_DIR/$APP_NAME-backup" <<EOF
#!/bin/sh
# Tägliche Sicherung der Datenbank von S.A.M., 14 Tage Aufbewahrung (Wiederherstellung: siehe README)
set -e
DIR=$BACKUP_DIR
install -d -m 0700 "\$DIR"
runuser -u postgres -- pg_dump -Fc $DB_NAME > "\$DIR/$APP_NAME-\$(date +%F).dump"
find "\$DIR" -name '$APP_NAME-*.dump' -mtime +14 -delete
EOF
  chmod 0755 "$CRON_DIR/$APP_NAME-backup"

  # Verwaltungsbefehle (Selbsttest, Einrichtungskonto, Notfallzugang) als Dienstbenutzer mit der Umgebung des Dienstes:
  # sam-admin (config/sam-admin). Das Paket bringt den Befehl selbst mit ($PKG_ADMIN_CMD).
  if (( ! PACKAGE_MODE )); then
    install -m 0755 "$SRC_DIR/config/sam-admin" "$ADMIN_CMD"
  fi

  setup_updater
}

# Update aus der Oberfläche: Der Dienst legt nur eine Anforderung unter $STATE_DIR/update ab; sam-update.path startet
# dann als root "sam run-update". Die Datei "ready" zeigt der Oberfläche, dass das eingerichtet ist.
setup_updater() {
  install -d -m 0755 -o root -g root "$UPDATE_DIR"
  # Im Ordner des Dienstes nichts als root anlegen oder umschreiben: eine dort vorbereitete Verknüpfung gäbe dem
  # Dienst sonst Rechte an fremden Verzeichnissen. Deshalb als Dienstbenutzer anlegen.
  runuser -u "$SVC_USER" -- mkdir -p -m 0750 "$STATE_DIR/update" \
    || warn "$STATE_DIR/update ließ sich nicht anlegen – Updates aus der Oberfläche sind nicht möglich."
  if (( ! PACKAGE_MODE )); then
    install -m 0644 "$SRC_DIR/config/sam-update.service" "$UNIT_DIR/sam-update.service"
    install -m 0644 "$SRC_DIR/config/sam-update.path" "$UNIT_DIR/sam-update.path"
  fi
  systemctl daemon-reload
  systemctl enable --now sam-update.path >/dev/null 2>&1 \
    || { warn "sam-update.path ließ sich nicht starten – Updates aus der Oberfläche sind nicht möglich."; rm -f "$UPDATE_DIR/ready"; return 0; }
  : > "$UPDATE_DIR/ready"
  info "Updates aus der Oberfläche eingerichtet (sam-update.path)."
}

# Programm als Dienstbenutzer mit der Umgebung des Dienstes ausführen (Ausgabe nur auf dieses Terminal)
run_as_service() {
  systemd-run --quiet --wait --pipe --collect \
    -p User="$SVC_USER" -p EnvironmentFile="$ENV_FILE" -p Environment="HOME=$STATE_DIR" -p Environment="SAM_ROOT=$APP_DIR" \
    -p WorkingDirectory="$APP_DIR" "$APP_BIN" "$@"
}

run_selftest() {
  log "Selbsttest (Konfiguration, Datenbank, Schema, Active Directory)"
  if run_as_service --self-test; then
    info "Selbsttest erfolgreich."
    return 0
  fi
  warn "Der Selbsttest ist fehlgeschlagen (Meldung siehe oben). Meist fehlen noch die AD-Angaben (Weboberfläche: Schulträger -> Einstellungen -> Active Directory) oder das AD-Kennwort in $ENV_FILE."
  return 1
}

# Temporäres Einrichtungskonto: nur bei einer Neuinstallation (leere Datenbank). Die Anwendung entscheidet selbst, ob die Datenbank frisch ist;
# bei Updates bestehender Installationen legt sie nichts an und ändert nichts (Exit-Code 3). Das Einmalkennwort steht nur in dieser Variablen und wird
# einmal in der Zusammenfassung gezeigt – es wird nirgends gespeichert oder protokolliert (systemd-run --pipe schreibt nicht ins Journal).
SETUP_USER=""; SETUP_PASSWORD=""; SETUP_EXPIRES=""
create_setup_account() {
  log "Temporäres Einrichtungskonto (nur bei Neuinstallation)"
  local out rc=0
  out="$(run_as_service --new-setup-account)" || rc=$?
  SETUP_USER="$(sed -n '/^SAM_SETUP_USER=/{s///p;q;}' <<<"$out")"
  SETUP_PASSWORD="$(sed -n '/^SAM_SETUP_PASSWORD=/{s///p;q;}' <<<"$out")"
  SETUP_EXPIRES="$(sed -n '/^SAM_SETUP_EXPIRES=/{s///p;q;}' <<<"$out")"
  grep -v '^SAM_SETUP_' <<<"$out" || true
  if (( rc == 0 )) && [[ -n "$SETUP_PASSWORD" ]]; then
    info "Einrichtungskonto \"$SETUP_USER\" angelegt – Zugangsdaten stehen am Ende dieser Ausgabe."
  elif (( rc == 3 )); then
    info "Keine Neuinstallation – kein Einrichtungskonto angelegt, vorhandene Daten unverändert."
  else
    warn "Das Einrichtungskonto konnte nicht angelegt werden (Meldung siehe oben). Ohne AD-Angaben kann sich dann niemand anmelden."
  fi
}

SERVICE_UP=0
start_service() {
  log "Dienst starten"
  systemctl restart "$SVC_NAME"
  local code=""
  for _ in $(seq 1 20); do
    code="$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:8080/api/me || true)"
    [[ "$code" == "401" ]] && break
    sleep 1
  done
  if [[ "$code" == "401" ]]; then
    SERVICE_UP=1
    info "Anwendung antwortet (127.0.0.1:8080)."
  else
    warn "Die Anwendung antwortet noch nicht – Protokoll: journalctl -u $SVC_NAME -e"
  fi
}

summary() {
  local address="https://$SERVER_NAME/"
  if (( PACKAGE_MODE )) && ! exists "$NGINX_DIR/sites-enabled/$APP_NAME"; then
    address="http://127.0.0.1:8080/ (kein nginx eingerichtet – eigenen Reverse-Proxy mit TLS davorsetzen)"
  fi
  cat <<EOF

================================================================================
 S.A.M. installiert.
   Adresse:        $address
   Programm:       $APP_BIN ($("$APP_BIN" --version 2>/dev/null || echo sam))
   Einstellungen:  in der Oberfläche (Schulträger -> Einstellungen), gespeichert in der Datenbank
   Geheimnisse:    $ENV_FILE   (DB- und AD-Kennwort, Rechte 0600; auch BIBLIOTHEK_DB_HOST/_PORT/_NAME/_USER)
   Dienst:         systemctl status $SVC_NAME
   Updates:        in der Oberfläche (Schulträger -> Updates); Protokoll: journalctl -u sam-update
   Protokoll:      journalctl -u $SVC_NAME -f
   Verwaltung:     sudo sam-admin --self-test | --rescue-mode | --rescue-status | --rescue-end | --renew-setup-account
   Sicherung:      $BACKUP_DIR (täglich per cron, 14 Tage); Sicherungen der Oberfläche: $STATE_DIR/backups
EOF
  if (( PACKAGE_MODE )); then
    cat <<EOF
   Paket:          sam (Stand: dpkg -s sam). Einrichtung ändern: sudo sam-setup --host NAME [--cert DATEI --key DATEI]
EOF
  fi
  if (( NO_SETUP_ACCOUNT )); then
    cat <<EOF

 ERSTE ANMELDUNG: Bei einer Neuinstallation legt
   sudo sam-setup --host $SERVER_NAME
 das temporäre Einrichtungskonto an und zeigt Benutzername und Einmalkennwort (mit --host legen Sie zugleich den
 Servernamen für nginx/TLS fest; ohne Angabe gilt der Rechnername). Dieser Lauf zeigt sie nicht, weil apt seine
 Ausgabe mitschreibt (/var/log/apt/term.log).
EOF
  fi
  if [[ -n "$SETUP_PASSWORD" ]]; then
    cat <<EOF

 TEMPORÄRES EINRICHTUNGSKONTO (wird nur jetzt angezeigt und nirgends gespeichert – bitte notieren):
   Benutzername:   $SETUP_USER
   Einmalkennwort: $SETUP_PASSWORD
   Gültig bis:     $SETUP_EXPIRES  (danach: sudo sam-admin --renew-setup-account, siehe README)
   Bei der ersten Anmeldung muss das Kennwort geändert werden. Damit richten Sie unter Schulträger -> Einstellungen
   das Active Directory, unter "Schulen" die Schulen und unter "Administratoren" die echten Administratoren ein.
   Ohne AD legen Sie unter "Benutzerkonten" lokale Konten an.
   Das Konto wird automatisch geschlossen, sobald sich ein anderer Schulträger-Administrator anmeldet
   (AD oder lokales Konto) oder unter Administratoren -> "Einrichtung abschließen".
EOF
  fi
  cat <<EOF

 Nächste Schritte:
   1. Active Directory einrichten (nur in der Weboberfläche: Schulträger -> Einstellungen -> Active Directory) und das
      Dienstkonto-Kennwort als BIBLIOTHEK_AD_PASSWORD in $ENV_FILE eintragen. Das CA-Zertifikat der Domänencontroller muss im
      Ubuntu-Vertrauensspeicher liegen (siehe README, Abschnitt "Active Directory").
   2. Mit einem Mitglied der Admin-Gruppe anmelden und unter "Schulen (Mandanten)" je Schule die AD-OU anlegen.
   3. Lehrkräfte-Gruppe/-OU je Schule eintragen, danach "Jetzt abgleichen" ausführen.
================================================================================
EOF
}

# Schema im Update-Betrieb: Datenbank und Benutzer gibt es schon, die Zugangsdaten kommen aus der Umgebungsdatei
update_schema() {
  log "Datenbankschema ergänzen (idempotent)"
  local hint=""
  if (( PACKAGE_MODE )); then hint=" Läuft PostgreSQL? Danach: sudo dpkg --configure sam (oder vollständig neu einrichten: sudo sam-setup)."; fi
  PGPASSWORD="$(db_setting BIBLIOTHEK_DB_PASSWORD "")" \
    psql -X -q -v ON_ERROR_STOP=1 -h "$(db_setting BIBLIOTHEK_DB_HOST 127.0.0.1)" -p "$(db_setting BIBLIOTHEK_DB_PORT 5432)" \
         -U "$(db_setting BIBLIOTHEK_DB_USER "$DB_USER")" -d "$(db_setting BIBLIOTHEK_DB_NAME "$DB_NAME")" -f "$APP_DIR/db/schema.sql" \
    || die "Schema konnte nicht eingespielt werden.$hint"
}

# Aktualisierung einer vorhandenen Installation (Aufruf durch "sam run-update" bzw. durch das Paket)
update_main() {
  [[ -f "$ENV_FILE" && -x "$APP_BIN" ]] || die "Keine vorhandene Installation – bitte install.sh ohne --update ausführen."
  find_binary
  create_user_and_dirs
  deploy_app
  update_schema
  setup_service
  if (( PACKAGE_MODE )); then
    reenable_nginx_site
    start_service
    if (( SERVICE_UP )); then
      info "S.A.M. $(tr -d '[:space:]' < "$APP_DIR/VERSION" 2>/dev/null || true) ist eingerichtet. Einstellungen und Daten sind unverändert."
    fi
    return
  fi
  log "Dienst neu starten"
  systemctl restart "$SVC_NAME"
}

main() {
  check_system
  if (( PACKAGE_MODE && AUTO_MODE )); then
    # Aufruf durch das Paket: vorhandene Installation (auch eine aus dem ZIP-Paket) nur aktualisieren, sonst neu einrichten
    if existing_installation; then UPDATE_MODE=1; else UPDATE_MODE=0; NO_SETUP_ACCOUNT=1; fi
  fi
  if (( UPDATE_MODE )); then update_main; return; fi
  if (( ! PACKAGE_MODE )); then install_packages; fi
  ensure_locale
  find_binary
  migrate_legacy_layout
  create_user_and_dirs
  deploy_app
  setup_database
  setup_db_paths
  write_config
  setup_nginx
  setup_service
  if (( ! NO_SETUP_ACCOUNT )); then create_setup_account; fi
  run_selftest || true
  start_service
  summary
}
if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then main "$@"; fi
