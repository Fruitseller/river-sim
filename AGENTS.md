# AGENTS.md

Leitfaden für Coding-Agents (und Menschen) in diesem Repository, werkzeug-unabhängig.
`CLAUDE.md` ist ein Symlink auf diese Datei.

River Sim ist ein Spiel in Rust (`experiments/river-renderer`, Binärdatei `riversim`) über einem
Simulationskern in Swift (`SimCore`).

Projektsprache ist **Deutsch**: Code-Kommentare, Doc-Kommentare und alle Dokumente. Ausnahme:
**Git-Commit-Nachrichten sind englisch.**

Messprotokolle unter `docs/` von vor dem 25.12.2026 nennen Godot-Pfade und -Schalter, die Werkzeuge
in `scripts/look` und Typen und Wächter aus `SimRender`, die nur Godot dienten. Diese Dateien stehen
noch in `e6439904` (`git show e6439904:<pfad>`), ebenso die Protokolle des visuellen Bewerters:
„Look-Iteration N" und „Hill-Climber Nr. N" in Kommentaren sind Zeile Nr. N in
`docs/look-hillclimb-log.md` vor § #341, „Review Neon" ist dort § Zweitmeinung zum Gesamt-Diff.
„Gremium 3" und „Gremium 4" stehen in `docs/look/river-fixes-2/README.md`. Am 25.12.2026 gekürzte
oder gelöschte Fassungen unter `docs/` zeigt `git show 9b200936:docs/<datei>`.

## Befehle

**Swift einrichten.** macOS: Swift 6 aus Xcode, sonst nichts. Linux mit Swiftly, vor jedem direkten
`swift`-Aufruf aus der Repo-Wurzel (`cargo` findet Swiftly und den Shim selbst):

```sh
source ~/.local/share/swiftly/env.sh
export LD_LIBRARY_PATH="$PWD/.tools/swift-libs:${LD_LIBRARY_PATH:-}"
# Einmal je Checkout: Debian hat nur libncursesw, die Toolchain sucht libncurses.
mkdir -p .tools/swift-libs
ln -s /usr/lib/x86_64-linux-gnu/libncursesw.so.6 .tools/swift-libs/libncurses.so.6
```

`RS_SWIFT_BIN=<ordner mit swift>` zeigt `cargo` eine Toolchain an anderer Stelle. Windows:
`experiments/river-renderer/crates/simbridge/README.md` § Windows.

### Spiel und Renderer

Aus `experiments/river-renderer`:

```sh
cargo build --release -p game --features bridge     # baut die Swift-Bibliothek mit
target/release/riversim                             # Seed 1337; auch --seed 42 oder welt.rsworld
target/release/riversim --check                     # Echtzeit-Prüfung im Fenster, Pflicht vor jeder Abgabe
cargo test --release                                # ohne Swift, ohne GPU, auch alle Shader (naga)
cargo test --release -p simbridge -p sim -p scene -p game -p renderer -p bake -p flora -p lithos -p viewer --features game/bridge   # mit der echten Sim
RR_GPU_TESTS=1 cargo test --release                 # dazu die GPU-Tests
RR_GPU_TESTS=1 cargo test --release -p game --features bridge                                  # Spieltests mit GPU und echter Sim
cargo clippy --release --all-targets                # muss ohne Warnung bleiben
```

- **Ohne `--features bridge` spielt `riversim` eine Attrappe** ohne Abfluss und Erosion. `simbridge`
  steht nicht in `default-members`, damit `cargo` ohne `-p` kein Swift braucht.
- Unter Linux liest nur ein Bau mit `--features bridge,gamepad` echte Controller, er braucht `libudev-dev`. Wer
  `crates/game/src/pad/source.rs` ändert, fährt dort auch clippy damit.
- Immer `--release`, auch für Tests und clippy: `target/debug` wäre ein zweiter Build von mehreren GiB.
- Shader liest das Programm zur Laufzeit aus `shaders/`, eine Shader-Änderung braucht keinen Neubau.
- Ändern sich Abhängigkeiten, `THIRD-PARTY-LICENSES.txt` neu erzeugen (dort `docs/RELEASE.md`
  § Drittlizenzen), sonst bricht erst die Paketierung ab.
