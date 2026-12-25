import XCTest
@testable import SimCore

/// Tests für den nicht-simulierten Pre-Erosionsfilter (`ErosionFilter.swift`).
final class ErosionFilterTests: XCTestCase {

    /// Unbrauchbare Parameter (sie kommen aus der `SimConfig`, die der Lader
    /// nicht prüft) schalten den Filter ab, statt das Höhenfeld zu vergiften.
    func testUnusableParametersLeaveTheHeightsAlone() {
        let n = 4
        let heights = (0..<n * n).map { 0.5 + 0.01 * Double($0) }
        func filtered(sea: Double = 0.1, _ p: ErosionFilter.Params) -> [Double] {
            var h = heights
            ErosionFilter.apply(h: &h, n: n, sea: sea, seedOffsetX: 0, seedOffsetY: 0, params: p)
            return h
        }
        XCTAssertNotEqual(filtered(.init()), heights, "Testaufbau: der Filter wirkt nicht")
        for sea in [Double.nan, .infinity] { XCTAssertEqual(filtered(sea: sea, .init()), heights) }

        let bad: [(name: String, edit: (inout ErosionFilter.Params) -> Void)] = [
            ("scale 0", { $0.scale = 0 }), ("scale < 0", { $0.scale = -1 }),
            ("cellScale 0", { $0.cellScale = 0 }),
            ("scale · cellScale unterläuft", { $0.scale = 1e-300; $0.cellScale = 1e-300 }),
            ("octaves 0", { $0.octaves = 0 }), ("octaves < 0", { $0.octaves = -3 }),
            ("strength", { $0.strength = .nan }), ("gain", { $0.gain = .nan }),
            ("lacunarity", { $0.lacunarity = .nan }), ("normalization", { $0.normalization = .nan }),
            ("gullyWeight", { $0.gullyWeight = .nan }), ("detail", { $0.detail = .nan }),
            ("rounding", { $0.rounding.ridge = .nan }), ("onset", { $0.onset.ridgeMapInput = .infinity }),
            ("assumedSlope", { $0.assumedSlope.amount = .nan }),
        ]
        for (name, edit) in bad {
            var p = ErosionFilter.Params()
            edit(&p)
            XCTAssertFalse(p.isValid, name)
            XCTAssertEqual(filtered(p), heights, name)
        }
    }

    /// Endliche, aber extreme Parameter passieren `Params.isValid` und laufen
    /// erst in die Netze INNERHALB von `evaluate`: Stärke-Überlauf vor der
    /// Schleife, Oktaven-Abbruch bei unendlicher Frequenz, Ausgangsprüfung.
    func testEvaluateOverflowGuardsInsideTheFilter() {
        // strength * scale läuft auf inf über -> Null-Deltas vor der Schleife.
        var p = ErosionFilter.Params()
        p.strength = 1e308
        p.scale = 2
        XCTAssertTrue(p.isValid)
        let strengthOverflow = ErosionFilter.evaluate(px: 0.5, py: 0.5, h: 0.5, sx: 0.01, sy: 0.01, fadeTarget: 0, p: p)
        XCTAssertEqual(strengthOverflow.dh, 0)
        XCTAssertEqual(strengthOverflow.magnitude, 0)

        // freq wird nach der ersten Oktave unendlich -> Abbruch; das Ergebnis
        // ist damit exakt das einer einzigen Oktave und bleibt endlich.
        p = ErosionFilter.Params()
        p.lacunarity = .greatestFiniteMagnitude
        XCTAssertTrue(p.isValid)
        let broken = ErosionFilter.evaluate(px: 0.5, py: 0.5, h: 0.5, sx: 0.01, sy: 0.01, fadeTarget: 0, p: p)
        p.octaves = 1
        let single = ErosionFilter.evaluate(px: 0.5, py: 0.5, h: 0.5, sx: 0.01, sy: 0.01, fadeTarget: 0, p: p)
        XCTAssertTrue(broken.dh.isFinite && broken.dsx.isFinite && broken.dsy.isFinite)
        XCTAssertEqual(broken.magnitude, single.magnitude)
        XCTAssertEqual(broken.dh, single.dh)
        XCTAssertEqual(broken.dsx, single.dsx)
        XCTAssertEqual(broken.dsy, single.dsy)
        XCTAssertEqual(broken.ridgeMap, single.ridgeMap)

        // strength0 bleibt endlich, die Summe über die Oktaven nicht ->
        // die Ausgangsprüfung fällt auf Null-Deltas zurück.
        p = ErosionFilter.Params()
        p.strength = .greatestFiniteMagnitude
        p.scale = 1
        XCTAssertTrue(p.isValid)
        let sumOverflow = ErosionFilter.evaluate(px: 0.5, py: 0.5, h: 0.5, sx: 0.01, sy: 0.01, fadeTarget: 0, p: p)
        XCTAssertEqual(sumOverflow.dh, 0)
        XCTAssertEqual(sumOverflow.dsx, 0)
        XCTAssertEqual(sumOverflow.dsy, 0)
        XCTAssertEqual(sumOverflow.magnitude, 0)
        XCTAssertEqual(sumOverflow.ridgeMap, 0)
    }
}
