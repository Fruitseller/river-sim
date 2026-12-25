# Zielbild-Messreihe (Issue #174)

Kennzahlen des Abnahmebogens aus Issue #174, headless gemessen. Definitionen
stehen EINMAL in `SimCore/Tests/SimCoreTests/ZielbildMetrics.swift`; die
Wächter der Pakete A und B lesen dieselben Funktionen.

Von den Messläufen hier stehen nur noch `testZielbildBaselineDiagnostic`,
`testZielbildMeanderTimeMeanDiagnostic` und `testBeltCouplingDistanceDiagnostic` im Testziel, alle
ohne `RS_VARIANT`. Die übrigen sind beantwortet; ihr Code zuletzt:
`git show 9b200936:SimCore/Tests/SimCoreTests/<Datei>` mit `BeltCoupling.swift`, `BeltLakes.swift`,
`CanopyCoverage.swift`, `MeanderBeltCalibration.swift`, `MeanderFieldMetrics.swift`,
`RiverBeltRender.swift` (`testMainStemBandDiagnostic`), `RiverContinuityDiagnostic.swift`,
`RiverDelta.swift`, `RiverUphill.swift`, `StreamMapRecall.swift`,
`TimelapseTransitionDiagnostic.swift` und `ZielbildMetrics.swift` (`testZielbildMapDiagnostic`).

Die gültigen Kennzahlen der Punkte 9–13 nennt der Anfang von § Paket B — Kalibrierung auf dem
Produktionsgelände.

```sh
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testZielbildBaselineDiagnostic
```

Produktions-Config (`SimConfig.production`, n = 720, world = 112,4789) mit
Einlauf (`productionSettleYears` = 3000), getaktet in 1000-Jahr-Schritten.

## Definitionen

- **Tiefland:** Landzelle (`hf > sea`) mit `macroSlope / cellSize <
  meanderFlatSlope`. `macroSlope` ist Höhe je ZELLE, die Mäander-Schwelle Höhe
  je WELTEINHEIT (Gate in `MeanderState.lateralStep`); ohne die Division wäre
  die Schwelle um den Faktor 6,4 zu scharf.
- **Korridore:** 4er-Zusammenhangskomponenten des Tieflands. „Flecken" zählt
  die ab 0,25 % der Landzellen; „Land in 4 größten" ist der Landanteil der
  vier größten. Das ist die Lesart von „≥ 20 % Tiefland in ≤ 4 Korridoren"
  (Punkt 1): bei einer Schwelle von 0,003 Höhe je Zelle zählt jede Talsohle
  im Hügelland als eigener Fleck, „höchstens vier Flecken" wäre damit eine
  Aussage über Talsohlen, nicht über Korridore.
- **Küsten-Reichweite:** größte Küstendistanz (4er-BFS) in einem der vier
  größten Korridore, sofern er die Küste berührt, geteilt durch die größte
  Küstendistanz der Insel. 1,00 = reicht bis zum küstenfernsten Punkt.
- **Zerklüftung Tiefland:** mittlerer Betrag des diskreten Laplace über die
  Tieflandzellen (Höhe je Zelle).
- **Hauptlauf:** Mäanderlauf mit der größten Abfluss-Summe über seine Knoten.
  Nicht „größter Abfluss am Ende": `traceChannels` bricht den Stamm an jedem
  Zusammenfluss, der Lauf mit dem größten Endabfluss ist deshalb meist ein
  Stummel aus wenigen Knoten vor der Mündung (Seed 1337: 13 Knoten).
- **Tieflandabschnitt:** längster Knotenbereich des Hauptlaufs, dessen
  Längsneigung über ±3 Knoten unter `meanderFlatSlope` liegt.
- **Breite:** bis Paket B gibt es keine Sim-Breite; gemessen wird die
  Band-Breite `2 · WaterRender.ribbonHalfWidthCells` am mittleren Abfluss des
  Abschnitts (Deckel 6,4 Zellen).
- **Wellenlänge / Amplitude:** Wendepunkte = Vorzeichenwechsel der über ±1
  Kanalbreite (mindestens ±2 Knoten) geglätteten Krümmung (bis zur Ist-Messung
  vor Paket A: ±2 Knoten); Wellenlänge = Luftlinie über zwei Halbwellen,
  Amplitude = größter Abstand einer Halbwelle zu ihrer Sehne. Seit der
  Kalibrierung von Paket B (zweiter PR) verschmelzen Halbwellen unter einer
  halben Kanalbreite Höhe mit ihren Nachbarn (`ZielbildMetrics.bends`): sie
  bleiben in den eigenen Ufern und sind kein Bogen. In Tabellen davor zählte
  jeder Vorzeichenwechsel; „roh" in den Tabellen (in `9b200936`) ist diese alte Lesart.
- **Gürtel:** bis Paket B (`barAge`) die Ausdehnung der im Lauf je
  überstrichenen Zellen quer zur Talachse (Mittel über ±12 Knoten), Median.
  Seit der Kalibrierung: Talachse über eine Mäanderwellenlänge entlang des
  Laufs (λ · Sinuosität, mindestens ±12 Knoten); die festen ±12 Knoten (±18
  Zellen) lagen bei ausgebildeten Bögen (λ ≈ 60–80 Zellen) unter einer halben
  Welle, die „Talachse" folgte dem Lauf. Seit dem vierten Schritt von
  Paket B: Abstand der Tangenten an die äußersten überstrichenen Zellen
  parallel zur Talachse über diese Wellenlänge, die Querschnitte starten am
  Lauf statt am Talachsen-Punkt; `beltAll` mittelt Amplitude und Gürtel nur
  über Läufe mit Bogen (§ Paket B — Gürtel-Messung und Wellenlänge).
- **Asymmetrie:** mittlere Tiefe am Außenufer geteilt durch die am Innenufer,
  Abstand max(1, b/4), nur Bögen mit |Krümmung| über dem Median. Bezug seit der
  Kalibrierung: Wasserspiegel bei bankfull = die NIEDRIGERE der beiden
  Uferkanten (Oberkante je Seite über 0,75–1,25 Halbbreiten). Davor der höchste
  Punkt im Querschnitt — an jedem Prallhang gegen eine Talwand war das die
  Wand (10–50 Kanaltiefen hoch), das Verhältnis maß die Wand statt der
  Wassertiefe (im selben Bogen ≈ 0,7 statt ≈ 2,4).
- **Altarme:** Schwerpunkt im Tiefland; „offen" bzw. „jung" = jünger als
  `WaterRender.oxbowVisibleYears`. „Nass" = davon so, wie
  `RiverRibbonRenderer` sie malt: ab `WaterRender.oxbowMinimumNodes` Knoten und
  mindestens ein Drittel der Knoten über offenem Wasser (`waterLevel − h` über
  `WaterRender.pondContourLo`). Cutoffs = über den Lauf aufsummierte neue
  Altarme (Alter 0 nach einem Schritt).

## Ist-Stand vor Paket A und B (2026-10-11, Basis `55323b5`, M4 Max)

### Großform

Spalte „Land in 4 größten" und „Küsten-Reichweite" nach der Definition oben
(nachgemessen auf `origin/main`, Jahr 2000 und 20.000; die erste Fassung
dieser Tabelle zählte die Reichweite über alle Flecken):

| Seed | Jahr | Tiefland | Flecken ≥ 0,25 % | Land in 4 größten | Küsten-Reichweite | Land am Rand | min. Randabstand | Eiszellen | Zerklüftung Tiefland |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1337 | 2000 | 35.5 % | 24 | 13 % | 0.00 | 659 | 0 | 11409 | 0.00361 |
| 1337 | 20000 | 48.0 % | 17 | 23 % | 0.51 | 725 | 0 | 5214 | 0.00211 |
| 1337 | 100000 | 65.9 % | 10 | – | – | 780 | 0 | 931 | 0.00124 |
| 42 | 2000 | 43.3 % | 12 | 32 % | 0.00 | 0 | 44 | 776 | 0.00304 |
| 42 | 20000 | 50.5 % | 13 | 41 % | 0.39 | 0 | 45 | 136 | 0.00200 |
| 42 | 100000 | 60.5 % | 8 | – | – | 0 | 44 | 0 | 0.00138 |
| 20 | 2000 | 42.7 % | 14 | 26 % | 0.00 | 280 | 0 | 11645 | 0.00298 |
| 20 | 20000 | 53.3 % | 14 | 40 % | 0.76 | 288 | 0 | 5782 | 0.00180 |
| 20 | 100000 | 68.2 % | 7 | – | – | 351 | 0 | 1469 | 0.00112 |

### Mäandergürtel, Hauptlauf

| Seed | Jahr | Tiefland-Knoten | Abfluss | Sinuosität | Breite | Wellenlänge | λ/Breite | Amplitude | Gürtel | Gürtel/Amplitude | Asymmetrie | Altarme offen / Tiefland | Cutoffs Hals / Chute |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1337 | 2000 | 293 | 68789 | 2.21 | 6.40 | 7.0 | 1.1 | 1.4 | 2.5 | 1.8 | 0.52 | 112 / 112 | 86 / 0 |
| 1337 | 20000 | 539 | 72816 | 2.41 | 6.40 | 7.1 | 1.1 | 1.5 | 6.5 | 4.4 | 0.67 | 650 / 2058 | 2075 / 0 |
| 1337 | 100000 | 69 | 50 | 3.01 | 6.40 | 17.4 | 2.7 | 4.5 | 3.5 | 0.8 | 0.89 | 358 / 1530 | 8202 / 0 |
| 42 | 2000 | 733 | 48247 | 2.91 | 6.40 | 12.7 | 2.0 | 2.7 | 1.5 | 0.5 | 0.99 | 28 / 28 | 18 / 0 |
| 42 | 20000 | 646 | 48522 | 2.48 | 5.65 | 8.9 | 1.6 | 1.8 | 6.0 | 3.4 | 0.77 | 253 / 761 | 773 / 0 |
| 42 | 100000 | 676 | 8 | 3.06 | 3.88 | 10.1 | 2.6 | 1.8 | 28.5 | 15.5 | 0.80 | 150 / 603 | 3113 / 0 |
| 20 | 2000 | 592 | 67382 | 2.60 | 6.40 | 7.0 | 1.1 | 1.5 | 2.5 | 1.7 | 0.59 | 122 / 122 | 71 / 0 |
| 20 | 20000 | 657 | 47006 | 2.72 | 4.20 | 7.1 | 1.7 | 1.6 | 8.0 | 4.9 | 0.76 | 432 / 1470 | 1454 / 0 |
| 20 | 100000 | 656 | 30052 | 2.57 | 2.98 | 9.3 | 3.1 | 1.9 | 26.0 | 13.5 | 0.77 | 263 / 1028 | 5258 / 0 |

### Lesart

- **Tiefland fehlt nicht, es ist zerstückelt.** Schon ab Jahr 2000 liegen
  35–43 % der Landzellen unter der Mäander-Schwelle, mit dem Alter bis 68 %.
  Es zerfällt aber in 12–24 Flecken; die vier größten tragen in Jahr 2000
  nur 13–32 % des Landes, und keiner davon berührt die Küste. Paket A muss
  das Tiefland also zusammenhängend machen, nicht vermehren.
- **Die Mäander sind keine Mäander.** Die Sinuosität des Hauptlaufs liegt mit
  2,2–3,1 sogar über dem Ziel, aber die Wellenlänge beträgt nur 1–3
  Kanalbreiten (Ziel 10–14) bei einer Amplitude von 1,5–2 Zellen: die
  Sinuosität kommt aus Zacken in der Größe der Bandbreite, nicht aus Bögen.
- **Asymmetrie verkehrt:** 0,5–1,0, das Innenufer ist gleich tief oder tiefer
  als das Außenufer (Ziel ≥ 2). Die Ufer-Rückkopplung versetzt eine Zelle bei
  ±1,6 Zellen, das Querprofil des Bandes sieht sie nicht.
- **Zu viele Cutoffs:** 770–2075 Hals-Cutoffs in 20.000 Jahren, gleichzeitig
  250–650 offene Altarme im Tiefland. Ziel sind ≥ 3 sichtbare; die vielen
  kleinen Schlingen-Seen sind ein Kandidat für den „Tümpel-Teppich" aus
  Paket C.
- **Lauf löst sich von der Entwässerung:** in Jahr 100.000 endet der
  Hauptlauf auf Seed 1337 und 42 auf Zellen mit 50 bzw. 8 Zellen
  Einzugsgebiet. Die Zentrumslinie ist dort von der D8-Rinne weggewandert;
  `refreshDischarge` liest an der Knotenposition, nicht am Gerinne.
