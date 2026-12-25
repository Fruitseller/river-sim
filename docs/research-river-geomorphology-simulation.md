# Recherche: Flussmuster und Fluss-Simulation

Stand 2026-12-05. Literaturrecherche mit GLM 5.3. Fünf Kernquellen sind gegengeprüft
(Abschnitt „Prüfstand"), dazu alle Aussagen über das Repo. Themen: Flussmuster, Avulsion,
Deltas, LEM-Numerik.

## Prüfstand

| Quelle | Befund |
| --- | --- |
| Finotello et al. 2024, Nat. Commun. 15:1968, [doi:10.1038/s41467-024-46292-x](https://doi.org/10.1038/s41467-024-46292-x) | geprüft: Vegetation erhöht den Krümmungs-Migrations-Koeffizienten bei kleiner Krümmung, der Effekt verschwindet in kurvigen Bögen; Vegetation bremst die Migration; Sinuosität korreliert mit Vegetation, Kausalität offen. Einzelzahlen (Schwelle C ≈ 0,3, 26 % der bewachsenen Bögen mit χ > 2) nur aus der Recherche, nicht nachgelesen. |
| Braun & Deal 2023, JGR Earth Surface, [doi:10.1029/2023JF007140](https://doi.org/10.1029/2023JF007140) | geprüft: implizites O(n)-Verfahren für Stream-Power mit Abfluss-Schwelle. |
| Braun & Willett 2013 (FastScape) | Das Paper steht in *Geomorphology* 180–181, nicht in JGR; der Link der Recherche war falsch. |
| „Amazon 2025, Science Advances" (Auen-Neigung steuert Hals- vs. Chute-Cutoff) | als Zeitschriftenartikel nicht auffindbar; nur ein Konferenz-Abstract ([CSDMS 2026, Y. Li](https://csdms.colorado.edu/wiki/2026_CSDMS_meeting-057)). Nicht begutachtet, deshalb kein Issue daraus. |
| Paris et al. 2023, ACM TOG 42(6), [doi:10.1145/3618350](https://doi.org/10.1145/3618350) | geprüft: Mäander als Migrationsgleichung auf einem Flussgraphen, Cutoffs und Avulsion, interaktiv. |

Repo-Abgleich: `meanderCohesion` liest das Auwald-veg schon lokal im Uferstreifen
(`Config.swift`, bei `meanderCohesion`), nicht global; `ribbonCurvatureWidthFactor` ist
ein Render-Wert (`WaterRender`), keine Sim-Größe. Die Recherche hatte beides
anders dargestellt.

## 1. Was das Flussmuster bestimmt

- **Abfluss und Gefälle reichen nicht.** Leopold & Wolman (1957, [USGS PP 282-B](https://pubs.usgs.gov/publication/pp282B)):
  bei gleichem Abfluss mäandrieren Flüsse bei kleinerem Gefälle als verzweigte, Trennlinie
  der Form S ∝ Q^−0,44 (Koeffizienten je nach Quelle verschieden). Carson (1984) zeigt,
  dass diese Linie eher Kies von Sand trennt.
- **Heutige Vorhersager** nehmen drei Größen: spezifische Strömungsleistung
  ω = ρgQS/W, Bettmaterial und Uferfestigkeit. Kleinhans & van den Berg (2011,
  [ESPL, doi:10.1002/esp.2090](https://onlinelibrary.wiley.com/doi/10.1002/esp.2090)):
  ω gegen Korngröße plus Bar-Modus (Zahl gleichzeitig wachsender Bänke aus
  Breite/Tiefe und Shields-Zahl). Eaton, Millar & Davidson (2010) und
  Candel et al. (2020, [Prog. Phys. Geogr.](https://journals.sagepub.com/doi/10.1177/0309133320948831))
  bestätigen: Uferfestigkeit (Vegetation) verschiebt die Grenzen.
- **Bar-Theorie** (Parker 1976, JFM 76): ein Bar-Modus → Mäander, mehrere → Verzweigung.
- **Sedimentzufuhr** schiebt Gebirgsflüsse über die Verzweigungsschwelle (Mueller et al. 2014, JGR-ES).

Für die Sim: Die Hebel stehen schon da (`braidPass`, `meanderCohesion`, `flowWeight`).
Ob das Muster an der richtigen Stelle entsteht, misst `docs/river-pattern-measurements.md`.

## 2. Hydraulische Geometrie und Mäanderform

- Leopold & Maddock (1953, [USGS PP 252](https://pubs.usgs.gov/pp/0252/report.pdf)):
  W ∝ Q^0,5, D ∝ Q^0,4, V ∝ Q^0,1 stromab; real streut der Breiten-Exponent 0,35–0,65.
- Einzelne Arme verzweigter Flüsse folgen derselben Breiten-Abfluss-Beziehung wie
  Einzelgerinne (Gaurav et al. 2017), passt zu `ribbonHalfWidthCells` ∝ √Abfluss.
- Mäander-Wellenlänge λ ≈ 10,9 · W^1,01, also rund 10–14 W (Leopold & Wolman 1960, „River meanders", GSA Bulletin 71; nur aus der Literatur übernommen, nicht im Prüfstand nachgelesen). Finotello 2024: alle
  Formmaße skalieren etwa linear mit W.
- Migration wächst mit der breiten-normierten Krümmung und sättigt bei hoher Krümmung
  (Finotello 2024; Sylvester et al. 2019, [Geology](https://doi.org/10.1130/G45608.1)).
- Vegetation bremst die Migration (Finotello 2024; Ielpi et al. 2022, Nat. Rev. Earth Environ.).
- Hals-Cutoffs dominieren die Umarbeitung des Gürtels, die Verweildauer ist langschwänzig
  (Ielpi et al. 2023, GRL).

## 3. Anastomose, Avulsion, Deltas

- **Anastomosierende Flüsse** (Nanson & Knighton 1996, ESPL 21; Makaske 2001): mehrere
  stabile Arme um bewachsene Inseln, entstehen durch Avulsion bei kleinem Gefälle und
  kohäsiven Ufern, nicht durch Bankdynamik wie Braiding. In der Sim also nicht aus
  `braidPass`, sondern aus einem Auen-/Avulsions-Mechanismus. Der frühere
  Auen-Pass `floodplainAggradation` war keiner davon (per-Zell-Aggradation ohne
  Superelevation und Laufwechsel). Er machte die Aue 2,7-mal so zerklüftet und ist mit
  Issue #251 entfernt (ein Stand mit dem Code: `8cfec84c`). Die Aue baut seit #174 der
  Mäandergürtel.
- **Avulsion**: Aufhöhung des Gerinnes über die Aue (Superelevation) löst den
  Laufwechsel aus (Jerolmack & Paola 2007, „Complexity in a cellular model of river avulsion", Geomorphology 91). Auf Deltas sitzt der Avulsionsknoten
  etwa eine Backwater-Länge L_b = H/S oberhalb der Küste (Ganti et al. 2014, GRL;
  Chadwick et al. 2019, [GRL](https://agupubs.onlinelibrary.wiley.com/doi/full/10.1029/2019GL082491)).
- **Deltas**: Galloway-Dreieck Fluss/Welle/Gezeiten, seit Paniagua-Arroyave et al. 2024
  ([PMC11592887](https://pmc.ncbi.nlm.nih.gov/articles/PMC11592887/)) mit Zahlen.
  DeltaRCM (Liang et al. 2015, ESurf 3) bzw. pyDeltaRCM (Moodie et al. 2021,
  [JOSS](https://joss.theoj.org/papers/10.21105/joss.03398),
  [GitHub](https://github.com/DeltaRCM/pyDeltaRCM)): Wasser und Sediment als gewichtete
  Random-Walk-Pakete, Verteilerarme und Lob-Wechsel entstehen von selbst.

## 4. Simulationsmodelle

| Modell | Kern | Übertragbar auf 720², dt bis 200 J.? |
| --- | --- | --- |
| FastScape (Braun & Willett 2013), Braun & Deal 2023 | implizite O(n)-Lösung der Stream-Power-Gleichung, auch mit Schwelle | ja; `outletIncision` löst bereits implizit in Empfänger-Reihenfolge |
| SPACE (Shobe et al. 2017, [GMD](https://gmd.copernicus.org/articles/10/4577/2017/)) | Alluvialschicht + Fels, Erosion und Transport gekoppelt | teilweise (Testpfad `transportLimited` ist verwandt) |
| Howard & Knutson 1984, MeanderPy ([GitHub](https://github.com/zsylvester/meanderpy)) | Migration als gewichtete Summe stromauf liegender Krümmung | ja, so arbeitet `Meander.swift` |
| Ikeda, Parker & Sawai 1981 | Ufererosion aus der stromauf gewichteten Krümmung | ja, in `Meander.swift` |
| Murray & Paola 1994 | zelluläres Braiding | ja, Vorbild von `braidPass` |
| Nicholas 2013 (ESPL 38) | ein Modell für gerade, mäandrierende und verzweigte Läufe, je nach Zufuhr, Uferfestigkeit und Abfluss | nur der Gedanke: Regime je Abschnitt statt getrennter Welten |
| MFD nach Freeman 1991 / Quinn 1991, D-∞ nach Tarboton 1997 | Abfluss auf mehrere Empfänger | Freeman/Quinn läuft als `areaMFD`; D-∞ wäre nur etwas glatter, nicht gebaut |
| DeltaRCM | Paket-Routing an der Mündung | ja, mit Paketzahl ∝ dt |
| CAESAR-Lisflood, 2D-Flachwasser | Flachwasser-Gleichungen | nein, s. u. |

Vollständige Angaben zu den Verfahren, die der Sim-Kern nutzt oder verworfen hat:

- Fließrichtung: Freeman 1991 (Computers & Geosciences 17:413–422; MFD-Gewichte, empfiehlt
  p = 1,1), Holmgren 1994 (Hydrol. Processes 8:327–334; p ≈ 4–6 für dendritische Läufe), Quinn
  et al. 1991 (Hydrol. Processes 5:59–79), Tarboton 1997 (Water Resour. Res. 33(2):309–319; D-∞,
  nicht gebaut), Barnes et al. 2014 (Computers & Geosciences; Priority-Flood).
- Braiding und Mäander: Murray & Paola 1994 (Nature 371:54–57; `braidPass`) und 1997 (Earth Surf.
  Process. Landforms 22:1001–1025), Ikeda et al. 1981 (J. Fluid Mech. 112:363–377), Howard &
  Knutson 1984 (Water Resour. Res. 20:1659–1667), Nicholas 2013 (Earth Surf. Process. Landforms
  38:1187–1196).

**Warum keine Flachwasser-Gleichungen im Sim-Kern** (nachgerechnet): explizit gilt
dt ≤ dx / (|u| + √(gh)). Mit dx = 156 m, h = 5 m, u = 2 m/s ist dt ≤ 17 s; ein Schritt
von 200 Jahren (6,3·10⁹ s) bräuchte rund 3,7·10⁸ Teilschritte. Implizite Löser lösen
weiter die Zeitskala von Hochwasserwellen auf. Möglich bleibt eine stationäre Näherung
(Normalabfluss je Zelle), wie sie D8/MFD heute schon darstellen.

**dt-Invarianz:** Zwei Dinge, die man nicht verwechseln darf. Die implizite
FastScape-Lösung (Braun & Willett 2013) hebt die Stabilitätsgrenze des
Stream-Power-Schritts auf; das Abflussnetz bestimmt sie aber auch nur einmal je Schritt,
ist also genauso gesplittet. Der benannte Rest „Operator-Splitting-Drift" (Issue #275)
ist, dass die Tropfen `dt·Rate`-fach gegen ein veraltetes Abflussfeld laufen; ein
impliziter Solver hilft dagegen nicht. Abhilfe bleibt (`dt-invariance-measurements.md` § 5):
Tropfen eines großen Schritts in Teilchargen mit zwischenzeitlichem `computeFlow`.

## 5. Abgeleitete Vorschläge

| Vorschlag | Aufwand | Stand |
| --- | --- | --- |
| Flussmuster-Kennzahlen je Abschnitt (ω, Breite/Tiefe, Musterklasse) als headless Messlauf | klein–mittel | #289 |
| Mäanderform gegen Felddaten (λ/W, Sinuosität, Krümmungsverteilung) | klein | #290 |
| Krümmungs-Sättigung und Vegetations-Koeffizient der Migration | mittel, verschiebt Kalibrierung | #291, nach der Formmessung |
| Delta-Verteilerarme über Paket-Routing (DeltaRCM-artig) | groß | #292 |
| Teilchargen gegen die Splitting-Drift | mittel | Kommentar an #275 |
| Anastomose über Avulsion in kohäsiven Auen | groß, Forschung | Kommentar an #251 |
| Cutoff-Typ aus der Auen-Neigung | – | verworfen, Quelle unbegutachtet |
