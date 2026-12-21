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
  world.<ext>                   # Spielstand (SimNode.saveWorld), Quelle für simexport
  buffers/<name>.bin            # Rohdaten, little-endian, ohne Kopf
```

## manifest.json

```jsonc
{
  "format": "river-sim-scene",
  "version": 1,
  "source": { "git_sha": "…", "build_stamp": "…", "godot": "4.7.2", "created_utc": "…",
              "env": { "RS_SEED": "1337", "RS_STEP": "20000", "…": "…" } },
  "world": {
    "seed": 1337, "year": 20000.0,
    "n": 720,                    // Gitter n×n, row-major, idx = j*n + i
    "world_size": 112.4789,      // Kantenlänge in Welteinheiten
    "sea_level": 0.0,            // Sim-Einheiten (vor height_scale)
    "height_scale": 0.0,         // Welt-Y = Sim-Höhe * height_scale
    "height_floor": 0.0, "height_ceiling": 0.0,
    // Welt-Koordinate der Zelle (i, j): x = origin[0] + i*cell, z = origin[1] + j*cell
    "grid_origin": [-56.24, -56.24], "cell": 0.1564,
    "axes": "godot"              // rechtshändig, +Y oben, Kamera blickt entlang −Z
  },
  "camera": {
    "world_from_camera": [/* 16 Floats, spaltenweise (Godot Transform3D als 4×4) */],
    "fov_y_deg": 0.0, "near": 0.0, "far": 0.0,
    "viewport": [3456, 2104],    // Pixel des gespeicherten godot.png
    "render_scale": 1.0, "quality": "balanced",
    // Bediengrößen, nur zur Kontrolle: target, dist, yaw, pitch
    "orbit": { "target": [0, 0, 0], "dist": 0.0, "yaw": 0.0, "pitch": 0.0 }
  },
  "light": { "sun_direction": [0, 0, 0],   // zeigt ZUR Sonne, Welt
             "sun_color": [1, 1, 1], "sun_energy": 0.0, "ambient": { } },
  "calibration": { "<gruppe>": { "<name>": 0.0 } },   // SimNode.calibration je Gruppe, vollständig
  "buffers": {
    "<name>": { "file": "buffers/<name>.bin", "dtype": "f32|u8|u16|i32|u32",
                "shape": [720, 720, 4],   // letzte Achse = Komponenten; Zeilen zuerst (j), dann i
                "source": "frame|godot|sim",
                "desc": "Bedeutung, Einheit, Kanalbelegung" }
  },
  "meshes": {
    "<name>": { "attributes": { "position": "<buffer>", "…": "<buffer>" },
                "indices": "<buffer>", "desc": "…" }
  }
}
```

Regeln:

- Jeder Puffer steht mit `dtype` und `shape` im Manifest; Dateigröße muss
  `prod(shape) * sizeof(dtype)` sein. Der Loader lehnt Abweichungen, fehlende
  Dateien, unbekannte `dtype`, Indizes ≥ Vertexzahl und eine fremde `version` mit
  einer Meldung ab, die Puffer und erwartete/gefundene Größe nennt.
- Namen der Frame-Puffer sind die Schlüssel des Frame-Dictionary
  (`SimNode.packFrame`): `heights`, `filled`, `bands`, `water`, `color`, `surface`,
  `cover`, `flow`, `protect`, `forest`, `plume`, `ribbon_*`, `corridor_*`, `spray`.
  Exportiert wird der vollständige `FRAME_SETTLED` des gezeigten Stands, ohne
  zusätzlichen `renderFrame`-Aufruf (der würde den Render-Zustand verändern).
- `source: "godot"`: Texturen, die erst Godot auf der GPU ableitet (z. B.
  verfeinerte Höhe 2880², Relief), optional, nur als Vergleichsmaterial.
- `source: "sim"`: Zustandsfelder des Sim-Kerns aus `world.<ext>` (Lithologie,
  Abfluss D8/MFD, Empfänger, Sediment, Bankalter, Vegetation, Eis, Schnee,
  Temperatur, Regen, …). Schreibt `simexport` nach `buffers/sim_<feld>.bin` und
  trägt sie im selben Manifest nach.
- Der Renderer rechnet in Godot-Weltkoordinaten; Mesh-Positionen (`ribbon_verts`,
  `corridor_verts`) stehen bereits darin.
