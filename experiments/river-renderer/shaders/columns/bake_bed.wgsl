// Bett, Wasser und Pyramide des Säulenatlas.
#import "common.wgsl"
#import "terrain_base.wgsl"

@bind var still: texture_2d<f32>;      // 720², Spiegel oder −100
@bind var river_h: texture_2d<f32>;    // half²
@bind var river_a: texture_2d<f32>;
@bind var state: texture_2d<f32>;      // verstärktes Relief (erode.wgsl)

@bind var bed: texture_2d<f32>;
@bind var water: texture_2d<f32>;
@bind var src: texture_2d<f32>;
@bind var out_bed: texture_storage_2d<r32float, write>;
@bind var out_water: texture_storage_2d<r32float, write>;
@bind var out_pyr: texture_storage_2d<rgba32float, write>;
@bind var shell: texture_2d<f32>;
@bind var geo: texture_2d<f32>;
@bind var out_shell: texture_storage_2d<rgba16float, write>;
@bind var out_r32: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8)
fn bed_base(@builtin(global_invocation_id) g: vec3u) {
    let dim = vec2f(textureDimensions(out_bed));
    let uv = (vec2f(g.xy) + 0.5) / dim;
    let xz = from_uv(uv);
    var h = textureLoad(state, g.xy, 0).x;
    // Meeresgrund weit geglättet: die Sim-Zellen zeichneten sonst Kanten durchs Wasser.
    let sink = smoothstep(0.10, 0.60, W.sea - h);
    if (sink > 0.0) {
        var s = 0.0; var w = 0.0;
        for (var y = -3; y <= 3; y++) { for (var x = -3; x <= 3; x++) {
            let q = exp(-f32(x * x + y * y) / 6.0);
            s += q * textureSampleLevel(base, lin, uv + vec2f(f32(x), f32(y)) * 2.5 / 720.0, 0.0).x; w += q;
        } }
        h = mix(h, min(s / w, W.sea - 0.08), sink) + sink * 0.10 * fbm2(xz * 0.8, 5u, 41u);
    }
    let rh = textureSampleLevel(river_h, lin, uv, 0.0);
    let ra = textureSampleLevel(river_a, lin, uv, 0.0);
    // Gelände neben dem Fluss: Schluchtwand als Obergrenze, Damm als Untergrenze.
    h = min(h, rh.z);
    h = max(h, min(rh.w, h + 0.25));
    // Im Korridor gilt dessen Bett; am Fuß (Gewicht → 0) geht es ins Gelände über.
    if (ra.z > 0.0) {
        let n = fbm2(xz * 5.0, 4u, 3u);
        // Uferlinie mit Buchten und Zungen statt der glatten Bandkante.
        let s = textureSampleLevel(river_s, lin, uv, 0.0).x + 0.05 * n;
        // Überall über dem Spiegel, sonst endete das Wasser erst am Rasterrand.
        let ripple = 0.5 + 0.5 * gnoise(xz * 9.0, 8u);
        let bank = rh.y + s * (mix(0.28, 0.085, ra.w) + 0.05 * n) + 0.010 * ripple * smoothstep(0.0, 0.12, s);
        let wet = min(rh.x, rh.y + 0.22 * s) + 0.010 * n * smoothstep(0.0, -0.06, s);
        let r = select(max(rh.x, bank), wet, s < 0.0);
        h = mix(h, r, smoothstep(0.0, 0.15, ra.z));
    }
    textureStore(out_bed, g.xy, vec4f(h, 0.0, 0.0, 0.0));
}

// Spiegel: stehendes Gewässer (gültige Nachbarn gewichtet) oder Fluss.
@compute @workgroup_size(8, 8)
fn water_bake(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_water));
    let p = uv * vec2f(textureDimensions(still)) - 0.5;
    let i = vec2i(floor(p));
    let f = p - floor(p);
    var s = 0.0; var w = 0.0;
    for (var k = 0; k < 4; k++) {
        let o = vec2i(k & 1, k >> 1);
        let v = textureLoad(still, clamp(i + o, vec2i(0), vec2i(textureDimensions(still)) - 1), 0).x;
        let q = select(1.0 - f.x, f.x, o.x == 1) * select(1.0 - f.y, f.y, o.y == 1);
        if (v > -50.0) { s += v * q; w += q; }
    }
    var level = -100.0;
    if (w > 1e-4) { level = s / w; }
    // Der Spiegel reicht nur knapp über die Uferlinie; dahinter ist Böschung.
    if (textureLoad(river_s, g.xy, 0).x < 0.16) { level = max(level, textureLoad(river_h, g.xy, 0).y); }
    textureStore(out_water, g.xy, vec4f(level, 0.0, 0.0, 0.0));
}

