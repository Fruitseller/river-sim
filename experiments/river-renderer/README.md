# River Renderer (Issue #344)

Landschaftsrenderer von River Sim in Rust/wgpu/WGSL. Das Spiel (`crates/game`) zeigt damit die
laufende Welt, die Werkzeuge (`rr`) lesen einen eingefrorenen Weltstand (`docs/EXPORT_FORMAT.md`).
Aufteilung und Regeln in `docs/ARCHITECTURE.md`. Stand: Fundament (G-Buffer, Bildkette, Weltfelder,
Referenz-AA, Zeitmessung), Licht und Luft, Vegetation, Oberfläche, Wasser und Gerinne,
Nachbearbeitung und Bewegung (je ein Abschnitt unten).

Alle Befehle aus diesem Ordner (`experiments/river-renderer/`).

## Bilder

| Diorama (F1) | Tal (F2) | Nah (Flussschleife) |
| --- | --- | --- |
| ![Diorama](docs/bilder/rust-diorama.jpg) | ![Tal](docs/bilder/rust-tal.jpg) | ![Nah](docs/bilder/rust-nah.jpg) |

Fluss im Gegenlicht:

![Fluss im Gegenlicht](docs/bilder/rust-abend.jpg)

Wiese an der Küste im Gegenlicht:

![Wiese](docs/bilder/rust-wiese.jpg)

Welt 1337 im Jahr 20.000 am 24.12.2026, gerendert in 3456×2104, verkleinert auf 1920 Pixel Breite,
in der Stimmung `abend` (Vorgabe ist seitdem der Nachmittag).
Nachstellen (die erste Zeile schreibt die Welt, die Kamera „Nah“ ist die des alten Exports):

```sh
cargo run --release -p sim --features bridge --example record -- welten --seed 1337 --year 20000 --gaps 15
target/release/riversim welten/1337-020000 --still bilder --size 3456x2104 --time 12 --mood abend   # F1, F2, F3
target/release/riversim welten/1337-020000 --still bilder --size 3456x2104 --time 12 --mood abend --orbit 17,10,16,0,0.55   # Nah
target/release/riversim welten/1337-020000 --still bilder --size 3456x2104 --time 12 --view 2 --mood abend
target/release/riversim welten/1337-020000 --still bilder --size 3456x2104 --time 12 --mood abend --orbit 30,21,2.2,-0.87,0.16   # Wiese
```

Zeitraffer im Spiel, 60 Jahre je Sekunde: [zeitraffer.mp4](docs/bilder/zeitraffer.mp4) (12 s,
Bildschirmaufnahme), entstanden vor dem neuen Wasser und Licht.

## Bauen und testen

```sh
cargo build --release                  # Binärdatei target/release/rr
cargo test --release                   # ohne GPU: Loader, Präprozessor, Kamera, alle Shader (naga)
RR_GPU_TESTS=1 cargo test --release    # zusätzlich GPU-Rauchtest (Synth-Szene offscreen)
cargo clippy --release --all-targets   # muss ohne Warnung bleiben; kein zweites target/debug (2–4 GB)
```

Die Simulation live statt aus dem Export (Swift nötig, deshalb nur mit `-p simbridge`):
`crates/simbridge/README.md`. Der Sim-Thread für das Spiel darüber: `crates/sim`.

Shader liegen in `shaders/` und werden zur LAUFZEIT gelesen: eine Shader-Änderung
braucht keinen Neubau (`rr view`: Taste `R`). Anderer Ordner: `--shaders <ordner>`
oder `RR_SHADERS`. Alle Ordner (Shader, Scans, Fahrten, Cache) sucht `renderer::resources`:
Umgebungsvariable, App-Bundle (`../Resources/…`), neben dem Programm, Quellbaum.

## Befehle

`<export>` ist ein Export-Ordner oder `synth` (kleine Testszene, wird nach
`$TMPDIR/rr-synth` geschrieben).

```sh
E=…/exports/1337-nah
target/release/rr shot  $E --out bild.png [--size 1728x1052] [--set sun=0 --set debug_view=2]
target/release/rr shot  $E --out nah.png --orbit 15,13,5,0.5,0.32 --time 12   # eigene Kamera, Zeitpunkt
target/release/rr view  $E                        # Fenster, Start an der Export-Kamera
target/release/rr bench $E --seconds 10           # nur ohne fremde GPU-Last
target/release/rr path  $E --path fluss --mp4 fluss.mp4 [--out bildfolge/] [--resolved orbits.json]
target/release/rr flicker $E --path fluss --from 2 --to 2.3 --reference 32   # Flimmern je Klasse
target/release/rr sweep $E --out folge/ --frames 40 --arc 0.4 --zoom 0.97   # LOD-Sprünge
target/release/rr side  links.png rechts.png --out neben.jpg [--width 1600]
target/release/rr synth ordner/ [--n 256]
scripts/shots.sh ausgabe/ [rr-Argumente…]         # Abgabe-Bilder nah, tal, diorama; Exporte: record --views 1
RR_REFERENCE=32 scripts/shots.sh ausgabe/          # dazu die native Referenz je Kamera
target/release/rr steady $E --path fluss alt=alt.mp4 neu=neu.mp4 --sections 0,5,9,14.5   # Ruhe fertiger Bildfolgen
scripts/bench-quiet.sh $E [rr-Argumente…]         # rr bench, wartet auf ein Fenster ohne fremde GPU-Last
scripts/motion.sh $E ausgabe/ [rr-Argumente…]     # Clips mit/ohne TAAU, Flimmer-Zahlen, Standbilder
scripts/clips.sh boe|schauer $E clip.mp4 …        # beschriftete Clips: stehende Kamera
target/release/rr film  $E --quality film --mood abend --list paths/film-abend.json --out film/ [--samples 48] [--stills 1]   # geschnittener Film, mit Bewegungs- und Tiefenunschärfe
target/release/rr path  $E --path kamera --orbit 17,10,20,2.27,0.45 --to 9 --mp4 steh.mp4   # stehende Kamera
```

- **shot** rendert offscreen die Export-Kamera in Manifest-Viewportgröße (oder
  `--size`, vertikales fov bleibt) und schreibt ein sRGB-PNG. Vorgabe ist das
  Bild der Abnahme: intern 0,67 je Achse, TAAU, 64 Bilder eingeschwungen.
  Nativ und ungefiltert: `--set taa=0 --set render_scale=1`. `--accumulate N`
  mittelt N gejitterte Bilder nativ im linearen HDR vor dem Tonemapping
  (Referenzbild ohne Aliasing, Gegenprobe fürs TAAU; ohne `render_scale` und
  TAAU). `--timings` misst danach die Bildzeit des NORMALEN Bilds.
  `--orbit x,z,abstand,yaw,pitch` oder `--eye … --look …` setzt eine eigene Kamera
  (auch `bench`, `sweep`), `--time s` den Zeitpunkt der Wellen.
