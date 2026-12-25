# Laufzeit des Sim-Schritts

Stand Dezember 2026: **51,40 ms je Schritt** auf dem M4 Max (n = 720, Produktions-Config, Seed 1337,
Median über 24 Blöcke aus XX, `simperf` selbst nennt den schnellsten Block), auf der Linux-VM mit 4 Kernen
rund 135 bis 145 ms.

Hier steht je Runde eine Zeile, auch für nächtliche Messläufe (`nightly-perf-*`), dazu jede verworfene
Variante mit Grund und Zahl. Rohtabellen, Fingerabdrücke und die Beschreibung der Änderung gehören in den PR. Die ausführlichen Protokolle bis zum
25.12.2026 zeigt `git show 9b200936:docs/perf-measurements.md`. Die Buchstaben und Nummern der Abschnitte
stammen von dort, weil Code und Dokumente darauf verweisen, und haben deshalb Lücken. Mit „Runde 3, 4, 5
und 7" sind dort und im Code die Abschnitte I, O, P und S gemeint. J, L, V (Bildzeit) und XXI stehen am
Ende unter „Aus der Godot-Fassung".

---

## A. Werkzeug

### `simperf` — headless Zeit-Harness

```sh
source ~/.local/share/swiftly/env.sh
export LD_LIBRARY_PATH="$(git rev-parse --show-toplevel)/.tools/swift-libs:${LD_LIBRARY_PATH:-}"
swift build -c release --package-path SimCore

SimCore/.build/release/simperf                      # Zeiten + Pass-Tabelle, dt = 100
SimCore/.build/release/simperf --repeat 3           # drei Messblöcke (s. u.)
SimCore/.build/release/simperf --dt 0.2 --steps 200 # Echtzeit-Takt statt Sprung
SimCore/.build/release/simperf --hash               # Bit-Identitäts-Fingerabdruck
SimCore/.build/release/simperf --no-profile         # Gegenprobe ohne Instrumentierung
```

Der Harness fährt die **Produktions-Konfiguration** — seit Issue #97 den
benannten Wert `SimConfig.production` selbst (`SimConfig()` plus
`hydraulicSkipWaterSpawns` und `meanderSpatialCutoffIndex`) statt eines
Nachbaus der zwei Schalter —, Seed 1337, **100 Schritte à
100 Jahre Einlauf**, danach die Messschritte. Gemessen wird also der
eingeschwungene Zustand, nicht der Kaltstart.

**Die Produktions-Config ja, ihr Einlauf nein.** Das Spiel lässt eine neue Welt
`SimConfig.productionSettleYears` lang einlaufen: 3000 Jahre in 1000-Jahr-Stücken, danach steht die Uhr
wieder auf 0. Der Harness läuft stattdessen über `--warmup` 100 × 100 Jahre ein, also 10.000 Jahre und
damit weiter. Der Einlauf des Spiels würde die Messwelt ändern und jede ältere Zahl in diesem Dokument
unvergleichbar machen. Ein Fingerabdruck aus `--hash` und einer aus dem Spiel gehören deshalb zu zwei
verschiedenen Welten und stimmen nie überein.

`n` und `world` sind im Harness KEINE Literale, sondern die Werte aus der Produktions-Config, derzeit
720/112,4789. Bis August 2026 waren es 832/130. Mit dieser Paarung sind die Abschnitte B, C, D, I und J, die
Heap-Zahlen in F und oben die Gegenprobe mit `--no-profile` gemessen. Wer sie nachrechnet, setzt BEIDE Schalter:

```sh
SimCore/.build/release/simperf --n 832 --world 130 --repeat 3
```

Nur EINEN der beiden zu setzen lehnt der Harness ab (Exit 2, Hinweis auf
stderr). Die halb umgestellte Paarung — alte Auflösung, neue Weltgröße — ergäbe
eine Zellgröße, die weder das Spiel noch irgendeine Messreihe je gefahren hat,
und sähe in der Kopfzeile trotzdem plausibel aus.

### `SimProfile` — Pass-Aufteilung

Auf dem Linux-Host gibt es kein `perf` und kein Instruments. Statt zu sampeln
setzt `Terrain.step()` (und `floodAndRoute`/`computeFlow`) **Marken** an den
Pass-Grenzen; `SimProfile` summiert die Spans. Standardmäßig aus — dann kostet
jede Marke einen Bool-Load.

Gegenprobe, dass die Instrumentierung nicht selbst misst, was sie messen soll
(Baseline-Stand, 30 × dt = 100):

| Lauf | ms/Schritt |
|---|---|
| mit Marken | 386,9 |
| `--no-profile` | 383,4 |

≈ 0,9 %, also innerhalb der Streuung der Maschine (s. u.).

### `--hash`: der Wächter für „Physik unverändert"

Der Wert ist `Terrain.fingerprint()` über das ganze Zustands-Inventar, nach Einlauf und Messschritten.
Gleicher Wert vor und nach der Änderung auf DERSELBEN Maschine heißt bit-identisch. Die Werte gehören in den
PR, nicht hierher, denn sie hängen an der System-libm. Zwei Brüche machen ältere Werte unvergleichbar: Vor
#78 (August 2026) hashte `--hash` nur acht Felder. Bis September 2026 generierte der Harness die Messwelt
zweimal, und der zweite Lauf startete mit dem Samen-Druck der ersten Vegetation. Davon sind auch die Zeiten
betroffen, weil die Vegetation an der Erosion hängt.

### Messhygiene auf der VM

Die Messmaschine hat 4 Kerne und streut **zwischen Prozessläufen** um ~5 %.
Innerhalb eines Laufs ist sie stabil, und weil die Simulation bit-identisch
bleibt, macht Block *N* in jeder Version exakt dieselbe Arbeit. Deshalb gilt für
jeden Vorher/Nachher-Vergleich: `--repeat 3`, **beide Stände in derselben
Sitzung**, blockweise vergleichen. Absolutzahlen aus verschiedenen Sitzungen
sind nicht vergleichbar (dieselbe Baseline maß je nach Tageszeit 374 … 387 ms).

