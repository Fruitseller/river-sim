#!/usr/bin/env bash
# Feste Aufnahmen für den visuellen Hill-Climber (Referenzen:
# docs/references/zielbild/README.md § Aufgehübschte Spielbilder).
#
#   scripts/look/shots.sh <ausgabe-ordner> [game-ordner]
#   LOOK_SATZ=matrix scripts/look/shots.sh <ausgabe-ordner> [game-ordner]
#
# Rendert je Kamera ein PNG (maximiert, ohne UI) und ein JPG mit 2048 px
# Breite für den Bewerter. Seed 1337, Jahr 20.000 wie die Referenzen.
# Der optionale game-Ordner erlaubt A/B gegen eine Kopie des alten Stands
# (cp -R game /tmp/alt/game, mit bin/ und .godot/).
#
# `LOOK_SATZ=matrix` nimmt statt der drei Ansichten die vier Vergleichswelten
# aus scripts/graphics-matrix.sh auf (Seed 42 bei 20.000 und Seed 20 bei
# 100.000 Jahren, je `overview` und `detail`; Issue #341). Sie bleiben beim
# Optimieren außen vor und dienen nur der Abschlussprüfung.
#
# Neben die Bilder schreibt das Skript `bedingungen.txt` (Rechner, Godot,
# Startweg #260, Satz und je Ansicht Treiber, Renderer, Bildgröße, Stufe,
# Faktor, Verfahren aus der Zeile RS_SHOT_BEDINGUNGEN der Engine) und
# `stand.txt` (Commit, Zeit; wird nicht verglichen). judge.sh bricht ab,
# wenn die Bedingungen von A und B nicht gleich sind.
set -euo pipefail
out=${1:?Ausgabe-Ordner fehlt}
root=$(cd "$(dirname "$0")/../.." && pwd)
game=${2:-$root/game}
godot=${GODOT:-$root/.tools/godot-macos/Godot.app/Contents/MacOS/Godot}
satz=${LOOK_SATZ:-standard}
case $out in /*) ;; *) echo "Ausgabe-Ordner bitte absolut: $out" >&2; exit 2 ;; esac
case $game in /*) ;; *) echo "game-Ordner bitte absolut: $game" >&2; exit 2 ;; esac
mkdir -p "$out"
# Schläft der Bildschirm, drosselt macOS das Fenster: eine Aufnahme dauerte
# gemessen 16 min statt 20 s. Also wecken und für die Dauer wach halten.
wach=()
if command -v caffeinate >/dev/null; then caffeinate -u -t 3; wach=(caffeinate -d); fi

# `RS_LOOK_BACKGROUND=1` startet Godot unter macOS über `open -g`, damit das
# Fenster nicht dauerhaft vorn liegt (dazu Godot im Dock einem eigenen
# Desktop zuweisen). Noch kein Standard, gemessen 2026-11-20: Godot holt sich
# beim Start trotzdem kurz den Fokus (6 von 40 Stichproben über drei
# Aufnahmen), und `nah` kommt um wenige Pixel verschoben heraus (PSNR 18
# gegen den Direktstart, dessen Wiederholung 38 erreicht; Ursache offen).
# A und B eines Vergleichs deshalb immer auf DEMSELBEN Weg aufnehmen.
hintergrund=0; app=${godot%/Contents/MacOS/*}
if [[ -n ${RS_LOOK_BACKGROUND:-} && $app == *.app ]] && command -v open >/dev/null; then hintergrund=1; fi

[[ $satz == matrix ]] && hintergrund=0 # graphics-matrix.sh startet immer direkt
rm -f "$out/bedingungen.txt"
bedingung() { # name log
  local z
  z=$(sed -nE 's/^RS_SHOT_BEDINGUNGEN (.*)$/\1/p' "$2" | tail -1)
  [[ -n $z ]] || { echo "Keine Zeile RS_SHOT_BEDINGUNGEN in $2 (game-Ordner vor #341?)" >&2; exit 1; }
  echo "$1=$z" >>"$out/bedingungen.txt.neu"
}
{
  echo "rechner=$(sysctl -n hw.model 2>/dev/null || uname -m) $(sysctl -n machdep.cpu.brand_string 2>/dev/null || true)"
  echo "godot=$("$godot" --version 2>/dev/null | tail -1)"
  echo "startweg=$([[ $hintergrund == 1 ]] && echo hintergrund || echo direkt)"
  echo "satz=$satz"
} >"$out/bedingungen.txt.neu"
{
  echo "commit=$(git -C "$root" rev-parse HEAD) $([[ -n $(git -C "$root" status --porcelain) ]] && echo mit-aenderungen || echo sauber)"
  echo "game=$game"
  echo "zeit=$(date '+%Y-%m-%d %H:%M:%S')"
} >"$out/stand.txt"

if [[ $satz == matrix ]]; then
  # Kameras, Szene und Umgebung kommen aus scripts/graphics-matrix.sh selbst
  # (RS_MATRIX_GAME rendert den angegebenen game-Ordner statt game/).
  for s in "42 20000 20k overview" "42 20000 20k detail" "20 100000 100k overview" "20 100000 100k detail"; do
    read -r seed jahr label kamera <<<"$s"
    name=s$seed-$label-$kamera
    rm -f "$out/$name.png" "$out/$name.jpg"
    "${wach[@]}" env RS_MATRIX_GAME="$game" RS_MATRIX_SEED="$seed" RS_MATRIX_YEAR="$jahr" \
      RS_MATRIX_CAMERA="$kamera" GODOT="$godot" "$root/scripts/graphics-matrix.sh" baseline "$out/.matrix" shot \
      >"$out/$name.log" 2>&1 || true
    mv -f "$out/.matrix/seed${seed}_${label}_${kamera}.png" "$out/$name.png" 2>/dev/null || true
    [[ -s "$out/$name.png" ]] || { echo "FEHLT: $out/$name.png (Log: $out/$name.log)" >&2; exit 1; }
    bedingung "$name" "$out/$name.log"
    sips -Z 2048 -s format jpeg -s formatOptions 90 "$out/$name.png" --out "$out/$name.jpg" >/dev/null
    echo "$name: $out/$name.jpg"
  done
  rm -rf "$out/.matrix"
  mv "$out/bedingungen.txt.neu" "$out/bedingungen.txt"
  exit 0
fi

# name | Referenz | Umgebung der Kamera
shots=(
  "diorama|d-insel-diorama-schoen.jpg|RS_CAMERA=diorama"
  "tal|e-tal-kueste-schoen.jpg|RS_CAMERA=valley"
  "nah|f-nah-flussschleife-schoen.jpg|RS_TARGET=17,10 RS_PITCH=0.55 RS_YAW=0 RS_DIST=16"
)
for s in "${shots[@]}"; do
  IFS='|' read -r name _ cam <<<"$s"
  # Altes Bild weg: sonst speist ein fehlgeschlagener Lauf in einem
  # wiederverwendeten Ordner still die Aufnahme vom letzten Mal ein.
  rm -f "$out/$name.png" "$out/$name.jpg"
  if (( hintergrund )); then
    envs=()
    for kv in RS_SEED=1337 RS_STEP=20000 $cam "RS_SHOT=$out/$name.png"; do envs+=(--env "$kv"); done
    "${wach[@]}" open -g -n -W -a "$app" --stdout "$out/$name.log" --stderr "$out/$name.log" \
      "${envs[@]}" --args --path "$game" --maximized || true
  else
    # shellcheck disable=SC2086
    "${wach[@]}" env RS_SEED=1337 RS_STEP=20000 $cam RS_SHOT="$out/$name.png" \
      "$godot" --path "$game" --maximized >"$out/$name.log" 2>&1 || true
  fi
  [[ -s "$out/$name.png" ]] || { echo "FEHLT: $out/$name.png (Log: $out/$name.log)" >&2; exit 1; }
  bedingung "$name" "$out/$name.log"
  sips -Z 2048 -s format jpeg -s formatOptions 90 "$out/$name.png" --out "$out/$name.jpg" >/dev/null
  echo "$name: $out/$name.jpg"
done
# Erst nach vollständigem Satz: ein abgebrochener Lauf hinterlässt keine
# Bedingungen, judge.sh bricht dann ab.
mv "$out/bedingungen.txt.neu" "$out/bedingungen.txt"
