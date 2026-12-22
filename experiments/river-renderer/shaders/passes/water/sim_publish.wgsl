// Zustand der Kacheln → Atlas `sim_flow` für alle Leser: xy Geschwindigkeit,
// z Abweichung des Spiegels von W, w 0 außerhalb, sonst 1 + Schaumquelle.
#import "common/frame.wgsl"
#import "passes/water/sim_rim.wgsl"

@group(3) @binding(1) var<storage, read> ground: array<Ground>;
@group(3) @binding(2) var<storage, read> state: array<vec4<f32>>;
@group(3) @binding(3) var dst: texture_storage_2d<rgba16float, write>;
@group(3) @binding(4) var<storage, read> active_tiles: array<u32>;
@group(3) @binding(5) var sim_index: texture_2d<u32>;

const SPAN: u32 = 18u;
var<workgroup> cells: array<vec4<f32>, 324>;   // Spiegel, Tiefe, Geschwindigkeit

fn load(k: u32) -> vec4<f32> {
    let s = state[k];
    return vec4<f32>(s.x + ground[k].bed, s.x, speed_of(s.x, s.yz));
}

fn neighbor(w: u32, side: u32, x: u32, y: u32, own: u32) -> u32 {
    let n = tiles[w].near[side];
    return select(n * CELLS + y * TILE + x, own, n == NO_TILE);
}

@compute @workgroup_size(16, 16)
fn cs_publish(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) l: vec3<u32>) {
    let tile = active_tiles[group.x];
    let k = tile * CELLS + l.y * TILE + l.x;
    let at = (l.y + 1u) * SPAN + l.x + 1u;
    cells[at] = load(k);
    if (l.x == 0u) { cells[at + TILE] = load(neighbor(tile, 1u, l.x, l.y, k)); }
    if (l.x == TILE - 1u) { cells[at - TILE] = load(neighbor(tile, 0u, l.x, l.y, k)); }
    if (l.y == 0u) { cells[at + TILE * SPAN] = load(neighbor(tile, 3u, l.x, l.y, k)); }
    if (l.y == TILE - 1u) { cells[at - TILE * SPAN] = load(neighbor(tile, 2u, l.x, l.y, k)); }
    workgroupBarrier();

    let g = ground[k];
    let c = cells[at];
    let e = cells[at + 1u];
    let o = cells[at - 1u];
    let s = cells[at + SPAN];
    let n = cells[at - SPAN];
    var level = c.x;
    if (c.y < DRY) {
        // Trocken: den Spiegel der nassen Nachbarn fortsetzen, damit die
        // Uferlinie zwischen den Zellen liegt und nicht auf ihnen.
        let wet = vec4<f32>(step(DRY, e.y), step(DRY, o.y), step(DRY, s.y), step(DRY, n.y));
        let sum = wet.x + wet.y + wet.z + wet.w;
        level = min(g.level, g.bed - 0.004);
        if (sum > 0.0) {
            level = dot(wet, vec4<f32>(e.x, o.x, s.x, n.x)) / sum;
        }
    }
    let inv = f32(textureDimensions(sim_index).x * TILE) / frame.field_rect.w;
    // Wo Wasser zusammenschießt (Wechselsprung, Brecher) oder schießt, reißt es Luft ein.
    let squeeze = -0.5 * inv * (e.z - o.z + s.w - n.w);
    let speed = length(c.zw);
    let froude = speed / sqrt(GRAVITY * max(c.y, 0.01));
    let steep = 0.5 * inv * length(vec2<f32>(e.x - o.x, s.x - n.x));
    var source = smoothstep(0.7, 3.5, squeeze) * smoothstep(0.10, 0.35, speed) + 0.7 * smoothstep(0.95, 1.6, froude) * smoothstep(0.25, 0.6, speed);
    // Brandung: die Front reißt auf, sobald sie steiler als etwa 1:4 steht.
    source = mix(source, 1.4 * smoothstep(0.16, 0.42, steep) + smoothstep(0.8, 3.0, squeeze), g.sea * smoothstep(0.32, 0.22, c.y));
    source *= smoothstep(DRY, 0.012, c.y);
    let out = vec4<f32>(c.zw, clamp(level - g.level, -0.4, 0.4), 1.0 + clamp(source, 0.0, 2.0));
    textureStore(dst, atlas_corner(tile) + vec2<i32>(l.xy), out);
    var copies = rim_copies(tile, l.xy);
    for (var i = 0; i < 3; i++) {
        if (copies[i].x >= 0) {
            textureStore(dst, atlas_corner(u32(copies[i].x)) + copies[i].yz, out);
        }
    }
}
