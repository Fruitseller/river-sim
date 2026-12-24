# Perf-Messreihe: Sim-Schritt bei n = 832 (Issue #43)

Ziel des Issues: der Sim-Schritt blockiert den Hauptthread und muss in
Produktions-Konfiguration mindestens **halbiert** werden — **ohne die Physik zu
verändern**. Diese Datei ist das Messprotokoll dazu: Werkzeug, Vorher/Nachher,
was gewirkt hat, was gemessen NICHT gewirkt hat, und wo der Rest steckt.

Leitsatz des Repos: **erst messen, dann schrauben.** Jede Zahl hier stammt aus
einem Lauf des Harness, nicht aus einer Schätzung.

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

**Produktions-Config ja, Produktions-Einlauf nein** — die eine bewusste
Abweichung: die Brücke generiert seit PR #106 mit
`settleYears: SimNode.generationSettleYears` (3000 Jahre echte Physik in
1000-Jahr-Chunks, Uhr danach zurück auf 0, dann die Startzustands-Doktrinen für
Seespiegel und Playa-Kruste). Der Harness lässt `settleYears` beim Default 0 und
läuft stattdessen über `--warmup` ein: 100 × 100 Jahre, also 10.000 Jahre und
damit weiter eingeschwungen als die Produktionswelt, nur über einen anderen
Pfad. Gespiegelt wird der Wert nicht — er würde die Messwelt und damit jede Zahl
in diesem Dokument samt `--hash`-Fingerabdruck erneut unvergleichbar machen,
während der Harness genau für Vorher/Nachher auf DERSELBEN Maschine da ist.
Folge fürs Debuggen: ein Fingerabdruck aus `--hash` und einer aus der Brücke
gehören zu zwei verschiedenen Welten und stimmen nie überein.

`n` und `world` sind dabei KEINE Literale im Harness, sondern die Werte aus
der Produktions-Config selbst — derzeit 720/112,4789. Als Literal hätte er nach dem
gemeinsamen Umstellen der Paarung (832/130 → 720/112,4789, Aug 2026) still die
alte, größere Welt weitergemessen, obwohl Kopfzeile und `--hash` die
Produktion behaupten. Jede Kopfzeile weist `n=` und `world=` deshalb zusammen
aus. Alle Messreihen unterhalb dieses Abschnitts stammen von VOR der
Umstellung; wer sie nachrechnet, setzt BEIDE Schalter:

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

### `--hash` — der Wächter für „Physik unverändert"

Zum Zeitpunkt dieser Messreihe: FNV-1a über die Bit-Muster von `h`, `hf`,
`area`, `areaMFD`, `sed`, `veg`, `snow`, `ice` nach Einlauf + Messschritten.
(Seit Issue #78 hasht `--hash` stattdessen das komplette Zustands-Inventar via
`Terrain.fingerprint()`; der unten festgehaltene Wert stammt vom alten
8-Felder-Hash und ist mit heutigen Ausgaben nicht vergleichbar.) **Jede**
Optimierung dieser Runde wurde damit geprüft; der Wert ist über die gesamte
Serie konstant:

```sh
SimCore/.build/release/simperf --hash --n 832 --world 130
```

```
n=832 world=130.0 seed=1337 warmup=100x100.0 steps=30x100.0
fingerprint b145f5ba674c23d9
```

Die beiden Schalter gehören zum Wert dazu: die Serie lief auf der Paarung
832/130, der Standard des Harness ist seit August 2026 die Produktions-Paarung
720/112,4789 (s. o.). Ohne sie rechnet `--hash` eine ANDERE Welt und meldet eine
Abweichung, wo keine Physik-Änderung ist.

Er ist maschinen-spezifisch (System-libm, s. AGENTS.md) — verglichen wird immer
auf DERSELBEN Maschine, vor und nach der Änderung.

**Zweiter Bruch der Vergleichbarkeit (September 2026):** der Harness generierte
die Messwelt ZWEIMAL — `Terrain(config:seed:)` generiert schon selbst, danach
stand noch ein `terrain.generate(seed:)`. `generate` leert `veg` nicht (der
Sukzessions-Pass liest über den Samen-Druck das vorhandene Feld, gepinnt in
`TerrainAPITests.testGenerateResetsAnAgedTerrain`), der zweite Lauf startete
also mit dem Samen-Druck des ersten. Gemessen wurde damit eine Vegetation, die
keine frisch generierte Produktionswelt hat — und `veg` hängt über `vegDamp` an
der Erosion. Der Aufruf ist weg; Fingerabdrücke und Zeiten von davor sind mit
heutigen nicht vergleichbar.

### Messhygiene auf der VM

Die Messmaschine hat 4 Kerne und streut **zwischen Prozessläufen** um ~5 %.
Innerhalb eines Laufs ist sie stabil, und weil die Simulation bit-identisch
bleibt, macht Block *N* in jeder Version exakt dieselbe Arbeit. Deshalb gilt für
jeden Vorher/Nachher-Vergleich: `--repeat 3`, **beide Stände in derselben
Sitzung**, blockweise vergleichen. Absolutzahlen aus verschiedenen Sitzungen
sind nicht vergleichbar (dieselbe Baseline maß je nach Tageszeit 374 … 387 ms).

---

## B. Baseline (origin/main, Stand vor dieser Runde)

VM, 4 Kerne, n = 832, Produktions-Config, Seed 1337, Einlauf 100 × 100 J.
(Die Absolutwerte hängen an der Tageslast der VM — dieselbe Baseline maß
374 … 439 ms. Maßgeblich ist immer der A/B-Vergleich in EINER Sitzung,
s. Abschnitt C.)

| Lauf | ms/Schritt |
|---|---|
| 30 Schritte à dt = 100 (`--repeat 3`) | **374,2 / 382,6 / 385,6** |
| 200 Schritte à dt = 0,2 | **368,6** |

Pass-Aufteilung (30 × dt = 100):

| Pass | ms/Schritt | Anteil |
|---|---:|---:|
| capEndorheicBasins | 61,9 | 16,0 % |
| priorityFlood | 56,0 | 14,5 % |
| outletIncision | 37,4 | 9,7 % |
| clearEndorheicBasins | 36,4 | 9,4 % |
| computeMFDArea | 32,6 | 8,4 % |
| applyUplift | 26,6 | 6,9 % |
| migrateMeander | 18,8 | 4,9 % |
| meanderStamp | 18,8 | 4,8 % |
| updateVegetation | 18,7 | 4,8 % |
| braidPass | 16,5 | 4,3 % |
| computeReceiversAndArea (2×) | 15,8 | 4,1 % |
| updateIce | 11,4 | 3,0 % |
| Hydraulic.erode | 10,4 | 2,7 % |
| fillShallowPonds | 7,7 | 2,0 % |
| wavePass | 5,1 | 1,3 % |
| computeRain | 4,5 | 1,2 % |
| hillslopeDiffusion | 4,0 | 1,0 % |
| Rest | 4,1 | 1,1 % |

Die Anteile decken sich mit dem Mac-Profil aus dem Issue (capEndorheic 16 vs.
17 %, clearEndorheic 9,4 vs. 9,5 %, MFD 8,4 vs. 10 %, Uplift 6,9 vs. 7,3 %) —
der Harness misst dasselbe Bild, nur auf langsamerer Hardware.

### Die Fixkosten-Beobachtung (Hypothese 2 des Issues, bestätigt)

**dt = 0,2 kostet praktisch dasselbe wie dt = 100** (368,6 vs. 374,2 ms; in der
Abschluss-Sitzung 400,4 vs. 426,1 ms — dasselbe Bild). Genau
ein Pass skaliert mit `dt`: `Hydraulic.erode` (10,4 → 0,6 ms; die Tropfenzahl
ist ∝ dt), dazu ein Teil von `updateIce` (11,4 → 7,2, Sub-Taktung). **Alles
andere ist Fixkosten pro Schritt.** Für den Echtzeit-Zeitraffer, der viele
winzige Schritte macht, zählt deshalb praktisch der ganze Schritt — und die
Optimierung muss an den Fixkosten ansetzen, nicht an der pro-Jahr-Arbeit.

---

## C. Ergebnis dieser Runde

Abschluss-Messung, **beide Stände in EINER Sitzung**, direkt hintereinander
(Baseline = `git checkout origin/main -- SimCore/Sources/SimCore/Terrain.swift`,
alles andere identisch):

| Lauf | Baseline | nachher | Faktor |
|---|---:|---:|---:|
| 30 × dt = 100, Block 1/2/3 | 426,1 / 439,7 / 432,4 | **258,0 / 250,7 / 258,2** | **1,70×** |
| 200 × dt = 0,2 (Echtzeit-Takt) | 400,4 | **241,0** | **1,66×** |
| Einlauf 100 × 100 J. (Wanduhr) | 45,6 s | **26,8 s** | 1,70× |

**Das Ziel „mindestens halbiert" ist damit NICHT erreicht** — gemessen sind
~41 % weniger, nicht 50 %. Woran das liegt und was die letzten Prozent kosten
würden, steht in Abschnitt F; die kurze Fassung: `priorityFlood` ist inzwischen
24 % des Schritts und lässt sich unter der Auflage „bit-identisch" nicht
beschleunigen.

Zur Einordnung auf der Referenz-Hardware des Issues (M4 Max, Baseline
171 ms/Schritt): rechnet man die hier gemessenen Pass-Faktoren auf die
Mac-Anteile aus dem Issue hoch, landet man bei **~105 ms** — der Mac profitiert
zusätzlich davon, dass die parallelisierten Pässe dort 16 statt 4 Kerne
bekommen, die verbliebenen seriellen Pässe aber ohnehin latenz-gebunden sind.
Das ist eine Hochrechnung, keine Messung; die 90-ms-Marke des Issues wird sie
vermutlich knapp verfehlen.

Pass für Pass, jeweils in der Sitzung gemessen, in der die Änderung entstand
(Details und Begründung stehen als Kommentar am jeweiligen Pass in
`Terrain.swift`):

| Pass | vorher | nachher | Mittel |
|---|---:|---:|---|
| capEndorheicBasins | 61,9 | 8,6 | Roh-Puffer, Scratch aus der Klasse heraus, `k/nn` statt `%`+`/` |
| clearEndorheicBasins | 36,4 | 0,4 | `memset` statt Zellschleife (`Terrain.fill`) |
| applyUplift | 26,6 | 2,4 | Roh-Puffer + `parallel` (per-Zelle unabhängig) |
| outletIncision | 45,9¹ | 29,9 | `A^m` parallel vorberechnet; Diagonale aus der Index-Differenz |
| updateVegetation | 18,9 | 14,5 | separables Box-Maximum (10 statt 25 Vergleiche/Zelle) |
| braidPass | 17,0 | 12,2 | Roh-Puffer, Nachbar-Scratch auf dem Stack |
| migrateMeander | 19,1 | 13,7 | Felder EINMAL öffnen statt je Knoten/Streifenzelle |
| meanderStamp | 20,2 | 17,4 | Roh-Puffer für `hf`/`veg`/`isChannel`/`underIce` |
| wavePass | 5,7 | 1,6 | Roh-Puffer (serieller Pass, aber vielfach getaktet) |
| updateIce, fillShallowPonds | 12,0 / 7,1 | 9,0 / 3,5 | `Terrain.fill`/`anyCell` statt Zellschleifen |

¹ in der Sitzung gemessen, in der die Änderung entstand (die Maschine war dort
langsamer als beim Baseline-Lauf; der A/B-Vergleich in derselben Sitzung ist die
belastbare Zahl, nicht der Absolutwert).

### Das Muster hinter fast allen Zahlen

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
   Verworfen zugunsten der einfacheren Fassung.

---

## E. Hypothese 3 des Issues: MFD-Update-Takt

Das Issue vermutet, `computeMFDArea` laufe nur deshalb jeden Schritt, weil
`braidingEnabled` das Intervall aushebelt. **Das trifft nicht zu:**
`SimConfig.mfdUpdateInterval` steht auf **1**, das Feld würde also auch ohne
Braiding jeden Schritt neu gebaut. Der Braiding-Zweig in `step()` ändert am
Produktions-Takt nichts.

