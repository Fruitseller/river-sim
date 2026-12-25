import Foundation
import XCTest

@testable import SimCore
@testable import SimRender

/// Wächter der Welt-Sitzung (Issue #212): die Regeln, die sie jeder Brücke
/// abnimmt.
///
/// - Jede Weltänderung meldet die passende `TerrainChange`, und danach liefert
///   der Render-Zustand den frischen Stand.
/// - Die Sitzung rechnet bit-gleich, was `Terrain` und `RenderState` von Hand
///   ergeben.
final class WorldSessionTests: XCTestCase {

    private func session(seed: UInt32 = 1337) -> WorldSession {
        WorldSession(config: renderConfig(), seed: seed)
    }

    // MARK: - Art der Änderung

    /// Je Änderungsart kommt genau die `TerrainChange` an, die das
    /// Gedächtnis der Render-Pässe braucht (Issue #167: ein Pinsel als
    /// `.advanced` ließe veralteten Wald stehen, ein Sim-Schritt als `.edited`
    /// schaltete das Gedächtnis ab), und danach liefert der Material-Cache den
    /// Stand der JETZIGEN Welt.
    func testEveryChangeReportsItsKindAndLeavesFreshMaterials() throws {
        let path = FileManager.default.temporaryDirectory
            .appendingPathComponent("world-session-\(UUID().uuidString).\(WorldSnapshot.fileExtension)")
            .path
        _ = try WorldSnapshot.write(Terrain(config: renderConfig(), seed: 4711), to: path)
        defer { try? FileManager.default.removeItem(atPath: path) }

        // `prepare` läuft VOR dem Warmlaufen des Caches: so prüft der Fall nur
        // die Invalidierung seines eigenen Einstiegs.
        let changes: [(name: String, kind: TerrainChange,
                       prepare: (WorldSession) -> Void,
                       apply: (WorldSession) throws -> Void)] = [
            ("generate", .replaced, { _ in }, { $0.generate(seed: 4711) }),
            ("load", .replaced, { _ in }, { try $0.load(from: path) }),
            ("step", .advanced, { _ in }, { $0.step(years: 200) }),
            ("brush", .edited, { _ in }, {
                $0.brush(.flatten, gx: 48, gz: 48, radiusWorld: 14, strength: 1, target: 0.6)
            }),
            ("recomputeFlow", .edited, { session in
                session.brush(.lower, gx: 30, gz: 60, radiusWorld: 14, strength: 1, target: 0)
                session.step(years: 1)   // eine andere Art davor, damit `.edited` neu ankommt
            }, { $0.recomputeFlow() }),
        ]
        for (name, kind, prepare, apply) in changes {
            let world = session()
            prepare(world)
            let stale = world.renderFrame().fields.colors
            try apply(world)
            XCTAssertEqual(world.lastChange, kind, "\(name) meldet die falsche Art")
            let fresh = world.renderFrame().fields.colors
            XCTAssertNotEqual(fresh, stale,
                              "\(name): Farb-Cache steht noch auf dem alten Stand")
            XCTAssertFalse(fresh.isEmpty, "\(name): Material-Cache leer")
        }
    }

    // MARK: - Laden

    /// Ein fehlgeschlagenes Laden lässt Welt und Render-Zustand stehen.
    func testFailedLoadLeavesTheWorldUntouched() {
        let world = session()
        world.step(years: 50)
        let year = world.year
        XCTAssertThrowsError(try world.load(from: "/nonexistent/\(UUID().uuidString)"))
        XCTAssertEqual(world.year, year)
        XCTAssertEqual(world.lastChange, .advanced)
    }

    /// Ein Spielstand, der die Welt-Invariante verletzt (Issue #270), kommt
    /// an der Sitzung als geworfener `SnapshotError` an, die laufende Welt
    /// bleibt stehen. Die `description` ist die Meldung, die der Spieler sieht.
    func testBrokenSaveIsRejectedAndLeavesTheWorldUntouched() throws {
        let world = session()
        world.step(years: 50)
        let year = world.year
        var config = renderConfig()
        config.world = .nan
        let path = FileManager.default.temporaryDirectory
            .appendingPathComponent("broken-\(UUID().uuidString).\(WorldSnapshot.fileExtension)").path
        defer { try? FileManager.default.removeItem(atPath: path) }
        try WorldSnapshot.write(Terrain(allocating: config, seed: 1), to: path)
        XCTAssertThrowsError(try world.load(from: path)) { error in
            guard let snapshotError = error as? SnapshotError,
                  case .invalidState = snapshotError else {
                XCTFail("erwartet SnapshotError.invalidState, bekam \(error)")
                return
            }
            XCTAssertFalse(snapshotError.description.isEmpty)
        }
        XCTAssertEqual(world.year, year)
        XCTAssertEqual(world.lastChange, .advanced)
    }

