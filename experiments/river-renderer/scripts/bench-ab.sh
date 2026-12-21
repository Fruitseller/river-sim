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
# BLÖCKE: Eine Runde eines Falls ist ein Block (rund 2 min) und ein eigener Gang
# durch die Schleuse (`gate.sh`: RR_GATE, RR_WER):
# Freigabe, Akku, Netzteil, Platz, EIN schwerer Job. Sagt sie „jetzt nicht“ (75),
# endet das Skript; derselbe Aufruf setzt später fort, fertige Läufe bleiben.
# FRESH=1 beginnt von vorn. MAX_BLOCKS begrenzt einen Aufruf.
#
# Vor und nach jedem Block stehen Akku, Netzteil, Energiemodus und freier Platz
# in `strom.tsv`. Fällt der Akku während eines Blocks oder fehlt das Netzteil,
# bricht die Messung ab und der Block zählt nicht. Ein Lauf, neben dem ein
# fremdes Godot/rr/rc lief, wird einmal wiederholt und sonst verworfen.
#
# Umgebung: RR_WER (Name für die Schleuse), GODOT (Pflicht), RR, ROUNDS (3), SECONDS_EACH (6), MAX_BLOCKS (99),
# CASES ("nah tal diorama fluss"), SIDES ("godot fenster offscreen"), WORLD (1337).
set -uo pipefail
[ $# -ge 2 ] || { sed -n '2,41p' "$0" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
rr=${RR:-$root/target/release/rr}
world=${WORLD:-1337} secs=${SECONDS_EACH:-6}
cases=(${CASES:-nah tal diorama fluss})
: "${GODOT:?GODOT=<Godot-Binärdatei> setzen}"

# Akku % · Netzteil ja/nein · Energiemodus (0 automatisch, 1 sparsam, 2 hohe
# Leistung) · frei GiB, mit Tabs getrennt.
power() {
    local batt; batt=$(pmset -g batt)
    printf '%s\t%s\t%s\t%s' "$(grep -Eo '[0-9]+%' <<<"$batt" | head -1 | tr -d %)" \
        "$(grep -q 'AC Power' <<<"$batt" && echo ja || echo nein)" \
        "$(pmset -g | awk '$1 == "powermode" || $1 == "lowpowermode" { print $2 }')" \
        "$(df -g /System/Volumes/Data | awk 'NR == 2 { print $4 }')"
}

one() { # seite fall ziel
    local side=$1 dir=$exports/$world-$2 result=$3 path=()
    [ "$2" = fluss ] && dir=$exports/$world-nah && path=(--path fluss)
    case $side in
    godot) RS_PATH_SECONDS=$secs "$root/scripts/godot-path.sh" timing "$dir" "$out/orbits-$2.json" "$result" ;;
    fenster) caffeinate -d "$rr" bench "$dir" --window 1 --seconds "$secs" ${path[@]+"${path[@]}"} --json "$result" ${args[@]+"${args[@]}"} ;;
    offscreen) "$rr" bench "$dir" --seconds "$secs" ${path[@]+"${path[@]}"} --json "$result" ${args[@]+"${args[@]}"} ;;
    esac
}

block() { # runde fall; läuft UNTER der Schleuse
    local round=$1 case=$2 sides=(${SIDES:-godot fenster offscreen}) turned=() side result k
    if [ $((round % 2)) = 0 ]; then
        for ((k = ${#sides[@]} - 1; k >= 0; k--)); do turned+=("${sides[k]}"); done
        sides=("${turned[@]}")
    fi
    for side in "${sides[@]}"; do
        result=$out/lauf-$round-$case-$side.json
        [ -s "$result" ] && continue
        for try in 1 2; do
            one "$side" "$case" "$result.neu" >"$out/letzter-lauf.log" 2>&1 &
            local pid=$! clean=1
            while kill -0 $pid 2>/dev/null; do
                [ "$("$rr" foreign $$)" = 0 ] || clean=0
                sleep 0.3
            done
            wait $pid || { echo "FEHLER $side $case:"; tail -5 "$out/letzter-lauf.log"; return 1; }
            if [ $clean = 1 ]; then
                mv "$result.neu" "$result"
                echo "Runde $round $case $side (Versuch $try)"
                break
            fi
            rm -f "$result.neu"
            [ $try = 2 ] && echo "Runde $round $case $side: GESTÖRT, fehlt"
        done
    done
    return 0
}

if [ "$1" = --block ]; then # intern: --block runde fall exports out args…
    round=$2 case=$3 exports=$4 out=$5
    shift 5
    args=("$@")
    block "$round" "$case"
    exit $?
fi

exports=$(cd "$1" && pwd)
mkdir -p "$2"
out=$(cd "$2" && pwd)
shift 2
args=("$@")
. "$root/scripts/gate.sh"
if [ "${FRESH:-0}" = 1 ]; then rm -f "$out"/lauf-*.json "$out/strom.tsv"; fi
[ -f "$out/strom.tsv" ] ||
    printf 'block\takku_vor\tnetz_vor\tmodus_vor\tfrei_vor\takku_nach\tnetz_nach\tmodus_nach\tfrei_nach\n' >"$out/strom.tsv"
for case in "${cases[@]}"; do # nur Rechnen auf der CPU, Bruchteile einer Sekunde
    if [ "$case" = fluss ]; then set -- "$exports/$world-nah" --path fluss; else set -- "$exports/$world-$case" --path kamera; fi
    "$rr" path "$@" --resolved "$out/orbits-$case.json" || exit 1
done

# Es bleiben nur Lauf-JSON, strom.tsv und tabelle.md.
trap 'rm -f "$out"/orbits-*.json "$out"/lauf-*.neu "$out"/lauf-*.log "$out/letzter-lauf.log"' EXIT
open=0 blocks=0
for round in $(seq 1 "${ROUNDS:-3}"); do
    for case in "${cases[@]}"; do
        missing=0
        for side in ${SIDES:-godot fenster offscreen}; do [ -s "$out/lauf-$round-$case-$side.json" ] || missing=1; done
        [ $missing = 1 ] || continue
        if [ $open = 1 ] || [ $blocks -ge "${MAX_BLOCKS:-99}" ]; then open=1; continue; fi
        before=$(power)
        RR_MAX_SECONDS=${RR_MAX_SECONDS:-420} heavy 0.1 bash "$root/scripts/bench-ab.sh" --block "$round" "$case" "$exports" "$out" ${args[@]+"${args[@]}"}
        code=$?
        after=$(power)
        if [ $code = 75 ]; then
            echo "Schleuse zu: später mit demselben Aufruf fortsetzen."
            open=1
            continue
        fi
        [ $code = 0 ] || { echo "Block $round $case: Fehler $code" >&2; exit 1; }
        printf '%s\t%s\t%s\n' "$round-$case" "$before" "$after" >>"$out/strom.tsv"
        blocks=$((blocks + 1))
        if [ "${after%%$'\t'*}" -lt "${before%%$'\t'*}" ] || [[ $after != *$'\t'ja$'\t'* ]]; then
            echo "Akku fällt oder kein Netzteil ($before → $after): Block verworfen, Abbruch." >&2
            rm -f "$out/lauf-$round-$case-"*.json
            exit 1
        fi
    done
done
[ $open = 1 ] && echo "UNVOLLSTÄNDIG, Zwischenstand:"
python3 "$root/scripts/bench_table.py" "$out" | tee "$out/tabelle.md"