Ein größeres Intervall wäre eine **Physik-Änderung** (Braiding liest `areaMFD`,
und `braidPass` wirkt auf `h`) und fällt damit aus dem Rahmen dieses Issues
(„bit-identisch"). Der Takt ist damit bewusst unangetastet; wer ihn verschieben
will, braucht eine eigene Kalibrier-Runde mit den Braiding-Wächtern.

---

## F. Wo der Rest steckt

Pass-Aufteilung nach dieser Runde (30 × dt = 100, Summe ~244 ms):

| Pass | ms/Schritt | Anteil |
|---|---:|---:|
| priorityFlood | 59,7 | 24,4 % |
| computeMFDArea | 31,5 | 12,8 % |
| outletIncision | 29,8 | 12,2 % |
| meanderStamp | 17,7 | 7,2 % |
| updateVegetation | 15,3 | 6,2 % |
| migrateMeander | 14,8 | 6,1 % |
| braidPass | 13,3 | 5,4 % |
| computeReceiversAndArea (2×) | 13,0 | 5,3 % |
| updateIce | 9,3 | 3,8 % |
| Hydraulic.erode (∝ dt) | 9,2 | 3,7 % |
| capEndorheicBasins | 8,0 | 3,3 % |
| fillShallowPonds | 7,6 | 3,1 % |
| Rest (14 Pässe) | 15,2 | 6,2 % |

Die drei Spitzenreiter sind serielle, `order`-getriebene Gitterpässe:

| Pass | warum er bleibt |
|---|---|
| priorityFlood | s. u. |
| computeMFDArea | seriell (Akkumulation stromab), Streu-Zugriff über `order` |
| outletIncision | seriell (Empfänger muss VOR der Zelle aktualisiert sein) |

**`priorityFlood` ist unter der Bit-Identitäts-Auflage praktisch ausgereizt.**
Gemessen (Instrumentierung des Heaps, 105 Floods): max. Heap-Größe 77 180
Einträge (1,2 MB), 929k Pushes je Flood, **1,17** Sift-Ebenen je Push und
**5,5** je Pop. Der Pass ist damit im Wesentlichen 692k × 5,5 Heap-Ebenen mit
Streu-Zugriff — Instruktions- und Latenz-gebunden, nicht durch Overhead
aufgebläht. Die bekannten Beschleunigungen sind allesamt
**Reihenfolge-ändernd** und deshalb hier ausgeschlossen:

- Priority-Flood + FIFO (Barnes et al., Alg. 2) verarbeitet gleich hohe Zellen
  in BFS- statt Heap-Reihenfolge,
- ein 8-ärer oder cache-ausgerichteter Heap ändert das Tie-Break zwischen
  gleichen Keys.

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

### Was noch ginge — und was es kostet

1. **Bett-Funnel als Roh-Puffer-Variante** (`erodeCell`/`depositCell`).
   `meanderStamp` und `braidPass` müssen `h`/`sed`/`rock` heute über die
   Klassen-Property adressieren, weil ein Roh-Zeiger mit dem Funnel
   kollidierte; eine Zeiger-Fassung des Funnels (eine Implementierung, zwei
   Aufrufer — wie `mfdLocalExponent`) macht sie frei. Schätzung aus den
   Restzeiten: ~10 ms. Preis: der Funnel, der heute bewusst die EINE Stelle mit
   dem Gletscher-Gate ist, bekommt eine zweite Signatur.
   → **In Runde 3 gemacht** (Abschnitt I): als `Terrain.Bed` plus zweite
   Signatur des Funnels, gemessen −3,3 ms. Aus den „zwei Aufrufern, eine
   Implementierung" wurden dabei allerdings zwei Implementierungen; Issue #81
   hat das zurückgedreht, ohne Laufzeit zu kosten (Abschnitt K).
2. **Sim-Schritt vom Render-Thread entkoppeln.** Ändert die Schrittkosten nicht,
   nimmt sie aber aus dem Frame — für die FPS der größte Hebel, und der
   einzige, der `priorityFlood` nicht anfassen muss.
   → **Im Oktober 2026 für den Zeitraffer gemacht** (Abschnitt L): Schritt und
   Frame-Aufbereitung laufen auf einem Hintergrund-Thread, bit-identisch.
3. **Bit-Identität aufgeben.** Priority-Flood + FIFO und ein
   cache-ausgerichteter Heap zusammen halbieren realistisch den größten Posten.
   Das ist eine Physik-Änderung mit eigener Kalibrier-Runde und gehört in ein
   eigenes Issue — nicht in dieses.

---

## G. Diagnose „49 → 18 FPS"

Aus den Messungen lässt sich der FPS-Einbruch direkt erklären, ohne Vermutung
über einzelne Merges:

1. **Der Sim-Schritt ist Fixkosten** (Abschnitt B): dt = 0,2 kostet dasselbe wie
   dt = 100. Im Echtzeit-Zeitraffer macht `Main.gd` pro Frame einen winzigen
   Zeitschritt — und zahlt trotzdem den vollen Schritt. Die Framerate ist damit
   direkt `1 / Schrittkosten`, nicht `1 / (Arbeit pro Jahr)`.
2. **Der Zuwachs kam aus Pässen, die nichts mit der Zeitschrittweite zu tun
   haben.** Im Baseline-Profil sind die drei größten Posten nach dem
   Priority-Flood `capEndorheicBasins` + `clearEndorheicBasins` (zusammen
   **25,4 %** des Schritts, Issue #11) und `applyUplift` (**6,9 %**) — alle drei
   reine Buchhaltung über das ganze Gitter, deren Kosten praktisch vollständig
   aus Klassen-Property-Overhead bestanden (Abschnitt C). Genau diese drei sind
   jetzt zusammen von 124,9 auf 11,4 ms gefallen.
3. **Die Gletscher-/Klima-Kette (#33/#35/#36)** kostet zusammen ~4 % und ist
   nicht der Haupttreiber.

Kurz: die FPS gingen nicht an „mehr Physik pro Jahr" verloren, sondern an
Fixkosten pro Schritt — und davon war der größte Teil kein Rechnen, sondern
Zugriffs-Overhead.

---

## H. Reproduktion

```sh
source ~/.local/share/swiftly/env.sh
export LD_LIBRARY_PATH="$(git rev-parse --show-toplevel)/.tools/swift-libs:${LD_LIBRARY_PATH:-}"
swift build -c release --package-path SimCore

# Zeiten + Pass-Tabelle
SimCore/.build/release/simperf --repeat 3

# Bit-Identität gegen einen anderen Stand (gleiche Maschine!)
SimCore/.build/release/simperf --hash

# Baseline eines alten Stands in derselben Sitzung messen:
git stash -u
git checkout <ref> -- SimCore/Sources/SimCore/Terrain.swift
swift build -c release --package-path SimCore
SimCore/.build/release/simperf --repeat 3
git checkout HEAD -- SimCore/Sources/SimCore/Terrain.swift
git stash pop
```

Der Umweg über `git checkout <ref> -- …/Terrain.swift` (statt eines kompletten
Checkouts) hält Harness und `SimProfile` im Baum — der alte `Terrain.swift`
setzt dann keine Marken, die Gesamtzeit stimmt trotzdem.

---

## I. Runde 3 (August 2026) — 71,9 → 64,0 ms/Schritt, bit-identisch

Anlass: „die Performance ist immer noch nicht gut genug", Ziel −10 %.
Gemessen und geschraubt wurde diesmal auf einem **Apple-Silicon-Mac**, nicht auf
der Linux-VM der Abschnitte B–G — die absoluten Zahlen sind deshalb NICHT mit
denen dort vergleichbar, die Anteile schon.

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

| | base | Runde 3 |
|---|---:|---:|
| ms/Schritt (Median aus 5 Paaren) | 71,9 | **64,0** |
| ms/Schritt (Minimum) | 71,6 | 63,8 |

**−11,0 %**, `simperf --hash` vor und nach der Runde identisch
(`330d5a1874eacd67`) — also bit-identische Physik.

Pass-Tabelle (derselbe Messblock, ms/Schritt):

| Pass | base | Runde 3 | |
|---|---:|---:|---|
| priorityFlood | 24,07 | 20,57 | Turnier-Auswahl im Heap-Pop |
| computeMFDArea | 11,28 | 9,99 | Division nach Vorzeichen-Test, fastmod |
| outletIncision | 6,14 | 5,40 | `area`-Zugriff nur bei `minAreaCells > 0` |
| meanderStamp | 4,69 | 2,92 | `Bed`-Sicht statt Klassen-Property |
| capEndorheicBasins | 3,11 | 2,84 | (Mitnahme) |
| braidPass | 2,97 | 2,21 | `Bed`-Sicht |
| fillShallowPonds | 2,65 | 1,29 | Roh-Puffer statt Klassen-Property |

### Was gewirkt hat

1. **`Terrain.Bed` — Roh-Puffer-Sicht auf `h`/`sed`/`rock` plus Eis-Maske**
   (−3,3 ms). Das Sample-Profil zeigte **4,5 % des Schritts in der
   Swift-Laufzeit selbst** (`swift_beginAccess`, `AccessSet::insert`,
   `SwiftTLSContext::get`, `swift_isUniquelyReferenced`) — reine
   Exklusivitäts- und COW-Buchhaltung. Sie steckte fast vollständig in
   `meanderStamp`, `fillShallowPonds`, `fillOxbows` und `braidPass`, also genau
   in den Pässen, die das Bett über die Klassen-Property adressieren mussten.
   Der Funnel `erodeCell`/`depositCell` hat dafür eine zweite Signatur bekommen
   (Abschnitt F, Punkt 1) — die zweite ausgeschriebene REGEL, die dabei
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
4. **Division erst nach dem Vorzeichen-Test** in `computeMFDArea`,
   `computeReceiversAndArea` und `braidPass` (−0,6 ms). `s = (h − h_nb)/dist`
   mit `dist > 0` hat das Vorzeichen des Zählers; höhere Nachbarn (die Mehrzahl)
   brauchen die Fließkomma-Division also gar nicht. Der `s > 0`-Test bleibt für
   den theoretischen Unterlauf stehen.
5. **`fastmod` für den Spaltenindex in `computeMFDArea`** (−0,3 ms).
   `k / nn` ist eine Division auf einem LAUFZEIT-Divisor, die der Compiler nicht
   drehen kann; Lemires Verfahren macht daraus zwei Multiplikationen. Nur die
   Randzellen rechnen noch mit `/`.
6. **Kleinkram** (zusammen ~0,3 ms): `rainWeight.max()` in `Hydraulic.erode` lief
   über den generischen Sequence-Pfad über 692k Zellen; `outletIncision` lud
   `area[k]` für alle 692k Zellen, obwohl der Vergleich bei `minAreaCells = 0`
   (dem Produktionsfall) nie zutreffen kann.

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
  Stack statt im Register).

### Wo der Rest jetzt steckt

`priorityFlood` bleibt mit 31 % der größte Posten und ist nach dem Turnier im
Wesentlichen die Latenz von 5,5 Heap-Ebenen je Pop. Alles Weitere dort ändert
die Reihenfolge (Abschnitt F) und braucht eine Kalibrier-Freigabe.
`computeMFDArea` (15 %) ist ein gestreuter Akkumulations-Pass in `order` mit
echter Datenabhängigkeit — dieselbe Lage wie in Runde 2.

## J. Wasser-Schwanzstufen auf die GPU (August 2026) — gebaut, gemessen, nicht eingeschaltet

Frage: `waterFieldBytes` kostet 14,4 ms je Aufruf. Wie viel davon kann die GPU
übernehmen, ohne die Physik zu berühren (Render-Ableitung, laut AGENTS.md
erlaubt)?

**Antwort auf die Form des Passes, nicht auf die Kosten.** Der Pass ist eine
*Graph*-Pipeline, keine Pixel-Pipeline. Zwei seiner Stufen sind sequenziell und
passen in kein Pixel-Programm:

1. die Kontinuitäts-Kette entlang der D8-Empfänger (Pointer-Chasing mit
   datenabhängigem `break`),
2. der Flood-Fill der Wasser-Komponenten für den Kohärenz-Fade.

Sie liegen in der MITTE der Kette. Die parallelen Stufen davor und dazwischen
(Stream-Intensität, dreifache Verbreiterung) wären GPU-fähig, aber sie
herüberzuholen bräuchte drei Readbacks je Tick — jeder ein GPU-Sync im Frame.
Ohne Round-Trip bleibt genau der SCHWANZ: räumlicher Blur, zeitliche EWMA,
Quantisierung.

### Gemessen (n = 832, M4 Max)

Standalone-Benchmark der Schwanzstufen (nachgebaute Schleifen, dichte
Zufallsdaten) sagte 4,3 ms vorher:

| Stufe | ms |
| --- | --- |
| `blurMax(sd, 1)` | 1,36 |
| `blurMax(lk, 2)` | 2,52 |
| EWMA + Packen | 0,44 |

In situ (`game/tests/sculpt_cost.gd`, echte Felder, bester von drei Läufen)
kam davon weniger an — die echten Felder sind spärlich und liegen warm im Cache:

| Aufruf | ms |
| --- | --- |
| `waterFieldBytes(1.0)` | 14,81 |
| `waterFieldRawBytes` (ohne Schwanz) | 12,98 |
| **Ersparnis** | **1,83** |

### Bildraten-Gegenprobe: nichts

`RS_FPS`, interleaved (Lehre aus Runde 3), n = 832, `balanced`:

| Runde | GPU-Kette | CPU-Pfad |
| --- | --- | --- |
| 1 | 67,92 | 69,29 |
| 2 | 71,21 | 68,39 |

Die Streuung innerhalb einer Variante (3,3 FPS) ist größer als der Unterschied
zwischen den Varianten. Erwartbar: im Zeitraffer laufen die Overlays nur alle
~0,5 s, 1,8 ms davon sind ~0,4 % der Wanduhr. Bezahlt würde es mit drei
zusätzlichen 832²-Pässen und 22 MB Targets auf einer GPU, die im Zeitraffer
nicht der leerlaufende Teil ist.

### Was der Umbau trotzdem belegt

- Der GPU-Pfad ist **korrekt**: Bildvergleich gegen den CPU-Pfad 1,09 von 255
  mittlerer Abweichung (gegen das vertikal gespiegelte Bild 35,87 — keine
  Y-Spiegelung, Viewport-Reihenfolge stimmt).
- Der CPU-Pfad ist **unverändert**: `render_fingerprint.gd` bit-identisch gegen
  den Stand vor der Änderung (gleiche Maschine, beide Libraries in derselben
  Sitzung gebaut).
- Die Kalibrierung wandert NICHT in den Shader: alle Schwellen des Wasserfelds
  bleiben im getesteten Vertrag `SimCore.WaterRender` und wirken CPU-seitig,
  bevor das Feld entsteht. Die beiden neuen Shader enthalten keine
  Kalibrier-Zahl.

Deshalb steht `water_gpu` in `Main.gd` auf `false`; `RS_WATER_GPU=1` schaltet
ein. Aufheben lohnt, wenn eine Maschine mit schwacher CPU und freier GPU
dazukommt — die iPad-Frage ist genau dieser Fall.

### Reproduktion

```sh
GODOT=…   # 4.7.2
"$GODOT" --headless --path game --script res://tests/sculpt_cost.gd   # Kostenaufschlüsselung
RS_FPS=1 RS_WATER_GPU=1 "$GODOT" --path game                          # Bildrate GPU-Kette
RS_FPS=1 "$GODOT" --path game                                         # Bildrate CPU-Pfad
RS_STEP=20000 RS_DIST=90 RS_SHOT=/tmp/gpu.png RS_WATER_GPU=1 "$GODOT" --path game
RS_STEP=20000 RS_DIST=90 RS_SHOT=/tmp/cpu.png "$GODOT" --path game    # Bildvergleich
```

### Deckung seit Issue #95 (Oktober 2026)

Seit #95 ist der Pass-Plan (Pass-Zahlen, Kanal-Masken, Priming) ein Datum aus
`SimRender.WaterTailPlan` — dieselbe Quelle, aus der der CPU-Pfad seine
Pass-Zahlen nimmt — und der Vertragstest `game/tests/water_gpu_tail.gd` vergleicht
beide Fassungen Zelle für Zelle (in CI mit echtem Renderer über xvfb + llvmpipe,
`GODOT_TEST_RENDER=1`; headless überspringt er den GPU-Teil mit Meldung).
Messwerte des CI-Laufs vom 2026-10-24 (ubuntu-22.04-Runner, llvmpipe, n = 720,
Standard-Seed, settled + 6 Zeitraffer-Takte à 1000 Jahre, Blende 0.15):

| Vergleich | max (255tel) | Mittel (255tel) | Grenze max/Mittel |
| --- | --- | --- | --- |
| CPU-Schwanz gegen GPU-Kette (Endzustand, alle 4 Kanäle) | 1,33 | 0,07 | 4 / 2 |
| Priming: erster Takt mit Zeitraffer-Blende ≡ erster Takt mit Blende 1.0 | 0,50 | 0,02 | 4 / 2 |
| Frame-Kadenz 4 gegen 10 Frames je Update (EWMA) | 0,50 | 0,06 | 1 / 1 |

Einordnung: Die Toleranz (Begründung am Test) ist die Summe aus der einseitigen
`byte01`-Abkappung (≤ 1/255, auf beiden Seiten — das GPU-Rohfeld ist bereits
quantisiert, die CPU quantisiert erst am Ende), der durch Blur (Konvex), max
(monoton) und EWMA (konvex) nicht vergrößerten Rohfeld-Quantisierung und der
Half-Float-Auflösung des Zustands (≈ 0,12/255 je Schritt). Die gemessene
Abweichung bleibt deutlich darunter und stimmt mit dem älteren in-situ
Bildvergleich überein (1,09/255 mittlere Abweichung, M4 Max): die Kette ist
zur Deckung gebracht, der Schalter bleibt aus den Messgründen oben trotzdem aus.
Der Kadenz-Vergleich bestätigt die Framerate-Unabhängigkeit der EWMA: sie tickt
mit dem Textur-Update (`UPDATE_ONCE` je `update()`), nicht mit dem Frame.

Reproduktion des Deckungsvergleichs:

```sh
GODOT_TEST_RENDER=1 scripts/godot-test.sh res://tests/water_gpu_tail.gd WATER_GPU_TAIL_OK
```

---

## K. Ein Funnel statt zweier Fassungen (August 2026, Issue #81) — kostenlos

Anlass: die Perf-Runde 3 (Abschnitt I) hat dem Bett-Funnel
`erodeCell`/`depositCell` eine zweite Signatur auf der Roh-Puffer-Sicht
`Terrain.Bed` gegeben. Beide Fassungen schrieben die Regel aus — erst Sediment,
dann Fels, `h = rock + sed`, unter Eis gar nichts — und wurden nur durch einen
Kommentar synchron gehalten („wer eine ändert, ändert beide"). Frage dieser
Runde: **braucht die zweite AUSSCHREIBUNG eine Messung, oder reicht die zweite
SIGNATUR?**

### Was §I bestätigt und was es nicht trägt

Bestätigt: die `Bed`-**Sicht** in den Hot-Loops ist der gemessene Gewinn
(−3,3 ms, `meanderStamp` 4,69 → 2,92, `braidPass` 2,97 → 2,21). Daran ändert
diese Runde nichts — `meanderStamp`, `braidPass`, `fillOxbows` und `plugOxbows`
öffnen die Sicht weiterhin EINMAL je Pass und reichen sie durch.
(`fillShallowPonds` stand in §I daneben mit eigenen Roh-Puffern am Funnel
vorbei; seit Issue #272 öffnet auch dieser Pass die `Bed`-Sicht und legt über
`depositCell` ab, bit-identisch.)

Nicht getragen hat §I dagegen die zweite ausgeschriebene Regel. Die
Property-Fassung hat genau zwei Aufrufer, und **keiner davon läuft in der
Produktion**:

| Aufrufer | Läuft wann |
|---|---|
| `transportLimited` | nur im Nicht-Droplet-Zweig (`hydraulicEnabled = false`), reiner Testpfad |
| `floodplainAggradation` | geparkt (`floodplainEnabled = false`) — und der Aufruf steht INNERHALB des `hydraulicEnabled`-Zweigs, braucht also zusätzlich `hydraulicEnabled = true` |

Die zweite Zeile ist keine Fußnote: die beiden Aufrufer liegen in
**gegenläufigen** Zweigen von `step()`. Keine einzelne Konfiguration fährt
beide, ein einzelner Beleglauf deckt also immer nur einen ab — s. den
Fingerprint-Abschnitt unten, der genau daran zuerst gescheitert ist.

Damit kann das Öffnen der Sicht je Aufruf (`withBed { … }`) im Produktions-
Schritt gar nichts kosten. Seit dieser Runde ist die Property-Fassung ein
dünner Adapter, und Regel plus Gletscher-Gate stehen genau einmal.

Nachtrag (Issue #251): `floodplainAggradation` und seine Config-Felder sind
entfernt. Ohne Pinsel-Eingriff erreicht im Zeitschritt nur noch
`transportLimited` die Property-Fassung, `testChangedPathFingerprintDiagnostic`
druckt nur noch diesen Arm. Die Tabelle oben ließ schon damals die
Pinsel-Trichter weg: `applyDelta` und `applyRegenDelta` schreiben ebenfalls
über die Property-Fassung, Letzterer auch im Zeitschritt (aus
`regenerateDisturbed`, solange ein Strich nachwirkt, nur auf dessen gestörten
Zellen). Der Rest dieses Abschnitts ist der Stand der Messung von damals.

### Gemessen

Interleaved nach der Hygiene aus §I (eigene Binärdateien `simperf.base` /
`simperf.neu`, abwechselnd, je `--repeat 3`, 5 Paare), Linux-VM, 4 Kerne,
Lastmittel 0,7 — also NICHT mit den Apple-Silicon-Zahlen aus §I vergleichbar,
nur base gegen neu:

| ms/Schritt | base | Adapter |
|---|---:|---:|
| Median aus 5 Paaren | 162,2 | 161,5 |
| Minimum | 158,7 | 158,0 |

**Kein Unterschied** — die 0,4 % liegen unter der Streuung der Einzelblöcke
(base streute 158,7 … 170,7). Erwartungsgemäß: der Produktionspfad ruft die
geänderte Fassung nicht auf.

### Bit-Identität — und warum `simperf --hash` allein sie nicht belegt

`simperf --hash` vor und nach der Änderung identisch: `8a785727acabcd51`.
Das ist die halbe Antwort, und die unwichtigere. `simperf` fährt `SimConfig()`,
also den Produktionspfad — und der ruft die geänderte Fassung gar nicht auf
(`hydraulicEnabled = true` heißt Droplet statt `transportLimited`,
`floodplainEnabled = false` heißt keine Aggradation). Sein Fingerprint KONNTE
sich nicht ändern; er belegt „die Produktion ist nicht aus Versehen
mitgewandert", nicht „der Umbau ist bit-neutral".

Der eigentliche Beleg gehört auf die Konfigurationen, in denen die zwei
Aufrufer laufen — **Plural**, und das war der erste Fehlversuch dieser Runde:
ein Lauf mit `hydraulicEnabled = false, floodplainEnabled = true` sieht nach
„beide an" aus, fährt aber nur `transportLimited`, weil der
`floodplainAggradation`-Aufruf im abgeschalteten Zweig liegt (gemessen: 40
Aufrufe `transportLimited`, 0 Aufrufe `floodplainAggradation`). Die zwei
Aufrufer brauchen zwei Läufe.

Werkzeug: `BedFunnelTests.testChangedPathFingerprintDiagnostic` (gegatet wie
jeder Messlauf, `RS_MEASURE=1`), n = 96, Seed 1337, 20.000 Jahre, darüber
`Terrain.fingerprint()` — derselbe volle State-Fingerprint aus Issue #78:

| Stand | Arm `transportLimited`<br>(`hydraulicEnabled = false`) | Arm `floodplainAggradation`<br>(`hydraulicEnabled = true`) |
|---|---|---|
| base (zwei ausgeschriebene Regeln) | `fb91725969f21a54` | `64d89c0982691f03` |
| Adapter | `fb91725969f21a54` | `64d89c0982691f03` |
| Gegenprobe: NUR der Adapter sabotiert | `464edcd82603df0c` | `3c9bb7c23b50f5ac` |

Die dritte Zeile ist der Grund, den ersten beiden zu glauben. Sabotiert wurde
dafür **nur der Adapter** (Regel zurück-inlined, Eis-Gate weg), nicht die
Bed-Fassung: eine Änderung an der Bed-Fassung würde auch über `meanderStamp`
und `braidPass` durchschlagen und damit gar nicht zeigen, dass der ADAPTER-Weg
am Ergebnis beteiligt ist. Beide Arme wandern — beide Aufrufer laufen also
wirklich durch die geänderte Stelle.

Alle Zahlen sind MESSWERTE dieser Maschine, keine Erwartungen: der Fingerprint
ist ein Pro-Maschine-Vergleich (System-libm), und genau deshalb liegt nirgends
im Repo ein Sollwert (AGENTS.md, „Laufzeit messen").

Für den Testpfad, den es wirklich betrifft (`transportLimited` läuft dort
wirklich und öffnet die Sicht jetzt je Aufruf), ist die SimCore-Pflichtsuite
das Maß — 269 Tests, gleiche VM, nacheinander gelaufen:

| Lauf | Suite-Zeit |
|---|---:|
| base | 363,9 s |
| Adapter, Lauf 1 | 367,7 s |
| Adapter, Lauf 2 | 349,0 s |

**base ist hier nicht `origin/main`**, sondern der Stand mit dem Wächter und
den zwei ausgeschriebenen Regeln (Commit „test(sim): pin bed funnel parity");
getauscht wurde genau eine Datei, `Terrain.swift`. Anders ginge es nicht: gegen
ein `Terrain.swift` von vor dem Wächter compiliert `BedFunnel.swift` nicht,
und ein Vergleich mit unterschiedlichem Testbestand misst den Testbestand. So
fahren alle drei Läufe denselben Bestand: 269 Tests, davon 29 übersprungene
Messläufe.

Die beiden Adapter-Läufe klammern den base-Lauf ein — **kein Signal über dem
Rauschen dieser geteilten VM**. Der erste Lauf allein hätte „+1 %" gesagt; das
ist genau der Fehlschluss, vor dem §I warnt. Alle drei liegen deutlich unter
dem 15-min-Budget aus `docs/ci-measurements.md`.

### Wächter statt Kommentar

`SimCoreTests/BedFunnel.swift` prüft beide Aufruf-Formen über eine Matrix aus
Bett-Zuständen und Beträgen auf bit-gleiche Rückgabe und bit-gleiche
`h`/`sed`/`rock`, mit und ohne `underIce`, und pinnt zusätzlich die Regel
selbst — sonst bliebe die Parität grün, wenn beide Formen gemeinsam abdriften.
Gegenprobe beim Bau: das Gate aus der Property-Fassung entfernt →
`testErodeParityUnderIce` rot; den Sediment-Anteil halbiert → beide
Erosions-Paritäten rot.

### Reproduktion

```sh
swift build -c release --package-path SimCore
cp SimCore/.build/release/simperf /tmp/simperf.base    # bzw. .neu, je Stand
for i in 1 2 3 4 5; do for b in base neu; do /tmp/simperf.$b --repeat 3; done; done
/tmp/simperf.base --hash && /tmp/simperf.neu --hash    # Produktionspfad unberührt

# Der Beleg für den GEÄNDERTEN Pfad — je Stand einmal, Werte vergleichen:
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testChangedPathFingerprintDiagnostic
```

---

## L. Zeitraffer ohne Warten: Sim-Schritt im Hintergrund (Oktober 2026)

Befund (Integrationsstand #174, `0fec08b`): im Zeitraffer rief `Main.gd` alle
`SIM_TICK_SECONDS` (0,25 s) SYNCHRON `sim.step(years)` und danach
`sim.renderFrame(FRAME_TIMELAPSE)` auf. Headless gemessen (M4 Max, Seed 1337,
Produktionswelt nach 20.000 Jahren, n = 720, je 5 Wiederholungen):
`step` 47–57 ms, `renderFrame` mit Overlays und Band-Bau 31–37 ms. Jeder
Takt-Frame dauerte damit 70–120 ms, viermal je Sekunde ein Ruckler; die
Zielbild-Messung (`docs/zielbild-measurements.md`, Punkt 47) fand im Zeitraffer
p95 bis 79 ms gegen ≤ 30 ms in Standbild und Kamerafahrt. §F Punkt 2 hatte
genau das als größten Hebel benannt: die Schrittkosten bleiben, aber nicht mehr
im Frame.

### Entwurf

- **`SimRender.BackgroundJob<Output>`** ist die ganze Nebenläufigkeit:
  höchstens EIN Job, ein Ergebnis-Platz, ein Besitzer-Thread. `isReady`
  blockiert nie; `wait`/`take` blockieren, solange der Job rechnet, und zählen
  diese Zeit (`waits`, `waitedSeconds`); `start` startet nichts, solange ein
  Ergebnis noch nicht abgeholt ist (sonst ginge etwa ein Band-Bau verloren, den
  `RenderState` schon für ausgeliefert hält). Godot-frei, damit der Vertrag
  headless prüfbar bleibt.
- **`SimNode.beginStep(years, trigger, now)`** startet den Job: `terrain.step`,
  `render.invalidate(.advanced)`, `render.frame(trigger, now)` und das
  Verpacken ins Frame-Dictionary (`packFrame`). Die Packed-Arrays entstehen auf
  dem Arbeits-Thread; es sind Godots eingebaute Werttypen, kein `Object`.
  Abholen: `stepReady()` (blockiert nie), `finishStep()`. Messgröße:
  `stepWaitMilliseconds()`.
- **Tore statt Disziplin:** `terrain` und `render` sind in `SimNode` berechnete
  Properties, die zuerst `job.wait()` rufen. Jeder Aufruf der Brücke kommt nur
  über sie an Welt und Render-Zustand; die gespeicherten Felder `world` und
  `renderState` nennt allein `beginStep`, nachdem es geprüft hat, dass kein Job
  unterwegs ist. Ein gleichzeitiger Zugriff ist damit ausgeschlossen, ohne dass
  ein Aufruf daran denken muss; `deinit` wartet einen laufenden Job ab (beim
  Beenden entlädt Godot sonst die Library unter ihm).
- **Der Frame trägt den ganzen gezeigten Stand:** `trigger`, `year`, `heights`
  immer, mit Overlays zusätzlich `filled` (Seespiegel) und `bands`
  (Höhenbänder), nach einem Band-Bau das Mesh. Für einen Frame fragt der
  Hauptthread die Sim nichts mehr; `renderFrame` liefert dasselbe Dictionary
  synchron.
- **`Main.gd`:** `_process` holt einen fertigen Schritt ab (`stepReady` →
  `finishStep` → `_apply_step`) und beginnt den nächsten, wenn der Takt fällig
  UND keiner unterwegs ist. Takt (0,25 s), Jahresdeckel (240), Overlay-Drossel
  (0,30 s), Band-Deckel (1 Hz) und alle Überblenden sind unverändert.

Verworfen: Godots `WorkerThreadPool` aus GDScript. Dann riefe ein Fremd-Thread
Methoden eines `Node` im Szenenbaum, und die Ausschlussregel stünde als
Disziplin im Skript statt im Typ; prüfen ließe sie sich nur mit laufender
Engine.

### Synchronisationsregeln je Pfad

| Pfad in `Main.gd` | Regel |
| --- | --- |
| Zeitraffer-Takt | beginnt nur ohne Schritt unterwegs, abgeholt wird nur ein fertiger (`stepReady`); der Hauptthread wartet nie |
| Pinselstrich | wartet nicht: solange ein Schritt rechnet, setzt der Strich aus, bis das Abholen ihn hochgeladen hat; während des Strichs beginnen keine Schritte (`_simulation_should_step`, wie bisher) |
| Pinsel-Nachzug, Strich-Ende | `_settle_sim()`, dann synchron wie bisher |
| Zeitsprung | `_settle_sim()` vor jedem Chunk (zwischen zwei Chunks läuft `_process`), Chunks synchron wie bisher |
| Neu, Laden, Speichern | `_settle_sim()` zuerst; gespeichert wird der Stand, den man sieht |
| Diagnose | der Takt-Refresh (1 s) läuft nur in Frames ohne Schritt unterwegs (Kennzahlen 2,3 ms); Δ-Karte und Referenz setzen `_settle_sim()` |
| Kamera-Presets F1–F3 | `_settle_sim()` (Abfluss und Empfänger kommen aus der Sim) |
| Raycast, Höhen-Cache, Pinselkuppel, Jahresanzeige, Detailstärke | lesen den GEZEIGTEN Stand (`shown_heights`, `shown_year`) und fragen die Sim nicht |
| synchroner Frame (`_render_frame`) | `_settle_sim()` zuerst |
| Leerlauf-Drossel | ein Schritt unterwegs zählt als Aktivität |
| ein vergessener Pfad | die Brücke wartet selbst (Tor): kein Datenrennen. Das Ergebnis bliebe aber liegen und käme NACH dem neueren Stand an, deshalb der Quelltext-Wächter auf `Main.gd` |

`_settle_sim()` wartet einen laufenden Schritt ab UND lädt ihn hoch. Nur
abwarten genügt nicht: das Ergebnis enthält Bänder und Wasser, die `RenderState`
ab dann für sichtbar hält.

### Determinismus

- Die Physik ist nicht berührt (`SimCore/Sources/SimCore` unverändert,
  `simperf --hash` damit gleich).
- Hintergrund = synchron, headless: `BackgroundJobTests.
  testBackgroundStepsAreBitIdenticalToSynchronousSteps` fährt sechs
  Zeitraffer-Schritte (15–240 Jahre, ein Pinselstrich dazwischen) synchron und
  über den Job; Fingerabdruck der Welt, alle Overlay-Puffer und das Band-Mesh
  sind je Schritt bit-gleich.
- Durch die Brücke, alter gegen neuen Stand: 14 Zeitraffer-Takte (Seed 1337,
  Produktionswelt + 5.000 Jahre, 15 Jahre je Takt, feste Uhr), alter Build
  `step` + `renderFrame`, neuer `beginStep` + `finishStep`. SHA-256 von Höhe,
  Wasser, Farbe, Material, Bodenbedeckung, Rinnen, Schutz- und Waldmaske,
  Sedimentfahne je Takt sowie das Band-Mesh am Ende: 14 von 14 gleich.
- `game/tests/smoke.gd` prüft dasselbe gegen die geladene Welt (Jahr, Höhe,
  Seespiegel, Wasser) auf jedem CI-Lauf.

### Was auf dem Hauptthread bleibt

Je abgeholtem Schritt nur noch Hochladen. Aufgeschlüsselt mit Zeitmarken in
`_apply_frame` (einmaliger Lauf, nicht eingecheckt; Seed 1337, 20.000 Jahre,
`balanced`, maximiert 3456 × 2104, 33 Schritte):

| Teil | ms je Schritt | Takt |
| --- | ---: | --- |
| Höhe (R32F, Vorgänger + neu) | 0,35–0,48 | jeder Schritt |
| Band-Mesh (`add_surface_from_arrays`) | 0,38–0,51 | ≤ 1 Hz |
| Seespiegel, Höhenbänder, Farbe, Material, Bodenbedeckung, Rinnen | 1,2–1,5 | Overlay-Takt (jeder 2. Schritt) |
| Wasser + Schutzmaske | 0,32–0,40 | Overlay-Takt |
| Waldmaske | 0,08–0,11 | Overlay-Takt |
| Sedimentfahne samt Mip-Kette | 0,50–0,66 | Overlay-Takt |
| Relief-Back (nur der Auftrag, die GPU zeichnet ihn) | 0,02 | jeder Schritt |
| **Summe** | **0,4–3,7** | |

Das gefährdet das 33,3-ms-Budget nicht, ein Verteilen der Uploads über
mehrere Frames lohnt deshalb nicht. Die A/B-Läufe unten bestätigen es: der
Median der Hochlade-Zeit liegt bei 2,4–2,9 ms, ihr Maximum bei 5–8 ms
(`apply_median_ms`/`apply_max_ms`), und die längsten Frames sind nicht die mit
Hochladen (`apply_frame_max_ms` < `max_ms`). Die Hälfte der Overlay-Bytes lädt
`FieldTexture` übrigens nur hoch, um den Vorgängerstand der Überblende (#172)
erneut zu senden; Tauschen statt Kopieren halbierte das, CPU-seitig sind es
aber nur ~1 ms (s. Offene Punkte).

### Gemessen: Frame-Zeiten im Zeitraffer

M4-Max-Referenz-Mac (16 Kerne, 64 GB), offizielles Godot 4.7.2, eingebauter
Bildschirm, maximiert, Viewport 3456 × 2104, `balanced`, Flusstal-Bühne im
Betrieb `simulation` (Seed 1337 nach 20.000 Jahren, Kamera `detail`, 60 J./Sek.,
Frame-Abstände über 10 s). A = `0fec08b` (synchron), B = dieser Stand.
`scripts/timelapse-timing.sh`, interleaved (A B, B A, …), 6 Runden,
2026-10-17. Der Rechner war dabei NICHT ruhig: andere Agenten bauten, testeten
und renderten parallel (Lastmittel 11–86), in vier Runden lief mindestens ein
fremdes Godot auf derselben GPU. Deshalb je Runde, nicht nur der Median:

| Runde | Last A / B | fremdes Godot A / B | A p95 | A > 33,3 ms | B p95 | B > 33,3 ms |
| ---: | --- | --- | ---: | ---: | ---: | ---: |
| 1 | 11 / 20 | 1 / 0 | 88,7 ms | 45 / 361 | 38,4 ms | 35 / 435 |
| 2 | 51 / 24 | 1 / 1 | 95,6 ms | 169 / 175 | 22,3 ms | 0 / 485 |
| 3 | 44 / 46 | 3 / 1 | 178,8 ms | 114 / 114 | 113,7 ms | 165 / 165 |
| 4 | 37 / 37 | 1 / 1 | 184,3 ms | 127 / 127 | 122,5 ms | 148 / 148 |
| 5 | 86 / 84 | 1 / 0 | 167,0 ms | 125 / 126 | 31,2 ms | 19 / 367 |
| 6 | 74 / 77 | 0 / 0 | 148,8 ms | 67 / 265 | 31,3 ms | 19 / 368 |

Median über alle sechs Läufe je Stand:

| Stand | Mittel | p95 | p99 | Max | > 33,3 ms | Hochladen Median / Max | Upload-Frame Max | Hauptthread wartet |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A (synchron) | 69,6 ms | 157,9 ms | 171,6 ms | 179,0 ms | 120 | – | – | – |
| B (Hintergrund) | 27,3 ms | 34,8 ms | 38,8 ms | 55,8 ms | 27 | 2,9 / 7,7 ms | 35,4 ms | 0,0 ms |

Lesart: In JEDER Runde liegt B unter A, auch unter gleicher Last. In den
Runden 3 und 4 teilten sich drei bzw. zwei Godots die GPU; dort sind beide
Stände GPU-gebunden und keine Aussage über die Sim. In den übrigen Runden
fällt p95 von 89–167 ms auf 22–38 ms. Der Hauptthread hat in keinem Lauf auf
einen Schritt gewartet (`step_wait_ms` 0,0 im Messfenster), und der längste
Frame mit Hochladen ist kürzer als der längste Frame überhaupt: was über dem
Budget bleibt, ist Last von außen, nicht das Hochladen.

Ergänzend zwei Einzelläufe vom Vorabend (2026-10-16, NICHT interleaved,
Lastmittel 15–57, kein fremdes Godot): A Mittel 28,4 / p95 97,9 / p99 119,0 /
Max 124,3 ms, 38 von 353 Frames über dem Budget (die vier Takte je Sekunde);
B Mittel 22,0–22,9 / p95 24,6–25,0 / p99 29,6–31,1 / Max 32,7–44,6 ms, 0–1
Frames über dem Budget. Das entspricht dem Standbild derselben Kamera
(Zielbild-Messung: `detail` p95 26,6 ms). Die endgültige Messung gehört auf
einen ruhigen Rechner: `RS_TIMING_EXCLUSIVE=1` (s. Reproduktion).

### Wächter

Nachtrag Issue #212: Tore, `beginStep` und die Invalidierung stehen nicht mehr
in `SimNode`, sondern in `SimRender.WorldSession`; `SimNode` hält nur noch die
Sitzung. Bit-Gleichheit Hintergrund ↔ synchron und der Strukturrest („die
Brücke fasst nur die Sitzung an") liegen seitdem in
`SimCoreTests/WorldSessionTests.swift`; die Liste unten ist der Stand bei
Einführung.

- `SimCoreTests/BackgroundJobTests.swift`: Vertrag von `BackgroundJob`
  (Ergebnis genau einmal, kein zweiter Start, `isReady` blockiert nie, nur
  echtes Warten zählt, Schreibzugriffe des Jobs sind nach `wait` sichtbar),
  Bit-Gleichheit Hintergrund ↔ synchron, und als Quelltext: die Brücke fasst
  Welt und Render-Zustand nur über die Tore an; `_process` beginnt Schritte im
  Hintergrund, holt nur fertige ab und ruft weder `sim.step` noch
  `renderFrame`; JEDE Funktion in `Main.gd`, die die Welt ändert oder ihren
  aktuellen Stand liest, ruft vorher `_settle_sim()` (der Pinsel: setzt aus).
  Gegenprobe beim Bau: `_settle_sim()` aus `_regen` entfernt bzw. die
  Pinsel-Sperre gelöscht → beide rot.
- `RenderStateTests`: `beginStep` steht in der Liste der ändernden Einstiege
  und meldet `.advanced`.
- `RenderFrameTests`: jeder Frame-Schlüssel, den `packFrame` setzt, wird in
  `Main.gd` gelesen; `Main.gd` holt Seespiegel, Höhenbänder und Band-Mesh nicht
  mehr selbst.
- `game/tests/smoke.gd`: Protokoll über die echte Brücke (wartender Aufruf
  lässt das Ergebnis liegen, zweiter Start startet nichts, Schlüssel) und
  Hintergrund = synchron nach dem Laden derselben Welt.
- `game/tests/relief.gd`: der Zeitraffer-Pfad in `Main` mit echtem
  Hintergrund-Schritt (Back-Takt, Blenden) und ein Strich, der während eines
  rechnenden Schritts beginnt, ohne zu warten.

### Offene Punkte

- **Zeitsprünge** laufen weiter synchron, ein Chunk (2.000 Jahre) je Frame.
  Mit demselben Job könnten sie im Hintergrund laufen (`beginStep(chunk,
  FRAME_JUMP_CHUNK, …)` und abwarten per `await`), dann bliebe die Kamera
  auch im Sprung flüssig. Nicht Teil dieser Runde.
- **Pinsel-Nachzug** (`recomputeFlow` 35 ms, dann `renderFrame(FRAME_STROKE)`)
  bleibt synchron; das betrifft Pinsel-Frames, nicht den Zeitraffer.
- **Doppelter Upload der Vorgängerstände** (#172, `FieldTexture` mit
  `keeps_previous`): je Overlay-Takt geht die Hälfte der ~30 MB Texturdaten
  nur dafür über den Bus, den alten Stand erneut zu senden. Tauschen der beiden
  Texturen statt Kopieren halbierte das; CPU-seitig ~1 ms, GPU-seitig nicht
  gemessen.
- **QoS des Arbeits-Threads**: `.userInitiated`. Ob `.utility` unter Fremdlast
  ruhigere Frames gibt (der Schritt teilt sich die Kerne mit Godots
  Render-Thread), ist nicht gemessen.

### Reproduktion

```sh
GODOT=…/Godot.app/Contents/MacOS/Godot   # 4.7.2, offiziell
cp -R game /tmp/alt/game                 # Vorher-Stand samt bin/ und .godot/ sichern
# … umbauen, scripts/build.sh release …
RS_TIMING_SCREEN=1 RS_TIMING_RUNS=6 RS_TIMING_EXCLUSIVE=1 \
    scripts/timelapse-timing.sh /tmp/alt/game game
```

Die Bit-Gleichheit durch die Brücke (14 Takte, oben) lief als Einmal-Skript:
dieselbe Folge `step(15)` + `renderFrame(FRAME_TIMELAPSE, t)` im alten und
`beginStep(15, FRAME_TIMELAPSE, t)` + `finishStep()` im neuen Build, SHA-256 je
Puffer. Bleibend prüfen dasselbe `BackgroundJobTests` und `smoke.gd`.


---

## M. Mäandergürtel-Fenster auf mobilen Abschnitt beschränkt (Oktober 2026, Issue #174) — bit-identisch

Anlass: `meanderBeltStep` iterierte je Teilschritt über alle Knoten der wandernden
Läufe, obwohl weite Strecken (insbesondere der unbewegliche Gebirgsoberlauf mit
Abfluss unter `meanderBeltMinCells = 2000`) weder wandern noch erodieren noch
gestempelt werden. Ziel: Berechnung auf die mobilen Fenster samt Schablonen-Rändern
beschränken, strikt bit-identisch.

### Was geändert wurde

1. **`beltMigrationPlan` / Teilschritt-0-Wiederverwendung**: `meanderBeltStep`
   berechnet vor den Teilschritten die maximale Rate via `beltMigrationPlan`.
   Geometrie und Ratenvektoren werden für Teilschritt 0 direkt übernommen,
   statt sie im ersten Teilschritt identisch nochmals zu berechnen.
2. **`beltGeometry(..., minDischarge:)`**: Bei der Migration werden für Knoten
   mit `discharge < meanderBeltMinCells` die drei `heightAt`-Bilinear-Lookups
   (Längsneigung, Meereshöhe) übersprungen (`g.mob[i] = 0`), da
   `beltRatesAndErodibility` solche Knoten ohnehin per Guard ausblendet.
3. **`implicitDiffuse` Thomas-Algorithmus**: Zeilen mit $a_i = 0$ sind exakte
   Identitätszeilen ($cp=0, dx=nodes[i]$). Das Gleichungssystem entkoppelt an den
   Rändern, sodass der Vorwärts- und Rückwärtslauf exakt auf
   `firstA...lastA` mit festen Dirichlet-Rändern an `firstA - 1` und `lastA + 1`
   begrenzt werden kann.
4. **`perturb` und Verschiebungs-Schleifen**: Ratenverschiebung auf Knoten mit
   $r_i \neq 0$ beschränkt, Hash-Rauschen und Glättung in `perturb` auf
   `firstErod...lastErod`.
5. **`beltStamp` (Teil 1, mobile Teilschritte)**: Früher Abbruch, falls keine
   mobilen Knoten vorhanden sind. `bendCurvature` auf `firstMob...lastMob`
   eingeschränkt, `floorH` auf das $\pm 2$-Sohlenfenster
   `max(0, firstMob - 2)...min(c - 1, lastMob + 2)` und der Stempel-Loop auf
   `firstMob...lastMob`.

### Bit-Identität

Vor und nach der Optimierung identischer Fingerprint:
```
n=720 world=112.4789 seed=1337 warmup=100x100.0 steps=30x100.0
fingerprint c25268a941dd4beb
```

### Gemessen

Interleaved A/B-Benchmark über 6 Runden (`/tmp/bw.base` vs `/tmp/bw.cand`,
`--repeat 3`, 30 Schritte à dt=100.0, M4 Max):

```
1 base Messung: 30 Schritte à dt=100.0 → 63.2 ms/Schritt (Minimum aus 3 Blöcken)
1 cand Messung: 30 Schritte à dt=100.0 → 62.0 ms/Schritt (Minimum aus 3 Blöcken)
2 cand Messung: 30 Schritte à dt=100.0 → 61.2 ms/Schritt (Minimum aus 3 Blöcken)
2 base Messung: 30 Schritte à dt=100.0 → 64.8 ms/Schritt (Minimum aus 3 Blöcken)
3 base Messung: 30 Schritte à dt=100.0 → 64.2 ms/Schritt (Minimum aus 3 Blöcken)
3 cand Messung: 30 Schritte à dt=100.0 → 62.8 ms/Schritt (Minimum aus 3 Blöcken)
4 cand Messung: 30 Schritte à dt=100.0 → 63.4 ms/Schritt (Minimum aus 3 Blöcken)
4 base Messung: 30 Schritte à dt=100.0 → 64.3 ms/Schritt (Minimum aus 3 Blöcken)
5 base Messung: 30 Schritte à dt=100.0 → 63.7 ms/Schritt (Minimum aus 3 Blöcken)
5 cand Messung: 30 Schritte à dt=100.0 → 63.6 ms/Schritt (Minimum aus 3 Blöcken)
6 cand Messung: 30 Schritte à dt=100.0 → 62.8 ms/Schritt (Minimum aus 3 Blöcken)
6 base Messung: 30 Schritte à dt=100.0 → 65.1 ms/Schritt (Minimum aus 3 Blöcken)
```

| Stand | Runden | Median | Minimum |
|---|---|---:|---:|
| Base (`/tmp/bw.base`) | 63.2, 64.8, 64.2, 64.3, 63.7, 65.1 | 64.25 ms/Schritt | 63.2 ms/Schritt |
| Cand (`/tmp/bw.cand`) | 62.0, 61.2, 62.8, 63.4, 63.6, 62.8 | 62.80 ms/Schritt | 61.2 ms/Schritt |

Differenz: **−1.45 ms/Schritt** (Cand war in allen 6 Runden schneller).

Pass-Tabelle (`simperf --repeat 3`, letzter Block):

| Pass | base | cand | Delta |
|---|---:|---:|---:|
| `belt.migrate` | 6.44 ms/Schritt (10.0 %) | 5.14 ms/Schritt (8.4 %) | **−1.30 ms/Schritt (−20.2 %)** |
| `belt.stamp` | 7.31 ms/Schritt (11.3 %) | 7.22 ms/Schritt (11.8 %) | **−0.09 ms/Schritt** |
| `belt.*` gesamt | 13.75 ms/Schritt | 12.36 ms/Schritt | **−1.39 ms/Schritt (−10.1 %)** |

## N. Sim-Kern, dritte Runde für #174, Oktober 2026

Startstand `7b7a880`, Branch `t3/174-sim-perf-r3`. Gemessen am 17.10.2026
auf Apple M4 Max, 16 Kerne, 64 GiB, macOS 26.7, Apple Swift 6.4.
Release-Build mit Swift-5-Sprachmodus. Andere Agenten bauten und testeten auf
derselben Maschine. Deshalb ausschließlich interleaved A/B, je Runde wechselnd
A B bzw. B A, je Prozess `simperf --repeat 1`. Produktionspaarung n = 720,
world = 112,4789, Seed 1337, Einlauf 100 × 100 Jahre, Messblock 30 × 100 Jahre.
Die Mediane beziehen sich auf alle Runden, nicht auf das Minimum.

Start-Binary `/tmp/simperf.r3-start`, Profil mit `--repeat 3`: Blöcke
73,1 / 70,8 / 70,5 ms/Schritt. Diese Einzelmessung dient nur zur Hotspot-Suche.
Im letzten Block: Priority-Flood 15,96, MFD 7,27, Gürtel-Stempel 7,93,
Gürtel-Migration 5,59, Eis 4,51, Inzision 3,97 ms/Schritt. Ergänzend
`sample <pid> 10` während desselben Harness-Pfads. Das Sample umfasst auch den
Einlauf und ersetzt keinen A/B-Vergleich.

Vor der ersten Änderung selbst gemessene Fingerprints, jeweils mit `--hash`
und sonst unveränderten Standardargumenten:

| Seed | Start-Fingerprint |
| ---: | --- |
| 1337 | `c25268a941dd4beb` |
| 42 | `685222593c36209f` |
| 20 | `948941e9feca57df` |

### Verworfen: Heap-Pop bis zum Blatt, danach aufwärts einsetzen

Der volle Abstieg entfernt den Vergleich des letzten Elements mit dem kleinsten
Kind je Ebene. Danach wandert das letzte Element entlang desselben Pfades
aufwärts. Für dieselbe Pop-Reihenfolge muss es dabei auch über GLEICHE Eltern
steigen. Ein erster Versuch mit streng größeren Eltern scheiterte bereits am
Hash-Check, Seed 1337 `b809efbbd8d7a30f`, und wurde vor einer vollständigen
Messreihe korrigiert. Die korrigierte Fassung besteht alle drei Hash-Vergleiche.
Sie ist trotzdem langsamer und bleibt nicht im Code.

A = `/tmp/simperf.r3-start`, B = `/tmp/simperf.r3-heap2`.

| Runde | A ms/Schritt | B ms/Schritt | A Priority-Flood | B Priority-Flood |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 66,6 | 88,9 | 15,58 | 18,72 |
| 2 | 71,4 | 81,7 | 16,12 | 18,86 |
| 3 | 70,9 | 99,6 | 16,17 | 21,59 |
| 4 | 66,9 | 100,6 | 15,50 | 21,74 |
| 5 | 68,0 | 69,1 | 15,69 | 16,25 |
| 6 | 65,5 | 67,5 | 15,47 | 16,31 |
| Median | 67,45 | 85,30 | 15,635 | 18,790 |

Die Gesamtzeit streut durch Fremdlast stark. Auch im betroffenen Pass ist die
Variante in allen sechs Runden langsamer. Auf flachen Flächen steigt sie erst
ab und über gleiche Keys wieder auf, während die bisherige Fassung früher
abbricht. FIFO und eine andere Heap-Verzweigung wurden wegen der in §F belegten
Änderung von `order` und `floodParent` nicht umgesetzt.

### Verworfen: MFD-Nachbargewichte in 32.768-Zellen-Blöcken vorbereiten

Nachbarschaft, Gefälle und Gewichte für beide möglichen Exponenten werden
parallel vorbereitet. Die Akkumulation bleibt in `order` rückwärts, inklusive
der unveränderten Nachbarreihenfolge und des `floodParent`-Rückfalls. Die
Flächen-Schwelle entscheidet erst während der Akkumulation zwischen beiden
Exponenten. Alle drei Hashes stimmen, ebenso der zusätzliche Vergleich gegen
eine serielle Referenz auf einem ungeraden Gitter mit Exponenten 4, 2 und 1,3.

A = Start, B = `/tmp/simperf.r3-mfd-only`. Sechs Runden:

| Runde | A ms/Schritt | B ms/Schritt | A MFD | B MFD |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 72,8 | 69,0 | 7,07 | 5,61 |
| 2 | 68,8 | 110,3 | 7,38 | 11,73 |
| 3 | 79,7 | 117,5 | 7,04 | 10,81 |
| 4 | 71,8 | 83,8 | 7,02 | 8,86 |
| 5 | 75,1 | 72,5 | 7,02 | 7,10 |
| 6 | 66,9 | 66,8 | 6,92 | 5,69 |
| Median | 72,30 | 78,15 | 7,03 | 7,98 |

Die Variante trägt unter der gemessenen geteilten Last keinen Gewinn.
Einzelne gute Runden reichen nicht als Beleg. Die vielen parallelen Blockstarts
und das zusätzliche Schreiben und Lesen der Routendaten sind zusätzliche
Arbeit. Welcher Anteil die schlechteren Runden verursacht, isoliert diese
Messung nicht.

### MFD-Alternative mit gemeinsamem Parallelstart und wiederverwendbarem Puffer

Gleiche Zerlegung wie im Blockversuch, aber ein Parallelstart je MFD-Pass,
Routendaten in einem wiederverwendbaren Array. Auch die Division der Gewichte
durch ihre Summe wird vorbereitet. Die Auswahl anhand der Fläche und alle
Flächensummen bleiben seriell. Alle drei Hashes und der Referenztest stimmen.

A = Start, B = `/tmp/simperf.r3-mfd2`.

| Runde | A ms/Schritt | B ms/Schritt | A MFD | B MFD |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 67,4 | 67,5 | 6,9 | 5,1 |
| 2 | 80,4 | 67,4 | 7,78 | 5,27 |
| 3 | 77,5 | 64,9 | 7,17 | 4,54 |
| 4 | 79,9 | 69,6 | 7,06 | 5,02 |
| 5 | 72,6 | 63,8 | 6,85 | 4,62 |
| 6 | 71,4 | 68,9 | 7,47 | 5,0 |
| Median | 75,050 | 67,450 | 7,115 | 5,010 |

Im MFD-Pass fällt der Median um 2,105 ms. Der Gesamtmedian sinkt um 7,60 ms;
diese größere Differenz darf nicht vollständig dem MFD-Umbau zugeschrieben
werden. Die unveränderten Pässe schwanken mit der Fremdlast ebenfalls.
Der zusätzliche Puffer hält zwei Gewichtssätze und Nachbarindizes je Zelle.
Eine weitere Gegenprobe prüft deshalb SIMD ohne diesen Zusatzpuffer.

### Verworfen: MFD-Nachbararithmetik als SIMD

Bei inneren Zellen und den Exponenten 4 und 2 werden acht Nachbargefälle und
Potenzen als SIMD berechnet. Die Reduktion und Akkumulation bleiben seriell,
Randzellen und andere Exponenten benutzen den bisherigen Pfad. Drei Hashes
und der serielle Referenztest stimmen. A = Start, B = `/tmp/simperf.r3-mfd-simd`.

| Runde | A ms/Schritt | B ms/Schritt | A MFD | B MFD |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 72,9 | 77,3 | 7,15 | 9,74 |
| 2 | 72,1 | 73,7 | 7,17 | 9,68 |
| 3 | 68,2 | 76,8 | 6,85 | 9,7 |
| 4 | 67,9 | 83,7 | 6,96 | 10,01 |
| 5 | 67,7 | 71,2 | 6,96 | 9,41 |
| 6 | 68,4 | 72,1 | 6,97 | 9,58 |
| Median | 68,300 | 75,250 | 6,965 | 9,690 |

SIMD ist hier in allen sechs Runden langsamer. Übernommen wird die Fassung
mit gemeinsamem Parallelstart und wiederverwendbarem Puffer, nicht der
Blockversuch oder SIMD. `MFDRouteTests` vergleicht die komplette Ausgabe
bitweise gegen die serielle Referenz, inklusive beider Exponenten-Zweige,
Randzellen, flachen Flächen und eines nichtganzzahligen Exponenten. Die
Scratch-Einordnung ist in `StateInventoryTests` erfasst.

### Gegenmessung bei der Übernahme (Integrationszweig)

Unabhängig nachgemessen vor dem Cherry-Pick, M4 Max, dieselbe geteilte
Maschine (zwei weitere Agenten aktiv), interleaved, drei Stände je Runde,
Reihenfolge je Runde umgekehrt, `simperf --repeat 1`, 8 Runden:

| Stand | ms/Schritt, Runde 1–8 | Median |
| --- | --- | ---: |
| Integration `7b7a880` | 62,8 62,9 62,8 63,2 63,4 63,3 63,2 63,5 | 63,20 |
| MFD-Routen (`3133d27`) | 60,2 60,5 60,6 60,2 60,0 61,0 60,5 61,6 | 60,50 |
| dazu Inzisionsfaktor vorab parallel (WIP) | 59,7 60,4 61,1 60,6 60,2 59,6 60,6 60,4 | 60,40 |

Der MFD-Umbau spart −2,70 ms (−4,3 %) und ist in allen acht Runden
schneller. Der zusätzliche WIP-Schritt (Faktor `kErode·dt·A^m/dist` der
`outletIncision` parallel vorab statt nur `A^m`) liegt mit −0,10 ms im
Rauschen und wurde nicht übernommen; bit-identisch war er (Hash 1337/42/20).
Fingerprints nach dem Cherry-Pick: `c25268a941dd4beb` / `685222593c36209f` /
`948941e9feca57df`, unverändert.

---

## O. Sim-Kern, Runde 4 (Oktober 2026) — aktive Eis-Bounding-Box, parallele D8-Abschnitte und Gürtelschleifen, bit-identisch

Startstand `6a0dfde` (Integrationszweig nach `§M` und `§N`). Gemessen am
17.10.2026 auf Apple M4 Max (16 Kerne, 64 GiB, macOS 26.7, Swift 6.4 im
Swift-5-Sprachmodus). Wie in `§I` und `§N` liefen andere Agenten parallel auf
derselben Maschine; alle Vergleiche erfolgten daher verschränkt (interleaved
`A B`, `B A`, …) zwischen vorab gebauten Binärdateien (`/tmp/simperf.r4-start`
gegen Kandidaten), je Prozess `simperf --repeat 1` (Einlauf 100 × 100 Jahre,
Messblock 30 × 100 Jahre, `n = 720`, `world = 112,4789`).

Fingerprints vor und nach allen übernommenen Änderungen:

| Seed | Fingerprint (`simperf --hash`) |
| ---: | --- |
| 1337 | `c25268a941dd4beb` |
| 42 | `685222593c36209f` |
| 20 | `948941e9feca57df` |

### Ausgangsprofil und Hypothesen

Nach `§M` (mobiles Gürtel-Fenster) und `§N` (MFD-Routen vorab parallel) verteilte
sich ein ruhiger 30-Schritt-Messblock auf Seed 1337 (~56–68 ms/Schritt je nach
Systemlast) auf:

- `priorityFlood`: ~14,4–15,9 ms (25 %) — unter Bit-Identität ausgereizt (`§F`, `§N`).
- `belt.stamp`: ~6,8–7,0 ms (12 %) + `belt.fixedStamp`: ~1,6–1,8 ms (3 %).
- `updateIce`: ~6,1–7,9 ms (12 % auf Seed 1337, ~3,4 ms auf Seed 20).
- `belt.migrate`: ~4,8–5,0 ms (8 %).
- `computeMFDArea`: ~3,9–5,1 ms (7 %).
- `belt.couple` (`segments` + `build` + `match` + `runs`): ~2,6 ms (`segments`
  1,03–1,17 ms, `build` 1,07–1,14 ms).
- `channelCarve`: ~1,1–1,4 ms.

Daraus wurden vier gezielte Hypothesen abgeleitet und einzeln geprüft:

1. **Hypothese 1 (`belt.couple.segments` + `belt.couple.build`)**:
   In `Terrain.drainageSegments` lief zwar die Suche nach den ~753
   Abschnitts-Startzellen (Quellen und Zusammenflüsse) parallel, das Verfolgen
   der 753 disjunkten `receiver`-Ketten jedoch seriell auf einem Thread; zudem
   allokierte jeder Abschnitt ein frisches `[Int32]` ohne Größen-Vorwissen, und
   `coupleBeltToDrainage` schrieb `segOwner`/`segPos` sowie `area` über die
   Klassen-Property (mit Swift-Exklusivitäts-/COW-Prüfung je Knotenzelle).
   Da jede Kette deterministisch an einer Senke oder einem Zusammenfluss
   (`inDeg[cur] != 1`) endet und nur `receiver`/`inDeg` liest, kann jede
   Thread-Scheibe ihre Ketten direkt in `concurrentPerform` mit einem
   wiederverwendbaren `cells`-Puffer verfolgen.
2. **Hypothese 2 (`updateIce` — Roh-Zeiger-Scan + aktives Gitterfenster)**:
   - `anyCell(ice)` und `steepestIceSurfaceDrop()` lasen `ice[k]` und `h[k]`
     über die Klassen-Property (ohne `withUnsafeBufferPointer`) zweimal über
     alle 518.400 Zellen.
   - Die Gletscher- und Firnzellen (`ice[k] > 0 || (temperature[k] < 0 && snow[k] > 0)`)
     belegen auf Seed 1337 nur **5,1 %** der Gitterzellen (26.574 / 518.400) in
     einem Bounding-Box-Rechteck von **23,0 %** der Welt (`j = 135…582`,
     `i = 184…449`) bei bis zu `nSub = 27` SIA-Teilschritten je Schritt (auf
     Seed 20: **2,4 %** aktive Zellen in **21,0 %** Bounding-Box bei `nSub = 3…7`).
   - Weil Eis pro Teilschritt maximal um 1 Zelle in die 4-Nachbarschaft fließt
     (`inflow > 0` erfordert einen 4-Nachbarn mit `prate[nb] > 0`, also
     `ice[nb] > thr`), wächst der Träger aktiver Zellen im Teilschritt `s`
     (`0..<nSub`) um höchstens `reach = s + 1` Zellen in jeder Richtung. Pass 2
     muss daher nur auf dem um `s + 1` erweiterten Rechteck laufen, und Pass 1
     nur auf dem zusätzlich um `pad = max(1, swath)` erweiterten Halo (damit
     alle eingefrorenen `psurf`-, `prate`- und `pero`-Nachbarn im `swath`-Fenster
     von Pass 2 frisch berechnet sind).
3. **Hypothese 3 (`beltStamp` / `belt.fixedStamp` + `Meander.swift`)**:
   - In `beltStamp(dt:only:ageAtEnd:)` iterierte jeder mobile Teilschritt
     (`only != nil`, ~233 Aufrufe/Schritt auf Seed 1337) über
     `meander.channels.enumerated() where only.map({ $0 == ci }) ?? ...` und
     kopierte dabei jedes Mal alle ~686 `RiverChannel`-Structs, nur um 685
     davon zu verwerfen.
   - Im Schrittende-Pass (`belt.fixedStamp`, `only == nil`) wurde für alle
     wandernden Läufe (`part == 2`) sowie für alle komplett steilen Läufe
     (`firstMob == nil`) trotzdem `MeanderState.bendCurvature` berechnet und
     `floorH` (Nullen-Array der Länge `c`) allokiert, obwohl weder `bendCurv`
     noch `floorH` ohne mobile Stempel-Knoten gelesen werden.
   - In `MeanderState.beltGeometry` wurde die kumulierte Bogenlänge `cum`
     berechnet und sofort wieder verworfen, worauf `beltRatesAndErodibility`
     exakt dasselbe `cum`-Array nochmals allokierte und über `dist(...)`
     aufsummierte. Ebenso berechnete `applyBeltCutoffs` die Kanalbreite
     `beltWidthCells` je Knoten zweimal hintereinander.
4. **Hypothese 4 (`channelCarve` & verbleibende Property-Scans)**:
   In `channelCarve` wurden `receiver` und `area` innerhalb von `withBed` als
   Array-Kopie aus der Klassen-Property gebunden statt über
   `withUnsafeBufferPointer`; gleiches galt für `h`/`rain` in `updateRainWeight`
   und `h`/`snow` in `snowAreaFractions`.

---

### Experiment 1 (Übernommen): Parallele Abschnittsketten in `drainageSegments` + Roh-Puffer in `coupleBeltToDrainage`

`Terrain.drainageSegments` klemmt die Chunk-Zahl auf `Terrain.coreCount` (statt
64 Kleinst-Chunks), verfolgt die `receiver`-Kette direkt im parallelen Chunk mit
einem wiederverwendbaren `cells`-Puffer je Chunk (`Array(cells)` kopiert exakt
auf die tatsächliche Länge) und hängt die Abschnitte in unveränderter
Chunk-Reihenfolge zusammen. In `coupleBeltToDrainage` werden `segOwner`,
`segPos` und `area` über `withUnsafeMutableBufferPointer` /
`withUnsafeBufferPointer` adressiert.

10 Runden interleaved (`/tmp/simperf.r4-start` gegen `/tmp/simperf.r4-couplesegs`,
Seed 1337):

| Pass | A (Start, Mittel / Median) | B (Exp. 1, Mittel / Median) | Differenz | Siege B |
| --- | ---: | ---: | ---: | ---: |
| `belt.couple.segments` | 1,03 / 1,03 ms | **0,41 / 0,41 ms** | **−0,62 ms (−60 %)** | 10 / 10 |
| `belt.couple.build` | 1,07 / 1,07 ms | **0,99 / 0,99 ms** | **−0,08 ms (−7,5 %)** | 10 / 10 |

Beide Pässe gewinnen in allen 10 Runden, zusammen **−0,70 ms/Schritt**.

---

### Experiment 2 (Verworfen): Zweigeteilter Geometrie-Pass in `MeanderState.beltGeometry`

**Hypothese**: Wenn `beltGeometry` zuerst nur `width` und `mob` berechnet, kann
für Knoten außerhalb des mobilen Fensters `[firstMob - maxKb, lastMob + maxKb]`
das `atan2` für `g.curv` entfallen (und in `beltStamp` mit `part == 1` auch die
Normalen `g.nx`/`g.nz` außerhalb von `firstMob - 2 ... lastMob + 2`).

**Befund**: Auf Seed 1337 sind in den 39 wandernden Läufen bereits **67 %**
aller Knoten mobil (`21.745 / 32.993` Knoten je Schritt über alle Teilschritte).
Die Aufteilung in zwei Schleifen über `0..<c` sparte nur bei einem Drittel der
Knoten das `atan2`, verdoppelte aber die Schleifen- und Nachbarschafts-Arbeit
(`nodes[i - k]`, `nodes[i + k]`). Im verschränkten A/B-Test stieg `belt.stamp`
von 6,82 ms auf 7,05 ms (+0,23 ms). Vollständig verworfen.

**Zusatzbefund zu `seg` in `beltRatesAndErodibility`**: Während `cum` aus
`beltGeometry` für die Sehnen-Sinuosität (`cum[hi] - cum[lo]`) bit-identisch
wiederverwendet werden kann, darf die einzelne Segmentlänge `seg` für das
Exponentialgewicht `exp(-seg / ...)` **nicht** durch `cum[i] - cum[i - 1]`
ersetzt werden: durch die vorangegangene Addition `cum[i - 1] + dist(...)` weicht
die Differenz `cum[i] - cum[i - 1]` in IEEE-754 um bis zu 1 ULP von
`dist(nodes[i - 1], nodes[i])` ab, was den Fingerprint verändert (`cd11a10566f3a789`
statt `c25268a941dd4beb`). Mit `cum` aus `BeltGeometry` für die Sinuosität und
`dist(...)` für `seg` bleibt die Rechnung auf allen drei Seeds bit-identisch.

---

### Experiment 3 (Übernommen): `updateIce` mit aktivem Bounding-Box-Fenster und kombiniertem Roh-Zeiger-Scan

`activeIceBoundsAndSteepestDrop()` ersetzt `anyCell(ice)` und
`steepestIceSurfaceDrop()` durch einen einzigen Roh-Zeiger-Durchlauf über
`ice`, `h`, `temperature` und `snow`, der gleichzeitig `wMax` (für die
CFL-Teilschrittzahl `nSub`) und die exakte Bounding-Box `(jMin...jMax, iMin...iMax)`
aller aktiven Eis-/Firnzellen liefert. In `iceFlowSubStep` laufen Pass 1 und
Pass 2 nur noch über die im Teilschritt `s` um `s + 1` (bzw. `s + 1 + max(1, swath)`
für Pass 1) erweiterte Bounding-Box.

Isolierter A/B-Test (`/tmp/simperf.r4-couplesegs` gegen `/tmp/simperf.r4-ice`,
6 Runden je Seed):

- **Seed 1337**: `updateIce` sinkt von **7,34 ms (Med. 6,94)** auf **6,13 ms
  (Med. 6,03)** (**−1,21 ms Mittel / −0,91 ms Median**, B gewinnt 5/6 Runden).
- **Seed 20**: `updateIce` sinkt von **3,42 ms (Med. 3,43)** auf **2,83 ms
  (Med. 2,82)** (**−0,59 ms Mittel / −0,61 ms Median, −17 %**, B gewinnt 6/6 Runden).

---

### Experiment 4 (Übernommen): Direkte Kanal-Indizierung & Lazy-Allokation in `beltStamp`, `BeltGeometry.cum`, `channelCarve`

Zusammengefasst:
1. `beltStamp`: Bei `only != nil` wird direkt `only..<only+1` indiziert statt
   `meander.channels.enumerated()` über alle ~686 Kanäle zu kopieren; `bendCurv`
   und `floorH` werden nur berechnet bzw. allokiert, wenn `part != 2 && firstMob != nil`.
2. `Meander.swift`: `BeltGeometry` speichert das in `beltGeometry` ohnehin
   gebildete `cum`-Array für `beltRatesAndErodibility`; `applyBeltCutoffs`
   merkt sich die Kanalbreiten `widths[i]` aus der `maxReach`-Schleife für die
   Cutoff-Suche.
3. `channelCarve`, `updateRainWeight`, `snowAreaFractions`, `landHeightQuantiles`:
   Roh-Puffer-Zeiger (`withUnsafeBufferPointer`) statt Klassen-Property-Zugriffen.

---

### Gesamtvalidierung Runde 4 (Start gegen Endstand)

Verschränkter A/B-Vergleich zwischen `/tmp/simperf.r4-start` (`de4ba53`) und
dem kompletten Runde-4-Stand (`/tmp/simperf.r4-meander`), 8 Runden auf Seed 1337
und 6 Runden auf Seed 20:

#### Seed 1337 (8 Runden interleaved)

| Runde | A Gesamt | B Gesamt | A `updateIce` | B `updateIce` | A `couple.segments` | B `couple.segments` | A `couple.build` | B `couple.build` | A `belt.migrate` | B `belt.migrate` |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 70,6 | 68,1 | 7,84 | 6,28 | 1,15 | 0,60 | 1,14 | 1,04 | 4,92 | 4,85 |
| 2 | 71,9 | 68,2 | 8,94 | 6,20 | 1,18 | 0,59 | 1,15 | 1,01 | 5,02 | 4,86 |
| 3 | 70,5 | 67,4 | 8,86 | 6,35 | 1,32 | 0,52 | 1,15 | 1,01 | 4,99 | 4,86 |
| 4 | 68,8 | 71,7 | 8,04 | 6,37 | 1,16 | 0,49 | 1,10 | 1,02 | 4,93 | 5,03 |
| 5 | 65,3 | 61,0 | 7,17 | 5,03 | 1,10 | 0,48 | 1,09 | 0,96 | 4,91 | 4,78 |
| 6 | 71,0 | 59,6 | 8,44 | 5,03 | 1,18 | 0,44 | 1,21 | 0,96 | 5,60 | 4,76 |
| 7 | 61,7 | 62,2 | 6,24 | 5,19 | 1,04 | 0,46 | 1,06 | 0,98 | 4,84 | 4,77 |
| 8 | 70,1 | 60,2 | 7,50 | 4,98 | 1,21 | 0,49 | 1,21 | 0,99 | 5,13 | 4,70 |
| **Mittel** | **68,74** | **64,80** | **7,88** | **5,68** | **1,17** | **0,51** | **1,14** | **1,00** | **5,04** | **4,83** |
| **Median** | **70,30** | **64,80** | **7,94** | **5,70** | **1,17** | **0,49** | **1,15** | **1,00** | **4,96** | **4,81** |

Aufschlüsselung aller geänderten Pässe (Seed 1337, 8 Runden):

| Pass | A Mittel (Median) | B Mittel (Median) | Differenz Mittel (Median) | Siege B |
| --- | ---: | ---: | ---: | ---: |
| `updateIce` | 7,88 (7,94) ms | **5,68 (5,70) ms** | **−2,20 (−2,24) ms (−28 %)** | 8 / 8 |
| `belt.couple.segments` | 1,17 (1,17) ms | **0,51 (0,49) ms** | **−0,66 (−0,68) ms (−56 %)** | 8 / 8 |
| `belt.couple.build` | 1,14 (1,15) ms | **1,00 (1,00) ms** | **−0,14 (−0,15) ms (−12 %)** | 8 / 8 |
| `belt.migrate` | 5,04 (4,96) ms | **4,83 (4,81) ms** | **−0,22 (−0,15) ms (−4 %)** | 7 / 8 |
| `channelCarve` | 1,40 (1,42) ms | **1,26 (1,23) ms** | **−0,14 (−0,19) ms (−10 %)** | 6 / 8 |
| `belt.fixedStamp` | 1,78 (1,76) ms | **1,70 (1,69) ms** | **−0,08 (−0,07) ms (−4,5 %)** | 7 / 8 |
| `belt.stamp` | 7,03 (7,04) ms | **6,95 (6,98) ms** | **−0,08 (−0,06) ms (−1 %)** | 6 / 8 |
| **Gesamt (`step`)** | **68,74 (70,30) ms** | **64,80 (64,80) ms** | **−3,94 (−5,50) ms (−5,7 %)** | 6 / 8 |

#### Seed 20 (6 Runden interleaved)

| Pass | A Mittel (Median) | B Mittel (Median) | Differenz Mittel (Median) | Siege B |
| --- | ---: | ---: | ---: | ---: |
| `updateIce` | 3,39 (3,38) ms | **2,59 (2,61) ms** | **−0,80 (−0,77) ms (−24 %)** | 6 / 6 |
| `belt.couple.segments` | 0,71 (0,72) ms | **0,39 (0,40) ms** | **−0,32 (−0,32) ms (−45 %)** | 6 / 6 |
| `belt.couple.build` | 0,63 (0,63) ms | **0,56 (0,56) ms** | **−0,07 (−0,07) ms (−11 %)** | 6 / 6 |
| `belt.migrate` | 2,20 (2,21) ms | **2,14 (2,15) ms** | **−0,06 (−0,06) ms (−3 %)** | 6 / 6 |
| `channelCarve` | 0,80 (0,80) ms | **0,74 (0,74) ms** | **−0,06 (−0,06) ms (−7,5 %)** | 6 / 6 |
| `belt.fixedStamp` | 1,02 (1,02) ms | **0,99 (0,99) ms** | **−0,03 (−0,03) ms (−3 %)** | 6 / 6 |
| **Gesamt (`step`)** | **45,45 (45,50) ms** | **44,40 (44,45) ms** | **−1,05 (−1,05) ms (−2,3 %)** | 6 / 6 |

### Übernahme in den Integrationszweig

Übernommen sind nur die Teile AUSSERHALB des Gletschers: parallele
Abschnittsketten in `drainageSegments` und Roh-Puffer in
`coupleBeltToDrainage`, `beltStamp` (direkte Kanal-Indizierung, Krümmung nur
für mobile Läufe), `BeltGeometry.cum`/`applyBeltCutoffs` in `Meander.swift`
und die Roh-Zeiger in `channelCarve`, `updateRainWeight`, `snowAreaFractions`
und `landHeightQuantiles`. Die Eis-Bounding-Box (Experiment 3) bleibt draußen:
der Gletscher-Zweig (`t3/174-glacier-recal`, dt-Fix aus `docs/glacier-measurements.md`
§L) schreibt die Teilschritte von `updateIce` neu und bringt dort seine eigene,
ebenfalls bit-identische Begrenzung auf das vergletscherte Gebiet mit.

Gegenmessung der Übernahme (Pass-Tabelle `simperf --repeat 3`, je Runde
Integration `6a0dfde` und Kandidat nacheinander, 4 Runden, geteilte Maschine,
Median der Blöcke): `belt.couple.segments` 1,14 → 0,49 ms, `belt.couple.build`
1,16 → 1,08, `channelCarve` 1,27 → 1,15, `computeRain` 1,19 → 1,13,
`belt.fixedStamp` 1,67 → 1,62; `belt.stamp` 7,28 → 7,38 und `belt.migrate`
5,14 → 5,21 im Rauschen. Netto rund −0,8 ms je Schritt. Der Gesamtschritt
streute unter der Fremdlast (Load wechselnd) zu stark für eine schärfere Zahl
(8 Runden, Median 75,4 → 68,2 ms bei Einzelrunden von −14 bis +11 ms).
Fingerprints mit den übernommenen Teilen: `c25268a941dd4beb` /
`685222593c36209f` / `948941e9feca57df`, unverändert.

---

## P. Sim-Kern, Runde 5 (Oktober 2026) — Eis-Domäne und Tropfen über Roh-Puffer, bit-identisch

Startstand `aeed3b3` (Integrationszweig mit Gletscher-Nachkalibrierung),
M4 Max, geteilte Maschine (mehrere Agenten, Load stark wechselnd). Vorschläge
eines Agenten (Gemini 3.8 Flash, Branch `t3/174-sim-perf-r5b`), unabhängig
nachgemessen: Gesamtschritt 10 Runden interleaved (`simperf --repeat 1`),
dazu die Pass-Tabelle (`--repeat 3`, 4 Runden, Median der Blöcke).

| Pass | `aeed3b3` | Kandidat (alle vier Commits) | übernommen |
| --- | ---: | ---: | --- |
| `Hydraulic.erode` | 3,35 ms | 2,62 ms | ja |
| `updateIce` | 5,48 ms | 4,07 ms | ja (zeilenweise über `Terrain.parallel` neu geschrieben) |
| `updateVegetation` | 4,02 ms | 3,94 ms | nein (Gewinn im Rauschen) |
| `belt.migrate` / `belt.stamp` | 6,16 / 7,88 ms | 6,68 / 8,09 ms | nein (behaupteter Gewinn nicht reproduziert) |

Der Gesamtschritt streute unter der Fremdlast stärker als der Effekt
(10 Runden, Median 74,95 → 74,0 ms, gepaart +0,8 ms); deshalb gilt hier die
Pass-Tabelle. Der Agent hatte −2,95 ms gemeldet, seine eigene Tabelle zeigte
in den drei ruhigsten Runden den Kandidaten LANGSAMER (+1,5 … +2,0 ms) — der
Median kam aus Lastspitzen auf der Basis-Seite. Lehre: bei wechselnder Last
nicht den Gesamt-Median, sondern die gepaarten Differenzen und die
betroffenen Pässe lesen.

`iceTransportDomain` schrieb im Vorschlag aus `DispatchQueue.concurrentPerform`
heraus in Swift-Arrays (formal ein Data Race); übernommen ist die Fassung mit
je Zeile eigenem Ergebnis in Roh-Puffern und serieller Reduktion.
Fingerprints unverändert: `6ffeb97d52f8e8d9` / `9f0fb0e9ad4d8493` /
`49c9ba0762c9ee01`.


## Q. Mäandergürtel parallel, Oktober 2026 (Issue #174)

Startstand `ea85a7c`, Branch `t3/174-belt-parallel`. Gemessen auf Apple M4 Max,
16 Kerne, 64 GiB, macOS 26.7, Apple Swift 6.4, Release im Swift-5-Sprachmodus.
Die Maschine war geteilt. Alle A/B-Vergleiche wechseln je Runde A B / B A;
Schleifen mit `bash -c`. Produktionspaarung n = 720, world = 112,4789,
Seed 1337, Einlauf 100 × 100 Jahre, Messblock 30 × 100 Jahre.
`--repeat 1` misst den gesamten ersten Block; bei `--repeat 3` stammt die
Pass-Tabelle aus dem dritten Block und die ausgegebene Gesamtzeit aus dem
schnellsten Block. Beide Größen werden getrennt ausgewertet.

### Ansatz und Unabhängigkeit

Die Läufe bleiben gegenüber jedem überlappenden Vorgänger geordnet. Für jeden
Lauf wird eine geländeunabhängige Obergrenze seiner anfänglichen Rate berechnet:
Mobilität, Sättigung und Talwand-Bremse können den Betrag nur vermindern;
Beträge vor der unveränderten Ratenglättung begrenzen auch die mögliche
Auslöschung verschiedener Vorzeichen. Daraus folgt eine Obergrenze der einmal
gewählten CFL-Teilschrittzahl. Die tatsächliche Zahl wird erst am zulässigen
Ausführungspunkt aus dem aktuellen Bett berechnet und gegen diese Schranke
geprüft, nicht vor überlappenden Vorgängern.

Das Fenster enthält alle anfänglichen Knoten, je möglichem Teilschritt einen
Knotenabstand für die beiden jeweils auf einen halben Abstand geklemmten
Bewegungen, sowie den größeren Rand aus 3,5 Kanalbreiten für die Talwand und
0,5 + `meanderBarWidths` für den Stempel. Zwei zusätzliche Zellen decken
Rundung, bilineare Abfragen und die vier Nachbarn der Altarm-Pfropfen ab.
Implizite Diffusion mit nichtnegativen Koeffizienten, Cutoffs und Resample
bleiben in der konvexen Hülle. Der Sicherheitsaufschlag 1,001 auf Rate/Breite
verhindert eine zu knappe Schranke durch Rundung. Ungültige Voraussetzungen
fallen auf den bisherigen seriellen Weg zurück; die Physik bekommt keinen
neuen Deckel.

Jeder Arbeiter besitzt einen lokalen `MeanderState`, Cutoff-Index und
Altarm-Historie. Der Rausch-Schlüssel bleibt der ursprüngliche Kanalindex.
Bett, Vegetation, Bankalter und Masken sind einmal als Roh-Puffer geöffnet;
parallel werden ausschließlich disjunkte Lese- und Schreibfenster bearbeitet.
Neue Altarme und Cutoff-Zähler werden nach allen Arbeiten in ursprünglicher
Lauf-Reihenfolge eingetragen. Pfropfen entstehen weiterhin nach jedem
Teilschritt, `attachTributaries`, feste Stempel und Verlandung danach seriell.
Die Kopplung samt Diagnose-Zählern bleibt vor der Migration.

Zusätzlich reist die Geometrie des letzten Stempels zur nächsten Migration:
Breiten, Krümmung, Normalen und Bogenlängen bleiben bei unveränderter Linie
gültig, nur die Mobilität liest das frisch gestempelte Bett erneut. Ein
Bank-Saum endet, sobald außerhalb des Betts kein Sedimentbudget mehr besteht;
dort kann dann keine weitere Zelle geändert werden.

### Vorversuche und verworfene Varianten

Die Vorversuche dienten zur Auswahl; während einzelner Runden liefen eigene
Builds/Hash-Prüfungen zusätzlich zur Fremdlast. Maßgeblich ist deshalb die
abschließende, separat ausgeführte Messreihe unten.

| Variante B | A | Gesamt A / B, Median | gepaarte Δ B−A | mobile Pässe A / B, Median |
| --- | --- | ---: | ---: | ---: |
| Cache, getrennte Geometrie-/Mobilitäts-Schleifen | Start | 58,350 / 58,900 | 0,450 | 13,025 / 12,580 |
| Cache mit gemeinsamer Mobilitätsformel + Bank-Abbruch | Start | 58,350 / 58,350 | -0,500 | 13,040 / 12,045 |
| Feste Ebenen + Cache + Bank-Abbruch | Start | 60,750 / 57,300 | -1,850 | 13,110 / 11,490 |
| Konvexe Hüllen + feste Ebenen | Start | 59,050 / 59,800 | 0,550 | 12,990 / 12,205 |
| Tabelle gesättigter Querprofile | Ebenen | 57,200 / 59,850 | 2,700 | 11,610 / 11,905 |
| Abhängigkeitsplan, Tabelle, Broadcast | Ebenen | 59,100 / 58,500 | -1,500 | 11,805 / 11,895 |
| Abhängigkeitsplan ohne Tabelle, gezieltes Aufwecken | Ebenen | 57,300 / 57,650 | 0,600 | 11,700 / 11,095 |

Alle Zeiten in ms/Schritt, je vier Runden `--repeat 1`. Mobile Pässe sind in A
`belt.migrate + belt.stamp`, beim Parallelpfad `belt.schedule + belt.parallel`.
Die Summe enthält die Planung. Der erste Cache teilte die volle Geometrie
ungünstig in zwei Schleifen und wurde durch die gemeinsame skalare
Mobilitätsformel ersetzt. Die Tabelle identischer gesättigter Querprofile wird
verworfen: kein Gewinn im betroffenen Pass. Konvexe Hüllen vermindern zwar die
Überlappungen, kosten aber mehr Planung. Die Produktionsfassung verwendet
Rechtecke und einen gemeinsamen Parallelstart. Ein Lauf wartet nur auf seine
überlappenden Vorgänger, statt auf eine ganze Ebene. Der Condition-Lock schützt
alle Scheduler-Daten, gezielte Signale wecken neu ausführbare Arbeiter; am Ende
werden alle wartenden Arbeiter freigegeben.

Die erste Rechteck-Diagnose auf dem seriellen Startstand maß 1.072 mobile Läufe
über 30 Schritte, 0 vollständig isolierte Läufe, 5.860 überlappende Paare von
18.665 möglichen Paaren, 783 Ebenen insgesamt. Das sind 35,73 Läufe und 26,10
Ebenen je Schritt; 68,60 % der Laufpaare sind unabhängig. 572 von 1.072 Läufen
liegen in Ebenen mit mehreren Läufen (53,36 %). Die konvexen Hüllen erreichen
4.462 überlappende Paare, 737 Ebenen, 657 Laufplätze in mehrfach besetzten
Ebenen, aber weiterhin 0 isolierte Läufe. Diese geometrischen Anteile sind
keine Zeitanteile; die Läufe haben unterschiedliche Knoten-/Teilschrittzahlen.

Der gegatete `testBeltOverlapDiagnostic` reproduziert die Statistik
mit denselben Produktions-Fenstern; `testBeltScheduleReleasesOnlyIndependentReadyRuns`
prüft gleichzeitig aktive Läufe und sämtliche Vorgänger-Kanten.

Vor allen Änderungen selbst bestätigte Hashes auf `ea85a7c`:

| Seed / dt | Fingerprint |
| --- | --- |
| 1337 / 100 | `08d32575d5cd353a` |
| 42 / 100 | `0fd978609f8cc241` |
| 20 / 100 | `9df73cb7672f2610` |
| 1337 / 15 | `90b5a31c0d94a030` |

Der Ebenen-Kandidat bestätigt alle vier Werte, Seed 1337 zusätzlich zweimal.
Auch Cache, Hüllen, Profil-Tabelle und der gemeinsame Parallelstart wurden
jeweils vor ihrer Messung auf Seed 1337 gegen denselben Startwert geprüft.
Abschlussprüfung und vollständige Messreihe folgen unten.

### Abschließende Gesamtschritt-Messung

A = `/tmp/simperf.q-start` aus `ea85a7c`, B = `/tmp/simperf.q-end` aus dem
Quellstand `fac991d`. Zehn Runden `--repeat 1`, anschließend vier Runden
`--repeat 3`, jeweils wechselnde Reihenfolge. Während dieser abschließenden
Reihen lief kein eigener weiterer Build, Test oder Hash-Lauf. Fremdlast auf
der geteilten Maschine blieb möglich.

| Runde | A Gesamt | B Gesamt | Δ B−A | A mobile Pässe | B mobile Pässe inkl. Planung |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 58,6 | 57,3 | -1,3 | 13,07 | 10,97 |
| 2 | 59,6 | 57,7 | -1,9 | 13,08 | 11,07 |
| 3 | 58,1 | 57,7 | -0,4 | 13,02 | 11,27 |
| 4 | 59 | 56,5 | -2,5 | 13,23 | 10,83 |
| 5 | 58,1 | 56,7 | -1,4 | 12,93 | 10,95 |
| 6 | 58 | 59,3 | 1,3 | 12,87 | 11,32 |
| 7 | 58 | 57 | -1 | 13,02 | 11,02 |
| 8 | 57,6 | 57,3 | -0,3 | 12,85 | 11,04 |
| 9 | 57,7 | 55,7 | -2 | 13,01 | 10,84 |
| 10 | 58,6 | 56,8 | -1,8 | 12,95 | 10,92 |
| Median | 58,1 | 57,15 | -1,35 | 13,015 | 10,995 |

Alle Zeiten in ms/Schritt. Gesamt-Mediane **58,1 → 57,15 ms**,
Differenz der Mediane **-0,95 ms (-1,635 %)**,
gepaarter Median **-1,35 ms**; B gewinnt 9/10 Paare.
Der Median der gepaarten Differenzen der mobilen Pässe beträgt
**-2,005 ms**. Die unveränderte Priority-Flood liegt bei A/B im Median bei
14,72/15,46 ms.
Der Pass-Gewinn darf deshalb nicht als derselbe Gewinn des Gesamtschritts
angegeben werden. Diese Messung isoliert den Grund der anderen Pass-Zeiten nicht.

### Pass-Tabelle, vier Runden `--repeat 3`

Rohwerte des dritten Blocks; die erste Zeitangabe des Harness ist dagegen
das Minimum der drei Blöcke und wird hier nicht mit der Pass-Tabelle vermischt.

| Runde | A Minimum | B Minimum | A dritter Block | B dritter Block | A mobil | B mobil inkl. Planung | Δ mobil B−A |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 57,5 | 56,5 | 61 | 58,1 | 15,85 | 12,98 | -2,87 |
| 2 | 58,8 | 58,3 | 60,3 | 58,3 | 15,65 | 13,05 | -2,6 |
| 3 | 57,4 | 56,7 | 59,3 | 57,7 | 15,51 | 12,92 | -2,59 |
| 4 | 59,4 | 57,7 | 61,9 | 58,5 | 16,03 | 13,12 | -2,91 |

| Pass | A Median | B Median | Δ Mediane | Median der gepaarten Δ |
| --- | ---: | ---: | ---: | ---: |
| Migration + Stempel inkl. Planung | 15,75 | 13,015 | -2,735 | -2,735 |
| `belt.stamp` | 9,355 | — | — | — |
| `belt.migrate` | 6,395 | — | — | — |
| `belt.parallel` | — | 12,795 | — | — |
| `belt.schedule` | — | 0,22 | — | — |
| `belt.fixedStamp` | 1,55 | 1,47 | -0,08 | -0,06 |
| `belt.attach` | 1,265 | 1,21 | -0,055 | -0,045 |
| `priorityFlood` | 14,805 | 15,38 | 0,575 | 0,57 |
| `computeMFDArea` | 4,24 | 4,32 | 0,08 | 0,035 |
| `updateIce` | 2,785 | 2,775 | -0,01 | -0,045 |
| `Hydraulic.erode` | 1,97 | 1,935 | -0,035 | -0,005 |

`belt.parallel` misst die Wandzeit des gesamten parallelen Abschnitts auf dem
aufrufenden Thread, einschließlich Synchronisation und Historien-Übernahme.
Es addiert keine CPU-Zeiten der Arbeiter. `belt.schedule` kommt hinzu.

Das Ziel **mindestens 4 ms weniger im Gesamtschritt ist nicht erreicht**.
Übernommen wird ein kleinerer, bit-identischer Gewinn. Eine neue Zusage für
Abnahmepunkt 48 gegenüber `main` folgt daraus allein nicht: `main` wurde in
dieser Runde nicht erneut mitgemessen. Die 51,9/59,8 ms aus dem Auftrag gehören
zu dessen eigener Messreihe und werden nicht mit diesen Werten verrechnet.

### Abschlussprüfung nach Rebase

`git rebase t3/issue-174-integration` meldete „up to date“; der lokale
Integrationsstand war weiterhin `ea85a7c`. Die Sim-Quellen des gemessenen
`fac991d` bleiben damit unverändert. Nach dem Rebase erneut vollständige
Pflichtsuite, danach die gegatete Überlappungs-Diagnose und ein regulärer
Release-Build des Harness. Alle vier Hash-Fälle wurden nach dem Rebase jeweils
zweimal mit `SimCore/.build/release/simperf` ausgeführt:

| Seed / dt | Start `ea85a7c` | Ende, Lauf 1 | Ende, Lauf 2 |
| --- | --- | --- | --- |
| 1337 / 100 | `08d32575d5cd353a` | `08d32575d5cd353a` | `08d32575d5cd353a` |
| 42 / 100 | `0fd978609f8cc241` | `0fd978609f8cc241` | `0fd978609f8cc241` |
| 20 / 100 | `9df73cb7672f2610` | `9df73cb7672f2610` | `9df73cb7672f2610` |
| 1337 / 15 | `90b5a31c0d94a030` | `90b5a31c0d94a030` | `90b5a31c0d94a030` |

Vor dem Rebase ebenfalls alle vier Werte bestätigt, Seed 1337 / dt 100
zusätzlich wiederholt. Die Hashes umfassen das komplette Zustands-Inventar,
nicht nur die Kanalgeometrie.

Die Pflichtsuite lief vor und nach dem Rebase mit
`swift test -c release --package-path SimCore`:
je **599 Tests, 69 regulär übersprungen, 0 Fehler**. Laufzeit der Tests
186,696 bzw. 185,957 Sekunden, jeweils ohne Build-Zeit. Enthalten sind
`testBeltIsDeterministic`, alle Mäander-/Gürtel-Wächter, `FingerprintTests` und
`DtInvariance`. Zwei unabhängige Quelltext-Reviews (Standards und Auftrag)
fanden keine bestätigten Korrektheitsverletzungen. Die Extension wurde nicht
gebaut.

Die abschließende Rechteck-Diagnose der tatsächlichen Produktionsfenster zählt
5.862 überlappende Paare von 18.665, also **68,59 % unabhängige Paare**.
Gegenüber dem ersten Diagnose-Prototyp kommen durch den Sicherheitsaufschlag
auf die Breite zwei konservative Kanten hinzu. Unverändert sind **1.072 Läufe,
0 isolierte Läufe, 783 Ebenen**, davon **283 mehrfach besetzte Ebenen
(36,14 %)** mit **572 Läufen (53,36 %)**. Der Abhängigkeitsplan kann unabhängige
Läufe verschiedener Ebenen gleichzeitig bearbeiten; die Ebenenzahlen
beschreiben den Graphen, nicht die gemessene CPU-Auslastung.

---

## S. Sim-Kern, Runde 7 (Oktober 2026) — MFD-Routen-Speicher, Inzisions-Gates, Braid-Gate und Carve-Vorfilter vorab, bit-identisch

Startstand `e6d15ea` (Integrationszweig), Branch `t3/174-sim-perf-r7`. Gemessen
am 18.10.2026 auf Apple M4 Max (16 Kerne, 64 GiB, macOS 26.7, Apple Swift 6.4 im
Swift-5-Sprachmodus). Geteilte Maschine: Alle Vergleiche laufen verschränkt
(interleaved, `A B` / `B A` je Runde wechselnd), je 8 Runden, je Prozess
`simperf --repeat 3` (Einlauf 100 × 100 Jahre, drei Messblöcke à 30 × 100 Jahre,
n = 720, world = 112,4789, Seed 1337). Pass-Tabelle = dritter Block,
Gesamtzeit = Minimum der Blöcke (wie §Q). Ausgewertet werden die gepaarten
Differenzen; der Gesamtschritt trennt unter Fremdlast keine Sub-Millisekunden-
Effekte (Lehre aus §P/§Q), die Pass-Zeilen tun es. Vier Änderungen, jede einzeln
gemessen und als eigener Commit übernommen; Baseline `/tmp/simperf.r7-old`.

Fingerprints (`simperf --hash`), nach JEDEM der vier Commits erneut geprüft und
unverändert:

| Seed / dt | Fingerprint |
| ---: | --- |
| 1337 / 100 | `08d32575d5cd353a` |
| 42 / 100 | `0fd978609f8cc241` |
| 20 / 100 | `9df73cb7672f2610` |
| 1337 / 15 | `90b5a31c0d94a030` |

### Änderung 1 (übernommen): MFD-Routen-Speicher von 256 auf ~104 Byte je Zelle geschrumpft

Die MFD-Route reiste als 256-Byte-Struct (zwei komplette `SIMD8<Double>`-
Gewichtssätze plus Zähler) durch Schreibe- und Leseschleife von `computeMFDArea`
— rund 133 MB Schreib- UND Leseverkehr je Schritt allein für den
Zwischenspeicher, obwohl die Mehrheit der Zellen Meer ist und gar keine Route
braucht. Jetzt trägt der Struct nur den dendritischen Satz (Nachbarn + Gewichte
+ Summe, 104 Byte) und wird NUR für Landzellen mit mindestens einem tieferen
Nachbarn geschrieben; der seltene disbursive Satz (Exponent `braidDispersion`)
liegt getrennt in `mfdDispersed` und wird nur für canDisperse-Zellen
geschrieben. Die Klassifikation (−1 Meer/Beckenwasser · 0 flach · c tiefe
Nachbarn, c+10 mit Dispersionsflag) reist als Int8 in `mfdRouteCounts` — für
Meerzellen bleibt vom Zwischenspeicher exakt 1 Byte. Additionskette je
Summen-Akkumulator (aufsteigend in j), Divisions-Operanden und die
Flächen-Schwelle an der angesammelten Fläche (weiterhin seriell entschieden)
sind unverändert.

A = `/tmp/simperf.r7-old`, B = C1-Binary (`a8ec392`). Pass `computeMFDArea`:

| Runde | A Pass | B Pass | Δ Pass | A Gesamt | B Gesamt | Δ Gesamt |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 6,42 | 4,80 | −1,62 | 75,2 | 73,2 | −2,0 |
| 2 | 7,28 | 5,59 | −1,69 | 74,3 | 74,1 | −0,2 |
| 3 | 8,41 | 4,78 | −3,63 | 94,1 | 77,8 | −16,3 |
| 4 | 8,10 | 7,22 | −0,88 | 91,0 | 96,1 | +5,1 |
| 5 | 7,04 | 5,38 | −1,66 | 89,1 | 87,7 | −1,4 |
| 6 | 6,06 | 5,31 | −0,75 | 71,7 | 83,6 | +11,9 |
| 7 | 6,56 | 4,73 | −1,83 | 87,6 | 76,5 | −11,1 |
| 8 | 6,06 | 4,99 | −1,07 | 74,0 | 78,5 | +4,5 |
| **Median** | 7,04 | 4,99 | **−1,64** | 82,3 | 77,2 | **−0,8** |

B gewinnt den Pass in 8/8 Runden; der Gesamtschritt in 5/8 (Fremdlast mit
Einzelrunden von −16 bis +12 ms).

### Änderung 2 (übernommen): Auslass-Inzision — Gate-Kette und kErode vorab parallel

`outletIncision` lief seriell über alle 518k Zellen und zahlte je Zelle
verstreute Lesezugriffe auf sämtliche Gate-Operanden (`h`, `underIce`, `area`,
`endorheicBasin`, `receiver`) und auf den Vegetations-/Lithologie-Faktor
(`veg`, `vegClass`, `vegTypeFactor`, `lithErodeK`), obwohl die meisten Zellen an
einem Gate scheitern. Alle Entscheidungen, die nicht vom laufend veränderten
Bett abhängen, laufen jetzt in EINEM parallelen Sweep (der auch das bisher
separat vorab gerechnete `A^m` übernimmt): die Gate-Kette als Int8 in
`incisionGate` (0 überspringen, 1 normal, 2 Weltrand), der Faktor `kErode` in
`incisionKErode`. Bit-identisch, weil der Pass nur je BESUCHTER Zelle schreibt
(`h`/`sed`/`rock` an `k` selbst — jede Zelle sieht bei ihrem Besuch noch exakt
die Pass-Startwerte) und `underIce`/`area`/`receiver`/`endorheicBasin`/`veg*`/
`lith*` im Pass überhaupt nicht geschrieben werden. Der frische
Empfänger-Höhen-Lesezugriff, die Implizit-Solver-Formel und der
Sediment/Fels-Split bleiben seriell und unverändert.

A = C1-Binary, B = C2-Binary (`4c479e5`). Pass `outletIncision`:

| Runde | A Pass | B Pass | Δ Pass | A Gesamt | B Gesamt | Δ Gesamt |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 4,74 | 3,33 | −1,41 | 73,7 | 74,8 | +1,1 |
| 2 | 4,50 | 3,53 | −0,97 | 66,2 | 71,8 | +5,6 |
| 3 | 4,35 | 2,98 | −1,37 | 69,5 | 68,0 | −1,5 |
| 4 | 6,89 | 3,47 | −3,42 | 60,4 | 74,4 | +14,0 |
| 5 | 4,08 | 2,88 | −1,20 | 65,8 | 63,5 | −2,3 |
| 6 | 3,98 | 2,98 | −1,00 | 63,0 | 62,6 | −0,4 |
| 7 | 3,73 | 2,72 | −1,01 | 59,8 | 56,3 | −3,5 |
| 8 | 3,63 | 2,77 | −0,86 | 55,9 | 55,7 | −0,2 |
| **Median** | 4,22 | 2,98 | **−1,11** | 64,8 | 67,8 | **−0,3** |

B gewinnt den Pass in 8/8 Runden; der Gesamtschritt in 5/8 (Runde 4 mit +14 ms
Fremdlast auf der B-Seite zeigt, warum nur gepaarte Differenzen zählen).

### Änderung 3 (übernommen): Braid-Gate und inaktiver Depositions-Deckel vorab parallel

`braidPass` läuft über alle Zellen in `order` rückwärts, auch wenn nur wenige
ein Braid-Reach sind; der active-Test kostete je Zelle vier verstreute
Lesezugriffe (`areaMFD`, `hf`, `h` ×2). Er lässt sich vorab und parallel
entscheiden, weil seine Operanden bis zum eigenen Besuch unverändert bleiben:
`hf` und `areaMFD` schreibt der Pass gar nicht, und `h[k]` ändert sich
ausschließlich im Funnel von k's EIGENEM Besuch (`erodeCell`/`depositCell`
schreiben nur die Zelle `k`, s. Bed-Funnel). Dasselbe gilt für den
Depositions-Deckel der inaktiven Landzellen (`hf + braidDeltaCeiling − h`), der
mitvorberechnet in `braidDepositCeil` reist. Der serielle Loop liest ein
Status-Byte (`braidStatus`: 0 Meer, 1 inaktives Land, 2 aktiv) und geht nur die
Wege, die der Originalcode auch gegangen wäre.

A = C2-Binary, B = C3-Binary (`a0324c3`). Pass `braidPass`:

| Runde | A Pass | B Pass | Δ Pass | A Gesamt | B Gesamt | Δ Gesamt |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 2,40 | 2,30 | −0,10 | 58,3 | 57,6 | −0,7 |
| 2 | 2,27 | 2,15 | −0,12 | 58,1 | 57,0 | −1,1 |
| 3 | 2,27 | 2,40 | +0,13 | 57,9 | 59,8 | +1,9 |
| 4 | 2,37 | 2,30 | −0,07 | 60,2 | 60,2 | 0,0 |
| 5 | 2,25 | 2,15 | −0,10 | 57,9 | 57,7 | −0,2 |
| 6 | 2,29 | 2,30 | +0,01 | 58,0 | 59,9 | +1,9 |
| 7 | 2,30 | 2,15 | −0,15 | 57,3 | 56,7 | −0,6 |
| 8 | 2,29 | 2,17 | −0,12 | 58,1 | 57,1 | −1,0 |
| **Median** | 2,29 | 2,30 | **−0,10** | 58,05 | 57,7 | **−0,4** |

B gewinnt den Pass in 6/8 Runden, Band auf beiden Seiten eng (2,15–2,40 ms).
Ein kleiner, aber konsistenter Gewinn; die Gesamtzeit liegt im Rauschen.

### Änderung 4 (übernommen): `channelCarve` — area/Gürtel-Vorfilter vorab parallel

Nur Zellen mit `area ≥ channelFlowMinCells` außerhalb des Mäandergürtels können
überhaupt carven — eine kleine Minderheit. `area` und `inBelt` sind die
einzigen zwei Gates des Passes, deren Operanden sich während des Passes nicht
ändern; der kombinierte Obermengen-Filter läuft jetzt vorab und parallel in
`carveStatus`. Reine `continue`-Filter darf man vorziehen (ihr Ergebnis ist
pro Zelle identisch, egal in welcher Reihenfolge sie geprüft werden); alle
übrigen Gates (Meer, See-Rand, Gürtel-Flachheit) lesen frisches `h` — die
Ufer-Erosion schreibt FREMDE Zellen, `h[k]` ist zum Besuchszeitpunkt nicht der
Pass-Startwert — und bleiben unverändert im seriellen Loop, der jetzt ~95 %
der Zellen nach einem Status-Byte überspringt.

A = C3-Binary, B = C4-Binary (`5807b3c`). Pass `channelCarve`:

| Runde | A Pass | B Pass | Δ Pass | A Gesamt | B Gesamt | Δ Gesamt |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 1,46 | 0,43 | −1,03 | 57,0 | 56,8 | −0,2 |
| 2 | 1,21 | 0,44 | −0,77 | 55,7 | 57,0 | +1,3 |
| 3 | 1,35 | 0,53 | −0,82 | 61,1 | 59,1 | −2,0 |
| 4 | 1,34 | 0,45 | −0,89 | 59,2 | 58,6 | −0,6 |
| 5 | 1,26 | 0,46 | −0,80 | 59,5 | 59,8 | +0,3 |
| 6 | 1,20 | 0,46 | −0,74 | 57,7 | 58,5 | +0,8 |
| 7 | 1,20 | 0,44 | −0,76 | 57,2 | 57,3 | +0,1 |
| 8 | 1,21 | 0,45 | −0,76 | 57,9 | 57,0 | −0,9 |
| **Median** | 1,28 | 0,45 | **−0,79** | 57,55 | 57,9 | **−0,05** |

B gewinnt den Pass in 8/8 Runden (inklusive des neuen parallelen Vorfilter-
Sweeps). Der Gesamtschritt ist hier — wie in §P/§Q — zu träge, um einen
Sub-Millisekunden-Effekt unter Fremdlast zu trennen (4/8, Median −0,05).

### Gesamtschritt alt gegen Endstand

A = `/tmp/simperf.r7-old` (`e6d15ea`), B = Endstand (`5807b3c`), 8 Runden
verschränkt. Die Pass-Zeilen sind über die vier Einzelmessungen oben belegt;
hier zählt der Gesamtschritt:

| Runde | A alt | B final | Δ B−A |
| ---: | ---: | ---: | ---: |
| 1 | 63,1 | 60,1 | −3,0 |
| 2 | 60,3 | 58,1 | −2,2 |
| 3 | 62,0 | 56,7 | −5,3 |
| 4 | 58,9 | 58,8 | −0,1 |
| 5 | 57,1 | 54,1 | −3,0 |
| 6 | 57,8 | 53,7 | −4,1 |
| 7 | 58,6 | 55,2 | −3,4 |
| 8 | 58,5 | 55,4 | −3,1 |
| **Median** | 58,7 | 56,6 | **−3,05** |

B gewinnt 8/8 Paare, gepaarter Median **−3,05 ms** — konsistent mit der Summe
der Pass-Mediane (−1,64 − 1,11 − 0,10 − 0,79 = −3,64 ms abzüglich der
Vorfilter-Sweeps, die in den Pass-Zeilen bereits eingerechnet sind, plus
Messrauschen). Zur Orientierung die Pass-Tabelle je eines ruhigen Paarlaufs
(dritter Block, hintereinander, nicht gepaart): `computeMFDArea` 5,38 → 4,13,
`outletIncision` 4,02 → 2,94, `channelCarve` 1,37 → 0,55, `braidPass`
2,45 → 2,51 (im Rauschen; der gepaarte Gewinn dieser Änderung liegt bei
−0,10 ms), Gesamt 66,4 → 62,5 ms/Schritt.

### Nicht weiterverfolgt (mit Begründung)

- **`computeReceiversAndArea`** (≈ 2 ms): Die Empfänger-Suche ist bereits
  zeilenparallel mit festen 8-Offset-Zweig und Roh-Puffern; die
  Flächen-Akkumulation ist eine strikt serielle Abhängigkeitskette
  (`pa[r] += pa[k]` in `order` rückwärts — der Empfänger eines Zuflusses muss
  bereits vollständig eingesammelt sein). Kein bit-identischer Hebel mit
  klarem Kopfroom übrig.
- **`wavePass`** (≈ 1,4 ms): Eine Band-Maske (`|h − sea| ≤ waveBand`) ließe
  sich vorab berechnen, wird aber während des Passes STALE — der Pass verschiebt
  Material ZELLE-für-Zelle, Zellen können dabei ins Band ein- und austreten
  (auch der EMPFÄNGER kann aufsteigen). Der Scan selbst läuft bereits
  sequenziell über ein 4-MB-Feld mit gutem Ort.
- **`computeRain`** (≈ 1,3 ms): Der orographische EWMA-Sweep ist bereits über
  `parallel(nn)` in 64 Zeilenblöcken parallel; die Land-Mittel in
  `updateRainWeight`/`updateRunoffWeight` müssen SEQUENZIELL laufen (feste
  FP-Reihenfolge → bit-genau, AGENTS.md). Eine Block-Reduktion würde die
  Additionskette ändern — nicht erlaubt.
- **`applyUplift`** (≈ 0,6 ms): Reine per-Zelle-Arithmetik, bereits parallel
  mit Roh-Puffern; kein messbarer Kopfroom.

### Reproduktion

```sh
swift build -c release --package-path SimCore
SimCore/.build/release/simperf --hash --seed 1337        # 08d32575d5cd353a
SimCore/.build/release/simperf --hash --seed 42          # 0fd978609f8cc241
SimCore/.build/release/simperf --hash --seed 20          # 9df73cb7672f2610
SimCore/.build/release/simperf --hash --seed 1337 --dt 15  # 90b5a31c0d94a030
SimCore/.build/release/simperf --repeat 3                # Pass-Tabelle
```

Pflichtsuite nach dem Endstand (`swift test -c release --package-path SimCore`):
**611 Tests, 71 übersprungen, 0 Fehler**
(212,8 s ohne Build). Die Hashes sind Pro-Maschine-Werte (System-libm);
verglichen wird vor/nach auf DERSELBEN Maschine.

### Gegenmessung und Übernahme

Vor der Übernahme in den Integrationszweig selbst nachgemessen (2026-10-18,
M4 Max, geteilte Maschine, Last 5–9): Basis `e6d15ea` gegen die vier
Perf-Commits, acht Paare `--repeat 3` mit wechselnder Reihenfolge, Minimum
der drei Blöcke.

| Größe | Basis | Runde 7 | gepaart | Siege |
| --- | ---: | ---: | ---: | ---: |
| Gesamtschritt | 58,65 | 55,45 | **−3,25 ms** | 8/8 |
| `computeMFDArea` | 4,37 | 3,37 | −1,00 ms | 8/8 |
| `outletIncision` | 3,56 | 2,73 | −0,86 ms | 8/8 |

Hashes je zweimal gleich (1337, 42, 20 und 1337 bei dt 15). Geprüft am Code:
die Vorab-Entscheidungen von Inzision und Braid lesen nur Felder, die der
Pass nicht schreibt, oder `h` der Zelle selbst, die nur ihr eigener Besuch
ändert (`erodeCell`/`depositCell` bekommen ausschließlich die besuchte
Zelle); der `kErode`-Ausdruck ist Glied für Glied derselbe.

**Verworfen bei der Übernahme:** der verzweigungsfreie Innenteil von
`dilateDamped` (nächtlicher PR #190, dort −1,7 ms in `updateVegetation` auf
dem Linux-Host gemessen). Bit-identisch (die Uferwald-Maske ist 0/1 und wird
mit `max` und 0,65 erweitert, also nie negativ), aber hier im selben
Acht-Paar-Lauf nur −0,05 ms in `updateVegetation` (6/8): mehr Code ohne
messbaren Gewinn auf dem Referenz-Mac.

## T. Übergänge im Zeitraffer (Oktober 2026, Befund zu Punkt 50)

Einwachsen, Versiegen und Wald-Rückzug (`docs/zielbild-measurements.md`
§ Übergänge im Zeitraffer). M4 Max, Produktions-Config, Seed 1337.

**Sim-Schritt** (`simperf --repeat 1`, 8 Paare, Reihenfolge je Paar
wechselnd): `main` 56,1–56,7 ms, neu 56,0–56,9 ms; Median der Paardifferenz
+0,15 ms (0,3 %), 2 Paare schneller, eines gleich. Fingerabdruck bit-gleich.
Die erste Fassung (volles `born`-Array je Lauf, in jeder Neuabtastung
interpoliert) lag in 6/6 Paaren 0,1–1,0 ms darüber (Median +0,4 ms); seither
ist `born` leer, solange ein Lauf keinen jungen Knoten hat, und die Kopplung
setzt Geburtsjahre älter als das Einwachsen wieder auf −∞.

**Frame-Aufbereitung** (`RenderState.frame` im emulierten 60-J./Sek.-Zeitraffer,
Jahr 20.000 → 22.505, 167 Takte, 83 Uploads, 41 Band-Bauten; je Stand zwei
Läufe, abwechselnd; ad hoc gemessen, nicht eingecheckt):

| Stand | ms je Upload | ms je Frame mit Band-Bau |
| --- | ---: | ---: |
| `main` | 30,2–31,2 | 34,9–36,1 |
| erste Fassung | 33,2–33,8 | 40,6–41,3 |
| eingecheckt | 32,0–32,4 | 37,6–38,3 |

Aufgeteilt (Summe über den Lauf): Band-Bau 415 → 471 ms, davon Fluss-Schleife
+41 ms und versiegende Arme 13 ms; Wald +14 ms; Rest im Rauschen. Zwei
Ursachen der ersten Fassung lagen an Klassen-Properties in inneren Schleifen
(`matureCoverage` je Zelle im Deckungs-Stempel, `youngYear` je Zelle im
Kopplungsbau, beide mit Exklusivitätsprüfung): auf Roh-Zeiger umgestellt.
Die versiegenden Arme geben nur die unverdeckten Stücke aus. Das alles läuft
im Hintergrund-Job (`BackgroundJob`), nicht auf dem Hauptthread; je
Zeitraffer-Takt sind das gut 1 % der Hintergrund-Arbeit.

## U. Vorab-Berechnung der Auslass-Inzision auf aktive Zellen beschränkt (Oktober 2026) — bit-identisch

### Was geändert wurde

In `Terrain.outletIncision` berechnete der parallele Vorfilter bisher
`pap[k] = pow(pa[k], m)` sowie `pker[k]` für ALLE 518.400 Zellen des Gitters
vorab — auch für Ozeanzellen (`ph0[k] <= sea`), vergletscherte Zellen, Seeflächen
und abflusslose Senken. Für all diese inaktiven Zellen setzt die Gate-Kette
`pgate[k] = 0`. In der anschließenden seriellen Schleife über `order` verwirft
`if g == 0 { continue }` die Zelle sofort; weder `pap[k]` noch `pker[k]` werden
dort jemals gelesen.

Mit `guard g != 0 else { continue }` vor der `pow`- und `kErode`-Berechnung
entfallen die teuren `libm`-`pow`-Aufrufe und Tabellenabfragen für die rund
200.000+ inaktiven Ozean- und Seegitterzellen vollständig. Für alle aktiven
Zellen (`g != 0`) bleiben Eingangsgrößen, Aufrufe und Reihenfolge exakt
dieselbe Rechnung; die nachgelagerte serielle Inzision rechnet bit-identisch.

### Gemessen

Verschränkte A/B-Messung in einer Sitzung (`/tmp/simperf-old` vs `/tmp/simperf-new`,
jeweils `--repeat 3`, 30 Schritte à dt=100.0, Seed 1337):

- **Lauf 1 (alt → neu):**
  - Alt: 171,3 / 168,9 / 163,5 ms/Schritt (Minimum: 163,5 ms), `outletIncision`: 9,46 ms
  - Neu: 158,8 / 156,2 / 161,2 ms/Schritt (Minimum: 156,2 ms), `outletIncision`: 8,65 ms (−0,81 ms / −8,6 %)
- **Lauf 2 (neu → alt, umgekehrte Reihenfolge gegen VM-Drift):**
  - Neu: 162,6 / 148,8 / 151,3 ms/Schritt (Minimum: 148,8 ms), `outletIncision`: 8,11 ms
  - Alt: 161,9 / 157,7 / 159,4 ms/Schritt (Minimum: 157,7 ms), `outletIncision`: 9,24 ms (−1,13 ms / −12,2 %)

Der Pass `outletIncision` sinkt stabil um **0,8 bis 1,1 ms/Schritt** (−9 % bis −12 %).

### Bit-Identität

Fingerprints (`simperf --hash`) auf allen Seeds und Zeitschrittweiten exakt identisch:

| Seed / Konfiguration | Fingerprint vorher | Fingerprint nachher | Status |
| --- | --- | --- | --- |
| Seed 1337, dt = 100 | `7667d3585b1f1904` | `7667d3585b1f1904` | bit-identisch |
| Seed 42, dt = 100 | `758727b1ae0866a8` | `758727b1ae0866a8` | bit-identisch |
| Seed 20, dt = 100 | `629eb937b51dfe81` | `629eb937b51dfe81` | bit-identisch |
| Seed 1337, dt = 15 | `764c3535772abcdd` | `764c3535772abcdd` | bit-identisch |

## V. Vegetations-Pass: Box-Maximum zeilenweise gestrafft und Makro-Steigung in Vegetations-Klassen gegatet (Oktober 2026) — bit-identisch

### Was geändert wurde

1. **Separables Box-Maximum der Samenausbreitung gestrafft:** In `Terrain.updateVegetation`
   iterierte das Spalten-Maximum (Pass 2) bisher je Spaltenindex `i` über `dj` und griff
   mit Zeilensprüngen (`dj * nn + i`) über das Array zu. Durch Vertauschen der Schleifen
   wird für jede Zeile `j` zuerst die Startzeile kopiert und anschließend jede Nachbarzeile
   in einer linearen, cache-lokalen Schleife mit `max` akkumuliert. Das vermeidet 518.400
   `ClosedRange`-Instanziierungen und nicht-sequenzielle Speicherzugriffe. Im Zeilen-Maximum
   (Pass 1) werden die inneren Zellen für den Standardfall `dr = 2` direkt ohne
   Randprüfungen entrollt.
2. **Makro-Steigungsberechnung in `updateVegClass` gegatet:** In Pass 3 von `updateVegClass`
   wurde `Terrain.macroSlope(ph, k, nn)` bisher für jede Landzelle mit `v >= 0.12`
   berechnet (~150.000 Zellen). Die Steigung wird im Entscheidungsbaum jedoch ausschließlich
   für Auwald-Kandidaten benötigt (`prip[k] >= 0.4 && v >= 0.25 && phf[k] - ph[k] <= 0.02 && slope * 40 < 0.6`).
   Durch Kurzschlussauswertung am Ende dieser Bedingung entfallen für über 90 % der
   Landzellen 4 Speicherzugriffe und Absolutwertdifferenzen vollständig.

### Gemessen

Verschränkte A/B-Messung in einer Sitzung (`/tmp/simperf-old` vs `/tmp/simperf-new`,
jeweils `--repeat 3`, 30 Schritte à dt=100.0, Seed 1337):

- **Paar 1 (alt → neu):**
  - Alt: 161,9 / 156,7 / 164,1 ms/Schritt (Minimum: 156,7 ms), `updateVegetation`: 9,48 ms
  - Neu: 152,9 / 152,1 / 159,8 ms/Schritt (Minimum: 152,1 ms), `updateVegetation`: 8,07 ms (−1,41 ms / −14,9 %)
- **Paar 2 (neu → alt, umgekehrte Reihenfolge gegen VM-Drift):**
  - Neu: 158,8 / 162,1 / 159,2 ms/Schritt (Minimum: 158,8 ms), `updateVegetation`: 8,20 ms
  - Alt: 170,9 / 169,2 / 165,4 ms/Schritt (Minimum: 165,4 ms), `updateVegetation`: 9,77 ms (−1,57 ms / −16,1 %)

Der Pass `updateVegetation` sinkt stabil um **1,4 bis 1,6 ms/Schritt** (−15 % bis −16 %).

### Bit-Identität

Fingerprints (`simperf --hash`) auf allen Seeds und Zeitschrittweiten exakt identisch:

| Seed / Konfiguration | Fingerprint vorher | Fingerprint nachher | Status |
| --- | --- | --- | --- |
| Seed 1337, dt = 100 | `7667d3585b1f1904` | `7667d3585b1f1904` | bit-identisch |
| Seed 42, dt = 100 | `758727b1ae0866a8` | `758727b1ae0866a8` | bit-identisch |
| Seed 20, dt = 100 | `629eb937b51dfe81` | `629eb937b51dfe81` | bit-identisch |
| Seed 1337, dt = 15 | `764c3535772abcdd` | `764c3535772abcdd` | bit-identisch |

## VI. Knotenhöhen in BeltGeometry zwischengespeichert (Oktober 2026) — bit-identisch

### Was geändert wurde

In `MeanderState.beltGeometry` und `updateBeltMobility` wurde für jeden Knoten `i`
entlang der Flussläufe (`ch.nodes`) in `beltMobility` mehrfach `heightAt` aufgerufen
(`nodes[i - ks]`, `nodes[i + ks]`, `nodes[i]`). Jedes `heightAt` interpoliert
bilinear auf `bed.h`. Zusätzlich rief `beltRatesAndErodibility` für jeden Knoten `i`
beim Berechnen der Uferbremse (`wall - heightAt(nodes[i])`) erneut `heightAt(nodes[i])` auf.

Durch Speichern der Knotenhöhen in `BeltGeometry.h` (einmalig pro Knoten vorab
berechnet) entfallen alle redundanten bilinearen Abtastungen in `beltMobility` und
`beltRatesAndErodibility`. Die Knotenhöhen werden direkt aus dem Array gelesen.

### Gemessen

Verschränkte A/B-Messung in einer Sitzung (`simperf --repeat 3`, 30 Schritte à dt=100.0, Seed 1337):

- **Lauf 1 (alt → neu):**
  - Alt: 180,8 / 184,7 / 183,3 ms/Schritt (Minimum: 180,8 ms), `belt.parallel`: 45,82 ms
  - Neu: 158,4 / 163,2 / 170,8 ms/Schritt (Minimum: 158,4 ms), `belt.parallel`: 40,38 ms (−5,44 ms / −11,9 %)
- **Lauf 2 (neu → alt, umgekehrte Reihenfolge gegen VM-Drift):**
  - Neu: 175,4 / 170,7 / 164,1 ms/Schritt (Minimum: 164,1 ms), `belt.parallel`: 38,50 ms
  - Alt: 175,4 / 183,8 / 187,5 ms/Schritt (Minimum: 175,4 ms), `belt.parallel`: 45,52 ms (−7,02 ms / −15,4 %)

Der Pass `belt.parallel` sinkt stabil um **5,4 bis 7,0 ms/Schritt** (−12 % bis −15 %).

### Bit-Identität

Fingerprints (`simperf --hash`) auf Seed 1337 (dt = 100 und dt = 15), Seed 42 und Seed 20
sind vor und nach der Änderung bit-identisch.

## VII. Braid-Pass: Vorfilter gestrafft, inaktiver Depositions-Puffer entfernt und Nachbarsuche entrollt (Oktober 2026) — bit-identisch

### Was geändert wurde

In `Terrain.braidPass`:
1. **Ozeanzellen im Vorfilter sofort abfangen:** Für alle Ozeanzellen (`phf[k] <= sea`, ~40 % des Gitters) ist `active` per Definition ausgeschlossen. Durch Vorziehen des Tests `if phf[k] <= sea { pst[k] = 0; continue }` entfallen für über 200.000 Zellen die Lesezugriffe auf `areaMFD` und `h`.
2. **`braidDepositCeil`-Arbeitspuffer eliminiert:** Der 4,1-MB-Puffer (`[Double]` mit 518.400 Elementen) wurde bisher im parallelen Vorfilter für alle Landzellen berechnet und geschrieben, im anschließenden seriellen Durchlauf über `order` aber ausschließlich dann gelesen, wenn `st == 1 && qin > 0` galt — was fast nie der Fall ist (nur wo MFD-Braid-Zuflüsse Fracht in nicht-aktive Seeränder/Deltas abgeben). Weil `h[k]` und `phf[k]` bis zum Besuch von `k` exakt ihren Ausgangswerten entsprechen, wird der Deckel `max(0, phf[k] + deltaCeiling - bed.h[k])` jetzt on-demand nur noch im seltenen Fall `qin > 0` berechnet. Das spart 4,15 MB Speicherallokation und Schreib-/Lese-Verkehr je Schritt.
3. **Nachbarsuche für innere Zellen entrollt:** Wie in `computeMFDArea` und `computeReceiversAndArea` werden die 8 Nachbarn auf inneren Zellen (`0 < i < n-1, 0 < j < n-1`) ohne 2D-Schleife, Modulo/Multiplikation und Randprüfungen direkt über feste Offsets abgefragt.

### Gemessen

Verschränkte A/B-Messung in einer Sitzung (`/tmp/simperf-baseline` vs `/tmp/simperf-opt`,
jeweils `--repeat 3`, 30 Schritte à dt=100.0, Seed 1337):

- **Paar 1 (Baseline → Opt):**
  - Baseline: 172,9 / 168,3 / 166,7 ms/Schritt (Minimum: 166,7 ms), `braidPass`: 7,22 ms
  - Opt: 170,9 / 167,7 / 172,6 ms/Schritt (Minimum: 167,7 ms), `braidPass`: 6,86 ms (−0,36 ms)
- **Paar 2 (Opt → Baseline, umgekehrte Reihenfolge gegen VM-Drift):**
  - Opt: 165,9 / 164,4 / 168,5 ms/Schritt (Minimum: 164,4 ms), `braidPass`: 6,47 ms
  - Baseline: 169,5 / 178,6 / 177,5 ms/Schritt (Minimum: 169,5 ms), `braidPass`: 8,29 ms (−1,82 ms / −22 %)

Der Pass `braidPass` gewinnt in beiden Paaren messbar und stabil (−0,36 bis −1,82 ms/Schritt).

## VIII. Hangdiffusion: Flache Zellen abgefangen, Felsfaktor gegatet und Randprüfungen entrollt (Oktober 2026) — bit-identisch

### Was geändert wurde

In `Terrain.hillslopeDiffusion`:
1. **Flache Zellen sofort abfangen:** Für alle flachen Gitterzellen (gesamter Ozean, Seen und ebene Ebenen; über 40 % des Gitters) ist der Laplace-Operator `lap = hl + hr + hd + hu - 4 * ph[k]` exakt 0. Durch `if lap == 0 { psc[k] = 0; continue }` entfallen für über 200.000 Zellen die Berechnung des Gradienten, die Gleitkomma-Wurzel (`squareRoot()`), die Abfragen von `bare` und `soil` sowie die Lesezugriffe auf `psed`, `pveg`, `lithHardness` und `area` vollständig. Das Ergebnis `psc[k] = 0` ist bit-identisch zu `localK * 0.0`.
2. **Kahler-Fels-Faktor auf Hochlagen beschränkt:** Der Fels-Schutzfaktor `high = min(1, max(0, (ph[k] - 0.42) / 0.35))` ist für alle Lagen `ph[k] <= 0.42` mathematisch exakt 0.0, womit `bare = 0.0` und `1 - 0.92 * bare = 1.0` gilt. Durch Kapseln der Felsberechnung in `if ph[k] > 0.42` entfallen für alle verbleibenden Tiefland- und Hügelzellen die Gradienten-Norm, die Quadratwurzel und die Speicherzugriffe auf `sed` und `veg`.
3. **Randprüfungen für innere Zellen entrollt:** Für alle inneren Zellen (`0 < i < nn - 1, 0 < j < nn - 1`, rund 99 % des Gitters) werden die 4 Nachbarhöhen ohne bedingte Verzweigungen direkt geladen.

### Gemessen

Verschränkte A/B-Messung in einer Sitzung (`/tmp/simperf-old` vs `/tmp/simperf-new`,
jeweils `--repeat 3`, 30 Schritte à dt=100.0, Seed 1337):

- **Paar 1 (alt → neu):**
  - Alt: 182,8 / 183,7 / 178,2 ms/Schritt (Minimum: 178,2 ms), `hillslopeDiffusion`: 2,59 ms
  - Neu: 175,8 / 173,2 / 185,5 ms/Schritt (Minimum: 173,2 ms), `hillslopeDiffusion`: 1,78 ms (−0,81 ms / −31,3 %)
- **Paar 2 (neu → alt, umgekehrte Reihenfolge gegen VM-Drift):**
  - Neu: 172,5 / 177,8 / 185,8 ms/Schritt (Minimum: 172,5 ms), `hillslopeDiffusion`: 1,84 ms
  - Alt: 165,1 / 162,2 / 168,6 ms/Schritt (Minimum: 162,2 ms), `hillslopeDiffusion`: 2,26 ms (−0,42 ms / −18,6 %)

Der Pass `hillslopeDiffusion` sinkt stabil um **0,42 bis 0,81 ms/Schritt** (−19 % bis −31 %).

### Bit-Identität

Fingerprints (`simperf --hash`) auf allen Seeds und Zeitschrittweiten exakt identisch:

| Seed / Konfiguration | Fingerprint vorher | Fingerprint nachher | Status |
| --- | --- | --- | --- |
| Seed 1337, dt = 100 | `7667d3585b1f1904` | `7667d3585b1f1904` | bit-identisch |
| Seed 42, dt = 100 | `758727b1ae0866a8` | `758727b1ae0866a8` | bit-identisch |
| Seed 20, dt = 100 | `629eb937b51dfe81` | `629eb937b51dfe81` | bit-identisch |
| Seed 1337, dt = 15 | `764c3535772abcdd` | `764c3535772abcdd` | bit-identisch |




## VIII. Eine Bett-Regel für jeden Schreiber (Oktober 2026, Issue #96) — bit-identisch

### Umbau

Auslass-Inzision, Tropfenschleife und Pinsel schreiben seit #96 ausschließlich
über den Bett-Funnel; Regel (erst Sediment, dann Fels) und Gletscher-Gate
stehen einzig in `Terrain.Bed.erode/deposit`. Drei Konstruktionen dabei:

1. **Ziel-Fassung `erodeCellTo`** für die Auslass-Inzision: sie schreibt die
   Zielhöhe `hNew` EXAKT statt `h −= (h − hNew)`. Der Rundtrip
   `h − fl(h − hNew)` ist im aggressiven Regime (Abtrag > halbe Höhe, große
   Becken-Auslässe) NICHT bit-gleich zu `hNew` — Stichprobe über 20 Mio.
   Wertepaare der Inzisionsformel: **29,4 % aller Abträge weichen um 1 ulp ab**
   (im Regime `hNew < h/2`: 5,9 Mio. von 9,9 Mio. ≈ **59 %**). Die naive
   `erodeCell`-Übergabe des Deltas hätte den Fingerprint also brechen
   müssen; die Ziel-Fassung hält ihn (s. u.). Pinnning-Wächter mit
   konkretem Gegenbeispiel (h = 1.3, target = 0.3):
   `BedFunnelTests.testTargetFasciaRoundtripIsNotBitIdentical`.
2. **Eis-Zeile aus der Inzisions-Gate-Kette entfernt**: vergletscherte Zellen
   laufen jetzt durch die Vorab-Kette und die serielle Formel, der Funnel
   verwirft den Abtrag. Ergebnis bit-identisch, aber Formel-Arbeit mehr auf
   Eis-Zellen — das ist die einzige messbare Kostenstelle (s. u.).
3. **Tropfen-`deposit` rekonstruiert die Suspension-Fracht** aus dem
   `Bed.deposit`-Rückgabewert (`amount − deposited`): gesperrte Zellen
   liefern 0 zurück, die Fracht bleibt wie bisher in Suspension — dieselbe
   Arithmetik wie vor dem Umbau, bit-identisch.

### Gemessen (Apple-Silicon-Arbeitsplatz dieses Agenten, arm64, `--repeat 3`, 30 Schritte à dt=100, Seed 1337)

| Größe | vorher | nachher | Bewertung |
| --- | --- | --- | --- |
| Fingerprint `--hash` | `31835ab8b1a85069` | `31835ab8b1a85069` | bit-identisch (nach JEDEM Teilschritt geprüft) |
| ms/Schritt gesamt | 62,9 | 60,3–62,0 (2 Läufe) | im Lauf-zu-Lauf-Rauschen |
| `outletIncision` | 2,61 ms | 2,80–2,83 ms | **+0,2 ms** — Eis-Zellen rechnen die Formel, der Funnel verwirft |
| `Hydraulic.erode` | 2,12 ms | 2,09–2,18 ms | im Rauschen (Regel via `Bed.erode` inline) |

Der +0,22-ms-Posten ist der bewusste Preis dafür, dass das Eis-Gate nur noch
EINMAL steht und in keinem künftigen Pass vergessen werden kann; er beträgt
0,35 % des Schritts. Der Pinsel läuft nicht im Fingerprint (kein Nutzereingriff
im Mess-Harness); seine Funnel-Fassungen öffnen die Sicht je Zelle — einige
Tausend Zellen je Strich, irrelevant gegen den Schritt.

## IX. Zuflüsse an Vorfluter anbinden: Raster-Kandidaten vorab abgeflacht und Endknoten gefiltert (Oktober 2026) — bit-identisch

### Was geändert wurde

In `MeanderState.attachTributaries` (Pass `belt.attach`):
1. **Endknoten vorab aus dem Bin-Gitter filtern:** Die letzten 3 Knoten jedes Laufs (`nj >= ch.nodes.count - 3`) zählen per Definition nie als gültiges Mündungsziel für andere Läufe (sie liegen auf der Mündungszelle und führen den Abfluss des größeren Vorfluters). Bisher wurden sie ins Bin-Gitter eingetragen und erst in der innersten `while e >= 0`-Suchschleife je Nachbarzelle abgefragt. Durch die Vorfilterung `for ni in 0..<max(0, ch.nodes.count - 3)` entfallen diese Knoten vorab aus dem Gitter, womit das Array `flatN` und die Indexgrenzen-Prüfung in der inneren Schleife komplett entfallen.
2. **Kandidatenknoten, Gürtelbreiten und Endabflüsse vorab abflachen:** Bisher griff jeder Schritt der Nachbarsuche (`while e >= 0`) über `snap[cj].nodes[nj]`, `snap[cj].discharge.last` und `snap[cj].discharge[nj]` auf verschachtelte Array-Properties von Channel-Objekten zu und berechnete `Self.beltWidthCells` (inkl. `squareRoot()`) wiederholt für dieselben Knoten in überlappenden Suchfenstern. Durch Vorabberechnung in flache Puffer (`flatNode`, `flatWidth`, `flatQEnd`) mit vorab reservierter Kapazität (`reserveCapacity`) werden alle Feldzugriffe im Suchgitter zu einfachen Pointer-/Array-Indizierungen ohne Wiederholungsrechnung oder Property-Overhead.
3. **Closure-Allokationen eliminiert & Inverser Zellabstand:** Die dynamische Closure `reach` in `nearestBigger` wurde durch einen einfachen Bool-Zweig (`isTributary ? 0.5 * (bA + bB) : 2 * bB`) ersetzt; `qaEnd` wird pro Kanal nur noch einmal statt in jedem `nearestBigger`-Aufruf geladen; Koordinaten-zu-Bin-Divisionen wurden auf `* invCell` (0.125) umgestellt.

### Gemessen

Verschränkte A/B-Messung in einer Sitzung (`/tmp/simperf-baseline` vs `/tmp/simperf-opt`,
jeweils `--repeat 3`, 30 Schritte à dt=100.0, Seed 1337):

- **Paar 1 (Baseline → Opt):**
  - Baseline: 167,4 / 180,5 / 175,8 ms/Schritt (Minimum: 167,4 ms), `belt.attach`: 2,60 ms
  - Opt: 176,1 / 182,4 / 168,5 ms/Schritt (Minimum: 168,5 ms), `belt.attach`: 1,78 ms (−0,82 ms / −31,5 %)
- **Paar 2 (Opt → Baseline, umgekehrte Reihenfolge gegen VM-Drift):**
  - Opt: 168,7 / 183,1 / 179,2 ms/Schritt (Minimum: 168,7 ms), `belt.attach`: 1,93 ms
  - Baseline: 175,6 / 179,3 / 175,1 ms/Schritt (Minimum: 175,1 ms), `belt.attach`: 2,49 ms (−0,56 ms / −22,5 %)

Der Pass `belt.attach` sinkt stabil um **0,56 bis 0,82 ms/Schritt** (−22 % bis −31 %).

### Bit-Identität

Fingerprints (`simperf --hash`) auf Seed 1337 (dt = 100 und dt = 15), Seed 42 und Seed 20
sind vor und nach der Änderung bit-identisch.

## X. MFD-Pass: Vektor-Registerspills im Nachbar-Loop eliminiert, orthogonale Divisionen eingespart und Routenspeicher gestrafft (Oktober 2026) — bit-identisch

### Was geändert wurde

In `Terrain.computeMFDArea`:
1. **Vektor-Registerspills im inneren Nachbar-Loop eliminiert:** Im parallelen Pass 1 waren `neighbors` (`SIMD8<Int32>`) und `slopes` (`SIMD8<Double>`) lokale SIMD-Vektoren. Bei dynamischer Indizierung (`neighbors[c] = ...`, `slopes[c] = ...`) kann der Compiler keine Registerzuweisung vornehmen und generierte pro gefundenem Nachbarn vollständige Spills und Reloads aller 16 Vektorregister auf den Stack (~64 Speicherzugriffe je Zelle). Durch Vorab-Allokation temporärer Puffer je Threadscheibe (`withUnsafeTemporaryAllocation`) erfolgen Nachbar- und Gefälle-Zuweisungen als direkte skalare Schreibzugriffe ohne Spills. Erst beim Abschluss der Zelle wird der fertige Vektor geladen. Ebenso werden im seriellen Pass 2 Nachbarn und Gewichte direkt über Rohzeiger gelesen.
2. **Orthogonale Nachbar-Divisionen entfallen:** Für die vier orthogonalen Nachbarn innerer Zellen ist der Gitterabstand `dist == 1.0`. Die Gleitkomma-Division `d / 1.0` ist nach IEEE 754 bit-identisch zu `d` und wird für orthogonale Nachbarn vollständig eingespart (über 1,2 Mio. FP-Divisionen je Schritt).
3. **Routenspeicher gestrafft:** Das redundante Feld `sum` in `MFDRoute` und `MFDDispersion` wurde entfernt. Da flache Zellen und ungültige Summen bereits in Pass 1 abgefangen werden (`prc[t] = 0`), sinkt `MFDRoute` von 104 auf 96 Byte.
4. **Review-Nachbesserung (beide Punkte des Review-Bots, PR #210):** Die drei temporären Puffer von Pass 1 werden jetzt von Anfang an als skalare Typen allockiert (`Int32`/`Double`, je Kapazität 8) — die Zeiger für die Nachbarschafts-Suche und die Gewichtsschleifen kommen direkt vom `baseAddress` und kein `withMemoryRebound`-Zeiger verlässt mehr seine Closure. Zusätzlich werden die Puffer einmal je Threadscheibe vollständig initialisiert, bevor einzelne Lanes beschrieben und ganze Vektoren geladen werden (die alten lokalen `SIMD8(repeating: 0)` garantierten das je Zelle); Lanes ab `c` tragen damit definierte Werte und Pass 2 liest ohnehin nur `0..<c`. Die Vektor-Ladung am Zellenende erfolgt als unalignierter Raw-Load (`loadUnaligned(fromByteOffset:as:)`), ebenfalls ohne Neu-Bindung des Puffers. Wert-Semantik unverändert: Fingerprint A/B auf dem PR-Head vor und nach der Nachbesserung exakt gleich (`31835ab8b1a85069`, dieselbe Maschine); die Messwerte oben bleiben gültig, da die Speicherzugriffsstruktur im Inneren (skalare Schreibzugriffe, eine Vektor-Ladung je Zelle) erhalten blieb.

### Gemessen

Verschränkte A/B-Messung in einer Sitzung (`/tmp/simperf-base` vs `/tmp/simperf-opt`, 4 Paare, je `--repeat 3`, 30 Schritte à dt=100.0, Seed 1337):

- **Paar 1 (Base → Opt):**
  - Base: 190.5 / 194.8 / 185.9 ms/Schritt (Minimum: 185.9 ms), `computeMFDArea`: 24.04 ms
  - Opt: 174.2 / 172.2 / 178.7 ms/Schritt (Minimum: 172.2 ms), `computeMFDArea`: 14.59 ms (−9.45 ms / −39.3 %)
- **Paar 1 umgekehrt (Opt → Base):**
  - Opt: 167.6 / 149.6 / 160.3 ms/Schritt (Minimum: 149.6 ms), `computeMFDArea`: 13.55 ms
  - Base: 171.2 / 171.9 / 180.1 ms/Schritt (Minimum: 171.2 ms), `computeMFDArea`: 21.91 ms (−8.36 ms / −38.2 %)
- **Paar 2 (Base → Opt):**
  - Base: 182.5 / 188.4 / 178.0 ms/Schritt (Minimum: 178.0 ms), `computeMFDArea`: 20.77 ms
  - Opt: 173.9 / 171.6 / 158.9 ms/Schritt (Minimum: 158.9 ms), `computeMFDArea`: 14.17 ms (−6.60 ms / −31.8 %)
- **Paar 2 umgekehrt (Opt → Base):**
  - Opt: 187.5 / 167.7 / 167.9 ms/Schritt (Minimum: 167.7 ms), `computeMFDArea`: 14.28 ms
  - Base: 170.9 / 174.4 / 187.2 ms/Schritt (Minimum: 170.9 ms), `computeMFDArea`: 22.81 ms (−8.53 ms / −37.4 %)
- **Paar 3 (Base → Opt):**
  - Base: 175.2 / 163.5 / 178.0 ms/Schritt (Minimum: 163.5 ms), `computeMFDArea`: 21.14 ms
  - Opt: 170.4 / 158.6 / 163.4 ms/Schritt (Minimum: 158.6 ms), `computeMFDArea`: 13.19 ms (−7.95 ms / −37.6 %)
- **Paar 3 umgekehrt (Opt → Base):**
  - Opt: 162.1 / 166.2 / 172.9 ms/Schritt (Minimum: 162.1 ms), `computeMFDArea`: 14.18 ms
  - Base: 181.6 / 166.4 / 173.2 ms/Schritt (Minimum: 166.4 ms), `computeMFDArea`: 20.81 ms (−6.63 ms / −31.9 %)
- **Paar 4 (Base → Opt):**
  - Base: 172.4 / 167.0 / 180.7 ms/Schritt (Minimum: 167.0 ms), `computeMFDArea`: 21.26 ms
  - Opt: 169.6 / 155.1 / 168.0 ms/Schritt (Minimum: 155.1 ms), `computeMFDArea`: 14.29 ms (−6.97 ms / −32.8 %)
- **Paar 4 umgekehrt (Opt → Base):**
  - Opt: 174.6 / 188.3 / 187.2 ms/Schritt (Minimum: 174.6 ms), `computeMFDArea`: 14.92 ms
  - Base: 171.9 / 175.0 / 161.4 ms/Schritt (Minimum: 161.4 ms), `computeMFDArea`: 19.64 ms (−4.72 ms / −24.0 %)

Der Pass `computeMFDArea` sinkt stabil um **4.7 bis 9.5 ms/Schritt** (−24 % bis −39 %).

### Bit-Identität

Fingerprints (`simperf --hash`) auf allen Seeds und Zeitschrittweiten exakt identisch:

| Seed / Konfiguration | Fingerprint vorher | Fingerprint nachher | Status |
| --- | --- | --- | --- |
| Seed 1337, dt = 100 | `7667d3585b1f1904` | `7667d3585b1f1904` | bit-identisch |
| Seed 42, dt = 100 | `758727b1ae0866a8` | `758727b1ae0866a8` | bit-identisch |
| Seed 20, dt = 100 | `629eb937b51dfe81` | `629eb937b51dfe81` | bit-identisch |
| Seed 1337, dt = 15 | `764c3535772abcdd` | `764c3535772abcdd` | bit-identisch |


---

## Inline-Gitterkoordinaten-Rundung in Meander-Stempelung (Oktober 2026)

### Was und warum

In `Terrain.beltStampChannel`:
1. **PLT-Aufrufe von `round` durch direkte Ganzzahlabrundung eliminiert:** Die lokale Hilfsfunktion `cell(_ x: Double, _ z: Double)` wandelte Fließkomma-Koordinaten über `min(max(Int(z.rounded()), 0), nn - 1) * nn + min(max(Int(x.rounded()), 0), nn - 1)` in Gitterindizes um. `Double.rounded()` ruft unter Linux über die PLT die glibc-Funktion `round` auf (~20 Zyklen plus Stack-Frame und Register-Spills je Achse und Aufruf). `Terrain.cellIndex` verwendet kaufmännische Rundung (`Terrain.gridRound`: `c >= 0 ? (c < 0.5 ? 0 : Int(c + 0.5)) : (c > -0.5 ? 0 : Int(c - 0.5))`), die den IEEE-754-Grenzfall an `0.5.nextDown` (= `0.49999999999999994`) exakt erhält (wo eine naive Addition `x + 0.5` wegen Round-to-Nearest-Even fälschlicherweise auf 1.0 gerundet hätte). Damit ist die Rundungssemantik für alle Double-Werte bit-identisch zu `Int(coord.rounded())`, benötigt keine externen PLT-Funktionsaufrufe und inlinet direkt als schlanke Register-Operationen. Da `cell` in der Querschnittsabtastung und Profilstempelung über 1 Mio. Mal pro Sim-Schritt aufgerufen wird, entfallen damit Millionen von PLT-Sprungbefehlen und Stack-Spills.
2. **Skalar-Wiederverwendung im Querprofil:** In der Profilstempelung (`while s >= inner - 1e-9`) wurde `(1 + skew * a * e)` pro Stempelschritt neu berechnet. Da `kap = skew * a` vor der Schleife bereits berechnet vorliegt, spart `(1 + kap * e)` die redundante Multiplikation im inneren Loop.

### Gemessen (simperf, eine Sitzung, --repeat 3)

Verschränkte A/B-Messung in einer Sitzung (`/tmp/simperf-base` vs `/tmp/simperf-opt`, 2 Paare, je `--repeat 3`, 30 Schritte à dt=100.0, Seed 1337):

- **Paar 1:**
  - Base: 183.2 / 174.4 / 173.9 ms/Schritt (Minimum: 173.9 ms)
  - Opt:  153.8 / 153.6 / 154.3 ms/Schritt (Minimum: 153.6 ms)
  - Pass-Vergleich (`belt.parallel` + `belt.fixedStamp` + `belt.finishProfile`):
    - `belt.parallel`: 43.51 ms → 33.21 ms (−10.30 ms / −23.7 %)
    - `belt.fixedStamp`: 6.04 ms → 4.54 ms (−1.50 ms / −24.8 %)
    - `belt.finishProfile`: 3.22 ms → 2.51 ms (−0.71 ms / −22.0 %)
    - Summe Stempelpässe: 52.77 ms → 40.26 ms (−12.51 ms / −23.7 %)

- **Paar 2:**
  - Base: 164.6 / 169.7 / 162.3 ms/Schritt (Minimum: 162.3 ms)
  - Opt:  151.9 / 164.3 / 162.7 ms/Schritt (Minimum: 151.9 ms)
  - Pass-Vergleich:
    - `belt.parallel`: 41.01 ms → 35.35 ms (−5.66 ms / −13.8 %)
    - `belt.fixedStamp`: 5.10 ms → 4.85 ms (−0.25 ms / −4.9 %)
    - `belt.finishProfile`: 3.07 ms → 2.61 ms (−0.46 ms / −15.0 %)
    - Summe Stempelpässe: 49.18 ms → 42.81 ms (−6.37 ms / −13.0 %)

### Bit-Identität

Physik-Fingerprint (`simperf --hash`) vor und nach der Änderung exakt identisch: `7667d3585b1f1904`.

## XI. D8-Abflussakkumulation: Initialisierung mit Empfängersuche verschränkt und orthogonale Divisionen entrollt (Oktober 2026) — bit-identisch

### Was geändert wurde

In `Terrain.computeReceiversAndArea`:
1. **Initialisierungen in die zeilenparallele Empfängersuche verschränkt:** Bisher führte jeder Aufruf vor der Empfängersuche ein sequenzielles `prec.update(repeating: -1, count: cnt)` (2 MB Speicherinitialisierung auf dem Hauptthread) sowie einen separaten parallelen Durchlauf `seedFlowAccumulator` (4,15 MB Schreibzugriff über alle Kerne) aus. Da `pa` (`area`) erst in der topologischen Akkumulationsschleife am Ende des Passes gelesen wird und Meeresspiegelzellen (`phf <= sea`) Senken mit Empfänger -1 sind, werden `pa[k]` und `prec[k]` jetzt direkt im selben zeilenparallelen Durchlauf initialisiert. Dies eliminiert 39 sequenzielle Memsets und 39 separate Thread-Dispatches samt Synchronisationsbarrieren pro 30 Simulationsschritten und erspart die separaten Initialisierungsdurchläufe.
2. **Orthogonale Nachbar-Divisionen entrollt:** Für orthogonale Nachbarn innerer Zellen ist `dist == 1.0`. Die Gleitkomma-Division `d / 1.0` entfällt nach IEEE 754 bit-identisch, und da `bestSlope >= 0` gilt, ist ein Vorzeichentest vor `d > bestSlope` mathematisch redundant. Für diagonale Nachbarn bleibt die Division durch `sqrt2` hinter dem Vorzeichentest erhalten.

### Gemessen

Verschränkte A/B-Messung in einer Sitzung (`/tmp/simperf-baseline` vs `/tmp/simperf-opt`, 3 Paare, je `--repeat 3`, 30 Schritte à dt=100.0, Seed 1337):

- **Paar 1 (Base → Opt):**
  - Base: 179.7 / 192.3 / 186.4 ms/Schritt (Minimum: 179.7 ms), `computeReceiversAndArea`: 8.05 ms
  - Opt: 173.5 / 173.0 / 170.8 ms/Schritt (Minimum: 170.8 ms), `computeReceiversAndArea`: 6.94 ms (−1.11 ms / −13.8 %)
- **Paar 2 (Opt → Base, umgekehrte Reihenfolge gegen VM-Drift):**
  - Opt: 175.6 / 167.5 / 172.9 ms/Schritt (Minimum: 167.5 ms), `computeReceiversAndArea`: 6.64 ms
  - Base: 176.5 / 174.0 / 180.3 ms/Schritt (Minimum: 174.0 ms), `computeReceiversAndArea`: 7.49 ms (−0.85 ms / −11.3 %)
- **Paar 3 (Base → Opt):**
  - Base: 176.4 / 181.8 / 175.6 ms/Schritt (Minimum: 175.6 ms), `computeReceiversAndArea`: 7.52 ms
  - Opt: 162.1 / 173.1 / 185.9 ms/Schritt (Minimum: 162.1 ms), `computeReceiversAndArea`: 7.38 ms (−0.14 ms)

**Ergebnis:**
- **Pass `computeReceiversAndArea`:** Die drei Passprofile zeigen Einsparungen von **0.14 bis 1.11 ms/Schritt** (rund **−1,9 % bis −13,8 %** im isolierten Passprofil). Alle drei Paare zeigen einen niedrigeren Zeitanteil dieses Passes.
- **Gesamtschrittzeit:** Die Differenz der separat ausgewählten Prozess-Minima (`Base-Min − Opt-Min`) beträgt 6.5 bis 13.5 ms/Schritt. Ein gepaarter Block-für-Block-Vergleich zeigt dagegen kein durchgängiges Gesamtschritt-Delta (die Block-Deltas über alle neun Paare reichen von −10.3 bis +19.3 ms; in Paar 3 wird Block 3 von 175.6 auf 185.9 ms langsamer). Die Median-Verbesserungen je Paar betragen 13.4 / 3.6 / 3.3 ms. Der Gesamtschritt-Vorteil liegt damit innerhalb der typischen VM-Streuung (~5 %) und ist über ganze Schritte nicht blockweise reproduzierbar; die drei Passprofile zeigen dagegen jeweils einen Gewinn von 0.14 bis 1.11 ms.

### Bit-Identität

Fingerprints (`simperf --hash`) auf allen Seeds und Zeitschrittweiten exakt identisch:

| Seed / Konfiguration | Fingerprint vorher | Fingerprint nachher | Status |
| --- | --- | --- | --- |
| Seed 1337, dt = 100 | `7667d3585b1f1904` | `7667d3585b1f1904` | bit-identisch |
| Seed 42, dt = 100 | `758727b1ae0866a8` | `758727b1ae0866a8` | bit-identisch |
| Seed 20, dt = 100 | `629eb937b51dfe81` | `629eb937b51dfe81` | bit-identisch |
| Seed 1337, dt = 15 | `764c3535772abcdd` | `764c3535772abcdd` | bit-identisch |

### Unabhängige Nachprüfung zu PR #218 am 31. Oktober 2026

Apple M4 Max, arm64, macOS 27.2, Apple Swift 6.4. Baseline `984c444`,
PR-Code `fb4083c`; die anschließenden Änderungen betreffen nur Kommentare
und dieses Protokoll. Die Baseline verwendet eine Kopie desselben Pakets mit
`Terrain.swift` aus `984c444`. Beide Release-Binaries auf derselben Maschine,
Produktions-Config n=720, world=112.4789, Einlauf 100 × 100 Jahre,
Messung 30 × 100 Jahre, Seed 1337, sofern nicht anders angegeben.
Alle Builds, Hash- und Messläufe über `slot.sh test 2 --`.

Vollständige Zustands-Fingerprints mit `simperf --hash`, jeweils vorher = nachher:

| Konfiguration | Baseline | PR |
| --- | --- | --- |
| Seed 1337, dt=100 | `31835ab8b1a85069` | `31835ab8b1a85069` |
| Seed 42, dt=100 | `d47d5fce7d71d14d` | `d47d5fce7d71d14d` |
| Seed 20, dt=100 | `68048e685236dd61` | `68048e685236dd61` |
| Seed 1337, dt=15 | `61eaae22717a0004` | `61eaae22717a0004` |

Die Werte oben sind maschinenspezifisch. Die frühere VM-Messung bleibt separat
stehen; ihre Fingerprints sind keine plattformübergreifenden Erwartungen.

Interleaved A/B in einer Sitzung, drei Paare, Reihenfolge A/B, B/A, A/B,
je Prozess `--repeat 3`. A = Baseline, B = PR. Keine eigene Testsuite parallel.
Die Pass-Tabelle des Harness stammt jeweils aus dem dritten Block und gibt
Kosten pro Sim-Schritt an, nicht pro Pass-Aufruf. Hier je 45 D8-Aufrufe in
30 Schritten. Alle Blockzeiten unten in ms/Schritt.

| Paar, Reihenfolge | A, Blöcke 1/2/3 | B, Blöcke 1/2/3 | D8-Pass A / B, ms/Schritt | D8-Anteil A / B | Median der gepaarten Block-Deltas A−B |
| --- | --- | --- | --- | --- | --- |
| 1, A → B | 65.4 / 59.0 / 58.8 | 57.1 / 59.1 / 63.4 | 1.91 / 1.62 | 3.2 / 2.6 % | -0.1 |
| 2, B → A | 58.1 / 63.6 / 61.4 | 57.5 / 62.7 / 62.5 | 2.01 / 1.57 | 3.3 / 2.5 % | +0.6 |
| 3, A → B | 58.0 / 64.0 / 57.6 | 61.2 / 59.3 / 57.8 | 1.82 / 1.39 | 3.2 / 2.4 % | -0.2 |

Der Median der drei gepaarten Pass-Einsparungen beträgt 0,43 ms/Schritt;
die einzelnen Einsparungen betragen 0,29 / 0,44 / 0,43 ms, entsprechend
15,2 / 21,9 / 23,6 %. Der Pass belegt vorher rund 3,2 %, nachher 2,4 bis
2,6 % des jeweils dritten Sim-Blocks. Damit ist der geringere Zeitanteil
des D8-Passes auch auf dieser Maschine in allen drei Paaren sichtbar.

Die neun gepaarten Gesamtschritt-Deltas reichen von −4,6 bis +8,3 ms,
ihr Median liegt bei −0,1 ms. Ein positives Delta bedeutet schneller.
Damit ist kein reproduzierbarer Gewinn für den Gesamtschritt belegt.
Die Änderung wird ausschließlich als Optimierung des D8-Passes bewertet.

Lokale Pflichtsuite über den Ressourcen-Slot: 656 Tests, davon 79 Messläufe
planmäßig übersprungen, 0 Fehler, 292,834 Sekunden reine Testzeit.
Die GDExtension wird ausschließlich durch CI geprüft.

### Rebase nach PR #219

PR #218 auf `origin/main` bei `e282630` rebasiert. Der Anhang zur
Gitterkoordinaten-Rundung aus #219 und der D8-Anhang bleiben vollständig
erhalten. `Terrain.swift` enthält sowohl `gridRound`/`cellIndex` samt
Rundungskorrektur als auch die verschränkte D8-Initialisierung.

Erneute Verifikation auf derselben M4-Max-Maschine mit derselben Toolchain:
657 Tests, 79 übersprungen, 0 Fehler. Darunter besteht
`testBeltCellRoundingMatchesRoundedAtHalfBoundaries` aus #219.
Suite und Release-Builds liefen über `slot.sh test 2 --`.

Neue Baseline für `simperf --hash` ist `e282630`, Gegenstand der Prüfung
der rebasierte Code `8299310`. Alle vier Hash-Paare erneut über den Slot
berechnet: Seed 1337/dt=100 `31835ab8b1a85069`, Seed 42/dt=100
`d47d5fce7d71d14d`, Seed 20/dt=100 `68048e685236dd61`, Seed 1337/dt=15
`61eaae22717a0004`, jeweils Baseline = PR. Die Kopie des Baseline-Pakets
verwendet `Terrain.swift` aus `e282630`; alle anderen Paketquellen sind
zwischen Baseline und PR identisch.

Die A/B-Zeitmessung oben bleibt als Messung gegen `984c444` dokumentiert;
nach dem Rebase wurden die Pflichtsuite und die Zustands-Fingerprints neu
geprüft, keine neue Zeitmessung durchgeführt.

## XII. Gedämpfte Dilatation: Randprüfungen für innere Zellen in dilateDamped entrollt (Oktober 2026) — bit-identisch

### Was geändert wurde

In `Terrain.dilateDamped` (aufgerufen in Pass 2 von `updateVegClass` innerhalb von `updateVegetation`):
- **Randprüfungen für innere Zellen entrollt:** In jedem der 3 Dilatationsdurchläufe prüfte die bisherige Schleife für alle Zellen des Gitters 8 bedingte Verzweigungen (`if i > 0 && j > 0`, `if j > 0`, etc.), um Nachbarindizes am Rand abzufangen (über 12,4 Millionen Verzweigungen pro Schritt). Durch Trennung in innere Zeilen (`0 < j < nn - 1`) mit direkter Randbehandlung für `i = 0` und `i = nn - 1` greift die innere Spaltenschleife (`1 <= i < nn - 1`, rund 99 % aller Zellen) direkt und ohne bedingte Verzweigungen auf alle 8 Nachbarn zu. Dies eliminiert Millionen Sprungbefehle und erlaubt dem Compiler eine effiziente Vektorisierung der 8-Wege-Maximum-Reduktion.

### Gemessen

**Nachbesserung nach Review (fehlende Maschine, Konfiguration, Anteil und
Aggregationsregel; zugleich Neuvermessung nach dem Rebase auf main).**

Rahmen der Messreihe:

- **Maschine:** Apple M4 Max (Referenz-Mac des Projekts, macOS 27.2, Swift 6.4),
  in zwei Umgebungen: nativ und im CI-Toolchain-Image `swift:6.3.3-jammy`
  (Docker auf demselben Host; reproduziert die CI-Bedingungen, AGENTS.md).
- **Konfiguration:** Produktions-Paarung aus `SimConfig.production`
  (n = 720, world = 112,4789), Seed 1337, Einlauf 100 × 100 Jahre, 30
  Messschritte à dt = 100 — der simperf-Standard (`SimPerf/main.swift`).
- **Aggregationsregel:** Kennzahl je Lauf ist das Block-MINIMUM aus
  `--repeat 3` (simperf-Semantik: der am wenigsten gestörte Block); der
  Pass-Wert stammt aus der Pass-Tabelle des LETZTEN Blocks desselben Laufs,
  ist also ein Einzelblock, kein Median. Über die Paare hinweg wird je Seite
  der Median über die Läufe angegeben (interleaved, Reihenfolge abwechselnd).
- **Anteil am Sim-Schritt:** `updateVegetation` trägt nativ 4,1–4,7 %
  (Median 2,58 ms von ~59 ms), im CI-Toolchain-Image 3,3–3,4 %
  (1,84 ms von ~52 ms).

Verschränkte A/B-Messung nach dem Rebase, 6 Paare mit abwechselnder
Reihenfolge, je `--repeat 3`:

| Umgebung | Pass `updateVegetation` Basis (Median, Spanne) | Opt (Median, Spanne) | Δ Pass | Schritt-Minimum Basis → Opt |
| --- | --- | --- | --- | --- |
| M4 Max nativ | 2,58 ms (2,44–3,30) | 2,51 ms (2,37–3,10) | −0,07 ms (−2,6 %) | 58,95 → 59,40 ms |
| CI-Toolchain-Image (Docker) | 1,84 ms (1,83–1,86) | 1,80 ms (1,79–1,85) | −0,04 ms (−2,2 %) | 52,25 → 52,20 ms |

Beide Deltas liegen innerhalb der Lauf-zu-Lauf-Streuung (nativ ±0,3 ms im
Pass). **Die ursprünglich gemeldete Verbesserung reproduziert sich auf der
Referenzmaschine nicht:** Der Ersteller-Lauf (nächtliche Bot-Sitzung) maß
−1,68 bis −2,42 ms/Schritt am Pass (−18 % bis −26 %, z. B. 9,26 → 7,58 ms)
bei ~170 ms/Schritt Gesamt — ein rund 3× langsamerer Linux-Host. Dessen
Fingerabdrücke entsprechen exakt dem CI-Toolchain-Image (Tabelle unten),
die Messung lief also auf demselben Image auf anderer, langsamerer Hardware;
die Zeilen sind hier als historischer Kontext festgehalten, nicht als
reproduzierbare Referenz. Fazit auf der Referenzmaschine: die Änderung ist
gemessen kostenlos (keine Regression in Pass oder Schritt-Minimum) und
bit-identisch; der Entfall der ~12,4 Mio. bedingten Verzweigungen je Schritt
wirkt sich dort nicht mehr messbar aus — der Pass ist mit 1,8–2,6 ms zu
klein, als dass die Randbehandlung im Rauschen sichtbar würde.

Erneute Verifikation nach den weiteren Rebases (zuletzt Basis `3b75abf`, Stand
nach den Merges von #212/#218/#219 — WorldSession, Gitterkoordinaten-Rundung,
D8-Verschränkung; der Abschnitt ist dadurch § XII geworden): alle vier
Fingerprints unverändert vor == nach, Pass-Delta erneut im Rauschen
(Median 2,29 vs 2,48 ms über 3 Paare, Schritt-Minima ~55,3–56,9 vs
~55,8–59,6 ms), SimCore-Suite grün (661 Tests, 79 Mess-Gates übersprungen,
0 Fehler).

### Bit-Identität

Fingerprints (`simperf --hash`) auf allen Seeds und Zeitschrittweiten exakt
identisch, auf beiden Umgebungen der Referenzmaschine (Basis: origin/main;
Opt: PR-Head nach Rebase). Die Werte des CI-Toolchain-Images entsprechen
zugleich denen des Ersteller-Laufs — seine Bit-Identitäts-Kette ist damit
vollständig reproduziert; nativ gelten wegen der System-libm andere Werte
(Pro-Maschine-Vergleich, AGENTS.md):

| Seed / Konfiguration | CI-Toolchain-Image (swift:6.3.3-jammy) | M4 Max nativ |
| --- | --- | --- |
| Seed 1337, dt = 100 | `7667d3585b1f1904` == `7667d3585b1f1904` | `31835ab8b1a85069` == `31835ab8b1a85069` |
| Seed 1337, dt = 15 | `764c3535772abcdd` == `764c3535772abcdd` | `61eaae22717a0004` == `61eaae22717a0004` |
| Seed 42, dt = 100 | `758727b1ae0866a8` == `758727b1ae0866a8` | `d47d5fce7d71d14d` == `d47d5fce7d71d14d` |
| Seed 20, dt = 100 | `629eb937b51dfe81` == `629eb937b51dfe81` | `68048e685236dd61` == `68048e685236dd61` |

## V. Bildzeit-Budget: Render-Skalierung und Terrain-Kacheln (November 2026, Issue #235)

Frage des Issues: Wohin geht die Bildzeit, und wie viel davon lässt sich für
die Look-Vorhaben #236 bis #239 freiräumen? Ausgangsannahme aus
`docs/graphics-quality.md` § Leistung (Oktober): „Die Kosten folgen der
Vertexzahl." Diese Annahme gilt für den heutigen Stand **nicht mehr**.

Maschine: M4 Max (Referenz-Mac), Godot 4.7.2, Metal. Welt Seed 1337, Jahr
20.000, `balanced`. Kameras wie `scripts/look/shots.sh`: `diorama`
(`RS_CAMERA=diorama`), `tal` (`RS_CAMERA=valley`), `nah` (`RS_TARGET=17,10`,
`RS_PITCH=0.55`, `RS_YAW=0`, `RS_DIST=16`). Fenster maximiert: externer
6K-Bildschirm 6016×3260, eingebauter Bildschirm (`--screen 1`) 3456×2104.
Vsync und Bildraten-Deckel aus, gemessen wird der Abstand gezeichneter Bilder.
Parallel liefen vier weitere Look-Stränge auf derselben Maschine; jeder Lauf
hielt die gemeinsame GPU-Sperre und wartete, bis kein fremdes Godot mehr lief.
Läufe, in die trotzdem ein fremdes Godot startete, sind verworfen (die ersten
`nah`-Zahlen mit 290 bis 370 ms je Bild stammten daher).

### V.1 Zerlegung: wohin die Bildzeit geht

Werkzeug: `game/studies/budget/BudgetProbe.tscn`. Die Bühne schaltet im
SELBEN Prozess blockweise zwischen Zuständen um (120 Bilder je Block, die
ersten 20 zählen nicht, Reihenfolge je Runde gedreht, Runde 0 wärmt nur),
Wert je Zustand = Median der Block-Mediane. GPU-Zeitstempel je Pass liefert
Godot unter Metal nicht (`viewport_get_measured_render_time_gpu` ist 0), die
Zerlegung entsteht deshalb durch Abschalten.

```sh
RS_SEED=1337 RS_STEP=20000 RS_CAMERA=valley \
  RS_PROBE_STATES=base,noshadow,scale50,grid360,noterrain RS_PROBE_ROUNDS=4 \
  "$GODOT" --path game --maximized res://studies/budget/BudgetProbe.tscn
```

Alter Stand (origin/main `0783abf`), 6016×3260, Bildabstand Median in ms:

| Zustand | `diorama` | `tal` | `nah` |
| --- | ---: | ---: | ---: |
| alles an | 40,8 | 31,5 | 41,6 |
| ohne Sonnenschatten | 37,4 | 29,2 | |
| halbe Auflösung je Achse (bilinear) | 16,6 | 11,6 | |
| Render-Gitter 360 statt 720 (¼ der Vertices) | 34,8 | 28,3 | |
| ohne Terrain | 16,7 | 11,6 | |
| ohne SSAO | | | 31,1 |
| ohne MSAA | | | 30,7 |
| ohne Material-Schicht (`material_enabled`) | | | 30,8 |
| ohne Erosionsdetail (`detail_enabled`) | | | 32,5 |
| ohne Kronendach / Wolkenkörper / Meer / Bänder | | | 42,9 / 42,1 / 41,5 / 42,5 |

Gelesen: Ein Viertel der Vertices spart 3 bis 6 ms, die halbe Auflösung 20
bis 24 ms. Die Bildzeit ist zu rund drei Vierteln pixelgebunden. In `nah`
kosten SSAO, MSAA, Material und Erosionsdetail je rund 10 ms, Wasser, Wolken
und Kronendach je unter 1 ms. Die Oktober-Messreihe (720 / 1080 / 1440 =
16,1 / 23,7 / 32,3 ms) maß das Gitter NACH OBEN, auf einem Stand mit
leichterem Fragment-Shader; nach unten ist das Gitter heute kein Hebel.

### V.2 Render-Skalierung

`nah`, Kachel-Stand, im selben Prozess umgeschaltet:

| Verfahren | 6016×3260 | 3456×2104 |
| --- | ---: | ---: |
| nativ | 40,7 | 18,8 |
| MetalFX Spatial 0,67 | 22,4 | 11,3 |
| MetalFX Temporal 0,67 | 22,3 | |
| FSR 1.0 0,67 | 22,7 | |
| MetalFX Spatial 0,60 | | 9,5 |
| MetalFX Spatial 0,50 | 16,6 | |
| nativ ohne SSAO | | 13,9 |

`diorama`, alter Stand (PlaneMesh) im selben Prozess, 6016×3260: nativ 40,6,
bilinear 0,67 22,7, MetalFX Spatial 0,67 23,8 ms (MetalFX kostet gegenüber
bilinear rund 1 ms). 3456×2104: 18,5 / 11,2 / 11,6 ms.

Gewählt: MetalFX Spatial (sonst FSR 1.0) mit 0,67 in `balanced`, 0,5 in
`performance`, nativ in `quality` (`game/scripts/RenderScale.gd`). Temporal
spart nichts zusätzlich und hätte für die aus Texturen verschobenen Vertices
keine Bewegungsvektoren; es ist im Bild nicht geprüft. MSAA 2× bleibt an und
wirkt auf der kleineren Auflösung.

### V.3 Terrain-Kacheln

`game/scripts/TerrainTiles.gd` ersetzt das eine PlaneMesh durch 12 × 12
Kacheln zu 64 Gitterabständen, je mit eigener AABB (vorher schaltete
`extra_cull_margin = 1000` das Culling ab). Flächen-Vertrag wie vorher: ein
Vertex je Render-Gitterpunkt, Teilung entlang der Anti-Diagonale; die Godot-
Verträge (`water_geometry.gd`, `river_ribbons.gd`, `relief.gd`, `canopy.gd`)
bleiben grün, die Bilder unterscheiden sich nicht. Den Flächen-Vertrag selbst
(dieselbe Dreiecksmenge wie das PlaneMesh, keine Lücke, AABB deckt alle
Vertices auch bei Dichte 2 und 4) prüft `game/tests/terrain_tiles.gd`.

Gemessen im SELBEN Prozess gegen das alte PlaneMesh (3456×2104, nativ, ms):

| Zustand | `diorama` | `tal` | `nah` |
| --- | ---: | ---: | ---: |
| PlaneMesh (alt) | 18,9 | 15,1 | 18,3 |
| eine Kachel (720 Abstände) | 18,8 | 14,9 | 18,6 |
| 64er-Kacheln | 19,3 | 14,8 | 18,5 |
| 128er-Kacheln | | 14,4 | 18,5 |

Die Kacheln sind leistungsneutral (±0,7 ms). Culling spart wenig, weil die
Vertexarbeit klein ist; in der Totalen kosten die 144 Kacheln × 6 Pässe
(Tiefen-Vorpass, Hauptpass, vier Kaskaden) dafür rund 0,4 ms. Sie bleiben
als Struktur für #236 (Bäume je Kachel) und #238 (Vertexdichte je Kachel bis
4×, `set_density`).

Ein gemessener Fehler unterwegs: Die erste Fassung legte die Dreiecke von −z
nach +z an. Dieselbe Geometrie war damit in `diorama` 0,9 ms langsamer als
das PlaneMesh (im selben Prozess: PlaneMesh 19,0, als ArrayMesh 19,0, Kachel
19,9, Kachel mit umgekehrter Dreiecks-Reihenfolge 19,1; AABB, UV/Tangenten
und Vertex-Reihenfolge ohne Wirkung). Die Kacheln zeichnen ihre Dreiecke
deshalb in der Reihenfolge des PlaneMesh.

### V.4 Schatten

Gröbere Schattenwerfer (eigene Kachel-Instanzen nur für den Schatten, jeder
zweite Gitterpunkt, `cast_shadow = SHADOWS_ONLY`): 6016×3260, im selben
Prozess, `diorama` 41,4 → 41,1 ms, `tal` 30,5 → 30,2 ms. Die Sonnenschatten
kosten insgesamt nur 2,3 bis 3,3 ms (ohne Schatten 38,1 bzw. 28,2 ms), und
davon ist der Werfer-Pass der kleinere Teil. Verworfen; Kaskaden und
Reichweite bleiben, wie sie sind.

### V.5 Abnahme: alt gegen neu, interleaved

Flusstal-Bühne (`RS_STUDY_MODE=still|orbit|simulation`, je Lauf 10 s
Bildabstände nach 2 s Vorlauf, Zeitraffer 60 J./s), alt = origin/main
`0783abf` (nativ, PlaneMesh), neu = dieser Zweig (64er-Kacheln, MetalFX
Spatial 0,67). Je Kamera und Betrieb drei Runden, A und B abwechselnd, die
Reihenfolge je Runde gedreht. Je Lauf die GPU-Sperre; Läufe, in denen
trotzdem ein fremdes Godot lief, sind gestrichen (daher teils 2 statt 3).
Wert = Median über die Läufe, in ms.

| Viewport | Kamera | Betrieb | alt Mittel | neu Mittel | Δ Mittel | alt p95 | neu p95 | Läufe alt/neu |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 3456×2104 | `diorama` | Standbild | 18,5 | 11,9 | -36 % | 19,4 | 12,0 | 2/3 |
| 3456×2104 | `diorama` | Kamerafahrt | 18,6 | 12,1 | -35 % | 18,8 | 12,2 | 3/3 |
| 3456×2104 | `diorama` | Zeitraffer | 19,5 | 12,7 | -35 % | 21,2 | 14,2 | 3/3 |
| 3456×2104 | `tal` | Standbild | 13,8 | 8,6 | -37 % | 13,8 | 8,7 | 3/2 |
| 3456×2104 | `tal` | Kamerafahrt | 13,1 | 8,4 | -36 % | 13,6 | 8,6 | 3/3 |
| 3456×2104 | `tal` | Zeitraffer | 15,2 | 9,6 | -37 % | 16,9 | 10,0 | 3/2 |
| 3456×2104 | `nah` | Standbild | 16,9 | 10,1 | -40 % | 16,9 | 10,1 | 3/3 |
| 3456×2104 | `nah` | Kamerafahrt | 17,6 | 10,3 | -41 % | 18,1 | 10,5 | 2/3 |
| 3456×2104 | `nah` | Zeitraffer | 18,4 | 11,1 | -40 % | 19,8 | 12,1 | 2/3 |
| 6016×3260 | `diorama` | Standbild | 39,3 | 23,0 | -41 % | 40,1 | 23,4 | 3/3 |
| 6016×3260 | `diorama` | Kamerafahrt | 40,3 | 23,4 | -42 % | 41,1 | 23,8 | 3/3 |
| 6016×3260 | `diorama` | Zeitraffer | 41,4 | 24,3 | -41 % | 48,2 | 26,0 | 3/3 |
| 6016×3260 | `tal` | Standbild | 30,5 | 17,3 | -43 % | 31,2 | 17,7 | 3/3 |
| 6016×3260 | `tal` | Kamerafahrt | 29,5 | 16,7 | -43 % | 30,4 | 17,3 | 3/3 |
| 6016×3260 | `tal` | Zeitraffer | 33,2 | 19,0 | -43 % | 39,7 | 20,7 | 3/3 |
| 6016×3260 | `nah` | Standbild | 38,9 | 21,2 | -46 % | 39,7 | 21,5 | 3/2 |
| 6016×3260 | `nah` | Kamerafahrt | 40,4 | 21,9 | -46 % | 41,7 | 22,5 | 3/3 |
| 6016×3260 | `nah` | Zeitraffer | 42,1 | 23,0 | -45 % | 48,4 | 24,5 | 3/3 |

Ziele des Issues: `nah` und `tal` mindestens −40 %, `diorama` mindestens
−25 %. Bei 6016×3260 alle erreicht. Bei 3456×2104 erreicht `nah` −40 % knapp
und `diorama` −35 %; **`tal` verfehlt mit −36 bis −37 %**. Ursache: Beim
kleineren Fenster ist der auflösungsunabhängige Anteil größer. In `tal`
bleiben rund 5 ms, die nicht mit den Pixeln fallen (Sonnenschatten in den
8192er-Atlas, Vertexarbeit, CPU-Seite je Bild); die Skalierung trifft nur
den Rest. Budget 33,3 ms p95 bei 3456×2104 in `balanced`: neu höchstens
14,2 ms p95 (vorher 21,2).


Hebel, die `tal` bei 3456×2104 über die Schwelle brächten, im selben
Prozess auf dem neuen Stand gemessen (Lauf mit zwei fremden Godots, nur die
Unterschiede sind belastbar): Schattenatlas 4096 statt 8192 −0,25 ms,
Schattenreichweite 150 statt 420 Einheiten −0,2 ms, beides −0,6 ms,
Skalierung 0,6 statt 0,67 −1,0 ms. Alle drei ändern das Bild (Schattenschärfe
bzw. Weichheit) und sind deshalb nicht übernommen; das entscheidet der Eigner
am Bild.

Bildvergleich: `scripts/look/judge.sh` vorher gegen nachher, 10 Läufe je
Aufnahme: A 1, B 0, GLEICH 29 von 30. Das Abnahmeziel „kein sichtbarer
Unterschied" ist damit auch aus Sicht des Bewerters erfüllt (seine Regel
verlangt für „behalten" eine Verbesserung und meldet deshalb VERWERFEN).

Bilder: `docs/look/a-budget/kontaktbogen-*.jpg` (vorher | nachher | Vorbild)
und `ausschnitt-*.jpg` (1:1-Ausschnitt bei 6016×3260).

## XIII. Mäandergürtel: Cutoff-Vorfilter, Rohpuffer und `gridRound` in `MeanderState` (November 2026) — bit-identisch

### Was geändert wurde

In `SimCore/Sources/SimCore/Meander.swift` (`MeanderState`, Schwerpunkt im Pass `belt.parallel` und in `beltRatesAndErodibility` / `bendCurvature`):
- **Direkter Cutoff-Heißpfad (`applyBeltCutoffs`):** Zugriffe auf `nodes`, `cum`, `widths`, `ch.discharge`, `cutBinHead` und `cutBinNext` über `withUnsafe[Mutable]BufferPointer` ohne Bounds-/COW-/Exklusivitätsprüfungen; Schleifengrenze auf `0..<(c - 4)` plus `i + minSep >= c` verkürzt; `(Int, Bool)?`-Optional durch Skalare `bestJ`/`bestChute` ersetzt und invariante Konfigurationsfelder herausgezogen; Quadratabstands-Vorfilter (`d2 < reachSq` mit kleiner ULP-Reserve `reach * (1 + 1e-12) + 1e-12`) verwirft den Großteil der 3×3-Nachbarpaare vor `squareRoot()`.
- **Segmentlängen-Cache (`beltRatesAndErodibility`):** Bei `gd != 0` speichert der Rückwärtslauf `dist(nodes[i], nodes[i + 1])` in `segCache`, sodass der Vorwärtslauf dieselben Längen ohne erneute `sqrt`-Berechnung und bit-identisch wiederverwendet.
- **Inline-Gitterrundung:** Sieben `Int((...).rounded())`-Aufrufe (`bendCurvature`, `beltGeometry`, `updateBeltMobility`, `beltMobility`, zweimal `beltRatesAndErodibility`, `perturb`) durch `Terrain.gridRound(...)` ersetzt, um glibc-`round()`-PLT-Aufrufe einzusparen.

### Gemessen

Rahmen der Messreihe:

- **Maschine:** Linux x86_64 VM (`Linux 6.12.113+deb13-amd64`, 4 vCPUs, AMD EPYC-Genoa Processor), Swift 6.3.3 (`swift-6.3.3-RELEASE`, `-c release`).
- **Lastbedingungen:** Alle sechs A/B-Paare liefen nacheinander in derselben nächtlichen VM-Sitzung ohne andere eigene Hintergrund-Jobs; die VM läuft auf einem geteilten Virtualisierungs-Host ohne exklusives CPU-Pinning (erkennbar an einzelnen Block-Schwankungen in Paaren 5–6).
- **Konfiguration:** Produktions-Paarung aus `SimConfig.production` (`n = 720`, `world = 112.4789`), Seed 1337, Einlauf `100 × 100` Jahre, `30` Messschritte à `dt = 100` — `simperf --repeat 3`.
- **Aggregationsregel:** Kennzahl je Lauf ist das Block-Minimum aus `--repeat 3`; der Pass-Wert und sein Anteil am Sim-Schritt stammen jeweils zusammengehörig aus der Pass-Tabelle des letzten Blocks (Block 3) desselben Laufs. Sechs verschränkte A/B-Paare in derselben Sitzung mit abwechselnder Reihenfolge (ungerade Basis → Opt, gerade Opt → Basis).
- **Anteil am Sim-Schritt (zusammengehörig aus Block 3 der 6 A/B-Paare):** `belt.parallel` fällt im Median von `20,35 %` (Spanne `19,70–21,07 %`, `30,64–33,49 ms`) auf `18,64 %` (Spanne `17,47–19,57 %`, `27,09–29,33 ms`), entsprechend `−1,71` Prozentpunkten. (Im separaten Einzel-Vorher/Nachher-Lauf vor/nach dem Umbau entsprechend `19,9 %` → `18,2 %`, `32,76 / 164,8 ms` → `28,92 / 158,8 ms`.)

| Kennzahl (6 Paare, je `--repeat 3`) | Basis Median (Spanne) | Opt Median (Spanne) | Δ Median |
| --- | --- | --- | --- |
| Pass `belt.parallel` (letzter Block) | 31,55 ms (30,64–33,49) | 28,25 ms (27,09–29,33) | −3,30 ms (−10,5 %) |
| Anteil `belt.parallel` (letzter Block) | 20,35 % (19,70–21,07 %) | 18,64 % (17,47–19,57 %) | −1,71 Pp. |
| Schritt-Minimum (`--repeat 3`) | 151,65 ms (143,2–153,5) | 148,10 ms (141,2–150,8) | −3,55 ms (−2,3 %) |

In `belt.parallel` ist die optimierte Fassung in allen 6 Paaren ohne Überlappung schneller (`−2,06` bis `−5,50 ms` je Paar). Im Einzel-Vorher/Nachher-Vergleich vor bzw. nach dem Umbau fielen alle drei Blöcke von `162,2 / 170,8 / 164,8 ms` (Pass `belt.parallel` `32,76 ms`, `19,9 %`) auf `151,0 / 146,9 / 158,8 ms` (Pass `28,92 ms`, `18,2 %`). Bei den Schritt-Minima der 6 verschränkten Paare lag die optimierte Fassung in Paaren 1–4 über alle Blöcke hinweg vorn (`144,0` vs `151,9`, `148,7` vs `153,5`, `141,2` vs `151,4`, `147,7` vs `153,3 ms`); in den Paaren 5–6 drückte je ein Ausreißer-Block 1 der Basis (`143,2` / `143,3 ms`, gefolgt von `162,1 / 160,6` bzw. `157,3 / 162,9 ms`) das Paar-Minimum unter das der optimierten Fassung (`150,8` / `148,5 ms`), während Blöcke 2 und 3 sowie `belt.parallel` jeweils schneller blieben.

**Verifikation nach Rebase auf `c673a30` (Referenz-Mac, nur Bit-Identität belastbar):** Apple M4 Max (16 Kerne, macOS 27.2, Swift 6.4.2 `-c release`), sechs verschränkte A/B-Paare (`simperf --repeat 3`) unter paralleler Build-/Test-Last auf demselben Host (`uptime`-Last ~18):

| Kennzahl (M4 Max, 6 Paare, je `--repeat 3`) | Basis Median (Spanne) | Opt Median (Spanne) | Δ Median |
| --- | --- | --- | --- |
| Pass `belt.parallel` (letzter Block) | 13,94 ms (13,13–15,71) | 13,48 ms (12,39–14,23) | −0,46 ms (−3,3 %) |
| Anteil `belt.parallel` (letzter Block) | 22,45 % (21,8–23,0 %) | 21,20 % (19,8–22,6 %) | −1,25 Pp. |
| Schritt-Minimum (`--repeat 3`) | 58,85 ms (57,1–60,7) | 58,15 ms (56,5–63,2) | −0,70 ms (−1,2 %) |

**Wirkung unter Last nicht signifikant:** Die Spannen überlappen fast vollständig, Δ −0,46 ms bzw. −0,70 ms liegt im Rauschen der Parallellast (`belt.parallel` liegt in 5 von 6 Paaren vorn, mehr sagt die Reihe nicht). Diese Gegenprobe belegt nur, dass der Umbau nach dem Rebase bit-identisch bleibt und nicht langsamer wird; die tragende Perf-Messung ist die Linux-Reihe oben. Die SimCore-Pflichtsuite nach dem Rebase ist grün (680 Tests, 81 Mess-Gates übersprungen, 0 Fehler).

### Bit-Identität

Alle geprüften `simperf --hash`-Fingerabdrücke (`Seed 1337 / dt = 100`, `Seed 42 / dt = 100`, `Seed 20 / dt = 100`, `Seed 1337 / dt = 15`) sind auf derselben Maschine vor und nach der Änderung exakt bit-identisch — sowohl im ursprünglichen Linux-Lauf als auch nach dem Rebase auf `c673a30` auf dem Referenz-Mac (Pro-Maschine-Vergleich; keine Hex-Werte im Repo).

## XIV. D8-Empfängersuche: Diagonale Divisionen bei d <= bestSlope übersprungen (November 2026) — bit-identisch

### Was geändert wurde

Betroffen ist `Terrain.computeReceiversAndArea`.
**Diagonale Gleitkomma-Divisionen übersprungen:** In `considerDiag` wurde bisher nach dem Vorzeichentest `d <= 0` stets `s = d / sqrt2` berechnet, selbst wenn `d <= bestSlope` galt. Da `sqrt2 = 1.4142... > 1.0` gilt und die IEEE-754-Rundung monoton ist, gilt für jedes endliche `d <= bestSlope` (mit `bestSlope >= 0`) stets `fl(d / sqrt2) <= d <= bestSlope` (einschließlich `d == bestSlope == 0` und subnormaler Werte). Ein solches `d` kann `bestSlope` also nie übertreffen (`s > bestSlope` bleibt immer falsch; `NaN` gewinnt in beiden Fassungen nicht). Durch `if d <= bestSlope { return }` entfällt die Division, sobald ein früherer Nachbar bereits ein größeres oder gleiches Gefälle gesetzt hat.

Ursprünglich enthielt der PR zusätzlich einen zweiten Umbau: die Randprüfung `innerRow && i > 0 && i < nn - 1` aus der Spaltenschleife zu ziehen (`processCell(_:isInner:)` mit konstantem Argument). Die Dreifach-Messung unten zeigt, dass dieser Teil nichts Messbares beiträgt; er ist deshalb wieder entfernt. Die Erstmessung und die erste Mac-Reihe weiter unten messen noch BEIDE Umbauten zusammen.

### Erstmessung auf Linux-VM `agentbox` (historischer Kontext)

- **Maschine / Host:** Linux-VM `agentbox` (Debian GNU/Linux 13 (trixie), x86_64, Kernel 6.12, 4 vCPUs AMD EPYC-Genoa, Swift 6.3.3 / `swift-6.3.3-RELEASE`).
- **Konfiguration:** `SimConfig.production` (n = 720, world = 112,4789), Seed 1337, Einlauf 100 × 100 Jahre, 30 Messschritte à dt = 100 (`SimPerf/main.swift`).
- **Aggregationsregel:** Gesamtschrittzeit = Block-Minimum aus `--repeat 3`; Pass-Wert `computeReceiversAndArea` = Einzelblock-Wert aus der Pass-Tabelle des dritten Blocks (`SimPerf/main.swift:140–165`).
- **Anteil am Sim-Schritt:** ~7,3–8,6 ms je Schritt (~4,7–5,6 % bei ~150–160 ms/Schritt).

Verschränkte A/B-Messung (3 Paare, abwechselnde Reihenfolge, je `--repeat 3`):

- **Paar 1 (Base → Opt):**
  - Base: 147.9 / 160.2 / 153.0 ms/Schritt (Min: 147.9 ms), `computeReceiversAndArea`: 8.56 ms (5.6%)
  - Opt: 150.5 / 165.1 / 156.3 ms/Schritt (Min: 150.5 ms), `computeReceiversAndArea`: 7.72 ms (4.9%) (−0.84 ms / −9.8 %)
- **Paar 2 (Opt → Base):**
  - Opt: 158.2 / 157.1 / 152.9 ms/Schritt (Min: 152.9 ms), `computeReceiversAndArea`: 7.33 ms (4.8%)
  - Base: 160.9 / 159.9 / 153.7 ms/Schritt (Min: 153.7 ms), `computeReceiversAndArea`: 7.68 ms (5.0%) (−0.35 ms / −4.6 %)
- **Paar 3 (Base → Opt):**
  - Base: 150.0 / 157.0 / 151.9 ms/Schritt (Min: 150.0 ms), `computeReceiversAndArea`: 7.69 ms (5.1%)
  - Opt: 164.4 / 162.6 / 159.3 ms/Schritt (Min: 159.3 ms), `computeReceiversAndArea`: 7.54 ms (4.7%) (−0.15 ms / −2.0 %)

Zusammenfassung VM-Lauf: Pass-Median Basis 7,69 ms (Spanne 7,68–8,56 ms) vs. Opt 7,54 ms (Spanne 7,33–7,72 ms), Delta der Mediane −0,15 ms (−2,0 %), Median der gepaarten Pass-Deltas −0,35 ms (Deltas −0,84 / −0,35 / −0,15); Gesamtschritt-Minima Basis-Median 150,0 ms vs. Opt-Median 152,9 ms; Gegenlauf des Orchestrators 7,44 → 7,39 ms (Δ −0,05 ms). Wegen der kleinen Stichprobe (3 Einzelblock-Werte je Stand), überlappender Spannen und starker VM-Streuung (±5–9 ms) ist der Pass-Effekt **auf der Linux-VM nicht von der Streuung unterscheidbar**.

### Erste Mac-Reihe nach Rebase auf `origin/main` (beide Umbauten, unter Fremdlast)

- **Maschine / Host:** Apple M4 Max (Referenz-Mac des Projekts, arm64, macOS 27.2 / Darwin 27.2.0, Apple Swift 6.4.2). Basis: `origin/main` (`c673a30`), Opt: rebasierter PR-Stand (gleiches Paket, einziger Unterschied ist `Terrain.swift`).
- **Konfiguration:** `SimConfig.production` (n = 720, world = 112,4789), Seed 1337, Einlauf 100 × 100 Jahre, 30 Messschritte à dt = 100, je Lauf `--repeat 3`.
- **Aggregationsregel:** 6 balancierte, verschränkte A/B-Paare in einer Sitzung (3× Base → Opt, 3× Opt → Base). Gesamtschritt = Block-Minimum aus `--repeat 3`; Pass `computeReceiversAndArea` = Wert des dritten Blocks (je 50 Aufrufe in 30 Schritten). Über die 6 Paare wird je Stand der Median samt Spanne sowie der Median der gepaarten Pass-Deltas ausgewiesen. Hinweis: Auf dem Host liefen parallel andere Builds/Tests.
- **Anteil am Sim-Schritt:** ~2,0–2,9 ms je Schritt (~2,8–4,3 % bei ~60–68 ms/Schritt).

| Paar | Reihenfolge | Basis Blöcke 1/2/3 (Min) | Opt Blöcke 1/2/3 (Min) | Pass Basis → Opt (Anteil, 50 Aufrufe) | Δ Pass (Opt − Basis) |
| --- | --- | --- | --- | --- | ---: |
| 1 | Base → Opt | 65.4 / 77.9 / 66.2 (65.4) | 64.3 / 63.0 / 63.0 (63.0) | 2.23 ms (3.4%) → 1.87 ms (3.0%) | −0.36 ms (−16.1 %) |
| 2 | Opt → Base | 67.4 / 65.3 / 71.6 (65.3) | 73.0 / 69.6 / 65.2 (65.2) | 2.49 ms (3.5%) → 2.01 ms (3.1%) | −0.48 ms (−19.3 %) |
| 3 | Base → Opt | 75.5 / 62.1 / 67.2 (62.1) | 64.8 / 63.3 / 59.0 (59.0) | 2.89 ms (4.3%) → 1.67 ms (2.8%) | −1.22 ms (−42.2 %) |
| 4 | Opt → Base | 80.3 / 67.7 / 65.6 (65.6) | 62.8 / 60.4 / 75.9 (60.4) | 1.92 ms (2.9%) → 2.88 ms (3.8%) | +0.96 ms (+50.0 %) |
| 5 | Base → Opt | 64.0 / 63.3 / 66.9 (63.3) | 61.6 / 59.7 / 66.5 (59.7) | 2.40 ms (3.6%) → 1.96 ms (2.9%) | −0.44 ms (−18.3 %) |
| 6 | Opt → Base | 66.2 / 69.6 / 70.9 (66.2) | 71.6 / 79.4 / 68.2 (68.2) | 2.75 ms (3.9%) → 2.28 ms (3.3%) | −0.47 ms (−17.1 %) |

**Zusammenfassung (M4 Max, 6 Paare):**
- **Pass `computeReceiversAndArea` (letzter Block):**
  - Basis: Median **2,45 ms** (Spanne 1,92–2,89 ms)
  - Opt: Median **1,99 ms** (Spanne 1,67–2,88 ms)
  - Delta der Mediane: **−0,46 ms (−18,8 %)**
  - Median der gepaarten Pass-Deltas: **−0,46 ms** (5 von 6 Paaren schneller um 0,36–1,22 ms; einziger Ausreißer ist Paar 4 mit einer Lastspitze von 75,9 ms im dritten Opt-Block)
- **Gesamtschritt-Minima:** Basis-Median 65,35 ms (Spanne 62,1–66,2 ms) vs. Opt-Median 61,70 ms (Spanne 59,0–68,2 ms).

### Dreifach-Messung: Basis / nur Gate / beide Umbauten (Referenz-Mac)

Auf das Review hin (welcher Teil bringt die Einsparung?) drei Binärdateien aus demselben Paket, einziger Unterschied `Terrain.swift`: **Basis** = `origin/main` (`c673a30`), **Gate** = Basis plus nur `if d <= bestSlope { return }`, **Voll** = Gate plus Schleifenteilung (der damalige PR-Stand `eef0ce0`).

- **Maschine:** Apple M4 Max, macOS 27.2, Apple Swift 6.4.2. Ein ruhiger Host war nicht zu haben: parallel liefen andere Builds, die 1-Minuten-Last lag während der Reihe bei 9,5–17. Die Zahlen sind deshalb ein Lastbefund, kein Ruhewert.
- **Konfiguration:** `SimConfig.production` (n = 720, world = 112,4789), Seed 1337, Einlauf 100 × 100 Jahre, 30 Messschritte à dt = 100, je Lauf `--repeat 3`.
- **Aggregationsregel:** 6 Runden, jede der 6 Reihenfolgen der drei Stände genau einmal (jeder Stand steht je zweimal an Position 1, 2 und 3). Pass-Wert = Pass-Tabelle des dritten Blocks (50 Aufrufe). Je Stand Median samt Spanne, dazu der Median der gepaarten Deltas innerhalb derselben Runde.

| Runde | Reihenfolge | Basis | Gate | Voll |
| --- | --- | ---: | ---: | ---: |
| 1 | Basis, Gate, Voll | 1.82 | 1.66 | 1.88 |
| 2 | Gate, Voll, Basis | 1.70 | 2.72 | 1.77 |
| 3 | Voll, Basis, Gate | 1.71 | 1.60 | 1.64 |
| 4 | Basis, Voll, Gate | 2.31 | 1.86 | 1.75 |
| 5 | Gate, Basis, Voll | 1.97 | 1.63 | 1.67 |
| 6 | Voll, Gate, Basis | 2.20 | 1.56 | 1.61 |

(ms je Schritt im Pass `computeReceiversAndArea`, Anteil ~2,6–4,4 % am Schritt von ~57–63 ms.)

- Basis: Median **1,90 ms** (Spanne 1,70–2,31)
- Gate: Median **1,65 ms** (Spanne 1,56–2,72; der Ausreißer 2,72 ms in Runde 2 ist der einzige Wert über 1,9 ms)
- Voll: Median **1,71 ms** (Spanne 1,61–1,88)
- Gepaarte Deltas Gate − Basis: −0,16 / +1,02 / −0,11 / −0,45 / −0,34 / −0,64, Median **−0,25 ms** (5 von 6 Runden schneller)
- Gepaarte Deltas Voll − Gate: +0,22 / −0,95 / +0,04 / −0,11 / +0,04 / +0,05, Median **+0,04 ms**

### Einordnung

Die Einsparung kommt aus dem Gate allein. Die Schleifenteilung bringt gegenüber dem Gate nichts Messbares (Median der gepaarten Deltas +0,04 ms, Vorzeichen wechselnd) und ist deshalb nicht im Code geblieben. Das hält auch die Kontrollstruktur der Schleife unverändert; das Risiko aus PR #169 (Umbau der Kontrollstruktur bricht die Vektorisierung) stellt sich damit nicht.

Wie groß der Gewinn genau ist, lässt sich unter dieser Fremdlast nicht festschreiben: die beiden Mac-Reihen geben für den Pass −0,25 ms (Gate allein) bzw. −0,46 ms (beide Umbauten) als Median der gepaarten Deltas, in beiden Reihen mit 5 von 6 Paaren schneller und je einem Ausreißer mit umgekehrtem Vorzeichen; auf der Linux-VM war der Effekt nicht von der Streuung zu unterscheiden. Belegt ist damit ein kleiner Pass-Gewinn in der Größenordnung von 0,2–0,5 ms je Schritt (unter 1 % des Schritts), keine feste Prozentzahl und kein Gewinn am Gesamtschritt: dessen Block-Minima streuen unter der Last um mehrere Millisekunden. Behalten wird die Änderung, weil sie bit-identisch ist (s. u.), eine einzige Vergleichszeile ändert und in keiner Reihe langsamer war. Eine Wiederholung auf einem ruhigen Host würde die Größe des Effekts schärfen.

### Bit-Identität

Fingerprints (`simperf --hash`, Produktions-Config `n = 720`, `world = 112,4789`, Einlauf 100 × 100 Jahre, 30 Messschritte) nach Rebase auf `origin/main` (`c673a30`) auf dem M4 Max für vier Konfigurationen vor und nach der Änderung exakt bit-identisch (`vorher == nachher`):
- Seed 1337, dt = 100
- Seed 1337, dt = 15
- Seed 42, dt = 100
- Seed 20, dt = 100

Der Gate-allein-Stand (heutiger Code) ist gegen die Basis `c673a30` für dieselben vier Konfigurationen ebenfalls bit-identisch nachgeprüft (M4 Max), nach dem Rebase auf `8dc488f` (mit § XIII) noch einmal gegen diese Basis, ebenfalls für alle vier Konfigurationen.

Die konkreten maschinenspezifischen Hash-Werte (System-libm) stehen im PR; Erwartungswerte gehören gemäß AGENTS.md nicht ins Repository.

---

## XV. Mäandergürtel parallel: konvexe Lese-/Schreib-Hüllen (8-DOP) und Kritischer-Pfad-Planung (November 2026) — bit-identisch

### Was geändert wurde

In `Terrain.parallelBeltRuns` und `Terrain.BeltSchedule` (`SimCore/Sources/SimCore/Terrain.swift`):

1. **Lese- und Schreib-Hülle je Lauf (`BeltRWFootprint`, 8-DOP `BeltHull`)** statt eines achsenparallelen Rechtecks (`MeanderState.BeltFootprint`, Radius `substeps · spacing + 3,5 · maxWidth + 2` für Lesen und Schreiben):
   - **8-DOP** (`x`, `z`, `x+z`, `x−z`) über ALLE Knoten des Laufs, also konvex; schneidet bei diagonalen Flüssen die leeren Ecken des Rechtecks ab.
   - **Getrennte Abstände:** Schreiben reicht bis `max(0,5·w + 0,5, (0,5 + barW)·w)`, Lesen bis `3,5·w` (Talwand-Abfrage). Konflikt nur bei Schreib/Schreib- oder Schreib/Lese-Überlappung, reine Lese/Lese-Überlappungen laufen parallel.
   - **Störungs-Schranke** statt pauschal `0,5·spacing` je Teilschritt: `MeanderState.perturbMaxTotalDisplacement` = `min(maxSubsteps · 0,5·spacing, amp·√(rate·dt·maxSubsteps)·maxW·√(3·(2·krMax + 1)))`, abgeleitet aus `perturbMaxStep` neben `perturb`; die Klemme `0,5·spacing` steht EINMAL in `MeanderState.beltMaxStep`.
   - **Warum EINE konvexe Hülle (Review #246):** Jeder Knoten bewegt sich je Teilschritt um höchstens Klemme + Störung, auch unbewegte Oberlauf-Knoten, die über die Ratenglättung (±kr) eine Rate erben. Cutoffs entfernen nur Knoten, `resample` legt neue auf Strecken zwischen vorhandenen. Damit liegt jeder Knoten in jedem Teilschritt in Hülle(Ausgangsknoten) ⊕ verbrauchtes Budget, auch über verkettete Cutoffs hinweg. Eine erste Fassung trennte unbewegte Oberläufe in eigene, eng gepolsterte Segment-Hüllen; das war schneller (`belt.parallel` gemessen −21 %), hielt aber diese Konvexität nicht: Eine Cutoff-Sehne vom unbewegten Hals-Eingang zum wandernden Ausgang verbindet zwei Hüllen, ihre Resample-Knoten können wandern, und bei verketteten Cutoffs reichte der eine Zuschlag `maxStaticCut` nicht nachweisbar. Die Zahlen dieser Fassung sind deshalb verworfen. Wächter: `testBeltRWFootprintBoundsSubstepsReadsStampsAndOxbows` (alle real gelesenen, geschriebenen und veränderten Zellen des echten Arbeiter-Pfads in der Hülle, darunter ein Hals-Cutoff von einem unbewegten auf einen wandernden Knoten) und `testPerturbStepAndTotalDisplacementBound`.
2. **Kritischer-Pfad-Priorität in `BeltSchedule`:** Statt LIFO (`ready.popLast()`) startet `take()` den bereiten Lauf mit dem höchsten Rest-Pfadgewicht (`maxSubsteps · Knoten + max(Nachfolger)`). Produktion und Wächter `testBeltScheduleReleasesOnlyIndependentReadyRuns` bauen den Plan über denselben `init(count:weights:conflicts:)`; den früheren Convenience-Initialisierer `BeltSchedule(_ footprints:)` gibt es nicht mehr.

### Gemessen

Rahmen: Apple M4 Max (16 Kerne, macOS, Load Average 2–8 durch parallele Builds), `SimConfig.production` (`n = 720`, `world = 112.4789`), Seed 1337, Einlauf `100 × 100` J., Messung `30 × 100` J. Je Lauf `simperf --repeat 1`, damit Pass-Wert und Gesamtzeit aus DEMSELBEN Block stammen; 8 Runden, Reihenfolge je Runde abwechselnd (Basis → Opt, Opt → Basis, …), also 8 Läufe je Seite. Basis = `origin/main` (`8dc488f`, mit §XIII), Opt = dieser Umbau.

| Seite | Gesamt ms/Schritt, Median (Spanne) | `belt.parallel` ms/Schritt, Median (Spanne) | Anteil am eigenen Block, Median (Spanne) |
| --- | ---: | ---: | ---: |
| Basis | 55,95 (53,1–69,3) | 11,23 (10,64–12,88) | 20,0 % (18,6–20,3 %) |
| Opt | 54,95 (51,7–62,3) | **10,15** (9,74–10,76) | **18,5 %** (17,3–18,9 %) |

- **`belt.parallel`:** −1,08 ms/Schritt (−9,6 %) im Median, in allen 8 Runden schneller (gepaarte Differenz im Median −1,0 ms).
- **Gesamtschritt:** −1,0 ms (−1,8 %) im Median, in 6 von 8 Runden schneller; das liegt innerhalb der Streuung einzelner Läufe, belastbar ist nur die Pass-Zahl.
- Neben §XIII bleibt der Gewinn bestehen: §XIII beschleunigt die Arbeit INNERHALB eines Laufs, dieser Umbau die Planung ZWISCHEN den Läufen.

### Bit-Identität

`simperf --hash` auf derselben Maschine, Basis = Opt für Seed 1337/dt=100, Seed 42/dt=100, Seed 20/dt=100 und Seed 1337/dt=15 (Pro-Maschine-Vergleich; keine Hex-Werte im Repo).

## XVI. Auslass-Inzision: Inzisionsfaktor mit dt und Potenz vorab fusioniert — Pass −6,5 % (M4 Max), 4,15 MB Speicher gespart, Schritt im Rauschen, bit-identisch (November 2026)

### Was geändert wurde

In `Terrain.outletIncision`:
- **Fusion des Inzisionsterms in `incisionCoeff` (vormals `areaPow`, umbenannt, weil der Puffer nicht mehr nur `A^m` hält):** Die Berechnung von `kFactor = kOut * max(0, 1 - 0.6 * ptf[pcls[k]] * veg[k]) * lith` und `(kFactor * dt) * pow(A, m)` erfolgt direkt im parallelen Vorab-Pass in den Puffer `incisionCoeff`.
- **Eliminierung von `incisionKErode`:** Der separate Puffer `incisionKErode` (518.400 `Double`-Einträge = 4,15 MB residenter Arbeitsspeicher bei n = 720, einmal je Welt angelegt) und das zugehörige Klassen-Property in `Terrain` entfallen vollständig.
- **Weniger Arbeit im seriellen Lauf:** Der serielle Lauf entlang `order` spart das Öffnen des `incisionKErode`-Puffers sowie den gestreuten Lesezugriff `pker[k]` je besuchter Zelle; die beiden Gleitkomma-Multiplikationen (vorher `pker[k] * dt * pap[k]`) fallen nicht weg, sondern wandern aus dem seriellen Hot-Loop in den parallelen Vorab-Pass (`pcoef[k] / dist` im seriellen Loop).
- **Bit-Identität:** Identische Gleitkomma-Assoziativität `(kFactor * dt) * pow(A, m)` und identische Operationen; alle Zustands-Fingerprints stimmen bit-identisch überein.

### Gemessen

#### Referenzmaschine (M4 Max nativ, Basis `c673a30`)

Rahmen der Messreihe:

- **Maschine:** Apple M4 Max (Referenz-Mac des Projekts, 16 Kerne, 64 GB RAM, macOS 27.2, Apple Swift 6.4.2).
- **Konfiguration:** Produktions-Paarung aus `SimConfig.production` (n = 720, world = 112,4789), Seed 1337, Einlauf 100 × 100 Jahre, 30 Messschritte à dt = 100,0 — der simperf-Standard (`SimPerf/main.swift`).
- **Aggregationsregel:** Kennzahl je Lauf ist das Block-MINIMUM aus `--repeat 3` (simperf-Semantik: der am wenigsten gestörte Block); der Pass-Wert stammt aus der Pass-Tabelle des LETZTEN Blocks desselben Laufs. Über die 6 Paare hinweg wird je Seite der Median über die Läufe angegeben (interleaved A/B, Reihenfolge abwechselnd).
- **Anteil am Sim-Schritt:** `outletIncision` trägt nativ 4,2–4,8 % (Pass 2,29–2,69 ms). Die Prozente in Text und Tabelle stammen wie der Pass-Wert aus der Pass-Tabelle des LETZTEN Blocks und beziehen sich auf dessen Schritt, nicht auf das Block-Minimum der Spalte „Schritt-Min“; aus den Tabellenspalten lassen sie sich deshalb nicht nachrechnen.

Verschränkte A/B-Messung in einer Sitzung (6 Paare mit wechselnder Reihenfolge, je `--repeat 3`):

| Paar, Reihenfolge | Schritt-Min Basis | Schritt-Min Opt | Δ Schritt | `outletIncision` Basis | `outletIncision` Opt | Δ Pass |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1, Basis → Opt | 57,2 ms | 55,6 ms | −1,6 ms | 2,69 ms (4,7 %) | 2,42 ms (4,3 %) | −0,27 ms (−10,0 %) |
| 2, Opt → Basis | 54,2 ms | 54,1 ms | −0,1 ms | 2,62 ms (4,8 %) | 2,46 ms (4,5 %) | −0,16 ms (−6,1 %) |
| 3, Basis → Opt | 53,9 ms | 53,7 ms | −0,2 ms | 2,52 ms (4,6 %) | 2,35 ms (4,3 %) | −0,17 ms (−6,7 %) |
| 4, Opt → Basis | 53,3 ms | 54,1 ms | +0,8 ms | 2,57 ms (4,7 %) | 2,45 ms (4,4 %) | −0,12 ms (−4,7 %) |
| 5, Basis → Opt | 53,5 ms | 53,2 ms | −0,3 ms | 2,53 ms (4,6 %) | 2,29 ms (4,2 %) | −0,24 ms (−9,5 %) |
| 6, Opt → Basis | 53,5 ms | 54,3 ms | +0,8 ms | 2,44 ms (4,5 %) | 2,32 ms (4,2 %) | −0,12 ms (−4,9 %) |

Aggregation über alle 6 Paare (M4 Max nativ):
- **Pass `outletIncision` (Median, Spanne):** Basis 2,55 ms (2,44–2,69 ms) vs. Opt 2,39 ms (2,29–2,46 ms) → **Δ Pass: −0,17 ms (−6,5 %)**; alle 6 von 6 Paaren sind im Pass schneller (−0,12 bis −0,27 ms, −4,7 % bis −10,0 %), der Pass-Anteil sinkt in jedem Paar um 0,3–0,4 Prozentpunkte. Einschränkung: Der Pass-Wert stammt aus einem einzelnen Block, das Schritt-Minimum aus dem besten von drei; der Pass-Wert ist also schwächer gegen Störungen gefiltert, das −6,5-%-Ergebnis stützt sich vor allem darauf, dass alle 6 Paare in dieselbe Richtung zeigen.
- **Schritt-Minimum (Median, Spanne):** Basis 53,7 ms (53,3–57,2 ms) vs. Opt 54,1 ms (53,2–55,6 ms), paarweiser Median −0,15 ms (4 von 6 Paaren schneller, 2 langsamer). Die Pass-Ersparnis von ~0,17 ms entspricht ~0,3 % des ~54-ms-Schritts und liegt auf Gesamtschritt-Ebene innerhalb der beobachteten Streuung (paarweise Δ Schritt −1,6 bis +0,8 ms, Schritt-Minimum der Basis 53,3–57,2 ms); ein Gesamtschritt-Gewinn ist auf dem M4 Max daher nicht separat messbar.

#### Historische Messreihe (`agentbox`, Basis `a243e25`, vor dem Rebase auf `c673a30`)

- **Maschine:** Linux-Host `agentbox` (Debian 13 trixie, 4 vCPUs AMD EPYC-Genoa, 7,8 GB RAM), Swift 6.3.3 (`swift-6.3.3-RELEASE`).
- **Anteil am Sim-Schritt:** `outletIncision` lag dort bei 9,02–10,74 ms von 140,5–161,2 ms je Schritt (gemessene Spannen der drei Paare unten).
- **3 Paare interleaved (`--repeat 3`):**
  - Paar 1 (Laufreihenfolge Basis, dann Opt): Schritt Basis 148,8 / Opt 146,8 ms (−2,0 ms), Pass Basis 9,95 / Opt 9,07 ms (−0,88 ms / −8,8 %)
  - Paar 2 (Laufreihenfolge Opt, dann Basis): Schritt Basis 147,5 / Opt 140,5 ms (−7,0 ms), Pass Basis 10,74 / Opt 9,02 ms (−1,72 ms / −16,0 %)
  - Paar 3 (Laufreihenfolge Basis, dann Opt; Opt unter VM-Hintergrundlast): Schritt Basis 145,3 / Opt 161,2 ms (+15,9 ms), Pass Basis 9,97 / Opt 10,06 ms (+0,09 ms / +0,9 %)
- **Einordnung:** Über alle 3 Paare lag der Pass-Median bei 9,97 → 9,07 ms (−0,90 ms / −9,0 %), das Schritt-Minimum-Delta bei 147,5 → 146,8 ms (−0,70 ms / −0,5 %) weit innerhalb der Spanne (140,5–161,2 ms); Paar 3 verfehlte wegen VM-Last beide Kriterien, die Paar 1 und 2 erfüllen: Pass in Opt schneller als in Basis und Schritt-Minimum in Opt schneller als in Basis. Diese historische Reihe dient daher nur als Kontext neben der sauberen 6-Paar-Reihe oben.

### Bit-Identität

Alle geprüften `simperf --hash`-Fingerabdrücke (`Seed 1337 / dt = 100`, `Seed 1337 / dt = 15`, `Seed 42 / dt = 100`, `Seed 20 / dt = 100`) sind auf derselben Maschine vor und nach der Änderung exakt bit-identisch: auf `agentbox` (Swift 6.3.3, Basis `a243e25`) und auf dem Referenz-Mac (Swift 6.4.2, Basis `c673a30` und erneut nach den Rebases auf `8dc488f`, `eed5b36` und `62b577f`). Pro-Maschine-Vergleich, keine Hex-Werte im Repo (AGENTS.md).

---

## XVII. Braid-Pass: Aktive Zellen parallel vorberechnet und kompaktiert, `vegDamp` über Roh-Puffer (November 2026) — bit-identisch

### Was geändert wurde

In `Terrain.braidPass`:
1. **Parallele Vorberechnung und Kompaktierung der aktiven Zellen (`st == 2`):** Bisher durchlief die serielle Schleife über `order` rückwärts alle 518.400 Zellen (davon ~252k Ozean und ~248k inaktives Land mit verstreuten Lesezugriffen auf `braidStatus` und `qs`) und berechnete für die ~18.200 aktiven Zellen (~3,5 % des Gitters) die 8-Nachbar-Suche, `powFast`, `pow(..., mB)` und die Scour-Grenze seriell auf einem Kern. Außerhalb gedeckelter endorheischer Becken bleiben alle Eingangsgrößen bis zum eigenen Besuch auf ihren Pass-Startwerten (`hf`, `areaMFD`, `veg*` werden nicht geschrieben, `erodeCell`/`depositCell` ändern nur die besuchte Zelle selbst, und jeder tiefere Nachbar liegt in `order` rückwärts strikt hinter `k`). Pass 1a füllt `braidStatus` linear ohne False Sharing; Pass 1b sammelt die aktiven Zellen in `order`-Reihenfolge parallel je Scheibe in `BraidChunk`-Puffer (`BraidActive`-Einträge plus skalar gebundene Routen-Arrays `nbK`/`nbQc`, ohne Division durch `1.0` für orthogonale Nachbarn und mit `fastMod` für den Spaltenindex).
2. **`vegDamp` über Roh-Puffer statt Klassen-Properties:** Der bisherige Aufruf `vegDamp(k)` griff je aktivem Scour über drei Klassen-Properties (`vegTypeFactor`, `vegClass`, `veg`) mit Exklusivitätsprüfung zu. In Pass 1b wird derselbe Ausdruck direkt über Roh-Puffer berechnet.
3. **Verzögerte Ablagerung der belieferten `st == 1`-Zellen mit Becken-Ordnungs-Guard:** Inaktive Landzellen (`st == 1`) schreiben kein `qs`; Pass 2 sammelt nur die tatsächlich belieferten (~8.400 Zellen) in `touchedSt1` und lagert sie in Pass 3 ab. Bei gedeckelten endorheischen Becken (`capEndorheicBasins` sortiert `order` lokal um, während `floodParent` auf den Vollstand-Flood zeigt und trockene Sill-Zellen in `order` vor abgesenkten Beckenzellen bleiben) stellt `orderPos` sicher, dass bereits besuchte Ziele (`orderPos[ziel] >= orderPos[k]`) wie im seriellen Rückwärtslauf keinen späten Zuschlag mehr ablagern und eine betroffene Sill-Zelle ihre Nachbarhöhe live (nach ggf. vorgezogenem `st == 1`-Deposit) liest.

### Gemessen

Rahmen der Messreihe:
- **Maschine / Toolchain:** Linux x86_64 (4 Kerne, Debian 13 VM), Swift 6.3.3 (Release, Swift-6-Modus), Basis `a243e25`.
- **Konfiguration:** `SimConfig.production` (n = 720, world = 112,4789), Seed 1337, Einlauf 100 × 100 Jahre, Messung 30 × 100 Jahre (`simperf --repeat 3`).
- **Aggregationsregel:** Kennzahl je Lauf ist das Block-Minimum aus `--repeat 3`; die Pass-Zeile stammt aus der Pass-Tabelle des dritten Blocks desselben Laufs. Drei verschränkte Paare in einer Sitzung (Basis → Opt, Opt → Basis, Basis → Opt).
- **Anteil am Sim-Schritt:** `braidPass` sinkt von 4,1–4,4 % auf 2,2–2,4 %.

| Paar, Reihenfolge | Basis Blöcke 1/2/3 (Min) | Opt Blöcke 1/2/3 (Min) | Pass `braidPass` Basis → Opt | Δ Pass | Anteil Basis → Opt |
| --- | --- | --- | --- | ---: | --- |
| 1, Basis → Opt | 148,0 / 162,4 / 149,7 (**148,0**) | 140,8 / 160,2 / 147,5 (**140,8**) | 6,66 → **3,50 ms** | −3,16 ms (−47,4 %) | 4,4 % → 2,4 % |
| 2, Opt → Basis | 133,3 / 148,2 / 152,4 (**133,3**) | 148,8 / 148,4 / 139,1 (**139,1**) | 6,18 → **3,11 ms** | −3,07 ms (−49,7 %) | 4,1 % → 2,2 % |
| 3, Basis → Opt | 147,0 / 147,2 / 145,1 (**145,1**) | 136,2 / 145,9 / 140,7 (**136,2**) | 6,34 → **3,30 ms** | −3,04 ms (−47,9 %) | 4,4 % → 2,3 % |

Der Pass `braidPass` sinkt in allen drei Paaren um **3,04 bis 3,16 ms/Schritt (−47,4 % bis −49,7 %**, gepaarter Median **−3,07 ms**). Im Gesamtschritt gewinnen 7 von 9 gepaarten Blöcken (Paar 1 und Paar 3 in allen drei Blöcken; gepaarter Block-Median −2,2 ms).

Nach dem Review-Fix (Ersatz der `SIMD8`-Felder und `assumingMemoryBound`-Casts aus `a216ab1` durch skalar gebundene `BraidChunk`-Puffer `cells`/`nbK`/`nbQc`) bestätigt eine Vorher/Nachher-Gegenprüfung in einer Sitzung (`simperf --repeat 3`, `a216ab1` → Fix) den Geschwindigkeitsvorteil ohne Regression: `braidPass` 3,77 → 3,27 ms/Schritt, Gesamtschritt-Blöcke `158,7 / 167,5 / 151,2` (Min 151,2) → `151,9 / 155,4 / 146,6` ms/Schritt (Min 146,6); alle vier Fingerprints bleiben bit-identisch. Die 3-Paar-Tabelle oben dokumentiert weiterhin den ursprünglichen A/B-Lauf `a243e25` vs. `a216ab1`.

**Finaler Stand gegen `c673a30` (maßgebliche Messung für diesen PR).** Basis = `c673a30` (damals `origin/main`), Opt = PR-Head `d64e040` (gleicher `braidPass` wie beim Merge bis auf das `orderPosValid`-Flag, das nur einen Feld-Scan je Schritt ersetzt). Nach Rebase auf `origin/main` (`c673a30`) und dem zweiten Review-Fix (`orderPos`-Guard für gedeckelte endorheische Becken, Kalibrier-Kommentare wiederhergestellt, Bit-Identitäts-Wächter `BraidPassTests`), gemessen auf dem M4-Max-Referenz-Mac (Mac16,5, 16 Kerne, macOS, Swift-Release), sonst gleicher Rahmen wie oben (Produktions-Config, Seed 1337, Einlauf 100 × 100 J., `simperf --repeat 3`, Block-Minimum, Pass-Zeile aus dem dritten Block). Der Lauf startete erst, als kein fremder Prozess über 50 % CPU lag (geprüft vor jedem Lauf); in Paar 3 begann während des Opt-Laufs ein fremder `swift-frontend` (100 % CPU), dessen Gesamtschritt-Zeiten sind deshalb nicht belastbar.

| Paar, Reihenfolge | Basis Blöcke 1/2/3 (Min) | Opt Blöcke 1/2/3 (Min) | Pass `braidPass` Basis → Opt | Δ Pass | Anteil Basis → Opt |
| --- | --- | --- | --- | ---: | --- |
| 1, Basis → Opt | 54,5 / 53,2 / 54,2 (**53,2**) | 53,3 / 52,4 / 53,4 (**52,4**) | 1,57 → **0,97 ms** | −0,60 ms (−38,2 %) | 2,9 % → 1,8 % |
| 2, Opt → Basis | 54,9 / 53,5 / 53,9 (**53,5**) | 53,8 / 52,2 / 53,5 (**52,2**) | 1,55 → **0,91 ms** | −0,64 ms (−41,3 %) | 2,9 % → 1,7 % |
| 3, Basis → Opt (Fremdlast im Opt-Lauf) | 55,4 / 56,7 / 57,2 (**55,4**) | 56,8 / 56,8 / 56,9 (**56,8**) | 1,65 → **1,05 ms** | −0,60 ms (−36,4 %) | 2,9 % → 1,8 % |

`braidPass` sinkt in allen drei Paaren um 0,60 bis 0,64 ms/Schritt (gepaarter Median **−0,60 ms, −38,2 %**), der Anteil am Sim-Schritt von 2,9 % auf 1,7–1,8 %. Im Gesamtschritt liegen die beiden unbelasteten Paare bei −0,8 und −1,3 ms (Block-Minimum); das passt zur Pass-Ersparnis plus Rauschen und ist kein eigener Effekt. Fingerprints bleiben bit-identisch (s. u.). Die Linux-Tabelle oben misst den überholten Stand `a216ab1`, sie bleibt als Herkunft stehen.

### Bit-Identität

Fingerprints (`simperf --hash`) auf Seed 1337 (dt = 100 und dt = 15), Seed 42 (dt = 100) und Seed 20 (dt = 100) sind vor und nach der Änderung auf derselben Maschine bit-identisch (Pro-Maschine-Vergleich; keine Hex-Werte im Repo): auf Linux im ursprünglichen Lauf (Basis `a243e25`), auf dem M4 Max zuletzt mit Basis = `origin/main` (`0b2670b`, Umbauten aus XIII bis XVI schon enthalten) gegen den finalen `braidPass` dieses PRs (nach dem `orderPosValid`-Review-Fix). Zusätzlich prüft `BraidPassTests.testBraidPassMatchesSerialReferenceOnOddGridAndCappedBasin` bitgenau gegen die serielle Referenz auf einem ungeraden Gitter (`n = 193`) sowie im gedeckelten endorheischen Becken-Regime (`κ = 6`, inkl. umgeordneter `floodParent`-Ziele mit echter Fracht und des Sill-Zweigs, auf macOS und auf der glibc-libm des CI-Images).

## XVIII. Separable Tschebyschow-Dilatation und fusionierte Dispersal-Reduktion in `updateVegetation` (November 2026) — bit-identisch für `vegDispersalRadius ≥ 0,5` (Produktion: 2)

### Was geändert wurde

In `Terrain.updateVegClass` und `Terrain.updateVegetation` ([`Terrain.swift`](../SimCore/Sources/SimCore/Terrain.swift)):
- **Separable 7×7-Tschebyschow-Dilatation statt 3× `dilateDamped` (`updateVegClass`):** Drei Runden `dilateDamped` (`max(src[k], 0.65 * max(8 Nachbarn))`) auf einer binären Quellmaske `{0, 1}` erzeugen für jeden Gitterpunkt exakt `0.65^max(|dx|, |dy|)` für Abstand `d ≤ 3` und `0.0` darüber (`w1 = 0.65`, `w2 = 0.65 * w1`, `w3 = 0.65 * w2`, gleiche Multiplikationsreihenfolge).
  - Pass 1 verschmilzt die Wasser-Quellmaske mit einem horizontalen Vor-/Rückwärts-1D-Abstandsscan in einem zeilenlokalen `UInt8`-Puffer plus 5-wertiger Lookup-Tabelle und schreibt einmal nach `vegScratch` (Zeilen ohne Wasserzelle nullen ohne Rückwärtsscan).
  - Pass 2 reduziert 7 Zeilen vertikal (`r0`, `rm1..rm3`, `rp1..rp3`; innere Zeilen `3 ≤ j < nn - 3` ohne Randprüfungen) in einem linearen Durchgang nach `riparian`. Die bisherige Hilfsfunktion `dilateDamped` entfällt.
- **5-Zeilen-Maximum (`updateVegetation`):**
  - Im vertikalen Dispersal-Pass (`dr == 2`, innere Zeilen `2 ≤ j < nn - 2`) werden die 5 Quellzeilen in einem Durchgang links-assoziativ reduziert (`max(max(max(max(r0[i], r1[i]), r2[i]), r3[i]), r4[i])`), statt pro Zeile 4× Zwischenwerte in `vegScratch` zu lesen und zu schreiben.
- **Verhaltensänderung bei `vegDispersalRadius < 0,5` (`dr == 0`, Fehler-Fix, nicht bit-identisch):** Der Samen-Druck liest dann `veg[k]` (das 1×1-Nachbarschafts-Maximum) statt des veralteten `vegScratch`-Rests. Auf `main` war das die zweite Dilatationsrunde der Flussnähe aus dem vorigen `updateVegClass`-Aufruf, ein Zustand im Scratch, den ein Snapshot-Restore nicht mitnahm. Wächter: `VegetationTests.testZeroDispersalRadiusReadsOwnVegWithoutScratchLeakAcrossCalls`.
- **Mini-Gitter:** Schutzbedingungen `nn > 4` (Hauptschleifen über `2..<(nn - 2)`), `nn > 0` (`updateVegClass`) und der halboffene Bereich `(jStart + 1)..<(jEnd + 1)` verhindern Abstürze bei `n < 5` bzw. `n = 1`; das brauchen erst die Orakel-Tests auf kleinen Gittern. Bei Produktionsgrößen ohne Wirkung.

### Gemessen

#### Apple M4 Max, 6 verschränkte A/B-Paare

Basis `origin/main` (`8dc488f`), Opt = Stand dieses PRs nach Rebase; Apple M4 Max (16 Kerne), Apple Swift `6.4.2`, Release-Build im Swift-6-Modus, `SimConfig.production` (`n = 720`, `world = 112.4789`), Seed `1337`, Einlauf `100 × 100.0` Jahre, Messung `30` Schritte à `dt = 100.0`, `simperf --repeat 3`, Reihenfolge je Paar abwechselnd. Aggregation: Schritt-Min = Minimum der 3 Blöcke; Pass-Wert und Anteil aus der Pass-Tabelle des letzten Blocks. Host nicht exklusiv (Load 2,6 vor, 8,6–9,2 während der Reihe; parallele Builds anderer Worktrees).

| Paar (Reihenfolge) | Basis Schritt-Min | Opt Schritt-Min | Δ Schritt | Basis `updateVegetation` (Anteil) | Opt `updateVegetation` (Anteil) | Δ Pass |
| --- | --- | --- | --- | --- | --- | --- |
| 1 (Basis → Opt) | `56,0 ms` | `55,6 ms` | `−0,4 ms` | `2,41 ms` (`4,2 %`) | `2,06 ms` (`3,6 %`) | `−0,35 ms` |
| 2 (Opt → Basis) | `56,8 ms` | `55,4 ms` | `−1,4 ms` | `2,46 ms` (`4,3 %`) | `2,03 ms` (`3,6 %`) | `−0,43 ms` |
| 3 (Basis → Opt) | `57,0 ms` | `56,6 ms` | `−0,4 ms` | `2,47 ms` (`4,3 %`) | `1,97 ms` (`3,4 %`) | `−0,50 ms` |
| 4 (Opt → Basis) | `57,8 ms` | `56,3 ms` | `−1,5 ms` | `3,20 ms` (`5,4 %`) | `1,73 ms` (`3,1 %`) | `−1,47 ms` |
| 5 (Basis → Opt) | `59,0 ms` | `57,9 ms` | `−1,1 ms` | `2,61 ms` (`4,4 %`) | `1,95 ms` (`3,4 %`) | `−0,66 ms` |
| 6 (Opt → Basis) | `57,4 ms` | `56,2 ms` | `−1,2 ms` | `2,64 ms` (`4,6 %`) | `1,81 ms` (`3,2 %`) | `−0,83 ms` |

- **Pass `updateVegetation`:** Median `2,54 → 1,96 ms/Schritt`, Anteil am Sim-Schritt Median `4,35 % → 3,4 %`; gepaartes Delta Median **`−0,58 ms/Schritt` (rund `−23 %`), 6/6 Paare schneller**.
- **Sim-Schritt:** Median Schritt-Min `57,2 → 56,25 ms`, gepaartes Delta Median `−1,15 ms` (rund `−2 %`), 6/6 Paare schneller. Das Schritt-Delta ist größer als das Pass-Delta und liegt damit im Rauschen des Gesamtschritts; belastbar ist das durchgehend gleiche Vorzeichen, nicht die Größe. Der erwartbare Gewinn ist das Pass-Delta, also rund `1 %` des Schritts.
- **Gegenprobe nach Rebase auf `main` `e75bee9`** (nach dem Braid-Pass-Umbau, 4 verschränkte Paare, gleiche Maschine und Konfiguration, Load 6,4): Pass `updateVegetation` Median `2,23 → 1,69 ms/Schritt` (Anteil `4,35 % → 3,3 %`), gepaartes Delta Median `−0,54 ms`, 4/4 Paare schneller; Schritt-Min `48,6–49,5 ms` auf beiden Seiten (im Rauschen). Fingerprints unverändert.

### Bit-Identität

`simperf --hash` (Pro-Maschine-Vergleich, Produktions-Config mit `vegDispersalRadius = 2`) ist vor und nach der Änderung für Seed 1337/42/20 bei `dt = 100` und Seed 1337 bei `dt = 15` bit-identisch, zuletzt gegen `main` `e75bee9` auf dem M4 Max; die Werte stehen im PR #229. Bei `vegDispersalRadius < 0,5` ändert die Nullradius-Korrektur das Ergebnis bewusst (s. o.). Dauerhaft prüft `VegetationTests` in CI die Äquivalenz der separablen 7×7-Dilatation gegen drei Runden `dilateDamped` über Randfälle und kleine Gitter (`n ∈ {1, 2, 3, 5, 7, 8, 16}`) und die der 5-Zeilen-Dispersal-Reduktion gegen ein naives 5×5-Box-Maximum auf den Innenzellen `2..<n-2` (`n = 5, 7, 16`; nur diese liest `updateVegetation`).

---

## XIX. Statische Mäandergürtel-Stempel parallel (`belt.fixedStamp` & `belt.finishProfile`) (Dezember 2026) — bit-identisch

### Was geändert wurde

In `Terrain.swift` ([`Terrain.swift`](../SimCore/Sources/SimCore/Terrain.swift)):
- **Parallele Ausführung über `beltStampBatch` + `BeltSchedule`:** Bisher liefen `belt.fixedStamp` (~679 feste bzw. steile Läufe) und `belt.finishProfile` (zweite Stempelhälfte der wandernden Läufe am Schrittende, bislang zusätzlich als Einzelschleife mit wiederholtem Öffnen der 10 Roh-Puffer je Lauf) streng seriell auf einem Kern. Beide Pässe migrieren die Linien nicht mehr; ihre Knoten stehen vor dem Stempel fest.
- **Konservative 8-DOP-Hülle (`staticStampHull`):** Für jeden Lauf berechnet `staticStampHull` ohne Migrations-Budget eine konservative `BeltHull` über alle Knoten (`part == 2`: Linien-Carve mit `padAxis = 2,0`, `padDiag = 4,0`; `part == 0/1`: maximale Querprofil-Reichweite `max(0,5·maxW + 0,5, (0,5 + max(0, meanderBarWidths))·maxW)` plus Rundungs-/Bilinear-Reserve `+2,0` bzw. `√2·reach + 4,0`). Bei weniger als 3 Knoten, inkonsistenter Abflussliste oder nicht-endlichen/Rand-Koordinaten fällt der Batch defensiv auf die serielle Schleife zurück.
- **Abhängigkeitsgraph im flachen 16×16-Bin-Gitter (`BeltSchedule(hulls:weights:gridN:)`):** Beide Parallelpfade teilen denselben zentralen Scheduler `Terrain.BeltSchedule`. Für statische Stempel-Batches werden überlappende Paare `i < j` über ein allokationsarmes 16×16-Bin-Gitter (`binHead`/`binVal`/`binNext`) bestimmt und behalten strikt ihre Index-Reihenfolge (`i` vor `j`), während räumlich disjunkte Läufe gleichzeitig über `DispatchQueue.concurrentPerform` auf einmal geöffneten Roh-Puffern laufen. Die Ready-Warteschlange ist ein binärer Max-Heap nach Kritischer-Pfad-Priorität (`O(log k)` in `take()` und `finish()`, sodass die Priorität auch für erst in `finish()` frei werdende Läufe gilt), und `condition.signal()`/`broadcast()` werden nur bei `waiters > 0` aufgerufen. Ein vorher getesteter Ebenen-Ansatz (Barriere je Ebene) zerfiel bei ~679 Läufen in ~59 sequenzielle Ebenen und sparte in `belt.fixedStamp` kaum Zeit; erst die dynamische Warteschlange nutzt alle Kerne aus.

### Gemessen

Rahmen der Messreihe:
- **Maschine / Toolchain:** Linux x86_64 (Debian 13 trixie, 4 vCPUs AMD EPYC-Genoa, 7,8 GB RAM), Swift `6.3.3` (`swift-6.3.3-RELEASE`, Release-Build, zusätzlich im Swift-6-Modus verifiziert), Basis `0136188`.
- **Konfiguration:** `SimConfig.production` (`n = 720`, `world = 112.4789`), Seed `1337`, Einlauf `100 × 100,0` Jahre, Messung `30` Schritte à `dt = 100,0` (`simperf --repeat 3`).
- **Aggregationsregel:** Kennzahl je Lauf ist das Block-Minimum aus `--repeat 3`; die Pass-Werte und Anteile stammen aus der Pass-Tabelle des dritten Blocks desselben Laufs. Drei verschränkte Paare in einer Sitzung (Basis → Opt, Opt → Basis, Basis → Opt).
- **Anteil am Sim-Schritt:** `belt.fixedStamp` + `belt.finishProfile` tragen in der Basis zusammen `4,8–5,6 %` (`7,11–8,06 ms/Schritt`) und sinken auf `2,3–2,8 %` (`3,36–4,02 ms/Schritt`).

| Paar, Reihenfolge | Basis Blöcke 1/2/3 (Min) | Opt Blöcke 1/2/3 (Min) | Δ Schritt-Min | `belt.fixedStamp` Basis → Opt (Anteil) | `belt.finishProfile` Basis → Opt (Anteil) | Summe Pässe Basis → Opt (Δ) |
| --- | --- | --- | ---: | --- | --- | --- |
| 1, Basis → Opt | 148,5 / 154,6 / 152,0 (**148,5**) | 140,3 / 148,3 / 143,8 (**140,3**) | −8,2 ms | 4,85 → **2,28 ms** (3,2 % → 1,6 %) | 2,45 → **1,08 ms** (1,6 % → 0,7 %) | 7,30 → **3,36 ms** (−3,94 ms / −54,0 %) |
| 2, Opt → Basis | 146,2 / 144,1 / 143,9 (**143,9**) | 134,4 / 147,5 / 140,1 (**134,4**) | −9,5 ms | 5,68 → **2,86 ms** (3,9 % → 2,0 %) | 2,38 → **1,16 ms** (1,7 % → 0,8 %) | 8,06 → **4,02 ms** (−4,04 ms / −50,1 %) |
| 3, Basis → Opt | 145,7 / 155,9 / 146,4 (**145,7**) | 151,4 / 149,9 / 142,4 (**142,4**) | −3,3 ms | 4,87 → **2,45 ms** (3,3 % → 1,7 %) | 2,24 → **1,40 ms** (1,5 % → 1,0 %) | 7,11 → **3,85 ms** (−3,26 ms / −45,9 %) |

- **Pass `belt.fixedStamp`:** Median `4,87 → 2,45 ms/Schritt` (Anteil `3,3 % → 1,7 %`), gepaartes Delta Median **`−2,57 ms/Schritt` (`−53,0 %`), 3/3 Paare schneller**.
- **Pass `belt.finishProfile`:** Median `2,38 → 1,16 ms/Schritt` (Anteil `1,6 % → 0,8 %`), gepaartes Delta Median **`−1,22 ms/Schritt` (`−51,3 %`), 3/3 Paare schneller**.
- **Summe beider Pässe:** Median `7,30 → 3,85 ms/Schritt`, gepaartes Delta Median **`−3,94 ms/Schritt` (`−54,0 %`), 3/3 Paare schneller** (`−3,26` bis `−4,04 ms/Schritt`).
- **Sim-Schritt:** gepaartes Delta Median Schritt-Min **`−8,2 ms/Schritt`** (`−8,2` / `−9,5` / `−3,3`; Arm-Mediane `145,7 → 140,3 ms/Schritt`; 3/3 Paare schneller, 7/9 gepaarte Blöcke schneller; Block-Mediane über die 3 Paare: Block 1 `146,2 → 140,3`, Block 2 `154,6 → 148,3`, Block 3 `146,4 → 142,4 ms`). Die größeren Schritt-Deltas in Paar 1 und 2 (`−8,2` / `−9,5 ms`) enthalten VM-Streuung fremder Pässe; der belastbare Gewinn ist das Pass-Delta von rund `−3,9 ms/Schritt` (~`−2,7 %` des Sim-Schritts).

### Gegenmessung auf dem M4-Max-Referenz-Mac (alterniert)

Hintergrund: Der Vorläufer-PR #245 (Rechteck-Footprints, Paarvergleich über alle Läufe, Ready-Liste ohne Heap) war auf Linux schneller, auf dem M4 Max aber gemessen LANGSAMER (`belt.fixedStamp` +1,53 ms, +88 %; Schritt +3,3 %, 6/6 Runden). Ein Gewinn auf 4 Kernen trägt sich also nicht von selbst auf 16 Kerne; deshalb hier dieselbe Gegenprobe.

- **Maschine:** Mac16,5 (M4 Max, 16 Kerne), Release-Build, Basis `origin/main` `0136188`, Opt `ec555f4`; beide Binärdateien vorab gebaut, `simperf --repeat 3`, Produktions-Config wie oben.
- **Protokoll:** 8 Runden, Reihenfolge je Runde gewechselt. Unter Fremdlast (Load 8–16: Spotlight, MDM-Agent, zwei Godot-Instanzen); der Wechsel der Reihenfolge verteilt sie auf beide Seiten.
- Kennzahl je Lauf: Block-Minimum; Pass-Werte aus dem letzten Block.

| Runde, Reihenfolge | Schritt-Min Basis → Opt (ms) | `belt.fixedStamp` | `belt.finishProfile` | Summe Pässe |
| --- | --- | --- | --- | --- |
| 1, Basis → Opt | 53,4 → 52,4 | 1,75 → 1,47 | 0,76 → 0,56 | 2,51 → 2,03 |
| 2, Opt → Basis | 53,7 → 52,7 | 1,72 → 1,50 | 0,76 → 0,56 | 2,48 → 2,06 |
| 3, Basis → Opt | 53,7 → 52,4 | 1,76 → 1,52 | 0,77 → 0,56 | 2,53 → 2,08 |
| 4, Opt → Basis | 53,5 → 52,6 | 1,75 → 1,48 | 0,76 → 0,55 | 2,51 → 2,03 |
| 5, Basis → Opt | 54,1 → 52,4 | 1,75 → 1,46 | 0,77 → 0,55 | 2,52 → 2,01 |
| 6, Opt → Basis | 54,7 → 52,9 | 1,78 → 1,43 | 0,76 → 0,54 | 2,54 → 1,97 |
| 7, Basis → Opt | 53,5 → 52,2 | 1,73 → 1,41 | 0,77 → 0,55 | 2,50 → 1,96 |
| 8, Opt → Basis | 53,5 → 53,2 | 1,74 → 1,42 | 0,75 → 0,55 | 2,49 → 1,97 |

- **Median der gepaarten Differenzen:** Schritt **−1,15 ms (≈ −2,1 %)**, `belt.fixedStamp` **−0,29 ms (≈ −16 %)**, `belt.finishProfile` **−0,21 ms (≈ −28 %)**, Summe **−0,50 ms**; 8/8 Runden schneller in allen drei Größen, unabhängig von der Reihenfolge. Das Schritt-Delta ist größer als die Pass-Summe; der Rest liegt außerhalb der beiden Pässe und ist unter dieser Fremdlast nicht belastbar. Belastbar ist das Pass-Delta.
- Auf dem Mac sind beide Pässe schon seriell klein (zusammen ~2,5 ms von ~54 ms); der relative Gewinn ist deshalb kleiner als auf der Linux-VM, aber eindeutig und ohne Regression.
- `simperf --hash` (Seed 1337, `dt = 100`) ist auf dem Mac für Basis und Opt identisch.

### Bit-Identität

`simperf --hash` (Pro-Maschine-Vergleich; keine Hex-Werte im Repo) ist vor und nach der Änderung auf derselben Maschine für alle vier geprüften Konfigurationen exakt bit-identisch: `Seed 1337 / dt = 100`, `Seed 1337 / dt = 15`, `Seed 42 / dt = 100` und `Seed 20 / dt = 100`.

Dauerhaft prüft `BeltParallelTests.testStaticStampPassesParallelMatchSerialOnARealWorld` den parallelen Pfad: Produktionswelt (Seed 1337, nach 600 Jahren), beide Chargen (`belt.fixedStamp`, `belt.finishProfile`) so wie `step()` sie bildet, seriell gegen parallel über `Terrain.fingerprint()`, 6 Runden; der Test verlangt, dass beide Chargen wirklich parallel laufen. Gegenprobe: mit einem absichtlich falschen Abhängigkeitsgraphen (alle Hüllen disjunkt) schlägt er in jeder Runde fehl. `testStaticStampHullBoundsReadsWritesAndMutationsForAllParts` prüft dazu je Einzellauf alle gelesenen und geschriebenen Zellen gegen die Hülle.


## XX. Höhen-Histogramm in `landHeightQuantiles` parallel gezählt (Dezember 2026) — bit-identisch

### Was geändert wurde

`Terrain.landHeightQuantiles` zählt die Landhöhen in ein Histogramm (4096 Bins)
und läuft je Schritt **zweimal** über alle 518.400 Zellen: über
`reliefServoRate()` in `applyUplift` und über `updateHeightBands()` in
`updateVegetation`. Der Zählpass lief seriell. Jetzt zählen 16 feste Blöcke
(`DispatchQueue.concurrentPerform`) in eigene Teil-Histogramme, die danach
aufsummiert werden. Ganzzahl-Zählungen hängen nicht von der Reihenfolge ab: das
summierte Histogramm, `total` und damit alle Quantile sind exakt dieselben wie
seriell. Unter 65.536 Zellen (Tests mit kleinen Feldern) bleibt es ein Block.
Die frühere Fehlmessung „auf Roh-Puffern" (§I) betraf nur den Zugriffsweg,
nicht die Parallelisierung.

### Gemessen (Linux-VM, 4 Kerne, n = 720, Produktions-Config)

Isoliert, Funktion alt (serielle Kopie) gegen neu im selben Prozess auf der
gealterten Produktionswelt (Seed 1337, 100 × 100 Jahre), je Runde 100 Aufrufe
je Fassung, Reihenfolge abwechselnd, Ergebnisse vorab auf Gleichheit geprüft:

| Runde | alt Median (ms) | neu Median (ms) |
| --- | --- | --- |
| 1 | 0,774 | 0,397 |
| 2 | 0,774 | 0,423 |
| 3 | 0,778 | 0,456 |
| 4 | 0,770 | 0,437 |
| 5 | 0,821 | 0,437 |

Je Aufruf rund −0,35 ms (−45 %), je Schritt zwei Aufrufe, also ~−0,7 ms. In
`simperf --repeat 3` (interleaved, 4 Paare) sinken die beiden Pässe, die den
Aufruf enthalten: `applyUplift` 1,48–1,69 → 1,04–1,49 ms, `updateVegetation`
5,19–5,82 → 4,36–4,97 ms. Der Gesamtschritt (~135–145 ms) streut auf der VM
zwischen Prozessläufen stärker als der Gewinn (~0,5 %); belastbar sind die
isolierte Messung und die Pass-Zeilen.

### Gemessen (M4-Max-Referenz-Mac, 16 Kerne)

`simperf --repeat 3`, Produktions-Config (n = 720, Seed 1337), Basis `main`
gegen den PR rebased auf dieselbe Basis, 8 Paare interleaved (Reihenfolge je
Paar abwechselnd), Hintergrundlast: Spotlight-Indizierung. Mediane über die
8 Läufe (Pass-Zeilen: letzter Block je Lauf; Schritt: alle 24 Blöcke):

| | alt | neu | Δ |
| --- | ---: | ---: | ---: |
| `applyUplift` | 0,53 ms | 0,39 ms | −0,14 ms (−26 %) |
| `updateVegetation` | 1,72 ms | 1,51 ms | −0,21 ms (−12 %) |
| Schritt | 51,95 ms | 51,40 ms | −0,55 ms (−1,1 %) |

Die beiden Pässe sind in allen 8 Paaren schneller, zusammen −0,36 ms/Schritt
(0,7 % des Schritts). Das schnellste Block-Minimum je Lauf ist in 6 von 8
Paaren beim neuen Stand kleiner; den Gesamtschritt belegen auch hier nur die
Pass-Zeilen, nicht die Streuung der Blöcke.

### Bit-Identität

`simperf --hash` (Pro-Maschine-Vergleich; keine Hex-Werte im Repo) vor und nach
der Änderung auf derselben Maschine identisch für Seed 1337 / dt = 100,
Seed 1337 / dt = 15, Seed 42 / dt = 100 und Seed 20 / dt = 100.
Auf dem Mac ebenso: `simperf --hash` alt == neu (Seed 1337, dt = 100).

## XXI. Sonnenschatten des Geländes als gebackene Schattenkarte (Dezember 2026) — Bildabstand −8 %, GPU-Arbeit −8 bis −13 %, Bild im Rauschen

Frage: Wo liegt in der Bildzeit noch ein größerer Posten, der sich ohne
Bildverlust streichen lässt? Die Zerlegung auf der Messbühne (§ V.1, um die
Lagen seit #235 ergänzt) zeigte die vier Schattenkaskaden der Sonne mit 3,5 bis
3,8 ms GPU-Arbeit je Bild, rund ein Fünftel. Etwa die Hälfte davon zeichnet
das Gelände, die andere Hälfte die Bäume. Die Sonne steht fest (`Lighting.gd`),
das Gelände ändert sich höchstens im Sim-Takt: sein Schatten muss nicht je
Bild neu gezeichnet werden.

### Umbau

`scripts/SunBake.gd` rechnet einmal je Gelände-Update eine Schattenkarte
(1440², RG32F): je Texel die **Schattenhöhe** `H(p) = max_k S(p + k·e) − k·Abfall`
über die sichtbare Fläche `S` (Sim-Höhe plus Verschiebung der Verfeinerung),
durch Verdopplung in ⌈log₂ Reichweite⌉ Compute-Pässen
(`shaders/sun_bake/bake.glsl`), dazu den Abstand zum Werfer für den
Halbschatten. Gelände, Meer, Flussband, Korridor und Bäume vergleichen ihre
Welt-Höhe damit (`shaders/sun_bake.gdshaderinc`); das Gelände fällt aus den
Kaskaden, die Bäume bleiben drin. Godot lässt nur die ganze Lichtformel
ersetzen, die Einbindung trägt deshalb eine Abschrift von Godots
Standard-`light()`. Aktiv nur auf dem Standardweg (Verfeinerung und
Einzelbäume); `RS_SUN_BAKE=0` nimmt die Kaskaden wie vorher. Speicher: vier
Texturen, zusammen 66 MB.

### Verfahren

M4 Max (Referenz-Mac), Godot 4.7.2, Metal, `balanced` (MetalFX Spatial 0,67),
eingebauter Bildschirm maximiert, Viewport 3456×2104, Seed 1337, Jahr 20.000.
Getrennte Prozesse streuten um ±2 ms, sobald ein fremdes Godot die GPU teilte
(das war fast durchgehend so). Belastbar war nur EINE Metal-System-Spur
(`xctrace`, 20 s) über die Messbühne, die mit `RS_PROBE_FIXED=1` die Zustände
je 120 Bilder in fester Reihenfolge durchläuft; die Blöcke finden sich an der
Encoder-Zahl je Bild wieder (ohne Kaskaden 15 statt 21). Zustände:
`base` (Karte an), `nosunbake` (Kaskaden wie vorher), `nosunbake-noshadow`
(gar kein Schatten, die Untergrenze; seit der Review schaltet `noshadow`
allein die Karte mit ab und misst dasselbe). „GPU-Arbeit" ist die Summe der aktiven
Encoder-Zeiten über Vertex-, Fragment- und Compute-Kanal; die Kanäle laufen
teils nebeneinander, der Bildabstand sinkt deshalb weniger als diese Summe.

### Gemessen

GPU-Arbeit je Bild, Median, Endstand, je Zustand 360 bis 450 Bilder:

| Lauf | Kaskaden (`nosunbake`) | Karte (`base`) | Δ | ohne Schatten |
| --- | ---: | ---: | ---: | ---: |
| Tal, statisch | 17,09 ms | 14,88 ms | −13 % | 11,88 ms |
| Tal, statisch (Reihenfolge getauscht) | 16,59 ms | 14,35 ms | −13 % | 11,90 ms |
| Nah, statisch | 17,06 ms | 15,19 ms | −11 % | 11,86 ms |
| Tal, Zeitraffer `RS_RATE=60` | 20,64 ms | 18,92 ms | −8 % | 14,60 ms |
| Tal, statisch, ohne fremdes Godot | 17,78 ms | 16,43 ms | −8 % | 11,31 ms |
| Tal, statisch, ohne fremdes Godot (getauscht) | 17,76 ms | 16,31 ms | −8 % | 11,28 ms |

Bei den ersten vier Läufen teilte ein fremdes Godot die GPU, bei den letzten
beiden nicht.

Fünf Läufe am Prototyp davor (gleiche Stufe, andere Zustandsnamen) lagen bei
−9 bis −13 %. Je Pass (Tal, erster Lauf): die vier Kaskaden zusammen
3,69 → 1,77 ms, der Hauptpass 4,92 → 4,96 ms (die Abfrage der Karte ist nicht
messbar), das Backen selbst im Zeitraffer unter 0,1 ms je Bild.

Bildabstand auf der Messbühne am Endstand (Tal, statisch, Zustände je Runde
gedreht, 8 Runden, ohne fremdes Godot): 12,57 → 11,58 ms (−8 %), in allen acht
Runden (Kaskaden 12,54 bis 12,62 ms, Karte 11,56 bis 11,62 ms); ganz ohne
Schatten 9,57 ms. Am Prototyp derselben Stufe, mit fremdem Godot: statisch
17,30 → 16,64 ms (−4 %), Zeitraffer 25,62 → 23,83 ms (−7 %).

Nicht gewertet: zwei kurze Läufe (76 bis 180 Bilder je Zustand) bei 6 bis 7 %
Akkustand. Die Maschine war gedrosselt (GPU-Arbeit 23 bis 29 ms statt 15 bis
17 ms), der Unterschied lag bei −4 % und +1 %. Unter Drosselung ist der Gewinn
also nicht belegt.

Unter dem Profiler meldete Godot in 5 von 8 Spuren mit Karte ein- bis viermal
`timeout waiting for fence` (Metal-Treiber), in 3 Spuren ohne Karte nie. Ohne
Profiler trat die Meldung in drei Läufen der Messbühne mit Karte (zusammen
rund 3 min, in zweien wechselten die Zustände laufend) und in den Aufnahmen
nicht auf. Ursache ungeklärt.

### Bild

`RS_SHOT` vorher gegen nachher, mittlere absolute Abweichung je Kanal:
Diorama 0,66, Tal 0,52, Nah 0,56 von 255; zwei Aufnahmen desselben Stands
unterscheiden sich um 0,14. Mit `RS_SUN_BAKE=0` (nur die Abschrift der
Lichtformel, ohne Karte) sind es 0,43, die Helligkeit verschiebt sich im
Mittel um −0,1. Über 10 % weichen 0,04 bis 0,26 % der Pixel ab, das sind
Schattenkanten. Unter `gl_compatibility` ändert sich nichts (0,014).

### Verworfen

- **Auch die Bäume in die Karte** (Wald als Kronenhöhe 0,25 auf die Fläche,
  Kaskaden ganz aus): −26 bis −34 % GPU-Arbeit, aber harte, zu dunkle
  Waldränder und keine Einzelbaum-Schatten. Sichtbar schlechter.
- **Baum-Kaskaden nur nah** (120 statt 420 Reichweite, zwei Kaskaden): −17 %,
  die Baumschatten im Mittelgrund fehlen sichtbar.

## XXII. `computeRain` läuft gleichzeitig mit `priorityFlood` (Dezember 2026) — bit-identisch

### Was geändert wurde

`computeFlow` rief bisher `computeRain()` und danach `priorityFlood()`. Beide
Pässe sind datenunabhängig: der Regen liest `h`, `temperature` und `snow` und
schreibt `rain`, `rainWeight` und `runoffWeight`, der Flood liest nur `h` und
schreibt `hf`, `visited`, `floodParent`, `order` und `heap`. Keiner liest, was
der andere schreibt. Jetzt laufen beide gleichzeitig (`Terrain.concurrently`,
`concurrentPerform` mit zwei Iterationen, derselbe zentrale
`nonisolated(unsafe)`-Engpass wie bei `parallel`). Der Flood ist eine serielle
Heap-Schleife auf einem Kern, deshalb rechnet der Regen samt den seriellen
Land-Summen von `updateRainWeight`/`updateRunoffWeight` in seinem Schatten auf
den übrigen Kernen. Das Routing danach (`routeAfterFlood`, erster Leser von
`flowWeight`) wartet auf beide. Der Breach-Spin-up (`floodAndRoute` ohne
Regen) bleibt unverändert. In der Pass-Tabelle heißt die gemeinsame Spanne
`priorityFlood+computeRain`.

### Gemessen (Linux-VM, AMD EPYC Genoa, 4 Kerne, n = 720, Produktions-Config)

`simperf --repeat 3`, alt und neu als getrennte Binärdateien aus derselben
Sitzung, 4 Paare interleaved (Reihenfolge je Paar abwechselnd). Blöcke in
ms/Schritt, Pass-Zeilen aus dem letzten Block:

| Paar | alt Blöcke | neu Blöcke | alt Flood + Regen | neu `priorityFlood+computeRain` |
| --- | --- | --- | ---: | ---: |
| 1 | 142,1 / 138,3 / 138,6 | 128,4 / 130,0 / 129,1 | 35,73 + 2,78 = 38,51 | 34,26 |
| 2 | 146,5 / 155,6 / 148,9 | 130,8 / 133,1 / 131,2 | 37,33 + 3,02 = 40,35 | 36,29 |
| 3 | 138,2 / 142,7 / 138,4 | 137,5 / 137,8 / 134,1 | 36,65 + 2,76 = 39,41 | 36,80 |
| 4 | 144,3 / 146,5 / 137,1 | 132,3 / 134,5 / 121,4 | 36,33 + 2,57 = 38,90 | 33,82 |

Am 24. Dezember 2026 nach dem Rebase auf `2687e426` auf derselben Art VM noch
einmal gemessen, 5 Paare, sonst gleiches Protokoll:

| Paar | alt Blöcke | neu Blöcke | alt Flood + Regen | neu `priorityFlood+computeRain` |
| --- | --- | --- | ---: | ---: |
| 1 | 136,8 / 148,3 / 131,4 | 126,1 / 127,5 / 121,6 | 34,32 + 2,49 = 36,81 | 34,17 |
| 2 | 136,9 / 138,3 / 137,8 | 146,1 / 130,6 / 133,4 | 35,20 + 2,79 = 37,99 | 35,14 |
| 3 | 140,9 / 144,4 / 145,1 | 123,7 / 122,6 / 120,3 | 38,31 + 3,20 = 41,51 | 32,63 |
| 4 | 142,9 / 141,9 / 137,6 | 122,9 / 125,5 / 124,3 | 37,14 + 2,88 = 40,02 | 34,72 |
| 5 | 132,9 / 136,4 / 139,4 | 129,0 / 133,4 / 120,4 | 35,98 + 2,61 = 38,59 | 33,61 |

Die gemeinsame Spanne ist in allen 9 Paaren kürzer als Flood und Regen
nacheinander, um 2,6 bis 8,9 ms, und höchstens 0,15 ms länger als der alte Flood
allein. Der Regen verschwindet also hinter dem Flood. Mehr als die Eigenzeit des Regens
kann die Überlappung aber nicht sparen, und die liegt bei 2,5 bis 3,2 ms
(Median 2,78 ms). Was darüber hinausgeht, ist Streuung des Floods zwischen den
Prozessen. Dasselbe gilt für die Schritt-Minima (Median 138,3 → 129,6 ms und
136,9 → 121,6 ms): dort waren auch Pässe schneller, die der Umbau nicht berührt,
etwa `belt.parallel` und `updateIce`. Die Blöcke streuten im zweiten Lauf alt von
131 bis 148 ms und neu von 120 bis 146 ms, die Maschine ist geteilt. Belastbar
sind rund 2,8 ms je Schritt, etwa 2 %.

### Bit-Identität

`simperf --hash` (Pro-Maschine-Vergleich; keine Hex-Werte im Repo) alt == neu
auf derselben Maschine für Seed 1337 / dt = 100, Seed 1337 / dt = 15,
Seed 42 / dt = 100 und Seed 20 / dt = 100, nach dem Rebase für alle drei Seeds
mit dt = 100 und dt = 15. `computeFlow` läuft dabei sowohl
in der Generierung als auch in jedem Schritt; der Breach-Spin-up nimmt den
unveränderten Pfad.
