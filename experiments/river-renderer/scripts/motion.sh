#!/usr/bin/env bash
# Abgabe Bewegung: Clip der Abnahmefahrt mit und ohne TAAU, Flimmer-Zahlen auf
# drei Abschnitten (tief über dem Fluss, Schwenk im Aufstieg, Übersicht),
# Standbild-Abstand zur Referenz.
#
#   scripts/motion.sh <export …-nah> <ausgabe-ordner> [rr-Argumente…]    # z. B. --set stress=1
#
# Zeitmessung getrennt: scripts/bench-quiet.sh. Jeder Aufruf geht einzeln durch die
# Schleuse (`gate.sh`: RR_GATE, RR_RESUME); die Clips brauchen je bis zu 0,6 GiB.
set -euo pipefail
[ $# -ge 2 ] || { echo "Aufruf: $0 <export> <ausgabe-ordner> [rr-Argumente…]" >&2; exit 2; }
export_dir=$1 out=$2
shift 2
root=$(cd "$(dirname "$0")/.." && pwd)
rr=${RR:-$root/target/release/rr}
. "$root/scripts/gate.sh"
mkdir -p "$out"
have "$out/fluss-orbits.json" || heavy 0.1 "$rr" path "$export_dir" --path fluss --resolved "$out/fluss-orbits.json"
clip() { # <datei> [rr-Argumente…], erst fertig unter dem endgültigen Namen
    have "$out/$1" && return
    heavy 0.6 "$rr" path "$export_dir" --path fluss --mp4 "$out/teil-$1" "${@:2}"
    mv "$out/teil-$1" "$out/$1"
}
clip fluss.mp4 "$@"
clip fluss-ohne-taau.mp4 "$@" --set taa=0
still() { have "$out/$1" || heavy 0.1 "$rr" shot "$export_dir" --out "$out/$1" "${@:2}"; }
still stand-taau.png "$@"
still stand-einzelbild.png "$@" --set taa=0
still stand-referenz.png "$@" --accumulate 128
[ "${RR_RESUME:-0}" != 0 ] || : >"$out/flimmern.txt"
for taa in 1 0; do
    name=$([ $taa = 1 ] && echo taau || echo ohne)
    for at in 2.0 12.0 18.0; do
        have "$out/flimmern-$name-$at.json" && continue
        heavy 0.1 "$rr" flicker "$export_dir" --path fluss --from "$at" --to "$(awk "BEGIN{print $at + 0.3}")" --reference 32 \
            --json "$out/flimmern-$name-$at.json" --map "$out/flimmern-$name-$at.png" "$@" --set taa=$taa
    done
done | tee -a "$out/flimmern.txt"
