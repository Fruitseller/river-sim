import XCTest

@testable import SimCore

/// Die Produktionswelt eines Seeds bis Jahr 20.000, je Prozess EINMAL gerechnet
/// und von den Wächtern geteilt, die sie lesen (`Glacier`, `GlacierCrestShape`,
/// `ZielbildLandformTests`, `TimelapseTransitionTests`): `SimConfig.production`
/// mit Einlauf, danach 1000-Jahr-Schritte. Die Schrittfolge entscheidet über
/// die Welt; ein Test mit anderer Config oder anderem `dt` braucht eine eigene.
///
/// Gerechnet wird nur so weit, wie ein Test liest, ein einzelner Test fährt also
/// keinen Schritt mehr als mit einer eigenen Welt. Nur das Zeitmittel der Mäander
/// läuft auf jedem Arm mit Eis mit, auch wenn es keiner liest: Es entsteht unterwegs
/// (sechs Stichproben ab Jahr 10.000).
///
/// Zwischenstände gibt es als Wert, `end` ist die Welt selbst (die Cutoff-Zähler
/// stehen nicht in `TerrainState`) und nur zum LESEN da: wer sie liest, prüft das
/// mit `defer { world.assertUntouched() }`; wer weiterrechnet, nimmt `copy(of:)`.
///
/// Speicher (n = 720, 4,1 MB je Double-Feld, überschlagen): rund 0,2 GB je Welt
/// und 0,1 GB je Zwischenstand, für beide Seeds mit eisfreiem Arm 1,2 GB bis
/// zum Prozessende. Gemessene Spitze des Testprozesses in CI: 2,2 GB.
final class ProductionWorld {
    /// Seeds, die mehrere Tests lesen. Jede andere Welt gehört nur ihrem
    /// Aufrufer und wird mit ihm frei.
    private static let sharedSeeds: Set<UInt32> = [1337, 20]

    private struct Key: Hashable {
        let seed: UInt32
        let ice: Bool
    }

    /// `nonisolated(unsafe)` (Issue #201): `Terrain` ist nicht `Sendable`; XCTest
    /// ruft die Testmethoden eines Prozesses seriell auf.
    nonisolated(unsafe) private static var shared: [Key: ProductionWorld] = [:]

    /// `ice: false` ist der eisfreie Vergleichsarm, sonst dieselbe Config.
    static func of(_ seed: UInt32, ice: Bool = true) -> ProductionWorld {
        let key = Key(seed: seed, ice: ice)
        if let world = shared[key] { return world }
        let world = ProductionWorld(seed, ice: ice)
        if sharedSeeds.contains(seed) { shared[key] = world }
        return world
    }

    private let terrain: Terrain
    private var timeMean: ZielbildMetrics.MeanderTimeMean
    private var fingerprint: UInt64 = 0

    private init(_ seed: UInt32, ice: Bool) {
        var config = SimConfig.production
        if !ice { config.iceEnabled = false }
        let t = Terrain(config: config, seed: seed, settleYears: SimConfig.productionSettleYears)
        terrain = t
        // Erstes Fenster des Abnahmebogens: Jahr 10.000–20.000, alle 2000 Jahre.
        timeMean = ZielbildMetrics.MeanderTimeMean(t, windows: ice ? [ZielbildMetrics.meanderWindows[0]] : [])
    }

    var config: SimConfig { terrain.cfg }

    // Jeder Stand holt zuerst den davor: die Welt läuft nur vorwärts. Der eisfreie Arm hält
    // nur `end`, und das meldet jeder Zugriff gleich, unabhängig von der Reihenfolge der Tests.

    /// Jahr 0, nach dem Einlauf.
    private(set) lazy var start: TerrainState = {
        precondition(self.config.iceEnabled, "Zwischenstände gibt es nur vom Arm mit Eis")
        return self.advanced(to: 0).state
    }()

    private(set) lazy var landform2000: ZielbildMetrics.Landform = {
        _ = self.start
        return ZielbildMetrics.landform(self.advanced(to: 2_000))
    }()

    private(set) lazy var at5000: TerrainState = {
        _ = self.landform2000
        return self.advanced(to: 5_000).state
    }()

    /// Jahr 20.000, nur lesen. Eine geteilte Welt hält vorher alle Zwischenstände fest, der
    /// nächste Test könnte sie brauchen.
    private(set) lazy var end: Terrain = {
        if self.config.iceEnabled && Self.sharedSeeds.contains(self.terrain.seed) { _ = self.at5000 }
        let t = self.advanced(to: 20_000)
        self.fingerprint = t.fingerprint()
        return t
    }()

    /// Mäander-Kennzahlen über Jahr 10.000–20.000 (nur Eis-Arm).
    var meanderWindow: ZielbildMetrics.MeanderWindow {
        precondition(config.iceEnabled, "Das Zeitmittel gibt es nur vom Arm mit Eis")
        _ = end
        return timeMean.result[0]
    }

    /// Eigene Welt aus einem Stand, zum Weiterrechnen. Dass sie bit-gleich
    /// weiterläuft, prüfen die `WorldSnapshotTests`.
    func copy(of state: TerrainState) -> Terrain {
        let t = Terrain(allocating: config, seed: state.seed)
        t.restore(state)
        return t
    }

    /// Wächter: kein Leser hat die geteilte Welt verändert.
    func assertUntouched(file: StaticString = #filePath, line: UInt = #line) {
        let now = end.fingerprint()
        XCTAssertEqual(now, fingerprint, "Test hat die geteilte Produktionswelt verändert (Seed \(terrain.seed))",
                       file: file, line: line)
    }

    private func advanced(to year: Double) -> Terrain {
        precondition(terrain.years <= year, "Jahr \(year) ist schon überholt (Welt steht bei \(terrain.years))")
        timeMean.advance(terrain, to: year)
        return terrain
    }
}
