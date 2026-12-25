# River Renderer – Architektur (Issue #344)

Landschaftsrenderer von River Sim in Rust/wgpu/WGSL. Liest Weltstände: live über die
Swift-Brücke (`crates/sim`, `crates/simbridge`) oder eingefroren (`EXPORT_FORMAT.md`).
Zielgerät: M4 Max, Metal.

## Leitidee

Eine generische Engine kennt Dreiecke und Texturen. Wir kennen je Geländepunkt
Gestein, Abfluss, Sediment, Bankalter, Bewuchs, Eis und Geschichte. Der Renderer
leitet daraus auf der GPU **Felder** ab (verfeinerte Höhe, eingeschnittenes
Bett, Material, Strömung, Licht) und zeichnet alle Flächen aus denselben
Feldern: ein Gelände, ein Bett, ein Wasser, ein Licht.

## Aufteilung

```
experiments/river-renderer/
  Cargo.toml                 # Workspace, eigenes Cargo.lock
  crates/scene/              # Manifest + Puffer laden und prüfen, ohne GPU (CI-tauglich)
  crates/renderer/           # wgpu-Bibliothek: Kontext, Feld-Stufen, Pässe
    src/fields/              # Register der Weltfelder und ihre Erzeuger (Compute)
    src/passes/<name>/       # je Pass ein Modul mit eigenen Texturen; Pipelines teilt programs.rs je GPU-Gerät
  crates/viewer/             # Binärdatei `rr`: view | shot | path | bench | side | …
  shaders/                   # WGSL, zur Laufzeit von der Platte geladen, `#import "datei"`
  exports/                   # gitignoriert
  docs/  research/
