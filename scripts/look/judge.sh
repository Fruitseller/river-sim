#!/usr/bin/env bash
# Blinder Paarvergleich zweier Aufnahme-Sätze gegen die Referenzen.
#
#   scripts/look/judge.sh <A-ordner> <B-ordner> [läufe je aufnahme, Standard 10]
#
# A ist der bisherige Stand, B der Versuch; beide Ordner
# (absolute Pfade) schrieb scripts/look/shots.sh, das mit Godot entfallen ist: letzter
# Stand in e6439904. Vor dem ersten Bewerter vergleicht
# das Skript ihre `bedingungen.txt` (scripts/look/auswertung.py bedingungen)
# und bricht bei Abweichung mit Exit 3 ab: anderer Rechner, Startweg (#260),
# Renderer, Viewport, Stufe oder Faktor machen den Vergleich wertlos.
#
# Je Aufnahme und Lauf bekommt der Bewerter (Standard: DeepSeek V4.1 Flash
# über opencode, kostenlos; s. judge_one) Referenz, X und Y. Die Reihenfolge
# ist ausgeglichen: je Aufnahme ist A in der Hälfte der Läufe X, in der
# anderen Y, zufällig verteilt. Ausgabe: je Urteil eine Zeile, dann die
# Auswertung (scripts/look/auswertung.py stimmen): je Ansicht A/B/GLEICH,
# die bisherige Gesamtregel und als letzte Zeile `ENTSCHEIDUNG B_BEHALTEN`,
# `VERWERFEN` oder `UNVOLLSTAENDIG` (Exit 0, 1, 2).
#
# Umgebung:
#   LOOK_HAUPT=<ansicht>   Regel je Ansicht (#341): B steigt auf, wenn die
#                          vorher benannte Hauptansicht an B geht und keine
#                          Ansicht an A (je Ansicht: ≥ 4 Stimmen Vorsprung,
#                          ≤ 2 Gegenstimmen; docs/look-hillclimb.md § Regel)
#   LOOK_HAUPT=irgendeine  Abschlussregel: irgendeine Ansicht an B, keine an A
#   ohne LOOK_HAUPT        bisherige Gesamtregel über alle Urteile
#   LOOK_URTEILE=<ordner>  Rohurteile dort ablegen (absolut). Ein zweiter
#                          Aufruf mit demselben Ordner holt nur fehlende oder
#                          ungültige Urteile nach, in derselben Reihenfolge;
#                          gültige werden nie neu gewürfelt.
#   LOOK_AUSSCHNITT=<ansicht>:<x0>,<y0>,<x1>,<y1>
#                          zusätzlich einen vorab festgelegten Ausschnitt
#                          (Bildanteile 0…1, in A und B identisch) als
#                          Diagnose bewerten; er zählt für keine Regel.
#   LOOK_JUDGES            Bewerter (Standard deepseek), s. judge_one:
#                          sipgate (direkt über die sipgate-API,
#                          scripts/look/sipgate_judge.py, Bilder auf 1536 px;
#                          Modell LOOK_SIPGATE_MODEL, Standard
#                          sipgate-coding-plus = DeepSeek V4.1 Flash),
#                          deepseek (dasselbe Modell über opencode, alt:
#                          2048-px-Bilder überschreiten die Anfragegröße des
#                          Gateways, „500 ext_proc failed“),
#                          fable (Claude Fable 5.2 über `claude -p`),
#                          sol (GPT-6.2 Sol über codex),
#                          codex/codex-high (Standardmodell von codex).
#                          Kostenlose Modelle nur über sipgate, nie über
#                          opencode Zen (verwertet den Traffic).
#                          Verschiedene Bewerter nie in einem LOOK_URTEILE
#                          mischen, um fehlende Urteile aufzufüllen.
#   LOOK_PARALLEL          höchstens so viele Urteile gleichzeitig (Standard
#                          8; mit 30 gleichzeitig antwortete der Anbieter
#                          gemessen 2026-12-20 bei einem Drittel mit HTTP 500)
# GLM 5.3 sieht keine Bilder und taugt deshalb nicht als Bewerter.
set -euo pipefail
a=${1:?A-Ordner fehlt}; b=${2:?B-Ordner fehlt}; runs=${3:-10}
for d in "$a" "$b"; do
  case $d in /*) ;; *) echo "Ordner bitte absolut: $d" >&2; exit 3 ;; esac
done
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
auswertung=$here/auswertung.py
refs=$root/docs/references/zielbild
python3 "$auswertung" bedingungen "$a" "$b" || exit 3
satz=$(sed -n 's/^satz=//p' "$a/bedingungen.txt")
work=$(mktemp -d "${TMPDIR:-/tmp}/look-judge.XXXXXX")
meta=${LOOK_URTEILE:-$(mktemp -d "${TMPDIR:-/tmp}/look-urteile.XXXXXX")}
mkdir -p "$meta"
judges=${LOOK_JUDGES:-deepseek}
deepseek_model="sipgate/deepseek-ai/DeepSeek-V4.1-Flash-1017#high"
fable_model="claude-fable-5-2"
sipgate_model=${LOOK_SIPGATE_MODEL:-sipgate-coding-plus}
sol_model="gpt-6.2-sol"

# name | Referenz | Zusatz für den Bewerter
if [[ $satz == matrix ]]; then
  fremd="Die Referenz zeigt eine ANDERE Welt und dient nur als Stilvorlage. Vergleiche KEINE Formen, keinen Bildaufbau und keine Kamera, nur die Bildwirkung: wie Wasser, Ufer, Wald, Fels, Schnee, Meer und Licht dargestellt sind."
  shots=(
    "s42-20k-overview|d-insel-diorama-schoen.jpg|$fremd"
    "s42-20k-detail|e-tal-kueste-schoen.jpg|$fremd"
    "s20-100k-overview|d-insel-diorama-schoen.jpg|$fremd"
    "s20-100k-detail|e-tal-kueste-schoen.jpg|$fremd"
  )
else
  shots=(
    "diorama|d-insel-diorama-schoen.jpg|Die Referenz ist hier auch FORMZIEL: Großform der Insel, Kamm, Täler, Küste dürfen mitzählen."
    "tal|e-tal-kueste-schoen.jpg|Die Referenz zeigt hier NUR Material und Licht. Ihre Landformen sind erfunden; vergleiche KEINE Formen, Bildaufbau oder Kamera, nur wie Wasser, Ufer, Strand, Wald, Fels, Schnee, Meer und Licht dargestellt sind."
    "nah|f-nah-flussschleife-schoen.jpg|Die Referenz ist hier Darstellungsziel aus derselben Kamera. Die Flussläufe selbst (Schlingen, Parallel-Arme) zählen NICHT, nur wie sie dargestellt sind."
  )
fi

# Diagnose-Ausschnitt: aus beiden Ständen dieselbe Bildstelle, als eigene
# Ansicht `ausschnitt-<ansicht>` mit derselben Referenz.
bilder_a=$a; bilder_b=$b
if [[ -n ${LOOK_AUSSCHNITT:-} ]]; then
  quelle=${LOOK_AUSSCHNITT%%:*}; box=${LOOK_AUSSCHNITT#*:}
  [[ -s $a/$quelle.png && -s $b/$quelle.png && $box =~ ^[0-9.]+,[0-9.]+,[0-9.]+,[0-9.]+$ ]] \
    || { echo "LOOK_AUSSCHNITT=$LOOK_AUSSCHNITT: Ansicht ohne PNG in A/B oder Box nicht x0,y0,x1,y1" >&2; exit 3; }
  bilder_a=$work/a; bilder_b=$work/b; mkdir -p "$bilder_a" "$bilder_b"
  for s in "${shots[@]}"; do
    name=${s%%|*}; cp "$a/$name.jpg" "$bilder_a/"; cp "$b/$name.jpg" "$bilder_b/"
  done
  for seite in a b; do
    src=$a; [[ $seite == b ]] && src=$b
    python3 - "$src/$quelle.png" "$work/$seite/ausschnitt-$quelle.jpg" "$box" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
x0, y0, x1, y1 = (float(v) for v in sys.argv[3].split(","))
w, h = im.size
crop = im.crop((round(x0 * w), round(y0 * h), round(x1 * w), round(y1 * h)))
crop.thumbnail((2048, 2048), Image.LANCZOS)
crop.save(sys.argv[2], quality=90)
PY
  done
  for s in "${shots[@]}"; do
    if [[ ${s%%|*} == "$quelle" ]]; then
      shots+=("ausschnitt-$quelle|$(cut -d'|' -f2 <<<"$s")|Beide Kandidaten zeigen denselben vergrößerten Ausschnitt; die Referenz zeigt das ganze Zielbild. $(cut -d'|' -f3 <<<"$s")")
    fi
  done
fi

prompt() { cat <<P
Du bewertest Bilder aus einem Landschafts-Simulationsspiel (Vogelperspektive,
Erosion, Flüsse). Bild 1 ist die REFERENZ: ein aufgehübschtes Zielbild.
Bild 2 ist Kandidat X, Bild 3 ist Kandidat Y. Beide sind echte Spielbilder
aus derselben Kamera und derselben Welt; sie unterscheiden sich nur in der
Darstellung.

Frage: Welcher Kandidat ist als GESAMTBILD besser, gemessen am Stil der
REFERENZ (Bildwirkung und Darstellungsqualität)? Achte vor allem auf:
- Wasser: liegt es als Wasserkörper IM Gelände (Bett, Ufer, Tiefe), oder als
  flaches Band darauf bzw. darüber?
- Wald als glaubwürdige Flächen mit Lichtungen statt gleichförmigem Muster.
- Fels, Hänge und Schnee mit Struktur statt glatter Knete bzw. Zuckerguss.
- Küste, Strand, Flachwasser, Licht, Tiefenstaffelung und Atmosphäre.
$1
Bewerte nicht Schärfe-Artefakte der Referenz, Wolkenpositionen oder
Kleinigkeiten unter 1 % der Bildfläche. Siehst du keinen klaren, auf den
ersten Blick erkennbaren Unterschied in diesen Punkten, urteile GLEICH.

Begründe in höchstens drei Sätzen mit einer Stelle, die man im Bild SIEHT
(wo im Bild, was dort anders aussieht). Als LETZTE Zeile genau eine dieser
Zeilen:
URTEIL: X
URTEIL: Y
URTEIL: GLEICH
P
}

# Der Bewerter ist ein Agent mit Shell: Er hat gemessen Verzeichnisse
# gelistet und die Aufnahmen unter ihrem echten Pfad (…/base/…, …/it02/…)
# geöffnet, der Vergleich war dann nicht blind. Deshalb bekommt jedes Urteil
# einen eigenen Ordner mit neutralen Kopien (ref/x/y.jpg); die Zuordnung
# (.a_is) und die Ausgaben liegen außerhalb davon in $meta.
judge_one() { # judge ref x y outfile promptfile
  local d; d=$(mktemp -d "$work/j.XXXXXX")
  cp "$2" "$d/ref.jpg"; cp "$3" "$d/x.jpg"; cp "$4" "$d/y.jpg"
  set -- "$1" "$d/ref.jpg" "$d/x.jpg" "$d/y.jpg" "$5" "$6"
  case $1 in
    deepseek) (cd "$d" && opencode run --archived -m "$deepseek_model" \
             -f "$2" -f "$3" -f "$4" "$(cat "$6")" >"$5" 2>&1) ;;
    sipgate) python3 "$here/sipgate_judge.py" "$sipgate_model" "$6" "$5" "$2" "$3" "$4" ;;
    # Claude liest die Bilder selbst (nur das Lese-Werkzeug), Bild 1–3 wie
    # bei den anderen Bewertern.
    fable) (cd "$d" && claude -p --model "$fable_model" --allowedTools Read --output-format text \
             "Die drei Bilder liegen im Arbeitsordner: ref.jpg ist Bild 1, x.jpg ist Bild 2, y.jpg ist Bild 3. Lies alle drei mit dem Read-Werkzeug.

$(cat "$6")" >"$5" 2>&1) ;;
    sol) codex exec --skip-git-repo-check --ephemeral -s read-only -m "$sol_model" \
             -i "$2" -i "$3" -i "$4" -o "$5" - <"$6" >/dev/null 2>&1 ;;
    codex) codex exec --skip-git-repo-check --ephemeral -s read-only \
             -i "$2" -i "$3" -i "$4" -o "$5" - <"$6" >/dev/null 2>&1 ;;
    codex-high) codex exec --skip-git-repo-check --ephemeral -s read-only \
             -c model_reasoning_effort=high \
             -i "$2" -i "$3" -i "$4" -o "$5" - <"$6" >/dev/null 2>&1 ;;
    *) echo "unbekannter Bewerter $1" >&2; return 1 ;;
  esac
}

# Ausgeglichene Reihenfolge je Ansicht und Bewerter: die Hälfte der Läufe
# mit A als X, die andere mit A als Y, gemischt (Fisher-Yates).
# `reihenfolge <anzahl X> <anzahl>`: so viele X, Rest Y.
reihenfolge() {
  local -a r=(); local i j t
  for ((i = 0; i < $2; i++)); do if ((i < $1)); then r+=(X); else r+=(Y); fi; done
  for ((i = $2 - 1; i > 0; i--)); do
    j=$((RANDOM % (i + 1))); t=${r[i]}; r[i]=${r[j]}; r[j]=$t
  done
  echo "${r[@]}"
}

# Legt je Ansicht und Bewerter die fehlenden `.a_is` an, bevor ein Urteil
# startet; vorhandene (auch aus einem abgebrochenen Aufruf) bleiben, und die
# neuen ergänzen sie wieder zur Hälfte-Hälfte. Bei ungerader Laufzahl rundet
# jeder zweite Bewerter auf (`ziel_x`): `auswertung.py` prüft die Balance je
# Ansicht über alle Bewerter zusammen, mit Abrunden bei allen stünde es bei
# zwei Bewertern und 5 Läufen 4 X gegen 6 Y (UNVOLLSTAENDIG).
ergaenze_reihenfolge() { # ansicht bewerter ziel_x
  local r x=0 f; local -a fehlend=() folge=()
  for r in $(seq 1 "$runs"); do
    f=$meta/$1.$2.$r.a_is
    if [[ -s $f ]]; then [[ $(cat "$f") == X ]] && x=$((x + 1)); else fehlend+=("$r"); fi
  done
  ((${#fehlend[@]} > 0)) || return 0
  x=$(($3 - x)); ((x < 0)) && x=0; ((x > ${#fehlend[@]})) && x=${#fehlend[@]}
  read -r -a folge <<<"$(reihenfolge "$x" "${#fehlend[@]}")"
  for r in "${!fehlend[@]}"; do echo "${folge[r]}" >"$meta/$1.$2.${fehlend[r]}.a_is"; done
}

kopf=$(
  echo "bewerter=$judges"
  [[ " $judges " == *" deepseek "* ]] && echo "deepseek=$deepseek_model"
  [[ $judges == *fable* ]] && echo "fable=$fable_model"
  [[ $judges == *sipgate* ]] && echo "sipgate=$sipgate_model"
  [[ $judges == *sol* ]] && echo "sol=$sol_model"
  echo "laeufe=$runs"
  echo "regel=${LOOK_HAUPT:-gesamt}"
  echo "a=$a"
  echo "b=$b"
  # Aufnahme-Stand (Commit, Zeit aus shots.sh): ein neu aufgenommener Ordner
  # unter demselben Pfad ist ein anderes Bildpaar.
  echo "a_stand=$(tr '\n' ' ' 2>/dev/null <"$a/stand.txt" || echo -)"
  echo "b_stand=$(tr '\n' ' ' 2>/dev/null <"$b/stand.txt" || echo -)"
  echo "ausschnitt=${LOOK_AUSSCHNITT:-}"
)
# Gültige Urteile eines früheren Aufrufs mit demselben LOOK_URTEILE bleiben,
# aber nur für dasselbe Bildpaar (Pfad, Aufnahme-Stand, Ausschnitt) mit
# denselben Bewertern und Läufen: sonst gäbe ein wiederverwendeter Ordner das
# Ergebnis des alten Paars aus. Die Regel darf abweichen (nachträglich anders
# auswerten).
if [[ -s $meta/bewerter.txt ]] \
  && [[ $(grep -v '^regel=' "$meta/bewerter.txt") != "$(grep -v '^regel=' <<<"$kopf")" ]]; then
  echo "LOOK_URTEILE=$meta gehört zu einem anderen Aufruf (bewerter.txt weicht ab):" >&2
  diff <(grep -v '^regel=' "$meta/bewerter.txt") <(grep -v '^regel=' <<<"$kopf") >&2
  exit 3
fi
python3 "$auswertung" einsammeln "$meta" >"$meta/stimmen.tsv"
gueltig() { awk -F'\t' -v t="$1" 'NR > 1 && $1 "." $2 "." $3 == t && $5 != "-" { f = 1 } END { exit !f }' "$meta/stimmen.tsv"; }

echo "$kopf" >"$meta/bewerter.txt"

jobs_=()
for s in "${shots[@]}"; do
  IFS='|' read -r name ref extra <<<"$s"
  prompt "$extra" >"$meta/$name.prompt"
  k=0
  for j in $judges; do
    ergaenze_reihenfolge "$name" "$j" $(((runs + k % 2) / 2)); k=$((k + 1))
    for r in $(seq 1 "$runs"); do
      tag=$name.$j.$r
      if gueltig "$tag"; then continue; fi
      if [[ $(cat "$meta/$tag.a_is") == X ]]; then x=$bilder_a; y=$bilder_b; else x=$bilder_b; y=$bilder_a; fi
      rm -f "$meta/$tag.out"
      while (( $(jobs -rp | wc -l) >= ${LOOK_PARALLEL:-8} )); do sleep 1; done
      judge_one "$j" "$refs/$ref" "$x/$name.jpg" "$y/$name.jpg" \
        "$meta/$tag.out" "$meta/$name.prompt" &
      jobs_+=($!)
    done
  done
done
for p in ${jobs_[@]+"${jobs_[@]}"}; do wait "$p" || true; done

python3 "$auswertung" einsammeln "$meta" >"$meta/stimmen.tsv"
tail -n +2 "$meta/stimmen.tsv" | while IFS=$'\t' read -r ansicht j r a_ist urteil; do
  tag=$ansicht.$j.$r
  if [[ $urteil == - ]]; then echo "$tag: kein Urteil"; continue; fi
  if [[ $urteil == GLEICH ]]; then w=GLEICH; elif [[ $urteil == "$a_ist" ]]; then w=A; else w=B; fi
  echo "$tag: $w — $(grep -v 'URTEIL' "$meta/$tag.out" | tr '\n' ' ' | cut -c1-240)"
done | tee "$meta/zeilen.txt"
echo "Rohurteile: $meta"
case ${LOOK_HAUPT:-} in
  "") regel=(--gesamt) ;;
  irgendeine) regel=(--irgendeine) ;;
  *) regel=(--haupt "$LOOK_HAUPT") ;;
esac
python3 "$auswertung" stimmen "$meta/stimmen.tsv" "${regel[@]}" --laeufe "$((runs * $(wc -w <<<"$judges")))" | tee "$meta/auswertung.txt"
exit "${PIPESTATUS[0]}"
