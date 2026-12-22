# Szenen-Export (Format `river-sim-scene`, Version 1)

Vertrag zwischen dem Godot-Exporter (`game/`), dem Sim-Feld-Export (`simexport`,
Swift) und dem Rust-Renderer (`crates/scene`). Issue #344. Wer das Format ändert,
zieht dieses Dokument, den Exporter und den Loader im selben Commit mit und hebt
`version` an, wenn alte Exporte dadurch ungültig werden.

## Ordner

```
<export>/                       # lokal, gitignoriert (experiments/river-renderer/exports/)
  manifest.json
  godot.png                     # Godot-Bild desselben Frames, ohne UI, native Fenstergröße
  godot.log                     # Engine-Ausgabe des Export-Laufs (export.sh)
  world.<ext>                   # Spielstand (SimNode.saveWorld), Quelle für simexport
  buffers/<name>.bin            # Rohdaten, little-endian, ohne Kopf
```

## manifest.json

```jsonc
{
  "format": "river-sim-scene",
  "version": 1,
  "source": { "git_sha": "…", "git_dirty": false, "build_stamp": "…", "godot": "4.7.2-stable (official)",
              "rendering_driver": "metal", "rendering_method": "forward_plus", "created_utc": "…",
              "env": { "RS_SEED": "1337", "RS_STEP": "20000", "…": "…" } },   // alle gesetzten RS_*
  "world": {
    "seed": 1337, "year": 20000.0,
    "n": 720,                    // Gitter n×n, row-major, idx = j*n + i
    "world_size": 112.4789,      // Kantenlänge in Welteinheiten
    "sea_level": 0.15,           // Sim-Einheiten (vor height_scale)
    "height_scale": 24.0,        // Welt-Y = Sim-Höhe * height_scale
    "height_floor": 0.0, "height_ceiling": 0.0,
    // Welt-Koordinate der Zelle (i, j): x = origin[0] + i*cell, z = origin[1] + j*cell
    // cell = world_size / (n − 1), grid_origin = −world_size/2 (TerrainTiles, Main.step).
    // Als Textur: Zelle k = Texel k, Mitte (k + ½)/n (shaders/grid.gdshaderinc grid_uv).
    "grid_origin": [-56.24, -56.24], "cell": 0.1564,
    "axes": "godot",             // rechtshändig, +Y oben, Kamera blickt entlang −Z
    "terrain_grid": 720,         // Render-Gitter (Main.terrain_grid)
    "file": "world.rsworld", "desc": "…"
  },
  "camera": {
    "world_from_camera": [/* 16 Floats, spaltenweise (Godot Transform3D als 4×4) */],
    "projection": [/* 16 Floats, spaltenweise: Camera3D.get_camera_projection() */],
    "fov_y_deg": 55.0, "keep_aspect": "height", "near": 0.05, "far": 1000.0,
    "viewport": [3456, 2104],    // Pixel des gespeicherten godot.png
    "visible_rect": [3456, 2104], "window": [3456, 2104], "screen_scale": 2.0,
    // render_scale = Viewport.scaling_3d_scale: die 3D-Szene rendert intern mit
    // viewport * render_scale und wird mit scaling_mode hochskaliert.
    "render_scale": 0.67, "scaling_mode": "metalfx", "quality": "balanced",
    "msaa_3d": 2, "screen_space_aa": 0, "use_taa": false,
    "rs_shot_conditions": "metal forward_plus 3456x2104 balanced 0.67 metalfx",
    // Bediengrößen, nur zur Kontrolle: target, dist, yaw, pitch
    "orbit": { "target": [0, 0, 0], "dist": 0.0, "yaw": 0.0, "pitch": 0.0 }
  },
  "light": { "sun_direction": [0, 0, 0],   // zeigt ZUR Sonne, Welt (+Z der DirectionalLight3D-Basis)
             "sun_direction_lighting_gd": [0, 0, 0],   // Gegenprobe: Lighting.sun_direction()
             "sun_color": [1, 1, 1, 1], "sun_energy": 0.0,   // Farbe RGBA
             "ambient": { "source": 3, "color": [], "energy": 0.0, "sky_contribution": 0.0,
                          "tonemap_mode": 4, "tonemap_exposure": 1.0, "tonemap_white": 1.0 },
             "suns": [ /* je DirectionalLight3D: Pfad, Richtung, alle gespeicherten Eigenschaften */ ],
             "environment": { /* alle gespeicherten Eigenschaften des Environment, samt Himmel-Shader und Uniforms */ } },
  "calibration": { "<gruppe>": { "<name>": 0.0 } },   // SimNode.calibration je Gruppe, vollständig
  "frame": { "scalars": { "trigger": 0, "year": 20000.0, "water_blend": 1.0, "ribbons": true },
             "frames": [ { "trigger": 0, "year": 20000.0, "keys": ["…"] } ],   // alle angekommenen Frames
             "key_from_frame": { "<schlüssel>": 0 } },   // aus welchem Frame der Wert stammt
  "buffers": {
    "<name>": { "file": "buffers/<name>.bin", "dtype": "f32|f16|u8|u16|i32|u32",
                // Raster: [n, n] oder [n, n, k], Zeilen zuerst (j), dann i.
                // Mesh-Attribute: [Vertexzahl, k]; Indizes: [Dreiecke, 3]; Listen: [Anzahl].
                "shape": [720, 720, 4],
                "source": "frame|godot|sim",
                "desc": "Bedeutung, Einheit, Kanalbelegung" }
  },
  "meshes": {
    "<name>": { "attributes": { "position": "<buffer>", "…": "<buffer>" },
                "indices": "<buffer>", "transform": [/* 16, optional */], "desc": "…" }
  },
  // Uniforms jedes ShaderMaterial der Szene (material_override), je Material einmal;
  // Texturen nur beschrieben ({texture, size, resource_path}).
  "materials": { "<id>": { "shader": "res://shaders/terrain.gdshader", "params": { },
                           "nodes": 144, "first_node": "…" } }
}
```