- Bilder ohne Fenster: Weltstand schreiben, dann `--still`. Weitere Prüfläufe: `riversim --help`.
  Das Werkzeug `rr` (`shot`, `bench`, `path`, `flicker` …) erklärt die README dort, § Befehle.

  ```sh
  cargo run --release -p sim --features bridge --example record -- welten --seed 1337 --year 20000 --gaps 15
  target/release/riversim welten/1337-020000 --still bilder --size 3456x2104 --time 12
  ```

### Sim-Kern testen

Headless und ohne GPU, die eigentliche Verifikationsebene der Physik. Aus der Repo-Wurzel:

```sh
swift test -c release --package-path SimCore --filter testBraidingBuildsBars   # einzelner Test
swift test -c release --package-path SimCore                                   # volle Suite, selten
```

- **Die volle Suite läuft in der CI** (Check `test`, bei jedem Push auf einen PR). Lokal reichen die
  Tests zur Änderung (`--filter`), dazu `simperf --hash`, wenn sie die Physik nicht ändern soll
  (§ Laufzeit messen). Lokal voll nur, wenn der Nachweis macOS selbst braucht oder ein Release
  ansteht.
- `-c release` ist Pflicht: Debug ist bei diesen Grids zu langsam.
- `--filter` am besten mit dem **Methodennamen**. Datei- und Klassennamen weichen voneinander ab
  (`BedFunnel.swift` enthält `BedFunnelTests`), und ein Muster ohne Treffer führt still 0 Tests aus.
- **Linux-CI lokal reproduzieren:** Der Runner rechnet mit der glibc-libm, also eine andere
  Welt-Realisierung als macOS; knappe Wächter kippen dort zuerst. Docker mit dem CI-Toolchain-Image
  liefert dieselben Zahlen wie CI (gemessen bis zur letzten Stelle, 2026-10-18):

  ```sh
  . experiments/river-renderer/scripts/gate.sh   # § Schwere Jobs
  RR_PARALLEL=1 heavy 2 docker run --rm -v "$PWD":/src:ro swift:6.3.3-jammy bash -c \
      "cd /src && swift test -c release --package-path SimCore --scratch-path /tmp/build \
       --filter <methode>"
  ```

  Gebaut wird im Container, jeder Lauf für sich und jedes Mal neu. Mehrere Methoden deshalb in
  einem Lauf: `--filter 'testA|testB'`.

  Kippt ein Mechanik-Wächter nur dort, wird gepinnt (§ Konfiguration, Testkonfigs), nicht die
  Schranke gesenkt.
- **Mess- und Sweep-Läufe gehören NICHT in die Pflichtsuite.** Eine Testmethode, deren Name auf
  `Diagnostic` endet, druckt nur Tabellen für `docs/*-measurements.md` und beginnt mit
  `try skipUnlessMeasuring()`. `MeasurementGateTests` erzwingt beides zusammen. Sie laufen erst mit
  `RS_MEASURE=1`; weitere `RS_*`-Regler stehen beim jeweiligen Test:

  ```sh
  RS_MEASURE=1 swift test -c release --package-path SimCore --filter testSplittingScalesWithDropRateDiagnostic
  ```

### Laufzeit messen

`simperf` misst den Sim-Schritt headless mit der Produktions-Config:

```sh
swift build -c release --package-path SimCore
SimCore/.build/release/simperf --repeat 3   # ms/Schritt und Pass-Tabelle
SimCore/.build/release/simperf --hash       # Fingerabdruck aller Zustandsfelder
```

- `--hash` ist der Wächter für „Physik unverändert": gleicher Wert vor und nach einer Änderung auf
  DERSELBEN Maschine heißt bit-identisch. Er ist `Terrain.fingerprint()` über das komplette
  Zustands-Inventar, ein neues Feld ist automatisch dabei. Ein Erwartungswert gehört nicht ins Repo
  (System-libm).
- Vergleichbar sind nur `--hash`-Werte untereinander, nicht mit einer Welt aus dem Spiel: Der
  Harness fährt `--warmup` statt des Einlaufs von 3000 Jahren.

**Bildzeiten** misst `rr bench` (README und `docs/ARCHITECTURE.md` § Messen im Renderer-Ordner),
`riversim --lapse` den Zeitraffer im Fenster. Bildzeit und Aussehen hängen an der Pixelzahl: in der
Größe messen und urteilen, in der gespielt wird (maximiertes Fenster oder `--size`), und
Ausgabegröße und interne Auflösung mit ins Protokoll schreiben. Wer eine Meldung reproduziert,
übernimmt deren Fenstergröße. Messungen im Fenster gelten nur, solange es sichtbar ist.

