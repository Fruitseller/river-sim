# River Renderer (Issue #344)

Eigener Landschaftsrenderer in Rust/wgpu/WGSL neben dem Godot-Spiel. Liest einen
eingefrorenen Szenen-Export (`docs/EXPORT_FORMAT.md`), Aufteilung und Regeln in
`docs/ARCHITECTURE.md`. Stand: Skelett mit erstem vertikalem Schnitt (Gelände,
Fluss-Bänder, Korridor, Meer, Himmel, Sonne), Ziel ist Projektion und Datenfluss,
nicht der Look.

Alle Befehle aus diesem Ordner (`experiments/river-renderer/`).

## Bauen und testen

```sh
cargo build --release                  # Binärdatei target/release/rr
cargo test                             # ohne GPU: Loader, Präprozessor, Kamera, alle Shader (naga)
RR_GPU_TESTS=1 cargo test              # zusätzlich GPU-Rauchtest (Synth-Szene offscreen)
cargo clippy --all-targets             # muss ohne Warnung bleiben
```

Shader liegen in `shaders/` und werden zur LAUFZEIT gelesen: eine Shader-Änderung
braucht keinen Neubau (`rr view`: Taste `R`). Anderer Ordner: `--shaders <ordner>`
oder `RR_SHADERS`.

## Befehle

`<export>` ist ein Export-Ordner oder `synth` (kleine Testszene, wird nach
`$TMPDIR/rr-synth` geschrieben).

```sh
E=…/exports/1337-nah
target/release/rr shot  $E --out bild.png [--size 1728x1052] [--set sun=0 --set debug_view=2]
target/release/rr view  $E                        # Fenster, Start an der Export-Kamera
target/release/rr bench $E --seconds 10           # nur ohne fremde GPU-Last (pgrep -fl -i godot leer)
target/release/rr path  $E --out fahrt/ --frames 60
target/release/rr compare $E/godot.png bild.png --out vergleich/ --name nah --markers $E
target/release/rr synth ordner/ [--n 256]
```

- **shot** rendert offscreen die Export-Kamera in Manifest-Viewportgröße (oder
  `--size`, vertikales fov bleibt) und schreibt ein sRGB-PNG.
- **view**: WASD fahren, Q/E runter/hoch, Shift schneller, Maustaste ziehen =
  umsehen, `R` Shader neu laden (bei Fehler bleibt der alte Stand, Meldung mit
  Datei:Zeile), `Tab` Schalter wählen, Leertaste schalten, `C` zurück zur
  Export-Kamera, `P` Kamera drucken, Esc beendet. Titelzeile: Bildzeit (CPU).
- **bench** rendert offscreen fortlaufend (kein Fenster, kein VSync), meldet
  Mittel und p95 der GPU-Zeit je Pass und gesamt (Timestamp-Queries) sowie die
  CPU-Bildzeit, dazu die interne Auflösung. Ohne Timestamp-Fähigkeit nur
  CPU-Zeit, so ausgewiesen. Vorgabe ist die volle Viewportgröße
  (Godot rendert `balanced` mit Faktor 0,67, s. `camera.render_scale`); für den
  Godot-Vergleich `--size` passend setzen.
- **path**: Kreis um den Blickpunkt der Export-Kamera, Bildfolge `NNNN.png`
  (vorbereitet, keine Kamerafahrten-Datei).
- **compare**: `nebeneinander-<name>.jpg`, `ueberblendung-<name>.jpg` (50 %)
  und `versatz-<name>.txt` (s. Kameratreue). `--features 1` schreibt die
  Merkmalsbilder mit.

Schalter (`--set name=wert`, im Viewer per Taste; Liste druckt jeder Lauf):
`terrain rivers corridor sea sun sky_light debug_view sun_disk exposure tonemap`.
`debug_view`: 1 Albedo, 2 Normale, 3 Tiefe, 4 Material.

## Aufbau

```
crates/scene      Manifest + Puffer laden/prüfen (ohne GPU), synth-Generator, Tests der Ablehnungsgründe
crates/renderer   wgpu-Bibliothek
  src/frame.rs      gemeinsame Uniforms (Kamera inkl. Inverser und Vorbild-view_proj, Sonne, Zeit,
                    Viewport, Welt), Bind-Group-Layouts, G-Buffer, Feld-Texturen, Pipeline-Helfer
  src/camera.rs     Godot-Kamera → View/Reverse-Z-Projektion, Weltpunkt → Pixel
  src/shader.rs     WGSL von der Platte, #import "pfad", naga-Prüfung mit Datei:Zeile
  src/switches.rs   Feature-Schalter (Name → f32), WGSL-Konstanten SW_<NAME>
  src/timer.rs      GPU-Zeit je Pass (Timestamp-Queries)
  src/passes/<name> je Pass ein Modul; feste Reihenfolge in passes/mod.rs
crates/viewer     Binärdatei rr: shot | view | bench | path | compare | synth
shaders/common    frame.wgsl (Gruppe 0), fields.wgsl (Gruppe 1), gbuffer*.wgsl (Gruppe 2), sky, fullscreen
shaders/passes/<name>  WGSL je Pass
```

Bildfolge (`Passes::record`): G-Buffer löschen → `terrain` → `rivers` → `sea`
(Sichtbarkeit) → `lighting` (Sonne + Himmelslicht → HDR) → `sky` (nur wo die
Tiefe 0 blieb) → `tonemap` (HDR → sRGB-Ziel).

