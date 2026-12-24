# Vom Prototyp zum Spiel: Live-Anbindung des Rust-Renderers

Status: Plan, Fassung 2 nach dem Review vom 2026-12-22 (`LIVE_PLAN_REVIEW.md`, Zweig
`t3/live-plan-review`). Erledigt ist nur der erste Teil von M0 (Messen). Stand der Belege:
Renderer `82235e12`, Brücke `5b7ab4be` (Zweig `t3/sim-bridge`, noch nicht integriert).

Ziel: Der Renderer unter `experiments/river-renderer` zeigt eine laufende Welt statt eines
Exports, hat die Bedienung der Godot-Fassung und erscheint als Mac-App in einem von Hand
ausgelösten GitHub-Release. Die Simulationsphysik bleibt, wie sie ist.

Kürzel in den Belegen (die Godot-Fassung samt `Main.gd` ist seither entfernt, ihr letzter Stand ist
`e6439904`):

- `R/` = `experiments/river-renderer/crates/renderer/src/`, `WGSL/` = `experiments/river-renderer/shaders/`
- `S/` = `experiments/river-renderer/crates/scene/src/`
- `View/` = `experiments/river-renderer/crates/viewer/src/`
- `Sim/` = `SimCore/Sources/SimCore/`, `Rend/` = `SimCore/Sources/SimRender/`
- `Main.gd` = `game/scripts/Main.gd`

Begriffe: `V` ist die Verschiebung aus § 3.3. A ist der gezeigte Detailstand, B der nächste. Die
**Zeitrafferstufe** rechnet Höhe und Gerinne mit 2048², die **volle Stufe** mit 4096².

**[Annahme]** heißt: nicht gemessen und nicht am Code belegt. **[gerechnet]** heißt: aus Formaten,
Schrittlisten oder Messwerten im Text ausgerechnet. **[Setzung]** ist ein Schwellwert, den ich
gewählt habe. Zahlen „M4 Max" stammen aus Anhang A, der README des Renderers oder
`docs/perf-measurements.md`, Zahlen „VM" von einer Linux-VM mit 4 Kernen. VM-Zeiten zeigen
Verhältnisse, keine Mac-Zeiten.

## Kurzfassung

1. Die Sim läuft im selben Prozess, als Swift-Bibliothek mit C-ABI. Ein eigener Sim-Thread
   besitzt die `WorldSession` allein, der Hauptthread schickt Befehle und holt Ergebnisse ab.
   Das steht auf `t3/sim-bridge` schon, ist aber nie auf macOS gelaufen.
2. Der Renderer bekommt zwei Datenwege. Der schnelle bringt je Sim-Takt die Höhe und zeigt sie als
   Verschiebung `V`. `V` wirkt nur dort, wo Geometrie ausgegeben wird. Alles Gebackene wird im
   Bezugsraum von A abgefragt, sonst werden Hänge schwarz. Der langsame Weg rechnet Gerinne,
   Synthese, Relief, Pflanzen und Licht im Hintergrund neu.
3. Im Zeitraffer rechnet der langsame Weg immer in der Zeitrafferstufe. Die volle Stufe folgt bei
   Pause und Strichende. Ein Detailstand ist damit rund 3 s alt, wenn er fertig eingeblendet ist
   [gerechnet]. In voller Stufe wären es rund 5 s.
4. Ob das Detail von Stand zu Stand ruhig bleibt, weiß niemand. Fünf Versuche in M0 klären das und
   die übrigen Unbekannten, bevor jemand Pässe umbaut. Scheitert Versuch a und b oder Versuch c,
   wird § 3 neu entworfen. Brücke, Bedienung und Release laufen davon unabhängig weiter.
5. Der erste spielbare Schnitt (M1) baut je Weltstand einen neuen `Renderer` und zeigt analytisches
   Wasser. Er stockt bei jeder Übernahme sichtbar. M2 nimmt die Stocker weg und schaltet hart um,
   M3 blendet.

## 1. Zielarchitektur

### 1.1 Prozessmodell

Entscheidung: ein Prozess, Swift als dynamische Bibliothek mit C-ABI.

| Weg | Dafür | Dagegen | Urteil |
| --- | --- | --- | --- |
| Swift-dylib mit C-ABI im Rust-Prozess | Puffer per Zeiger, eine App, gleiche Codebasis wie Godot | Ein Swift-Trap beendet das Spiel | **gewählt** |
| Swift statisch gelinkt | eine Datei weniger | Cargo müsste Swifts Autolink-Angaben und Runtime-Pfade nachbauen | später möglich, kein Gewinn für Nutzer |
| Eigener Sim-Prozess, Shared Memory | Absturz der Sim beendet das Fenster nicht | Protokoll, Lebenszyklus, zweites Binary; der Weltstand ginge beim Absturz trotzdem verloren | Rückfall, wenn Traps im Betrieb auftreten |
| Sim nach Rust übertragen | eine Sprache | `Terrain.swift` hat rund 7.500 Zeilen, Bit-Gleichheit und alle Wächter wären neu zu beweisen | verworfen |
| Godot behalten, Renderer als Extension | Bedienung bleibt | zwei Renderer, zwei GPU-Kontexte | verworfen |

Die Datenmenge entscheidet nichts: Ein voller Stand sind rund 37 MB (§ 2), einmal je Sekunde.
Für den gemeinsamen Prozess spricht die kleinere Zahl beweglicher Teile.

Pakete, die drei ersten gibt es auf `t3/sim-bridge`:

- `experiments/river-renderer/simbridge/` ist das Swift-Paket, Produkt `RiverSimBridge`
  (dynamisch), Einstiege per `@_cdecl`, Header `include/river_sim_bridge.h`.
- `crates/simbridge` enthält `extern "C"` und die sichere Hülle `World`. `build.rs` baut die
  Swift-Seite oder nimmt eine fertige Bibliothek aus `SIMBRIDGE_LIB_DIR`. Die Crate steht nicht in
  `default-members`, der übrige Workspace baut also weiter ohne Swift.
- `crates/sim` enthält Sim-Thread, Befehle und Pakete (`WorldSource`, `Command`, `Packet`). Die
  echte Sim hängt am Feature `bridge`, Tests laufen mit einer Attrappe.
- `crates/game` ist das Spiel und fehlt noch. `crates/viewer` bleibt Werkzeug für Shots, Benches
  und Kamerafahrten.

### 1.2 Threads

```
Hauptthread (winit)      Sim-Thread (Rust, besitzt WorldSession)    Feld-Worker (Rust)
Eingabe, UI, Kamera  ──► Command in Reihenfolge ──► step/brush/…
Packet::Fast         ◄── Höhe und Seespiegel je Takt
                         Packet::Full (auf RequestFull) ───────────► channel, floodplain,
                                                                    Synthese-Vorbereitung,
                                                                    Staging-Puffer füllen
Detailstand abholen  ◄──────────────────────────────────────────── fertiges Bündel
GPU-Arbeit in Scheiben, Umschalten oder Blenden
```