    // MARK: - Determinismus

    /// Dieselbe Folge aus Schritten und Pinselstrich ergibt über die Sitzung
    /// bit-gleich dieselbe Welt und dieselben Frames wie `Terrain` und
    /// `RenderState` von Hand, mit der von Hand gemeldeten Art der Änderung.
    func testSessionEqualsWorldAndRenderStateByHand() {
        let session = session()
        let terrain = Terrain(config: renderConfig(), seed: 1337), render = RenderState()
        func step(_ years: Double) {
            session.step(years: years)
            terrain.step(dtYears: years)
            render.invalidate(terrain, .advanced)
        }
        func recomputeFlow() {
            session.recomputeFlow()
            terrain.recomputeFlowAfterEdit()
            render.invalidate(terrain, .edited)
        }
        for _ in 0..<2 { step(1000) }
        recomputeFlow()

        for (index, years) in [15.0, 15.0, 240.0, 15.0, 60.0, 15.0].enumerated() {
            if index == 3 {
                session.brush(.raise, gx: 48, gz: 48, radiusWorld: 4, strength: 1, target: 0)
                BrushTool.raise.apply(to: terrain, gx: 48, gz: 48, radiusWorld: 4, strength: 1, target: 0)
                render.invalidate(terrain, .edited)
                recomputeFlow()
            }
            step(years)
            let got = session.renderFrame()
            let a = got.fields, b = render.frame(terrain)

            XCTAssertEqual(session.fingerprint(), terrain.fingerprint(),
                           "Welt nach Schritt \(index) weicht ab")
            XCTAssertEqual(got.heights, terrain.h)
            XCTAssertEqual(got.waterLevel, terrain.waterLevel)
            XCTAssertEqual(a.ribbonsRebuilt, b.ribbonsRebuilt)
            XCTAssertEqual(a.water, b.water, "Wasserfeld nach Schritt \(index)")
            XCTAssertEqual(a.colors, b.colors)
            XCTAssertEqual(a.surfaces, b.surfaces)
            XCTAssertEqual(a.covers, b.covers)
            XCTAssertEqual(a.flowDetail, b.flowDetail)
            XCTAssertEqual(a.protectMask, b.protectMask)
            XCTAssertEqual(a.forestMask, b.forestMask)
            XCTAssertEqual(a.plume, b.plume)
            XCTAssertEqual(session.riverBands, render.riverBands)
        }
    }

    // MARK: - Quelltext: die Brücke fasst nur die Sitzung an

    /// Die Rust-Brücke hält weder Welt noch Render-Zustand und
    /// rechnet nichts am Frame vorbei. Der Compiler erzwingt das nicht: diese
    /// Typen sind `public`. Was die Sitzung daraus macht, prüfen die
    /// Verhaltenstests oben.
    func testBridgeTouchesOnlyTheSession() throws {
        let bridge = try RepoSource.probe(RepoSource.bridge)
        assertContains(bridge, "WorldSession(config: ", hint: "Die Brücke hält die Sitzung")
        for owned in ["Terrain", "RenderState", "TerrainChange",
                      "WaterFieldRenderer", "RiverRibbonRenderer", "TerrainColorRenderer",
                      "WaterRender"] {
            XCTAssertEqual(bridge.count(ofIdentifier: owned), 0,
                           "Die Brücke fasst `\(owned)` selbst an — das gehört hinter `WorldSession`")
        }
        for bypass in ["WorldSnapshot.read(", "WorldSnapshot.write(", ".apply(to:"] {
            XCTAssertFalse(bridge.contains(bypass),
                           "Die Brücke ändert oder liest die Welt an der Sitzung vorbei: `\(bypass)`")
        }
    }
}
