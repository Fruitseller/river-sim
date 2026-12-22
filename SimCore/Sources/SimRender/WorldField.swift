import SimCore

/// Die Felder, die ein Renderer außerhalb von Godot live aus der Welt liest
/// (Rust-Brücke `experiments/river-renderer/simbridge`): dasselbe Inventar,
/// dieselben Namen, Typen und Bedeutungen wie `simexport` in seine
/// `sim_*`-Puffer schreibt (`experiments/river-renderer/docs/EXPORT_FORMAT.md`
/// § Sim-Felder), hier ohne den Vorsatz `sim_`.
///
/// `simexport` liest die Spielstand-Datei, dies die laufende Welt. Dass beide
/// bit-gleich sind, prüft `crates/simbridge/tests/world.rs` je Feld.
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
            + grid(["underIce"], .u8) + grid(["flowWeight"], .f32) + grid(["strahler"], .i32)
            + [list("meander_cell", .f32, 2), list("meander_world", .f32, 2),
               list("meander_discharge", .f32), list("meander_width", .f32),
               list("meander_bend", .f32), list("meander_born", .f32),
               list("meander_run", .u32), list("meander_strip_starts", .u32),
               list("oxbow_cell", .f32, 2), list("oxbow_world", .f32, 2),
               list("oxbow_strip_starts", .u32), list("oxbow_age", .f32)]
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
        case "underIce": return .bool(terrain.ice.map { $0 > cfg.iceMinThickness })
        case "flowWeight": return .f64(terrain.nextFlowWeight())
        case "strahler": return .i32(terrain.strahlerOrders(minCells: cfg.renderMinCells))
        case "meander_cell":
            return .f32(channels.flatMap { $0.nodes.flatMap { [Float($0.x), Float($0.z)] } })
        case "meander_world":
            return .f32(channels.flatMap { $0.nodes.flatMap { [world($0.x), world($0.z)] } })
        case "meander_discharge": return .f64(channels.flatMap(\.discharge))
        case "meander_width":
            return .f64(channels.flatMap { ch in
                ch.nodes.indices.map { MeanderState.beltWidthCells(discharge: ch.discharge[$0], config: cfg) }
            })
        case "meander_bend":
            let h = terrain.h
            return .f64(channels.flatMap { ch in
                MeanderState.bendStrength(ch, config: cfg) { Self.bilinear(h, $0.x, $0.z, n: cfg.n) }
            })
        case "meander_born":
            return .f64(channels.flatMap { ch in ch.nodes.indices.map { ch.bornAt($0) } })
        case "meander_run":
            return .u32(channels.enumerated().flatMap { r, ch in ch.nodes.map { _ in UInt32(r) } })
        case "meander_strip_starts": return starts(channels.map(\.nodes.count))
        case "oxbow_cell": return .f32(oxbows.flatMap { $0.flatMap { [Float($0.x), Float($0.z)] } })
        case "oxbow_world": return .f32(oxbows.flatMap { $0.flatMap { [world($0.x), world($0.z)] } })
        case "oxbow_strip_starts": return starts(oxbows.map(\.count))
        case "oxbow_age": return .f64(terrain.meander.oxbowAge)
        default:
            guard let values = terrain.stateValues(name) else {
                preconditionFailure("WorldField \(name) steht in `all`, hat aber keine Quelle")
            }
            return values
        }
    }

    /// Bilineare Abtastung in Zellkoordinaten, am Rand geklemmt; Rechenweg wie
    /// `SimExport.bilinear`, sonst wäre `meander_bend` nicht bit-gleich.
    private static func bilinear(_ f: [Double], _ x: Double, _ z: Double, n: Int) -> Double {
        let xc = min(max(x, 0), Double(n - 1)), zc = min(max(z, 0), Double(n - 1))
        let i0 = min(Int(xc), n - 2), j0 = min(Int(zc), n - 2)
        let fx = xc - Double(i0), fz = zc - Double(j0)
        let a = f[j0 * n + i0], b = f[j0 * n + i0 + 1]
        let c = f[(j0 + 1) * n + i0], d = f[(j0 + 1) * n + i0 + 1]
        return (a * (1 - fx) + b * fx) * (1 - fz) + (c * (1 - fx) + d * fx) * fz
    }
}
