import Foundation
import XCTest

@testable import SimCore
@testable import SimRender

/// Wächter für das Frame-Protokoll (Issue #94): `RenderState.frame` liefert die
/// Puffer eines Frames, Reihenfolge und Drosseln leben in SimRender und nicht
/// beim Aufrufer.
///
/// Das Spiel fordert nur `.settled` an (`rsb_prepare_frame`). Die Auslöser
/// `.jumpChunk`, `.timelapse` und `.stroke`, beide Drosseln und `waterBlend` sind
/// geparkt, die Tests dazu bewachen nur noch diesen Code (`ROADMAP.md`
/// § Toter/geparkter Code).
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
    func testRibbonResultReachesTheWaterFieldOfTheSameFrame() throws {
        // n = 192 und 4000 Jahre: die kleinste Paarung mit Bändern (s.
        // `WaterProtectMaskTests`, `CanopyTests`).
        let terrain = agedWorld(renderConfig(n: 192), years: 4000)

        let framed = RenderState(geometryMode: true)
        let frame = framed.frame(terrain, .settled, now: 0)
        let water = try XCTUnwrap(frame.overlays).water
        XCTAssertTrue(frame.ribbonsRebuilt, "Erster Frame muss die Bänder bauen")

        let byHand = builtRibbons(terrain)
        XCTAssertEqual(water,
                       WaterFieldRenderer().bytes(terrain, blend: 1.0, geometryMode: true,
                                                  bandChannelFlags: byHand.bandChannelFlags,
                                                  bandCoverage: byHand.bandCoverage,
                                                  bandOwner: byHand.bandOwner),
                       "Frame-Wasser weicht vom Handbau Bänder → Wasser ab")
        XCTAssertEqual(framed.riverRibbonMesh.vertices, byHand.mesh.vertices)

        let withoutBands = WaterFieldRenderer().bytes(terrain, blend: 1.0, geometryMode: true,
                                                      bandChannelFlags: [], bandCoverage: [])
        XCTAssertNotEqual(water, withoutBands,
                          "Testwelt ohne Bandwirkung — der Vergleich sagt dann nichts")
    }

    /// Schutz- und Waldmaske eines Frames sehen dessen Wasser und Bänder:
    /// bit-gleich zur Zusammensetzung aus den Renderern desselben Standes
    /// (Bänder → Wasser → Schutz → Wald) — intern beobachtet, extern gefahren
    /// nur der Frame (Issue #214).
    func testMasksAreBuiltFromTheSameFrame() throws {
        let terrain = agedWorld(renderConfig(n: 192), years: 4000)
        let render = RenderState(geometryMode: true)
        let overlays = try XCTUnwrap(render.frame(terrain, .settled, now: 0).overlays)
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
        let probed = RenderState(geometryMode: true), plain = RenderState(geometryMode: true)
        var memory: [Float] = [], instant: [Float] = []
        var lastYear = terrain.years
        var lagging = 0
        for frame in 0..<6 {
            if frame > 0 { terrain.step(dtYears: 100) }
            let now = Double(frame) * 0.5
            probed.invalidate(terrain, .advanced); plain.invalidate(terrain, .advanced)
            let mask = frameOverlays(probed, terrain, trigger: .timelapse, now: now).forestMask
            let target = probed.forestTarget(terrain)
            XCTAssertEqual(target.regrow(&memory, dtYears: terrain.years - lastYear), mask,
                           "Frame \(frame): Ziel + Gedächtnis weichen von der Frame-Waldmaske ab")
            XCTAssertEqual(target.regrow(&instant, dtYears: terrain.years - lastYear, tau: 0), target.mask,
                           "Frame \(frame): ohne Gedächtnis (τ = 0) bleibt das Ziel")
            XCTAssertEqual(frameOverlays(plain, terrain, trigger: .timelapse, now: now).forestMask, mask,
                           "Frame \(frame): das Ziel zu lesen hat den Frame verändert")
            lagging += zip(mask, target.mask).filter { $0 != $1 }.count
            lastYear = terrain.years
        }
        XCTAssertGreaterThan(lagging, 100,
                             "das Gedächtnis hält nichts zurück — der Vergleich sagt dann nichts")
    }

    // MARK: - Drosseln

    /// Der 1-Hz-Band-Deckel unterdrückt den Rebuild und lässt ihn nach Ablauf
    /// wieder zu; `settled` und `stroke` gehen an ihm vorbei.
    func testRibbonThrottleSuppressesAndThenAllowsTheRebuild() {
        let terrain = channelWorld()
        let render = RenderState(geometryMode: true)
        XCTAssertTrue(render.frame(terrain, .jumpChunk, now: 10).ribbonsRebuilt,
                      "Erste Prüfung ist immer fällig")

        terrain.meander.channels[0].nodes[1].x += 0.1
        XCTAssertFalse(render.frame(terrain, .jumpChunk, now: 10.999).ribbonsRebuilt,
                       "Vor Ablauf des Deckels darf nicht gebaut werden")
        XCTAssertTrue(render.frame(terrain, .jumpChunk, now: 11).ribbonsRebuilt,
                      "Nach Ablauf muss der Rebuild wieder zugelassen sein")

        terrain.meander.channels[0].nodes[1].x += 0.1
        XCTAssertTrue(render.frame(terrain, .stroke, now: 11.1).ribbonsRebuilt,
                      "Pinsel-Nachzug geht am Deckel vorbei")
        terrain.meander.channels[0].nodes[1].x += 0.1
        XCTAssertTrue(render.frame(terrain, .settled, now: 11.2).ribbonsRebuilt,
                      "Endstand geht am Deckel vorbei")
    }

    /// Unter der Delta-Schwelle wird nicht gebaut, auch wenn der Deckel frei ist.
    func testRibbonRebuildNeedsMovementAboveTheThreshold() {
        let terrain = channelWorld()
        let render = RenderState(geometryMode: true)
        _ = render.frame(terrain, .settled, now: 0)
        terrain.meander.channels[0].nodes[1].x += RenderState.ribbonRebuildDelta * 0.5
        XCTAssertFalse(render.frame(terrain, .settled, now: 5).ribbonsRebuilt)
    }

    /// Nach einem Welt-Eingriff (`.edited`) baut der abschließende
    /// `.settled`-Frame die Bänder auch ohne Knoten-Bewegung neu (Gelände,
    /// Abfluss und Seespiegel gehen in die Bänder ein); `.stroke` während des
    /// Strichs bleibt bei der Delta-Prüfung, und der Bau verbraucht den
    /// Eingriff (Review Neon Nr. 5).
    func testSettledFrameAfterAnEditRebuildsTheRibbons() {
        let terrain = channelWorld()
        let render = RenderState(geometryMode: true)
        _ = render.frame(terrain, .settled, now: 0)
        render.invalidate(terrain, .edited)
        XCTAssertFalse(render.frame(terrain, .stroke, now: 1).ribbonsRebuilt,
                       "Während des Strichs zählt weiter die Knoten-Bewegung")
        XCTAssertTrue(render.frame(terrain, .settled, now: 2).ribbonsRebuilt,
                      "Endstand nach dem Eingriff baut die Bänder neu")
        XCTAssertFalse(render.frame(terrain, .settled, now: 3).ribbonsRebuilt,
                       "Ohne neuen Eingriff kein zweiter Bau")
        render.invalidate(terrain, .advanced)
        XCTAssertFalse(render.frame(terrain, .settled, now: 4).ribbonsRebuilt,
                       "Ein Sim-Schritt ohne Bewegung baut nicht")
    }

    /// Ende-zu-Ende über die Sitzung (Strichende und Laden): nach Pinsel und Nachzug ist der Endstand derselbe,
    /// den das Laden dieser Welt zeigt — Wald, Schutzmaske und Bänder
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
        let session = WorldSession<WorldFrame>(config: world.cfg, seed: 1337,
                                               render: RenderState(geometryMode: true))
        var now = 0.0
        func settled() -> WorldFrame {
            now += 1
            return session.renderFrame(.settled, now: now)
        }
        try session.load(from: path)
        _ = settled()
        let n = world.cfg.n
        for (gx, gz) in [(60.0, 60.0), (130.0, 90.0)] {
            for _ in 0..<6 {
                session.brush(.flatten, gx: gx, gz: gz, radiusWorld: 1.0, strength: 3.0,
                              target: world.cfg.sea - 0.05)
            }
            session.recomputeFlow()
            let stroke = settled()
            _ = try session.save(to: edited)
            session.generate(seed: 99)
            _ = settled()
            try session.load(from: edited)
            let loaded = settled()
            let a = try XCTUnwrap(stroke.frame.overlays), b = try XCTUnwrap(loaded.frame.overlays)
            XCTAssertEqual(a.forestMask.count, n * n)
            XCTAssertEqual(zip(a.forestMask, b.forestMask).filter { $0 != $1 }.count, 0,
                           "Wald nach dem Laden wie nach dem Strich (\(gx), \(gz))")
            XCTAssertEqual(zip(a.protectMask, b.protectMask).filter { $0 != $1 }.count, 0,
                           "Schutzmaske nach dem Laden wie nach dem Strich (\(gx), \(gz))")
            XCTAssertEqual(stroke.ribbons.vertices, loaded.ribbons.vertices,
                           "Bänder nach dem Laden wie nach dem Strich (\(gx), \(gz))")
        }
    }

    /// Raster-Stempel-Modus (`RS_WATER_STAMP`): es gibt keine Bänder zu bauen.
    func testStampModeNeverBuildsRibbons() {
        let render = RenderState(geometryMode: false)
        XCTAssertFalse(render.frame(channelWorld(), .settled, now: 0).ribbonsRebuilt)
    }

    /// Die Overlay-Drossel des Zeitraffers: höchstens alle 0,30 s, mit dem
    /// kalibrierten Blend; alle anderen Auslöser liefern sofort und ohne Blende.
    func testTimelapseThrottlesOverlaysAndBlendsTheWater() throws {
        let terrain = channelWorld()
        let render = RenderState(geometryMode: true)
        let first = try XCTUnwrap(render.frame(terrain, .timelapse, now: 0).overlays)
        XCTAssertEqual(first.waterBlend, RenderState.timelapseWaterBlend)
        XCTAssertEqual(RenderState.timelapseWaterBlend, 0.15)

        let throttled = render.frame(terrain, .timelapse, now: 0.25)
        XCTAssertNil(throttled.overlays, "Vor 0,30 s kein Overlay-Upload")
        XCTAssertFalse(throttled.ribbonsRebuilt)
        XCTAssertNotNil(render.frame(terrain, .timelapse, now: 0.30).overlays,
                        "Nach Ablauf wieder zugelassen")

        let settled = try XCTUnwrap(render.frame(terrain, .settled, now: 0.31).overlays)
        XCTAssertEqual(settled.waterBlend, 1.0, "Endstand blendet nicht")
    }

    /// Wächter für geparkten Code: Mit `deferWaterTail` liefert die CPU das rohe
    /// Feld, der Blend reist im Frame mit. Im Spiel schaltet das niemand ein
    /// (`ROADMAP.md` § Toter/geparkter Code).
    /// Die Referenz entsteht direkt an den Renderern (Issue #214) — dieselben
    /// Bänder, dasselbe Wasser ohne Schwanzstufen.
    func testDeferredWaterTailHandsTheBlendToTheGPU() throws {
        let terrain = agedWorld(renderConfig(n: 96), years: 1000)
        let render = RenderState(geometryMode: true)
        render.deferWaterTail = true
        let overlays = try XCTUnwrap(render.frame(terrain, .timelapse, now: 0).overlays)
        XCTAssertEqual(overlays.waterBlend, RenderState.timelapseWaterBlend)
        let ribbons = builtRibbons(terrain)
        XCTAssertEqual(overlays.water,
                       WaterFieldRenderer().bytes(terrain, blend: 1.0, geometryMode: true,
                                                  bandChannelFlags: ribbons.bandChannelFlags,
                                                  bandCoverage: ribbons.bandCoverage,
                                                  deferTail: true))
    }
}
