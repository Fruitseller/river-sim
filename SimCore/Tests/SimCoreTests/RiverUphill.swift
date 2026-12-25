import XCTest
@testable import SimCore
@testable import SimRender

/// Wächter: ein Fluss-Band steigt stromab nicht sichtbar an
/// (`WaterRender.ribbonUphillFade`). Kunstwelt: eine nach Osten fallende Ebene,
/// darauf eine Zentrumslinie entlang Zeile 24, die über einen 72 m hohen
/// Rücken läuft (so wie eine abgekoppelte Gürtel-Linie im Zeitraffer eine
/// Talwand hinaufläuft). Das D8-Netz darunter ist ein Strahler-3-Baum, damit
/// das Band überhaupt emittiert wird.
final class RibbonUphillTests: XCTestCase {
    private func ridgeWorld(ridge: Double) -> Terrain {
        let config = renderConfig(n: 64)
        let n = config.n, cellArea = config.cellSize * config.cellSize
        let terrain = Terrain(allocating: config, seed: 1337)
        var state = terrain.state
        for j in 0..<n {
            for i in 0..<n {
                let k = j * n + i
                let x = Double(i)
                let bump = x > 24 && x < 34 ? ridge * sin(Double.pi * (x - 24) / 10) : 0
                state.h[k] = 0.3 - 0.0005 * x + bump
                state.receiver[k] = -1
                state.area[k] = 0
                state.areaMFD[k] = 0
                state.streamMap[k] = 0
            }
        }
        state.hf = state.h
        state.waterLevel = state.h
        // Strahler-3-Baum: (8,24) und (9,23) → (9,24) [Ordnung 2];
        // (10,22) und (11,22) → (10,23) [2]; beide → (10,24) [3]; die Zeile fließt ostwärts.
        func link(_ a: (Int, Int), _ b: (Int, Int)) {
            state.receiver[a.1 * n + a.0] = Int32(b.1 * n + b.0)
            state.area[a.1 * n + a.0] = 200 * cellArea
            state.area[b.1 * n + b.0] = 200 * cellArea
        }
        link((9, 23), (9, 24)); link((10, 22), (10, 23)); link((11, 22), (10, 23)); link((10, 23), (10, 24))
        for i in 8..<(n - 2) { link((i, 24), (i + 1, 24)) }
        terrain.restore(state)
        terrain.meander.channels = [
            RiverChannel(nodes: (8..<60).map { MeanderNode(x: Double($0), z: 24) },
                         discharge: Array(repeating: 20 * config.renderMinCells, count: 52))
        ]
        return terrain
    }

    /// (Gitter-x der Mitte, Geländehöhe unter der Mitte, Deckkraft) je Stützpunkt des Fluss-Bands.
    private func riverPairs(_ t: Terrain) -> [(x: Double, ground: Double, alpha: Double)] {
        let bands = RiverRibbonRenderer().build(t)
        XCTAssertEqual(bands.bandChannelFlags, [true], "Gegenprobe: die Linie muss ein Band bekommen")
        return bands.strips[0].points.map { ($0.x, bilinearGrid(t.h, $0.x, $0.z, n: t.cfg.n), $0.alpha) }
    }

    func testRiverBandDoesNotClimbAboveItsUpstreamWater() {
        let pairs = riverPairs(ridgeWorld(ridge: 0.03))
        var lowest = Double.infinity, climbing = 0, worst = 0.0
        for p in pairs {
            let rise = p.ground - lowest
            if rise > WaterRender.ribbonUphillFadeEnd + 1e-4 && p.alpha > 0.01 {
                climbing += 1
                worst = max(worst, rise)
            }
            lowest = min(lowest, p.ground)
        }
        XCTAssertEqual(climbing, 0, String(format: "Band läuft sichtbar bergauf: %d Stützpunkte, bis %.4f über dem Spiegel stromauf",
                                           climbing, worst))
        // Hinter dem Rücken liegt das Gelände wieder unter dem Lauf davor: dort
        // ist es wieder Wasser, das Band darf nicht ganz verschwinden.
        XCTAssertTrue(pairs.contains { $0.x > 36 && $0.x < 44 && $0.alpha > 0.5 },
                      "hinter dem Rücken muss das Band wieder sichtbar sein")
    }

