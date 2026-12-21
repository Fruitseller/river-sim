# River Renderer – Architektur (Issue #344)

Eigenständiger Landschaftsrenderer in Rust/wgpu/WGSL neben dem Godot-Spiel.
Liest einen eingefrorenen Szenen-Export (`EXPORT_FORMAT.md`), keine
Live-Anbindung. Zielgerät: M4 Max, Metal. Referenzstand Godot: `498f1055`.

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
    src/passes/<name>/       # je Pass ein Modul, besitzt seine Pipelines und Texturen
  crates/viewer/             # Binärdatei `rr`: view | shot | path | bench
  shaders/                   # WGSL, zur Laufzeit von der Platte geladen, `#import "datei"`
  exports/                   # gitignoriert
  docs/  research/
```

Regeln, damit mehrere Agenten parallel bauen können:

- **Ein Pass = ein Modul = eigene WGSL-Dateien.** Gemeinsame Typen stehen in
  `renderer/src/frame.rs` (Kamera-, Sonnen-, Zeit-Uniforms, G-Buffer, Feld-
  Texturen) und `shaders/common/*.wgsl`. Wer dort etwas ändert, hält die
  Änderung klein und additiv.
- **Jedes Verfahren ist im selben Build abschaltbar** (`--set name=0|1|wert`,
  im Viewer per Taste). Der A/B-Beweis „mit/ohne" gehört zu jeder Abgabe.
- **Linear, HDR, Reverse-Z.** Zwischenziele `Rgba16Float`, Tiefe `Depth32Float`
  mit umgekehrtem Z, Tonemapping erst im letzten Pass.
- **Shader ohne Neubau.** WGSL wird beim Start gelesen (im Viewer `R` lädt neu).
- **Bild zuerst.** `rr shot <export> --out bild.png` rendert die Export-Kamera in
  Exportgröße ohne Fenster; jede Abgabe enthält Bilder für `nah`, `tal`,
  `diorama`, keine Optimierung auf eine einzelne Kamera.
- **Keine Kulissen.** Nichts wird für einzelne Koordinaten modelliert; alles
  folgt aus den Feldern und gilt für jede Welt.

## Bildaufbau (Hauptlinie)

1. Feld-Stufen (Compute, bei Szenenwechsel bzw. amortisiert): Höhen-Verfeinerung
   mit Geologie, eingeschnittenes Bett, Materialfelder, Strömungsfeld,
   Höhen-Pyramide (min/max) für Strahlen, Himmels- und Gelände-GI.
2. Sichtbarkeit: G-Buffer (Gelände als Quadtree-Kacheln mit Verschiebung im
   Vertex-Shader, Fels mit Vektor-Verschiebung, Vegetation GPU-instanziert).
3. Licht: Sonne mit Strahl-Schatten über die Höhen-Pyramide plus Schattenkarten
   für Vegetation, Himmel/indirektes Licht aus den GI-Feldern.
4. Wasser: eigene Fläche über dem gezeichneten Bett, Brechung und Tiefenfarbe
   aus der tatsächlichen Szenentiefe, Strömung aus dem Strömungsfeld.
5. Atmosphäre: physikalischer Himmel, Luftperspektive, volumetrische Wolken und
   Nebel mit Lichtstreuung.
6. Nachbearbeitung: TAA, Bloom, Tiefenschärfe, Tonemapping.

Radikale Gegenentwürfe leben in eigenen Worktrees und teilen `crates/scene`.

## Messen

`rr bench` rendert kontinuierlich bei eingefrorener Szene und meldet Mittel und
p95 der Bildzeit samt interner Auflösung. Zeitmessungen auf dem Mac nur ohne
fremde GPU-Last (`pgrep -fl -i godot` leer, kein zweites `rr`), abgestimmt mit
#341; Screenshot-Läufe sind davon ausgenommen.
