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

## Simulation und Bild

**Ein Prozess, Swift als dynamische Bibliothek mit C-ABI** (`simbridge/`). Verworfen: Swift statisch
gelinkt (Cargo müsste Swifts Autolink-Angaben nachbauen, kein Gewinn für Nutzer), Sim nach Rust
übertragen (Bit-Gleichheit und alle Wächter wären neu zu beweisen), Godot mit dem Renderer als
Extension (zwei Renderer, zwei GPU-Kontexte). Ein eigener Sim-Prozess ist der Rückfall, falls
Abstürze in Swift im Betrieb vorkommen.

**Nur der Sim-Thread fasst die Welt an** (`crates/sim/src/engine.rs`). Der Hauptthread schickt Befehle
und holt Pakete, er wartet nie. Einen neuen Weltstand baut ein Worker, getauscht wird am Stück:
Ein Weltstand stammt immer aus EINEM Schritt, sonst steht Wasser neben dem Gerinne. Nach dem Tausch
gleitet das Bild über `frame.settle` vom alten in den neuen Stand und fragt jeden in seinem Bezugsraum ab.

**Langsame GPU** (`GpuTimer::slow`, gemessen, nicht nach Namen): Im Zeitraffer liegt zwischen zwei Ständen eine Pause
(`clock::CALM`), der Worker rechnet sparsam (`scene::spare_power`), und Licht, Fels, Farbe und Gischt sind nach einem
Teil des Übergangs beim neuen Stand (`HURRY`, `early` in `common/lift.wgsl`). Boden, Wasser und Bewuchs gleiten überall gleich lang.

**Zwei Wege ins Bild.** Je Takt kommt nur die Höhe und wird als Verschiebung `V` gezeigt, das volle
Detail folgt mit dem nächsten Stand. **Wer Geometrie ausgibt, addiert `V`. Wer ein gebackenes Feld
liest, zieht `V` vorher ab:** `sun_h` speichert absolute Höhen, ein gesunkener Hang würde sonst
schwarz (`common/lift.wgsl`, `fields/lift.rs`).

**Keine Stufe holt Arbeit nach, die mit einem Zeitsprung wächst.** Die Strömung rechnet in
festen Schritten und lässt verfallen, was über `water_sim_budget` geht. Wolken folgen direkt aus der Zeit.

## Aufteilung

Die Kisten nennt `AGENTS.md` § Architektur, den Renderer von innen die README § Aufbau. Regeln, damit mehrere Agenten parallel bauen
können:

- **Ein Pass = ein Modul = eigene WGSL-Dateien.** Gemeinsame Typen stehen in
  `renderer/src/frame.rs` (Kamera-, Sonnen-, Zeit-Uniforms, Layouts),
  `targets.rs` (G-Buffer, Klassen), `fields/mod.rs` (Feld-Register) und
  `shaders/common/*.wgsl`. Wer dort etwas ändert, hält die
  Änderung klein und additiv.
- **Ein Schalter lebt nur in der Testphase.** Solange ein Verfahren erprobt wird, darf es im selben Build
  abschaltbar sein (`--set name=0|1|wert`). Nach der Abnahme durch den Eigner geht der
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

Im Spiel (und in `rr bench --window 1 --vsync 1`) regelt `renderer/src/pace.rs` diese Auflösung nach
der GPU-Zeit und hält den Abstand der Bilder fest: 60 Bilder/s, wo die GPU das schafft, sonst
ruhig 40, auf einer schwachen GPU zur Not 30. `dyn_scale=0` schaltet das ab, `dyn_min` ist die kleinste Auflösung. Ein Wechsel
behält den Verlauf von TAAU und Wolken und lässt die Detailstufen stehen. Bis kurz vor dem Beginn des
nächsten Bilds schläft im Spiel die Ereignisschleife (`Pace::spare`, `about_to_wait`), damit Eingaben aus
dieser Zeit noch ins Bild kommen.

Budgets in Millisekunden (Scheiben des nächsten Stands, `relief_budget`, `light_budget`) rechnen mit Kosten vom M4 Max.
Der `GpuTimer` vergleicht sie je Pass mit den Zeitstempeln. Braucht eine GPU mindestens doppelt so lange, rechnet sie je
Bild entsprechend weniger (`FrameCtx::rate`), darunter gilt die Schätzung. Was er gemessen hat, steht je Übernahme im
Protokoll des Spiels (Zeile „Scheiben“).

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
| `post` | Rgba16Float, AUSGABEGRÖSSE | HDR nach TAAU, Bloom |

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

## Geprüft und verworfen

Bewertet beim Entwurf im Dezember 2026, nicht gebaut. Die Entwürfe für Licht, Wasser, Oberfläche,
Aue und Schauer und die Recherchen samt Quellen listet `git show 9b200936:experiments/river-renderer/research/`.

| Verfahren | Warum nicht |
| --- | --- |
| DDGI | 64² Proben stehen 175 m auseinander, zu grob für Talflanken, und lecken an Graten |
| Radiance Cascades | stark bei vielen lokalen Strahlern; hier leuchtet eine gerichtete Sonne, und über einem Höhenfeld ist die 3D-Fassung teuer |
| Screen-Space-GI als Hauptlicht | flackert am Bildrand und vergisst Hänge außerhalb des Bilds |
| Volumen-Bricks mit Surface Nets für Fels | LOD-Nähte, Speicher und Extraktion je Stand, und die Simulation erzeugt keine Höhlen |
| Fels nur aus der Höhe | keine Überhänge, scharfen Kehlen und Klüfte |
| CDLOD | Kopf von `passes/terrain/lod.rs` |

Der Gegenentwurf ohne Dreiecke, `crates/columns`, ist gebaut und gemessen: `docs/SAEULENWELT.md`.

## Messen

`rr bench` rendert kontinuierlich bei eingefrorener Szene, offscreen oder im
maximierten Fenster, und meldet Mittel, Median, p95 und p99 der Bildzeit samt
interner Auflösung, `rr flicker` die zeitliche Instabilität einer Kamerafahrt. Zeitmessungen auf dem Mac nur ohne
fremde GPU-Last: kein anderes `rr`, `rc` oder Spiel (`rr bench` meldet eines, das am Anfang, zwischen
den Abschnitten oder am Ende läuft).
Screenshot-Läufe sind davon ausgenommen.

Wann ein Bild wirklich am Schirm stand, weiß nur `renderer/src/shown.rs` (macOS, Fenster): je Bild Art, Inhalt,
jüngste Eingabe und gemeldeter Bildwechsel, daraus gezeigte und echte Bilder/s, Eingabe bis Schirm und Ruck. Die
Zeile „gezeigt“ aus `pace.rs` ist dagegen aus dem Ende der GPU gerechnet. Im Spiel schaltet `--set screen_age=1` es ein.

Vergleichswerte (M4 Pro, 3456×2104, 2026-12-23, Netz, `riversim --still --timings`, Median über 60
Bilder, ein Lauf), in ms:

| | F1 | F2 | F3 |
| --- | ---: | ---: | ---: |
| ganzes Bild | 30,2 | 36,5 | 35,1 |
| Wasser | 8,8 | 8,9 | 9,6 |
| Wolken-Marsch | 1,0 | 3,8 | 1,9 |
| Luft-Volumen | 1,2 | 1,3 | 1,1 |
