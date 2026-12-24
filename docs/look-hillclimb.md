# Visueller Hill-Climber

Ziel: Das Spiel soll aussehen wie die aufgehübschten Spielbilder in
`docs/references/zielbild/` (d, e, f; Rollen im README dort). Die 49
Proxy-Punkte aus #174 waren erfüllt, das Bild trotzdem nicht. Dieser
Kletterer misst deshalb direkt das Bild: ein Bewertungsmodell vergleicht
blind zwei Stände gegen die Referenz.

> **Stand 2026-12-24: Der Kletterer steht still.** Dies ist das Protokoll aus der Godot-Zeit. Ihre
> Aufnahme-Skripte (`shots.sh`, `runde.sh`, `zeitraffer-video.sh`, `tree-flight.sh`) starteten Godot
> und liegen nur noch in `e6439904`. Für `riversim` gibt es keinen Ersatz.
>
> - **Es fehlt** ein Satz mit `diorama.jpg`, `tal.jpg`, `nah.jpg` (2048 px breit) und einer
>   `bedingungen.txt`. Ohne sie bricht `judge.sh` vor dem ersten Urteil mit Exit 3 ab. Blinder
>   Paarvergleich, Eichung und Abschlussprüfung aus #341 sind damit nicht möglich.
> - **Es geht weiter:** Bilder derselben drei Kameras rendert
>   `experiments/river-renderer/scripts/shots.sh` (als `rust-<ansicht>.png`), `rr side` legt zwei
>   nebeneinander, `rr flicker` und `rr steady` messen Flimmern. Ein Urteil fällt der Eigner am Bild.
> - **CI:** Der Job `hill-climber` prüft nur die Auswertung an gespeicherten Stimmen. Er ist grün,
>   obwohl niemand mehr aufnehmen kann.
> - **Wiederbeleben (nicht erprobt):** diese Bilder umbenennen und verkleinern, je Satz eine
>   `bedingungen.txt` mit `satz=standard`, Rechner, Bildgröße und interner Auflösung schreiben, dann
>   neu eichen. Alte Urteile gelten für Godot-Bilder und taugen nicht als Vergleich.

## Werkzeuge

```sh
scripts/look/shots.sh <ordner> [game-ordner]     # 3 Aufnahmen: diorama, tal, nah (~1 min)
scripts/look/judge.sh <A-ordner> <B-ordner> [10] # blinder Paarvergleich, 10 Läufe je Aufnahme (~5 min)
scripts/look/runde.sh stand|eichen|vergleich|abschluss|bildzeit …  # eine Runde (#341)
scripts/look/auswertung.py stimmen|einsammeln|bedingungen …        # Auswertung, von judge.sh gerufen
python3 -m unittest discover -s scripts/look/tests                 # Tests der Auswertung
```

`runde.sh` ist der dokumentierte Aufruf einer Runde und ruft nur die
vorhandenen Skripte (`shots.sh`, `judge.sh`, `timelapse-timing.sh`,
`graphics-matrix.sh`); Kopf dort. Alle Pfade ABSOLUT.

`judge.sh` legt die Reihenfolge ausgeglichen fest (je Ansicht ist A in der
Hälfte der Läufe X), erlaubt „GLEICH“ und druckt je Ansicht
`ANSICHT <name> A a B b GLEICH g FEHLT f -> A|B|UNENTSCHIEDEN|UNVOLLSTAENDIG`,
die bisherige Gesamtregel (`GESAMTREGEL …`) und als letzte Zeile
`ENTSCHEIDUNG B_BEHALTEN`, `VERWERFEN` oder `UNVOLLSTAENDIG` (Exit 0, 1, 2).
Fehlt ein Urteil (Bewerter abgestürzt, HTTP-Fehler, keine exakte letzte
Zeile `URTEIL: X|Y|GLEICH`), ist die Ansicht `UNVOLLSTAENDIG`: derselbe
Aufruf mit demselben `LOOK_URTEILE`-Ordner holt NUR die fehlenden Urteile
in derselben Reihenfolge nach; gültige Urteile, auch verlorene, werden nie
neu gewürfelt. Fehlende Urteile zählen nie als Freigabe.

