# sim

Der Sim-Thread für das Spiel (`docs/LIVE_PLAN.md` § 1.2): Befehle hinein, Pakete heraus,
der Hauptthread wartet nie. Schnittstelle: `src/lib.rs` (`WorldSource`, `Command`,
`Packet`), Regeln: `src/engine.rs`, echte Simulation: `LiveWorld` (Feature `bridge`,
braucht Swift, s. `crates/simbridge/README.md`).

```sh
cargo test --release -p sim                      # Regeln gegen eine Attrappe, ohne Swift
cargo test --release -p sim --features bridge    # dazu die echte Welt, auch gegen simexport
cargo run --release -p sim --features bridge --example fields    # Messung unten
```

## Was ein neuer Weltstand auf der CPU kostet

n = 720, Seed 1337, `channel_res` 4096, 5 Läufe mit je neuem Stand, alt und neu im selben
Lauf. Linux-VM mit 4 Kernen, nur als VERHÄLTNIS zu lesen, der Mac ist nicht gemessen
(2026-12-22).

| Schritt | Median ms | min–max |
| --- | ---: | ---: |
| Sim-Schritt, 200 Jahre (Vergleichsmaß) | 243 | 225–271 |
| schnelles Paket: Höhe kopieren | 0,8 | 0,8–2,0 |
| Frame-Felder in Swift (`prepare_frame`) | 214 | 187–316 |
| alle Felder kopieren, `from_parts` | 103 | 73–121 |
| davon `sim_flowWeight` (rechnet `computeRain` auf einer Kopie) | 94 | 89–95 |
| Gerinne allein (`channel::fields`) | 4663 | 4454–5546 |
| Aue allein (`floodplain::fields`) | 2663 | 2467–3004 |
| beide zusammen, Flüsse und Auengeschichte einmal gerechnet | 5571 | 5497–6127 |
| Synthese-Vorbereitung (`synth::Prepared`) | 416 | 406–479 |
| Wind (`wind::flow`) | 27 | 25–35 |

Geteilt statt doppelt: 7326 → 5571 ms, 24 % weniger, bitgleich
(`floodplain::tests::shared_past_equals_the_separate_paths`).