    /// Wo das Gelände stromab fällt, wirkt die Blende nicht: vor dem Rücken ist
    /// das Band bit-gleich zur Welt ohne Rücken.
    func testUphillFadeLeavesTheDescendingBandBitIdentical() {
        let flat = riverPairs(ridgeWorld(ridge: 0))
        let ridged = riverPairs(ridgeWorld(ridge: 0.03))
        XCTAssertEqual(flat.count, ridged.count)
        XCTAssertTrue(flat.allSatisfy { $0.alpha > 0 || $0.x < 12 || $0.x > 55 }, "ohne Rücken blendet nichts aus")
        for (a, b) in zip(flat, ridged) where a.x < 22 {
            XCTAssertEqual(a.alpha, b.alpha, "x \(a.x)")
        }
    }
}

final class RiverUphillDiagnostics: XCTestCase {
    private var env: [String: String] { ProcessInfo.processInfo.environment }

    /// Abstand der Knoten wandernder Läufe zum nächsten D8-Gerinne mit
    /// mindestens halbem Abfluss des Knotens (Zellen, Suche bis 30): wie weit
    /// liegt ein gesunder Mäander von seiner Rinne? `RS_YEAR`, `RS_SEED`,
    /// `RS_DT`, `RS_CACHE`.
    func testBeltCouplingDistanceDiagnostic() throws {
        try skipUnlessMeasuring()
        let seed = UInt32(env["RS_SEED"] ?? "1337")!
        let year = Double(env["RS_YEAR"] ?? "20000")!
        let t = try world(seed: seed, year: year)
        let n = t.cfg.n, cellArea = t.cfg.cellSize * t.cfg.cellSize
        let edges = [1.5, 3, 6, 10, 15, 20, 30]
        var bins = [Int](repeating: 0, count: edges.count + 1)
        var total = 0
        for ch in t.meander.channels where MeanderState.migrates(ch, t.cfg) {
            for (i, p) in ch.nodes.enumerated() where i > 0 && i < ch.nodes.count - 1
                && ch.discharge[i] >= t.cfg.meanderBeltMinCells {
                let need = 0.5 * ch.discharge[i] * cellArea
                let i0 = Int(p.x.rounded()), j0 = Int(p.z.rounded())
                var best = Double.infinity
                for j in max(0, j0 - 30)...min(n - 1, j0 + 30) {
                    for ii in max(0, i0 - 30)...min(n - 1, i0 + 30) where t.area[j * n + ii] >= need {
                        let d = ((Double(ii) - p.x) * (Double(ii) - p.x) + (Double(j) - p.z) * (Double(j) - p.z)).squareRoot()
                        best = min(best, d)
                    }
                }
                total += 1
                bins[edges.firstIndex { best <= $0 } ?? edges.count] += 1
            }
        }
        var line = String(format: "KOPPLUNG s%d J%.0f dt %@: %d Knoten mit Abfluss ≥ meanderBeltMinCells, Abstand zur D8-Rinne",
                          seed, t.years, env["RS_DT"] ?? "1000", total)
        var cum = 0
        for (b, e) in edges.enumerated() {
            cum += bins[b]
            line += String(format: " ≤%.1f: %.0f%%", e, 100 * Double(cum) / Double(max(1, total)))
        }
        print(line)
    }

    /// Welt aus dem Cache unter `RS_CACHE` (falls gesetzt), sonst frisch.
    private func world(seed: UInt32, year: Double) throws -> Terrain {
        let cache = env["RS_CACHE"].map { "\($0)/world-\(seed)-\(Int(year)).rsw" }
        if let c = cache, FileManager.default.fileExists(atPath: c) { return try WorldSnapshot.read(from: c) }
        let t = Terrain(config: .production, seed: seed, settleYears: SimConfig.productionSettleYears)
        // RS_DT: Schrittweite des Laufs (Standard 1000). Die Kopplung (#187)
        // prüft am Schrittanfang; nach einem großen Schritt misst der Abstand
        // auch die Wanderung im Schritt gegen das Abflussfeld vom Anfang.
        let dt = env["RS_DT"].flatMap(Double.init) ?? 1000
        while t.years < year - 1e-6 { t.step(dtYears: min(dt, year - t.years)) }
        if let c = cache { try WorldSnapshot.write(t, to: c) }
        return t
    }
}
