// PLATZHALTER für das Feld `crown` der Vegetation (gleicher Name, gleiches
// Format): runde Kronen auf einem gejitterten Raster in der Waldmaske.
// Entfällt, sobald die Vegetation ihr eigenes Feld einträgt.
#import "common/frame.wgsl"

@group(3) @binding(0) var crown_out: texture_storage_2d<rgba16float, write>;
@group(3) @binding(1) var field_forest: texture_2d<f32>;

const CELL: f32 = 0.16;

fn hash2(p: vec2<i32>) -> vec2<f32> {
    var h = vec2<u32>(p + 32768) * vec2<u32>(1597334677u, 3812015801u);
    let q = (h.x ^ h.y) * vec2<u32>(1597334677u, 3812015801u);
    return vec2<f32>(q >> vec2<u32>(8u)) / 16777215.0;
}

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(textureDimensions(crown_out));
    let xz = frame.field_rect.xy + uv * frame.field_rect.w;
    let base = vec2<i32>(floor(xz / CELL));
    var best = vec4<f32>(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let c = base + vec2<i32>(i, j);
            let r = hash2(c);
            let at = (vec2<f32>(c) + 0.15 + 0.7 * r) * CELL;
            let forest = textureSampleLevel(field_forest, samp_linear, (at - frame.field_rect.xy) * frame.field_rect.z, 0.0).r;
            if (forest < 0.25 + 0.5 * fract(r.x * 37.0 + r.y * 11.0)) {
                continue;
            }
            let radius = 0.065 + 0.04 * r.x;
            let d = distance(at, xz) / radius;
            if (d < 1.0) {
                let top = (0.22 + 0.16 * r.y) * (0.45 + 0.55 * sqrt(1.0 - d * d));
                if (top > best.g) {
                    best = vec4<f32>(0.07, top, 0.8, smoothstep(1.0, 0.8, d));
                }
            }
        }
    }
    textureStore(crown_out, id.xy, best);
}
