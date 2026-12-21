#!/usr/bin/env bash
# Abgabe-Bilder: rendert die 1337-Exporte `nah`, `tal`, `diorama` und legt je
# Kamera `rust-<name>.png` und `nebeneinander-<name>.jpg` (Godot links, Rust
# rechts, je 1600 px breit) ab.
#
# Dazu je Lichtstimmung (`--mood`, fields/light/mod.rs) `<stimmung>-<name>.jpg` in
# 1728×1052; RR_MOODS="" lässt sie weg.
#
#   scripts/shots.sh <ausgabe-ordner> [rr-Argumente…]     # z. B. --set sun=0 --accumulate 16
#
# Gerendert wird das Abnahmebild (TAAU aus 0,67, Bloom). RR_REFERENCE=N legt je
# Kamera zusätzlich `referenz-<name>.jpg` ab: volle Größe, nativ, N gemittelte Bilder,
# ohne Schärfung, um Detail in voller Schärfe zu beurteilen (32 genügt).
#
# RR_PNG=1: Stimmungen und Referenzen als PNG in voller Größe (je ~15 MB).
#
# RR_EXPORT_ROOT: Ordner der Exporte (Vorgabe: exports/ dieses Checkouts).
# Jeder Aufruf geht einzeln durch die Schleuse (`gate.sh`: RR_GATE, RR_RESUME).
set -euo pipefail
[ $# -ge 1 ] || { echo "Aufruf: $0 <ausgabe-ordner> [rr-Argumente…]" >&2; exit 2; }
out=$1
shift
root=$(cd "$(dirname "$0")/.." && pwd)
exports=${RR_EXPORT_ROOT:-$root/exports}
. "$root/scripts/gate.sh"
make_work
heavy 1 cargo build --release --quiet --manifest-path "$root/Cargo.toml"
rr=${CARGO_TARGET_DIR:-$root/target}/release/rr
mkdir -p "$out"
for name in nah tal diorama; do
    export_dir=$exports/1337-$name
    shot() { # <bild.png> [rr-Argumente…]
        have "$out/$1" || heavy 0.1 "$rr" shot "$export_dir" --out "$out/$1" "${@:2}"
    }
    extra() { # <bild> <größe oder -> [rr-Argumente…]: JPG, mit RR_PNG=1 volles PNG
        local size=()
        if [ "${RR_PNG:-0}" != 0 ]; then
            shot "$1.png" "${@:3}"
        elif ! have "$out/$1.jpg"; then
            [ "$2" = - ] || size=(--size "$2")
            heavy 0.1 "$rr" shot "$export_dir" --out "$work/$1.png" ${size[@]+"${size[@]}"} "${@:3}"
            to_jpg "$work/$1.png" "$out/$1.jpg"
        fi
    }
    shot "rust-$name.png" "$@"
    have "$out/nebeneinander-$name.jpg" ||
        heavy 0.1 "$rr" side "$export_dir/godot.png" "$out/rust-$name.png" --out "$out/nebeneinander-$name.jpg"
    if [ "${RR_REFERENCE:-0}" -gt 0 ]; then
        extra "referenz-$name" - "$@" --accumulate "$RR_REFERENCE"
    fi
    for mood in ${RR_MOODS-abend gegenlicht morgendunst}; do
        extra "$mood-$name" 1728x1052 --mood "$mood" "$@"
    done
done
