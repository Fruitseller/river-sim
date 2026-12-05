# Flussmuster je Abschnitt (Issue #289)

Stand 2026-12-05. Frage: Legt die Sim verzweigte Flüsse dorthin, wo die Literatur
sie erwartet (hohe spezifische Strömungsleistung, breit-flach, schwach bewachsene
Ufer), und Mäander auf flache, bewachsene Auen? Hintergrund:
`docs/research-river-geomorphology-simulation.md` § 1 (PR #288).

Reine Messung, keine Physik-Änderung (`simperf --hash` vor und nach dem Commit
gleich, `d83b629fa79aa144` auf der agentbox).

```sh
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testRiverPatternDiagnostic
```

`RS_SEED` wählt einen Seed, `RS_YEARS` kürzt den Lauf, `RS_REACHES=1` druckt jeden
Abschnitt als `REACH`-Zeile (Gitterpunkt, alle Kennzahlen). Laufzeit auf der
agentbox (4 Kerne, Linux): 5:20 min für 3 Seeds bis 100.000 Jahre.
Code: `SimCore/Tests/SimCoreTests/RiverPattern.swift`.

## Verfahren

**Abschnitte.** D8-Netz mit Strahler-Ordnung ≥ 3 (Schwelle wie der Band-Render,
`strahlerOrders(minCells: meanderMinCells)`), ohne Eis. Segmente laufen von
Zusammenfluss zu Zusammenfluss und werden in Stücke von 60 Zellen (~9 km)
geschnitten, Reste unter 30 Zellen hängen am vorigen Stück. Abschnitte, die zur
Hälfte in Becken liegen (`hf − h > 0,015`), und Abschnitte ohne Sohlgefälle
fallen heraus (gezählt).

**Kennzahlen je Abschnitt.**

| Größe | Quelle |
| --- | --- |
| Abfluss Q | mittleres `area` (regengewichtet über `flowWeight`) × Bankvoll-Spende |
| Gefälle S | Sohlhöhe Anfang − Ende über die D8-Lauflänge |
| Breite W | `WaterRender.ribbonHalfWidthCells`, also die gemalte Breite |
| Tiefe D | Querprofil je zweite Zelle: niedrigere Uferkante (halbe Breite + 1 Zelle) − tiefste Sohle im Kanal, Median |
| Bewuchs | `veg` an beiden Uferpunkten, Mittel |
| ω | ρ·g·Q·S / W |
| Leopold-Wolman | S / (0,012 · Q^−0,44); über 1 heißt „verzweigt" |

Das Gefälle kommt NICHT aus `Terrain.macroSlope`, anders als im Issue vorgeschlagen.
`macroSlope` ist der Betrag des Geländegradienten über ±2 Zellen; im Kerbtal misst
er die Talflanke quer zum Lauf. ω braucht das Gefälle entlang des Laufs.

**Beobachtetes Muster.**

- *verzweigt*: mittlere Fadenzahl ≥ 1,5. Ein Faden ist ein zusammenhängender Lauf
  von Zellen quer zum Abschnitt (±4 Halbbreiten), die mindestens 15 % des
  D8-Abflusses als `areaMFD` führen; Lücke ab einer Zelle.
- *mäandrierend*: ein Gürtel-Lauf (`meander.channels`) deckt mindestens die Hälfte
  der Abschnittszellen, ist dort überwiegend mobil (`BeltGeometry.mob > 0` und
  Abfluss ≥ `meanderBeltMinCells`), Sinuosität über die gedeckten Knoten > 1,3.
- *gewunden, fest*: Sinuosität > 1,3, aber kein mobiler Gürtel-Lauf (Kerbtal oder
  feste D8-Linie). Ohne Gürtel-Lauf zählt die Sinuosität der über ±3 Zellen
  geglätteten D8-Linie.
- *gerade*: der Rest.

**Maßstab.** Die Sim hat keinen einheitlichen Meter-Maßstab. Die Messung nimmt
1 Welteinheit = 1 km (Zelle 156 m, wie die Recherche § 4) und 1 Sim-Höhe = 4000 m
(Bezug von `climateLapseRate`), Bankvoll-Spende 1 m³/s je km², D50 = 20 mm
(van-den-Berg-Schwelle ω = 900·D50^0,42 ≈ 174 W/m²). `meanderBeltDepthPerWidth`
rechnet dagegen mit 1 Welteinheit ≈ 100 m; mit diesem Maßstab wäre ein
Einzugsgebiet von 2000 Zellen 0,5 km² groß und trotzdem 60 m breit gemalt.

Vom Maßstab hängen nur die Schwellen ab. Die **AUC** (Wahrscheinlichkeit, dass ein
verzweigter Abschnitt einen höheren Wert trägt als ein einfädiger; 0,5 = keine
Trennung) ist maßstabsfrei, weil jede Umrechnung ω und S·Q^0,44 nur mit einem
konstanten Faktor multipliziert. Sie ist deshalb das belastbare Ergebnis.

## Messreihe

Produktions-Config (`SimConfig.production`, Einlauf `productionSettleYears`),
Schritte zu 1000 Jahren, Seeds 1337/42/20.

| Seed | Jahr | Abschnitte | Becken / ohne Gefälle | verzweigt | mäandrierend | gewunden, fest | gerade | AUC ω | AUC LW | AUC W/D | Gürtel deckt |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1337 | 20000 | 49 | 0 / 0 | 4 | 4 | 9 | 32 | 0,33 | 0,29 | 0,53 | 49 % |
| 1337 | 50000 | 51 | 0 / 0 | 8 | 1 | 7 | 35 | 0,41 | 0,48 | 0,59 | 51 % |
| 1337 | 100000 | 51 | 0 / 2 | 5 | 3 | 4 | 39 | 0,34 | 0,37 | 0,63 | 41 % |
| 42 | 20000 | 23 | 1 / 0 | 2 | 3 | 2 | 16 | 0,10 | 0,07 | 0,69 | 52 % |
| 42 | 50000 | 25 | 0 / 0 | 3 | 1 | 3 | 18 | 0,17 | 0,18 | 0,72 | 56 % |
| 42 | 100000 | 22 | 0 / 0 | 1 | 3 | 4 | 14 | 0,33 | 0,29 | 0,52 | 73 % |
| 20 | 20000 | 26 | 0 / 0 | 1 | 5 | 2 | 18 | 0,64 | 0,80 | 0,00 | 73 % |
| 20 | 50000 | 28 | 0 / 0 | 1 | 4 | 2 | 21 | 0,00 | 0,00 | 0,37 | 64 % |
| 20 | 100000 | 34 | 0 / 0 | 0 | 6 | 6 | 22 | – | – | – | 50 % |

Einzelne Seed-Jahre haben 0–8 verzweigte Abschnitte; ihre AUC streut entsprechend.
Gepoolt über alle 309 Abschnitte (aus den `REACH`-Zeilen):

| Muster | n | Q (m³/s) | S | ω (W/m²) | W/D | Bewuchs | Fadenzahl |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| verzweigt | 25 | 117 | 0,0100 | 16 | 274 | 0,48 | 1,59 |
| mäandrierend | 30 | 168 | 0,0152 | 30 | 121 | 0,59 | 1,06 |
| gewunden, fest | 39 | 137 | 0,0098 | 10 | 290 | 0,59 | 1,18 |
| gerade | 215 | 128 | 0,0166 | 24 | 107 | 0,53 | 1,12 |

Mediane. AUC gepoolt, verzweigt gegen den Rest: ω 0,36, Leopold-Wolman 0,38,
S 0,40, Q 0,44, W/D 0,58, niedriger Bewuchs 0,45. Je Jahr: ω 0,31 / 0,33 / 0,34
(20k / 50k / 100k), W/D 0,51 / 0,62 / 0,64.

Anteil verzweigter Abschnitte je ω-Dekade, alle Seeds:

| Jahr | ω < 1 | 1–10 | 10–100 | 100–1000 |
| ---: | ---: | ---: | ---: | ---: |
| 20000 | 0 / 1 | 1 / 10 | 6 / 83 | 0 / 4 |
| 50000 | 2 / 4 | 2 / 16 | 8 / 84 | – |
| 100000 | 0 / 3 | 4 / 48 | 2 / 56 | – |

## Wo Sim und Vorhersage auseinanderliegen

1. **Verzweigung sitzt bei NIEDRIGER Strömungsleistung.** Die Literatur erwartet
   Verzweigung oberhalb einer ω-Schwelle, also AUC deutlich über 0,5. Die Sim
   liefert 0,36 (gepoolt), in allen drei Jahren unter 0,5 und in 7 von 8
   messbaren Seed-Jahren ebenso. Verzweigte Abschnitte haben das kleinere Gefälle
   (Median 1,0 % gegen 1,6 %) und kleinere Tiefe (3 m gegen 7–8 m). Das passt zu
   einem Mechanismus, den die Messung nicht von echter Verzweigung trennen kann:
   `areaMFD` verteilt den Abfluss auf flachem Boden über mehrere tiefere Nachbarn,
   ohne dass Bänke stehen. Der `braidPass` ist an `areaMFD` gekoppelt, verstärkt
   also gerade diese Fäden. Steile, energiereiche Abschnitte bleiben einfädig,
   weil D8 und MFD dort im Kerbtal zusammenfallen.
2. **Leopold-Wolman trennt ebenfalls verkehrt herum** (AUC 0,38): S·Q^0,44 ist
   bei verzweigten Abschnitten kleiner.
3. **Breite/Tiefe stimmt in der Richtung.** Verzweigte Abschnitte sind breiter
   und flacher (W/D 274 gegen 107–121, AUC 0,58, mit dem Alter steigend). Das ist
   die einzige Kennzahl, die wie in der Literatur trennt, und sie hängt an der
   Tiefe: die Breite ist die gemalte Breite und bei der Hälfte der Abschnitte am
   Deckel (`ribbonHalfWidthCapCells`, 1001 m).
4. **Uferbewuchs trennt nicht.** AUC 0,45 für „niedriger Bewuchs → verzweigt",
   je Seed-Jahr zwischen 0,12 und 0,86. Der Bewuchs dämpft den Scour im
   `braidPass` (`1 − 0,6·veg`), die Fadenzahl entsteht aber schon vor dem Pass im
   MFD-Feld (Punkt 1).
5. **Mäander liegen nicht auf den flachsten Strecken.** Mäandrierende Abschnitte
   haben das höhere Gefälle (1,5 % gegen 1,0 % bei „gewunden, fest") und höheres ω
   als die einfädigen Abschnitte (AUC für „niedriges ω → mäandrierend" 0,40). Die
   Mobilitäts-Schwelle `meanderFlatSlope` = 0,02 Höhe je Welteinheit entspricht
   im Messmaßstab 8 % Gefälle; mobile Gürtel-Läufe liegen im Median bei 2 %.
   Von 146 mobil gedeckten Abschnitten sind nur 28 sinuöser als 1,3.
6. **Die absoluten Schwellen sagen nichts aus.** Im Messmaßstab liegen 99 % der
   Abschnitte unter der van-den-Berg-Schwelle (alles „einfädig") und 94 % über der
   Leopold-Wolman-Linie (alles „verzweigt"). Die Trefferquoten (84–100 % bzw.
   4–18 %) spiegeln nur die Seltenheit verzweigter Abschnitte. Die Gefälle sind für
   Mäanderflüsse steil (real 0,01–0,1 %); das hängt am Maßstab der Höhe, den die
   Sim nicht festlegt.
7. **D8 und Gürtel decken sich nur zur Hälfte.** Ein Gürtel-Lauf deckt 41–73 %
   der Abschnitte (Stempel halbe Kanalbreite + 1 Zelle). Der Rest sind Strecken,
   auf denen die gemalte Linie vom heutigen D8-Abfluss abweicht, oder Läufe, die
   gar nicht in `meander.channels` stehen. Für die Mäander-Zuordnung ist das die
   größte Unsicherheit.

## Grenzen der Messung

- Die Fadenzahl misst MFD-Fäden, keine Bänke. Ein Abschnitt mit hoher Fadenzahl
  kann eine überströmte Ebene sein (s. Punkt 1).
- Die Tiefe misst den Einschnitt bis zur niedrigeren Uferkante. Im Kerbtal ist das
  die Talwand, auf Deltaebenen 0 (W/D unendlich, Mediane deshalb schief).
- Kleine Stichproben: 25 verzweigte und 30 mäandrierende Abschnitte über neun
  Welten. Einzelne Seed-Jahre sind nicht belastbar.

## Entscheidung Wächter

Noch keiner. Ein Wächter würde heute das verkehrte Vorzeichen (AUC ω < 0,5)
festschreiben. Erst klären, ob Punkt 1 ein Messartefakt ist (Fadenzahl nur über
Zellen mit Bank zwischen den Fäden zählen, z. B. `h` über dem Wasserspiegel) oder
ob `braidPass` tatsächlich auf flachen Ebenen statt auf steilen Kiesstrecken
verzweigt. Dazu passt der Folgevorschlag aus der Recherche (§ 5), die
Mäanderform gegen Felddaten zu messen.