`WorldSession` verlangt genau einen Besitzer-Thread (`Rend/WorldSession.swift:29` ff.). Den stellt
in Rust ein eigener Thread, er ruft die synchronen Einstiege. `beginStep` holt nur den Zeitraffer
vom Hauptthread. `generate`, `load`, `save`, `recomputeFlow` und Sprünge blockieren Godot heute
(`docs/perf-measurements.md` § L, „Offene Punkte"). Einlauf und Erzeugung dauerten auf der VM 18
bis 25 s. Mit einem Sim-Thread laufen alle Befehle auf demselben Weg im Hintergrund. Die Rechnung
bleibt dieselbe, `testBackgroundStepsAreBitIdenticalToSynchronousSteps`
(`WorldSessionTests.swift:222`) prüft beide Wege.

Regeln:

- Der Hauptthread wartet nie auf Sim oder Feld-Worker. Er liest Kanäle nur mit `try_recv`.
- Der Sim-Thread beginnt einen Zeitrafferschritt nur, wenn kein Befehl wartet.
- Kommt der erste Pinselhieb während eines Schritts, wartet er dessen Rest ab. Mit einem
  angeforderten vollen Paket dahinter sind das auf dem M4 Max bis zu 94 ms (47–57 ms Schritt plus
  31–37 ms Frame, § L). Sichtbar ist die Wartezeit nicht, weil der Renderer den Strich vorhersagt
  (§ 3.8).
- Der Sim-Thread setzt auf dem Mac die QoS-Klasse `userInitiated` wie `Rend/BackgroundJob.swift:57`.
- Die Sim nutzt über `concurrentPerform` alle Kerne, Gerinne und Aue nehmen
  `available_parallelism` (`S/channel/raster.rs:116`, `S/floodplain/mod.rs:341`). Beide laufen im
  Zeitraffer gleichzeitig. Wie viel das kostet, misst Versuch d. Der Feld-Worker bekommt eine
  einstellbare Thread-Obergrenze.
- Sprünge laufen in 2.000-Jahre-Stücken. Zwischen den Stücken kommt `CancelJump` an die Reihe.
- Jeder Aufruf der C-ABI läuft auf macOS in einem eigenen `autoreleasepool`. Der Sim-Thread ist ein
  Rust-Thread ohne Run-Loop, `SimCore` legt selbst keinen Pool an. Objekte, die Foundation
  autoreleast, lägen sonst bis zum Ende des Threads.

### 1.3 Besitz

| Was | Besitzer |
| --- | --- |
| `Terrain`, `RenderState` | `WorldSession` auf dem Sim-Thread |
| Paket | Rust. `rsb_read_field` kopiert in einen Puffer des Aufrufers, Swift gibt keinen Speicher heraus |
| Gezeigter Stand (Höhe, Seespiegel, Jahr, `area`, `receiver`) | Hauptthread. Raycast, Pinselkuppel, Kamera-Presets und Jahresanzeige lesen nur ihn |
| Vorhersage des laufenden Strichs | Hauptthread (§ 3.8) |
| Detailstand A und B | Renderer auf dem Hauptthread |
| Tempo, Werkzeug, Kamera, UI | Hauptthread |

Jedes Paket trägt `Stamp { world, state, year }`. `world` steigt bei Neu und Laden, `state` bei
jeder Änderung. Der Renderer verwirft Ergebnisse alter Welten. Damit entfällt die Disziplin von
Godots `_settle_sim()`: Pakete kommen aus einem Kanal in Reihenfolge an, ein älterer Stand kann
keinen neueren verdrängen.

### 1.4 C-ABI

Stand auf `t3/sim-bridge`, alle Namen mit Vorsatz `rsb_`:

| Gruppe | Funktionen |
| --- | --- |
| Lebenszyklus | `create(seed, n, settle_years)`, `destroy`, `generate`, `last_error` |
| Zeit | `step`; `begin_step`, `step_ready`, `step_in_flight`, `finish_step` (der Sim-Thread braucht nur `step`) |
| Eingriffe | `brush(world, tool, x, z, radius, strength, target)`, `recompute_flow` |
| Spielstand | `open`, `save`, `load`, `saved_grid_size` |
| Kennwerte | `seed`, `year`, `grid_size`, `world_size`, `cell_size`, `sea_level`, `height_floor`, `height_ceiling`, `height_scale`, `fingerprint` |
| Felder | `prepare_frame`, `field_count`, `field_info`, `read_field` |

Fehler kommen als negative Codes (`RSB_ERR_ARGUMENT`, `_STEP`, `_IO`, `_FRAME`), der Klartext aus
`rsb_last_error`. Felder mit Vorsatz `sim_` sind jederzeit lesbar. Die Frame-Felder gibt es erst
nach `rsb_prepare_frame`, und jede Änderung der Welt verwirft sie. `prepare_frame` ruft
`renderFrame(.settled)`, also Overlays und Bänder ohne Drossel aus genau einem Stand.

Was Brücke und `crates/sim` noch fehlt:

1. Eine Versionsnummer. Im Bundle kommen Programm und Bibliothek aus demselben Lauf, beim
   Entwickeln nicht.
2. Diagnose: Kennzahlen, Δ-Karte, Referenz setzen (`debugTerrainStats`, `heightDifferenceBytes`,
   `captureDebugReference`). Nötig für M6.
3. Der Seespiegel im schnellen Paket. `Packet::Fast` trägt nur `heights`. Das Feld
   `sim_waterLevel` ist ohne `prepare_frame` lesbar, es fehlt also nur die Zeile in `crates/sim`.
   § 3.3 braucht sie.
4. Der `autoreleasepool` aus § 1.2.
5. Die Nummer des letzten enthaltenen Pinselhiebs im schnellen Paket (§ 3.8).

### 1.5 Fehlerfälle

| Fall | Verhalten |
| --- | --- |
| Bibliothek passt nicht zum Programm | Versionsnummer beim Start prüfen, Abbruch mit Klartext |
| Laden scheitert | `Packet::Error`. Die Welt bleibt unverändert (`testFailedLoadLeavesTheWorldUntouched`, `WorldSessionTests.swift:91`) |
| Spielstand hat anderes Gitter | `rsb_saved_grid_size` vor dem Laden prüfen und ablehnen, wie `Main.gd:1783`. Beim Start mit einer Datei gibt es noch kein Gitter, dort gilt das der Datei |
| Speichern scheitert, Platte voll | `Packet::Error`. Der alte Spielstand bleibt, weil `WorldSnapshot` atomar schreibt (`Sim/WorldSnapshot.swift:155`) |
| Swift-Trap (`precondition`, Überlauf) | Prozess endet, nicht abfangbar. Autosave alle 5 min in eine eigene Datei (M5) |
| **Beenden** | Das Fenster schließt sofort. Steht kein Speichern aus, endet der Prozess ohne den Sim-Thread abzuwarten. Heute wartet `Drop` von `Worker` den laufenden Schritt ab, während `generate` also bis zu 25 s (VM). Steht ein `Save` aus, wartet das Spiel auf `Packet::Saved` oder `Error` und zeigt das an |
| Sim langsamer als der Takt | Takte fallen aus, Jahre sammeln sich bis zum Deckel 240 je Schritt (`Main.gd:1969`) |
| Feld-Worker langsamer als die Sim | `RequestFull` geht erst raus, wenn er frei ist. Es staut sich nichts |
| Fenster verdeckt | Nach 16 nicht abgeholten Paketen wartet die Sim (`OUTBOX`) |
| Fehler im Feld-Worker | alter Detailstand bleibt, Meldung in der Diagnose |
| GPU-Gerät verloren | heute nur gezählt und gemeldet (`R/gpu.rs`). Spiel: Hinweis, Welt sichern, Renderer neu aufbauen |

## 2. Datenvertrag live

### 2.1 Zwei Pakete

- **`Fast`**, jeder Sim-Takt und jede Gruppe von Pinselhieben: `heights`, dazu nach Lücke 3 aus
  § 1.4 der Seespiegel. Je 2,1 MB.
- **`Full`**, auf `RequestFull`: eine geprüfte `Scene` aus einem einzigen Weltstand
  (`Scene::from_parts`). Rund 37 MB bei n = 720. Das erste Paket jeder Welt ist immer ein `Full`.

Ein voller Stand darf nie gemischt sein. Bett, Wasserspiegel und Abfluss müssen aus demselben
Schritt stammen, sonst steht Wasser neben dem Gerinne. `RenderState.frame` drosselt Overlays sonst
auf 0,30 s und Bänder auf 1 Hz, `.settled` umgeht beides (`Rend/RenderState.swift:220–229`).
`.settled` umgeht auch die weiche Wasserblende von 0,15. Das Rust-Bild nutzt von `water` nur den
G-Kanal, und die Synthese schneidet ihn hart bei 90 (`R/fields/synth.rs:434`). Seeufer nahe der
Schwelle könnten deshalb von Stand zu Stand kippen **[Annahme]**. Versuch a sieht das mit.

Schmutzige Bereiche überträgt die Brücke nicht. Im Zeitraffer ändert sich zu viel (§ 3.2), und
37 MB alle ein bis zwei Sekunden sind auf dem Mac kein Engpass.

### 2.2 Frame-Felder

Größen für n = 720, also 518.400 Zellen: f32 = 2,07 MB, u8×4 = 2,07 MB, u8 = 0,52 MB.

| Feld | Woher live | Größe | Rate | Schmutzig | Leser in Rust |
| --- | --- | ---: | --- | --- | --- |
| `heights` | `WorldFrame.heights` (Double → f32) | 2,07 | schnell + voll | Zeitraffer: ganz. Pinsel: Kreis | Synthese, Gerinne, Wind, Relief, Raycast |
| `filled` | `WorldFrame.waterLevel` | 2,07 | voll | ganz | Gerinne, Synthese |
| `bands` | `WorldFrame.bands`, Reihenfolge wie `SimNode.packBands` | 32 B | voll | ganz | Pflanzen (`R/passes/vegetation/plants.rs:72`) |
| `water` | `frame.overlays.water` | 2,07 | voll | ganz | nur G-Kanal in den Synthese-Masken (`R/fields/synth.rs:431`) |
| `color` | `overlays.colors` | 2,07 | voll | ganz | Relief, Pflanzen, Wasser |
| `surface` | `overlays.surfaces` | 2,07 | voll | ganz | Synthese, Relief, Pflanzen |
| `cover` | `overlays.covers` | 2,07 | voll | ganz | Synthese, Relief, Pflanzen |
| `flow` | `overlays.flowDetail` | 0,52 | voll | ganz | Pflanzen |
| `protect` | `overlays.protectMask` | 0,52 | voll | ganz | Synthese-Masken (`synth.rs:430`) |
| `forest` | `overlays.forestMask` | 0,52 | voll | ganz | Relief, Pflanzen |
| `plume` | `overlays.plume` | 2,07 | voll | ganz | Wasser (`R/passes/water/mod.rs:95`) |
| `ribbon_{verts,colors,uvs,uv2s,flows,profile,indices,strip_starts}` | `WorldFrame.ribbons` | variabel | – | – | nur Vergleich: **streichen** |
| `corridor_{verts,normals,colors,uvs,uv2s,custom,indices}` | `RibbonMesh.corridor` | variabel | – | – | **streichen** |
| `spray` | `RiverSpray` | variabel | – | – | **streichen**, Rust hat eigene Quellen aus `scene::channel` |

Die Bänder werden in Swift trotzdem gebaut, weil `protect` und `forest` an ihrer Deckung hängen
(`Rend/RenderFrame.swift`, Kommentare an `protectMask` und `forestMask`). Der Aufwand steckt in den
31–37 ms je Frame auf dem M4 Max.

### 2.3 Felder aus Godot-Skripten und -Shadern

| Feld im Export | Heutige Quelle | Live |
| --- | --- | --- |
| `amplify_relief`, `amplify_maps` | Compute-Shader aus `TerrainAmplifier.gd` | **streichen**. Die eigene Synthese ersetzt sie, der Schalter `surface_godot` bleibt für Vergleiche mit Exporten |
| `air_params` | `Air.gd` | **streichen**, Rust hat eigene Atmosphäre |
| `manifest.world` | Export | aus `SimConfig` und `RenderContract` über die Brücke |
| `manifest.camera` | `Main.gd` | aus der Spielkamera. `Manifest` verlangt das Feld heute, der Live-Aufbau setzt es |
| `manifest.light` | `Lighting.gd` | Konstanten in Rust: Azimut −50°, Höhe 26°, Farbe und Energie (`game/scripts/Lighting.gd:20–29`) |
| `calibration` | `CalibrationRegistry` | nur `heightScale` und `defaultSeed` |
| `materials`, `meshes` | Export | **streichen** |
| `frame.scalars` (`trigger`, `year`, `water_blend`, `ribbons`) | Frame-Dictionary | `trigger` und `year` im Paket, die anderen beiden streichen |
| `frame.frames`, `key_from_frame`, `source`, `state`, `godot.png` | Protokoll des Exports | **streichen**, Weltnummer und Standnummer ersetzen sie |
| `world.rsworld` | Spielstand neben dem Export | entfällt, die Welt lebt in der Sitzung |

Nichts aus Godot muss für das Bild neu gebaut werden. Neu entsteht nur die Bedienung (§ 4).

### 2.4 Sim-Felder, die der Renderer liest

Alle kommen mit dem vollen Paket, alle ändern sich weltweit.

| Feld | Quelle in `Terrain` | Sichtbarkeit heute | Größe | Leser |
| --- | --- | --- | ---: | --- |
| `sim_area` | `area` | public, auch `session.flowArea` | 2,07 | Gerinne, Synthese, Wolken, Kamera |
| `sim_receiver` | `receiver` (i32) | public, auch `session.receivers` | 2,07 | Gerinne, Synthese, Kamera |
| `sim_barAge` | `barAge` | public | 2,07 | Aue, Relief, Pflanzen |
| `sim_rain` | `rain` | public | 2,07 | Wolken, Relief, Pflanzen |
| `sim_temperature` | `temperature` | public | 2,07 | Wolken |
| `sim_ice` | `ice` | public | 2,07 | Gerinne, Relief |
| `sim_veg` | `veg` | public | 2,07 | Wasserqualität, Relief, Pflanzen |
| `sim_vegClass` | `vegClass` (u8) | public | 0,52 | Wasserqualität |
| `sim_flowWeight` | `flowWeight` | public (`Sim/Terrain.swift:110`), der Export rechnet es auf einer Kopie nach | 2,07 | Wasserqualität |
| `sim_lithErodeK` | `lithErodeK` | internal (`Sim/Terrain.swift:121`) | 2,07 | Wasserqualität |
| `sim_riparian` | `riparian` | **private** (`Terrain.swift:211`) | 2,07 | Pflanzen |
| `sim_lithBed` | `lithBed` | **private** (`Terrain.swift:125`), fix je Seed | 2,07 | Synthese, Relief |
| `sim_lithProvince` | `lithProvince` | **private** (`Terrain.swift:128`), fix je Seed | 2,07 | Synthese, Relief |
| `sim_meander_{cell,discharge,strip_starts}` | `meander.channels` | public | klein | Aue, Gerinne |
| `sim_meander_width` | `MeanderState.beltWidthCells` (`Sim/Meander.swift:590`) | public | klein | Aue |
| `sim_oxbow_{cell,strip_starts,age}` | `meander` | public | klein | Aue, Altarme |

`lithBed` und `lithProvince` ändern sich nur mit der Welt und müssten nur dann reisen. Die Brücke
schickt sie heute immer mit, zusammen 4 MB. `flowWeight` rechnet sie wie der Export auf einer Kopie
der Welt nach (`nextFlowWeight`): auf der VM 94 der 103 ms für alle Felder. Wird das auf dem Mac
zum Posten, reicht der Wert des letzten Schritts.

`sim_meander_world` liest nur die Kamerafahrt des Viewers (`View/path.rs:94`). Es ist
`grid_origin + cell · (i, j)` und braucht keine Übertragung.

### 2.5 Sim-Felder ohne Leser

Diese überträgt die Brücke nicht. Wer eines braucht, ergänzt eine Zeile in Brücke und Tabelle.

`sim_h` (gleich `heights`), `sim_rock`, `sim_sed`,
`sim_upliftBase`, `sim_rainWeight`, `sim_lithHardness`, `sim_snow`, `sim_hf`, `sim_lakeBalance`,
`sim_saltCrust`, `sim_endorheicInflow`, `sim_endorheicBasin`, `sim_playaBed`, `sim_areaMFD`,
`sim_floodParent`, `sim_order`, `sim_isChannel`, `sim_streamMap`, `sim_streamRate`, `sim_disturb`,
`sim_regenPending`, `sim_underIce`, `sim_strahler`, `sim_meander_run`, `sim_meander_bend`,
`sim_meander_born`, `sim_oxbow_world`.

Zwei davon könnten später nützen. `sim_meander_born` gibt es nur live, im Spielstand fehlt es,
und es sagt, wo ein Arm neu einwächst. `sim_saltCrust` zeigt Playas, die der Rust-Renderer heute
nur über die Makrofarbe kennt.

### 2.6 Swift-Seite

Erledigt auf `t3/sim-bridge`: `SimRender.WorldField` und `WorldSession.values(of:)` geben die
Felder heraus, `SimCore` öffnet die privaten nur mit Zugriffsstufe `package`. Die Physik ist
unberührt, Abnahme bleibt `simperf --hash` vorher gleich nachher.

Offen sind die Lücken aus § 1.4. Jede Änderung unter `SimCore/Sources` ändert den Build-Stempel
(`scripts/build-stamp.sh`), die Godot-Extension ist danach neu zu bauen. Die Diagnose für M6
gehört deshalb in einen einzigen Commit.

## 3. Aktualisierung im Zeitraffer

### 3.1 Was heute nicht geht

Der Renderer kennt keinen zweiten Weltstand:

- `Renderer` hält eine feste `Arc<Scene>` und einen festen Feldspeicher (`R/lib.rs`, `struct
  Renderer`), es gibt keinen Weg, sie zu tauschen. Die Taste `R` hilft nicht: Sie baut nur die Pässe
  neu, die Felder von Gerinne, Aue und Wind kehren früh zurück (`R/fields/water.rs:35`,
  `aue.rs:23`, `wind.rs:177`).
- `mark_fields_dirty` (`R/lib.rs:343`) rechnet dieselben Texturen neu. `world_dirty` schaltet dabei
  alle Scheiben ab: Synthese (`R/fields/height.rs:167`), Relief (`R/fields/relief/mod.rs:572`) und
  indirektes Licht (`R/fields/light/indirect.rs:84`) laufen dann in einem Bild. Mit dem Einlauf des
  Wassers sind das über 2 s GPU am Stück.
- Sonnenhöhe `sun_h`, Nebelbecken und Wolkenbank rechnen je in einem Bild, sobald sich die Höhe
  ändert (`STAGES` in `R/fields/light/mod.rs:118–130`). Dafür gibt es keine Zahlen.
- Ein neuer Stand verwirft das TAA-Vorbild (`R/lib.rs`, `render`, Variable `same`).
- `HeightField::record` beginnt bei jedem neuen Eingang von vorn (`height.rs:154`). Kommt der
  nächste Stand, bevor die Scheiben durch sind, wird die Synthese nie fertig. Deshalb fordert der
  Renderer Stände an, statt sie geschickt zu bekommen.
- Die Strömungssimulation holt Zeit nach (§ 3.6).

### 3.2 Kacheln helfen nicht

`research/entwurf-inkrementelle-synthese.md` fragt als Erstes, ob sich eine Synthese nur für
schmutzige Kacheln lohnt, und nennt ein Drittel als Grenze. Gemessen mit der Produktionswelt,
Seed 1337, 45 × 45 Kacheln, davon rund 1.150 mit Land:

| Abstand der Stände (Jahr 20.000) | Δy > 0,005 | Δy > 0,010 | Δy > 0,020 | Abfluss ±19 % |
| --- | ---: | ---: | ---: | ---: |
| 1 Takt bei 30 J./s (7,5 J.) | 41 % | 33 % | 21 % | 21 % |
| 4 Takte bei 30 J./s (30 J.) | 51 % | 45 % | 37 % | 34 % |
| 1 Takt bei 60 J./s (15 J.) | 39 % | 30 % | 20 % | 20 % |
| 4 Takte bei 60 J./s (60 J.) | 54 % | 46 % | 37 % | 31 % |

Δy in Welteinheiten, ein Texel der Höhe misst 0,027. Dazu käme noch der Rand je Kachel. Bei einem
Stand je Sekunde ist fast die halbe Karte und damit der größte Teil des Lands neu. Der Entwurf
nennt für diesen Fall selbst den besseren Weg, einen größeren Takt mit Überblendung. Kacheln
bleiben eine Option für den Pinsel, der nur einen Kreis berührt.

### 3.3 Schneller Weg: `V` nur an der Geometrie

```
V_A(x, z)       = Sim-Höhe jetzt − Sim-Höhe, aus der A gerechnet ist
gezeigter Punkt = p_A + (0, V_A, 0)
Abfrage         = Feld_A(p − (0, V_A, 0))
```

`V` ist eine Textur 720² R32F, bilinear gelesen, je Takt neu geschrieben. Zwischen zwei Takten
gleitet sie linear, das Gelände läuft der Sim also einen Takt (0,25 s) nach.

Fassung 1 wollte `V` in `surface.wgsl` addieren. Das ist falsch, der Code zeigt es: `sun_h`
speichert absolute Schattenhöhen (`WGSL/fields/light/sun.wgsl:66–70`), und `common/light.wgsl:89–107`
vergleicht sie mit der Höhe des Punkts. Sinkt eine ebene Fläche um mehr als rund 0,04, liegt sie
unter ihrer eigenen Schattenhöhe und wird schwarz. Nach vier Takten bei 60 J./s haben 23 % der
Kacheln eine Zelle über 0,05 (Anhang A). Dazu lesen die Back-Pässe dieselbe Funktion, sie würden
`V` einbacken, `surface_top` sogar doppelt.

Also gilt: **Wer Geometrie ausgibt, addiert `V`. Wer ein Feld liest, zieht `V` vorher ab.**

| Leser | Umgang mit `V` |
| --- | --- |
| Gelände, Pflanzen, Blöcke, Wiese (Vertex) | `V` am Ausgang addieren. Bei Pflanzen und Blöcken am Fußpunkt, sonst verbiegen sie sich |
| `surface.wgsl`, `surface_top`, Relief samt Fenstern, `wind_shelter`, Abpraller | kennen `V` nicht, sie bleiben im Bezugsraum von A. Fensterstreifen, die beim Schwenk neu entstehen, passen damit ohne Naht an alte |
| Schatten `sun_h`, Kronenschatten, Himmelssicht | Abfrage mit `p.y − V_A` |
| Gesteinsschichten und Scans (`terrain.wgsl:166`, `geology.wgsl:259`) | Abfrage mit `p.y − V_A`. Die Schicht wandert im Zeitraffer mit dem Hang und springt beim nächsten Stand zurück. Wie sehr das auffällt, zeigt Versuch c |
| Luft, Nebel, Wolken | echte Höhe `p.y`. Die Dichte ändert sich über 0,1 Einheiten nicht sichtbar **[Annahme]** |
| G-Puffer `world_prev` | trägt den Punkt mit dem `V` des VORIGEN Bilds. Das Gelände meldet heute „ruht" (`WGSL/common/gbuffer_write.wgsl:25–28`), mit `V` gäbe das Geisterbilder. Bäume setzen das Feld schon (`tree.wgsl:193`) |
| LOD und Auswahl | `height_minmax` um den größten und kleinsten `V`-Wert der Kachel weiten. Die CPU-Kopien in `R/passes/terrain/mod.rs` (fester Rand 0,8, Z. 41), `Relief::ground` (`R/fields/relief/mod.rs:448`) und `TreeShadow::heights` (`tree_shadow.rs:76`) je Takt nachführen. Beim Anheben mit Stärke 1 wächst der Hügel um 0,144 Einheiten je Bild, der feste Rand ist nach rund 0,1 s verbraucht |

**Wasser** bekommt eine eigene Verschiebung `V_w` = Seespiegel jetzt − Seespiegel von A. Trockene
Zellen und Flüsse haben dort den Wert des Betts, Seen ihren Spiegel. Im Meer ist `V_w` fest 0. Das
ist Pflicht, denn der Wasserpass erkennt das Meer am Abstand zum Meeresspiegel (`water.wgsl:664`
von 0,03 bis 0,12, `sim.wgsl:48` von 0,02 bis 0,06). Der Übergang von `V` zu `V_w` an der
Uferlinie kann eine Stufe zeigen **[Annahme, Versuch c]**.

Grenzen: Verlegt ein Fluss sein Bett, hebt `V` das alte Gerinne an, statt ein neues zu zeigen. Neue
Schlagschatten entstehen erst mit B. Für Sprünge über 2.000 Jahre taugt `V` nicht (§ 3.9).

### 3.4 Langsamer Weg: Stand B

1. Der Feld-Worker ist frei und schickt `RequestFull`.
2. Er rechnet auf der CPU: Netz, Aue (mit geteiltem `past`), Gerinne-Raster,
   Synthese-Vorbereitung, Wind.
3. Er schreibt die Ergebnisse in Staging-Puffer. Der Hauptthread bekommt nur Kopierbefehle.
4. Der Renderer kopiert in Scheiben und rechnet B auf der GPU in Scheiben fertig.
5. Er wechselt von A nach B. In M2 hart, ab M3 über 0,5 s.
6. Erst nach dem Wechsel ist A frei und dient als Ziel des nächsten Stands.

Beim Wechsel gilt `gezeigte Höhe = mix(h_A + V_A, h_B + V_B, t)`. Beide Summen haben dieselbe
Grobform, es wechseln also nur Feinheiten und Material. Gebackenes fragt jeder Satz in seinem
eigenen Bezugsraum ab. Im Blendfenster liest das Gelände damit je Pixel zwei Sätze. Was das
kostet, ist ungemessen und gehört in Versuch c.

Bindungsgruppen halten Views fest. Jeder Satz hat deshalb eigene Texturen und eigene Gruppen,
getauscht wird nur, welche gebunden ist. Das indirekte Licht macht es vor: zwei gezeigte Sätze im
Überblenden, einer in Arbeit (`R/fields/light/indirect.rs:1–5`).

### 3.5 Zwei Stufen: 2048² im Zeitraffer, 4096² im Stand

Der reguläre Weg im Zeitraffer rechnet Höhe, Gerinne, Sonnenhöhe und Kronenfeld in der
Zeitrafferstufe, dazu die Relief-Stufen mit 1024 statt 2048 Texeln. Pause und Strichende rechnen
erst dieselbe Stufe und danach die volle.

Am Code nachgerechnet lohnt sich das doppelt. Beide Stufen beginnen mit denselben Ebenen: 512²,
1024² und 2048² sind in der 4096²-Synthese genau die Ebenen der 2048²-Synthese (`first = res >>
(levels − 1)`, gleiche `BLOCKS`). **Die volle Stufe kann also auf dem fertigen 2048²-Stand
weiterrechnen**, statt neu zu beginnen. Dafür muss der Renderer Höhe, Abfluss und Basis der
letzten Ebene aufheben.

| Synthese | Mio. Texelschritte | Bilder bei 24 Mio. je Bild | GPU am Stück |
| --- | ---: | ---: | ---: |
| 2048² | 448 | 21 | ≈ 73 ms |
| 4096² von vorn | 1.169 | 63 | ≈ 190 ms |
| 4096² als Fortsetzung | 743 | 44 | ≈ 121 ms |

[gerechnet aus der Schrittliste in `R/fields/synth.rs`; ms über 190 ms für 1.169 Mio.] Fassung 1
nannte 37 Bilder. Das war falsch, weil ein Schritt auf 4096² schon 16,8 Mio. Texel hat und zwei
davon nicht in ein Bild passen.

**Speicher.** Heute belegt eine Welt über 3 GiB [gerechnet]: Arbeitstexturen der Synthese 1.320 MiB,
Relief mit Fenstern rund 700, Strömungssimulation 380, `sun_h` 340, Kronenfeld 171, Gerinne und Aue
383, dazu Höhe, Licht und Bildziele. Was ein Satz zusätzlich kostet:

| Je Satz | 4096² (MiB) | Zeitrafferstufe (MiB) |
| --- | ---: | ---: |
| `height`, `height_minmax`, `surface_top` | 213 | 53 |
| Geländekarten der Synthese | 64 | 16 |
| `water_level`, `channel`, `flow_velocity`, `water_quality` | 315 | 79 |
| Aue, `coast` (Größe fest) | 68 | 68 |
| Relief: Weltstufe, Fenster, Attribute | 704 | 176 |
| `sun_h` | 340 | 85 |
| Kronenfeld | 171 | 43 |
| Pflanzenpuffer | 64 | 64 |
| **Summe** | **1.939** | **584** |

Folgerung: ein voller Satz und zwei kleine, nicht zwei volle. Der Zeitraffer pendelt zwischen den
kleinen, Pause und Strichende rechnen in den großen, während ein kleiner zu sehen ist. Das kostet
rund 1,2 GiB über dem heutigen Stand statt 1,9 GiB. Die Arbeitstexturen der Synthese (1,3 GiB) teilen
sich alle. Auf Geräten mit 8 GB reicht das trotzdem nicht. Dort bliebe nur die kleine Stufe mit
hartem Umschalten (offene Frage 1). Was wirklich belegt ist, misst Versuch e.

Ob 2048² in der Ansicht `nah` gut genug aussieht, ist nicht geprüft. Ein Texel misst dort 0,055
statt 0,027 Einheiten. `height_res`, `sun_res` und `relief_res` gibt es als Schalter, ein
Bildvergleich geht also vor jedem Umbau (Versuch a). Die Kante des Kronenfelds steht fest im Code
(`crown.rs:16`).

### 3.6 Wasser und die Regel gegen Nachholen

**Regel: Keine Stufe holt Arbeit nach, die mit einem Zeitsprung wächst.** Alles, was in fester
Schrittweite rechnet, hat einen Deckel je Bild und verwirft den Rest.

Der Anlass: Alle Bildzeiten vor `402d6786` liefen mit fester Zeit (1/60 s je Bild). Im Fenster mit
Wanduhr brauchte der Viewer 1,9 s je Bild. Nach jedem Bild ab 1 s hielt die Strömungssimulation das
für einen Zeitsprung und lief 8 Sekunden Wasserzeit neu ein (`R/passes/water/sim.rs:239`). Das
nächste Bild dauerte dadurch wieder über 1 s. Auch darunter holt sie nach: Ein Bild von 0,9 s
zieht rund 162 Schritte nach sich (Schleife ab Z. 262).

Für den Live-Betrieb heißt das:

- höchstens 4 Schritte je Bild [Setzung], überzählige Zeit verfällt. Das Wasser läuft dann kurz
  langsamer. Der Einlauf nach Zeitsprung bleibt nur für `rr shot` und Tests.
- Ein Einlauf über alle Kacheln kostet rund 1,8 s GPU für 1.440 Schritte, also 1,25 ms je
  Schritt. In Scheiben zu 4 Schritten sind das 360 Bilder oder 6 bis 9 s.

Daraus folgen drei Stufen:

- **M1:** überall `water_sim=0`, der analytische Weg. Es gibt ihn als Schalter
  (`R/passes/water/mod.rs:217`).
- **M2:** im Zeitraffer und im Strich analytisch. Nach der Pause läuft die Simulation unsichtbar in
  Scheiben ein und wird dann eingeblendet.
- **M3:** Warmstart. Kachelvorrat mit fester Obergrenze und Freiliste, heute liegt die Liste seit
  `Sim::new` fest (`sim.rs:63–92`). Kacheln aus A behalten Tiefe, Geschwindigkeit und Schaum, neue
  starten mit Solltiefe und Fließrichtung aus dem Gerinnefeld. Schwappt das, bleibt es im
  Zeitraffer beim analytischen Wasser. Bei 60 Jahren je Sekunde ist eine Welle in Echtzeit ohnehin
  nicht stimmig.

### 3.7 Budget

Das Bild kostet in `nah` 19,5 ms, gemessen bei 3456 × 2104. Der Referenzbildschirm hat 6016 × 3260,
also 2,7-mal so viele Pixel. In nativer Auflösung ist er für dieses Bild nicht flüssig zu haben,
auch ohne Weltarbeit. Jede Abnahme nennt deshalb Fenstergröße und `render_scale`. Vorgabe für den
Zeitraffer: `render_scale` so, dass das Standbild höchstens 19 ms braucht [Setzung].

Ziel im Zeitraffer: Median ≤ 25 ms, p95 ≤ 33,3 ms. Für Weltarbeit bleiben rund 5 ms GPU und 2 ms
Hauptthread. Reihenfolge je Bild, der Rest geht ins nächste:

1. `V` und `V_w` hochladen, immer.
2. Blenden, falls B fertig ist.
3. Genau eine große Arbeit an B.

| Schritt an B | Zeitrafferstufe, Bilder | volle Stufe als Fortsetzung, Bilder |
| --- | ---: | ---: |
| Kopieren, 16 MiB je Bild (147 bzw. 383 MiB) | 10 | 24 |
| Synthese | 21 | 44 |
| Relief mit Fenstern, 1,5 Mio. Texel je Bild | 5 | 17 |
| `surface_top`, Pflanzen (7 ms), Kronenfeld (4,7 ms) | 4 | 4 |
| `sun_h`, Nebelbecken, Wolkenbank | 3, **ungemessen** | 3, **ungemessen** |
| Indirektes Licht, 29 ms am Stück | 4 | 4 |
| **Summe** | **47 ≈ 1,2 s** | **96 ≈ 2,4 s** |

[gerechnet, 25 ms je Bild; Kopieren mit 16 MiB je Bild ist eine Annahme.] Das indirekte Licht
kostet bei `light_budget=4` in Wahrheit 7 ms je Bild (README des Renderers), diese vier Bilder
liegen also über dem Budget. `light_budget=3` ist zu probieren.

| Alter des Details im Zeitraffer | Zeitrafferstufe | volle Stufe von vorn |
| --- | ---: | ---: |
| CPU (ohne Last, geteiltes `past`) | 1,35 s | 1,63 s |
| GPU in Scheiben | 1,2 s | 2,9 s |
| Blende | 0,5 s | 0,5 s |
| **Alter, wenn B ganz zu sehen ist** | **≈ 3,1 s** | **≈ 5,0 s** |
| Kürzester Abstand zweier Stände | 1,7 s | 3,4 s |

[gerechnet.] Der Abstand ist das größere von CPU und GPU samt Blende, weil A erst nach der Blende frei
wird. Kurz vor dem nächsten Wechsel ist das Detail also rund 5 s alt. Die CPU-Zeile nimmt an, dass
Raster und Einsammeln mit der Fläche schrumpfen. Mit laufender Sim wird sie länger, Versuch d misst
es. Vorbereitung des Frames und Kopie der Felder kommen dazu, auf dem Mac ungemessen.

Bei Pause und Strichende darf Weltarbeit 12 ms je Bild nehmen. Die volle Stufe steht dann nach
rund 1,3 s [gerechnet, 40 Bilder zu 31 ms]. Neu und Laden zeigen einen Ladezustand und dürfen am
Stück rechnen.

### 3.8 Pinsel

> **Stand 2026-12-23.** Gebaut ist der Strich ohne Vorhersage: Jeder Hieb liegt mit dem nächsten
> `Fast` im Bild, und zwar als Aufschlag auf allen gepufferten Höhen, weil die Simulation der
> Anzeige voraus ist (`crates/game/src/clock.rs`). Im Zeitraffer läuft die Zeit im Strich weiter,
> die Schritte rechnen den Abfluss selbst. Vorhersage und Kachelweg sind offen.

Während des Strichs rechnet niemand einen Frame. Der Sim-Thread nimmt Hiebe an und schickt `Fast`.
Auf dem M4 Max kosten Abfluss 35 ms und Frame 31–37 ms. Alle 0,15 s beides wie in Godot
(`Main.gd:2012–2064`) hielte den Sim-Thread zu rund 45 % der Zeit beschäftigt.

- **Vorhersage.** Anheben, Absenken und Einebnen rechnet der Renderer im selben Bild auf seine Kopie
  der Höhe: `± 0,006 · Stärke · w` und `(Ziel − h) · min(1, 0,18 · Stärke) · w` mit
  `w = (1 − d²)²`, begrenzt auf Boden und Deckel (`Sim/Terrain.swift:5184–5235`, `5291`, `5312`).
  Unter Eis passiert nichts, der Renderer kennt `ice` aus dem letzten vollen Paket. Trifft das
  `Fast` mit diesen Hieben ein, ersetzt es die Vorhersage. Noch nicht bestätigte Hiebe rechnet er
  darauf neu. Dafür muss `Fast` sagen, welchen Hieb es zuletzt enthält (Lücke 5 in § 1.4).
- **Ohne Vorhersage.** Glätten, Aufrauen und Spitzhacke warten auf `Fast`. Aufrauen braucht das
  Rauschen der Sim, die beiden anderen wären möglich, sparen aber nur wenige Bilder.
- **Abfluss** im Strich alle 0,5 s statt 0,15 s [Setzung] und am Strichende. Er dient dort nur dem
  Seespiegel. Ob das Ergebnis der Sim vom Takt abhängt, muss der Vergleich in M4 zeigen. Tut es
  das, bleibt es bei 0,15 s, damit beide Fassungen dieselbe Welt ergeben.
- **Kachelweg nur für den Pinselkreis.** Alle 0,2 s rechnet die Synthese die letzte 2048²-Ebene im
  Kreis samt Rand auf dem bisherigen Detail neu, dazu Relief und Sonnenhöhe im Ausschnitt. Bei
  Radius 10 sind das etwa 500² Texel und 17 Mio. Texelschritte, ein Bild. Bei Radius 30 etwa 1.250²
  Texel und 105 Mio., fünf Bilder [gerechnet]. Der Weg kommt mit M4. Bis dahin zeigt der Strich
  `V` auf altem Detail. Schatten, Material und Bäume folgen erst mit B.

Am Strichende folgt ein volles Paket, dann die Zeitrafferstufe, dann die volle.

### 3.9 Sprung, Neu, Laden

Godot zeigt im Sprung jedes 2.000-Jahre-Stück (`Main.gd:1679`). Der Renderer bekommt nach jedem
Stück ein `Fast`, aber `V` taugt für solche Abstände nicht. Regel: Im Sprung ändert
sich `V` nicht, und jeder neu gezeigte Stand beginnt mit `V` = 0. Der Feld-Worker fordert laufend volle Pakete an und zeigt jeden
Stand, den er schafft, in der Zeitrafferstufe mit hartem Umschalten. Stücke dazwischen fallen aus.
Jahr und Fortschritt laufen mit jedem Stück weiter. Neu und Laden schalten hart um und verwerfen
das TAA-Vorbild.

### 3.10 Je Subsystem

| Subsystem | Kosten heute | Weg |
| --- | --- | --- |
| Gerinne `scene::channel` | **M4 Max 1,15 s**, davon `visible_arms` 0,67, Raster und Einsammeln 0,38 | Worker. Danach `lobes` und Einsammeln parallelisieren |
| Aue `scene::floodplain` | **M4 Max 1,01 s**, davon 0,67 dasselbe `past` noch einmal | Worker. Geteiltes `past` liegt auf `t3/sim-bridge` (`3a4a06cc`), bitgleich, auf der VM 24 % weniger |
| Synthese-Vorbereitung | M4 Max 0,13 s, ein Thread | Worker |
| Hochladen | M4 Max 55 ms am Stück | Staging, Scheiben |
| Höhen-Synthese | rund 190 ms | Scheiben, zwei Stufen. Ob „neu rechnen" oder „fortführen", entscheiden Versuch a und b |
| Relief | rund 53 ms | in B backen. Heute hebt `fresh` das Budget auf |
| Pflanzen, Kronenfeld | rund 7 und 4,7 ms | in B setzen. Der Ort hängt am Hash der Position, die meisten bleiben also stehen. Ab M3 schrumpfen und wachsen die übrigen |
| Strömungssimulation | 1,8 s Einlauf | § 3.6 |
| Wind | `wind_flow` M4 Max 11 ms CPU, `wind_shelter` GPU ungemessen | Worker, mit B |
| Sonnenhöhe, Nebelbecken, Wolkenbank | GPU, **ungemessen** | mit B, `sun_h` bei Bedarf in Streifen |
| Wolkendichte | über 8 Bilder verteilt | jeder vierte Stand |
| Wolkenform, Rauschen | einmalig 45 und 4–7 ms | nur beim Start |
| Indirektes Licht | 29 ms am Stück, 7 je Bild verteilt | wie heute, ohne „alles sofort" bei neuem Stand |
| TAA | Vorbild wird verworfen | behalten, `world_prev` mit `V`. Verwerfen nur bei Neu, Laden und Sprung |

### 3.11 Härteste Brocken

1. **Ruhiges Detail.** Die Synthese hat harte Schalter: Einzugsgebiete ab 48 Zellen
   (`synth.rs:458–529`), die Seeschwelle (`:434`), den Start mit `sim_area` (`synth.wgsl:147`). Kippt
   ein Schalter, ändert sich Detail ohne Anlass. Eine Blende alle 2 s macht daraus ein Atmen.
   Godots Verfeinerung antwortet mit dem 1,0- bis 2,6-Fachen der Sim-Änderung je Takt (p99,
   `docs/look/d-amplify/README.md`), und ihr Zeitraffer flimmert nicht stärker als der alte.
   Für die Rust-Synthese gibt es keine Zahl.
2. **Zweiter Satz quer durch die Pässe.** Relief, Pflanzen und Licht sind auf einen Stand gebaut.
   Das ist mehr Umbau als Rechenzeit.
3. **Fluss wechselt sein Bett.** Eine Überblendung zeigt für 0,5 s zwei halbe Flüsse. Godot blendet
   seine Bänder über 1,0 s (`Main.gd:95`) und lässt Arme in Sim-Jahren einwachsen.
4. **Wasser ohne Einlauf.** Kein Vorbild im Code, Stabilität ungewiss.
5. **CPU neben der Sim.** 1,35 s gelten nur ohne Last.

## 4. Funktionsparität mit Godot

> **Stand 2026-12-23.** § 4.1 bis § 4.5 sind im Spiel bis auf diese Punkte: Seed eingeben, freie
> Dateiwahl für Spielstände, Aussehen nach Alter und Tempo der Animation. Statt der Kuppel aus § 4.2
> gibt es je Werkzeug ein eigenes Zeichen im Pinselrand. Aus § 4.6 fehlen Diagnose, Warnung bei
> ungültigen Höhen, Δ-Karte, Referenz und die Wahl der Qualitätsstufe. Bedienung und Abweichungen
> stehen in `crates/game/README.md`.

Aufwand: S bis ein Tag, M mehrere Tage, L mehr als eine Woche, jeweils für einen Menschen
geschätzt **[Annahme]**. „Brücke" = § 1.4, „Stand" = gezeigter Stand auf dem Hauptthread.

### 4.1 Werkzeuge

Quelle: `Main.gd:508–516` und `Sim/BrushTool.swift`.

| Funktion | Verhalten | Aufwand | Braucht |
| --- | --- | :-: | --- |
| Anheben (1) | Modus 0, mit Shift Absenken | S | Brücke, Raycast |
| Absenken (2) | Modus 1, mit Shift Anheben | S | wie oben |
| Glätten (3) | Modus 2 | S | wie oben |
| Einebnen (4) | Modus 3, Ziel ist die Geländehöhe am Strichbeginn | S | Stand |
| Aufrauen (5) | Modus 4 | S | wie oben |
| Spitzhacke (6) | Modus 5, Einzelhiebe alle 1,5 Zellen, Stärke × 1,5, Radius höchstens `pickaxeMaxRadiusWorld`, Kuppel-Exponent 4 | M | Strichlogik |
| Radius | 3 bis 30, Schritt 1, Vorgabe 10, `[` und `]` je 2 | S | UI |
| Stärke | 0,25 bis 3,0, Schritt 0,05, Vorgabe 1. Je Bild × min(Δt, 0,05) × 60 | S | UI |
| Nachzug im Strich | Godot: alle 0,15 s Abfluss neu und Frame `stroke`, am Ende `settled`. Hier ohne Frame, § 3.8 | S | Sim-Thread |
| Strich und Zeitraffer | Godot beginnt im Strich keinen Schritt. Hier läuft der Zeitraffer weiter, nur Sprungstücke warten (Wunsch des Eigners) | S | Sim-Thread, gibt es |
| Sofort sichtbar | jedes Bild im Strich | M | Vorhersage, § 3.8 |

### 4.2 Zeiger

| Funktion | Verhalten | Aufwand | Braucht |
| --- | --- | :-: | --- |
| Raycast | auf der gezeigten Fläche, `Main.gd:2750–2783` | S | `Ground::trace` in `View/orbit.rs:123` liest heute nur die Sim-Höhe eines Exports |
| Raycast auf Detailhöhe | Godot rechnet die Relief-Verschiebung mit ein | M | grobe Rückgabe der Höhe von der GPU oder eine CPU-Näherung. Für M1 reicht die Sim-Höhe |
| Pinselkuppel | 5 Breitenkreise, 12 Meridiane, 96 Segmente, Höhe 0,5 · r · w(d), Abstand 0,08, sichtbar bei Pause oder im Strich | M | Linienpass nach Tonemapping |

### 4.3 Zeit

| Funktion | Verhalten | Aufwand | Braucht |
| --- | --- | :-: | --- |
| Tempo | 10, 30, 60 J./s, Knopf schaltet reihum | S | Sim-Thread |
| Pause, Abspielen | Leertaste, merkt sich das letzte Tempo | S | – |
| Startzustand | Pause, letztes Tempo 30, Kameraabstand 1,35 × Weltbreite, Gier 0,7, Neigung 0,85 (`Main.gd:401`, `402`, `437`, `448`, `638`) | S | – |
| Takt | alle 0,25 s, höchstens 240 Jahre je Schritt | S | Sim-Thread, gibt es |
| Sprünge | +100, +1.000, +10.000, +100.000 in Stücken zu 2.000 J. | M | Fortschritt und Abbruch. Beides fehlt in Godot. 20.000 J. dauerten auf der VM 17–19 s, +100.000 also grob 90 s |
| Bild im Sprung | Godot zeigt jedes Stück (`Main.gd:1679`) | M | § 3.9. Abweichung: Stücke können ausfallen |
| Sperren im Sprung | Godot nimmt keinen zweiten Sprung, kein Speichern und kein Laden an und sagt das (`Main.gd:1665`, `1699`, `1719`) | S | `crates/sim` addiert Sprünge und arbeitet `Save` zwischen zwei Stücken ab. Vorschlag: Speichern im Sprung erlauben, zweiten Sprung und Laden sperren |
| Tempo der Animation | Wasser und Wolken laufen im Zeitraffer × 2,5, sonst × 0,7 (`Main.gd:1918`) | S | Faktor auf die Zeit des Renderers. Mit dem Schrittdeckel aus § 3.6 zu prüfen: × 2,5 braucht 2,5-mal so viele Schritte |
| Aussehen nach Alter | `detail_strength` und `sim_year` hängen am Jahr (`Main.gd:2220–2221`) | S | Der Eigner entscheidet, ob Rust das übernimmt (offene Frage 6) |
| Flüssiger Zeitraffer | siehe § 3 | L | M2, M3 |

### 4.4 Welt

| Funktion | Verhalten | Aufwand | Braucht |
| --- | --- | :-: | --- |
| Neue Insel | Seed = (Seed · 16807 + 1) mod 2147483647, danach Abfluss und Frame | S | Brücke, Ladezustand |
| Neue Insel im Zeitraffer | Godot lässt den Zeitraffer weiterlaufen (`Main.gd:2224–2227`) | S | `crates/sim` setzt das Tempo auf 0. Das Spiel schickt nach dem ersten `Full` das alte Tempo noch einmal |
| Seed-Anzeige | aktueller Seed, nach dem Laden „geladene Welt" (`Main.gd:1659`) | S | UI |
| Nächste Insel nach dem Laden | folgt aus dem Seed der Sitzung vor dem Laden (`Main.gd:1688`) | S | Das Spiel führt den Seed selbst, nicht `rsb_seed` |
| Seed eingeben | gibt es in Godot nur über `RS_SEED` | S | Zusatz, gehört ins Neu-Menü |
| Speichern (F5) | eine Datei `welt.rsworld`. Gemessen 107,6 MB bei n = 720 | S | Sim-Thread, Nutzerordner |
| Laden (F9) | Geometrie prüfen, danach Pause, Fehlerdialog | S | Brücke |
| Godots Spielstand lesen | gleiches Format | S | Dateidialog oder fester Pfad |

### 4.5 Kamera

Quelle: `Main.gd:551–560`, `2077–2093`, `2536–2602`.

| Funktion | Verhalten | Aufwand | Braucht |
| --- | --- | :-: | --- |
| Orbit | rechte Maustaste, 0,005 rad je Pixel, Neigung 0,15 bis 1,5 | S | `Orbit` in `View/orbit.rs` ist schon in Godots Maßen |
| Zoom | Mausrad ± 8, `+`/`−` ± 12, Wischen und Kneifen am Trackpad, Abstand 20 bis 4 × Weltbreite | S | winit |
| Schwenk | WASD, Tempo 0,4 × Abstand. Das Ziel bleibt in 92 % der halben Weltbreite (`Main.gd:2090–2093`) | S | – |
| F1 Diorama | Land zu 85 % im Bild, Neigung 0,62, Gier bleibt | M | `frame_land` übertragen |
| F2 Tal, F3 Nah | Abstand 30 und 22, Neigung 0,40 und 0,52, 12 und 4 Einheiten oberhalb der Mündung, Neigung steigt bis freie Sicht | M | `area`, `receiver`; `river_view`, `_clear_pitch` |
| Fahrt | 0,6 s, die Gier dreht den kürzeren Weg (`Main.gd:1447`) | S | – |
| Schärfe auf Pinsel oder Ziel | Tilt-Shift | S | `Renderer::focus` gibt es |

### 4.6 Anzeigen, Qualität, Leerlauf

| Funktion | Verhalten | Aufwand | Braucht |
| --- | --- | :-: | --- |
| Jahr, Tempo, Status, Hinweiszeile | wie Godot | S | UI |
| Diagnose | Kennzahlen, Warnung zur Relief-Untergrenze, 1 Hz | S | `debugTerrainStats` |
| Warnung bei ungültigen Höhen | Anzahl als Warnzeile, Magenta in der Δ-Karte (`Main.gd:2128`, `Rend/TerrainDiagnostics.swift:150`) | S | wie Diagnose |
| Δ-Karte mit Legende | Skala aus größtem Auf- und Abtrag, 0,005 bis 0,25 | M | `heightDifferenceBytes`, Textur im Geländepass |
| Referenz setzen | neuer Vergleichspunkt | S | `captureDebugReference` |
| Qualitätsstufen | Godot: `performance` 0,5, `balanced` 0,67, `quality` 1,0 je Achse, nur über `RS_QUALITY` | M | `render_scale` plus Voreinstellungen der Schalter, im Spiel wählbar |
| Leerlauf | nach 3 s ohne Eingabe kein Bild mehr, sonst höchstens 60 Bilder/s | M | siehe offene Frage 3: Wasser und Wolken bewegen sich hier ständig |
| Aufwachen | auch durch Klick auf die UI, Größenwechsel und Fokus (`Main.gd:2603–2630`) | S | winit-Ereignisse, eguis `repaint`-Wunsch |
| Screenshot | `RS_SHOT` | S | `rr shot` gibt es |

Nicht übernommen werden die `RS_*`-Schalter der Bildstudien, die Compatibility-Darstellung und
`RS_EXPORT`. Der Rust-Renderer hat dafür eigene Schalter und `rr`.

## 5. App-Schale in Rust

### 5.1 Fenster und Eingabe

winit bleibt bei 0.30.13 (`Cargo.toml:12`). `View/view.rs` hat bereits Fenster, Oberfläche und
Größenwechsel. Das Spiel übernimmt `Screen` und ersetzt die freie Kamera durch `Orbit`.
winit 0.31 gibt es nur als Beta (Stand 2026-12-08), das bleibt außen vor.

Eingabe geht zuerst an die UI. Was sie nicht nimmt, geht an Werkzeug und Kamera, wie bei Godots
`_unhandled_input`.

### 5.2 UI: egui mit eigenem Zeichenpass

Geprüft am 2026-12-22 auf crates.io und im Hauptzweig von egui:

| Paket | Version | Verlangt | Bei uns |
| --- | --- | --- | --- |
| `egui` | 0.38.1 | Rust 1.95 | 1.100, passt |
| `egui-winit` | 0.38.1 | winit ^0.30.13 | 0.30.13, passt |
| `egui-wgpu` | 0.38.1 | **wgpu ^30.0** | 31.0.1, **passt nicht** |

Auch der Hauptzweig von egui steht noch auf wgpu 30. Drei Wege:

1. `egui` und `egui-winit` nehmen, den Zeichenpass selbst schreiben. egui liefert Dreiecke,
   Ausschnitte und eine Schriftatlas-Textur, der Pass ist geschätzt 300 Zeilen **[Annahme]**.
2. wgpu auf 30 zurücknehmen. Das ist ein Umbau am Renderer für ein Hilfspaket.
3. Auf `egui-wgpu` mit wgpu 31 warten. Kein Termin bekannt.

Empfehlung: Weg 1. Er hängt an keiner fremden Freigabe, und bei jedem wgpu-Update bleibt der
Renderer frei. Erscheint ein passendes `egui-wgpu`, ersetzt es den Pass.

> **Gebaut (2026-12-23):** Weg 1 ohne `egui-winit`. Das Spiel reicht egui nur Zeiger und linke
> Maustaste (`crates/game/src/ui/mod.rs`), die Tastatur behält es selbst. Der Zeichenpass
> `ui/paint.rs` hat samt Shader rund 200 Zeilen.

### 5.3 Aufbau und Aussehen

Anordnung: oben links Jahr, Tempo und Werkzeuge, oben rechts eine Leiste mit Menüs für Zeitsprung,
Welt, Kamera und Hilfe, unten Meldungen und der Fortschritt eines Sprungs. Godot hat rechts dauerhaft
offene Panels, hier klappen sie auf, damit die Landschaft frei bleibt. Werkzeuge stehen als Tabelle in
`crates/game`, neues Werkzeug gleich neue Zeile.

- Schrift: Inter in zwei Schnitten, auf lateinische Zeichen gekürzt und eingebettet (OFL, `NOTICE`).
- Icons: `game/scripts/UiIcon.gd` zeichnet sie als Linien. Das lässt sich mit eguis Painter
  nachzeichnen, Bilddateien braucht es nicht.
- Glasoptik mit Weichzeichner: bisher einfarbig halbtransparent, der Weichzeichner kommt in M6 (S).
- Die UI wird nach Tonemapping und TAA in voller Auflösung gezeichnet, sonst schmiert Text.

## 6. Auslieferung

Paketbau, Workflow und die Liste der Pfade gibt es im Integrationszweig schon:
`experiments/river-renderer/docs/RELEASE.md`, `experiments/river-renderer/scripts/package-macos.sh`
und `.github/workflows/release.yml`. Sie packen heute `rr`. Dieser Abschnitt nennt nur, was für das
Spiel dazukommt.

### 6.1 Was noch am Checkout hängt

RELEASE.md § „Verschiebbare Ressourcen" führt jede Stelle. Für das Spiel zählen:

| Was | Heute im Bundle | Nötig |
| --- | --- | --- |
| Shader, Material-Scans | gehen, der Starter setzt `RR_SHADERS` und `RR_MATERIALS` | Helfer, der auch ohne Starter im Bundle sucht |
| Cache für Pflanzen und Steine (`R/passes/vegetation/library.rs:175`) | wird nie gespeichert, jeder Start rechnet ihn neu. Auf dem M4 Max 9,4 statt 6,6 s (Anhang A) | Variable `RR_CACHE`, sonst `~/Library/Caches/io.github.fruitseller.riversim/` |
| Netzteil-Sperre (`View/lock.rs:108`) | blockiert `rr` am Akku | das Spiel nimmt die Sperre nicht |
| Spielstände | gibt es nicht | `~/Library/Application Support/io.github.fruitseller.riversim/` |

Shader bleiben Dateien, damit das Neuladen mit `R` beim Entwickeln weiter geht.

### 6.2 Mac-Bundle

`package-macos.sh` baut `RiverSim.app` mit Starter, `rr`, `Frameworks/lib*.dylib` und
`Resources/`, signiert ad hoc und schreibt ZIP samt SHA-256. Für das Spiel ändert sich:

- Gebaut und verpackt wird `crates/game` mit Feature `bridge` statt `viewer`. Es wird
  `CFBundleExecutable`, der Starter entfällt.
- `libRiverSimBridge.dylib` kommt nach `Frameworks/`. Das Skript biegt die Pfade auf `@rpath` um und
  bricht ab, wenn eine Bibliothek außerhalb von System und Bundle hängt. Die Swift-Runtime ist Teil
  von macOS.
- Zuerst nur arm64, ab macOS 13 (`SimCore/Package.swift:6`). Ob der Renderer dort läuft, muss ein
  Gerät zeigen.
- `NOTICE` und `LICENSE` sind dabei. Die Liste der Lizenzen fremder Crates fehlt noch.

### 6.3 Release

`release.yml` startet, wenn jemand ein GitHub-Release veröffentlicht, oder von Hand mit einem Tag.
Es läuft auf `macos-26`, baut die Brücke, sobald `simbridge/Package.swift` im Stand liegt, setzt
`SIMBRIDGE_LIB_DIR`, paketiert, prüft den Start und hängt ZIP und Prüfsumme an. Auf einem echten
Läufer ist der Workflow noch nicht durchgelaufen.

Ein bezahltes Apple-Entwicklerkonto gibt es nicht und ist nicht geplant. Die App bleibt ad hoc
signiert und nicht notarisiert. Nutzer geben sie einmal in den Systemeinstellungen frei oder
rufen `xattr -dr com.apple.quarantine`. RELEASE.md beschreibt beides.

Für das Spiel braucht der Start-Test einen eigenen Modus: Welt mit kleinem Gitter erzeugen, einen
Schritt rechnen, Fingerabdruck drucken, beenden. Das prüft Brücke und Bundle ohne GPU.

### 6.4 Linux und Windows, nur Ausblick

Linux: Swift-Runtime mitliefern oder `-static-stdlib`, Vulkan statt Metal, bisher ungeprüft.
Windows: `SimCore` ist dort nie gebaut worden, DirectX 12 ebenso. Beide Ziele beginnen erst nach
einem stabilen Mac-Release.

## 7. Meilensteine

Messungen auf dem M4 Max, maximiertes Fenster, Seed 1337, Ansicht `nah`. Jede Bildzeit nennt
Fenstergröße, `render_scale` und Stufe. **Jede Abnahme enthält einen Lauf in Echtzeit mit dem
längsten Bild** (`rr bench --wall 1`), nicht nur Mediane bei fester Zeit.

| | Inhalt | Abnahme | Hängt an |
| --- | --- | --- | --- |
| **M0** Messen und Versuche | Erster Teil **erledigt 2026-12-22** (Anhang A): Gerinne bleibt auf der CPU. Offen: Folge aufzeichnen, Versuche a bis e | jede Entscheidungsregel unten ist mit Zahlen beantwortet und hier eingetragen | Folge braucht `t3/sim-bridge` |
| **M1** Spielbarer Schnitt | `crates/game` auf der Brücke. Zeitraffer 60 J./s, analytisches Wasser, je Weltstand ein neuer `Renderer`, Anheben | siehe unten | Folge |
| **M2** Tausch ohne Stocken | zwei kleine und ein voller Satz für ALLE Weltfelder, alles in Scheiben, Feld-Worker, `V`, hartes Umschalten, TAA bleibt | 60 J./s über 60 s Wanduhr: Median ≤ 25 ms, p95 ≤ 33,3 ms, kein Bild > 100 ms. Alter des Details beim Umschalten ≤ 3,5 s, nie > 6 s | M1, Versuche a bis e |
| **M3** Blenden | Überblenden der Sätze, Warmstart des Wassers, Übergänge wandernder Flüsse, Pflanzen wachsen und schrumpfen | Bildzeiten wie M2, kein Bild > 50 ms. Alter beim Ende der Blende ≤ 4 s, nie > 6 s. Kein sichtbarer Sprung und kein Atmen im Video nach Urteil des Eigners | M2 |
| **M4** Alle Werkzeuge | sechs Werkzeuge, Kuppel, Radius, Stärke, Vorhersage, Kachelweg im Pinselkreis | gleiche Folge aus Hieben und Abfluss-Nachzügen über Brücke und direkt über `WorldSession` ergibt denselben Fingerabdruck. Anheben im nächsten Bild sichtbar, längstes Bild im Strich ≤ 50 ms | M1, Kachelweg M2 |
| **M5** Welt und Zeit | Neu, Speichern, Laden, Autosave, Sprünge mit Abbruch, Kamera F1–F3, Beenden ohne Warten | Speichern → Laden → 10 Schritte bitgleich. Hauptthread wartet nie > 5 ms auf die Sim. Beenden während `generate` schließt in unter 1 s. Autosave überlebt einen erzwungenen Absturz | M1 |
| **M6** Bedienung vollständig | egui-Panels, Diagnose (Lücke 2 in § 1.4), Δ-Karte, Qualitätsstufen, Leerlauf | jede Zeile aus § 4 abgehakt oder vom Eigner gestrichen | M1, M4, M5 |
| **M7** Release | Spiel statt `rr` im Bundle, Cache-Pfad, Start-Test mit Brücke | heruntergeladene App startet auf einem zweiten Mac ohne Checkout, Swift und Rust, 30 min Zeitraffer ohne Fehler und ohne wachsenden Speicher | M1. Freigabe nach M6 |

Die Grenzen 100 und 50 ms sind Setzungen. In M2 muss dafür jede Stufe aus § 3.10 in Scheiben laufen.
`sun_h`, Nebelbecken und Wolkenbank sind noch ungemessen, sie könnten eigene Scheiben brauchen.

### Vor M1: eine aufgezeichnete Folge

Ein kleiner eigener Schritt, den Versuche und Tests gleichermaßen brauchen (§ 8.2).

- Ein Programm in `crates/sim` fährt die Brücke: Seed 1337 bis Jahr 20.000, dann 80 Takte zu
  15 Jahren. Es schreibt je Takt `heights` und Seespiegel, je vierten Takt einen vollen Stand im
  Exportformat, das `Scene::load` schon liest. Das sind 20 Stände im Abstand von 60 Jahren und rund
  1,1 GB auf der Platte. Eine zweite Folge enthält einen Strich, eine dritte einen Sprung.
- `rr` bekommt einen Abspieler, der die Folge mit Wanduhr wie `WorldSource` liefert. Er kommt ohne
  Swift aus, die Folge kann also auf Linux entstehen und auf dem Mac laufen.
- Abnahme: Der 20. Stand der Folge und ein direkter Export derselben Welt auf derselben Maschine
  haben gleiche Felder, `flowWeight` eingeschlossen, wenn beide es auf einer Kopie nachrechnen. Der
  Abspieler zeigt die Folge mit neuem `Renderer` je Stand.

### Die Versuche in M0

Alle laufen als Wegwerf-Patch auf dem Renderer, vor jedem Umbau der Pässe. Schwellen sind
Setzungen und stehen vor der Messung fest.

**a) Ruhiges Detail.**

