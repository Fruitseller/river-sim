# river-sim: Architektur und ihre Begründung

Diese Datei hält die Architektur-Entscheidungen fest und warum sie so gefallen sind.
Offene Punkte stehen in `ROADMAP.md`, Befehle und Prüfwege in `AGENTS.md`.

Am Anfang stand ein Wegwerf-Prototyp in Three.js. Er hat die Kernfrage beantwortet:
Gelände formen, Zeit vergehen lassen und zusehen, wie Erosion, Flüsse und Tektonik die
Welt altern, trägt als Spiel. Darauf folgte eine Fassung mit Godot und dem Simulationskern
in Swift. Seit Dezember 2026 ist das Rust-Spiel (`riversim`, Issue #344) die einzige
Fassung. Der letzte Stand mit Godot ist Commit `e6439904`.

Ziel-Look: https://nickmcd.me/2020/04/15/procedural-hydrology/ mit feinen dendritischen
Erosions-Rinnen, grauem Fels, moosgrünen Tälern, weißen Gipfeln und dezent türkisem Wasser.
Den Verhaltens-Abgleich hält `docs/nickmcd-behavior-verification.md` fest, die Bildvorlagen
liegen in `docs/references/zielbild/`.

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
einheitliche Sprache, Bit-Gleichheit und alle Wächter wären neu zu beweisen.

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

**Sim-Zustand nur auf der CPU.** GPU-Floats sind zwischen Treibern nicht bit-gleich. Die
WGSL-Spezifikation legt keinen Rundungsmodus fest, erlaubt Umordnen, Verschmelzen (FMA) und
Flush-to-Zero und lässt `atan2` 4096 ULP Fehler
([§ 15.7](https://www.w3.org/TR/WGSL/#floating-point-evaluation)). Compute-Shader rechnen
deshalb nur Ableitungen fürs Bild, nichts davon geht in die Simulation zurück (`areaMFD` gehört
nicht dazu, es speist auch den `braidPass`). Auf der CPU gilt
Bit-Gleichheit nur je Maschine: `sin`, `exp` und `pow` kommen aus der System-libm, und die
rundet nicht korrekt, sondern auf einige ULP genau
([GNU libc](https://www.gnu.org/software/libc/manual/html_node/Errors-in-Math-Functions.html)).
Jede Bibliothek darf also andere letzte Stellen liefern; macOS und Linux rechnen verschiedene
Welten.

**Warum Tropfen statt eines reinen Gittermodells?** Geplant war Stream-Power allein
(SPACE/FastScape, Braun & Willett 2013), die Tropfen des Prototyps sollten ein verspielter
Modus bleiben. Ein reines Gittermodell glättet aber genau die feine dendritische Textur weg,
um die es geht. Deshalb legt flächenbasierte Stream-Power die großen Täler
(`outletIncision`, implizit gelöst und auch bei 10.000-Jahre-Schritten stabil), die Tropfen
formen die Textur, und lineare Hangdiffusion rundet die Grate. Ohne sie wird das Gelände mit
der Zeit spitzer statt runder. Das ganze Modell: `SimCore/README.md` § Modell.

---

## 2. Getroffene Entscheidungen

- **Sandkasten ohne Ziele** (2026-07-21): keine Szenarien, kein Scheitern. Die Landschaft ist
  prozedural. Ausgenommen sind die gescannten CC0-Materialien für Fels und Boden.
- **Zielplattform ist macOS auf Apple Silicon** (2026-07-21). Nur dafür entsteht ein Release.
  Linux baut und testet mit, weil die CI dort läuft.
- **Kein bezahltes Apple-Entwicklerkonto**, die App ist deshalb nicht notarisiert
  (`experiments/river-renderer/docs/RELEASE.md`).
- **Ein Release entsteht nur von Hand**, nie durch einen Push.
- **Rust-Spiel statt Godot** (Dezember 2026): Zwei Oberflächen und zwei Renderer zu pflegen
  lohnt nicht. Die Swift-Simulation blieb beim Wechsel unverändert.
- **Kein Web-Stack** (August 2026): Babylon.js mit WebAssembly ist geprüft und verworfen. Swift
  für Wasm hat keine offiziellen Threads, und einfädig ist Wasm rund 1,5-mal langsamer als
  nativer Code (Jangda et al., USENIX ATC '19). Neu zu bewerten, falls das Spiel per Link
  verbreitet werden soll oder Swift Threads für Wasm offiziell unterstützt.

### Folge für die Invarianten
Bei detachment-limited Stream-Power trägt der Fluss abgetragenes Material rechnerisch ins
Meer aus. Strikte Masse-Erhaltung gilt deshalb **nicht**. An ihre Stelle tritt beschränktes
Relief: Das Gelände läuft weder weg, noch ebnet es sich ein. Das prüft
`SimCore/Tests/SimCoreTests/LongRunCollapse.swift`.