---

## B. Erste Messrunde (August 2026, #43, PR #48): rund 41 % weniger

Linux-VM mit 4 Kernen, n = 832, world = 130, Seed 1337, beide Stände in einer Sitzung, in ms je Schritt:

| Lauf | vorher | nachher | Faktor |
| --- | ---: | ---: | ---: |
| 30 × dt = 100, Blöcke 1/2/3 | 426,1 / 439,7 / 432,4 | 258,0 / 250,7 / 258,2 | 1,70 |
| 200 × dt = 0,2 (Takt des Zeitraffers) | 400,4 | 241,0 | 1,66 |

Das Ziel, den Schritt zu halbieren, ist damit verfehlt. Je Pass, in ms und jeweils aus der
Sitzung der einzelnen Änderung: `capEndorheicBasins` 61,9 → 8,6,
`clearEndorheicBasins` 36,4 → 0,4, `applyUplift` 26,6 → 2,4, `outletIncision` 45,9 → 29,9,
`updateVegetation` 18,9 → 14,5, `braidPass` 17,0 → 12,2, `migrateMeander` 19,1 → 13,7, `meanderStamp`
20,2 → 17,4, `wavePass` 5,7 → 1,6, `updateIce` 12,0 → 9,0, `fillShallowPonds` 7,1 → 3,5.

**Der Schritt ist Fixkosten.** dt = 0,2 kostet fast dasselbe wie dt = 100. Mit `dt` skalieren nur
`Hydraulic.erode` (10,4 → 0,6 ms, die Tropfenzahl ist ∝ `dt`) und ein Teil von `updateIce`
(11,4 → 7,2 ms, Teilschritte). Der Zeitraffer macht viele winzige Schritte und zahlt jedes Mal den vollen
Preis. Wer ihn schneller will, muss an die Fixkosten.

---

## C. Das Muster hinter fast allen Zahlen

Der Löwenanteil steckte **nicht in der Arithmetik**, sondern in Bounds-, COW-
und Exklusivitätsprüfungen bei Zugriffen auf **Klassen-Properties** im
Zell-Loop — bei n = 832 gemessen ~40 Zyklen je Zugriff. Faustzahl aus dieser
Runde: eine Schleife `for k in 0..<count { feldA[k] = …; feldB[k] = … }` über
zwei oder mehr Klassen-Property-Arrays kostet ~9 ms **je Feld** und Schritt.
Über einen lokalen `withUnsafe*BufferPointer` ist dieselbe Schleife ein Memset
bzw. ein normaler Loop.

(Eine EINZELNE Feld-Schleife optimiert der Compiler selbst: er hebt die Prüfung
aus dem Loop. Deshalb brachte das Ersetzen von `for k … { qs[k] = 0 }` durch
`fill(&qs, 0)` gemessen nichts, das Ersetzen der Drei-Felder-Schleife in
`clearEndorheicBasins` dagegen 36 ms. Beide Formen sind trotzdem auf `fill`
umgestellt, damit die Absicht am Aufrufort steht.)

Zwei weitere wiederkehrende Posten:
- **`pow` im Zell-Loop.** Ein libm-`pow` je Zelle kostete in `outletIncision`
  ~16 ms/Schritt (Diagnose: mit einer Multiplikation statt `pow` fiel der Pass
  von 41 auf 25 ms). Wo das Argument sich während des Passes nicht ändert, lässt
  sich die Potenz parallel vorberechnen — gleiche Aufrufe, gleiche Argumente,
  bit-identisches Ergebnis.
- **Integer-Division.** `k % n` und `k / n` je Zelle sind bei 692k Zellen
  messbar; `j = k / n; i = k - j*n` halbiert sie, und wo nur „diagonal ja/nein"
  gebraucht wird, reicht die Index-Differenz.

---

## D. Was gemessen NICHT gewirkt hat

Wichtiger als die Treffer, damit die nächste Runde sie nicht wiederholt:

1. **4-ärer Heap-Pop mit entrollten Kind-Vergleichen.** Statt der Schleife über
   bis zu vier Kinder drei datenunabhängige Vergleiche. Gemessen **langsamer**:
   `priorityFlood` 57,1 → 61,3 ms. Verworfen.
2. **Software-Prefetch in `computeMFDArea`.** Die Schleife läuft über `order`,
   kennt ihre nächsten Zellindizes also lange im Voraus; ein Vorab-Lesen von
   `hf`/`area`/`h` mit Abstand 24 sollte die Latenz verstecken. Gemessen
   **langsamer**: 31,0 → 33,8 ms — die Out-of-Order-Maschine überlappt die
   Zugriffe bereits selbst. Verworfen.
3. **Array-Literale in Zell-Loops entrollen** (`for nb in [k-1, k+1, k-n, k+n]`
   in `wavePass`, `fillOxbows`, `plugOxbows`). Kein messbarer Unterschied — der
   Optimierer legt diese Literale auf den Stack. Verworfen (der Roh-Puffer-
   Umbau von `wavePass` blieb, der wirkte).
4. **`k / n` per Kehrwert-Multiplikation** (Granlund–Montgomery, exakte
   Ganzzahl-Arithmetik, also erlaubt) in `computeMFDArea`, `braidPass` und der
   Becken-Flutfüllung. A/B in einer Sitzung: kein belastbarer Unterschied
   (`computeMFDArea` 33,4 vs. 33,7 ms). Die Integer-Division steht offenbar
   nicht auf dem kritischen Pfad — die Out-of-Order-Maschine überlappt sie mit
   den Speicherzugriffen. Verworfen; `j = k/n; i = k − j*n` (EINE Division
   statt `%` und `/`) bleibt.
