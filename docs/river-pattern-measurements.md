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
(4 Kerne, Linux): 3:30 min für 3 Seeds bis 100.000 Jahre.
Code: `SimCore/Tests/SimCoreTests/RiverPattern.swift`.

## Kurzfassung

- Auf Abschnitten ab Strahler-Ordnung 3 verzweigt die Sim nicht: keiner von
  309 Abschnitten hat Fäden desselben Laufs, zwischen denen eine Bank steht.
- Die 25 Abschnitte, die die erste Fassung der Messung „verzweigt" nannte, sind
  keine Verzweigung: `areaMFD`-Läufe nebeneinander, die meist zu einem anderen
  D8-Lauf gehören (das Laufkriterium allein streicht 21) und meist ohne Bank
  dazwischen liegen (eine Bank ab 0,1 Bankvoll-Tiefen allein streicht 20). Sie
  lagen auf flacheren Strecken (AUC Gefälle 0,40, Leopold-Wolman 0,38), also
  gegen die Literatur.
- Beide Literatur-Kriterien sagen für die meisten Abschnitte „verzweigt":
  83 % liegen über der van-den-Berg-Schwelle (potenzielle Strömungsleistung mit
  Regime-Breite), 94 % über der Leopold-Wolman-Linie. Die Sim verzweigt auf
  keinem.
- Das Gefälle trennt Mäander nicht von geraden Abschnitten (AUC 0,49), und
  Mäander liegen steiler als feste, gewundene Strecken. Die Mobilitätsschwelle
  entspricht im Physik-Maßstab 8 % Gefälle.
