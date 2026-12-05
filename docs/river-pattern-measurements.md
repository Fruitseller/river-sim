# Flussmuster je Abschnitt (Issue #289)

Stand 2026-12-05. Frage: Legt die Sim verzweigte Flüsse dorthin, wo die Literatur
sie erwartet (hohe spezifische Strömungsleistung, breit-flach, schwach bewachsene
Ufer), und Mäander auf flache, bewachsene Auen? Hintergrund:
`docs/research-river-geomorphology-simulation.md` § 1 (PR #288).

Reine Messung, keine Physik-Änderung (`simperf --hash` vor und nach dem Commit
gleich, `d83b629fa79aa144` auf der agentbox). In `Config.swift` ändern sich nur
Kommentare (Maßstab, s. u.).

```sh
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testRiverPatternDiagnostic
```

`RS_SEED` wählt einen Seed, `RS_YEARS` kürzt den Lauf, `RS_BAR_DEPTHS` setzt die
Bankhöhe des Fadenkriteriums (Standard 0,5), `RS_REACHES=1` druckt jeden Abschnitt
als `REACH`-Zeile (Gitterpunkt, alle Kennzahlen). Laufzeit auf der agentbox
(4 Kerne, Linux): 5:20 min für 3 Seeds bis 100.000 Jahre.
Code: `SimCore/Tests/SimCoreTests/RiverPattern.swift`.

## Kurzfassung

- Auf Abschnitten ab Strahler-Ordnung 3 verzweigt die Sim praktisch nicht: 2 von
  309 Abschnitten haben Fäden, zwischen denen eine Bank steht.
- Die 25 Abschnitte, die die erste Fassung der Messung „verzweigt" nannte, sind
  Abfluss, den `areaMFD` auf flachem Boden über mehrere Rinnen verteilt, ohne
  Bank dazwischen. Sie lagen bei niedriger Strömungsleistung, deshalb trennte ω
  dort verkehrt herum (AUC 0,36).
- Mäander liegen nicht bevorzugt auf den flachsten Strecken. Die Mobilitätsschwelle
  entspricht im Physik-Maßstab 8 % Gefälle.
- Uferbewuchs verschiebt das Muster nicht messbar.
- Der Physik-Maßstab ist jetzt festgelegt (1 Welteinheit = 1 km, 1 Sim-Höhe =
  4000 m, Kopf von `SimConfig`). In diesem Maßstab baut der Mäandergürtel ein
  Bankvoll-Profil mit Breite/Tiefe ≈ 120, also das eines verzweigten Flusses.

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
  D8-Abflusses als `areaMFD` führen. Zwei Fäden zählen nur getrennt, wenn die
  höchste Sohle in der Lücke mindestens eine halbe Bankvoll-Tiefe über der höheren
  der beiden Fadensohlen liegt (Bankvoll-Tiefe nach dem Gesetz der Sim,
  `meanderBeltDepthPerWidth` × Breite; bei 1 km Breite 8,4 m, die Bank also 4,2 m).
  Die Spalte „MFD-Fäden" zählt ohne dieses Bank-Kriterium (erste Fassung).
- *mäandrierend*: ein Gürtel-Lauf (`meander.channels`) deckt mindestens die Hälfte
  der Abschnittszellen, ist dort überwiegend mobil (`BeltGeometry.mob > 0` und
  Abfluss ≥ `meanderBeltMinCells`), Sinuosität über die gedeckten Knoten > 1,3.
- *gewunden, fest*: Sinuosität > 1,3, aber kein mobiler Gürtel-Lauf (Kerbtal oder
  feste D8-Linie). Ohne Gürtel-Lauf zählt die Sinuosität der über ±3 Zellen
  geglätteten D8-Linie.
- *gerade*: der Rest.

**Maßstab.** Bis zu diesem Issue hatte die Sim keinen einheitlichen
Meter-Maßstab: `meanderBeltDepthPerWidth` rechnete mit 1 Welteinheit ≈ 100 m und
1 Sim-Höhe ≈ 2,4 km, der Klima-Gradient mit 1 Sim-Höhe = 4000 m, die Recherche
mit Zellen von 156 m. Festgelegt ist jetzt (Kommentar im Kopf von `SimConfig`):
**1 Welteinheit = 1 km, 1 Sim-Höhe = 4000 m.** Damit passen Inselgröße (~110 km),
Gipfelhöhe (~2400 m) und Einzugsgebiete (bis ~1200 km²) zusammen. Mit 100 m je
Welteinheit wäre ein Einzugsgebiet von 2000 Zellen 0,5 km² groß und trotzdem
60 m breit gemalt. Die Darstellung (`heightScale` 24) ist im festgelegten Maßstab
6-fach überhöht; die Render-Kommentare mit „1 Einheit ≈ 100 m" (`CanopyRender`,
`ReliefRender`) beschreiben den Bildeindruck.

