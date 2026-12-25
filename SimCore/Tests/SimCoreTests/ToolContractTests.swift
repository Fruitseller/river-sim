import XCTest
@testable import SimCore

/// Wächter der Werkzeug-Modi `BrushTool` (Issues #53, #79): jedes `case` wird
/// als Wirkung auf einem echten Terrain geprüft. Das verhindert ein `case`,
/// das auf die falsche Terrain-Operation zeigt oder ihre Argumente vertauscht;
/// im Spiel sähe das wie ein Physik-Bug aus.
///
/// Dass die NUMMERN der Werkzeuge im Spiel zu den `case` passen, prüft
/// `every_tool_shapes_the_real_world` (`crates/sim/tests/live.rs`) über die Brücke. Das
/// Profil (1 − d²)^p, an dem auch der Pinsel-Ausblick des Spiels hängt, prüft für Heben
/// und Senken `assertSculpt`, für Einebnen und Spitzhacke
/// `the_outlook_is_what_the_simulation_does` (`crates/game/src/tools.rs`).
final class ToolContractTests: XCTestCase {

    // MARK: - Wirkung je Werkzeug (Issue #79)
    //
    // Jedes Werkzeug läuft auf seed-gleichen Terrains, damit nur das Werkzeug
    // den Unterschied macht.

    /// Klein genug für flinke Terrain-Bauten (jeder Test generiert frisch),
    /// groß genug, dass der 6-Zellen-Pinsel samt Außenrand aufs Gitter passt.
    private let n = 64

    private var cfg: SimConfig {
        var c = SimConfig(); c.n = n; c.world = calibrationWorld; return c
    }

    /// Frisches Terrain mit fixem Seed; zwei Aufrufe liefern bit-gleiche Welten
    /// (Determinismus-Invariante), also ist jede Differenz die Werkzeug-Wirkung.
    private func makeTerrain() -> Terrain { Terrain(config: cfg, seed: 7) }

    /// Strich-Zentrum in Gitterkoordinaten und Pinselradius in Welteinheiten.
    private var gx: Double { Double(n) / 2 }
    private var gz: Double { Double(n) / 2 }
    private var radius: Double { 6 * cfg.cellSize }   // 6 Zellen

    /// Wendet `tool` auf ein frisches Terrain an und liefert (vorher, nachher).
    private func heights(after tool: BrushTool, strength: Double = 1.0,
                         target: Double = 0.0, radiusWorld: Double? = nil)
        -> (before: [Double], after: [Double]) {
        let t = makeTerrain()
        let before = t.h
        tool.apply(to: t, gx: gx, gz: gz, radiusWorld: radiusWorld ?? radius,
                   strength: strength, target: target)
        return (before, t.h)
    }

    private var centerIndex: Int { Int(gz) * n + Int(gx) }

    /// Rauheit im Pinselkreis dieses Strichs (geteilter Helfer, `BrushTestSupport.swift`).
    private func brushRoughness(_ h: [Double]) -> Double {
        roughness(h, center: (gx, gz), radiusWorld: radius, cfg: cfg)
    }

    /// Heben und Senken sind DERSELBE Aufruf mit gespiegeltem `dir`: ein Helfer,
    /// zwei Tests — `sign` ist die erwartete Wirkrichtung auf Höhe UND Tektonik
    /// (die Kopplung unterscheidet `sculpt` von jedem anderen Werkzeug und pinnt
    /// das `dir`-Vorzeichen). Zum Rand hin läuft der Hieb mit (1 − d²)² aus.
    private func assertSculpt(_ tool: BrushTool, sign: Double,
                              file: StaticString = #filePath, line: UInt = #line) {
        let t = makeTerrain()
        let before = t.h, u0 = t.upliftBase[centerIndex]
        tool.apply(to: t, gx: gx, gz: gz, radiusWorld: radius, strength: 1, target: 0)
        XCTAssertGreaterThan((t.h[centerIndex] - before[centerIndex]) * sign, 0,
                             "\(tool) muss das Zentrum in Richtung \(sign) bewegen",
                             file: file, line: line)
        XCTAssertGreaterThan((t.upliftBase[centerIndex] - u0) * sign, 0,
                             "\(tool) muss in die Tektonik koppeln (sculpt, dir: \(sign))",
                             file: file, line: line)
        let center = t.h[centerIndex] - before[centerIndex]
        for di in 1..<6 {
            let k = centerIndex + di, d = Double(di) / 6
            XCTAssertEqual((t.h[k] - before[k]) / center, pow(1 - d * d, 2), accuracy: 1e-9,
                           "\(tool): Profil bei d = \(d)", file: file, line: line)
        }
        assertUntouchedOutside(t.h, before: before, center: (gx, gz),
                               radiusWorld: radius, cfg: cfg, file: file, line: line)
    }

    func testRaiseLiftsTheCenterAndCouplesIntoTectonics() throws {
        assertSculpt(.raise, sign: 1)
    }

    func testLowerDigsTheCenterAndCouplesIntoTectonics() throws {
        assertSculpt(.lower, sign: -1)
    }

    func testSmoothReducesLocalRoughness() throws {
        let (before, after) = heights(after: .smooth)
        XCTAssertLessThan(brushRoughness(after), brushRoughness(before),
                          "Glätten muss die lokale Rauheit im Pinsel senken")
    }

