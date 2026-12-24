import XCTest
@testable import SimCore

/// Tests der Vegetations-Stufen 2 (Veg-Typen + Ufer-Kohäsion) und 3 (Störung +
/// Sukzession). Neue Parameter werden HIER gepinnt bzw. explizit gesetzt —
/// die alten Test-Configs (meanderCfg etc.) bleiben unangetastet.
final class VegetationTests: XCTestCase {

    // MARK: - Stufe 2: Klassen

    /// Auwald (Klasse 3) entsteht auf dem Produktions-Pfad — und NUR flussnah,
    /// flach und nicht tief überflutet (die Ableitungs-Regeln halten).
    func testRiparianClassOnlyNearWater() {
        var c = SimConfig(); c.n = 192; c.world = calibrationWorld
        let t = Terrain(config: c, seed: 1337)
        for _ in 0..<10 { t.step(dtYears: 500) }
        let n = c.n
        let cellArea = c.cellSize * c.cellSize
        let minA = c.braidMinCells * cellArea
        var riparianCount = 0
        for j in 2..<(n - 2) {
            for i in 2..<(n - 2) {
                let k = j * n + i
                guard t.vegClass[k] == 3 else { continue }
                riparianCount += 1
                // flussnah: Wasser-Quelle (substanzieller Lauf oder stehendes
                // Wasser) im Dilatations-Umkreis (2 Ringe + 1 Toleranz).
                // Erwartung auf `area` (D8) umgestellt: die Quellmaske in
                // updateVegClass las früher `areaMFD`, womit das MFD-Netz über
                // vegClass → vegDamp in die Erosion floss — das verletzt die
                // Netz-Trennung aus AGENTS.md (MFD nur Render/Braiding). Der
                // Test spiegelt jetzt dieselbe D8-Quelle wie die Ableitung.
                var nearWater = false
                for dj in max(0, j - 3)...min(n - 1, j + 3) {
                    for di in max(0, i - 3)...min(n - 1, i + 3) {
                        let kk = dj * n + di
                        if t.hf[kk] > c.sea
                            && (t.area[kk] >= minA || t.hf[kk] - t.h[kk] > 0.015) {
                            nearWater = true
                        }
                    }
                }
                XCTAssertTrue(nearWater, "Auwald-Zelle (\(i),\(j)) ohne Wasser im Umkreis")
                // flach (Grob-Steigung wie in der Ableitung) + nicht tief geflutet
                let slope = Terrain.macroSlope(t.h, k, n)
                XCTAssertLessThan(slope * 40, 0.6, "Auwald auf steilem Hang (\(i),\(j))")
                XCTAssertLessThanOrEqual(t.hf[k] - t.h[k], 0.02, "Auwald unter Wasser (\(i),\(j))")
            }
        }
        XCTAssertGreaterThan(riparianCount, 0, "kein Auwald entstanden")
    }

    /// Auf dem Wasserlauf SELBST wächst kein Gehölz — weder Auwald (3) noch
    /// Wald (2). Sonst liegt eine Wurzel-Kohäsion (1.3 bzw. 1.1) auf dem
    /// Gerinne und panzert den Talboden; die stehen gebliebenen Knubbel im
    /// breiten MFD-Lauf hat `testBraidingBuildsBars` als „Inseln" gezählt
    /// (Braiding-Regression Aug 2026, s. updateVegClass). Bett = Gras heißt
    /// zugleich: dort gilt exakt die Vor-Merge-Dämpfung 1 − 0.6·veg.
    func testNoWoodlandOnTheChannelBed() {
        var c = SimConfig(); c.n = 192; c.world = calibrationWorld
        let t = Terrain(config: c, seed: 1337)
        for _ in 0..<10 { t.step(dtYears: 500) }
        let n = c.n
        let minA = c.braidMinCells * c.cellSize * c.cellSize
        var bed = 0
        for j in 2..<(n - 2) {
            for i in 2..<(n - 2) {
                let k = j * n + i
                // Bett = die Quellmaske aus updateVegClass (D8-Lauf oder
                // stehendes Wasser), nur über Meeresniveau.
                guard t.hf[k] > c.sea,
                      t.area[k] >= minA || t.hf[k] - t.h[k] > 0.02 else { continue }
                bed += 1
                XCTAssertLessThan(t.vegClass[k], 2,
                                  "Gehölz-Klasse \(t.vegClass[k]) auf Bett-Zelle (\(i),\(j))")
            }
        }
        XCTAssertGreaterThan(bed, 0, "keine Bett-Zelle gefunden — Test leer")
    }

