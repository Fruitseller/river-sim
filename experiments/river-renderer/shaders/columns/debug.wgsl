// Debug-Ansichten: 1 Iterationen, 2 Normale, 3 Schicht, 4 Höhe/Makrofarbe,
// 5 Überhänge (rot: über dem Punkt steht Luft und darüber wieder Fels).
#import "trace.wgsl"

@bind var ghit: texture_2d<f32>;
@bind var color: texture_2d<f32>;
@bind var out_ldr: texture_storage_2d<rgba8unorm, write>;

fn heat(x: f32) -> vec3f {
    let t = sat(x) * 4.0;
    let a = array<vec3f, 5>(vec3f(0.02, 0.02, 0.12), vec3f(0.1, 0.3, 0.8), vec3f(0.2, 0.8, 0.5), vec3f(0.98, 0.85, 0.2), vec3f(0.9, 0.15, 0.1));
    let i = min(u32(t), 3u);
    return mix(a[i], a[i + 1u], t - f32(i));
}

@compute @workgroup_size(8, 8)
fn debug_view(@builtin(global_invocation_id) g: vec3u) {
    if (any(vec2f(g.xy) >= F.size)) { return; }
    let h = textureLoad(ghit, g.xy, 0);
    let rd = camera_ray(vec2f(g.xy) + 0.5 + F.jitter);
    let p = F.pos + rd * h.x;
    let uv = to_uv(p.xz);
    var c = vec3f(0.6, 0.75, 0.9);
    let mode = u32($debug);
    if (mode == 1u) { c = heat(h.z / $iter_scale); }
    else if (h.y > 0.0) {
        let lod = max(log2(F.pixel * h.x / W.d), 0.0);
        var n = bed_normal(uv, lod);
        if (h.y == 2.0) { n = vec3f(0.0, 1.0, 0.0); }
        if (h.y == 3.0) { n = rock_normal(p, F.pixel * h.x); }
        if (mode == 5u) {
            c = vec3f(0.25 + 0.75 * sat(dot(n, W.sun)));
            if (h.y == 2.0) { c = vec3f(0.1, 0.25, 0.4); }
            if (h.y == 3.0) {
                var air = false;
                for (var k = 1; k < 40; k++) {
                    let f = rock_sdf(p + vec3f(0.0, 0.012 * f32(k), 0.0), F.pixel * h.x);
                    if (f > 0.004) { air = true; }
                    if (air && f < 0.0) { c = vec3f(0.95, 0.15, 0.08) * (0.5 + 0.5 * c.x); break; }
                }
            }
        }
        else if (mode == 2u) { c = n * 0.5 + 0.5; }
        else if (mode == 3u) { c = select(vec3f(0.7, 0.55, 0.3), vec3f(0.1, 0.4, 0.7), h.y == 2.0) * (0.3 + 0.7 * sat(dot(n, W.sun))); }
        else {
            c = textureSampleLevel(color, lin, uv, 0.0).rgb;
            if (h.y == 2.0) { c = vec3f(0.05, 0.25, 0.35); }
            c = pow(c * (0.25 + 1.6 * sat(dot(n, W.sun))), vec3f(1.0 / 2.2));
        }
    }
    textureStore(out_ldr, g.xy, vec4f(c, 1.0));
}
