# CI-Laufzeiten und Laufzeit-Budget (Issue #52)

Was in CI läuft, was es kostet und was zu tun ist, wenn es zu lang wird.
Aufbau der Jobs: `AGENTS.md` §CI, Definition: `.github/workflows/ci.yml`,
für `rust-sim` `.github/workflows/rust-sim.yml`.

## Warum das hier steht

Vor #52 lief in CI nur die SimCore-Suite. Der Godot-Vertrag — GDExtension-Build,
Projekt-Import, Smoke-/Geometrie-/Ribbon-Tests, Build-Stempel-Parität — war eine
Zusage im Review („lokal ausgeführt"). Genau die Fehler, gegen die diese Tests
gebaut wurden (veraltete `.so`, nicht registriertes `SimNode`, gebrochener
Renderpfad-Vertrag), fallen aber erst auf, wenn sie jemand ausführt.

Der Preis dafür ist Laufzeit, und Laufzeit ist ein Budget: eine Suite, deren
Rücklauf man nicht mehr abwartet, wird umgangen. Deshalb ziehen dieselbe Änderung
zwei Richtungen — der Godot-Vertrag kommt dazu, die Mess- und Sweep-Läufe gehen
raus.

## Budget

| Ebene | Deckel | Wirkung bei Überschreitung |
| --- | --- | --- |
| Pflichtsuite, Testzeit der drei Teile zusammen | **15 min** | Suite kürzen (§ Wenn das Budget reißt) |
| Pflichtsuite, je Job `test-teil` | **10 min** | `timeout-minutes: 40` bricht ab; vorher eine Klasse verschieben |
| Godot-Vertrag (`godot-contract`), warmer Cache | **15 min** | `timeout-minutes: 75` bricht ab |
| Godot-Vertrag, Kaltbau | ~30 min Build + Vertrag | — |
| Swift-Brücke für Rust (`rust-sim`), nur bei Treffer im Pfadfilter | **15 min**, auch kalt | `timeout-minutes: 45` bricht ab |

Der Deckel für die Pflichtsuite liegt gut doppelt über dem lokal gemessenen Wert
(6:58), weil der GitHub-Runner langsamer ist als der Messhost und der
Cache-Restore dazukommt.

Die `timeout-minutes` liegen bewusst über dem Budget: sie fangen den *Hänger* ab,
nicht das langsame Wachstum. Das Wachstum fängt dieses Dokument — wer einen
langen Testlauf hinzufügt, misst nach und zieht die Zahlen unten mit.

Alle Jobs laufen parallel. Nur `test` und `rust-sim` warten mit `needs:` auf ihre Teile
(`test-teil` und `hill-climber` bzw. `rust-teil`) und fassen sie in Sekunden zusammen. Ein
CI-Lauf kostet also die Zeit des langsamsten Jobs, nicht die Summe.

## Gemessen

Messmaschine: Linux-Host, **4 Kerne**, Swift 6.3.3, `-c release`, Godot 4.7.1
(dieselbe Binärdatei, die `scripts/fetch-godot.sh` holt — per sha256 gegen den
CI-Download geprüft). Der GitHub-Runner `ubuntu-22.04` hat ebenfalls 4 Kerne; die
Zahlen sind damit übertragbar, aber nicht identisch — Cache-Restore, Toolchain-
Entpacken und langsamere I/O kommen dazu.

> **Offen:** Die Zahlen unten sind alle **lokal** gemessen. Die tatsächlichen
> CI-Zeiten je Job (inkl. Cache-Restore) trägt der erste grüne Lauf von
> `.github/workflows/ci.yml` nach — sie stehen in der Job-Übersicht der
> GitHub-Actions-Oberfläche. Bis dahin gilt: die Budgets oben sind die Zusage,
> die Werte unten die Untergrenze.

### SimCore-Suite (Job `test`)

| Stand | ausgeführt / übersprungen | Testlauf | + Build (warm) |
| --- | --- | --- | --- |
| vor #52 | 211 / 12 | **689 s** (11:29) | 741 s (12:21) |
| nach #52, ohne `RS_MEASURE` | 196 / 29 | **418 s** (6:58) | 443 s (7:23) |

Beide Läufe grün, 0 Fehlschläge. Der Testlauf verliert **271 s (−39 %)**.

Herausgenommen wurden **17 Läufe mit zusammen 270 s** — Tests, die gar nicht rot
werden können: die `…Diagnostic`-Methoden drucken die Tabellen für
`docs/*-measurements.md`. (Zwölf weitere waren schon vorher gegatet, nur unter
drei verschiedenen Schaltern; sie stecken in den „12 übersprungen" der ersten
Zeile.) Die teuersten Einzelposten:

| Test | Laufzeit |
| --- | --- |
| `Glacier.testValleyShapeSeriesDiagnostic` | 55,7 s |
| `Glacier.testGlacialErosionSweepDiagnostic` | 48,1 s |
| `Glacier.testIcePassCostDiagnostic` | 31,3 s |
| `ClimateSnow.testProductionResolutionDiagnostic` | 26,4 s |
| `Glacier.testPeakHeightSeriesDiagnostic` | 24,3 s |
| `Glacier.testIceParameterSweepDiagnostic` | 24,0 s |
| `MeltRunoff.testSnowyIslandScanDiagnostic` | 16,6 s |

Die Pflichtsuite bleibt damit auch nach oben Luft: der teuerste verbliebene Test
ist `DeepPitDiag.testSimulationCreatesNoDeepPits` mit 84 s — ein echter Wächter
(keine tiefen Löcher nach einem langen Lauf), der bleibt.

Drei der herausgenommenen Läufe trugen je **eine** Zusicherung mit. Was davon in
der Pflichtsuite bleibt und was nicht — die Aufstellung ist bewusst genau, weil
„ist ja anderswo gedeckt" der Satz ist, mit dem Abdeckung verschwindet:

- `MeltRunoff.testMeltRunoffMeasurementDiagnostic` und
  `RainWeightedFlow.testRainWeightMeasurementDiagnostic` prüften je
  `landRelief() > 0.10` („Terrain nicht eingeebnet"). **Vollständig gedeckt** von
  `LongRunCollapse.testLongRunDoesNotRunAway`, dort mit `> 0.30` über den vollen
  Horizont statt als Beifang einer Messreihe.
- `RainWeightedFlow.testRainWeightLuvLeeIsSeedRobustDiagnostic` prüfte gepoolt
  über sechs Seeds, dass der gewichtete Abfluss die Drainagedichte Richtung Luv
  verschiebt (Faktor > 1,05). Die **Richtung** bleibt gedeckt, sogar schärfer:
  `testRainWeightedFlowFavorsLuv` (D8) und `testRainWeightedMFDFavorsLuv` (MFD)
  fordern Faktor > 1,10, beide ungegatet. Was die Pflichtsuite verliert, ist die
  **Seed-Robustheit** dieser Richtung — die hing an sechs 20.000-Jahre-Läufen
  und ist mit `RS_MEASURE=1` reproduzierbar. Ein Bruch, den nur der Seed-Schnitt
  zeigt, fällt damit erst bei der nächsten Messreihe auf; das ist der bewusst
  in Kauf genommene Rest.

Das Gate ist ein Schalter für alle: `RS_MEASURE=1`. Vorher waren es drei
(`RS_MEASURE`, `RS_SWEEP`, `RS_EVAP_MEASURE`) plus ein Dutzend ungegateter
Diagnose-Läufe. `MeasurementGateTests` hält die Konvention beidseitig fest
(Details: `SimCore/Tests/SimCoreTests/MeasurementGate.swift`).

Der Schalter prüft auf den **Wert `1`**, nicht auf „gesetzt": ein versehentlich
exportiertes `RS_MEASURE=0` soll die Messläufe nicht wieder in die Pflichtsuite
holen. Der Konventions-Wächter sieht diesen Fall nicht — er prüft nur die
Paarung „`Diagnostic` ↔ `skipUnlessMeasuring()`".

**Nachtrag #93 (Render-Zustand in SimRender):** zehn neue Wächter — acht
`RenderStateTests` plus die beiden `testRecomputeFlowAfterEdit…` in
`TerrainAPITests` — laufen zusammen in **0,3 s** (release, M4-Max-Referenz-Mac);
der teuerste Einzelposten ist `testEveryMutatingEntryLeavesFreshMaterialsBehind`
mit 0,08 s. Kein Budget-Posten. Gegenprobe in CI: der Job `test` lag auf dem
PR-Head bei **6:41 min** (Lauf vom 2026-08-31), weiter klar unter dem
15-min-Budget.

**Nachtrag PR #231 (`braidPass` parallel):** ein neuer Wächter,
`BraidPassTests.testBraidPassMatchesSerialReferenceOnOddGridAndCappedBasin`
(bitgenauer Vergleich gegen die serielle Referenz: ein Welt-Paar n = 193 über
5 Schritte, vier Paare n = 256 über je 4 Schritte, inkrementell statt je
Schritt neu generiert, dazu zwei Paare auf dem Flow-Stand vom Schrittanfang).
Laufzeit **2,0 s** (release, M4-Max-Referenz-Mac), im CI-Image
`swift:6.3.3-jammy` (Docker auf demselben Mac) in derselben Größenordnung. Die
Vorfassung mit je Schritt neu generierten Welten brauchte auf dem Runner 4,2 s.
Kein Budget-Posten.

**Nachtrag #276 (V→U-Wächter ohne 50k-Arm):**
`Glacier.testGlaciatedValleysWidenTowardsU` läuft nur noch bis 30.000 statt
50.000 Jahre (zwei Welten, n = 384). Laufzeit im Median **3,87 s → 2,55 s**
(−1,3 s, −34 %; release, M4-Max-Referenz-Mac, 7 Runden alt/neu abwechselnd,
dabei fremde Agenten-Last auf der Maschine, Load 6…8). Spannen: alt
3,76…4,03 s, neu 2,48…3,51 s. Der Wert bei 30k ist auf beiden Ständen derselbe
(Δb +0,173, n = 57). Auf dem 4-Kern-Runner nicht gemessen. Kein Budget-Posten;
der Arm ging, weil seine Schranke nichts mehr prüfte (`docs/glacier-measurements.md`
§M „Der Mechanik-Wächter bei 50k“).

**Nachtrag #279 (Braiding-Wächter als Gabel):**
`RiverDynamicsTests.testBraidingBuildsBars` misst je Seed drei Gabeln à
16 Schritte statt zwei getrennte 30k-Läufe zu vergleichen. Laufzeit im Median
**12,9 s → 21,3 s** (+8,4 s, +65 %; release, M4-Max-Referenz-Mac, 4 Runden
alt/neu abwechselnd, dabei fremde Agenten-Last, Load 2…6). Spannen: alt
12,5…13,7 s, neu 20,2…22,7 s. Auf dem Runner brauchte die alte Fassung 27,1 s
(Lauf auf `main` vom 2026-12-19); mit demselben Faktor waren dort rund 45 s zu
erwarten. Gemessen im `test`-Job von PR #331 (Run 50431141223): 37,8 s, also
etwa +11 s; die ganze Pflichtsuite lief dort 651,6 s (719 Tests). Das ist ein
Budget-Posten innerhalb der 15 min. Den
Preis zahlt der Wächter dafür, dass er unter Produktionsphysik (mit #11 und
#12) trennt, statt auf einer Seed-Mehrheit zu stehen, die in jeder dritten
Realisierung reißt (`docs/endorheic-evaporation-measurements.md` §F). Die
Gegenprobe auf 24 weiteren Seeds läuft hinter `RS_MEASURE`
(`testBraidingForkSpreadDiagnostic`, gemessen 144 s auf dem M4-Max-Referenz-Mac,
release, unter Fremdlast mit Load 3…6).

**Nachtrag #258 (Band-Geometrie auf der Produktionswelt):**
`WaterRendererTests.testProductionWorldRibbonsHoldGeometryAndHandover` übernimmt
die Geometrie-Prüfungen, die bis #258 `river_ribbons.gd` und `water_geometry.gd`
in GDScript auf der Welt der Brücke rechneten (n = 720, `SimConfig.production`,
3000 J. Einlauf, Seed 1337; Zustand A nach `step(4000)`, Zustand B im ersten
Jahr ab 20.000 mit Altarm- und Delta-Bändern, auf dem Mac Jahr 20.000).
Der Test generiert die Welt EINMAL und klont sie für B über `WorldSnapshot`.
Laufzeit **12,8 s** (release, M4-Max-Referenz-Mac), im Linux-Docker
(`swift:6.3.3-jammy`, M4 Max) 12,5 s. Auf dem Runner **23,7 s** (Job `test`
von PR #333 auf 8c3a2c60, Run 50482854370); die ganze Pflichtsuite lief dort
487,7 s (735 Tests), bleibt also deutlich im Budget von 15 min. Die erste
Fassung mit zwei Generierungen kostete auf dem Runner 65,4 s bei 879,7 s
Suite (Run 50475422528); dieselbe Suite auf `main` lief am selben Tag
462,1 s (Run 50472956783) und 776,1 s (Run 50455975984), die Streuung des
Runners ist größer als der neue Posten. Liegt B auf dem Runner später als
Jahr 20.000, wächst der Lauf um ~0,4 s je 1000 Jahre (Mac-Wert, Deckel Jahr
80.000). Die beiden Godot-Skripte werden dafür um die Nachrechnung leichter
(Tabelle unten).

#### Suite in drei Teilen (2026-12-24)

Ohne den Extension-Bau ist die Pflichtsuite der langsamste Job: im Median 15,5 min
(16 Läufe am 24.12. ohne apt-Hänger, 10,9 bis 18,2 min). Sie läuft deshalb als Matrix
`test-teil` auf drei Runnern:

| Teil | Testklassen |
| --- | --- |
| 1 | `Glacier`, `GlacierCrestShape`, `ZielbildLandformTests`, `TimelapseTransitionTests` |
| 2 | `WaterRendererTests`, `DeepPitDiag`, `HeightBandTests` |
| rest | alle anderen |

Teil 1 sammelt die Klassen, die sich eine Produktionswelt teilen
(`SimCoreTests/ProductionWorld.swift`). Jeder Teil ist ein eigener Prozess: Eine Klasse in
einem anderen Teil rechnet dieselbe Welt dort noch einmal. Der Rest ist nach gemessener
Laufzeit verteilt: Testzeit 177, 180 und 207 s (Median aus den Läufen 51673303637,
51676129952 und 51678219902). `rest` überspringt
genau die Muster, nach denen 1 und 2 auswählen. Kein Test kann also zwischen die Teile
fallen, und eine neue Klasse braucht keinen Eintrag. Wächst ein Teil deutlich über die
anderen, verschiebt man eine Klasse.

Der Pflicht-Check heißt weiter `test`. Er läuft mit `if: always()` und ist nur grün,
wenn alle drei Teile und `hill-climber` `success` melden. Ohne `always()` würde GitHub
ihn nach einem roten Teil überspringen und als bestanden werten.

Gemessen am 24.12., beide Fassungen auf demselben Stand der CI (mit `scripts/ci-apt.sh`):

| | ein Job (4 Läufe) | drei Teile (8 Läufe) |
| --- | --- | --- |
| Start bis `test` grün, Median | 17,3 min | 8,0 min |
| Spanne | 10,4 bis 17,8 min | 6,4 bis 8,5 min |
| Runner-Zeit, Median | 17,3 min | 20,0 min |

Drei Paare starteten zur selben Zeit: 17,5 gegen 8,0 min, 17,8 gegen 6,7 min und 17,1
gegen 8,5 min. Die Runner-Zeit steigt, weil jeder Teil selbst baut.

Die Tests selbst werden durch die Aufteilung nicht teurer. Jeder Lauf zählte 751 Tests
(damals 65, 25 und 661 je Teil), davon 85 übersprungen (12, 2 und 71). Ihre Testzeit lag in
einem Job bei 8,4 bis 14,8 min (Median 13,6 min, 23 Läufe) und in drei Teilen zusammen bei
9,4 bis 13,9 min (Median 12,1 min, 8 Läufe). Die Spanne kommt vom Runner.

**Geteilte Produktionswelten (2026-12-24).** Sechs Wächter rechneten dieselben
Produktionswelten (Seeds 1337 und 20) je selbst bis Jahr 20.000. Jetzt entsteht jede Welt
einmal je Prozess. Ein Lauf vorher (51669634577) gegen einen nachher (51671742621): Die
betroffenen Klassen brauchen 166 statt 345 s, alle anderen 389 statt 370 s (Runner), der
langsamste Teil 212 statt 267 s (beide noch vor der Aufteilung oben). 751 Tests und 85 übersprungene wie zuvor. Alle elf
Messzeilen dieser Wächter sind Zeichen für Zeichen gleich. Der Preis ist Speicher: Der
Testprozess von Teil 1 braucht in der Spitze 2,2 GB. Gegenprobe (Lauf 51673303637): Ein Test,
der die geteilte Welt ein Jahr weiterrechnet, wird rot, ebenso alle, die sie danach lesen.

Gegenprobe (Lauf 51585948699): Ein absichtlich roter Test in Teil 1 färbte `test` rot,
und das Log von `test` nannte ihn mit Datei und Zeile. Der Sammel-Job druckt die
Fehlerzeilen der roten Jobs mit, weil `ci-verify.sh` auf der Agentbox nur dieses Log liest.
Ein hängender Test am Zeitdeckel (Lauf 51623863043) macht `test` ebenfalls rot, gemeldet
als `cancelled` wie nach einem neuen Push. Welcher Test hing, zeigt kein Log, weil XCTest
seine Ausgabe unter Linux puffert.

#### Fertiges Testprogramm (2026-12-24)

SwiftPM vergleicht die Quellen mit den Zeitstempeln des letzten Baus. Nach einem Checkout
sind alle neu, deshalb übersetzte jeder Teil auch bei exaktem Treffer auf `SimCore/.build`
alle vier Module: im Median 115 s, 86 bis 148 s (63 Jobs am 24.12.). Ein PR nimmt jetzt bei
exaktem Treffer das Testprogramm aus dem Eintrag und ruft `swift test --skip-build` auf. Im
Log steht dann „Testprogramm dieses Stands aus dem Cache, der Bau entfällt."

Was der Key trägt und warum, steht am Schritt in `ci.yml`. Der Pfad des Checkouts zählt, weil
`RepoSource` die Repo-Wurzel über das einkompilierte `#filePath` findet. Läge sie woanders,
würden sich die Quelltext-Wächter überspringen. Wer am Key etwas ändert, vergleicht deshalb
auch die Zahl der übersprungenen Tests.

Ausbleibende Treffer sind kein Fehler im Key, wenn das Runner-Image neu ist (etwa jede Woche):
Einen Eintrag für alle schreibt nur ein Lauf auf `main`, den eines PRs sieht nur er selbst. Bis
zum nächsten Push auf `main` baut also jeder PR einmal selbst, und während GitHub das Image
verteilt, auch danach noch einzelne Jobs. Ein PR, der `ci.yml` ändert, baut ebenfalls einmal.

Gemessen in PR #400, je ein Lauf:

| | selbst gebaut (Lauf auf `e49ef373`) | aus dem Cache (Lauf 51676092182) |
| --- | --- | --- |
| `test-teil (1)` | 8 min 24 s | 5 min 10 s |
| `test-teil (2)` | 7 min 53 s | 4 min 16 s |
| `test-teil (rest)` | 8 min 20 s | 5 min 21 s |

Beide Male liefen 65, 25 und 661 Tests (noch vor den geteilten Produktionswelten), davon 12, 2
und 71 übersprungen. Der zweite Lauf war zugleich die Gegenprobe: Ein geändertes `#include` in
`ocean.gdshader`, also außerhalb des Keys, färbte `testSharedShaderHelpersHaveOneSource` und
damit `test` rot, obwohl das Testprogramm aus dem Cache kam.

### Godot-Vertrag (Job `godot-contract`)

Lokal gemessen im Worktree gegen den geteilten Build-Cache des Haupt-Repos
(entspricht in CI dem Cache-Hit auf `Extension/.build`):

| Schritt | Laufzeit |
| --- | --- |
| `scripts/build.sh release` (warmer Cache, worktree-eigene Module) | TBD |
| `godot --headless --path game --import` | TBD |
| `build_stamp_parity.gd` | TBD |
| `smoke.gd` | TBD |
| `water_geometry.gd` (seit Issue #258 nur Marshalling, Suche bis Altarm + Delta unverändert) | 13 s (M4 Max unter Parallellast) |
| `river_ribbons.gd` (seit Issue #258 nur Marshalling) | 7 s (M4 Max unter Parallellast) |
| `river_spray.gd` (Issue #293; Generierung + `sim.step(4000)` wie `river_ribbons.gd`) | 6,8 s (M4 Max, `river_ribbons.gd` ebenso 6,8 s) |
| `water_uniforms.gd` (Issue #91; keine Sim-Schritte, nur Aufbau + Textabgleich) | TBD |

Der **Kaltbau** der Extension ist der dominierende Posten und in CI nur beim
ersten Lauf bzw. nach einem SwiftGodot-Pin-Wechsel (Issue #49) fällig: auf einem
4-Kern-Linux-Host **27 min** (AGENTS.md, „Extension bauen"). SwiftGodots Codegen
speist die ganze Modulkette, mehr Kerne helfen nicht.

Auf dem Runner gemessen (`ubuntu-22.04`, Lauf 31898601044, Extension-Cache leer):
Bau **28,6 min**, Import 6 s, Stempel-Parität < 1 s, `smoke.gd` 8 s,
`water_geometry.gd` 13 s, `river_ribbons.gd` 4 s. Seit Issue #154 erzeugt
auch `graphics_study.gd` einen `SimNode` samt Produktionswelt (wie `smoke.gd`);
lokal (M4 Max) 1,4 s gegen 3,2 s für `smoke.gd`, auf dem Runner also in der
Größenordnung von `smoke.gd`. Seit Issue #153 dazu `relief.gd` (Produktionswelt,
`Main` im Baum, drei Sim-Schritte Zeitraffer): lokal 2,4 s gegen 2,9 s für
`smoke.gd`. Seit Issue #152 dazu `canopy.gd` (Produktionswelt, `Main` im Baum,
einmal Neugenerieren): lokal 2,4 s. Seit Issue #293 dazu `river_spray.gd`
(Produktionswelt, `sim.step(4000)` wie `river_ribbons.gd`): auf dem Runner
(Lauf 50395423354, Cache-Hit) 16 s als ganzer Schritt samt Godot-Start, im
selben Lauf `river_ribbons.gd` 17 s; der Job blieb mit 11,8 min im Budget. Der Rest des Jobs (Toolchain,
Godot-Download aus dem Cache) liegt zusammen unter 40 s. **Achtung beim
Iterieren:** `actions/cache` schreibt seinen Eintrag nur bei ERFOLGREICHEM Job —
solange `godot-contract` rot ist, kostet jede Runde den vollen Kaltbau.

#### Fertige Extension aus dem Cache (2026-12-24)

Der Eintrag auf `Extension/.build` spart nur einen Teil des Baus. SwiftPM übersetzt nach dem
Restore auch bei exaktem Treffer das meiste neu. Gemessen an Läufen ohne geänderte
Swift-Quelle: 345 bis 612 s am 23.12. (31 Läufe), seit dem 24.12. 625 bis 1128 s
(Ursache des Sprungs: § apt-Hänger).

Das lag auf dem kritischen Pfad: Von den 24 zwischen dem 23.12. und dem 24.12.
mittags gemergten PRs änderte keiner eine Bau-Quelle der Extension. Bei sieben davon
(#367, #369, #370, #372, #374, #375, #377) vergingen vom letzten Push bis zum grünen
CI-Lauf 21 bis 28 min, das Review war nach 2 bis 5 min fertig.

Deshalb legt der Job die FERTIGE Extension ab (`game/bin/*.so` und den generierten
Stempel) und nimmt sie in einem PR wieder, wenn kein Bau-Eingang sich geändert hat.
Toolchain, `Extension/.build` und Bau entfallen dann, alle Vertragstests laufen.
Schutz gegen falsches Grün:

- Der Key trägt alle Bau-Eingänge und hat keinen `restore-key`. Dazu gehört die Fassung
  des Runner-Images, denn dessen Systemheader gehen in den Bau ein (am 24.12. in 19 von
  19 Läufen dieselbe). Auch das apt-Skript und `ci.yml` selbst zählen dazu: Wer sie
  ändert, baut einmal neu.
- `scripts/build-stamp.sh --check` vergleicht die Library mit dem Checkout. Gegenprobe
  auf einer Kopie: fehlende Library und geänderte Quelle mit alter Library enden mit
  Exit 1.
- Gespeichert wird am Jobende, also nur nach bestandenem Vertrag.
- `main` baut immer selbst. Ein Stand, der nur noch aus dem Cache lebt, fällt dort auf.

Gemessen an demselben Stand (Lauf 51579524120, Commit 54a5cfa3): Mit Bau dauerte
`godot-contract` 11,5 min, in der Wiederholung mit fertiger Extension 7,1 min. Toolchain
und Bau waren übersprungen, der Stempel passte, alle Vertragstests liefen. Der zweite
Runner war langsamer, dieselben Tests brauchten dort rund 45 % länger.

#### apt-Hänger und libc-Anhebung in der Toolchain-Action (2026-12-24)

Die Action rief bis dahin in jedem Job `apt-get update` und `apt-get install` auf. Das
kostete auf zwei Wegen:

- **Hänger:** In 8 von 54 Jobs (24.12.) brauchte die Action 153 bis 698 s statt rund
  40 s, die Zeit lag im stummen apt-Schritt.
- **Doppelte Bauzeit der Extension:** `libc6-dev` steht im Image, `apt-get install` hob
  es aber auf die neueste Fassung an, sobald Ubuntu eine veröffentlichte. Neue
  Systemheader heißen für SwiftPM: C-Modul `GDExtension` neu, damit `SwiftGodotRuntime`
  und `SwiftGodot` neu. Von 15 Läufen um den Wechsel in der Nacht zum 24.12. bauten die
  7 ohne Anhebung 345 bis 493 s, die 8 mit Anhebung 700 bis 1117 s.

Neu installiert wurden nur `pkg-config`, `libcurl4-openssl-dev` und `libstdc++-9-dev`,
die hier niemand braucht. Seitdem geht jeder apt-Aufruf der CI über
`scripts/ci-apt.sh`: Es installiert nur, was im Image fehlt, mit Zeitdeckel auf dem
Herunterladen und drei Versuchen. Der erste vollständige Lauf danach (51575635564) baute
die Extension in 363 s, `godot-contract` dauerte 11,8 min. In 19 Läufen am 24.12. davor
waren es im Median 14,5 min Bau und 22,1 min für den Job.

#### Erst-Import stürzt auf dem Runner ab (Issue #61)

Der ERSTE `--import` in ein frisches `game/.godot` reißt Godot 4.7.1 auf diesem
Image beim Herunterfahren ab (Signal 6/11, Exit 139) — nachdem alle Import-Phasen
`DONE` gemeldet haben und `extension_list.cfg` geschrieben ist. Belegt in Lauf
31898601044 (Diagnose-Schritte aus Commit db4f93a, danach wieder entfernt):

- der `gdb`-Backtrace zeigt den Abort in Thread 1 **im Godot-Binary** (stripped,
  keine Symbole; kein Frame der GDExtension, Worker-Threads in `futex`-Waits),
- dieselbe Binärdatei importiert **ohne** `game/bin/*.so` sauber (Exit 0),
- der **zweite** Import (warmes `.godot`) läuft sauber durch, ebenso jeder
  folgende Skript-Lauf — `smoke.gd` meldete im selben Job `SMOKE_OK`.

Lokal (Debian 13) tritt der Absturz nicht auf. Der Job wiederholt den Import
deshalb bis zu dreimal, statt ihn zu übergehen: der Vertrag bleibt voll wirksam,
weil jeder folgende Schritt die Extension wirklich lädt. Schlagen alle drei
Versuche fehl, ist der Job rot.

Im grünen Lauf **31900912134** ist genau das eingetreten und damit belegt:
Versuch 1 brach mit Exit 139 ab (Signal 6, wieder nach `loading_editor_layout |
DONE`), **Versuch 2 lief sauber durch**, und alle vier Godot-Vertragstests
danach waren grün (`SMOKE_OK`, `WATER_GEOMETRY_OK`, `RIVER_RIBBONS_OK` mit
`max_ground_error=0.00197`). Der Absturz ist also reproduzierbar auf den ersten
Versuch beschränkt — die Wiederholung deckt ihn, ohne den Vertrag zu lockern.
Job-Laufzeit dieses Laufs: **29 min 8 s** bei leerem Extension-Cache (Deckel
`timeout-minutes: 75`).

### Swift-Brücke für Rust (Job `rust-sim`)

Auf dem Runner gemessen (PR #347, 2026-12-22, je ein Lauf):

| | leerer Cache | gefüllter Cache |
| --- | --- | --- |
| Job gesamt | 7 min 52 s | 6 min 15 s |
| davon Bau (SimCore, Brücke, alle Tests) | 2 min 21 s | 1 min 17 s |
| davon Toolchains und Cache holen | 50 s | 49 s |

Der Cache ist 421 MB groß. Mit ihm bleiben die übersetzten Abhängigkeiten, die eigenen
Crates baut cargo nach jedem Checkout neu. Der Rest ist Rechenzeit der Tests, den
größten Teil davon brauchen `check_thread` (rund 2 min) und `live` (rund 1 min).

Seit PR #393 (2026-12-24) laufen die Tests von `game` mit. Sie selbst brauchen 1,1 s, aber
der Bau übersetzt dafür den Renderer samt wgpu und egui:

| | ohne `game` (4 Läufe) | mit `game`, Cache gefüllt (2 Läufe) | mit `game`, neue Abhängigkeiten noch nicht im Cache (2 Läufe) |
| --- | --- | --- | --- |
| Job gesamt | 5 min 14 s bis 5 min 58 s | 5 min 34 s und 6 min 57 s | 8 min 39 s und 8 min 58 s |
| davon Bau und Tests | 4 min 29 s bis 5 min 20 s | 4 min 47 s und 5 min 55 s | 7 min 54 s und 8 min 8 s |

Seit dem 24.12. laufen die Tests auf zwei Runnern (`rust-teil`), `rust-sim` fasst sie
zusammen. Median aus 16 grünen PR-Läufen in einem Job: Bau 83 s, Tests von `sim` 156 s, alle
anderen zusammen rund 56 s. `game` steht in beiden Aufrufen, obwohl nur `rest` es bräuchte:
cargo vereinigt die Features über die gewählten Crates. Als `game` in PR #393 dazukam,
übersetzte cargo bei gleicher `Cargo.lock` auch `syn`, `serde`, `naga` und ganz `wgpu` neu
(Lauf 51653909231 gegen 51652675364). Mit `-p sim` allein passte der Teil also nie zum
gemeinsamen Cache.

Nach dem Cache-Schritt macht ein `touch` alle Quellen neuer als den Eintrag. cargo vergleicht
nur Zeitstempel: Hinge ein PR zwischen Checkout und Cache-Schritt so lange, dass `main`
dazwischen ganz baut und speichert, gälten seine Crates als gebaut, und es liefen die Tests
von `main` statt die des PRs. Üblich sind dort 30 bis 40 s, beobachtet ist der Fall nicht.

Mit gefülltem Cache brauchten die Teile im Median 5 min 12 s (`sim`, 4:38 bis 5:56) und
3 min 54 s (`rest`, 2:50 bis 4:11; Läufe 51672783262, 51677300105, 51678284490 und
51680277480). Vorher waren es in einem Job 5 min 47 s. Ohne Eintrag brauchten sie 6 min 41 s
und 5 min 58 s (ein Lauf). Gegenprobe (Lauf 51676092276): Eine umgedrehte Prüfung in
`check_thread.rs` färbte `rust-teil (sim)` und `rust-sim` rot.

`rest` prüft danach den Renderer, soweit das ohne GPU geht: seine Unit-Tests und `shaders` (jede
WGSL-Datei durch naga). Die Zeiten oben sind ohne diesen Schritt gemessen. In PR #398, wo er
zuerst lief, dauerte er 47 und 60 s (Läufe 51671378795 und 51672705243), `rest` bleibt damit
kürzer als `sim`.

Der Cache-Eintrag wuchs mit `game` von 434 auf 646 MB, alle zusammen lagen über dem Limit von
10 GB (14 Einträge mit 7,5 GB allein von `rust-sim`). Seitdem hängt er nur noch an `Cargo.lock`,
den `Cargo.toml`, dem Workflow und den Toolchains, nicht mehr an SimCore: Die Swift-Pakete
übersetzt ohnehin jeder Lauf neu.

Lokal gemessen (Linux-VM, 4 Kerne, Swift 6.3.3, Rust 1.100.1, 2026-12-22, frischer
Worktree ohne `target/` und `.build`, Crates schon heruntergeladen, anfangs mit
Fremdlast):

| Schritt | Laufzeit |
| --- | --- |
| Kaltbau (SimCore, Brücke, alle Tests) | 2 min 36 s |
| Tests zusammen (80, danach `target` 873 MB) | 2 min 38 s |
| davon `sim/live` (echte Welt im Sim-Thread) | 84 s |
| davon `simbridge/world` (samt Bau von `simexport`) | 29 s |
| davon `scene` | 17 s |
| davon `simbridge/memory` | 14 s |

Die Tabelle ist älter als die Prüfungen `check_thread`, `check_ffi` und `check_state`: Sie
verlängern den Testlauf um gut zwei Minuten (`check_thread` allein lokal rund 125 s).

## Cache-Strategie

Sechs `actions/cache`-Einträge, jeder mit einem anderen Verfallsgrund:

| Cache | Key hängt an | Warum getrennt |
| --- | --- | --- |
| `/opt/swift` | Toolchain-Version | Mehrere GB Download; ändert sich fast nie |
| `SimCore/.build` | ganz SimCore, Toolchain, `ci.yml`, Runner-Image, ohne `restore-keys` | Ersetzt in PRs den Bau des Testprogramms. Die drei `test-teil`-Jobs teilen sich den Eintrag, der erste fertige speichert ihn |
| `Extension/.build` | `Package.resolved` + Sources | Der teure; `restore-keys` holt den letzten Stand desselben Toolchain-Stands. Spart nur einen Teil des Baus (s. o.) |
| `game/bin/*.so` + generierter Stempel | allen Bau-Eingängen der Extension, ohne `restore-keys` | Ersetzt in PRs den Bau, wenn sich kein Eingang geändert hat |
| `rust-sim`: cargo-Registry, `target` | `Cargo.lock`, den `Cargo.toml`, dem Workflow, Swift- und Rust-Version | Gebraucht werden nur die übersetzten Rust-Abhängigkeiten. Die eigenen Crates liegen auch darin, jeder Lauf übersetzt sie neu. Beide `rust-teil`-Jobs lesen ihn, `rest` speichert |
| `.tools/godot-<version>` | Version aus `scripts/fetch-godot.sh` | ~76 MB Download, wechselt nur mit dem Godot-Pin |

Die beiden **Fremd-Downloads** (Swift-Toolchain, Godot-Binärdatei) hängen an einer
gepinnten sha256, nicht nur an HTTPS. Beim Godot-Cache wird die Prüfsumme auch beim
**Cache-Hit** gezogen (~0,1 s) — sonst hinge der Vertragstest an einem Cache-Key,
der nur den Versions-Tag nennt. Version und Prüfsumme werden immer zusammen
ausgetauscht: `SWIFT_VERSION`/`SWIFT_SHA256` in `ci.yml` UND `rust-sim.yml`, `GODOT_VERSION`/
`GODOT_SHA256`/`GODOT_BIN_SHA256` in `scripts/fetch-godot.sh`.

`SimCore/.build` und `Extension/.build` sind **kein** Doppel-Build derselben
Sache: verschiedene Paketgraphen, verschiedene Scratch-Pfade. Der Extension-Build
kompiliert SimCore als Abhängigkeit mit, kann aber die Testziele nicht ausführen —
der Sim-Kern braucht sein eigenes Paket. Sie parallel laufen zu lassen kostet
also nichts extra an Wanduhr-Zeit und spart die Serialisierung. Auf `main` und ohne fertiges
Testprogramm im Cache entsteht `SimCore/.build` dagegen dreimal je Lauf, in jedem `test-teil`
einmal (§ Suite in drei Teilen).

## Wenn das Budget reißt

In dieser Reihenfolge prüfen:

1. **Ist der neue Test ein Messlauf?** Dann gehört er hinter `RS_MEASURE`
   (Namensendung `Diagnostic`, `try skipUnlessMeasuring()`).
2. **Braucht er die Produktionsauflösung?** Die meisten Wächter der Suite laufen
   auf `n = 96…256`; die Produktionsauflösung (derzeit `n = 720`) gehört in
   `simperf`, nicht in die Suite.
3. **Ist der Cache kaputt statt der Test langsam?** Ein Kaltbau sieht in der
   Übersicht wie eine langsame Suite aus. Der Schritt „GDExtension bauen" im
   Log sagt es.
4. Erst dann das Budget anheben — und diese Zahlen hier mitziehen.
