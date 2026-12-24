# river-sim: Architektur und ihre Begründung

Diese Datei hält die Architektur-Entscheidungen fest und warum sie so gefallen sind.
Stand, offene Punkte und Verifikations-Rezepte stehen in `ROADMAP.md`.

Am Anfang stand ein Wegwerf-Prototyp in Three.js. Er hat die Kernfrage beantwortet:
Gelände formen, Zeit vergehen lassen und zusehen, wie Erosion, Flüsse und Tektonik die
Welt altern, trägt als Spiel. Darauf folgte eine Fassung mit Godot und dem Simulationskern
in Swift. Seit Dezember 2026 ist das Rust-Spiel (`riversim`, Issue #344) die einzige
Fassung. Der letzte Stand mit Godot ist Commit `e6439904`.

---

## 1. Architektur

```
┌─────────────────────────────────────────────────────────────────────┐
│ Spiel, Rust (experiments/river-renderer)                            │
│  crates/game       Fenster, Oberfläche, Werkzeuge, Uhr, Spielstände │
│  crates/renderer   wgpu/WGSL: Weltfelder, Gelände, Wasser, Licht    │
│  crates/scene      Weltstand laden und prüfen, Gerinne und Aue (CPU)│
│  crates/sim        Sim-Thread: Befehle hinein, Pakete heraus        │
└───────────────▲─────────────────────────────────────────────────────┘
                │  crates/simbridge (sichere Hülle) über
                │  simbridge/ (Swift-Bibliothek mit C-Schnittstelle)
┌───────────────┴─────────────────────────────────────────────────────┐
│ SimCore, Swift-Paket ohne Grafik                                    │
│  SimRender   Farben, Masken, Wasserfeld; WorldSession hält die Welt │
│  SimCore     Physik, Spielstand, Pinsel (headless mit XCTest)       │
└─────────────────────────────────────────────────────────────────────┘
```

Eine Schicht kennt nur die unter ihr. `SimCore` weiß nichts von Bildern. Die Ableitungen in
`SimRender` lesen die Welt nur, dort löst allein `WorldSession` Schritte und Pinselhiebe aus.
Die Brücke rechnet nichts selbst.

**Warum ist der Kern in Swift?** Er rechnet auf Zahlengittern (Erosion,
Abfluss-Akkumulation, Diffusion). Swift ist dafür schnell genug, und als eigenes Paket lässt
sich der Kern ohne GPU mit XCTest prüfen: Fließgleichgewicht, Determinismus, Verhalten über
100.000 Jahre. Eine Übertragung nach Rust ist geprüft und verworfen. Sie brächte nur eine
einheitliche Sprache, Bit-Gleichheit und alle Wächter wären neu zu beweisen
(`experiments/river-renderer/docs/LIVE_PLAN.md` § 1.1).

**Warum ein eigener Renderer?** Eine allgemeine Engine kennt Dreiecke und Texturen. Hier ist
je Geländepunkt bekannt, welches Gestein dort liegt, wie viel Wasser fließt, wie alt die
Kiesbank ist. Der Renderer leitet daraus Felder ab und zeichnet Gelände, Bett, Wasser und
Licht aus denselben Feldern (`experiments/river-renderer/docs/ARCHITECTURE.md`).

**Warum ein Prozess mit C-Schnittstelle?** Felder gehen als Kopie in einen Puffer des
Aufrufers, es gibt eine App und kein Protokoll. Der Preis: Ein Absturz in Swift beendet das
Spiel. Ein eigener Sim-Prozess bleibt der Rückfall, falls das im Betrieb vorkommt.

**Die Simulation blockiert das Bild nie.** Ein eigener Thread besitzt die Welt. Der
Hauptthread schickt Befehle und holt Pakete ab, er wartet nie. Einen neuen Weltstand baut ein
Worker im Hintergrund, der Renderer tauscht ihn am Stück ein, damit Bett, Wasserspiegel und
Abfluss immer aus demselben Schritt stammen.

**Sim-Zustand nur auf der CPU.** GPU-Floats sind zwischen Treibern nicht bit-gleich.
Compute-Shader rechnen deshalb nur Ableitungen fürs Bild, nichts davon geht in die Simulation
zurück (`docs/web-tech-refactor-evaluation.md` § 5).

---

## 2. Repo-Struktur

```
river-sim/
├── PLAN.md                      ← diese Datei (Architektur und Begründung)
├── ROADMAP.md                   ← Stand, offene Punkte, Verifikation
├── AGENTS.md                    ← Leitfaden: Befehle, Aufbau, CI, Projektregeln
├── docs/                        ← Recherche mit Quellen, Messreihen
├── SimCore/                     ← Swift-Paket
│   ├── Sources/SimCore/         (Physik, Spielstand, Kalibrierung)
│   ├── Sources/SimRender/       (Ableitungen fürs Bild, WorldSession)
│   ├── Sources/SimPerf/         (simperf: Laufzeit und Fingerabdruck)
│   └── Tests/SimCoreTests/      (Invarianten, Langzeit-Wächter)
└── experiments/river-renderer/  ← Rust-Workspace mit dem Spiel
    ├── crates/                  (game, renderer, scene, sim, simbridge, viewer, …)
    ├── simbridge/               (Swift-Bibliothek mit C-Schnittstelle)
    ├── simexport/               (Spielstand → Szenen-Export, für Werkzeuge und Tests)
    ├── shaders/                 (WGSL, zur Laufzeit gelesen)
    └── docs/                    (Architektur, Plan der Live-Anbindung, Release)
```

`Terrain.swift` ist absichtlich eine große Datei. Klima, Vegetation, Tektonik und Küste sind
Pässe auf denselben Gittern, und ihre Reihenfolge je Zeitschritt muss zusammen lesbar sein.

Der Rust-Workspace baut ohne Swift. Nur wer die echte Simulation will, nimmt das Feature
`bridge` dazu, dann baut `cargo` die Swift-Bibliothek mit.

---

## 3. Das Modell

Der Ordnername **river-sim** setzt den Schwerpunkt: Hydrologie ist der Star.

### 3a. Erosion
Geplant war ein reines Stream-Power-Modell (SPACE/FastScape, Braun & Willett 2013), die
Tropfen des Prototyps sollten ein verspielter Modus bleiben. Es kam anders, mit Grund:

- Die Makro-Täler legt flächenbasierte Stream-Power auf dem Priority-Flood-Netz
  (`outletIncision`), implizit gelöst und deshalb auch bei 10.000-Jahre-Schritten stabil.
- **Die Tropfen-Methode formt die feine dendritische Textur.** Ein reines Gittermodell
  glättet genau den Look weg, um den es geht.
- Lineare Hangdiffusion rundet die Grate. Ohne sie wird das Gelände mit der Zeit spitzer
  statt runder.

Ein eigenes SPACE-Modul gibt es nicht. Transport-limitierte Ablagerung läuft im Testpfad
(`transportLimited`), in der Produktion lagern Tropfen, Braiding und Mündungsbarren ab.

### 3b. Hydrologie
- Abfluss kommt aus dem Niederschlag statt aus der Zellzahl (Issues #9 und #10),
  Schmelzwasser zählt mit (#36). Seen verdunsten (#11). **Offen:** Verdunstung an Hang und
  Boden.
- Seen mit Volumen und Überlauf liefert der Priority-Flood.
- Mäander, Auen und Deltas entstehen aus Migration und Ablagerung (Issues #174, #187).
- Zwei Abflussnetze mit getrennten Rollen: D8 speist die Erosion, MFD nur Bild und Braiding.
- Idee, nicht begonnen: ein abschaltbarer Shallow-Water-Modus für Hochwasser.

### 3c. Klima und Eis
- Orographischer Niederschlag, Temperatur nach Höhe, Schneedecke als Massenbilanz (#33),
  Gletscher mit eigener Erosion, die U-Täler formt (#35).
- **Offen:** Jahreszeiten mit schwankendem Abfluss.

### 3d. Vegetation
- Dichte und Klassen (kahl, Gras, Wald, Auwald) mit Störung, Sukzession und Rückwirkung auf
  die Erosion.
- Idee, nicht begonnen: Whittaker-Biome aus Temperatur und Niederschlag.

### 3e. Maßstab
- Gitter 720 × 720 bei 112,4789 Welteinheiten. Der Renderer verfeinert die Höhe auf der GPU
  bis 4096².
- Idee, nicht begonnen: eine gekachelte Welt mit Detailstufen über die eine Insel hinaus.

### 3f. Spiel
- Reiner Sandkasten ohne Ziele (§ 4).
- Speichern und Laden gibt es, mit einem Platz. **Offen:** weitere Werkzeuge wie Dämme,
  Vulkane oder Falten.

---

## 4. Getroffene Entscheidungen

- **Sandkasten ohne Ziele** (2026-07-21): keine Szenarien, kein Scheitern. Die Landschaft ist
  prozedural. Ausgenommen sind die gescannten CC0-Materialien für Fels und Boden.
- **Zielplattform ist macOS auf Apple Silicon** (2026-07-21). Nur dafür entsteht ein Release.
  Linux baut und testet mit, weil die CI dort läuft.
- **Kein bezahltes Apple-Entwicklerkonto**, die App ist deshalb nicht notarisiert
  (`experiments/river-renderer/docs/RELEASE.md`).
- **Ein Release entsteht nur von Hand**, nie durch einen Push.
- **Rust-Spiel statt Godot** (Dezember 2026): Zwei Oberflächen und zwei Renderer zu pflegen
  lohnt nicht. Die Swift-Simulation blieb beim Wechsel unverändert.

### Folge für die Invarianten
Bei detachment-limited Stream-Power trägt der Fluss abgetragenes Material rechnerisch ins
Meer aus. Strikte Masse-Erhaltung gilt deshalb **nicht**. An ihre Stelle tritt beschränktes
Relief: Das Gelände läuft weder weg, noch ebnet es sich ein. Das prüft
`SimCore/Tests/SimCoreTests/LongRunCollapse.swift`.

---

## 5. Verifikation

| Ebene | Ohne Auge prüfbar? | Wie |
|---|---|---|
| Sim-Kern | ja | `swift test` headless ohne GPU: Invarianten und Langzeit-Wächter |
| Numerik über lange Zeiträume | ja | N Jahre rechnen, Kennzahlen loggen (Relief, Steilheit, See-Anteil) |
| Brücke, Sim-Thread, Spielregeln | ja | `cargo test` mit Feature `bridge`, in CI als `rust-sim` |
| Shader und Renderer | teils | naga prüft alle Shader ohne GPU, GPU-Tests laufen lokal mit `RR_GPU_TESTS=1` |
| Bildzeit | ja, auf dem Mac | `riversim --check`, `--strokes`, `--lapse` |
| Aussehen | nein | Standbilder ohne Fenster (`riversim --still`, `rr shot`), das Urteil fällt ein Mensch |
| **Spielgefühl und Bewegung** | **nein** | Springen und Flussdynamik sieht man nur in Bewegung, nicht im Standbild |

Der Sim-Kern ist das Schwierige und Fehleranfällige, und er ist vollständig ohne Auge
prüfbar. Das ist der wichtigste Gewinn der Trennung.