    /// Schutz vor Erosion, von Hand gerechnet: voller Bewuchs lässt unter Gras
    /// 40 % des Abtrags durch, unter Wald (Faktor 1,1) 34 %, unter Auwald (1,3)
    /// 22 %; ohne Bewuchs schützt keine Klasse. Ein Klassen-Faktor über 1/0,6
    /// dreht das Vorzeichen nicht um: Abtrag wird 0, nie Auftrag.
    func testVegetationDampsErosionByClass() {
        var c = SimConfig(); c.n = 8; c.world = calibrationWorld
        c.vegTypeFactorForest = 1.1; c.vegTypeFactorRiparian = 1.3
        func damp(_ c: SimConfig, vegClass: UInt8, veg: Double) -> Double {
            let t = Terrain(allocating: c, seed: 1)
            var s = t.state
            s.vegClass[9] = vegClass; s.veg[9] = veg
            t.restore(s)
            return t.vegDamp(9)
        }
        for (vegClass, full) in [(UInt8(1), 0.40), (2, 0.34), (3, 0.22)] {
            XCTAssertEqual(damp(c, vegClass: vegClass, veg: 1), full, accuracy: 1e-12, "Klasse \(vegClass)")
            XCTAssertEqual(damp(c, vegClass: vegClass, veg: 0), 1, "Klasse \(vegClass) ohne Bewuchs")
        }
        c.vegTypeFactorRiparian = 2
        XCTAssertEqual(damp(c, vegClass: 3, veg: 1), 0, "Schutz über 100 % kehrt den Abtrag um")
    }

    /// Derselbe Schutz in der Auslass-Inzision (Produktionspfad, eigene Zeile
    /// neben `vegDamp`): drei bewachsene Reihen einer schiefen Ebene gegen eine
    /// nackte, bei gleichem Einzugsgebiet.
    func testVegetationDampsTheOutletIncisionByClass() throws {
        var c = IndexMathTests.incisionOnlyConfig()
        c.vegTypeFactorForest = 1.1; c.vegTypeFactorRiparian = 1.3
        let n = c.n, bare = 4
        let rows: [(row: Int, vegClass: UInt8, full: Double)] = [(8, 1, 0.40), (12, 2, 0.34), (16, 3, 0.22)]
        let cut = IndexMathTests.incisePlane(c, dx: 1, dz: 0) { s in
            for r in rows { for i in 0..<n {
                s.veg[r.row * n + i] = 1; s.vegClass[r.row * n + i] = r.vegClass
            } }
        }
        for r in rows { for i in 2..<(n - 2) {
            let covered = try XCTUnwrap(cut[r.row * n + i]), open = try XCTUnwrap(cut[bare * n + i])
            XCTAssertEqual(covered.cells, open.cells, "Testaufbau: Einzugsgebiete verschieden")
            XCTAssertEqual(covered.f / open.f, r.full, accuracy: 1e-6, "Klasse \(r.vegClass), Spalte \(i)")
        } }
    }

    // MARK: - Stufe 2: Ufer-Kohäsion

    private func sineChannel() -> RiverChannel {
        var nodes: [MeanderNode] = []
        var dis: [Double] = []
        for i in 0..<60 {
            nodes.append(MeanderNode(x: 10 + Double(i) * 1.2,
                                     z: 48 + 6 * sin(Double(i) * 0.35)))
            dis.append(200)
        }
        return RiverChannel(nodes: nodes, discharge: dis)
    }