Regeln:

- Jeder Puffer steht mit `dtype` und `shape` im Manifest; Dateigröße muss
  `prod(shape) * sizeof(dtype)` sein. Der Loader lehnt Abweichungen, fehlende
  Dateien, unbekannte `dtype`, Indizes ≥ Vertexzahl und eine fremde `version` mit
  einer Meldung ab, die Puffer und erwartete/gefundene Größe nennt.
- Namen der Frame-Puffer sind die Schlüssel des Frame-Dictionary
  (`SimNode.packFrame`): `heights`, `filled`, `bands`, `water`, `color`, `surface`,
  `cover`, `flow`, `protect`, `forest`, `plume`, `ribbon_*` (samt
  `ribbon_strip_starts`), `corridor_*`, `spray`. Kanalbelegung und Einheit steht
  je Puffer in `desc` (Quelle: `BUFFER_SPECS` in `game/scripts/SceneExport.gd`).
  Exportiert wird je Schlüssel der zuletzt in `Main._apply_frame` angekommene
  Wert, also der gezeigte Stand, ohne zusätzlichen `renderFrame`-Aufruf (der
  würde den Render-Zustand verändern). Beim Standbild ist das der eine
  `FRAME_SETTLED` des Starts (`frame.frames` belegt das je Export).
- `source: "godot"`: was erst Godot ableitet, optional, nur Vergleichsmaterial:
  `amplify_relief` (f16, 2880²×4, Kodierung wie relief_bake, s. `desc`; dazu
  `state.relief_mix`, 1 = vollständig eingeblendet), `amplify_maps` (u8,
  2880²×4), `air_params` (f32, die Werte des Luft-Passes).
- `f16` ist IEEE-754-Halbgenauigkeit (binary16), little-endian.
- Welt-Y: Sim-Fläche = `heights * height_scale`; der Terrain-Shader zeichnet
  `mix(heights, filled, lift) * height_scale + relief_lift` (Seen auf den
  Spiegel gehoben, `relief_lift` in Welteinheiten aus der Verfeinerung).
- `godot.png` ist byte-gleich mit dem RS_SHOT-Bild (Viewport-Textur nach
  Hochskalierung und Tonemapping, ohne UI). Zeitanimierte Flächen (Wasser,
  Meer, Gischt, Wolken) hängen an `u_time` und damit an der Frame-Zeit des
  Laufs; zwei Läufe derselben Kamera unterscheiden sich dort (gemessen
  PSNR 40–58 dB zwischen Wiederholungen).
