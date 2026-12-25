# river-sim: Stand, Roadmap und offene Punkte

Kern ist eine **Simulation** (Zeit vergeht → Erosion/Tektonik/Sediment formen die Welt),
kein Generator. Architektur und Grundentscheidungen: `PLAN.md`.

Das Spiel ist `riversim` in Rust (`experiments/river-renderer`, Issue #344). Der letzte
Stand mit Godot ist Commit `e6439904`. Messreihen in `docs/`, die Godot, `RS_*`-Schalter oder
`game/` nennen, sind Protokolle ihres Stands und bleiben so stehen.

Ziel-Look: https://nickmcd.me/2020/04/15/procedural-hydrology/ mit feinen dendritischen
Erosions-Rinnen, grauem Fels, moosgrünen Tälern, weißen Gipfeln und dezent türkisem Wasser.
Den Verhaltens-Abgleich mit dieser Referenz hält `docs/nickmcd-behavior-verification.md`
fest, die Bildvorlagen liegen in `docs/references/zielbild/`.

## Aktueller Stand (Kurzfassung)

- **Spiel:** Version `v0.0.5` ist die erste reguläre App für macOS auf Apple Silicon. Sechs
  Werkzeuge, Zeitraffer mit 10, 30 und 60 Jahren je Sekunde, Zeitsprünge bis 100.000 Jahre
  mit Abbruch, Speichern und Laden, drei Ansichten, freier Flug, Lichtstimmungen
  (`experiments/river-renderer/crates/game/README.md`). Im Zeitraffer rechnet die
  Simulation voraus, und das Bild gleitet von Weltstand zu Weltstand.
- **Renderer:** Gelände, Bett, Wasser, Pflanzen und Licht entstehen aus denselben
  Weltfeldern (`experiments/river-renderer/docs/ARCHITECTURE.md`). Flüsse und Deltas baut
  `crates/scene` aus den Zentrumslinien und dem Abfluss der Simulation. Von `SimRender`
  liest das Spiel Farben, Bodenbedeckung, Waldmaske, Schutzmaske, Sedimentfahnen, die
  Abflussdichte (`flow`, lichtet den Wald in Rutschbahnen) und vom Wasserfeld nur den
  See-Kanal.
- **Großform (#174, Paket A):** `generate()` legt die Grate entlang EINES Gebirgskamms mit
  Seitenästen an (`RangeSkeleton`, `Landform.swift`); daneben Hügelland, zur
  Küste eine Ebene, zwei bis vier Täler vom Kamm zum Meer, die Tektonik nur im
  Gebirgsgürtel, kein Land am Gitterrand. Abnahmepunkte 1–4 auf allen
  Matrix-Seeds erfüllt (`docs/zielbild-measurements.md`, Wächter
  `ZielbildLandformTests`). Mechanik-Wächter mit Testaufbau auf der alten Welt
  pinnen `calibrationRangeLandform`.
- **Deltas (#174, Punkt 26):** `Terrain.deltaDeposit` legt den Abtrag der
  Stream-Power-Inzision als Baum aus tropfenförmigen Mündungsbarren vor die Mündung
  (`docs/zielbild-measurements.md` § Delta). Die aktive Mündung wandert je 1000 Jahre bei
  einem Drittel der großen Flüsse um 10–50 Zellen. Verlassene Lappen bleiben als
  Delta-Ebene liegen, das Neuland wächst also weiter (Seed 1337 rund 410 Zellen je
  1000 Jahre, Wellen nehmen ~18 % zurück). In Jahr 20.000 sind die Deltas deshalb noch
  kleiner als das reife Delta der Vorlage B.
- **Erosion:** Droplet-Hydraulik (`Hydraulic.swift`, Lague/nickmcd) legt die
  feine Textur, Flächen-Stream-Power (`outletIncision`) trägt die Makro-Täler, lineare
  Hangdiffusion (`hillslopeDiffusion`) rundet die Grate, die Pre-Erosion der Generierung
  kommt von runevision (`ErosionFilter.swift`). Die Reihenfolge der Pässe folgt der
  LEM-Konvention. Das **vollständige** `step()`-Diagramm mit der Begründung je
  Einhängepunkt steht in `AGENTS.md` § SimCore-Aufbau, dort mitziehen, wenn ein Pass
  dazukommt.
- **Alterung statt Regler:** die Tektonik ist eine **abklingende Hebung**
  `U(t) = U_floor + (U₀−U_floor)·e^(−t/τ)` (post-orogener Zerfall) — zusammen mit
  der linearen Hangdiffusion ergibt das „jung spitz → alt rund" statt eines ewig
  jungen Gleichgewichts. `isoHighClamp` verhindert, dass die Rest-Hebung die
  höchsten Grate erneut anhebt. Der **Relief-Servo** ist nur noch Untergrenze
  gegen echtes Einebnen (`reliefTarget = 0.05`, springt im 200k-Fenster nie an);
  sein Regelsignal ist `landReliefRobust()` (95. Perzentil − Median der
  Landhöhen), nicht `landRelief()` = max − min: letzteres hing an einer einzigen
  Extremzelle (Nadelgipfel/Sculpt-Strich steuerte die Hebung der ganzen Insel).
  Alterungs-Kennzahl ist `ridgeCurvature()` (∇²z auf Gratzellen).
- **Hydrologie:** Priority-Flood + D8 für Erosion, MFD (Freeman/Quinn) für Render und
  Braiding, EWMA-geglättete Stream-Map, Pool-Kopplung (Descend→Flood→Drain),
  Becken-Breach bei der Generierung (Becken entwässern zum Meer).
  **Becken-Wasserhaushalt (Issue #11):** ein geschlossenes Becken läuft nicht mehr
  zwangsläufig bis zur Sill voll — Zufluss (der niederschlagsgewichtete Abfluss
  aus #9/#10) gegen Verdunstung über der Seefläche deckelt den Spiegel
  (`capEndorheicBasins`, κ = `endorheicEvapRatio` = Verhältnis
  Einzugsgebiet:Seefläche). Verdunstungs-limitierte Becken sind TERMINAL (kein
  Sill-Abfluss, keine Auslass-Inzision), ihr trockengefallener Boden salzt ein
  (`saltCrust` → helle Playa im Rendering).
- **Flüsse:** Mäander als persistente Lagrange-Zentrumslinie (`Meander.swift`, Migration
  ∝ Krümmung × Abfluss, Cutoff → Altarm, Sinuositäts-Deckel), Breite ∝ √Abfluss
  (Leopold/Maddock), Braiding nach Murray & Paola (`braidPass`).
- **Abgeleitete Wasserflächen in `SimRender`:** `RiverRibbonRenderer` baut die Bänder um die
  Zentrumslinien, `WaterFieldRenderer` das Rasterwasser. Das Spiel zeichnet beide nicht. Es
  braucht sie, weil Schutz- und Waldmaske an der Deckung der Bänder hängen und die Synthese
  der Höhen den See-Kanal liest. Der See-Kanal trägt keine Tiefe, sondern das
  Sichtbarkeits-GATE: Kleine Wasserflächen blenden über 12 → 24 Zellen ein (Issue #32,
  `docs/lake-shore-contour-measurements.md`). Gestempelt wird die Deckung mit der
  tatsächlich gebauten Halbbreite, als Strecke zwischen zwei Stützpunkten, sonst meldet das
  Band an engen Schlingen Wasser, wo keines liegt.
- **Karte:** n = 720 bei worldSize 112,4789 (cellSize ≈ 0.156 — Auflösung und
  Weltgröße immer ZUSAMMEN ändern, sonst brechen alle per-Zell-Kalibrierungen).
  Vorher 832/130; gesenkt für Rechenzeit (63,6 → 47,6 ms/Schritt, Insel 74,9 %
  der Fläche, cellSize unverändert). Messreihe und die beiden Folgeänderungen
  (`lakeLevelResponseYears`, `world`-Pin in den Testkonfigs) im Config-Logbuch.
  Ältere Messwerte in diesem Dokument, die „n = 832" nennen, sind Protokolle
  ihres Stands und bleiben so stehen.
- **Vegetation:** `veg` (Dichte 0..1, τ=250a) + Klassen `vegClass` (kahl/Gras/Wald/
  Auwald, aus veg + Flussnähe + Makro-Steigung; Flussnähe aus dem D8-Netz `area`,
  nicht aus `areaMFD` — die Klassen gehen über `vegDamp` in die Erosion).
  Gehölz (Wald wie Auwald) sitzt am UFER, nicht im BETT: die Wasserlauf-Zellen
  selbst bleiben Gras (sonst panzert die Wurzel-Kohäsion den Talboden —
  s. Braiding unten).
  Klassen gewichten die 0.6-Erosions-
  Dämpfung (Gras 1.0 = Alt-Verhalten, Wald 1.1, Auwald 1.3), Auwald bremst die
  Mäander-Migration (`meanderCohesion`). Störung: Flood-Kill (τ_kill=20a) +
  Ufer-Kill (Mäander-Bett → veg=0); Regrünung per Sukzessions-Samen-Druck
  (Dispersal-Radius 2, nur bewohnbare Standorte). Wo im Bild Wald steht, sagt die
  Waldmaske (`SimRender.ForestCanopyMask`, Kalibrierung `SimCore.CanopyRender`): nur dichte
  Vegetation, 9–22 % des Landes (#168). Sie hat ein Gedächtnis in Sim-Jahren (#167): Wald
  weicht Wasser sofort und wächst über `CanopyRender.regrowYears` (800 J.) nach, wandernde
  Mäander hinterlassen also einen offenen Auengürtel statt springender Waldflecken.
- **Speichern/Laden (Issue #8):** eine Welt geht vollständig in EINE versionierte
  Binärdatei (`WorldSnapshot.swift`) — das ganze Zustands-Inventar
  (`TerrainState`, ~25 Felder à n²) plus Mäander-Zentrumslinien/Altarme, Seed und
  **Config**. Abnahme-Invariante ist Bit-Determinismus: geladen weiterlaufen ==
  durchgehend simuliert (`WorldSnapshotTests`). Ratenbegrenzte Zustände
  (`waterLevel`, `lakeBalance`) reisen mit, damit die Seespiegel nach dem Laden
  nicht einschwingen. Ältere Formatversionen werden abgelehnt, nicht
  interpretiert; geschrieben wird atomar. Details: `docs/world-save-format.md`.
- **Spieler-Eingriffe als Störung (Issue #26):** ein Pinselstrich setzt auf den
  betroffenen Zellen einen abklingenden **Störungsgrad** (`Terrain.disturb`,
  τ = 1200 J.). Damit fällt der Zustand weg, der an der ALTEN Topografie hing
  (Vegetation, Stream-Map-EWMA, Mäanderlinien/Altarme), das Vegetations-Ziel bleibt
  über das Fenster gedrückt (Sukzession statt Sofort-Wald), die Pfützen-Verlandung ist
  ausgesetzt, und ein **Regenerations-Budget** (`regenPending`) trägt Setzung/Rebound des
  bewegten Materials (35 %, differentielle Kompaktion → die begrabene Struktur schlägt
  gedämpft durch) plus ein kleines fBm-Mikro-Relief über das Fenster ein.
  Der SOFORT-Effekt des Werkzeugs bleibt exakt (die flache Fläche ist flach);
  ohne Eingriff läuft alles bit-identisch wie vorher.
  Messreihen: `docs/flatten-regeneration-measurements.md`.

## Offene Punkte

**Spiel und Renderer (#344).** Offen nach `v0.0.5`:
- **Pinsel im Zeitraffer.** Die Simulation ist dem Bild voraus, bei 60 Jahren je Sekunde um
  rund 340 bis 430 Jahre. Ein Strich kann deshalb neben dem sichtbaren Fluss landen.
- **Flüsse im Übergang zweier Weltstände:** letzte Abrisse an Seitenarmen und Bächen (#364).
- **Zurückgestellte Review-Befunde:** #359.
- **Wächter „kein Wald im sichtbaren Wasser" fehlt in Rust.** `CanopyWaterline`
  (`CanopyTests`) misst die Waldmaske gegen die Bänder aus SimRender. Das Spiel zeichnet sein
  Wasser aus `crates/scene/src/channel` und hält Bäume in `site.wgsl` davon ab; geprüft ist nur
  das Meer (`plants_follow_the_lift`), Flüsse und Seen nicht.
- **Es fehlen** Diagnose-Kennzahlen, Warnung bei ungültigen Höhen, Δ-Karte mit Referenzpunkt,
  wählbare Qualitätsstufen, die Eingabe eines Seeds und die freie Wahl der
  Spielstand-Datei (`experiments/river-renderer/docs/LIVE_PLAN.md` § 4). Den Seed setzt
  bisher nur `riversim --seed`.
- **Bild:** Wasserfälle und Schnellen wirken ganz nah fleckig, an Steilwänden ist die
  Felstextur gestreckt. Die Grenzen von Wasser, Fels-Verschiebung und Vegetation nennt
  `experiments/river-renderer/README.md` § Offene Punkte.
- **Abnahme am Bild** durch den Eigner: der Bogen aus #174 und das Ziel „2+" aus #341 sind
  für das Rust-Bild nicht bewertet.

**Mäandergürtel (#174, Paket B), kalibriert.**
`meanderBelt` (Produktion) ersetzt Migration + Ufer-Stempel: Breite als Sim-Größe,
Howard–Knutson mit implizitem Lokalterm, Stromab-Anteil und Störquelle,
asymmetrisches Bett (Kolk außen, Gleithang innen), Gleithang-Bank auf bankfull
mit `barAge`, Chute-Cutoff, Hauptstamm-Trasse und angeschlossene Zubringer; im
Gürtelbett tragen die Tropfen nicht ab. Die Aue entsteht aus der lateralen
Planation; der damals geparkte Auen-Pass `floodplainAggradation` ist seit
Issue #251 entfernt. Abnahme der Punkte 9–13 im Zeitmittel je Seed (Jahr
10.000–20.000 und 50.000–100.000): auf den Matrix-Seeds 28 von 30 erfüllt
(Sinuosität 1,63–1,85, Asymmetrie 2,35–3,67, sichtbare junge Altarme
3,2–11,2); offen Gürtel/Amplitude Seed 20 im ersten Fenster (2,6) und λ
Seed 42 im zweiten (8,3, kaum messbar), beides Realisierungs-Streuung (auf
24 Seeds 182 von 240 Punkten). Wassergefüllt sind davon 1,0–3,6 (das
Tiefland fällt 3–5 Kanaltiefen je Kanalbreite). Stand und Befunde in `docs/zielbild-measurements.md`
§ Paket B — Zeitmittel-Abnahme.

**Gürtel ↔ Entwässerung gekoppelt (#187, Ansatz Avulsion).** Die Hack-Abschnitte
des D8-Netzes tragen die wandernden Linien und deren Abfluss. Die Prüfung
läuft nun alle 1000 Sim-Jahre mit gespeichertem Übertrag statt bei jedem
Aufruf; die Avulsion liest die gemeinsame Exponentialrate. Die Profil-
Relaxation der flachen Abschnitte liegt hälftig vor und nach den übrigen
Gelände-Pässen. Das beseitigt die zusätzlichen Begradigungs-Gelegenheiten
im Zeitraffer und vermindert den Profilverlust im Sprung. Neu gemessene
24-Seed-Abnahme: dt 100 von 165 auf 223/240, dt 1000 von 201 auf 209/240;
dt 15 auf den Matrix-Seeds im ersten Fenster von 10 auf 15/15.
**Offen bleibt die strenge dt-Gleichheit (#278):** späte Sinuosität 1,67 gegen 1,53,
Gürtel/Amplitude 14,97 gegen 13,62 (dt 100/1000); beide Abweichungen sind im
gepaarten Ensemble gerichtet. Die Matrix erreicht dt 100 und 1000 je 28/30,
nicht die historischen 29/30. Durchgehende Rasterprofile verbesserten die
Form, überschritten aber das Laufzeitbudget deutlich. Pflicht-Wächter für
den Kopplungstakt, Snapshot-Version 10 und Messreihen mit verworfenen Varianten:
`docs/zielbild-measurements.md` § Gürtel im Zeitraffer (dt 15/100/1000).

**Kopplungstakt des Gürtels im Bild (Punkt 50 aus #174).** Die Kopplung
Gürtel ↔ D8 setzt im 1000-Jahr-Takt alle Läufe zugleich neu. Die Physik bleibt so. Im Bild
fangen Uhren in Sim-Jahren den Ruck ab: `RiverChannel.born` nennt das Geburtsjahr je Knoten
(`sim_meander_born`), Wald weicht ohne Wasser über 60 J. (`docs/zielbild-measurements.md`
§ Übergänge im Zeitraffer), und der Renderer lässt Flüsse wandern und verlassene Betten
offen, bis das neue trägt (#361, Rest in #364). Das Bett selbst gräbt die Sim mit
τ = 10 J. ein. Zwischen zwei Kopplungen verlässt der D8-Lauf stellenweise die
Zentrumslinien (ebenda § Durchgehende Flüsse).

**Stream-Map auf der neuen Großform.** Sie trackt die großen Läufe schlechter als auf der
alten Form (Rest-Lücken im Oberlauf). Der Hauptlauf steht am Breiten-Deckel; ihn anzuheben
wäre Physik und hängt am Bankvoll-Profil (#306). Messreihe:
`docs/river-belt-render-measurements.md`.

**Seed 1337 war ein See-Ausreißer (Aug 2026, offen: Entscheidung).**
Der Default-Seed (`RenderContract.defaultSeed`) erzeugte mit der alten Großform die mit
Abstand nasseste Welt: 16,6 % sichtbar nasse Landzellen nach 20.000 Jahren, größter See
46.853 Zellen, gegen 0,35–6,2 % und höchstens 5.755 Zellen auf den Seeds 7, 99, 2024 und
4242 (n = 832, Produktions-Config). Ein Riesenbecken fing sie ab, es war KEINE
Fehlkalibrierung. Der Physik-Hebel dagegen ist gemessen und verworfen
(`SimConfig.outletErode` ×1.4 senkte den Seeanteil bei 20k praktisch nicht und kostete
Kanalzellen und Relief). Die Großform aus #174 hat das Becken nicht mehr. Offen ist die
Nachmessung darauf und die PRODUKT-Entscheidung, ob 1337 der Default-Seed bleibt (die Tests
pinnen ihre Seeds selbst).

**Braiding-Kalibrierung (behoben, weiter beobachten):**
Die Kapazität des Murray-&-Paola-`braidPass` wurde auf `5e-6` gesenkt. Damit
lagern überlastete, flache Reaches wieder Bänke ab. `testBraidingBuildsBars`
misst seit Aug 2026 MULTI-SEED: die Einzel-Seed-Zählung flippte unter jeder
kleinen Physik-Störung (gemessen 9v3 → 2v4 durch das Verlandungs-Gate).

Nach dem Vegetations-Merge (PR #1) war der Wächter rot (Inseln an=7 vs. aus=14).
Headless-Diagnose (12 Seeds, an/aus): der Pass war NICHT schwächer geworden
(Braiding-Arm 36 → 37 Inseln), der KONTROLLARM ohne Braiding sammelte
Fehlalarme (19 → 31), obwohl dort nie ein Bänke-Pass läuft. Ursache: die
Auwald-Klasse landete auch auf den Wasserlauf-Zellen SELBST, womit die
kohäsivste Erosions-Dämpfung (1.3) auf Gerinne und Talboden lag — der Talboden
panzerte sich, stehen gebliebene Knubbel im breiten MFD-Lauf zählten als
„Insel". Korrektur in `updateVegClass`: GEHÖLZ (Wald wie Auwald) ist Ufer-,
keine Bett-Klasse — Bett-Zellen bleiben Gras (Faktor 1.0 = exakt die
Vor-Merge-Dämpfung), dieselbe Doktrin wie der Bett-Kill in `meanderStamp`.
Nur Auwald auszuschließen reichte nicht: dichte Bett-Zellen fielen dann auf
Wald (1.1) und blieben teil-gepanzert (an 79 vs. aus 50, Seeds 6:3 — ein Flip
von der Kante); erst die vollständige Entpanzerung gibt klaren Abstand.
Verworfen (gemessen): die Klassen-Dämpfung im `braidPass` selbst zurückzunehmen
— das machte den Kontrast SCHLECHTER (an 7→5 bei aus 14) und hätte einen realen
Effekt gelöscht (Ufer-Vegetation stabilisiert Bänke, Tal & Paola 2007).

Der ehemals offene Punkt „Bank-Fläche als robustere Metrik" ist damit erledigt:
der Wächter misst Bank-FLÄCHE über 16 Seeds und fordert zusätzlich einen
Mindestabstand von 3 Seeds (an 160 vs. aus 81 = 1.98×, Seeds dafür 9 /
dagegen 3, Inseln 62 vs. 33, Splits 3352 vs. 3059, ~33 s). Am Regressions-Stand
trennte die Insel-ZAHL nur 1.19×, die Fläche 1.77× — eine echte Mittelbank ist
mehrzellig, ein Ufer-Knubbel ein bis zwei Zellen. Optional weiter offen:
Splits pro Trunk-Länge als zusätzliche Metrik.

**Terrain-Alterung — ERLEDIGT (Aug 2026, Issue #13):** Die Landschaft altert
jetzt von selbst, statt von einem Regler auf dem jungen Zustand gehalten zu
werden. Belegtabellen: `docs/terrain-aging-measurements.md`, Kalibrier-Logbuch:
`Config.swift` bei `upliftDecayStartPer100y`, Wächter: `TerrainAging`.
- **Abklingende Hebung** `U(t) = U_floor + (U₀−U_floor)·e^(−t/τ)` mit
  U₀ = 0.0008, U_floor = 0.00008, τ = 40.000 J. ersetzt den Servo als
  Haupt-Tektonik. `step()` integriert U(t) über den Schritt geschlossen →
  framerate-unabhängig.
- **Die offene Entscheidung ist getroffen: Start am Orogenese-Höhepunkt.** Die
  Generierung liefert den fertigen scharfen Gebirgszustand, es gibt keine
  Aufbauphase — U(t) klingt ab t=0 ab, also gibt es per Konstruktion keinen
  Wachstums-Puls. Gegenprobe gemessen: U₀ = 0.006 hebt maxH 0.6836 → 0.7647 und
  meanLand +18 % (= „Berge wachsen", verworfen), U₀ = 0.003 dreht ab 20k wieder
  hoch (verworfen). Bei U₀ = 0.0008 ist der maxH-Spitzenwert des Laufs über alle
  5 gemessenen Seeds exakt der Startwert.
- **Relief-Servo ist nur noch UNTERGRENZE** (`reliefTarget` 0.20 → 0.05): mit
  dem alten Ziel lief er in JEDEM Schritt und löschte die Alterung komplett
  (Relief bei 200k 0.4961 statt 0.3359). Bei 0.05 springt er im normalen
  100k/200k-Fenster nie an und fängt nur noch echte Peneplanation ab.
- **`isoHighClamp` (0.90) bleibt** — testweise auf 10 (praktisch aus) gemessen:
  der Gipfel wächst dann zwischen 20k und 60k wieder (0.6334 → 0.6426) und das
  Relief plateaut bei ~0.49 statt zu altern. Seine Rolle hat sich geändert: nicht
  mehr Runaway-Deckel, sondern Bremse gegen erneutes Anheben der höchsten Grate.
- **Diagnose-Kennzahl `Terrain.ridgeCurvature()`** (mittleres ∇²z auf
  Gratzellen, negativ = spitz, gegen 0 = rund) gebaut. Sie trennt „jung spitz" von „alt rund" objektiv: n=832 über 100k
  neu −0.0508 → −0.0389 (rundet monoton), alt −0.0517 → −0.0476 mit Umkehr ab
  40k. Noch offen: die hypsometrische Kurve als zweite Alterungs-Kennzahl.

**Niederschlagsgewichteter Abfluss — ERLEDIGT (Issue #9 Mechanik, Issue #10
Kalibrierung, Aug 2026):** `SimConfig.rainWeightedFlow` ist **an** und gewichtet
die Akkumulation beider Netze (`Terrain.seedFlowAccumulator`, D8 und MFD nach
derselben Regel — die Rollentrennung bleibt) sowie die Erosions-Tropfen
(`Hydraulic.spawnPosition`, Ablehnungs-Stichprobe). Aus `area` wird Abfluss statt
Fläche. Messreihe: `docs/rain-weighted-flow-measurements.md`; Wächter:
`RainWeightedFlow.swift`.
- Belegt: bei gleich großem Einzugsgebiet trägt die Luvseite ×1.38 (D8) bzw.
  ×1.42 (MFD) mehr Abfluss; die Drainagedichte Luv/Lee verschiebt sich gepoolt
  über 6 Seeds von 1.048 auf 1.362 und in Produktionsauflösung (n=832) in allen
  12 gemessenen Zeitschnitten Richtung Luv (×1.20 … ×1.52).
- **Die Rekalibrierung ist eine NORMIERUNG, keine Konstanten-Verschiebung**
  (#10): Gewicht = `rain / Landmittel(rain)` auf Land, 1.0 über See
  (`Terrain.updateRainWeight`). Damit ist Σ Gewicht über Land = Zahl der
  Landzellen (`totalOutletArea/Zellzahl` = 1.0000 an wie aus), und der Anteil der
  Tropfen-Starts auf Land ist gleich dem Anteil der Landzellen — der Schalter
  verteilt nur um. Folge: KEIN Zell-Gate (`renderMinCells`, `braidMinCells`,
  `meanderMinCells`, `floodplainMinArea`), keine Rate (`kRock`, `outletErode`)
  und keine Tropfendichte (`hydraulicPerYear`) musste nachgezogen werden;
  Kanalzellen bleiben in Produktionsauflösung im Band ±10 %, Relief ±5 %.
- Warum nicht das rohe Feld gewichten: das Landmittel des Regens ist
  auflösungs-, seed- UND zeitabhängig (0.563 bei n=192 → 0.357 bei n=832 Seed
  1337, aber 0.544 bei Seed 7; +24 % Drift über 50k Jahre). Gegenprobe mit auf
  einen Seed gerechnetem Gate: −13.6 % / +18.5 % / +5.8 % Kanalzellen über drei
  Seeds (Details und weitere verworfene Wege: Doku §G).
- Nebenbefund aus #10: `kRock` wirkt im Produktionspfad gar nicht — die Konstante
  steht nur in `transportLimited` (Nicht-Droplet-Zweig). Die fluviale Rate der
  Produktion ist `outletErode`.
- Offen geblieben: `computeRain` ist nicht weltmaßstäblich (Abtrocknung je ZELLE
  statt ∝ `cellSize`), das rohe `rain` bleibt damit auflösungsabhängig für
  Vegetation und Biom-Färbung. Die Verdunstungsseite von „Niederschlag −
  Verdunstung" (PLAN §3b) ist mit #11 für SEEN erledigt, für Hang/Boden offen.

**Verdunstung in abflusslosen Becken — ERLEDIGT (Aug 2026, Issue #11):**
Becken-Wasserhaushalt `A_zu ≥ κ · Σ_Seezellen cellArea · aridity` je
zusammenhängender Senke; der Spiegel ist der höchste Stand, dessen Seefläche die
Verdunstung noch aus dem Zufluss deckt. Messreihen:
`docs/endorheic-evaporation-measurements.md`, Wächter: `EndorheicEvaporation`.
- **κ = 1.25** (Verhältnis Seeverdunstung : mittlere Abflusshöhe = nötiges
  Einzugsgebiet:Seefläche). Kalibriert an der gemessenen RATIO-VERTEILUNG: die
  tiefen Becken dieser Landschaft liegen dicht über 1 (1.63/1.93/2.2 bei n=832),
  die Fluss-Pools bei 5…800 — ab κ=1.5 kippen alle tiefen Becken gleichzeitig
  (sichtbare Seefläche 10.4 → 0.5 %), bei κ ≤ 0.5 ist der Pass ein No-op. κ=1.25
  hält die Seen (sichtbar 10.04 gegen 10.36 % bei 20k) und macht 2 Becken
  endorheisch (3625 Salzpfannen-Zellen). κ ist damit auch der KLIMA-Regler:
  trockene Welt = größeres κ (die Mechanik-Wächter fahren κ=6).
- Verdunstungs-limitierte Becken sind terminale Senken: `receiver` = −1, kein
  MFD-Überlauf, keine Auslass-Inzision → ein endorheisches Becken entwässert sich
  nicht selbst frei (real: Tarim, Death Valley bestehen über Jahrmillionen).
- Der Generierungs-Breach bleibt verdunstungs-BLIND (er misst seinen Fortschritt
  am See-Anteil und würde sonst nach der ersten Runde abbrechen: gemessen 87684
  trockengefallene Zellen schon bei der Generierung). Zwei Zeitebenen:
  antezedente Entwässerung vs. heutiges Klima.
- Der Bilanz-Spiegel ist ratenbegrenzt (`endorheicResponseYears` = 500 J.,
  dt-invariant), der Darstellungs-Spiegel hängt in Serie dahinter.
- Rendering: `saltCrust` (EWMA, nur trockengefallener Boden mit Vollstand-Tiefe
  > 0.03) malt die helle Playa in `terrainColorBytes`; Salzpfannen bleiben kahl
  (Vegetations-Ziel × (1 − Kruste)).
- Offen: Sediment-Haushalt der Playa (Evaporite/Schwemmfächer), seed-breite
  Luv/Lee-Messreihe für `endorheicAridity`, Nachmessen der Spätphase nach dem
  Zufluss-Fix (s. Doku §E). Die **Wechselwirkung mit dem Braiding** ist
  geschlossen (#279): `testBraidingBuildsBars` misst eine Gabel aus gemeinsamem
  Zustand statt zweier Langläufe und läuft mit Wasserhaushalt und Gesteinsfeld
  (Inseln 443 / 237, Seeds 12 : 1; Doku §F).

**Lithologie-Feld — ERLEDIGT (Aug 2026, Issue #12):** die Erodierbarkeit ist nicht
mehr global. Ein deterministisches, seed-abhängiges Gesteinsfeld
(`Terrain.buildLithologyField` fix je Seed, `Terrain.updateLithology` je Schritt)
moduliert Erodierbarkeit UND Hangdiffusivität. Messreihe:
`docs/lithology-measurements.md`, Wächter: `Lithology.swift`.
- Aufbau: **geneigte, gefaltete Schichtpakete** (stratigraphische Koordinate
  `s = (h − Schichtebene)/lithLayerThickness`, Streichen/Fallen je Seed) plus
  großräumige **Härte-Provinzen** (Noise, `lithProvinceMix` = 0.35) →
  `hard ∈ [−1,1]`, `K = 1 − 0.6·hard`, `D = 1 − 0.45·hard`.
- Dass `s` an der aktuellen HÖHE hängt, ist der Mechanismus: die harte Bank bleibt
  auf ihrem Niveau, während das weiche Gestein darunter ausgeräumt wird — die
  Kante verlegt sich seitwärts (Schichtstufe/Mesa) statt mit der Oberfläche
  abzusinken.
- Gelesen wird das Feld von `outletIncision` (fluviale Makro-Rate), `Hydraulic.erode`
  (nur der FELS-Anteil des Abtrags, Sediment bleibt Sediment), `hillslopeDiffusion`
  und `transportLimited` (Testpfad). Sediment-/Ufer-/Küstenpässe (Braiding, Wave,
  Mäander-Carve, Verlandung) bleiben bewusst unberührt.
- Belegt: Hangknick-Signal (Steigung hart/weich, lokal gepaart, geometrisch
  gepoolt) 0.999 → **1.163** über 20k Jahre gegen 1.004 → 1.052 im Referenzarm
  (`lithContrast = 0`, bit-identisch zum Aus-Zustand). Beide Extreme halten den
  Relief-Wächter: weichstes Gestein Relief 0.364, härtestes 0.441 nach 100k Jahren
  (n=160, Schwelle 0.30).
- Der Diffusions-Kontrast trägt zum Knick **nichts messbares** bei (1.163 gegen
  1.180 ohne ihn) — er bleibt als physikalische Kopplung drin, ist aber als
  unbelegt dokumentiert, nicht als Notwendigkeit behauptet.
- Rückwirkung: die #11-Wächter und der Braiding-A/B **pinnen das Feld aus** (sie
  hängen an einem konkreten Becken bzw. an einer Seed-Mehrheit); dass beide
  Mechaniken MIT Feld intakt bleiben, ist eigens gemessen (Braiding-Kontrast steigt
  sogar auf 1.67×). Details: `docs/lithology-measurements.md` §E.
- Offen (#250): Gegenprobe in Produktionsauflösung und über mehrere Seeds,
  Parameter-Sweeps (Paketdicke, Fallen, Kontrast), Rückverlegungsrate einer
  Stufenkante als schärfere Kennzahl, härteabhängige Küstenklippen (`wavePass`).

**dt-Invarianz — ERLEDIGT bis auf zwei benannte Reste (Aug 2026, Issue #2, Reste: #275):**
gleiche Simulationszeit lieferte je nach Schrittweite anderes Terrain. Vier
Ursachen behoben, jede mit eigenem Wächter (`SimCoreTests/DtInvariance.swift`,
Messreihen `docs/dt-invariance-measurements.md`):
- `wavePass` war eine ZÄHLSCHLEIFE (`max(1, min(24, dt/100))` Durchläufe voller
  Stärke) statt einer Rate → jetzt sub-getaktet wie die Hangdiffusion
  (`Terrain.waveSchedule`). Küstenzone über dt ∈ {10, 240, 2000}: Spanne 38 % →
  **1.0 %**.
- `fillShallowPonds`/`fillLakes`/`fillOxbows`/`updateVegetation` relaxierten
  linear gedeckelt (`min(cap, dt/τ)`) statt exponentiell (`1 − e^(−dt/τ)`);
  `floodplainAggradation` (damals geparkt, seit #251 entfernt) war mitgezogen. Die τ-Werte sind
  unverändert, die Config-Kommentare halten die neue Bedeutung fest.
- Tropfenzahl `max(1, dt·Rate)` rundete jeden Frame-Schritt auf (bei dt = 0.2 J.
  11× zu viel) → angebrochener Rest wandert über `Terrain.dropCarry` weiter.
  Ebenso der Tropfen-STROM: sein Seed hing an einem Schritt-Zähler (leere
  Schritte schoben ihn weiter, ein großer Schritt zog alle Tropfen aus EINEM
  Strom) → jetzt an der laufenden Nummer des Tropfens
  (`Terrain.dropsEmitted`/`Hydraulic.dropRNG`), Tropfen Nr. j ist damit
  derselbe, egal wie die Charge geschnitten wird (bit-identisch geprüft).
- Schritt-Deckel („halbe lokale Höhendifferenz") in `meanderStamp`/`braidPass`
  galten je Schritt → `Terrain.stepCapFraction` (bei dt = 100 exakt die alten
  0.5); die Überfüll-Zugabe in `braidPass` ist jetzt eine geometrische
  Obergrenze — genau der Stauraum `hf − h` — statt einer Zugabe je Schritt
  (der alte `+0.005` lag über dem aktuellen `h`, wuchs also mit der
  SCHRITTZAHL weiter, sobald die Schüttung den Spiegel erreicht hatte).
- Kalibrier-Kaskade (wie erwartet): vier Wächter reagierten. Der Depositions-
  Deckel ist deshalb der reine Stauraum ohne Konstante: eine feste Obergrenze
  `hf + X` verschiebt je nach X die Kalibrierung in verschiedene Richtungen
  (X = 0.006 machte den Bilanz-Spiegel der abflusslosen Becken sprunghaft —
  4 Sprünge > 0.0015 statt 0 —, X = 0.02 kippte die Bett-Reconciliation), und
  keine dieser Höhen ist physikalisch begründet. Der Scour-Deckel in
  `braidPass` bleibt deshalb bei festen 0.5 (Erosionsseite, #2 nennt die
  Depositions-Deckel), der Anker von `stepCapFraction` liegt bei 500 J. statt
  100, und `testBraidingBuildsBars` taktet mit dt = 500 statt 1000 — bei 1000
  hing die Pfützen-Verlandung vorher am `min(0.5, …)`-Deckel, wodurch der
  REFERENZARM (ohne Braiding) trockene Flächen dazugewann (94 → 212) und den
  A/B-Kontrast überdeckte. Details und Zahlen: `docs/dt-invariance-measurements.md`
  §6/§7.
- **Rest 1 — offen, bewusst nicht Teil von #2: Operator-Splitting-Drift.** Das
  Abflussfeld wird einmal je Schritt bestimmt, die Tropfen laufen `dt·Rate` mal
  dagegen — bei dt = 2000 arbeiten 360 Tropfen auf einem Feld, das dt = 10 alle
  1.8 Tropfen neu berechnet. Gemessen ist das der ganze Rest-Unterschied: der
  Seeanteil liegt ohne Tropfen über zwei Dekaden Schrittweite auf 1.6 %
  zusammen, bei 0.2 Tropfen/Jahr auf 2.3 %, bei den 2.0 der Produktion auf 29 %
  (auf dem vollen Pfad verstärkt durch die Schwellen-Logik von
  `fillShallowPonds`: eine Komponente mit See-Kern verlandet gar nicht mehr).
  Nächster Schritt wäre, die Tropfen-Charge eines großen Schritts in Teilchargen
  mit zwischenzeitlichem `computeFlow` zu zerlegen — Eingriff in die
  Schritt-Struktur mit Laufzeit-Folgen (`computeFlow` ist der teuerste Pass),
  gehört in ein eigenes Issue. Zweiter, kleinerer Verstärker: das See-Kern-Gate
  der Pfützen-Verlandung ist eine BINÄRE Klassifikation je Schritt (mit Gate
  0.0211/0.0212/0.0503 über dt ∈ {10, 240, 2000}, ohne Gate
  0.0044/0.0045/0.0046) — es bleibt unangetastet, weil es die Antwort auf
  „wachsender Boden ohne Wasser" ist.
- **Rest 2 — bewusst stehen gelassen: der Scour-Deckel in `braidPass`.** Er
  begrenzt den Braid-Abtrag auf feste 0.5 der lokalen Höhendifferenz JE SCHRITT
  und ist als EINZIGER Deckel nicht auf `Terrain.stepCapFraction` umgestellt:
  #2 hat die DEPOSITIONS-Deckel geradegezogen, dies ist die Erosionsseite. Als
  Rate darf ein 200-Jahr-Schritt 0.75 statt 0.5 ausräumen; gemessen gräbt der
  Scour damit die Böden der abflusslosen Becken tiefer, die trockengefallene
  Playa-Fläche fiel von >100 auf 35 Zellen und die #11-Wächter
  `testDriedBedIsRenderedAsPlaya`/`testBasinLevelIsRateLimited` kippten
  (`docs/dt-invariance-measurements.md` §6, Zeile zum Scour-Deckel). Die
  Schrittweiten-Abhängigkeit ist damit klein, bekannt und am Code kommentiert —
  wer sie beseitigen will, braucht eine eigene Kalibrier-Runde für die
  endorheischen Becken, kein reines Umstellen auf den Helfer.

**Seen, Deltas, Klima und Eis:**
- ERLEDIGT (Aug 2026): „Hüpfende" See-/Schwemmflächen — Deposition am Becken-Auslass
  (Droplets+Braiding+Mäander gemeinsam, keine Einzelquelle) schüttet den Sill zu,
  Priority-Flood hebt `hf` instantan fürs ganze Becken, outletIncision schneidet in
  ~100 J. zurück (Sägezahn). Fix: ratenbegrenzter Darstellungs-Seespiegel
  `Terrain.waterLevel` (`lakeLevelResponseYears`, 250 J.), Physik bleibt auf `hf`;
  Wächter: `LakeLevelStability`.
- ERLEDIGT (Aug 2026): „Wachsender Boden ohne Wasser" — die Pfützen-Verlandung hob
  die kilometerbreiten Sub-0.06-Ufersäume der großen Seen als Ganzes an (90% der
  Tiefland-Hebung; ΔVol über 20k J. halbiert: +131→+68). Fix: `fillShallowPonds`
  verlandet nur noch Wasser-Komponenten OHNE See-Kern (< `puddleLakeCoreCells`
  tiefe Zellen); See-Ufer verlanden nur noch physisch über Droplet-Deltas.
  Ein träges Verlandungs-Ziel (waterLevel) und Größen-Schwellen waren gemessene
  Sackgassen (wirkungslos bzw. Braid-Bänke beschädigt, s. Config-Kommentare).
- OFFEN (#292): die Verteilerarme eines Deltas verzweigen und verlegen sich nicht selbst.
  `deltaDeposit` baut Mündungsbarren, die Arme im Bild teilt der Renderer auf. Ein echtes
  Verzweigungsmodell (Paket-Routing nach DeltaRCM) wäre Sim-Arbeit. An einer
  Tiefen-Schwelle erkennt man ein Delta übrigens nicht: flache Buchten ohne Fluss sehen
  genauso aus (`docs/geometry-water-measurements.md` § A).
- ERLEDIGT (Aug 2026, Issue #4): Schnee-, Hochfels- und Vegetations-Höhengrenzen
  kommen aus **Perzentilen der aktuellen Landhöhen** (`HeightBands`,
  `SimConfig.band*Percentile`) statt aus absoluten Werten. Die alte Schneegrenze
  1.05 lag über jedem je erreichten Gipfel (maxH 0.7457 bei der Generierung,
  0.6372 nach 30k) und blieb dauerhaft leer. Ausnahme mit Begründung: die BREITE
  der Vegetations-Rampe kommt aus der robusten Relief-Spanne (p95 − p50) statt
  aus einem zweiten Perzentil — ein Perzentil dort hinge an den obersten paar
  Zellen und verschob messbar die Erosion (`docs/height-band-measurements.md` §5).
  Jetzt ist die Gipfelzone konstant
  1.5 % des Landes (0.15 % voll weiß) und sinkt mit der alternden Landschaft mit.
  Sim-Kern und Biom-Färbung lesen dieselbe Quelle
  (`Terrain.vegetationSuitability` / `Terrain.heightBands`), statt zwei Kopien
  derselben Höhen-/Hang-Logik zu pflegen. Messreihe:
  `docs/height-band-measurements.md`.
  **Nachtrag Issue #33:** der SCHNEE ist seither kein Perzentil mehr — s. den
  nächsten Punkt. Die übrigen Bänder (Vegetation, Fels, Nadelbaum) bleiben
  unverändert perzentil-gekoppelt.
- ERLEDIGT (Aug 2026, Issue #33): **Klima-Vertikale als Prozess.** Temperaturfeld
  aus der Höhe (`T₀ − Γ·(h − sea)`, Kalibrier-Entscheidung 1 Höheneinheit ≙
  4000 m bei ICAO-Gradient 6,5 K/km → Γ = 26 K/Einheit) und Schneedecke als
  Massenbilanz (Akkumulation aus `rain` bei Frost, Ablation als
  degree-day-Ratenkonstante, exakt dt-invariant in der Form
  `S* + (S−S*)e^(−μdt)`). Schnee-Färbung liest jetzt das FELD je Zelle
  (Luv/Lee-Signal sichtbar), die Waldgrenze die daraus zurückgerechnete Höhe.
  Der Flächenanteil ist damit GEMESSEN statt gesetzt: n=832/Seed 1337 1.39 %
  (Jahr 0) → 0.90 % (30k), während `snowStart` bei 0.572 stehen bleibt (vorher:
  Fläche konstant 1.5 %, Grenze wanderte nach unten). Kein Erosionspass liest das
  Klima — bewusste Scope-Grenze, die Kopplung kommt mit dem Eis (#35).
  `climateEnabled = false` ist bit-identisch zum Stand davor.
  Recherche `docs/research-climate-cryosphere.md`, Messreihe
  `docs/climate-snow-measurements.md`.
  **Nachtrag Issue #36:** „kein Erosionspass liest das Klima" gilt nicht mehr —
  die SCHMELZE speist den Abfluss, s. den nächsten Punkt.
- ERLEDIGT (Aug 2026, Issue #36): **Schmelzwasser speist den Abfluss.** Die
  Ablation der Schneedecke (`snowMeltPerKYear · max(0,T) · S`, in Regen-Einheiten
  über `snowAccumPerYear` umgerechnet — der Grundumsatz-Sockel bleibt draußen, er
  ist Sublimation bzw. Firn→Eis für #35) geht in das Abfluss-Gewicht ein. EIN
  Trichter (`Terrain.flowWeight`, gebaut in `updateRunoffWeight`) speist beide
  Netze (D8 `area` → Erosion, MFD `areaMFD` → Render/Braiding) und die
  Tropfen-Startpunkte. Designentscheidung gemessen: **Renormierung** (Landmittel
  des rohen Gewichts → 1) statt Zusatzwasser — Σ Abfluss bleibt exakt die
  Zellzahl, kein in Zellen kalibriertes Gate musste nachgezogen werden, und die
  Wirkung ist dieselbe (Abfluss je Einzugszelle schneegespeist/schneefrei gepoolt
  über 5 alpine Seeds 0.838 → 0.959, also +14.5 %; Zusatzwasser-Arm 0.965 bei
  Σ = 1.008 … 1.018). Verworfen mit Messwerten: die massenkonsistente Einlagerung
  des Festniederschlags (`meltRunoffWithholdSolid`) dreht das Vorzeichen (0.765) —
  ohne Eistransport schmilzt der Schnee, wo er fällt, und die Dauerfrostzone
  verliert ihren Abfluss an einen Speicher ohne Ausgang. Mit dem Eis aus #35 könnte
  der Arm richtig sein, nachgemessen ist das nicht (#252). `meltRunoffEnabled = false` ist bit-identisch zum Stand davor.
  Messreihe `docs/melt-runoff-measurements.md`.
  Reichweite (gemessen): nur ~40 % der Seeds haben bei n=192 überhaupt Schnee,
  ~12 % sind alpin — auf flachen Inseln ist das Feature stumm.
- ERLEDIGT (Aug 2026, Issue #35): **Gletscher — Eisfluss und glaziale Erosion.**
  `Terrain.ice` ist kein Platzhalter mehr: `updateIce` läuft zwischen Abflussfeld
  und fluvialer Makro-Inzision und macht in EINEM sub-getakteten Takt drei
  Dinge — Firn→Eis aus dem Schneevorrat (nur unter 0 °C), TRANSPORT auf der
  Eis-Oberfläche `h + ice` (Zwei-Phasen-Scratch wie die Hangdiffusion,
  Ausstrom ∝ Dicke × Gefälle, Positivitäts-Deckel je Säule) und ABRASION nach dem
  Flux-Modell (`E = K·q^0.5·S`, Härtefaktor nur auf dem Fels-Anteil). Was
  ausschmilzt, legt seine Schuttfracht als **Moräne** ab — im Zehrgebiet, unter
  dem Nährgebiet per Konstruktion nicht. Die Maske `Terrain.underIce` legt den
  fluvialen Abtrag unter dem Eis still — `outletIncision` und `Hydraulic.erode`
  prüfen sie direkt, alle übrigen Bett-Bewegungen (Mäander-Carve und -Ufer,
  Altarme, Braid-Fracht, Auen-Aggradation, im Testpfad auch `transportLimited`)
  über ihren gemeinsamen Funnel
  `erodeCell`/`depositCell`; leer heißt aus, also bit-identisch wie bei
  `isChannel`. NICHT gegatet ist die Hangdiffusion — Bodenkriechen ist kein
  fluvialer Pass, trägt aber Nachbar-Änderungen auf die Eiszelle
  (`docs/glacier-measurements.md` §I.1).
  * Der TRANSPORT ist bewusst ein linearer Diffusions-Pass mit KONSTANTEM kappa,
    nicht die SIA — deren `H^{n+2}`-Zeitschritt-Deckel hat
    `docs/research-climate-cryosphere.md` §4.1 verworfen. Ohne Transport gäbe es
    aber gar keine ZUNGE (gemessen: 968 gegen 63 Zellen unter der Firn-Grenze),
    deshalb reicht die reine Flux-Akkumulation der Recherche nicht.
  * Die **V→U-Kennzahl** (Formexponent `b` des Querprofils, V = 1, U = 2) trennt
    sich über den ganzen Lauf vom eisfreien Referenzarm: Δb +0.22 … +0.30 über
    10k…50k Jahre. Nötig dafür war der lateral ausgestrichene Erosions-Streifen
    (`iceErodeSwathRadius`), den §4.3 der Recherche vorhergesagt hat — die rein
    lokale Flux-Rate schneidet im Thalweg eine Kerbe und machte das Profil
    V-IGER.
  * Kosten: +18 ms je 500-Jahr-Schritt und +0.84 s je `+10.000-Jahre`-Sprung bei
    n = 640; im Echtzeit-Zeitraffer ein einziger Teilschritt.
  * `iceEnabled = false` — und ebenso jede Welt ohne Eis — ist bit-identisch zum
    Stand vor #35. Messreihe `docs/glacier-measurements.md`.
  Offen geblieben: die Gleichgewichts-DICKE ist auflösungsabhängig
  (∝ `1/(n−1)`, die Fließstrecke in Welteinheiten dagegen nicht) — beschränkt,
  aber bei kleinem `n` dickeres Eis, s. Messreihe §B.
  Nachtrag #174 (Okt 2026): Eismasse jetzt schrittweiten-unabhängig (dt 15 / 100 /
  1000 innerhalb 3–6 %), und das Eis hat eine eigene Firn-Grenze
  (`iceFirnTemp` −2 °C, Gleichgewichtslinie unter der Schnee-Isotherme):
  Kar- und Talgletscher statt Eiskappe auf der Kamm-Großform, Schnee-, Wald- und
  Phasen-Klima unverändert. Offen: Seed 42 hat damit fast kein Eis (0,2 %,
  `docs/glacier-measurements.md` §L).
  Seit §M (Issue #174): Lawinen-Abgang des Firns (`iceAvalancheSlopeLo/Hi`) —
  Gipfel über der Firn-Grenze stehen als Hörner statt als Tafeln, das Eis
  sammelt sich in den Karen (höchster Punkt Seed 1337 0,670 → 0,751, eisfrei
  0,752). Die Schleifspur ist auf die Produktions-Zellgröße nachgezogen
  (`iceErodeSwathRadius` 4): Talgletscher werden wieder U-förmiger (23 von 27
  Werten positiv, das Signal ist etwa halb so groß wie vorher). Kosten +2,4 ms
  je 100-Jahr-Schritt, +1,2 ms im Zeitraffer-Takt (dt 15). Eismasse über dt
  15/100/1000 auf 1337/42/20 in 5–6 %; auf Seed 33 10 %: die Firn-Zufuhr folgt
  dem Regen am Kamm, und der trägt die Operator-Splitting-Drift der Tropfen
  (benannter Rest 1 in AGENTS.md, `docs/glacier-measurements.md` §M).

**Speichern/Laden (Issue #8, erledigt Aug 2026) — was offen bleibt:**
- **Ein Speicherplatz** (`welt.rsworld` im Datenordner des Systems), kein Dateidialog und
  keine Slots/Namen — eine eigene UI-Frage, nicht Teil von #8.
- **Keine Kompression.** Eine Welt ist das vollständige Zustands-Inventar
  (gemessen 107,6 MB bei n = 720). zlib würde das grob halbieren,
  bringt aber eine System-Bibliothek ins bewusst abhängigkeitsfreie SimCore-
  Package. Erst machen, wenn die Dateigröße real stört.
- **Keine Aufwärts-Migration.** Eine Datei aus einer anderen Formatversion wird
  abgelehnt (nicht interpretiert), die Datei-Config ist beim Laden autoritativ —
  Änderungen an `SimConfig()`-Defaults wirken damit nur auf NEUE Welten.
  Begründung und Kanten: `docs/world-save-format.md`.

**Toter/geparkter Code (aufräumen oder bewusst behalten):**
- **Render-Kalibrierung der Godot-Shader** (offen, eigener PR): Mit Godot (#398) sind die Abnehmer
  weg, der Swift-Code steht noch. Ohne Leser sind `CalibrationRegistry` und alles, was nur darüber
  hinausging: `ReliefRender` ganz, `WaterRender` (z. B. `fresnelExponent`, `oceanSurfDepth`),
  `CanopyRender`, `MaterialRender` und `SprayRender` zum Teil. Nur noch Tests lesen
  `WaterRender.ribbonFadeOpacity` und den GPU-Schwanz in `WaterTailPlan` (`blurMasks()`,
  `primeBlend`, `blurPassCount`). Ohne Abnehmer im Spiel sind auch der GPU-Weg in `RenderState`
  (`deferWaterTail`, `waterBlend`), alle Auslöser in `FrameTrigger` außer `.settled`, der Regler
  `renderGrid` und `TerrainDiagnostics`. **Weiter gerechnet, aber vom Spiel nicht gelesen:** jeder
  Band-Bau bestimmt die Gischt-Quellen (`RiverSpray.emitters`, `mesh.spray`), den Korridor
  (`RiverCorridor`, `mesh.corridor`, `mesh.profile`) sowie Farben, UVs und Lauf-Größen des
  Band-Meshes (`colors`, `uvs`, `uv2s`, `flows`; davon lebt nur noch die Gischt-Auswahl).
  Die Band-Deckung aus demselben Bau wird weiter gebraucht (Wasserfeld, Schutz- und Waldmaske).
  Was der Ausbau spart, ist ungemessen; die Zahlen kommen mit dem Aufräum-PR. Im selben Zug gehen
  die Kommentare in `SimCore/Sources`, die gelöschte Dateien und Typen (`SimNode`,
  `Main.apply_calibration`, `game/…`, `*.gdshader`) oder gelöschte Wächter nennen
  (`CalibrationRegistryTests`, `ReliefUniformsTests`, `DiagStatsContractTests`,
  `testMainUsesTheFrameTriggerValues`).
  Bedingung: `simperf --hash` und alle Felder, die die Brücke liefert, bleiben bit-gleich.
- ERLEDIGT (Aug 2026): `streamPower` (detachment-limitierte Grid-Inzision) und
  `thermalPass` (Schwellen-Talus) ENTFERNT — beide waren seit ihrer Ablösung
  unreferenziert. Im Produktionspfad übernimmt die fluviale Makro-Inzision
  `outletIncision` + `Hydraulic.erode` (Droplet); `transportLimited` ist NICHT
  der Nachfolger, sondern ein Testpfad (siehe unten, Commit `eaa3425`).
  `thermalPass` → lineare Diffusion, Commit `cf83874`. Mit `thermalPass` sind die
  nur von ihm gelesenen Config-Schalter `talus`/`thermalRelax`/`rockCrumble`
  entfallen (Küsten-Talus `waveTalus` bleibt). Talus machte planare Facetten statt
  konvexer Kuppen — falls je wieder gewünscht (Steilfels-Kappen), aus `cf83874^`
  holen.
- `transportLimited` + `diffusionPass` laufen NUR im Nicht-Droplet-Zweig
  (`hydraulicEnabled = false`). Kein toter Code: die isolierten Mäander-
  Kopplungstests (`meanderCfg()` in `SimCoreTests.swift`) prüfen darauf Carve/
  Altarm/Altern ohne Droplet-Rauschen. Als Testpfad im Code kenntlich gemacht.
- `fillLakes` (Becken-Verlandung) hängt an `basinFill = false` und läuft damit derzeit
  NIRGENDS (auch in keinem Test) — bewusst GEPARKT, nicht vergessen: AUS, seit die
  Hebung niedrig ist (Auslass-Inzision hält den See-Anteil von allein bei ~15%
  diskreten Seen), aber der dokumentierte Rückfall für Konfigurationen mit hoher
  Hebung. Begründung im Config-Kommentar.
- `floodplainAggradation` samt `floodplainEnabled` und den sechs
  `floodplain*`-Parametern ist ENTFERNT (Issue #251; ein Stand mit dem
  Code: `8cfec84c`). Er lag seit der Abschaltung als Referenz herum: die
  per-Zell-Aggradation fügte gemessen 2.7× Zerklüftung/Krusten hinzu. Seit
  #174 entsteht die Aue aus der lateralen Planation des Mäandergürtels
  (`meanderBelt`: Gleithang-Bank gedeckelt auf bankfull, gemessen glatter als
  vorher, `docs/zielbild-measurements.md` § Paket B). Alte Spielstände tragen
  die sieben Schlüssel noch und laden weiter (der Decoder ignoriert sie,
  Wächter `WorldSnapshotTests.testConfigWithRemovedFloodplainKeysStillDecodes`).
  Ein Auen-Mechanismus für anastomosierende Läufe wäre ein neuer Entwurf mit
  Superelevation und Avulsion, kein Wiedereinschalten dieses Passes
  (`docs/research-river-geomorphology-simulation.md` § 3).
- PR #110, Review-Nacharbeit: Bett-Inzision unabhängig von `outletIncision`,
  separat über `channelTargetDepth = 0` abschaltbar. Die Bett-Tiefe bleibt ein Sim-Wächter.
  Kalibrierung und Begründung: `docs/channel-incision-measurements.md` §G.
- `puddleFillSkipsFlowCells = false` (Issue #108, Sep 2026): der Pfützen-Ausschluss
  in wasserführenden Flussbetten ist verdrahtet und GEPARKT. Er ist der stärkste
  der drei Hebel gegen das zugeschüttete Bett (Quereinschnitt bei 100k 0.086 →
  0.158 Welt-Y), lässt aber das Wasser in den Bett-Pits STEHEN: die Übergabe
  Band ↔ Raster malt dann doppelt (Kennzahl 0.024 → 0.243) und die dt-Invarianz
  des See-Anteils reißt. Offen ist der Pass, der die Pits ENTWÄSSERT statt sie
  nur nicht mehr zu füllen; danach ist der Hebel nachzumessen
  (`docs/channel-incision-measurements.md` §E).

**Sim-Schritt-Laufzeit.** Der Schritt ist **Fixkosten**: dt = 0,2 kostet praktisch dasselbe
wie dt = 100 (400,4 gegen 426,1 ms bei n = 832 auf der Linux-VM, vor der ersten Messrunde). Im Zeitraffer
zahlt also jeder Takt den vollen Schritt, seit #344 auf einem eigenen Sim-Thread. Die erste
Messrunde (Issue #43) hat ihn ohne Physik-Änderung um **~41 %** gesenkt. Messprotokoll, spätere Runden
und die Liste der gemessenen **Fehlschläge**: `docs/perf-measurements.md`.

Der Befund war fast überall derselbe: die Zeit lag nicht in der Arithmetik,
sondern in Bounds-, COW- und Exklusivitätsprüfungen bei Zugriffen auf
KLASSEN-Properties im Zell-Loop (~40 Zyklen je Zugriff; eine Mehrfeld-Schleife
über das Gitter kostet ~9 ms JE FELD und Schritt). Wer einen neuen Gitterpass
schreibt, öffnet seine Felder einmal per `withUnsafe*BufferPointer` — die
Helfer `Terrain.fill`/`Terrain.anyCell` decken die Memset-/Suchfälle ab.

Was bewusst NICHT angetastet wurde:
- **`priorityFlood`** (jetzt der größte Posten) ist unter der Bit-Identitäts-
  Auflage ausgereizt. Die bekannten Beschleunigungen (Priority-Flood + FIFO nach
  Barnes, 8-ärer Heap) ändern die Pop-Reihenfolge bei
  gleichen Keys — und `order` ist die SUMMATIONSREIHENFOLGE der
  Flächen-Akkumulation, also Rundung. Messdaten zum Heap in
  `docs/perf-measurements.md` §F.
- **`mfdUpdateInterval`** steht auf 1; `computeMFDArea` läuft also auch ohne
  Braiding jeden Schritt (die Vermutung aus Issue #43, `braidingEnabled` hebele
  ein Intervall aus, trifft nicht zu). Ein größeres Intervall wäre eine
  Physik-Änderung und braucht eine eigene Kalibrier-Runde.
- Alles, was mit `dt` skaliert (`Hydraulic.erode`), treibt den Takt des Zeitraffers
  ohnehin nicht.

Nächster Hebel, wenn wieder Laufzeit gebraucht wird: die drei verbliebenen seriellen
`order`-Pässe (`priorityFlood`, `computeMFDArea`, `outletIncision`) mit einer
BEWUSSTEN Physik-Neukalibrierung angehen.

**Backlog (nicht priorisiert):**
- Gekachelte Welt mit Detailstufen über die eine Insel hinaus. GPU-Compute für die
  Grid-PDEs nur, wenn die Bit-Identität bewusst aufgegeben wird (`PLAN.md` § 1).
- Klima-Jahreszeiten → schwankender Abfluss, Schneedecke, Hochwasser.
- Gameplay (falls gewünscht): Ziele/Szenarien statt reinem Sandbox, z. B. #223.

## Historie

- **Godot-Fassung (bis `e6439904`).** Szene, Oberfläche und Shader lagen in `game/`, die
  Brücke als SwiftGodot-GDExtension in `Extension/`. Die Bildstudien #116/#117, das Zielbild
  #174 und der Hill-Climber #341 sind dort entstanden; Messungen und Bilder dazu stehen in
  `docs/`. Übernommen sind die Bodenbedeckung (`MaterialRender`), Küste und Sedimentfahnen,
  Waldmaske und Schutzmaske, die Material-Scans und das Spielstand-Format. Ersetzt sind
  Oberfläche, Wasser, Gelände-Verfeinerung, Bäume, Licht und Himmel.
- **Härtung ohne Physik-Änderung (#49–#53, #80, #82, #93, #94, #212–#214).** Was davon gilt:
  `Terrain.relaxFraction` ist die EINZIGE Quelle der exponentiellen Relaxation,
  `Terrain.macroSlope` die einzige der Makro-Steigung, die Becken-Rolle ist ein Typ
  (`BasinRole`). Den Render-Zustand besitzt `RenderState`, und `WorldSession.renderFrame` ist
  der einzige Weg zu den abgeleiteten Feldern, damit Bänder, Wasserfeld und Masken immer in
  derselben Reihenfolge entstehen. Mess- und Sweep-Läufe (Namensendung `Diagnostic`) laufen
  nur mit `RS_MEASURE=1`.
- **Rust-Spiel (#344, Dezember 2026).** Renderer und spielbare App kamen mit #347 nach
  `main`. Verlauf und Meilensteine: `experiments/river-renderer/docs/LIVE_PLAN.md`.

## Verifikation

- **CI:** `test` prüft bei jedem Push auf `main` und jedem PR den Sim-Kern. `rust-sim` prüft
  Brücke, Sim-Thread, Weltstand, Spiel, Formen, `rr` und Renderer ohne GPU, wenn sich `SimCore/` oder
  `experiments/river-renderer/` ändert, `rust-scripts` die Skripte des Renderers. Mess-/Sweep-Tests
  laufen nur mit `RS_MEASURE=1`.
  Laufzeit-Budget und Zahlen: `docs/ci-measurements.md`.
- **Laufzeit:** `SimCore/.build/release/simperf --repeat 3` (Mess-Harness aus
  Issue #43: Produktions-Config aus `SimConfig.production`,
  Einlauf + Pass-Tabelle) und `simperf --hash` als Bit-Identitäts-Wächter
  vor/nach einer Optimierung. Protokoll und Messhygiene:
  `docs/perf-measurements.md`.
- **Headless-Tests:** `swift test -c release --package-path SimCore`
  (Debug ist bei diesen Grids zu langsam — Begründung in `AGENTS.md`
  § Befehle). Beim Iterieren
  `--filter <methodName>`: Datei- und Klassennamen weichen voneinander
  ab, ein Muster ohne Treffer führt still 0 Tests aus. Wächter: `LongRunCollapse.swift` (kein Runaway/Kollaps),
  `RiverDynamicsTests.swift` (MFD-Splits, Braiding-Bänke, Becken→Meer, Stream-Map,
  Mäander in Produktion), `WorldSnapshotTests.swift` (Spielstand läuft
  bit-identisch weiter, alte Formatversion wird abgelehnt),
  `TerrainAPITests.swift` (Generierung, Pinsel `smooth`/`roughen`,
  Abkling-Rate der Hebung) und `RelaxationTests.swift` (der gemeinsame
  Relaxations-Helfer `Terrain.relaxFraction`).
- **Rust-Seite**, aus `experiments/river-renderer/`: `cargo test --release` ohne Swift und
  GPU, mit der echten Simulation
  `cargo test --release -p simbridge -p sim -p scene -p game -p renderer --features game/bridge`,
  mit GPU zusätzlich `RR_GPU_TESTS=1`.
- **Echtzeit:** `riversim --check` ist Pflicht vor jeder Abgabe, die das Bild oder den Takt
  betrifft. `--strokes` prüft den Pinsel, `--lapse` den Zeitraffer, `--input` Maus und Tasten.
  Fenster-Messungen gelten nur bei sichtbarem Fenster und ohne fremde GPU-Last.
- **Standbilder ohne Fenster:** erst den Weltstand schreiben, dann rendern, aus
  `experiments/river-renderer/`:
  ```sh
  cargo run --release -p sim --features bridge --example record -- welten --seed 1337 --year 20000 --gaps 15
  target/release/riversim welten/1337-020000 --still bilder --size 3456x2104 --time 12
  ```
  `--view 1|2|3` nimmt nur eine Ansicht, `--orbit x,z,abstand,gier,neigung` eine eigene
  Kamera. Springen und Dynamik sind nur in BEWEGUNG sichtbar, nicht im Standbild.
- **Zwei Fassungen vergleichen:** `experiments/river-renderer/scripts/ab.py`. Ein Verfahren in der Erprobung
  schaltet `--set name=0|1` bei `riversim` und `rr` im selben Build, nach der Abnahme fällt der Schalter weg.
  Eine Shader-Änderung braucht keinen Neubau (Taste `R`).

## Wichtige Dateien

- `SimCore/Sources/SimCore/Terrain.swift` — `generate()`, `step()`,
  `computeFlow`, `updateIce`, `outletIncision`, `braidPass`, `meanderStamp`,
  `updateClimate`, `updateVegetation`, `diffusionPass` (Testpfad); am Ende das
  Zustands-INVENTAR (`TerrainState`).
- `SimCore/Sources/SimCore/Hydraulic.swift` — Droplet-Erosion (Textur + Stream-Map + Pools)
  und `HydraulicParams`, die Tropfen-Stellschrauben.
- `SimCore/Sources/SimCore/Meander.swift` — Lagrange-Zentrumslinie, Migration, Cutoff.
- `SimCore/Sources/SimCore/Landform.swift` — Großform der Generierung (`RangeSkeleton`).
- `SimCore/Sources/SimCore/ErosionFilter.swift` — runevision-Pre-Erosion (Phacelle
  Noise) und `ErosionFilter.Params`.
- `SimCore/Sources/SimCore/HeightBands.swift` — Perzentil-Höhenbänder (Issue #4).
- `SimCore/Sources/SimCore/Config.swift` — `SimConfig`, die
  Stellschrauben mit Begründung. Zwei Gruppen liegen bewusst bei ihrem Code
  (s. `AGENTS.md` § Konfiguration).
- `SimCore/Sources/SimCore/WorldSnapshot.swift` — Welt-Speicherformat (Magic,
  Version, Prüfsumme, atomares Schreiben).
- `SimCore/Sources/SimRender/` — Ableitungen fürs Bild: `WorldSession` besitzt die Welt,
  `RenderState` den Render-Zustand, `WorldField` benennt die Felder, die Brücke und
  `simexport` herausgeben.
- `experiments/river-renderer/simbridge/include/river_sim_bridge.h` — der Vertrag zwischen
  Swift und Rust (Threads, Fehler, Einheiten).
- `experiments/river-renderer/crates/sim/src/lib.rs` und `engine.rs` — Befehle, Pakete und
  Regeln des Sim-Threads.
- `experiments/river-renderer/crates/scene/src/channel/` — Gerinne, Wasserspiegel und
  Deltas aus den Sim-Feldern.
- `experiments/river-renderer/crates/renderer/src/passes/mod.rs` — die Bildkette.
- `experiments/river-renderer/crates/game/src/` — das Spiel, Aufbau in dessen README.

## Arbeitsweise in diesem Projekt (ernst nehmen)

- **Erst headless messen, dann schrauben.** Die visuelle Hypothese war mehrfach falsch
  (der „Kuppel-Kollaps" war ein Runaway; die „Punktfeld-Blobs" waren Mäander-Stempel,
  nicht Seen). Kennzahlen über die Zeit loggen (Relief, Ruggedness, See-Anteil, meanLand).
- **Nicht zaghaft** („MVP vom MVP"), aber auch nicht blind an Details schrauben, wenn das
  Gesamtbild nicht stimmt.
- Bei „30 % besser statt 1 %" auf **echte Recherche mit Primärquellen** gehen (`docs/`),
  nicht weiter am Symptom drehen.
- **Kalibrier-Kaskade beachten:** Änderungen am Droplet-Pfad verschieben die
  Braiding-Kalibrierung, Rinnen-Textur bricht Formeln, die Per-Zell-Steigung als „Hang"
  lesen (Regen/Vegetation/Biom-Farbe brauchen Makro-Steigung über ±2 Zellen).

## Recherche (in den Ansatz eingeflossen)

- `docs/research-braided-meandering-rivers.md` — Freeman/Quinn MFD, Tarboton D-∞,
  Murray & Paola (zelluläres Braiding), Ikeda/Howard (Mäander), Nicholas-Kontinuum.
- `docs/research-terrain-aging.md` — Theodoratos 2018, Whipple & Tucker, Braun & Willett;
  Kennzahl `l_c = D/K` (klein = jung/zerklüftet, groß = alt/rund).
- `docs/river-baseline-metrics.md` — Baseline-Messung vor dem Fluss-Overhaul
  (Churn 0.2725 bei jedem dt = Framerate-Kopplung des alten D8-argmax).
- `docs/rain-weighted-flow-measurements.md` — Messung an/aus zum
  niederschlagsgewichteten Abfluss: Kanalzellen, Drainagedichte Luv/Lee, Relief,
  Seeanteil. §A–§D = Issue #9 (roher Regen als Gewicht, der verworfene Arm),
  §E–§G = Issue #10 (Normierung, Verlauf in Produktionsauflösung, verworfene
  Alternativen).
- `docs/references/runevision-erosion/` — kompletter GLSL-Code des Erosionsfilters
  (MPL-2.0), Grundlage von `ErosionFilter.swift`.
- nickmcd.me (Procedural Hydrology, Meandering Rivers), SebLague/Elumenix (Droplet).
