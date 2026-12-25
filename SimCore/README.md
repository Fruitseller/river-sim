# SimCore

Der Simulationskern von **river-sim**: reines Swift ohne Grafik und ohne Abhängigkeit
zum Spiel, deshalb headless mit `swift test` prüfbar.

| Target | Inhalt |
| --- | --- |
| `SimCore` | Die Physik samt Spielstand-Format und Werkzeugen des Pinsels |
| `SimRender` | Abgeleitete Felder fürs Bild (Farben, Bodenbedeckung, Wasser, Wald, Schutzmaske) und die Welt-Sitzung (`WorldSession`). Enthält keine Physik |
| `SimPerf` | `simperf`: Laufzeit je Pass und Fingerabdruck des Weltstands (`--hash`) |

Das Spiel bindet das Paket über die C-Schnittstelle in `experiments/river-renderer/simbridge` ein
(Header [`river_sim_bridge.h`](../experiments/river-renderer/simbridge/include/river_sim_bridge.h)),
in Rust über die Hülle [`crates/simbridge`](../experiments/river-renderer/crates/simbridge/README.md).

## Modell

Landschaftsentwicklung als Kombination aus:

- **Entwässerung** — Priority-Flood (Barnes et al.) füllt Senken, D8-Routing auf der
  gefüllten Oberfläche, O(n)-Einzugsgebiets-Akkumulation. Seen = Füllhöhe > Gelände;
  in trockenen Becken ohne Abfluss begrenzt die Verdunstung den Spiegel, zurück bleibt
  eine Salzkruste (`capEndorheicBasins`, `updateSaltCrust`).
  Zusätzlich ein Multi-Flow-Netz (Freeman/Quinn, `areaMFD`) — das speist **nur**
  Bild und Braiding, nie die Erosion.
- **Fluviale Makro-Inzision** — `outletIncision`: flächenbasierte Stream-Power
  `dz/dt = −K·Aᵐ·S` (n = 1) über das **gesamte** D8-Entwässerungsnetz (nicht nur an
  den Auslässen — der Name ist historisch), impliziter Solver in Empfänger-Reihenfolge
  → **unbedingt stabil**, auch bei 100k-Jahr-Schritten. Trägt damit das kohärente
  Talnetz und schneidet nebenbei die Becken-Sillen durch, sodass Seen zum Meer
  entwässern. Die Rate hängt von Gestein und Bewuchs ab.
- **Gestein** — geneigte harte und weiche Bänke (`updateLithology`) bremsen oder
  beschleunigen Abtrag und Hangkriechen; daraus entstehen Schichtstufen und Knickpunkte.
- **Gerinnebett** — `channelCarve` räumt die Betten des Abflussnetzes auf eine
  Gleichgewichtstiefe aus.
- **Droplet-Erosion** — partikelbasierte Hydraulik (`Hydraulic.erode`) legt die feine
  dendritische Textur in die Makro-Täler.
- **Stream-Map** — zeitgemittelte Tropfen-Pfade (EWMA der Besuchs-RATE, dt-invariant):
  wo Wasser wirklich fließt. Koppelt in die Droplets zurück (River Sharpening) und
  entscheidet in SimRender mit, welche Läufe das Wasserfeld als Fluss führt.
- **Mäander** — Lagrange-Zentrumslinien, die nach Howard–Knutson aus der örtlichen und
  der stromauf aufsummierten Krümmung seitlich wandern (`meanderBeltStep`), ihr Bett
  samt Gleithang-Bank ins Höhenfeld stempeln und sich zu Altarmen abschnüren (Cutoff).
- **Braiding** — super-linearer Bedload-Transport auf dem MFD-Netz (Murray & Paola)
  baut Mittelbänke/Inseln, um die sich der Lauf teilt und wiedervereint.
- **Deltas** — `deltaDeposit` legt den fluvialen Abtrag des Einzugsgebiets vor großen
  Mündungen als Barren ab; was sie nicht fassen, geht ins offene Meer.
- **Hangprozesse** — **lineare** Hangdiffusion `dh/dt = D·∇²h` (Bodenkriechen) mit
  räumlich variablem kappa: soil-mantled Hänge runden aus, hoher steiler Kahlfels
  bleibt scharf. Konvexe Kuppen statt der planaren Facetten der Talus-Methode.
- **Tektonik** — Hebungsfeld je Seed, dessen Rate mit der Zeit abklingt, mit
  Isostasie-Dämpfung gegen Weglaufen; Relief-Servo als Untergrenze gegen Einebnung.
- **Küste** — Wellenerosion in der Uferzone.
- **Klima/Vegetation** — orographischer Niederschlag (Wind aus Westen), Temperatur nach
  Höhe, Schneedecke und Schmelzwasser, Gletscher mit eigener Erosion, Vegetation als
  Erosionsschutz.

Die Reihenfolge der Pässe pro Zeitschritt ist LEM-Konvention und nicht beliebig. Sie
steht samt den Gründen in `Terrain.step()` und `floodAndRoute`, kurz im Klassenkopf von `Terrain`.

## Verwendung

```swift
let t = Terrain(config: SimConfig(), seed: 2024)
t.step(dtYears: 10000)      // beliebig große Schritte sind stabil
_ = t.h                      // Höhenfeld (n×n, row-major)
```

## Tests

```sh
swift test -c release       # aus SimCore/; Debug ist bei diesen Gittern zu langsam
```

Gesicherte Invarianten: Determinismus je Seed, Entwässerungs-Bilanz (Σ Senken =
Zellzahl), **beschränktes Relief / Fließgleichgewicht** (ersetzt die Masse-Erhaltung
des Droplet-Prototyps), Schicht-Konsistenz `h = rock + sed`, numerische Stabilität
(kein NaN, große Zeitschritte), Fluss-Stabilität zwischen Schritten.

Wie Relief und Grate über 200.000 Jahre altern, steht mit Messwerten in
[`docs/terrain-aging-measurements.md`](../docs/terrain-aging-measurements.md).
