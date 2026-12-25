import XCTest
@testable import SimCore

/// Wächter der Kopplung Mäandergürtel ↔ D8-Entwässerung (Issue #187,
/// `Terrain.coupleBeltToDrainage`). Messreihe: docs/zielbild-measurements.md
/// § Gürtel und Entwässerung: Avulsion (#187).
final class BeltCouplingTests: XCTestCase {
    /// Die erste Prüfung liegt bei Jahr 0, die folgenden höchstens einen
    /// kleinen Aufruf hinter der gemeinsamen 1000-Jahr-Marke. Ein Abzählen
    /// bis zum SchrittENDE würde dt 100 um 900 Jahre gegen dt 1000 verschieben.
    func testCouplingClockUsesYearsAndKeepsTheRemainder() {
        for dt in [15.0, 100, 1000] {
            let t = Terrain(allocating: renderConfig(n: 8), seed: 1)
            var s = t.state
            s.beltCouplingCarry = t.cfg.meanderBeltCouplingYears
            t.restore(s)
            var time = 0.0, events: [Double] = []
            while time < 10_000 {
                let sub = min(dt, 10_000 - time)
                let span = t.beltCouplingStep(dt: sub)
                if span > 0 {
                    XCTAssertEqual(span, 1000)
                    events.append(time)
                }
                time += sub
            }
            XCTAssertEqual(events.count, 10)
            for (i, time) in events.enumerated() {
                XCTAssertGreaterThanOrEqual(time, Double(i) * 1000)
                XCTAssertLessThan(time, Double(i) * 1000 + dt)
            }
            XCTAssertEqual(t.state.beltCouplingCarry, 1000)
        }
    }

    func testLongCouplingStepKeepsTheWholeAvulsionExposure() {
        let t = Terrain(allocating: renderConfig(n: 8), seed: 1)
        var s = t.state
        s.beltCouplingCarry = 1000
        t.restore(s)
        XCTAssertEqual(t.beltCouplingStep(dt: 10_000), 10_000)
        XCTAssertEqual(t.beltCouplingStep(dt: 10_000), 10_000)
        XCTAssertEqual(t.beltCouplingStep(dt: 15), 1000,
                       "der kleine Folgeschritt darf die letzten 10.000 Jahre nicht erneut abrechnen")
    }

    func testChangingStepSizesConservesCouplingExposure() {
        let t = Terrain(allocating: renderConfig(n: 8), seed: 1)
        var s = t.state
        s.beltCouplingCarry = 1000
        t.restore(s)
        var elapsed = 0.0, exposure = 0.0
        for dt in [15.0, 1000, 15, 100, 10_000, 15, 100, 1000, 15] {
            elapsed += dt
            exposure += t.beltCouplingStep(dt: dt)
            XCTAssertEqual(exposure + t.state.beltCouplingCarry, 1000 + elapsed,
                           "Zeitraffer/Sprung-Wechsel erzeugt oder verliert Avulsionszeit")
            XCTAssertGreaterThanOrEqual(t.state.beltCouplingCarry, 0)
        }
    }

    /// Kunstwelt: ein V-Tal entlang Zeile 30, nach Osten fallend. Jede Zelle
    /// entwässert ins Tal, das Tal nach Osten an den Rand — EIN Fluss.
    private func valleyWorld(_ configure: (inout SimConfig) -> Void = { _ in }) -> Terrain {
        var c = renderConfig(n: 64)
        c.meanderBeltMinCells = 100
        configure(&c)
        let t = Terrain(allocating: c, seed: 1)
        var s = t.state
        let n = c.n
        for j in 0..<n {
            for i in 0..<n {
                s.h[j * n + i] = 0.6 - 0.002 * Double(i) + 0.003 * abs(Double(j) - 30)
            }
        }
        s.hf = s.h
        s.waterLevel = s.h
        t.restore(s)
        t.computeFlow()
        return t
    }