Für ω setzt die Messung zusätzlich eine Bankvoll-Spende von 1 m³/s je km² und
D50 = 20 mm an (van-den-Berg-Schwelle ω = 900·D50^0,42 ≈ 174 W/m²). Vom Maßstab
hängen nur die Schwellen ab. Die **AUC** (Wahrscheinlichkeit, dass ein
verzweigter Abschnitt einen höheren Wert trägt als ein einfädiger; 0,5 = keine
Trennung) ist maßstabsfrei, weil jede Umrechnung ω und S·Q^0,44 nur mit einem
konstanten Faktor multipliziert.

## Messreihe

Produktions-Config (`SimConfig.production`, Einlauf `productionSettleYears`),
Schritte zu 1000 Jahren, Seeds 1337/42/20, Bank-Kriterium 0,5 Bankvoll-Tiefen.

| Seed | Jahr | Abschnitte | Becken / ohne Gefälle | verzweigt | MFD-Fäden ≥ 1,5 | mäandrierend | gewunden, fest | gerade | Gürtel deckt |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1337 | 20000 | 49 | 0 / 0 | 1 | 4 | 4 | 9 | 35 | 49 % |
| 1337 | 50000 | 51 | 0 / 0 | 0 | 8 | 1 | 9 | 41 | 51 % |
| 1337 | 100000 | 51 | 0 / 2 | 0 | 5 | 3 | 4 | 44 | 41 % |
| 42 | 20000 | 23 | 1 / 0 | 1 | 2 | 3 | 2 | 17 | 52 % |
| 42 | 50000 | 25 | 0 / 0 | 0 | 3 | 1 | 4 | 20 | 56 % |
| 42 | 100000 | 22 | 0 / 0 | 0 | 1 | 3 | 4 | 15 | 73 % |
| 20 | 20000 | 26 | 0 / 0 | 0 | 1 | 5 | 2 | 19 | 73 % |
| 20 | 50000 | 28 | 0 / 0 | 0 | 1 | 5 | 2 | 21 | 64 % |
| 20 | 100000 | 34 | 0 / 0 | 0 | 0 | 6 | 6 | 22 | 50 % |

Mit zwei verzweigten Abschnitten ist keine AUC sinnvoll; das Skript druckt sie
trotzdem, je Seed-Jahr meist `nan`.

Gepoolt über alle 309 Abschnitte (Mediane, aus den `REACH`-Zeilen):

| Muster | n | Q (m³/s) | S | ω (W/m²) | W/D | Bewuchs | Fadenzahl | MFD-Fäden |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| verzweigt | 2 | 52 | 0,0121 | 9 | 95 | 0,53 | 1,54 | 1,65 |
| mäandrierend | 31 | 159 | 0,0143 | 30 | 120 | 0,60 | 1,02 | 1,07 |
| gewunden, fest | 42 | 130 | 0,0095 | 10 | 301 | 0,58 | 1,04 | 1,21 |
| gerade | 234 | 127 | 0,0163 | 23 | 123 | 0,53 | 1,03 | 1,13 |

Die beiden verzweigten Abschnitte sind kleine Läufe (Q ≈ 50 m³/s) auf Seed 1337
(Zelle 267/336) und Seed 42 (282/270), beide im Jahr 20.000.

**Empfindlichkeit der Bankhöhe.** Verzweigte Abschnitte über alle neun Welten:

| Bank ab | verzweigt |
| ---: | ---: |
| 0 (erste Fassung, jede Lücke trennt) | 25 |
| 0,1 Bankvoll-Tiefen (~0,8 m) | 5 |
| 0,25 | 4 |
| 0,5 (Standard) | 2 |

Schon eine Bank von knapp einem Meter streicht 20 der 25 MFD-Fäden. Die Lücken
zwischen ihnen liegen also praktisch auf Fadenhöhe.

### Erste Fassung (ohne Bank-Kriterium)

Die erste Fassung zählte jede Lücke als Trennung. Sie fand 25 verzweigte
Abschnitte mit Median S = 1,0 %, ω = 16 W/m², D = 3,2 m gegen S = 1,6 %,
ω = 24 W/m², D = 7,5 m bei den geraden. AUC verzweigt gegen den Rest, gepoolt:
ω 0,36, Leopold-Wolman 0,38, S 0,40, W/D 0,58, niedriger Bewuchs 0,45. Je Jahr lag
die AUC für ω bei 0,31 / 0,33 / 0,34. Die verkehrte Richtung entstand, weil
`areaMFD` den Abfluss gerade auf flachen, seichten Strecken auf mehrere tiefere
Nachbarn verteilt; mit Bank-Kriterium verschwinden 23 der 25 Fälle.

## Wo Sim und Vorhersage auseinanderliegen