- **view**: WASD fahren, Q/E runter/hoch, Shift schneller, Maustaste ziehen =
  umsehen, `R` Shader neu laden (bei Fehler bleibt der alte Stand, Meldung mit
  Datei:Zeile), `Tab` Schalter wählen, Leertaste schalten, `C` zurück zur
  Export-Kamera, `P` Kamera drucken, Esc beendet. Titelzeile: Bildzeit (CPU).
- **bench** rendert fortlaufend bei eingefrorener Szene, Bilder überlappen wie im
  Betrieb (höchstens zwei unterwegs). `Bildzeit (Takt)` ist die Wanduhr von Bild
  zu Bild ohne Zeitstempel und damit die Zahl der Abnahme (Mittel, Median, p95,
  p99); darunter in einem zweiten Abschnitt die GPU-Zeit je Pass, `Rest` =
  Kopien und Lücken, Feld-Stufen einmalig. `--window 1` misst im maximierten
  Fenster mit Präsentation (`--vsync 1` mit VSync), `--wall 1` mit laufender Wanduhr
  wie `view` (sonst 1/60 s je Bild; nur so zeigen sich Hänger, die ein langes Bild
  selbst auslöst, s. `max`; die ersten 2 s stehen getrennt als `Anlauf`), `--path name` über eine Kamerafahrt, `--json datei` schreibt alles samt Auflösungen, Schaltern und
  VSync-Zustand. Im Fenster gibt macOS auch ohne VSync höchstens die
  Schirmrate ab (120 Hz ≙ 8,33 ms), und die GPU taktet darunter herunter: auch
  `gesamt` und die Pass-Zeiten sind dann gestreckt. Kosten unter 8,33 ms misst
  nur der Offscreen-Lauf. Läuft ein zweiter Renderer, steht „UNTER FREMDLAST" dabei.
- **path** fährt eine Kamerafahrt ab (s. Kamerafahrten), als Bildfolge
  `NNNN.png` (`--out`, über 1 GB nur mit `--big 1`, der Aufrufer löscht sie) und/oder
  H.264 (`--mp4`, braucht ffmpeg und keine Einzelbilder; 1728 breit, crf 23, größer nur
  mit `--mp4-width`). `--from/--to`
  Ausschnitt in Sekunden, `--fps`, `--accumulate N` für die Referenzfahrt.
- **flicker**, **steady** beziffern Unruhe (s. Flimmern messen), Ergebnis als JSON
  (`--json`), das Fehlerbild nur mit `--map`.
- **sweep**: langsame Fahrt um den Blickpunkt (`--ramp schalter=a:b` fährt einen
  Schalter), meldet je Bild den Unterschied zum vorigen.

Schalter: `--set name=wert`, im Viewer per Taste. Die Liste druckt jeder Lauf, was sie tun, steht je
Modul in `SWITCHES`. `debug_view`: 1 Albedo,
2 Normale, 3 Tiefe, 4 Klasse, 5 Rauheit, 6 Bewegung (|Pixel| / 16), 7 Sonnen-
Sichtbarkeit, 8 Himmelslicht, 9 Abpraller, 10 Offenheit, 11 Geschichte der Aue (§ Aue), 12 zeitliche Verlässlichkeit (HDR.a). `height_res` und `sun_res`
gelten ab Start bzw. `R`. Eigene Kamera für shot, bench und path: `--eye x,y,z
--look x,y,z` (Welt). `rr path` und `rr bench` lassen mit `--sun von:bis` die Sonne
wandern (Grad Höhe).

## Ressourcen

Builds, Bilder und Clips sind schwer (Akku, GPU, Platte), mehrere Agenten teilen sich
einen Rechner:

- **Schleuse:** `shots.sh`, `motion.sh`, `clips.sh` und `bench-quiet.sh` starten jeden
  schweren Aufruf einzeln über `scripts/gate.sh`, `ab.py` alle fehlenden Bilder in einem Zug.
  `RR_GATE` muss gesetzt sein: auf ein Schleusen-Skript, das über den Start entscheidet (`RR_WER` nennt den Aufrufer), oder leer
  (`RR_GATE=`), dann laufen die Befehle direkt. Ende 75 heißt „jetzt nicht"; mit `RR_RESUME=1` später erneut gestartet, rechnen
  `shots.sh` und `motion.sh` nur, was noch fehlt. Eigene `cargo`-, `rr`-, `rc`- und
  `ffmpeg`-Aufrufe gehen denselben Weg: `. scripts/gate.sh; heavy <GiB> <befehl …>`.
- **`rr` direkt:** Jeder rendernde Befehl außer `view` startet sich selbst durch die
  Schleuse neu (`RR_GATE`, sonst die neben dem Export) und gibt deren Exit-Code zurück.
  Ohne Schleuse, etwa im frischen Klon, gilt nur die Sperre `/tmp/rr-schwer.lock` und die
  Akkugrenze (`RR_MIN_BATT`, 25 %). Fremdes, etwa ffmpeg, startet `rr locked <befehl…>`;
  `rr foreign` zählt Renderer, die laufen statt zu warten.
- **Sparsam schreiben:** Volle PNG gibt es nur von den drei Abnahmekameras, alles andere
  ist JPG (`RR_PNG=1` für volle PNG). Ausnahme ist der Vorrat von `ab.py`: Der nächste gelungene
  Vergleich räumt weg, was zwei Tage ungenutzt lag. Zwischenprodukte liegen in einem Temp-Ordner, der mit
  dem Skript verschwindet.
- **Aufräumen:** `scripts/aufraeumen.sh [<eigener Abgabe-Ordner>]` zeigt den Fußabdruck,
  `--ja` löscht nur Regenerierbares. Tests und clippy immer mit `--release`, sonst entsteht
  ein zweiter Build von mehreren GiB in `target/debug`.

## Licht und Luft

EIN Licht für alle Flächen: Felder über dem Grundriss (`src/fields/light/`, Tabelle
mit Formaten im Modulkopf), gelesen nur über `common/light.wgsl`, `common/sky.wgsl`
und `common/air.wgsl` (Gruppe 4, in allen Stufen nach `geometry` gebunden, dazu
Gruppe 1). Die Funktionen von `light.wgsl` und `air.wgsl` stehen dort im Kopf. Wie etwas arbeitet:

