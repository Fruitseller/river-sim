import SimCore

/// Die Felder, die der Renderer live aus der Welt liest (Brücke
/// `experiments/river-renderer/simbridge`), hier ohne den Vorsatz `sim_`. Bedeutung und
/// Einheit: `experiments/river-renderer/docs/EXPORT_FORMAT.md` § Sim-Felder.
///
/// Dass sie gleich dem Spielstand sind, prüft `crates/simbridge/tests/world.rs` je Feld
/// mit einem eigenen Leser der Datei, bis auf `flowWeight`, `meander_width` und
/// `meander_born`: Die stehen dort nicht, der Test prüft nur ihre Eigenschaften.
public struct WorldField: Sendable {
    /// Elementtyp beim Abnehmer: `f64` wird zu `f32` verengt, `Bool` zu 0/1.
    public enum Element: Sendable { case f32, i32, u32, u8 }

    public let name: String
    public let element: Element
    /// Werte je Element der Liste bzw. je Zelle (2 = x, z).
    public let components: Int
    /// `true` = Karte n×n, row-major `j*n + i`; `false` = Liste eigener Länge.
    public let isGrid: Bool

    public static let all: [WorldField] = {
        func grid(_ names: [String], _ element: Element) -> [WorldField] {
            // `order` ist die Pop-Reihenfolge des Priority-Flood, keine Karte.
            names.map { WorldField(name: $0, element: element, components: 1, isGrid: $0 != "order") }
        }
        func list(_ name: String, _ element: Element, _ components: Int = 1) -> WorldField {
            WorldField(name: name, element: element, components: components, isGrid: false)
        }
        let state = Terrain.stateFieldNames
        return grid(state.f64, .f32) + grid(state.i32, .i32) + grid(state.u8 + state.bool, .u8)
            + grid(["flowWeight"], .f32)
            + [list("meander_cell", .f32, 2), list("meander_world", .f32, 2),
               list("meander_discharge", .f32), list("meander_width", .f32),
               list("meander_born", .f32), list("meander_strip_starts", .u32),
               list("oxbow_cell", .f32, 2), list("oxbow_strip_starts", .u32), list("oxbow_age", .f32)]
    }()

    /// Leer = die zugehörige Physik ist in der Config aus (oder kein Lauf da).
    func values(in terrain: Terrain) -> FieldValues {
        let cfg = terrain.cfg
        let channels = terrain.meander.channels, oxbows = terrain.meander.oxbows
        func world(_ v: Double) -> Float { Float(v * cfg.cellSize - cfg.world / 2) }
        func starts(_ counts: [Int]) -> FieldValues {
            .u32(counts.reduce(into: [0]) { $0.append($0.last! + UInt32($1)) })
        }
        switch name {
        case "flowWeight": return .f64(terrain.nextFlowWeight())
        case "meander_cell":
            return .f32(channels.flatMap { $0.nodes.flatMap { [Float($0.x), Float($0.z)] } })
        case "meander_world":
            return .f32(channels.flatMap { $0.nodes.flatMap { [world($0.x), world($0.z)] } })
        case "meander_discharge": return .f64(channels.flatMap(\.discharge))
        case "meander_width":
            return .f64(channels.flatMap { ch in
                ch.nodes.indices.map { MeanderState.beltWidthCells(discharge: ch.discharge[$0], config: cfg) }
            })
        case "meander_born":
            return .f64(channels.flatMap { ch in ch.nodes.indices.map { ch.bornAt($0) } })
        case "meander_strip_starts": return starts(channels.map(\.nodes.count))
        case "oxbow_cell": return .f32(oxbows.flatMap { $0.flatMap { [Float($0.x), Float($0.z)] } })
        case "oxbow_strip_starts": return starts(oxbows.map(\.count))
        case "oxbow_age": return .f64(terrain.meander.oxbowAge)
        default:
            guard let values = terrain.stateValues(name) else {
                preconditionFailure("WorldField \(name) steht in `all`, hat aber keine Quelle")
            }
            return values
        }
    }
}
