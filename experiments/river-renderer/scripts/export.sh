#!/usr/bin/env bash
# Szenen-Export für den Rust-Renderer (Issue #344, Format:
# experiments/river-renderer/docs/EXPORT_FORMAT.md).
#
#   experiments/river-renderer/scripts/export.sh <seed>-<ansicht> [...]
#   experiments/river-renderer/scripts/export.sh 1337-nah 1337-tal 1337-diorama
#   RR_EXPORT_ROOT=/pfad/exports experiments/river-renderer/scripts/export.sh 2718-tal
#
# Ansichten (wie scripts/look/shots.sh):
#   nah      Seed 1337: RS_TARGET=17,10 RS_PITCH=0.55 RS_YAW=0 RS_DIST=16
#            (die Flussschleife der Referenzbilder); andere Seeds: RS_CAMERA=close
#   tal      RS_CAMERA=valley
#   diorama  RS_CAMERA=diorama
# Jahr: RS_STEP=20000 (überschreibbar mit RR_STEP). Weitere RS_*-Schalter aus
# der Umgebung des Aufrufers reisen mit und stehen im Manifest (source.env).
#
# Ausgabe: $RR_EXPORT_ROOT/<name>/ (Standard: experiments/river-renderer/exports
# dieses Checkouts, gitignoriert). Ein vorhandener Ordner gleichen Namens wird
# ersetzt. Godot läuft maximiert mit RS_SHOT und RS_EXPORT (game/scripts/
# SceneExport.gd); danach prüft check_export.py den Ordner.
#
# Voraussetzungen: game/bin/ passt zum Quellstand (scripts/build-stamp.sh
# --check), game/.godot/ ist importiert ("$GODOT" --headless --path game --import),
# Bildschirm wach (das Skript weckt ihn mit caffeinate).
set -euo pipefail
(( $# >= 1 )) || { sed -n '2,24p' "$0" >&2; exit 2; }
root=$(cd "$(dirname "$0")/../../.." && pwd)
here=$(cd "$(dirname "$0")" && pwd)
godot=${GODOT:-$root/.tools/godot-macos/Godot.app/Contents/MacOS/Godot}
out_root=${RR_EXPORT_ROOT:-$root/experiments/river-renderer/exports}
step=${RR_STEP:-20000}
case $out_root in /*) ;; *) echo "RR_EXPORT_ROOT bitte absolut: $out_root" >&2; exit 2 ;; esac
"$root/scripts/build-stamp.sh" --check
[[ -f $root/game/.godot/extension_list.cfg ]] \
  || { echo "game/.godot fehlt: \"\$GODOT\" --headless --path game --import" >&2; exit 1; }
mkdir -p "$out_root"
wach=()
if command -v caffeinate >/dev/null; then caffeinate -u -t 3; wach=(caffeinate -d); fi

for name in "$@"; do
  seed=${name%%-*}; view=${name#*-}
  [[ $seed =~ ^[0-9]+$ && $view != "$name" ]] || { echo "Name <seed>-<ansicht> erwartet: $name" >&2; exit 2; }
  case $view in
    nah) if [[ $seed == 1337 ]]; then cam="RS_TARGET=17,10 RS_PITCH=0.55 RS_YAW=0 RS_DIST=16"
         else cam="RS_CAMERA=close"; fi ;;
    tal) cam="RS_CAMERA=valley" ;;
    diorama) cam="RS_CAMERA=diorama" ;;
    *) echo "Ansicht unbekannt: $view (nah|tal|diorama)" >&2; exit 2 ;;
  esac
  dir=$out_root/$name
  rm -rf "$dir"; mkdir -p "$dir"
  # shellcheck disable=SC2086
  "${wach[@]}" env RS_SEED="$seed" RS_STEP="$step" $cam RS_SHOT="$dir/godot.png" RS_EXPORT="$dir" \
    "$godot" --path "$root/game" --maximized >"$dir/godot.log" 2>&1 || true
  [[ -s $dir/manifest.json && -s $dir/godot.png ]] \
    || { echo "FEHLT: $dir/manifest.json oder godot.png (Log: $dir/godot.log)" >&2; exit 1; }
  if grep -E "SCRIPT ERROR|RS_EXPORT:" "$dir/godot.log" >&2; then
    echo "Fehler im Export-Lauf (Log: $dir/godot.log)" >&2; exit 1
  fi
  python3 -I "$here/check_export.py" "$dir"
done