- `source: "sim"`: Zustandsfelder des Sim-Kerns aus `world.<ext>` (Lithologie,
  Abfluss D8/MFD, Empfänger, Sediment, Bankalter, Vegetation, Eis, Schnee,
  Temperatur, Regen, …). Schreibt `simexport` nach `buffers/sim_<feld>.bin` und
  trägt sie im selben Manifest nach.
- Der Renderer rechnet in Godot-Weltkoordinaten; Mesh-Positionen (`ribbon_verts`,
  `corridor_verts`) stehen bereits darin.

## Sim-Felder (`simexport`)

Dieselben Felder liefert `crates/simbridge` live aus der laufenden Welt. Wer hier ein
Feld ergänzt, das nicht im Spielstand-Inventar steht, zieht `SimRender.WorldField` nach
(Wächter: `crates/simbridge/tests/world.rs`).

Werkzeug: `experiments/river-renderer/simexport/` (eigenes Swift-Paket, hängt
per Pfad an `SimCore`, ändert `SimCore/Sources` nicht, der Build-Stempel der
Godot-Extension bleibt damit gültig).

```sh
swift build -c release --package-path experiments/river-renderer/simexport
experiments/river-renderer/simexport/.build/release/simexport <export>/world.rsworld <export>
swift test  -c release --package-path experiments/river-renderer/simexport   # Wächter
```

Ablauf: `WorldSnapshot.decode` prüft den Spielstand vollständig (Version,
Prüfsumme, Config, Inventar, Mäander-Invarianten). Die Felder selbst liest ein
eigener Leser des selbstbeschreibenden Formats, weil rund ein Drittel des
Inventars an `Terrain` nicht öffentlich ist. Er exportiert JEDES Feld, das in
der Datei steht; ein neues Inventarfeld kommt ohne Änderung mit (dann mit dem
Hinweis „noch nicht beschrieben" in `desc`, nachzutragen in
`simexport/Sources/SimExportKit/FieldDocs.swift`).

Regeln:

- Puffername `sim_<feld>`, Datei `buffers/sim_<feld>.bin`, `source: "sim"`.
  Zellfelder haben `shape: [n, n]` (Zeile j, dann Spalte i, idx = j*n + i).
- `Double` → `f32` (für den Render genügt das, der Spielstand bleibt die
  bit-genaue Quelle), `Bool` → `u8` 0/1, `Int32`/`UInt8` unverändert.
- Ein im Spielstand leeres Feld (zugehörige Physik in der Config aus) wird
  nicht geschrieben und steht unter `sim.fields.absent` mit Grund.
- Ein erneuter Lauf ersetzt alle früheren `sim`-Einträge (verwaiste
  `buffers/sim_*.bin` werden gelöscht), alle anderen Einträge und Blöcke
  bleiben inhaltlich unverändert. Das Manifest wird mit sortierten Schlüsseln
  neu geschrieben; ganzzahlige Gleitkommawerte erscheinen dabei als Ganzzahl
  (`0.0` → `0`).
- Fehlt `manifest.json`, legt `simexport` ein minimales an (`format`,
  `version`, `source.tool`, `world` mit seed, year, n, world_size, sea_level,
  height_scale, grid_origin, cell, axes). `height_floor`/`height_ceiling`
  fehlen darin, die kennt nur Godot.
- Abbruch mit Exit-Code 1 bei unlesbarem, kaputtem oder fremdem Spielstand,
  bei kaputtem Manifest, fremdem `format`/`version` und bei `world.n` ≠ n des
  Spielstands (dann wird nichts geschrieben). Anderes `world.seed`/`world.year`
  ergibt nur einen Hinweis auf stderr. Exit-Code 2: falscher Aufruf.