### Schwere Jobs

Builds, Testsuiten, Renderläufe und ffmpeg teilen sich Speicher, GPU, Akku und Platte mit anderen
Agenten. Deshalb laufen sie über die Schleuse des Rechners (`RR_GATE`), ohne Schleuse **einer zur
Zeit**, und eigene Artefakte danach löschen. Regeln und Aufräum-Skript:
`experiments/river-renderer/README.md` § Ressourcen.

- **Allein (`RR_MESSUNG=1`) läuft nur, was es braucht:** Zeitmessungen, GPU-Tests und Bildvergleiche
  mit Toleranz. Builds, clippy und Tests ohne GPU melden sich mit `RR_PARALLEL=1` an, auch die
  SimCore-Suite: Sie nie als Messung anmelden, sonst wartet der ganze Rechner auf sie. Aus der
  Repo-Wurzel (`RR_GATE` und `RR_WER`: README ebenda, `2` ist der Schreibbedarf in GiB):

  ```sh
  . experiments/river-renderer/scripts/gate.sh
  RR_PARALLEL=1 heavy 2 swift test -c release --package-path SimCore --filter <methode>
  ```

- **Jeder parallele Job hat seinen eigenen Build-Ordner und Arbeitsbaum.** Gegenproben ändern
  Quellen, und ein zweiter Lauf daneben prüfte dann den falschen Stand.
- **Im Hintergrund warten:** Lange Läufe im Hintergrund starten, weiterarbeiten und sich vom Ende
  wecken lassen, statt mit `sleep`-Schleifen nachzusehen. Für die CI gilt dasselbe.

## CI

Drei Checks zählen, alle auf `ubuntu-22.04`: `test` (`.github/workflows/ci.yml`) bei jedem Push auf
`main` und jedem PR, `rust-sim` (`.github/workflows/rust-sim.yml`) nur, wenn sich `SimCore/**` oder
`experiments/river-renderer/**` ändert (oder der Workflow, die Toolchain-Action bzw.
`scripts/ci-apt.sh` selbst), `rust-scripts` (`.github/workflows/rust-scripts.yml`) nur bei den
Skripten des Renderers (samt `crates/game/build.rs`, `assets/materials/` und dem Workflow selbst).
Alle Jobs laufen parallel, nur `test` und `rust-sim` warten auf ihre Teile und fassen sie zusammen.

| Check | Prüft | Lokal reproduzieren |
| --- | --- | --- |
| `test` | Sim-Kern: die Pflichtsuite ohne `RS_MEASURE`, verteilt auf drei Jobs `test-teil (1, 2, rest)`. Zeigt die Fehlerzeilen der roten Jobs | `swift test -c release --package-path SimCore` |
| `rust-sim` | Swift-Brücke für Rust: `simbridge`, `sim` und `scene`, dazu `game`, die Formen (`bake`, `flora`, `lithos`), `rr` und die Tests des Renderers, die ohne GPU laufen. Drei parallele Jobs: `rust-teil (sim, rest)` und `formen` | in `experiments/river-renderer` die `cargo test`-Zeile mit `game/bridge` oben |
| `rust-scripts` | Skripte des Renderers: `ab.py` (zwei Fassungen vergleichen) mit Schein-Renderer, ohne GPU | in `experiments/river-renderer`: `python3 scripts/test_ab.py` (braucht Pillow, `rustc` und `git`) |

**`rust-sim`, `rust-scripts` und `windows-x64` dürfen keine Pflicht-Checks im Branch-Schutz werden:** trifft ein PR
den Pfadfilter nicht, meldet GitHub den Check nie, und der PR bliebe für immer blockiert.

- **GPU-Tests laufen in CI nie,** `rust-sim` übersetzt sie nur, ohne ihren macOS-Teil. Wer den Renderer ändert, fährt sie lokal.
- **Windows:** `.github/workflows/windows.yml` (Check `windows-x64`) baut Brücke, Spiel und ZIP von Hand oder bei PRs,
  die den Windows-Bau anfassen. Änderungen nur an `SimCore` lösen ihn nicht aus.
