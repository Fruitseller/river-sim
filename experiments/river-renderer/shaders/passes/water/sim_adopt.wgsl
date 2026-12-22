// Warmstart nach einem Weltwechsel: Kacheln, die es im vorigen Stand schon gab, übernehmen
// dessen Wellen, Strömung, Schaum und Stoffe. Läuft einmal, nach `cs_ground` und `cs_seed`.
#import "passes/water/sim_rim.wgsl"

@group(3) @binding(1) var<storage, read> ground: array<Ground>;
@group(3) @binding(2) var<storage, read_write> state_a: array<vec4<f32>>;
@group(3) @binding(3) var<storage, read_write> state_b: array<vec4<f32>>;
@group(3) @binding(4) var tracers: texture_storage_2d<rgba16float, write>;
@group(3) @binding(5) var<storage, read> from_tile: array<u32>;   // Nummer im vorigen Stand oder NO_TILE
@group(3) @binding(6) var<storage, read> old_ground: array<Ground>;
@group(3) @binding(7) var<storage, read> old_state: array<vec4<f32>>;
@group(3) @binding(8) var old_tracers: texture_2d<f32>;

@compute @workgroup_size(16, 16)
fn cs_adopt(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) l: vec3<u32>) {
    let tile = group.x;
    let old = from_tile[tile];
    if (old == NO_TILE) {
        return;
    }
    let cell = l.y * TILE + l.x;
    let k = tile * CELLS + cell;
    let g = ground[k];
    let p = old_ground[old * CELLS + cell];
    // Anderes Wasser an derselben Stelle beginnt beim analytischen Feld.
    // Auf Land, das aus dem Wasser gehoben wurde, läge von jeder Welle ein Film am Hang.
    // Weit gefasst: Wandert ein Lauf in 60 Jahren ein Stück, ist es dasselbe Wasser, und jede
    // Stelle, die neu beginnt, springt im Tauschbild.
    let same = (1.0 - smoothstep(0.15, 0.50, abs(g.level - p.level)))
        * (1.0 - smoothstep(0.30, 1.00, distance(g.flow, p.flow)))
        * (1.0 - smoothstep(0.0, 0.05, g.bed - max(g.level, p.bed)));
    // Die Abweichung vom Spiegel zieht um, nicht die Tiefe: das Bett kann sich verschoben haben.
    let u = state_a[k];
    let v = old_state[old * CELLS + cell];
    let h = max(u.x + same * (v.x - max(p.level - p.bed, 0.0)), 0.0);
    let speed = mix(speed_of(u.x, u.yz), speed_of(v.x, v.yz), same);
    state_a[k] = vec4<f32>(h, select(vec2<f32>(0.0), speed * h, h >= DRY), 0.0);
    state_b[k] = state_a[k];
    let carried = textureLoad(old_tracers, atlas_corner(old) + vec2<i32>(l.xy), 0);
    textureStore(tracers, atlas_corner(tile) + vec2<i32>(l.xy), carried);
    var copies = rim_copies(tile, l.xy);
    for (var i = 0; i < 3; i++) {
        if (copies[i].x >= 0) {
            textureStore(tracers, atlas_corner(u32(copies[i].x)) + copies[i].yz, carried);
        }
    }
}