    func testFlattenPullsTowardTheGivenTarget() throws {
        // Ziele RELATIV zum Gelände statt absoluter Höhen: der Test überlebt so
        // eine Rekalibrierung der Höhenskala. Ziel über dem Zentrum hebt, Ziel
        // darunter senkt — das unterscheidet Einebnen von Glätten und beweist,
        // dass `target` ankommt.
        let h0 = makeTerrain().h[centerIndex]
        let high = heights(after: .flatten, target: h0 + 0.5)
        XCTAssertGreaterThan(high.after[centerIndex], h0,
                             "Einebnen mit hohem Ziel muss Richtung Ziel heben")
        // Zwei Ziele, zwei Ergebnisse: ein hartkodiertes oder mit `strength`
        // vertauschtes Ziel fällt hier auf.
        let low = heights(after: .flatten, target: h0 - 0.5)
        XCTAssertLessThan(low.after[centerIndex], high.after[centerIndex],
                          "Verschiedene Ziele müssen verschieden einebnen")
        XCTAssertLessThan(low.after[centerIndex], h0,
                          "Einebnen mit tiefem Ziel muss Richtung Ziel senken")
    }

    func testRoughenAddsReliefInBothDirections() throws {
        // Erst glätten, dann aufrauen: auf der geglätteten Fläche muss das
        // fraktale Rauschen die Rauheit wieder HEBEN (Gegenrichtung zu smooth)
        // und dabei in beide Richtungen auslenken (kein reines Heben/Senken).
        let t = makeTerrain()
        BrushTool.smooth.apply(to: t, gx: gx, gz: gz, radiusWorld: radius,
                               strength: 1, target: 0)
        let smoothed = t.h
        BrushTool.roughen.apply(to: t, gx: gx, gz: gz, radiusWorld: radius,
                                strength: 1, target: 0)
        XCTAssertGreaterThan(brushRoughness(t.h), brushRoughness(smoothed),
                             "Aufrauen muss die lokale Rauheit heben")
        let deltas = zip(t.h, smoothed).map { $0 - $1 }
        XCTAssertTrue(deltas.contains { $0 > 0 } && deltas.contains { $0 < 0 },
                      "Aufrauen ist Rauschen, kein gerichtetes Heben oder Senken")
    }

    func testPickaxeDigsDeeperThanLowerAndCapsItsRadius() throws {
        let lower = heights(after: .lower)
        let pickaxe = heights(after: .pickaxe)
        XCTAssertLessThan(pickaxe.after[centerIndex] - pickaxe.before[centerIndex],
                          lower.after[centerIndex] - lower.before[centerIndex],
                          "Die Spitzhacke muss bei gleicher Stärke tiefer schlagen als Absenken")
        // Der Radius-Deckel (Terrain.pickaxeMaxCells): auch ein riesiger Pinsel
        // reißt keinen Krater — außerhalb des Deckel-Radius bleibt alles stehen,
        // und zwar in JEDER Gitterrichtung (Review-Finding PR #85: die frühere
        // Ein-Index-Prüfung sah nur die horizontale Achse).
        let wide = heights(after: .pickaxe, radiusWorld: Double(n) * cfg.cellSize)
        assertUntouchedOutside(wide.after, before: wide.before, center: (gx, gz),
                               radiusWorld: Terrain.pickaxeMaxCells * cfg.cellSize,
                               cfg: cfg)
    }

    /// Sechs Werkzeuge, sechs verschiedene Wirkungen: kein `case` darf still auf
    /// die Operation eines anderen zeigen (z. B. Glätten ruft Aufrauen).
    ///
    /// BEWUSST redundant zu den Einzeltests oben: die pinnen je Werkzeug eine
    /// charakteristische Wirkung, dieser Vergleich schließt die Lücke dazwischen
    /// (zwei Cases auf DERSELBEN Operation erfüllen unter Umständen beide
    /// Einzel-Zusicherungen und fallen erst hier auf).
    func testEachToolLeavesADistinctFootprint() throws {
        let results = BrushTool.allCases.map { tool in
            heights(after: tool, strength: 1, target: 1.2).after
        }
        for a in results.indices {
            for b in results.indices where b > a {
                XCTAssertNotEqual(results[a], results[b],
                                  "\(BrushTool.allCases[a]) und \(BrushTool.allCases[b]) "
                                  + "wirken identisch — Routing prüfen")
            }
        }
    }

    /// Ein Strich ohne Druck ist ein No-op, für Höhe und Tektonik. Negative
    /// Stärke lässt die Brücke durch; bei Glätten, Einebnen und Spitzhacke darf
    /// sie nichts umkehren.
    func testInactiveStrengthLeavesTheTerrainAlone() {
        let t = makeTerrain()
        let h0 = t.h, u0 = t.upliftBase
        let cases: [(tool: BrushTool, strengths: [Double])] = [
            (.raise, [0]), (.lower, [0]), (.roughen, [0]),
            (.smooth, [0, -0.001, -1]), (.flatten, [0, -0.001, -1]), (.pickaxe, [0, -0.5, -1]),
        ]
        for (tool, strengths) in cases {
            for strength in strengths {
                tool.apply(to: t, gx: gx, gz: gz, radiusWorld: radius, strength: strength,
                           target: h0[centerIndex] + 0.5)
                XCTAssertEqual(t.h, h0, "\(tool) mit Stärke \(strength) ändert die Höhe")
                XCTAssertEqual(t.upliftBase, u0, "\(tool) mit Stärke \(strength) ändert die Tektonik")
            }
        }
    }
}
