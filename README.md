# river-sim

Ein Landschafts-Sandkasten: Du siehst eine Insel und lässt die Zeit laufen, bis zu
60 Jahre je Sekunde. Flüsse graben Täler, schlängeln sich durchs Land, Seen
entstehen und verschwinden wieder, Berge flachen ab. Wo du willst, greifst du
ein und formst das Gelände selbst mit der Maus.

Dahinter rechnet eine echte Erosions-Simulation. Derselbe Seed und dieselben
Eingriffe führen auf demselben Rechner immer zum selben Verlauf, und ein kleiner
Eingriff kann sich über Jahrtausende auswirken.

![Die Insel zu Seed 1337 im Jahr 20.000 mit Gebirge, Wäldern und mäandrierenden Flüssen](experiments/river-renderer/docs/bilder/rust-diorama.jpg)

Dieselbe Welt vom Meer aus: Zwei Flüsse laufen durch die bewaldete Aue zur
Küste, dahinter stehen die Felswände des Gebirges.

![Flusstal und Mündung vor dem Gebirgskamm](experiments/river-renderer/docs/bilder/rust-tal.jpg)

Mehr Bilder und die Befehle, mit denen sie entstanden sind, stehen in der
[README des Renderers](experiments/river-renderer/README.md), dazu ein
[Zeitraffer aus dem Spiel](experiments/river-renderer/docs/bilder/zeitraffer.mp4) (12 s,
älterer Stand von Wasser und Licht).

## Herunterladen

Fertige Versionen für macOS 13 oder neuer auf Apple Silicon liegen unter
[Releases](https://github.com/Fruitseller/river-sim/releases/latest).

Die App ist nicht von Apple notarisiert, macOS blockiert sie deshalb beim ersten Start.
Nach dem Doppelklick gibst du sie unter **Systemeinstellungen → Datenschutz & Sicherheit →
Trotzdem öffnen** frei. Die Schritte, die Prüfsumme und den Weg zu einer neuen Version
beschreibt [RELEASE.md](experiments/river-renderer/docs/RELEASE.md). Für Linux gibt es
kein fertiges Paket.

## Bedienung

| Eingabe | Wirkung |
| --- | --- |
| Linke Maustaste | formen, solange gedrückt |
| `1` bis `6` | Anheben, Absenken, Glätten, Einebnen, Aufrauen, Spitzhacke |
| Shift | tauscht Anheben und Absenken |
| `[` `]` | Pinselradius |
| Leertaste | Zeitraffer an, aus |
| `,` `.` | langsamer, schneller: 10, 30 oder 60 Jahre je Sekunde |
| Rechte Maustaste oder Strg+Klick, Mausrad | drehen und neigen, Abstand |
| `W` `A` `S` `D` | bewegen |
| `F1` `F2` `F3` | Diorama, Tal, Nah |
| `F5` `F9` | speichern, laden |
| `L` `G` | Lichtstimmung, Wind |
| `Tab` | Oberfläche aus- und einblenden |
| `H` | Hilfe mit allen Tasten |

Oben rechts stehen Zeitsprünge von 100 bis 100.000 Jahren, Welt, Kamera und Hilfe.
Eine geladene Welt läuft genau dort weiter, wo sie gespeichert wurde. Es gibt einen
Spielstand.

![Oberfläche mit Zeitkarte, Werkzeugen und Menü](experiments/river-renderer/docs/bilder/oberflaeche.jpg)

Dieses Bild zeigt nur die Oberfläche. Es stammt von einem Software-Vulkan unter Linux,
ohne Bewuchs und Wolken.

## Was steckt dahinter?

Regen sammelt sich in Abflussrinnen. Wasser trägt Material ab, wo es schnell fließt, und
lagert es ab, wo es langsam wird. Vegetation bremst die Erosion, Schnee und Klima
bestimmen, wie viel Wasser überhaupt fließt. Flussschlingen, Altarme, Deltas und
verlandende Seen entstehen daraus, niemand hat sie gezeichnet.

| Ort | Inhalt |
| --- | --- |
| [SimCore/](SimCore/README.md) | Die Simulation, ein Swift-Paket ohne Grafik. `SimCore` ist die Physik, `SimRender` leitet daraus Farben und Masken ab |
| [experiments/river-renderer/](experiments/river-renderer/README.md) | Das Spiel in Rust, wgpu und WGSL: Swift-Brücke, Sim-Thread, Renderer, Fenster und Oberfläche ([crates/game](experiments/river-renderer/crates/game/README.md)) |
| [docs/](docs/) | Recherche mit Quellen und Messreihen zu den Kalibrierungen |
| [PLAN.md](PLAN.md) | Architektur und ihre Begründung |
| [ROADMAP.md](ROADMAP.md) | Stand, offene Punkte, geparkter Code |
| [AGENTS.md](AGENTS.md) | Leitfaden zum Mitarbeiten: Befehle, Architektur, CI |

## Bauen und starten

Du brauchst Swift 6 (unter macOS aus Xcode) und Rust, geprüft mit 1.100. `cargo`
baut die Swift-Bibliothek mit.

```sh
cd experiments/river-renderer
cargo build --release -p game --features bridge
target/release/riversim                 # neue Insel, Seed 1337
target/release/riversim --seed 42       # eine andere
target/release/riversim welt.rsworld    # ab einem Spielstand
target/release/riversim --help          # alle Schalter und Tasten
```

Unter Linux muss Swift vorher eingerichtet sein, siehe [AGENTS.md](AGENTS.md) § Befehle.
Das Spiel braucht dort Vulkan. Die CI baut und testet es unter Linux, gespielt wird es
bisher auf dem Mac.

Ohne `--features bridge` baut das Spiel ohne Swift. Es zeigt dann eine kleine Testszene,
in der die Werkzeuge gehen, aber nichts erodiert.

## Tests

Die Simulation läuft ohne Grafik und wird headless getestet:

```sh
swift test -c release --package-path SimCore
```

Die Rust-Seite, die erste Zeile ohne Swift und ohne GPU:

```sh
cd experiments/river-renderer
cargo test --release
cargo test --release -p simbridge -p sim -p scene -p game -p renderer --features game/bridge   # mit der echten Simulation
```

## Lizenz

[0BSD](LICENSE). Die Ausnahmen stehen in [NOTICE](NOTICE). `ErosionFilter.swift` und der
Referenz-Shader dazu sind MPL-2.0 (© Rune Skovbo Johansen), einzelne Shader und Pflanzen
des Renderers übernehmen Ideen unter MIT und Apache 2.0, die Schrift Inter steht unter
der OFL. Die Lizenzen der Rust-Bibliotheken listet
[THIRD-PARTY-LICENSES.txt](experiments/river-renderer/THIRD-PARTY-LICENSES.txt).
