#!/usr/bin/env bash
# Abgabe-Bilder: rendert die 1337-Exporte `nah`, `tal`, `diorama` und legt je
# Kamera `rust-<name>.png` und `nebeneinander-<name>.jpg` (Godot links, Rust
# rechts, je 1600 px breit) ab.
#
#   scripts/shots.sh <ausgabe-ordner> [rr-Argumente…]     # z. B. --set sun=0 --accumulate 16
#
# RR_EXPORT_ROOT: Ordner der Exporte (Vorgabe: exports/ dieses Checkouts).
set -euo pipefail
[ $# -ge 1 ] || { echo "Aufruf: $0 <ausgabe-ordner> [rr-Argumente…]" >&2; exit 2; }
out=$1
shift
root=$(cd "$(dirname "$0")/.." && pwd)
exports=${RR_EXPORT_ROOT:-$root/exports}
cargo build --release --quiet --manifest-path "$root/Cargo.toml"
rr=${CARGO_TARGET_DIR:-$root/target}/release/rr
mkdir -p "$out"
for name in nah tal diorama; do
    export_dir=$exports/1337-$name
    "$rr" shot "$export_dir" --out "$out/rust-$name.png" "$@"
    "$rr" side "$export_dir/godot.png" "$out/rust-$name.png" --out "$out/nebeneinander-$name.jpg"
done
