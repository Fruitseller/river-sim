import XCTest
import SimRender

/// Wächter für den Pass-Plan des Wasser-Schwanzes (Issue #95): Kanal-Masken,
/// Pass-Zahlen und Priming stehen als DATEN in `SimRender.WaterTailPlan`, und
/// der CPU-Pfad nimmt seine Pass-Zahlen von dort.
final class WaterTailPlanTests: XCTestCase {

    // MARK: Werte (Vertrag)

    /// Die Pass-Zahlen sind bewusst gepinnt wie die übrigen Render-
    /// Kalibrierungen: `WaterRender.protectSeamCells` (Saum der Schutzmaske)
    /// hängt an `lakeBlurPasses`. `blurPassCount`, `blurMasks()` und
    /// `primeBlend` galten einer GPU-Kette, die es nicht mehr gibt; nur dieser
    /// Test liest sie noch (`ROADMAP.md` § Toter/geparkter Code).
    func testPlanValues() {
        // Ein Pass für den Fluss-Kanal: mehr verbreiterte auch den Kern
        // (Begründung am Plan).
        XCTAssertEqual(WaterTailPlan.streamBlurPasses, 1)
        // Zwei Pässe für den See-Kanal: der Ufersaum unter der rawWet-Schwelle
        // muss überdeckt werden; der Saum der Schutzmaske deckt genau diese
        // zwei Pässe (WaterRenderTests.testProtectMaskReadsVisibilityFromTheShaderWindows).
        XCTAssertEqual(WaterTailPlan.lakeBlurPasses, 2)
        XCTAssertEqual(WaterTailPlan.blurPassCount, 2)
        // Masken je Pass (R, G): erster Pass beide Kanäle, danach nur der
        // See-Kanal.
        XCTAssertEqual(WaterTailPlan.blurMasks(), [1.0, 1.0, 0.0, 1.0])
        // 1.0 = erstes Feld sofort übernehmen; die CPU erreicht dieselbe Regel
        // über den Aufrufer (blend 1.0 bei nicht-timelapse Auslösern).
        XCTAssertEqual(WaterTailPlan.primeBlend, 1.0)
    }

    // MARK: CPU-Pfad liest den Plan

    func testCpuPathReadsItsPassesFromThePlan() throws {
        let renderer = try RepoSource.probe("SimCore/Sources/SimRender/WaterFieldRenderer.swift")
        assertContains(renderer, "blurMax(&sd, passes: WaterTailPlan.streamBlurPasses)",
                       hint: "Der CPU-Pfad nimmt seine Fluss-Blur-Pässe aus dem Plan (#95)")
        assertContains(renderer, "blurMax(&lk, passes: WaterTailPlan.lakeBlurPasses)",
                       hint: "Der CPU-Pfad nimmt seine See-Blur-Pässe aus dem Plan (#95)")
    }
}
