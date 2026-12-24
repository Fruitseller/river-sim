import XCTest
@testable import SimCore

/// Wächter für Index-Abkürzungen im Hot-Loop: ein Fehler hier wäre keine
/// Perf-Regression, sondern eine andere Welt.
final class IndexMathTests: XCTestCase {

    /// Kleine Welt, in der nur die Auslass-Inzision das Bett bewegt; `area`
    /// zählt reine Zellen.
    static func incisionOnlyConfig() -> SimConfig {
        var c = SimConfig()
        c.n = 24; c.world = 24
        c.rainWeightedFlow = false; c.climateEnabled = false; c.lithologyEnabled = false
        c.upliftDecayStartPer100y = 0; c.upliftDecayFloorPer100y = 0; c.reliefServoPer100y = 0
        c.meanderEnabled = false; c.braidingEnabled = false; c.channelTargetDepth = 0
        c.puddleFillYears = 0; c.hydraulicPerYear = 0; c.deltaTrapFraction = 0
        c.hillDiffusion = 0; c.waveRelax = 0
        c.outletErode = 3e-3
        return c
    }

    /// Ein Schritt auf einer nackten Ebene, die gegen `(dx, dz)` abfällt. Je
    /// innerer Zelle: Einzugsgebiet (Zellen) und Inzisionsfaktor
    /// `f = Abtrag / (neue Höhe − neue Höhe des Empfängers)`, denn der implizite
    /// Schritt löst `h_neu = h − f · (h_neu − h_neu[Empfänger])`.
    static func incisePlane(_ cfg: SimConfig, dx: Int, dz: Int,
                            cover: (inout TerrainState) -> Void = { _ in }) -> [Int: (cells: Int, f: Double)] {
        let n = cfg.n
        let t = Terrain(allocating: cfg, seed: 1)
        var s = t.state
        for j in 0..<n { for i in 0..<n {
            s.h[j * n + i] = cfg.sea + 0.3 + 0.004 * Double(dx * i + dz * j)
        } }
        s.rock = s.h; s.hf = s.h; s.waterLevel = s.h
        s.sed = .init(repeating: 0, count: n * n)
        s.veg = .init(repeating: 0, count: n * n)
        cover(&s)
        t.restore(s)
        t.step(dtYears: 100)
        var out: [Int: (cells: Int, f: Double)] = [:]
        for j in 2..<(n - 2) { for i in 2..<(n - 2) {
            let k = j * n + i, r = k - (dz * n + dx)
            XCTAssertEqual(Int(t.receiver[k]), r, "Testaufbau: Zelle (\(i), \(j)) fließt woanders hin")
            out[k] = (Int((t.area[k] / (cfg.cellSize * cfg.cellSize)).rounded()),
                      (s.h[k] - t.h[k]) / (t.h[k] - t.h[r]))
        } }
        return out
    }

    /// `outletIncision` erkennt den diagonalen Schritt an der Index-Differenz zum
    /// Empfänger. Geprüft an der Wirkung: der Fließweg über Eck ist √2-mal so
    /// lang, bei gleichem Einzugsgebiet ist der Inzisionsfaktor also um √2
    /// kleiner. Vier schiefe Ebenen decken alle Index-Differenzen ab: 1, n,
    /// n + 1, n − 1.
    func testDiagonalFlowPathIsLongerByRootTwo() {
        let c = Self.incisionOnlyConfig()
        var still = c; still.outletErode = 0
        XCTAssertTrue(Self.incisePlane(still, dx: 1, dz: 0).values.allSatisfy { $0.f == 0 },
                      "Testaufbau: außer der Inzision bewegt noch etwas das Bett")

        /// Faktor je Einzugsgebiet: `f` hängt sonst an nichts.
        func factors(dx: Int, dz: Int) -> [Int: Double] {
            Dictionary(Self.incisePlane(c, dx: dx, dz: dz).values.map { ($0.cells, $0.f) },
                       uniquingKeysWith: { first, _ in first })
        }
        let straight = factors(dx: 1, dz: 0)
        XCTAssertTrue(straight.values.allSatisfy { $0 > 0 })
        for (dx, dz, longer) in [(0, 1, 1.0), (1, 1, 2.0.squareRoot()), (-1, 1, 2.0.squareRoot())] {
            let other = factors(dx: dx, dz: dz)
            let shared = Set(straight.keys).intersection(other.keys)
            XCTAssertGreaterThan(shared.count, 10, "Testaufbau: kaum gleiche Einzugsgebiete")
            for cells in shared {
                XCTAssertEqual(straight[cells]! / other[cells]!, longer, accuracy: 1e-6,
                               "Fließrichtung (\(-dx), \(-dz)), \(cells) Zellen")
            }
        }
    }