    /// Eine Linie, die dem Tal bis x = 20 folgt, dann bis x = 50 auf Zeile 40
    /// ausweicht (zehn Zellen neben dem Fluss, länger als
    /// `meanderBeltAbandonMinWidths`) und danach zurückkehrt — mit einem
    /// geerbten, viel zu großen Abfluss.
    private func detourLine(_ t: Terrain) -> RiverChannel {
        var pts: [MeanderNode] = []
        for x in 4...20 { pts.append(MeanderNode(x: Double(x), z: 30)) }
        for z in 31...40 { pts.append(MeanderNode(x: 20.5, z: Double(z))) }
        for x in 21...50 { pts.append(MeanderNode(x: Double(x), z: 40)) }
        for z in stride(from: 39, through: 31, by: -1) { pts.append(MeanderNode(x: 50.5, z: Double(z))) }
        for x in 51...60 { pts.append(MeanderNode(x: Double(x), z: 30)) }
        return t.meander.resampled(RiverChannel(nodes: pts, discharge: Array(repeating: 50_000, count: pts.count)),
                                   config: t.cfg)
    }

    /// Avulsion: das abgekoppelte Stück wird durch den D8-Weg ersetzt, das
    /// verlassene Gerinne wird Altarm, und der Abfluss kommt aus dem D8-Netz,
    /// nicht aus dem geerbten Wert. Der gekoppelte Oberlauf bleibt, wo er war.
    func testDetachedStretchAvulsesIntoTheDrainage() {
        let t = valleyWorld { $0.meanderBeltAvulsionYears = 0 }
        let line = detourLine(t)
        t.meander.channels = [line]
        t.coupleBeltForTests(dt: 100)
        let cellArea = t.cfg.cellSize * t.cfg.cellSize
        XCTAssertEqual(t.meander.avulsions, 1, "das Stück auf Zeile 40 muss springen")
        XCTAssertEqual(t.meander.oxbows.count, 1, "das verlassene Gerinne wird Altarm")
        XCTAssertTrue(t.meander.oxbows.first?.contains { $0.z > 39 } ?? false, "Altarm = altes Stück auf Zeile 40")
        guard let main = t.meander.channels.max(by: { ($0.discharge.last ?? 0) < ($1.discharge.last ?? 0) }) else {
            return XCTFail("kein Lauf")
        }
        // Im Tal heißt: innerhalb der Kopplungs-Reichweite (halbe Breite plus
        // Spielraum) — die Rampe am Absprung liegt darin und bleibt.
        let off = main.nodes.filter { $0.x > 6 && $0.x < 60 }.map { abs($0.z - 30) }.max() ?? .infinity
        let reach = 0.5 * MeanderState.beltWidthCells(discharge: main.discharge.max()!, config: t.cfg)
            + t.cfg.meanderBeltCouplingSlackCells
        XCTAssertLessThanOrEqual(off, reach, "Lauf liegt nicht im Tal (größter Abstand \(off) Zellen)")
        // Kein Erben: der Abfluss ist das Einzugsgebiet unter dem Lauf.
        let maxArea = t.area.max()! / cellArea
        XCTAssertLessThanOrEqual(main.discharge.max()!, maxArea * 1.0001, "Abfluss geerbt statt aus D8")
        // Der gekoppelte Oberlauf bleibt an seiner Stelle (bis auf das
        // Neu-Abtasten an der Ecke vor dem Absprung).
        let upper = main.nodes.filter { $0.x > 5 && $0.x < 17 }
        XCTAssertFalse(upper.isEmpty)
        XCTAssertTrue(upper.allSatisfy { abs($0.z - 30) < 1e-6 }, "gekoppelter Oberlauf verschoben: \(upper.filter { abs($0.z - 30) >= 1e-6 })")
    }

    /// Avulsion ist ein Ereignis mit Rate 1/τ (`meanderBeltAvulsionYears`):
    /// eine Abkopplung, die nur einen kurzen Schritt besteht, springt bei sehr
    /// großem τ nicht — die Linie behält ihren Umweg, ihr Abfluss kommt
    /// trotzdem aus D8 und nicht aus dem geerbten Wert.
    func testAvulsionIsARateNotATrigger() {
        let t = valleyWorld { $0.meanderBeltAvulsionYears = 1e12 }
        t.meander.channels = [detourLine(t)]
        t.coupleBeltForTests(dt: 100)
        XCTAssertEqual(t.meander.avulsions, 0)
        let cellArea = t.cfg.cellSize * t.cfg.cellSize
        guard let main = t.meander.channels.max(by: { $0.nodes.count < $1.nodes.count }) else { return XCTFail() }
        XCTAssertTrue(main.nodes.contains { $0.z > 39 }, "Umweg ohne Avulsion verschwunden")
        XCTAssertLessThanOrEqual(main.discharge.max()!, t.area.max()! / cellArea * 1.0001, "Abfluss geerbt")
    }

