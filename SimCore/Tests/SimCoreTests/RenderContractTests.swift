import XCTest
@testable import SimCore

/// Wächter für das, was die Rust-Brücke (`RepoSource.bridge`) aus SimCore
/// übernehmen muss: Überhöhung (Issue #51), Produktions-Config (Issue #97) und
/// Einlauf der Generierung.
///
/// Textvergleich, weil die Brücke ein eigenes Swift-Paket ist und hier nicht
/// läuft. Was sie rechnet, prüfen die Rust-Tests in `crates/simbridge/tests`;
/// hier steht nur, was dort nicht auffiele: eine Welt mit eigener Config oder
/// ohne Einlauf ist in sich stimmig, nur nicht die kalibrierte.
final class RenderContractTests: XCTestCase {

    func testBridgeTakesTheHeightScaleFromTheContract() throws {
        XCTAssertEqual(RenderContract.heightScale, 24.0)
        assertContains(try RepoSource.probe(RepoSource.bridge), "pooled { RenderContract.heightScale }",
                       hint: "Die Brücke reicht RenderContract.heightScale weiter, statt eine Zahl zu halten")
    }

    /// „Neu" muss dieselbe eingelaufene Welt erzeugen wie der Start. Fehlt der
    /// Einlauf auf einem der beiden Wege, zeigt Jahr 0 dort wieder den
    /// synthetischen Startzustand (Punktgipfel + D8-Kerben).
    func testBothBridgeGeneratePathsSettle() throws {
        let bridge = try RepoSource.probe(RepoSource.bridge)
        assertContains(bridge, "years < 0 ? SimConfig.productionSettleYears : years",
                       hint: "Ohne eigene Angabe gilt der Einlauf der Produktion")
        XCTAssertEqual(bridge.count(of: "let settleYears = settle(settleYears)"), 2,
                       "rsb_create und rsb_generate müssen den Einlauf beide auflösen")
        assertContains(bridge, "Session(config: config, seed: seed, settleYears: settleYears)",
                       hint: "rsb_create läuft ein")
        assertContains(bridge, "generate(seed: seed, settleYears: settleYears)",
                       hint: "rsb_generate läuft ein")
    }

    /// Setzt die Brücke die Perf-Schalter selbst, fahren App und Mess-Harness
    /// still zwei Configs, und jede gemessene Zahl beschreibt eine Welt, die
    /// niemand sieht (Issue #97).
    func testBridgeReadsTheOneProductionConfig() throws {
        let bridge = try RepoSource.probe(RepoSource.bridge)
        assertContains(bridge, "var config = SimConfig.production",
                       hint: "Die Brücke fährt SimConfig.production")
        for flag in ["hydraulicSkipWaterSpawns", "meanderSpatialCutoffIndex"] {
            XCTAssertEqual(bridge.count(ofIdentifier: flag), 0,
                           "Die Brücke setzt `\(flag)` selbst — das gehört in SimConfig.production")
        }
    }

    /// Die Gegenseite, ausführbar: `production` ist genau `SimConfig()` plus
    /// die zwei Laufzeit-Schalter. Rutscht eine dritte Abweichung hinein, fährt
    /// die Produktion eine andere Physik als jede Kalibrierung und jeder Test —
    /// und die Kopfzeile des Mess-Harness behauptet weiter, sie zu spiegeln.
    func testProductionConfigIsTheDefaultsPlusTheTwoPerformanceFlags() {
        var expected = SimConfig()
        expected.hydraulicSkipWaterSpawns = true
        expected.meanderSpatialCutoffIndex = true
        XCTAssertEqual(SimConfig.production, expected,
                       "SimConfig.production weicht über die zwei Perf-Schalter "
                       + "hinaus von SimConfig() ab")
        XCTAssertEqual(SimConfig.productionSettleYears, 3000)

        var custom = SimConfig()
        custom.enableProductionPerformance()
        XCTAssertEqual(custom, SimConfig.production,
                       "enableProductionPerformance() auf SimConfig() muss genau SimConfig.production entsprechen")

        var nonDefault = SimConfig()
        nonDefault.n = 832
        nonDefault.world = 130
        nonDefault.enableProductionPerformance()
        XCTAssertTrue(nonDefault.hydraulicSkipWaterSpawns)
        XCTAssertTrue(nonDefault.meanderSpatialCutoffIndex)
        XCTAssertEqual(nonDefault.n, 832)
        XCTAssertEqual(nonDefault.world, 130)
    }

    /// Der Default des `Terrain`-Initialisierers ist eine Kopie von
    /// `RenderContract.defaultSeed`. Geprüft wird die Wirkung: gleicher Seed →
    /// bit-gleiches Feld (Determinismus-Invariante des Projekts).
    func testTerrainDefaultSeedMatchesTheContract() {
        var cfg = SimConfig()
        cfg.n = 96; cfg.world = calibrationWorld
        let implicitSeed = Terrain(config: cfg)
        let explicitSeed = Terrain(config: cfg, seed: RenderContract.defaultSeed)
        XCTAssertEqual(implicitSeed.h, explicitSeed.h,
                       "Terrain-Default-Seed weicht von RenderContract.defaultSeed ab")
    }
}
