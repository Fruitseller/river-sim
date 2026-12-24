import XCTest

@testable import SimRender

/// Wächter für `smoothstep` und `clamp01` (`SimRender/RenderSupport.swift`) —
/// die gemeinsamen Klemmen und Rampen für das Render-Modul (Kaskaden-Übergabe
/// und Mündungs-Fade der Bänder, Klippen-Gewicht der Materialien, Abfluss-Rampe,
/// Kanal-Deckkraft, Bilinear-Gewichte und Meeresgrund-Rampe).
///
/// Reiner Rechen-Wächter, kein Terrain — Mikrosekunden, gehört also in die
/// Pflichtsuite.
final class RenderRampTests: XCTestCase {

    /// Die kubische Rampe `3t² − 2t³` von Hand: ein Viertel des Wegs gibt 5/32,
    /// die Mitte 1/2, drei Viertel 27/32; außerhalb der Kanten steht sie auf 0
    /// bzw. 1, dazwischen steigt sie.
    func testSmoothstepRisesAlongTheCubicBetweenItsEdges() {
        for (e0, e1) in [(0.0, 1.0), (0.004, 0.026), (0.35, 0.65), (0, 320)] {
            let span = e1 - e0
            let known: [(Double, Double)] = [(-0.5, 0), (0, 0), (0.25, 5.0 / 32), (0.5, 0.5), (0.75, 27.0 / 32), (1, 1), (1.5, 1)]
            for (t, expected) in known {
                XCTAssertEqual(smoothstep(e0, e1, e0 + span * t), expected, accuracy: 1e-12,
                               "t = \(t) über [\(e0), \(e1)]")
            }
            var previous = 0.0
            for step in 1...200 {
                let v = smoothstep(e0, e1, e0 + span * Double(step) / 200)
                XCTAssertGreaterThan(v, previous, "fällt bei \(step)/200 über [\(e0), \(e1)]")
                previous = v
            }
        }
    }

    /// Die Klemme steht mit der Konstanten zuerst und wischt NaN damit weg
    /// (`min`/`max` liefern bei NaN den ERSTEN Operanden); umgedreht liefe es
    /// durch die ganze Rampe.
    func testSmoothstepWipesNaNInsteadOfPassingItThrough() {
        XCTAssertEqual(smoothstep(0, 1, Double.nan), 0)
        XCTAssertEqual(smoothstep(0, 1, -Double.infinity), 0)
        XCTAssertEqual(smoothstep(0, 1, Double.infinity), 1)
    }

    func testClamp01KeepsTheUnitIntervalAndCutsTheRest() {
        for inside in [0, 1e-300, 0.25, 0.5, (1.0).nextDown, 1] { XCTAssertEqual(clamp01(inside), inside) }
        for below in [-1e9, -1, -1e-12] { XCTAssertEqual(clamp01(below), 0) }
        for above in [(1.0).nextUp, 2, 1e9] { XCTAssertEqual(clamp01(above), 1) }
    }

    func testClamp01WipesNaNInsteadOfPassingItThrough() {
        XCTAssertEqual(clamp01(Double.nan), 0)
        XCTAssertEqual(clamp01(-Double.infinity), 0)
        XCTAssertEqual(clamp01(Double.infinity), 1)
    }
}
