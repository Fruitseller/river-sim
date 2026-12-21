// Primärsicht: ein Strahl je Pixel.
#import "trace.wgsl"

@bind var out_ghit: texture_storage_2d<rgba32float, write>;

@compute @workgroup_size(8, 8)
fn primary(@builtin(global_invocation_id) g: vec3u) {
    if (any(vec2f(g.xy) >= F.size)) { return; }
    let px = vec2f(g.xy) + 0.5 + F.jitter;
    let rd = camera_ray(px);
    var h = trace(F.pos, rd, 0.0, 1e4, F.pixel, SOLID_WATER);
    if (h.kind == MISS) {
        let t = sea_plane(F.pos, rd);
        if (t > 0.0) { h.t = t; h.kind = WATER; }
    }
    textureStore(out_ghit, g.xy, vec4f(h.t, f32(h.kind), f32(h.iters), 0.0));
}
