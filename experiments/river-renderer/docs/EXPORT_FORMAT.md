# Szenen-Export (Format `river-sim-scene`, Version 1)

Ein eingefrorener Weltstand als Ordner: Manifest plus Rohpuffer. Gelesen wird er von
`Scene::load` (`crates/scene/src/lib.rs`), geschrieben von:

| Schreiber | Schreibt |
| --- | --- |
| `Scene::save` (`crates/scene/src/lib.rs`), aufgerufen von `crates/sim/examples/record.rs` | vollständige Szene aus der laufenden Welt oder einem Spielstand (`--world`): Frame-Felder und Sim-Felder der Brücke (`build_scene_with` in `crates/sim/src/bridge.rs`) |
| `scene::synth` (`rr synth`) | kleine Testszene |

Wer das Format ändert, zieht dieses Dokument, die Schreiber und den Loader im selben Commit
mit und hebt `version` an, wenn alte Exporte dadurch ungültig werden.

Aus `experiments/river-renderer/`:

```sh
cargo run --release -p sim --features bridge --example record -- welten --seed 1337 --year 20000 --gaps 15
cargo run --release -p sim --features bridge --example record -- stand --world welt.rsworld   # die Felder eines Spielstands
```

## Ordner

```
<export>/                       # lokal, gitignoriert (etwa exports/)
  manifest.json
  buffers/<name>.bin            # Rohdaten, little-endian, ohne Kopf
```

## manifest.json

```jsonc
{
  "format": "river-sim-scene",
  "version": 1,
  "source": { "live": true },    // Herkunft, frei
  "world": {
    "seed": 1337, "year": 20000.0,
    "n": 720,                    // Gitter n×n, row-major, idx = j*n + i
    "world_size": 112.4789,      // Kantenlänge in Welteinheiten
    "sea_level": 0.15,           // Sim-Einheiten (vor height_scale)
    "height_scale": 24.0,        // Welt-Y = Sim-Höhe * height_scale
    "height_floor": 0.0, "height_ceiling": 0.0,   // Grenzen der Sim-Höhe, dürfen fehlen (dann 0)
    // Welt-Koordinate der Zelle (i, j): x = origin[0] + i*cell, z = origin[1] + j*cell
    // cell = world_size / (n − 1), grid_origin = −world_size/2.
    // Als Textur: Zelle k = Texel k, Mitte (k + ½)/n (`sim_uv` in shaders/common/surface_coords.wgsl).
    "grid_origin": [-56.24, -56.24], "cell": 0.1564,
    "axes": "godot"              // Name der Konvention, s. u.
  },
  "camera": {
    "world_from_camera": [/* 16 Floats, spaltenweise: Kamera → Welt */],
    "fov_y_deg": 50.0,           // senkrecht
    "near": 0.05, "far": 1124.8,
    "viewport": [1920, 1080],    // Bildgröße in Pixeln, Vorgabe für rr
    "render_scale": 1.0, "quality": "",   // Auskunft, nicht ausgewertet
    // Blickpunkt, Abstand und Winkel (rad) derselben Kamera, oder null. Fehlen sie, rechnet
    // `Orbit::from_manifest` (crates/renderer/src/orbit.rs) sie aus der Matrix.
    "orbit": { "target": [0, 0, 0], "dist": 0.0, "yaw": 0.0, "pitch": 0.0 }
  },
  "light": { "sun_direction": [0, 0, 0],   // zeigt ZUR Sonne, Welt
             "sun_color": [1, 1, 1], "sun_energy": 0.0,   // Farbe RGB oder RGBA
             "ambient": null },   // oder { "color": [r, g, b], "energy": 0.0 }
  "calibration": null,           // nicht ausgewertet
  "buffers": {
    "<name>": { "file": "buffers/<name>.bin", "dtype": "f32|f16|u8|u16|i32|u32",
                // Raster: [n, n] oder [n, n, k], Zeilen zuerst (j), dann i.
                // Mesh-Attribute: [Vertexzahl, k]; Indizes: [Dreiecke, 3]; Listen: [Anzahl].
                "shape": [720, 720, 4],
                "source": "frame|sim",   // "synth" in der Testszene
                "desc": "Bedeutung, Einheit, Kanalbelegung; darf leer sein" }
  },
  "meshes": {                    // schreibt heute nur die Testszene
    "<name>": { "attributes": { "position": "<buffer>", "…": "<buffer>" },
                "indices": "<buffer>", "desc": "…" }
  }
}
```

Regeln:

- **Achsen:** Der Wert `"godot"` in `world.axes` bezeichnet nur die Konvention und heißt so,
  weil Version 1 aus Godot stammt: rechtshändig, +Y oben, die Kamera blickt entlang −Z.
  Andere Werte gibt es nicht, der Loader prüft ihn nicht. Kamera, Licht, `sim_*_world` und
  Mesh-Positionen stehen in diesen Weltkoordinaten.
