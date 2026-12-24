import Foundation
import XCTest

@testable import SimCore
@testable import SimRender

/// Wächter der Welt-Sitzung (Issue #212): die Regeln, die sie jeder Brücke
/// abnimmt.
///
/// - Jede Weltänderung meldet die passende `TerrainChange`, und danach liefert
///   der Render-Zustand den frischen Stand.
/// - Ein laufender Hintergrund-Schritt wird vor jedem Lese- und
///   Schreibzugriff abgewartet.
/// - Höchstens ein Hintergrund-Schritt läuft zur Zeit.
/// - Hintergrund-Schritte sind bit-gleich zu synchronen.
///
/// Die Brücke nimmt den Hintergrund-Schritt ohne Frame (`beginStep(years:)`)
/// und fordert Frames nur als `.settled` an. Die Fassung mit `trigger` und
/// `pack` rufen nur noch diese Tests: Darüber sehen sie in den Job hinein. Der
/// Auslöser `.timelapse` ist geparkt (`ROADMAP.md` § Toter/geparkter Code).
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
            ("beginStep", .advanced, { _ in }, { session in
                XCTAssertTrue(session.beginStep(years: 200))
                XCTAssertTrue(session.finishStep())
            }),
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

    // MARK: - Abwarten

    /// Jeder Zugriff wartet einen RECHNENDEN Schritt ab und sieht danach
    /// dessen Ergebnis. Der Job hält an einer Schranke, die erst der Zugriff
    /// selbst öffnet, unmittelbar bevor er blockiert (`stepWillBlock`):
    /// ohne Abwarten öffnet sie niemand, und `stepWaits` bleibt 0. Kein
    /// Zeitfenster, also unabhängig von Scheduling und Rechnerlast.
    func testAccessWaitsForTheRunningStep() {
        let accesses: [(name: String, access: (WorldSession) -> Void)] = [
            ("year", { _ = $0.year }),
            ("values", { _ = $0.values(of: WorldField.all[0]) }),
            ("renderFrame", { _ = $0.renderFrame() }),
            ("step", { $0.step(years: 1) }),
            ("brush", { $0.brush(.raise, gx: 48, gz: 48, radiusWorld: 4, strength: 1, target: 0) }),
            ("generate", { $0.generate(seed: 7) }),
        ]
        for (name, access) in accesses {
            let world = session()
            let before = world.year
            let gate = DispatchSemaphore(value: 0)
            XCTAssertTrue(world.beginStep(years: 100) { gate.wait() })
            world.stepWillBlock = { gate.signal() }
            access(world)
            XCTAssertEqual(world.stepWaits, 1, "\(name) wartet den Schritt nicht ab")
            XCTAssertTrue(world.stepReady, "\(name): danach ist der Schritt fertig")
            XCTAssertTrue(world.finishStep(), "\(name): Abwarten ist kein Abholen")
            if name != "generate" {
                XCTAssertGreaterThanOrEqual(world.year, before + 100, "\(name): Schritt gerechnet")
            }
        }
    }

    /// Gibt der Besitzer die Sitzung frei, während ein Schritt rechnet, kehrt
    /// die Freigabe erst zurück, wenn der Schritt fertig ist: danach darf der
    /// Prozess enden, ohne dass der Job noch rechnet. Die Schranke trägt nur,
    /// solange der Job die Sitzung nicht selbst hält (Review #216). Deterministisch: der
    /// Job hängt an einer Schranke, die der Test erst öffnet, nachdem er
    /// gesehen hat, dass die Freigabe blockiert.
    func testReleasingTheSessionWaitsForTheRunningStep() {
        // Die Semaphoren ordnen alle Zugriffe auf beide Kästen.
        final class Flag: @unchecked Sendable { var done = false }
        final class Owner: @unchecked Sendable { var session: WorldSession? }
        let gate = DispatchSemaphore(value: 0), released = DispatchSemaphore(value: 0)
        let finished = Flag(), owner = Owner()
        owner.session = session()
        weak var watched = owner.session
        XCTAssertTrue(owner.session!.beginStep(years: 10) {
            gate.wait()
            finished.done = true
        })
        // Freigabe auf einem anderen Thread: der Test-Thread muss die Schranke
        // öffnen können, während das `deinit` wartet.
        DispatchQueue.global().async {
            owner.session = nil
            released.signal()
        }
        XCTAssertEqual(released.wait(timeout: .now() + 0.3), .timedOut,
                       "die Freigabe kehrt zurück, während der Schritt noch rechnet")
        gate.signal()
        XCTAssertEqual(released.wait(timeout: .now() + 30), .success)
        XCTAssertTrue(finished.done, "der Schritt ist nach der Freigabe fertig")
        XCTAssertNil(watched, "die Sitzung ist freigegeben")
    }

    // MARK: - Ein Schritt zur Zeit

    /// Solange ein Schritt unterwegs ist (auch fertig, aber nicht abgeholt),
    /// startet `beginStep` nichts.
    func testOnlyOneStepRunsAtATime() {
        let world = session()
        let before = world.year
        XCTAssertFalse(world.stepInFlight)
        XCTAssertTrue(world.beginStep(years: 10))
        XCTAssertTrue(world.stepInFlight)
        XCTAssertFalse(world.beginStep(years: 1000),
                       "zweiter Start, während der erste rechnet")
        _ = world.year   // wartet ab, holt nicht ab
        XCTAssertTrue(world.stepInFlight, "Abwarten ist kein Abholen")
        XCTAssertFalse(world.beginStep(years: 1000),
                       "zweiter Start, während der erste aufs Abholen wartet")
        XCTAssertTrue(world.finishStep())
        XCTAssertEqual(world.year, before + 10, "der abgewiesene Start hat nichts gerechnet")
        XCTAssertFalse(world.stepInFlight)
        XCTAssertFalse(world.finishStep(), "Abschluss genau einmal")
    }

    // MARK: - Determinismus

    /// Dieselbe Folge von Schritten über `beginStep` ergibt bit-gleich dieselbe
    /// Welt und dieselben Frames wie `step` — auch mit einem Pinselstrich
    /// zwischen zwei Schritten.
    func testBackgroundStepsAreBitIdenticalToSynchronousSteps() throws {
        let sync = session(), background = session()
        for world in [sync, background] {
            for _ in 0..<2 { world.step(years: 1000) }
            world.recomputeFlow()
        }
        XCTAssertEqual(sync.fingerprint(), background.fingerprint())

        for (index, years) in [15.0, 15.0, 240.0, 15.0, 60.0, 15.0].enumerated() {
            if index == 3 {
                // Pinsel zwischen zwei Schritten: erst abgeholt, dann gemalt.
                for world in [sync, background] {
                    world.brush(.raise, gx: 48, gz: 48, radiusWorld: 4, strength: 1, target: 0)
                    world.recomputeFlow()
                }
            }
            sync.step(years: years)
            let expected = sync.renderFrame()
            XCTAssertTrue(background.beginStep(years: years))
            XCTAssertTrue(background.finishStep())
            let got = background.renderFrame()

            XCTAssertEqual(background.fingerprint(), sync.fingerprint(),
                           "Welt nach Schritt \(index) weicht ab")
            XCTAssertEqual(got.heights, expected.heights)
            XCTAssertEqual(got.waterLevel, expected.waterLevel)
            let a = got.fields, b = expected.fields
            XCTAssertEqual(a.ribbonsRebuilt, b.ribbonsRebuilt)
            XCTAssertEqual(a.water, b.water, "Wasserfeld nach Schritt \(index)")
            XCTAssertEqual(a.colors, b.colors)
            XCTAssertEqual(a.surfaces, b.surfaces)
            XCTAssertEqual(a.covers, b.covers)
            XCTAssertEqual(a.flowDetail, b.flowDetail)
            XCTAssertEqual(a.protectMask, b.protectMask)
            XCTAssertEqual(a.forestMask, b.forestMask)
            XCTAssertEqual(a.plume, b.plume)
            XCTAssertEqual(background.riverRibbonMesh.vertices, sync.riverRibbonMesh.vertices)
        }
    }

    // MARK: - Quelltext: die Brücke fasst nur die Sitzung an

    /// Die Rust-Brücke hält weder Welt noch Render-Zustand noch Job und
    /// rechnet nichts am Frame vorbei. Der Compiler erzwingt das nicht: diese
    /// Typen sind `public`. Was die Sitzung daraus macht, prüfen die
    /// Verhaltenstests oben.
    func testBridgeTouchesOnlyTheSession() throws {
        let bridge = try RepoSource.probe(RepoSource.bridge)
        assertContains(bridge, "WorldSession(config: ", hint: "Die Brücke hält die Sitzung")
        for owned in ["Terrain", "RenderState", "BackgroundJob", "TerrainChange",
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
