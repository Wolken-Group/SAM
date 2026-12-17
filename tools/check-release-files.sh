#!/usr/bin/env bash
# Prüft die Dateien eines Releases, bevor der Workflow sie veröffentlicht (release.yml, Job "release"):
#   * genau die drei Pakete der Version – Debian-Paket, ZIP für Linux, ZIP für Windows –, jedes mit <Paket>.sha256
#   * keine weitere Datei im Ordner (es wird alles aus dem Ordner veröffentlicht)
#   * jede Prüfsumme stimmt
#   * das Debian-Paket ist ein ar-Archiv aus genau debian-binary, control.tar.* und data.tar.*, und nach dem letzten
#     Mitglied folgt nichts mehr
# Anlass: Im Release 19.6.0 lagen ein Debian-Paket mit angehängten Resten eines Prüfpakets (Prüfsumme falsch) und ein
# Prüfpaket der nächsten Version, weil der Workflow alle Artefakte des Laufs in denselben Ordner geladen hatte.
# Aufruf: tools/check-release-files.sh ORDNER VERSION
set -euo pipefail

dir="${1:-}"
version="${2:-}"
[[ -d "$dir" && -n "$version" ]] || { echo "Verwendung: tools/check-release-files.sh ORDNER VERSION" >&2; exit 2; }
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || { echo "Ungültige Version: $version" >&2; exit 2; }

fail() {
  # Im Workflow als Fehlermeldung des Laufs, sonst als gewöhnliche Meldung
  if [[ -n "${GITHUB_ACTIONS:-}" ]]; then echo "::error::$*"; else echo "FEHLER: $*" >&2; fi
  exit 1
}

cd "$dir"
shopt -s nullglob

# Die Pakete der Version: von jeder Art genau eines
packages=()
for pattern in "sam_${version}_*.deb" "sam-${version}-linux-*.zip" "sam-${version}-windows-*.zip"; do
  # shellcheck disable=SC2206  # das Muster soll hier zu Dateinamen werden
  found=($pattern)
  (( ${#found[@]} == 1 )) || fail "Erwartet ist genau ein Paket $pattern, gefunden: ${found[*]:-keines}"
  packages+=("${found[0]}")
done

# Nichts außer diesen Paketen und ihren Prüfsummendateien
for f in * .[!.]*; do
  known=0
  for package in "${packages[@]}"; do
    if [[ "$f" == "$package" || "$f" == "$package.sha256" ]]; then known=1; fi
  done
  (( known )) || fail "Unerwartete Datei im Release-Ordner: $f"
done

for package in "${packages[@]}"; do
  [[ -f "$package" && ! -L "$package" ]] || fail "$package ist keine gewöhnliche Datei."
  [[ -f "$package.sha256" ]] || fail "Die Prüfsummendatei $package.sha256 fehlt."
  # Die Datei nennt genau dieses Paket (eine Zeile: Prüfsumme, zwei Leerzeichen, Dateiname)
  [[ "$(wc -l < "$package.sha256")" -eq 1 ]] || fail "$package.sha256 hat nicht genau eine Zeile."
  read -r sum name < "$package.sha256"
  [[ "$sum" =~ ^[0-9a-f]{64}$ && "${name#\*}" == "$package" ]] || fail "$package.sha256 nennt nicht die Prüfsumme von $package."
  actual="$(sha256sum "$package" | cut -d' ' -f1)"
  [[ "$actual" == "$sum" ]] || fail "Prüfsumme von $package stimmt nicht: Datei $actual, $package.sha256 nennt $sum."
  echo "ok: $package ($(stat -c %s "$package") Bytes, sha256 $sum)"
done

# Aufbau des Debian-Pakets, ohne dpkg: ar-Archiv mit genau drei Mitgliedern, und die Datei ist genau so lang wie Kopf und
# Mitglieder zusammen (8 Bytes Kennung, je Mitglied 60 Bytes Kopf und der Inhalt, auf eine gerade Länge aufgefüllt).
deb="${packages[0]}"
if command -v ar >/dev/null; then
  listing="$(LC_ALL=C ar tv "$deb" 2>&1)" || fail "$deb ist kein lesbares ar-Archiv: $listing"
  names="$(awk '{print $NF}' <<<"$listing" | tr '\n' ' ')"
  [[ "$names" =~ ^debian-binary\ control\.tar(\.[a-z0-9]+)?\ data\.tar(\.[a-z0-9]+)?\ $ ]] \
    || fail "$deb: erwartet sind debian-binary, control.tar.*, data.tar.* – gefunden: $names"
  expected=8
  while read -r _ _ size _; do expected=$(( expected + 60 + size + size % 2 )); done <<<"$listing"
  actual="$(stat -c %s "$deb")"
  (( actual == expected )) || fail "$deb ist $actual Bytes lang, das Archiv darin aber $expected: Hinter dem Paket hängen fremde Bytes (oder es ist abgeschnitten)."
  echo "ok: $deb ist ein vollständiges Debian-Archiv ($names)"
else
  echo "Hinweis: ar fehlt auf diesem Rechner – der Aufbau des Debian-Pakets wurde nicht geprüft (die Prüfsumme schon)."
fi

echo "Die Dateien des Releases $version sind vollständig und unverfälscht."
