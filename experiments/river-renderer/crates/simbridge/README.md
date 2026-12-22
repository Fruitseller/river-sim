# simbridge

Treibt die Swift-Simulation LIVE aus Rust: erzeugen, im Hintergrund rechnen, pinseln,
speichern und dieselben `sim_*`-Felder lesen, die `simexport` auf die Platte schreibt
(Namen, Typen, Einheiten: `docs/EXPORT_FORMAT.md` § Sim-Felder).

```rust
let mut world = simbridge::World::new(1337)?;   // Produktions-Config samt Einlauf, blockiert
world.begin_step(100.0)?;
while !world.step_ready() { /* zeichnen */ }    // blockiert nie
world.finish_step()?;
world.read_field("sim_h", &mut heights)?;       // Vec<f32>, n×n, wiederverwendet
```

| Teil | Ort |
| --- | --- |
| Swift-Bibliothek `RiverSimBridge` über einer `WorldSession` | `simbridge/` |
| C-Header, zugleich der Vertrag (Threads, Fehler, Einheiten) | `simbridge/include/river_sim_bridge.h` |
| rohe FFI, sichere Hülle `World` | `src/ffi.rs`, `src/lib.rs` |

## Bauen

```sh
cargo test --release -p simbridge
cargo run --release -p simbridge --example live -- --seed 1337 --years 2000
```

`build.rs` baut die Swift-Bibliothek selbst (`swift build -c release`, Kaltbau rund
eine Minute). Unter Linux muss der ncurses-Shim aus `AGENTS.md` § Befehle liegen.

| Variable | Wirkung |
| --- | --- |
| `SIMBRIDGE_LIB_DIR=<ordner>` | Die Bibliothek liegt dort fertig gebaut, `build.rs` baut nicht. So ruft der Release-Job cargo auf. |
| `RS_SWIFT_BIN=<ordner>` | `swift` an anderer Stelle als im PATH oder bei Swiftly |

Die Crate ist Mitglied des Workspace, aber nicht in `default-members`: so teilt sie
Lockfile und `target/`, und `cargo build|test|clippy` ohne `-p` kommt ohne Swift aus.
Nur `--workspace` zieht sie mit. Ein Feature leistet das nicht, weil eine Crate mit
abgeschaltetem Feature leer mitgebaut würde.

## Benutzen

- **Ein Thread zur Zeit.** `World` ist `Send`, nicht `Sync`. Der Einlauf dauert, also die
  Welt auf einem Neben-Thread erzeugen und übergeben.
- **Lesen wartet.** Während ein Schritt rechnet, blockiert jeder Zugriff außer `step_ready`
  und `step_in_flight`. Felder zwischen `finish_step` und dem nächsten `begin_step`
  kopieren, den Pinsel so lange aussetzen (wie `Main.gd`).
- **Zwei Sorten Felder.** `sim_*` ist jederzeit lesbar. Farben, Masken und Seespiegel
  (`heights`, `filled`, `bands`, `water`, `color`, `surface`, `cover`, `flow`, `protect`,
  `forest`, `plume`) rechnet erst `prepare_frame`; jede Änderung der Welt verwirft sie. So
  stammen beide Sorten immer aus einem Stand.
- **Drei Frame-Felder haben ein Gedächtnis.** `water`, `protect` und `forest` hängen auch an
  früheren Frames desselben Handles, mit Absicht: Wald wächst über Jahre nach (Issue #167),
  das Wasserfeld ist zeitlich geglättet. Zwei Handles mit gleichem Fingerabdruck können dort
  verschieden sein, ebenso eine Welt vor dem Speichern und nach dem Laden. Alle anderen
  Felder kommen nur aus dem Weltstand
  (`tests/check_state.rs`: `only_water_protect_and_forest_remember_earlier_frames`).
- **Grenzen.** Ein Schritt rechnet höchstens 100.000 Jahre. Laden lehnt Dateien mit
  unmöglichen Werten ab, statt dass die Simulation später den Prozess beendet.
- **Nach Pinselhieben** `recompute_flow`, sonst bleiben Abfluss und Seen auf dem alten Stand.
- **Unterschied zum Export:** `sim_meander_born` trägt live die echten Geburtsjahre, im
  Export überall −∞, weil sie nicht im Spielstand stehen. Alle anderen Felder sind
  bit-gleich (`tests/world.rs`).
- `sim_flowWeight`, `sim_strahler` und `sim_meander_*` werden beim Lesen nachgerechnet;
  die ersten beiden sind entsprechend teuer.

Ein Programm, das diese Crate einbindet, setzt seinen rpath selbst; `rr` tut das schon
(`crates/viewer/build.rs`). Cargo reicht den Ordner nur an DIREKTE Abhängige weiter: wer
die Simulation über `sim` mit dem Feature `bridge` nutzt, trägt `simbridge` zusätzlich
selbst als Abhängigkeit ein.

Für das Spiel gibt es darüber den fertigen Sim-Thread mit Befehlen und Paketen:
`crates/sim` (`LiveWorld`, `WorldSource`). `cargo test -p sim` prüft seine Regeln ohne
Swift, `cargo test --release -p sim --features bridge` mit der echten Welt.

## macOS

Gebaut und getestet mit Swift 6.4.4 aus Xcode (2026-12-22): Installationsname
`@rpath/libRiverSimBridge.dylib`, der rpath zum Bau-Ordner greift. `.build/release` ist dort ein
Verweis auf `.build/out/Products/Release`. Ungeprüft: der rpath des App-Bundles
(`@executable_path/../Frameworks`).