- Uferbewuchs verschiebt das Muster nicht messbar.
- `braidPass` ist auf steilen Strecken aktiv und baut dort Bänke, sogar mehr
  als auf flachen, aber nur eine Zelle breit und fast nie zwischen zwei Fäden
  (#304, § Was `braidPass` baut).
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
| Tiefe D | Querprofil je zweite Zelle: tiefste Sohle im Fenster ±halbe Breite um die D8-Zelle; niedrigere Uferkante (halbe Breite + 1 Zelle beiderseits dieser Sohle) − Sohle, Median |
| Bewuchs | `veg` an beiden Uferpunkten, Mittel |
| ω_v | ρ·g·Q·S / (3,0·√Q), potenzielle spezifische Strömungsleistung mit Regime-Breite nach van den Berg (1995), Koeffizient 3,0 für Kiesbett (Kleinhans & van den Berg 2011; Sandbett 4,7); die van-den-Berg-Schwelle ist für diese Größe kalibriert, nicht für die beobachtete Breite |
| ω_sim | ρ·g·Q·S / W mit der gemalten Breite, nur zum Vergleich (W ≈ 1 km bei 150 m³/s, das 27-Fache der Regime-Breite) |
| Leopold-Wolman | S / (0,012 · Q^−0,44); über 1 heißt „verzweigt" |

Das Gefälle kommt NICHT aus `Terrain.macroSlope`, anders als im Issue vorgeschlagen.
`macroSlope` ist der Betrag des Geländegradienten über ±2 Zellen; im Kerbtal misst
er die Talflanke quer zum Lauf. ω braucht das Gefälle entlang des Laufs. Van den
Berg nimmt das Talgefälle; das Sohlgefälle entlang der D8-Linie liegt darunter,
sobald die Linie sich windet, ω_v ist damit eher zu klein als zu groß.

**Beobachtetes Muster.**

- *verzweigt*: mittlere Fadenzahl ≥ 1,5. Ein Faden ist ein zusammenhängender Lauf
  von Zellen quer zum Abschnitt (±4 Halbbreiten), die mindestens 15 % des
  D8-Abflusses als `areaMFD` führen. Zwei Fäden zählen nur getrennt, wenn die
  höchste Sohle in der Lücke mindestens eine halbe Bankvoll-Tiefe über der höheren
  der beiden Fadensohlen liegt (Bankvoll-Tiefe nach dem Gesetz der Sim,
  `meanderBeltDepthPerWidth` × Breite; bei 1 km Breite 8,4 m, die Bank also 4,2 m).
  Außerhalb des Kanals (halbe Breite + 1 Zelle) zählt eine Zelle nur, wenn ihr
  eigenes D8-Einzugsgebiet unter der Fadenschwelle bleibt: ein Nebenfaden
  bekommt seinen Abfluss nur über die MFD-Teilung aus diesem Lauf. Sonst wäre
  es ein anderer Lauf (Zubringer kurz vor dem Zusammenfluss, Nachbarlauf im
  Fenster, zweite Schlinge), und den trennt fast immer ein Talrücken.
  Die Spalte „MFD-Fäden" zählt ohne beide Kriterien (erste Fassung).
- *mäandrierend*: ein Gürtel-Lauf (`meander.channels`) deckt mindestens die Hälfte
  der Abschnittszellen, ist dort überwiegend mobil (`BeltGeometry.mob > 0` und
  Abfluss ≥ `meanderBeltMinCells`), Sinuosität > 1,3. Die Sinuosität läuft über
  die Lauf-Knoten der längsten in Fließrichtung nicht fallenden Folge getroffener
  Knoten, die Knoten in der Reihenfolge der Abschnittszellen. Kreuzt die
  D8-Linie einen schlingenden Lauf, steigen die Knoten mit Sprüngen; die
  Schleifen dazwischen sind Lauflänge und gehören in die Sinuosität. Streift die
  Linie über einen Mäanderhals einen anderen Bogen und kehrt zurück, fallen die
  Knoten danach wieder, und der Ausflug fällt aus der Folge. Der Messlauf
  druckt, wie oft das greift: von 167 Abschnitten mit Gürtel-Lauf haben 60
  verworfene Knoten (89 insgesamt, meist einzelne Stempel-Überlappungen im
  Innern), nur bei 2 misst die Folge einen anderen Knotenbereich als
  Minimum…Maximum, und keiner davon wechselt dadurch die Klasse.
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
D50 = 20 mm an (van-den-Berg-Schwelle ω_v = 900·D50^0,42 ≈ 174 W/m²). Vom Maßstab
hängen nur die Schwellen ab. Die **AUC** (Wahrscheinlichkeit, dass ein
verzweigter Abschnitt einen höheren Wert trägt als ein einfädiger; 0,5 = keine
Trennung) ist maßstabsfrei, weil jede Umrechnung ω_v und S·Q^0,44 nur mit einem
konstanten Faktor multipliziert.

## Messreihe

Produktions-Config (`SimConfig.production`, Einlauf `productionSettleYears`),
Schritte zu 1000 Jahren, Seeds 1337/42/20, Bank-Kriterium 0,5 Bankvoll-Tiefen.

| Seed | Jahr | Abschnitte | Becken / ohne Gefälle | verzweigt | MFD-Fäden ≥ 1,5 | mäandrierend | gewunden, fest | gerade | Gürtel deckt |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1337 | 20000 | 49 | 0 / 0 | 0 | 4 | 4 | 9 | 36 | 49 % |
| 1337 | 50000 | 51 | 0 / 0 | 0 | 8 | 1 | 9 | 41 | 51 % |
| 1337 | 100000 | 51 | 0 / 2 | 0 | 5 | 3 | 4 | 44 | 41 % |
| 42 | 20000 | 23 | 1 / 0 | 0 | 2 | 3 | 2 | 18 | 52 % |
| 42 | 50000 | 25 | 0 / 0 | 0 | 3 | 1 | 4 | 20 | 56 % |
| 42 | 100000 | 22 | 0 / 0 | 0 | 1 | 3 | 4 | 15 | 73 % |
| 20 | 20000 | 26 | 0 / 0 | 0 | 1 | 5 | 2 | 19 | 73 % |
| 20 | 50000 | 28 | 0 / 0 | 0 | 1 | 5 | 2 | 21 | 64 % |
| 20 | 100000 | 34 | 0 / 0 | 0 | 0 | 6 | 6 | 22 | 50 % |

Ohne verzweigte Abschnitte gibt es keine AUC; das Skript druckt `nan`.

Gepoolt über alle 309 Abschnitte (Mediane; Tabelle und die Kennzahlen darunter
druckt der Messlauf im Abschnitt „gepoolt"):

| Muster | n | Q (m³/s) | S | ω_v (W/m²) | ω_sim (W/m²) | W/D | Bewuchs | Fadenzahl | MFD-Fäden |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| mäandrierend | 31 | 159 | 0,0143 | 677 | 30 | 99 | 0,57 | 1,00 | 1,07 |
| gewunden, fest | 42 | 137 | 0,0098 | 266 | 10 | 266 | 0,59 | 1,00 | 1,23 |
| gerade | 236 | 126 | 0,0163 | 608 | 23 | 106 | 0,52 | 1,00 | 1,13 |

P(S mäandrierend < S gerade) = 0,49, gegen „gewunden, fest" 0,28. Mobil gedeckt
146 Abschnitte, davon 31 mit Sinuosität > 1,3; Median-Gefälle der mobilen 2,1 %
(Sinuosität ≤ 1,3) bzw. 1,4 % (> 1,3). 83 % der Abschnitte liegen über
ω_vdB, 94 % über der Leopold-Wolman-Linie; höchstes ω_v 3817 W/m², höchstes
Gefälle 6,8 %. Je ω_v-Dekade (alle Seeds und Jahre): 1–10 W/m² 4 Abschnitte,
10–100 W/m² 31, 100–1000 W/m² 200, ab 1000 W/m² 74, keiner davon verzweigt.

Eine frühere Fassung dieser Tabelle (Review zu PR #301) meldete noch zwei
verzweigte Abschnitte (Seed 1337 Zelle 267/336, Seed 42 282/270, Fadenzahl
1,53/1,55). Die beiden waren Zubringer bzw.
Nachbarläufe im Querschnitt, getrennt durch einen Talrücken; seit Fäden ein
eigenes D8-Einzugsgebiet unter der Schwelle haben müssen, sind beide gerade.
Zwei Zwischenstände der Sinuosität sind verworfen: das 10/90-%-Quantil der
Knotenindizes (23 Mäander) schnitt bei acht Abschnitten echte Kreuzungen eines
schlingenden Laufs ab, der größte lückenlose Knotenblock (10 Mäander) tat das
bei zwanzig.

**Empfindlichkeit von Bank- und Laufkriterium.** Verzweigte Abschnitte über alle
neun Welten. „Mit Laufkriterium" ist der heutige Code (Fäden neben dem Kanal
brauchen ein eigenes D8-Einzugsgebiet unter der Fadenschwelle), `RS_BAR_DEPTHS`
setzt die Bankhöhe; die Spalte „ohne" stammt aus dem Stand vor dem Laufkriterium
(168947e), gleiche Welten. Die Zeile „keins" druckt der Messlauf als
„Fadenindex ≥ 1,5: MFD-Fäden … nur Laufkriterium …".

| Bank ab | ohne Laufkriterium | mit Laufkriterium |
| ---: | ---: | ---: |
| keins (jede Lücke trennt) | 25 | 4 |
| 0 (Lücke mindestens auf Fadenhöhe) | – | 2 |
| 0,1 Bankvoll-Tiefen (~0,8 m) | 5 | 2 |
| 0,25 | 4 | 0 |
| 0,5 (Standard) | 2 | 0 |

Jedes Kriterium allein streicht den Großteil: das Laufkriterium 21 der 25, eine
Bank von knapp einem Meter 20. Die MFD-Fäden sind also überwiegend benachbarte
D8-Läufe auf flachem Boden, ohne Rücken dazwischen.

### Erste Fassung (ohne Bank-Kriterium)

Die erste Fassung zählte jede Lücke als Trennung und rechnete ω noch mit der
gemalten Breite (heute ω_sim). Sie fand 25 verzweigte Abschnitte mit Median
S = 1,0 %, ω_sim = 16 W/m², D = 3,2 m gegen S = 1,6 %, ω_sim = 24 W/m²,
D = 7,5 m bei den geraden. AUC verzweigt gegen den Rest, gepoolt: ω_sim 0,36,
Leopold-Wolman 0,38, S 0,40, W/D 0,58, niedriger Bewuchs 0,45. Die maßstabsfreien
Werte (S, Leopold-Wolman) zeigen die verkehrte Richtung auch ohne die Breite:
`areaMFD` verteilt den Abfluss gerade auf flachen, seichten Strecken auf mehrere
Nachbarn. Mit Bank- und Laufkriterium verschwinden alle 25 Fälle.

## Wo Sim und Vorhersage auseinanderliegen

1. **Es gibt keine verzweigten Abschnitte.** Die Literatur erwartet Verzweigung auf
   steilen, energiereichen Strecken mit schwachen Ufern. Die Sim hat solche
   Strecken (bis ω_v ≈ 3800 W/m² und 6,8 % Gefälle im Physik-Maßstab), aber auf
   keiner davon stehen Bänke zwischen Fäden. An der Obergrenze des `braidPass`
   liegt es nicht: `braidBarHeight` = 0,006 Sim-Höhe sind im Physik-Maßstab
   24 m über `hf`, das Kriterium verlangt bei 1 km Breite 4,2 m. Offen ist, ob
   die Bänke nicht entstehen, nicht bestehen bleiben oder schmaler als eine Zelle
   sind; das misst dieser Lauf nicht. Antwort aus #304: § Was `braidPass` baut.
2. **MFD-Fäden sind keine Verzweigung.** Wer Verzweigung über `areaMFD` misst
   oder malt, sieht benachbarte Läufe auf flachem Boden. Sie liegen bei
   niedrigem Gefälle, also genau gegen die Literatur (erste Fassung, AUC S 0,40,
   Leopold-Wolman 0,38).
3. **Das Gefälle trennt Mäander nicht.** Gegen „gewunden, fest" liegen
   mäandrierende Abschnitte steiler (1,4 % gegen 1,0 %, höheres ω_v). Gegen die
   geraden liegt der Median zwar flacher (1,4 % gegen 1,6 %), die Verteilungen
   überlappen aber vollständig: P(S mäandrierend < S gerade) = 0,49. Mobile
   Läufe mit Sinuosität ≤ 1,3 liegen im Median bei 2,1 %, die mit > 1,3 bei
   1,4 %. Die Mobilitäts-Schwelle `meanderFlatSlope` = 0,02 Sim-Höhe je
   Welteinheit entspricht im Physik-Maßstab 8 % Gefälle; mobile Gürtel-Läufe
   liegen im Median bei 2 %. Von 146 mobil gedeckten Abschnitten sind nur 31
   sinuöser als 1,3.
4. **Uferbewuchs trennt nicht.** Weder zwischen den Fadenklassen (erste Fassung,
   AUC 0,45) noch zwischen mäandrierend, fest und gerade (Bewuchs-Median 0,57,
   0,59 und 0,52).
5. **Der Mäandergürtel ist zu flach für einen Mäander.** `meanderBeltDepthPerWidth`
   war als Breite/Tiefe 20 gedacht, im festgelegten Maßstab ergibt derselbe Wert
   Breite/Tiefe ≈ 120 (1 km Breite, 8,4 m Tiefe). Gemessen am Querprofil liegen
   mäandrierende Abschnitte bei 99. Das ist das Verhältnis verzweigter Flüsse
   (> 40–50), nicht das mäandrierender (~10–30). Der Wert bleibt in diesem PR
   unverändert, er trägt die Gürtel-Kalibrierung.
6. **Beide Schwellen sagen „verzweigt", die Sim verzweigt nicht.** Im
   Physik-Maßstab liegen 83 % der Abschnitte über der van-den-Berg-Schwelle
   (ω_v, Median 610–680 W/m² bei geraden und mäandrierenden Abschnitten) und
   94 % über der Leopold-Wolman-Linie. Die Bankvoll-Spende (1 m³/s/km²) geht
   mit √ in ω_v und mit ^0,44 in den Leopold-Wolman-Index ein; bei 0,1 m³/s/km²
   blieben 52 % bzw. 85 % darüber, bei 2 m³/s/km² 86 % bzw. 96 % (aus den
   `REACH`-Zeilen umgerechnet). Die Gefälle (Median 1–1,6 %) sind für
   Flüsse mit 100–200 m³/s steil; Tieflandflüsse liegen bei 0,01–0,1 %. Hier
   entscheidet der vertikale Maßstab mit: 4000 m je Sim-Höhe macht schon kleine
   Höhenunterschiede steil. Eine frühere Fassung rechnete ω mit der gemalten
   Breite (ω_sim, die gemalte Breite ist das 27-Fache der Regime-Breite) und fand 99 % unter der
   van-den-Berg-Schwelle; das war ein Artefakt der Breite (Review zu PR #301).
7. **D8 und Gürtel decken sich nur zur Hälfte.** Ein Gürtel-Lauf deckt 41–73 %
   der Abschnitte (Stempel halbe Kanalbreite + 1 Zelle). Der Rest sind Strecken,
   auf denen die gemalte Linie vom heutigen D8-Abfluss abweicht, oder Läufe, die
   gar nicht in `meander.channels` stehen. Für die Mäander-Zuordnung ist das die
   größte Unsicherheit.

## Grenzen der Messung

- Das Bank-Kriterium sieht nur Bänke, die mindestens eine Zelle (156 m) breit
  sind und in der Querschnittsabtastung (halbe Zelle) liegen.
- Die Tiefe misst den Einschnitt bis zur niedrigeren Uferkante, zentriert auf
  die tiefste Sohle innerhalb einer halben Breite um die D8-Zelle. Liegt die
  tiefste Rinne weiter abseits, fällt ein Uferpunkt in den Kanal und die Tiefe
  zu klein aus (W/D zu groß). Die Zentrierung senkte das W/D der
  mäandrierenden Abschnitte um rund 10 %. Im Kerbtal misst die Tiefe die Talwand,
  auf Deltaebenen 0 (20 von 309 Abschnitten, W/D unendlich). Die Mediane
  zählen diese Abschnitte als größtes W/D mit, wie die AUC; der Median der
  mäandrierenden (99) enthält keinen davon.
- Kleine Stichproben: 31 mäandrierende Abschnitte über neun Welten. Einzelne
  Seed-Jahre sind nicht belastbar.

## Was `braidPass` baut (Issue #304, Schritt 1)

Stand 2026-12-19. Frage: Baut `braidPass` auf den steilen Strecken überhaupt
Bänke, oder hält ihn ein Gate oder ein Deckel auf? Reine Messung, keine
Physik-Änderung: `simperf --hash` gibt auf `main` und auf dem Branch denselben
Wert `95cf93ca1b40985c` (ein Fingerabdruck des Zustands, keine Commit-ID; auf
dem M4-Max-Referenz-Mac, gemessen auf dem Branch vor und nach dem Umbau zu
benannten Konstanten). Änderungen im Sim-Kern: die Fracht `qs` ist
`internal` lesbar (`private(set)`), damit der Messlauf sie sieht, und Gate
und Scour-Deckel von `braidPass` stehen als benannte Konstanten
(`Terrain.braidShallowDepth` = 0,015, `Terrain.braidScourFraction` = 0,5,
dieselben Werte wie vorher als Literale), die Pass und Messlauf beide lesen.

```sh
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testBraidReachDiagnostic
```

Messcode zuletzt in `9b200936` (`SimCore/Tests/SimCoreTests/BraidReach.swift`), dort auch laufen
lassen: Seitdem ist `qs` wieder `private`, und der Mess-Haken `SimProfile.onPassEnd` sowie die
Querschnitte in `RiverPattern.Reach` sind gelöscht. Welten und Abschnitte wie
`testRiverPatternDiagnostic` (dieselbe `RiverPattern.survey`), gemessen wird
jeweils der letzte 1000-Jahr-Schritt vor dem Messjahr. `RS_BRAID_DT` setzt die
Länge dieses Schritts, `RS_SEED`/`RS_YEARS` wie oben. Laufzeit auf dem Mac
(16 Kerne): 82–97 s für 3 Seeds bis 100.000 Jahre.

Auf dem Mac entstehen andere Welten als auf der agentbox (System-libm), daher
317 statt 309 Abschnitte.

**Verfahren.** Der Mess-Haken `SimProfile.onPassEnd` hielt die Höhe vor und nach
`braidPass` im selben Schritt fest, dazu `hf`, `areaMFD`, die angekommene Fracht
`qs` und `vegDamp`. Gemessen wird im Kanal jedes Abschnitts: die Punkte der
#289-Querschnitte mit |d| ≤ halbe gemalte Breite + 1 Zelle.

- *aktiv*: das Gate des Passes (Land, `areaMFD` ≥ `braidMinCells`, Wassersäule
  < 0,015).
- *kein Empfänger*: aktive Zelle ohne Nachbarn mit tieferem `hf` (gefüllte
  Fläche, `priorityFlood` ohne Epsilon) oder mit MFD-Gewichtssumme 0. Der Pass
  nimmt dort den Seespiegel-Zweig (`nbCnt == 0 || wsum <= 0`): keine Kapazität,
  kein Scour-Deckel, Ablagerung höchstens bis `hf`. Diese Zellen stehen in
  keiner der Klassen *lagert ab*, *trägt ab*, *unverändert* und nicht in
  Fracht/Kapazität; ihre Ablagerung zählt in den Summen mit.
- *Bank-Deckel*: Ablagerung endet genau bei `hf + braidBarHeight`.
- *Scour-Deckel*: Abtrag genau 0,5 · (h − tiefster Empfänger), wie im Pass.
- *Fracht/Kapazität*: wo kein Deckel greift, ist die Höhenänderung genau
  Fracht − Kapazität (bzw. mal `vegDamp` beim Abtrag); daraus das Verhältnis.
- *neu über Spiegel*: vor dem Pass auf oder unter `hf`, danach darüber
  (h0 ≤ hf < h1). *Aufgestockt*: lag schon über `hf`, der Pass legt drauf
  (hf < h0 < h1). Zusammenhängende NEU gehobene Zellen in einem Querschnitt
  sind eine Bank, ihre Zahl die Bankbreite. Aufgestockte Zellen zählen nicht
  als Bank, weil fast die Hälfte der aktiven Zellen schon vor dem Pass über
  `hf` liegt (Befund 6), vor allem durch den Gürtel-Stempel; gefragt ist, welche
  Bänke `braidPass` selbst baut. Zum Vergleich druckt der Lauf die Bänke auch
  aus beiden Arten zusammen (so zählte die erste Fassung).
- *Mittelbank*: eine Bank mit aktiven Zellen auf beiden Seiten. *Zwischen
  Fäden*: beide Nachbarn führen mindestens 15 % des D8-Abflusses (`areaMFD`, das
  Faden-Kriterium aus #289) und gehören wie dort zum eigenen Lauf: außerhalb
  der Kanalbreite zählt keine Zelle, die selbst schon so viel über D8 führt
  (Zubringer oder Nachbarlauf). *≥ Kriterium*: die Bank steht mindestens die
  Bankhöhe aus #289 (halbe Bankvoll-Tiefe, ~4 m) über dem höheren Nachbarn.
  Der Bezug ist die direkt angrenzende Fadenzelle direkt nach dem Pass, nicht
  wie in #289 (`RiverPattern`) die tiefste Sohle jedes Fadenlaufs am
  Schrittende. Die beiden Unterschiede wirken gegenläufig: weil die
  Nachbarzelle nie tiefer liegt als die Sohle ihres Laufs, zählt der Bezug
  strenger als #289 (bei Fäden von 1–2 Zellen Breite fallen beide Bezüge
  meist zusammen, nicht gemessen); weil die späteren Pässe die Ablagerung im
  selben Schritt wieder senken (Befund 5), kann eine Bank, die nach dem Pass
  das Kriterium erfüllt, es am Schrittende verfehlen. Die Zählung ist deshalb
  weder Unter- noch Obergrenze der Zählung nach #289.

**Ergebnis** (alle Welten, 1000-Jahr-Schritt). Gate und Deckel; „aktiv" und
„Gate zu" beziehen sich auf alle Kanalzellen, „kein Empfänger", „lagert ab",
„trägt ab" und „unverändert" auf die aktiven, „Bank-Deckel" auf die
ablagernden, „Scour-Deckel" auf die abtragenden Zellen. Gezählt wird je
Abschnitt: innerhalb eines Abschnitts geht jede Zelle einmal ein, wo sich
die Querschnitte zweier Abschnitte überlappen (aneinanderstoßende Abschnitte,
Zusammenflüsse), in beide. Die gepoolten Anteile sind damit Anteile über
diese Zählung, absolute Zellzahlen keine Zahl verschiedener Zellen:

| Gefälle | Abschnitte | ω_v Median (W/m²) | aktiv | Gate zu wegen `areaMFD` | kein Empfänger | lagert ab | trägt ab | unverändert | Bank-Deckel greift | Scour-Deckel greift | Fracht/Kapazität Median |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| < 1 % | 110 | 192 | 20 % | 79 % | 35,0 % | 14 % | 47 % | 4 % | 11,0 % | 67 % | 0,88 |
| 1–2 % | 78 | 571 | 27 % | 73 % | 12,3 % | 20 % | 64 % | 3 % | 13,8 % | 60 % | 0,82 |
| 2–4 % | 92 | 791 | 30 % | 69 % | 8,1 % | 25 % | 65 % | 3 % | 16,6 % | 55 % | 0,83 |
| ≥ 4 % | 37 | 1728 | 31 % | 68 % | 6,8 % | 25 % | 67 % | 2 % | 18,9 % | 55 % | 0,81 |
| alle | 317 | 584 | 26 % | 74 % | 16,5 % | 21 % | 60 % | 3 % | 15,2 % | 59 % | 0,84 |

Bänke; Höhen im Physik-Maßstab je 1000 Jahre und aktive Kanalzelle, Anteile
je Schritt an den aktiven Zellen:

| Gefälle | Ablagerung (m) | Abtrag (m) | neu über Spiegel | davon am Schrittende noch darüber | aufgestockt | Zuwachs über Spiegel neu / aufgestockt (m) | Bankbreite Median / P90 / max (Zellen) | Mittelbänke | Querschnitte mit Bank zwischen Fäden ≥ Kriterium | dasselbe mit aufgestockten Zellen |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| < 1 % | +0,86 | −0,70 | 2,65 % | 75 % | 9,23 % | +0,20 / +0,44 | 1 / 1 / 3 | 36 | 5 / 3120 (0,2 %) | 13 (0,4 %) |
| 1–2 % | +1,57 | −1,48 | 5,57 % | 66 % | 9,64 % | +0,51 / +0,54 | 1 / 1 / 3 | 74 | 8 / 2259 (0,4 %) | 23 (1,0 %) |
| 2–4 % | +2,38 | −2,07 | 7,78 % | 68 % | 10,54 % | +0,83 / +0,68 | 1 / 1 / 3 | 130 | 23 / 2566 (0,9 %) | 42 (1,6 %) |
| ≥ 4 % | +3,33 | −3,61 | 9,83 % | 63 % | 7,87 % | +1,20 / +0,52 | 1 / 1 / 3 | 61 | 7 / 1031 (0,7 %) | 13 (1,3 %) |
| alle | +1,87 | −1,74 | 6,04 % | 67 % | 9,57 % | +0,62 / +0,55 | 1 / 1 / 3 | 301 | 43 / 8976 (0,5 %) | 91 (1,0 %) |

1. **Das Gate ist auf steilen Strecken offen.** Aktiv ist der Faden selbst, auf
   steilen Strecken sogar ein größerer Teil des Kanals (31 % gegen 20 %). Der
   Rest scheitert an `areaMFD` ≥ 120 Zellen: der längste aktive Lauf im
   Querschnitt ist 2 Zellen breit (Median, P90 4; flach 1 bzw. 3), bei einer
   gemalten Breite von 5,5–6,4 Zellen. Gezählt über den ganzen Querschnitt
   (±4 Halbbreiten), nicht nur über den Kanal; ein aktiver Nachbarlauf im
   Fenster kann den Wert stellen, das Band im Kanal ist also höchstens so
   breit. Auf flachen Strecken hat ein Drittel der aktiven Zellen
   keinen Empfänger (35 %, ab 4 % Gefälle 7 %): gefüllte Flächen, auf denen
   der Pass nur bis zum Spiegel auffüllen kann.
2. **`braidPass` hebt auf steilen Strecken mehr Zellen neu über den Spiegel als
   auf flachen.** Je Schritt sind es 2,7 % der aktiven Zellen unter 1 %
   Gefälle und 9,8 % ab 4 %; der neu geschaffene Zuwachs über dem Spiegel
   steigt von +0,20 auf +1,20 m je 1000 Jahre, die Ablagerung insgesamt von
   +0,86 auf +3,33 m. Weitere 8–11 % der aktiven Zellen lagen schon über
   `hf` und werden aufgestockt. Fracht und Kapazität liegen nah beieinander
   (Median 0,84, flach 0,88, ab 4 % 0,81).
3. **Der Bank-Deckel hält ihn nicht auf, der Scour-Deckel ist offen.** Der
   Bank-Deckel greift bei 11–19 % der Ablagerungen; dann steht die Bank 24 m
   über dem Spiegel, das Kriterium verlangt ~4 m. Der Scour-Deckel greift bei
   55–67 % der Abtragszellen, auf steilen Strecken also bei gut einem Drittel
   aller aktiven Zellen: sie graben nur bis zum halben Weg zum tiefsten
   Empfänger. Gerade dieser Deckel begrenzt, wie tief sich ein Faden neben
   einer Bank einschneidet, und damit die Höhe der Bank über der Flanke, an
   der das #289-Kriterium misst. Im 100-Jahr-Schritt (unten) greift er nur
   noch bei 13–26 %, und Bänke zwischen Fäden werden dort noch seltener; weil
   diese Gegenprobe nicht repräsentativ sein muss, schließt sie den
   Scour-Deckel als Hebel nicht aus. Unverändert bleiben nur 2–4 % der
   aktiven Zellen.
4. **Die Bänke sind eine Zelle breit** (Median 1, P90 1, größte 3 Zellen),
   also 156 m. 23 % der neuen Bänke sind Mittelbänke (301 von 1282), Median
   6,0 m, P90 22,7 m über dem höheren Nachbarn; 181 erreichen die Bankhöhe aus
   #289. Zwischen zwei Fäden liegen nur 61, davon 43 hoch genug, in 43 von 8976
   Querschnitten (0,5 %). Zählt man aufgestockte Zellen mit, sind es 91
   Querschnitte (1,0 %). Die beiden Zählungen sind keine Teilmengen
   voneinander: aufgestockte Zellen verlängern einen Lauf und ändern damit
   seine Flanken, ein Querschnitt der engen Zählung kann in der weiten
   herausfallen. Die Differenz 91 − 43 zählt also nicht die Querschnitte mit
   vorab gehobener Bank. Dass eine Flanke wie in #289 zum eigenen Lauf
   gehören muss, nimmt nur eine Mittelbank heraus (vorher 62) und keine, die
   hoch genug ist. Neu gehobene Läufe enthalten auch
   gate-geschlossene Zellen, die der Pass in Pass 3 bis
   `hf + braidDeltaCeiling` beschüttet (Delta-Schüttung, Deckel 200 m statt
   24 m). Nur aus aktiven Zellen sind es 1195 statt 1282 Läufe; die Bänke
   zwischen Fäden bleiben dieselben 43 Querschnitte, die Delta-Schüttung
   trägt zu ihnen nichts bei.
   Für einen Fadenzahl-Index von 1,5 bräuchte es eine solche Bank in rund der
   Hälfte der Querschnitte. Daneben läuft in der Regel nur ein schwacher
   Seitenarm: der Abfluss bleibt in einem Faden.
5. **Die Bänke halten den Schritt über, aber nicht vollständig.** Die Pässe nach
   `braidPass` (Tropfen, Hangdiffusion, Brandung, Gürtel-Profil u. a.) senken
   die Ablagerungszellen im selben Schritt netto um 31–46 % der Ablagerung,
   auf steilen Strecken am meisten. Von den neu gehobenen Zellen liegen am
   Schrittende 67 % noch über `hf` (flach 75 %, ab 4 % 63 %), von den
   aufgestockten 94 %.
6. **Vor `braidPass` formt der Mäandergürtel das Bett um.** Gezählt über die ganze
   Insel, NETTO je Pass (Gate-Zellen über `hf` nach dem Pass minus davor): der
   Gürtel-Schritt hebt netto 2700–7400 Gate-Zellen über `hf` (`belt.parallel`,
   Migration und Stempel; dazu `belt.fixedStamp` 700–1800), die
   Auslass-Inzision senkt netto 1200–2600 wieder darunter, `braidPass` selbst
   hebt netto 350–670. Bei `braidPass` ist das neu Gehobene minus das unter den
   Spiegel Abgetragene, mit den Anteilen „neu über Spiegel“ der Tabellen also
   nicht direkt vergleichbar. Im Kanal der
   Abschnitte lagen 49 % der aktiven Zellen schon vor dem Pass über `hf`. Ob der
   Gürtel die Bänke danach wieder einebnet, misst der Lauf nicht; Abschnitte
   mit Gürtel-Lauf (≥ 50 % gedeckt) zeigen nicht weniger neue Bänke zwischen
   Fäden (0,6 % der Querschnitte gegen 0,2 %), und `braidPass` hebt dort mehr
   Zellen neu über den Spiegel (7,5 % gegen 3,2 %).

**Korrektur gegenüber der ersten Fassung (Review zu #313).** Die erste Fassung
zählte als „über Spiegel gehoben" jede Zelle, die nach dem Pass über `hf` lag
und gewachsen war, auch aufgestockte; dort standen 12–18 % je Schritt, 4717
Bänke und Bänke zwischen Fäden in 1,0 % der Querschnitte. Neu gehoben sind es
3–10 %, 1282 Bänke und 0,5 %. Zellen ohne Empfänger liefen dort als
„unverändert, Scour-Deckel 0" und in Fracht/Kapazität mit: daher stammten der
Median 1,02 auf flachen Strecken (jetzt 0,88) und die Aussage, auf flachen
Strecken sei ein Drittel der aktiven Zellen gegen Abtrag gesperrt. Richtig
ist: ein Drittel hat keinen Empfänger, gesperrt durch einen Deckel sind nur
wenige (unverändert 4 %). Die Richtung der Befunde bleibt: steil baut der
Pass mehr neue Bänke als flach, der Abstand ist sogar größer (2,7 % gegen
9,8 % statt 11,9 % gegen 17,7 %).

**Gegenprobe 100-Jahr-Schritt** (`RS_BRAID_DT=100`, 338 Abschnitte). Der Lauf
fährt bis zum Messschritt Schritte zu höchstens 1000 Jahren, also bis 19.900
neunzehnmal 1000 und einmal 900 Jahre (vor 50k und 100k entsprechend); das
Schrittraster und damit die Welt sind andere als im 1000-Jahr-Lauf (daher 338
statt 317 Abschnitte): Scour-Deckel 18 % statt 59 %, Bank-Deckel 0,8 % statt
15,2 %, kein Empfänger 17,7 %, unverändert 1 % der aktiven Zellen, neu über
Spiegel 7,77 % je Schritt, Mittelbänke im Median 1,45 m UNTER dem höheren
Nachbarn, neue Bank zwischen Fäden in 5 von 9385 Querschnitten (0,1 %; mit
aufgestockten 23, 0,2 %). Je 1000 Jahre gerechnet setzt der Pass dabei dreimal
so viel um (Ablagerung +5,6 statt +1,9 m). Das passt zum benannten
Schrittweiten-Rest des Scour-Deckels (AGENTS.md), belegt ihn aber nicht: der
gemessene Schritt folgt auf eine Geschichte aus Schritten bis 1000 Jahre in
einem anderen Raster, gemessen wird also eine andere Welt, und der Schritt muss
nicht repräsentativ sein; auch der Bank-Deckel greift kaum noch. Ein
Vergleich 10 × 100 gegen 1 × 1000 Jahre aus demselben Startzustand fehlt.

**Folgerung für Schritt 2.** Ein Energie-Gate, das `braidPass` nach ω
freischaltet, hat keinen Hebel: der Pass läuft auf den energiereichen Strecken
schon und hebt dort mehr Zellen neu über den Spiegel als auf flachen. Die
Korrektur ändert daran nichts; sie halbiert die Bänke zwischen Fäden, die der
Pass selbst baut (0,5 % der Querschnitte), und stützt damit dieselbe Lesart.
Was fehlt, ist der zweite Faden. Der Abfluss bleibt in einem 1–2 Zellen
breiten Band, eine Bank füllt eine Zelle davon, und daneben führt fast nie eine
zweite Rinne 15 % des Abflusses. Die Messung zeigt nicht, dass eine Bank
schmaler als eine Zelle sein müsste (die Bänke sind eine Zelle breit, nicht
schmaler), wohl aber, dass das aktive Band kaum Platz für zwei Fäden lässt.
Hebel kämen aus der seitlichen Aufteilung des Abflusses auf energiereichen
Strecken (MFD-Exponent, Breite des aktiven Bands) oder aus dem Gürtel-Stempel,
der dieselben Strecken jeden Schritt als Einzelgerinne prägt (#305, #306).
Nicht ausgeschlossen ist außerdem der Scour-Deckel (Befund 3), der begrenzt, wie
tief sich ein Faden neben einer Bank einschneidet. Das alles sind andere
Änderungen als das Gate aus #304.

**Grenzen.** Ein gemessener Schritt je Welt, also eine Momentaufnahme. Ob die
Bänke den nächsten Abflusslauf überstehen (neues `areaMFD` um die Bank herum),
misst der Lauf nicht; dafür steht die #289-Messung am Schrittende (Fadenzahl-
Index), und die findet keinen verzweigten Abschnitt. Der Haken zählt die Gate-
Zellen über `hf` nach jedem Pass über die ganze Insel, nicht nur in den
Abschnitten. Den Randfall an der Schwelle gedeckelter Becken (Scour-Deckel aus
schon besuchten Nachbarn) bildet der Lauf nicht nach; er rechnet dort den
Deckel aus den Höhen vor dem Pass.

## Entscheidung Wächter

Noch keiner. Die Messung zeigt einen fehlenden Mechanismus (keine Verzweigung,
Gefälle trennt Mäander nicht), keinen Stand, den ein Wächter halten
sollte. Ein Wächter wird sinnvoll, sobald ein Physik-Issue das Muster an den
richtigen Ort bringt; dann prüft er die Richtung (AUC ω_v > 0,5 für verzweigt,
P(S mäandrierend < S gerade) deutlich über 0,5; der Median allein erfüllt das
heute schon zufällig). Folge-Issues: #304 (Energie-Gate für `braidPass`,
Gefälle × Abfluss statt nur `areaMFD`), #305 (Mäander-Mobilität,
`meanderFlatSlope`) und #306 (Bankvoll-Profil, `meanderBeltDepthPerWidth`) im
festgelegten Maßstab.
