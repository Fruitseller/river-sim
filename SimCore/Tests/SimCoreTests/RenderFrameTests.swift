import Foundation
import XCTest

@testable import SimCore
@testable import SimRender

/// Wächter für das Frame-Protokoll (Issue #94): `RenderState.frame` liefert die
/// Puffer eines Frames in der einzigen gültigen Reihenfolge.
final class RenderFrameTests: XCTestCase {

    /// Kleine Welt mit zwei Hand-Kanälen: genug für Band-Bau und Dirty-Vertrag,
    /// ohne einen Spin-up zu bezahlen.
    private func channelWorld() -> Terrain {
        let terrain = Terrain(config: renderConfig(), seed: 1337)
        terrain.meander.channels = [
            RiverChannel(nodes: [MeanderNode(x: 10, z: 10), MeanderNode(x: 12, z: 12)],
                         discharge: [100, 100]),
        ]
        return terrain
    }

    // MARK: - Reihenfolge

    /// Das Bänder-Ergebnis geht ins Wasserfeld DESSELBEN Frames: bit-gleich zum
    /// Handbau am eigenen `RiverRibbonRenderer` (Bänder, dann Wasser), und
    /// verschieden vom Feld ohne Bänder (sonst bewiese die Gleichheit nichts).
    func testRibbonResultReachesTheWaterFieldOfTheSameFrame() {
        // n = 192 und 4000 Jahre: die kleinste Paarung mit Bändern (s.
        // `WaterProtectMaskTests`, `CanopyTests`).
        let terrain = agedWorld(renderConfig(n: 192), years: 4000)

        let framed = RenderState()
        let frame = framed.frame(terrain)
        let water = frame.water
        XCTAssertTrue(frame.ribbonsRebuilt, "Erster Frame muss die Bänder bauen")

        let byHand = builtRibbons(terrain)
        XCTAssertEqual(water,
                       WaterFieldRenderer().bytes(terrain, bandChannelFlags: byHand.bandChannelFlags,
                                                  bandCoverage: byHand.bandCoverage,
                                                  bandOwner: byHand.bandOwner),
                       "Frame-Wasser weicht vom Handbau Bänder → Wasser ab")
        XCTAssertEqual(framed.riverRibbonMesh.vertices, byHand.mesh.vertices)

        let withoutBands = WaterFieldRenderer().bytes(terrain, bandChannelFlags: [], bandCoverage: [])
        XCTAssertNotEqual(water, withoutBands,
                          "Testwelt ohne Bandwirkung — der Vergleich sagt dann nichts")
    }

    /// Schutz- und Waldmaske eines Frames sehen dessen Wasser und Bänder:
    /// bit-gleich zur Zusammensetzung aus den Renderern desselben Standes
    /// (Bänder → Wasser → Schutz → Wald) — intern beobachtet, extern gefahren
    /// nur der Frame (Issue #214).
    func testMasksAreBuiltFromTheSameFrame() {
        let terrain = agedWorld(renderConfig(n: 192), years: 4000)
        let render = RenderState()
        let overlays = render.frame(terrain)
        XCTAssertEqual(overlays.protectMask,
                       WaterProtectMask.bytes(n: terrain.cfg.n,
                                              bandCoverage: render.riverRibbonMesh.bandCoverage,
                                              waterBytes: overlays.water,
                                              wetMeadow: render.wetMeadowMask,
                                              barSand: render.barMaterial(terrain).sand))

        // Wald: Zielmaske aus denselben Quellen wie im Frame — ein Gedächtnis,
        // das noch nichts hält, nimmt das Ziel an.
        // Seit Look-Iteration 12 endet der Wald am Wasserkörper der Bänder
        // (`bandCore`) statt an der Schutzmaske, mit Galeriewald davor; seit
        // Look-Iteration 14 sperrt die Schutzmaske wieder den Grundwald.
        let refMaterial = WetMeadow.apply(
            TerrainColorRenderer.buffers(terrain, bars: render.barMaterial(terrain)),
            mask: render.wetMeadowMask)
        let n = terrain.cfg.n
        XCTAssertEqual(overlays.forestMask,
                       ForestCanopyMask.target(
                           terrain, surfaces: refMaterial.surfaces, colors: refMaterial.colors,
                           bandCore: render.bandCore, waterBytes: overlays.water,
                           wetMeadow: render.wetMeadowMask, barSand: render.barMaterial(terrain).sand,
                           clump: ForestCanopyMask.clumpField(n: n, world: terrain.cfg.world),
                           riparianNoise: ForestCanopyMask.riparianField(n: n, world: terrain.cfg.world),
                           protect: overlays.protectMask).mask,
                       "Frame-Waldmaske weicht von der Zusammensetzung ab")
        XCTAssertTrue(overlays.forestMask.contains { $0 > 0 },
                      "Testwelt ohne Wald — der Vergleich sagt dann nichts")
    }

