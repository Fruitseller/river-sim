# Wird eingebunden (`. scripts/gate.sh`), nicht ausgeführt: schwere Aufrufe über
# die gemeinsame Schleuse des Rechners, auf dem mehrere Agenten arbeiten.
#
#   heavy <GiB> <befehl …>
#
# <GiB> ist der ehrliche Schreibbedarf; ein gesetztes RR_WRITE_GB gilt stattdessen.
# RR_GATE: Schleusen-Skript, muss gesetzt sein, sonst bricht das Skript ab. Ist es
# leer (RR_GATE=) oder fehlt die Datei, läuft der Befehl direkt.
#
# Ende 75 = „jetzt nicht“: das aufrufende Skript bricht ab. Später mit RR_RESUME=1
# erneut starten, dann bleiben schon fertige Ergebnisse stehen (`have`).
# Skripte, die `heavy` benutzen, NICHT selbst in die Schleuse stellen: die Sperre
# ließe ihre eigenen Aufrufe nicht durch.
: "${RR_GATE?RR_GATE setzen: Pfad des Schleusen-Skripts, leer (RR_GATE=) für Läufe ohne Schleuse}"

heavy() {
    local gib=$1
    shift
    if [ -n "$RR_GATE" ] && [ -f "$RR_GATE" ]; then
        RR_WRITE_GB=${RR_WRITE_GB:-$gib} bash "$RR_GATE" "$@"
    else
        "$@"
    fi
}

# Mit RR_RESUME=1: Ergebnis liegt schon da?
have() {
    [ "${RR_RESUME:-0}" != 0 ] && [ -s "$1" ]
}