    func testCouplingPreservesBendsAcrossStepSizes() {
        var values: [Double] = []
        for dt in [15.0, 100, 1000] {
            let t = valleyWorld { $0.meanderBeltAvulsionYears = 1e12 }
            t.meander.channels = [detourLine(t)]
            var elapsed = 0.0
            while elapsed < 1000 {
                let sub = min(dt, 1000 - elapsed)
                t.coupleBeltForTests(dt: sub)
                elapsed += sub
            }
            let main = t.meander.channels.max { $0.length < $1.length }!
            values.append(main.sinuosity)
            print("[BELT-DT] feste Entwässerung dt \(dt): sinu \(main.sinuosity), ersetzt \(t.meander.coupledInserted)")
        }
        XCTAssertLessThan((values.max()! - values.min()!) / values.max()!, 0.02,
                          "Kopplung glättet die Bögen mit jeder Prüfung: \(values)")
    }

    /// Eine Linie ganz ohne D8-Wasser darunter verschwindet; der Fluss bekommt
    /// seine Linie aus dem D8-Netz (auch nach einem Pinselstrich, der die alte
    /// Linie löscht, Review #187).
    func testRiverWithoutLineIsRetraced() {
        let t = valleyWorld()
        t.meander.channels = [RiverChannel(nodes: (4...60).map { MeanderNode(x: Double($0), z: 50) },
                                           discharge: Array(repeating: 50_000, count: 57))]
        t.coupleBeltForTests(dt: 100)
        // (Am Ostrand läuft ein echter D8-Lauf den Gitterrand entlang zum Tal.)
        let stray = t.meander.channels.filter { $0.nodes.contains { $0.z > 45 && $0.x > 10 && $0.x < 55 } }
        XCTAssertTrue(stray.isEmpty, "Linie ohne Fluss überlebt: \(stray.map { "\($0.nodes.first!)…\($0.nodes.last!) Q \($0.discharge.last!)" })")
        XCTAssertTrue(t.meander.channels.contains { ch in
            ch.nodes.count > 20 && ch.nodes.allSatisfy { abs($0.z - 30) < 1.0 } }, "Talfluss ohne Linie")
    }

    /// Ein Pinselstrich darf das Wieder-Trassieren nicht bis zum nächsten
    /// 1000-Jahr-Termin verzögern. Der echte Schritt muss nach dem Verwerfen
    /// gestörter Linien noch im selben Aufruf neu koppeln.
    func testDisturbedLineForcesCouplingBeforeTheNextTick() {
        let t = valleyWorld()
        t.coupleBeltForTests(dt: 1000)
        var s = t.state
        s.rock = s.h
        s.beltCouplingCarry = 0
        s.disturbActive = true
        for z in 28...32 { for x in 28...36 { s.disturb[z * t.cfg.n + x] = 1 } }
        t.restore(s)
        SimProfile.reset()
        SimProfile.enabled = true
        defer { SimProfile.enabled = false; SimProfile.reset() }
        t.step(dtYears: 15)
        XCTAssertGreaterThan(SimProfile.counts["belt.couple.build"] ?? 0, 0,
                             "Pinselstrich wartet auf den nächsten regulären Kopplungstermin")
    }

    /// Gürtel mit wandernden Läufen auf kleinem Gitter (`meanderBeltMinCells`
    /// = 100, wie `WorldSnapshotTests`): `testDeterminism` (n = 96) hat keinen
    /// wandernden Lauf und bewacht den Gürtel nicht (Review #187).
    private func beltConfig() -> SimConfig {
        var c = renderConfig(n: 128)
        c.meanderBeltMinCells = 100
        return c
    }

