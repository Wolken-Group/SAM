#!/usr/bin/env bash
# Baut aus einem fertigen Programm das Debian-Paket für Installation und Updates unter Debian/Ubuntu:
#   dist/sam_<Version>_<Architektur>.deb und .deb.sha256
# Aufruf: tools/package-deb.sh [Programmdatei (target/release/sam)] [Zielordner (dist)]
#
# Das Paket legt alles dorthin, wo install.sh es bisher hinlegt (/opt/sam), damit eine vorhandene Installation aus dem
# ZIP-Paket unverändert übernommen wird. Zusätzlich: die systemd-Einheiten unter /usr/lib/systemd/system und die Befehle
# /usr/sbin/sam-admin und /usr/sbin/sam-setup. Eingerichtet wird mit /opt/sam/install.sh --package (packaging/deb/postinst).
#
# Gebraucht werden nur tar, gzip und ar (binutils) – kein dpkg: Das Paket lässt sich auf jedem Linux bauen (Runner ohne
# Debian). Sind dpkg-deb bzw. dpkg-shlibdeps vorhanden, prüft das Skript das Paket damit und übernimmt die genauen
# Abhängigkeiten zu den Systembibliotheken; sonst ergibt sich die nötige glibc-Version aus dem Programm selbst (objdump).
#
# Umgebung (alles optional):
#   SAM_DEB_MAINTAINER   Feld "Maintainer" im Paket, Form "Name <Adresse>" (Standard: die GitHub-Organisation des Projekts)
#   SAM_DEB_ARCH         Architektur des Pakets (Standard: aus uname -m)
#   SAM_DEB_VERSION      Versionsnummer abweichend von der Datei VERSION – nur für Tests des Paketwechsels
#                        (tools/test-deb.sh): dasselbe Programm meldet sich dann mit dieser Nummer
#   SOURCE_DATE_EPOCH    Zeitstempel der Dateien im Paket (Standard: Zeit des Commits, sonst jetzt)
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin="${1:-$root/target/release/sam}"
out="${2:-$root/dist}"
[[ -x "$bin" ]] || { echo "Programm fehlt: $bin (zuerst: cargo build --release --locked)" >&2; exit 1; }
for tool in tar gzip ar sha256sum md5sum; do
  command -v "$tool" >/dev/null || { echo "$tool fehlt (für das Debian-Paket nötig)." >&2; exit 1; }
done

version="${SAM_DEB_VERSION:-$(tr -d '[:space:]' < "$root/VERSION")}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || { echo "VERSION ist keine Versionsnummer: '$version'" >&2; exit 1; }
# Vorabversionen mit Tilde: 19.6.0~rc.1 wird vor 19.6.0 einsortiert (der Dateiname behält die Nummer aus VERSION)
debversion="${version//-/\~}"
if [[ -n "${SAM_DEB_ARCH:-}" ]]; then
  arch="$SAM_DEB_ARCH"
else
  case "$(uname -m)" in
    x86_64)  arch=amd64 ;;
    aarch64) arch=arm64 ;;
    armv7l)  arch=armhf ;;
    i?86)    arch=i386 ;;
    *) echo "Unbekannte Architektur $(uname -m) – bitte SAM_DEB_ARCH setzen." >&2; exit 1 ;;
  esac
fi
name="sam_${version}_${arch}.deb"
maintainer="${SAM_DEB_MAINTAINER:-Wolken-Group <Wolken-Group@users.noreply.github.com>}"
if [[ -z "${SOURCE_DATE_EPOCH:-}" ]]; then
  SOURCE_DATE_EPOCH="$(git -C "$root" log -1 --format=%ct 2>/dev/null || date +%s)"
fi

stage="$(mktemp -d)"
trap 'rm -rf "${stage:?}"' EXIT
data="$stage/data"
control="$stage/control"
app="$data/opt/sam"
mkdir -p "$app/bin" "$data/usr/lib/systemd/system" "$data/usr/sbin" "$data/usr/share/doc/sam" "$control" "$out"
out="$(cd "$out" && pwd)"

# --- Inhalt: Programmordner wie bei install.sh
install -m 0755 "$bin" "$app/bin/sam"
cp -r "$root/www" "$root/db" "$root/config" "$app/"
install -m 0755 "$root/install.sh" "$root/uninstall.sh" "$app/"
install -m 0644 "$root/VERSION" "$root/CHANGELOG.md" "$root/README.md" "$app/"
printf '%s\n' "$version" > "$app/VERSION"
if git -C "$root" rev-parse HEAD >/dev/null 2>&1; then git -C "$root" rev-parse HEAD > "$app/COMMIT"; fi

# --- Einheiten und Befehle
install -m 0644 "$root/config/sam.service" "$root/config/sam-update.service" "$root/config/sam-update.path" "$data/usr/lib/systemd/system/"
install -m 0755 "$root/config/sam-admin" "$data/usr/sbin/sam-admin"
install -m 0755 "$root/packaging/deb/sam-setup" "$data/usr/sbin/sam-setup"
cat > "$data/usr/share/doc/sam/README.Debian" <<EOF
S.A.M. $version – Bibliothek des Schulträgers