- **Pflicht** sind `format`, `version`, `world` (ohne `seed`, `year`, `height_floor`,
  `height_ceiling`, `axes`), `camera` (ohne `render_scale`, `quality`, `orbit`) und
  `buffers` samt dem Puffer `heights`. Was sonst fehlt, bekommt eine Vorgabe; einen
  fehlenden Puffer meldet erst, wer ihn liest. Unbekannte Schlüssel übergeht der Loader.
- Jeder Puffer steht mit `dtype` und `shape` im Manifest; Dateigröße muss
  `prod(shape) * sizeof(dtype)` sein. Der Loader lädt JEDEN genannten Puffer und lehnt
  Abweichungen, fehlende Dateien, unbekannte `dtype`, Indizes ≥ Vertexzahl und eine fremde
  `version` mit einer Meldung ab, die Puffer und erwartete/gefundene Größe nennt.
- `heights`, `filled` und `color` müssen auf das Gitter passen (§ Frame-Felder).
- `f16` ist IEEE-754-Halbgenauigkeit (binary16), little-endian.
- `source` entscheidet mit über das Texturformat: einkanalige `u8` sind bei `"sim"`
  Klassen und Masken (ganzzahlig), sonst Anteile 0…1 (`format_of` in
  `crates/renderer/src/fields/mod.rs`).
- Welt-Y der Sim-Fläche = `heights * height_scale`, Seespiegel = `filled * height_scale`.
- Der Loader lässt in `filled` Wasser ab, das der Boden nicht hält (`hold_water`); der
  Puffer im Speicher kann also von der Datei abweichen.

## Frame-Felder

`source: "frame"`: was `SimRender` aus dem Weltstand ableitet. Die Brücke rechnet sie in
`rsb_prepare_frame` (`simbridge/Sources/RiverSimBridge/Bridge.swift`). `water`, `color`,
`surface`, `cover`, `protect` und `forest` hängen auch an früheren Frames (`crates/simbridge/README.md`).

| Name | dtype, Form | Bedeutung |
| --- | --- | --- |
| `heights` | f32 [n, n] | Geländehöhe (Sim-Höhe) |
| `filled` | f32 [n, n] | Seespiegel (Sim-Höhe); Wasser steht, wo `filled` > `heights` |
| `bands` | f32 [8] | Höhenbänder (Sim-Höhe): vegFull, vegNone, rockStart, rockFull, snowStart, snowFull, coniferLow, coniferHigh |
| `water` | u8 [n, n, 4] | R Fluss-Intensität (log-skalierter, verbreiterter Abfluss) · G wo Seen und Altarme zu sehen sind, weich auslaufend · B, A Fließrichtung x, z als `dir*0.5+0.5` |
| `color` | u8 [n, n, 4] | RGB Makrofarbe, linear gelesen · A Sand, das Größere aus Strand und Flussbank |
| `surface` | u8 [n, n, 4] | R Vegetation · G freier Fels · B Schnee/Eis · A Gesteinshärte −1…+1 auf 0…1 |
| `cover` | u8 [n, n, 4] | R Schutthalde · G blankes Gletschereis als Anteil an B von `surface` · B Rohboden · A Talboden-Wiese |
| `flow` | u8 [n, n] | MFD-Abfluss (log) unterhalb der Schwelle, ab der `water` ihn zeigt |
| `protect` | u8 [n, n] | Schutzmaske: 0 frei, 255 Wasser und nasse Wiese samt Saum, dazu Bank-Sand. Dort wächst kein Grundwald, vorhandener weicht über sichtbarem Wasser sofort, sonst über Jahrzehnte. An Bändern und Seen reicht der Galeriewald bis eine Zelle ans Wasser |
| `forest` | u8 [n, n] | Waldmaske: 0 kein Wald … 255 geschlossener Bestand |
| `plume` | f32 [n, n] | Dichte der Sedimentfahnen im Meer, 0…1 |

## Sim-Felder

`source: "sim"`: Zustandsfelder des Sim-Kerns, wie die Brücke sie aus der laufenden Welt liest
(`SimRender.WorldField`). Jedes Feld des Spielstand-Inventars ist dabei, ein neues kommt ohne
Änderung mit und gehört dann in die Tabellen hier. Wächter: `crates/simbridge/tests/world.rs`,
auch dafür, dass die Werte die des Spielstands sind.

- Puffername `sim_<feld>`. Zellfelder haben `shape: [n, n]` (Zeile j, dann Spalte i, idx = j*n + i).
- `Double` → `f32` (für den Render genügt das, der Spielstand bleibt die bit-genaue Quelle),
  `Bool` → `u8` 0/1, `Int32`/`UInt8` unverändert.
- Leere Felder (zugehörige Physik in der Config aus, kein Lauf, kein Altarm) schreibt `record` nicht.