- *Aufbau:* Fünf Stände der Folge im Abstand von 60 bis 240 Jahren durch die heutige Synthese, in
  2048² und 4096². Dazu ein Video, das alle 2 s mit 0,5 s Blende von Stand zu Stand geht,
  Kameras `nah` und `tal`, einmal mit Synthese und einmal nur mit hochskalierter Sim-Höhe. Und je
  ein Standbild `nah` in beiden Stufen.
- *Messgröße:* p50, p95 und p99 von |Δ Detail| und |Δ Sim| je Landtexel, Detail = Höhe minus
  hochskalierte Sim-Höhe. Dazu der Anteil „grundloser" Texel mit |Δ Detail| > 0,04 bei |Δ Sim| <
  0,005. Im Video die Feinstruktur-Zahlen aus `scripts/look/flimmern.py`.
- *Entscheidung:* „Neu rechnen und blenden" gilt, wenn das p99-Verhältnis bei 60 Jahren ≤ 2,6 ist
  (Godots schlechtester Takt), grundlose Texel ≤ 1 % sind, die Feinstruktur ≤ 10 % unruhiger ist als
  ohne Synthese und der Eigner im Video kein Atmen sieht. Sonst zählt Versuch b. Die 2048²-Stufe
  gilt, wenn der Eigner das Standbild im Zeitraffer annimmt.