- Toolchain-Versionen stehen in mehreren Workflows und werden nur zusammen angehoben, s. dort.
- **Laufzeit-Budget:** Pflichtsuite ≤ 15 min Testzeit über alle drei Teile und ≤ 10 min je Teil,
  `rust-sim` ≤ 15 min. Wer einen langen Test hinzufügt, prüft die Zahlen in `docs/ci-measurements.md`
  mit; dort steht auch, was bei Überschreitung zu tun ist.
- **Release:** `.github/workflows/release.yml` baut die macOS-App nur, wenn der Eigner ein
  GitHub-Release veröffentlicht oder den Workflow von Hand startet. Ablauf:
  `experiments/river-renderer/docs/RELEASE.md`.

### Verifikation über CI

- **Merge-Gate sind CI und Hermes** (§ Review vor dem PR): `test` muss grün sein, `rust-sim` und
  `rust-scripts` auch, wenn sie laufen. Ein grüner lokaler Lauf ist ein Vorab-Filter, kein Ersatz.
  Gemergt wird von Hand, ohne Merge-Commits; einen Auto-Merger gibt es nicht.
- **Wo gebaut wird, entscheidet der Speicher des Hosts.** Bleibt neben der Parallellast genug Luft
  (Faustregel: ab 16 GB RAM), erst lokal bauen und gezielt testen. Auf der agentbox (7,8 GB) ist CI
  die Verifikationsebene für schwere Builds: committen, die Reviews abschließen
  (§ Review vor dem PR), dann
  `~/git/agentbox/bin/ci-verify.sh <task> --watch` im Hintergrund (pusht, stellt den Draft-PR
  sicher, wartet auf die Checks, druckt bei Rot das Log-Ende). Für die SimCore-Suite reicht der
  Speicher überall (Teil 1 allein braucht in der Spitze 2,2 GB). Wann sie lokal voll läuft, steht
  in § Sim-Kern testen.

### Review vor dem PR

- **Vor jedem neuen PR prüfen mindestens zehn unabhängige Opus-5.6-Subagenten den Diff**, auch bei
  kleinen PRs. Sind Ressourcen frei und weitere Prüfperspektiven sinnvoll, werden es mehr. Sie starten am
  ersten prüfbaren lokalen Diff, vor dem teuren Volllauf, parallel oder in Wellen.
- **Jeder bekommt ein anderes Risiko**, liest nur und baut nichts. Es zählen abgeschlossene Reviews, auch
  passende vorhandene, keine Selbstreviews.
- **Je PR koordiniert genau ein Verantwortlicher:** alle Ergebnisse abwarten, Befunde bündeln, vor dem Push
  beheben, betroffene Änderungen gegenprüfen lassen. Wer nur zuarbeitet, gibt ihm die Ergebnisse, statt
  eine eigene Runde zu starten.