Höhen in Sim-Einheiten (normiert, Meer bei `sea_level`); Welt-Y = Höhe ·
`height_scale`. „Abfluss-Einheiten" = Weltfläche (cell²) × Abfluss-Gewicht,
`area / cell²` = Zellen.

### Zellfelder aus dem Spielstand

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

### Nachgerechnet (ohne `step`, die Welt bleibt unverändert)

| Name | dtype | Bedeutung | Herkunft |
| --- | --- | --- | --- |
| `sim_flowWeight` | f32 | Abfluss-Gewicht Regen + Schmelze, Landmittel 1 | `Terrain.nextFlowWeight`; der Schmelzanteil steht nicht im Spielstand. Das Gewicht, mit dem `area` akkumuliert wurde, lag einen Schritt davor |

### Mäander-Zentrumslinien und Altarme

Flache Knotenliste über alle Läufe; Lauf r umfasst die Knoten
`[strip_starts[r], strip_starts[r+1])`, von der Quelle zur Mündung. Altarme
genauso mit `oxbow_strip_starts`.

| Name | dtype | shape | Bedeutung | Herkunft |
| --- | --- | --- | --- | --- |
| `sim_meander_cell` | f32 | [N, 2] | Knoten (x = Spalte i, z = Zeile j), kontinuierliche Zellkoordinaten | im Spielstand |
| `sim_meander_world` | f32 | [N, 2] | dieselben Knoten in Weltkoordinaten (x, z) = grid_origin + (i, j)·cell | im Spielstand |
| `sim_meander_discharge` | f32 | [N] | Abfluss je Knoten in Zellflächen (vergleichbar mit area / cell²) | im Spielstand |
| `sim_meander_width` | f32 | [N] | Kanalbreite in Zellen (`MeanderState.beltWidthCells`, Kurve der Bänder) | nachgerechnet |
| `sim_meander_born` | f32 | [N] | Geburtsjahr je Knoten, −inf = schon immer da | steht nicht im Spielstand, nach dem Laden deshalb überall −inf |
| `sim_meander_strip_starts` | u32 | [R+1] | erster Knoten je Lauf, letzter Eintrag = N | im Spielstand |
| `sim_oxbow_cell` | f32 | [M, 2] | Altarm-Knoten in Zellkoordinaten | im Spielstand |
| `sim_oxbow_strip_starts` | u32 | [A+1] | erster Knoten je Altarm, letzter Eintrag = M | im Spielstand |
| `sim_oxbow_age` | f32 | [A] | Alter je Altarm seit dem Abschnüren | im Spielstand, Sim-Jahre |

Ohne Läufe oder Altarme haben die Strip-Starts genau einen Eintrag 0.

## Abgeleitete Felder

Nicht Teil des Exports, aber aus ihm gerechnet: Gerinne (`scene::channel`, Kanäle im Kopf von
`crates/renderer/src/fields/water.rs`) und Geschichte der Aue (`scene::floodplain`,
`aue_time`, `aue_form`, `aue_chron`; Kanäle im Kopf von `crates/scene/src/floodplain/mod.rs`,
Lesen und `aue-debug` in `crates/scene/README.md` § Aue-Felder).

## Ältere Exporte

Exporte bis Dezember 2026 schrieb zum Teil noch die frühere Godot-Fassung des Spiels. Sie
bleiben gültig (Version 1) und enthalten mehr:

| Zusatz | Was der Rust-Code damit tut |
| --- | --- |
| Dateien `godot.png`, `godot.log`, `world.rsworld` | nichts; den Spielstand liest `record --world` |
| Schlüssel `sim` (Config, Zähler, Höhenbänder) und die Puffer `sim_underIce`, `sim_strahler`, `sim_meander_bend`, `sim_meander_run`, `sim_oxbow_world` aus `simexport` (Swift, zuletzt in `9b200936`) | übergangen bzw. geladen, nicht ausgewertet |
| Schlüssel `frame`, `materials`, weitere in `world`, `camera` und `light` (etwa `environment`, `suns`, `projection`) | übergangen |
| `source`, `calibration` mit Inhalt | als JSON behalten, nicht ausgewertet |
| `camera.orbit` | gelesen: Startkamera im Spiel und Bezug der Kamerafahrten (`crates/viewer/src/path.rs`) |
| `light.ambient` | landet in den Frame-Uniforms, kein Shader liest es |
| Puffer `ribbon_*`, `corridor_*` samt `meshes` `ribbons` und `corridor` | geladen und geprüft; nur `rc` (`crates/columns/src/world.rs`) baut daraus Flüsse |
| Puffer `spray`, `amplify_relief`, `amplify_maps`, `air_params` (die letzten drei mit `source: "godot"`) | geladen (rund 100 MB), nicht ausgewertet |
