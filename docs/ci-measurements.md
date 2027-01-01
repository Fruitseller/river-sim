# CI-Laufzeiten und Laufzeit-Budget (Issue #52)

Was in CI läuft, was es kostet und was zu tun ist, wenn es zu lang wird.
Aufbau der Jobs: `AGENTS.md` §CI, Definition: `ci.yml`, `rust-sim.yml`,
`rust-scripts.yml` und `windows.yml` unter `.github/workflows/`.

Laufzeit ist ein Budget: Eine Suite, deren Rücklauf man nicht mehr abwartet, wird
umgangen. Mess- und Sweep-Läufe laufen deshalb nicht in CI (§ SimCore-Suite).

Die Messreihen hinter den Kurzfassungen zeigt `git show 9b200936:docs/ci-measurements.md`.

## Budget

| Ebene | Deckel | Wirkung bei Überschreitung |
| --- | --- | --- |
| Pflichtsuite, Testzeit der drei Teile zusammen | **15 min** | Suite kürzen (§ Wenn das Budget reißt) |
| Pflichtsuite, je Job `test-teil` | **10 min** | `timeout-minutes: 40` bricht ab; vorher eine Klasse verschieben |
| Swift-Brücke und Rust-Spiel (`rust-sim`), nur bei Treffer im Pfadfilter | **15 min**, auch kalt | `timeout-minutes: 45` bricht ab, `formen` nach 20 |
| Skripte des Renderers (`rust-scripts`), nur bei Treffer im Pfadfilter | **2 min** (gemessen 36 bis 56 s) | `timeout-minutes: 5` bricht ab |
| Windows-Bau (`windows-x64`), von Hand oder bei Treffer im Pfadfilter | **30 min** (gemessen 15:43 min ohne Cache am 01.01.2027, noch ohne die Tests des Spiels) | `timeout-minutes: 45` bricht ab |

Gemessen sind 177, 180 und 207 s Testzeit je Teil (24.12.2026, § Suite in drei Teilen). Der Runner streut
stark: Vor den geteilten Produktionswelten lag die Summe in acht Läufen zwischen 9,4 und 13,9 min.

Die `timeout-minutes` liegen bewusst über dem Budget: sie fangen den *Hänger* ab,
nicht das langsame Wachstum. Das Wachstum fängt dieses Dokument — wer einen
langen Testlauf hinzufügt, misst nach und zieht die Zahlen unten mit.

Alle Jobs laufen parallel. Nur `test` und `rust-sim` warten mit `needs:` auf ihre Teile
(`test-teil` bzw. `rust-teil` und `formen`) und fassen sie in Sekunden zusammen. Ein CI-Lauf
kostet also die Zeit des langsamsten Jobs, nicht die Summe.

## Gemessen

Wo nichts anderes steht: Linux-Host, **4 Kerne**, Swift 6.3.3, `-c release`. Der
GitHub-Runner `ubuntu-22.04` hat ebenfalls 4 Kerne, dazu kommen dort Cache-Restore,
Toolchain-Entpacken und langsamere I/O.

### SimCore-Suite (Job `test`)

Messläufe drucken Tabellen und prüfen fast nichts, deshalb laufen sie nicht in CI. Sie enden auf
`…Diagnostic` und starten nur mit `RS_MEASURE=1`. Der Schalter prüft auf den Wert `1`, damit ein versehentliches
`RS_MEASURE=0` sie nicht zurückholt (`SimCore/Tests/SimCoreTests/MeasurementGate.swift`). #52 nahm so
17 Läufe mit zusammen 270 s aus der Pflichtsuite.

Eine Prüfung ging dabei bewusst verloren: Dass der Regen den Abfluss zur Luvseite verschiebt, prüfte
ein Lauf im Schnitt über sechs Seeds. In der Pflichtsuite prüft das `testRainWeightedFlowFavorsLuv` nur
für D8 und Seed 1337, `MFDRouteTests` rechnet das MFD-Feld aus demselben Gewicht nach. Einen Bruch, den
erst der Schnitt zeigt, findet kein Test mehr (Ergebnis und Messcode:
`docs/rain-weighted-flow-measurements.md`).