    /// Migration mit voll bewachsenem Ufer-Streifen < ohne Bewuchs (gepinnte
    /// Test-Config: alte Migrations-Rate wie meanderCfg, Kohäsion 0.5).
    func testRiparianCohesionSlowsMigration() {
        var cfg = SimConfig(); cfg.n = 96; cfg.world = calibrationWorld
        cfg.meanderMigration = 5.0e-5
        cfg.meanderCohesion = 0.5
        func grownSinuosity(_ rip: @escaping (MeanderNode) -> Double) -> Double {
            let st = MeanderState()
            st.channels = [sineChannel()]
            for _ in 0..<20 { st.migrate(dt: 50, config: cfg, riparianAt: rip) }
            return st.channels[0].sinuosity
        }
        let bare = grownSinuosity { _ in 0 }
        let forested = grownSinuosity { _ in 1 }
        XCTAssertGreaterThan(bare, 1.0, "Referenzlauf müsste Schlingen aufbauen")
        XCTAssertLessThan(forested, bare, "bewaldetes Ufer muss langsamer migrieren")
        // Kohäsion 0.5 × riparian 1.0 halbiert die Rate — der Effekt muss
        // deutlich sein, nicht nur Rundungsrauschen.
        XCTAssertLessThan((forested - 1), (bare - 1) * 0.8)
    }

    /// Kohäsion 0 (gepinnter Alt-Zustand) ist ein exakter No-Op: gleiche
    /// Trajektorie wie ganz ohne riparianAt-Callback.
    func testCohesionZeroIsNoOp() {
        var cfg = SimConfig(); cfg.n = 96; cfg.world = calibrationWorld
        cfg.meanderMigration = 5.0e-5
        cfg.meanderCohesion = 0
        let a = MeanderState(); a.channels = [sineChannel()]
        let b = MeanderState(); b.channels = [sineChannel()]
        for _ in 0..<10 {
            a.migrate(dt: 50, config: cfg)
            b.migrate(dt: 50, config: cfg, riparianAt: { _ in 1 })
        }
        XCTAssertEqual(a.channels[0].nodes, b.channels[0].nodes)
    }

    // MARK: - Stufe 3: Flood-Kill

    /// Sucht eine dicht bewachsene Land-Zelle abseits des Rands.
    private func pickVegetatedCell(_ t: Terrain) -> Int {
        let n = t.cfg.n
        for j in 10..<(n - 10) {
            for i in 10..<(n - 10) {
                let k = j * n + i
                if t.veg[k] > 0.45 && t.h[k] > t.cfg.sea + 0.05 { return k }
            }
        }
        return -1
    }

    /// Tief überflutete Zellen verlieren ihre Vegetation mit τ_kill (~3τ bis
    /// praktisch kahl) — nicht mit der trägen 250a-Relaxation.
    func testFloodKillClearsVegetation() {
        var c = SimConfig(); c.n = 96; c.world = calibrationWorld
        let t = Terrain(config: c, seed: 1337)
        let pick = pickVegetatedCell(t)
        XCTAssertGreaterThanOrEqual(pick, 0, "keine bewachsene Zelle gefunden — Test leer")
        let n = c.n
        let pi = pick % n, pj = pick / n
        let vBefore = t.veg[pick]
        // Senke graben → Priority-Flood pondet sie → Flood-Kill-Regime.
        for _ in 0..<40 {
            t.sculpt(gx: Double(pi), gz: Double(pj), radiusWorld: 5 * c.cellSize, dir: -1)
        }
        t.computeFlow()
        XCTAssertGreaterThan(t.hf[pick] - t.h[pick], c.vegFloodKillDepth,
                             "Senke pondet nicht — Test-Setup kaputt")
        t.updateVegetation(years: 3 * c.vegFloodKillYears)
        XCTAssertLessThan(t.veg[pick], vBefore * 0.1,
                          "Flood-Kill wirkt nicht (\(vBefore) → \(t.veg[pick]))")
    }

