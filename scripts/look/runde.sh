#!/usr/bin/env bash
# Eine Runde des visuellen Hill-Climbers (Issue #341): Stände sichern,
# Bewerter eichen, blind vergleichen, je Ansicht auswerten, Abschluss.
# Ablauf und Regel: docs/look-hillclimb.md. Alle Pfade ABSOLUT.
#
#   scripts/look/runde.sh stand <stand>
#       Sichert game/ dieses Checkouts samt bin/ und .godot/ nach
#       <stand>/game, den Quelltext-Stand nach <stand>/commit und
#       <stand>/stand.patch (git diff gegen HEAD) und nimmt die drei
#       Ansichten nach <stand>/shots auf (scripts/look/shots.sh). Vorher
#       `scripts/build.sh release`, sonst steckt die alte Library im Stand.
#   scripts/look/runde.sh eichen <stand>
#       Prüft den Bewerter am Stand: dieselben Bilder zweimal aufgenommen
#       dürfen in keiner Ansicht einen Sieger haben; das Original muss gegen
#       eine weichgezeichnete und entsättigte Kopie in jeder Ansicht gewinnen.
#   scripts/look/runde.sh vergleich <A-stand> <B-stand> <hauptansicht>
#       A = bisheriger Sieger, B = Versuch. Blindvergleich der drei
#       Vollbilder (scripts/look/judge.sh, 10 Urteile je Ansicht, fünf je
#       Reihenfolge) nach der Regel je Ansicht. Urteile unter
#       <B-stand>/urteile-<name von A>/; derselbe Aufruf noch einmal holt nur
#       fehlende Urteile nach. Mit LOOK_AUSSCHNITT (s. judge.sh) kommt ein
#       Diagnose-Ausschnitt dazu.
#   scripts/look/runde.sh abschluss <start-stand> <bester-stand>
#       Bester Stand gegen den Start: drei Vollbilder, dann die vier
#       Vergleichswelten aus scripts/graphics-matrix.sh (<stand>/matrix,
#       fehlende werden aufgenommen); je Satz muss irgendeine Ansicht
#       gewinnen und keine verlieren.
#   scripts/look/runde.sh bildzeit <A-stand> <B-stand>
#       Zeitraffer-Bildzeiten beider Stände abwechselnd
#       (scripts/timelapse-timing.sh, maximiert, wartet auf fremde Godots).
#
# Jeder Vergleich bricht ab, wenn die Aufnahmebedingungen von A und B nicht
# gleich sind (bedingungen.txt, s. shots.sh). `vergleich` endet wie
# judge.sh: 0 B behalten, 1 verwerfen, 2 unvollständig, 3
# Bedingungen/Aufruf. `eichen` und `abschluss` enden mit 0 (bestanden bzw.
# Gesamtsieg) oder 1; ihre letzten Zeilen nennen den Grund.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
export GODOT=${GODOT:-$root/.tools/godot-macos/Godot.app/Contents/MacOS/Godot}
befehl=${1:-}; shift || true