    /// Issue #273: `forestTarget` und `ForestTarget.regrow` sind die Waldmaske
    /// des Frames, zerlegt in Ziel und Gedächtnis. Ein eigenes Gedächtnis mit
    /// dem Produktions-τ trifft `overlays.forestMask` Frame für Frame
    /// bit-gleich, und das Ziel zu lesen verändert die Frames nicht (Zwilling
    /// ohne Abfrage). Darauf stützt sich `testCanopyChurnDiagnostic`.
    func testForestTargetAndMemoryReproduceTheFrameMask() {
        let terrain = agedWorld(renderConfig(n: 192), years: 4000)
        let probed = RenderState(), plain = RenderState()
        var memory: [Float] = [], instant: [Float] = []
        var lastYear = terrain.years
        var lagging = 0
        for frame in 0..<6 {
            if frame > 0 { terrain.step(dtYears: 100) }
            probed.invalidate(terrain, .advanced); plain.invalidate(terrain, .advanced)
            let mask = probed.frame(terrain).forestMask
            let target = probed.forestTarget(terrain)
            XCTAssertEqual(target.regrow(&memory, dtYears: terrain.years - lastYear), mask,
                           "Frame \(frame): Ziel + Gedächtnis weichen von der Frame-Waldmaske ab")
            XCTAssertEqual(target.regrow(&instant, dtYears: terrain.years - lastYear, tau: 0), target.mask,
                           "Frame \(frame): ohne Gedächtnis (τ = 0) bleibt das Ziel")
            XCTAssertEqual(plain.frame(terrain).forestMask, mask,
                           "Frame \(frame): das Ziel zu lesen hat den Frame verändert")
            lagging += zip(mask, target.mask).filter { $0 != $1 }.count
            lastYear = terrain.years
        }
        XCTAssertGreaterThan(lagging, 100,
                             "das Gedächtnis hält nichts zurück — der Vergleich sagt dann nichts")
    }

    // MARK: - Band-Bau

    /// Unter der Delta-Schwelle wird nicht gebaut, darüber schon.
    func testRibbonRebuildNeedsMovementAboveTheThreshold() {
        let terrain = channelWorld()
        let render = RenderState()
        _ = render.frame(terrain)
        terrain.meander.channels[0].nodes[1].x += RenderState.ribbonRebuildDelta * 0.5
        XCTAssertFalse(render.frame(terrain).ribbonsRebuilt)
        terrain.meander.channels[0].nodes[1].x += RenderState.ribbonRebuildDelta
        XCTAssertTrue(render.frame(terrain).ribbonsRebuilt)
    }

    /// Nach einem Welt-Eingriff (`.edited`) baut der nächste Frame die Bänder
    /// auch ohne Knoten-Bewegung neu (Gelände, Abfluss und Seespiegel gehen in
    /// die Bänder ein), und der Bau verbraucht den Eingriff (Review Neon Nr. 5).
    func testFrameAfterAnEditRebuildsTheRibbons() {
        let terrain = channelWorld()
        let render = RenderState()
        _ = render.frame(terrain)
        render.invalidate(terrain, .edited)
        XCTAssertTrue(render.frame(terrain).ribbonsRebuilt,
                      "Der Frame nach dem Eingriff baut die Bänder neu")
        XCTAssertFalse(render.frame(terrain).ribbonsRebuilt,
                       "Ohne neuen Eingriff kein zweiter Bau")
        render.invalidate(terrain, .advanced)
        XCTAssertFalse(render.frame(terrain).ribbonsRebuilt,
                       "Ein Sim-Schritt ohne Bewegung baut nicht")
    }

    /// Ende-zu-Ende über die Sitzung: nach Pinsel und Nachzug ist der Endstand
    /// derselbe, den das Laden dieser Welt zeigt — Wald, Schutzmaske und Bänder
    /// bit-gleich. Vor dem Fix blieb der Band-Bau des Vor-Pinsel-Stands
    /// stehen; gemessen (n = 192, 13 Pinselorte) wichen danach 201–853
    /// Waldzellen ab, auch fern vom Pinsel (der Nachzug rechnet Abfluss und
    /// Seespiegel neu).
    func testFinishedStrokeMatchesTheLoadedWorld() throws {
        let path = FileManager.default.temporaryDirectory
            .appendingPathComponent("frame-load-\(UUID().uuidString).\(WorldSnapshot.fileExtension)").path
        let edited = path + ".edited.\(WorldSnapshot.fileExtension)"
        defer {
            try? FileManager.default.removeItem(atPath: path)
            try? FileManager.default.removeItem(atPath: edited)
        }
        let world = agedWorld(renderConfig(n: 192), years: 2000, seed: 1337)
        _ = try WorldSnapshot.write(world, to: path)
        let session = WorldSession(config: world.cfg, seed: 1337)
        try session.load(from: path)
        _ = session.renderFrame()
        let n = world.cfg.n
        for (gx, gz) in [(60.0, 60.0), (130.0, 90.0)] {
            for _ in 0..<6 {
                session.brush(.flatten, gx: gx, gz: gz, radiusWorld: 1.0, strength: 3.0,
                              target: world.cfg.sea - 0.05)
            }
            session.recomputeFlow()
            let a = session.renderFrame().fields
            let strokeRibbons = session.riverRibbonMesh.vertices
            _ = try session.save(to: edited)
            session.generate(seed: 99)
            _ = session.renderFrame()
            try session.load(from: edited)
            let b = session.renderFrame().fields
            XCTAssertEqual(a.forestMask.count, n * n)
            XCTAssertEqual(zip(a.forestMask, b.forestMask).filter { $0 != $1 }.count, 0,
                           "Wald nach dem Laden wie nach dem Strich (\(gx), \(gz))")
            XCTAssertEqual(zip(a.protectMask, b.protectMask).filter { $0 != $1 }.count, 0,
                           "Schutzmaske nach dem Laden wie nach dem Strich (\(gx), \(gz))")
            XCTAssertEqual(strokeRibbons, session.riverRibbonMesh.vertices,
                           "Bänder nach dem Laden wie nach dem Strich (\(gx), \(gz))")
        }
    }
}