    /// Nach dem Ende der Störung wächst die Fläche innerhalb ~3·τ wieder zu
    /// (Sukzession: Samen-Druck der intakten Nachbarn + Relaxation).
    func testRegrowthAfterKill() {
        var c = SimConfig(); c.n = 96; c.world = calibrationWorld
        // Isoliert die VEGETATIONS-Relaxation: der Störungs-/Regenerationspfad
        // (Issue #26) hält frisch umgegrabenen Boden bewusst über sein
        // Abklingfenster kahl und wird über `step()` abgebaut — dieser Test
        // ruft aber nur `updateVegetation` und würde sonst eine Störung messen,
        // die er nie beenden kann. Eigene Wächter: `FlattenRegeneration`.
        c.disturbanceEnabled = false
        let t = Terrain(config: c, seed: 1337)
        let pick = pickVegetatedCell(t)
        XCTAssertGreaterThanOrEqual(pick, 0)
        let n = c.n
        let pi = pick % n, pj = pick / n
        let vBefore = t.veg[pick]
        let hBefore = t.h[pick]
        for _ in 0..<40 {
            t.sculpt(gx: Double(pi), gz: Double(pj), radiusWorld: 5 * c.cellSize, dir: -1)
        }
        t.computeFlow()
        t.updateVegetation(years: 3 * c.vegFloodKillYears) // Störung: Fläche stirbt
        XCTAssertLessThan(t.veg[pick], 0.1)
        // Störung beenden: Senke wieder auf die alte Höhe ziehen.
        for _ in 0..<200 {
            t.flatten(gx: Double(pi), gz: Double(pj), radiusWorld: 6 * c.cellSize,
                      targetHeight: hBefore)
        }
        t.computeFlow()
        XCTAssertLessThanOrEqual(t.hf[pick] - t.h[pick], 0.015, "Senke pondet noch — Setup")
        // ~3τ in Teilschritten (f < 1, echte Relaxations-Dynamik statt Sprung).
        for _ in 0..<6 { t.updateVegetation(years: 125) }
        XCTAssertGreaterThan(t.veg[pick], vBefore * 0.5,
                             "Regrünung zu langsam (\(vBefore) → \(t.veg[pick]))")
    }

    // MARK: - Stufe 3: kein Spontanwald

    /// Geografisch kahle Standorte (Ziel ≈ 0: steil/hoch/nass) bleiben kahl,
    /// auch wenn direkt daneben dichter Bewuchs steht — der Samen-Druck der
    /// Sukzession ist auf bewohnbare Standorte gegated.
    func testBareSitesStayBareDespiteSeeds() {
        var c = SimConfig(); c.n = 96; c.world = calibrationWorld
        let t = Terrain(config: c, seed: 1337)
        let n = c.n
        for _ in 0..<5 { t.updateVegetation(years: 250) }
        var checked = 0
        for j in 2..<(n - 2) {
            for i in 2..<(n - 2) {
                let k = j * n + i
                // Geografisches Ziel aus DERSELBEN Quelle wie updateVegetation
                // (Issue #4) — der Test hielt vorher eine dritte Kopie der Formel
                // und wäre bei jeder Änderung der Höhengrenzen still falsch geworden.
                let v = t.h[k]
                let bands = t.heightBands
                var target = 0.0
                if v > c.sea + 0.005 && v < bands.vegNone && t.hf[k] - t.h[k] <= 0.015 {
                    target = Terrain.vegetationSuitability(
                        height: v, slope: Terrain.macroSlope(t.h, k, n),
                        rain: t.rain[k], bands: bands)
                }
                guard target < 0.01 else { continue }
                var seed = 0.0
                for dj in -2...2 {
                    for di in -2...2 { seed = max(seed, t.veg[(j + dj) * n + i + di]) }
                }
                guard seed > 0.3 else { continue }
                checked += 1
                XCTAssertLessThan(t.veg[k], 0.08, "Spontanwald auf kahlem Standort (\(i),\(j))")
            }
        }
        XCTAssertGreaterThan(checked, 0, "keine kahle Zelle mit Samen-Druck gefunden — Test leer")
    }

    // MARK: - Stufe 3: Ufer-Kill

