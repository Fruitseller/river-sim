#!/usr/bin/env bash
# Abgabe Bewegung: Clip der Abnahmefahrt mit und ohne TAAU, Flimmer-Zahlen auf
# drei Abschnitten (tief über dem Fluss, Schwenk im Aufstieg, Übersicht),
# Standbild-Abstand zur Referenz.
#
#   scripts/motion.sh <export …-nah> <ausgabe-ordner> [rr-Argumente…]    # z. B. --set stress=1
#
# Die Argumente gehen an `rr path`, `shot` und `flicker`, erlaubt ist also nur, was alle drei lesen (s. `case`).
#
# Zeitmessung getrennt: scripts/bench-quiet.sh. Jeder Aufruf geht einzeln durch die
# Schleuse (`gate.sh`: RR_GATE, RR_RESUME). Clips sind 1728 breit (RR_CLIP_WIDTH),
# Standbilder JPG in voller Größe; RR_PNG=1 behält sie als PNG und legt die
# Flimmer-Karten dazu, sonst bleibt vom Flimmern nur das JSON.
set -euo pipefail
[ $# -ge 2 ] || { echo "Aufruf: $0 <export> <ausgabe-ordner> [rr-Argumente…]" >&2; exit 2; }
export_dir=$1 out=$2
shift 2
# Vorab: `rr flicker` lehnte den Rest erst nach allen Clips und Bildern ab.
for ((k = 1; k <= $#; k += 2)); do
    case ${!k} in
        --set | --mood | --look | --quality | --size | --shaders) ;;
        *) echo "$0: ${!k} geht hier nicht, nur --set, --mood, --look, --quality, --size und --shaders, je mit Wert" >&2; exit 2 ;;
    esac
done
root=$(cd "$(dirname "$0")/.." && pwd)
rr=${RR:-$root/target/release/rr}
. "$root/scripts/gate.sh"
export RR_PARALLEL=${RR_PARALLEL:-1}
make_work
mkdir -p "$out"
clip() { # <datei> [rr-Argumente…]
    have "$out/$1" && return
    heavy 0.3 "$rr" path "$export_dir" --path fluss --mp4 "$work/$1" --mp4-width "${RR_CLIP_WIDTH:-1728}" "${@:2}"
    mv "$work/$1" "$out/$1"
}
clip fluss.mp4 "$@"
clip fluss-ohne-taau.mp4 "$@" --set taa=0
still() { # <bild> [rr-Argumente…]
    if have "$out/$1.jpg" || have "$out/$1.png"; then return; fi
    heavy 0.1 "$rr" shot "$export_dir" --out "$work/$1.png" "${@:2}"
    if [ "${RR_PNG:-0}" != 0 ]; then mv "$work/$1.png" "$out/$1.png"; else to_jpg "$work/$1.png" "$out/$1.jpg"; fi
}
still stand-taau "$@"
still stand-einzelbild "$@" --set taa=0
still stand-referenz "$@" --accumulate 128
[ "${RR_RESUME:-0}" != 0 ] || : >"$out/flimmern.txt"
for taa in 1 0; do
    name=$([ $taa = 1 ] && echo taau || echo ohne)
    for at in 2.0 12.0 18.0; do
        have "$out/flimmern-$name-$at.json" && continue
        map=()
        [ "${RR_PNG:-0}" = 0 ] || map=(--map "$out/flimmern-$name-$at.png")
        heavy 0.1 "$rr" flicker "$export_dir" --path fluss --from "$at" --to "$(awk "BEGIN{print $at + 0.3}")" --reference 32 \
            --json "$out/flimmern-$name-$at.json" ${map[@]+"${map[@]}"} "$@" --set taa=$taa
    done
done | tee -a "$out/flimmern.txt"