5. **`fillShallowPonds` und `updateRainWeight` auf Roh-Puffer.** Kein messbarer
   Gewinn (7,1 → 7,7 bzw. 4,2 → 4,2 ms) — beide sind von der
   Speicher-Latenz ihres Streu-Zugriffs bestimmt, nicht von der Prüfung.
   Hier verworfen, später doch übernommen: auf dem Mac sank `fillShallowPonds`
   damit von 2,65 auf 1,29 ms (I), `updateRainWeight` kam mit O.

---

## F. Grenzen unter Bit-Identität

Die drei teuersten seriellen Pässe laufen in `order`, der Zellreihenfolge aus `priorityFlood`:
`priorityFlood` selbst, `computeMFDArea` (sammelt Fläche stromab) und `outletIncision` (der Empfänger muss
vor der Zelle fertig sein). Zuletzt gemessen auf dem M4 Max bei n = 720: rund 15 ms (Q), 3,37 ms (S, also
noch vor X) und 2,39 ms (XVI).

**`priorityFlood` ist unter der Bit-Identitäts-Auflage praktisch ausgereizt.**
Gemessen (Instrumentierung des Heaps, 105 Floods): max. Heap-Größe 77 180
Einträge (1,2 MB), 929k Pushes je Flood, **1,17** Sift-Ebenen je Push und
**5,5** je Pop. Der Pass ist damit im Wesentlichen 692k × 5,5 Heap-Ebenen mit
Streu-Zugriff — Instruktions- und Latenz-gebunden, nicht durch Overhead
aufgebläht. Die bekannten Beschleunigungen sind allesamt
**Reihenfolge-ändernd** und deshalb hier ausgeschlossen:

- Priority-Flood + FIFO (Barnes et al., Alg. 2) verarbeitet gleich hohe Zellen
  in BFS- statt Heap-Reihenfolge,
- ein 8-ärer Heap ändert das Tie-Break zwischen gleichen Keys. (Die
  Kindergruppen des 4-ären auf Cache-Zeilen auszurichten, ändert es nicht, s. I.)

Beides ändert `order` und `floodParent` bei Gleichstand — und `order` bestimmt
die **Summationsreihenfolge** der Flächen-Akkumulation (`pa[r] += pa[k]`), also
die Rundung. Ein anderer Tie-Break ist damit keine „gleichwertige" Variante,
sondern eine andere Welt.

Dasselbe gilt für `computeMFDArea` und `outletIncision`: ihre Schleifen laufen
zwingend in `order`, jede Zelle greift auf 5–10 Felder an einer gestreuten
Adresse zu, und die Akkumulation ist eine echte Datenabhängigkeit. Was sich
ohne Reihenfolge-Änderung herausziehen ließ (die `pow`-Vorberechnung), ist
herausgezogen; Prefetch und der Wegfall der Integer-Division wurden gemessen
und brachten nichts (Abschnitt D).

Wer die Bit-Identität aufgibt, kann mit Priority-Flood + FIFO und einem breiteren Heap den größten Posten
geschätzt halbieren. Das ist eine Physik-Änderung mit eigener Kalibrier-Runde.

---

## I. Zweite Messrunde (August 2026, PR #70): 71,9 → 64,0 ms je Schritt

Gemessen auf einem Apple-Silicon-Mac, nicht auf der Linux-VM der Abschnitte B bis D. Vergleichbar sind mit
ihnen nur die Anteile, nicht die Zeiten.

### Messhygiene (Lehre dieser Runde)

Der Rechner lief unter Fremdlast (mehrere Agenten-Sitzungen, Lastmittel > 10).
Ein einzelner Vorher/Nachher-Lauf war damit wertlos: dieselbe Binärdatei streute
zwischen 69 und 108 ms, und eine Änderung wurde einmal als „langsamer"
verworfen, die tatsächlich half. Belastbar war erst dieses Verfahren:

1. beide Stände als **eigene Binärdateien** ablegen (`simperf.base`, `simperf.neu`),
2. **abwechselnd** messen (base, neu, base, neu …), je `--repeat 3`,
3. über 5 Paare vergleichen, Minimum UND Median ansehen.

Für einen einzelnen Pass ist die Pass-Tabelle das schärfere Werkzeug als die
Gesamtzeit: Fremdlast hebt alle Pässe gleichmäßig an, ein echter Gewinn zeigt
sich nur in der einen Zeile.

### Ergebnis

n = 832, Median aus 5 Paaren: 71,9 → 64,0 ms (−11,0 %), bit-identisch. Je Pass, in ms: `priorityFlood`
24,07 → 20,57, `computeMFDArea` 11,28 → 9,99, `outletIncision` 6,14 → 5,40, `meanderStamp` 4,69 → 2,92,
`capEndorheicBasins` 3,11 → 2,84, `braidPass` 2,97 → 2,21, `fillShallowPonds` 2,65 → 1,29.

### Was gewirkt hat

1. **`Terrain.Bed` — Roh-Puffer-Sicht auf `h`/`sed`/`rock` plus Eis-Maske**
   (−3,3 ms). Das Sample-Profil zeigte **4,5 % des Schritts in der
   Swift-Laufzeit selbst** (`swift_beginAccess`, `AccessSet::insert`,
   `SwiftTLSContext::get`, `swift_isUniquelyReferenced`) — reine
   Exklusivitäts- und COW-Buchhaltung. Sie steckte fast vollständig in
   `meanderStamp`, `fillShallowPonds`, `fillOxbows` und `braidPass`, also genau
   in den Pässen, die das Bett über die Klassen-Property adressieren mussten.
   Der Funnel `erodeCell`/`depositCell` hat dafür eine zweite Signatur bekommen
   — die zweite ausgeschriebene REGEL, die dabei
   entstand, war dagegen nie gemessen und ist seit Issue #81 wieder weg
   (Abschnitt K); `meanderStamp` ruft daneben `Terrain.bilinear` direkt
   auf demselben Zeiger, weil `bilinearH` `h` sonst ein zweites Mal öffnen würde.
   Mitgenommen: die `[k-1, k+1, k-n, k+n]`-Array-Literale in `fillOxbows` und
   `plugOxbows` waren eine Allokation JE Altarm-Knoten.