**b) Fortgeführte Abweichung.**

- *Aufbau:* Statt B von vorn zu rechnen, startet es mit `h = Basis_neu + (1 − ε) · (h_A −
  Basis_A)`, ε = 0,05, und rechnet nur einen Block der letzten Ebene. So geht die Synthese heute
  schon von Ebene zu Ebene (`cs_refine`, `synth.wgsl:152–177`). Das Abflussfeld wird mitgeführt.
  Verglichen werden 20 Stände in Folge gegen „neu rechnen".
- *Messgröße:* wie a, dazu die Drift nach 20 Ständen: p99 von |h fortgeführt − h frisch|. Im Bild:
  Bleiben Rinnen stehen, wo der Fluss schon weg ist?
- *Kosten* [gerechnet]: bei 2048² 73 Mio. Texelschritte, 16 % der Stufe oder 4 statt 21 Bilder. Bei
  4096² 288 Mio., also 25 %.
- *Entscheidung:* „Fortführen" gewinnt, wenn der Anteil grundloser Texel höchstens halb so groß ist
  wie in a und die Drift p99 ≤ 0,1 bleibt. Ist zusätzlich die Änderung je Stand p99 ≤ 0,01, dürfen
  Höhe, Relief und `sun_h` ohne Blende wechseln. Dann schrumpft der zweite Satz auf Höhe und
  Gerinnefelder. Nach Pause wird immer frisch gerechnet. Fallen a und b durch, wird § 3 neu
  entworfen.