- **Die Übergabe nennt** Commit, Zahl der abgeschlossenen Reviews, Schwerpunkte, Befunde und Erledigung.
- **Reichen die Ressourcen nicht, melden** und warten, statt mit weniger Reviewern weiterzugehen.
- Danach gelten weiter grüne CI, die Messungen und Bildvergleiche zur Änderung und der jüngste Bericht von Hermes
  (Kommentar mit „via hermes-pr-review"), dessen `REVIEW_HEAD` der aktuelle Head ist. Schweigen ist kein Urteil.
- **Nur schwere Befunde sperren den Merge:** verlorene oder beschädigte Spielstände, Absturz oder Hänger,
  sichtbar falsches Bild, deutlich schlechtere Bildrate oder Speicherbedarf ohne sichtbaren Gewinn, kaputter Bau
  oder Release, Sicherheitslücke, ein Test, der so etwas verdeckt. Für Kleinigkeiten (Doku, Kommentare, Stil,
  Testlücken ohne konkreten Fehler) gibt es keinen eigenen Push, Build oder Reviewlauf.
- Agenten mergen nicht selbst, das macht allein der Integrations-Thread auf dem Mac.

## Architektur

```
SimCore/Sources/SimCore      Physik, Weltzustand, Spielstand
SimCore/Sources/SimRender    WorldSession; bereitet Weltfelder für den Renderer auf
experiments/river-renderer/
  simbridge/                 Swift-Paket RiverSimBridge: C-ABI über einer WorldSession
  crates/simbridge           FFI und sichere Hülle `World`
  crates/sim                 Sim-Thread: `Command` hinein, `Packet` heraus
  crates/scene               Weltstand prüfen; Gerinne und Aue auf der CPU
  crates/renderer            wgpu-Renderer, dazu crates/flora und crates/lithos (Formen),
                             beide auf crates/bake
  crates/game                das Spiel `riversim`
  crates/viewer              Werkzeug `rr`
  crates/columns             Gegenentwurf Säulenwelt, nicht Teil des Spiels
```

Jede Schicht kennt nur die unter ihr. Physik steht allein in `SimCore`; `SimRender` liest das Terrain
und ändert es nie; die Brücke prüft Argumente und kopiert Werte. Alle Weltfelder sind row-major `n×n`
(`idx(i,j) = j*n + i`).

**Datenfluss im Spiel.** Der Sim-Thread besitzt die Welt allein, der Hauptthread wartet nie auf ihn.
Je Takt kommt ein `Packet::Fast` mit der Höhe, auf `Command::RequestFull` ein `Packet::Full` mit allen
Feldern aus EINEM Weltstand (`rsb_prepare_frame` → `WorldSession.renderFrame`). Verträge:
`crates/sim/README.md` (Pakete, Strichende), `crates/simbridge/README.md` (Threads, zwei Sorten
Felder), Header `simbridge/include/river_sim_bridge.h`. Der Renderer steht in
`experiments/river-renderer/docs/ARCHITECTURE.md` und der README daneben.

**Ein Feld ergänzen.** Was ins Inventar `TerrainState` kommt, haben `WorldField` und der
Fingerabdruck automatisch (als `sim_<name>`). Der Renderer sieht es erst, wenn es auch in `FIELDS` in
`crates/sim/src/bridge.rs` steht. Die Beschreibung gehört in
`experiments/river-renderer/docs/EXPORT_FORMAT.md`.

**Die C-ABI ändern.** Header, `Bridge.swift` und `ffi.rs` zusammen, bei einem Bruch auch die
ABI-Version in allen dreien (Wächter: `crates/simbridge/tests/header.rs`). Ebenso sind die Rohwerte
von `BrushTool` ein Vertrag mit `Tool` in `crates/simbridge`.

### SimRender-Aufbau

- `WorldSession` besitzt `Terrain` und `RenderState`; die Welt verlässt sie nie. Jede Weltänderung
  meldet ihre `TerrainChange` (`.advanced`, `.edited`, `.replaced`). Alle Aufrufe sind synchron, genau
  ein Thread ruft sie. Nach Pinselhieben zieht `recomputeFlow` Abfluss, Seespiegel, Klima und
  Höhenbänder nach (`Terrain.recomputeFlowAfterEdit`). Wächter: `WorldSessionTests`.
- `RenderState`: `frame` rechnet die Felder, `invalidate` nimmt jede Weltänderung an, einen anderen
  Weg gibt es nicht. Die Reihenfolge im Frame ist fest, weil jeder Schritt den vorigen liest:
  **Bänder → Wasserfeld → Schutzmaske → Waldmaske.** Die Einzelschritte sind deshalb `internal`,
  Tests beobachten sie über `@testable`. Wächter: `RenderFrameTests`, `RenderStateTests`.
- `WorldField` ist die Feldliste für Abnehmer außerhalb von Swift, gleich dem Spielstand
  (`Double` als `f32`) bis auf drei Felder, die dort nicht stehen (`crates/simbridge/tests/world.rs`).
- `RenderSupport.swift` hält, was mehrere Pässe gleich rechnen müssen (`parallelChunks`,
  Wasserspiegel, Mündungspfad, Halbbreite der Bänder).

Was jedes Feld bedeutet, steht in `experiments/river-renderer/docs/EXPORT_FORMAT.md` § Frame-Felder.
`filled` ist der ratenbegrenzte Seespiegel (`waterLevel`), nicht `hf`. `water`, `color`, `surface`,
`cover`, `protect` und `forest` hängen auch an früheren Frames derselben Sitzung: Der Wald wächst nach,
neue Flussarme wachsen über 180 Jahre ein, verlassene versiegen über 150. Zwei Welten mit gleichem
Fingerabdruck können dort verschieden sein.

**Band-Deckung.** Vom `RiverRibbonRenderer` zählt, welche Zellen ein Flussband deckt
(`bandChannelFlags`, `bandCoverage`, `bandOwner`, `bandVisibleCoverage`): Dort nimmt sich das
Wasserfeld auf einen Saum zurück, und Schutz- und Waldmaske halten Abstand. Die Grenze zwischen Band
und Raster ist die Wassersäule `WaterRender.lakeRawWetDepth`; wer nur eine Seite verschiebt, bekommt
in `water` eine Lücke oder doppeltes Wasser (Wächter: `WaterRendererTests`). Die sichtbare
Wasserfläche samt Bett und Strömung baut der Renderer aus einer eigenen Quelle,
`crates/scene/src/channel`.

**Render-Kalibrierung** steht in `SimCore` neben der Physik, aber nicht in `SimConfig`:
`WaterRender`, `CanopyRender`, `MaterialRender`, `RenderContract` (`heightScale`). Das sind keine
Physik-Regler. Was SimRender davon liest, prüfen Verhaltenstests, die seine Renderer ausführen. Nur
Tests lesen `streamGateCells`, `riverMask`, `lakeGateHi` und `pondContourHi`: Sie sind dort die
Messlatte dafür, ob eine Zelle als Wasser gilt.

### SimCore-Aufbau

`Terrain.swift` ist absichtlich **eine** große Datei: Klima, Vegetation, Tektonik, Küste, Braiding und
Auslass-Inzision sind Pässe auf denselben Grids, und ihre **Reihenfolge pro Zeitschritt muss zusammen
lesbar sein**. Sie ist LEM-Konvention und nicht beliebig: Reihenfolge und Gründe stehen in
`Terrain.step()` und `floodAndRoute`. Nicht umsortieren. Ein neuer Pass hängt sich dort mit eigener Begründung und
`mark(…)` ein.

- **Jede Bett-Bewegung geht über den EINEN Funnel** `Terrain.Bed.erode/deposit`: erst Sediment, dann
  Fels, `h = rock + sed`, nichts unter Eis. Das gilt auch für die Tropfenschleife (mit der strengeren
  Maske `beltDropletGate`) und den Pinsel. Zwei Ausnahmen sind am Funnel benannt und laufen bewusst
  auch unter Eis: Hangdiffusion und Brandung. Wer eine Zielhöhe exakt braucht, nimmt `erodeCellTo`.
  Wächter: `BedFunnelTests`.
- **Abfluss-Konsumenten lesen `flowWeight`**, nie `rain` oder `rainWeight`: `seedFlowAccumulator` (D8
  und MFD) und die Startpunkte in `Hydraulic.erode`. Das Gewicht ist Regen plus Schneeschmelze und der
  einzige Weg, auf dem das Klima in die fluviale Erosion koppelt. Die Kalibrierung hängt daran, dass
  Σ Gewicht über Land = Zahl der Landzellen bleibt (`docs/melt-runoff-measurements.md` § D).
- **Rollentrennung D8/MFD:** D8 (`area`) speist die Erosion (kalibriert, implizit stabil), MFD
  (`areaMFD`, Freeman/Quinn) **nur** Render und Braiding. Diese Trennung nicht aufweichen: Kein
  anderer Erosionspass liest MFD. Der Render darf beide lesen.

Ausgelagert ist nur, was eine eigene Datenstruktur hat (Tropfen, Mäander, Großform, Spielstand).
`ErosionFilter.swift` steht unter **MPL-2.0** (`NOTICE`).

**Nebenläufigkeit:** Alle Swift-Targets kompilieren im Swift-6-Modus. Die unsicheren Stellen stehen
an den Parallel-Helfern (`Terrain.parallel`, `parallelChunks`, `Terrain.BeltSchedule`,
die direkten `concurrentPerform`-Blöcke) als `nonisolated(unsafe)` oder `@unchecked Sendable` mit
Begründung, nicht an den Aufrufstellen. Die Helfer nehmen bewusst keine `@Sendable`-Closure: Dass
die Index-Bereiche disjunkt sind, ist Projektregel und wird von den Bit-Identitäts-Wächtern geprüft,
nicht vom Compiler.

### Konfiguration

`SimConfig` (`Config.swift`) ist der **eine** Konfigurations-Wert eines `Terrain` und reist im
Spielstand mit. Jede Stellschraube trägt ihre Begründung samt verworfenen Werten; beim Ändern den
Kommentar mitpflegen. Zwei Gruppen stehen neben
ihrem Code und hängen als Feld an `SimConfig`:

- `cfg.hydraulic` (`HydraulicParams` in `Hydraulic.swift`): die Tropfen. `Config.swift` überschreibt
  nur, was hier anders kalibriert ist.
- `cfg.preErodeParams` (`ErosionFilter.Params`): die Pre-Erosion der Generierung. Ihre Werte stehen
  gegen das GLSL-Original (`docs/references/runevision-erosion/`).

Drei Konfigurations-Ebenen, die absichtlich auseinanderlaufen:

- `SimConfig()`: kalibrierte Produktions-Physik.
- `SimConfig.production`: dazu die Laufzeit-Schalter. Brücke, `simperf` und produktionsnahe Tests
  lesen diesen EINEN Wert, keine Stelle setzt die Schalter von Hand. Dazu gehört
  `SimConfig.productionSettleYears`, der Einlauf der Generierung. `meanderSpatialCutoffIndex` ist
  verhaltensneutral, `hydraulicSkipWaterSpawns` NICHT: Er verwirft Ozean-Start-Tropfen und erzeugt
  eine andere, statistisch gleichwertige Welt (`PerfFlagAB.swift`). Produktions- und
  Core-Default-Welten sind deshalb nicht bit-vergleichbar.
- **Testkonfigs pinnen alte Werte** (`meanderCfg()` in `SimCoreTests.swift`, `calibrationWorld`,
  `calibrationRangeLandform` und weitere in `TestCalibration.swift`), damit Mechanik-Wächter nicht mit
  jeder Produktions-Kalibrierung neu geeicht werden. Nicht „aufräumend" an die Produktion angleichen.

## Arbeitsweise in diesem Projekt

- **Erst headless messen, dann schrauben.** Visuelle Hypothesen waren hier mehrfach falsch.
  Kennzahlen über die Zeit loggen (Relief, Gratkrümmung, See-Anteil, meanLand); Beispiele in
  `docs/terrain-aging-measurements.md`. Bei Flüssen dazu der Churn des Netzes,
  `1 − Terrain.receiverAgreement`. Springen und Flussdynamik sieht man nur in Bewegung, nicht im
  Standbild.
- **Nicht zaghaft** („MVP vom MVP"), aber auch nicht blind an Details schrauben, wenn das Gesamtbild
  nicht stimmt. Soll etwas 30 % besser werden statt 1 %, erst mit Primärquellen recherchieren, statt
  am Symptom zu drehen.
- **Jede Performance-Behauptung MUSS gemessen sein.** Ein Perf-Commit oder -PR ohne
  Vorher/Nachher-Zahlen wird nicht gemergt: Median über interleaved A/B (alt und neu abwechselnd,
  nicht nacheinander), auf realistischer Eingabe (Produktions-Config, gealterte Welt), mit Maschine,
  Wiederholungen und Anteil am Frame bzw. Sim-Schritt. Bit-Identität gehört dazu (`simperf --hash`
  bzw. Ausgabe alt == neu). „Spart Speicherzugriffe" oder „früher Abbruch" ist keine Messung: Der
  Early-Exit aus PR #169 war gemessen 42–61 % LANGSAMER, weil er die Vektorisierung brach. Ergebnisse
  gehören in den PR und, wenn bleibend, nach `docs/perf-measurements.md`.
- **Kalibrier-Kaskade:** Änderungen am Droplet-Pfad verschieben die Braiding-Kalibrierung.
  Rinnen-Textur bricht Formeln, die die Per-Zell-Steigung als „Hang" lesen: Regen, Vegetation und
  Biom-Farbe brauchen die Makro-Steigung über ±2 Zellen, und die hat genau EINE Quelle,
  `Terrain.macroSlope`.
- **`n` und `world` nur ZUSAMMEN ändern**, auch in Tests. Sonst ändert sich `cellSize`, und alle
  per-Zell-Kalibrierungen (Braid-Gates, Droplet-Dichte, kappa-Skalierung) brechen.
- **Determinismus ist eine getestete Invariante (pro Maschine).** Gleicher Seed → bit-gleiches
  Ergebnis; Parallelisierung nur über disjunkte Index-Bereiche, bit-identisch zur sequenziellen
  Schleife. Plattformübergreifend gilt Bit-Gleichheit NICHT (System-libm). Sim-Zustand deshalb nur auf
  der CPU: GPU-Floats sind treiberabhängig und taugen nur für Render-Ableitungen
  (Belege: `PLAN.md` § 1).
- **Framerate-Unabhängigkeit:** Die Gesamtwirkung eines Passes muss ∝ `dt` sein; Zeitraffer in
  kleinen Schritten und ein Sprung über 10.000 Jahre müssen dasselbe Ergebnis liefern. Die drei
  Bauformen dafür:
  1. Sub-Takten mit fester Teilschritt-Stärke (Hangdiffusion, `waveSchedule`).
  2. Exponentielle Relaxation `1 − e^(−dt/τ)` statt linear gedeckelter, immer über
     `Terrain.relaxFraction`. Deckel „halbe lokale Höhendifferenz" sind ebenfalls Raten, mit
     Halbwertszeit statt τ (`stepCapFraction`).
  3. Raten-Zähler mit Übertrag statt `max(1, …)` (Tropfenzahl, `dropCarry`).

  Wächter: `DtInvariance.swift`, `RelaxationTests.swift`. Drei **benannte Reste** (#275) bleiben
  bewusst stehen: die Operator-Splitting-Drift der Tropfen (der Löwenanteil), das See-Kern-Gate der
  Pfützen-Verlandung (`puddleLakeCoreCells`) und der Scour-Deckel in `braidPass`, der JE SCHRITT gilt. Wer eine dt-Abweichung misst, prüft zuerst gegen sie
  (`docs/dt-invariance-measurements.md` § 5 und § 6).
- **Masse-Erhaltung gilt nicht** (detachment-limited Stream-Power trägt Material aus). Die Invariante
  ist beschränktes Relief / Fließgleichgewicht, Wächter: `LongRunCollapse.swift`.
- **Bildurteile von Modellen sind nur ein Hinweis.** In verkleinerten Bildern übersehen sie feine
  Struktur, und bei knappen Paaren wählen manche nach der Reihenfolge. Vorher und nachher in voller
  Auflösung zeigen, der Eigner entscheidet.
- **Quelltext-Wächter** (z. B. „jeder Bett-Schreiber nutzt den Funnel") lesen den Code über
  `RepoSource.swift` und `SourceProbe.swift` in den Tests, nicht mit eigener Textsuche. Was
  ausführbar ist, prüft ein Verhaltenstest.
- `docs/nickmcd-behavior-verification.md` hält je Ziel-Verhalten fest, wie es umgesetzt und belegt ist.

### Was ins Repo kommt

Das Repo beschreibt, was heute gilt. Der Weg dorthin steht im PR.

- **Messdokumente** (`docs/*-measurements.md`) behalten den Endwert, verworfene Varianten mit Grund und
  das Datum. Rohdaten gehören in die PR-Beschreibung.
- **`ROADMAP.md`** enthält nur offene Punkte.
- **Messläufe im Testcode** (`…Diagnostic`) löscht, wer ihr Issue schließt. Neue nennen es deshalb im
  Doc-Kommentar.
- **Kommentare** sagen, was heute gilt und warum, sonst ohne Ticketnummern und
  Vorher-Nachher-Geschichten. Verworfene Werte mit Grund bleiben (§ Konfiguration).
- **Schutzabfragen:** Sie oder ihr Test nennen eine Eingabe, die sie wirklich erreichen kann.
- **Fertige Pläne, Recherchen und Beweisbilder** kommen in die PR-Beschreibung, nicht in den Diff.
- **Die README des Renderers** verweist auf den Kopf der jeweiligen Datei, statt ihn zu wiederholen.

## Agent skills

- **Issue tracker:** GitHub Issues über `gh`, externe PRs zählen nicht (`docs/agents/issue-tracker.md`).
- **Triage labels:** die fünf Standardnamen (`docs/agents/triage-labels.md`).
- **Domain docs:** Single-Context, `CONTEXT.md` und `docs/adr/` entstehen erst bei Bedarf
  (`docs/agents/domain.md`).
