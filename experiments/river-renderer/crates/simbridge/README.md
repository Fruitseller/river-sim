# simbridge

Treibt die Swift-Simulation LIVE aus Rust: erzeugen, rechnen, pinseln, speichern und
ihre Felder lesen (Namen, Typen, Einheiten: `docs/EXPORT_FORMAT.md`).

```rust
let mut world = simbridge::World::new(1337)?;   // Produktions-Config samt Einlauf, blockiert
world.step(100.0)?;                             // blockiert
let heights: Vec<f32> = world.field("sim_h")?;  // n×n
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
| `RS_THREADS=<zahl>` | Zur Laufzeit: höchstens so viele Fäden je Pass, sonst alle Kerne. Das Ergebnis bleibt gleich (`SimCore/Sources/SimCore/Workers.swift`) |

Die Crate ist Mitglied des Workspace, aber nicht in `default-members`: so teilt sie
Lockfile und `target/`, und `cargo build|test|clippy` ohne `-p` kommt ohne Swift aus.
Nur `--workspace` zieht sie mit. Ein Feature leistet das nicht, weil eine Crate mit
abgeschaltetem Feature leer mitgebaut würde.

## Benutzen

- **Ein Thread zur Zeit.** `World` ist `Send`, nicht `Sync`. Der Einlauf dauert, also die
  Welt auf einem Neben-Thread erzeugen und übergeben.
- **Jeder Aufruf blockiert.** Wer daneben zeichnet, rechnet auf einem eigenen Thread, wie
  `crates/sim` es tut.
- **Zwei Sorten Felder.** `sim_*` ist jederzeit lesbar. Farben, Masken und Seespiegel
  (`heights`, `filled`, `bands`, `water`, `color`, `surface`, `cover`, `flow`, `protect`,
  `forest`, `plume`) rechnet erst `prepare_frame`; jede Änderung der Welt verwirft sie. So
  stammen beide Sorten immer aus einem Stand.
- **Sechs Frame-Felder haben ein Gedächtnis.** `water`, `color`, `surface`, `cover`, `protect`
  und `forest` hängen auch an früheren Frames desselben Handles, mit Absicht: Wald wächst über
  Jahre nach (Issue #167). Wasserfeld und Schutzmaske folgen den Flussbändern, und die entstehen
  erst neu, wenn sich ein Lauf merklich bewegt hat; neue Arme wachsen über 180 Jahre ein,
  verlassene versiegen über 150. Farbe und Material (`color`, `surface`, `cover`) übernehmen die
  nasse Wiese aus dem Wasserfeld. Zwei Handles mit
  gleichem Fingerabdruck können dort verschieden sein, ebenso eine Welt vor dem Speichern und
  nach dem Laden. Alle anderen Felder kommen nur aus dem Weltstand
  (`tests/check_state.rs`: `only_water_material_and_masks_remember_earlier_frames`).
- **Grenzen.** Ein Schritt rechnet höchstens 100.000 Jahre. Laden lehnt Dateien mit
  unmöglichen Werten ab, statt dass die Simulation später den Prozess beendet.
- **Nach Pinselhieben** `recompute_flow`, sonst bleiben Abfluss und Seen auf dem alten Stand.
- **Nach dem Laden** ist `sim_meander_born` überall −∞, die Geburtsjahre stehen nicht im
  Spielstand. Alle anderen `sim_*`-Felder sind bit-gleich (`tests/world.rs`).
- `sim_flowWeight` und `sim_meander_width` werden beim Lesen nachgerechnet; das erste ist
  entsprechend teuer.

Ein Programm, das diese Crate einbindet, setzt seinen rpath selbst; `riversim` tut das schon
(`crates/game/build.rs`). Cargo reicht den Ordner nur an DIREKTE Abhängige weiter: wer
die Simulation über `sim` mit dem Feature `bridge` nutzt, trägt `simbridge` zusätzlich
selbst als Abhängigkeit ein.

Für das Spiel gibt es darüber den fertigen Sim-Thread mit Befehlen und Paketen:
`crates/sim` (`LiveWorld`, `WorldSource`). `cargo test -p sim` prüft seine Regeln ohne
Swift, `cargo test --release -p sim --features bridge` mit der echten Welt.

## macOS

Gebaut und getestet mit Swift 6.4.4 aus Xcode (2026-12-22): Installationsname
`@rpath/libRiverSimBridge.dylib`, der rpath zum Bau-Ordner greift. `.build/release` ist dort ein
Verweis auf `.build/out/Products/Release`. Den rpath des App-Bundles
(`@executable_path/../Frameworks`) setzt und prüft `scripts/package-macos.sh`.

## Windows

Braucht Swift von swift.org samt Visual Studio Build Tools und Windows-SDK. Gelinkt wird per `raw-dylib`, also ohne
Importbibliothek, und `build.rs` legt `RiverSimBridge.dll` neben das Programm. Die Swift-Laufzeit muss zum Starten im
`PATH` liegen, der Installer trägt sie dort ein.

Im Kreuzbau von Linux oder macOS baut `swift` keine DLL. Mit `SIMBRIDGE_LIB_DIR=<ordner mit RiverSimBridge.dll>` legt
`build.rs` eine fertige daneben, ohne die Variable linkt das Programm trotzdem und `build.rs` warnt.