2. **Turnier statt serieller Kind-Abtastung im 4-ären Heap** (−3,5 ms auf
   `priorityFlood`, der größte Einzelposten der Runde). Die alte Schleife über
   die vier Kinder war eine reine Abhängigkeitskette aus drei Vergleichen; das
   Turnier (zwei Paare, dann das Finale) ist zwei Ebenen tief und lädt die vier
   Keys unabhängig. Weil alle Vergleiche strikt (`<`) bleiben, gewinnt bei
   Gleichstand weiterhin der kleinste Index — die Pop-Reihenfolge und damit
   `order` sind unverändert. **Das ist der Unterschied zu den in Abschnitt F
   ausgeschlossenen Heap-Varianten**: ein 8-ärer Heap ändert die STRUKTUR, das
   Turnier nur die Auswertungs-Reihenfolge derselben Vergleiche.
3. **Cache-Zeilen-Ausrichtung der Kindergruppe** (−0,3 ms). Die vier Kinder von
   `i` liegen auf 4i+1 … 4i+4, also auf Byte-Offset 64·i+16 — sie überspannten
   immer zwei Cache-Zeilen. Drei Einträge Vorlauf schieben sie auf 64·i+64.
   Ebenfalls reine Adress-Verschiebung, die Indizes bleiben dieselben.
4. **Kleineres.** Die Division im Gefälle läuft erst nach dem Vorzeichentest, denn höhere Nachbarn brauchen
   sie nicht (−0,6 ms). `fastmod` ersetzt `k / nn` für den Spaltenindex in `computeMFDArea` (−0,3 ms).
   `rainWeight.max()` lief über den langsamen allgemeinen Weg für Sequenzen, `outletIncision` lud `area[k]`
   unnötig für alle Zellen (zusammen rund 0,3 ms).

### Was gemessen NICHT gewirkt hat

- **Software-Prefetch in `computeMFDArea`** (Vorablesen von `hf`/`h`/`areaMFD`
  24 Iterationen voraus, über eine Senke gegen Wegoptimierung gesichert):
  10,8 → 11,3 ms. Die Schleife ist nicht so latenz-gebunden, wie sie aussieht;
  die zusätzlichen Ladebefehle kosten mehr, als das Vorablesen einspart.
- **Sortier-Schlüssel (Höhe, Zelle) inline in `capEndorheicBasins`** statt des
  Nachschlagens im Höhenfeld je Vergleich: 2,99 → 3,08 ms. Der Aufbau des
  Schlüssel-Arrays und die dickeren Elemente im Merge fressen den Gewinn.
- **`landHeightQuantiles` auf Roh-Puffern**: 65,0 → 65,4 ms. Die
  Array-Iteration mit `where` ist hier schon optimal; eine von außen
  eingefangene Zählvariable macht es zusätzlich schlechter (sie landet auf dem
  Stack statt im Register). Das betrifft nur den Zugriff in einem Thread, in
  Blöcken parallel zählen lohnte sich später (XX).

---

## K. Eine Bett-Regel statt zweier Fassungen (August 2026, #81): kostenlos

Abschnitt I hatte der Bett-Regel (erst Sediment abtragen, dann Fels, unter Eis nichts) eine zweite,
ausgeschriebene Fassung auf Roh-Puffern gegeben. Der gemessene Gewinn aus I kam aber von der offenen Sicht
`Terrain.Bed`, nicht von der zweiten Ausschreibung. Seit #81 steht die Regel einmal. Die Fassung über die
Klassen-Property öffnet die Sicht je Aufruf und reicht durch.

Gemessen sind 162,2 ms je Schritt vorher und 161,5 ms nachher (Linux-VM, Median aus 5 Paaren). Der alte Stand
allein streute von 158,7 bis 170,7 ms, das ist also kein Unterschied. Ohne Pinselstrich läuft nämlich kein
Pass der Produktion durch die Property-Fassung: Sie dient nur dem Testpfad `transportLimited` und den
Pinsel-Funktionen `applyDelta` und `applyRegenDelta`.

Aus demselben Grund belegt `simperf --hash` hier nichts. Verglichen ist der Fingerabdruck einer Welt, die
über `transportLimited` läuft: vorher und nachher gleich, mit einem absichtlich falschen Adapter anders.
Wer den Funnel wieder umbaut, holt sich den Messcode dafür zurück (`testChangedPathFingerprintDiagnostic` in
`git show 9b200936:SimCore/Tests/SimCoreTests/BedFunnel.swift`). Den Pinsel fährt er nicht.

---

## Runden seit Oktober 2026

Alle mit der Produktions-Config, n = 720, Seed 1337, und alle bit-identisch (eine Einschränkung steht bei
XVIII). Die Zeiten sind ms je Schritt, ohne Zusatz auf dem M4 Max, mit „VM" auf der Linux-VM mit 4 Kernen.
Alt und neu liefen im Wechsel. „8/8" heißt: In 8 von 8 Paaren war der neue Stand schneller. „Gepaart" ist der
Median der Differenzen je Paar. Zwei Bereiche in einer Zeile sind zwei A/B-Paare, meist mit getauschter
Reihenfolge.

