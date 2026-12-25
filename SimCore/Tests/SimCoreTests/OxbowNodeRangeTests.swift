import XCTest

@testable import SimCore
@testable import SimRender

/// Wächter der EINEN Altarm-Knotenauswahl (`oxbowNodeRange`, Review zu #174 C).
/// Raster-Wasserfeld, Altarm-Bänder und Gürtel-Material müssen dieselben
/// Schleifen meinen; die Auswahl stand dreimal mit verschiedenen Wächtern.
final class OxbowNodeRangeTests: XCTestCase {

    func testRangeTrimsTheNeckEndsAndKeepsEnoughNodes() {
        XCTAssertNil(oxbowNodeRange(count: WaterRender.oxbowMinimumNodes - 1))
        XCTAssertNotNil(oxbowNodeRange(count: WaterRender.oxbowMinimumNodes))
        for count in WaterRender.oxbowMinimumNodes...300 {
            let range = oxbowNodeRange(count: count)!
            XCTAssertGreaterThanOrEqual(range.lowerBound, 1, "mindestens ein Knoten Hals getrimmt")
            XCTAssertLessThanOrEqual(range.lowerBound, WaterRender.oxbowMaximumTrimmedNodes)
            XCTAssertEqual(range.lowerBound, count - 1 - range.upperBound, "symmetrisch getrimmt")
            XCTAssertGreaterThanOrEqual(range.count, 3)
        }
    }
}