| Thema | Datei (`fields/`, `passes/`: `shaders/` und `crates/renderer/src/`) |
| --- | --- |
| Bergschatten, Verdeckung durch das Gelände | `fields/light/{sun,hull}.wgsl` |
| Himmelslicht und Abpraller, über mehrere Bilder verteilt | `fields/light/{horizon,bounce}.wgsl`, `fields/light/indirect.rs` |
| Schatten der Bäume | `fields/light/tree_shadow.rs`, `crown_*` in `common/light.wgsl` |
| Himmel, Farbe der Sonne | `fields/light/atmosphere.rs`, `common/sky.wgsl` |
| Kumuli, Türme, Hangwolken, Wolkenmeer | `common/clouds.wgsl`, `fields/light/{cloud_bank,tower_shape}.wgsl` |
| Talnebel, Dunst, Dampf, Luftvolumen | `fields/light/{fog_pool,air}.wgsl` |
| Wind und Böen für alle Verbraucher | `common/wind.wgsl`, `fields/wind.rs` |
| Schauer und Nässe | `common/shower.wgsl`, `passes/light/wet.wgsl` |
| Belichtung, Tonkurve, Lichter am Abend | `passes/tonemap/` |
| Möwen, Pollen, Blätter, Glühwürmchen | `passes/life/life.wgsl` |
| Übergang in einen neuen Weltstand | `fields/fade.rs`, `indirect.rs`, `then_*` in `common/light_fields.wgsl` |

- **Forward-Flächen:** `scene_color` enthält Himmel und Luft schon. Wer es bricht,
  wendet `air_between` nur auf seinen eigenen Anteil an (Beispiel `passes/water/water.wgsl`).
- **Stand der Sonne:** Die Vorgabe ist der warme Nachmittag (Wahl des Eigners, 2026-12-24): 19° hoch
  und 15° gegen den Export gedreht, auf der Meerseite von F2 und F3. Die Täler dort liegen in der
  Sonne, Talnebel und Flussdampf lassen den Fluss frei. Der goldene Abend (Stimmung `abend`) steht 13,5° hoch
  und 145° gedreht, in F1 rechts und in F2/F3 links hinter der Insel: Wände im Streiflicht,
  lange Schatten, der Glitzerpfad liegt neben der Insel statt dahinter. Verworfene Winkel: `EVENING` in
  `fields/light/mod.rs`.
- **Luftvolumen:** Eine Säule endet, wo sie samt Nachbarn unter Land oder Meer liegt (`buried` in
  `fields/light/air.wgsl`). Wer Luft hinter einer deckenden Fläche liest, bekommt keine echte.
- **Farbe der Kamera:** Weißabgleich in Kelvin (`camera_kelvin`), kein freier Farbton. Ein
  warmer Abgleich (7000) nimmt Himmel und Meer das Blau; die Wärme soll aus der Sonne kommen.
  Die Vorgabe (6250) macht besonnten Fels golden und lässt das Meer blau.
- **Klare Luft vor Sättigung:** Wirkt das Bild blass, zuerst `air_ap` und `air_layer` senken, dann
  erst `agx_saturation` heben. Der Dunst hob die dunkelsten 5 % des Lands von 53 auf 72 (von 255) und
  nahm ihm ein Drittel der Sättigung. `air_layer` 0,002 mit `air_ap` 0,11 trennte die Grate stärker, legte aber einen
  Schleier über Land und Meer, der Fels grau und Schatten blau machte. Den weichen Horizont hält `air_far`.
- **Belichtung** in zwei Schritten (`passes/tonemap`): global nach dem einfallenden Licht,
  dann lokal, wo der Berg die Sonne nimmt (`local_shadows`: Anteil der fehlenden Blenden;
  Führungsfilter in 1/10 der Auflösung). Gemessen wird das LICHT, nicht die Helligkeit im
  Bild: wer dunkle Flächen aufhellt, macht das tiefe Meer milchig, wer helle abdunkelt,
  den Himmel grau. Prüfgröße: besonntes Land im Bild wie in den Zielbildern rund 2,5
  Blenden über dem Schatten (p80/p15). Werden Schatten schwarz, ist zuerst die Tonkurve
  verdächtig, nicht das Licht: `--set tonemap=0` zeigt die Szene linear.
- **Stimmungen:** `--mood nachmittag|abend|morgen|sturm|tag|gegenlicht|schauer` (shot, bench, path, view und das
  Spiel samt `--still`). `nachmittag` IST die Vorgabe, die übrigen sind Schaltersätze über dem Abend
  (`set_mood`); keine lässt etwas von der vorigen stehen. Im Spiel wechselt
  Taste `L` Nachmittag → `abend` → `morgen` (Wolkenmeer) → `sturm` (dunkle Front mit Lichtlücken, starker Wind) →
  `tag`, und Taste `G` durch die Windstärken normal, Sturm, still, leicht (`wind_gust` und
  `veg_wind`). Der Schauer fehlt dort, seine Pipelines entstehen nur beim Start.
  `scripts/shots.sh` rendert sie mit. Glitzern und Lichtschächte zeigt der Schauer nur gegen die Sonne:
  `--orbit 17,10,20,2.27,0.45`.
- **Für den Film** (offline): `--quality film` (`riversim --still`, alle `rr`-Befehle) setzt volle interne
  Auflösung, `veg_full=1`, `surface_detail=2`, `cloud_quality=1`, `cloud_steps=2`, `sun_res=8192` und
  `water_veil_count=2.5` (`QUALITY` in `lib.rs`). Mehrere Proben je Bild: `rr shot|path --accumulate N`.
  Im Spiel blendet Taste `B` den Pinselring aus, dann formt auch kein Klick, der nächste holt ihn nur zurück; Standbilder und Fahrten zeichnen ihn nie.
- **Diagnose:** `white_world=0.12` zeigt nur das Licht, `wind_debug=1` den Wind in Falschfarben.

## Aufbau