Manifest-Block `sim`: `tool_version`, `world_file`, `snapshot_version`, `seed`,
`year`, `n`, `world_size`, `cell`, `grid_origin`, `sea_level`, `height_scale`,
`counters` (dropsEmitted, dropCarry, beltCouplingCarry, flowStepCount,
disturbActive), `height_bands` (Perzentil-Grenzen für Bewuchs, Fels,
Schnee und Nadelwald als Sim-Höhen; `vegRamp` ist eine Breite), `config` (die vollständige `SimConfig` des Spielstands,
nicht-endliche Werte als `"inf"`/`"-inf"`/`"nan"`) und `fields` (Listen
`loaded`, `derived`, `meander`, Objekt `absent`).

Höhen in Sim-Einheiten (normiert, Meer bei `sea_level`); Welt-Y = Höhe ·
`height_scale`. „Abfluss-Einheiten" = Weltfläche (cell²) × Abfluss-Gewicht,
`area / cell²` = Zellen.

### Zellfelder aus dem Spielstand (geladen)

| Name | dtype | Bedeutung | Einheit |
| --- | --- | --- | --- |
| `sim_h` | f32 | Geländehöhe = rock + sed (ohne Eis) | Sim-Höhe |
| `sim_rock` | f32 | Felsoberfläche | Sim-Höhe |
| `sim_sed` | f32 | Sedimentmächtigkeit über dem Fels | Sim-Höhe |
| `sim_upliftBase` | f32 | tektonisches Hebungsfeld, fix je Seed (± Pinsel) | dimensionslos, ±2 |
| `sim_rain` | f32 | Luftfeuchte/Niederschlag (orographisch, Westwind) | relativ |
| `sim_rainWeight` | f32 | Abfluss-Gewicht aus `rain`, Landmittel 1, See 1 | dimensionslos |
| `sim_lithHardness` | f32 | Gesteinshärte −1 weich … +1 hart | dimensionslos |
| `sim_lithErodeK` | f32 | relative Erodierbarkeit, Mittel ≈ 1 | dimensionslos |
| `sim_lithBed` | f32 | Referenzhöhe der Schichtebene, fix je Seed | Sim-Höhe |
| `sim_lithProvince` | f32 | Härte-Provinz −1…1, fix je Seed | dimensionslos |
| `sim_temperature` | f32 | Lufttemperatur T₀ − Γ·max(0, h − sea) | °C |
| `sim_snow` | f32 | Schneedecke (SWE), 1 = Dauerschneedecke | abstrakt |
| `sim_ice` | f32 | Eisdicke über dem Bett | Sim-Höhe |
| `sim_veg` | f32 | Vegetationsdichte | 0…1 |
| `sim_vegClass` | u8 | 0 kahl · 1 Gras · 2 Wald · 3 Auwald | Klasse |
| `sim_riparian` | f32 | Flussnähe (Eingang der Auwald-Klasse) | 0…1 |
| `sim_barAge` | f32 | Alter der Gleithang-Bank, −1 = keine | Sim-Jahre |
| `sim_hf` | f32 | gefüllte Oberfläche (Priority-Flood), See wo hf > h | Sim-Höhe |
| `sim_waterLevel` | f32 | Darstellungs-Seespiegel (≤ hf, ratenbegrenzt) | Sim-Höhe |
| `sim_lakeBalance` | f32 | Bilanz-Seespiegel abflussloser Becken | Sim-Höhe |
| `sim_saltCrust` | f32 | Salzkruste auf Playa | 0…1 |
| `sim_endorheicInflow` | f32 | Zufluss abflussloser Becken, sonst 0 | Abfluss-Einheiten |
| `sim_endorheicBasin` | u8 | 0 kein Becken · 1 Playa · 2 Wasserfläche | Klasse |
| `sim_playaBed` | u8 | Zielmaske der Salzkruste | 0/1 |
| `sim_area` | f32 | D8-Einzugsgebiet = Abfluss (speist die Erosion) | Abfluss-Einheiten |
| `sim_areaMFD` | f32 | MFD-Einzugsgebiet (nur Render/Braiding) | Abfluss-Einheiten |
| `sim_receiver` | i32 | D8-Abfluss-Nachbar, −1 = Senke/Meer | Zellindex |
| `sim_floodParent` | i32 | Vorgänger im Priority-Flood, −1 = Randsaat | Zellindex |
| `sim_order` | i32 | Pop-Reihenfolge des Priority-Flood, `shape [n*n]`, KEIN Zellfeld | Zellindizes |
| `sim_isChannel` | u8 | unter einer Mäander-Zentrumslinie | 0/1 |
| `sim_streamMap` | f32 | Stream-Map: wo Tropfen wirklich fließen | 0…1 |
| `sim_streamRate` | f32 | EWMA der Tropfenbesuche (Grundlage der Stream-Map) | Besuche/Jahr |
| `sim_disturb` | f32 | Störungsgrad nach Pinsel-Eingriff | 0…1 |
| `sim_regenPending` | f32 | offenes Regenerations-Budget nach Pinsel-Eingriff | Sim-Höhe, ± |

