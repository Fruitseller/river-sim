import XCTest
@testable import SimCore
@testable import SimRender

/// Abnahmematrix für Landschaftsqualität (Issue #150, Spec #156, Parent #117).
///
/// Definiert die standardisierten Vergleichswelten für reproduzierbare Vorher/Nachher-Vergleiche
/// und Abnahmemessungen zukünftiger Grafik- und Simulations-Tickets.
///
/// Enthält:
/// 1. Vertragsprüfungen der Matrixdefinition (ungatet, Teil der Pflichtsuite)
/// 2. Baseline-Metriken-Lauf der physikalischen Felder (gegatet mit RS_MEASURE=1, Namensendung Diagnostic)
final class GraphicsMatrixTests: XCTestCase {

    public struct MatrixWorldSpec {
        public let seed: UInt32
        public let name: String
        public let description: String
        public let primaryFeatures: [String]

        public init(seed: UInt32, name: String, description: String, primaryFeatures: [String]) {
            self.seed = seed
            self.name = name
            self.description = description
            self.primaryFeatures = primaryFeatures
        }
    }

    public static let standardYears: [Double] = [0.0, 20_000.0, 100_000.0]

    /// Verbindliche Spezifikation der Vergleichswelten.
    public static let matrixWorlds: [MatrixWorldSpec] = [
        // -------------------------------------------------------------
        // Seed 1337: Flusstal Soča (Referenzwelt der Studie #116)
        // Steiles Kerbtal, canyonartiger Hauptfluss, bewaldete Talsohle,
        // Grate und Mündung ins Meer.
        // -------------------------------------------------------------
        MatrixWorldSpec(
            seed: 1337,
            name: "Flusstal Soča",
            description: "Dramatisches felsiges Kerbtal mit Hauptfluss, Zuflüssen, dichter Talbewaldung und Meeresdelta",
            primaryFeatures: ["bewaldete Täler", "Flussschlucht", "Küste/Mündung", "kahle Grate"]
        ),

        // -------------------------------------------------------------
        // Seed 42: Binnenseen & Beckenlandschaft
        // Dokumentiert in #121/nickmcd für dynamisch füllende und schneidende
        // Krater- und Beckenseen, breite Verlandungszonen und Uferlinien.
        // -------------------------------------------------------------
        MatrixWorldSpec(
            seed: 42,
            name: "Seen- und Beckenplateau",
            description: "Hochplateau mit großem Binnensee, Verlandungsauen und dynamischem Auslass-Sill",
            primaryFeatures: ["Seen", "Verlandungszonen", "Seeufer", "bewaldete Beckenränder"]
        ),

        // -------------------------------------------------------------
        // Seed 20: Hochalpines Massiv & Kaltklima
        // Dokumentiert in melt-runoff-measurements.md für maximale Spitzenhöhe
        // (maxH 0.75), die meisten schneegespeisten Läufe (306) und glaziale Kare.
        // -------------------------------------------------------------
        MatrixWorldSpec(
            seed: 20,
            name: "Hochalpines Massiv",
            description: "Extremes Hochgebirge mit maximalem Relief, weiten Schneefeldern und schroffen Graten",
            primaryFeatures: ["verschneite Hänge", "kahle Grate", "glaziale Kare", "hochalpiner Übergang"]
        )
    ]

    // MARK: - Vertragsprüfungen (Teil der Pflichtsuite)

    func testMatrixContractSpecification() {
        let worlds = Self.matrixWorlds
        XCTAssertGreaterThanOrEqual(worlds.count, 3, "Mindestens 3 Seeds müssen in der Matrix definiert sein")
        XCTAssertTrue(worlds.contains { $0.seed == 1337 }, "Seed 1337 (Studienreferenz) ist Pflicht")

        let expectedYears = [0.0, 20_000.0, 100_000.0]
        XCTAssertEqual(Self.standardYears, expectedYears, "Matrix muss Jahre 0, 20k und 100k umfassen")

        for world in worlds {
            XCTAssertFalse(world.name.isEmpty, "Jede Welt braucht einen Namen")
            XCTAssertFalse(world.description.isEmpty, "Jede Welt braucht eine Beschreibung")
            XCTAssertGreaterThanOrEqual(world.primaryFeatures.count, 3, "Jede Welt deckt mindestens 3 Hauptmerkmale ab")
        }
    }

    func testMatrixLandscapeFeatureCoverage() {
        let allFeatures = Self.matrixWorlds.flatMap { $0.primaryFeatures }
        XCTAssertTrue(allFeatures.contains { $0.contains("bewaldet") }, "Bewaldete Täler müssen abgedeckt sein")
        XCTAssertTrue(allFeatures.contains { $0.contains("Schnee") || $0.contains("kahl") },
                      "Kahle oder verschneite Hänge müssen abgedeckt sein")
        XCTAssertTrue(allFeatures.contains { $0.contains("See") || $0.contains("Küste") || $0.contains("Mündung") },
                      "Seen oder Mündungen müssen abgedeckt sein")
    }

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
