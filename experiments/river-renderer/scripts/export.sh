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
# dieses Checkouts, gitignoriert). Godot läuft maximiert mit RS_SHOT und RS_EXPORT
# (game/scripts/SceneExport.gd) und schreibt in einen Nachbarordner `.neu-<name>.*`
# (der steht deshalb auch in source.env). Erst wenn check_export.py ihn annimmt,
# ersetzt er einen vorhandenen Export gleichen Namens; bei jedem Fehler bleibt der
# alte stehen, das Protokoll liegt dann in .fehler-<name>.log.
#
# Jeder Godot-Lauf geht einzeln durch die Schleuse (gate.sh: RR_GATE). Ende 75 =
# „jetzt nicht“, die offenen Namen stehen in der Meldung.
#
# Voraussetzungen: game/bin/ passt zum Quellstand (scripts/build-stamp.sh
# --check), game/.godot/ ist importiert ("$GODOT" --headless --path game --import),
# Bildschirm wach (das Skript weckt ihn mit caffeinate).
set -euo pipefail
(( $# >= 1 )) || { sed -n '2,30p' "$0" >&2; exit 2; }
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
# shellcheck source=gate.sh
. "$here/gate.sh"

# Läuft in der Schleuse; nur Godots Ausgabe geht ins Protokoll ($1).
# shellcheck disable=SC2016
block='log=$1; shift
if command -v caffeinate >/dev/null; then caffeinate -u -t 3; set -- caffeinate -d "$@"; fi
exec "$@" >"$log" 2>&1'

neu='' alt='' dir=''
aufraeumen() {
  # Abbruch mitten im Tausch: der alte Export kommt zurück.
  if [[ -n $alt && -e $alt && ! -e $dir ]]; then mv "$alt" "$dir"; fi
  if [[ -n $neu && -d $neu ]]; then rm -rf "$neu"; fi
}
trap aufraeumen EXIT
trap 'exit 143' TERM INT
fehler() { # <meldung>
  local log=$out_root/.fehler-$name.log
  if [[ -f $neu/godot.log ]]; then mv "$neu/godot.log" "$log"; fi
  echo "$name: $1; vorhandener Export unverändert (Log: $log)" >&2
  exit 1
}

while (( $# )); do
  name=$1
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
  neu=$(mktemp -d "$out_root/.neu-$name.XXXXXX"); chmod 755 "$neu"
  rc=0
  # shellcheck disable=SC2086
  heavy 0.4 bash -c "$block" godot-block "$neu/godot.log" \
    env RS_SEED="$seed" RS_STEP="$step" $cam RS_SHOT="$neu/godot.png" RS_EXPORT="$neu" \
    "$godot" --path "$root/game" --maximized || rc=$?
  if (( rc == 75 )); then echo "Schleuse zu, nichts verändert. Offen: $*" >&2; exit 75; fi
  if (( rc == 124 )); then fehler "Zeitgrenze der Schleuse erreicht"; fi
  # Andere Endwerte zählen nicht: Godot stürzt gelegentlich erst beim Beenden ab.
  [[ -s $neu/manifest.json && -s $neu/godot.png ]] || fehler "manifest.json oder godot.png fehlt (Godot-Ende $rc)"
  if grep -E "SCRIPT ERROR|RS_EXPORT:" "$neu/godot.log" >&2; then fehler "Fehler im Export-Lauf"; fi
  python3 -I "$here/check_export.py" "$neu" || fehler "check_export.py lehnt ab"

  alt=$out_root/.alt-$name.$$
  if [[ -e $dir ]]; then mv "$dir" "$alt"; fi
  mv "$neu" "$dir"
  rm -rf "$alt" "$out_root/.fehler-$name.log"
  neu='' alt=''
  echo "$dir"
  shift
done
