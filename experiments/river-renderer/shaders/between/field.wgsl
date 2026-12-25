// Vorarbeit des eigenen Interpolators (`own.wgsl`), je Bildpaar einmal: Bewegung und Tiefe von jetzt auf
// einem festen Raster von 2×2 Ausgabepixeln je Texel, dem FELD. Dieselben Quellen wie `taa.wgsl`.
// Die interne Auflösung regelt das Spiel laufend, danach hängt nichts mehr an ihr.
#import "passes/taa/motion.wgsl"

@group(3) @binding(0) var opaque_depth: texture_depth_2d;   // vor `forward`
@group(3) @binding(1) var water_surface: texture_2d<f32>;
@group(3) @binding(2) var field_out: texture_storage_2d<rgba16float, write>;

// Es zählt der vorderste Nachbar: So wandern Kanten samt ihrem geglätteten Saum mit dem Vordergrund.
@compute @workgroup_size(8, 8)
fn cs_field(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(field_out);
    if (any(id.xy >= size)) {
        return;
    }
    let last = vec2<i32>(frame.viewport.xy) - 1;
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size);
    let at = vec2<i32>(floor(uv * frame.viewport.xy + frame.jitter.xy));   // Stelle im gerasterten Bild
    var front = clamp(at, vec2<i32>(0), last);
    var nearest = depth_at(front);
    for (var k = 0; k < 9; k++) {
        let q = clamp(at + vec2<i32>(k % 3, k / 3) - 1, vec2<i32>(0), last);
        let d = depth_at(q);
        if (d > nearest) {
            nearest = d;
            front = q;
        }
    }
    let m = visible_motion(front, textureLoad(opaque_depth, front, 0), textureLoad(water_surface, front, 0));
    // Nähe = log2 der Tiefe, der Himmel (0) liegt ganz hinten. Eine Wolke zählt mit ihrer eigenen: vor dem
    // Grund, dessen Tiefe hier steht, und hinter einem Grat, der vor ihr liegt.
    let near = max(log2(max(max(nearest, m.cloud), 1e-9)), -24.0);
    textureStore(field_out, id.xy, vec4<f32>(m.motion * vec2<f32>(size), near, 0.0));
}