```
crates/scene      Manifest + Puffer laden/prüfen (ohne GPU), synth-Generator, Tests der Ablehnungsgründe
crates/renderer   wgpu-Bibliothek
  src/frame.rs      Uniforms, Bind-Group-Layouts, PassInit/FrameCtx, Pipeline-Helfer, Jitter
  src/targets.rs    Render-Ziele, Formate, Flächen-Klassen (CLASSES)
  src/fields/       Register der Weltfelder (FieldStore), Stufe `fields` (FieldStage), Feld `height`
  src/passes/       mod.rs: die Bildkette (Passes::record); je Pass ein Modul
  src/camera.rs     Kamera → View/Reverse-Z-Projektion, Weltpunkt → Pixel
  src/shader.rs     WGSL von der Platte, #import "pfad", naga-Prüfung mit Datei:Zeile
  src/programs.rs   Shader, Layouts und Pipelines je GPU-Gerät nur einmal (`programs::Reused` statt `create_*`)
  src/switches.rs   Feature-Schalter (Name → f32), WGSL-Konstanten SW_<NAME>
  src/timer.rs      GPU-Zeit je Pass (Timestamp-Queries)
crates/viewer     Binärdatei rr
paths/            Kamerafahrten (JSON)
shaders/common    frame (Gruppe 0), surface, channel, aue (Gruppe 1), gbuffer_read (Gruppe 2), gbuffer_write, light_fields (Gruppe 4), light, sky, air, clouds
shaders/fields, shaders/passes/<name>   WGSL je Feld-Erzeuger bzw. Pass
```

## Ein Subsystem einhängen

1. **Stufe wählen** (Reihenfolge steht nur in `Passes::record`):

   | Stufe | Einhängepunkt | liest | schreibt |
   | --- | --- | --- | --- |
   | `fields` | `FieldStage::record`, Compute | Export, frühere Felder | Weltfelder |
   | `geometry` | `draw(&mut RenderPass, &FrameCtx)`, gemeinsamer Pass | Felder | G-Buffer, Tiefe |
   | `light` | `record(&mut CommandEncoder, &FrameCtx)` | G-Buffer (`read_opaque`) | HDR |
   | `forward` | `draw(…)`, gemeinsamer Pass | Kopien `scene_color`/`scene_depth` | HDR, Tiefe |
   | `air` | `record(…)` | fertige Tiefe (`read_opaque`) | HDR (mischen) |
   | `post` | `record(…)` | HDR, Tiefe, intern (`read_hdr`) | eigene Ziele |
   | `post` Tonemapping | `record(…)` | die Ziele davor | Ausgabe |

2. **Modul anlegen**: `src/passes/<name>/mod.rs` (Felder: `src/fields/<name>.rs`) mit
   `SWITCHES` (leer, wenn nichts erprobt wird, s. 7.) und `new(&PassInit)`, dann je eine Zeile bei `mod`, `SWITCHES`, Struct,
   `new`, `record` in der `mod.rs`. `new` läuft bei Start, `R` und im Spiel bei jedem Weltstand. Wer bildgroße
   Texturen hält (`init.targets.size`, intern), bekommt zusätzlich eine Zeile in
   `Passes::resize`: bei neuer Fenstergröße oder `render_scale` läuft nur das.
3. **Gruppen**: 0 Frame, 1 Geländefläche, Gerinne, Aue, 2 Bild, 3 gehört dem Modul, 4 Licht (nach `geometry`). Layout über
   `layouts.world(device, own)` (fields, geometry) bzw. `layouts.image(…)` (Rest),
   Pipelines über `GeometryPipeline::build`, `fullscreen_pipeline`, `compute_pipeline`.
   Eigene Layouts und Pipelines über `programs::Reused` (`device.group_layout(…)`, `device.render_pipeline(…)`),
   nie über `create_*`: Sonst übersetzt sie jeder Weltstand neu.
4. **Felder**: `init.fields.group(&["color", "sim_area"])?` lädt Export-Puffer bei Bedarf
   und liefert Layout + Bind-Group (Bindung k = k-ter Name; u8 aus `sim_*` ist `texture_2d<u32>`,
   i32 `<i32>`, sonst `<f32>`; `color` kommt linear an). Eigenes Feld: Textur anlegen,
   `init.fields.register("name", Field::new(textur, rect))`. In WGSL `sim_uv(xz)` für
   Raster der Sim-Abdeckung, sonst `world_to_field_uv(xz, rect)`.
5. **Geländehöhe** nur über `common/surface.wgsl`: `surface_height(xz)`, `surface_height_lod`,
   `surface_normal_lod`, `height_minmax`. Verfeinert wird in `shaders/fields/synth.wgsl`, letzter
   Schritt ist `channel_carve` (`common/channel.wgsl`).
6. **G-Buffer** nur über `gbuffer_pack(geo_surface(welt, normale, albedo, rauheit, CLASS_…))`
   (bewegte Geometrie setzt `world_prev`) und `gbuffer_load(pixel)`, `motion_at`, `depth_at`,
   `color_at`. Neue Klasse: Zeile in `CLASSES` (`targets.rs`). Licht und Luft: § Licht und Luft.
7. **Schalter** (nur bis zur Abnahme, `docs/ARCHITECTURE.md`): WGSL `sw(SW_NAME)`/`sw_on(…)`, Rust `ctx.switches.get("name")`. Wer nur
   bei neuem Stand rechnet, fragt `fields::Dirty` mit seinen eigenen Schaltern. Zeitliche Filter bei `ctx.accumulate` aus.
   Selbst gewählte Mip-Stufen: `+ lod_bias()` (≤ 0, das TAAU sammelt mehr Detail, als ein
   internes Pixel zeigt).
8. **Zeit**: `ctx.timestamps("stufe/modul")` bzw. `ctx.compute(encoder, "stufe/modul")`; Module
   in `geometry`/`forward` misst man an/aus, ohne eigenen Schalter gegen einen Stand ohne das Modul. Abgabe: `scripts/shots.sh`.

## Vegetation

`src/passes/vegetation/` (Shader `shaders/passes/vegetation/`). Alle Pflanzen der
Welt stehen ortsfest in EINEM Puffer; die Kamera wählt nur aus.

| Schritt | Datei | Wann |
| --- | --- | --- |
| Wasserabstand `veg_shore` (r fließend, g stehend, b umgelagerter Kies, a Meer; Welteinheiten bis 0,88) | `shore.wgsl` | neuer Stand |
| Standort `veg_site` (Baumdichte, Nadelholz, Alter, Wuchshöhe), `veg_ground` (Gebüsch, Schilf, Gras, Feuchte) | `site.wgsl` | neuer Stand |
| Bäume mit Konkurrenz um den Kronenraum, Unterwuchs, Totholz, Bestands-Körper | `place.wgsl` | neuer Stand |
| Kronenfeld `crown` samt Mips | `crown.wgsl`, `crown.rs` | neuer Stand |
| Gras, Kraut, Blüten, Farn um die Kamera (4 Ringe), angehängt an den Pflanzen-Puffer | `meadow.wgsl` | je Bild |
| Frustum, Gelände-Verdeckung, Kartensymbol, Detail, Instanzlisten | `cull.wgsl`, `view.rs` | je Bild |
| Zeichnen, Wind | `tree.wgsl`, `wind.wgsl` | je Bild |

