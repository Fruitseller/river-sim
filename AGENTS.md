# AGENTS.md

Leitfaden für Coding-Agents (und Menschen) in diesem Repository, werkzeug-unabhängig.
`CLAUDE.md` ist ein Symlink auf diese Datei.

Projektsprache ist **Deutsch**: Code-Kommentare, Doc-Kommentare und alle Dokumente
(`PLAN.md`, `ROADMAP.md`, `docs/`) sind deutsch. Neue Kommentare/Dokumente ebenso.

**Ausnahme: Git-Commit-Nachrichten werden auf Englisch geschrieben.** (Ältere Commits
sind teils deutsch, das ist Altbestand, nicht die Konvention.)

## Befehle

Swift liegt auf diesem Linux-Host nicht im PATH und braucht einen ncurses-Shim.
Vor jedem direkten `swift`-Aufruf:

```sh
source ~/.local/share/swiftly/env.sh
export LD_LIBRARY_PATH="$PWD/.tools/swift-libs:${LD_LIBRARY_PATH:-}"   # aus Repo-Wurzel
```

`scripts/build.sh` erledigt beides selbst.

**Tests** (Sim-Kern, headless, GPU-frei, die eigentliche Verifikationsebene):

```sh
swift test -c release --package-path SimCore
swift test -c release --package-path SimCore \
    --filter testBraidingBuildsBars       # einzelner Test
```

