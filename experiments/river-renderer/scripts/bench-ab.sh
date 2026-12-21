#!/usr/bin/env bash
# Bildzeit Godot gegen `rr`, ABWECHSELND in Runden auf demselben Gerät (#344,
# Abnahme „Kosten").
#
#   scripts/bench-ab.sh <export-wurzel> <ausgabe-ordner> [rr-Argumente…]
#   scripts/bench-ab.sh …/exports exports/_abgabe/bewegung2/bench
#
# Je Runde und Fall (Kameras nah, tal, diorama und die Fahrt `fluss`) laufen
#   godot      maximiertes Fenster, ohne VSync (scripts/godot-path.sh timing)
#   fenster    rr bench --window 1, maximiertes Fenster, ohne VSync
#   offscreen  rr bench ohne Fenster
# in wechselnder Reihenfolge. Beide Seiten: Ausgabe in Viewportgröße, intern 0,67,
# stehende Simulation, laufende Wasser- und Wolkenzeit, keine Bedienung.
#
# Verglichen wird der BILDABSTAND (Wanduhr von Bild zu Bild bei überlappenden
# Bildern): das Einzige, was beide Seiten gleich messen können, Godots GPU-
# Zeitstempel liefern unter Metal 0. Im Fenster gibt macOS auch ohne VSync
# höchstens die Schirmrate ab (120 Hz ≙ 8,33 ms). Nahe dieser Grenze sagt der
# Fensterwert nichts über die Kosten, die Tabelle kennzeichnet ihn; dann gilt
# `offscreen`, das für rr allein steht (Godot kann es nicht).
#
# Jeder Lauf hält die gemeinsame Sperre /tmp/rr-schwer.lock (crates/viewer/src/
# lock.rs) und die Aufnahme-Sperre des Godot-Teams, wartet auf ein Fenster ohne
# fremdes Godot/rr/rc und wird wiederholt, wenn einer dazukam. Gestörte Läufe
# zählen nicht. Zwischen den Läufen ist die Sperre frei: andere kommen dran.
#
# Strom: unter RR_MIN_BATT (25) % Akku startet kein Lauf; Akku, Netzteil und
# Stromsparmodus vor und nach jedem Lauf stehen in `strom.tsv` und in der Tabelle.
# Ohne Netzteil bricht das Skript ab.
#
# Umgebung: GODOT (Pflicht), RR, ROUNDS (3), SECONDS_EACH (6), TRIES (20),
# CASES ("nah tal diorama fluss"), SIDES ("godot fenster offscreen"), WORLD (1337).
set -uo pipefail
[ $# -ge 2 ] || { sed -n '2,38p' "$0" >&2; exit 2; }
exports=$1 out=$2
shift 2
root=$(cd "$(dirname "$0")/.." && pwd)
rr=${RR:-$root/target/release/rr}
team=${GODOT_LOCK:-}
world=${WORLD:-1337} secs=${SECONDS_EACH:-6}
: "${GODOT:?GODOT=<Godot-Binärdatei> setzen}"
mkdir -p "$out"
out=$(cd "$out" && pwd)
gate=()
if [ -n "$team" ] && [ -x "$team" ]; then gate=("$team"); fi

foreign() { "$rr" foreign "${1:-$$}"; }
# Akku % <Tab> Netzteil ja/nein <Tab> Stromsparmodus 0/1
power() {
    local batt; batt=$(pmset -g batt)
    printf '%s\t%s\t%s' "$(grep -Eo '[0-9]+%' <<<"$batt" | head -1 | tr -d %)" \
        "$(grep -q 'AC Power' <<<"$batt" && echo ja || echo nein)" \
        "$(pmset -g | awk '$1 == "lowpowermode" { print $2 }')"
}

# Läuft der Lauf $1 schon, oder wartet er noch auf die Sperre?
measuring() {
    local p; p=$(cat /tmp/rr-schwer.lock/pid 2>/dev/null) || return 1
    while [ -n "$p" ] && [ "$p" -gt 1 ]; do
        [ "$p" = "$1" ] && return 0
        p=$(ps -o ppid= -p "$p" | tr -d ' ')
    done
    return 1
}

one() { # seite fall ziel
    local side=$1 case=$2 result=$3 dir=$exports/$world-$2
    local path=()
    [ "$case" = fluss ] && dir=$exports/$world-nah && path=(--path fluss)
    case $side in
    godot) RS_PATH_SECONDS=$secs "$root/scripts/godot-path.sh" timing "$dir" "$out/orbits-$case.json" "$result" ;;
    fenster) "$rr" locked ${gate[@]+"${gate[@]}"} caffeinate -d "$rr" bench "$dir" --window 1 --seconds "$secs" ${path[@]+"${path[@]}"} --json "$result" "${args[@]+"${args[@]}"}" ;;
    offscreen) "$rr" locked ${gate[@]+"${gate[@]}"} "$rr" bench "$dir" --seconds "$secs" ${path[@]+"${path[@]}"} --json "$result" "${args[@]+"${args[@]}"}" ;;
    esac
}

args=("$@")
for case in ${CASES:-nah tal diorama fluss}; do
    if [ "$case" = fluss ]; then
        "$rr" path "$exports/$world-nah" --path fluss --resolved "$out/orbits-fluss.json"
    else
        "$rr" path "$exports/$world-$case" --path kamera --resolved "$out/orbits-$case.json"
    fi || exit 1
done
rm -f "$out"/lauf-*.json
printf 'lauf\takku_vor\tnetz_vor\tsparen_vor\takku_nach\tnetz_nach\tsparen_nach\n' >"$out/strom.tsv"
for round in $(seq 1 "${ROUNDS:-3}"); do
    sides=(${SIDES:-godot fenster offscreen})
    if [ $((round % 2)) = 0 ]; then
        turned=()
        for ((k = ${#sides[@]} - 1; k >= 0; k--)); do turned+=("${sides[k]}"); done
        sides=("${turned[@]}")
    fi
    for case in ${CASES:-nah tal diorama fluss}; do
        for side in "${sides[@]}"; do
            result=$out/lauf-$round-$case-$side.json
            for try in $(seq 1 "${TRIES:-20}"); do
                for _ in $(seq 1 600); do [ "$(foreign)" = 0 ] && break; sleep 0.5; done
                before=$(power)
                [[ $before == *$'\t'ja$'\t'* ]] || { echo "kein Netzteil: Messung abgebrochen" >&2; exit 1; }
                one "$side" "$case" "$result" >"$out/letzter-lauf.log" 2>&1 &
                pid=$!
                clean=1
                while kill -0 $pid 2>/dev/null; do
                    if measuring $pid && [ "$(foreign $pid)" != 0 ]; then clean=0; fi
                    sleep 0.3
                done
                wait $pid || { echo "FEHLER $side $case:"; tail -5 "$out/letzter-lauf.log"; exit 1; }
                if [ $clean = 1 ]; then
                    printf '%s\t%s\t%s\n' "$round-$case-$side" "$before" "$(power)" >>"$out/strom.tsv"
                    break
                fi
                rm -f "$result"
            done
            [ -f "$result" ] && echo "Runde $round $case $side (Versuch $try)" || echo "Runde $round $case $side: GESTÖRT, fehlt"
        done
    done
done
rm -f "$out/letzter-lauf.log"
python3 "$root/scripts/bench_table.py" "$out" | tee "$out/tabelle.md"
