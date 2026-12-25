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
- **Simulation:** Was sie rechnet, steht in `SimCore/README.md` § Modell, warum ein Wert so
  steht, in `SimCore/Sources/SimCore/Config.swift`, die Messreihen dazu in `docs/`.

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
  Spielstand-Datei. Den Seed setzt bisher nur `riversim --seed`.
- **Bild:** Wasserfälle und Schnellen wirken ganz nah fleckig, an Steilwänden ist die
  Felstextur gestreckt. Die Grenzen von Wasser, Fels-Verschiebung und Vegetation nennt
  `experiments/river-renderer/README.md` § Offene Punkte.
- **Abnahme am Bild** durch den Eigner: der Bogen aus #174 und das Ziel „2+" aus #341 sind
  für das Rust-Bild nicht bewertet.

**Simulation:**
- **dt-Invarianz (#275):** zwei benannte Reste, die Operator-Splitting-Drift der Tropfen und
  der Scour-Deckel in `braidPass` (`docs/dt-invariance-measurements.md` § 5 und § 6).
- **Mäandergürtel im Zeitraffer (#278):** Bei Schritten von 100 und 1000 Jahren laufen späte
  Sinuosität und Gürtelbreite noch auseinander (`docs/zielbild-measurements.md` § Gürtel im
  Zeitraffer).
- **Bankvoll-Profil (#306):** Die Stream-Map verfolgt große Läufe im Oberlauf lückenhaft, der
  Hauptlauf steht am Breiten-Deckel (`docs/river-belt-render-measurements.md`).
- **Deltas (#292):** Die Verteilerarme verzweigen und verlegen sich nicht selbst. Die Arme im
  Bild teilt der Renderer auf.
- **Gestein (#250):** Sweeps über Paketdicke, Fallen und Kontrast, Gegenprobe über mehrere
  Seeds, härteabhängige Küstenklippen.
- **Schmelzwasser (#252):** `meltRunoffWithholdSolid` ist mit dem Gletscher-Pass nicht
  nachgemessen.
- **Regen:** Die Skala folgt nicht der Weltgröße (`docs/rain-weighted-flow-measurements.md`
  § G.4).
- **Verdunstung:** Es fehlen der Sediment-Haushalt der Playa, eine Messreihe für
  `endorheicAridity` über mehrere Seeds und die Spätphase von κ
  (`docs/endorheic-evaporation-measurements.md` § E). Hang und Boden verdunsten nicht.
- **Gletscher:** Die Eisdicke hängt an der Auflösung, Seed 42 ist fast eisfrei
  (`docs/glacier-measurements.md` § B und § L).
- **Wasser in Bett-Pits:** Es fehlt ein Pass, der sie entwässert. Erst danach lohnt es,
  `puddleFillSkipsFlowCells` nachzumessen (`docs/channel-incision-measurements.md` § E).
- **Default-Seed 1337 (Entscheidung offen):** Auf der alten Großform war er mit Abstand die
  nasseste Welt (Jahr 20.000, n = 832: 16,6 % nasse Landzellen, größter See 46.853 Zellen;
  Seeds 7, 99, 2024 und 4242 höchstens 6,2 % und 5.755 Zellen). Ein einzelnes Becken fing sie
  ab, die Großform aus #174 hat es nicht mehr. Nachgemessen ist das nicht. Der Hebel
  `outletErode` ×1,4 ist verworfen (`Config.swift`).
- **Spielstand:** ein Speicherplatz, keine Kompression, keine Aufwärts-Migration. Gründe:
  `docs/world-save-format.md`.

**Toter/geparkter Code:** bewusst behalten sind `fillLakes` (`basinFill = false`, Rückfall bei
hoher Hebung), `puddleFillSkipsFlowCells = false` und der Testpfad `transportLimited` mit
`diffusionPass`. Die Gründe stehen in `Config.swift` und am Testpfad in `Terrain.swift`.

**Laufzeit:** Der nächste Hebel im Sim-Schritt sind die drei seriellen `order`-Pässe
(`priorityFlood`, `computeMFDArea`, `outletIncision`). Er kostet die Bit-Identität und damit
eine neue Kalibrierung (`docs/perf-measurements.md` § F).

**Backlog (nicht priorisiert):**
- Gekachelte Welt mit Detailstufen über die eine Insel hinaus. GPU-Compute für die
  Grid-PDEs nur, wenn die Bit-Identität bewusst aufgegeben wird (`PLAN.md` § 1).
- Klima-Jahreszeiten → schwankender Abfluss, Schneedecke, Hochwasser, dazu ein abschaltbarer
  Shallow-Water-Modus.
- Whittaker-Biome aus Temperatur und Niederschlag.
- Weitere Werkzeuge: Dämme, Vulkane, Falten.
- Gameplay (falls gewünscht): Ziele/Szenarien statt reinem Sandbox, z. B. #223.