Gleiche Bedingungen: `shots.sh` schreibt neben die Bilder `bedingungen.txt`
(Rechner, Godot-Version, Startweg #260, Satz und je Ansicht Treiber,
Renderer, Bildgröße, Qualitätsstufe, Skalierungsfaktor und -verfahren aus
der Zeile `RS_SHOT_BEDINGUNGEN`, die `Main.gd` bzw. `Flusstal.gd` beim
Speichern druckt). `judge.sh` vergleicht beide Dateien vorab und bricht bei
jeder Abweichung mit Exit 3 ab.

### Regel je Ansicht (seit #341, 2026-12-20)

Je Ansicht 10 Urteile, fünf je Reihenfolge. Eine Ansicht geht an B bei
mindestens 4 Stimmen Vorsprung und höchstens 2 Stimmen für A (an A
gespiegelt), sonst `UNENTSCHIEDEN`. Wählbar über `LOOK_HAUPT`:

- `LOOK_HAUPT=<ansicht>` (je Versuch, vorher benannt): B steigt auf, wenn
  die Hauptansicht an B geht und keine Ansicht an A. Danach die technische
  Prüfung (unten); erst dann ist B das neue A.
- `LOOK_HAUPT=irgendeine` (Abschluss): mindestens eine Ansicht an B, keine
  an A.
- ohne `LOOK_HAUPT`: die bisherige Gesamtregel (nächster Abschnitt). Sie
  wird bei jeder Regel als `GESAMTREGEL` mit ausgegeben.

`LOOK_AUSSCHNITT=<ansicht>:x0,y0,x1,y1` bewertet zusätzlich einen vorab
festgelegten Ausschnitt als `ausschnitt-<ansicht>`; er steht als
`DIAGNOSE` in der Ausgabe und zählt für keine Regel.