    /// Frisch vom Mäander-Pass gestempelte Bett-Zellen verlieren ihre
    /// Vegetation komplett (Wurzel-Wegriss); der Mini-Schritt danach lässt der
    /// Regrünung keine Zeit (f ≈ 0.004) — veg muss dort ≈ 0 sein.
    func testMeanderStampKillsBedVegetation() {
        var c = SimConfig(); c.n = 96; c.world = calibrationWorld
        let t = Terrain(config: c, seed: 1337)
        for _ in 0..<6 { t.step(dtYears: 500) }
        t.step(dtYears: 1)
        var bed = 0
        for k in 0..<c.count where t.isChannel[k] {
            bed += 1
            XCTAssertLessThan(t.veg[k], 0.02, "Bett-Zelle \(k) behielt Vegetation")
        }
        XCTAssertGreaterThan(bed, 0, "keine Kanal-Zellen gestempelt — Test leer")
    }

    // MARK: - Randfälle

    /// Bei `vegDispersalRadius = 0` ist das 1×1-Nachbarschafts-Maximum die Zelle
    /// selbst (`veg[k]`) — nicht ein veralteter `vegScratch`-Rest aus dem
    /// vorherigen `updateVegClass`-Aufruf. Zwei aufeinanderfolgende Aufrufe
    /// dürfen weder Flussnähe in Nachbarzellen einschleppen noch von einem
    /// Snapshot-Restore abweichen.
    func testZeroDispersalRadiusReadsOwnVegWithoutScratchLeakAcrossCalls() {
        var c = SimConfig()
        c.n = 16
        c.world = calibrationWorld
        c.vegDispersalRadius = 0
        c.vegDispersalStrength = 0.75
        c.disturbanceEnabled = false
        c.heightBandsOverride = .legacyAbsolute

        let t = Terrain(allocating: c, seed: 1337)
        var s = t.state
        s.h = [Double](repeating: c.sea + 0.1, count: c.count)
        s.hf = s.h
        s.rain = [Double](repeating: 0.1, count: c.count)
        s.area[8 * c.n + 8] = c.braidMinCells * c.cellSize * c.cellSize + 1
        // Vorbewachsene Zelle (4, 4) prüft Selbst-Samen-Druck (0.9 * 0.75 = 0.675),
        // ohne auf die Nachbarzelle (4, 5) überzugreifen.
        s.veg[4 * c.n + 4] = 0.9
        t.restore(s)
        // Eignung der flachen Testfläche aus derselben Quelle wie die Sim, nicht
        // als Literal: eine Kalibrier-Änderung soll den Wächter nicht kippen.
        let suit = Terrain.vegetationSuitability(height: c.sea + 0.1, slope: 0,
                                                 rain: 0.1, bands: t.heightBands)
        // Vorbedingungen des Samen-Drucks in der Sim (bewohnbar, Ziel > 0.05),
        // dazu Eignung unter dem Selbst-Samen-Druck 0.9 · 0.75.
        XCTAssertLessThan(c.sea + 0.1, t.heightBands.vegNone)
        XCTAssertGreaterThan(suit, 0.05)
        XCTAssertLessThan(suit, 0.9 * 0.75)

        // 1. Aufruf: kein Nachbarschafts-Übertrag, nur eigene veg bzw. Eignung.
        t.updateVegetation(years: 10_000)
        XCTAssertEqual(t.veg[4 * c.n + 4], 0.9 * 0.75, accuracy: 1e-12)
        XCTAssertEqual(t.veg[4 * c.n + 5], suit, accuracy: 1e-12)
        XCTAssertEqual(t.veg[9 * c.n + 8], suit, accuracy: 1e-12)
        XCTAssertEqual(t.veg[10 * c.n + 8], suit, accuracy: 1e-12)

        // Gegenprobe: Snapshot-Restore vor dem 2. Aufruf leert vegScratch;
        // beide Pfade müssen bit-identisch bleiben (kein Zustand im Scratch).
        let restored = Terrain(allocating: c, seed: 1337)
        restored.restore(t.state)

        // 2. Aufruf: vegScratch aus updateVegClass darf nicht als Samen-Druck wirken.
        t.updateVegetation(years: 10_000)
        restored.updateVegetation(years: 10_000)
        // Nur die Wasserzeile j = 8 trägt nach Pass 1 von `updateVegClass` einen
        // Scratch-Rest ungleich 0 (1.0 bzw. 0.65 daneben); mit Leck stünde dort
        // 0.75 bzw. 0.4875 statt der Eignung.
        XCTAssertEqual(t.veg[8 * c.n + 8], suit, accuracy: 1e-12)
        XCTAssertEqual(t.veg[8 * c.n + 9], suit, accuracy: 1e-12)
        XCTAssertEqual(t.veg[9 * c.n + 8], suit, accuracy: 1e-12)
        XCTAssertEqual(t.veg[10 * c.n + 8], suit, accuracy: 1e-12)
        XCTAssertEqual(t.veg[10 * c.n + 10], suit, accuracy: 1e-12)
        XCTAssertEqual(t.veg[4 * c.n + 5], suit, accuracy: 1e-12)
        XCTAssertEqual(t.veg, restored.veg)
        XCTAssertEqual(t.vegClass, restored.vegClass)
        XCTAssertEqual(t.state.riparian, restored.state.riparian)
    }

