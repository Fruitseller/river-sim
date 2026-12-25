import XCTest
@testable import SimCore

/// Jede gespeicherte Eigenschaft von `Terrain` reist im Inventar
/// `TerrainState` mit oder steht hier mit ihrem Grund. Sonst wäre sie für
/// Fingerabdruck und Spielstand unsichtbar (Issue #98). Was ins Inventar gehört,
/// steht an `TerrainState`.
final class StateInventoryTests: XCTestCase {

    /// Bewusst nicht im Inventar.
    private static let notSaved: Set<String> = [
        // Eigener Block im Spielstand, und was daraus oder aus dem Seed entsteht.
        "cfg", "n", "noise", "vegTypeFactor", "mfdMinA", "mfdFlatCell",
        // Aus gespeicherten Feldern abgeleitet, bevor sie jemand liest:
        // `updateRunoffWeight` am Schrittanfang, `rebuildIceMask` in `restore`.
        "runoffWeight", "underIce",
        // Nur Diagnose, kein Pass liest sie.
        "beltSubsteps",
        // Arbeitspuffer: Ihr Pass schreibt sie, bevor er sie liest.
        "iceRate", "iceSurf", "iceEroH", "iceEro", "iceAvTarget", "iceAvFeed", "iceAvPhi",
        "vegScratch", "vegScratchRow",
        "basinSeen", "basinCells", "basinSlots", "orderPos", "orderPosValid", "pondSeen",
        "heap", "visited", "scratch",
        "incisionCoeff", "incisionGate", "braidStatus", "carveStatus",
        "mfdRoutes", "mfdRouteCounts", "mfdDispersed", "qs",
        "inBelt", "segOwner", "segPos",
        "trackBuf", "depositDampBuf", "dropletGateBuf", "deltaMouthCells",
    ]

    /// Im Inventar unter anderem Namen.
    private static let renamed = ["meander": ["meanderChannels", "oxbows", "oxbowAge"]]

    func testEveryStoredPropertyIsSavedOrNamedHere() {
        var c = SimConfig()
        c.n = 32; c.world = calibrationWorld
        func names(_ value: Any) -> Set<String> {
            Set(Mirror(reflecting: value).children.compactMap(\.label))
        }
        let stored = names(Terrain(allocating: c, seed: 1)), inventory = names(TerrainState())
        let saved = Set(stored.subtracting(Self.notSaved).flatMap { Self.renamed[$0] ?? [$0] })
        XCTAssertEqual(saved.subtracting(inventory), [],
                       "fehlt in TerrainState und damit in Spielstand und Fingerabdruck")
        XCTAssertEqual(inventory.subtracting(saved), [],
                       "TerrainState führt ein Feld, das Terrain nicht hat oder das hier als nicht gespeichert steht")
        XCTAssertEqual(Self.notSaved.subtracting(stored), [], "gibt es in Terrain nicht mehr")
    }
}
