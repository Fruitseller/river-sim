import XCTest
@testable import SimCore

/// `hydraulicSkipWaterSpawns` verwirft Tropfen, die im Meer starten, und würfelt
/// damit eine andere Welt. Ihr Charakter muss gleich bleiben (Messwerte:
/// Kommentar an `SimConfig.hydraulicSkipWaterSpawns`).
final class PerfFlagAB: XCTestCase {

    func testSkipWaterSpawnsKeepsTheCharacterOfTheWorld() {
        var reference = SimConfig()
        reference.n = 256; reference.world = calibrationWorld
        var skipping = reference
        skipping.hydraulicSkipWaterSpawns = true

        let a = Terrain(config: reference, seed: 1337)
        let b = Terrain(config: skipping, seed: 1337)
        XCTAssertNotEqual(a.h, b.h, "der Schalter wirkt in der Generierung nicht")
        for _ in 1...10 {
            a.step(dtYears: 1000)
            b.step(dtYears: 1000)
        }
        XCTAssertNotEqual(a.h, b.h, "der Schalter wirkt im Zeitschritt nicht")
        // Schranke 0.005: gemessen weicht die Landhöhe um 4.4e-4 ab, die Landzellenzahl
        // um 1.5e-3. Ein echter Etat-Fehler läge weit darüber (der Tropfen-Etat auf
        // Land ist die Kalibrier-Basis, s. `SimConfig`-Logbuch zu #10).
        // Mit Absolutboden: ginge die Welt (fast) ganz unter, liefe `meanA`
        // gegen 0 und eine rein relative Toleranz degenerierte zu `accuracy: 0`.
        let (meanA, landA) = landStats(a)
        let (meanB, landB) = landStats(b)
        XCTAssertEqual(meanA, meanB, accuracy: max(0.005 * meanA, 1e-4),
                       "meanLand driftet — der Schalter verschiebt die Physik, "
                       + "nicht nur die Realisierung")
        XCTAssertEqual(Double(landA), Double(landB),
                       accuracy: max(0.005 * Double(landA), 1),
                       "Landzellenzahl driftet — der Schalter verschiebt die "
                       + "Küste, nicht nur die Realisierung")
    }

    /// Mittlere Landhöhe + Landzellenzahl (dieselbe Kennzahl wie die
    /// Baseline-Metriken, s. AGENTS.md „Erst headless messen").
    private func landStats(_ t: Terrain) -> (meanLand: Double, cells: Int) {
        var sum = 0.0, count = 0
        for k in 0..<t.cfg.count where t.h[k] > t.cfg.sea {
            sum += t.h[k]; count += 1
        }
        return (sum / Double(max(1, count)), count)
    }
}
