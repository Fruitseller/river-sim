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
Zeitraffers. Schalter im Kopf von `examples/record.rs`.

## Was ein neuer Weltstand auf der CPU kostet

n = 720, Seed 1337, `channel_res` 4096, 5 Läufe mit je neuem Stand, alt und neu im selben
Lauf. Linux-VM mit 4 Kernen, nur als VERHÄLTNIS zu lesen, der Mac ist nicht gemessen
(2026-12-22).

| Schritt | Median ms | min–max |
| --- | ---: | ---: |
| Sim-Schritt, 200 Jahre (Vergleichsmaß) | 213 | 200–270 |
| schnelles Paket: Höhe kopieren | 0,8 | 0,7–2,0 |
| Frame-Felder in Swift (`prepare_frame`) | 246 | 205–275 |
| alle Felder kopieren, `from_parts` | 20 | 20–40 |
| davon `sim_flowWeight` (rechnet `computeRain` und stellt die Welt zurück) | 4,5 | 3,9–9,9 |
| Gerinne allein (`channel::fields`) | 4558 | 4224–4689 |
| Aue allein (`floodplain::fields`) | 2453 | 2395–2710 |
| beide zusammen, Flüsse und Auengeschichte einmal gerechnet | 5373 | 5158–5891 |
| Synthese-Vorbereitung (`synth::Prepared`) | 414 | 375–430 |
| Wind (`wind::flow`) | 26 | 25–40 |

`sim_flowWeight` kostete 94 ms, solange es dafür die ganze Welt kopierte.

Geteilt statt doppelt: 7011 → 5373 ms, 23 % weniger, bitgleich
(`floodplain::tests::shared_past_equals_the_separate_paths`).

## Beenden

`Drop` wartet nur auf ein offenes Speichern. Ein laufender Schritt oder eine laufende
Erzeugung bricht mit dem Prozess ab (`tests/live.rs`:
`quitting_during_generation_is_immediate`).
