import Foundation
import SimCore

/// Die Welt-Sitzung (Issue #212): besitzt die Welt (`Terrain`), ihren
/// Render-Zustand (`RenderState`) und den Hintergrund-Job des Zeitraffers
/// (`BackgroundJob`). Die Brücke `experiments/river-renderer/simbridge` hält
/// nur diese Sitzung und kopiert ihre Ergebnisse.
///
/// Die Regel der Brücke steht damit genau EINMAL, hier:
/// - Jeder Zugriff wartet zuerst einen laufenden Hintergrund-Schritt ab
///   (`world`/`render` unten).
/// - Jede Weltänderung meldet die passende `TerrainChange` (`change`). Eine
///   Änderung ohne Invalidierung lässt sich nicht schreiben: die Welt verlässt
///   die Sitzung nie, nach außen gibt es nur die benannten Änderungen und
///   gelesene Werte.
///
/// Wächter: `SimCoreTests/WorldSessionTests.swift`.
///
/// Vertrag wie `BackgroundJob`: EIN Besitzer-Thread ruft alle Methoden.
public final class WorldSession {
    /// Angefasst nur über `world` (s. dort); direkt nur in `beginStep`, das
    /// sie dem Job übergibt, und in `load`, das sie nach dem Abwarten ersetzt.
    private var storedWorld: Terrain
    private let storedRender = RenderState()
    private let job: BackgroundJob<Void>

    /// Alle Brücken-Wege fahren den Produktions-Einlauf selbst
    /// (`settleYears`), Testwelten nicht; deshalb ist er ein Argument.
    public convenience init(config: SimConfig, seed: UInt32, settleYears: Double = 0) {
        self.init(world: Terrain(config: config, seed: seed, settleYears: settleYears))
    }

    /// Beginnt mit einem Spielstand, ohne vorher eine Welt zu erzeugen.
    public convenience init(from path: String) throws {
        self.init(world: try WorldSnapshot.read(from: path))
    }

    private init(world: Terrain) {
        storedWorld = world
        job = BackgroundJob(label: "river-sim.step")
    }

    /// Ein laufender Job darf seine Sitzung nicht überleben: sein Code könnte
    /// danach entladen werden. Das trägt nur, weil der Job die Sitzung NICHT
    /// hält (s. `beginStep`): gibt der Besitzer sie frei, läuft dieses `deinit`
    /// sofort und wartet den Job ab
    /// (Wächter: `WorldSessionTests.testReleasingTheSessionWaitsForTheRunningStep`).
    deinit {
        job.wait()
    }

    /// DER Zugang zur Welt: wartet zuerst einen laufenden Hintergrund-Schritt
    /// ab. Ohne laufenden Job kostet das eine Sperre.
    private var world: Terrain {
        job.wait()
        return storedWorld
    }

    /// Wie `world`, für den Render-Zustand.
    private var render: RenderState {
        job.wait()
        return storedRender
    }

    /// Zuletzt gemeldete Art der Änderung, für die Wächter. Gehört wie die
    /// Welt dem Job, solange er rechnet.
    private var storedLastChange: TerrainChange?
    var lastChange: TerrainChange? {
        job.wait()
        return storedLastChange
    }

    /// DER Abschluss jeder Weltänderung.
    private func change(_ kind: TerrainChange) {
        Self.invalidate(world, render, kind)
        storedLastChange = kind
    }

    /// Die eine Stelle, an der eine Änderung den Render-Zustand erreicht —
    /// auch für den Hintergrund-Schritt, der am Tor vorbei arbeiten muss.
    /// Statisch, damit der Job die Sitzung nicht erfassen muss (s. `deinit`).
    private static func invalidate(_ terrain: Terrain, _ render: RenderState,
                                   _ kind: TerrainChange) {
        render.invalidate(terrain, kind)
    }

    // MARK: - Weltänderungen

    public func generate(seed: UInt32, settleYears: Double = 0) {
        world.generate(seed: seed, settleYears: settleYears)
        change(.replaced)
    }

    public func step(years: Double) {
        world.step(dtYears: years)
        change(.advanced)
    }

    public func brush(_ tool: BrushTool, gx: Double, gz: Double, radiusWorld: Double,
                      strength: Double, target: Double) {
        tool.apply(to: world, gx: gx, gz: gz, radiusWorld: radiusWorld,
                   strength: strength, target: target)
        change(.edited)
    }

    /// Nachzug nach einem Pinselstrich: `Terrain.recomputeFlowAfterEdit`.
    public func recomputeFlow() {
        world.recomputeFlowAfterEdit()
        change(.edited)
    }