// Mittelwert-Mips des Betts (Quelle = eine Stufe feiner).
@compute @workgroup_size(8, 8)
fn mean_mip(@builtin(global_invocation_id) g: vec3u) {
    let c = vec2i(g.xy) * 2;
    let v = textureLoad(src, c, 0).x + textureLoad(src, c + vec2i(1, 0), 0).x
          + textureLoad(src, c + vec2i(0, 1), 0).x + textureLoad(src, c + vec2i(1, 1), 0).x;
    textureStore(out_r32, g.xy, vec4f(v * 0.25, 0.0, 0.0, 0.0));
}

// Wo steiler Fels ansteht, und wie weit seine Lagen vor- und zurückspringen.
@compute @workgroup_size(8, 8)
fn shell_bake(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_shell));
    let e = 6.0 / W.fine;
    let gx = textureSampleLevel(bed, lin, uv + vec2f(e, 0.0), 3.0).x - textureSampleLevel(bed, lin, uv - vec2f(e, 0.0), 3.0).x;
    let gz = textureSampleLevel(bed, lin, uv + vec2f(0.0, e), 3.0).x - textureSampleLevel(bed, lin, uv - vec2f(0.0, e), 3.0).x;
    let slope = length(vec2f(gx, gz)) / (2.0 * e * W.span);
    let s = textureSampleLevel(surface, lin, uv, 0.0);
    let steep = smoothstep(0.75, 1.45, slope + 0.5 * (s.y - 0.5));
    let a = steep * (0.045 + 0.165 * smoothstep(1.4, 4.0, slope)) * $shell;
    let k = 3.0 / W.fine;
    let hx = textureSampleLevel(bed, lin, uv + vec2f(k, 0.0), 1.6).x - textureSampleLevel(bed, lin, uv - vec2f(k, 0.0), 1.6).x;
    let hz = textureSampleLevel(bed, lin, uv + vec2f(0.0, k), 1.6).x - textureSampleLevel(bed, lin, uv - vec2f(0.0, k), 1.6).x;
    let bed0 = textureSampleLevel(geo, lin, uv, 0.0).x;
    textureStore(out_shell, g.xy, vec4f(select(0.0, a, a > 0.004), vec2f(hx, hz) / (2.0 * k * W.span), bed0));
}

// Knoten der Stufe 0 decken 2×2 Feintexel. Bilinear gelesen greift die Fläche
// darin auf 4×4 Texel zu, also ist das Maximum darüber die sichere Schranke.
@compute @workgroup_size(8, 8)
fn pyr_base(@builtin(global_invocation_id) g: vec3u) {
    let top = vec2i(textureDimensions(bed)) - 1;
    let c = vec2i(g.xy) * 2 - 1;
    var m = -1e9;
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) { m = max(m, textureLoad(bed, clamp(c + vec2i(x, y), vec2i(0), top), 0).x); }
    }
    let wt = vec2i(textureDimensions(water)) - 1;
    var w = -100.0;
    for (var y = -1; y < 2; y++) {
        for (var x = -1; x < 2; x++) { w = max(w, textureLoad(water, clamp(vec2i(g.xy) + vec2i(x, y), vec2i(0), wt), 0).x); }
    }
    // Schale: alles, was im Umkreis der Weite A liegt, kann hier hineinragen.
    var r = max(m, w);
    var a = 0.0;
    for (var k = 0; k < 9; k++) {
        a = max(a, textureLoad(shell, clamp(vec2i(g.xy) + 4 * (vec2i(k % 3, k / 3) - 1), vec2i(0), wt), 0).x);
    }
    if (a > 0.0) {
        let n = i32(ceil(a / W.d)) + 1;
        let o = vec2i(g.xy) * 2;
        for (var y = -n; y <= n + 1; y++) {
            for (var x = -n; x <= n + 1; x++) { r = max(r, textureLoad(bed, clamp(o + vec2i(x, y), vec2i(0), top), 0).x + a); }
        }
    }
    textureStore(out_pyr, g.xy, vec4f(m, max(m, w), r, 0.0));
}

@compute @workgroup_size(8, 8)
fn pyr_mip(@builtin(global_invocation_id) g: vec3u) {
    let c = vec2i(g.xy) * 2;
    let v = max(max(textureLoad(src, c, 0), textureLoad(src, c + vec2i(1, 0), 0)),
                max(textureLoad(src, c + vec2i(0, 1), 0), textureLoad(src, c + vec2i(1, 1), 0)));
    textureStore(out_pyr, g.xy, v);
}
