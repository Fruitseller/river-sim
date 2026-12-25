import XCTest

@testable import SimCore
@testable import SimRender

/// Wächter der EINEN Altarm-Knotenauswahl (`oxbowNodeRange`, Review zu #174 C).
/// Raster-Wasserfeld, Altarm-Bänder und Gürtel-Material müssen dieselben
/// Schleifen meinen.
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

    /// Alle drei Leser nehmen die Auswahl aus dem Helfer und trimmen nicht selbst. Am Bild
    /// fiele das kaum auf: Es geht um ein bis drei Knoten am Hals.
    func testAllThreeReadersUseTheSharedSelection() throws {
        for file in ["WaterFieldRenderer", "RiverRibbonRenderer", "BarMaterial"] {
            let source = try RepoSource.probe("SimCore/Sources/SimRender/\(file).swift")
            XCTAssertTrue(source.contains("oxbowNodeRange(count:"), "\(file) liest die Auswahl nicht aus dem Helfer")
            for own in ["oxbowMaximumTrimmedNodes", "oxbowMinimumNodes"] {
                XCTAssertFalse(source.contains(own), "\(file) trimmt selbst (\(own))")
            }
        }
    }
}