- **Ökologie** steht nur in `site.wgsl` (wo und wie alt), `species.wgsl` (welche Art,
  welcher Ton), `succession.wgsl` (Aue, Altarme) und `community` in `meadow.wgsl` (Bodengesellschaften).
  Wo Wasser ist, erfährt sie nur aus `cs_seed` in `shore.wgsl`.
- **WO Wald steht**, sagt allein `forest`, die Waldmaske der Sim (`SimRender.ForestCanopyMask`). Wächter:
  `trees_follow_the_forest_mask`. Messen: `rr cover <export> --out bild.png` (Rot
  Baumdichte, Grün gedeckter Anteil, Blau Maske; `--aggregate 1`: mit den Bestands-Körpern der Ferne).
- **Wie es arbeitet**, steht im Code: `blades.rs` (Halme), `common/meadow_tone.wgsl` (Farbe der Wiese),
  `turf_sun` in `passes/light/light.wgsl` (Licht im Halmfeld), `library.rs` (Meshes, Laub-Elemente und ihr
  Rang), `cull.wgsl` (Detail nach Bildfläche), `clumps.rs` (Bestands-Körper), `crown.wgsl` (Kronenfeld),
  `wind.wgsl` (Schwingung), `tree.wgsl` (Flags, Instanz-Bits), `flora/src/lobed.rs` (Laubkronen).
- **Eigenverschattung:** für Bäume zählt die stärkere von `surface_ao(s)` und `crown_sky_transmit`, nicht das
  Produkt, denn das Kronenfeld enthält auch den eigenen Baum.
- **Qualitätsstufe:** `veg_full=1` (fünffaches Dreiecks-Budget, keine Bestands-Körper), für Filme.
- **Zweite Ansicht** (Schattenkarte): `cull_depth(encoder, ctx, view_proj, px)` vor,
  `draw_depth_only(pass, ctx)` im Tiefenpass; Muster `Renderer::vegetation_depth`.

Prüfen: `--set debug_view=1 --set veg_debug=1` (Art), `2` (Alter); Bestands-Körper sind
magenta. `rr sweep … --arc 0 --zoom 1 --ramp veg_budget=0.45:0.3` zeigt nur LOD-Wechsel.

## Oberfläche (Gelände, Fels, Material)

| Baustein | Ort | Schalter |
| --- | --- | --- |
| Geometrie-LOD: Halbierung der längsten Kante mit räumlichem, gesättigtem Maß (rissfrei, Morph) | `passes/terrain/lod.rs` | `terrain_px` (längste Kante in Pixeln), `terrain_morph` |
| Höhen-Synthese 512² → 4096²: Abfluss ab `sim_area`, Abtrag ab Mindest-Einzugsgebiet, Härte aus der Schichtfolge, Mittel an die Sim gebunden | `fields/synth.{rs,wgsl}` | `surface_synth` (Stärke), `surface_talus` (Schuttkegel), `surface_route` (Rinnen laufen zusammen) |
| Fels als räumliche Verschiebung: Wandstufen (Härtewelle der Sim), Bänke, Pfeiler, Klüfte, Bruchflächen | `common/{strata,geology}.wgsl` | `surface_rock` |
| Felskörper aus Klötzen: ebene Bruchflächen je Kluftzelle in zwei Größen und Absätze entlang der Schichten, vor den Halden in der Höhe; Kluftrichtung, Kluftabstand und Bankstärke je Körper (rund 850 m) | `shaders/fields/synth.wgsl` (`crag`), `common/geology.wgsl` (`rock_body`) | `surface_crag` |
| Material Makro → Meso → Mikro, Scans mit Hex-Tiling, durch ihr Mittel geteilt | `shaders/fields/relief/{material,shore,fields}.wgsl` | `surface_material`, `surface_micro`, `surface_debug` 1–7 |
| **Relief-Clipmap:** Form, Normale, Verdeckung und Material gebacken; Weltstufe 2048² mit Mips, bis 4 Fenster um die Kamera (5,5 → 0,34 m·100 je Texel) | `fields/relief/`, `shaders/fields/relief/bake.wgsl` | `relief_res`, `relief_levels`, `relief_budget` |
| Je Bildpunkt nur, was das Relief in der Aufsicht nicht auflöst: feiner Bruch, Bänke an Wänden, Felswand-Scan | `passes/terrain/terrain.wgsl`, Bruch-Würfel `fields/relief/fracture.rs` | `surface_detail`: 0 aus, 1 Bruch aus dem Würfel, 2 im Raum gerechnet (Qualitätsstufe) |
| Naher Boden: Fels-Scan in drei Größen, Wiese, Kies und Anbruch in zwei, je Bildpunkt | `terrain.wgsl` (`rock_scan`, `near_detail`) | `surface_near` |
| Sand und Schnee: Windrippel, Korn, Spülsaum, Glitzern; Schnee nach Rinne, Absatz, Schatten und Wind verteilt, mit Dicke im Relief | `passes/terrain/loose_detail.wgsl`, `shaders/fields/relief/{fields,material,bake}.wgsl` (`snow_*`) | `surface_loose` |
| Moos und dünner Rasen auf Absätzen im Fels | `terrain.wgsl` | `surface_moss` |
| Mittlere Skala der Wände, trägt sie aus der Ferne: Schichtstufen mit Schattenfuge, abgesetzte Pfeiler, dunkler Rinnengrund | `shaders/common/geology.wgsl` (`ledge_*`), `terrain.wgsl`, `material.wgsl` | `surface_ledges` |
| Erosionsweg: Rinnen der Sim durchbrechen die Stufen (Kerbe), darunter Schuttfächer im Ton der durchbrochenen Bank; Bänke je Pfeiler versetzt, geneigt, auskeilend | `geology.wgsl` (`ledge_at`, `gully_cut`), `material.wgsl` (`breach_fan`) | `surface_breach` |
| Aue: Wälle, Senken und Altarme aus `common/aue.wgsl` in der Höhe (vor `channel_carve`), Boden nach Lage und Alter: Kies auf jungen Wällen, feuchter Auelehm in Senken, Torf in Altarmen | `shaders/fields/height.wgsl`, `shaders/fields/relief/floodplain.wgsl` | `aue_relief`, `aue_ground` |
| Deltas: Vor einer Mündung schüttet die Sim eine ovale Platte knapp über dem Meer auf. Hauptrinne, zwei bis drei Arme, Bänke längs zur Strömung, Sandzungen zur Küste; die Form gleitet von Stand zu Stand, ein verlassenes Delta bleibt liegen | `scene/src/channel/delta.rs`, Feld `delta`, `shaders/fields/height.wgsl` (`delta_relief`) | `delta_relief` |
| Platten ohne Fluss: ortsfestes Muster aus Rinnen, Lagunen und Bänken; das Meer reicht bis darunter (`plate` in `scene/src/channel/still.rs`) | `shaders/fields/height.wgsl` (`plate_relief`) | `delta_relief` |
| Blöcke und Haufen (`lithos`) an Halde, Wandfuß, Ufer, Riffel, Küste, Schwemmkegel: gesetzt je Stand, Auswahl und LOD je Bild | `shaders/fields/relief/boulders.wgsl`, `passes/boulders/` | `boulders` |