    /// Lädt eine Welt aus `path` und ERSETZT die aktuelle (die Datei bringt
    /// ihre eigene Config mit, Issue #8). Im Fehlerfall bleibt alles, wie es
    /// war. Bei Erfolg ist der Zustand sofort vollständig (Seespiegel,
    /// Höhenbänder, Flüsse).
    public func load(from path: String) throws {
        let loaded = try WorldSnapshot.read(from: path)
        job.wait()
        storedWorld = loaded
        // `.replaced` erledigt alles: die Bänder bauen im nächsten Frame neu,
        // der Wald vergisst sein Gedächtnis. Dieselbe Politik wie beim
        // Generieren — Begründung an `RenderState.invalidate`.
        change(.replaced)
    }

    /// Schreibt die Welt nach `path`; Rückgabe: geschriebene Byte.
    public func save(to path: String) throws -> Int {
        try WorldSnapshot.write(world, to: path)
    }

    // MARK: - Hintergrund-Schritt (Zeitraffer)

    /// Startet `step(years)` auf einem Hintergrund-Thread und kehrt sofort
    /// zurück. `stepReady` fragt, ohne zu blockieren, `finishStep` schließt ab.
    ///
    /// Bis dahin ist der Schritt UNTERWEGS (`stepInFlight`). Ein Start, solange
    /// einer unterwegs ist, ist ein Fehler und startet nichts (Rückgabe
    /// `false`).
    ///
    /// Determinismus: der Job rechnet genau `step`, nur auf einem anderen
    /// Thread, und niemand sonst fasst die Welt dabei an.
    @discardableResult
    public func beginStep(years: Double) -> Bool { beginStep(years: years) {} }

    /// `finish` läuft nach dem Schritt noch im Job: daran halten die Wächter
    /// ihn an.
    func beginStep(years: Double, finish: @escaping () -> Void) -> Bool {
        guard !job.isPending else { return false }
        // Ohne Job unterwegs gehören Welt und Render-Zustand ab hier dem Job.
        // Er erfasst NUR sie, nie die Sitzung: hielte er sie, liefe ihr
        // `deinit` beim Freigeben erst nach dem Job, und die Freigabe kehrte
        // zurück, während er noch rechnet (Review #216).
        // `lastChange` setzt deshalb der Besitzer-Thread; lesen kann es
        // ohnehin erst, wer den Job abgewartet hat.
        let terrain = storedWorld, render = storedRender
        storedLastChange = .advanced
        return job.start {
            terrain.step(dtYears: years)
            Self.invalidate(terrain, render, .advanced)
            finish()
        }
    }

    /// Ist ein Hintergrund-Schritt unterwegs (rechnet oder wartet auf `finishStep`)?
    public var stepInFlight: Bool { job.isPending }

    /// Ist der Hintergrund-Schritt fertig? Blockiert nie.
    public var stepReady: Bool { job.isReady }

    /// Schließt den Hintergrund-Schritt ab (wartet, falls er noch rechnet).
    /// `false` = es war keiner unterwegs.
    @discardableResult
    public func finishStep() -> Bool { job.take() != nil }

    /// Wie oft der Besitzer-Thread auf Hintergrund-Schritte gewartet hat, für
    /// die Wächter.
    var stepWaits: Int { job.waits }
    /// Test-Haken von `BackgroundJob.willBlock`, für die Wächter.
    var stepWillBlock: (() -> Void)? {
        get { job.willBlock }
        set { job.willBlock = newValue }
    }

    // MARK: - Frame (Issue #94)

    /// Der Stand der Welt für den Renderer — Reihenfolge: `RenderState.frame`.
    public func renderFrame() -> WorldFrame {
        let terrain = world
        return WorldFrame(heights: terrain.h, waterLevel: terrain.waterLevel,
                          bands: terrain.heightBands, fields: render.frame(terrain))
    }

    // MARK: - Lesen

    public var config: SimConfig { world.cfg }
    public var seed: UInt32 { world.seed }
    public var year: Double { world.years }
    /// Werte eines Felds aus `WorldField.all`.
    public func values(of field: WorldField) -> FieldValues { field.values(in: world) }
    /// Fingerabdruck des kompletten Zustands-Inventars, für die Wächter.
    public func fingerprint() -> UInt64 { world.fingerprint() }

    /// Letztes Band-Bauergebnis, für die Wächter.
    var riverRibbonMesh: RibbonMesh { render.riverRibbonMesh }
}

/// Ein Frame samt den Welt-Werten desselben Stands.
public struct WorldFrame {
    public let heights: [Double]
    /// Der ratenbegrenzte SEESPIEGEL, nicht `hf` (s. `Terrain.waterLevel`).
    public let waterLevel: [Double]
    public let bands: HeightBands
    public let fields: RenderFrame
}