1. **Es gibt kaum verzweigte Abschnitte.** Die Literatur erwartet Verzweigung auf
   steilen, energiereichen Strecken mit schwachen Ufern. Die Sim hat solche
   Strecken (bis ω ≈ 250 W/m² und 6,8 % Gefälle im Physik-Maßstab), aber auf
   keiner davon stehen Bänke zwischen Fäden. Der `braidPass` baut Bänke
   bis `braidBarHeight` über `hf`, auf Ebene der Strahler-3-Abschnitte reicht das
   nicht für einen zweiten, durch eine Bank getrennten Faden. Ob die Bänke
   kleiner als eine Zelle sind oder gar nicht entstehen, misst dieser Lauf nicht.
2. **MFD-Fäden sind keine Verzweigung.** Wer Verzweigung über `areaMFD` misst
   oder malt, sieht überströmte Ebenen. Sie liegen bei niedrigem ω und Gefälle,
   also genau gegen die Literatur (erste Fassung, AUC ω 0,36).
3. **Mäander liegen nicht auf den flachsten Strecken.** Mäandrierende Abschnitte
   haben das höhere Gefälle (1,4 % gegen 1,0 % bei „gewunden, fest") und das
   höhere ω. Die Mobilitäts-Schwelle `meanderFlatSlope` = 0,02 Sim-Höhe je
   Welteinheit entspricht im Physik-Maßstab 8 % Gefälle; mobile Gürtel-Läufe
   liegen im Median bei 2 %. Von 146 mobil gedeckten Abschnitten sind nur 28
   sinuöser als 1,3.
4. **Uferbewuchs trennt nicht.** Weder zwischen den Fadenklassen (erste Fassung,
   AUC 0,45) noch zwischen mäandrierend und fest (Bewuchs-Median 0,60 gegen 0,58).
5. **Der Mäandergürtel ist zu flach für einen Mäander.** `meanderBeltDepthPerWidth`
   war als Breite/Tiefe 20 gedacht, im festgelegten Maßstab ergibt derselbe Wert
   Breite/Tiefe ≈ 120 (1 km Breite, 8,4 m Tiefe). Gemessen am Querprofil liegen
   mäandrierende Abschnitte bei 120. Das ist das Verhältnis verzweigter Flüsse
   (> 40–50), nicht das mäandrierender (~10–30). Der Wert bleibt in diesem PR
   unverändert, er trägt die Gürtel-Kalibrierung.
6. **Die absoluten Schwellen passen nicht zu den Gefällen.** Im Physik-Maßstab
   liegen 99 % der Abschnitte unter der van-den-Berg-Schwelle und 94 % über der
   Leopold-Wolman-Linie. Die Gefälle (Median 1–1,6 %) sind für Flüsse mit
   100–200 m³/s steil; Tieflandflüsse liegen bei 0,01–0,1 %. Hier entscheidet der
   vertikale Maßstab mit: 4000 m je Sim-Höhe macht schon kleine Höhenunterschiede
   steil.
7. **D8 und Gürtel decken sich nur zur Hälfte.** Ein Gürtel-Lauf deckt 41–73 %
   der Abschnitte (Stempel halbe Kanalbreite + 1 Zelle). Der Rest sind Strecken,
   auf denen die gemalte Linie vom heutigen D8-Abfluss abweicht, oder Läufe, die
   gar nicht in `meander.channels` stehen. Für die Mäander-Zuordnung ist das die
   größte Unsicherheit.

## Grenzen der Messung

- Das Bank-Kriterium sieht nur Bänke, die mindestens eine Zelle (156 m) breit
  sind und in der Querschnittsabtastung (halbe Zelle) liegen.
- Die Tiefe misst den Einschnitt bis zur niedrigeren Uferkante. Im Kerbtal ist das
  die Talwand, auf Deltaebenen 0 (W/D unendlich, Mediane deshalb schief).
- Kleine Stichproben: 31 mäandrierende Abschnitte über neun Welten. Einzelne
  Seed-Jahre sind nicht belastbar.

## Entscheidung Wächter

Noch keiner. Die Messung zeigt einen fehlenden Mechanismus (kaum Verzweigung,
Mäander nicht ans Flachland gebunden), keinen Stand, den ein Wächter halten
sollte. Ein Wächter wird sinnvoll, sobald ein Physik-Issue das Muster an den
richtigen Ort bringt; dann prüft er die Richtung (AUC ω > 0,5 für verzweigt,
Gefälle mäandrierend < gerade). Kandidaten für Folge-Issues: ein Energie-Gate
für `braidPass` (Gefälle × Abfluss statt nur `areaMFD`), die Mäander-Mobilität
(`meanderFlatSlope`) und das Bankvoll-Profil (`meanderBeltDepthPerWidth`) im
festgelegten Maßstab.
