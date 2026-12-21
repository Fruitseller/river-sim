// Primärsicht: ein Strahl je Pixel.
#import "trace.wgsl"

@bind var out_ghit: texture_storage_2d<rgba32float, write>;

@compute @workgroup_size(8, 8)
fn primary(@builtin(global_invocation_id) g: vec3u) {
    if (any(vec2f(g.xy) >= F.size)) { return; }
    let px = vec2f(g.xy) + 0.5 + F.jitter;
    let rd = camera_ray(px);
    // Steht die Kamera außerhalb des Quadrats, endet der Strahl an der Meeresebene davor.
    var far = 1e4;
    let ts = sea_plane(F.pos, rd);
    if (ts > 0.0 && any(abs(to_uv(F.pos.xz + rd.xz * ts) - 0.5) > vec2f(0.5))) { far = ts; }
    var h = march(F.pos, rd, 0.0, far, F.pixel, SOLID_WATER, $shell > 0.0);
    if (h.kind == MISS) {
        if (ts > 0.0) { h.t = ts; h.kind = WATER; }
    }
    textureStore(out_ghit, g.xy, vec4f(h.t, f32(h.kind), f32(h.iters), 0.0));
}
