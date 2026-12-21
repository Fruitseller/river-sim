#!/usr/bin/env bash
# rr bench in einem ruhigen Fenster: wartet, bis weder Godot noch ein anderer
# Renderer läuft, misst, und wiederholt, wenn währenddessen einer dazukam.
#
#   scripts/bench-quiet.sh <export> [rr-Argumente…]
#
# RR: Binärdatei (Vorgabe target/release/rr). TRIES: Versuche (Vorgabe 30).
# Geprüft wird alle 0,2 s: ein kürzerer Fremdlauf kann als Ausreißer in p95/p99
# durchrutschen, der Median hält.
# Ende 0 = ungestört gemessen, 1 = nur gestörte Läufe (letzter wird gezeigt).
set -uo pipefail
[ $# -ge 1 ] || { echo "Aufruf: $0 <export> [rr-Argumente…]" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
rr=${RR:-$root/target/release/rr}
log=$(mktemp)
trap 'rm -f "$log"' EXIT
# Fremde Renderer: alles namens Godot, rr, rr-…, rc außer dem eigenen Lauf ($1).
others() { ps -axo pid=,comm= | awk -v own="${1:-0}" '$1 != own' | grep -ciE '/?(godot|rr|rr-[a-z0-9-]+|rc)$'; }
for _ in $(seq 1 "${TRIES:-30}"); do
    calm=0
    for _ in $(seq 1 1500); do
        if [ "$(others)" = 0 ]; then calm=$((calm + 1)); else calm=0; fi
        [ $calm -ge 2 ] && break
        sleep 0.2
    done
    "$rr" bench "$@" >"$log" 2>&1 &
    pid=$!
    clean=1
    while kill -0 $pid 2>/dev/null; do
        [ "$(others $pid)" = 0 ] || clean=0
        sleep 0.2
    done
    wait $pid || { cat "$log"; exit 1; }
    if [ $clean = 1 ]; then
        cat "$log"
        exit 0
    fi
done
echo "GESTÖRT: in ${TRIES:-30} Versuchen kein ruhiges Fenster"
cat "$log"
exit 1