**c) `V` mit Schatten.**

- *Aufbau:* `V` nach der Tabelle in § 3.3 in Gelände, Bäumen, Wasser und `world_prev`, Sprung über
  1, 4 und 8 Takte der Folge. Vergleich mit dem frisch gerechneten Stand am selben Jahr. Dazu ein
  Bild mit zwei gebundenen Sätzen und `t = 0,5`, nur für die Zeit.
- *Messgröße:* Anteil der Landpixel, deren direkte Sonne sich gegenüber A um mehr als die Hälfte
  ändert. Stufen am Ufer in Einheiten. Zeit je Bild mit `V` und mit zwei Sätzen. Geisterbilder in
  einer Kamerafahrt.
- *Entscheidung:* `V` gilt, wenn höchstens 0,5 % der Landpixel ihre Sonne wechseln, keine Uferstufe
  über 0,03 liegt und `V` ≤ 0,5 ms kostet. Scheitert nur das Ufer, bleibt `V` dort in einem Saum auf
  0. Scheitert der Schatten, entfällt `V` im Zeitraffer. Dann springt auch die Grobform alle 2 s,
  und § 3 wird neu entworfen. Kosten zwei Sätze mehr als 4 ms, blendet M3 nur Höhe und Farbe.

**d) CPU neben laufender Sim.**

