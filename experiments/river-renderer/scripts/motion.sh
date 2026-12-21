#!/usr/bin/env bash
# Abgabe Bewegung: Clip der Abnahmefahrt mit und ohne TAAU, Flimmer-Zahlen auf
# drei Abschnitten (tief über dem Fluss, Schwenk im Aufstieg, Übersicht),
# Standbild-Abstand zur Referenz.
#
#   scripts/motion.sh <export …-nah> <ausgabe-ordner> [rr-Argumente…]    # z. B. --set stress=1
#
# Zeitmessung getrennt: scripts/bench-quiet.sh.
set -euo pipefail
[ $# -ge 2 ] || { echo "Aufruf: $0 <export> <ausgabe-ordner> [rr-Argumente…]" >&2; exit 2; }
export_dir=$1 out=$2
shift 2
root=$(cd "$(dirname "$0")/.." && pwd)
rr=${RR:-$root/target/release/rr}
mkdir -p "$out"
"$rr" path "$export_dir" --path fluss --resolved "$out/fluss-orbits.json"
"$rr" path "$export_dir" --path fluss --mp4 "$out/fluss.mp4" "$@"
"$rr" path "$export_dir" --path fluss --mp4 "$out/fluss-ohne-taau.mp4" "$@" --set taa=0
"$rr" shot "$export_dir" --out "$out/stand-taau.png" "$@"
"$rr" shot "$export_dir" --out "$out/stand-einzelbild.png" "$@" --set taa=0
"$rr" shot "$export_dir" --out "$out/stand-referenz.png" "$@" --accumulate 128
for taa in 1 0; do
    name=$([ $taa = 1 ] && echo taau || echo ohne)
    for at in 2.0 12.0 18.0; do
        "$rr" flicker "$export_dir" --path fluss --from "$at" --to "$(awk "BEGIN{print $at + 0.3}")" --reference 32 \
            --json "$out/flimmern-$name-$at.json" --map "$out/flimmern-$name-$at.png" "$@" --set taa=$taa
    done
done | tee "$out/flimmern.txt"