- **Kosten je Bildpunkt:** Wiese, Schutt und Ufer lesen fern drei Relief-Texturen, sonst nichts; nah
  kommen ein bis zwei Scans dazu, ausgeblendet nach Pixelgröße (`near_detail`). Fels kostet dazu höchstens drei Projektionen
  (je Scan-Farbe und -Normale), zwei Abgriffe in den Bruch-Würfel und an Wänden die Bankung, bis 0,12 Welt je Bildpunkt.
  Zerlegen: `surface_detail=0|1|2`, `boulders=0`, `terrain=0`, `vegetation=0`, `relief_res`, `relief_levels`.
- **Boden für den Bewuchs** (`fields::Ground` entsteht VOR `VegetationPass::new`, die Felder sind dort bindbar):
  `surface_top` (R32F, Raster und Mips wie `height`) ist die sichtbare Fläche samt Fels, der Fuß einer
  Pflanze steht auf `surface_top(xz)`. `relief_weights` (Rgba8, 2048², Mips) sagt, was dort liegt: R Fels,
  G lose Steine, B nass. Aus der Neigung von `surface_top` und diesen Anteilen entscheidet `site.wgsl`, was
  wächst: kahl bleiben Wände, Überhänge und offener Schutt. Beide gelten für den aktuellen Stand, wenn `prepare(…, height = true)` läuft.
- **Wie es arbeitet**, steht im Code: `fields/relief/mod.rs` (Relief, `surface_top`), `fields/synth.rs`
  (Synthese in Scheiben, `surface_keep`, `Blocks`), `Renderer::strike` und `raised_at` in
  `shaders/fields/relief/fields.wgsl` (Fels nach einem Strich), `passes/terrain/lod.rs` (warum kein CDLOD),
  `common/relief_shade.wgsl` (Verdeckung im Relief), `shaders/fields/relief/shore.wgsl` (Ufer),
  `common/meadow_wind.wgsl` (Wind auf der Wiese).
- **Flags im G-Buffer** (Gelände, Klassen `terrain`/`rock`): 1 nass, 2 Schnee und Eis, 4 Böe (`FLAG_GUST`), 8 locker.
- **Bindung an die Sim** hat Vorrang vor der Form: Was Halden und Zacken aufschütten, geben die Hänge
  ringsum her (`cs_settle`). Feste Schranken: Mittel über 16×16 Zellen ≤ 0,15 Welt, Gesamtmittel ≤ 0,01
  (`RR_GPU_TESTS=1 cargo test --release --test gpu synthesis`, mit `RR_TEST_EXPORT=<ordner>` auch gegen
  einen Export). Rinnen bleiben im Einzugsgebiet der Sim (`surface_route`, Test `gullies_keep_…`).
- Scans: `assets/materials/` (CC0, MANIFEST dort), anderer Ordner über `RR_MATERIALS`.
- Schichtdicke und Provinz-Anteil der Lithologie stehen als Konstanten in `strata.wgsl`
  (Produktionswerte aus `sim.config`); der Loader reicht sie noch nicht durch.

## Wasser und Gerinne

Der Wasserspiegel ist ein Feld, keine Geometrie. `scene::channel` (CPU, ohne GPU
testbar) rechnet einmal je Szene aus Mäander-Läufen, D8-Netz, Altarmen, `filled`,
Eis und Meeresspiegel die Raster `water_level`, `channel`, `flow_velocity` und `water_quality`;
`common/channel.wgsl` (Gruppe 1, überall mit `surface` gebunden) ist der einzige Lesezugang. Kanäle
und Formate: Kopf von `crates/renderer/src/fields/water.rs`.

`channel_carve` klemmt jede Geländehöhe zwischen Unter- und Obergrenze: im
Wasser ist das Ergebnis W − Tiefe, am Ufer mindestens W + 0,008. Es addiert
nichts, die Verfeinerung darunter ist beliebig.

| Baustein | Ort |
| --- | --- |
| Läufe, Bäche (pendeln auf flachem Grund, beginnen am Eisrand), Zusammenflüsse | `scene/src/channel/{network,station}.rs` |
| Querprofil, Blöcke in Schnellen, Farbgrenze hinter Zusammenflüssen | `section.rs` |
| Fracht, Gletschermilch, Huminstoffe: Quelle je Zelle, stromab über den D8-Baum summiert, Seen klären | `quality.rs` |
| Altarme: WELCHER Bogen Wasser führt, sagt allein `floodplain::visible_arms` (offen unter 0,3, Sumpf bis 0,6, darüber trocken). Zeugen bringen Spiegel und Bett mit. Ein Spiegel je Bogen, keine Strömung, Wasserlinsen am Lee-Ende; dem Stillwasser der Sim ist die Fläche entzogen | `oxbow.rs` |
| Verlassene Betten: Ein großer Lauf ohne Zufluss verliert zuerst Strömung und Schaum. In den Kolken bleibt Wasser stehen und verlandet über Jahrhunderte, Riffel fallen trocken und zeigen ihren Kies. Verlegt der Pinsel den Lauf, liegt sofort nur Kies da | `memory.rs` (`dried`) |
| Wandernde Läufe: Zwischen zwei Weltständen rückt das Land mit seinem Lauf (`drift`), neue Betten öffnen sich mit eigener Uhr (`opening`). Untergräbt der Lauf einen Hang, weicht dessen Wand als Ganzes, und das alte Land davor steht, bis ihre Kante es erreicht (`wall`) | `drift.rs`, `opening.rs`, `wall.rs` |
| Stillwasser aus `filled` > `heights`: Seen (tief genug, ≥ 8 Zellen), in der Aue auch flache Tümpel (≥ 4 Zellen) mit Bett und Ufer aus der Mulde der Sim. Staupfützen, die für ihren Durchfluss viel zu klein sind (enge Schluchten), laufen vorher aus (`Input::drain_plugs`). `filled` stammt vom Anfang des letzten Sim-Schritts, `heights` von seinem Ende: `channel::held` senkt den Spiegel schon beim Anlegen der Szene auf das, was der jetzige Boden hält, sonst stünde der Abtrag des Schritts als Wasser am Hang | `still.rs`, `mod.rs` |
| Gischt-Quellen (Fall, Aufschlag, Felsküste) und Becken unter Fällen (`Station::pool`, im Feld `channel` Riffel 1…2, gelesen als `Channel::boil`) | `spray.rs`, `station.rs` |
| Strömungssimulation: Flachwasser auf Kacheln mit Fluss oder Küste, Deckel je Bild | `passes/water/sim.rs`, `sim*.wgsl` |
| Wasserfläche für Fluss, See und Meer: Seegang, Strandsicht, Schaum, Fälle, Farbe, Spiegelung | `shaders/passes/water/{water,waves}.wgsl` |
| Gischt und fallende Fetzen | `shaders/passes/water/spray.wgsl` |