- *Aufbau:* Brücke auf dem M4 Max bei 60 J./s, daneben Gerinne, Aue (geteiltes `past`),
  Synthese-Vorbereitung und Wind im Feld-Worker, in beiden Stufen und mit 4, 8 und 16 Threads. Dabei
  rendert `rr bench --wall 1`.
- *Messgröße:* Zeit je Weltstand (Median, p95), Dauer eines Sim-Schritts mit und ohne Worker,
  längstes Bild. Dazu `prepare_frame` und Kopie der Felder.
- *Entscheidung:* Bis 2 s je Stand in der Zeitrafferstufe bleibt der Plan. Darüber kommen `lobes`
  und Einsammeln vor M2 dran. Die Thread-Obergrenze ist die größte, bei der der Sim-Schritt p95
  unter dem Takt von 250 ms bleibt und das längste Bild nicht wächst.

**e) Belegter GPU-Speicher.**

- *Aufbau:* `rr view` in `nah`, volle Stufe, dann mit `height_res`, `sun_res` und `relief_res` der
  Zeitrafferstufe. Danach zwei `Renderer` zugleich wie in M1.
- *Messgröße:* belegter Speicher des Metal-Geräts (`currentAllocatedSize`) und `footprint` des
  Prozesses, verglichen mit der Tabelle in § 3.5.