    /// Äquivalenz-Wächter (PR #229): Die separable 7×7-Tschebyschow-Dilatation
    /// in `updateVegClass` (Pass 1 + Pass 2) muss für alle Gittergrößen und
    /// Randfälle bit-identisch zu drei Runden der alten 3×3-`dilateDamped` sein.
    func testSeparableRiparianDilationMatchesThreeRoundOracle() {
        func dilateDampedOracle(_ mask: [Double], n: Int) -> [Double] {
            var src = mask
            var dst = [Double](repeating: 0, count: n * n)
            for _ in 0..<3 {
                for j in 0..<n {
                    for i in 0..<n {
                        let k = j * n + i
                        var m = 0.0
                        for dj in -1...1 {
                            let nj = j + dj
                            guard nj >= 0 && nj < n else { continue }
                            for di in -1...1 {
                                let ni = i + di
                                guard ni >= 0 && ni < n, !(di == 0 && dj == 0) else { continue }
                                m = max(m, src[nj * n + ni])
                            }
                        }
                        dst[k] = max(src[k], 0.65 * m)
                    }
                }
                swap(&src, &dst)
            }
            return src
        }

        func verifyMask(n: Int, mask: [Bool], standingWater: [Bool], label: String) {
            var c = SimConfig()
            c.n = n
            c.world = calibrationWorld
            c.vegDispersalStrength = 0
            c.disturbanceEnabled = false
            c.heightBandsOverride = .legacyAbsolute

            let minA = c.braidMinCells * c.cellSize * c.cellSize
            let t = Terrain(allocating: c, seed: 1337)
            var s = t.state
            s.h = [Double](repeating: c.sea + 0.1, count: c.count)
            s.hf = s.h
            s.area = [Double](repeating: 0, count: c.count)
            for k in 0..<c.count {
                if mask[k] {
                    if standingWater[k] {
                        s.hf[k] = s.h[k] + 0.05
                    } else {
                        s.area[k] = minA + 1
                    }
                } else if minA == 0 {
                    // Bei n == 1 ist cellSize == 0 → minA == 0; area == 0 wäre
                    // sonst ≥ minA. Unter Meeresspiegel bleibt die Zelle trocken.
                    s.h[k] = c.sea - 0.1
                    s.hf[k] = s.h[k]
                }
            }
            t.restore(s)
            t.updateVegetation(years: 0)

            let expected = dilateDampedOracle(mask.map { $0 ? 1.0 : 0.0 }, n: n)
            let actual = t.state.riparian
            XCTAssertEqual(actual.count, expected.count, label)
            for k in 0..<expected.count {
                XCTAssertEqual(actual[k].bitPattern, expected[k].bitPattern,
                               "\(label) n=\(n) k=\(k): actual=\(actual[k]) expected=\(expected[k])")
            }
        }

        var rng: UInt64 = 0x5EED_C0DE_1234_5678
        func nextBit(threshold: UInt64) -> Bool {
            rng = rng &* 6364136223846793005 &+ 1442695040888963407
            return (rng >> 32) < threshold
        }

        for n in [1, 2, 3, 5, 7, 8, 16] {
            let cnt = n * n
            let none = [Bool](repeating: false, count: cnt)

            // 1. Komplett wasserfrei (prüft !anyWater-Abkürzung in jeder Zeile).
            verifyMask(n: n, mask: none, standingWater: none, label: "empty")

            // 2. Einzelne Wasserzellen an allen vier Ecken und in der Mitte.
            let probes = [(0, 0), (0, n - 1), (n - 1, 0), (n - 1, n - 1), (n / 2, n / 2)]
            for (j, i) in probes {
                var m = none
                m[j * n + i] = true
                verifyMask(n: n, mask: m, standingWater: none, label: "single(\(j),\(i))")
            }

            // 3. Zufällige dünne (~8 %, mit wasserfreien Zeilen) und dichte (~35 %)
            //    Masken mit gemischtem area- und stehendem Wasser-Auslöser.
            for (name, pct) in [("sparse", UInt64(343_597_384)), ("dense", UInt64(1_503_238_553))] {
                var m = none
                var sw = none
                for k in 0..<cnt {
                    m[k] = nextBit(threshold: pct)
                    sw[k] = nextBit(threshold: UInt64(1) << 31)
                }
                verifyMask(n: n, mask: m, standingWater: sw, label: name)
            }
        }
    }