    /// Sechs Seeds und gemeinsame Stützstellen: einzelne Realisierungen auf
    /// dem groben Gitter streuen mit der System-libm. Die Ersetzungszahl muss
    /// Jahre zählen; das Sinuositäts-Mittel darf dabei nicht auseinanderlaufen.
    func testBeltStatisticsAreStepSizeIndependent() {
        var means: [Double] = []
        var replacements: [Int] = []
        for dt in [15.0, 100, 1000] {
            var sum = 0.0, count = 0, inserted = 0
            for seed: UInt32 in [1337, 42, 20, 7, 99, 123] {
                var c = beltConfig()
                c.meanderBeltRate = calibrationBeltDtRate
                c.meanderBeltKernelWidths = calibrationBeltDtKernelWidths
                let t = Terrain(config: c, seed: seed)
                for target in [4000.0, 6000, 8000] {
                    while t.years < target {
                        t.step(dtYears: min(dt, target - t.years))
                    }
                    let mobile = t.meander.channels.filter { MeanderState.migrates($0, t.cfg) }
                    XCTAssertFalse(mobile.isEmpty, "Testaufbau ohne wandernden Lauf")
                    sum += mobile.reduce(0) { $0 + $1.sinuosity } / Double(max(1, mobile.count))
                    count += 1
                }
                inserted += t.meander.coupledInserted
            }
            means.append(sum / Double(count))
            replacements.append(inserted)
            print("[BELT-DT] dt \(dt): Sechser-Mittel \(means.last!), ersetzt \(inserted)")
        }
        XCTAssertLessThan(means.max()! - means.min()!, 0.1,
                          "Gürtel-Statistik hängt am Aufruftakt: \(means)")
        XCTAssertLessThan(Double(replacements.max()!), 3 * Double(replacements.min()!),
                          "Ersetzungen zählen Aufrufe statt Jahre: \(replacements)")
    }

    func testBeltIsDeterministic() {
        let a = Terrain(config: beltConfig(), seed: 4242), b = Terrain(config: beltConfig(), seed: 4242)
        for _ in 0..<6 { a.step(dtYears: 1000); b.step(dtYears: 1000) }
        XCTAssertGreaterThan(a.meander.channels.filter { MeanderState.migrates($0, a.cfg) }.count, 0,
                             "Testaufbau: kein wandernder Lauf")
        XCTAssertGreaterThan(a.barAge.filter { $0 >= 0 }.count, 0, "Testaufbau: keine Bank")
        XCTAssertEqual(a.fingerprint(), b.fingerprint(), "Gürtel nicht deterministisch")
    }

    /// Alter je Teilschritt (Review #187): nach EINEM 1000-Jahr-Schritt tragen
    /// die neuen Bänke ihr Alter am Schrittende (0 … 1000), nicht alle 0 — und
    /// die Verteilung gleicht der aus zehn 100-Jahr-Schritten. Vorher lagen
    /// gemessen alle 9971 neuen Bankzellen bei exakt 0.
    func testBarAgesFollowTheSubsteps() {
        func youngAges(_ dt: Double) -> [Double] {
            let t = Terrain(config: beltConfig(), seed: 1337)
            for _ in 0..<4 { t.step(dtYears: 1000) }
            for _ in 0..<Int(1000 / dt) { t.step(dtYears: dt) }
            return t.barAge.filter { $0 >= 0 && $0 < 1000 }
        }
        let big = youngAges(1000), small = youngAges(100)
        XCTAssertGreaterThan(big.count, 50, "Testaufbau: kaum junge Bänke")
        let zeroShare = Double(big.filter { $0 == 0 }.count) / Double(big.count)
        let meanBig = big.reduce(0, +) / Double(big.count)
        let meanSmall = small.reduce(0, +) / Double(max(1, small.count))
        print(String(format: "[BELT-ALTER] junge Bänke dt 1000: %d (Alter 0: %.0f%%, Mittel %.0f J.) | dt 100: %d (Mittel %.0f J.)",
                     big.count, 100 * zeroShare, meanBig, small.count, meanSmall))
        XCTAssertLessThan(zeroShare, 0.5, "Bänke eines großen Schritts tragen alle Alter 0")
        XCTAssertGreaterThan(meanBig, 0.5 * meanSmall, "Altersverteilung hängt an der Schrittweite")
        XCTAssertLessThan(meanBig, 2.0 * meanSmall, "Altersverteilung hängt an der Schrittweite")
    }
}
