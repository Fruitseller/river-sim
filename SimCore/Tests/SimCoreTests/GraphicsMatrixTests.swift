import XCTest
@testable import SimCore
@testable import SimRender

/// Abnahmematrix für Landschaftsqualität (Issue #150, Spec #156, Parent #117).
///
/// Definiert die standardisierten Vergleichswelten für reproduzierbare Vorher/Nachher-Vergleiche
/// und Abnahmemessungen zukünftiger Grafik- und Simulations-Tickets.
/// Weitere Messläufe lesen dieselben Welten (`MaterialCoverage`, `CanopyCoverage`, `RiverCoastRender`).
final class GraphicsMatrixTests: XCTestCase {

    struct MatrixWorldSpec {
        let seed: UInt32
        let name: String
    }

    static let standardYears: [Double] = [0.0, 20_000.0, 100_000.0]

    /// Verbindliche Spezifikation der Vergleichswelten.
    static let matrixWorlds: [MatrixWorldSpec] = [
        // -------------------------------------------------------------
        // Seed 1337: Flusstal Soča (Referenzwelt der Studie #116)
        // Steiles Kerbtal, canyonartiger Hauptfluss, bewaldete Talsohle,
        // Grate und Mündung ins Meer.
        // -------------------------------------------------------------
        MatrixWorldSpec(seed: 1337, name: "Flusstal Soča"),

        // -------------------------------------------------------------
        // Seed 42: Binnenseen & Beckenlandschaft
        // Dokumentiert in #121/nickmcd für dynamisch füllende und schneidende
        // Krater- und Beckenseen, breite Verlandungszonen und Uferlinien.
        // -------------------------------------------------------------
        MatrixWorldSpec(seed: 42, name: "Seen- und Beckenplateau"),

        // -------------------------------------------------------------
        // Seed 20: Hochalpines Massiv & Kaltklima
        // Dokumentiert in melt-runoff-measurements.md für maximale Spitzenhöhe
        // (maxH 0.75), die meisten schneegespeisten Läufe (306) und glaziale Kare.
        // -------------------------------------------------------------
        MatrixWorldSpec(seed: 20, name: "Hochalpines Massiv")
    ]

    // MARK: - Baseline-Messharness (gegatet mit RS_MEASURE=1)

    /// Headless-Messung der physikalischen Ausgangszustände über alle Matrixwelten.
    /// Laufzeit ca. 15 Minuten (3 Seeds über jeweils 100k Jahre bei n = 720).
    func testMatrixBaselineMetricsDiagnostic() throws {
        try skipUnlessMeasuring()

        let env = ProcessInfo.processInfo.environment
        let filterSeed = env["RS_SEED"].flatMap { UInt32($0) }
        let maxYear = env["RS_YEARS"].flatMap { Double($0) } ?? 100_000.0

        print("\n=== ABNAHMEMATRIX: PHYSIKALISCHE BASELINE-KENNZAHLEN ===")
        print("| Seed | Name | Stadium | max_y | Relief (p95-med) | See-Zellen | Ozean-Zellen | Schnee-Zellen | Wald-Zellen | Kanal-Knoten |")
        print("| ---: | :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")

        let diag = TerrainDiagnostics()
        for spec in Self.matrixWorlds {
            if let fs = filterSeed, spec.seed != fs { continue }
            let t = Terrain(config: .production, seed: spec.seed, settleYears: SimConfig.productionSettleYears)
            var currentYear = 0.0

            for targetYear in Self.standardYears where targetYear <= maxYear + 1e-5 {
                while currentYear < targetYear - 1e-5 {
                    let stepSize = min(1000.0, targetYear - currentYear)
                    t.step(dtYears: stepSize)
                    currentYear += stepSize
                }

                let stats = diag.stats(t)
                let maxY = Double(stats["max"]!) * RenderContract.heightScale
                let robustRelief = Double(stats["relief_signal"]!) * RenderContract.heightScale

                let seaLevel = t.cfg.sea
                var lakeCount = 0
                var oceanCount = 0
                var snowCount = 0
                var vegCount = 0

                for i in 0..<t.cfg.count {
                    let hVal = t.h[i]
                    let wlVal = t.waterLevel[i]
                    if hVal <= seaLevel {
                        oceanCount += 1
                    } else if wlVal > hVal + 0.005 {
                        lakeCount += 1
                    }
                    if t.snow[i] > 0.05 { snowCount += 1 }
                    if t.veg[i] > 0.25 { vegCount += 1 }
                }

                let channelNodes = t.meander.channels.reduce(0) { $0 + $1.nodes.count }
                let stageName = targetYear == 0 ? "Jahr 0 (Einlauf)" : String(format: "Jahr %dk", Int(targetYear / 1000.0))

                print(String(
                    format: "| %d | %@ | %@ | %.2f m | %.2f m | %d | %d | %d | %d | %d |",
                    spec.seed, spec.name, stageName, maxY, robustRelief,
                    lakeCount, oceanCount, snowCount, vegCount, channelNodes
                ))
            }
        }
        print("=== ENDE MATRIXZAHLEN ===\n")
    }
}