Wo keine Schrittzeit steht, ist der Gewinn nur im Pass belegt. Zeilen nur mit „VM" sind nie auf dem Mac
gemessen. Bei VII, VIII (Hang), IX, X, XI, XIII, XIV, XVI und XVII war das Schritt-Minimum des neuen Stands in
mindestens einem der Paare höher.

Die Namen in Code-Schrift sind Pass-Marken aus `Terrain.step()`, `belt.*` gehört zum Mäandergürtel. D8 ist der
Abfluss zum steilsten Nachbarn, MFD der auf alle tieferen Nachbarn verteilte.

| § | Änderung | Commit, PR | vorher → nachher |
| --- | --- | --- | --- |
| M | Gürtel-Migration rechnet nur auf beweglichen Knoten | `7b7a8802`, #180 | `belt.migrate` 6,44 → 5,14, Schritt 64,25 → 62,80 (6/6) |
| N | MFD-Routen vorab in einem einzigen Parallelstart | `062c1a62`, #180 | `computeMFDArea` 7,115 → 5,010, Schritt 63,20 → 60,50 (8/8) |
| O | Abschnittsketten der Gürtel-Kopplung parallel, Roh-Puffer in Kopplung, Stempel, `channelCarve`, `updateRainWeight` (in D noch ohne Wirkung), `snowAreaFractions` und `landHeightQuantiles` (in I noch ohne Wirkung) | `09964414`, #180 | `belt.couple.segments` 1,14 → 0,49, `belt.couple.build` 1,16 → 1,08, `channelCarve` 1,27 → 1,15, `computeRain` 1,19 → 1,13 |
| P | Runde 5: Tropfen und Eis über Roh-Puffer | `4374045a`, `427c8689`, #180 | `Hydraulic.erode` 3,35 → 2,62, `updateIce` 5,48 → 4,07 |
| Q | Gürtel-Läufe mit getrennten Fenstern parallel | `0eb65bbc`, #180 | bewegliche Gürtel-Pässe 13,015 → 10,995, Schritt 58,1 → 57,15 (9/10, gepaart −1,35). Ziel waren −4 im Schritt |
| S | Runde 7: MFD-Route 256 → 104 Byte je Zelle (vorher rund 133 MB Schreib- und Leseverkehr je Schritt, obwohl die meisten Zellen Meer sind und keine Route brauchen). Die Vorprüfungen von Inzision, Braiding und Carve laufen parallel vorab | `b6d61e0f`, `79720047`, `251ea19d`, `965516f3`, #180 | `computeMFDArea` 4,37 → 3,37, `outletIncision` 3,56 → 2,73, `channelCarve` 1,28 → 0,45 (je 8/8), `braidPass` −0,10 (6/8), Schritt 58,65 → 55,45 (8/8, gepaart −3,25) |
| U | Potenz der Inzision nur für aktive Zellen | `de91afec`, #195 | VM: `outletIncision` 9,46 → 8,65 und 9,24 → 8,11 |
| V (Vegetation) | Box-Maximum zeilenweise, Makro-Steigung nur, wo eine Vegetations-Klasse sie braucht | `b2fde311`, #198 | VM: `updateVegetation` 9,48 → 8,07 und 9,77 → 8,20 |
| VI | Knotenhöhen in `BeltGeometry` gemerkt | `eee496f2`, #204 | VM: `belt.parallel` 45,82 → 40,38 und 45,52 → 38,50 |
| VII | Vorfilter im Braid-Pass gestrafft, Deckel-Puffer entfernt (4,15 MB) | `f7b6a909`, #197 | VM: `braidPass` 7,22 → 6,86 und 8,29 → 6,47 |
| VIII (Hang) | Hangdiffusion verwirft flache Zellen früh, rechnet den Fels-Faktor nur über Höhe 0,42 und behandelt den Kartenrand getrennt | `61223b10`, #203 | VM: `hillslopeDiffusion` 2,59 → 1,78 und 2,26 → 1,84 |
| VIII (Bett) | Eine Bett-Regel für alle Schreiber (#96) | `ce9c6672`, #206 | `outletIncision` 2,61 → 2,80–2,83 (ein Lauf vorher, zwei nachher). Bewusst bezahlt: Zellen unter Eis rechnen jetzt die Formel, erst die Regel verwirft das Ergebnis |
| IX | Suche nach dem Vorfluter auf flachen Puffern | `53966bc8`, #211 | VM: `belt.attach` 2,60 → 1,78 und 2,49 → 1,93 |
| X | MFD ohne ausgelagerte Vektor-Register, Route 104 → 96 Byte | `71c60f11`, #210 | VM: `computeMFDArea` gepaart −4,7 bis −9,5 bei einer Basis von 19,64 bis 24,04 (8/8) |
| ohne | `gridRound` statt `rounded()`, spart auf Linux einen glibc-Aufruf je Koordinate | `1dec2106`, #219 | VM: Gürtel-Stempel 52,77 → 40,26 und 49,18 → 42,81 |
| XI | D8 initialisiert die Fläche in der Empfängersuche | `0bf803e5`, #218 | `computeReceiversAndArea` gepaart −0,43 (3/3, Basis 1,82 bis 2,01) |
| XII | `dilateDamped` ohne Randprüfung für innere Zellen | `fa327a9c`, #215 | `updateVegetation` 2,58 → 2,51, Rauschen. Durch XVIII ersetzt |
| XIII | Vorfilter für Mäander-Durchbrüche und Roh-Puffer im Gürtel | `55c4bceb`, #228 | VM: `belt.parallel` 31,55 → 28,25 (6/6). M4 Max: 13,94 → 13,48 (5/6), Rauschen |
| XIV | D8 teilt für diagonale Nachbarn nur, wenn sie gewinnen können | `b9cc8380`, #227 | `computeReceiversAndArea` 1,90 → 1,65 (5/6). VM: Rauschen |
| XV | Konvexe Hüllen, getrennt für Lesen und Schreiben, und der längste Pfad zuerst | `259a5a8d`, #246 | `belt.parallel` 11,23 → 10,15 (8/8) |
| XVI | Der ganze Inzisionsterm steht in `incisionCoeff`, der Puffer `incisionKErode` entfällt (4,15 MB) | `28f54c05`, #226 | `outletIncision` 2,55 → 2,39 (6/6), Schritt-Minimum 53,7 → 54,1, Rauschen |
| XVII | Aktive Braid-Zellen parallel vorab berechnet und verdichtet | `b52dfa12`, #231 | `braidPass` 1,57 → 0,97 (3/3). VM: 6,34 → 3,30 mit einem Zwischenstand |
| XVIII | Ufer-Dilatation in zwei Achsen zerlegt. Bit-identisch nur ab `vegDispersalRadius` 0,5 (Produktion 2) | `c796ed00`, #229 | `updateVegetation` 2,54 → 1,96 (6/6), Gegenprobe 2,23 → 1,69 (4/4) |
| XIX | Feste Gürtel-Stempel parallel | `d28d6992`, #287 | `belt.fixedStamp` −0,29 und `belt.finishProfile` −0,21 von zusammen rund 2,5 (8/8), VM zusammen 7,30 → 3,85 (3/3) |
| XX | Höhen-Histogramm (`landHeightQuantiles`) in 16 Blöcken parallel | `1141235d`, #307 | `applyUplift` 0,53 → 0,39, `updateVegetation` 1,72 → 1,51 (8/8), Schritt 51,95 → 51,40, belegt nur in den Pässen |

### Verworfen

Zeiten wie oben in ms, ohne Zusatz auf dem M4 Max. In Klammern steht die Runde.

**Abfluss und Inzision**

- **Heap-Pop erst bis zum Blatt, dann zurück** (N): `priorityFlood` 15,635 → 18,790, in 6 von 6 Paaren
  langsamer. Auf flachen Flächen steigt er ab und über gleiche Keys wieder auf. Für dieselbe Reihenfolge muss
  er auch über gleiche Eltern steigen, sonst entsteht eine andere Welt.
- **MFD-Gewichte in Blöcken zu 32.768 Zellen** (N): 7,03 → 7,98. Als SIMD 6,965 → 9,690, in 6 von 6 Paaren
  langsamer.
- **Inzisionsfaktor vorab parallel** (N): Schritt 60,50 → 60,40, also Rauschen. In anderer Form kam er mit S
  und XVI.
- **D8-Schleife in Innen und Rand geteilt** (XIV): +0,04 gegenüber der Fassung nur mit der gesparten Division.
- **Inzision als Betrag statt als Zielhöhe schreiben** (VIII, Bett): `h − (h − hNew)` weicht in 29,4 % von
  20 Mio. Wertepaaren um die letzte Stelle ab. Deshalb gibt es `erodeCellTo`.

**Mäandergürtel**

- **`beltGeometry` in zwei Schleifen**, für alle und für bewegliche Knoten (O): `belt.stamp` 6,82 → 7,05, weil
  67 % der Knoten beweglich sind. Eine Falle dabei: `cum[i] − cum[i − 1]` weicht in der letzten Stelle von
  `dist(…)` ab und ergibt eine andere Welt.
- **Gleiche, gesättigte Querprofile aus einer Tabelle** (Q): Schritt gepaart +2,7 gegen die Fassung mit festen
  Ebenen (übernächster Punkt). **Geometrie und Mobilität in getrennten Schleifen** (Q): +0,45 gegen den Startstand.
- **Konvexe Hüllen statt Rechtecke um die Läufe** (Q): Schritt gepaart +0,55 gegen den Startstand. Über
  30 Schritte mit 1.072 Läufen waren 68,60 % der Laufpaare unabhängig. Konvexe Hüllen senken die überlappenden
  Paare von 5.860 auf 4.462, kosten aber mehr Planung. XV nimmt sie mit getrennten Abständen für Lesen und Schreiben wieder auf.
- **Läufe in festen Ebenen abarbeiten** (Q): bewegliche Gürtel-Pässe 11,700, mit dem übernommenen Plan 11,095.
  Dort wartet ein Lauf nur auf die Vorgänger, die er überlappt. Entschieden hat der Pass, der Schritt war mit
  dem Plan gepaart 0,6 langsamer. Weckt der Plan alle Arbeiter statt nur die mit freiem Lauf und nutzt die
  Tabelle von oben, gewinnt der Pass nichts (11,805 → 11,895), obwohl der Schritt gepaart 1,5 schneller war.
- **Geometrie, die der Zeitplan schon gebaut hat, im Arbeiter wiederverwenden** (R, nur auf dem Branch
  `t3/174-belt-perf`): `belt.parallel` gepaart −0,09 (9/16), Schritt −0,20 bei einer mittleren Hälfte von −3,00
  bis +0,40, also an der Messgrenze.
- **Weitere Versuche in R:** nur im Fenster der beweglichen Knoten rechnen ist kein Hebel, weil auf diesem
  Stand 93 % beweglich sind (bei O waren es 67 %). `applyBeltCutoffs` umgebaut: +0,05 bis +0,16. In `attachTributaries` erst nach der
  Breite filtern: +0,15, in 9 von 9 Paaren langsamer. Dort flache Arrays: +0,035, in 10 von 14 langsamer.
- **Eigene Hüllen für die unbewegten Oberläufe** (XV): `belt.parallel` −21 %, aber falsch. Beim Durchbruch
  verbindet die Sehne zwei Hüllen, und neue Knoten liegen in keiner. In EINER konvexen Hülle liegt jeder Knoten
  beweisbar.
- **Feste Stempel in Ebenen mit Barriere** (XIX): Rund 679 Läufe zerfallen in rund 59 Ebenen, der Gewinn ist
  klein. **Rechtecke mit Bereit-Liste ohne Heap** (#245): auf Linux schneller, auf dem M4 Max `belt.fixedStamp`
  +1,53 (+88 %) und Schritt +3,3 %, in 6 von 6 Paaren langsamer.
- **`gridRound` als bloßes `x + 0.5`** (#219): rundet 0,49999999999999994 fälschlich auf 1.

**Übrige Pässe**

- **Begrenzendes Rechteck um das Eis** (O): `updateIce` 7,34 → 6,13 (Mittel, 5 von 6 Runden schneller). Nicht
  übernommen, weil der Gletscher-Umbau die Teilschritte neu schrieb und eine eigene Begrenzung mitbrachte.
- **`dilateDamped` ohne Verzweigung** (#190, S): Linux −1,7, M4 Max nur −0,05 (6/8). Die entrollte Fassung XII
  kam hinein (langsamer Linux-Host −1,68 bis −2,42, M4 Max −0,07) und wich XVIII.
- **Der Rest des Vorschlags zu Runde 5** (P), aus dem Tropfen und Eis übernommen sind: Umbauten in Vegetation
  und Gürtel. `updateVegetation` 4,02 → 3,94, `belt.migrate`/`belt.stamp` 6,16/7,88 → 6,68/8,09. Für alles
  zusammen waren −2,95 im Schritt gemeldet, nachgemessen gepaart +0,8.
- **SIMD8-Felder je aktiver Braid-Zelle** statt skalarer Puffer (XVII): VM `braidPass` 3,77 statt 3,27.
- **Geprüft und nicht weiterverfolgt** (S): Die Flächen-Akkumulation in `computeReceiversAndArea` ist streng
  seriell. Eine Band-Maske für `wavePass` veraltet noch im Pass. Die Land-Mittel in `computeRain` brauchen eine
  feste Summationsreihenfolge. `applyUplift` lief schon parallel, den Rest brachte XX.

**Als PR gemessen und geschlossen**

Alle bit-identisch, der Schritt wurde nicht verlässlich schneller. Die Messreihen stehen in den PRs.

- **Becken-Suche blockweise vorab** (#286): VM `capEndorheicBasins` 2,40 → 1,73, Schritt nur in 1 von 3 Blöcken
  schneller.
- **Zubringer-Suche je Lauf parallel** (#308): VM `belt.attach` 1,52 → 0,69, Schritt im dritten Block langsamer.
- **Mäander-Migration ohne Heap-Speicher** (#188): VM `migrateMeander` 8,85 → 7,74, auf dem M4 Max
  `belt.parallel` +0,10, nur in 2 von 8 Paaren schneller.
- **MFD ohne Division für gerade Nachbarn** (#191): VM `computeMFDArea` 20,75 → 20,56, 19,98 → 20,23 und
  21,79 → 20,67, also Rauschen.
- **Inzisionsschritte in der Reihenfolge von `order` abgelegt** (#225): VM `outletIncision` −2,8 (3/3), Schritt
  nicht in jedem Block schneller.
- **Regen neben dem Flood rechnen** (#332): spart höchstens 2,8 im Schritt (rund 2 %), bräuchte aber eine Ausnahme
  von der Regel, nur über disjunkte Index-Bereiche zu parallelisieren. Vom Eigner abgelehnt.

### Lehren

- Unter wechselnder Last zählen die gepaarten Differenzen und die betroffenen Pass-Zeilen, nicht der Median des
  Schritts. Ein Gewinn im Pass ist nicht derselbe Gewinn im Schritt (P, Q).
- Ein Gewinn auf der VM gilt nicht von selbst auf dem Mac (XII, XIII, #245). Die Gegenmessung auf dem M4 Max
  gehört dazu.
- Aus `concurrentPerform` nie in Swift-Arrays schreiben, sondern je Zeile in Roh-Puffer, und danach seriell
  zusammenfassen (P).
- Für Bildzeiten die Zustände im selben Prozess umschalten. Getrennte Prozesse streuten um ±2 ms, sobald ein
  fremdes Godot die GPU teilte (XXI).

---

## T. Übergänge im Zeitraffer (Oktober 2026, #194)

Junge Flussabschnitte wachsen seither ein, verlassene versiegen, und der Wald weicht allmählich zurück. Im
Schritt sind das gepaart +0,15 ms (8 Paare), also Rauschen. Die Frame-Aufbereitung je Upload stieg von
30,2–31,2 auf 32,0–32,4 ms, mit Bau der Flussbänder von 34,9–36,1 auf 37,6–38,3 ms.

Verworfen ist die erste Fassung mit einem vollen Array `born` je Lauf: Schritt +0,4 ms (in 6 von 6 Paaren),
Upload 33,2–33,8 ms, mit Bau der Flussbänder 40,6–41,3 ms. Seither bleibt das Array mit den Geburtsjahren leer,
solange ein Lauf keinen jungen Knoten hat.

---

## XXII. Render-Code, den nur Godot las, entfernt (Dezember 2026, #408)

`rsb_prepare_frame` fiel auf dem M4 Max von 76,5 auf 46,2 ms (in allen 192 Paaren schneller, gepaart −30,5),
zusammen mit einem Schritt von 15 Jahren und dem Lesen der Felder von 119,9 auf 90,2 ms. Gemessen ist über die
C-ABI der Brücke (alle Frame-Felder und 14 der 22 `sim_*`-Felder, die das Spiel liest), n = 720, Seed 1337 im
Jahr 20.000, `14281392` gegen denselben Stand mit #408: 8 Durchgänge im Wechsel zu je 24 Runden, Median. Alle
Felder der Brücke sind in 143 Weltzuständen bit-gleich.

Die Arbeit liegt auf dem Sim-Thread. Ein volles Paket ist also früher fertig, die Bildzeit ist nicht gemessen,
und `Scene::from_parts` in Rust fehlt in der Summe. Der Schritt selbst war in 7 von 8 Durchgängen etwas langsamer
(37,6 → 38,4 ms), obwohl sich an `Terrain.step` nur Kommentare änderten. Die Ursache ist nicht untersucht.

---

## Aus der Godot-Fassung

Godot ist seit #398 (`74958359`) entfernt. Die Messungen gelten für den alten Renderer auf dem M4 Max, die
Urteile sind für den neuen als Hinweis brauchbar.

### J. Wasserfeld auf der GPU (August 2026): verworfen

Auslagern ließ sich nur das Ende der Kette, also Weichzeichnen, zeitliche Blende und Quantisierung. Davor liegen
die Kontinuitäts-Kette entlang D8 und ein Flood-Fill, beide seriell. `waterFieldBytes` fiel bei n = 832 von
14,81 auf 12,98 ms, ein Benchmark nur dieser Stufen hatte 4,3 ms Ersparnis versprochen. Der Preis waren
drei Pässe zu 832² und 22 MB. Die Bildrate blieb gleich: 67,92 und 71,21 FPS mit der GPU, 69,29 und 68,39 ohne.
Die früheren Stufen herüberzuholen, hieße dreimal je Takt von der GPU zurücklesen. Es lohnt höchstens bei
schwacher CPU und freier GPU.

### L. Zeitraffer im Hintergrund (Oktober 2026)

Bei n = 720 im Jahr 20.000 kosten der Sim-Schritt 47–57 ms und die Frame-Aufbereitung 31–37 ms. Seit der Schritt
auf einem eigenen Thread läuft (`BackgroundJob`, mit #408 entfernt), fiel das 95. Perzentil der Bildzeit an der Kamera `detail` von
157,9 auf 34,8 ms, das Mittel von 69,6 auf 27,3 ms (3456×2104, Median aus sechs Läufen im Wechsel, mit Fremdlast).
Der Hauptthread wartete in keinem Lauf auf einen Schritt. Einzelläufe ohne fremdes Godot, nicht im Wechsel: 95.
Perzentil 97,9 gegen 24,6–25,0 ms.

Verworfen:

- **Godots `WorkerThreadPool` aus GDScript.** Dass niemand die Welt während des Schritts anfasst, stünde dann als
  Disziplin im Skript statt im Typ und wäre nur mit laufender Engine prüfbar.
- **Uploads über mehrere Frames verteilen.** Sie kosten 0,4–3,7 ms je Schritt, das lohnt nicht.

Offene Punkte blieben damals: Erzeugen, Laden, Speichern, der Nachzug nach Pinselhieben und Sprünge liefen
synchron.

### V. Bildzeit-Budget (November 2026, #235)

Rund drei Viertel der Bildzeit hingen an der Pixelzahl. Ein Viertel der Vertices sparte 3 bis 6 ms von
31 bis 41 ms, halbe Auflösung je Achse dagegen 20 bis 24 ms (Ausgabe 6016×3260). An der Kamera `nah`:

| Skalierung | ms |
| --- | ---: |
| nativ | 40,7 |
| MetalFX Spatial, 0,67 (gewählt) | 22,4 |
| MetalFX Temporal | 22,3 |
| FSR 1.0 | 22,7 |

Temporal sparte nichts zusätzlich, und Vertices, die erst der Shader aus Texturen verschiebt, hätten keine
Bewegungsvektoren gehabt. Im Bild wurde es nicht geprüft. Bilinear war in `diorama` rund 1 ms billiger als MetalFX
Spatial (22,7 gegen 23,8 ms, nativ 40,6). Mit der gewählten Skalierung fiel die mittlere Bildzeit bei 6016×3260 um
41 bis 46 %, bei 3456×2104 um 35 bis 41 %. Dort verfehlte `tal` mit −36 bis −37 % das Ziel von −40 %. Im
Bildvergleich gegen die native Auflösung war das Urteil 29 von 30 Mal GLEICH.

Verworfen oder ohne Wirkung:

- Kacheln im Gelände: neutral (±0,7 ms), aber nur mit der Dreiecksfolge des PlaneMesh. Von −z nach +z angelegt
  kosteten sie in `diorama` 19,9 statt 19,0 ms.
- Kronendach, Wolkenkörper, Meer oder Flussbänder abschalten: in `nah` je unter 1 ms.
- Gröbere Schattenwerfer: `diorama` 41,4 → 41,1, `tal` 30,5 → 30,2.
- Schattenatlas 4096 statt 8192 (−0,25 ms), Reichweite 150 statt 420 (−0,2 ms), beides zusammen (−0,6 ms) und
  Skalierung 0,6 (−1,0 ms) ändern das Bild und wurden deshalb nicht übernommen (`tal`, 3456×2104, neben zwei
  fremden Godots).

### XXI. Geländeschatten als gebackene Karte (Dezember 2026)

Im Tal bei stehendem Bild (3456×2104, ohne fremdes Godot) fiel der Bildabstand von 12,57 auf 11,58 ms und die
GPU-Arbeit um 8 %, neben einem fremden Godot um bis zu 13 %. Auf gedrosselter Maschine ist der Gewinn nicht belegt
(−4 % und +1 %). Unter dem Profiler meldete Metal mit der Karte mehrfach `timeout waiting for fence`, die Ursache
blieb offen. Verworfen:

- **Auch den Wald als Kronenhöhe in die Karte backen**: −26 bis −34 % GPU-Arbeit, aber harte, zu dunkle Ränder
  und keine Schatten einzelner Bäume.
- **Baumschatten nur in der Nähe** (Reichweite 120 statt 420, zwei Kaskaden): −17 % GPU-Arbeit, aber im
  Mittelgrund fehlen die Baumschatten.
