#!/usr/bin/env bash
# rr bench in einem ruhigen Fenster: wartet, bis weder Godot noch ein anderer
# Renderer läuft, misst, und wiederholt, wenn währenddessen einer dazukam.
#
#   scripts/bench-quiet.sh <export> [rr-Argumente…]
#
# RR: Binärdatei (Vorgabe target/release/rr). TRIES: Versuche (Vorgabe 5).
# Jeder Versuch ist ein eigener Block in der Schleuse (`gate.sh`: RR_GATE), das
# Warten auf Ruhe (höchstens 60 s) gehört dazu.
# Geprüft wird alle 0,2 s: ein kürzerer Fremdlauf kann als Ausreißer in p95/p99
# durchrutschen, der Median hält.
# Ende 0 = ungestört gemessen, 1 = nur gestörte Läufe (letzter wird gezeigt),
# 75 = Schleuse lässt gerade nichts durch, sonst Fehler von rr.
set -uo pipefail
[ $# -ge 1 ] || { echo "Aufruf: $0 <export> [rr-Argumente…]" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
rr=${RR:-$root/target/release/rr}
disturbed=3

if [ "$1" = --block ]; then
    # EIN Versuch, läuft innerhalb der Schleuse; `rr` ist hier ein direktes Kind.
    log=$2
    shift 2
    pid=
    # Beendet die Schleuse den Block, darf `rr` nicht weiterlaufen.
    trap '[ -z "$pid" ] || kill "$pid" 2>/dev/null' EXIT
    trap 'exit 143' TERM INT
    # Fremde Renderer: alles namens Godot, rr, rr-…, rc außer dem eigenen Lauf ($1).
    others() { ps -axo pid=,comm= | awk -v own="${1:-0}" '$1 != own' | grep -ciE '/?(godot|rr|rr-[a-z0-9-]+|rc)$'; }
    calm=0
    for _ in $(seq 1 300); do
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
    wait $pid
    rc=$?
    pid=
    [ $rc = 0 ] || exit 1
    [ $clean = 1 ] || exit $disturbed
    exit 0
fi

. "$root/scripts/gate.sh"
make_work
log=$work/bench.log
: >"$log"
for _ in $(seq 1 "${TRIES:-5}"); do
    heavy 0.1 bash "$0" --block "$log" "$@"
    rc=$?
    if [ $rc != $disturbed ]; then
        cat "$log"
        exit $rc
    fi
done
echo "GESTÖRT: in ${TRIES:-5} Versuchen kein ruhiges Fenster"
cat "$log"
exit 1