Die teuersten Wächter auf dem Runner (Läufe 51728842924, 51737530154 und 51743419069 vom 25.12.2026):

| Test | Laufzeit |
| --- | --- |
| `testProductionGlaciersCarveTroughs` | 66 bis 76 s |
| `testIceIsFramerateIndependentInProduction` | 48 bis 55 s |
| `testSimulationCreatesNoDeepPits` | 45 bis 51 s |
| `testBraidingBuildsBars` | 29 bis 47 s |
| `testProductionWorldRibbonsHoldGeometryAndHandover` | 37 bis 42 s |

**Nachtrag #279 (Braiding-Wächter als Gabel).** `testBraidingBuildsBars` misst je Seed drei Gabeln à 16
Schritte, statt zwei getrennte Läufe über 30.000 Jahre zu vergleichen. Das kostet im Median 21,3 statt
12,9 s (M4 Max, 4 Runden im Wechsel, alt 12,5 bis 13,7 s, neu 20,2 bis 22,7 s), auf dem Runner 37,8 statt
27,1 s. Dafür trennt er unter Produktionsphysik. Die alte Fassung stand auf einer Seed-Mehrheit, die in
jeder dritten Realisierung reißt (`docs/endorheic-evaporation-measurements.md` §F).
Dort stehen auch die Gegenprobe auf 24 weiteren Seeds und ihr Messcode.

**Nachtrag #276 (Gletschertal-Wächter ohne den Arm bis Jahr 50.000).**
`testGlaciatedValleysWidenTowardsU` prüft, dass Gletscher Täler von V nach U weiten, und läuft nur noch bis
Jahr 30.000 (3,87 → 2,55 s, M4 Max). Die Schranke bei 50.000 schloss nur noch eine starke Umkehr aus
(`docs/glacier-measurements.md` §L).

