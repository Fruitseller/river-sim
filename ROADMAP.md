# river-sim: offene Punkte

Architektur und Entscheidungen: `PLAN.md`. Erledigtes fällt hier heraus.

**Spiel und Renderer (#344).** Offen nach `v0.0.5`:
- **Pinsel im Zeitraffer.** Die Simulation ist dem Bild voraus, bei 60 Jahren je Sekunde um
  rund 340 bis 430 Jahre. Ein Strich kann deshalb neben dem sichtbaren Fluss landen.
- **Flüsse im Übergang zweier Weltstände:** letzte Abrisse an Seitenarmen und Bächen (#364).
- **Flüsse ohne Wasser im Zeitraffer:** In flachem Gelände bleibt ein Fluss 1000 Jahre und länger im
  trockenen Bett (`LEFT_DRY` in `channel/network.rs`, #436).
- **Zurückgestellte Review-Befunde:** #359.
- **Wächter „kein Wald im sichtbaren Wasser" fehlt in Rust.** `CanopyWaterline`
  (`CanopyTests`) misst die Waldmaske gegen die Bänder aus SimRender. Das Spiel zeichnet sein
  Wasser aus `crates/scene/src/channel` und hält Bäume in `site.wgsl` davon ab; geprüft ist nur
  das Meer (`plants_follow_the_lift`), Flüsse und Seen nicht.
- **Es fehlen** Diagnose-Kennzahlen, Warnung bei ungültigen Höhen, Δ-Karte mit Referenzpunkt,
  wählbare Qualitätsstufen, die Eingabe eines Seeds und die freie Wahl der
  Spielstand-Datei. Den Seed setzt bisher nur `riversim --seed`.
- **Offen für den Eigner:** Soll die Detailstärke des Geländes mit dem Sim-Jahr gehen, und sollen
  Wasser und Wolken im Zeitraffer schneller laufen? Godot tat beides (× 2,5, sonst × 0,7).
  Soll das Bild ohne Eingabe anhalten oder langsamer laufen? Godot hielt nach 3 s an.
- **GPU-Gerät verloren:** wird nur nach stderr gemeldet. Es fehlen ein Hinweis im Spiel, das Sichern
  der Welt und der Neuaufbau des Renderers.
- **Bild:** Wasserfälle und Schnellen wirken ganz nah fleckig, an Steilwänden ist die
  Felstextur gestreckt. Die Grenzen von Wasser, Vegetation und Relief nennt
  `experiments/river-renderer/README.md` § Offene Punkte.
- **Abnahme am Bild** durch den Eigner: der Bogen aus #174 und das Ziel „2+" aus #341 sind
  für das Rust-Bild nicht bewertet. Dabei auch junge Welten ansehen: An der Godot-Fassung hat der
  Eigner Jahr 0 als „viel zu spiky" abgelehnt, ein Deckel auf den Graten reichte nicht. Dort blendete
  die Verformung deshalb über 20.000 Jahre ein, die Verfeinerung in Rust kennt das Weltalter nicht.

**Simulation:**
- **dt-Invarianz (#275):** drei benannte Reste, die Operator-Splitting-Drift der Tropfen, das
  See-Kern-Gate der Pfützen-Verlandung und der Scour-Deckel in `braidPass`
  (`docs/dt-invariance-measurements.md` § 5 und § 6).
- **Mäandergürtel im Zeitraffer (#278):** Bei Schritten von 100 und 1000 Jahren laufen späte
  Sinuosität und Gürtelbreite noch auseinander (`docs/zielbild-measurements.md` § Gürtel im
  Zeitraffer).
- **Bankvoll-Profil (#306):** Breite zu Tiefe liegt im Physik-Maßstab bei rund 120 statt 10 bis 30,
  und die Hälfte der Abschnitte steht am Breiten-Deckel. Zu entscheiden: Gilt dieser Maßstab für
  die Kalibrierung, und wenn ja, tieferes Profil oder schmalere Flüsse?
- **Stream-Map:** Sie verfolgt große Läufe im Oberlauf lückenhaft
  (`docs/river-belt-render-measurements.md`).
- **Deltas (#292):** Die Verteilerarme verzweigen und verlegen sich nicht selbst. Die Arme im
  Bild teilt der Renderer auf.
- **Gestein (#250):** Sweeps über Paketdicke, Fallen und Kontrast, Gegenprobe über mehrere
  Seeds, härteabhängige Küstenklippen.
- **Schmelzwasser (#252):** `meltRunoffWithholdSolid` ist mit dem Gletscher-Pass nicht
  nachgemessen.
- **Regen:** Die Skala folgt nicht der Weltgröße (`docs/rain-weighted-flow-measurements.md`
  § G.4).
- **Alterung:** Neben `Terrain.ridgeCurvature()` fehlt die hypsometrische Kurve als zweite
  Kennzahl.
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
