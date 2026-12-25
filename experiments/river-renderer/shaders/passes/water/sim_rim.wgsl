// Über den Rand einer Kachel: Zellen der Nachbarn und das Schreiben in den Kachelatlas (sim_atlas.wgsl).
#import "passes/water/sim_common.wgsl"
#import "passes/water/sim_atlas.wgsl"

@group(3) @binding(0) var<storage, read> tiles: array<SimTile>;

// Nummer der Zelle (x, y) in der Nachbarkachel an `side` (Reihenfolge von `near`), ohne Nachbar `own`.
fn neighbor(w: u32, side: u32, x: u32, y: u32, own: u32) -> u32 {
    let n = tiles[w].near[side];
    return select(n * CELLS + y * TILE + x, own, n == NO_TILE);
}

// Randtexel fremder Kacheln, die diese Zelle ebenfalls zeigen: x Kachel (−1 = keine),
// yz Zelle relativ zu deren Ecke.
fn rim_copies(k: u32, l: vec2<u32>) -> array<vec3<i32>, 3> {
    let none = vec3<i32>(-1);
    var out = array<vec3<i32>, 3>(none, none, none);
    let edge_x = l.x == 0u || l.x == TILE - 1u;
    let edge_z = l.y == 0u || l.y == TILE - 1u;
    let side_x = select(1u, 0u, l.x == 0u);
    let side_z = select(3u, 2u, l.y == 0u);
    let there = vec2<i32>(select(-1, i32(TILE), l.x == 0u), select(-1, i32(TILE), l.y == 0u));
    var corner = NO_TILE;
    if (edge_x) {
        let n = tiles[k].near[side_x];
        if (n != NO_TILE) {
            out[0] = vec3<i32>(i32(n), there.x, i32(l.y));
            corner = tiles[n].near[side_z];
        }
    }
    if (edge_z) {
        let n = tiles[k].near[side_z];
        if (n != NO_TILE) {
            out[1] = vec3<i32>(i32(n), i32(l.x), there.y);
            corner = min(corner, tiles[n].near[side_x]);
        }
    }
    if (edge_x && edge_z && corner != NO_TILE) {
        out[2] = vec3<i32>(i32(corner), there);
    }
    return out;
}
