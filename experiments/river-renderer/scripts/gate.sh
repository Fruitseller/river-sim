# Wird eingebunden (`. scripts/gate.sh`), nicht ausgeführt: schwere Aufrufe über
# die gemeinsame Schleuse des Rechners, auf dem mehrere Agenten arbeiten.
#
#   heavy <GiB> <befehl …>
#
# <GiB> ist der ehrliche Schreibbedarf; ein gesetztes RR_WRITE_GB gilt stattdessen.
# RR_GATE: Schleusen-Skript, muss gesetzt sein, sonst bricht das Skript ab. Ist es
# leer (RR_GATE=), läuft der Befehl direkt; fehlt die Datei, läuft nichts. RR_WER: Name, unter dem
# die Schleuse den Aufrufer freigibt; kommt aus der Umgebung, hier steht keiner fest.
#
# RR_MESSUNG=1: der Job misst Zeiten und läuft allein. RR_PARALLEL=1: er misst keine und
# darf neben einem anderen laufen (zweiter Platz der Schleuse).
#
# Ende 75 = „jetzt nicht“: das aufrufende Skript bricht ab. Später mit RR_RESUME=1
# erneut starten, dann bleiben schon fertige Ergebnisse stehen (`have`).
# Skripte, die `heavy` benutzen, NICHT selbst in die Schleuse stellen: die Sperre
# ließe ihre eigenen Aufrufe nicht durch.
: "${RR_GATE?RR_GATE setzen: Pfad des Schleusen-Skripts, leer (RR_GATE=) für Läufe ohne Schleuse}"

heavy() {
    local gib=$1
    shift
    if [ -z "$RR_GATE" ]; then
        "$@"
    elif [ -f "$RR_GATE" ]; then
        RR_WER=${RR_WER:-} RR_WRITE_GB=${RR_WRITE_GB:-$gib} bash "$RR_GATE" "$@"
    else
        echo "RR_GATE: $RR_GATE ist keine Datei (leer = ohne Schleuse)" >&2
        return 2
    fi
}

# Mit RR_RESUME=1: Ergebnis liegt schon da?
have() {
    [ "${RR_RESUME:-0}" != 0 ] && [ -s "$1" ]
}

# Zwischenprodukte: legt `$work` an und räumt es am Skriptende weg. `pid` darin
# sagt `aufraeumen.sh`, ob der Besitzer noch lebt (hartes Beenden lässt Reste),
# `root`, aus welchem Checkout er kam.
make_work() {
    work=$(mktemp -d "${TMPDIR:-/tmp}/river-renderer.XXXXXX")
    echo $$ >"$work/pid"
    (cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P) >"$work/root"
    trap 'rm -rf "${work:?}"' EXIT
    trap 'exit 143' TERM INT
}

# to_jpg <png> <jpg> [breite]: Güte 90, erst fertig unter dem endgültigen Namen.
# Ohne `sips` (kein macOS) bleibt das PNG neben dem Ziel stehen.
to_jpg() {
    if ! command -v sips >/dev/null; then
        mv "$1" "${2%.jpg}.png"
        return
    fi
    sips -s format jpeg -s formatOptions 90 ${3:+--resampleWidth "$3"} "$1" --out "$work/fertig.jpg" >/dev/null
    mv "$work/fertig.jpg" "$2"
    rm -f "$1"
}
