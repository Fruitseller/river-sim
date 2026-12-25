import Foundation
import SimCore

/// Die Welt-Sitzung (Issue #212): besitzt die Welt (`Terrain`) und ihren
/// Render-Zustand (`RenderState`). Die Brücke
/// `experiments/river-renderer/simbridge` hält nur diese Sitzung und kopiert
/// ihre Ergebnisse.
///
/// Die Regel der Brücke steht damit genau EINMAL, hier: jede Weltänderung
/// meldet die passende `TerrainChange` (`change`). Eine Änderung ohne
/// Invalidierung lässt sich nicht schreiben: die Welt verlässt die Sitzung
/// nie, nach außen gibt es nur die benannten Änderungen und gelesene Werte.
///
/// Wächter: `SimCoreTests/WorldSessionTests.swift`.
///
/// Vertrag: EIN Besitzer-Thread ruft alle Methoden.
public final class WorldSession {
    private var world: Terrain
    private let render = RenderState()
    /// Zuletzt gemeldete Art der Änderung, für die Wächter.
    private(set) var lastChange: TerrainChange?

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
        self.world = world
    }

    /// DER Abschluss jeder Weltänderung.
    private func change(_ kind: TerrainChange) {
        render.invalidate(world, kind)
        lastChange = kind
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
        world = loaded
        // `.replaced` erledigt alles: die Bänder bauen im nächsten Frame neu,
        // der Wald vergisst sein Gedächtnis. Dieselbe Politik wie beim
        // Generieren — Begründung an `RenderState.invalidate`.
        change(.replaced)
    }

    /// Schreibt die Welt nach `path`; Rückgabe: geschriebene Byte.
    public func save(to path: String) throws -> Int {
        try WorldSnapshot.write(world, to: path)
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
    var riverBands: RiverBands { render.riverBands }
}

/// Ein Frame samt den Welt-Werten desselben Stands.
public struct WorldFrame {
    public let heights: [Double]
    /// Der ratenbegrenzte SEESPIEGEL, nicht `hf` (s. `Terrain.waterLevel`).
    public let waterLevel: [Double]
    public let bands: HeightBands
    public let fields: RenderFrame
}