### Nachgerechnet (ohne `step`, die geladene Welt bleibt unverändert)

| Name | dtype | Bedeutung | Herkunft |
| --- | --- | --- | --- |
| `sim_underIce` | u8 | Vergletscherung: ice > `iceMinThickness` | aus `ice` |
| `sim_flowWeight` | f32 | Abfluss-Gewicht Regen + Schmelze, Landmittel 1 | `computeRain` auf einer Kopie; der Schmelzanteil steht nicht im Spielstand. Das Gewicht, mit dem `area` akkumuliert wurde, lag einen Schritt davor |
| `sim_strahler` | i32 | Strahler-Ordnung des D8-Netzes, 0 = kein Netz | `Terrain.strahlerOrders(minCells: renderMinCells)` |

### Mäander-Zentrumslinien und Altarme

Flache Knotenliste über alle Läufe; Lauf r umfasst die Knoten
`[strip_starts[r], strip_starts[r+1])`, von der Quelle zur Mündung. Altarme
genauso mit `oxbow_strip_starts`.

| Name | dtype | shape | Bedeutung | Herkunft |
| --- | --- | --- | --- | --- |
| `sim_meander_cell` | f32 | [N, 2] | Knoten (x = Spalte i, z = Zeile j), kontinuierliche Zellkoordinaten | geladen |
| `sim_meander_world` | f32 | [N, 2] | dieselben Knoten in Godot-Welt (x, z) = grid_origin + (i, j)·cell | geladen |
| `sim_meander_discharge` | f32 | [N] | Abfluss je Knoten in Zellflächen (vergleichbar mit area / cell²) | geladen |
| `sim_meander_width` | f32 | [N] | Kanalbreite in Zellen (`MeanderState.beltWidthCells`, Kurve der Bänder) | nachgerechnet |
| `sim_meander_bend` | f32 | [N] | signierte Bogenstärke −1…+1 (+ Linksbogen), × Mobilität | nachgerechnet (`MeanderState.bendStrength`, Höhe bilinear aus h) |
| `sim_meander_born` | f32 | [N] | Geburtsjahr je Knoten, −inf = schon immer da | steht nicht im Spielstand, nach dem Laden deshalb überall −inf |
| `sim_meander_run` | u32 | [N] | Lauf-Index je Knoten | geladen |
| `sim_meander_strip_starts` | u32 | [R+1] | erster Knoten je Lauf, letzter Eintrag = N | geladen |
| `sim_oxbow_cell` | f32 | [M, 2] | Altarm-Knoten in Zellkoordinaten | geladen |
| `sim_oxbow_world` | f32 | [M, 2] | Altarm-Knoten in Godot-Welt | geladen |
| `sim_oxbow_strip_starts` | u32 | [A+1] | erster Knoten je Altarm, letzter Eintrag = M | geladen |
| `sim_oxbow_age` | f32 | [A] | Alter je Altarm seit dem Abschnüren | geladen, Sim-Jahre |

Bei einer Welt ohne Läufe oder Altarme haben die Knotenpuffer Länge 0 (leere
Datei), die Strip-Starts genau einen Eintrag 0.

## Abgeleitete Felder

Nicht Teil des Exports, aber aus ihm gerechnet: Gerinne (`scene::channel`,
`README.md` § Wasser und Gerinne) und Geschichte der Aue (`scene::floodplain`,
`aue_time`, `aue_form`, `aue_chron`; Kanäle, Einheiten, Lesefunktion und
`aue-debug` in `crates/scene/README.md` § Aue-Felder).
