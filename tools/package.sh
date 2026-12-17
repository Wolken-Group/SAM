#!/usr/bin/env bash
# Baut aus einem fertigen Programm das ZIP-Paket mit install.sh:
#   dist/sam-<Version>-linux-<Architektur>.zip und .zip.sha256
# Es dient der Update-Funktion der Installationen bis 19.5 (ihr Updater kennt nur dieses Paket) und von Linux ohne dpkg
# sowie der Installation von Hand. Unter Debian/Ubuntu ist ab 19.6 das Debian-Paket der übliche Weg (tools/package-deb.sh).
# Aufruf: tools/package.sh [Programmdatei (target/release/sam)] [Zielordner (dist)]
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin="${1:-$root/target/release/sam}"
out="${2:-$root/dist}"
[[ -x "$bin" ]] || { echo "Programm fehlt: $bin (zuerst: cargo build --release --locked)" >&2; exit 1; }

version="$(tr -d '[:space:]' < "$root/VERSION")"
name="sam-$version-linux-$(uname -m).zip"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

mkdir -p "$stage/bin" "$out"
out="$(cd "$out" && pwd)"
install -m 0755 "$bin" "$stage/bin/sam"
cp -r "$root/www" "$root/db" "$root/config" "$stage/"
install -m 0755 "$root/install.sh" "$root/uninstall.sh" "$stage/"
cp "$root/VERSION" "$root/CHANGELOG.md" "$root/README.md" "$stage/"
if git -C "$root" rev-parse HEAD >/dev/null 2>&1; then git -C "$root" rev-parse HEAD > "$stage/COMMIT"; fi

rm -f "$out/$name"
(cd "$stage" && zip -qr -X "$out/$name" .)
(cd "$out" && sha256sum "$name" > "$name.sha256")
echo "$out/$name"