- **Formate**: HDR `Rgba16Float`, Tiefe `Depth32Float` mit umgekehrtem Z
  (gelöscht 0 = fern, Test `Greater`), G-Buffer: Albedo `Rgba8UnormSrgb`
  (linear geschrieben), Normale `Rgba16Float` mit Material-ID in w (`MAT_*` in
  `shaders/common/gbuffer.wgsl`).
- **Bindungen**: Gruppe 0 `frame` (Uniforms, Schalter, Sampler), Gruppe 1
  `fields` (Höhe R32F, Farbe RGBA8, texelgenau n×n), Gruppe 2 G-Buffer lesen
  bzw. eigene Ressourcen des Passes. `Layouts::pipeline(device, label, &[eigene])`
  legt das Pipeline-Layout an.
- **Neuer Pass**: Modul `crates/renderer/src/passes/<name>/mod.rs` mit
  `pub const SWITCHES`, `new(&PassInit) -> Result<Self>` und
  `record(&mut CommandEncoder, &FrameCtx)`; WGSL unter `shaders/passes/<name>/`
  mit `#import "common/…"`. In `passes/mod.rs` ein Feld, eine Zeile in `new`,
  eine in `record`, die Schalter in `SWITCHES`. Ein Geometrie-Pass zeichnet in
  den G-Buffer (`ctx.gbuffer.geometry_attachments()`, `GeometryPipeline`), ein
  Vollbild-Pass nimmt `fullscreen_pipeline` und liest Gruppe 2. Zeitstempel:
  `timestamp_writes: ctx.timestamps("<name>")`.
- **Neues Feld** (z. B. `water`, `flow`, `sim_*`): Textur in `SceneFields`,
  Bindung hinten an `Layouts::fields` und `shaders/common/fields.wgsl`.
- **Schalter lesen**: WGSL `sw(SW_NAME)` bzw. `sw_on(SW_NAME)`, Rust
  `ctx.switches.get("name")` / `.on("name")`.

## Kameratreue (gemessen 2026-12-21)

Godot: rechtshändig, +Y oben, Blick entlang −Z, vertikales fov. `Camera` nimmt
`world_from_camera` unverändert (View = Inverse), die Projektion hat Godots
x/y-Zeilen und Reverse-Z in z. Gegen die echten Exporte `1337-nah/-tal/-diorama`
(3456×2104), Bilder und Protokolle in `exports/_abgabe/skelett/`:

| Messung | nah | tal | diorama |
| --- | --- | --- | --- |
| Analytisch: Godots `camera.projection` gegen `Camera::project`, Geländepunkte im Bild | 0,0000 px (3608) | 0,0000 px (7331) | 0,0000 px (8922) |
| Flussmitte quer zum Lauf, Median (vorzeichenbehaftet) | +3,2 px | −0,2 px | +0,7 px |
| Flussmitte, \|Versatz\| Median / p90 | 7,3 / 14,8 px (168) | 5,0 / 20,6 px (577) | 8,6 / 26,5 px (1650) |
| Küstenlinie quer, Median | −11,8 px (17) | −9,3 px (38) | −13,0 px (181) |
| Horizont (tal, Kante Meer/Himmel) | | ≤ 1 px (y 225–226 gegen 226) | |

Lesart: Die Projektion ist identisch (analytisch exakt). Der Bildvergleich
zeigt keine Spiegelung, keinen Achsen- oder Höhenmaßstabsfehler; die Restwerte
sind Darstellungsunterschiede, keine Projektionsfehler: Godot färbt im Band nur
das tiefe Wasser (Kolk am Prallhang) teal, daher streut der Fluss-Schwerpunkt
um einige Pixel ohne systematischen Versatz; an der Küste beginnt Godots Blau
erst hinter Brandung und Strand, also seewärts der Sim-Küstenlinie, die das
Skelett zeichnet (Median ≈ 10–13 px, in `nah` ≈ 0,1 Welteinheiten). Wo Godots
Verfeinerung Grate hebt, verdeckt sie im Skelett sichtbare Flussstücke.

## Abhängigkeiten (Stand Dezember 2026, auf crates.io geprüft)

wgpu 31.0.1 (mit naga 31.0.1 für die Shader-Prüfung), winit 0.30.13, glam 0.34.4,
bytemuck 1.25.2, image 0.25.10, serde 1.0.230, serde_json 1.0.157,
pollster 1.0.3, anyhow 1.0.105. Toolchain: Rust 1.100, Edition 2024.

## Offene Punkte

- Gelände ist das rohe Sim-Gitter ohne `filled`-Anhebung (Seen) und ohne
  Verfeinerung; Godots Relief-Verschiebung fehlt bewusst.
- Farben: `color` wird wie in Godot als lineare Albedo gelesen; Licht und
  Belichtung sind Platzhalter (kein Schatten, Himmel/Ambient nicht aus
  `light.ambient`), das Bild wirkt deshalb ausgewaschen.
- Fluss-Bänder ohne Godots Deckel-Tiefe (`ribbon_profile`), Korridor ohne
  eigene Normalen/Farben; beide nur Material-Platzhalter.
- G-Buffer wird in einem eigenen Lösch-Pass geleert; Geometrie-Pässe laden und
  speichern einzeln (auf Tile-GPUs Bandbreite, später zusammenlegen).
- `rr path` ist nur ein Kreis um den Blickpunkt.
