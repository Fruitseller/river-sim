#!/usr/bin/env bash
# Fußabdruck dieses Checkouts zeigen und Regenerierbares löschen.
#
#   scripts/aufraeumen.sh [--ja] [<eigener Abgabe-Ordner>…]
#
# Ohne --ja nur Bericht. Mit --ja wird gelöscht, und zwar ausschließlich:
#   - `target/debug` dieses Checkouts (Tests und clippy laufen im Release-Profil),
#   - Temp-Ordner der Skripte dieses Checkouts, deren Prozess nicht mehr lebt, samt
#     halb geschriebener Exporte (`exports/.neu-<name>.<pid>`),
#   - in den genannten Abgabe-Ordnern: Einzelbild-Ordner `<x>/` (nur `0000.png` …)
#     neben einem fertigen, jüngeren `<x>.mp4`.
# Ein Abgabe-Ordner muss unter `exports/_abgabe/<name>` liegen; nenne nur deinen
# eigenen. Nie angefasst: Exporte, `_abgabe/urteil`, `target/release`, `target/cache`.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
tmp=${TMPDIR:-/tmp}
tmp=${tmp%/}
go=0
folders=()
for a in "$@"; do
    case $a in
        --ja) go=1 ;;
        -*) sed -n '2,16p' "$0" >&2; exit 2 ;;
        *)
            [ -d "$a" ] || { echo "kein Ordner: $a" >&2; exit 2; }
            dir=$(cd "$a" && pwd -P)
            case $dir in
                */exports/_abgabe/urteil | */exports/_abgabe/urteil/*) echo "gesperrt: $dir" >&2; exit 2 ;;
                */exports/_abgabe/?*) folders+=("$dir") ;;
                *) echo "kein Abgabe-Ordner (exports/_abgabe/<name>): $dir" >&2; exit 2 ;;
            esac
            ;;
    esac
done

kib() { du -sk "$1" 2>/dev/null | cut -f1; }
human() { awk -v k="$1" 'BEGIN{ if (k >= 1048576) printf "%.1f GiB", k / 1048576; else printf "%.0f MiB", k / 1024 }'; }
line() { printf '  %-10s %s\n' "$(human "$(kib "$1")")" "$1"; }

doomed=()
why=()
sum=0
doom() { # <pfad> <grund>
    doomed+=("$1")
    why+=("$2")
    sum=$((sum + $(kib "$1")))
}
dead() { # <pid>: sicher kein lebender Prozess
    case $1 in '' | *[!0-9]*) return 1 ;; esac
    ! ps -p "$1" >/dev/null 2>&1
}

echo "Fußabdruck von $root"
for d in target target/debug; do
    if [ -d "$root/$d" ]; then line "$root/$d"; fi
done
# Ein verlinktes `target` gehört vielleicht auch anderen.
if [ -d "$root/target/debug" ] && [ ! -L "$root/target" ] && [ ! -L "$root/target/debug" ]; then
    doom "$root/target/debug" "Debug-Build"
fi

shopt -s nullglob
for d in "$tmp"/river-renderer.*/; do
    d=${d%/}
    # Mehrere Checkouts teilen sich den Temp-Ordner: nur, was aus diesem kommt.
    [ ! -L "$d" ] && [ "$(cat "$d/root" 2>/dev/null)" = "$root" ] || continue
    if dead "$(cat "$d/pid" 2>/dev/null)"; then doom "$d" "Temp-Rest eines Skripts"; else line "$d"; fi
done
if [ ! -L "$root/exports" ]; then
    for d in "$root"/exports/.neu-*.*/; do
        d=${d%/}
        if dead "${d##*.}"; then doom "$d" "halber Export"; else line "$d"; fi
    done
fi
for d in "$root"/exports/.alt-*/; do
    echo "  VON HAND PRÜFEN: ${d%/} (verdrängter Export eines abgebrochenen Tauschs)"
done

for folder in ${folders[@]+"${folders[@]}"}; do
    line "$folder"
    while IFS= read -r -d '' clip; do
        frames=${clip%.mp4}
        [ -d "$frames" ] && [ ! -L "$frames" ] || continue
        count=$(find "$frames" -mindepth 1 -maxdepth 1 -type f -name '[0-9][0-9][0-9][0-9]*.png' | wc -l)
        all=$(find "$frames" -mindepth 1 | wc -l)
        newer=$(find "$frames" -type f -newer "$clip" | wc -l)
        if [ "$count" -lt 2 ] || [ "$count" -ne "$all" ] || [ "$newer" -ne 0 ]; then
            echo "  bleibt: $frames (enthält anderes oder ist jünger als der Clip)"
        elif ! ffprobe -v error -show_entries format=duration "$clip" >/dev/null 2>&1; then
            echo "  bleibt: $frames (Clip nicht lesbar oder ffprobe fehlt)"
        else
            doom "$frames" "$((count)) Einzelbilder zu ${clip##*/}"
        fi
    done < <(find "$folder" -type d -name urteil -prune -o -type f -name '*.mp4' -print0)
done

if [ ${#doomed[@]} = 0 ]; then
    echo "Nichts zu löschen."
    exit 0
fi
if [ $go = 1 ]; then echo "Gelöscht:"; else echo "Löschbar mit --ja:"; fi
for k in "${!doomed[@]}"; do
    printf '  %-10s %s (%s)\n' "$(human "$(kib "${doomed[$k]}")")" "${doomed[$k]}" "${why[$k]}"
    if [ $go = 1 ]; then rm -rf "${doomed[$k]:?}"; fi
done
echo "Summe: $(human "$sum")"
