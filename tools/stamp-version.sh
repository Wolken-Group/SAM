#!/usr/bin/env bash
# Setzt die Versionsnummer in VERSION, Cargo.toml und Cargo.lock (damit "cargo build --locked" weiter passt).
# Nur für den Release-Workflow: Bei automatischen Releases wird die nächste Patch-Version im Arbeitsordner des Laufs
# gesetzt und nicht ins Repository zurückgeschrieben.
# Aufruf: tools/stamp-version.sh x.y.z
set -euo pipefail

v="${1:-}"
[[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Verwendung: tools/stamp-version.sh x.y.z (erhalten: '$v')" >&2; exit 1; }

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

printf '%s\n' "$v" > VERSION
# Cargo.toml: die erste Zeile "version = …" gehört zu [package] (steht ganz oben)
sed -i '0,/^version = ".*"$/s//version = "'"$v"'"/' Cargo.toml
# Cargo.lock: der Eintrag des Pakets "sam" (die Zeile nach name = "sam")
sed -i '/^name = "sam"$/{n;s/^version = ".*"$/version = "'"$v"'"/}' Cargo.lock

# Kontrolle: alle drei Dateien tragen jetzt die neue Nummer
grep -qx "version = \"$v\"" Cargo.toml || { echo "Cargo.toml wurde nicht auf $v gesetzt." >&2; exit 1; }
lock="$(grep -A1 -x 'name = "sam"' Cargo.lock | tail -n 1)"
[[ "$lock" == "version = \"$v\"" ]] || { echo "Cargo.lock wurde nicht auf $v gesetzt." >&2; exit 1; }
echo "Version gesetzt: $v"