absolut() { for p in "$@"; do case $p in /*) ;; *) echo "Pfad bitte absolut: $p" >&2; exit 3 ;; esac; done; }

stand() {
  local s=${1:?Stand-Ordner fehlt}; absolut "$s"
  [[ ! -e $s/game ]] || { echo "$s/game gibt es schon; anderen Ordner wählen" >&2; exit 3; }
  "$root/scripts/build-stamp.sh" --check
  mkdir -p "$s"
  cp -R "$root/game" "$s/game"
  git -C "$root" rev-parse HEAD >"$s/commit"
  git -C "$root" diff HEAD >"$s/stand.patch"
  "$here/shots.sh" "$s/shots" "$s/game"
}

weich() { # quelle ziel: weichgezeichnete, entsättigte Kopie eines Aufnahme-Satzes
  mkdir -p "$2"
  cp "$1/bedingungen.txt" "$1/stand.txt" "$2/"
  python3 - "$1" "$2" <<'PY'
import os, sys
from PIL import Image, ImageEnhance, ImageFilter
src, dst = sys.argv[1:]
for name in ("diorama", "tal", "nah"):
    im = Image.open(os.path.join(src, name + ".jpg")).convert("RGB")
    im = im.filter(ImageFilter.GaussianBlur(4))
    im = ImageEnhance.Color(im).enhance(0.45)
    im.save(os.path.join(dst, name + ".jpg"), quality=90)
PY
}

# Ein Eichvergleich: 0 bestanden, 1 Fehler (auch: judge.sh ohne Auswertung,
# etwa Exit 3), 2 unvollständig. Die alte Auswertung wird vorher entfernt,
# damit ein Abbruch nicht das Ergebnis eines früheren Laufs liest.
eichlauf() { # urteile-ordner verbotenes-muster A B
  local code=0
  rm -f "$1/auswertung.txt"
  LOOK_HAUPT=irgendeine LOOK_URTEILE=$1 "$here/judge.sh" "$3" "$4" 10 >&2 || code=$?
  if ((code == 2)); then echo 2
  elif ((code == 3)) || ! grep -q '^ANSICHT ' "$1/auswertung.txt" 2>/dev/null; then echo 1
  elif grep -qE "^ANSICHT .* -> $2\$" "$1/auswertung.txt"; then echo 1
  else echo 0; fi
}

eichen() {
  local s=${1:?Stand-Ordner fehlt}; absolut "$s"
  [[ -s $s/shots-wiederholt/bedingungen.txt ]] || "$here/shots.sh" "$s/shots-wiederholt" "$s/game"
  [[ -s $s/shots-weich/bedingungen.txt ]] || weich "$s/shots" "$s/shots-weich"
  local rausch trenn
  echo "== Eichung 1: derselbe Stand zweimal aufgenommen (kein Sieger erlaubt)"
  rausch=$(eichlauf "$s/eichung-rauschen" '(A|B)' "$s/shots" "$s/shots-wiederholt")
  echo "== Eichung 2: Original (B) gegen weichgezeichnet und entsättigt (A)"
  trenn=$(eichlauf "$s/eichung-weich" '(A|UNENTSCHIEDEN)' "$s/shots-weich" "$s/shots")
  echo "EICHUNG RAUSCHEN $( ((rausch == 0)) && echo OK || { ((rausch == 2)) && echo UNVOLLSTAENDIG || echo FEHLER; })"
  echo "EICHUNG TRENNSCHAERFE $( ((trenn == 0)) && echo OK || { ((trenn == 2)) && echo UNVOLLSTAENDIG || echo FEHLER; })"
  ((rausch == 0 && trenn == 0))
}

vergleich() {
  local a=${1:?A-Stand fehlt} b=${2:?B-Stand fehlt} haupt=${3:?Hauptansicht fehlt}
  absolut "$a" "$b"
  LOOK_HAUPT=$haupt LOOK_URTEILE=$b/urteile-$(basename "$a") "$here/judge.sh" "$a/shots" "$b/shots" 10
}

abschluss() {
  local a=${1:?Start-Stand fehlt} b=${2:?bester Stand fehlt} code=0
  absolut "$a" "$b"
  for s in "$a" "$b"; do
    [[ -s $s/matrix/bedingungen.txt ]] || LOOK_SATZ=matrix "$here/shots.sh" "$s/matrix" "$s/game"
  done
  echo "== Abschluss: drei Vollbilder"
  LOOK_HAUPT=irgendeine LOOK_URTEILE=$b/abschluss-$(basename "$a") "$here/judge.sh" "$a/shots" "$b/shots" 10 || code=$?
  echo "== Abschluss: Vergleichswelten (nicht optimiert)"
  local m=0
  LOOK_HAUPT=irgendeine LOOK_URTEILE=$b/abschluss-matrix-$(basename "$a") "$here/judge.sh" "$a/matrix" "$b/matrix" 10 || m=$?
  ((code == 0 && m == 0)) && echo "ABSCHLUSS GESAMTSIEG" || echo "ABSCHLUSS KEIN_GESAMTSIEG (Vollbilder $code, Vergleichswelten $m)"
  ((code == 0 && m == 0))
}

bildzeit() {
  local a=${1:?A-Stand fehlt} b=${2:?B-Stand fehlt}
  absolut "$a" "$b"
  # Absolute Bildzeiten nur am wachen, entsperrten Rechner am Netz: am
  # 2026-12-20 liefen beide Stände unbeaufsichtigt (Bildschirm gesperrt, Akku
  # 3 %) mit 44–50 statt 11 ms, auch mit caffeinate. Der Vergleich A/B blieb
  # dabei gleichauf, die Schranke p95 ≤ 33,3 ms ist dann nicht prüfbar (#341).
  # Bildschirm wecken und wach halten wie shots.sh.
  local -a wach=()
  if command -v caffeinate >/dev/null; then caffeinate -u -t 3; wach=(caffeinate -d); fi
  "${wach[@]}" env RS_TIMING_EXCLUSIVE=1 RS_TIMING_RUNS="${RS_TIMING_RUNS:-6}" \
    RS_TIMING_OUT="${RS_TIMING_OUT:-$b/bildzeit}" "$root/scripts/timelapse-timing.sh" "$a/game" "$b/game"
}

case $befehl in
  stand|eichen|vergleich|abschluss|bildzeit) "$befehl" "$@" ;;
  *) sed -n '2,35p' "$0" >&2; exit 3 ;;
esac