```

Regeln, damit mehrere Agenten parallel bauen können:

- **Ein Pass = ein Modul = eigene WGSL-Dateien.** Gemeinsame Typen stehen in
  `renderer/src/frame.rs` (Kamera-, Sonnen-, Zeit-Uniforms, Layouts),
  `targets.rs` (G-Buffer, Klassen), `fields/mod.rs` (Feld-Register) und
  `shaders/common/*.wgsl`. Wer dort etwas ändert, hält die
  Änderung klein und additiv.
- **Ein Schalter lebt nur in der Testphase.** Solange ein Verfahren erprobt wird, darf es im selben Build
  abschaltbar sein (`--set name=0|1|wert`, im Viewer per Taste). Nach der Abnahme durch den Eigner geht der
  Schalter samt unterlegenem Zweig raus. Bleiben darf, was Gütestufen oder Stimmungen setzen, was ein
  Test an- oder abstellt, um etwas anderes getrennt zu prüfen (`channel_carve=0`), und was nur der Diagnose
  dient (`debug_view`). Ein Test, der nur den Schalter selbst prüft, ist kein Grund. Den Vergleich mit/ohne,
  der zu jeder Abgabe gehört, macht danach `scripts/ab.py`: den Stand davor mit `keep` ablegen, dann gegen den
  Arbeitsbaum vergleichen.
- **Linear, HDR, Reverse-Z.** Zwischenziele `Rgba16Float`, Tiefe `Depth32Float`
  mit umgekehrtem Z, Tonemapping erst im letzten Pass.
- **Shader ohne Neubau.** WGSL liest jeder neue Renderer von der Platte (`R` lädt neu).
  Übersetzt wird je GPU-Gerät nur, was sich geändert hat.
- **Bild zuerst.** `rr shot <export> --out bild.png` rendert die Export-Kamera in
  Exportgröße ohne Fenster; jede Abgabe enthält Bilder für `nah`, `tal`,
  `diorama`, keine Optimierung auf eine einzelne Kamera.
- **Keine Kulissen.** Nichts wird für einzelne Koordinaten modelliert; alles
  folgt aus den Feldern und gilt für jede Welt.

## Bildkette

Fest, ohne Render-Graph, vollständig in `Passes::record`
(`renderer/src/passes/mod.rs`); Einhängepunkte je Stufe: README § Ein Subsystem
einhängen.

```
fields → geometry → light → Kopie scene_color/scene_depth → forward → air → post
```

Alles bis `air` läuft in interner Auflösung (`render_scale`, Vorgabe 0,67 je
Achse), `post` rechnet in Ausgabegröße (README § Bild über die Zeit).

Im Spiel (und im Viewer-Fenster mit VSync) regelt `renderer/src/pace.rs` diese Auflösung nach
der GPU-Zeit und hält den Abstand der Bilder fest: 60 Bilder/s, wo die GPU das schafft, sonst
ruhig 40. `dyn_scale=0` schaltet das ab, `dyn_min` ist die kleinste Auflösung. Ein Wechsel
behält den Verlauf von TAAU und Wolken und lässt die Detailstufen stehen. Bis kurz vor dem Beginn des
nächsten Bilds schläft im Spiel die Ereignisschleife (`Pace::spare`, `about_to_wait`), damit Eingaben aus
dieser Zeit noch ins Bild kommen.

Mit `between=1` (experimentell, im Fenster des Spiels ab Werk) zeigt das Spiel zwischen zwei echten Bildern ein oder
zwei gerechnete, wenn die GPU Luft hat:
`renderer/src/between/` hält die Bilder, entscheidet und rechnet (`own.rs`, zum Vergleichen MetalFX), `pace.rs`
teilt den Takt, `crates/game/src/twice.rs` ist der Ablauf (`crates/game/README.md` § Zwischenbilder). Damit das
wartende echte Bild nicht hinter der ganzen nächsten Szene ansteht, reicht der Renderer diese dort in zwei Hälften ein
(`Renderer::halves`, `finish`). Jedes Bild eines Fensters geht durch `Screen::present`.

| Ziel | Format | Inhalt |
| --- | --- | --- |
| Tiefe | Depth32Float, Reverse-Z | gelöscht 0 = fern |
| `gb_albedo` | Rgba8UnormSrgb | Albedo (linear geschrieben), A Rauheit |
| `gb_normal` | Rg16Float | Weltnormale, oktaedrisch (Hauptachse y) |
| `gb_id` | R32Uint | Klasse 4 Bit · Flags 4 · Instanz 24 |
| `gb_motion` | Rg16Float | uv jetzt − uv Vorbild, ohne Jitter |
| HDR, `scene_color` | Rgba16Float | linear; nach `light` samt Himmel und Luft; HDR.a = zeitliche Verlässlichkeit (1 ruhig, 0 reaktiv) |
| `post` | Rgba16Float, AUSGABEGRÖSSE | HDR nach TAAU, Tiefenschärfe, Bloom |

`geometry` ist EIN Render-Pass (Löschen beim Laden), damit die Tile-GPU den
G-Buffer nur einmal schreibt; ebenso `forward`. Packen und Lesen nur über
`gbuffer_write.wgsl` und `gbuffer_read.wgsl`.

**Geländefläche:** das Feld `height` (Welt-Y, R32Float, Vorgabe 4096², Mips =
Mittel) und `height_minmax` (Rg32Float, konservativ auch für bilineares Lesen)
decken dasselbe Weltquadrat wie die Sim-Raster ab, eine halbe Zelle über die
äußeren Knoten hinaus (`Field::rect`, `sim_uv`). Gelesen wird nur über
`common/surface.wgsl`.

**Licht:** Sonnenschatten, Himmelslicht, Abpraller, Himmel und Luft liegen als Felder in
Gruppe 4 (`fields/light/`) und werden nur über `common/light.wgsl`, `sky.wgsl` und
`air.wgsl` gelesen. Kein Pass rechnet eigene Schatten oder eigenen Dunst.

**Wasser und Bett:** eine Quelle, `crates/scene/src/channel` (CPU). Sie liefert
Spiegel, Bettgrenzen und Strömung als Felder; die Höhen-Synthese endet mit
`channel_carve`, der Wasser-Pass liest denselben Spiegel (README § Wasser und Gerinne).

## Bildaufbau (Hauptlinie)

1. Feld-Stufen (Compute, bei Szenenwechsel bzw. amortisiert): Höhen-Verfeinerung
   mit Geologie, eingeschnittenes Bett, Materialfelder, Strömungsfeld,
   Höhen-Pyramide (min/max) für Strahlen, Himmels- und Gelände-GI.
2. Sichtbarkeit: G-Buffer (Gelände als Kacheln aus Kantenhalbierung mit Verschiebung im
   Vertex-Shader, Fels mit Vektor-Verschiebung, Vegetation GPU-instanziert).
3. Licht: Sonne aus der Schattenhöhen-Klammer (Weltfeld), Kronen als Dichtefeld, nah
   Schattenkarte der Bäume; Himmel und Abpraller aus den GI-Feldern.
4. Wasser: eigene Fläche über dem gezeichneten Bett, Brechung und Tiefenfarbe
   aus der tatsächlichen Szenentiefe, Strömung aus dem Strömungsfeld.
5. Atmosphäre: physikalischer Himmel, Luftperspektive, volumetrische Wolken und
   Nebel mit Lichtstreuung.
6. Nachbearbeitung: TAA, Bloom, Tiefenschärfe, Tonemapping.

Radikale Gegenentwürfe leben in eigenen Worktrees und teilen `crates/scene`.

## Messen

`rr bench` rendert kontinuierlich bei eingefrorener Szene, offscreen oder im
maximierten Fenster, und meldet Mittel, Median, p95 und p99 der Bildzeit samt
interner Auflösung, `rr flicker` die zeitliche Instabilität einer Kamerafahrt. Zeitmessungen auf dem Mac nur ohne
fremde GPU-Last (`rr foreign` meldet 0; `rr bench` kennzeichnet Fremdlast selbst).
Screenshot-Läufe sind davon ausgenommen.

Wann ein Bild wirklich am Schirm stand, weiß nur `renderer/src/shown.rs` (macOS, Fenster): je Bild Art, Inhalt,
jüngste Eingabe und gemeldeter Bildwechsel, daraus gezeigte und echte Bilder/s, Eingabe bis Schirm und Ruck. Die
Zeile „gezeigt“ aus `pace.rs` ist dagegen aus dem Ende der GPU gerechnet. Im Spiel schaltet `--set screen_age=1` es ein.