- *Entscheidung:* Ein voller Satz und zwei kleine gelten, wenn alles zusammen unter 60 % des
  Speichers des kleinsten Zielgeräts bleibt. Sonst entfällt dort der volle Satz, während der
  Zeitraffer läuft. Belegen zwei `Renderer` mehr als 60 % der 64 GB des Referenz-Macs, baut M1 den
  alten vor dem neuen ab.

### M1 im Einzelnen

Kleinster Schnitt, der die ganze Kette beweist. Brücke, Sim-Thread und `Scene::from_parts` stehen
auf `t3/sim-bridge` bereit, müssen aber erst auf macOS laufen.

1. `crates/game` mit Fenster, `Orbit` und Tasten statt UI: Leertaste, linke Maustaste, Jahr im
   Fenstertitel.
2. Je Weltstand entsteht ein neuer `Renderer` aus der `Scene` des vollen Pakets, mit
   `water_sim=0`. Der alte fällt danach weg. Den nächsten Stand fordert das Spiel erst danach an.
3. Die Höhe aus `Fast` bedient nur Raycast und Jahresanzeige. `V` kommt erst mit M2.

Das ist absichtlich grob. Ein neuer `Renderer` übersetzt alle Pipelines neu, einen
Pipeline-Cache gibt es nicht, und rechnet Gerinne, Aue und alle Weltfelder in einem Rutsch. Das
Bild steht dabei mehrere Sekunden (ein kalter Start dauert 6,6 s bis zum ersten Bild, Anhang A).
Kurz liegen zwei Renderer im Speicher, zusammen über 6 GiB [gerechnet]. Wer das abmildern will,
ist schon in M2.

> **Stand 2026-12-24.** Shader, Layouts und Pipelines gehören dem GPU-Gerät, nicht dem `Renderer`
> (`R/programs.rs`). Übersetzt wird beim ersten `Renderer`. Die erste Übernahme ergänzt, was nur mit
> Vorgänger läuft (`match.wgsl`, `rest.wgsl`, `past_water.wgsl`), spätere nur noch, was die letzten
> Stände nicht brauchten (die erste Gischt etwa).
>
> Gemessen (M4 Max, 1728×1052, vorher und nachher im Wechsel, je 20 Übernahmen neben dem laufenden
> Bild): Der Bau des Nachfolgers dauert im Median 706 statt 1349 ms. Je Übernahme bleiben etwa zwei
> Bilder über 25 ms, wie vorher. Einzelwerte und Bildvergleich stehen in PR #401.

Abnahme M1:

- Start ohne Export-Ordner auf der Platte zeigt die Insel zu Seed 1337. Der Fingerabdruck der Welt
  ist gleich dem über `WorldSession` direkt erzeugten.
- Die Kamera dreht während der Erzeugung weiter und ebenso zwischen zwei Übernahmen. Nur die
  Übernahme hält das Bild an. Längstes Bild und GPU-Zeit je Übernahme stehen im Protokoll, ein
  Grenzwert gilt erst ab M2.
- Zwei Screenshots im Abstand von 1.000 Sim-Jahren zeigen verschiedenes Gelände.
- Ein Strich Anheben ist nach der nächsten Übernahme zu sehen und bleibt nach 100 Jahren messbar.
- 50 Übernahmen hintereinander ohne wachsenden Speicher.

### Was parallel laufen kann

- Sofort: `simbridge` auf dem Mac bauen und testen, die Lücken 1, 3, 4 und 5 aus § 1.4, dazu Versuch e.
- Mit der Folge: Versuche a, b und c. Versuch d braucht die Brücke auf dem Mac.
- M1 hängt an keinem Versuch. M2 beginnt erst, wenn a bis e beantwortet sind.
- Nach M1: M2 (Renderer), M4 ohne Kachelweg und M5 (Spiel), der Pfad-Teil von M7. M2 und M3
  fassen dieselben Dateien an und bleiben in einer Hand.
- egui-Pass und Panels von M6 lassen sich gegen einen festen Export bauen, ohne Brücke.

### Risiken

| Risiko | Folge | Gegenmittel |
| --- | --- | --- |
| Detail kippt von Stand zu Stand | das Land atmet im Takt der Blende | Versuch a, sonst Fortführen (b), sonst § 3 neu |
| Schatten unter `V` falsch | schwarze Hänge, Uferstufen, Geisterbilder | Abfrage im Bezugsraum, Versuch c vor dem Umbau |
| Blende liest zwei Sätze je Pixel | Bild kostet in 0,5 von 1,7 s mehr | Versuch c misst es. Notfalls nur Höhe und Farbe blenden |
| Speicher: heute schon > 3 GiB, mit Zusatzsätzen > 4 GiB [gerechnet] | kleine Macs lagern aus | Versuch e, kleine Sätze, Grenze je Gerät |
| Bildgröße 6016 × 3260, gemessen wurde bei 3456 × 2104 | 2,7-mal so viele Pixel, kein Spielraum für Weltarbeit | `render_scale` je Stufe, jede Messung nennt die Größe |
| Eine Stufe holt Zeit nach | ein langes Bild zieht das nächste nach sich, 1,9 s je Bild sind so entstanden | Regel aus § 3.6, Echtzeitlauf in jeder Abnahme |
| `sun_h`, Nebelbecken, Wolkenbank in einem Bild | M2 reißt die 100 ms | messen, sobald die Folge läuft. Sonst Streifen |
| CPU-Zeit unter Last > 2 s | Detail hinkt weiter nach | Versuch d, `lobes` und Einsammeln parallelisieren |
| `V` sieht an wandernden Flüssen falsch aus | Wasser am Hang für bis zu 5 s | Versuch c mit 8 Takten, Flussübergänge in M3 |
| Warmstart des Wassers instabil | Schwappen bei jedem Stand | analytisches Wasser im Zeitraffer behalten |
| Brücke lief nie auf macOS | M1 beginnt später | zuerst dran, Speichertest auch dort |
| Swift-Trap beendet das Spiel | Fortschritt verloren | Autosave in M5, Dauerlauf in M7 |
| Zwei Oberflächen pflegen | Godot und Rust laufen auseinander | Eigner legt fest, ab wann Godot nur noch Referenz ist |

## 8. Tests und CI

### 8.1 Ohne GPU prüfbar

| Prüfung | Ort |
| --- | --- |
| Brücke gleich direkte `WorldSession`: 6 Schritte, Strich dazwischen, alle Felder bitgleich. Vorbild `WorldSessionTests.swift:222` | `simbridge`, XCTest |
| Dasselbe von Rust über die geladene Bibliothek und den Sim-Thread, Vergleich des Fingerabdrucks | `crates/sim` |
| Feldvertrag: Name, dtype, Länge jedes Felds in C-Header, Swift und Rust gleich | beide Seiten |
| Felder der Brücke gegen `simexport` derselben Welt | `simbridge`, XCTest |
| Fehlerwege: kaputte Datei, falsche Größe, unendliche Pinselwerte | `simbridge` |
| Speicher: 1.000 Schritte samt Paketen, der Prozess wächst nicht. **Auch auf dem Mac**, denn nur dort gibt es Autorelease-Pools | `crates/sim` |
| Sim-Thread: Reihenfolge der Befehle, Abbruch eines Sprungs, Beenden während Schritt und `generate` | `crates/sim` mit Attrappe |
| Geteiltes `past` gleich doppelt gerechnetes (gibt es auf `t3/sim-bridge`), 1 Thread gleich 16 Threads | `crates/scene` |
| Vorhersage des Pinsels gleich `Fast` der Sim für Anheben, Absenken und Einebnen, bis auf f32-Rundung | `crates/game` mit Brücke |
| Strichlogik, Tempo, Sperren, Kamera-Presets gegen Zahlen aus Godot | `crates/game` |
| Alle Shader durch naga | gibt es, `tests/shaders.rs` |

