@testable import SimCore

/// Von Hand gebaute Welten, die mehrere Testklassen brauchen.

/// Ein V-Tal entlang Zeile 30, nach Osten fallend. Jede Zelle entwässert ins
/// Tal, das Tal nach Osten an den Rand: EIN Fluss.
func beltValleyWorld(year: Double = 0, _ configure: (inout SimConfig) -> Void = { _ in }) -> Terrain {
    var c = renderConfig(n: 64)
    c.meanderBeltMinCells = 100
    configure(&c)
    let t = Terrain(allocating: c, seed: 1)
    var s = t.state
    for k in s.h.indices {
        s.h[k] = 0.6 - 0.002 * Double(k % c.n) + 0.003 * abs(Double(k / c.n) - 30)
    }
    s.hf = s.h
    s.waterLevel = s.h
    s.years = year
    t.restore(s)
    t.computeFlow()
    return t
}

/// Eine Linie in `beltValleyWorld`, die dem Tal bis x = 20 folgt, dann bis x = 50 auf
/// Zeile 40 ausweicht (zehn Zellen neben dem Fluss, länger als
/// `meanderBeltAbandonMinWidths`) und danach zurückkehrt, mit einem geerbten,
/// viel zu großen Abfluss.
func beltDetourLine(_ t: Terrain) -> RiverChannel {
    var pts: [MeanderNode] = []
    for x in 4...20 { pts.append(MeanderNode(x: Double(x), z: 30)) }
    for z in 31...40 { pts.append(MeanderNode(x: 20.5, z: Double(z))) }
    for x in 21...50 { pts.append(MeanderNode(x: Double(x), z: 40)) }
    for z in stride(from: 39, through: 31, by: -1) { pts.append(MeanderNode(x: 50.5, z: Double(z))) }
    for x in 51...60 { pts.append(MeanderNode(x: Double(x), z: 30)) }
    return t.meander.resampled(RiverChannel(nodes: pts, discharge: Array(repeating: 50_000, count: pts.count)),
                               config: t.cfg)
}

/// Ebene auf 0,3 mit je einem Lauf in den Zeilen `rows`, Spalten `columns`, D8 von
/// links nach rechts. `discharge` in Vielfachen von `renderMinCells`. `edit`
/// ändert den Zustand zuletzt (Wand, Tümpel).
func streamWorld(n: Int, rows: [Int], columns: ClosedRange<Int>, discharge: Double = 20,
                 edit: (inout TerrainState) -> Void = { _ in }) -> Terrain {
    let config = renderConfig(n: n)
    let terrain = Terrain(allocating: config, seed: 1337)
    var state = terrain.state
    let cellArea = config.cellSize * config.cellSize
    state.h = [Double](repeating: 0.3, count: n * n)
    for row in rows {
        for i in columns {
            let k = row * n + i
            state.areaMFD[k] = discharge * config.renderMinCells * cellArea
            state.area[k] = state.areaMFD[k]
            state.streamMap[k] = 1
            if i < columns.upperBound { state.receiver[k] = Int32(k + 1) }
        }
    }
    state.waterLevel = state.h
    edit(&state)
    terrain.restore(state)
    return terrain
}