    /// Äquivalenz-Wächter (PR #229): Die fusionierte 5-Zeilen-Reduktion im
    /// vertikalen Dispersal-Pass (`dr == 2`) muss bit-identisch zum naiven
    /// 5×5-Box-Maximum sein, geprüft auf den Innenzellen `2..<n-2` (n = 5, 7, 16).
    /// Nur diese liest die Hauptschleife von `updateVegetation`; die Randzeilen
    /// des vertikalen Passes erreichen kein beobachtbares Ergebnis.
    func testDispersalFusedVerticalMaxMatchesNaiveBoxOracle() {
        var rng: UInt64 = 0xD15A_B1E5_9876_5432
        func nextUnit() -> Double {
            rng = rng &* 6364136223846793005 &+ 1442695040888963407
            return Double(rng >> 11) / Double(UInt64(1) << 53)
        }

        for n in [5, 7, 16] {
            var c = SimConfig()
            c.n = n
            c.world = calibrationWorld
            c.vegDispersalRadius = 2
            c.vegDispersalStrength = 0.85
            c.disturbanceEnabled = false
            c.heightBandsOverride = .legacyAbsolute

            let t = Terrain(allocating: c, seed: 1337)
            var s = t.state
            s.h = [Double](repeating: c.sea + 0.1, count: c.count)
            s.hf = s.h
            s.rain = [Double](repeating: 0.1, count: c.count)
            for k in 0..<c.count {
                s.veg[k] = nextUnit() < 0.25 ? nextUnit() : 0.0
            }
            let vegBefore = s.veg
            t.restore(s)

            let years = 100.0
            let f = Terrain.relaxFraction(dt: years, tau: c.vegTimeConstant)
            t.updateVegetation(years: years)

            let bands = t.heightBands
            let suit = Terrain.vegetationSuitability(height: c.sea + 0.1, slope: 0,
                                                     rain: 0.1, bands: bands)
            // Vorbedingungen des Samen-Drucks in der Sim (bewohnbar, Ziel > 0.05):
            // sonst wäre ein Fehlschlag eine verschobene Kalibrierung, keine
            // Abweichung der fusionierten Reduktion.
            XCTAssertLessThan(c.sea + 0.1, bands.vegNone)
            XCTAssertGreaterThan(suit, 0.05)
            for j in 2..<(n - 2) {
                for i in 2..<(n - 2) {
                    let k = j * n + i
                    var boxMax = 0.0
                    for dj in -2...2 {
                        for di in -2...2 {
                            boxMax = max(boxMax, vegBefore[(j + dj) * n + (i + di)])
                        }
                    }
                    let target = max(suit, boxMax * c.vegDispersalStrength)
                    let expected = vegBefore[k] + (target - vegBefore[k]) * f
                    XCTAssertEqual(t.veg[k].bitPattern, expected.bitPattern,
                                   "n=\(n) (\(j),\(i)): actual=\(t.veg[k]) expected=\(expected)")
                }
            }
        }
    }
}