Ideen aus MIT-Projekten, neu geschrieben, kein Code übernommen:
[Ultra-Water](https://github.com/IanCadle/Ultra-Water) (Schaum aus Stauchung und Zellwänden, Licht im
Kamm), [swash](https://github.com/Zicore/swash) (Schaum reißt von innen auf, Lebensdauer am Strand),
[WateryJS](https://github.com/maxliebscher/WateryJS) (mitgeführte Muster in versetzten Phasen). Für die
Fälle ebenso [a-water](https://github.com/Dante83/a-water) (Weiß als Schicht aus Luftblasen, MIT).

**Standbilder** ohne Fenster: Befehle in § Bilder. Mit `--timings` läuft das Wasser nach jedem Bild 1,5 s
weiter, die nächste Ansicht zeigt es also später: Vergleiche nur Läufe mit denselben Angaben.

**Zwei Fassungen vergleichen** (`scripts/ab.py`, braucht Python ab 3.10 und Pillow ab 9.1): gleiche Welt, gleiches Jahr, gleiche
Kamera, in einem Aufruf. Vor der Änderung einmal ablegen, danach gegen den Arbeitsbaum (`.`) halten:

```sh
scripts/ab.py keep vorher
scripts/ab.py shot  vorher . welten/1337-020000 --orbit 17,10,16,0,0.55 --orbit 30,21,2.2,-0.87,0.16
scripts/ab.py glide vorher . welten/1337-020000,welten/1337-020015 --orbit 17,10,16,0,0.55   # Übergang
scripts/ab.py keep  vorher --play           # statt der ersten Zeile, also vor der Änderung: samt Spiel und Simulation (baut auch Swift)
scripts/ab.py play  vorher welt.rsworld     # spielen, der eigene Spielstand bleibt unberührt
```

Jede Seite wird nur einmal gerendert, beim nächsten Versuch rechnet nur noch die geänderte. Die Tabelle
nennt je Bild den Unterschied, dazu einmal das Rauschen (A doppelt, nur erster Stand und erste Kamera). Es zählt die
`fläche`, der Mittelwert des Quadrats aus 32×32 Pixeln, das sich am meisten unterscheidet, über dem Doppelten des
Rauschens und über 0,1 von 255.
`exports/ab/<A>+<B>/` zeigt die größten Stellen des letzten Vergleichs.
Gebaut wird in `target/ab` (knapp 1 GiB, beim ersten Mal kalt), damit sich `ab.py` und eigene Baue in
`target/release` nicht gegenseitig alles neu übersetzen lassen.
Zweimal dieselbe Fassung ist ein Fehler, kein „kein Unterschied“. `keep` überschreibt nichts: je Änderung ein
neuer Name, alte Fassungen (rund 15 MB, mit `--play` rund 35 MB) von Hand aus `exports/ab/fassungen` löschen, ihren Spielstand (je Welt rund
100 MB) aus `exports/ab/spielstand`. Prüfung ohne GPU:
`python3 scripts/test_ab.py` (braucht Pillow, `rustc` und `git`).

Wächter: `scene/src/channel/tests.rs` (mit `RR_EXPORT_ROOT` auch an den echten
Exporten), `carved_height_keeps_the_water_contract` und
`simulated_water_is_balanced_and_flows_downstream` (GPU). Stützpunkte an einem Ort:
`cargo run --release -p scene --example stations -- <export> x z radius`.

## Aue

Woher der Fluss kam: `scene::floodplain` rechnet einmal je Szene (nach dem Gerinne) aus
`sim_barAge` und `sim_oxbow_*` die Felder `aue_time`, `aue_form`, `aue_chron`
(Kanäle: Kopf von `crates/scene/src/floodplain/mod.rs`; Stufen und Zusicherungen: `crates/scene/README.md`
§ Aue-Felder).
Einziger Lesezugang ist `common/aue.wgsl` (Gruppe 1), auch im Erzeuger der Höhe.

`debug_view=11` legt Alter, Rippen, Brüche und Altarme in Falschfarben über das Bild.
`aue_relief` (Schalter) legt die Form ins Höhenfeld (`shaders/fields/height.wgsl`). Wächter: `aue_reads_the_same_on_gpu_and_cpu`.

## Bild über die Zeit

**Kette** (`post`): HDR intern → `taa` (Verlauf in AUSGABEGRÖSSE) → `dof` und `bloom`
rechnen ihre Ebenen in halber Ausgabegröße → `tonemap` schärft, legt die Ebenen
darüber (`compose.wgsl`) und belichtet, alles in EINEM Vollbild-Pass ohne
Zwischenbild. Optik nach der Hochskalierung, weil Tiefenschärfe und Bloom sonst das
Flimmern des Einzelbilds breit streuten; halbe Größe genügt, beide sind weich. Leichte
Tiefenschärfe (`dof` ≤ 0,25, so `natur`) kommt ohne Ebenen aus, erst `diorama` legt sie
an (44 MB bei 3456×2104).

**Große Fenster:** `out_max` begrenzt die Ausgabegröße in Megapixeln, Vorgabe 0 = unbegrenzt. Mit 7,5 bleibt
3456×2104 (7,3) unberührt; darüber rechnen TAAU, Bloom und Belichtung kleiner, und das Tonemapping zieht mit
begrenzter Schärfung auf das Fenster hoch (`fs_scaled`). Die Regelung (`pace.rs`) arbeitet innerhalb dieser Größe.

**Optik:** `--look klar|natur|diorama` setzt Tiefenschärfe, Bloom und Schärfung
zusammen (`LOOKS` in `passes/compose/mod.rs`); ohne gilt `dof=0`.

**Vertrag fürs TAAU** (Kopf von `passes/taa/mod.rs`, Regeln in `shaders/passes/taa/taa.wgsl`):

- Wer eine Fläche bewegt, setzt `world_prev` (Wind, Morph). Wer nur ihre FARBE bewegt (Kaustik, wandernder
  Wolkenschatten), meldet das über `HDR.a`: 1 ruhig (Vorgabe), 0 reaktiv.
- Bildrauschen (Kronen- und Kontaktschatten) addiert `noise_phase()`: das TAAU
  mittelt es weg, ohne TAAU steht ein festes Muster.
- Was am Bild hängt, nimmt `lod_bias()`; Standort und Geometrie
  nehmen `surface_level` (ohne Versatz).

**Zwischenbilder, eigener Interpolator** (`renderer/src/between/own.rs`, Shader `shaders/between/`): rechnet aus
zwei fertigen Bildern in Ausgabegröße das zu jeder Phase dazwischen, bei 40 echten Bildern auf 120 Hz also
die bei 1/3 und 2/3. Ohne Metal, die Bewegung kommt aus denselben Quellen wie beim TAAU. Je Paar einmal
`Own::prepare`, je Zwischenbild `Own::phase`. Wer kein `Own` baut, zahlt nichts. Regeln:

- Die Bewegung kennt nur das jetzige Bild. Sie wird zur Phase nach vorn gestreut, das Vorderste gewinnt.
- Was nur in einem der beiden Bilder zu sehen ist (verdeckt, aufgedeckt, am Bildrand), kommt allein aus dem.
- Wo beide Bilder sich trotz Bewegung widersprechen (Glitzern, Schatten, Laub), zählt das zeitlich nähere.
- Grenze: Was im jetzigen Bild schon draußen liegt, hat dort keine Bewegung. Verlässt ein Vordergrund das Bild,
  steht sein letztes Stück bis t < ½ am alten Platz, danach erscheint der Grund. Falsch ist nur sein Weg am Rand:
  im NumPy-Modell (512×384 Pixel, 60 Pixel hinaus) höchstens 1,6 % des Bilds bei einem Block von 120×100, bis
  2,5 % bei einem von 60×100, der dabei ganz verschwindet.

**Kamerafahrten** (`paths/*.json`, Format im Kopf von `crates/viewer/src/path.rs`) gelten für jede Welt.
`fluss` ist die Abnahmefahrt, `umkreisung` ein Kreis um die Übersicht. Sie brauchen die drei Exporte aus
`record -- exports --views 1` (Kopf von `crates/sim/examples/record.rs`): Andere Stände haben nur eine
Platzhalterkamera, Fahrten nehmen sie für alle drei Ansichten. Die Abnahmekameras als `--orbit`:

| Ansicht | `--orbit x,z,abstand,yaw,pitch` |
| --- | --- |
| nah | `17,10,16,0,0.55` |
| tal | `-37.467,2.425,30,-1.0075,0.4` |
| diorama | `9.509,19.364,54.433,0.7,0.62` |

**Flimmern messen** (`rr flicker`, Verfahren und Größen im Kopf von `flicker.rs`).
`--set stress=1` schaltet den Härtetest dazu (dünne Kronen, Rauschen im Boden),
`stress=2` mit Wind.

**Zwei Renderer oder Stände vergleichen.** `rr steady`
misst fertige Clips derselben Fahrt mit demselben Maß, ohne Tiefe oder Bewegungsvektoren
eines der Renderer: Startschätzung aus Kamera und nackter Sim-Höhe, danach sucht
jeder 8×8-Block seine Verschiebung im Bild selbst. Was als Bewegung erklärbar
ist, zählt nicht; `je Detail` teilt durch die Feinstruktur, damit Unschärfe
nicht gewinnt; `sprung%` sind Blöcke, deren Helligkeit springt. `rr flicker`
bleibt das genauere Maß für `rr` allein.

**Grenze von `rr steady`: dichtes nahes Laub.** Gemessen 2026-12-22 auf `fluss`, 5,9 bis
6,7 s (Stand `ad846a94`, 1728×1052, jedes Bildpaar, erste halbe Sekunde, ganzes Bild):

| Folge | sichtbar % | sprung % | je Detail |
| --- | --- | --- | --- |
| TAAU | 5,3 | 2,2 | 0,67 |
| Referenz, 24 gemittelte Bilder je Kamera | 11,5 | 3,0 | 0,70 |
| TAAU, `veg_wind=0` | 5,3 | 2,2 | 0,67 |

Die saubere Referenz schneidet schlechter ab als das TAAU: 8×8-Blöcke erklären die
Parallaxe einzelner Blätter nicht, je schärfer das Laub, desto „unruhiger“. Weichzeichnen
gewänne hier. Regeln daraus: Nahe Kronen beurteilt `rr flicker --reference` (`fehler` und
`flimmern`). `rr steady` vergleicht zwei Renderer nur bei gleicher Tiefenschärfe, beide mit
oder beide ohne.

## Koordinaten

Rechtshändig, +Y oben, Blick entlang −Z, vertikales fov. `Camera` nimmt `world_from_camera`
unverändert (View = Inverse), die Projektion rechnet mit Reverse-Z.

## Abhängigkeiten

Versionen in `Cargo.toml` und den Kisten. MP4 schreibt ein installiertes ffmpeg. Toolchain: Rust 1.100, Edition 2024.

## Offene Punkte

- Wasser: Die Fahne der Schaumkronen ist aus der Form der Welle geschätzt, nicht mitgeführt.
  In 1728×1052 zeigt der Fluss weniger Weiß als in 3456×2104, weil seine Flocken dort kleiner als ein Pixel sind.
- Wasser: der Sehstrahl muss fallen (Kamera nie unter der Wasserfläche); Bäche unter
  fünf Texeln Breite sind nicht simuliert.
- Vegetation: Verdeckung nur durch das Gelände (kein Hi-Z).
- Oberfläche: Das Relief backt je Weltstand noch 60 bis 100 ms GPU.