**Produktionswelten im Test sind teuer.** `testProductionWorldRibbonsHoldGeometryAndHandover` (#258)
erzeugt seine Welt einmal und klont sie über `WorldSnapshot` (12,8 s auf dem M4 Max). Mit zwei
Generierungen brauchte er auf dem Runner 65,4 s. Aus demselben Grund rechnet
`testBraidPassMatchesSerialReferenceOnOddGridAndCappedBasin` (#231) seine Welten inkrementell weiter
(2,0 s auf dem M4 Max). Mit neu erzeugten Welten je Schritt brauchte er auf dem Runner 4,2 s.

#### Suite in drei Teilen (2026-12-24)

In einem Job brauchte die Pflichtsuite im Median 15,5 min (16 Läufe am 24.12. ohne
apt-Hänger, 10,9 bis 18,2 min). Sie läuft deshalb als Matrix `test-teil` auf drei
Runnern:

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
wenn alle drei Teile `success` melden. Ohne `always()` würde GitHub ihn nach einem roten
Teil überspringen und als bestanden werten.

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
langsamste Teil 212 statt 267 s (beide noch mit einer anderen Verteilung der Klassen als
oben). 751 Tests und 85 übersprungene wie zuvor. Alle elf Messzeilen dieser Wächter sind
Zeichen für Zeichen gleich. Der Preis ist Speicher: Der Testprozess von Teil 1 braucht in
der Spitze 2,2 GB. Gegenprobe (Lauf 51673303637): Ein Test, der die geteilte Welt ein Jahr
weiterrechnet, wird rot, ebenso alle, die sie danach lesen.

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

| | selbst gebaut | aus dem Cache (Lauf 51676092182) |
| --- | --- | --- |
| `test-teil (1)` | 8 min 24 s | 5 min 10 s |
| `test-teil (2)` | 7 min 53 s | 4 min 16 s |
| `test-teil (rest)` | 8 min 20 s | 5 min 21 s |

Beide Male liefen dieselben 751 Tests. Gegenprobe im zweiten Lauf: Eine Änderung außerhalb des Keys
färbte `test` rot, obwohl das Testprogramm aus dem Cache kam.

### Swift-Brücke und Rust-Spiel (Job `rust-sim`)

In `rust-teil (sim)` brauchen `live` (16 bis 26 s), `save_after_dab` (16 bis 19 s) und `check_thread`
(15 s) die meiste Testzeit (Läufe 51802105027, 51802166070 und 51802199290 vom 25.12.2026). Seit PR #393
(2026-12-24) laufen die Tests von `game` mit, dafür übersetzt der Bau den Renderer samt wgpu und egui.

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
zuerst lief, dauerte er 47 und 60 s (Läufe 51671378795 und 51672705243). `rest` ist
seither mal kürzer als `sim`, mal gleich lang. Am Ende übersetzt es auch `tests/gpu.rs` und
`rc`, ohne sie auszuführen: Die GPU-Tests laufen nur lokal.

Seit dem 25.12.2026 laufen in `rest` auch die Tests von `rr` (`viewer`, unter 1 s) und auf einem
eigenen Runner (`formen`) die von `bake`, `flora` und `lithos`. Der ganze Job dauert dort 1 min 18 s
(Lauf 51803685160). In `rest` würden diese Tests jeden PR verlängern.

Seit PR #412 (2026-12-25) brauchen die Tests von `game` 11,3 s statt 1,1 s (Lauf 51720644697,
159 Tests). Fast alles davon war `every_way_out_has_a_way_back`, der alle Folgen von drei Schritten
der Sicherungen durchspielte. `rest` dauerte in diesem Lauf 4 min 22 s, in PR #406 ohne die
Sicherungen 3 min 29 s (je ein Lauf), das Budget sind 15 min.

Seit PR #416 steht der Test in `worlds/tests.rs` und spielt 112.000 zufällige Folgen von 3 bis 40
Schritten, von acht Anfängen aus und immer dieselben. Lokal (Linux-VM, 4 Kerne) brauchen alle 173
Tests von `game` ohne Brücke jetzt 5,8 s. `RR_WALKS=60` spielt 60-mal so viele, das dauert dort
knapp eine Minute und gehört nicht in die CI.

PR #406 (2026-12-25) bringt `save_after_dab.rs` nach `sim`: F5 direkt nach dem letzten Hieb und
sofort F9, 48 Fälle. Mit einer festen Pause von 700 ms je Zeitraffer-Fall brauchte er 22,0 s,
`sim` damit 5 min 13 s (Lauf 51729215760). Seitdem wartet er nur, bis das Jahr weitergeht, und
braucht 17,4 s (Lauf 51731040724). `sim` dauerte dort trotzdem 6 min 2 s: Auch das Bauen und die
unveränderten Tests liefen langsamer, `check_thread` und `live` zusammen 184 s statt 156 s.

Der Cache-Eintrag wuchs mit `game` von 434 auf 646 MB (heute 382 MB), alle zusammen
lagen über dem Limit von 10 GB (14 Einträge mit 7,5 GB allein von `rust-sim`). Seitdem hängt er nur noch an `Cargo.lock`,
den `Cargo.toml`, dem Workflow und den Toolchains, nicht mehr an SimCore: Die Swift-Pakete
übersetzt ohnehin jeder Lauf neu.

## apt-Hänger in der Toolchain-Action (2026-12-24)

Die Action rief bis dahin in jedem Job `apt-get update` und `apt-get install` auf. Das
kostete auf zwei Wegen:

- **Hänger:** In 8 von 54 Jobs (24.12.) brauchte die Action 153 bis 698 s statt rund
  40 s, die Zeit lag im stummen apt-Schritt.
- **Entwerteter Build-Cache:** `libc6-dev` steht im Image, `apt-get install` hob es aber
  auf die neueste Fassung an, sobald Ubuntu eine veröffentlichte. Mit den neuen
  Systemheadern übersetzte SwiftPM C-Module und alles, was auf ihnen steht, neu. An einem
  großen Paket mit C-Modul gemessen: 345 bis 493 s ohne Anhebung (7 Läufe), 700 bis
  1117 s mit (8 Läufe).

Neu installiert wurden nur `pkg-config`, `libcurl4-openssl-dev` und `libstdc++-9-dev`,
die hier niemand braucht. Seitdem geht jeder apt-Aufruf der CI über
`scripts/ci-apt.sh`: Es installiert nur, was im Image fehlt, mit Zeitdeckel auf dem
Herunterladen und drei Versuchen.

## Cache-Strategie

Vier `actions/cache`-Einträge, jeder mit einem anderen Verfallsgrund:

| Cache | Key hängt an | Warum getrennt |
| --- | --- | --- |
| `/opt/swift` | Toolchain-Version | Mehrere GB entpackt; ändert sich fast nie |
| `SimCore/.build` | ganz SimCore, Toolchain, `ci.yml`, Runner-Image, ohne `restore-keys` | Ersetzt in PRs den Bau des Testprogramms. Die drei `test-teil`-Jobs teilen sich den Eintrag, der erste fertige speichert ihn |
| `rust-sim`: cargo-Registry, `target` | `Cargo.lock`, den `Cargo.toml`, dem Workflow, Swift- und Rust-Version | Gebraucht werden nur die übersetzten Rust-Abhängigkeiten. Die eigenen Crates liegen auch darin, jeder Lauf übersetzt sie neu. Beide `rust-teil`-Jobs lesen ihn, `rest` speichert, nur auf `main`: Kopien je PR belegten am 25.12.2026 6,5 von 10 GB und sparten kaum etwas (Schritt „Tests“ in `rest`, 84 Läufe: im Median 185 s mit eigenem Eintrag, 198 s mit dem von `main`, je Gruppe 127 bis 241 s) |
| `release.yml`: cargo-Registry und `target` (macOS) | `Cargo.lock` | Anderes System, nur bei einem Release |

Die Swift-Toolchain hängt an einer gepinnten sha256, nicht nur an HTTPS. Version und
Prüfsumme werden immer zusammen ausgetauscht: `SWIFT_VERSION`/`SWIFT_SHA256` in `ci.yml`
UND `rust-sim.yml`.

Einen Eintrag schreibt nur ein Job, dessen Schritte davor grün sind: Solange er rot ist,
baut jede Runde neu, was sich seit dem letzten grünen Stand geändert hat. Bei `rust-sim` gilt das in
einem PR auch für grüne Läufe, denn dort speichert nur `main`: Neue Crates übersetzt jeder Lauf des PRs
noch einmal, und wer die Rust- oder Swift-Version anhebt, baut jedes Mal kalt („Tests" in `rest` dann im
Median 317 statt rund 200 s).

SimCore wird mehrfach übersetzt: in jedem `test-teil` (außer das fertige Testprogramm kommt
aus dem Cache, § Fertiges Testprogramm) und in jedem `rust-teil` für `simbridge`.
Das sind verschiedene Paketgraphen mit eigenen Scratch-Pfaden.

## Wenn das Budget reißt

In dieser Reihenfolge prüfen:

1. **Ist der neue Test ein Messlauf?** Dann gehört er hinter `RS_MEASURE`
   (Namensendung `Diagnostic`, `try skipUnlessMeasuring()`).
2. **Braucht er die Produktionsauflösung?** Die meisten Wächter der Suite laufen
   auf `n = 96…256`; die Produktionsauflösung (derzeit `n = 720`) gehört in
   `simperf`, nicht in die Suite.
3. **Ist der Cache kaputt statt der Test langsam?** Ein Kaltbau sieht in der
   Übersicht wie eine langsame Suite aus. Was er gefunden hat, sagt im Log
   „Fertiges Testprogramm" (`test-teil`, nur in PRs) bzw. „Build-Cache (Abhängigkeiten)"
   (`rust-teil`).
4. Erst dann das Budget anheben — und diese Zahlen hier mitziehen.
