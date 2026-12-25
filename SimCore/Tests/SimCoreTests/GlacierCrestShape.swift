import XCTest
@testable import SimCore

/// Kammform unter dem Gletscher in der Produktion nach 20.000 Jahren (Issue #174,
/// Messreihe `docs/glacier-measurements.md` §L und §M).
final class GlacierCrestShape: XCTestCase {
    /// Flacher Anteil (Weltsteigung unter 0,15) der obersten 5 % des Landes und
    /// Eisfläche als Landanteil.
    private func crestStats(_ t: Terrain) -> (flat: Double, iceShare: Double) {
        let n = t.cfg.n, sea = t.cfg.sea
        let land = t.h.filter { $0 > sea }.sorted()
        let p95 = land[Int(0.95 * Double(land.count - 1))]
        let slopeScale = 2 * RenderContract.heightScale / t.cfg.cellSize
        var flat = 0, high = 0, ice = 0
        for j in 2..<(n - 2) { for i in 2..<(n - 2) {
            let k = j * n + i
            if t.ice.count == n * n && t.ice[k] > t.cfg.iceMinThickness { ice += 1 }
            guard t.h[k] >= p95 else { continue }
            high += 1
            if Terrain.macroSlope(t.h, k, n) * slopeScale < 0.15 { flat += 1 }
        } }
        return (Double(flat) / Double(max(1, high)), Double(ice) / Double(max(1, land.count)))
    }

    /// Anteil des Landes über der Firn-Grenze des Eises
    /// (`sea + (T₀ − iceFirnTemp)/Γ`).
    func firnShare(_ h: [Double], _ c: SimConfig) -> Double {
        let firn = Glacier.firnLine(c)
        let land = h.filter { $0 > c.sea }.count
        return Double(h.filter { $0 > firn }.count) / Double(max(1, land))
    }

    /// **Wächter der Produktions-Kalibrierung** (Issue #174, Nachkalibrierung der
    /// Firn-Grenze, `docs/glacier-measurements.md` §L): auf der Produktions-Welt
    /// (Seed 1337, Einlauf der Brücke, dt 1000) liegt
    /// bei der Generierung wieder etwa der Landanteil von #35 über der Grenze, und
    /// 20.000 Jahre später trägt der Kamm Kar- und Talgletscher statt einer
    /// Eiskappe. Gemessen: 1,23 % über der Grenze, Eis 1,39 % des Landes, flach
    /// 2,7 % der obersten 5 % (mit 11 °C: 5,2 % / 4,1 % / 10,3 %, die Kappe).
    /// Schranken mit reichlich Luft: der Wächter trennt die beiden Zustände, er
    /// ist kein Präzisionsmaß.
    func testProductionCrestCarriesGlaciersNotACap() {
        let world = ProductionWorld.of(1337)
        defer { world.assertUntouched() }
        let share = firnShare(world.start.h, world.config)
        XCTAssertGreaterThan(share, 0.008, "kaum Land über der Firn-Grenze: kein Nährgebiet")
        XCTAssertLessThan(share, 0.022, "zu viel Land über der Firn-Grenze (#35: ~1,5 %): Eiskappe")
        let m = crestStats(world.end)
        XCTAssertGreaterThan(m.iceShare, 0.005, "kein Eis auf der Produktions-Welt")
        XCTAssertLessThan(m.iceShare, 0.03, "Eis als Kappe statt als Kar- und Talgletscher")
        XCTAssertLessThan(m.flat, 0.06, "die Gipfelzone ist zur Tafel geworden")
    }
    /// **Wächter: Gipfel über der Firn-Grenze bleiben stehen** (Issue #174,
    /// Lawinen-Abgang des Firns, `docs/glacier-measurements.md` §M): ohne den
    /// Abgang steht auf jedem Gipfel über der Grenze Firn, das Eis schleift ihn
    /// bis knapp darunter, und das Gelände staut sich dort zu Tafeln
    /// (Seed 1337: Maximum 0,670 statt 0,752 des eisfreien Arms, harte Decke bei
    /// 0,65; Seed 20: 0,660 statt 0,727). Mit dem Abgang liegen beide Seeds beim
    /// eisfreien Arm (0,7525 / 0,7273). Gemessen wird gegen den eisfreien Arm
    /// derselben Welt (`iceEnabled = false`): Maximum und Landanteil über der
    /// Grenze. Produktion, 20 × 1000 Jahre; Schranken trennen die beiden
    /// Zustände (ohne Abgang 86 / 88 % und 31 / 27 %), sie sind kein Präzisionsmaß.
    func testProductionPeaksStandAboveTheFirnLine() {
        for seed: UInt32 in [1337, 20] {
            let worlds = [ProductionWorld.of(seed, ice: false), ProductionWorld.of(seed)]
            defer { for world in worlds { world.assertUntouched() } }
            let arms = worlds.map { $0.end }
            let sea = SimConfig.production.sea
            let firn = Glacier.firnLine(SimConfig.production)
            let maxFree = arms[0].h.max()!, maxIce = arms[1].h.max()!
            XCTAssertGreaterThan((maxIce - sea) / (maxFree - sea), 0.95,
                                 "seed \(seed): Gipfel mit Eis \(maxIce) gegen \(maxFree) ohne Eis — Eis kappt die Gipfel")
            let over = arms.map { t in t.h.filter { $0 > firn }.count }
            XCTAssertGreaterThan(Double(over[1]), 0.5 * Double(over[0]),
                                 "seed \(seed): Land über der Firn-Grenze \(over[1]) gegen \(over[0]) ohne Eis")
            XCTAssertGreaterThan(arms[1].ice.filter { $0 > arms[1].cfg.iceMinThickness }.count, 100,
                                 "seed \(seed): die Gipfel stehen, aber es gibt kein Eis mehr")
        }
    }
}
