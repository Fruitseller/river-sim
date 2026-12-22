#!/usr/bin/env bash
# Beschriftete Clips der Abnahme (1728 breit je Seite, 60 Bilder je Sekunde).
#
#   scripts/clips.sh boe     <export …-nah> <clip.mp4>                 stehende Kamera, links gleichmäßiger Wind, rechts mit Böen
#   scripts/clips.sh schauer <export …-nah> <clip.mp4>                 stehende Kamera, Schauer von 0,4 bis 0,8
#   scripts/clips.sh fluss   <export …-nah> <clip.mp4> <godot.mp4>     Fahrt `fluss`, Godot | Rust
#   scripts/clips.sh folge   <folge-ordner> <clip.mp4>                 stehende Kamera, je Weltstand 1 s, harte Schnitte
#   scripts/clips.sh paar    <links.mp4> <text> <rechts.mp4> <text> <clip.mp4>
#
# Weitere rr-Argumente (`--set …`, `--look …`) in RR_ARGS, nur für die linke Seite
# der Böen in LEFT_ARGS (Vorgabe `--set wind_gust=0`: Neigung, Lichtwelle und Wiesenstreifen der Böen aus). LEFT_RR: andere Binärdatei für
# links (älterer Stand). ORBIT, SECONDS_EACH: Kamera und Dauer der stehenden
# Clips, ORBIT= (leer) nimmt die Kamera des Exports.
# Jeder Schritt geht einzeln durch die Schleuse (`gate.sh`).
set -euo pipefail
[ $# -ge 3 ] || { sed -n '2,17p' "$0" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
rr=${RR:-$root/target/release/rr}
. "$root/scripts/gate.sh"
export RR_PARALLEL=${RR_PARALLEL:-1}
make_work
read -ra args <<<"${RR_ARGS:-}"
read -ra left <<<"${LEFT_ARGS:---set wind_gust=0}"
orbit=${ORBIT-17,10,20,2.27,0.45}
still=(--path kamera --size "${SIZE:-3456x2104}" ${orbit:+--orbit "$orbit"})

label() { # <text> <png>
    python3 - "$1" "$2" <<'PY'
import sys
from PIL import Image, ImageDraw, ImageFont
font = ImageFont.truetype("/System/Library/Fonts/Helvetica.ttc", 34)
image = Image.new("RGBA", (int(font.getlength(sys.argv[1])) + 40, 58), (0, 0, 0, 150))
ImageDraw.Draw(image).text((20, 10), sys.argv[1], font=font, fill="white")
image.save(sys.argv[2])
PY
}
pair() { # <links> <text> <rechts> <text> <clip>
    label "$2" "$work/l.png"
    label "$4" "$work/r.png"
    heavy 0.3 ffmpeg -y -loglevel error -i "$1" -i "$3" -i "$work/l.png" -i "$work/r.png" -filter_complex \
        "[0:v]scale=1728:-2:flags=area[a];[a][2:v]overlay=24:24[l];[1:v]scale=1728:-2:flags=area[b];[b][3:v]overlay=24:24[r];[l][r]hstack=shortest=1" \
        -c:v libx264 -preset medium -crf 24 -pix_fmt yuv420p -colorspace bt709 -color_primaries bt709 -color_trc bt709 \
        -movflags +faststart "$work/paar.mp4"
    mkdir -p "$(dirname "$5")"
    mv "$work/paar.mp4" "$5"
    echo "$5"
}
clip() { # <rr> <datei> <export> [rr-Argumente…]
    heavy 0.3 "$1" path "$3" --mp4 "$2" --crf "${RR_CRF:-16}" "${@:4}" ${args[@]+"${args[@]}"}
}
head=$(git -C "$root" rev-parse --short HEAD)
case $1 in
boe)
    clip "${LEFT_RR:-$rr}" "$work/a.mp4" "$2" "${still[@]}" --to "${SECONDS_EACH:-9}" "${left[@]}"
    clip "$rr" "$work/b.mp4" "$2" "${still[@]}" --to "${SECONDS_EACH:-9}"
    pair "$work/a.mp4" "${LEFT_LABEL:-ohne Böen: wind_gust=0, gleichmäßiger Wind ($head)}" "$work/b.mp4" "${RIGHT_LABEL:-mit Böen ($head)}" "$3"
    ;;
schauer)
    # 30 s Durchzug, Bildzeit 0 bei 0,4: zwölf Sekunden bis 0,8.
    clip "$rr" "$work/a.mp4" "$2" "${still[@]}" --to 12 --set shower=1 --set shower_seconds=30 --set shower_start=-12
    mkdir -p "$(dirname "$3")"
    mv "$work/a.mp4" "$3"
    echo "$3"
    ;;
fluss)
    # Der Rust-Clip bleibt daneben liegen; mit RR_RESUME=1 wird er nicht neu gerendert.
    single=${3%.mp4}-rust.mp4
    if ! have "$single"; then
        clip "$rr" "$work/b.mp4" "$2" --path fluss --look natur
        mkdir -p "$(dirname "$single")"
        mv "$work/b.mp4" "$single"
    fi
    pair "$4" "${LEFT_LABEL:-Godot, mit Tiefenschärfe}" "$single" "${RIGHT_LABEL:-Rust ($head), mit Tiefenschärfe}" "$3"
    ;;
folge)
    # Je Stand ein eigener Lauf; die Bildzeit läuft über die Schnitte weiter, es springt nur
    # die Welt. Böen aus, sonst mischt sich ihre Bewegung hinein.
    states=($(python3 -c 'import json,sys; [print(s["ordner"], int(s["jahr"])) for s in json.load(open(sys.argv[1]))["staende"]]' "$2/folge.json"))
    inputs=() filter= joined= n=0
    for ((k = 0; k < ${#states[@]}; k += 2)); do
        clip "$rr" "$work/$n.mp4" "$2/${states[k]}" "${still[@]}" --to 1 --time "$n" --set wind_gust=0
        label "Jahr ${states[k + 1]} · harter Schnitt ($head)" "$work/$n.png"
        inputs+=(-i "$work/$n.mp4" -i "$work/$n.png")
        filter+="[$((2 * n)):v][$((2 * n + 1)):v]overlay=24:24[v$n];" joined+="[v$n]"
        n=$((n + 1))
    done
    heavy 0.1 ffmpeg -y -loglevel error "${inputs[@]}" -filter_complex "$filter${joined}concat=n=$n:v=1[v]" -map "[v]" \
        -c:v libx264 -preset medium -crf 20 -pix_fmt yuv420p -colorspace bt709 -color_primaries bt709 -color_trc bt709 \
        -movflags +faststart "$work/folge.mp4"
    mkdir -p "$(dirname "$3")"
    mv "$work/folge.mp4" "$3"
    echo "$3"
    ;;
paar) pair "$2" "$3" "$4" "$5" "$6" ;;
*) echo "boe, schauer, fluss, folge oder paar, nicht $1" >&2; exit 2 ;;
esac