    /// Wächter für die Gitterkoordinaten-Rundung in `Terrain.cellIndex` (PR #219, Bot-Finding):
    /// Verifiziert, dass `Terrain.cellIndex` und `Terrain.gridRound` für beide Achsen
    /// exakt dieselbe Rasterzelle und denselben Rundungswert wählen wie die historische
    /// Referenz `Int(coord.rounded())` (round-half-away-from-zero).
    ///
    /// Insbesondere wird der IEEE-754-Grenzfall an `0.5.nextDown` abgedeckt, bei dem
    /// eine naive Fließkomma-Addition `x + 0.5` wegen Round-to-Nearest-Even auf 1.0
    /// aufrunden und damit fälschlicherweise Zelle 1 statt 0 wählen würde.
    func testBeltCellRoundingMatchesRoundedAtHalfBoundaries() {
        let n = 720
        let refCell: (Double, Double) -> Int = { x, z in
            min(max(Int(z.rounded()), 0), n - 1) * n + min(max(Int(x.rounded()), 0), n - 1)
        }

        // Testwerte um 0.5 (Grenzfall der Bot-Meldung), inklusive Vorgänger und Nachfolger
        let halfBoundaryProbes: [Double] = [
            (0.5).nextDown, 0.5, (0.5).nextUp,
            (-0.5).nextDown, -0.5, (-0.5).nextUp,
            0.0, 0.49, 0.51, 1.0,
            (1.5).nextDown, 1.5, (1.5).nextUp,
            (2.5).nextDown, 2.5, (2.5).nextUp,
            Double(n - 1) + (0.5).nextDown,
            Double(n - 1) + 0.5,
            Double(n - 1) + (0.5).nextUp,
            -1.5, -1.0, -0.1, 0.1, Double(n), Double(n + 10)
        ]

        // 1. Kreuzprodukt aller x- und z-Grenzfälle: beide Achsen müssen exakt dieselbe
        // Rasterzelle wählen wie refCell.
        for z in halfBoundaryProbes {
            for x in halfBoundaryProbes {
                let actual = Terrain.cellIndex(x, z, n: n)
                let expected = refCell(x, z)
                XCTAssertEqual(actual, expected,
                               "Mismatch at cellIndex(x: \(x), z: \(z)): actual=\(actual), expected=\(expected)")
            }
        }

        // 2. Direkte Prüfung von gridRound gegenüber Int(coord.rounded()) auf beiden Achsen
        // und für alle Halben von -100 bis +1000
        for coord in halfBoundaryProbes {
            XCTAssertEqual(Terrain.gridRound(coord), Int(coord.rounded()),
                           "Mismatch at gridRound(\(coord))")
        }

        for k in -100...1000 {
            let half = Double(k) + 0.5
            let probes = [Double(k), half.nextDown, half, half.nextUp]
            for c in probes {
                XCTAssertEqual(Terrain.gridRound(c), Int(c.rounded()),
                               "Mismatch at gridRound for k=\(k), c=\(c)")
            }
        }
    }
}