- **Rand:** Seed 1337 und 20 haben Land im äußersten Gitterring (Punkt 3).
- **Gletscher:** Seed 42 hat ab Jahr 100.000 kein Eis mehr (Punkt 4 verlangt
  „ab Jahr 20.000").

## Nach Paket A (Großform, `rangeLandform`)

Gleiche Messung, Großform aus `RangeSkeleton` (`SimCore/Sources/SimCore/Landform.swift`):

| Seed | Jahr | Tiefland | Flecken ≥ 0,25 % | Land in 4 größten | Küsten-Reichweite | Land am Rand | min. Randabstand | Eiszellen | Zerklüftung Tiefland |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1337 | 2000 | 60.3 % | 13 | 48 % | 1.00 | 0 | 50 | 16319 | 0.00179 |
| 1337 | 20000 | 65.4 % | 4 | 63 % | 0.97 | 0 | 52 | 4543 | 0.00136 |
| 1337 | 100000 | 74.2 % | 3 | 73 % | 1.00 | 0 | 56 | 1008 | 0.00126 |
| 42 | 2000 | 66.0 % | 5 | 62 % | 1.00 | 0 | 82 | 6199 | 0.00183 |
| 42 | 20000 | 68.0 % | 6 | 64 % | 1.00 | 0 | 83 | 965 | 0.00156 |
| 42 | 100000 | 71.0 % | 1 | 70 % | 1.00 | 0 | 85 | 529 | 0.00150 |
| 20 | 2000 | 57.6 % | 6 | 52 % | 1.00 | 0 | 65 | 9613 | 0.00166 |
| 20 | 20000 | 59.9 % | 11 | 51 % | 1.00 | 0 | 66 | 2263 | 0.00141 |
| 20 | 100000 | 65.3 % | 3 | 64 % | 0.99 | 0 | 69 | 398 | 0.00136 |

Abnahmepunkte 1–4 auf allen drei Seeds erfüllt; Wächter
`ZielbildLandformTests` (Pflichtsuite, Jahre 2000 und 20.000), `LongRunCollapse`
grün. Die Zerklüftung des Tieflands sinkt um 40–50 % (Gegenprobe für Punkt 14
in Paket B: Referenz sind ab jetzt diese Werte).

Mäander-Kennzahlen unverändert schlecht (Paket B steht aus): λ/Breite 0,8–4,2,
Asymmetrie 0,6–0,8, 900–1800 Cutoffs je 20.000 Jahre.

Verworfen beim Kalibrieren (Karten über `testZielbildMapDiagnostic`):

- **Ebene direkt hinter dem Gebirge** (Hügel nur bis 2,4 R): die Ebene ist ein
  Kegel, von dem viele kleine Läufe parallel zur Küste rinnen; die Täler
  sammeln nichts. Hügelland bis 3,6 R, die Täler schneiden hinein.
- **Kamm mit Massiv-Faktor 0,65–1,0**: ein Hochplateau über der
  Frostgrenze (h ≈ 0,6), 29.500 Eiszellen auf Seed 1337 gegen 11.400 vorher.
  0,40–0,90 lässt die Gipfel variieren.
- **Vorberge auf 2,5-facher Frequenz** (eigene `ridged01`-Ebene): mehr kleine
  flache Talsohlen, 14–25 statt 5–12 Flecken in Jahr 2000.
- **Randabstand in absoluten Zellen** (24 + 70): fraß auf den Testgittern
  (n = 96…256) einen Großteil des Landes. Jetzt 3,3 % + 10 % von `n`.
- **Ellipse über die kurze Achse normiert** (alter Stand): bei `aRatio` 0,55
  ragte die lange Halbachse bis 1,8 Gitter-Halbbreiten, der Randabstand
  schnitt die Insel zu steilen, geraden Küsten.

### Offene Befunde aus der Test-Kaskade

- **Erledigt: Eis hing an der Schrittweite, schon vor #174.** Produktion,
  Jahr 20.000, Eismasse bei dt 100 gegen 1000 auf `origin/main`: 77,4 / 128,1
  (1337), 0,29 / 1,04 (42), 117,1 / 179,5 (20); mit der neuen Form 49,6 / 126,3,
  65,3 / 31,5, 162,3 / 57,1. Der Wächter `testIceIsFramerateIndependent`
  (n = 256) lag auf der alten Welt zufällig in einem ruhigen Bereich. Drei
  Ursachen (instabiler Eis-Transport bei dickem Eis, Pfützen-Verlandung
  füllte den Gletscherschliff großer Schritte wieder auf, Temperatur vom
  Schrittanfang), behoben und neu bewacht: `docs/glacier-measurements.md` §L.
- **Stream-Map trackt die großen Läufe schlechter.** `testStreamMapMarksAndPersists`
  (n = 256, Zellgröße der Suite) misst auf der neuen Form einen Recall von
  0,15 statt > 0,40: die Tropfen folgen den großen D8-Läufen in der flachen
  Ebene seltener. Das betrifft Abnahmepunkt 21 (Hauptlauf ohne Lücke) und ist
  in Paket C auf dem Produktionsgitter nachzumessen.

  Nachgemessen (`testStreamMapRecallDiagnostic`, Produktion n = 720, Jahr
  20.000, Welten von `0fec08b`): auf dem Produktionsgitter liegen 41–58 % der
  großen D8-Läufe (Abfluss ≥ 10 × Bach-Schwelle) über der Track-Schwelle,
  gemalt sind sie zu 94–96 %, weil Band und Abfluss-Vertrauen sie tragen.
  Die Stream-Map entscheidet nur über die kleinen Zubringer: unter 3 ×
  Bach-Schwelle sind 20–28 % gemalt, mit einer perfekten Stream-Map
  („Orakel") wären es 74–82 %. Das ist gewollt (weniger, dünnere Bäche; die
  Stütze filtert verwaiste Linien). Die Hauptlauf-Lücke von Seed 1337
  (18 %, längste 39 Zellen; 42: 0 %, 20: 12 % an der Quelle) bleibt OHNE
  Stream-Map gleich (18,1 %): sie kommt aus der Entkopplung Gürtel ↔ D8
  (#187, unten), nicht aus der Stream-Map. Deshalb keine Änderung an der
  Stream-Map.

## Paket B (Mäandergürtel, `meanderBelt`) — Stand des ersten PR

### Was der Gürtel tut

`Terrain.meanderBeltStep` ersetzt im Produktionspfad `migrateMeander` +
`meanderStamp` (die bleiben unverändert für `meanderBelt = false`):

- **Breite** `b(Q)` aus `WaterRender.ribbonHalfWidthCells` (dieselbe Kurve wie
  das Band), Abfluss je Knoten = größtes Einzugsgebiet im 3×3, entlang des Laufs
  monoton.
- **Migration nach Howard–Knutson.** Stromauf integrierte Krümmung (Γ = 2,
  Kernlänge L = 1,2 Breiten) explizit, CFL-getaktet je Lauf; der lokale Term
  (Ω = −1) ist eine Diffusion der Linie mit κ = |Ω|·Rate·b² und läuft
  IMPLIZIT (Rückwärts-Euler, tridiagonal). Lineare Analyse:
  σ(k) ∝ k²·(Γ/(1+(kL)²) − 1), Maximum bei (1+(kL)²)² = Γ, also
  λ ≈ 9,8·L ≈ 12 Breiten. Gemessen ohne Gelände (`MeanderBeltTests`):
  λ/b 10,2 / 10,4 / 15,7, dt 50 gegen 1500 Jahre 0,09 Zellen Abstand.
- **Erodierbarkeit** (Mobilität aus der Längsneigung, Talwand-Bremse,
  Ufer-Kohäsion) skaliert BEIDE Terme.
- **Stempel** über die volle Breite: Sohle `z_bf − D·(1 − η²)(1 + skew·a·η)`
  (Kolk außen), Material des Prallhangs als Bank innen bis knapp unter bankfull,
  `barAge` als Zustandsfeld. `channelCarve` gräbt seine Rinne nicht in
  Tiefland-Läufe des Gürtels.
- **Cutoffs:** Hals ab 1 Breite, Chute ab 1,5 Breiten Sehne bei 8-facher
  Schleifenlänge und Abfluss ab 4000 Zellen; höchstens 150 Breiten Schleife.
- **Netz:** Hauptstamm zuerst getrasst (längster Fließweg), Zubringer enden an
  ihrem Vorfluter und folgen ihm.

### Befunde beim Kalibrieren (Werkzeuge: `MeanderBeltCalibration`)

Jeder Punkt ist gemessen; verworfen, was nicht trug:

1. **Lokaler Term explizit** (als Teil der Rate): nur bis dt ≈ ds²/(2κ) ≈ 3
   Jahre stabil. Die Linie zackte im Knotenabstand, 1000–3000 Cutoffs je
   20.000 Jahre, die CFL-Teilschritte liefen in jeden Deckel.
2. **Lokaler Term als Glättung** mit Faktor `1 − e^(−4κ·dt/ds²)`: sättigte
   schon bei dt = 50 auf 1, die Diffusion wuchs mit der ZAHL der Teilschritte
   (19 % Kanalbreite Abstand zwischen dt 50 und 1500). Die scheinbar gute
   Wellenlänge (10 Breiten bei Kernlänge 3,5) war ein Artefakt davon; mit der
   impliziten Fassung und Kernlänge 3,5 wuchs nichts mehr (Analyse oben: nur
   λ > 22 Breiten wachsen dort, langsam).
3. **Kohäsion und Talwand-Bremse nur auf dem Wachstumsterm:** dort überwog die
   Diffusion, die Linie wurde gerade statt stehen zu bleiben (Rate 1,5 Zellen je
   1000 Jahre, Bewegung 0,2, Sinuosität fallend).
4. **Zug zur tieferen Uferseite** (Rückstellkraft gegen Abkoppeln): in jedem
   V-Tal ~4-mal stärker als der Wachstumsterm, Sinuosität 1,2. Standard jetzt
   aus (`meanderBeltPull = 0`); mit #187 samt Code entfernt.
5. **Bremse Ufer gegen gegenüberliegendes Ufer** direkt am Kanal: reagierte auf
   jedes sanfte Quergefälle. Ersetzt durch die Talwand 3,5 Breiten weit.
6. **Ohne jede Bremse:** die Ebene im Osten von Seed 1337 wurde zum Knäuel aus
   Schlingen durch Schlingen.
7. **Trasse in Index-Reihenfolge:** der Hauptlauf mit dem größten Abfluss war
   ein Stummel aus 30 Knoten (eine kurze Quelle nahe der Küste besaß den
   Unterlauf); feste Enden und Rand-Ausblendung lassen auf Stummeln keinen Bogen
   wachsen.
8. **Zubringer ohne Anschluss:** zwei, drei parallele Bänder durch denselben
   Gürtel. Mit Anschluss über den Abfluss AN DER STELLE zerhackte der Vergleich
   jeden Hauptlauf an jedem Zusammenfluss (die Mündungszelle des Zubringers
   trägt den Abfluss des Vorfluters) — verglichen wird jetzt der ganze Lauf.
9. **Rinne von `channelCarve`** (≈ 35 m) im Tiefland: hielt jede Schlinge fest.

## Paket B — Kalibrierung auf dem Produktionsgelände (zweiter PR)

Die letzte Aufschlüsselung je Punkt steht in § Gürtel im Zeitraffer, Nach der Korrektur (Oktober
2026: 209 von 240 bei dt 1000, 223 bei dt 100). Am 19.12.2026 waren es 222 von 240 im
Standardlauf (§ Mäanderform gegen Felddaten). Die Tabellen der Zwischenstände stehen in `9b200936`.

Werkzeuge in `MeanderBeltCalibration` (alle hinter `RS_MEASURE`):
`testBeltVariantsDiagnostic` druckt seitdem auch das MITTEL über die
Stützstellen der zweiten Laufhälfte (alle 2000 Jahre: Jahr 10.000–20.000 bzw.
50.000–100.000) — ein einzelner Zeitpunkt streut auf demselben Seed um
±0,3 Sinuosität und um den Faktor 2–3 in der Asymmetrie. Dazu
`RS_DETAIL` (Mobilität, Bremse, Längsgefälle je Lauf), `RS_WAVES`
(Halbwellen), `RS_PROFILE` (mittleres Querprofil der gemessenen Bögen),
`RS_OXBOW` (Wasser in jungen Altarmen), `testBeltIsolationDiagnostic` (Läufe
einer Produktionswelt ohne Stempel auf eingefrorenem Gelände bzw. einer
Ebene) und `testBeltKernelSpreadDiagnostic` (Streuung der Kern-Wächter).

### Befunde

1. **Der Kern ist konvektiv instabil, die Tiefland-Abschnitte sind zu kurz.**
   Howard–Knutson mit reinem Stromauf-Kern: Bögen wachsen, während sie stromab
   wandern, und brauchen 2–3 Wellenlängen Lauf, um aus Rauschen heranzuwachsen.
   Auf drei geraden Läufen ohne Gelände spülte der Kern seine Anfangszacken in
   ~60.000 Jahren hinaus (Sinuosität 1,00 ab Jahr 62.000, gerade Linie mit
   Spirale am festen Ende). Die wandernden Läufe der Produktionswelt sind
   15–60 Breiten lang mit festen Enden (Zusammenfluss, Mündung). Auf einer
   EBENE, ohne jede Gelände-Kopplung, wurden genau diese Läufe zu
   domänengroßen Schleifen (Radius ~10 Breiten) oder zu geraden Linien — die
   globalen Moden eines begrenzten, konvektiv instabilen Systems. Das Gelände
   war also nicht die Ursache.
   Hebel: Stromab-Anteil im Kern (`meanderBeltDownstreamWeight` 0,8 bei
   Stromauf 1,2; die Summe 2,0 hält die lineare Wellenlängen-Wahl, die
   Differenz setzt die Wanderung stromab) und eine Störquelle
   (`meanderBeltNoise`, Howard & Knutson 1984).
2. **Das Querprofil entstand, überlebte den Schritt aber nicht.** Direkt nach
   dem Stempel lag die äußere Hälfte 0,72 Tiefen unter bankfull, die innere
   0,29 (Verhältnis 2,5); am Schrittende war das mittlere Profil über die
   gemessenen Bögen ein symmetrisches V (η = ±0,5: 0,91 / 0,88 Tiefen über
   der Sohle). Vier Ursachen, jede einzeln gemessen:
   - Knoten-Knicke: die Krümmung über ±½ Breite trug |κ|·b bis 5, der Stempel
     kippte das Profil von Knoten zu Knoten. Jetzt Bogen-Krümmung über ±1
     Breite (`MeanderState.bendCurvature`, dieselbe Quelle für den Render).
   - Tropfen: der radiale Pinsel grub jeden Schritt ein V in das Bett. Jetzt
     tragen die Tropfen im Gürtelbett weder ab noch lagern sie ab
     (`Terrain.beltDropletGate`, dieselbe Doktrin wie `channelCarve`).
   - Sohlen-Ratsche: der Stempel trug ab, wo das Bett über dem Ziel lag, legte
     aber nur INNEN ab; Kolke außen blieben unter dem über ±2 Knoten
     gemittelten Ziel, der Bezug sank je Teilschritt. Das Gerinne lag ~2
     Tiefen unter der eigenen Aue, das Rest-Budget je Knoten 29
     Tiefen·Zellen (danach 13). Jetzt Ablage über die volle Breite.
   - Relaxation τ = 150 Jahre: das Bett lief der wandernden Linie um Zellen
     hinterher, am Prallhang lag die äußere Hälfte höher als die innere.
     Jetzt τ = 10 Jahre.
   Dazu Kolk-Schiefe 1,5 → 2,5 (Gleithang innen knapp unter bankfull) und der
   Deckel des Ziels auf die Bank-Oberkante: ab κ·η < −1 lag es sonst über
   bankfull.
3. **Die Messung maß an zwei Stellen etwas anderes als den Abnahmepunkt**
   (s. Definitionen): Wendepunkte aus flachen Halbwellen (0,0–0,3 Breiten
   hoch, 1–3 Breiten Sehne) drückten λ um 1–3 Breiten, und die Asymmetrie
   bezog sich an Prallhängen gegen eine Talwand auf die Wand. Die
   Gürtel-Achse über ±12 Knoten wurde ebenfalls korrigiert; sie fällt dadurch
   NIEDRIGER aus.

### Verworfen (Mittel Jahr 10.000–20.000 bzw. Jahr 20.000, alle Läufe)

| Variante | Sinuosität | λ/b | Asymmetrie | Grund |
| --- | --- | --- | --- | --- |
| nur Störquelle 0,005 / 0,01 / 0,02 | 1,05–1,35 | 0–17 | 0,8–1,3 | Gelände-Läufe zu kurz für den konvektiven Kern |
| Talwand-Bremse 4 / 8 / aus | 1,14–2,04 | 0–24 | 0,6–1,3 | kein Hebel; aus: Schleifen über die Ebene |
| Rate 0,03 (Kern 1,2) | 1,01–1,24 | 6–10 | 0,8–1,1 | frühere Cutoffs, Sinuosität fällt |
| Stromab 0,5 (Stromauf 1,5) | 1,23–1,45 | 7–8 | 0,9–1,1 | zu wenig Wachstum am Ort |
| Stromab 1,0 (symmetrisch) | — | — | — | Ebene: Schlingen bis Sinuosität 21 |
| Kernlänge 1,8 / 2,5 | 1,05–1,5 | 7–20 | — | Wachstum ∝ 1/L² zu langsam |
| Lokalterm −0,6 (Kern 1,6) | 1,40–2,07 | 6,0–6,4 | 1,1–1,2 | zu kurze Bögen |
| Gürtel NACH Tropfen und Diffusion im Schritt | 1,53–1,95 | 7–12 | 1,3–2,0 | half, aber ändert die `step()`-Reihenfolge; die Tropfen-Sperre trägt dasselbe ohne |
| Pfropf über die volle Kanalbreite | 1,68–1,75 | 7–11 | 2,4–2,9 | nasse Altarme unverändert (0,5–2,0), s. Punkt 13 |
| Bett-Tiefe 0,0035 (Breite/Tiefe 12) | 1,53–2,00 | 9–15 | 2,5–4,4 | nasse Altarme unverändert, unnötig |

### Warum kaum ein Altarm Wasser trägt (Punkt 13)

Ein abgeschnürter Bogen ist im Render nur dann Wasser, wenn
`waterLevel − h` über `pondContourLo` = 0,003 liegt. Die Bankfull-Tiefe ist
0,0021 (5 m bei 100 m Breite). Und das Tiefland ist für einen Mäanderfluss
steil: 1 Sim-Höhe ≈ 2,4 km, 1 Welteinheit ≈ 100 m, `meanderFlatSlope` = 0,02
entspricht 48 % Gefälle. Gemessen auf den wandernden Knoten (Jahr 20.000,
`RS_DETAIL`): Längsgefälle im Median 3,6 / 4,8 / 3,7 KANALTIEFEN JE
KANALBREITE, nur 6–10 % der Knoten unter 0,5. Ein Bogen, der ein bis zwei
Breiten talab reicht, fällt entlang seiner Länge um mehrere Kanaltiefen; als
Senke hält er Wasser nur im tiefsten Kolk. Gemessen in jungen Altarmen: die
Umgebung ihres Mittelknotens liegt 1–3 Tiefen UNTER ihrem Bett. Weder ein
Pfropf über die volle Kanalbreite noch ein tieferes Bett (Breite/Tiefe 12)
änderten die Zahl der nassen Altarme (0,2–2,7 im Mittel). Wassergefüllte
Altarme brauchen ein um eine Größenordnung flacheres Tiefland (Paket A) oder
eine Altarm-Darstellung ohne Wassersäule (Paket C: Ried und
Vegetationsbogen aus `BarMaterial`, schon vorhanden).

## Paket B — Zeitmittel-Abnahme (dritter Schritt)

**Entscheidung des Projekteigners:** die Mäander-Punkte 9–13 werden über
ZEITMITTEL je Seed gewertet: Fenster Jahr 10.000–20.000 und 50.000–100.000,
Stützstellen alle 2000 Jahre (6 bzw. 26), Kennzahl `ZielbildMetrics.beltAll`
über alle Mäanderläufe. Einzelzeitpunkte sind nur Streuung.
Altarme (Punkt 13) = sichtbare junge Altarme im Tiefland: jünger als
`WaterRender.oxbowVisibleYears`, ab `WaterRender.oxbowMinimumNodes` Knoten
(darunter zeichnen weder das Wasserband noch das Ried aus `BarMaterial`
etwas), Schwerpunkt im Tiefland. Seit #181 ist ein trockener junger Altarm
als Ried-Bogen sichtbar; Wasserfüllung verlangt der Punkt nicht.

```sh
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testZielbildMeanderTimeMeanDiagnostic
```

`RS_SEED` wählt einen Seed (die Läufe lassen sich parallel starten, je Seed
~10–15 s auf dem M4 Max). **Nicht messbare Stützstellen gehen nicht als 0 ins
Mittel**, sie werden ausgelassen und gezählt („n. m."): λ ohne Abschnitt mit
drei Wendepunkten, Gürtel/Amplitude bei Amplitude unter 0,5 Zellen,
Asymmetrie ohne Bogen über dem Krümmungs-Median (`ZielbildMetrics.Series`).

### Befund: der Gürtel schnürte Knicke ab, keine Bögen

Junge Altarme im Tiefland JEDER Größe gab es genug (Mittel 50.000–100.000:
6,5 / 7,8 / 4,6), sichtbar davon nur 3,7 / 1,8 / 1,4. Die Altarme waren zu
klein für den Render: Median 15 Knoten auf Seed 42 und 20 (Schwelle 20). Je
neuem Altarm (`testOxbowOriginDiagnostic`): bei voller Kanalbreite
(b ≈ 6,4 Zellen) 3–5 Breiten Bogenlänge, also ein Ring vom Durchmesser einer
Kanalbreite — ein Knick an einem Spiralkern, kein Mäanderbogen (ein
abgeschnürter Bogen ist 1–2 Wellenlängen lang, 10–30 Breiten). Auf der Karte
(`testBeltRiverViewDiagnostic`, Altarme unter 20 Knoten jetzt cyan, dazu
die Linien als Text für vergrößerte Ausschnitte) lagen die kleinen Altarme
im Kern eingerollter Schleifen.

Ursache: die örtliche Sättigung (`meanderBeltSinuosityStart/Full` = 2,0 /
2,8 über ±10 Breiten). Ein Bogen, dessen Hals sich schließt (Omega-Form),
hat dort eine örtliche Sinuosität über 3; das Wachstum stand also still,
bevor ein Hals zuging. Mit 3,0 / 4,0 wachsen die Bögen bis zum Cutoff: der
Altarm-Median in Jahr 20.000 steigt von 18 / 16 / 18 auf 28 / 54 / 37
Knoten, auf der Karte liegen die jungen Altarme als ganze Hufeisen neben dem
Lauf. Zwei Folgen, beide nachgezogen: die weiteren Bögen ließen die
Asymmetrie fallen (Mittel 10.000–20.000 auf 8 Seeds 2,01 → 1,67), weil der
Kolk erst bei Krümmungsradius / Breite = `meanderBeltPoolGain` voll
ausgebildet ist (2,5 → 4); und die größeren Bögen blieben an Aue-Stufen an
der Talwand-Bremse hängen, der junge Gürtel blieb schmal
(`meanderBeltBrakeDepths` 2 → 3: Gürtel/Amplitude 10.000–20.000 auf 12
Seeds 2,9 → 4,7). `meanderBeltPoolSkew` 2,5 → 3 ist auf 24 Seeds neutral
(Summe erfüllter Punkte 180 → 182 von 240); unter den gleichwertigen
Kandidaten ist es der mit den meisten erfüllten Punkten auf den
Matrix-Seeds (28 statt 24 von 30) — das ist Realisierung, nicht Physik, und
steht deshalb hier.

### Ensemble statt drei Seeds

Ein Zeitmittel über sechs Stützstellen streut je Seed noch stark, und jede
Parameter-Änderung zieht eine neue Realisierung. Gewählt wurde deshalb auf
24 Seeds (Matrix-Seeds plus 7, 99, 123, 5, 11, 3, 64, 777, 2024, 1, 2, 4, 6,
8–10, 12–16). Tabelle: Seeds mit erfülltem Punkt im Zeitmittel, in Klammern
das Mittel über die Seeds; „vorher" ist der Stand nach der Kalibrierung (`280f5d2`).

| Punkt | 10.000–20.000 vorher | nachher | 50.000–100.000 vorher | nachher |
| --- | --- | --- | --- | --- |
| 9 Sinuosität 1,5–2,5 | 18 (1,68) | 18 (1,84) | 17 (1,72) | 20 (1,88) |
| 10 λ/Breite 10–14 | 9 (10,3) | 15 (12,1) | 6 (9,1) | 12 (10,6) |
| 11 Gürtel ≥ 3 × Amplitude | 16 (3,8) | 17 (4,1) | 23 (13,4) | 24 (15,6) |
| 12 Asymmetrie ≥ 2 | 13 (2,52) | 18 (3,00) | 18 (2,60) | 24 (4,19) |
| 13 ≥ 3 sichtbare Altarme | 4 (1,7) | 16 (4,4) | 3 (1,7) | 18 (4,8) |

Summe erfüllter Punkte: 127 → 182 von 240.

### Verworfen

| Variante | Befund |
| --- | --- |
| Krümmungsdeckel im Kern, \|κ\|·b ≤ 0,3 / 0,5 | unterdrückt die Knicke, aber fast jeden Cutoff: Sinuosität 1,2–1,5, sichtbare Altarme 0–1,5 (Matrix-Seeds) |
| Chute ab 1500 Zellen statt 4000 | mehr Altarme, aber weiter klein (Seed 20: 31 von 41 unter 20 Knoten), Sinuosität Seed 42 1,3 |
| Chute-Sehne 2,5 Breiten, Schleife ≥ 6 × Sehne | ebenso; Asymmetrie 1,6–2,2 |
| Sättigung 2,5 / 3,5 | Zwischenstufe: Altarme 3,4 / 4,3 im Mittel (8 Seeds), Sinuosität Seed 20 1,35 |
| Sättigung 3,0 / 4,0 allein | Altarme auf 7 von 8 Seeds erfüllt, Asymmetrie 10.000–20.000 1,67 (1 von 8) |
| Sättigung 3,5 / 5,0 | Asymmetrie 10.000–20.000 1,64 (0 von 8) |
| dazu Störquelle 0,015 | Asymmetrie 1,66, Sinuosität 1,43 (8 Seeds) |
| dazu Gain 3,5 statt 4 | 88 von 120 erfüllten Punkten (12 Seeds) gegen 98 |
| dazu Bremse 2,5 / 4 | 91 / 85 von 120 |
| dazu Kernlänge 1,3 / 1,4 | Summe gleich (183 von 240 bei 1,3), λ 50.000–100.000 schlechter (7 von 24) |

### Kern-Wächter

Auf der unbegrenzten Ebene (`MeanderBeltTests`, drei Läufe à 20.000 Zellen)
wachsen die Bögen jetzt bis zum Chute-Cutoff, bevor ein Hals zugeht: über acht
Rausch-Seeds 0–2 Hals- neben 323–501 Chute-Cutoffs in 60.000 Jahren
(vorher 3–12 Hals). Der Langlauf-Wächter führt deshalb einen Lauf unter der
Chute-Schwelle (3000 Zellen): 59–76 Hals, 201–343 Chute, örtliche
Sinuosität 3,3–5,1 (Grenze 6). Nach der Kern-Kalibrierung von #187
(Rate 0,03, Kern 1,0 Breiten) über 24 Rausch-Seeds: 131–169 Hals, 610–772
Chute, örtliche Sinuosität 4,6–8,1 (Median 6,1), Selbstkreuzungen 0 auf
allen; auf Linux kippte die Grenze 6 (Seed 7: 7,66). Ein enger Omega-Bogen
kurz vor dem Hals-Cutoff erreicht über 20 Breiten Bogenlänge allein schon
7–8, die Sinuosität ist also kein Knäuel-Maß. Der Wächter prüft seitdem das
Knäuel selbst (keine Selbstkreuzung, Gegenprobe
`testSelfCrossingsSeparatesKnotFromOmega`) und hält die Sinuosität nur grob
unter 10. Wellenlängen- und dt-Wächter laufen
unverändert (der Kern erreicht dort die Sättigung nicht): dt 50 ↔ 1500 nach
3000 Jahren 0,33–0,59 Zellen über acht Rausch-Seeds (Grenze 0,96).

### Wächter

`ZielbildLandformTests.testRangeLandformMeetsTheAcceptanceSheet` nimmt im
selben 20.000-Jahre-Lauf das Zeitmittel des ersten Fensters (sechs
Stützstellen je Seed, kein zusätzlicher Lauf) und prüft das Mittel über die
drei Seeds. Die Schranken liegen unter dem kleinsten Dreier-Mittel aus den
24 Seeds (alle 2024 Kombinationen): Linux zieht mit anderer System-libm eine
andere Realisierung, ein Wächter je Seed wäre dort Zufall.

| Kennzahl | Wächter | kleinstes Dreier-Mittel (24 Seeds) | Matrix-Seeds |
| --- | --- | --- | --- |
| Sinuosität | > 1,25 | 1,30 | 1,68 |
| λ/Breite | 7,5–16,5 | 8,2 (größtes 14,6) | 12,8 |
| Gürtel/Amplitude | > 2,7 (bis zum vierten Schritt > 1,7) | 2,80 (alte Messung 1,77) | 5,4 (3,7) |
| Asymmetrie | > 1,7 | 1,76 | 2,74 |
| sichtbare Altarme | > 0,8 | 1,03 | 6,1 |
| Median Altarm-Knoten (Jahr 20.000) | ≥ 20 (seit #187 ≥ 15) | 20,7 (seit #187 15,3) | 39,7 (seit #187 20,0) |

Das zweite Fenster (bis Jahr 100.000) läuft nur im Diagnostic (je Seed
~10 s lokal, auf dem CI-Runner ein Mehrfaches).

## Paket B — Gürtel-Messung und Wellenlänge (vierter Schritt)

Ausgang: 28 von 30 Prüfungen im Zeitmittel, Ensemble (24 Seeds wie oben) 182
von 240. Offen waren Punkt 11 auf Seed 20 im Fenster 10.000–20.000 (2,6) und
Punkt 10 auf Seed 42 im Fenster 50.000–100.000 (8,3, nur 10 von 26
Stützstellen messbar). Geprüft wurde zuerst die Messung, mit den Kennzahlen
je Lauf und Stützstelle (Abschnittslänge, Sehne, Wendepunkte, λ, Amplitude,
Gürtel) und dem Mobilitätsprofil entlang jedes Laufs. Die Physik ist in
diesem Schritt unverändert, geändert wurde nur `ZielbildMetrics`.

```sh
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testZielbildMeanderTimeMeanDiagnostic
```

Die Messung von vorher (Querschnitt ab der Talachse, Mittel über alle Läufe)
lief bis Issue #282 über `RS_BELT_AXIS=1` im selben Lauf. Schalter und Zweig
sind entfernt, ihre Werte stehen in den „vorher"-Zeilen dieses Abschnitts.
Ebenso die Roh-Messung von vor der Kalibrierung (`rawInflections`: jeder
Vorzeichenwechsel ein Wendepunkt, Asymmetrie gegen den höchsten Punkt im
Querschnitt): ihre Werte sind die „(roh)"-Spalten in § Paket B — Kalibrierung
auf dem Produktionsgelände (in `9b200936`).

### Punkt 11: die Gürtel-Messung sah den eigenen Bogenzug nicht

Seed 20, Jahr 10.000, längster Lauf (224 mobile Knoten, Sinuosität 1,90,
λ 15,3 Breiten): Amplitude 5,15 Breiten, gemessener Gürtel 5,9 Breiten,
Verhältnis 1,2. Ein Bogenzug mit Amplitude A belegt quer zum Tal aber
mindestens 2A + b = 11,3 Breiten, schmaler kann der Gürtel nicht sein. Zwei
Fehler:

1. **Querschnitt ab dem Talachsen-Punkt.** Die Messung lief EINEN Querschnitt
   vom Schwerpunkt der Knoten über eine Wellenlänge aus und brach nach 1,5
   Zellen Lücke ab. Der Schwerpunkt liegt zwischen den Bögen; trägt die
   Innenseite eines Bogens dort keine Bank (Gelände über der Bank-Oberkante,
   kein Budget), endet die Messung, bevor sie den Lauf erreicht.
2. **„Nicht messbar" als 0 im Mittel über die Läufe.** `beltAll` mittelte
   Amplitude und Gürtel über alle Läufe, auch über die ohne Bogen (unter zwei
   Wendepunkten, Amplitude 0). λ und Asymmetrie zählten dort schon nur die
   messbaren Läufe, und `Series` schließt dasselbe für die Stützstellen aus.

Korrektur, auf alle Seeds gleich: Gürtel = Abstand der beiden Tangenten an
die äußersten überstrichenen Zellen, parallel zur Talachse, über eine
Wellenlänge. Das ist die Lehrbuch-Definition (Linien an die Außenkanten der
Bögen) und wörtlich der Abnahmepunkt („Ausdehnung von `barAge ≥ 0` quer zum
Tal"). Die Querschnitte starten an jedem zweiten Knoten im Fenster, die
Lückenregel bleibt. Amplitude und Gürtel mitteln nur über Läufe mit Bogen.

Jede Hälfte einzeln, Ensemble (Seeds mit erfülltem Punkt 11, in Klammern das
Mittel über die Seeds):

| Messung | 10.000–20.000 | 50.000–100.000 | Seed 20, 10.000–20.000 |
| --- | --- | --- | --- |
| vorher (ab Achse, alle Läufe) | 17 (4,05) | 24 (15,6) | 2,6 |
| nur: Mittel über Läufe mit Bogen | 2 (2,12) | 24 (6,0) | 1,9 |
| nur: Querschnitte ab dem Lauf | 23 (8,86) | 24 (25,6) | 7,2 |
| beide (neu) | 23 (4,98) | 24 (10,4) | 5,8 |

Lesart: über die Läufe mit Bogen allein lag die alte Messung im jungen Fenster
bei ~2, also unter 2 + b/A, der Untergrenze jedes Bogenzugs. Sie maß dort
nicht den Gürtel. Die Hülle allein bläht das Verhältnis über die Läufe ohne
Bogen auf (Gürtel ohne Amplitude), erst beides zusammen ist konsistent. Die
neue Messung ist im alten Fenster STRENGER (Seed 42: 28,0 → 13,8; Seed 20:
11,6 → 7,1) und im jungen großzügiger. Am Lauf von oben misst sie 13,5
Breiten: 2A + b plus 2,2 Breiten überstrichen, Verhältnis 2,6.

Zur Mechanik: der junge Gürtel ist tatsächlich schmal. In den ersten 20.000
Jahren wachsen die Bögen weitgehend am Ort (am Lauf oben 2A + b plus 2,2
Breiten), erst die Wanderung verbreitert ihn (zweites Fenster 7–14). Das ist
das erwartete Bild. Ein Schwellenwert-Hebel wäre hier nur an die Messung
angepasst gewesen.

### Punkt 10 auf Seed 42 (50.000–100.000): Messung begrenzt, Physik auch

Je Stützstelle und Lauf: die mobilen Abschnitte sind 40–170 Knoten lang
(10–50 Breiten Bogenlänge). Sie beginnen dort, wo der Abfluss
`meanderBeltMinCells` erreicht, und enden am Zusammenfluss oder an der
Mündung, nicht an kurzen Steilstücken (Mobilitätsprofil: Lücken von ein, zwei
Knoten sind selten, Zusammenlegen ist kein Hebel). Eine volle Welle (drei
Wendepunkte) braucht λ · S ≈ 19 Breiten Bogenlänge plus die angeschnittenen
Enden. Die Läufe zerfallen in zwei Gruppen:

- gewundene Zubringer (Abfluss 2000–3700, unter `meanderChuteMinCells`, also
  nur Hals-Cutoffs): Sinuosität 2,5–5,7, Sehne des ganzen Abschnitts 8–11
  Breiten, λ 5–8 Breiten. Das sind die meisten messbaren Stützstellen;
- flache, lange Bögen am Stamm (Sinuosität 1,05–1,2, Halbwellen mit 10–20
  Breiten Sehne): im Abschnitt nur zwei Wendepunkte, nicht messbar.

Die Kennzahl misst also, was sie soll, auf dem, was da ist. Die gemessenen
Werte liegen bis auf einen (19,4) bei 3,5–9,9, das Mittel 8,3 ist kein
Ausreißer weniger Stützstellen.

Geprüfte Korrekturen der Messung, verworfen:

- **λ aus Halbwellen** (2 × Sehne zwischen benachbarten Wendepunkten, messbar
  ab zwei Wendepunkten): auf denselben 205 Abschnitten mit mindestens drei
  Wendepunkten (Seeds 1337, 42, 20, 7, 99, 5; Jahr 10.000–100.000) liegt sie
  im Mittel 14 % über der Definition (Luftlinie über zwei Halbwellen; 7 % bei
  Sinuosität unter 2, 21 % darüber, Dreiecksungleichung). Seed 42 käme auf
  11,7, das Ensemble für Punkt 10 auf 19 / 17 von 24 Seeds, aber durch eine
  großzügigere Kennzahl, nicht durch bessere Bögen.
- **Mindestlänge des Abschnitts** (Sehne ≥ 14 Breiten, damit die Zielwelle
  hineinpasst; entfernt die Verzerrung zu kurzen Wellen): auf Seed 42 blieben
  3 von 12 gemessenen Abschnitten (λ 18,9 / 9,9 / 8,0). Ein Mittel aus drei
  Stützstellen ist keine Abnahme.

Parameter, im Ensemble gegen den Stand (Messung jeweils gleich):

| Variante | Ensemble | Matrix-Seeds | Seed 42 λ, 50.000–100.000 |
| --- | --- | --- | --- |
| Stand, alte / neue Gürtel-Messung | 182 / 188 | 28 / 29 | 8,3 |
| Chute ab 3000 Zellen statt 4000 (alt) | 176 | 26 | 15,6 |
| Chute ab 2500 (alt) | 177 | 26 | 12,8 |
| Chute ab 2000 (alt) | 176 | 26 | 11,5 |
| Kernlänge 1,7 statt 1,5 (neu) | 162 | 23 | 12,4 |
| Kernlänge 1,9 (neu) | 164 | 24 | 13,4 |

Jede Variante dreht λ auf Seed 42 in den Zielbereich, verliert aber im
Ensemble (Chute: λ, Sinuosität oder Asymmetrie; Kernlänge:
sichtbare Altarme 16 → 7–10 von 24). Das ist Anpassung an eine
Realisierung. Punkt 10 blieb auf Seed 42 im zweiten Fenster offen. Erfüllt
ist er dort bei dt 1000 seit der Kopplung (#187), bei dt 100 seit der Korrektur
in § Gürtel im Zeitraffer (14,4 → 12,3, `data/belt-dt-174.csv`). Im
Ensemble erfüllten ihn damals 12 von 24 Seeds (Mittel 10,6); ein Hebel dafür
müsste die gewundenen Zubringer unter der Chute-Schwelle oder die Länge
der mobilen Abschnitte angehen, nicht die Messung.

## Flüsse laufen bergauf (Befund im Zeitraffer, Jahr 230.000)

Befund des Projekteigners (Seed 1337, um Jahr 230.000): „als würden manchmal
die Flüsse hochfließen, während sie so einen schönen Bogen bilden".
Werkzeug: `RiverUphill.swift` (`RibbonUphill.measure` am fertigen
`RibbonMesh`), alle hinter `RS_MEASURE`:

```sh
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testRibbonUphillDiagnostic
```

`testRibbonUphillMapDiagnostic` (Karte als PPM, `RS_CROP`, Längsprofil eines
Laufs mit `RS_CHANNEL`, Welt-Cache `RS_CACHE`) und
`testRibbonUphillHistoryDiagnostic` (Läufe an ihrem festen Quellknoten über
die Zeit) für die Ursache. Gemessen wird die Höhe, auf die der Renderer das
Band legt (Spiegel über Wasser, sonst Gelände unter der Mitte), gegen das
laufende Minimum stromauf; ein Anstieg zählt, wo er auf sichtbaren
Stützpunkten (Deckkraft ≥ 0,25) liegt. Welt: Produktion mit Einlauf,
1000-Jahr-Schritte, M4 Max.

### Ursache

Das Band liegt auf dem Gelände unter der Lagrange-Zentrumslinie, und nichts
hält dieses Gelände stromab fallend: die Linie ist nicht an die
D8-Entwässerung gebunden. Das gilt seit den Bändern (#34) und auch auf
`origin/main` (vor #174). Der Gürtel (#174 B, `be90e77`) macht es häufig:
`refreshBeltDischarge` nimmt das größte Einzugsgebiet im 3×3 und trägt es als
laufendes Maximum stromab. Berührt eine Linie einen größeren Fluss, erbt sie
dessen Abfluss für den Rest ihres Laufs, auch wenn sie ihn wieder verlässt.
Beispiel Seed 1337: ein Zubringer mit festem Kopf bei Zelle (138, 336) trägt
210.000 Jahre lang 9–90 Zellen Abfluss; in Jahr 220.000 erreicht der
Hauptlauf seinen Kopf, die ganze Linie bekommt 10.072 Zellen, wird mobil
(`meanderBeltMinCells`) und wächst in 10.000 Jahren von 48 auf 105 Knoten,
83 % davon ohne ein Viertel ihres Abflusses im D8-Netz darunter, Gelände vom
Kopf zum Ende 0,182 → 0,203 (≈ 50 m bergauf). Das Abfluss-Vertrauen von
#174 C2 (`ac5a85b`, `ribbonTrust`) hält solche Läufe unabhängig von der
Stream-Map sichtbar.

Anstiege über 30 m auf sichtbaren Band-Stützpunkten (je 1000 Stützpunkte):

| Stand | 1337 J20.000 | 1337 J230.000 | 42 J20.000 | 42 J230.000 |
| --- | --- | --- | --- | --- |
| `origin/main` (alte Welt) | 10 (0,5) | 71 (4,6) | 2 (0,3) | 9 (2,8) |
| #174 vor dem Fix | 33 (4,8), max 230 m | 16 (5,6), max 114 m | 10 (4,6), max 110 m | 8 (4,7), max 76 m |
| #174 mit Fix | 0, max 16 m | 0, max 16 m | 0, max 16 m | 0, max 16 m |

Vor dem Fix lagen in Jahr 230.000 57 % (1337) bzw. 51 % (42) der
Anstiegs-Summe auf Stücken ohne D8-Lauf mit halbem Abfluss in 3 Zellen;
38 % bzw. 28 % aller sichtbaren Stützpunkte hatten weniger als ein Viertel
ihres Abflusses im D8-Netz darunter.

### Fix

`RiverRibbonRenderer.fadeUphill` (Render, die Sim bleibt bit-gleich): liegt
das Gelände unter dem Band mehr als `WaterRender.ribbonUphillFadeStart`
(0,004 ≈ 10 m) über dem tiefsten Punkt stromauf, blendet das Band aus, voll
ab `ribbonUphillFadeEnd` (0,008 ≈ 19 m); dort malt das Raster das echte
D8-Wasser über `bandCoverage`. Die Höhen bleiben, wie `river_ribbons.gd` sie
verlangt. Sichtbare Band-Stützpunkte: 6879 → 5523 (1337 J20.000),
2843 → 1900 (1337 J230.000), 2182 → 1763 / 1687 → 1446 (42). Hauptlauf
(`testMainStemBandDiagnostic`, Jahr 20.000): Lücke unverändert 16,3 / 0 /
12,2 % (1337 / 42 / 20), Band-Anteil 1337 67,1 → 66,1 %, Band-Zellen ohne
D8-Lauf in 3 Zellen 2649 → 1540.

Wächter: `RibbonUphillTests` (Kunstwelt mit Rücken quer zur Linie; vor dem
Fix 23 Kantenpaare bis 0,0275 über dem Spiegel stromauf sichtbar).

Der Fix versteckt nur das Band. Das Erben des Abflusses in
`refreshBeltDischarge` läuft in der Produktion seit #187 nicht mehr (§ Gürtel und
Entwässerung: Avulsion). Rohe Bänder steigen stellenweise weiter an, `fadeUphill` bleibt nötig.

Nachtrag 2026-11-06 (Befund des Eigners, Seed 1337 / Jahr 532: „die Arme
breiten sich aus, aber teilweise wird kein Wasser gerendert"): das
ausgeblendete Band ließ das gestempelte Gürtelbett als trockene Sandrinne
stehen. Die Sim schneidet jetzt Schwellen im Gürtelbett bis
`SimConfig.meanderBeltSillCutDepths` (3) Bankfull-Tiefen unter den
Wasserspiegel stromauf (#187 Vorschlag 1); D8 folgt der Rinne.
Hauptlauf-Knoten (Abfluss ≥ 2000 Zellen) ohne Wasser, Seeds 1337/42/20,
Jahre 500–20.000: 2,7–13,9 % → 0,2–7,6 %, davon durch `fadeUphill`
1,2–7,4 % → 0–2,7 %. Mäander-Zeitmittel 9–13: Masken unverändert
(Zahlen am Config-Wert). `fadeUphill` bleibt für die Rücken über der
Schnitt-Grenze.

Nachtrag 2026-11-07 (Review zu PR #222): Die Kappung verschiebt die
Realisierung jeder Welt mit Gürtel. Konsequenzen, alle am selben Stand
A/B gemessen (Kappung 3 gegen 0):

- Aue-Zerklüftung (Punkt 14, Jahr 20.000) steigt meist um 1–10 %: Mac
  0,0014660/0,0015625/0,0015768 → 0,0014817/0,0016418/0,0015660,
  Linux 0,0014007/0,0015419/0,0015009 → 0,0015464/0,0016577/0,0015712.
  Die Abnahme-Schranke ist neu gemessen: 0,00165 → 0,0017 (Mac Seed 42
  mit Kappung 0,0016418 lag nur 0,5 % darunter; die Krusten-Grenze bleibt
  0,0020 und mehr).
- Linux-Kipper, die an ihrer MECHANIK nicht schuld waren, pinnen die
  Kappung aus (`TestCalibration.calibrationMeanderBeltSillCutDepths`):
  die Ratenbegrenzungs-Probe in Lithologie (Sprung/Spanne 0,75 gegen
  Schranke 0,6) und der Mündungs-Wächter (Seed 42: eine Mündung biegt
  am Übergang zur Mündungs-Kette auf 24 % Halbbreite bei voller
  Deckkraft; am Mac biegt dieselbe Mündung nicht). Wie beim Lawinen-
  Abgang des Firns und beim Delta-Pass. Nachtrag #277: die
  Lithologie-Probe misst seitdem die Stufenantwort eines Schritts und
  läuft ohne diesen Pin (`docs/dt-invariance-measurements.md` §6).
- Der Bank-Wächter (`RasterBeltTests`) prüft seitdem die Abzweig-
  Freistellung nach, die der Renderer schon immer trifft: Ein D8-Lauf,
  der nicht zum Band zurückkehrt, ist keine Abkürzung über die Bank und
  wird als Avulsions-Wasser gemalt (Linux-Realisierung: ein Abzweig mit
  39-Zellen-Patch und 528–1285 Zellen Einzugsgebiet kreuzt die Bank).

### Ursache in der Sim: Versuche (nicht übernommen)

Auftrag nach dem Render-Fix: das Erben des Abflusses in
`refreshBeltDischarge` (#179) abstellen und abgekoppelte Linien nicht weiter
wandern lassen. `testRibbonUphillDiagnostic` maß dafür die ROHEN Bänder
(`RiverRibbonRenderer.fadesUphill = false`) und den ausgeblendeten Anteil
(`git show 9b200936:SimCore/Tests/SimCoreTests/RiverUphill.swift`);
`testBeltCouplingDistanceDiagnostic` den Abstand wandernder Knoten zum
nächsten D8-Gerinne mit mindestens halbem Abfluss.

**Befund: der kalibrierte Gürtel lebt von der Abkopplung.** Produktion, Seed
1337, Jahr 20.000: nur 35 % der wandernden Knoten liegen höchstens 1,5 Zellen
von ihrer Rinne, 58 % höchstens 6, 17 % weiter als 20 Zellen. Die Bögen, die
die Punkte 9–13 erfüllen, sind zu einem großen Teil Linien, die neben der
D8-Entwässerung mäandern und ihren Abfluss nur über das laufende Maximum
tragen. Jede Regel, die das Erben wirklich stoppt, nimmt ihnen Abfluss und
Mobilität:

| Variante (Werte Seeds 1337 / 42 / 20, Fenster 10.000–20.000) | Sinuosität | sichtbare Altarme | rohe Anstiege > 30 m (1337 J20k / J230k, 42 J20k / J230k) |
| --- | --- | --- | --- |
| Produktion | 1,79 / 1,63 / 1,63 | 10,7 / 3,2 / 4,5 | 33 / 16, 10 / 8 |
| Deckel: Abfluss ≤ größtes D8-Einzugsgebiet in 6 Zellen | 1,18 / 1,19 / 1,24, λ meist n. m. | 20,8 / 6,7 / 9,0 | 20 / 4, 4 / 5 |
| Deckel 10 / 15 / 20 Zellen + Schwelle 3 | 1,30–2,33 je Seed, λ und Gürtel/Amplitude bis 26 von 26 n. m. | 1,2–12,2 | – |
| Zuwachs zählt erst nach 2 Breiten Weiterführung + Bergauf-Bremse 3 | 1,20 / 1,52 / 1,43 | 1,7 / 1,3 / 1,2 | – |
| Zuwachs nach 1 Breite | – | – | 19 / 7, 2 / 6 |
| Bergauf-Bremse 3 Bankfull-Tiefen allein | 1,70 / 1,81 / **1,40** | 5,8 / **1,7** / **2,7** | 20 / 10, 7 / 3 |
| Bergauf-Bremse 6 allein | – | – | 18 / 14, 7 / 7 |
| Bett-Schwellen bis 3 Tiefen schneiden allein | 1,76 / 1,83 / 1,64 | 6,7 / 3,0 / 5,7 | – |

„–" = nicht gemessen. Keine Variante bringt die rohen Anstiege unter das
Niveau, das der Render-Fade ohnehin abfängt (größter roher Anstieg weiter
38–170 m), und jede, die das Erben stoppt, kippt die Punkte 9–13 (Sinuosität
unter 1,5, sichtbare Altarme unter 3). Das Schwellen-Schneiden (der Stempel
gräbt den Bezug auf den tiefsten Bezug stromauf, wenn der Anstieg höchstens
3 Tiefen beträgt) koppelt am meisten an (Knoten ≤ 1,5 Zellen von der Rinne
35 → 47 %, ≤ 6 Zellen 58 → 71 %) und hält die Kennzahlen am ehesten
(verfehlt: λ 1337 im zweiten Fenster 7,4, Altarme 42 im zweiten Fenster 1,9,
Asymmetrie 20 im ersten 1,77).

Seit 2026-11-06 läuft ein Schwellen-Schnitt in anderer Bauform: Er misst am
Wasserspiegel statt an der Sohle stromauf (`meanderBeltSillCutDepths`, Nachtrag oben).

Folgerung: die Ursache war die fehlende Kopplung von Gürtel und
D8-Entwässerung, nicht die Abfluss-Regel allein. Gelöst in § Gürtel und
Entwässerung: Avulsion (#187).

## Geister-Seen im Mäandergürtel (Befund im Zeitraffer, Jahr 2.305)

Befund des Projekteigners (Seed 1337, Jahr 2.305, Schrägsicht): in den
Mäanderschlingen und neben den Bändern lagen große, fleckige,
halbdurchsichtige Seen, durch die der Sand der Bänke schien, ohne klare
Uferlinie. Werkzeug: `BeltLakes.swift`, hinter `RS_MEASURE`:

```sh
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testBeltLakesDiagnostic
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testBeltLakeHistoryDiagnostic
```

Gemessen werden die Seen, die `terrain.gdshader` malt (See-Gate ≥
`lakeGateLo` und Wassersäule `waterLevel − h` über `pondContourLo`), als
4er-Komponenten. „Im Gürtel" heißt: die Mehrheit der Zellen liegt im
Kanal-plus-Bank-Streifen eines wandernden Laufs, auf einer Bank
(`barAge ≥ 0`) oder an einem Altarm. Produktion mit Einlauf,
100-Jahr-Schritte, M4 Max.

### Ursache

Die Seen standen nicht im Wasser der Physik. `Terrain.waterLevel` (der
Darstellungs-Spiegel) relaxierte mit τ = 350 Jahren in BEIDE Richtungen auf
den Füllstand `hf`. Auf trockenem Boden ist `hf = h`, der Spiegel war dort
also eine verzögerte Kopie des Geländes. Der Gürtel-Stempel (#179, `be90e77`)
gräbt das Bett aber in wenigen Jahrzehnten eine Kanaltiefe tief, seit der
Kalibrierung (#183, `c1ecdff`, `meanderBeltRelaxYears` 150 → 10) binnen
~10 Jahren. Jede frisch abgetragene Zelle trug damit für Jahrhunderte einen
Geister-See der Tiefe des Abtrags; im Kanal selbst gab das Band an diese
Fläche ab (seit `c6a3d3c` malt nur eine Seite), daneben stand sie über den
Bänken. Ihre Tiefe fiel mit dem Spiegel langsam durch die Tiefen-Rampe des
Shaders: daher halbdurchsichtig und fleckig.

Geister-Zellen = Spiegel > hf + 0,01 bei Wassersäule über `pondContourLo`,
Seed 1337, Jahr 2.200–2.400, 10-Jahr-Schritte:

| Stand | Geister-Zellen Gürtel / sonst | Säule hf / Spiegel (Gürtel) |
| --- | --- | --- |
| ohne Gürtel (`meanderBelt = false`) | 64–99 / 44–166 | 0,0005 / 0,014 |
| Gürtel, Relaxation 150 J. (≈ #179) | 693–701 / 802–1127 | 0,0005 / 0,017–0,018 |
| Gürtel, Produktion (#183) | 1117–1364 / 1312–1495 | 0,0003–0,0006 / 0,019–0,021 |
| nach dem Fix | 0 / 0 | – |

Die hf-Säule der Geister-Zellen liegt bei 0,0005 (trocken), der Spiegel bei
0,02, rund zehn Bankfull-Tiefen (D = 0,0021 bei 6,4 Zellen Breite).

### Fix

`Terrain.relaxWaterLevel` dämpft nur noch den Anstieg (den Sill-Plug des
Sägezahns, für den die Glättung da ist); fällt `hf`, folgt der Spiegel
sofort. Die Physik liest `waterLevel` nicht: Fingerabdruck ohne
`waterLevel` (Produktion, Seed 1337, 100 × 100 J. Einlauf + 30 × 100 J.)
vorher und nachher `c7c4f28eb407f835`. `simperf --hash` ändert sich, weil
`waterLevel` im Inventar steht: `1625b1e4b83c85f4` → `e505e21e35d719aa`
(nachher zweimal gleich). Zielbild-Punkte 9–13 inkl. „davon nass" und die
Cutoff-Zahlen auf 1337 / 42 / 20 unverändert (Tabelle § Zeitmittel-Abnahme,
Nachher, in `9b200936`). `simperf --repeat 3`, fünf Runden abwechselnd vorher / nachher:
56,9 / 54,7 — 54,8 / 55,5 — 56,4 / 55,2 — 57,4 / 59,6 — 54,2 / 54,2 ms je
Schritt, Median 56,4 / 55,2 (Rauschen). Wächter:
`LakeLevelStability.testWaterLevelNeverStandsAboveFill` (rot ohne Fix: Spiegel
0,24 über `hf`), `testWaterLevelDampsFillJumps` grün.

Abwägung (Review-Befund „Seespiegel fällt ungedämpft", bewusst so belassen):
der Sägezahn, für den die Glättung da ist, entsteht beim ANSTIEG (Sill
zugeschüttet, `hf` springt fürs ganze Becken); der gedämpfte Spiegel steigt
während des ~100-jährigen Plugs nur um den Rest, und genau diesen Rest gibt
der sofortige Abfall wieder ab. Die sichtbare Amplitude bleibt damit dieselbe
(`testWaterLevelDampsFillJumps`). Ein See, der über seinen Auslass natürlich
ausläuft, senkt `hf` selbst nur mit der Inzisionsrate; der Spiegel folgt ihm
ohnehin stetig. Nur ein Becken, das in EINEM Schritt angezapft wird, ist
einen Sim-Schritt später leer; im Bild verteilt die Überblende der Uploads
(`RenderState.frame`) auch das über den Zeitraffer-Takt. Eine Dämpfung des
Abfalls bräuchte ein Kriterium „Boden wurde abgetragen" gegen „See läuft
aus", das der Spiegel allein nicht kennt, und brächte die Geister-Seen
zurück, sobald es danebenliegt.

Gemalte Seen vorher → nachher (Anzahl / Zellen; „halbdurchs." = Zellen mit
Tiefen-Rampe unter 0,5):

| Seed, Jahr | im Gürtel | halbdurchs. im Gürtel | außerhalb |
| --- | --- | --- | --- |
| 1337, 2.300 | 7 / 646 → 5 / 202 | 294 → 46 | 5 / 5584 → 3 / 5420 |
| 1337, 20.000 | 3 / 151 → 1 / 35 | 69 → 14 | 2 / 4456 → 2 / 4453 |
| 42, 2.300 | 0 / 0 → 1 / 1 | 0 → 0 | 1 / 11 → 1 / 2 |
| 42, 20.000 | 4 / 316 → 1 / 38 | 157 → 18 | 0 → 0 |

Was im Gürtel bleibt, ist echtes Wasser (`hf − h` über `lakeRawWetDepth`
auf allen gemalten Kernzellen): auf Seed 1337 ein tiefes Becken bei Welt
(−21,2; 5,4), 174 Zellen, im Mittel 38 D tief, das ohne Gürtel genauso
steht (334 Zellen). Kandidaten für die Seen aus dem Bericht (aus der Karte
zugeordnet, nicht im Bild bestätigt): die Geister-Komponenten bei Welt
(13,8; 6,8) (67 Zellen, Spiegel im Mittel 14,7 D über dem Boden, hf 4,6 D,
45 Zellen im Kanal) und (9,9; −11,4) (46 Zellen).

## Raster-Abkürzungen im Mäandergürtel (Befund im Zeitraffer, Jahr 2.305)

Befund des Koordinators nach dem Geister-See-Fix (Seed 1337, Jahr 2.305,
`RS_TARGET="13.8,6.8"`, Draufsicht): breite, flache, blockige blaue Flächen
mit treppigen, rechteckigen Ufern in und zwischen den Schlingen, teils quer
zum Hauptlauf, dazu kleine runde blaue Punkte neben den Bändern. Werkzeug:
`testBeltLakeZoomDiagnostic` in `BeltLakes.swift` (Ausschnitt als BMP mit
`RS_DUMP`, Komponenten-Tabelle, ganze Karte; Zeitraffer-Takt 15 Jahre wie
`Main.gd`, `RS_TIME=1` misst das Wasserfeld).

### Was die Flächen sind

Keine Seen: im Ausschnitt (±110 Zellen) malt der See-Kanal nichts, und unter
keiner der Flächen steht Wasser (`hf − h` über `pondContourLo` auf 0–2
Zellen je Komponente). Es ist der Fluss-Kanal (R) des Raster-Wassers, also
D8-Läufe mit 3.000–14.000 Zellen Abfluss (Hauptlauf-Klasse), 7–17 Zellen
breit. Zwei Arten:

| Komponente (Zellen) | Breite | D8-Abfluss | Band ≤ 3 Zellen | auf Gleithang-Bank | Art |
| ---: | ---: | ---: | ---: | ---: | --- |
| 476 | 17 | 13.361 | 110 | 383 | Abkürzung über den Gleithang zwischen zwei Bandbögen |
| 102 | 9 | 9.823 | 99 | 9 | Abkürzung am Band entlang |
| 1.249 | 38 | 9.891 | 28 | 287 | Hauptlauf ohne Band (das Band endet stromauf, das Raster übernimmt) |

Die Abkürzung entsteht, weil Gürtel-Linie und D8-Entwässerung nicht
gekoppelt sind (§ Flüsse laufen bergauf): der D8-Lauf fließt über die Bank
quer durch die Schlinge, das Band malt den Bogen außen herum. Die
Bergauf-Blende ist nicht die Ursache: ohne `fadeUphill` blieben die
Komponenten unverändert (476 / 102 / 1.249 Zellen).

**Treppenform:** das R-Feld ist ein Zellraster. Der Lauf folgt den D8-Zellen
(acht Richtungen, also selbst eine Treppe), wird mit zwei
4er-Dilatationen (`widenThresholds`) und einem 3×3-Blur verbreitert und im
Shader bilinear gelesen und mit `smoothstep(riverMaskLo, riverMaskHi)`
geschwellt. Die Kontur läuft deshalb an Zellkanten entlang. Bei einem
Ein-Zellen-Bach fällt das nicht auf, bei einem auf der flachen Bank voll
verbreiterten Hauptlauf schon. Seen haben eine Kontur je Pixel aus
`waterLevel − h`, Raster-Flüsse keine.

**Runde Punkte:** Ein- bis Drei-Zell-Flecken des Rasters im Band-Korridor
neben der Bandkante, wo das Band nicht deckt. Korridor-Zellen waren ganz vom
Kohärenz-Gate (`streamGate`, 28 Zellen) ausgenommen, damit der Saum
überlebt; die Ausnahme galt aber auch für alles, was der Korridor darüber
trug. Nach Blur und Uferring im Shader standen sie als runde Punkte.

### Fix (`WaterFieldRenderer`, Kalibrierung `WaterRender`)

- Auf Gleithang-Bänken (`barAge ≥ 0`) trägt das Raster nur den Saum, wenn
  höchstens `rasterBarBandReachCells` = 16 Zellen entfernt ein sichtbares
  Band (Deckung ≥ 0,3 an seiner Zentrumslinie) mit mindestens dem halben
  Abfluss läuft (`rasterBarBandDischargeRatio`). Reichweite 8 ließ von der
  Abkürzung 158 Zellen stehen, 16 nahm sie ganz, 32 schnitt schon den
  bandlosen Hauptlauf an (1.249 → 730).
- Die Gate-Ausnahme des Korridors gilt nur noch für den Saum.

Ganze Karte, Jahr 2.305, vorher → nachher:

| Seed | sichtbare Raster-Flecken unter 28 Zellen | sichtbarer Raster-Fluss auf Bänken ohne Band |
| ---: | --- | --- |
| 1337 | 150 (479 Zellen) → 2 (2) | 1.769 → 713 Zellen |
| 42 | 93 (338) → 0 | 568 → 232 |
| 20 | 97 (346) → 0 | 858 → 383 |

Hauptlauf (`testMainStemBandDiagnostic`, D8-Hauptlauf, Anteil der Zellen
ohne Band und ohne Raster), vorher → nachher:

| Seed | Jahr 2.300 | Jahr 20.000 |
| ---: | --- | --- |
| 1337 | 2,0 → 5,6 % (längste 6 → 12) | 16,8 → 18,4 % |
| 42 | 4,5 → 9,8 % (längste 11 → 18) | 0 → 0 % |
| 20 | 19,5 → 29,2 % (längste 62 → 85) | 12,2 → 12,2 % |

Die Kennzahl zählt Zellen des D8-Pfads. Wo der D8-Lauf die Schlinge
abkürzt, malt jetzt das Band den Fluss außen herum, die Abkürzung selbst
zählt als Lücke. Auf Seed 1337 / Jahr 2.300 kommen 1,0 Punkte aus dem
Korridor-Gate und 2,6 aus der Bank-Schranke; auf Seed 20 fast alles aus der
Schranke (allein 28,3 %; in der Karte ist es der D8-Lauf quer durch die
große Schlinge im Osten). Nicht
abgefangen: der bandlose Hauptlauf (Komponente 1.249) bleibt Raster und
damit treppig; dort fehlt das Band, nicht die Schranke.

Kosten: `WaterFieldRenderer.bytes`, Produktion Seed 1337 / Jahr 2.305, M4
Max, Median über 15 Aufrufe, drei Runden abwechselnd vorher / nachher:
8,36 / 9,65 — 9,07 / 9,46 — 8,65 / 9,87 ms (rund +1 ms je Wasser-Update).
Ein Vollbild-Maximumfilter über die Reichweite kostete +2 ms und wurde
durch die Suche nur an Bank-Zellen mit Raster-Fluss ersetzt. Die Sim ist
unberührt.

Wächter: `RasterBeltTests` (beide rot ohne den Fix: 9 Flecken unter dem
Gate, 17 Raster-Zellen auf Bänken neben dem eigenen Band).

## Gürtel und Entwässerung: Avulsion (#187)

Ausgang: die Zentrumslinien des Gürtels und die D8-Entwässerung liefen
getrennt (§ Flüsse laufen bergauf, § Raster-Abkürzungen). Auftrag #187:
die Ursache in der Sim beheben, Ansatz „Avulsion" — ein überhöhtes Gerinne
springt in den tieferen Fließweg. Parallel lief ein zweiter Ansatz
(durchgehende Rinne mit monotoner Sohle); dieser Abschnitt misst nur die
Avulsion. Vorher = `0fec08b`, nachher = Branch `t3/174-belt-avulsion`,
Produktion, M4 Max.

```sh
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testBeltCouplingHistoryDiagnostic
# RS_SEED, RS_YEARS, RS_DT, RS_EVERY, RS_VARIANT, RS_SEGLOG=<Jahr> (Aufbau der Läufe)
```

`testBeltCouplingDistanceDiagnostic` und `testZielbildMeanderTimeMeanDiagnostic`
lesen seit #187 `RS_DT` (Schrittweite, Standard 1000).

### Was die Kopplung tut (`Terrain.coupleBeltToDrainage`)

Einmal je Schritt, auf dem frischen Abflussfeld, vor der Migration:

- **Welche Flüsse es gibt, sagt das D8-Netz.** Das große Netz (ab
  `meanderMinCells`) zerfällt in Hack-Abschnitte: an jedem Zusammenfluss läuft
  der größere Zufluss weiter, der kleinere endet IN der Zusammenfluss-Zelle
  (`Terrain.drainageSegments`, dieselbe Regel für die Trasse beim Generieren,
  `MeanderState.traceHorton`). Je Abschnitt ein Lauf. Der Abfluss eines
  Knotens ist das Einzugsgebiet der Abschnittszelle, an der er liegt, entlang
  des Laufs monoton; die Zusammenfluss-Zelle zählt zum größeren Fluss. Ein
  Erben über eine Berührung ist damit ausgeschlossen, und ein Fluss, den ein
  Pinselstrich seiner Linie beraubt hat, bekommt im nächsten Schritt wieder
  eine (Befund 5 des Sim-Reviews zu `0fec08b`, Liste in `9b200936`).
- **Wo er liegt, sagt die alte Linie.** Jeder alte Knoten, der höchstens
  `0,5 · b + meanderBeltCouplingSlackCells` (4 Zellen) von einer
  Abschnittszelle liegt, gehört dorthin; zusammenhängende Strecken werden in
  den neuen Lauf übernommen, kurze Abweichungen eingeschlossen. Wo keine alte
  Strecke liegt, setzt die Kopplung die Abschnittszellen ein (geglättet).
- **Avulsion.** Verlässt eine Linie ihren Abschnitt über mindestens
  `meanderBeltAvulsionWidths` (2) Kanalbreiten, oder liegt das Gelände unter
  dem abgekoppelten Stück im Mittel mehr als `meanderBeltAvulsionDepths` (2)
  Bankfull-Tiefen über dem Abschnitt, springt der Fluss in den D8-Weg — als
  Ereignis mit der Rate 1/`meanderBeltAvulsionYears` (1000 Jahre),
  deterministisch aus Zeit und Ort. Das verlassene Gerinne eines wandernden
  Laufs wird ab `meanderBeltAbandonMinWidths` (5) Kanalbreiten Altarm (Alter
  am Schrittende, verkorkt und verlandet wie nach einem Cutoff), immer
  bekommt es eine `barAge`-Narbe.

Wächter: `BeltCouplingTests` (Kunstwelt: ein abgekoppeltes Stück springt,
der Altarm entsteht, der Oberlauf bleibt, kein geerbter Abfluss; bei sehr
großem τ springt nichts; eine Linie ohne Fluss verschwindet, der Fluss wird
getrasst), dazu Determinismus und Bank-Alter mit wandernden Läufen auf dem
kleinen Gitter.

### Befunde

1. **Ein erster Entwurf am Quellknoten verlor die Läufe.** Der D8-Weg ab der
   Quelle eines Laufs, gekappt am größeren Zusammenfluss, mit Sonderregeln für
   Anzapfung, geköpfte Läufe, neue Quellen und Übergabe des Unterlaufs: in
   20.000 Jahren (Seed 1337) 729 → 373 Läufe, ≥ `renderMinCells` 160 → 86,
   1595 Anzapfungen, 845 Neu-Quellen. Jede Verlagerung einer kleinen Quelle im
   Gebirge kappte einen ganzen Unterlauf. Die Hack-Abschnitte je Schritt
   ersetzen alle Sonderregeln durch eine: 570 ± 30 Läufe, stabil.
2. **Ohne Erben verlieren die Mäander ihre Sinuosität — unabhängig von der
   Avulsion.** Auf der alten Kalibrierung (Rate 0,02, Kern 1,5): 140 bis 155
   von 240 Punkten, Sinuosität 1,32–1,46, egal ob die Avulsion nach 2, 4 oder
   8 Breiten oder ohne Überhöhungs-Kriterium greift (Tabelle unten). Das
   bestätigt § Ursache in der Sim: Versuche — die gewundenen, frei wandernden
   Läufe der alten Kalibrierung trugen ihren Abfluss geerbt. Ein
   Schwellen-Schnitt (Sohle bis 3 Tiefen auf den tiefsten Bezug stromauf,
   der Kandidat aus § Ursache in der Sim) half dagegen nicht (135 von 240).
3. **Die Avulsion hing an der Schrittweite**, solange sie bei der ersten
   Prüfung sprang: Seed 1337, 8000 Jahre, dt 100 gegen 1000: 204 gegen 71
   Avulsionen. Das Abflussfeld flackert von Schritt zu Schritt; je öfter
   geprüft wird, desto öfter trifft die Prüfung eine Abweichung. Als Rate
   (τ = 1000 Jahre): 53 gegen 41.
4. **Neu kalibriert:** gekoppelt muss ein Bogen schneller wachsen, als das
   D8-Netz ihn abkürzt (Rate 0,02 → 0,03, Kern 1,5 → 1,0 Breiten, Spielraum
   1,5 → 4 Zellen). Reihe in `Config.swift` bei `meanderBeltKernelWidths`,
   `meanderBeltRate`, `meanderBeltCouplingSlackCells`.
5. **Schutthügel am Ende gesperrter Gürtelbetten.** Die Tropfen tragen über
   gesperrte Zellen (`bedLocked`, vorher `underIce`) ihre volle Fracht und
   laden sie an der ersten freien Zelle ab. Seit jeder D8-Abschnitt eine Linie
   hat, liegen Profil-Stempel fester Läufe auf viel mehr Wegen; am Ende eines
   solchen Stücks wuchs ein Hügel von 0,40 Höhe in EINEM 500-Jahr-Schritt
   (n = 160, Seed 1337, Zelle (5, 101): 0,318 → 0,722, über dem höchsten
   Gipfel — `TerrainAging` „Berge wachsen nicht" kippte; ohne Tropfen kein
   Hügel). Gesperrt ist mit Kopplung nur noch das Bett WANDERNDER Läufe: das
   Profil, das die Sperre schützt (Kolk, Gleithang), baut nur der wandernde
   Gürtel.
6. **Altarme.** Ohne Mindestlänge wurde jedes verlassene Stück ab 4 Knoten
   Altarm: Seed 1337, Jahr 20.000, 420 Altarme (Median 19 Knoten; vorher 63,
   Median 28). Ab 5 Kanalbreiten: 284 (Median 27). Der schnellere Gürtel
   schnürt trotzdem mehr und kleinere Bögen ab (Hals-Cutoffs bis Jahr 100.000
   auf 1337 / 42 / 20: 511 / 233 / 246, vorher 174 / 64 / 55), sichtbare junge
   Altarme im Tiefland im Mittel über 24 Seeds 14,6 / 10,6 statt 4,4 / 4,8.
7. **Laufzeit.** Die wandernden Läufe sind jetzt die ganzen Flüsse von der
   Quelle bis zur Mündung (vorher kurze, über das Erben mobile Zubringer):
   belt.stamp 3,8 → 8,0 ms, belt.migrate 3,6 → 6,0 ms je Schritt, dazu die
   Kopplung 3,9 ms, zusammen +22,7 % (66,0 gegen 53,8 ms). Seitdem stempelt
   der Teilschritt nur die flachen Knoten, die steilen Strecken wandernder
   Läufe bekommen wie die festen einen Linien-Carve je Schritt (belt.stamp
   7,2, belt.fixedStamp 1,3 → 1,5 ms); Quellsuche und Knoten-Zuordnung der
   Kopplung laufen parallel (1,4 / 1,1 → 0,9 / 0,3 ms), `attachTributaries`
   prüft nur gegen wandernde Vorfluter (2,9 → 1,2 ms; feste Läufe enden
   ohnehin am D8-Zusammenfluss). Ergebnis: 53,4 → 60,7 ms je Schritt (+13,7 %).

Sweeps (24 Seeds, Zeitmittel wie § Zeitmittel-Abnahme, Summe erfüllter
Punkte 9–13 von 240; „Stand" = Kopplung und Befunde des Sim-Reviews zu `0fec08b`):

| Variante | Summe | Matrix-Seeds | Sinuosität (Mittel 1. / 2. Fenster) |
| --- | --- | --- | --- |
| `0fec08b` | 188 | 29 | 1,84 / 1,88 |
| nur Review-Befunde, ohne Kopplung | 186 | 25 | 1,87 / 1,92 |
| Kopplung, alte Kalibrierung, Avulsion 2 Breiten + 2 Tiefen, sofort | 147 | – | 1,38 / 1,34 |
| … ohne Überhöhung; 4 / 8 Breiten | 146; 155 / 148 | 17; 24 / 17 | 1,40–1,46 |
| … als Rate (τ 1000) | 140 | 21 | 1,42 / 1,32 |
| … dazu Schwellen-Schnitt 3 Tiefen | 135 | 17 | 1,43 / 1,33 |
| Spielraum 4, Rate 0,03, Kern 1,2 / 1,0 | 177 / 201 | 24 / 29 | 1,53 / 1,47; 1,53 / 1,52 |
| Spielraum 4, Rate 0,04, Kern 1,0 / 0,9 / 1,2 | 221 / 216 / 197 | 30 / 29 / 26 | 1,64 / 1,57 (Kern 1,0) |
| Spielraum 3 / 6, Rate 0,03, Kern 1,0 | 207 / 203 | 28 / 27 | – |
| Rate 0,05, Kern 1,0 / 1,2 | 214 / 203 | 28 / 28 | – |
| + Altarm ab 5 Breiten, Rate 0,04 | 219 | 30 | 1,64 / 1,59 |
| + Tropfen-Sperre nur im wandernden Bett, Rate 0,03 / 0,035 / 0,04 | 210 / 213 / 207 | 30 / 29 / 29 | 1,58 / 1,53 (0,03) |
| **+ Laufzeit (Stand, Rate 0,03)** | **201** | **29** | **1,62 / 1,54** |

Die Zeilen ab „Spielraum 4" bilden ein Plateau von 200 bis 220; Rate 0,03
statt 0,035/0,04, weil jede Erhöhung vor allem Hals-Cutoffs bringt
(sichtbare Altarme 13,7 / 15,8 / 18,0).

Das Ergebnis hing an der Schrittweite, mit Kopplung (167 von 240 bei dt 100,
behoben in § Gürtel im Zeitraffer) wie ohne: mit der alten Kalibrierung 173 von
240 bei dt 100, Sinuosität 1,71 / 2,21 statt 1,87 / 1,92 bei dt 1000.

### Kennzahlen vorher / nachher

**a. Kopplung** (`testBeltCouplingDistanceDiagnostic`, Anteil wandernder
Knoten höchstens 1,5 / 6 Zellen bzw. über 20 Zellen von einem D8-Gerinne mit
mindestens halbem Abfluss; Knotenzahl in Klammern). Die Diagnose taktet in
1000-Jahr-Schritten; dort wandert die Linie im Schritt gegen das
Abflussfeld vom Schrittanfang, das misst vor allem die Wanderung eines
Schritts. Deshalb zusätzlich dt 100 (Zeitraffer-nah), „alte Mechanik" =
derselbe Stand ohne Kopplung mit der alten Kalibrierung:

| Seed | Jahr | vorher (dt 1000) | nachher (dt 1000) | alte Mechanik (dt 100) | nachher (dt 100) |
| ---: | ---: | --- | --- | --- | --- |
| 1337 | 20.000 | 35 / 58 / 17 % (1881) | 36 / 64 / 4 % (2284) | 60 / 72 / 17 % | 85 / 95 / 0 % |
| 1337 | 100.000 | 30 / 52 / 15 % (1639) | 30 / 63 / 6 % (2308) | – | – |
| 42 | 20.000 | 48 / 77 / 6 % (662) | 35 / 75 / 0 % (979) | 60 / 74 / 16 % | 92 / 100 / 0 % |
| 42 | 100.000 | 55 / 70 / 14 % (664) | 28 / 64 / 6 % (957) | – | – |
| 20 | 20.000 | 44 / 67 / 3 % (1000) | 37 / 70 / 7 % (1229) | 81 / 90 / 0 % | 89 / 100 / 0 % |
| 20 | 100.000 | 47 / 71 / 5 % (720) | 36 / 73 / 5 % (1103) | – | – |

**b. Rohe Bänder bergauf** (`testRibbonUphillDiagnostic`, `fadesUphill =
false`, beides zuletzt in `9b200936`; Anstiege über 30 m, je 1000 sichtbare Stützpunkte, größter Anstieg;
dazu der Anteil, den `fadeUphill` ausblendet):

| Seed, Jahr | vorher | nachher | ausgeblendet vorher → nachher |
| --- | --- | --- | --- |
| 1337, 20.000 | 27 (4,1), 227 m | 22 (2,3), 217 m | 19,5 → 7,3 % |
| 1337, 230.000 | 14 (5,0), 114 m | 3 (0,3), 52 m | 33,0 → 4,3 % |
| 42, 20.000 | 8 (3,9), 102 m | 3 (0,8), 52 m | 18,5 → 4,5 % |
| 42, 230.000 | 6 (3,6), 76 m | 3 (0,9), 97 m | 12,9 → 3,9 % |

**c. Hauptlauf-Lücke** (`testMainStemBandDiagnostic`, 100-Jahr-Schritte,
Seeds 1337 / 42 / 20): Jahr 2.300 5,6 / 9,8 / 29,2 % → 0,0 / 2,7 / 15,5 %;
Jahr 20.000 18,4 / 0 / 12,2 % → 4,5 / 9,9 / 18,4 %. Einzelzeitpunkte, stark
streuend (derselbe Code vor dem Laufzeit-Schritt: 0,0 / 9,2 / 4,2 und
5,1 / 0 / 0 %).

### Render-Pflaster (`fadeUphill`, Raster-Bank-Schranke)

- `fadeUphill` bleibt: rohe Bänder steigen weiter stellenweise über 30 m an
  (Tabelle b), aber die Blende nimmt nur noch 4–7 % der sichtbaren
  Stützpunkte statt 13–33 %.
- Die Raster-Bank-Schranke (`rasterBarBandReachCells`) bleibt. Sichtbarer
  Raster-Fluss auf Bänken ohne Band (ganze Karte, Jahr 2.305, Zeitraffer-Takt
  15 Jahre, Seeds 1337 / 42 / 20): vorher ohne Schranke 1.769 / 568 / 858,
  mit 713 / 232 / 383 Zellen; mit Kopplung ohne Schranke 445 / 223 / 181,
  mit 203 / 115 / 137 (gemessen auf dem Stand vor dem Laufzeit-Schritt). Die
  Abkürzungen über den Gleithang sind um 60–80 % seltener, aber nicht weg.

### Offen

Deutlich mehr und kleinere Altarme als vor #187; ob das im Bild als
Ried-Teppich wirkt, ist eine Bildfrage. Der Zeitraffer-Takt steht im
nächsten Abschnitt.

## Gürtel im Zeitraffer (dt 15/100/1000)

Ausgang für diese Messung: `a82c5a1`, Integrationszweig #174. Apple M4 Max,
64 GB RAM, macOS, Apple Swift 6.4, Swift-5-Sprachmodus; Release. Die älteren
Tabellen oben sind keine Sollwerte für eine einzelne Realisierung. Hier wird
die Baseline auf demselben Rechner und mit demselben Werkzeug wie die Varianten
neu gemessen. Die spätere Integration `e6d15ea` ergänzt ausschließlich Render-
und Dokumentationsänderungen; die Sim-Baseline bleibt dieselbe.

Die 24 Seeds bleiben 1337, 42, 20, 7, 99, 123, 5, 11, 3, 64, 777, 2024, 1,
2, 4, 6, 8–10 und 12–16. dt 100 und 1000 laufen bis Jahr 100.000; dt 15 auf
den Matrix-Seeds bis 20.000. Zeitmittel und Grenzen sind dieselben wie oben.
`MeanderTimeMean.advance` kürzt den Schritt jetzt an den 2000-Jahr-Stützstellen:
15 teilt 2000 nicht, vorher fehlten dort Proben. `RS_YEARS=20000` kürzt den
Zeitmittel-Diagnostic auf das erste Fenster. `BSTAT` druckt zusätzlich ungerundete
Kennzahlen und eine Bitmaske der erfüllten Punkte, damit etwa 1,495 nicht durch
seine Anzeige als 1,50 einen Punkt gewinnt.

```sh
RS_MEASURE=1 RS_SEED=1337 RS_DT=100 RS_YEARS=100000 swift test -c release \
    --package-path SimCore \
    --filter testZielbildMeanderTimeMeanDiagnostic
RS_MEASURE=1 RS_SEED=1337 RS_DT=15 RS_YEARS=20000 swift test -c release \
    --package-path SimCore \
    --filter testZielbildMeanderTimeMeanDiagnostic
```

**Stand: deutliche Verbesserung, noch keine vollständige dt-Abnahme.**
Der Schrittzähler in der Kopplung ist beseitigt, die dt-1000-Abnahme verbessert
sich von 201 auf 209/240. dt 100 erreicht 223/240 statt 165/240, dt 15 auf den
drei Matrix-Seeds 15/15 statt 10/15 im ersten Fenster. Trotzdem bleiben
statistisch erkennbare Unterschiede: vor allem die späte Sinuosität und
Gürtel/Amplitude sind noch nicht gleichwertig. Dieser Stand ist deshalb kein
Beleg, dass Zeitraffer und Sprung dieselbe Landschaft liefern.

### Nach der Korrektur

Erfüllte Punkte je Fenster, Mittel in Klammern; gleiche Seeds und Stützstellen
wie in der Baseline. Einzelwerte und erfüllte Punkte, auch die der Baseline
(`vorher`), stehen in [`data/belt-dt-174.csv`](data/belt-dt-174.csv).
`Anzeige` bezeichnet dort die
Genauigkeit älterer Tabellen, `BSTAT` die zusätzlich ausgegebenen neun
Nachkommastellen. Die beiden grenznahen Baseline-Fälle (Sinuosität der Seeds
11 und 777: 1,49547 und 1,49739) wurden erneut mit `BSTAT` gemessen; die
Punktzahl verwendet ihre ungerundeten Werte.

| dt | Fenster | 9 Sinuosität | 10 λ/Breite | 11 Gürtel/Amplitude | 12 Asymmetrie | 13 sichtbare Altarme |
| ---: | --- | --- | --- | --- | --- | --- |
| 15 | 10k–20k | 3 (1,70) | 3 (11,53) | 3 (10,03) | 3 (6,22) | 3 (21,17) |
| 100 | 10k–20k | 22 (1,65) | 17 (10,95) | 23 (9,11) | 24 (6,81) | 22 (14,74) |
| 100 | 50k–100k | 24 (1,67) | 20 (11,59) | 24 (14,97) | 24 (8,84) | 23 (15,38) |
| 1000 | 10k–20k | 19 (1,59) | 15 (11,02) | 23 (7,43) | 24 (6,13) | 21 (18,22) |
| 1000 | 50k–100k | 16 (1,53) | 20 (11,88) | 24 (13,62) | 24 (8,74) | 23 (14,87) |

| dt | Vorher | Nachher | Stichprobe |
| ---: | ---: | ---: | --- |
| 15 | 10/15 | 15/15 | Matrix, erstes Fenster |
| 100 | 165/240 | 223/240 | 24 Seeds, beide Fenster |
| 1000 | 201/240 | 209/240 | 24 Seeds, beide Fenster |

Die Matrix über beide Fenster steigt bei dt 100 von 21 auf 28/30, bei dt 1000
von 26 auf 28/30. Die historischen 29/30 aus der älteren Messreihe sind damit
nicht wieder erreicht; auch dieser Unterschied bleibt sichtbar im Protokoll.
Der Auen-Wächter blieb bei seiner Schranke 0,00156 (heute 0,0017, s. Nachtrag
2026-11-07): Matrix-Werte dt 1000
auf Mac 0,001460/0,001551/0,001452, auf Linux
0,001475/0,001525/0,001459.

Für die 24 gepaarten Seeds beträgt die Differenz dt 100 minus dt 1000 im
späten Fenster bei der Sinuosität +0,13190 (95-%-t-Intervall des Mittelwerts
[+0,09593; +0,16786]), bei Gürtel/Amplitude +1,35066
([+0,64739; +2,05394]). Im frühen Fenster liegt Gürtel/Amplitude bei +1,67238
([+1,11972; +2,22504]). Das sind verbleibende gerichtete Abweichungen,
keine bloße Einzel-Seed-Streuung. Die Überschneidung der Abnahmepunkte allein
beweist daher keine dt-Gleichheit.

### Ursache und getrennte Proben

Die Kopplung ist eine diskrete Projektion der alten Linie auf das D8-Netz.
Ihre Zahl war an Aufrufe gebunden, ihre Wirkung nicht an Jahre. Auf einem
UNVERÄNDERTEN D8-Netz erzeugen wiederholte Prüfungen dagegen kaum Formverlust
(Kunstwelt, Sinuosität 1,301 bei dt 15/100 gegen 1,295 bei dt 1000). Auf der
Produktionswelt ersetzt dt 100 bis Jahr 20.000 53.590 wandernde Knoten, dt 1000
16.106. Die zusätzliche Prüfung des wechselnden Netzes ist die wesentliche
Quelle der Begradigung. Die Avulsion selbst verwendete schon eine
Exponentialrate; sie liest jetzt deren einzige Quelle `Terrain.relaxFraction`.

Ein 1000-Jahr-Takt mit gespeichertem Rest beseitigt die zusätzlichen
Prüfgelegenheiten. Die Phase gehört zum Verfahren: geprüft wird am
SCHRITTANFANG, erstmals bei Jahr 0. Eine Prüfung am Schrittende würde dt 100
um 900 Jahre gegenüber dem bisherigen 1000-Jahr-Schritt verschieben. Übertrag
verhindert, dass etwa 15-Jahr-Aufrufe daraus einen 1005-Jahr-Takt machen.
Pinsel-Eingriffe, die eine Linie verwerfen, erzwingen die Prüfung im selben
Schritt. Ein großer Aufruf behält seine gesamte Avulsions-Exposition.
`beltCouplingCarry` reist im Inventar und Speicherformat Version 10 mit;
Fingerabdruck, Neu-Generierung und Weiterlauf nach dem Laden sind bewacht.

Die Kopplung allein stellt die Formen wieder her (dt 100: 219/240), lässt
aber eine Profil-Drift. `testBeltProfilePassesDiagnostic` maß deshalb dieselben
sechs Stützstellen von 10k–20k je Pass, Seed 1337, mit festem Tiefland-Ausschnitt:

| Ende des Passes | Asymmetrie dt 100 | dt 1000 |
| --- | ---: | ---: |
| Gürtel-Stempel | 6,25 | 5,20 |
| Auslass-Inzision | 6,01 | 4,29 |
| Braid-Pass | 5,75 | 4,17 |
| Tropfen | 5,70 | 4,10 |
| Hangdiffusion | 5,49 | 3,02 |
| Schrittende | 5,18 | 2,83 |

Das ist Operator-Splitting, keine zusätzliche Avulsionsrate. Der D8-basierte
Diffusionsschutz erreicht die wandernde Sohle neben der D8-Zellspur nicht.
Die Küsten-Pässe und der Gletscher wurden für diese Arbeit nicht umgebaut.

### Verworfene Varianten

| Variante | Messbefund |
| --- | --- |
| Kopplungstakt am Schrittende | Matrix-Mittel bei dt 100 im ersten Fenster nur 1,32 Sinuosität; falsche Phase gegenüber dem Sprung |
| Größere Suchreichweite mit Knoten-Alter, auch mit Abschnitts-Hysterese | dt 100 auf den Matrix-Seeds etwa 1,36 statt 1,32; Knoten wurden weiter oft durch die Topologie-Auswahl verworfen |
| Ganze alte Linie bis zur Reife der verlorenen Knoten behalten | dt 100 etwa 1,50, dt 15 etwa 1,39; die Abschnittsauswahl und der Übergang ganzer Läufe blieben problematisch |
| Migrations-Teilschritte höchstens 15 Jahre | Matrix-Mittel dt 1000 im ersten Fenster 1,47 statt 1,49, Asymmetrie 3,17 statt 2,72; schließt die Lücke nicht |
| Zubringer nur im Kopplungstakt kürzen, Enden weiterführen | dt 100 im zweiten Fenster 1,70 statt 1,71; Profil-Drift bleibt (Asymmetrie 8,55 statt 6,94) |
| Tropfen aus | Sinuosität dt 100/1000 auf Seed 1337/42 im ersten Fenster 1,83/1,58, Asymmetrie 5,36/2,76; beseitigt den Unterschied nicht |
| Seemaske vor dem Stempel einfrieren, ohne Tiefenbegrenzung | dt 1000 217/240, dt 100 221/240; erzeugt jedoch neue tiefe Seen (Mac: 23 Zellen auf Seed 1337), daher verworfen |

Die Seemasken-Proben trennen zwei Regeln: Am Schrittanfang trockene Zellen
erscheinen durch den eigenen Abtrag gegen das alte `hf` als Seen. Im
Diagnostic sind es bei dt 1000 3,1 % der Kanalzellen-Prüfungen, bei dt 100
0,6 %. Eine feste Seemaske ohne Tiefenbegrenzung erzeugt neue tiefe Seen.
Die Begrenzung gegen `hf − 0,02` hält den Tiefgruben-Wächter grün, verändert
aber auch den Linien-Abtrag steiler Strecken und damit die ganze Entwässerung.

Auch diese Variante wird verworfen: zusammen mit Diffusionsschutz über den
Gürtel liegt die Auen-Zerklüftung bei 0,00159–0,00172 (Schranke 0,00156).
Schutz nur im Bett statt auf den Gleithängen genügt nicht (0,00158–0,00167).
Die Abnahme-Schranke bleibt unverändert. Seemaske, Erosionsbegrenzung und
zusätzlicher Diffusionsschutz gehören deshalb nicht zur Korrektur.

### Profil-Reihenfolge und Kalibrierung

Die Profil-Relaxation der wandernden Abschnitte wird hälftig aufgeteilt:
eine Hälfte mit den Migrations-Teilschritten, die andere nach Inzision,
Tropfen, Hangdiffusion und Wellen. Die Migrationszeit bleibt vollständig.
Bei festem Ziel gilt für die beiden exponentiellen Hälften dieselbe
Gesamtwirkung wie für den ganzen Schritt. Das schließt den Profilverlust
durch die Pass-Reihenfolge deutlich, die nichtlineare Rückkopplung auf
Geometrie und Entwässerung bleibt jedoch messbar.

Die Kernlänge beträgt 0,85 statt 1,0 Kanalbreiten, die Migrationsrate bleibt
0,03. Kern 0,9 mit geteilter Profil-Relaxation erreichte 225/240 bei dt 100
und 206/240 bei dt 1000; Linux verfehlte dabei den unveränderten Auen-Wächter
mit 0,001579. Nachbarwerte von Rate und Kern brachten keinen konsistenten
Gewinn auf beiden Plattformen. Die Logbuch-Kommentare der Config halten
diese Versuche fest. Die Produktions-Auen-Schranke wurde nicht gepinnt.

Ein instrumentierter Lauf misst zusätzlich verlorene explizite Bewegung am
CFL-Deckel: bei dt 15/100/1000 sind es 0,0010/0,0876/1,1263 % der angeforderten
Weglänge (Kern 0,9, Rate 0,03). Das ist ein weiterer diskreter Effekt;
der Versuch mit höchstens 15-jährigen Teilschritten schloss die Form-Lücke
allerdings nicht. Die Instrumentierung (`RS_BELT_CLAMP_DIAGNOSTIC`,
`testMigrationClippingDiagnostic`) steht zuletzt in `9b200936`.

Auch eine durchgehende Rinne wurde gemessen. Eine schmale Talweg-Verbindung
steigerte die Sinuosität, verfehlte aber die Auen-Schranke (Seed 20:
0,001646). Dichte Querprofile mit einmaligem Zugriff je Rasterzelle bestanden
die Form-Wächter, erzeugten zunächst eine neue tiefe Seezelle. Die Auswahl
des nächsten Profils je Zelle beseitigte auch diesen Fehler und erreichte
auf der Matrix dt 1000 30/30 sowie dt 100 29/30. Sie wurde trotzdem verworfen:
der Sim-Schritt kostete rund 47 ms mehr, weit über dem Budget von 0,5 ms.
Außerdem blieb die Sinuositäts-Differenz der Matrix bei etwa 0,15.
Der Versuch und sein Rückbau sind in getrennten Commits nachvollziehbar.

Ein letzter Versuch begrenzt die feste Seemaske und `hf − 0,02` ausdrücklich
auf mobile Knoten; steile Linien behalten den alten Abtrag. Die Auen-Matrix
bleibt damit auf Mac grün (0,001440/0,001536/0,001459), ihre dt-1000-Sinuosität
ändert sich jedoch nur von 1,52859 auf 1,52975. Das erklärt und schließt die
verbleibende Sinuositäts-Lücke nicht. Auch diese Variante gehört nicht zum
übernommenen Stand.

### Mündungen mit der neuen Realisierung

Der Mündungs-Wächter `testRiverBandsReachTheSeaAtFullWidthAndOpacity` läuft
auf der ausgelieferten Konfiguration und kippte mit der neuen Gürtel-
Realisierung (Seed 1337, Einlauf + 1000 Jahre): Mac 4 von 12 Mündungen nicht
voll an der Wasserlinie, Linux 3 von 14 und eine Spitze. Statt den Wächter auf
die alte Paarung zu pinnen, zwei Render-Korrekturen in `RiverRibbonRenderer`:

- **Deckkraft-Halt** (`WaterRender.mouthAlphaHoldCells`, 5 Zellen): die
  Deckkraft aus dem Abfluss-Vertrauen fiel kurz vor der Küste ab (0,59 statt
  0,79 und 0,74 statt 0,93 stromauf, schon vor der Wasser-Übergabe); auf den
  letzten Zellen vor dem Wasser fällt sie jetzt stromab nicht mehr.
- **Rechter Winkel an der Mündungs-Kette:** trifft ein Lauf parallel zur
  Küste ein und biegt die Kette rechtwinklig ins Meer, drückte der
  Krümmungs-Deckel die Halbbreite an der Wasserlinie auf 0,31 von 2,50.
  Geglättet wird jetzt weiter, solange der Deckel im Übergangsfenster die
  Halbbreite halbieren würde (höchstens
  `WaterRender.mouthJunctionMaxSmoothPasses` = 24, mindestens drei wie
  bisher). Feste Durchgangszahlen 6 / 10 brachten 0,44 / 0,60.

Der Wächter sucht die Wasserlinie wie der Renderer von der Quelle her: von
hinten fand er bei einer Linie, die ein Stück über den Schelf läuft, eine
einzelne Inselzelle. Ergebnis: Mac 1 von 12, Linux 0 von 14, keine Spitze.

## Felswände

17. Oktober 2026, Basis `aeed3b3`, M4 Max, offizielles Godot 4.7.2,
`balanced`, Jahr 20.000 mit dem Produktions-Einlauf und 1000-Jahr-Schritten.
Der Befund, feine senkrechte Linien auf glatten Steilflanken, hat zwei Anteile:
Die **feinen senkrechten Vorhanglinien erzeugte die Rausch-Klüftung im
Material**, sie ist mit #237 durch gescannte Materialien ersetzt. Die
breiten, glatten Steilflanken stehen im Sim-Höhenfeld.

### Anteil des Höhenfelds

Ausgewertet sind die unveränderten Sim-Höhen als Float32 mit Weltmaß 112,4789,
Gitter 720 und Überhöhung 24. Die zentrale Steigung misst über ±1 Zelle auf
Land oberhalb Meer + 0,012; die größte Kante ist dagegen die direkte Differenz
zweier Nachbarzellen. Zellabstand 15,64 m, eine Welteinheit entspricht hier
etwa 100 m.

| Seed | Steigung p99 | größte zentrale Steigung | Land > 80° | größte direkte Höhenkante |
| ---: | ---: | ---: | ---: | ---: |
| 1337 | 3,727 | 10,356 | 0,218 % | 1,741 Welteinheiten / 174 m |
| 42 | 3,272 | 7,462 | 0,062 % | 1,353 / 135 m |
| 20 | 3,811 | 10,091 | 0,182 % | 2,205 / 220 m |

Beispiel Seed 20, größte Kante nahe Welt-x/z 8,53/42,00, Höhenprofil in
z-Richtung in Welteinheiten:
`10,379; 10,191; 9,951; 9,638; 8,746; 6,542; 6,211; 6,058; 5,451; 5,117`.
Hier fällt die Höhe innerhalb einer Zelle um 2,205 Welteinheiten. Solche
Steilstufen sind echt. Sie erklären einen Teil des blockigen Umrisses,
aber nicht das feine, nach Abschalten der Klüftung verschwundene Muster.
Eine Änderung dieser Großform wäre eine gesonderte Sim-/Mesh-Aufgabe und
wurde hier nicht vorgenommen.

## Delta (Abnahmepunkt 26)

Punkt 26: „≥ 1 Delta mit ≥ 3 Distributären und Sandinseln (mind. 2 Seeds)",
im Bild ein natürliches, gelapptes Delta (Vorlage
`docs/references/zielbild/b-flusstal-delta-ui.jpg`). Vorher lagen die
Delta-Arm-Bänder an Meeresmündungen unter der opaken Meeresebene
(`docs/river-belt-render-measurements.md` §D), und die Sim baute keinen
Ablagerungskörper, auf dem Arme hätten liegen können. Jetzt baut sie ihn
(`Terrain.deltaDeposit`, Kalibrier-Logbuch `SimConfig.deltaTrapFraction`
ff.). Mit dem Delta kamen drei Befunde an Küste und Mündung dazu, die im
selben Bild stehen (§ Render).

```sh
RS_MEASURE=1 RS_CACHE=/tmp/delta-welten swift test -c release --package-path SimCore \
    --filter testDeltaBudgetDiagnostic
```

(`SimCoreTests/RiverDelta.swift`. Schalter: `RS_SEEDS`, `RS_YEARS_LIST`,
`RS_DT` (Schrittweite der Alterung, Standard 1000 wie `RS_STEP`), `RS_OUT`
(Draufsicht-PPM je Mündung), `RS_BUDGET=1` (Pass-Bilanz über 1000 Jahre),
`RS_DELTA=off` bzw. `trap=…,dist=…,rad=…,elong=…,gen=…,wmin=…,jit=…,min=…`
für Varianten. Der Cache-Ordner muss je Variante und Schrittweite ein
eigener sein.) Produktions-Config, Einlauf 3000 Jahre; die Welten sind
dieselben wie im Spiel mit `RS_SEED` und `RS_STEP` (seit caed8b5 liefert
`generate` auf benutztem Terrain die frische Welt). „Große Mündung" =
D8-Mündung ab 5000 Zellen Einzugsgebiet. Messrechner M4 Max, mit anderen
Agenten geteilt.

### Befund

Längsprofil durch die größte Mündung (Seed 1337, Jahr 2000, h − sea je
Zelle in Fließrichtung, Mündung bei 0; gemessen auf `0fec08b`):

```
−10 … −1: +0,0225 … +0,0031   0: +0,0004   +1 … +20: −0,0023 … −0,0761
```

Eine gleichmäßige Rampe von ~0,0025–0,003 je Zelle durch die Küstenlinie,
ohne Ablagerungskörper und ohne Ebene. Auf dem Integrationsstand
(`e2574d1`, `RS_DELTA=off`) an allen neun Welten (Seeds 1337/42/20, Jahre
2000/20.000/100.000): ein Distributär, keine Sandinsel.

Pass-Bilanz um die größte Mündung (Seed 1337, Jahr 20.000, 10 × 100 Jahre,
Σ Δh in Zellen·Höhe je 1000 Jahre, Integrationsstand):

| Pass | Einzugsgebiet (21.586 Zellen) | Meer in 25 Zellen um die Mündung |
| --- | ---: | ---: |
| `outletIncision` | −7,90 | −0,002 |
| `belt.stamp` / `belt.fixedStamp` | −7,55 / −7,35 | +0,07 / +0,04 |
| `Hydraulic.erode` | −0,20 | −0,10 |
| `braidPass` | −0,03 | −0,001 |
| `wavePass` | −0,01 | +0,18 (vom Land der Zone) |

Fluvial kommt im Meer vor der Mündung praktisch nichts an. Inselweit trägt
`outletIncision` 75,5 je 1000 Jahre ab; davon liegt danach nichts mehr
irgendwo.

### Ursache

1. **Die Fracht kommt nicht an.** Die fluviale Erosion der Produktion ist
   detachment-begrenzt: was `outletIncision` und `channelCarve` abtragen,
   ist danach weg (AGENTS.md: Masse-Erhaltung gilt nicht). Die Tropfen
   tragen nur ihre eigene, kleine Fracht und laden sie am Eintritt in Wasser
   über `poolDepth` (0,03) ab, gedämpft auf den großen Läufen; `braidPass`
   exportiert, was eine Meereszelle erreicht.
2. **Im Meer gibt es keine Strömung.** Meer ist Senke (`hf ≤ sea`), D8 und
   MFD enden an der Küste. Die Verzweigung um eine Mündungsbarre, die echte
   Distributäre erzeugt, kann die Sim nicht aus dem Abfluss ableiten — auch
   dann nicht, wenn Fracht ankommt (s. „Ebene" unter Verworfen).

### Lösung

**Fracht.** Was `outletIncision` und `channelCarve` in einem Schritt
abtragen, als Höhensumme davor minus danach (`deltaHeightSum`, 64 feste
Blöcke, bit-gleich), je Landzelle gemittelt; jede Mündung ab
`deltaMinCells` (4000) Zellen bekommt davon Einzugsgebiet × mittleren
Abtrag, `deltaTrapFraction` (1,0) bleibt liegen. Die erste Fassung summierte
den Abtrag je Zelle entlang D8 bis zur Mündung (ein See hielt seinen Anteil
fest). Das kostete gemessen 1,3–1,5 ms je Schritt, auch in der Braid-Schleife
mitgeführt (`braidPass` 2,2 → 3,6–4,1 ms, drei verstreute Zugriffe je
Landzelle), bei einem Ziel von 0,5 ms für das ganze Delta. Verloren gehen
damit Relief und Klima des einzelnen Einzugsgebiets und der Rückhalt in
Seen; die Summe über alle Mündungen bleibt unter dem Abtrag der Insel.
`deltaMinCells` 4000 statt 2000: kleinere Läufe setzten Barren-Sprenkel vor
die Küste, und der Pass kostete 0,60 statt 0,50 ms.

**Ablagerung: ein Baum aus Mündungsbarren.** Der Fluss behält an der
Mündung seinen Strahl, legt einige Rinnenbreiten voraus eine Barre ab und
teilt sich um sie (Wright 1977; Edmonds & Slingerland 2007, JGR 112). Die
Sim rechnet kein Wasser im Meer, deshalb steht das als Ablage-Regel:

- Rinnenbreite b aus dem Abfluss (`WaterRender.ribbonHalfWidthCells`, die
  Kurve von Band und Gürtel), Barre `deltaBarDistanceWidths` (2) · b voraus.
- Barre als Tropfen: Radius `deltaBarRadiusWidths` (0,9) · b quer und
  stromauf, stromab `deltaBarElongation` (2)-fach gestreckt, Umriss mit 2.
  und 3. Harmonischer gebrochen; Scheitel `deltaTopset` (0,0015) über dem
  Meer, Fuß beim doppelten Radius gleich tief darunter.
- Ist eine Barre voll, teilt sich der Rest nach Abflussanteil auf zwei
  Töchter: Anteil ½ ± `deltaJitter`/2, der stärkere Ast läuft gerader,
  Winkel um ±`deltaBifurcationAngle`/2 (≈ 34°, Coffey & Shaw 2017), Breite
  b·√Anteil — bis `deltaGenerations` (3) oder bis eine Tochter schmaler als
  `deltaMinHalfWidth` (1,2 Zellen) würde. Abstände, Winkel und Umriss
  schwanken um `deltaJitter` (0,3), Rauschen am 8×8-Block der Mündung.
- Vor jeder Barre die Uferwälle der Rinne, von der Wurzel seewärts.
- Richtung: Lauf (8 Zellen stromauf) und Küstennormale (Meeresschwerpunkt
  im Fenster ±8, eigenes Delta-Land zählt als Meer) zu gleichen Teilen. Die
  Mündung wandert je 1000 Jahre bei der Hälfte bis zwei Dritteln der großen
  Mündungen um 0–2 Zellen, beim Rest um 5–72 (Seed 1337, Jahr 11.000 bis
  20.000, je Schritt); allein nach dem D8-Lauf pflanzte jeder Schritt einen
  anders gedrehten Baum.
- Gefüllt wird bis zur Ziel-Oberfläche auch über eigener Schüttung, die
  schon Land ist, und abgeschnürte Rinnen und Lagunen im Bereich des Baums
  verlanden zuerst (bis 0,3 Scheitel). Rinnen, die zum Meer offen sind,
  bleiben frei: das sind die Distributäre.

dt: die Fracht ist ∝ dt, die Oberflächen sind feste Obergrenzen, die
Reihenfolge ist fest (Wurzel, Töchter Generation für Generation, je Barre
nach Abstand): viele kleine Schritte laufen gegen dieselbe Form wie ein
großer (Wächter `testSameLoadInFewerStepsBuildsTheSameDelta`, ±2 %).

### Kennzahl

`DeltaMetrics.shape`: Sandinsel = Land in 45 Zellen um die Mündung ohne
Landverbindung nach außen, ab 6 Zellen. Distributäre = 1 + größte Zahl von
Inseln, die ein Bogen um die Mündung (seewärts ±100°) quert. Sand = Anteil
der Inselzellen, die `TerrainColorRenderer` hell malt (A-Kanal ≥ 0,5).
Lagune = Zellen unter dem Meeresspiegel ohne Verbindung zum Meer in den
Zonen der großen Mündungen.

Gemessen auf dem Integrationsstand `3bc20cc` (der Stand danach, `3def64f`,
ist bit-gleich: Perf-Runde 5, Fingerprints mit Delta unverändert; die
Tabellen davor auf `6a0dfde` sahen ebenso aus, dort fehlte nur Seed 42 im
Jahr 2000 bei Schrittweite 100). Schrittweite 1000 Jahre (wie `RS_STEP`):

| Seed | Jahr | bestes Delta: Abfluss | Arme | Inseln / Zellen | Sand | Mündungen mit ≥ 3 Armen + Insel | Lagune |
| --- | --- | ---: | ---: | --- | ---: | --- | ---: |
| 1337 | 2000 | 10.309 | 4 | 2 / 122 | 99 % | 5 von 13 | 0 |
| 1337 | 20.000 | 22.123 | 3 | 2 / 71 | 100 % | 3 von 9 | 105 |
| 1337 | 100.000 | 5497 | 5 | 2 / 260 | 82 % | 7 von 13 | 2 |
| 42 | 2000 | 31.123 | 2 | 1 / 66 | 100 % | **0 von 6** | 0 |
| 42 | 20.000 | 10.725 | 3 | 1 / 90 | 91 % | 5 von 7 | 0 |
| 42 | 100.000 | 9915 | 3 | 2 / 48 | 100 % | 1 von 6 | 1 |
| 20 | 2000 | 11.465 | 3 | 1 / 60 | 100 % | 1 von 6 | 0 |
| 20 | 20.000 | 7192 | 3 | 2 / 106 | 92 % | 1 von 9 | 1 |
| 20 | 100.000 | 15.092 | 4 | 1 / 108 | 92 % | 4 von 10 | 2 |

Schrittweite 100 Jahre (dieselben Welten, chaotisch auseinandergelaufen):

| Seed | Jahr | bestes Delta: Abfluss | Arme | Inseln / Zellen | Sand | Mündungen mit ≥ 3 Armen + Insel | Lagune |
| --- | --- | ---: | ---: | --- | ---: | --- | ---: |
| 1337 | 2000 | 14.770 | 5 | 1 / 49 | 100 % | 4 von 10 | 0 |
| 1337 | 20.000 | 24.727 | 3 | 1 / 119 | 47 % | 1 von 12 | 1 |
| 1337 | 100.000 | 6582 | 3 | 2 / 83 | 98 % | 6 von 14 | 10 |
| 42 | 2000 | 12.076 | 3 | 1 / 129 | 78 % | 2 von 7 | 0 |
| 42 | 20.000 | 7652 | 3 | 1 / 121 | 88 % | 3 von 7 | 0 |
| 42 | 100.000 | 5614 | 3 | 1 / 63 | 100 % | 2 von 8 | 0 |
| 20 | 2000 | 11.792 | 3 | 1 / 128 | 78 % | 3 von 6 | 0 |
| 20 | 20.000 | 8469 | 4 | 1 / 27 | 100 % | 3 von 9 | 0 |
| 20 | 100.000 | 6295 | 4 | 2 / 90 | 100 % | 4 von 7 | 0 |

Ohne Pass (`RS_DELTA=off`, Schrittweite 1000) an allen neun Welten
1 Distributär, keine Insel, 0 Deltas, Lagune 0. Punkt 26 ist bei
Schrittweite 100 auf allen drei Seeds in allen drei Jahren erfüllt, bei
Schrittweite 1000 auf allen außer Seed 42 im Jahr 2000 (bestes: 2 Arme, eine
Insel von 66 Zellen) — also in jedem Jahr auf mindestens zwei Seeds. Die
Inseln sind größer als in der ersten Fassung (bestes Delta 27–260 statt
13–145 Zellen, meist 60–130), größere tragen Bewuchs mit Sandrand (Sand
47–100 % statt immer 100 %).

Lagunen entstehen innerhalb eines großen Schritts (Barren und Wälle
schnüren eine Rinne ab) und verlanden im nächsten: inselweit gezählt
(Seed 1337 ab Jahr 20.000, auf `6a0dfde`) je 1000 Jahre 58, 0, 62, 44, 1, 10,
13 Zellen, je 100 Jahre 58, 0, 0, 0, 1, 1, 2. Das Raster malt sie nicht mehr
als See, solange ihr Spiegel nahe am Meer liegt (§ Render, Lagunen).

### Wachstum über die Zeit

Bleiben die Lappen liegen, wenn die Mündung wandert? Gezählt: Zellen, die
nach dem Einlauf Meer waren und jetzt Land sind (neu), und umgekehrt
(verloren), Produktion, dt 1000, Stand `560d809`, 2026-10-18:

| Seed | Variante | 4.000 J. | 20.000 J. | 40.000 J. |
| ---: | --- | --- | --- | --- |
| 1337 | Produktion | +1464 / −560 | +7968 / −1437 | +16693 / −1886 |
| 1337 | ohne Wellen (`waveRelax` 0) | +2410 / −493 | +11453 / −1100 | +20321 / −1228 |
| 1337 | ohne Delta (`deltaTrapFraction` 0) | +410 / −497 | +652 / −1982 | +919 / −3328 |
| 42 | Produktion | +443 / −334 | +1783 / −1180 | +4913 / −1704 |
| 42 | ohne Delta | +122 / −320 | +263 / −1456 | +471 / −2310 |
| 20 | Produktion | +549 / −419 | +3800 / −1284 | +8555 / −1840 |
| 20 | ohne Delta | +138 / −422 | +341 / −1569 | +747 / −2260 |

Das Neuland wächst auf allen drei Seeds gleichmäßig weiter (Seed 1337 rund
410 Zellen je 1000 Jahre); ohne Delta verliert die Küste nur. Die Wellen
nehmen bis Jahr 40.000 rund 18 % davon wieder weg. Dass die AKTIVE Mündung
wandert und ihr Lappen jung ist, heißt also nicht, dass die Deltas klein
bleiben: verlassene Lappen bleiben als Delta-Ebene liegen, und die Deltas
werden mit dem Alter der Welt größer. Klein gegen Vorlage B sind sie in
Jahr 20.000, weil die Vorlage ein reifes Delta zeigt.

### Verworfen

Kennzahl je Variante: große Mündungen mit ≥ 3 Distributären und Sandinsel,
Seeds 1337 / 20 / 42, Jahre 2000 / 20.000 / 100.000. Die oberen Zeilen
stammen von der ersten Fassung (Stand `0fec08b` vor #187 bzw.
Integrationsstand `e2574d1`), die unteren aus dieser Runde (Integrationsstand
`6a0dfde`, nur Jahr 20.000, Seeds 1337 / 42 / 20).

| Variante | 1337 | 20 | 42 | Befund |
| --- | --- | --- | --- | --- |
| Ebene: Fracht vom Mündungspunkt aus nach Abstand bis `sea + 0,0015 − 0,0002·d` | — | — | — | Küstenebene bis 34 Zellen vorgebaut (Seed 1337, Jahr 100.000), ein einziger Lauf darüber, kein Arm |
| Barren-Baum ohne Uferwälle, trap 0,5, dist 3, rad 1 | — | — | — | Inseln als lose Untiefen vor der Küste, ohne Rinne zur Mündung |
| Barren-Baum mit Wällen, trap 0,5, dist 3, rad 1 | 1/0/4 | 0/0/2 | 0/0/1 | Barren in ~0,05 Tiefe, tauchen selten auf |
| dto., dist 2, rad 0,75 | 3/3/6 | 0/2/3 | 0/2/2 | Seed 20 und 42 bis Jahr 2000 ohne Delta |
| trap 1,0, dist 2, rad 0,75, Mündungen ab 320 Zellen | 5/3/3 | 3/4/3 | 1/4/3 | Barren-Sprenkel auch vor Bächen |
| dto. plus Erosionsbasis `sea − 0,002` an der Mündung | 9/2/5 | 1/0/3 | 2/1/0 | Seed 20 bei Jahr 20.000 ohne Delta; brach drei Wächter (Generierung) |
| erste Fassung: trap 1,0, dist 2, rad 0,75, Kreisbarren, 2 Generationen, Mündungen ab 2000 | 6/4/10 | 2/1/5 | 1/4/1 | Inseln 13–145 Zellen, alle Sand; +3,0 ms je Schritt, davon 1,7–1,9 in den Pässen |

| Variante (Jahr 20.000) | 1337 | 42 | 20 | Befund |
| --- | --- | --- | --- | --- |
| Hüllkurven-Fächer: Rinnen als Strecken, um jede ein Ablagerungsgürtel, Rinnen bis `sea − 0,002` aufgefüllt, Front davor | 0 von 13 | — | — | eine Ebene ohne Insel: Wellen und Diffusion schütten die seichten Rinnen zu, der Lauf verlängert sich darüber |
| dto. plus Rinnen-Spülung (Rinnen je Schritt aufs Bett ausgeräumt) | 1 von 11 | — | — | die Mündung wandert, jeder Schritt spült einen anderen Baum frei: ein Kamm gerader Rinnen durch alte Lappen |
| dto. kompakt (kurze Wurzel, schmale Gürtel), über eigene Inseln weiter | 10 von 15 | 0 von 7 | 2 von 7 | geradkantige Inseln in einer ausgespülten Lagune; im Bild kein Delta |
| Barren-Baum mit D8-Fracht, Tropfen 1,5, rad 0,75 | 4 von 11 | 3 von 7 | 2 von 7 | Inseln klein, fast nur Sand |
| dto., rad 0,9 | 4 von 10 | 2 von 7 | 2 von 6 | |
| dto., Tropfen 2 | 2 von 10 | 4 von 7 | 4 von 6 | |
| dto., rad 0,9 und Tropfen 2 | 3 von 11 | 4 von 8 | 3 von 8 | Inseln 95–162 Zellen mit Bewuchs: übernommen |
| Gezeitendurchbruch (Rinne durch niedrige Sandschwellen nach den Wellen) | Lagune 56 statt 6 | 0 / 0 | 0 / 0 | je eine Realisierung, kein Nutzen messbar; ersetzt durch Verlandung der abgeschnürten Lagunen im Baum |
| D8-Summe der Fracht in der Braid-Schleife | | | | `braidPass` +1,3–1,5 ms; ersetzt durch Einzugsgebiet × mittleren Abtrag |

„—" = vor der Kennzahl gemessen bzw. nicht gerechnet. Die Ebene und der
Hüllkurven-Fächer sind dieselbe Lehre: Fracht allein macht kein Delta, und
seichte Rinnen hält in dieser Sim nichts offen. Die Barren-Rinnen bleiben
offen, weil sie nie aufgefüllt werden (Schelftiefe), und Inseln entstehen
dort, wo die Barren aus dem Wasser ragen. Die Erosionsbasis am
Meeresspiegel statt am Meeresboden (`outletIncision`) war physikalisch
begründet, änderte aber schon die Generierung (Breach) und kippte
`testFlattenDropsOldMeanderState`, `testMaskIncludesVisibleRasterLakes` und
`testBuiltBandsAndRasterHandOverWithoutGapOrDoubleWater`, ohne die Deltas
zu verbessern — nicht übernommen.

### Render: Küste und Mündung

**Grauer Küstenstreifen.** Der Terrain-Shader malte jede Zelle bis
`sea + 0,012` nur in der Makrofarbe, ohne Material (die CPU-Seite war in
#174 C schon auf die Wasserlinie umgestellt). Auf flachen Küsten lag damit
ein grauer Streifen ohne Bewuchs und Sand, 10–40 Zellen breit, und die
Delta-Inseln (Scheitel 0,0015) hatten nie Bewuchs. Jetzt endet die Ausnahme
an der Wasserlinie (`hval <= sea_level`).

**Flüsse erreichen das Meer nicht** (Befund aus der Bildrunde auf
`6a0dfde`). Gemessen an Seed 1337, Jahr 20.000, je D8-Mündungskette und
Band-Stützpunkt:

- Kein Strandwall: die Höhe fällt an fünf von sechs großen Mündungen
  gleichmäßig bis ans Meer (z. B. 617/395: +0,0058, +0,0046, +0,0037,
  +0,0023, +0,0012, +0,0003, dann −0,0003); an einer lag eine Schwelle von
  +0,0009 vor einer Senke.
- Meereszellen haben keinen D8-Empfänger: die Mündungskette
  (`mouthPath`) endete an der ersten Meereszelle. See-Übergabe (2 Zellen),
  ihr Minimum-Filter und der Enden-Taper lagen damit auf dem Strand: die
  Deckkraft fiel auf den letzten 1,5 Zellen vor der Wasserlinie von 1 auf
  0,3–0,6.
- Die D8-Kette setzte am Ende der Gürtel-Linie unter 30–80° an; am Knick
  verengte der Krümmungs-Deckel das Band auf 0,2–1,9 statt 3,2 Halbbreiten
  (die dunkle Spitze), über `ribbonMaxHalfWidthSlope` zwei bis drei Zellen
  stromauf nachgezogen.
- Der Strandsaum lag über dem Gerinne: Sand-Byte 255 auf den letzten zwei
  bis vier Landzellen jeder großen Mündung.

Behoben: die Mündung läuft geradeaus entlang der Laufrichtung, bis zu
`mouthRayLandCells` (3) Zellen über Land, dann `mouthSeaCells` (5) Zellen
ins Meer (sonst die D8-Kette, ebenfalls bis 5 Zellen ins Meer, dreifach
geglättet); eine Gürtel-Linie, die selbst ins Meer läuft, endet an der
Wasserlinie. Die See-Übergabe blendet erst zwischen 2 und 4 Zellen unter
Wasser aus, der Taper liegt nur noch auf dem Stück im Meer; unter der
opaken Ozean-Ebene ist das Band dort unsichtbar. Der Knick wird über
`mouthJunctionSmoothSamples` (10) Stützpunkte geglättet. `mouthSearchCells`
16 statt 8: über eine junge Deltaebene läuft ein Fluss weiter als 8 Zellen
bis zum Meer, dort lief das Band sonst spitz aus und das D8-Raster malte
den Rest als breite dunkle Flecken. Jenseits der Wasserlinie liegt die
Mündung unter der Ozean-Ebene, sobald die gerenderte Oberfläche unter dem
Meer liegt (wie die Delta-Arme); mit dem Gelände-Maximum, das an
Uferlinien Querstreifen verhindert, stand sie sonst als dunkler Keil über
dem Meer (Seed 20, Mündung 358/641). `CoastMaterial.clearRiverBeds` nimmt
den Strand auf 8 Zellen stromauf in der Band-Halbbreite vom Gerinne.

Wächter `testRiverBandsReachTheSeaAtFullWidthAndOpacity` (Produktionswelt
Seed 1337, Jahr 1000; je Fluss-Band, das ins Meer läuft, Deckkraft und
Halbbreite an der letzten Landstelle gegen die zehn Stützpunkte davor):
auf `6a0dfde` ohne den Fix 15 von 15 Mündungen nicht voll an der
Wasserlinie (Deckkraft 0,07–0,59), 4 spitz (Halbbreite < ¼); mit dem Fix
2 von 15 (eine echte Biegung an der Wasserlinie, ein Band unter einem früher
gebauten), 0 spitz; auf `3bc20cc` 1 von 12, 0 spitz. Dazu
`testSeaMouthRunsStraightUnderTheSeaPlane` und
`testBeachIsClearedOverTheRiverBedAtTheMouth`.

**Sand-Rauten.** Der Strandsaum entstand per Breitensuche im
Chebyshev-Abstand: quadratische Ausläufer, die bilinear gefiltert als Rauten
und Treppen im Sand standen, obwohl das Gelände darunter glatt war. Jetzt
Vereinigung kreisförmiger Säume je Küstenpunkt (`beachReach`), und der
Sand-Kanal läuft durch einen 3×3-Binomialfilter nur über Land
(`TerrainColorRenderer.softenSand`): die Kante ist zwei Zellen weich, Strand
und junge Gleithang-Bank zeigen keine Zellraster-Kanten mehr. Delta-Inseln
und angeschlossene Deltaebenen (flach, dicke frische Schüttung) tragen einen
Sandrand von `deltaIslandBeachCells` (2,6) Zellen, dahinter Bewuchs; dicke
Sedimentkörper werden nie Felsküste.

**Felsküste auf flacher Terrasse** (Befund Seed 42, Südküste). Den
Steilküsten-Anteil eines Küstenpunkts bestimmte das Rückland-Relief im
Radius 8: eine flache Uferterrasse vor einem Berg wurde ganz Fels, als
dunkles Geröll auf ebenem Boden. Jetzt die Kliffhöhe im Radius 3
(`cliffRiseLo/Hi` 0,012…0,024, gemessen p75–p90 der Küstenpunkte), und Fels
aus diesem Anteil nur auf der Kliffwand selbst (eigene Makro-Steigung über
`cliffFaceSlopeLo/Hi` 0,0024…0,0036: der ganze Saum liegt bei p50
0,0011–0,0023, der Saum unter einem Kliff bei p50 0,0029–0,0033). Felszellen
(≥ 0,5) im Saum bis 3 Zellen, Jahr 20.000, Seeds 1337/42/20 (auf
`6a0dfde`, die Welten vorher und nachher verschieden): vorher 668/735/1729,
davon 369/235/445 auf Boden flacher als 0,003; nachher 210/480/1334, davon 0. Wächter
`testFlatTerraceBelowAMountainIsNoRockCoast` (vorher rot). Offen bleibt das
Felsband aus dem Materialmodell (#174 D, Weltsteigung ≥ 1,5 auf konvexen
Stufen): an der Südküste von Seed 42 steht die Küstenstufe so steil, das
Band ist heller als vorher, aber da.

**Brandung.** `oceanSurfDepth` 0,02 statt 0,045 (Wassersäule 0,0012 statt
0,0027): auf den seichten Delta-Flächen lag sonst über die ganze Fläche
Schaum in Rausch-Flecken. An offener Küste fällt der Grund ohnehin binnen
einer Zelle durch das Fenster.

**Lagunen.** Abgeschnürtes Wasser mit Boden unter dem Meer und Spiegel
höchstens `lagoonMaxRise` (0,003) darüber malt das Raster nicht als See
(`WaterFieldRenderer`): es liegt unter der Ozean-Ebene und ist Meerwasser im
Bild.

### Laufzeit

Kosten im Sim-Schritt: `deltaDeposit` und `deltaYield` zusammen rund 0,7 ms (Ziel war 0,5 ms),
dazu etwa 2 ms, weil die Welt mit Deltas mehr Mäander-Knoten und Altarme trägt (M4 Max).
Im ganzen Schritt gemessen: +2,95 ms auf `6a0dfde` (8 Runden), +3,9 ms auf `3bc20cc`
(16 Runden, stark verrauscht).

### Bekannte Grenzen

Inseln an einer Rinne haben dort gerade Kanten, weil die Rinnen gerade Strecken sind.
Im Meer vor alten Mündungen stehen einzelne Barren-Inseln ohne Lauf dahinter.

## Übergänge im Zeitraffer (Befund zu Punkt 50, 2026-10-18)

**Befund des Eigners:** bei 30 und 60 J./Sek. „gibt es keinen schönen
Übergang zwischen den Ticks: in einer Sekunde sieht der Fluss so aus und in
der anderen komplett anders".

**Messung.** Bildschirmvideo (`RS_RATE`, Kamera `valley`, Seed 1337 ab Jahr
20.000, maximiert, 30 fps), mittlere Bilddifferenz je Frame und Kymograph
(Bildzeilen quer über die Läufe, über die Zeit gestapelt): die normale
Mäanderwanderung gleitet stetig. Um Jahr 21.000 springt das GANZE Netz binnen
~0,2 s, an derselben Stelle bei 30 und 60 J./Sek. Die Spitzen alle 250 Frames
sind Schlüsselbilder des Videos. Headless bestätigt
(`TimelapseTransitionDiagnostic`, Produktions-Config, emulierter Zeitraffer
mit 0,25-s-Sim-Takt, 0,30-s-Overlays und 1-Hz-Bändern): es ist die Kopplung
Gürtel ↔ D8 (`meanderBeltCouplingYears` = 1000), die alle Läufe zugleich neu
setzt. Avulsionen, neue Läufe für Flüsse, die seit der letzten Kopplung über
`meanderBeltMinCells` gewachsen sind, und verlassene Strecken; dazu wird
übernommener Lauf sichtbar, weil Rang, Kohärenz und Verdeckung am ganzen,
neu zusammengesetzten Lauf hängen (1,65 % des Landes neu gedeckt aus
übernommenen Knoten, 0,04 % aus eingesetzten). Bett (τ = 10 J.), Rodung
(`veg = 0`) und Gerinne-Flag folgen sofort.

**Entscheidung: Render in Sim-Jahren, Physik unverändert.** Die Kopplung zu
entzerren (Phase je Einzugsgebiet) hätte die #187-Kalibrierung neu gefordert
und jeden Einzelsprung gelassen; eine Avulsion als Sim-Prozess bräche die
Abfluss-Monotonie (Gutachten GLM, verworfen). Stattdessen:

- **Einwachsen:** `RiverChannel.born` (Geburtsjahr je Knoten, nur Render,
  nicht im Spielstand und nicht im Fingerabdruck; leer = alle −∞) setzt die
  Kopplung an eingesetzten Knoten. Breite und Deckkraft wachsen über
  `WaterRender.ribbonGrowYears` = 180 Sim-Jahre (bei 60 J./Sek. 3 s, bei 10
  J./Sek. 18 s). Im Bau nach einer Kopplung wächst außerdem alles ein, was der
  vorige Bau nicht zeigte (`ribbonGrowVisibleCoverage`), über ein
  Zell-Gedächtnis durch die folgenden Bauten. Wo der vorige Bau schon ein
  ausgewachsenes Band hatte, wächst nichts ein (kein Engpass im fertigen
  Fluss). Ausgewachsen baut das Band bit-gleich zu einem ohne Geburtsjahr.
- **Versiegen:** der Band-Stand vor der Kopplung bleibt als eingefrorener
  Stand liegen, sichtbar nur, wo kein heutiges Band deckt, und blendet über
  `ribbonGhostYears` = 150 Sim-Jahre aus. Er deckelt das Raster und schützt
  vor Wald wie jedes Band.
- **Wald:** weicht dort, wo die Schutzmaske ihn nimmt, aber noch kein Wasser
  sichtbar ist (Band-Deckung < `CanopyRender.retreatInstantBandCoverage` =
  0,35, kein Rasterwasser), über `CanopyRender.retreatYears` = 60 Sim-Jahre
  statt sofort; über Wasser weiter sofort, ohne vergangene Sim-Zeit ebenso.
- Ein laufender Übergang baut die Bänder auch ohne Knoten-Bewegung neu
  (`RiverRibbonRenderer.inTransition`); Pinsel, Laden und Neugenerieren
  beenden ihn sofort.

**Ergebnis** (`TimelapseTransitionDiagnostic`, Seed 1337, Kopplung um Jahr
21.000, Faktor gegen den Median eines normalen Band-Baus bzw. Uploads;
„BandΣ" = Σ|Δ Deckung|, gewichtet):

| 60 J./Sek. | vorher | nachher |
| --- | ---: | ---: |
| Band neu (Zellen) | 5,3× | 1,2× |
| Band weg (Zellen) | 4,1× | 0,4× |
| BandΣ | — | 1,0× |
| Wald (Zellen > 0,25) | 11,2× (0,94 % Land) | 3,5× (0,19 % Land) |

| 30 J./Sek. | vorher | nachher |
| --- | ---: | ---: |
| Band neu / weg (Zellen) | 8,6× / 6,4× | 1,9× / 0,6× |
| Wald (Zellen > 0,25) | 0,74 % Land | 0,01 % Land |

Im Video bei 60 J./Sek. ist die Sprungspitze weg; bei 30 J./Sek. wachsen die
neuen Arme über ~4 s dünn ein, der Wald weicht schrittweise, alte Läufe
blenden aus. **Bleibt:** das Bett gräbt die Sim mit τ = 10 J. in ~0,3 s ein
(Höhe 3–5×, Farbe 2,5×): ein feines Linienmuster in der ersten
Drittelsekunde. Das ist Physik (Gürtel-Stempel) und bleibt, bis der Eigner es
anders urteilt.

## Durchgehende Flüsse (Befund des Eigners, 2026-10-18)

Zwei Screenshots des Eigners (Seed 1337, Jahr 2.588 und 3.960): „Der Fluss
fließt anscheinend durchgehend weiter, aber man sieht das Wasser nicht
durchgehend" und „die Flüsse kreuzen sich auf eine unnatürliche Weise".

### Was es war

Gürtel-Linie und D8-Netz koppeln nur im Takt `meanderBeltCouplingYears`
(1000 J.). Dazwischen verlässt der D8-Lauf ein Band (Avulsion, die der
Gürtel noch nicht nachgezogen hat; ein Bandende vor einer Strecke ohne
Stream-Map-Spur), und auf diesem Stück malte niemand Wasser:

- das Abfluss-Vertrauen des Rasters schweigt unter dem Dreifachen des
  Referenz-Abflusses (`ribbonTrustLoReferences`),
- die Kontinuitäts-Kette hat stromauf keine Quelle (unter dem Band ist das
  Raster auf den Saum gedeckelt),
- auf einer Gleithang-Bank nahm die Bank-Schranke
  (`rasterBarBandReachCells`) den Lauf als Abkürzung weg.

Gemessen (Wasserfeld mit abgeschalteten Schranken neu gerechnet, Seed 1337,
Jahr 2.600): von den Lücken-Zellen der großen Läufe (≥ 1000 Zellen
Einzugsgebiet) wären ohne Band-Nähe und Korridor 51 % sichtbar gewesen.

Die „Kreuzung" ist ein Zubringer, der als Keil VOR dem Hauptlauf endet: die
Kopplung lässt die Linie eines Laufs bis `meanderBeltCouplingSlackCells` (4)
plus halbe Gürtelbreite neben seiner D8-Zelle liegen, der Zubringer endet
aber an der D8-Zusammenfluss-Zelle. Er lief dort mit dem Land-Taper spitz
aus, quer zum Ufer des Hauptlaufs.

### Fix (Render, Physik bit-gleich)

- **Abzweig** (`WaterFieldRenderer`, `WaterRender.departure*`): verlässt ein
  D8-Lauf ab `renderMinCells` ein Band und kehrt binnen
  `departureMaxCells` (32) nicht zu DEMSELBEN Band zurück, malt das Raster
  ihn wie einen getrackten Lauf, auch auf einer Bank, bis er ein anderes
  Fluss-Band erreicht oder im offenen Wasser endet. Kehrt er zurück, bleibt
  er die Abkürzung über die Bank. Welches Band wo deckt, sagt
  `RibbonMesh.bandOwner`. Diagonale D8-Schritte bekommen eine Brückenzelle
  (die Kohärenz-Maske zählt 4er-Nachbarn); ein Abzweig bis ins Meer ist vom
  Kohärenz-Gate ausgenommen.
- **Mündung in den Hauptlauf** (`RiverRibbonRenderer.bandJoinPath`,
  `WaterRender.ribbonJoin*`): ein Lauf ohne offenes Wasser am Ende folgt
  seinem D8-Empfänger bis zu 8 Zellen, bis er im Band eines größeren Laufs
  liegt (Deckung ≥ 0,5), in voller Breite statt mit Land-Taper.

### Messung

`RS_MEASURE=1 … --filter testRiverContinuityDiagnostic` (Produktion,
`RS_STEP`-Weg in 1000er-Schritten). Lücke = Zelle eines großen D8-Laufs
(≥ 1000 Zellen) ohne Wasser in 2 Zellen, mit Wasser stromauf UND stromab;
Keil = Fluss-Band, das an Land spitz ausläuft, obwohl sein D8-Lauf binnen
8 Zellen in ein anderes Band mündet; quer = sichtbarer Raster-Lauf, der ein
Band betritt, es binnen 12 Zellen wieder verlässt und dahinter mindestens
4 Zellen weiterläuft. Vorher = `a665829` (main).

| Seed / Jahr | Lücken-Zellen | Strecken | längste | Raster-Zellen | Keile | quer |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1337 / 2.600 | 112 → 51 | 30 → 18 | 14 → 9 | 3.303 → 4.044 | 1 → 0 | 1 → 3 |
| 1337 / 4.000 | 71 → 40 | 26 → 22 | 11 → 6 | 3.039 → 3.766 | 4 → 1 | 1 → 2 |
| 42 / 2.600 | 71 → 56 | 16 → 14 | 19 → 19 | 2.535 → 2.920 | 2 → 1 | 3 → 3 |
| 42 / 4.000 | 32 → 25 | 12 → 7 | 14 → 14 | 1.183 → 1.681 | 0 → 0 | 0 → 3 |
| 20 / 2.600 | 32 → 28 | 11 → 8 | 10 → 10 | 1.323 → 1.590 | 3 → 1 | 2 → 2 |
| 20 / 4.000 | 18 → 9 | 8 → 6 | 5 → 4 | 1.161 → 1.575 | 2 → 2 | 1 → 1 |
| Summe | 336 → 209 (−38 %) | 103 → 75 | | | 12 → 5 | 8 → 14 |

Die Band-Zellen bleiben gleich (±0,2 %). „Quer" stieg: die Stellen (Seed
1337, Jahr 2.600) liegen 2–5 Zellen im Band, der Raster-Lauf streift die
Bandkante desselben Flusses und läuft daneben weiter. Im Bild (Draufsicht
`RS_TARGET` an den drei Stellen) ist keine Kreuzung zu sehen: zwei Stellen
sind vorher und nachher gleich, an der dritten, einer Mündung, malt das
Raster zusätzlich den D8-Lauf, der vom Band ins Meer abzweigt, als zweiten
Mündungsarm. Von den übrigen Lücken liegt ein Teil an
Steilstrecken (sichtbare Neigung 1,5–5,6: das Band blendet dort als Kaskade
aus, der Terrain-Shader nimmt Raster-Wasser von Wänden, `rasterWallSlope*`),
der Rest auf Läufen, die kein Band verlassen (hinter Seeausläufen und
Raster-Enden). Die übrigen Keile sind nicht einzeln untersucht.

### Verworfen: Band nur, wo das D8-Netz es trägt

Zuerst blendete das Band dort aus, wo die Kopplung den Knoten jetzt nicht
behielte (dieselbe Zuordnung wie `coupleBeltToDrainage`, ohne Zufall). Die
Lücken fielen weiter (Seed 1337: 36 / 27 statt 51 / 40), aber das Band
verlor bis zu 7 % seiner Zellen, und Raster-Läufe quer durch ein Band stiegen
von 4 auf 6 bzw. 1 auf 12: die D8-Treppe im Gürtelbett schneidet die Bögen
ihres eigenen Laufs, und mit dem Band verschwanden genau die Mäanderbögen,
die das Zielbild verlangt. Eine Variante über das größte Einzugsgebiet nahe
dem Band (Halbbreite + 4 Zellen, Anteil 0,3 am Knoten-Abfluss) nahm 10 % der
Band-Zellen. Die Ursache liegt im Kopplungstakt; ihn zu verkürzen ändert die
Physik und die dt-Matrix (§ Gürtel im Zeitraffer) und ist hier nicht Teil
des Fixes.

## Abnahme (2026-10-18)

Der Eigner hat den Stand `442eed1` abgenommen. Zwei Messwerte von damals:

- Der Sim-Schritt kostete 1,125-mal so viel wie vor #174 (Grenze 1,15, zehn Paare, M4 Max).
- Die Aue war mit Gürtel 3 bis 8 % rauer als ohne (Punkt 14, Tieflandzellen abseits von Gerinne und
  offenem Wasser). Das sind die Bänke und Scroll-Rippen, die Punkt 20 verlangt; der Eigner hat sie
  so angenommen. Die Kennzahl des Wächters (Tiefland mit Gerinne) stieg mit der Schwellen-Kappung
  meist um 1 bis 10 % (Nachtrag 2026-11-07).

Die Tabelle je Abnahmepunkt steht in `9b200936`.

## Mäanderform gegen Felddaten (#290)

Paket B wertet Mittelwerte gegen ein Bild-Zielbild. Hier stehen die
Verteilungen je Bogen und je Knoten gegen Feldstudien. Reine Messung,
`SimCore/Sources` unverändert.

```sh
# Tabellen unten: das 24-Seed-Ensemble (ohne RS_SEEDS nur die drei Matrix-Seeds)
RS_MEASURE=1 RS_SEEDS=1337,42,20,7,99,123,5,11,3,64,777,2024,1,2,4,6,8,9,10,12,13,14,15,16 \
    swift test -c release --package-path SimCore \
    --filter testMeanderFieldDistributionDiagnostic
# weitere Schalter: RS_YEARS, RS_MIG_DT (Standard 50, unter meanderBeltCouplingYears)
```

Definitionen in `MeanderFieldMetrics.swift` (Messcode, s. oben).
Produktions-Config mit Einlauf, 1000-Jahr-Schritte, Stützstellen alle
2000 Jahre in den Fenstern von Paket B. Die Tabellen unten sind das
Ensemble der 24 Seeds aus § Ensemble statt drei Seeds, je Fenster gepoolt
(M4 Max, 518 s).

### Feldwerte (Finotello et al. 2024, nachgelesen)

Finotello et al. 2024, Nat. Commun. 15:1968
([doi:10.1038/s41467-024-46292-x](https://doi.org/10.1038/s41467-024-46292-x),
Volltext PMC10912106): 54 Einzelbett-Mäanderflüsse, Migration an 32 davon.
Bewuchsklassen nach NDVI: kahl ≤ 0,2, halb 0,2–0,4, bewachsen > 0,4.

| Größe | bewachsen | halb | kahl | Stelle im Paper |
| --- | ---: | ---: | ---: | --- |
| Anteil Bögen mit χ > 2 | 26 % | – | 7 % | Results, zu Abb. 2 |
| Anteil Bögen mit C > 0,3 | 13 % | – | 5 % | Results, zu Abb. 2 |
| M_R = M/W je Jahr, Median ± SD | 0,010 ± 0,058 | 0,012 ± 0,051 | 0,019 ± 0,022 | Abb. 4a |
| m = M_R / Lauf-Mittel, C ≤ 0,3: α50 / β50 | 0,78 / 4,19 | 1,04 / 2,04 | 1,15 / 1,39 | Abb. 4c |
| dito α95 / β95 | 2,15 / 9,93 | 2,79 / 7,04 | 2,79 / 4,43 | Abb. 4c |
| C > 0,3 | Plateau („nearly horizontal") | | | Abb. 4c |

Die im Recherche-Bericht (#288) genannten Zahlen stimmen: Schwelle
C = 0,3 („taken here as C < 0.3 for convenience" aus 0,25–0,5) und 26 %
mit χ > 2. Feldmediane für χ, λ/W und C je Bogen stehen nur in den
Abbildungen, nicht im Text, und sind hier nicht übernommen. Für die
Wellenlänge gilt λ ≈ 10,9 · W^1,01, rund 10–14 W (Leopold & Wolman 1960,
GSA Bulletin 71; Sollwert nach der Korrektur von Issue #290 und
Recherche-Bericht, hier nicht im Original nachgelesen). Die früher genannte
Spanne 7–12 W (PP 282-B) war falsch zugeordnet.

Definitionen wie im Paper (Methods): Halbbogen zwischen zwei Wendepunkten
der geglätteten Krümmung, χ = ℓ/L (Bogenlänge / Luftlinie), C = C*·B
(Krümmung mal mittlere Breite des Bogens), M_R = M*/B*/Δt. Abweichungen:

- **Glättung:** Finotello Savitzky–Golay über 21 Punkte bei W/10 Abstand
  (±1 W), hier gleitendes Mittel über ±1 W (`ZielbildMetrics.smoothedCurvature`).
  Das Mittel kappt Spitzen stärker, C ist hier also eher zu klein gemessen.
- **Wendepunkte:** wie Paket B verschmelzen Halbwellen unter ½ W Höhe
  (`ZielbildMetrics.bends`). Finotellos Tiefpass löscht dieselben „spurious
  inflection points", aber nicht nach derselben Regel.
- **C je Bogen:** das Paper sagt nicht, ob der Anteil C > 0,3 am Bogen-Mittel
  oder am Scheitel gemessen ist. Beide stehen in der Tabelle, dazu der Anteil
  je Knoten.
- **Migration:** Finotello gleicht Linien per Dynamic Time Warping ab. Hier
  ist es der Abstand jedes Knotens zur Linie 50 Jahre später (derselbe Lauf,
  ohne Kopplung dazwischen), gemessen auf einer Kopie der Welt, damit die
  Haupt-Trajektorie die von Paket B bleibt. Knoten über 2 W Abstand
  (abgeschnürte Schlingen) fallen heraus, M ist wie C über ±1 W geglättet,
  und je Lauf wird M um den Versatz zur Krümmung stromab verschoben (Paper:
  Δ_CM). Der Versatz liegt im Median bei 1,4–1,6 Breiten. Läufe, in denen
  kein Versatz auf mindestens 10 Knotenpaare kommt, fallen ganz heraus,
  statt mit Versatz 0 gepaart zu werden (Review #300: 7 von 6384 Läufen). A und B werden über den Lauf-Index
  gepaart; das gilt nur ohne Kopplung dazwischen, `RS_MIG_DT` muss deshalb
  unter `meanderBeltCouplingYears` liegen (sonst überspringt der Messlauf).
  Stützstellen mit abweichender Laufzahl A ≠ B würden ganz verworfen und
  gezählt; im Ensemble: 0. Ebenso fallen Knoten bis 1 Breite an einer
  zwischen A und B abgeschnürten Schlinge heraus (Schlinge und Hals: ihr
  Abstand zur Abkürzung ist ein Sprung, keine Migration, und läge in den
  engen Bögen); im Ensemble 622 Knoten neben rund 578.000 verwerteten, die Tabellen
  verschieben sich dadurch höchstens in der zweiten Nachkommastelle von β.
  Das Intervall wirkt gerichtet: auf Seed 1337, 10.000–20.000, liegt der
  Median von M_R bei 20/50/200 Jahren bei 0,0007/0,0006/0,0005, von 20 auf
  200 Jahre rund 30 % weniger. So sieht ein Anteil aus, der nicht mit dt
  wächst (ungerichtetes Hin und Her, Neuabtasten der Linie). Er hebt die
  Rate bei kurzem Intervall an und trifft am stärksten die kleinen Raten bei
  kleinem C (Punkt 5 der Einordnung). Die Befunde 1–3 tragen das, sie
  liegen um einen Faktor 10 und mehr daneben.
- **Bewuchs:** `Terrain.riparianVeg` (Auwald-veg im Ufer-Streifen, 0…1) aus
  der Haupt-Welt, je Bogen gemittelt bzw. je Knoten. Die Grenzen 0,2 und
  0,4 sind von Finotellos NDVI-Klassen übernommen, die Skala ist eine andere.
  Finotello klassiert je Fluss, hier je Bogen.

### Form je Halbbogen (Median, in Klammern Q25–Q75)

| Fenster | Bewuchs | Halbbögen | χ | χ > 2 | λ/W voll | C Mittel | C Scheitel | C̄ > 0,3 | C Scheitel > 0,3 |
| --- | --- | ---: | --- | ---: | --- | --- | --- | ---: | ---: |
| 10.000–20.000 | alle | 1781 | 1,35 (1,13–1,84) | 20 % | 10,8 (9,1–13,3) | 0,25 (0,19–0,31) | 0,44 (0,34–0,59) | 27 % | 82 % |
| | kahl | 486 | 1,66 (1,27–2,16) | 32 % | 10,9 (9,2–13,5) | 0,27 | 0,47 | 35 % | 90 % |
| | halb | 766 | 1,39 (1,16–1,86) | 21 % | 10,9 (9,2–13,5) | 0,25 | 0,45 | 26 % | 85 % |
| | Auwald | 529 | 1,15 (1,07–1,41) | 9 % | 10,7 (8,8–12,9) | 0,21 | 0,39 | 21 % | 71 % |
| 50.000–100.000 | alle | 8565 | 1,34 (1,12–1,76) | 18 % | 11,1 (9,0–13,8) | 0,24 (0,18–0,30) | 0,41 (0,31–0,57) | 25 % | 78 % |
| | kahl | 2491 | 1,45 (1,19–1,92) | 23 % | 11,1 (9,0–13,8) | 0,26 | 0,44 | 30 % | 86 % |
| | halb | 3493 | 1,42 (1,17–1,86) | 21 % | 11,0 (9,0–13,8) | 0,24 | 0,42 | 25 % | 82 % |
| | Auwald | 2581 | 1,16 (1,07–1,45) | 9 % | 11,2 (9,0–13,9) | 0,20 | 0,36 | 18 % | 65 % |

Q10–Q90 von λ/W voll: 7,4–16,7 bzw. 7,3–17,2. Ein knappes Viertel der
Wellen liegt über 13,8 Breiten.

### Migration je Knoten

| Fenster | Bewuchs | Knoten | M_R je Jahr Median (Q25–Q75) | Q90 | C ≤ 0,3: α50 / β50 | α95 / β95 | C > 0,3: β50 / β95 |
| --- | --- | ---: | --- | ---: | --- | --- | --- |
| 10.000–20.000 | alle | 93.529 | 0,0007 (0,0003–0,0015) | 0,0025 | 0,23 / 2,82 | 1,40 / 4,22 | 2,17 / 4,78 |
| | kahl | 25.416 | 0,0011 (0,0005–0,0020) | 0,0030 | 0,41 / 2,60 | 1,68 / 2,87 | 1,75 / 4,40 |
| | halb | 24.308 | 0,0006 (0,0002–0,0013) | 0,0024 | 0,14 / 3,10 | 1,30 / 5,24 | 2,16 / 5,20 |
| | Auwald | 43.805 | 0,0006 (0,0002–0,0013) | 0,0023 | 0,24 / 2,52 | 1,32 / 4,27 | 2,40 / 4,78 |
| 50.000–100.000 | alle | 484.137 | 0,0009 (0,0003–0,0019) | 0,0031 | 0,20 / 3,39 | 1,30 / 5,24 | 2,10 / 4,13 |
| | kahl | 167.567 | 0,0013 (0,0007–0,0023) | 0,0034 | 0,38 / 3,02 | 1,55 / 4,61 | 1,77 / 3,73 |
| | halb | 101.756 | 0,0006 (0,0002–0,0015) | 0,0027 | 0,08 / 3,54 | 1,15 / 5,59 | 2,33 / 4,32 |
| | Auwald | 214.814 | 0,0008 (0,0003–0,0016) | 0,0028 | 0,20 / 3,14 | 1,24 / 5,18 | 2,36 / 4,44 |

m50 je Krümmungsklasse (24 gleich große Klassen, alle Knoten, 50.000–100.000):
C 0,01 → 0,25, C 0,15 → 0,71, C 0,29 → 1,18, C 0,38 → 1,51, C 0,51 → 1,73,
C 0,68 → 2,11. Die Kurve steigt über C = 0,3 hinaus weiter, nur etwas
flacher (β50 3,4 → 2,1).

### Einordnung

Außerhalb der Feldspannen:

1. **Keine Sättigung der Migration über C = 0,3.** Im Feld wird m dort
   flach oder fällt, in der Sim steigt es mit β50 ≈ 2 weiter, β95 bleibt bei
   4–5 (so hoch wie darunter). Der Gürtel bremst nur über die örtliche
   Sinuosität (`meanderBeltSinuosityStart`/`Full`) und die Talwand, nicht
   über die Krümmung.
2. **Migration 10–20× zu langsam, gemessen in Sim-Jahren.** Median M_R
   0,0006–0,0013 W/Jahr (je Klasse und Fenster) gegen 0,010–0,019 im Feld, selbst das 90. Perzentil
   (0,003) liegt unter einem Drittel des Feld-Medians. Der Kommentar an
   `meanderBeltRate` („≈ 1–2 % der Breite je Jahr in engen Bögen") trifft
   die gemessene Rate nicht. Ob Sim-Jahre hier Feldjahre sind, ist eine
   eigene Frage: der Gürtel ist auf Bildziele im 10.000-Jahre-Fenster
   kalibriert, nicht auf Raten.
3. **Zu viel Krümmung.** 25–27 % der Bögen haben ein Bogen-Mittel C > 0,3,
   78–82 % einen Scheitel darüber, je Knoten 25–28 %. Feld: 13 % (bewachsen)
   bzw. 5 % (kahl). Selbst die milde Lesart liegt doppelt so hoch wie die
   bewachsenen Flüsse.
4. **Bewuchs wirkt verkehrt herum.** Im Feld sind bewachsene Flüsse
   sinuoser (26 % χ > 2 gegen 7 %) und haben den steileren Anstieg β bei
   kleinem C. In der Sim haben Auwald-Bögen 9 % χ > 2, kahle 23–32 %, β50 ist
   in beiden Klassen gleich (2,5–3,1). Ursache: die Gürtel-Migration der
   Produktion (`MeanderState.migrateBeltChannel`) liest keinen Bewuchs,
   `meanderCohesion` wirkt nur im alten Pfad `lateralStep`
   (`meanderBelt = false`). Der Unterschied zwischen den Klassen ist also
   Ortsauswahl (Auwald steht, wo der Lauf ruhig liegt), kein Mechanismus.
5. **Achsenabschnitt zu klein.** α50 0,08–0,41 gegen 0,78–1,15: bei kleiner
   Krümmung wandert die Sim relativ zu ihrem Mittel kaum, im Feld fast mit
   Mittel-Rate. Am weitesten weg liegt die Klasse „halb" (0,08–0,14 gegen
   1,04 im Feld). Der Grundpegel aus dem Messintervall (s. Methode) hebt
   α50 bei 50 Jahren eher an; ohne ihn läge die Sim noch weiter unter dem
   Feld.

Innerhalb der Feldspannen bzw. ohne Widerspruch:

- **Wellenlänge:** λ/W voll im Median 10,8–11,1, Q25–Q75 9,0–13,8, also
  im Feldbereich 10–14 W (Leopold & Wolman 1960) und auf dem Ziel von
  Paket B (Abnahmepunkt 10, ebenfalls 10–14). Das untere Viertel liegt
  knapp darunter (Q25 9,0).
- **χ > 2 über alle Bögen:** 18–20 %, zwischen den Feldklassen (7–26 %).
- **β bei C ≤ 0,3, Zeile „alle":** β50 2,8–3,4 und β95 4,2–5,2, zwischen
  kahl und bewachsen im Feld. Die Proportionalität selbst ist da. Je Klasse
  reicht β50 von 2,52 bis 3,54 (alle zwischen den Feldwerten 1,39 und 4,19),
  β95 von 2,87 bis 5,59; die kahle Klasse im jungen Fenster (β95 2,87) liegt
  dabei UNTER dem Feldwert kahl (4,43).

Bewusst kein Wächter: das ist eine Abweichung der Mechanik, kein Stand zum
Festhalten.

**#303 (Krümmungs-Sättigung und Auwald-Kohäsion): gebaut, gemessen, am
19.12.2026 vom Eigner verworfen.** Zeitmittel der Punkte 9–13 über 24 Seeds,
Anteil der Bögen mit C̄ > 0,3 in beiden Fenstern:

| Fassung | Punkte von 240 | C̄ > 0,3 |
| --- | ---: | ---: |
| Stand 19.12.2026 | 222 | 27 / 25 % |
| Sättigung ab 0,4, Kohäsion 0,5, `meanderBeltRate` 0,05 | 225 | 31 / 26 % |
| Sättigung ab 0,3, Kohäsion 0,5, `meanderBeltRate` 0,03 | 189 | 21 / 17 % |

Dieselbe Mechanik streut je Realisierung um etwa ±4 Punkte. Die Fassung ab 0,4
hält also das Bild, senkt den Anteil aber nicht. Die ab 0,3 senkt ihn und
kostet 33 Punkte. Der Anteil folgt aus Sinuosität und Wellenlänge, nicht aus
dem Ratengesetz. Verworfen sind auch zwei Bauformen: Sättigung auf der
Erodierbarkeit statt nur auf dem Wachstum hob den Anteil von 27 auf 35 %, weil
sie die Glättung mitbremst. Ein rein multiplikativer Bewuchs-Faktor hob β50
unter Auwald nicht (2,33 gegen kahl 2,27, Rauschen). Ein neuer Anlauf bräuchte
längere Wellen über den Kern und eine Kohäsion, die das Ufer unter Wald bei
kleiner Krümmung ganz hält.