- `-c release` ist Pflicht: Debug ist bei diesen Grids zu langsam.
- Sprachmodus: die Targets `SimCore`, `SimRender`, `SimPerf` und `SimCoreTests`
  sowie die Extension `RiverSimGD` kompilieren im **Swift-6-Modus** (strikte
  Nebenläufigkeitsprüfung), je Target via `.swiftLanguageMode(.v6)` in
  `SimCore/Package.swift` bzw. `Extension/Package.swift` (Issue #201). Die
  unsicheren Stellen stehen ZENTRAL an den Parallel-Helfern als
  `nonisolated(unsafe)`/`@unchecked Sendable` mit Begründung (`Terrain.parallel`,
  `parallelChunks`, `BackgroundJob`, `Terrain.BeltSchedule`, die direkten
  `concurrentPerform`-Blöcke) statt an den ~56 Aufrufstellen — die Signatur der
  Helfer bleibt bewusst nicht-`@Sendable`, die Disjunktheit der Index-Bereiche
  ist Projektregel und wird von den Bit-Identitäts-Wächtern geprüft. Wer
  Nebenläufigkeit ändert, ändert genau diese Engpässe. Die Extension (eigenes
  Paket, tools 6.0) braucht keine eigene Markierung: Hintergrund-Arbeit
  startet nur `WorldSession.beginStep` (SimRender) über `BackgroundJob.start`
  (nicht-`@Sendable`-Closure, s. dort); dass `SimNode` Welt und
  Render-Zustand nur über die Sitzung anfasst, prüft der Quelltext-Wächter in
  `WorldSessionTests`, nicht der Compiler.
  Nur die SwiftGodot-Targets bleiben im Swift-5-Modus, das deklariert
  SwiftGodot selbst.
- `--filter` nimmt den **Methodennamen**, nicht den Klassennamen (der matcht 0 Tests).
- **Linux-CI lokal reproduzieren:** die Pflichtsuite rechnet auf dem Runner mit
  der glibc-libm, also auf einer anderen Welt-Realisierung als unter macOS;
  knappe Wächter kippen dort zuerst. Docker mit dem CI-Toolchain-Image liefert
  dieselben Zahlen wie CI (gemessen bis zur letzten Stelle, 2026-10-18), das
  Repo read-only, der Build in einem eigenen Volume:
  ```sh
  docker run --rm -v "$PWD":/src:ro -v rs-build:/build swift:6.3.3-jammy bash -c \
      "cd /src && swift test -c release --package-path SimCore --scratch-path /build"
  ```
  Kippt ein Mechanik-Wächter nur dort, wird nach der Pin-Doktrin unten
  (§ Konfiguration, `TestCalibration.swift`) gepinnt, nicht die Schranke gesenkt.

**Mess- und Sweep-Läufe gehören NICHT in die Pflichtsuite** (Issue #52). Jede
Testmethode, deren Name auf `Diagnostic` endet, druckt nur die Tabellen für
`docs/*-measurements.md` und läuft erst mit `RS_MEASURE=1`:

```sh
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testDtSpreadDiagnostic
```

Namensendung `Diagnostic` und Gate `try skipUnlessMeasuring()` gehören zusammen:
`MeasurementGateTests` prüft **beide** Richtungen und wird rot, wenn ein Messlauf
ungegatet in die Pflichtsuite rutscht oder ein echter Wächter still hinter dem
Schalter verschwindet. Begründung: `SimCore/Tests/SimCoreTests/MeasurementGate.swift`,
Laufzeiten: `docs/ci-measurements.md`.

**Laufzeit messen** (Issue #43, Mess-Harness für den Sim-Schritt, headless,
Produktions-Config; `n`/`world` kommen aus `SimConfig()` selbst, derzeit also
720/112,4789):

```sh
swift build -c release --package-path SimCore
SimCore/.build/release/simperf --repeat 3   # ms/Schritt + Pass-Tabelle
SimCore/.build/release/simperf --hash       # Fingerabdruck aller Zustandsfelder
```

`--hash` ist der Wächter für „Physik unverändert": gleicher Wert vor und nach
einer Optimierung (auf DERSELBEN Maschine) heißt bit-identisch. Seit Issue #78
ist der Wert `Terrain.fingerprint()` über das KOMPLETTE Zustands-Inventar
(`TerrainState` via die WorldSnapshot-Feldtabellen plus Skalar-/Mäander-Block);
ein neues Zustandsfeld ist automatisch abgedeckt, sobald es ins Inventar kommt
(Wächter: `FingerprintTests`). Werte von vor #78 (nur 8 Felder gehasht) sind
mit heutigen nicht vergleichbar. Ein Erwartungswert gehört nicht ins Repo:
der Fingerprint ist ein Pro-Maschine-Vergleich (System-libm). Vergleichbar sind
außerdem nur `--hash`-Werte untereinander: der Harness fährt die
Produktions-Config, aber bewusst nicht deren Einlauf (`settleYears` 0 plus
`--warmup` statt der 3000 Jahre aus `SimNode.generationSettleYears`), eine Welt
aus der Brücke trägt also nie denselben Wert — Begründung im Kopf von
`SimPerf/main.swift` und in `docs/perf-measurements.md` §A. Die Pass-Tabelle
kommt aus `SimProfile` (Marken in `step()`, standardmäßig aus). Messprotokoll,
Vorher/Nachher und die gemessenen Fehlschläge: `docs/perf-measurements.md`.
Ältere Messreihen dort stehen auf der Paarung davor und werden mit BEIDEN
Schaltern reproduziert (`--n 832 --world 130`): `--n` allein verstellt die
Zellgröße und misst eine andere Physik. Genau deshalb bricht `simperf` ab, wenn
nur einer der beiden Schalter gesetzt ist.

**Extension bauen** (M4-Max-Referenz-Mac: No-Op ~1,3 s, SimCore-Edit ~9 s,
Extension-Edit ~5 s, Kaltbau ~10 min in einem Aufruf; **auf Linux gemessen 21,5 min** Kaltbau,
auf einem 4-Kern-Host 27 min, SwiftGodots Codegen dominiert, mehr Kerne helfen
nicht: serielle Modulkette + WMO). **Immer mit absolutem Pfad aufrufen**;
relativ aus `game/` heraus schlägt es still fehl und Godot lädt weiter die ALTE
Library:

```sh
"$(git rev-parse --show-toplevel)"/scripts/build.sh release  # auf die "gebaut"-Zeile am Ende prüfen
```

Baut `Extension` und kopiert `libRiverSimGD.so`/`libSwiftGodot.so` plus die komplette
Swift-Runtime nach `game/bin/` (unter macOS `.dylib` + `codesign`).

`build.sh` führt alle `swift`-Aufrufe unter einer festen Minimal-Umgebung aus:
SwiftPM verschlüsselt sonst die komplette Prozessumgebung in die Plugin-/
Tool-Build-Signaturen, und JEDER Kontextwechsel (anderes Terminal-Pane, Editor,
Agent-Session) kostete real ~10 min Voll-Neubau bei unveränderten Quellen
(Diagnose und Messreihe: `docs/build-invalidation-measurements.md`). Ein
Toolchain-Wechsel wird laut gemeldet statt still neu zu bauen. Weil der PATH des
Aufrufers damit bewusst nicht durchgereicht wird, findet `build.sh` nur Swiftly
bzw. Xcode; Toolchains an anderer Stelle (CI installiert nach `/opt/swift`)
zeigt man ihm mit **einer** Variablen: `RS_SWIFT_BIN=/pfad/zur/toolchain/bin`.

**Worktrees** bauen automatisch in den geteilten Cache des Haupt-Repos
(`--scratch-path`): erster Build im frischen Worktree ~3 min statt ~8 min
Kaltbau, danach im selben Worktree Sekunden. Jeder Wechsel des bauenden
Checkouts (Haupt ↔ Worktree) kostet einmalig ~3 min Neuplanung, build.sh
räumt dabei die checkout-eigenen Artefakte selbst weg, der Build-Stempel-Check
verifiziert jedes Ergebnis. Die frühere Handarbeit „`.build` kopieren,
`ModuleCache`-Ordner löschen" entfällt. `RS_NO_SHARED_BUILD=1` erzwingt einen
eigenständigen Build im Worktree.

**SwiftGodot-Pin** (Issue #49): `Extension/Package.swift` hängt an einer **exakten**
Upstream-Version, aktuell `exact: "0.76.1"` (Revision
`be57caa3e81b9ac510bc7cc2e277003c706ab0a5`, Tag `v0.76.1`); `Extension/Package.resolved`
ist eingecheckt und die verbindliche Auflösung, auch für die transitiven Pins
(`swift-syntax` 600.0.1, `swift-argument-parser` 1.8.2). Vorher stand hier
`branch: "main"`, damit konnte jeder frische Klon eine andere Revision ziehen, und
weil SwiftGodots Codegen die ganze Modulkette speist, kostet schon ein
Revisionswechsel einen Voll-Neubau (Linux ~21,5 min, s. o.) und kann die Godot-API
still verschieben.

Der Pin wird **nur bewusst und in einem eigenen Commit** angehoben:

```sh
git ls-remote --tags https://github.com/migueldeicaza/SwiftGodot   # Zielversion wählen
# Extension/Package.swift: exact: "<neue Version>" — Kommentar dort mitpflegen
swift package resolve --package-path Extension        # Package.resolved neu schreiben
git diff Extension/Package.resolved                  # Revisionen prüfen, auch transitive
"$(git rev-parse --show-toplevel)"/scripts/build.sh release   # Voll-Neubau erwarten
"$GODOT" --headless --path game --script res://tests/smoke.gd  # API-Bruch fällt hier auf
```

Ein Update gehört nicht in einen Commit mit Sim- oder Render-Änderungen: bricht die
GDExtension danach, soll der Pin-Commit allein dastehen. `swift package update`
(ohne Argument) hebt bei einem `exact`-Pin nichts an. Genau das ist der Zweck.

**Build-Stempel gegen veraltete Libraries:** `scripts/build.sh` hasht die Quellen
unter `Extension/Sources` + `SimCore/Sources` und brennt den Stempel via
`Extension/Sources/RiverSimGD/Generated/BuildStamp.swift` (generiert, gitignoriert) in
die Library ein; `SimNode.buildStamp()` gibt ihn zurück. `scripts/start.sh` und
`game/tests/smoke.gd` vergleichen ihn mit dem Arbeitsverzeichnis und brechen mit dem
Rebuild-Befehl ab, statt still die alte `.so` zu benutzen. Manuell prüfen:

```sh
scripts/build-stamp.sh --check   # Exit 1 + Meldung, wenn game/bin/ veraltet ist
```

Beim Ändern des Verfahrens müssen `scripts/build-stamp.sh` und
`game/scripts/BuildStamp.gd` bytegleich bleiben. Das prüft seit Issue #52
`game/tests/build_stamp_parity.gd` (führt die Shell-Seite selbst aus und
vergleicht mit der GDScript-Seite; braucht die GDExtension nicht):

```sh
"$GODOT" --headless --path game --script res://tests/build_stamp_parity.gd
```

**App starten / Godot-Smoke-Tests:**

```sh
scripts/fetch-godot.sh                               # holt die gepinnte Godot-Version nach .tools/
GODOT="$(scripts/fetch-godot.sh)"
"$GODOT" --headless --path game --import             # EINMALIG pro Arbeitsverzeichnis
./scripts/start.sh                                   # GODOT=… überschreibt die Binärdatei
./scripts/start.sh --rendering-method gl_compatibility # ohne Vulkan; Zeitraffer ohne Textur-Überblendung (#336)
"$GODOT" --headless --path game --script res://tests/smoke.gd
"$GODOT" --headless --path game --script res://tests/pickaxe_repro.gd
"$GODOT" --headless --path game --script res://tests/river_ribbons.gd
"$GODOT" --headless --path game --script res://tests/river_spray.gd
"$GODOT" --headless --path game --script res://tests/water_geometry.gd
"$GODOT" --headless --path game --script res://tests/water_uniforms.gd
"$GODOT" --headless --path game --script res://tests/lighting.gd      # ohne GDExtension
"$GODOT" --headless --path game --script res://tests/relief.gd
"$GODOT" --headless --path game --script res://tests/canopy.gd
"$GODOT" --headless --path game --script res://tests/ui_layout.gd
"$GODOT" --headless --path game --script res://tests/terrain_tiles.gd  # ohne GDExtension
"$GODOT" --headless --path game --script res://tests/amplify.gd       # headless nur der Teil ohne GPU
"$GODOT" --path game --script res://tests/amplify.gd                  # mit Fenster: Bindung und Stabilität der Verfeinerung
"$GODOT" --headless --path game --script res://tests/sun_bake.gd      # headless nur der Teil ohne GPU
"$GODOT" --path game --script res://tests/sun_bake.gd                 # mit Fenster: Schattenhöhe der Schattenkarte
"$GODOT" --headless --path game --script res://tests/water_gpu_tail.gd  # GPU-Teil überspringt ohne Rendering-Device
GODOT_TEST_RENDER=1 scripts/godot-test.sh res://tests/water_gpu_tail.gd WATER_GPU_TAIL_OK  # mit Renderer (lokal Desktop, CI xvfb + llvmpipe)
"$GODOT" --headless --path game --script res://tests/water_rings.gd   # 106.000 Jahre, langsam
```

`scripts/fetch-godot.sh` ist die **einzige** Quelle der Godot-Version im Repo
(Prüfsumme inklusive); `scripts/start.sh` und CI lesen sie von dort. Damit läuft
CI garantiert gegen dieselbe Binärdatei wie der Arbeitsplatz; sonst beweist ein
grüner Lauf nichts über den lokalen Stand.

In CI laufen die Vertragstests nicht direkt, sondern über
`scripts/godot-test.sh <res://…gd> <ERFOLGSMARKE>`. Gewertet wird die
Erfolgsmarke des Skripts (`SMOKE_OK`, `WATER_GEOMETRY_OK`, `RIVER_RIBBONS_OK`, `RIVER_SPRAY_OK`,
`WATER_UNIFORMS_OK`, `BUILD_STAMP_PARITY_OK`, `GRAPHICS_STUDY_OK`, `LIGHTING_OK`, `RELIEF_OK`, `CANOPY_OK`, `UI_LAYOUT_OK`, `TERRAIN_TILES_OK`, `AMPLIFY_OK`, `SUN_BAKE_OK`, `WATER_GPU_TAIL_OK`), nicht der
Exit-Code der Engine: Godot 4.7.1 reißt auf dem Runner sporadisch beim
HERUNTERFAHREN ab (Exit 139, Issue #61) — beim Import und seit 2026-08-27 auch
NACH einem bestandenen Vertragstest. Marke fehlt heißt weiterhin rot, ein
Absturz mitten im Test also auch; ebenso ein `FAIL:` irgendwo im Log, selbst
wenn die Marke dasteht. Jedes Testskript druckt seine Marke deshalb wortwörtlich
und ohne Leerzeichen als LETZTE Zeile vor `quit(0)`; wer ein Skript hinzufügt,
hält beides ein. Lokal genügt der direkte Aufruf oben.

`res://tests/render_fingerprint.gd` ist kein Wächter, sondern das A/B-WERKZEUG
für Umbauten der Render-Aufbereitung (Issue #53): es druckt SHA-256 je
Render-Puffer nach einem festen Lauf. Vorher laufen lassen, umbauen, nachher
laufen lassen: gleiche Zeilen heißt bit-identisch. Die Hashes gelten je
Maschine, nicht plattformübergreifend (System-libm), deshalb steht keine
Erwartung im Skript.

Der Import-Lauf ist Pflicht, bevor irgendetwas die GDExtension benutzt: Godot lädt
Extensions ausschließlich aus `game/.godot/extension_list.cfg`, und die entsteht erst
beim Import. `game/.godot/` ist gitignoriert, fehlt also in jedem frischen Klon oder
Worktree; ohne Import bleibt `SimNode` unregistriert, obwohl `game/bin/` korrekt
gefüllt ist. `smoke.gd` erkennt genau diesen Fall und nennt den Befehl.

**Headless-Screenshot** (visuelle Verifikation ohne Auge):

```sh
RS_STEP=20000 RS_SHOT=/pfad/shot.png RS_DIST=90 "$GODOT" --path game --maximized
```

**Fenstergröße ist Teil des Tests:** visuelle Prüfungen sowie Messungen von GPU-
Last, Bildrate und Eingabelatenz laufen IMMER im maximierten Fenster auf dem
Zielbildschirm (`--maximized`). Godots kleines CLI-Standardfenster ist dafür
keine gültige Gegenprobe: auf dem M4-Max-Referenz-Mac waren 1152×648 nur rund
ein Sechsundzwanzigstel der Pixel des echten 6016×3260-Viewports und verbargen
die Last, die der Nutzer im normalen Fenster sieht. Wer eine konkrete Meldung
reproduziert, übernimmt deren Fenstergröße; die gemessene Viewport-Größe gehört
mit ins Protokoll. Kleine Fenster bleiben nur für logische Vertragsprüfungen
zulässig, deren Ergebnis nicht vom Renderer oder von Interaktion abhängt.

**Render-Skalierung ist Teil der Messung** (#235): Seit `game/scripts/RenderScale.gd`
rendert die 3D-Szene in `balanced` mit 0,67 je Achse (MetalFX Spatial auf dem
Mac, sonst FSR 1.0), `performance` mit 0,5, `quality` nativ. Jede Bildzeit-
Messung nennt deshalb Stufe UND Faktor. Kantenglättung ist seit #341 SMAA
statt MSAA 2× (MSAA kostete in `nah` gut 10 ms im p95; `RS_AA=msaa` nimmt
es zurück, A/B im selben Build). Messreihen von vor #235 liefen nativ;
wer gegen sie vergleicht, misst mit `RS_RENDER_SCALE=1`. `RS_SCALING=bilinear|fsr|metalfx`
wählt das Verfahren. Die Bildzeit folgt den Pixeln, nicht der Vertexzahl:
SSAO, MSAA, Material und Erosionsdetail kosten je rund ein Viertel der Zeit
(Zerlegung je Kamera im selben Prozess: `game/studies/budget/BudgetProbe.tscn`,
Messreihe `docs/perf-measurements.md` § V). Die Zerlegungs-Bühne schaltet
Zustände blockweise im selben Prozess um und ist für kleine Unterschiede
(unter 1 ms) die genauere Wahl als zwei getrennte Prozesse.

**Zeitraffer-Frame-Zeiten als interleaved A/B** (Messprotokoll
`docs/perf-measurements.md` §L):

```sh
cp -R game /tmp/alt/game            # Vergleichsstand VOR dem Umbau (mit bin/ und .godot/)
RS_TIMING_SCREEN=1 RS_TIMING_RUNS=6 RS_TIMING_EXCLUSIVE=1 \
    scripts/timelapse-timing.sh /tmp/alt/game game
```

Flusstal-Bühne im Betrieb `simulation`, maximiert; je Runde wechselt die
Reihenfolge der Stände. `RS_TIMING_SCREEN` wählt den Bildschirm (mit externem
Monitor am Referenz-Mac ist der eingebaute Index 1), `RS_TIMING_EXCLUSIVE=1`
wartet vor jedem Lauf, bis kein fremdes Godot mehr die GPU teilt. Weitere
Schalter im Kopf des Skripts.

`RS_*`-Schalter (alle in `game/scripts/Main.gd`; `RS_WATER_STAMP` zusätzlich in
`RenderState.swift`, `RS_NO_MEANDER_PAINT` in `WaterFieldRenderer.swift`):
`RS_SEED`, `RS_STEP`, `RS_STEP_CHUNK` (Schrittweite des `RS_STEP`-Vorlaufs,
Standard 1000 J., der Vorlauf taktet wie der Zeitraffer, nicht in EINEM Sprung),
`RS_SHOT`, `RS_DIST`, `RS_TARGET` (`"x,z"`, Blickpunkt in
Weltkoordinaten, für Ausschnitt-Screenshots), `RS_YAW`, `RS_PITCH`,
`RS_CAMERA` (`diorama|valley|close`: Tasten-Preset F1–F3 adaptiv für die
Welt anfahren, statt fester `RS_TARGET`/`RS_DIST`/`RS_YAW`),
`RS_QUALITY` (`performance|balanced|quality`), `RS_RENDER_GRID`, `RS_DIAG`,
`RS_DEBUG_DIFF` (Δ-Karte gleich an, für automatisierte Diagnose-Screenshots),
`RS_FPS`, `RS_IDLE` (misst mit `RS_FPS` den Leerlauf statt des Zeitraffers;
seit dem Renderloop-Abschalten bedeutet `RS_FPS avg` hier die
Prozess-Iterationsrate unter dem `max_fps`-Deckel, nicht mehr gerenderte
Frames — ältere Leerlauf-Messreihen sind damit nicht 1:1 vergleichbar),
`RS_FLATTEN`, `RS_NO_MEANDER_PAINT`, `RS_NO_TREES` (Kronendach statt
Einzelbäume, A/B im selben Build; `RS_TREE_STATS` druckt die Baumzahlen,
beide in `ForestTrees.gd`/`Main.gd`), `RS_NO_SPRAY` (Gischt an den Stufen
weglassen, A/B im selben Build; `RS_SPRAY_STATS` druckt Quellen und Partikel,
beide in `Main.gd`/`RiverSpray.gd`), `RS_RATE` (Zeitraffer gleich beim Start in
diesem Tempo, J./Sek.; für Bildschirmvideos der Übergänge, s.
`docs/zielbild-measurements.md` § Übergänge im Zeitraffer),
`RS_WATER_STAMP` (Issues #31/#34: zurück auf den alten Raster-Stempel-Pfad statt
der Wasser-Geometrie; A/B im selben Build; ohne den Schalter rendert die
Geometrie), `RS_WATER_GPU` (Schwanzstufen des Raster-Wasserfelds — Blur, EWMA,
Quantisierung — als SubViewport-Kette auf der GPU statt in der Extension; deren
Pass-Plan — Kanal-Masken, Pass-Zahlen, Priming — ist seit #95 ein Datum aus
`SimRender.WaterTailPlan` über die Brücke, Wächter `SimCoreTests/WaterTailPlanTests.swift`
und `tests/water_gpu_tail.gd`; standardmäßig AUS, weil die Ersparnis gemessen
1,8 ms je Aufruf ist und keine Bildraten-Wirkung hatte: `docs/perf-measurements.md` §J). `RS_SHOT` blendet
zusätzlich die Bedienleiste aus, `RS_SHOT_UI` behält sie (Aufnahmen der
Bedienung selbst, Issue #174). Nach dem Speichern druckt `RS_SHOT` die Zeile
`RS_SHOT_BEDINGUNGEN <Treiber> <Renderer> <B×H> <Stufe> <Faktor> <Verfahren>`
(`RenderScale.describe`, kein Schalter); `scripts/look/shots.sh` vergleicht
damit die Aufnahmebedingungen zweier Stände (#341). `RS_EXPORT=<ordner>`
(nur zusammen mit `RS_SHOT`, `scripts/SceneExport.gd`, #344) schreibt beim
Screenshot den gezeigten Stand als Szenen-Export für den Rust-Renderer
(`experiments/river-renderer/docs/EXPORT_FORMAT.md`,
`experiments/river-renderer/scripts/export.sh`). `RS_PATH=<orbits.json>`
(`scripts/CameraPath.gd`, #344) fährt bei stehender Simulation eine
Kamerafahrt aus einer Orbit-Tabelle ab, je Bild eine Zeile: mit `RS_PATH_VIDEO`
als Clip, mit `RS_PATH_OUT`/`RS_PATH_KEEP` als Einzelbilder, mit
`RS_PATH_TIMING` (`RS_PATH_SECONDS`) als Messung der Bildabstände; Aufruf über
`experiments/river-renderer/scripts/godot-path.sh`. `RS_UI_BLUR=0` lässt den Weichzeichner hinter den
Glas-Panels weg (A/B im selben Build, Kosten: `docs/zielbild-measurements.md`
§ Glas-Weichzeichner). `RS_SHOT` blendet auch den Pinsel aus;
`RS_BRUSH=<Radius>` zeigt die Pinselkuppel trotzdem, in der Bildmitte statt am
Mauszeiger (Aufnahmen der Kuppel ohne Maus). In eigenen Dateien stehen
`RS_RENDER_SCALE` und `RS_SCALING` (`RenderScale.gd`, s. o.) sowie
`RS_TILE_QUADS` (Kachelgröße) in `TerrainTiles.gd`, alle für A/B im selben
Build. `RS_SUN_BAKE=0` (`Main.gd`) nimmt den Geländeschatten wieder aus den
Schattenkaskaden statt aus der Schattenkarte (`SunBake.gd`, s. Architektur).
„Licht und Luft" (#341, `Lighting.air()`, Standard ab `balanced` mit
RenderingDevice) rechnet Himmel, Luftperspektive und Kumulus aus EINER
Streuformel (`shaders/air_model.gdshaderinc`, `scripts/Air.gd`,
`AirEffect.gd`, `shaders/air/`), dazu die Himmelskarte des Geländes
(`scripts/SkyBake.gd`); `RS_AIR=0` nimmt das Licht von E1 zurück (A/B im
selben Build). Stand, Messung und offene Punkte:
`docs/look-hillclimb/341-gen/README.md` § „Licht und Luft".
`RS_EXPERIMENT=1` gehört der jeweils aktuellen experimentellen Variante
(#341); derzeit ist keine offen, kein Skript liest ihn. Weitere Schalter aus
#341 (Erklärung je Abschnitt in der README): `RS_LOOK` (Entwurf,
`golden|alpin|kueste`) und `RS_LOOK_SET` (einzelne Werte als JSON) in
`LookPreset.gd`; in `Main.gd` `RS_LANDSCAPE=0` (Landschaftsmaterial davor),
`RS_COAST=0` (alte Küste statt `CoastField.gd`), `RS_COAST_DEBUG=<1…6>`
(Karten des Küstenfelds aufs Meer), `RS_MIST=0` (ohne Hangnebel) und
`RS_TERRAIN_DENSITY=1|2|4` (Vertexdichte des Geländes), alle für A/B im
selben Build. „Wiese und Boden" (Bestände, Gestrüpp und
Blöcke im Offenland: `shaders/ground_cover.gdshaderinc` mit
`#define GROUND_V2`, Rauschkarte `scripts/GroundNoise.gd`; README
§ Experiment „Wiese und Boden") ist seit dem Urteil des Eigners Standard,
`RS_GROUND=0` nimmt die Wiese davor (A/B im selben Build). Der Wald aus #341 (Laubkronen aus
Blattbüscheln, Horste mit Lichtungen: `ForestTrees.gd`, `TreeMesh.gd`,
`shaders/tree_wood.gdshader`, `tree_place.glsl`) ist seit dem Urteil des
Eigners Standard, der alte Laubbaum ist entfernt (README § Experiment
„Wald"). Ebenfalls Standard nach Urteil des Eigners: die dichten
Kumuli mit Quellkuppen (`shaders/air/pass_skysea.glsl`,
`cloud_map_skysea.glsl`, Werte `SKYSEA_*`) und das Windfeld mit
Schaumkronen auf dem offenen Meer (`sea_open_enabled` in
`ocean_coast.gdshaderinc`); `RS_SKYSEA=0` (`Lighting.skysea()`) nimmt
Wolken und Meer von E3 (A/B im selben Build); Stand und Urteile: README
§ Wolken und offenes Meer.
Gelände-Verfeinerung (#238):
`RS_AMPLIFY=0` nimmt den alten Back-Pass (A/B im selben Build),
`RS_AMPLIFY_DETAIL=1` lässt den Erosionsfilter je Pixel an,
`RS_AMPLIFY_DEBUG=<1…6>` malt Abweichung bzw. Karten aufs Gelände,
`RS_AMPLIFY_PARAMS=<JSON>` überschreibt Werte aus `TerrainAmplifier.params`,
`RS_ROCK=0` nimmt Felsgeologie und Pixel-Schnee aus #341 zurück (Verfeinerung
und Terrain-Shader, A/B im selben Build), `RS_CRAGS=0` die Felsform als
Geometrie (Pfeiler, Couloirs, Felsköpfe, Schuttkegel im Kanal der
Verfeinerung, `shaders/amplify/crag_*.glsl`, #341). Getrennt davon
steht `RS_REPRO_YEARS`: es gehört nicht zu `Main.gd`, sondern kürzt den langen
Lauf von `game/tests/water_rings.gd` ab. Die Schalter der Flusstal-Bildstudie
#116 (`RS_STUDY_VARIANT` `baseline`, `prototype` ist mit #174 D entfernt; `RS_STUDY_MODE`
`orbit|simulation|shot|still`, `RS_STUDY_OUTPUT`, per Skript zusätzlich
`RS_STUDY_MOVIE`; für die Kalibrierung `RS_STUDY_DEBUG`; für die Kosten der
Bedienung `RS_STUDY_UI` `plain|glass|ab` und `RS_STUDY_ROUNDS`, s. Kopf von
`Flusstal.gd`) liegen in
`game/studies/flusstal/Flusstal.gd` und werden über `scripts/graphics-study.sh`
gesetzt; Direktstart ohne gültige Variante bricht ab. Seit #152 sind alle Hebel
Produktion; ein gesetztes `RS_STUDY_LEVERS` bricht deshalb ebenfalls ab. Die
Studie ist seitdem Mess- und Referenzbühne, kein Produktionsweg (Status:
`docs/graphics-quality.md` § Abschluss Spec #156).

## CI

Drei Checks zählen, alle auf `ubuntu-22.04`: `test` und `godot-contract`
(`.github/workflows/ci.yml`) bei jedem Push auf `main` und jedem PR, `rust-sim`
(`.github/workflows/rust-sim.yml`) nur, wenn sich `SimCore/**` oder
`experiments/river-renderer/**` ändert (oder der Workflow, die Toolchain-Action
bzw. `scripts/ci-apt.sh` selbst). GitHub zeigt dazu die Jobs, aus denen `test` besteht.
Alle Jobs laufen **parallel**, nur `test` und `rust-sim` warten mit `needs:` auf ihre Teile und
fassen sie in Sekunden zusammen. Die Laufzeit eines CI-Laufs ist also die des langsamsten Jobs, nicht
die Summe:

| Check | Prüft | Lokal reproduzieren |
| --- | --- | --- |
| `test` | Sim-Kern: die SimCore-Pflichtsuite (ohne `RS_MEASURE`), verteilt auf drei parallele Jobs `test-teil (1, 2, rest)`; dazu der Job `hill-climber` mit der Auswertung des visuellen Hill-Climbers (#341). `test` ist nur grün, wenn alle es sind, und zeigt sonst die Fehlerzeilen der roten Jobs (Aufteilung: `docs/ci-measurements.md` § Suite in drei Teilen) | `swift test -c release --package-path SimCore …`, `python3 -m unittest discover -s scripts/look/tests` |
| `godot-contract` | Godot-Vertrag: GDExtension-Build (release), Projekt-Import, Build-Stempel-Parität, `smoke.gd`, `water_geometry.gd`, `river_ribbons.gd`, `river_spray.gd`, `water_uniforms.gd`, `graphics_study.gd`, `lighting.gd`, `relief.gd`, `canopy.gd`, `ui_layout.gd`, `terrain_tiles.gd`, `amplify.gd` und `sun_bake.gd` (dort ohne GPU-Teil), `water_gpu_tail.gd` (mit Renderer über xvfb + llvmpipe) (alle über `scripts/godot-test.sh`, s. o.) | `scripts/build.sh release` + die `"$GODOT" --headless`-Zeilen oben |
| `rust-sim` | Swift-Brücke für Rust: `simbridge` (C-ABI), `sim` (Sim-Thread) und `scene`, auch gegen `simexport`, dazu `game` (Uhr, Eingabe, Spielstände) und vom Renderer, was ohne GPU geht. Zwei parallele Jobs `rust-teil (sim, rest)` | in `experiments/river-renderer`: `cargo test --release -p simbridge -p sim -p scene -p game --features game/bridge` und `cargo test --release -p renderer --lib --test shaders` |

**`rust-sim` darf kein Pflicht-Check im Branch-Schutz werden:** trifft ein PR den
Pfadfilter nicht, meldet GitHub den Check nie, und der PR bliebe für immer blockiert.
Deshalb liegt der Job auch in einer eigenen Datei, ein Pfadfilter in `ci.yml` träfe die
beiden Pflicht-Checks mit.

Alle Swift-Jobs richten die Toolchain über dieselbe lokale Composite-Action ein
(`.github/actions/swift-toolchain`). Die Einrichtung ist nicht generisch (feste
Version, swift.org-Direktdownload, ncurses-Shim), und zweimal dieselbe Fassung zu
pflegen war die absehbare Fehlerquelle. `SimCore/.build` und `Extension/.build` sind
dabei kein Doppel-Build, sondern verschiedene Paketgraphen mit verschiedenen
Scratch-Pfaden, jeder mit eigenem `actions/cache`-Eintrag; `rust-sim` hat einen dritten für
die Rust-Abhängigkeiten. Die Teile eines Checks bauen jeder selbst, wenn sie bauen müssen.
Das kostet Runner-Zeit und spart Wartezeit. Ändert ein PR nichts an SimCore und an der CI,
nimmt `test-teil` das fertige Testprogramm eines früheren Laufs (`swift test
--skip-build`); die Tests laufen immer, `main` baut immer selbst
(`docs/ci-measurements.md` § Fertiges Testprogramm).

In einem PR ohne geänderten Bau-Eingang nimmt `godot-contract` die fertige Extension
eines früheren grünen Laufs aus dem Cache statt neu zu bauen; die Vertragstests laufen
immer, `main` baut immer selbst. Wer `scripts/build.sh` einen neuen Eingang gibt,
ergänzt ihn im Key des Schritts „Fertige Extension suchen" (`ci.yml`). Begründung und
Messung: `docs/ci-measurements.md` § Fertige Extension aus dem Cache.

**Laufzeit-Budget, Messwerte und was bei Überschreitung zu tun ist:**
`docs/ci-measurements.md`. Kurzfassung: Pflichtsuite ≤ 15 min Testzeit über alle drei
Teile (lokal gemessen 7 min, je nach Runner 8 bis 15 min) und ≤ 10 min je Teil,
Godot-Vertrag ≤ 15 min bei warmem Cache, Kaltbau der Extension ~30 min,
`rust-sim` ≤ 15 min (auf dem Runner 4½ bis 6 min, mit neuen Abhängigkeiten rund 7 min).
Wer einen langen Testlauf hinzufügt, prüft die Zahlen dort mit.

Bis Issue #52 lief in CI nur der Sim-Kern; der Godot-Vertrag war eine Zusage im
Review („lokal ausgeführt"). Der Job heißt weiterhin `test`, damit vorhandene
Verweise auf denselben Check zeigen.

### Verifikation über CI (Arbeitsweise der Coding-Agents, ab Issue #61)

Wo Agenten die Extension bauen, ist eine RESSOURCEN-Frage, keine Grundsatz-
frage. Der Extension-Build (SwiftGodot) braucht ~4 GB RAM-Spitze, und was
parallel läuft (SimCore-Suite, Editor, ein zweiter Build) kommt obendrauf.
Die Entscheidung fällt deshalb der HOST, auf dem die Agenten laufen:

- **Zu wenig Spielraum → CI baut.** Auf dem Orchestrierungs-Host (agentbox,
  7,8 GB RAM) endet der lokale Build zuverlässig im OOM-Kill, sobald
  irgendetwas parallel läuft (real 2026-08-15, issue-61, zwei Versuche). Dort
  bleibt der **CI-Build die Verifikationsebene**: Agenten committen und rufen
  `~/git/agentbox/bin/ci-verify.sh <task> --watch` auf (pusht den Branch,
  stellt den Draft-PR sicher, pollt die Pflicht-Checks `test` +
  `godot-contract` und druckt bei Rot das Log-Tail des fehlgeschlagenen
  Jobs). Die Aufgabe- und Fix-Prompts (agentbox `verify-guide.sh`) schreiben
  das dort explizit vor; ohne die Projekt-Config
  (`etc/projects/Fruitseller-river-sim.env`) gilt der lokale Workflow.
- **Genug Spielraum → lokal bauen.** Bleibt dem Host über der ~4-GB-Spitze
  der Extension noch reichlich Luft für die Parallellast (Faustregel:
  ≥ 16 GB RAM), baut der Agent lokal vor (`scripts/build.sh release`,
  Godot-Vertragstests headless darunter) und fängt Fehler, die der Rechner
  auch lokal findet, ohne CI-Runden ein. Auf dem 64-GB-M4-Max-Referenz-Mac
  kostet ein Extension-Edit ~5 s und ein SimCore-Edit ~9 s (s. o.) — dort
  wäre ein Build-Verbot reine Wartezeit; die Messreihe dazu steht in
  `docs/build-invalidation-measurements.md`.
- **Merge-Gate bleibt CI, in beiden Regimen:** `test` UND `godot-contract`
  müssen grün sein. Gemergt wird von Hand; einen Auto-Merger gibt es nicht.
  Ein grüner lokaler Lauf ist ein Vorab-Filter, kein Ersatz für die
  Pflicht-Checks.
- Die SimCore-Suite ist überall erlaubt (leicht; Teil 1 allein braucht
  gemessen 2,2 GB in der Spitze, die ganze Suite in einem Prozess eher mehr).

## Architektur

Drei Schichten, bewusst getrennt (Begründung: `PLAN.md` §1):

1. **`SimCore/`**: Swift-Package ohne Godot. Das Target `SimCore` enthält die
   gesamte Physik; `SimRender` bereitet daraus Farben, Wald- und Schutzmaske,
   Diagnostik, Raster-Wasser und Band-Geometrie als POD-Puffer auf. Beide sind headless mit
   XCTest verifizierbar.
2. **`Extension/`**: SwiftGodot-GDExtension (`SimNode: Node`). Bewusst dünn:
   hält nur die Welt-Sitzung (`SimRender.WorldSession`, Issue #212), reicht
   Aufrufe an sie weiter und wrappt `[UInt8]`, `[Float]` sowie `RibbonMesh` in
   `Packed*Array` (der Frame als Dictionary: `packFrame`). Keine Physik, keine
   Render-Berechnung, kein Render- oder Welt-Zustand. `Terrain`,
   `RenderState` und den Hintergrund-Job des Zeitraffers besitzt die Sitzung;
   sie wartet vor jedem Zugriff einen laufenden Schritt ab (s. Datenfluss
   unten). Seit Issue #214 bedient die Brücke den Render-Zustand ausschließlich
   über den Frame (`renderFrame`/`beginStep`) — die Einzel-Callables für
   Bänder, Wasserfeld, Masken und Material sind weg; was nur `game/tests`
   brauchte, lesen die aus dem Frame (der `ribbon_strip_starts`-Schlüssel
   gehört ihnen).
3. **`game/`**: Godot-Projekt (Version gepinnt in `scripts/fetch-godot.sh`,
   derzeit 4.7.2): `Main.gd` (Textur-Update, UI, Kamera, Input; das Terrain
   zeichnet `scripts/TerrainTiles.gd` als 64er-Kacheln mit eigener AABB, deren
   Dreiecke denselben Flächen-Vertrag wie das frühere PlaneMesh einhalten,
   Issue #235, Wächter `tests/terrain_tiles.gd`; die Render-Skalierung setzt `scripts/RenderScale.gd`; das Aussehen der
   Bedienung steht in EINEM Theme, `ui/glass_theme.tres` (samt Radius und
   Abdunklung des Weichzeichners hinter den Panels; Shader
   `ui/glass_blur.gdshader`), die Werkzeug- und
   Tempo-Icons zeichnet `scripts/UiIcon.gd`, Issue #174, Wächter
   `SimCoreTests/UiContractTests.swift` und `tests/ui_layout.gd`),
   `shaders/terrain.gdshader` (Land + Raster-Wasser), `water.gdshader`
   (Flussbänder) und `ocean.gdshader` (offenes Meer); was sie gemeinsam
   rechnen (Welt → Textur `grid_uv`, `calib_window`, See-Maske samt
   überblendeten Lesezugriffen, Wertrauschen), steht je EINMAL in
   `shaders/grid|calib|lake_mask|value_noise.gdshaderinc` (#264, Wächter
   `WaterRenderTests.testSharedShaderHelpersHaveOneSource`; Text-Wächter
   lesen Shader samt Includes über `RepoSource.shader`); Licht, Atmosphäre und
   die mit allen drei geteilten Wolkenschatten (`clouds.gdshaderinc`) stellt
   `scripts/Lighting.gd` ein (feste Welt-Sonne, Issue #151, Wächter
   `tests/lighting.gd`); dieselbe Rauschquelle zeichnet seit #174 D die
   Wolkenkörper über dem Kamm (`cloud_body.gdshader`, in `performance` aus),
   die Schatten fallen entlang der Sonne von deren Basis. Den Sonnenschatten
   des GELÄNDES zeichnen auf dem Standardweg (Verfeinerung und Einzelbäume,
   also Forward+ ab `balanced`) nicht mehr die Schattenkaskaden:
   `scripts/SunBake.gd` rechnet ihn einmal je Gelände-Update als Schattenhöhe
   je Texel (`shaders/sun_bake/bake.glsl`, Compute), alle von der Sonne
   beleuchteten Shader lesen sie über `shaders/sun_bake.gdshaderinc`. Weil
   Godot nur die ganze Lichtformel ersetzen lässt, steht dort eine Abschrift
   von Godots Standard-`light()` (bei einem Godot-Update neu vergleichen); die
   Kaskaden zeichnen nur noch die Bäume. Messung und Bildvergleich:
   `docs/perf-measurements.md` § XXI, Wächter
   `SimCoreTests/SunBakeContractTests.swift` (jeder beleuchtete Shader bindet
   ein, Push-Konstanten, `Main.gd`) und `tests/sun_bake.gd` (Schattenhöhe,
   GPU-Teil nur mit Fenster). Tiefenschärfe als
   Tilt-Shift (Fokus auf Pinselpunkt bzw. Kameraziel) und Talnebel als eigene
   transparente Lagen stellt `scripts/Atmosphere.gd` ein (Shader
   `valley_fog.gdshader`, #237). WO Fels, Schutthalden,
   Gletschereis, Rohboden und Talboden-Wiese liegen, rechnet
   `SimRender.TerrainColorRenderer` (Kalibrierung `SimCore.MaterialRender`,
   Wächter `SimCoreTests/MaterialTests.swift` und `tests/canopy.gd`); der
   Terrain-Shader baut daraus nur das Aussehen: Fels, Schutt, Kies und Sand
   aus gescannten CC0-Materialien (`shaders/scan_material.gdshaderinc`,
   Texture2DArray, Herkunft `assets/materials/MANIFEST.md`, #237), Spalten
   und Moränen,
   und verteilt je Pixel nach der Form um (Look-Hill-Climber Nr. 7): Schnee
   hält sich in Rinnen und gleitet von Rippen und Steilflanken ab (wird
   Fels), die Grenze Fels ↔ Bewuchs franst nach Rauschen und Form aus;
   beides blendet ab einer kleinen Kälte- bzw. Felsschwelle stetig ein
   (`MaterialRender.snowCavity` ff., `rockFray`, `redistributeFade`).
   Dazu Shader, die
   nichts MALEN, sondern rechnen: `relief_bake.gdshader` backt einmal je
   Terrain-Update die Render-Verschiebung von Rinnen und Graten, seit
   Look-Iteration 7 auch Felsrippen und Felsbänke (`relief_rib_*`,
   `relief_bench_*`) samt der Form-Kennzahl `cavity`, die der Terrain-Shader
   für die Umverteilung liest (Issue #153, Kalibrierung
   `SimCore.ReliefRender` über die Brücke, Wächter
   `tests/relief.gd`); der Terrain-Shader liest sie nur, Pinselkuppel und
   Kameraziel liegen auf der verschobenen Fläche, der Pinsel wirkt auf die
   Sim-Zelle darunter. Wo ein `RenderingDevice` da ist (Forward+, nicht
   `performance`), liefert seit #238 die Gelände-Verfeinerung diese Textur
   statt des Back-Passes: `scripts/TerrainAmplifier.gd` treibt
   Compute-Shader (`shaders/amplify/*.glsl`, zur Laufzeit übersetzt, der
   Ordner trägt `.gdignore`), die die Sim-Höhe in Zweierschritten auf 2880²
   hochskalieren und nacherodieren (Vorbild Schott u. a. 2024, MIT), dazu
   Karten für Abtrag, Ablagerung, Abfluss und Schutt (`amplify_tex`,
   `shaders/amplify.gdshaderinc`). Nur Darstellung, nichts geht in die Sim
   zurück; ihre Werte stehen als Konstanten in `TerrainAmplifier.params`,
   nicht im Kalibrier-Register. Der Erosionsfilter je Pixel
   (`detail_enabled`) ist mit Verfeinerung aus. Bindung an die Sim (Schranke,
   Schutzmaske, Küste, Wasserspiegel, Mittel), Stabilität und Kosten:
   `docs/look/d-amplify/README.md`, Wächter `tests/amplify.gd` (GPU-Teil nur
   mit Fenster). Das Kronendach (Issue #152) zeichnet der
   Terrain-Shader je Pixel; WO Wald steht, kommt als Waldmaske aus
   `SimRender.ForestCanopyMask` (Kalibrierung `SimCore.CanopyRender`, Wächter
   `SimCoreTests/CanopyTests.swift` und `tests/canopy.gd`). Das Dach hebt
   der Vertex-Shader nach der geglätteten Maske an
   (`CanopyRender.liftSmoothTexels`); `Main._forest_lift_at` rechnet
   dasselbe für Raycast, Pinselkuppel und Kameraziel nach (Wächter
   `tests/canopy.gd`, Bestandsrand). Seit #236 stehen darauf Einzelbäume
   (`scripts/ForestTrees.gd`): ein Compute-Pass (`shaders/tree_place.glsl`)
   platziert sie jedes Bild aus Waldmaske, Höhe und Verschiebung in
   indirekte MultiMeshes (`shaders/tree.gdshader`, Formen aus
   `scripts/TreeMesh.gd`), Größe als Kartensymbol nach Kameraabstand; das
   Dach hebt dann nicht an und malt keine Kronen (`tree_instances`), Kuppel
   und Kameraziel liegen am Boden. Ohne RenderingDevice (Compatibility,
   headless, CI) bleibt es beim Kronendach (Begründung und Messung:
   `docs/graphics-quality.md` § Einzelbäume). `water_field_blur.gdshader` und
   `water_field_ewma.gdshader` sind die abschaltbare GPU-Fassung der
   Schwanzstufen des Wasserfelds (s. `RS_WATER_GPU`); sie enthalten bewusst
   keine Kalibrier-Zahl — alle Schwellen bleiben im Vertrag
   `SimCore.WaterRender` und wirken CPU-seitig, bevor das Feld entsteht.
   Auch ihre STRUKTUR ist seit #95 kein Skript-Literal mehr: Pass-Zahl,
   Kanal-Masken und Priming stehen als Daten in `SimRender.WaterTailPlan`
   (derselben Quelle, aus der der CPU-Pfad seine Pass-Zahlen nimmt) und
   reisen über die Brücke in `game/scripts/WaterGpuTail.gd`; die Shader
   deklarieren ihre Uniforms default-frei. Wächter:
   `SimCoreTests/WaterTailPlanTests.swift` (Struktur, headless) und
   `tests/water_gpu_tail.gd` (ausführbare Deckung: CPU gegen GPU Zelle für
   Zelle, Priming, Framerate-Unabhängigkeit der EWMA; braucht ein
   Rendering-Device und überspringt sonst mit Meldung — in CI stellt es der
   Wrapper über xvfb + llvmpipe bereit).

Datenfluss pro Frame: ein Frame ist EIN Dictionary (`SimNode.packFrame`): Höhe,
Jahr und Auslöser immer, die gedrosselten Overlays samt Seespiegel und
Höhenbändern und das Band-Mesh nur, wenn neu. Der Auslöser (`FRAME_*` ==
`SimRender.FrameTrigger`) sagt, was passiert ist, `RenderState.frame`
entscheidet Reihenfolge (Bänder → Wasserfeld → Schutzmaske → Waldmaske),
Drosseln und Wasser-Blend (Issue #94); `Main.gd` lädt nur hoch, was es bekommt
(`_apply_frame`). Zwei Wege dorthin:
- **Zeitraffer** (`docs/perf-measurements.md` §L): `sim.beginStep(years,
  FRAME_TIMELAPSE, now)` rechnet `step` + Frame auf einem Hintergrund-Thread und
  kehrt sofort zurück; `_process` fragt je Frame `sim.stepReady()` (blockiert
  nie) und holt mit `sim.finishStep()` ab. Ein Schritt zur Zeit; der Hauptthread
  wartet im Zeitraffer nie auf Sim oder Render-Aufbereitung.
- **Alles andere** (Start, Sprung-Chunks, Neu, Laden, Pinsel-Nachzug):
  synchron `sim.step(years)` bzw. Welt-Eingriff, dann
  `sim.renderFrame(trigger, now)`.

Die Synchronisationsregel: wer die Welt ändert oder ihren aktuellen Stand liest,
ruft in `Main.gd` vorher `_settle_sim()` (wartet einen laufenden Schritt ab UND
lädt ihn hoch, sonst käme sein älterer Stand nach dem neueren an). Der
Pinselstrich wartet nicht, er setzt aus, solange ein Schritt rechnet. Raycast,
Pinselkuppel und Jahresanzeige fragen die Sim gar nicht: sie lesen den
gezeigten Stand (`shown_heights`, `shown_year`). Die Gegenseite in Swift
steht in `WorldSession`: jeder Zugriff wartet einen laufenden Schritt ab, jede
Weltänderung meldet ihre `TerrainChange`, höchstens ein Schritt ist unterwegs.
Ein vergessenes `_settle_sim()` ist damit kein Datenrennen, aber das liegende
Ergebnis käme nach dem neueren Stand an. Wächter:
`SimCoreTests/WorldSessionTests.swift` (Sitzung, Bit-Gleichheit
Hintergrund ↔ synchron, `SimNode` fasst nur die Sitzung an),
`SimCoreTests/BackgroundJobTests.swift` (Job-Vertrag, `Main.gd`-Seite),
`game/tests/smoke.gd` und `game/tests/relief.gd`.
Alle Felder sind row-major `n×n` (`idx(i,j) = j*n + i`).

### SimRender- und Extension-Aufbau (Issues #53/#80/#82/#93/#94/#212)

`SimNode.swift` ist reines Marshalling: Aufruf weiterreichen, POD-Ergebnis als
`Packed*Array` zurückgeben. Die Render-AUFBEREITUNG lebt im godot-freien Target
`SimRender`; sie hält Render-Zustand (EWMA-Felder, Arbeitspuffer,
Dirty-Snapshots), liest das Terrain und ändert es nie:

- `RenderState`: BESITZT die drei zustandstragenden Renderer darunter, den
  Material-Cache und die Caches von Schutz- und Waldmaske (Issue #93/#154/#152; das Terrain gehört der `WorldSession` und reist als
  Parameter). Die Sitzung meldet jede Terrain-Änderung an den EINEN Einstieg
  `invalidate(terrain, change)`.
  `TerrainChange` sagt, wie: `.advanced` (Sim-Schritt), `.edited` (Pinsel
  und Nachzug) oder `.replaced` (Neu-Generieren und Laden). Eine ANDERE Welt
  verwirft zusätzlich die Dirty-Snapshots der Bänder und setzt den
  Diagnose-Vergleichspunkt neu (vor #93 tat das nur das Laden); `.edited` und
  `.replaced` setzen außerdem das Gedächtnis der Waldmaske zurück (#167).
  Wächter: `SimCoreTests/RenderStateTests.swift` (Verhalten) und
  `SimCoreTests/WorldSessionTests.swift` (jeder Einstieg der Sitzung meldet
  die passende Art).
  Seit Issue #94 hält er auch das Frame-Protokoll (`frame(terrain, trigger,
  now:)`): Band-Rebuild-Schwelle, 1-Hz-Band-Deckel,
  0,30-s-Overlay-Drossel und Zeitraffer-Blend 0.15 sind SimRender-Zustand,
  die Drosseln laufen über die Uhr des Aufrufers und sind damit headless
  prüfbar. Wächter: `SimCoreTests/RenderFrameTests.swift` (inkl. Probe, dass
  `Main.gd` die Einzelaufrufe nicht wieder selbst ordnet).
  Seit Issue #214 sind `frame` und `invalidate` (plus die Diagnose-Lese-
  Einstiege) das GANZE öffentliche Interface: die reihenfolgeabhängigen
  Einzelschritte — Bänder bauen/markieren, Wasserfeld, Schutzmaske,
  Waldmaske, Material, Sedimentfahnen — sind `internal` und laufen nur in
  der Frame-Reihenfolge; von der Brücke aus lässt sie sich nicht mehr
  umgehen. Die Wächter fahren den Frame und BEOBACHTEN interne
  Zwischenergebnisse (`riverRibbonMesh`, `wetMeadowMask`) über `@testable`;
  Band-Mechanik (Delta, Snapshot, Rebuild-Sentinel) prüft
  `RenderStateTests` direkt am `RiverRibbonRenderer`.

- `WaterFieldRenderer`: Raster-Wasser als `[UInt8]`; malt auch die
  Abzweige, an denen der D8-Lauf ein Band zwischen zwei Kopplungen verlässt
  (`WaterRender.departure*`, Wächter: `SimCoreTests/RiverContinuityTests.swift`),
- `RiverRibbonRenderer`: Band-Geometrie als `RibbonMesh`
  (`SIMD3<Float>`/`SIMD4<Float>`/`SIMD2<Float>` + Indizes); das echte
  Bauergebnis für den Raster-Deckel (`bandChannelFlags`/`bandCoverage`, dazu
  `bandOwner`: welches Fluss-Band je Zelle deckt) reist im selben Wert statt
  als impliziter Nebenkanal. Ein Zubringer läuft bis in das Band seines
  Hauptlaufs (`WaterRender.ribbonJoin*`). Seit dem Look-Hill-Climber
  (Nr. 13/14) liegt das Band nie über dem Gelände: die Kanten folgen dem
  Gelände nach unten (`WaterRender.ribbonWaterline*`, Wächter
  `SimCoreTests/RibbonFloatTests.swift`), und jeder Vertex trägt
  Lauf-Größen (`RibbonMesh.flows`, Frame-Schlüssel `ribbon_flows`: Kolk ↔
  Riffel, Weißwasser, Gefälle, Breite; Wächter
  `SimCoreTests/RibbonFlowTests.swift`), aus denen `water.gdshader`
  Tiefenfarbe, Strömungsstriche und Schaum entlang des Laufs baut. Seit dem Befund zu Punkt 50
  hält er die Übergänge der Gürtel-Kopplung in SIM-Jahren: neue Arme wachsen
  ein (`RiverChannel.born`, das Geburtsjahr je Knoten, das nur der Render
  liest; dazu bisher unsichtbare Strecken, die die Kopplung sichtbar macht),
  verlassene versiegen als eingefrorener Vor-Kopplungs-Stand
  (`WaterRender.ribbonGrowYears`/`ribbonGhostYears`, Wächter:
  `SimCoreTests/TimelapseTransitionTests.swift`),
- `RiverCorridor` (Look E, Issue #239): Ufer und Bett UNTER den Fluss-Bändern
  als eigenes Mesh (`RibbonMesh.corridor`, Frame-Schlüssel `corridor_*`, dazu
  je Band-Vertex `ribbon_profile` = `CUSTOM1`), gebaut in `emitRibbon` aus
  derselben Breite und Wasserfläche wie das Band: Querprofil mit Fuß und
  Uferkante auf dem Gelände, Böschung (Prallhang steil, Gleithang flach mit
  Kiesbank), Bett aus Breite und Riffel (`CorridorProfile`). Das Gelände wird
  NICHT abgesenkt: Korridor (`corridor.gdshader`) und Band schreiben als Tiefe
  die ihres Strahls auf dem Deckel (`lid`, höchste Geländehöhe im Querschnitt,
  gekappt auf Wasserspiegel + `CorridorProfile.lidMaxAboveWater`: in Schluchten
  verdeckt die Wand den Korridor, statt dass er vor den Grat gezogen wird;
  die Projektion steht allein in `corridor_lid.gdshaderinc`, die auch die
  Gischt einbindet), Licht über `LIGHT_VERTEX` am Deckel
  (`corridor_common.gdshaderinc`, dort auch die Mindestbreite in der Totalen). Tiefe schreibt nur das trockene Ufer;
  das Bett unter Wasser zeichnet `corridor_wet.gdshader` ohne Tiefe, das Band
  deckt es mit der gemeinsamen Deckkraft-Rampe und endet an der Uferlinie des
  Korridors (`WaterRender.corridorShore*`, Register `water_corridor_shore*`;
  Befunde und Bilder: `docs/look/river-fixes/README.md`). Die sichtbare
  Geländehöhe am Ufer fragt
  der Korridor nur über `BankSurface` (Naht zur verfeinerten Fläche aus #238).
  Godot-Seite: `game/scripts/RiverCorridor.gd`. Wächter:
  `SimCoreTests/RiverCorridorTests.swift` (Bett unter der Uferkante, Wasser nie
  über dem Ufer, kein Korridor über dem Deckel, Deckel nah am Wasser, Gelände
  durch das Wasser selten (Schluchtsohle, die Höhe ist ungebunden), Flussmitte
  (Thalweg) höchstens in 0,2 % der Querschnitte, Fuß auf dem Gelände) und
  `tests/river_ribbons.gd` (Marshalling),
- `RiverSpray` (Issue #293): Gischt-Quellen an Stufen und Kaskaden der
  Fluss-Bänder, aus dem fertigen Band-Mesh gewählt (Wasserspiegel der
  Bandmitte fällt über `SprayRender.dropReachCells` um mindestens
  `dropMin`, nur auf Land, Rate ∝ Bandbreite² ∝ Abfluss), Frame-Schlüssel
  `spray`. Godot-Seite: `game/scripts/RiverSpray.gd`, EIN MultiMesh mit
  einem Partikel je Instanz, die Bahn (Wurf, Fall, Aufquellen) rechnet
  `shaders/spray.gdshader` aus der Zeit; in Forward+ und Compatibility
  gleich, in der Totale ausgeblendet (`SprayRender.fadeNear/Far`). Tiefe wie
  das Band auf dem Deckel (`SprayEmitter.lid`, je Partikel um den
  Deckel-Abstand der Kante über ihm), sonst schneidet das Gelände, über dem
  das Band nur dank Deckel liegt, die Gischt zackig ab. Wächter:
  `SimCoreTests/RiverSprayTests.swift` und `tests/river_spray.gd`,
- `TerrainColorRenderer`: Makrofarbe + Materialgewichte für Biom, Fels,
  Schnee/Eis und Lithologie plus Bodenbedeckung (Schutthalde, blankes
  Gletschereis, Rohboden, Talboden-Wiese, Issue #174 D) in einem gemeinsamen
  Pass,
- `WaterProtectMask`: Schutzmaske für Kronendach und Render-Verschiebung
  (Issue #154): zuletzt ausgeliefertes Rasterwasser plus `bandCoverage` plus
  Saum (`WaterRender.protectSeamCells`), zustandslos; `RenderState` verwirft
  sie bei jedem Wasser-Upload und Band-Bau (Wächter:
  `SimCoreTests/WaterProtectMaskTests.swift`). Fürs Kronendach liefert
  `WaterProtectMask.canopyGuard` Sperre und Abstandskarte: um Bänder (bis
  zur äußersten verrauschten Wasserlinie,
  `RiverRibbonRenderer.bandVisibleCoverage`) und Seen nur
  `CanopyRender.waterSeamCells` Saum, um Raster-Zubringer und nasse Wiese
  der volle Saum der Schutzmaske; der Galeriewald misst nur Bänder und
  Seen (Wächter: `CanopyTests`, u. a. gegen die gemalte Wasserfläche),
- `ForestCanopyMask`: Waldmaske des Kronendachs (Issue #152): Vegetation mit
  Lichtungs-Rauschen, ohne Wände, Schnee/Eis, Ufersaum und Schutzmaske,
  zustandslos; `RenderState` verwirft sie mit der Schutzmaske und dem
  Material-Cache und hält ihr Gedächtnis in Sim-Jahren (#167,
  `ForestCanopyMask.regrow`: Wald weicht Wasser sofort, wächst über
  `CanopyRender.regrowYears` nach, in Wassernähe (Auwald) über
  `CanopyRender.riparianRegrowYears`; Wächter: `SimCoreTests/CanopyTests.swift`).
  Entlang von Flussbändern und Seen steht ein lückiger Galeriewald
  (`CanopyRender.riparian*`, Look-Hill-Climber Nr. 12–14), der Grundwald
  hält weiter die volle Schutzmaske ein,
- `CoastMaterial`, `WetMeadow`, `SedimentPlume` (Issue #174, Paket C):
  Strand und Felsküste (Sand im A-Kanal der Makrofarbe, Fels in den
  Materialgewichten), je KÜSTENPUNKT aus dem Zusammenhang statt aus Höhe und
  lokaler Steigung (die hält `wavePass` überall gleich, §E): Rückland-Relief,
  Offenheit (Stellvertreter für Wellenenergie), Mündungs-Zufuhr und Rauschen
  entlang der Küste ergeben Strandbreite (0…4 Zellen,
  `WaterRender.beachMaxWidthCells`), die Kliffhöhe direkt
  hinter der Küste (3 Zellen) den Steilküsten-Anteil; jede Saumzelle erbt beide
  von ihrer Küstenzelle, Sand als Vereinigung runder Säume, Fels nur auf der
  Kliffwand (eigene Steigung), nie auf der Terrasse davor. Über dem Gerinne
  einer Mündung liegt kein Sand (`clearRiverBeds`), Delta-Inseln und
  -Ebenen tragen nur einen schmalen Sandrand (Issue #174, Punkt 26). Nasse Wiese statt kleiner
  Raster-Tümpel (Maske aus `WaterFieldRenderer.wetMeadow`, wirkt auf Material
  und Schutzmaske). Sedimentfahnen im Meer: nur die großen Flüsse
  (`plumeMinDischargeCells`), als fertige Dichte je Meereszelle (küstennaher
  Pfad ab der Mündung, Band `plumeBandCells`, klingt mit der Pfadlänge ab,
  Frame-Schlüssel `plume`); `ocean.gdshader` liest sie mit EINER Abfrage auf
  niedriger Mip-Stufe (`oceanPlumeLod` höchstens 4, die Kette ist bei n = 720
  nur bis dort gleichmäßig).
  Kalibrierung in `WaterRender` (Messreihe `docs/river-coast-render-measurements.md`;
  Wächter: `SimCoreTests/CoastMaterialTests.swift` und `SedimentPlumeTests.swift`),
- `BarMaterial`: Material des Mäandergürtels (Issue #174 C2): Sand nur auf
  der jungen Bank am Gerinne (`Terrain.barAge` UND Abstand zur aktuellen
  Zentrumslinie in Kanalbreiten), dahinter Pionier-Grün, Scroll-Rippen als
  leise Bewuchs-Bänder über den Isolinien des Bankalters,
  Ried und Vegetationsbogen der Altarme; zustandslos, `RenderState` cacht es
  mit dem Material und gibt dasselbe Feld an `TerrainColorRenderer` (Sand im
  A-Kanal der Makrofarbe, geteilt mit dem Strand: `max(Strand, Bank)`) und
  `WaterProtectMask` (Kalibrierung:
  `WaterRender` § Mäandergürtel im Render; Wächter:
  `SimCoreTests/BarMaterialTests.swift`),
- `TerrainDiagnostics`: Kennzahlen und Δ-Karte; die Kennzahlen reisen als
  Dictionary Name → Wert (`SimNode.debugTerrainStats`), `Main.gd` liest nach
  Namen (Wächter: `SimCoreTests/DiagStatsContractTests.swift`),
- `RenderSupport.swift`: was mehrere brauchen (`parallelChunks`,
  `openWaterSurface`, `mouthPath`, Band-Halbbreite): die beiden Wasser-Pfade
  müssen sich über die Uferlinie und die Mündung exakt einig sein.
- `WorldSession` (Issue #212): die Welt-Sitzung hinter `SimNode`. Besitzt
  `Terrain`, `RenderState` und `BackgroundJob`; die Welt verlässt sie nie.
  Jeder Zugriff wartet einen laufenden Hintergrund-Schritt ab, jede
  Weltänderung (`generate`, `step`, `beginStep`, `sculpt`, `brush`,
  `recomputeFlow`, `load`) meldet ihre `TerrainChange` (`.replaced`/
  `.advanced`/`.edited`). Generisch über die Verpackung des Frames
  (`WorldSession<Packed>`, in Godot das Frame-Dictionary), damit
  godot-frei. Seit Issue #214 reicht die Sitzung keine Render-Einzelschritte
  mehr nach außen: Der Frame (`renderFrame`/`beginStep`) ist der einzige
  Weg, dazu Diagnose, `deferWaterTail` und `renderGrid`. Wächter:
  `SimCoreTests/WorldSessionTests.swift`.
- `WorldField`: Feldliste und Lesezugriff für Abnehmer ohne Godot. Die
  Rust-Brücke `experiments/river-renderer/simbridge` (C-ABI über
  `WorldSession<Void>`, Schritt ohne Frame) liest damit dieselben Felder wie
  `simexport`; ein neues Inventarfeld ist automatisch dabei (Wächter:
  `experiments/river-renderer/crates/simbridge/tests/world.rs`, in CI im Job `rust-sim`).
- `BackgroundJob`: höchstens EIN Hintergrund-Job mit einem Ergebnis-Platz,
  die ganze Nebenläufigkeit des Zeitraffers (`WorldSession.beginStep`). Ein
  Besitzer-Thread; `isReady` blockiert nie, `wait`/`take` zählen ihre
  Wartezeit (Messgröße „Hauptthread wartet"). Godot-frei, damit der Vertrag
  headless prüfbar bleibt (Wächter: `SimCoreTests/BackgroundJobTests.swift`).

Die Werkzeug-Modi (`BrushTool`) liegen seit Issue #79 in SimCore (s. dort);
`SimNode.brush` bleibt der dünne Adapter. Ebenso die feste Pass-Reihenfolge nach
einem Pinselstrich (Abfluss → Seespiegel → Klima mit `dt = 0` → Höhenbänder):
sie stand bis #93 in der Brücke und liegt jetzt bei ihrem Besitzer als
`Terrain.recomputeFlowAfterEdit()` (Wächter: `SimCoreTests/TerrainAPITests.swift`,
bit-gleich zu den vier Aufrufen von Hand).

Nur `BrushTool` bleibt neben `SimNode`, weil es Terrain-Operationen aus der
Godot-Werkzeugtabelle routet (Wächter: `SimCoreTests/ToolContractTests.swift`).
Die KALIBRIER-Zahlen bleiben in `SimCore` (`WaterRender`, `RenderContract`);
Verhaltens-XCTests führen die Renderer direkt aus. Quelltext-Vergleiche bleiben
für die nicht ausführbaren Shader- und `Main.gd`-Verträge.

### SimCore-Aufbau

`Terrain.swift` (~7500 Zeilen) ist absichtlich **eine** Datei: Klima, Vegetation,
Tektonik, Küste, Braiding, Auslass-Inzision sind Pässe auf denselben Grids und ihre
**Reihenfolge pro Zeitschritt muss zusammen lesbar sein**. Die Reihenfolge in `step()`
ist LEM-Konvention und nicht beliebig. Hier vollständig, weil jeder nachgerüstete
Prozess sich an einer begründeten Stelle einhängt:

```
applyUplift (abklingende Hebung + Relief-Servo als Untergrenze)
→ regenerateDisturbed (Störungs-Regeneration nach Pinselstrich, #26)
→ updateLithology (Gesteinsfeld auf die frische Höhe nachziehen)
→ computeFlow: computeRain (+ updateRainWeight/updateRunoffWeight → flowWeight)
  → priorityFlood → D8-Empfänger/area → capEndorheicBasins → computeMFDArea
→ relaxWaterLevel (Darstellungs-Seespiegel) → updateSaltCrust (Playa-Kruste)
→ Gletscher (updateIce: Firn→Eis mit Lawinen-Abgang des Firns von Steilflanken,
  Eisfluss, glaziale Erosion, Moränen)
→ Mäander (migrateMeander + meanderStamp; mit `meanderBelt`, Produktion:
  meanderBeltStep — zuerst die Kopplung an das frische D8-Netz
  (coupleBeltToDrainage, #187, im festen Takt `meanderBeltCouplingYears`
  am Schrittanfang), dann Migration und Gürtel-Stempel je Lauf
  sub-getaktet, #174; Läufe mit getrennten Fenstern parallel, überlappende
  in ihrer Reihenfolge, bit-identisch: parallelBeltRuns)
──── ab hier der Produktionszweig `hydraulicEnabled` ────
→ outletIncision → channelCarve (separat über channelTargetDepth abschaltbar)
→ fillLakes (geparkt, `basinFill = false`) → fillShallowPonds
→ braidPass → Droplet-Erosion (Hydraulic.erode) + Stream-Map-EWMA
→ deltaDeposit (Mündungsbarren: Einzugsgebiet × mittlerer Abtrag von
  outletIncision + channelCarve dieses Schritts, Höhensummen davor/danach, #174)
→ Hangdiffusion (sub-getaktet) → wavePass (sub-getaktet)
────────────────────────────────────────────────────────
→ zweite Hälfte der Gürtel-Profil-Relaxation (belt.finishProfile, mit
  `meanderBeltSymmetricStamp`; die erste Hälfte steckt in den Migrations-
  Teilschritten oben, #174)
→ Klima-Vertikale (updateClimate: Temperatur + Schneebilanz) → updateVegetation
```

Der eingerahmte Block ist der `hydraulicEnabled`-Zweig; der Testpfad
(`hydraulicEnabled = false`, die isolierten Mäander-Kopplungstests, s.
§ Konfiguration) fährt an dieser Stelle stattdessen `transportLimited` und danach
`diffusionPass`/`wavePass` verschränkt. Alles vor und nach dem Block läuft in
BEIDEN Zweigen.

Die Klima-Vertikale (Issue #33) steht **direkt vor** der Vegetation und damit am
Schrittende: die Temperatur liest die FINALEN Höhen des Schritts, und
`updateVegetation` leitet über `updateHeightBands` die Schneegrenze aus dem
frischen Schneefeld ab.

Seit Issue #36 koppelt das Klima über **einen** Weg in die Erosion: die
Schmelze speist das Abfluss-Gewicht (`Terrain.flowWeight` = Regen + Ablation,
gebaut in `updateRunoffWeight` am Ende von `computeRain`, also innerhalb von
`computeFlow`, aus dem Schneefeld vom Schrittende davor). Begründung bei
`SimConfig.climateEnabled` und
`SimConfig.meltRunoffEnabled`.

Der **Gletscher** (Issue #35, `updateIce`) ist der zweite Weg und bringt sein
eigenes Erosionsgesetz mit (Flux-Modell `E = K·q^m·S`, nicht Stream-Power auf
`area`). Er steht **nach dem Abflussfeld und vor jeder fluvialen
Höhenänderung**, weil seine Maske `Terrain.underIce` den fluvialen Abtrag
gatet. Seit Issue #96 schreibt JEDE Bett-Bewegung über den EINEN Funnel
und trägt damit das Gate automatisch: Mäander-Carve und -Ufer, Altarme,
Braid-Fracht, Pfützen-Verlandung (`fillShallowPonds`,
Issue #272), im Testpfad `transportLimited`, die
Auslass-Inzision (Ziel-Fassung `erodeCellTo`, setzt die Zielhöhe exakt —
der Rundtrip `h − (h − hNew)` wäre nicht bit-gleich), die Tropfenschleife
(direkt über die Bed-Regel, mit ihrer STÄRKEREN Maske aus Eis ∪ Gürtelbett,
`beltDropletGate`) und der Pinsel samt Nachzug (`applyDelta`/
`applyRegenDelta`). Regel und Gate stehen nur EINMAL, in
`Terrain.Bed.erode/deposit` (Issue #81/#96); die Property-Fassung ist ein
dünner Adapter darauf. Wer die Regel ändert, ändert genau diese eine Stelle
(Wächter: `SimCoreTests/BedFunnel.swift` — deckt seit #96 alle Schreiber ab,
nicht nur die Funnel-Aufruf-Weise, Messung: `docs/perf-measurements.md`
§I und §K). Vergletscherte Zellen rührt damit kein fluvialer Pass und kein
Pinsel an; die zwei begründeten Ausnahmen, die bewusst auch auf
vergletscherten Zellen laufen — Hangdiffusion und Brandung (keine fluvialen
Pässe, s. `docs/glacier-measurements.md` §I.1) — sind am Funnel benannt.
Wie `isChannel` gilt: **leeres Feld heißt aus**,
und ohne Eis wird es auch geleert; eine eisfreie Welt rechnet damit
bit-identisch zum Stand vor #35. Das Eis liegt **nicht** in `h` (eigene
Auflage über dem Bett), die Entwässerung läuft also unverändert auf dem Bett.
Kalibrier-Logbuch: `SimConfig.iceEnabled` ff., Messreihe
`docs/glacier-measurements.md`.

**Alle drei Abfluss-Konsumenten lesen `flowWeight`** und nie `rain`/`rainWeight`
direkt: `seedFlowAccumulator` (D8 UND MFD) und die Tropfen-Startpunkte in
`Hydraulic.erode`. Wer einen vierten Konsumenten hinzufügt, nimmt dieselbe
Quelle; die Kalibrierung hängt daran, dass Σ Gewicht über Land = Zahl der
Landzellen bleibt (`docs/melt-runoff-measurements.md` §D).

Ausgelagert sind nur Dinge mit eigener Datenstruktur: `Hydraulic.swift` (Droplet-Erosion,
Stream-Map, Pool-Kopplung), `Meander.swift` (Lagrange-Zentrumslinie, Migration, Cutoff),
`ErosionFilter.swift` (runevision-Pre-Erosion, **MPL-2.0**, siehe `NOTICE`),
`Landform.swift` (`RangeSkeleton`: Kammachse, Seitenäste und Täler der Generierung
als Polylinien, Issue #174),
`HeightBands.swift` (Perzentil-Höhenbänder, Issue #4), `WorldSnapshot.swift`
(Speicherformat, Issue #8; das Zustands-INVENTAR `TerrainState` steht dagegen am
Ende von `Terrain.swift`), `Profile.swift` (`SimProfile`, die Pass-Marken des
Mess-Harness), `Noise.swift`, `MinHeap.swift` — plus eine benannte Ausnahme ohne
eigene Datenstruktur: `BrushTool.swift` (Werkzeug-Modi des Pinsels, seit #79 hier
statt in der Extension, weil der Typ nur an `Terrain` hängt und so headless
ausführbar ist; Vertrag mit der Werkzeug-Tabelle in `Main.gd`, Wächter:
`SimCoreTests/ToolContractTests.swift` mit Verhaltens-Tests je Modus).

Größenordnung zur Orientierung (Stand Okt 2026, gerundet; wer eine Datei teilt
oder zusammenlegt, zieht die Zahl mit): `Terrain.swift` ~7500 Zeilen,
`Config.swift` ~2150, `WaterRender.swift` ~1700, `Meander.swift` ~1200,
`WorldSnapshot.swift` ~900, `Hydraulic.swift` ~400, der Rest dreistellig oder
kleiner. Auf der anderen Seite der Brücke: `game/scripts/Main.gd` ~2600 Zeilen,
`SimRender` ~5500 Zeilen und die eigentliche GDExtension nur noch
`SimNode.swift` mit ~550 Zeilen; `BrushTool` liegt seit #79 in `SimCore`.

Sieben Dateien im Target `SimCore` sind bewusst **Render**-Ableitungen ohne
Sim-Zustand; sie bilden den gemeinsamen Vertrag für `SimRender`, Godot und
Shader: `Strahler.swift` (Rang-Hierarchie der Ribbons, Issue #31),
`WaterRender.swift` (Kalibrier-Paarungen des Wasserfelds:
Komponenten-Fade ↔ Shader-Smoothstep ↔ Altarm-Stempel, Issue #32; seit #34 auch
die Übergabe Band ↔ Raster: `deltaFrontDepth == lakeRawWetDepth`,
`mouthOverlapCells`, Typ-Kanal der Bänder) und `RenderContract.swift`
(Issue #51: `heightScale`, `riverLift`, `defaultSeed`), dazu `ReliefRender.swift`
(Issue #153: Rinnenskala, Gratschärfung, Kodierung der Backtextur) und
`CanopyRender.swift` (Issue #152: Schwellen der Waldmaske, Kronengröße und
Dachhöhe) sowie `MaterialRender.swift` (Issue #174 D: Fels auf steil-konvex,
Schutthalden, Firn/Eis, Rohboden, Talboden; Klüftung, Spalten, Moränen) und
`SprayRender.swift` (Issue #293: Stufen-Schwellen und Flug der Gischt). Alle
Werte davon, die GDScript oder ein Shader braucht, reisen über das EINE
Kalibrier-Register (s. u.). Alle sieben sind aus
`SimCoreTests` gepinnt; Werte dort ändern heißt `SimRender`, Shader und
gegebenenfalls `SimNode`/`Main.gd` mitziehen (der Test sagt, wo).

Seit **Issue #51** liegt die Render-Kalibrierung VOLLSTÄNDIG in diesem Vertrag:
auch Kanalbreiten (`ribbonHalfWidthCells`, Altarm- und Delta-Breiten),
Verbreiterung (`widenThresholds`, `widenFalloff`, `widenBarTolerance`),
Track-Maske (`trackMask`/`corridorMask`) und die Abfluss-Abstufung
(`streamIntensity`, Legacy-`stamp*`) sowie die gemeinsame Wasser-OPTIK aller
drei Wasser-Shader (Fresnel, Rauheit/Specular; den Himmel spiegelt Godot
selbst, der Wasserkörper tritt mit Fresnel zurück, seit #174 ohne Himmelsfarbe
in der Albedo; Seicht/Tief-Farbe und Strömungs-Schimmer nur Binnenwasser) und die Ozean-Werte
`ocean*` (Schelf-Tiefenfarbe, Brandung, Rausch-Wellen, Issue #155).
Seit **Issue #92** stehen die Wasser-Werte nicht mehr als gepinnte Kopien im
Shader, sondern reisen als `water_*`-Uniforms über die Brücke (Expand #91,
Contract #92). Seit **Issue #213** nehmen ALLE Werte, die die Godot-Seite
braucht, denselben Weg: das **Kalibrier-Register**
`SimRender.CalibrationRegistry` vergibt Namen in Gruppen (`water`,
`water_contract`, `relief`, `canopy`, `material`, `spray`, `contract`), die Zahlen
bleiben in `WaterRender`, `ReliefRender`, `CanopyRender`, `MaterialRender`,
`SprayRender` und `RenderContract`. Die Brücke hat dafür EIN Callable
(`SimNode.calibration(group)` → Dictionary Name → Wert), `Main.gd` EINE
Funktion zum Lesen (`Main.calibration`) und EINE zum Anwenden auf Materialien
(`Main.apply_calibration`). Uniform-Gruppen tragen ihren Gruppen-Präfix und
setzen gleichnamige Shader-Uniforms, die die Shader default-frei deklarieren
(ein Literal-Default wäre wieder eine Kopie); Vertragsgruppen sind Zahlen, die
GDScript selbst braucht: `water_contract` für die Godot-Wasser-Wächter
(`water_geometry.gd`, `river_ribbons.gd`), `contract` für Überhöhung
(`heightScale`, in `Main.gd` als `hscale`) und Band-Anhebung (`riverLift`).
Eine neue Gruppe kostet einen Register-Abschnitt und eine Spiegel-Zeile,
keine neue Brücke. Wächter: `CalibrationRegistryTests` (der EINE
Name-Wert-Spiegel über alle Gruppen, Präfixe, default-freie Deklarationen,
nichts am Register vorbei, Brücke, `Main.gd`), `WaterUniformsTests` und
`ReliefUniformsTests` (welcher Shader welche Uniform liest),
`WaterRenderTests` (Kalibrier-Paarungen headless; an Quelltext nur noch
STRUKTUR: welche Shader-Stelle welche Uniform liest), `WaterRendererTests`
(führen `SimRender` aus) und End-to-End `game/tests/water_uniforms.gd`,
`relief.gd`, `canopy.gd` (jede deklarierte Uniform wird gesetzt).
`RenderContractTests` hält die verbleibenden Verträge zu `Main.gd`, Shader und
`SimNode`; auch `hscale` im Terrain-Shader ist seit #269 default-frei (die
Editor-Vorschau ohne SimNode zeigt damit bewusst ein flaches Terrain).
Gemeinsame Quelltext-Helfer (Issue #83):
`Tests/SimCoreTests/RepoSource.swift` (Dateizugriff) und `SourceProbe.swift`
(DER eine Lexer + Abfragen aller Text-Wächter; gematcht wird auf der
Code-Sicht, eine auskommentierte Zeile der Gegenseite erfüllt keinen
Vertrag). Die frühere Regel „Zahlen im Shader in Swift-Schreibweise notieren"
trug nur die mit #92 entfallenen Zahl-Wächter; sie gilt nur noch für die
wenigen per `glsl(_:)` gepinnten Literale (verbliebene `Main.gd`-Konstanten
wie `RIBBON_FADE_SECONDS` — Begründung am Helfer).

**Binnenwasser rendert auf ZWEI Wegen, mit einer scharfen Grenze dazwischen**
(Issue #34, Messprotokoll `docs/geometry-water-measurements.md`): die
Band-Geometrie (`RiverRibbonRenderer`) malt Mäander-Hauptläufe, Delta-Fächer und
Altarme, das Raster-Feld (`WaterFieldRenderer` + `terrain.gdshader`) die
dendritischen Zubringer und Seen. Die Grenze ist die Wassersäule
`WaterRender.lakeRawWetDepth`: darunter malt nur die Geometrie, darüber nur das
Raster. Wer eine der beiden Seiten verschiebt, bekommt entweder einen Spalt oder
doppeltes Wasser; das prüft `WaterRendererTests` headless gegen den echten
Renderer, auf den Kalibrierwelten und auf der Welt der Brücke
(`testProductionWorldRibbonsHoldGeometryAndHandover`: `SimConfig.production`,
Seed, Einlauf und Jahre der früheren Godot-Läufe). Die Godot-Wächter
`game/tests/water_geometry.gd` und `river_ribbons.gd` prüfen seit Issue #258
nur noch, was über die Brücke kommt (Puffer vollständig und stimmig,
Typ-Kanal, Rang, Dirty-Vertrag); sie rechnen keine Renderer-Logik in GDScript
nach. Wer eine Geometrie-Prüfung braucht,
schreibt sie als Swift-Test gegen `RiverRibbonRenderer`.

Das offene Meer ist eine dritte, rein visuelle Fläche (`ocean.gdshader`). Sie
teilt Fresnel, Spiegelung und Glanz mit beiden Binnenwasser-Pfaden,
färbt aber seit Issue #155 nach der Wassertiefe über dem Sim-Schelf
(`WaterRender.ocean*`, Rausch-Wellen ohne Sinus-Streifen, Brandungssaum) und
bleibt opak:
sonst scheint bei flacher Kamera die rechteckige Unterseite des Terrain-
Heightfields durch. Innerhalb des Terrain-Quadrats schneidet dieselbe
`height_tex` alle Landzellen aus der Meeresfläche; ihr Meshrand liegt hinter
`Camera3D.far`.

Zwei Drainage-Netze mit strikt getrennten Rollen: **D8/`area`** speist die Erosion
(kalibriert, implizit stabil), **MFD/`areaMFD`** (Freeman/Quinn) speist **nur** Render
und Braiding. Diese Trennung nicht aufweichen. (Eine dokumentierte Ausnahme in der
Gegenrichtung: die **Strahler-Ordnung** für die Ribbon-Render-Hierarchie, Issue #31,
läuft auf D8, sie braucht den Empfänger-*Baum*, den MFD als Mehrfach-Verteilung
nicht hat.)

### Konfiguration

`SimConfig` in `SimCore/Sources/SimCore/Config.swift` ist der **eine** Konfigurations-
Wert, den ein `Terrain` bekommt, und trägt die große Mehrheit der Stellschrauben
direkt, jede mit ausführlicher Begründung inkl. verworfener Werte und Messwerten.
Beim Ändern eines Werts den Kommentar mitpflegen; er ist das Kalibrier-Logbuch.

Zwei Gruppen sind bewusst NICHT in `Config.swift` deklariert, sondern neben ihrem
Code; sie hängen als Feld in `SimConfig` und reisen damit vollständig im
Spielstand mit (`Codable`):

- `HydraulicParams` (`Hydraulic.swift`): die Tropfen-Parameter, erreichbar als
  `cfg.hydraulic`. `Config.swift` überschreibt davon nur, was hier anders
  kalibriert ist (derzeit `inertia = 0.10`); der Rest steht kommentiert an der
  Struktur. Wer einen Tropfen-Wert sucht, sucht in `Hydraulic.swift`.
- `ErosionFilter.Params` (`ErosionFilter.swift`): die Pre-Erosion bei der
  Generierung, erreichbar als `cfg.preErodeParams`, unverändert übernommen. Sie
  liegt beim Portierten-Code, weil ihre Werte gegen das GLSL-Original stehen
  (`docs/references/runevision-erosion/`, MPL-2.0). `Codable` und `Equatable`
  sind synthetisiert; nur die drei GLSL-Vektor-Gruppen (`Rounding`, `Onset`,
  `AssumedSlope`) kodieren sich in `WorldSnapshot.swift` als Array fester
  Länge, damit das Dateiformat der früheren Tupel bleibt (Issue #266).

KEINE Stellschrauben in diesem Sinn sind dagegen `WaterRender` und
`RenderContract`: das sind Render-KALIBRIERUNGEN mit Verhaltenswächtern in
`SimRenderTests`/`WaterRendererTests` und Quelltext-Wächtern über Shader,
`Main.gd` sowie das verbleibende Marshalling (s. o.), keine Physik-Regler; sie
hängen nicht an `SimConfig`.

Drei Konfigurations-Ebenen, die absichtlich auseinanderlaufen:
- `SimConfig()`-Defaults = kalibrierte Produktions-Physik.
- `SimConfig.production` (Config.swift) schaltet zusätzlich Performance-Optionen
  an. Es ist der EINE benannte Wert dafür (Issue #97): Brücke, Mess-Harness und
  die produktionsnahen Tests lesen ihn, keine Stelle setzt die Schalter mehr von
  Hand (Wächter: `RenderContractTests.testBridgeReadsTheOneProductionConfig` über
  den Brücken-Quelltext). Dazu gehört `SimConfig.productionSettleYears` — der
  Einlauf der Generierung, den nur der Produktionspfad fährt.
  `meanderSpatialCutoffIndex` ist verhaltensneutral (Wächter:
  `testSpatialCutoffIndexMatchesReferenceOrder`). `hydraulicSkipWaterSpawns`
  ist es NICHT: der Schalter verwirft Ozean-Start-Tropfen ganz, schon der
  Spin-up der Generierung erzeugt damit eine andere — statistisch
  gleichwertige — Welt-Realisierung (gemessen und in beide Richtungen gepinnt:
  `SimCoreTests/PerfFlagAB.swift`, Issue #90). Produktions- und
  Core-Default-Welten sind deshalb nicht bit-vergleichbar.
- Testkonfigs (`meanderCfg()` in `SimCoreTests.swift`) **pinnen alte Werte**, damit
  Kopplungs-Mechanik und Produktions-Kalibrierung entkoppelt bleiben. Nicht
  „aufräumend" an die Produktionswerte angleichen. Dasselbe gilt für die
  Großform: Mechanik-Wächter, deren Testaufbau Becken, Playas oder Schlingen der
  alten Seed-1337-Welt braucht, pinnen `rangeLandform` über
  `calibrationRangeLandform` (`TestCalibration.swift`, Issue #174).

## Arbeitsweise in diesem Projekt

- **Erst headless messen, dann schrauben.** Visuelle Hypothesen waren hier mehrfach
  falsch. Kennzahlen über die Zeit loggen (Relief, Ruggedness, See-Anteil, meanLand,
  Churn); Baseline-Beispiele in `docs/river-baseline-metrics.md`.
- **Jede Performance-Behauptung MUSS gemessen sein.** Ein Perf-Commit oder -PR
  ohne Vorher/Nachher-Zahlen wird nicht gemergt: Median über interleaved A/B
  (alt und neu abwechselnd, nicht nacheinander), auf realistischer Eingabe
  (Produktions-Config, gealterte Welt), mit Maschine, Wiederholungen und
  Anteil am Frame bzw. Sim-Schritt. Bit-Identität gehört dazu (`simperf --hash`
  bzw. Ausgabe alt == neu). „Spart Speicherzugriffe" oder „früher Abbruch" ist
  keine Messung: der verzweigungsreiche Early-Exit aus PR #169 war gemessen
  42–61 % LANGSAMER, weil er die Vektorisierung der alten Schleife brach.
  Ergebnisse gehören in den PR und, wenn bleibend, nach
  `docs/perf-measurements.md`.
- **Kalibrier-Kaskade:** Änderungen am Droplet-Pfad verschieben die Braiding-Kalibrierung;
  Rinnen-Textur bricht Formeln, die die Per-Zell-Steigung als „Hang" lesen (Regen,
  Vegetation, Biom-Farbe brauchen Makro-Steigung über ±2 Zellen). Diese
  Makro-Steigung hat seit Issue #50 genau EINE Quelle: `Terrain.macroSlope`;
  wer sie erneut lokal ausrechnet, baut die Kaskade wieder ein.
- **`n` und `world` nur ZUSAMMEN ändern**, sonst ändert sich `cellSize` und alle
  per-Zell-Kalibrierungen (Braid-Gates, Droplet-Dichte, kappa-Skalierung) brechen.
- **Determinismus ist eine getestete Invariante (pro Maschine).** Gleicher Seed →
  bit-gleiches Ergebnis; Parallelisierung (`Terrain.parallel`, `parallelChunks` in
  `SimNode.swift`) nur über disjunkte Index-Bereiche, bit-identisch zur
  sequenziellen Schleife. Plattformübergreifend gilt Bit-Gleichheit NICHT
  (System-libm) und wird nicht getestet. Sim-Zustand deshalb nur auf der CPU;
  GPU-Floats sind nicht bit-kompatibel (Rundung/FMA/Reassoziation treiberabhängig),
  Shader/Compute nur für Render-Ableitungen, s. `docs/web-tech-refactor-evaluation.md` §5.
- **Framerate-Unabhängigkeit:** Gesamtwirkung eines Passes muss ∝ `dt` sein. Echtzeit-
  Zeitraffer (winziges dt/Frame) und `+10.000 Jahre`-Sprünge müssen dasselbe Ergebnis
  liefern. Die drei Bauformen dafür: Sub-Takten mit fester Teilschritt-Stärke
  (Hangdiffusion, `waveSchedule`), exponentielle Relaxation `1 − e^(−dt/τ)` statt
  linear gedeckelter (`Terrain.relaxFraction`, EINZIGE Quelle dieser Form, gelesen
  von `relaxWaterLevel`, Verlandungen, Vegetation) und Raten-Zähler
  mit Übertrag statt `max(1, …)` (Tropfenzahl, `dropCarry`). Deckel „halbe lokale
  Höhendifferenz" sind ebenfalls Raten (`stepCapFraction`, Halbwertszeit statt τ,
  deshalb bewusst nicht über den Helfer). Wächter:
  `SimCoreTests/DtInvariance.swift` + `SimCoreTests/RelaxationTests.swift`,
  Messreihen `docs/dt-invariance-measurements.md`.
  Zwei **benannte Reste** bleiben bewusst stehen; wer eine dt-Abweichung misst,
  prüft zuerst gegen diese beiden, bevor er einen Fehler vermutet:
  1. **Operator-Splitting-Drift**: das Abflussfeld wird nur EINMAL je Schritt
     bestimmt, die Tropfen laufen `dt·Rate` mal dagegen
     (`docs/dt-invariance-measurements.md` §5). Das ist der Löwenanteil des Rests.
  2. **Der Scour-Deckel in `braidPass`** steht bei festen 0.5 der lokalen
     Höhendifferenz JE SCHRITT und ist bewusst NICHT auf `stepCapFraction`
     umgestellt: Issue #2 hat die DEPOSITIONS-Deckel geradegezogen, dies ist die
     Erosionsseite. Als Rate darf ein 200-Jahr-Schritt 0.75 statt 0.5 ausräumen,
     womit der Braid-Scour die Böden der abflusslosen Becken tiefer gräbt; die
     Playa-Fläche fiel gemessen von >100 auf 35 Zellen und die #11-Wächter
     `testDriedBedIsRenderedAsPlaya`/`testBasinLevelIsRateLimited` kippten
     (`docs/dt-invariance-measurements.md` §6). Die Begründung steht auch am
     Code, direkt über dem Deckel.
- Masse-Erhaltung gilt **nicht** (detachment-limited Stream-Power trägt Material aus);
  die Invariante ist beschränktes Relief / Fließgleichgewicht; Wächter:
  `Tests/SimCoreTests/LongRunCollapse.swift`.
- `ROADMAP.md` ist ein lebendes Dokument (Stand, offene Punkte, geparkter Code wie
  `fillLakes`), bei Änderungen mitziehen.
- Recherche-Belege in `docs/`; `docs/nickmcd-behavior-verification.md` hält je
  Ziel-Verhalten fest, wie es umgesetzt und womit es belegt ist.

## Agent skills

### Issue tracker

Issues leben in den GitHub Issues von `Fruitseller/river-sim` (via `gh`-CLI);
externe PRs sind keine Triage-Oberfläche. Siehe `docs/agents/issue-tracker.md`.

### Triage labels

Die fünf kanonischen Triage-Rollen tragen ihre Standardnamen (`needs-triage`,
`needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`);
`ready-for-agent` und `wontfix` existieren bereits im Repo.
Siehe `docs/agents/triage-labels.md`.

### Domain docs

Single-Context: eine `CONTEXT.md` + `docs/adr/` an der Repo-Wurzel (beides wird
bei Bedarf lazy angelegt, existiert noch nicht). Siehe `docs/agents/domain.md`.