### 8.2 Mit GPU

`R/../tests/gpu.rs` läuft mit `RR_GPU_TESTS=1`. Dazu kommen:

- Stand A → B in Scheiben ergibt dieselben Felder wie ein frisch gebauter Renderer mit B. Vorbild
  `sliced_synthesis_equals_the_whole` (`tests/gpu.rs:721`). Gewinnt „Fortführen" in Versuch b, gilt
  das nur nach einer Pause, denn dann hängt das Ergebnis am Weg.
- Volle Stufe als Fortsetzung der Zeitrafferstufe gleich voller Stufe von vorn. Der Test zeigt
  auch, ob die gröberen Gerinnefelder ins Ergebnis eingehen.
- `V = 0` ändert kein Pixel. Ein überall gleiches `V` auf Land verschiebt nur, die direkte Sonne
  bleibt.
- Ein Zeitsprung von 0,9 s und einer von 10 s kosten gleich viele Wasserschritte.
- Wasserbilanz nach Warmstart, Vorbild `simulated_water_is_balanced_and_flows_downstream` (`:1225`).
- Der Abspieler der Folge als `rr bench`-Betrieb mit `--wall 1`. Er meldet Median, p95, längstes
  Bild, Alter des Details und belegten Speicher.

### 8.3 Was `ci.yml` zusätzlich braucht

Heute gibt es dort zwei Jobs, `test` und `godot-contract`, beide auf `ubuntu-22.04`. Weder Rust
noch `simexport` laufen dort. Dazu:

1. **`renderer`** auf `ubuntu-22.04`: Rust fest auf 1.100, `cargo fmt --check`, `cargo clippy`,
   `cargo test --release` ohne GPU, Cache nach `Cargo.lock`. Ohne Swift, ab sofort möglich.
2. **`bridge`** auf `ubuntu-22.04`: Swift über die vorhandene Composite-Action
   `.github/actions/swift-toolchain`, `swift test` für `simbridge` und `simexport`, dann
   `cargo test -p sim --features bridge` gegen die gebaute Bibliothek. Prüft die ABI auf Linux.
3. **`mac-app`** auf `macos-26`: `package-macos.sh` ohne Release, dazu der Speichertest der Brücke.
   Bei Pull Requests nur, wenn sich Brücke, App oder Skript ändern, sonst täglich.

GPU-Tests laufen vorerst lokal auf dem Referenz-Mac. Ob llvmpipe in CI für diesen Renderer taugt,
ist offen: Er verlangt filterbare R32F-Texturen und 4096²-Compute. Ein Versuch mit der
Synth-Szene gehört in M6, er darf nicht Pflicht sein, bevor die Laufzeit bekannt ist.

Laufzeiten der drei Jobs sind unbekannt. Sie kommen nach dem ersten Lauf in `docs/ci-measurements.md`.

### 8.4 Was von Godot bleibt

- Godot bleibt bis zum Ende von M6 die spielbare Fassung. `godot-contract` bleibt Pflicht, solange
  sie ausgeliefert oder als Referenz genutzt wird.
- `SceneExport.gd` und `simexport` bleiben: feste Exporte sind die Grundlage für Bildvergleiche
  und GPU-Tests.
- `SimRender` bleibt vollständig, auch die Bänder.
- Als Referenz für die Bedienung dienen Zahlen aus `Main.gd`, nicht Bilder.

## 9. Offene Fragen an den Eigner

1. **Zielgeräte.** Nur M-Max-Klasse, oder auch ein MacBook Air mit 8 bis 16 GB? Davon hängen
   Speicherplan und Qualitätsstufen ab. 8 GB hieße: nur die kleine Stufe, hartes Umschalten.
2. **Verzögerung im Detail.** Ist es in Ordnung, wenn Feinheiten im Zeitraffer 3 bis 5 s
   nachlaufen und halb so fein sind, solange die Grobform sofort folgt? Und darf das Wasser im
   Zeitraffer vereinfacht fließen?
3. **Leerlauf.** Godot friert das Bild nach 3 s ein. Hier bewegen sich Wasser, Wind und Wolken.
   Weiterlaufen mit weniger Bildern, oder einfrieren?
4. **Rolle von Godot.** Ab welchem Meilenstein gilt die Rust-Fassung als das Spiel, und wird die
   Godot-Fassung danach entfernt oder als Referenz gepflegt?
5. **Ort und Name.** Bleibt das Spiel unter `experiments/`? Das Paket heißt heute `RiverSim.app`
   mit der Kennung `io.github.fruitseller.riversim`. Bleibt es dabei, stehen daran auch die Pfade
   für Cache und Spielstände fest.
6. **Aussehen nach Alter.** Godot ändert die Detailstärke des Geländes mit dem Sim-Jahr. Soll die
   Rust-Fassung das übernehmen?

## Anhang A: Messungen für diesen Plan

Linux-VM, x86-64, 4 Kerne, 7 GB RAM, Swift 6.3.3 und Rust in Docker (`rust:1-slim-bookworm`),
Release, 2026-12-22. Produktions-Config, n = 720, Seed 1337, Einlauf 3.000 Jahre. Die
Messprogramme sind nicht eingecheckt. Andere Prozesse liefen mit, die Zeiten streuen.

**Schmutzige Kacheln** (16 × 16 Zellen, 2.025 gesamt). Schmutzig: mindestens eine Zelle über der
Schwelle, Δy in Welteinheiten, Meer mitgezählt. Abfluss: Landzellen mit mehr als 48 Zellen
Einzugsgebiet und |log₂-Änderung| > 0,25.

| Stand | Schritt | Δy > 0,002 | > 0,005 | > 0,010 | > 0,020 | > 0,050 | Abfluss |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| nach Einlauf | 1 × 2,5 J. | 42 % | 36 % | 31 % | 21 % | 9 % | 43 % |
| nach Einlauf | 4 × 2,5 J. | 50 % | 45 % | 41 % | 35 % | 23 % | 44 % |
| nach Einlauf | 1 × 15 J. | 49 % | 40 % | 32 % | 22 % | 9 % | 18 % |
| nach Einlauf | 4 × 15 J. | 63 % | 54 % | 46 % | 38 % | 24 % | 30 % |
| 20.000 J. | 1 × 2,5 J. | 44 % | 37 % | 30 % | 18 % | 6 % | 41 % |
| 20.000 J. | 4 × 2,5 J. | 52 % | 47 % | 42 % | 35 % | 19 % | 42 % |
| 20.000 J. | 1 × 15 J. | 49 % | 39 % | 30 % | 20 % | 9 % | 20 % |
| 20.000 J. | 4 × 15 J. | 64 % | 54 % | 46 % | 37 % | 23 % | 31 % |

**Sim**: Erzeugung samt Einlauf 18,4 und 25,2 s (zwei Läufe). 20 Schritte zu 1.000 J. 16,6 und
18,8 s. Ein Zeitrafferschritt 99–127 ms (nach Einlauf) und 149–280 ms (20.000 J., Rechner stärker
belegt). Frame mit Overlays 163–495 ms.

**Spielstand**: 107,6 MB.

**`scene`** auf dem Stand 20.000 J., Vorgabe-Parameter, je 4 Läufe ohne Zeitmarken:

| | Läufe (ms) |
| --- | --- |
| `channel::fields` | 6651, 5757, 6052, 5768 |
| `floodplain::fields` | 3446, 3571, 3504, 3894 |

Zerlegung in einem Lauf mit Zeitmarken: `lobes::lobes` in `floodplain/mod.rs` (`past`) rund
1,6 s, und zwar einmal in jedem der beiden Aufrufe. Die Kachelrasterung in `channel/raster.rs`
rund 2,0 s auf 4 Threads, danach rund 1 s seriell.

**Brücke** (`crates/sim/README.md` auf `t3/sim-bridge`, VM, ein Weltstand, n = 720):

| | ms |
| --- | ---: |
| Sim-Schritt 200 J. | 243 |
| `Fast` | 0,8 |
| `prepare_frame` | 214 |
| alle Felder kopieren samt `Scene::from_parts` | 103, davon `flowWeight` 94 |
| `channel::fields` / `floodplain::fields` | 4663 / 2663 |
| beide mit geteiltem `past` | 5571 statt 7326 |
| Synthese-Vorbereitung / Wind | 416 / 27 |

Auf macOS ist die Brücke nie gelaufen.

**Auf der VM nicht gemessen**: alles auf der GPU.

### M0 auf dem M4 Max

2026-12-22, Commit `402d6786`, Release, 16 Threads, Netzteil, kein anderer schwerer Job. Export
`1337-nah` (Seed 1337, Jahr 20.000, n = 720), Vorgabe-Parameter. Je 5 Läufe hintereinander in einem
Prozess, Median. Die Zeitmarken waren ein Patch nur für die Messung und sind nicht eingecheckt.

| Je Weltstand | Median (ms) | Läufe (ms) |
| --- | ---: | --- |
| `channel::fields` | 1155 | 1168, 1154, 1157, 1135, 1145 |
| `floodplain::fields` | 1006 | 1011, 1004, 1006, 1000, 1010 |
| Synthese-Vorbereitung (CPU-Teil von `Synth::new`) | 130 | 130, 130, 130, 129, 129 |
| `wind_flow` | 11 | 11, 11, 11, 11, 11 |
| Hochladen Gerinne | 34 | 35, 33, 37, 34, 33 |
| Hochladen Aue | 7 | 8, 7, 6, 7, 6 |
| Hochladen der 17 Rohfelder des Exports | 14 | 26, 14, 15, 14, 14 |

Hochladen heißt: Texturen anlegen, füllen und warten, bis die GPU fertig ist.

| Anteil | Median (ms) | |
| --- | ---: | --- |
| `channel`: Netz und Stationen | 50 | ein Thread |
| `channel`: Altarme (`visible_arms`, darin `past`) | 673 | teils parallel |
| `channel`: Raster, Kacheln | 144 | parallel |
| `channel`: Raster, Einsammeln, Küste, Mips | 235 | ein Thread |
| `floodplain`: `past` | 667 | teils parallel, dieselbe Rechnung noch einmal |
| in jedem `past`: `lobes::lobes` | 488 | nutzt schon `par_map`, der Rest läuft auf einem Thread |

Zusammen sind das 2,30 s CPU und rund 55 ms Hochladen je Weltstand. In frischen Prozessen (5 Starts)
lagen `channel` bei 1224 und `floodplain` bei 1043 ms.

**Folgerung.** Das Ziel unter 2 s ist heute knapp verfehlt. Fällt das zweite `past` weg, bleiben
rechnerisch 1,63 s, das Gerinne bleibt also auf der CPU. Danach lohnen `lobes` (488 ms)
und das Einsammeln (235 ms) mehr als die Kacheln der Rasterung. Gemessen ist das ohne
Last: Neben Sim-Thread und laufendem Bild wird es länger.

**Start** (`rr shot`, 1728 × 1052, bis zum fertigen Bild, 5 Läufe, Median):

| | mit Cache | ohne Cache |
| --- | ---: | ---: |
| ganzer Prozess | 6,6 s | 9,4 s |
| Baum-Bibliothek `flora` | 16 ms | 296 ms |
| Fels-Bibliothek `lithos` | 4 ms | 2538 ms |

Shader- und Pipeline-Caches von macOS waren in beiden Fällen warm.