Programm, Oberfläche und Dokumentation: /opt/sam (README.md, CHANGELOG.md)
Einrichtung ändern (Servername, TLS-Zertifikat):  sudo sam-setup --host NAME [--cert DATEI --key DATEI]
Verwaltungsbefehle:                               sudo sam-admin --self-test | --renew-setup-account | --rescue-mode …
Dienst:                                           systemctl status sam    Protokoll: journalctl -u sam -e
Updates:                                          in der Oberfläche (Schulträger -> Updates) oder: sudo apt install ./sam_<Version>_$arch.deb
Entfernen:                                        sudo apt remove sam (Daten bleiben) | alles löschen: sudo bash /opt/sam/uninstall.sh --purge
EOF

# Rechte vereinheitlichen: Ordner 0755, Dateien 0644, ausführbar bleiben nur Programm, Skripte und Befehle
find "$data" -type d -exec chmod 0755 {} +
find "$data" -type f -exec chmod 0644 {} +
chmod 0755 "$app/bin/sam" "$app/install.sh" "$app/uninstall.sh" "$data/usr/sbin/sam-admin" "$data/usr/sbin/sam-setup"

# --- Abhängigkeiten
# Systembibliotheken: genau mit dpkg-shlibdeps, sonst die höchste glibc-Version, die das Programm verlangt
shlibs=""
if command -v dpkg-shlibdeps >/dev/null; then
  mkdir -p "$stage/shlibs/debian"
  printf 'Source: sam\n\nPackage: sam\nArchitecture: any\n' > "$stage/shlibs/debian/control"
  shlibs="$(cd "$stage/shlibs" && dpkg-shlibdeps -O "$app/bin/sam" 2>/dev/null | sed -n 's/^shlibs:Depends=//p' || true)"
fi
if [[ -z "$shlibs" ]]; then
  glibc=""
  if command -v objdump >/dev/null; then
    glibc="$({ objdump -T "$app/bin/sam" 2>/dev/null || true; } | { grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' || true; } | sed 's/GLIBC_//' | sort -V | tail -n 1)"
  fi
  if [[ -n "$glibc" ]]; then shlibs="libc6 (>= $glibc), libgcc-s1"; else shlibs="libc6, libgcc-s1"; fi
fi
# Wie install.sh: PostgreSQL (Server samt pg_dump/pg_restore/psql; wer die Datenbank auf einem anderen Rechner betreibt, dem
# genügen die Clientprogramme), openssl (Zertifikat, Kennwörter), curl, python3 (Umgebungsdatei), locales (de_DE.UTF-8),
# cron (tägliche Sicherung), systemd. nginx ist empfohlen, nicht verlangt (eigener Reverse-Proxy).
depends="$shlibs, postgresql | postgresql-client, openssl, curl, ca-certificates, locales, python3, cron | cron-daemon, systemd, passwd"

installed_kb="$(du -sk "$data" | cut -f1)"
cat > "$control/control" <<EOF
Package: sam
Version: $debversion
Architecture: $arch
Maintainer: $maintainer
Installed-Size: $installed_kb
Depends: $depends
Recommends: nginx
Section: misc
Priority: optional
Homepage: https://github.com/Wolken-Group/SAM
Description: S.A.M. – Bibliothek des Schulträgers
 Webanwendung für die Schulbibliotheken eines Schulträgers: Bestand, Ausleihe,
 Reservierung, Katalogdaten und Benutzer aus dem Active Directory.
 .
 Das Paket richtet PostgreSQL-Datenbank, Dienst (sam.service), nginx-Site und
 den Update-Dienst ein. Servername und Zertifikat: sudo sam-setup --host NAME.
EOF
install -m 0755 "$root/packaging/deb/postinst" "$root/packaging/deb/prerm" "$root/packaging/deb/postrm" "$control/"
(cd "$data" && find . -type f ! -path './DEBIAN/*' -print0 | LC_ALL=C sort -z | xargs -0 md5sum | sed 's|  \./|  |') > "$control/md5sums"
chmod 0644 "$control/control" "$control/md5sums"

# --- Archiv: debian-binary, control.tar.gz, data.tar.gz (in dieser Reihenfolge)
tar_opts=(--owner=0 --group=0 --numeric-owner --sort=name --mtime="@$SOURCE_DATE_EPOCH" --format=gnu)
(cd "$control" && tar "${tar_opts[@]}" -cf - . | gzip -9n > "$stage/control.tar.gz")
(cd "$data" && tar "${tar_opts[@]}" -cf - . | gzip -9n > "$stage/data.tar.gz")
printf '2.0\n' > "$stage/debian-binary"
rm -f "$out/$name"
(cd "$stage" && ar rcD "$out/$name" debian-binary control.tar.gz data.tar.gz)

# --- Prüfen, wenn dpkg-deb vorhanden ist
if command -v dpkg-deb >/dev/null; then
  dpkg-deb --info "$out/$name" >/dev/null
  dpkg-deb --contents "$out/$name" >/dev/null
  got="$(dpkg-deb --field "$out/$name" Package Version Architecture | tr '\n' ' ')"
  [[ "$got" == "Package: sam Version: $debversion Architecture: $arch " ]] || { echo "Das Paket meldet unerwartete Angaben: $got" >&2; exit 1; }
fi

(cd "$out" && sha256sum "$name" > "$name.sha256")
echo "$out/$name"
