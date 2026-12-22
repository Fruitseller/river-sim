# sim

Der Sim-Thread für das Spiel (`docs/LIVE_PLAN.md` § 1.2): Befehle hinein, Pakete heraus,
der Hauptthread wartet nie. Schnittstelle: `src/lib.rs` (`WorldSource`, `Command`,
`Packet`), Regeln: `src/engine.rs`, echte Simulation: `LiveWorld` (Feature `bridge`,
braucht Swift, s. `crates/simbridge/README.md`).

```sh
cargo test --release -p sim                      # Regeln gegen eine Attrappe, ohne Swift
cargo test --release -p sim --features bridge    # dazu die echte Welt, auch gegen simexport
cargo run --release -p sim --features bridge --example fields    # Messung unten
cargo run --release -p sim --features bridge --example record -- target/record
```

`record` schreibt sechs Weltstände (Seed 1337, Jahr 20.000, dann +15, +60, +120, +240,
+480) als Ordner für `Scene::load`, zusammen rund 490 MB, dazu `folge.json` (Seed, Jahr,
Fingerabdruck) und `deltas.md` (Unterschiede je Feld). Gerechnet im Takt des
Zeitraffers. `water`, `protect` und `forest` hängen an der Vorgeschichte der Frames
(`crates/simbridge/README.md`): dieselbe Folge entsteht nur mit denselben Schaltern. Schalter im Kopf von `examples/record.rs`.

## Was ein neuer Weltstand auf der CPU kostet

n = 720, Seed 1337, `channel_res` 4096, 5 Läufe mit je neuem Stand, alt und neu im selben
Lauf (2026-12-22). Links M4 Max mit 16 Threads ohne Last, rechts eine Linux-VM mit 4 Kernen.

| Schritt | M4 Max, Median ms | min–max | VM, Median ms | min–max |
| --- | ---: | ---: | ---: | ---: |
| Sim-Schritt, 200 Jahre (Vergleichsmaß) | 79 | 78–102 | 213 | 200–270 |
| schnelles Paket: Höhe kopieren | 0,3 | 0,3–0,5 | 0,8 | 0,7–2,0 |
| Frame-Felder in Swift (`prepare_frame`) | 76 | 72–77 | 246 | 205–275 |
| alle Felder kopieren, `from_parts` | 6,7 | 6,5–8,4 | 20 | 20–40 |
| davon `sim_flowWeight` (rechnet `computeRain` und stellt die Welt zurück) | 1,3 | 1,2–1,4 | 4,5 | 3,9–9,9 |
| Gerinne allein (`channel::fields`) | 915 | 903–941 | 4558 | 4224–4689 |
| Aue allein (`floodplain::fields`) | 767 | 750–773 | 2453 | 2395–2710 |
| beide zusammen, Flüsse und Auengeschichte einmal gerechnet | 1185 | 1167–1194 | 5373 | 5158–5891 |
| Synthese-Vorbereitung (`synth::Prepared`) | 144 | 143–147 | 414 | 375–430 |
| Wind (`wind::flow`) | 12 | 11–12 | 26 | 25–40 |

`sim_flowWeight` kostete 94 ms, solange es dafür die ganze Welt kopierte.

Geteilt statt doppelt: 1682 → 1185 ms auf dem Mac (30 % weniger), 7011 → 5373 ms auf der VM, bitgleich
(`floodplain::tests::shared_past_equals_the_separate_paths`).

## Beenden

`WorldSource::quit` (oder `Drop`) wartet nur auf ein unbeantwortetes `Save`, ein Sprung
bricht dafür ab. `quit` gibt zurück, was nicht zu schreiben war; beim bloßen `Drop` steht
es auf stderr. Ein laufender Schritt oder eine laufende Erzeugung bricht mit dem Prozess
ab (`tests/live.rs`: `quitting_during_generation_is_immediate`).

## Abweichungen von `Main.gd`

Mit Absicht, der Rest der Regeln folgt Godot:

- „Neue Insel" beendet einen laufenden Zeitsprung. Godot setzt ihn auf der neuen Insel
  fort.
- „Neue Insel" und Laden beenden einen gehaltenen Pinselstrich; die restlichen Hiebe
  galten der alten Welt und verfallen.
- Der Zeitraffer ruht, solange ein Sprung läuft.
- Im Strich kommt der Abfluss erst am Ende nach, nicht alle 150 ms.
- Holt niemand Pakete ab (verdecktes Fenster), steht die Zeit nach 16 Paketen. Befehle,
  auch `Save`, wirken weiter.
