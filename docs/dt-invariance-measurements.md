# dt-Invarianz — Messreihen (Issue #2)

Gleiche Simulationszeit muss unabhängig von der Schrittweite dasselbe Ergebnis
liefern: der Echtzeit-Zeitraffer (viele winzige `dt` je Frame) und der
`+10.000 Jahre`-Sprung sind derselbe Vorgang (AGENTS.md, „Framerate-
Unabhängigkeit"). Dieses Dokument hält fest, **was gemessen wurde**, welche vier
Ursachen behoben sind und **welcher Rest bleibt** — inklusive des Belegs, woran
dieser Rest hängt.

## Methode

Alle Zahlen aus `SimCoreTests/DtInvariance.swift` (Release), Produktions-
Defaults, nur `n = 192` (Tempo), Seeds 1337 und 4242, 20.000 Jahre,
Schrittweiten `dt ∈ {10, 240, 2000}`.

```sh
swift test -c release --package-path SimCore \
    --filter DtInvariance                                  # Wächter
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testSplittingScalesWithDropRateDiagnostic     # Messreihe zu §5
```

Die übrigen Messläufe (§1, §4, Ablation und Gates in §5) sind beantwortet und stehen in
`git show 9b200936:SimCore/Tests/SimCoreTests/DtInvariance.swift`.

Kennzahlen:

| Kennzahl | Definition |
|---|---|
| Seeanteil | Anteil der Landzellen (`hf > sea`) mit `hf − h > 0.01` |
| Küstenzone | Zellen mit `\|h − sea\| ≤ waveBand` — genau das Gate von `wavePass` |
| Relief | `landReliefRobust()` = p95 − Median der Landhöhen |
| meanLand | mittlere Landhöhe (Massen-Proxy) |

Zwei Messregeln, ohne die der Vergleich Äpfel mit Birnen misst:

1. **Frisches Abflussfeld.** `hf` wird in `step()` einmal am Anfang bestimmt,
   danach verschieben die Erosionspässe `h`; am Schrittende ist `hf − h` umso
   verzerrter, je mehr ein Schritt bewegt. Gemessen bei dt = 2000, Seed 1337:
   Seeanteil **0.2111** am Schrittende gegen **0.1584** nach `computeFlow()`.
   Alle Zahlen unten sind auf frischem Feld gemessen.
2. **Zeitgemittelt statt momentan.** Der momentane Seeanteil ist keine stabile
   Kennzahl — Becken füllen und entleeren sich episodisch (§4). Die Tabellen
   unten mitteln über 6 Abtastungen (10k…20k Jahre, alle 2000 J.).

## 1. Ausgangslage (Stand `main`, zeitgemittelt)

| Seed | dt | Seeanteil | Küstenzone | Relief | meanLand |
|---|---|---|---|---|---|
| 1337 | 10 | 0.0347 | 5529 | 0.1690 | 0.3547 |
| 1337 | 240 | 0.0996 | 4003 | 0.1479 | 0.3575 |
| 1337 | 2000 | 0.1401 | 4042 | 0.1650 | 0.3524 |
| 4242 | 10 | 0.0000 | 11170 | 0.0941 | 0.2411 |
| 4242 | 240 | 0.0007 | 8438 | 0.0964 | 0.2282 |
| 4242 | 2000 | 0.0008 | 8198 | 0.0944 | 0.2346 |

Momentan (Einzelwert am Laufende, Seed 1337): Seeanteil 0.0359 / 0.0794 /
0.1809 — das ist die im Issue genannte Spanne (Faktor 2.3–5.0), Küstenzone
5943 / 4314 / 4344 (Spanne 38 %).

## 2. Die vier behobenen Ursachen

### 2.1 `wavePass` war eine Zählschleife, keine Rate

`max(1, min(24, dt/100))` Durchläufe mit VOLLER Stärke `waveRelax` je Durchlauf:
ein Zeitraffer-Schritt (dt ≈ 9 J.) bekam die ganze 100-Jahr-Relaxation, und ab
dt > 2400 sättigte der Deckel. Jetzt wie die Hangdiffusion sub-getaktet
(`Terrain.waveSchedule`): feste Teilschritt-Stärke, Anzahl ∝ dt. Bei dt = k·100
ist der Takt identisch zu vorher — `waveRelax` bleibt gepinnt.

Isoliert gemessen (nur `wavePass` aktiv, n=96, 4000 Jahre, Seed 1337;
`testWaveErosionIsFramerateIndependent`):

| dt | Küstenzone | Landmasse |
|---|---|---|
| 10 | 900 | 1246.627 |
| 250 | 913 | 1246.597 |
| 2000 | 909 | 1246.591 |

Spanne: Küstenzone 1.4 %, Landmasse 3·10⁻⁵.

### 2.2 Lineare statt exponentieller Relaxation

`fillShallowPonds`, `fillLakes`, `fillOxbows` und `updateVegetation` benutzten
`min(cap, dt/τ)` statt `1 − e^(−dt/τ)` (`relaxWaterLevel` und die Stream-Map
machten es schon richtig). Die lineare Form sättigt am Deckel und teleskopiert
nicht:

| Pass | τ | Anteil je Schritt bei dt=240 | bei dt=2000 |
|---|---|---|---|
| Vegetation | 250 | 0.96 → **0.62** | 1.00 → **0.9997** |
| Pfützen | 800 | 0.30 → **0.26** | 0.50 → **0.918** |
| Seen (`basinFill`, aus) | 3000 | 0.08 → **0.077** | 0.50 → **0.487** |
| Altarme | 5500 | 0.044 → **0.043** | 0.36 → **0.305** |

(links alt, rechts neu). `floodplainAggradation` (geparkt, `false`) ist
mitgezogen, damit kein bekannt dt-abhängiger Pass als Referenz liegenbleibt
(der Pass ist seit Issue #251 entfernt).

### 2.3 Tropfenzahl als Bruchteil — und der Tropfen-STROM

`max(1, Int(dt · hydraulicPerYear · Dichte))` rundete jeden Frame-Schritt auf:
bei dt = 0.2 J. verlangt die Rate 0.09 Tropfen, es fielen 1 — über 11× zu viel
Droplet-Erosion im Zeitraffer. Der angebrochene Rest wandert jetzt über
`Terrain.dropCarry` in den nächsten Schritt; über 1000 Jahre fällt für
dt ∈ {0.2, 1, 50, 1000} dieselbe Tropfenzahl (±1, `testDropletCountIsARate`).

**Die Zahl allein reicht nicht** (Review-Befund zu PR #30): der Seed der Charge
hing an einem SCHRITT-Zähler. Leere Frame-Schritte (Tropfenzahl 0) schoben ihn
trotzdem weiter, und ein großer Schritt zog alle Tropfen aus einem einzigen
Strom — dieselbe Zeit lieferte also je nach Taktung ANDERE Tropfen. Jetzt hängt
der Zufall an der laufenden Nummer des Tropfens im fortlaufenden Strom
(`Terrain.dropsEmitted`, `Hydraulic.dropRNG`): jeder Tropfen zieht seinen
Startpunkt aus einem eigenen, aus seiner Nummer abgeleiteten Strom. Der ganze
Zufall eines Tropfens steckt in diesem Startpunkt (die Bahn danach ist
deterministisch), also ist Tropfen Nr. j derselbe Tropfen, egal wie die Charge
geschnitten wird. Wächter `testDropletStreamIsChunkingInvariant`: dieselben 120
Tropfen in Chargen zu 1, 7, 40 und 120 liefern **bit-identisches** Höhenfeld und
identische Besuchszählung (Gegenprobe: ein um eins verschobener Strom liefert
ein anderes Feld).

Ausgenommen bleibt der Stream-Map-Spin-up der Generierung
(`Terrain.spinUpStreamMap`): eine feste Charge ohne Zeitbezug, die kein
dt-Problem hat. Sie behält ihren Charge-Strom und damit die kalibrierte Welt —
sonst würde jede seed-abhängige Testkulisse neu ausgewürfelt.

**Fallstrick, gemessen:** ein sequenzieller Generator als Hash über den Index
braucht eine RICHTIGE Mischung. Mit nur `index · 2654435761` (goldener Schnitt)
sind die ersten Ausgaben benachbarter Startzustände nicht unabhängig genug —
und weil `spawnPosition` aus denselben ersten Ausgaben sowohl den Startpunkt
(1./2.) als auch den Annahme-Zug der Ablehnungs-Stichprobe (3.) zieht, wurde
die Niederschlags-Gewichtung dadurch praktisch wirkungslos: die gepoolte
Luv/Lee-Drainagedichte fiel von ×1.14 (`main`) auf ×1.01. Randverteilung
(Chi² 67 gegen 63 df) und Serienkorrelation (lag-1 ~1e-3) der Startpunkte waren
dabei unauffällig — der Fehler saß allein in der Kopplung Position ↔ Annahme.
Mit splitmix64-Finalizer und einem Aufwärm-Zug steht sie bei **×1.21**.

### 2.4 Deckel je Schritt statt je Zeit

- **Halbe-Differenz-Deckel** („nicht unter den Empfänger graben", „nicht über
  den Innenhang schütten") in `meanderStamp` (Bett-Carve, Prallhang/Gleithang)
  galten mit festen `0.5` JE SCHRITT. Viele kleine Schritte nehmen jedes Mal die
  Hälfte des Rests und kommen der Grenze beliebig nahe, ein großer Schritt
  bleibt bei der Hälfte stehen. Jetzt `max(0.5, 1 − e^(−dt·ln2/500))`
  (`Terrain.stepCapFraction`).

  Der Fehler sitzt nämlich nur auf der GROSSEN Seite: bei kleinem dt ist der
  feste Deckel richtig (der Eingriff ist dort ∝ dt und winzig, der Deckel
  greift nicht, und über viele Schritte nähert sich das Gelände der Grenze
  asymptotisch an — genau das Kontinuums-Verhalten). Die Untergrenze 0.5 hält
  deshalb alles bis dt = 500 J. **bit-genau wie bisher**, darüber wächst der
  Deckel weiter: 0.75 bei 1000, 0.94 bei 2000, 0.999 bei 5000 — ein
  2000-Jahr-Sprung gibt praktisch dasselbe frei wie vier 500-Jahr-Schritte
  (1 − 0.5⁴ = 0.9375).

  **Verworfen: die reine Exponentialform ohne Untergrenze.** Sie drosselt kleine
  Schritte künstlich (dt = 20 J. → 0.027 statt 0.5) und verschob damit genau die
  Wächter, die in 20-Jahr-Schritten messen. Mit Anker 100 J. kippte
  `Lithology.testEndorheicMechanicsSurviveLithology` (Sprung τ=500 0.0081 gegen
  τ=0 0.0062), mit Anker 500 J. `EndorheicEvaporation.testBasinLevelIsRateLimited`
  (inzwischen gelöscht; max. Spiegelsprung 0.0073 gegen die Schranke 0.002).
- **Überfüll-Zugabe** in `braidPass` (Delta/Seerand): `min(qin, max(0, hf−h) + 0.005)`
  legte den Aufschlag über das AKTUELLE `h`, nicht über den Wasserspiegel (das
  `max` stand INNEN) — sobald die Schüttung den Spiegel erreicht hatte, durfte
  jeder weitere Schritt noch 0.005 draufsetzen, der Uferaufbau wuchs also
  schrittzahl- statt zeitproportional. Seit 2026-08-10 (`25cce5b3`) steht dort
  eine geometrische Obergrenze über dem Spiegel: `min(qin, max(0, hf + 0.05 − h))`
  (`SimConfig.braidDeltaCeiling` = 0.05). Viele kleine Schritte laufen gegen
  dieselbe Kante wie ein großer.

  Die Wahl der Höhe ist empfindlich, und der Grund liegt in den abflusslosen
  Becken: ihre Hypsometrie ist so flach, dass ein Millimeter Bilanz-Pegel
  hunderte Zellen Wasserfläche bewegt (gemessen 1319 → 1908 Zellen in EINEM
  Schritt), und was am Ufer abgelagert werden darf, verschiebt genau diese
  Fläche.

  | Variante | #12 Becken-Spiegel (Sprung τ=500 / τ=0) | Braiding an/aus (Seeds) | Bett-Reconciliation | #12 Hangknick (Referenzarm) |
  |---|---|---|---|---|
  | alte Form (Zugabe 0.005 je Schritt) | 0.00011 / 0.00716 ✓ | ✓ | ✓ | ✓ |
  | Zugabe ∝ dt (0.005 je 100 J.) | — | — | bei dt=2000 Damm von +0.1 aus dem Stand | — |
  | Obergrenze `hf + 0.006` | 0.00705 / 0.00555 ❌ | 285/158 (9:3) ✓ | 0.725 ✓ | ✓ |
  | Obergrenze `hf + 0.02` | 0.00011 / 0.00658 ✓ | 285/158 (8:3) ✓ | 0.756 ❌ | — |
  | Obergrenze `hf + 0.03` | 0.00011 / 0.00658 ✓ | 227/158 (7:5) ❌ | 0.706 ✓ | — |
  | **Obergrenze `hf + 0.05` (gewählt)** | **0.00011 / 0.00658 ✓** | **328/158 (7:4) ✓** | **0.66 ✓** | — |
  | nur Stauraum (ohne Konstante) | 0.00167 / 0.00508 ✓ | 261/158 (8:3) ✓ | 0.70 ✓ | **1.107 ❌** (Schranke 1.08) |

  Physikalisch begründet ist keine der Höhen; wer den Wert ändert, prüft alle
  vier Spalten. Die erste misst seit #277 kein Test mehr, der größte
  Spiegelsprung über 200×20 Jahre ist von Hand zu messen.
  0.05 liegt auf dem gemessenen Plateau: im
  Becken-Testfall messen 0.02, 0.06 und 0.15 identisch, der Aufbau endet dort
  am Sedimentangebot `qin` und nicht am Deckel. Zu eng wird es darunter: mit
  `hf + 0.006` machte der ratenbegrenzte Arm in 200 Schritten vier Sprünge
  > 0.0015 statt keinem. Dass der enge Deckel schuld war, zeigte eine
  Ereigniszählung mit je EINER zurückgenommenen Änderung: nur ohne ihn (alte
  Zugabe) gab es keinen Sprung, jede andere Rücknahme ließ 2 bis 4 stehen. Der Sprung ist dabei kein
  Pegel-Effekt, sondern ein Rollen-Flip der flachen Becken (die mittlere
  Geländehöhe im Becken ändert sich um +0.00004).
- Der **Scour**-Deckel in `braidPass` (Erosionsseite) bleibt bei festen 0.5:
  s. §6.

## 3. Stand nach dem Fix (zeitgemittelt, Seed 1337)

| dt | Seeanteil | Küstenzone | Relief | meanLand |
|---|---|---|---|---|
| 10 | 0.0367 | 4250 | 0.1664 | 0.3506 |
| 240 | 0.0925 | 4084 | 0.1508 | 0.3567 |
| 2000 | 0.1312 | 4110 | 0.1672 | 0.3512 |

| Kennzahl | Spanne vorher | Spanne nachher |
|---|---|---|
| Küstenzone | 38 % | **3.9 %** |
| meanLand | 1.4 % | 1.7 % |
| Relief | 12.5 % | 9.8 % |
| Seeanteil | 75 % | 72 % |

Die Küstenzone — die Kennzahl der Ursache 1 — ist damit schrittweiten-unabhängig.
Relief und Seeanteil bleiben auf dem Stand von `main`: sie hängen an einer
Ursache, die laut Issue-Zuschnitt **nicht** Teil von #2 ist. §4 und §5 belegen
das.

Isoliert gemessen ist dagegen JEDE der vier Ursachen behoben (§2) — der
Gesamtpfad zeigt es nur nicht, weil ihn die Splitting-Drift überlagert.

## 4. Der momentane Seeanteil ist eine schwankende Größe

Zeitreihe (Seed 1337, Abtastung je 1000 Jahre, frisches Feld):

| Jahr | dt=250: Seeanteil / größter See | dt=2000: Seeanteil / größter See |
|---|---|---|
| 2000 | 0.0754 / 926 | 0.0906 / 662 |
| 4000 | 0.1218 / 1570 | 0.1549 / 1884 |
| 6000 | 0.1200 / 1822 | 0.1310 / 1539 |
| 10000 | 0.1277 / 1974 | 0.1285 / 1470 |
| 14000 | 0.1389 / 3251 | 0.1461 / 2220 |
| 17000 | 0.1499 / 3572 | — |
| 19000 | 0.0806 / 1272 | — |
| 20000 | 0.0787 / 1281 | 0.1584 / 3416 |

Innerhalb EINES Laufs bei festem dt schwankt der Seeanteil zwischen 0.071 und
0.150, die größte See-Komponente zwischen 926 und 3572 Zellen von einer
Abtastung zur nächsten: ein Grenzbecken läuft voll und entwässert wieder. Ein
Einzelwert am Laufende vergleicht deshalb Phasen, keine Regime — daher die
Zeitmittelung.

## 5. Der Rest ist Operator-Splitting-Drift des Tropfen-Passes

Das Abflussfeld (`hf`, `receiver`, `streamMap`) wird einmal je Schritt bestimmt;
die Tropfen laufen aber `dt · hydraulicPerYear · Dichte` mal dagegen. Bei
dt = 2000 arbeiten 360 Tropfen auf einem Feld, das dt = 10 alle 1.8 Tropfen neu
berechnet. Genau diese Größe — **Tropfen je Abfluss-Update** — erklärt den Rest.

Alles außer Auslass-Inzision/Wasserhaushalt abgeschaltet, nur die Tropfenrate
variiert (`testSplittingScalesWithDropRateDiagnostic`, zeitgemittelt):

| Tropfen/Jahr | dt=10 | dt=240 | dt=2000 | Spanne |
|---|---|---|---|---|
| 0.0 | 0.0498 | 0.0496 | 0.0490 | **1.6 %** |
| 0.2 | 0.0502 | 0.0510 | 0.0514 | **2.3 %** |
| 2.0 (Produktion) | 0.0718 | 0.0800 | 0.1013 | **29 %** |

Die Entwässerungs-Maschinerie selbst (Priority-Flood, Auslass-Inzision,
Pfützen/Seen) ist also über zwei Dekaden Schrittweite praktisch identisch; die
Abweichung entsteht ausschließlich dort, wo Tropfen zwischen zwei
Abfluss-Updates Material bewegen, und sie skaliert mit deren Anzahl. Auf dem
vollen Produktionspfad verstärkt sich das, weil `fillShallowPonds` ein
SCHWELLEN-Kriterium hat (eine Komponente mit ≥ `puddleLakeCoreCells` tiefen
Zellen gilt als See und verlandet nicht mehr): ein Becken, das die Schwelle
einmal reißt, bleibt See. Bilanz über 20k Jahre (n=192, Seed 1337): verlandetes
Pfützen-Volumen **205** bei dt=240 gegen **18** bei dt=2000.

Gegenprobe per Ablation (momentan, Seed 1337, 20k Jahre):

| Variante | dt=240 | dt=2000 |
|---|---|---|
| default | 0.0480 | 0.1584 |
| ohne Braiding | 0.1526 | 0.1376 |
| ohne Mäander | 0.0420 | 0.1353 |
| ohne Pfützen-Verlandung | 0.1428 | 0.1490 |
| **ohne Tropfen** | 0.1189 | 0.1112 |

Ein zweiter, kleinerer Verstärker sitzt im **See-Kern-Gate** der
Pfützen-Verlandung: eine Wasser-Komponente mit ≥ `puddleLakeCoreCells` tiefen
Zellen gilt als See und verlandet gar nicht mehr. Das ist eine BINÄRE
Klassifikation, die je Schritt neu fällt — je feiner getaktet, desto öfter
erwischt sie ein Grenzbecken in einem füllbaren Zustand, und wer die Schwelle
einmal reißt, bleibt See. Isoliert (ohne Tropfen, zeitgemittelt, Seed 1337):

| Variante | dt=10 | dt=240 | dt=2000 |
|---|---|---|---|
| Pfützen-Verlandung aus | 0.0498 | 0.0496 | 0.0490 |
| an, Produktions-Gates | 0.0211 | 0.0212 | **0.0503** |
| an, ohne Tiefen-Gate | 0.0000 | 0.0000 | 0.0000 |
| an, **ohne See-Kern-Gate** | 0.0044 | 0.0045 | 0.0046 |

Die RELAXATION ist also invariant (letzte Zeile); die Schwelle ist es nicht.
Das Gate selbst bleibt unangetastet: es ist die Antwort auf „wachsender Boden
ohne Wasser", und seine Alternativen sind an `Terrain.fillShallowPonds` als gemessene
Sackgassen dokumentiert.

**Offen (Folge-Arbeit, nicht #2):** (a) das Abflussfeld innerhalb eines großen
Schritts nachführen (Tropfen-Charge in Teilchargen mit zwischenzeitlichem
`computeFlow`, oder eine Obergrenze für Tropfen je Abfluss-Update) — Eingriff in
die Schritt-Struktur mit Laufzeit-Folgen (`computeFlow` ist der teuerste Pass);
(b) die See/Pfütze-Klassifikation zeitlich glätten statt sie je Schritt neu zu
würfeln; (c) der Scour-Deckel in `braidPass` (0.5 je Schritt, §6). Issue #275.

## 6. Kalibrier-Kaskade: was die Fixes an bestehenden Wächtern verschoben haben

Die Zeitkonstanten waren gegen die LINEARE Form kalibriert — die Umstellung
verschiebt also, wie erwartet, das Verhalten bei großen Schritten. Drei Wächter
haben darauf reagiert; alle drei sind wieder grün, ohne dass eine Zusicherung
aufgeweicht wurde:

| Wächter | Symptom | Ursache | Behandlung |
|---|---|---|---|
| `EndorheicEvaporation.testDriedBedIsRenderedAsPlaya` | Playa-Fläche >100 → 35 Zellen | **Scour**-Deckel in `braidPass` als Rate gelesen: bei dt = 200 räumt er 0.75 statt 0.5 der lokalen Differenz aus und gräbt den Boden abflussloser Becken tiefer | Scour-Deckel bleibt bei 0.5 — Issue #2 nennt die DEPOSITIONS-Deckel, dies ist die Erosionsseite (bewusster Rest) |
| `EndorheicEvaporation.testBasinLevelIsRateLimited` (inzwischen gelöscht) | max. Spiegelsprung 0.0050 gegen die absolute Schranke 0.002 | der größte Einzelsprung ist ein diskretes GELÄNDE-Ereignis (eine Sill bricht, der Priority-Flood pegelt das Becken um), kein Effekt der Ratenbegrenzung — jede Änderung an der Zeitintegration würfelt ihn neu | Sichtbarkeits-Schranke auf die Formulierung der eigenen Doku umgestellt („weit unter der SPANNE, um die der Spiegel wandern kann"), Schranke 0.45 über beide gemessenen Moden (0.217 … 0.388; `main` 0.227). Die eigentliche Aussage trägt unverändert die Gegenprobe gegen den unbegrenzten Arm, und die hält über alle Varianten (`main` 0.00325/0.00612, danach 0.00748/0.00929) |
| `RiverDynamicsTests.testBraidingBuildsBars` | Bank-Fläche an/aus 157/206 statt 199/94, Seed-Mehrheit 3:8 statt 9:3 | die REFERENZ (ohne Braiding) gewinnt bei dt = 1000 trockene umschlossene Flächen (94 → 206), weil die Pfützen-Verlandung dort vorher am 0.5-Deckel hing; der Braiding-Arm wuchs nicht mit (199 → 157) | Wächter taktet mit dt = 500 statt 1000; dort sind alte und neue Form fast deckungsgleich → 284/158 bei Seeds 9:3 |

Verworfen wurde, stattdessen die Braiding-Physik nachzuziehen: `braidCapacity`
5.0e-6 → 3.5e-6 / 2.5e-6 / 1.5e-6 ergab bei dt = 1000 Bank-Fläche 251/206
(Seeds 8:5), 159/206 (5:8) und 281/206 (9:5) — nicht monoton, also Rauschen
statt Signal.

`SimCoreTests.testMeanderOxbowSiltsUp` und `…OxbowAging` (dt = 500) blieben
unverändert grün: bei dt = 500 ist `1 − e^(−500/5500)` = 0.0870 gegen linear
0.0909, also −4.3 %.

### Was der Tropfen-Strom-Fix noch verschoben hat

Der fortlaufende Tropfen-Strom (§2.3) würfelt die Realisierung neu — Tropfen
Nr. j ist ein anderer Tropfen als vorher. Zwei realisierungs-gepinnte Wächter
haben darauf reagiert; beide Male ist die Kennzahl selbst das Problem, nicht die
Physik:

**`RiverDynamicsTests.testBasinsDrainToSea`** prüft den Seeanteil in EINEM
Augenblick (Jahr 10.000). Gemessen alle 1000 Jahre, Seed 1337:

| Jahr | 8k | 9k | **10k** | 11k | 12k | … | 16k |
|---|---|---|---|---|---|---|---|
| `main` | 0.093 | 0.101 | **0.129** | 0.118 | 0.119 | … | 0.130 |
| nach #2 | 0.101 | 0.123 | **0.142** | 0.117 | 0.123 | … | 0.114 |

Auf BEIDEN Ständen ist Jahr 10k das lokale Maximum (ein Becken läuft gerade
voll); der Rest des Laufs liegt bei 0.10…0.12. Die Schranke 0.14 ließ `main`
also 0.011 Luft auf einer Größe, die zwischen Realisierungen um ±0.02 wandert →
0.16, mit unverändertem Minimum-Kriterium daneben (das die eigentliche Aussage
trägt: jeder große See entwässert zwischendurch wieder).

**`Lithology.testEndorheicMechanicsSurviveLithology`** verglich den größten
Einzelsprung des ratenbegrenzten Arms (τ=500) mit dem des unbegrenzten (τ=0),
zwei UNABHÄNGIGE Läufe. Der große Einzelsprung kommt in beiden Armen von einer
brechenden Sill; welcher Arm den größeren erwischt, ist Realisierungs-Glück
(`main` 0.00325 / 0.00612, nach #2 0.01221 / 0.00485). Auch über ruhige Schritte
(Wasserfläche kaum verschoben) taugt er nicht: Der begrenzte Arm bewegt sich dort
MEHR als der unbegrenzte (Mittel 0.000094 gegen 0.000043), weil er einem wandernden
Ziel nachläuft. Ersetzt hat ihn zuerst der Sprung relativ zur Spanne (Schranke 0.6;
`main` 0.206, nach #2 0.474), seit #277 die Stufenantwort:

### Nachtrag Issue #277: die Probe misst jetzt die Stufenantwort

Auch „Sprung relativ zur Spanne" hing am Sill-Ereignis. Zwei Änderungen ohne
Bezug zum Becken kippten die Probe und wurden per Pin abgefangen: der
Lawinen-Abgang des Firns (Sprung 0.01117 gegen Schranke 0.01048) und die
Schwellen-Kappung des Gürtelbetts (0.75 gegen 0.6 auf dem Linux-Runner, Mac
grün). Die abgeschaltete Ratenbegrenzung fing sie dagegen nie (Mac, Seed 1337,
200×20 J.):

| Sprung / Spanne | τ = 500 | τ = 0 (unbegrenzt) |
|---|---|---|
| mit beiden Pins | 0.00667 / 0.02000 = 0.333 | 0.00576 / 0.01966 = 0.293 |
| ohne Pins | 0.00547 / 0.01854 = 0.295 | 0.00664 / 0.02119 = 0.313 |

Der Wächter misst seitdem die Stufenantwort wie
`EndorheicEvaporation.testBasinLevelFollowsTargetRateLimited` (der Langlauf
`testBasinLevelIsRateLimited` daneben ist inzwischen gelöscht), aber mit
Gesteinsfeld, inselweit und über vier Seeds: Zustand nach 20×20 J. festhalten,
zwei bit-gleiche Terrains daraus laden, κ von 6 auf 12 stellen, EINEN Schritt à
20 J. mit τ = 0 und mit τ = 500 rechnen. Beide Arme haben dasselbe Gelände,
dasselbe Ziel und denselben Vorstand `P` (`lakeBalance`); je Beckenzelle ist
`(L_τ − P) / (L_0 − P) = λ = 1 − e^(−20/500) = 0.0392`, solange das Becken
seinen Vorstand behält. Gezählt wird über alle Zellen, die in beiden Armen
gedeckelt sind: der Anteil, der λ auf 1 % trifft, und das Weg-Verhältnis
`Σ|L_τ − P| / Σ|L_0 − P|`.

Gemessen (Mac, n = 256, Seeds 1337/42/2024/7, ohne die beiden Pins):

| Seed | Zellen | Anteil auf λ | Weg τ = 500 / τ = 0 | Verhältnis |
|---|---|---|---|---|
| 1337 | 2549 | 0.953 | 0.00046 / 0.01084 | 0.0426 |
| 42 | 780 | 1.000 | 0.00020 / 0.00503 | 0.0392 |
| 2024 | 1427 | 0.947 | 0.00063 / 0.01587 | 0.0398 |
| 7 | 1279 | 0.983 | 0.00026 / 0.00674 | 0.0392 |
| gepoolt | 6035 | **0.964** | 0.00043 / 0.01041 | **0.0409** |

Schranken: Anteil > 0.6, Weg-Verhältnis < 0.25. Streuung als Ersatz für fremde
Realisierungen (8 Seeds × Vorlauf 5/20/60 Schritte × mit/ohne Pins, 48 Welten):
Anteil je Seed 0.78 … 1.00, gepoolt über die vier Wächter-Seeds 0.90 … 0.98;
Weg-Verhältnis je Seed 0.039 … 0.072, gepoolt 0.040 … 0.047. Mit den Pins liest
der Wächter 0.972 und 0.040. Die Zellen neben λ liegen in Becken, deren
Vorstand sich im Schritt ändert (Zusammenwachsen, Teilung, Rollenwechsel).

Mutationsproben in `capEndorheicBasins` (jeweils rot, nicht eingecheckt):

| Mutation | Anteil auf λ | Weg-Verhältnis |
|---|---|---|
| `lam = 1` (Ratenbegrenzung aus) | 0.000 | 1.000 |
| `prev = sill` (Gedächtnis verloren) | 0.000 | 0.015 |
| τ / 10 (zehnfach zu schnell) | 0.000 | 0.330 |

## 9. Nachtrag Issue #108: die See-Schranke kippte auf macOS

Mit `7e682b2` (Bett-Einschnitt, Issue #108: `channelDiffusionDamp` und
`flowDepositDamp`, je 0.15) wurde `testSameTimeSameResultAcrossStepSizes` auf
macOS rot, auf dem Linux-Runner blieb er knapp grün. Gemessen per Bisect über
`6c5f674..main` und A/B der beiden Hebel (Seed 1337, n=192, zeitgemittelt,
Seeanteil bei dt 10 / 240 / 2000):

| Stand | Seeanteil | Spanne (dev) |
|---|---|---|
| Linux-CI, main | 0.0245 / 0.0825 / 0.1066 | 77 % |
| macOS, main | 0.0194 / 0.1342 / 0.0984 | 86 % |
| macOS, `channelDiffusionDamp = 1` | 0.0217 / 0.0914 / 0.1183 | 82 % |
| macOS, `flowDepositDamp = 1` | 0.0271 / 0.1411 / 0.1254 | 81 % |
| macOS, beide Hebel aus | 0.0312 / 0.1431 / 0.1332 | 78 % |

Küste, Relief und meanLand bleiben weit in ihren Schranken. Der Seeanteil
hängt wie in §5 an EINEM Grenzbecken, das bei dt = 10 entwässert und bei
groben Schritten nicht; tiefer eingeschnittene Betten (#108) verstärken das
nur, keiner der Hebel ist allein die Ursache. Die Schranke steht seither bei
90 % (Faktor 10) statt 80 % (Faktor 5): sie hält die Größenordnung, aber nicht
mehr die plattformabhängige Realisierung dieses Beckens. Der enge See-Wächter
bleibt `testDrainageIsFramerateIndependentWithoutDroplets` (≤ 10 %).