Warum je Ansicht: Unter der Gesamtregel gewinnt eine Änderung, die nur eine
Ansicht sichtbar verbessert (die anderen GLEICH), nie, weil 20 GLEICH-
Urteile den Vorsprung von 10 Stimmen unerreichbar machen. Gemessen in #341:
Versuch 4 (Fels grau) `tal` A 1 B 5, sonst GLEICH, Gesamtregel A 2 B 5
GLEICH 23 → verworfen, neue Regel → behalten (Logbuch § #341).

### Bisherige Gesamtregel (2026-11-20 bis #341, weiter wählbar)

Gewertet wird über 30 Urteile (10 Läufe je Aufnahme, als ein Durchgang mit
10 oder zwei mit je 5). Behalten heißt:

- B − A beträgt mindestens 1/3 aller Urteile (≥ 10 von 30),
- A gewinnt höchstens 1/5 der Urteile (≤ 6 von 30),
- in keiner Aufnahme stehen mehr A- als B-Stimmen.

„GLEICH“ zählt damit nicht mehr gegen B. Bis 2026-11-20 galt „B ≥ 2/3 und
A ≤ 1/9“; das verwarf gemessen auch kleine echte Verbesserungen (Eichzeile
`performance` gegen `balanced`: 1 bis 4 A-Stimmen von 15), und in den
Totalen ist GLEICH für eine Änderung an 8 px breiten Flüssen das erwartbare
Urteil. Nacheichung der neuen Regel: derselbe Stand zweimal gerendert
0/0/30 (verworfen ✓); `performance` gegen `balanced` aus den alten Läufen
5/10/15 (verworfen, wie bisher); heute gegen Referenz und weichgezeichnet
gegen heute bleiben behalten. Die Urteile der Iterationen 1 bis 12 kippen
unter der neuen Regel nicht.

Die Bildrate darf seitdem bis zu 4 % schlechter sein als der
Vergleichsstand (Mittel); das lässt sich später zurückholen.

## Eichung (2026-11-18)

Standard-Bewerter: DeepSeek V4.1 Flash über opencode (kostenlos, ~4 s je
Urteil, liest Bilder). Je Zeile 3 Läufe × 3 Aufnahmen, wo nicht anders
angegeben.

| A gegen B | Erwartet | DeepSeek A/B/GLEICH | Entscheidung | GPT-6.1 Sol zum Vergleich |
| --- | --- | --- | --- | --- |
| heute gegen Referenzbilder | B klar | 0/8/1 | behalten ✓ | 0/9/0 |
| weichgezeichnet + entsättigt gegen heute | B klar | 0/7/2 | behalten ✓ | 0/7/2 |
| derselbe Stand zweimal gerendert, beide Reihenfolgen | Rauschen | 0/0/9 (5 Läufe: 0/0/15) | verworfen ✓ | 0/0/9 |
| `RS_QUALITY=performance` gegen `balanced` | B, kleiner echter Unterschied | 2/5/2; 5 Läufe: 4/6/5 und 1/4/10 | verworfen ✗ | 0/9/0 |

Lesart: DeepSeek trennt Rauschen sicher von klaren Verbesserungen, sieht
aber KLEINE echte Unterschiede nicht zuverlässig. Er verwirft also eher
zu viel als zu wenig (konservativ). Folgen für den Ablauf:

- Hypothesen so zuschneiden, dass ihre Wirkung im Bild deutlich ist;
  kleine Feinschliff-Schritte bündeln, bis sie sichtbar sind.
- Bei knappem Verwerfen (B ≥ 4 und A ≤ 1) einen zweiten Bewerter eines
  anderen Herstellers befragen, z. B. Gemini 4 Hydrogen als T3-Subagent
  (`delegate_task`, Bildpfade im Brief, derselbe Prompt wie in
  `judge.sh`). GPT-Modelle stehen derzeit nicht zur Verfügung (Limit).
- Ohne „GLEICH“ (erzwungene Wahl) ging der Rausch-Fall mit GPT 6:3 aus;
  die Regel hätte Rauschen in rund einem Viertel der Fälle behalten.
  Neue Bewerter oder ein geänderter Prompt werden vor dem Einsatz mit
  dieser Tabelle neu geeicht.

Nachtrag 2026-11-19: DeepSeek läuft über opencode als Agent mit Shell und
hat in mehreren Urteilen Verzeichnisse gelistet und die Aufnahmen unter
ihrem echten Pfad geöffnet (`…/base/…`, `…/it02/…`); der Vergleich war
dort nicht blind. `judge.sh` gibt seitdem jedem Urteil einen eigenen Ordner
mit neutralen Kopien (`ref.jpg`, `x.jpg`, `y.jpg`). Nacheichung damit:
derselbe Stand zweimal gerendert 0/0/9 (verworfen ✓). Beide Skripte
brauchen ABSOLUTE Pfade. `shots.sh` weckt den Bildschirm und hält ihn wach
(`caffeinate`): bei schlafendem Bildschirm drosselt macOS das Fenster, eine
Aufnahme dauerte dann 16 min statt 20 s, der Bildraten-A/B wird unbrauchbar.

## Eichung (2026-12-20, #341)

Neu geeicht, weil Prompt und Regel neu sind (`scripts/look/runde.sh eichen
<stand>` am Start 1894853f): Bewerter DeepSeek V4.1 Flash
(`sipgate/deepseek-ai/DeepSeek-V4.1-Flash-1017#high`) über opencode,
Prompt wie in `judge.sh` (Gesamtbild im Stil der Referenz, Begründung mit
einer sichtbaren Stelle, letzte Zeile `URTEIL: X|Y|GLEICH`), Regel je
Ansicht mit `LOOK_HAUPT=irgendeine`, 10 Urteile je Ansicht.

| A gegen B | Erwartet | diorama | tal | nah | Ergebnis |
| --- | --- | --- | --- | --- | --- |
| derselbe Stand zweimal aufgenommen | kein Sieger | 0/0/10 | 0/0/10 | 0/0/10 | `EICHUNG RAUSCHEN OK` |
| weichgezeichnet + entsättigt gegen Original | B in jeder Ansicht | 0/10/0 | 0/10/0 | 0/10/0 | `EICHUNG TRENNSCHAERFE OK` |

Zwei Urteile der Rauschzeile endeten mit `URTEIL: GLEICH` am Ende eines
Absatzes statt als eigene Zeile; sie zählten als fehlend und wurden
nachgeholt (nicht neu gewürfelt).

Beobachtet, nicht behoben: DeepSeek arbeitet über opencode als Agent mit
Shell. In vielen Urteilen listet er den Ordner, schneidet Ausschnitte aus
und rechnet Pixel-Differenzen in Python, bevor er urteilt. Blind bleibt er
(neutrale Kopien `ref/x/y.jpg`), aber die Anfragen werden groß: mit 30
Urteilen gleichzeitig antwortete der Anbieter bei rund einem Drittel mit
HTTP 500. `LOOK_PARALLEL` (Standard 8) begrenzt das; die übrigen Ausfälle
holt ein zweiter Aufruf nach.

## Ablauf einer Runde (seit #341)

Höchstens 6 Versuche oder 3 Gewinne je Runde. `L` ist ein Ordner außerhalb
des Repos (z. B. `.tools/look-<issue>/`, gitignoriert), alle Pfade absolut.

1. Start sichern und Bewerter prüfen:
   `scripts/build.sh release`, Godot-Import, dann
   `scripts/look/runde.sh stand $L/start` und
   `scripts/look/runde.sh eichen $L/start` (beide `EICHUNG … OK`, sonst
   nicht klettern). Aufnahmen neben die Vorbilder legen
   (`scripts/look/kontaktbogen.py`), selbst ansehen, die drei größten
   Lücken mit Ort und vermuteter Ursache notieren, mit dem stärksten Hebel
   anfangen.
2. Je Versuch EINE Hypothese, aufgeschrieben VOR der Änderung (`$L/versuchN.txt`:
   Hypothese, Hauptansicht, was leiden könnte). Vorschauen mit
   `scripts/look/shots.sh <scratch>` sind erlaubt und werden als Nachtrag
   vermerkt, sie werden nicht bewertet.
3. `scripts/look/runde.sh stand $L/vN` und
   `scripts/look/runde.sh vergleich $L/<A> $L/vN <hauptansicht>`; bei
   `UNVOLLSTAENDIG` denselben Aufruf wiederholen. Begründungen lesen
   (`$L/vN/urteile-<A>/*.out`, letzte Absätze).
4. `B_BEHALTEN` → technische Prüfung, alle grün, sonst verwerfen:
   - Bildzeit `scripts/look/runde.sh bildzeit $L/<A> $L/vN` (interleaved,
     maximiert, 3456×2104, `balanced` 0,67): Mittel und p95, p95 ≤ 33,3 ms,
   - Flimmern/Sprünge/schwebendes Wasser/verlorene Flüsse:
     `scripts/look/zeitraffer-video.sh` je Stand und
     `scripts/look/flimmern.py`, Kamerafahrt `scripts/look/tree-flight.sh`,
   - SimCore-Pflichtsuite und Godot-Vertragstests (AGENTS.md § Befehle),
     `simperf --hash` unverändert, wenn die Physik nicht Gegenstand ist.
   Dann ist vN das neue A. Sonst nur den eigenen Versuch zurücknehmen.
5. Nach 3 Fehlschlägen am selben Problem: Ursache und strukturelle
   Alternative ins Logbuch, das Problem ruht für diese Runde.
6. Abschluss: `scripts/look/runde.sh abschluss $L/start $L/<bester>` —
   drei Vollbilder und die vier Vergleichswelten aus
   `scripts/graphics-matrix.sh` (Seed 42 @ 20.000, Seed 20 @ 100.000, je
   Übersicht und Detail; beim Optimieren außen vor). Je Satz mindestens eine
   Ansicht an B, keine an A. Rückschritte offen berichten.
7. An den Eigner: Kontaktbögen `LOOK_LABELS="Start,bester Stand"
   scripts/look/kontaktbogen.py $L/start/shots $L/<bester>/shots <ziel>`,
   Vergleichswelten, kurzer Vorher/Nachher-Clip, größte verbleibende
   Schwäche. Erst die Bilder, dann die Modellurteile; nach einer Schulnote
   und dem Haupthindernis zu 2+ fragen. Stimmen nie in Noten umrechnen.

Logbuch je Versuch (`docs/look-hillclimb-log.md`): Hypothese, Stand
(Commit oder Patch), Stimmen je Ansicht, Bildbeleg, Bildzeiten,
Entscheidung, Schluss.

### Nächste Runde

Ausgangsstand ist der Commit mit dem Ergebnis von #341 auf `main`:

```sh
R="$(git rev-parse --show-toplevel)"          # absoluter Repo-Pfad
L="$R/.tools/look-$(date +%Y%m%d)"            # Ordner der Runde, gitignoriert
export GODOT="$R/.tools/godot-macos/Godot.app/Contents/MacOS/Godot"   # Linux: "$("$R"/scripts/fetch-godot.sh)"
"$R"/scripts/build.sh release
"$GODOT" --headless --path "$R/game" --import
"$R"/scripts/look/runde.sh stand "$L/start"
"$R"/scripts/look/runde.sh eichen "$L/start"
# je Versuch N: Hypothese nach "$L/versuchN.txt", ändern, dann
"$R"/scripts/look/runde.sh stand "$L/vN"
"$R"/scripts/look/runde.sh vergleich "$L/start" "$L/vN" diorama   # A = bisheriger Sieger
"$R"/scripts/look/runde.sh bildzeit "$L/start" "$L/vN"            # nur bei B_BEHALTEN
# Ende:
"$R"/scripts/look/runde.sh abschluss "$L/start" "$L/<bester>"
```

Offene Hebel nach #341 (Logbuch § #341, Abschluss): Hänge im Diorama als
glatter Filz ohne Tupfen aus Einzelbäumen und Büschen (Hauptansicht
`diorama`); Licht nur noch strukturell (tiefe Sonne mit Belichtungsausgleich,
ohne Talnebel über der Flussschlinge); grüne Bänke nur auf echten Wänden aus
dem Relief-Bake.

## Ablauf je Iteration (bis #341)

Die frühere Fassung, gültig für die Iterationen 1 bis 18 im Logbuch.

1. Vergleichsstand sichern: `cp -R game "$ALT/game"` (mit `bin/` und `.godot/`),
   Aufnahmen `scripts/look/shots.sh "$ALT/shots"`.
2. EINE Hypothese umsetzen (ein Problem, z. B. „Flussbett liegt nicht im
   Gelände“), bauen.
3. Harte Schranken, alle grün, sonst verwerfen:
   - SimCore-Pflichtsuite und die Godot-Vertragstests (AGENTS.md § Befehle),
   - Determinismus (`simperf --hash` unverändert, wenn die Physik nicht
     Gegenstand der Hypothese ist),
   - Bildrate höchstens 4 % schlechter (Mittel): Zeitraffer-A/B nach
     AGENTS.md (`scripts/timelapse-timing.sh "$ALT/game" game`, maximiert),
   - Wasser liegt nirgends sichtbar über dem Gelände (von Auge in `nah`;
     ein automatischer Wächter dafür fehlt noch).
4. `scripts/look/shots.sh neu` und `scripts/look/judge.sh "$ALT/shots" neu 10`
   (absolute Pfade; 10 Läufe je Aufnahme = die 30 Urteile der Regel).
5. `B_BEHALTEN` → committen (Nachricht nennt das Urteil `A x B y GLEICH z`).
   `UNVOLLSTAENDIG` → Vergleich neu fahren, nichts entscheiden.
   `VERWERFEN` → zurücksetzen, Begründungen der Urteile lesen, nächste
   Hypothese.
6. Drei verworfene Iterationen am selben Problem: nicht weiter an Reglern
   drehen, sondern strukturell eskalieren (s. Council).
7. Alle 5 behaltenen Iterationen: Kontaktbogen (alt | neu | Referenz je
   Aufnahme) an den Eigner, er hat das letzte Wort.

## Was der Bewerter nicht beurteilen darf

- Die Führung der Flussläufe (Schlingen, die sich fast schließen,
  Parallel-Arme, Lauf entlang der Küste). Das ist Physik, eigene Achse mit
  Sim-Kennzahlen, kein Bild-Ziel.
- Formen in `e-tal-kueste-schoen.jpg` (erfundene Fjordwände).

## Council

Im inneren Kreis NICHT: Der Council-Skill startet je Mitglied einen
vollen Agenten (Minuten, hohe Kosten) und vergibt absolute Noten
von 10, ohne Ziel zu kennen. Für die Ja/Nein-Entscheidung je Iteration
ist der blinde Paarvergleich schneller und gemessen trennscharf.

Verfügbare Modelle (Stand 2026-11-18): DeepSeek V4.1 Flash (Bilder) und
GLM 5.3 (keine Bilder) kostenlos, aber zeitweise geblockt; Sonnet 5.5 und
Gemini 4 Hydrogen nur sparsam, Nutzung im Blick behalten; GPT-Modelle
derzeit nicht (Limit). Alle sind auch als T3-Subagenten
(`delegate_task`) nutzbar.

Der Council lohnt sich an drei Stellen:

1. **Prüfpunkt alle 5 behaltenen Iterationen** (Modus Opinion): Diff plus
   Kontaktbogen. Er fängt, was ein einzelner Bewerter belohnt, obwohl es
   falsch ist: gemalte statt echte Tiefe, gebrochene Verträge, Kosten.
2. **Eskalation** nach drei Fehlschlägen am selben Problem: drei Hersteller
   liefern verschiedene strukturelle Vorschläge statt der vierten Variante
   desselben Reglers.
3. **Zweiter Bewerter gegen Goodhart**: Wer nur gegen EIN Modell klettert,
   optimiert dessen Geschmack. Am Prüfpunkt urteilt deshalb zusätzlich
   Gemini 4 Hydrogen (T3-Subagent) über alt gegen neu; widerspricht er
   DeepSeek deutlich, entscheidet der Eigner.

## Prompt für den Agenten

```
Führe eine Runde des visuellen Hill-Climbers nach docs/look-hillclimb.md
§ Ablauf einer Runde (scripts/look/runde.sh): Start sichern und eichen,
die drei größten Lücken selbst benennen, je Versuch eine vorher
aufgeschriebene Hypothese mit benannter Hauptansicht, Vergleich nach der
Regel je Ansicht, bei Gewinn die technische Prüfung. Höchstens 6 Versuche
oder 3 Gewinne; nach 3 Fehlschlägen am selben Problem Ursache und
strukturelle Alternative notieren und das Problem ruhen lassen.
Logbuch in docs/look-hillclimb-log.md. Am Ende Abschluss gegen den Start
samt Vergleichswelten, Kontaktbögen, Clip, Schwäche an mich; erst Bilder,
dann Urteile, nach Schulnote und Haupthindernis fragen.
```
