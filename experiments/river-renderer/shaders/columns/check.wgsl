// Gegenprobe zum hierarchischen Tracer: stur in kleinen Schritten durch dieselbe
// Fläche. Nur für `rc check` in kleiner Auflösung.
#import "trace.wgsl"

@bind var out_ghit: texture_storage_2d<rgba32float, write>;

@compute @workgroup_size(8, 8)
fn brute(@builtin(global_invocation_id) g: vec3u) {
    if (any(vec2f(g.xy) >= F.size)) { return; }
    let rd = camera_ray(vec2f(g.xy) + 0.5);
    let a = (W.org - F.pos.xz) / rd.xz;
    let b = (W.org + W.span - F.pos.xz) / rd.xz;
    let n = min(a, b); let f = max(a, b);
    var t = max(max(n.x, n.y), max((W.top - F.pos.y) / rd.y, 0.0));
    let te = min(f.x, f.y);
    let ds = 0.25 * W.d;
    var hit = -1.0;
    // Strahlen, die vor der Insel ins offene Meer treffen, sind nicht Gegenstand.
    let ts = sea_plane(F.pos, rd);
    if (ts > 0.0 && any(abs(to_uv(F.pos.xz + rd.xz * ts) - 0.5) > vec2f(0.5)) && ts < te) { t = te; }
    for (var i = 0; i < 40000 && t < te; i++) {
        let lod = max(log2(F.pixel / W.d) + log2(t + 1e-6), 0.0);
        if (F.pos.y + rd.y * t <= layer_h(to_uv(F.pos.xz + rd.xz * t), lod, SOLID_WATER)) { hit = t; break; }
        t += ds;
    }
    textureStore(out_ghit, g.xy, vec4f(hit, 0.0, 0.0, 0.0));
}
