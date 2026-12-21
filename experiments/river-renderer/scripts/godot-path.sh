#!/usr/bin/env bash
# Kamerafahrt in Godot auf dem eingefrorenen Referenzstand (Seed und Jahr des
# Exports), Gegenstück zu `rr path` bzw. `rr bench` (game/scripts/CameraPath.gd).
#
#   scripts/godot-path.sh video  <export> <orbits.json> <clip.mp4> [png-ordner "2-2.3,12-12.3"]
#   scripts/godot-path.sh timing <export> <orbits.json> <ergebnis.json>
#
# Die Orbit-Tabelle schreibt `rr path <export> --path fluss|kamera --resolved …`.
# GODOT: Binärdatei. RR: rr-Binärdatei. GAME: game-Ordner (Vorgabe: dieser Checkout,
# mit gebauter Extension in bin/ und importiertem .godot/).
# RS_PATH_SECONDS: Dauer einer Standmessung.
#
# Aufruf durch die Schleuse schwer.sh; ohne sie nimmt `rr locked` die gemeinsame
# Sperre /tmp/rr-schwer.lock (crates/viewer/src/lock.rs). Darunter, falls
# vorhanden, die Aufnahme-Sperre des Godot-Teams (GODOT_LOCK, ein Wrapper-Skript).
set -euo pipefail
[ $# -ge 4 ] || { sed -n '2,17p' "$0" >&2; exit 2; }
mode=$1 export_dir=$2 table=$3 result=$4
root=$(cd "$(dirname "$0")/.." && pwd)
repo=$(cd "$root/../.." && pwd)
game=${GAME:-$repo/game}
godot=${GODOT:?GODOT=<Godot-Binärdatei> setzen}
rr=${RR:-$root/target/release/rr}
team=${GODOT_LOCK:-}
abs() { case $1 in /*) echo "$1" ;; *) echo "$PWD/$1" ;; esac; }
table=$(abs "$table") result=$(abs "$result")
[ -f "$table" ] || { echo "Tabelle fehlt: $table" >&2; exit 2; }
"$repo/scripts/build-stamp.sh" --check >/dev/null || { echo "Extension veraltet: scripts/build.sh release" >&2; exit 1; }
read -r seed year < <(python3 -c 'import json,sys; w=json.load(open(sys.argv[1]))["world"]; print(w["seed"], int(w["year"]))' "$export_dir/manifest.json")
mkdir -p "$(dirname "$result")"
rm -f "$result"
log=${result%.*}.log
settings=(RS_SEED="$seed" RS_STEP="$year" RS_PATH="$table")
case $mode in
video)
    settings+=(RS_PATH_VIDEO="$result" RS_FFMPEG="$(command -v ffmpeg)")
    [ $# -ge 5 ] && settings+=(RS_PATH_OUT="$(abs "$5")" RS_PATH_KEEP="${6:-}")
    # Fester Zeitschritt: Wasser und Wolken laufen wie bei 60 Bildern je Sekunde.
    flags=(--fixed-fps 60 --disable-vsync)
    ;;
timing)
    settings+=(RS_PATH_TIMING="$result" RS_PATH_SECONDS="${RS_PATH_SECONDS:-10}")
    flags=(--disable-vsync)
    [ "${VSYNC:-0}" = 1 ] && flags=()
    ;;
*) echo "video oder timing, nicht $mode" >&2; exit 2 ;;
esac
wake=()
if command -v caffeinate >/dev/null; then caffeinate -u -t 3; wake=(caffeinate -d); fi
gate=()
if [ -n "$team" ] && [ -x "$team" ]; then gate=("$team"); fi
# Leere Felder: bash 3.2 bricht bei "${x[@]}" unter set -u ab.
"$rr" locked ${gate[@]+"${gate[@]}"} ${wake[@]+"${wake[@]}"} env "${settings[@]}" \
    "$godot" --path "$game" --maximized ${flags[@]+"${flags[@]}"} >"$log" 2>&1 || true
grep -q '^RS_PATH_OK' "$log" && [ -s "$result" ] || { echo "FEHLT: $result (Log: $log)" >&2; tail -5 "$log" >&2; exit 1; }
grep '^RS_PATH_BEDINGUNGEN' "$log" || true
echo "$result"
