// Wasser als Intervall: Fresnel, verfolgte Spiegelung, verfolgte Brechung,
// Auslöschung entlang des Wegs.
#import "surface_light.wgsl"
#import "canopy_shade.wgsl"

@bind var wave0: texture_2d<f32>;
@bind var wave1: texture_2d<f32>;
@bind var wave2: texture_2d<f32>;
@bind var river_b: texture_2d<f32>;   // Riffel, Weißwasser, Gefälle, Breite

struct Waves { slope: vec2f, var_: f32, h: f32 };

fn wave_tile(t: texture_2d<f32>, xz: vec2f, size: f32, fw: f32) -> vec4f {
    return textureSampleLevel(t, rep, xz / size, log2(max(fw / size * 256.0, 1e-3)));
}
fn sea_waves(xz: vec2f, fw: f32) -> Waves {
    let a = wave_tile(wave0, xz, 13.7, fw);
    let b = wave_tile(wave1, vec2f(0.8 * xz.x - 0.6 * xz.y, 0.6 * xz.x + 0.8 * xz.y), 3.1, fw);
    let c = wave_tile(wave2, vec2f(0.96 * xz.x + 0.28 * xz.y, -0.28 * xz.x + 0.96 * xz.y), 0.71, fw);
    let sb = vec2f(0.8 * b.x + 0.6 * b.y, -0.6 * b.x + 0.8 * b.y);
    let sc = vec2f(0.96 * c.x - 0.28 * c.y, 0.28 * c.x + 0.96 * c.y);
    let v = a.z - dot(a.xy, a.xy) + b.z - dot(b.xy, b.xy) + c.z - dot(c.xy, c.xy);
    return Waves(a.xy + sb + sc, max(v, 0.0), a.w + b.w + c.w);
}

// Rieseln entlang der Strömung: zwei versetzte Phasen, überblendet.
fn river_waves(xz: vec2f, dir: vec2f, speed: f32, fw: f32) -> Waves {
    var s = vec2f(0.0); var v = 0.0;
    let along = vec2f(dot(xz, dir), dot(xz, vec2f(-dir.y, dir.x)));
    for (var k = 0; k < 2; k++) {
        let ph = fract(F.time * 0.35 + 0.5 * f32(k));
        let q = along * vec2f(0.55, 1.0) - vec2f(ph * speed * 0.2, f32(k) * 0.37);
        let w = 1.0 - abs(2.0 * ph - 1.0);
        let t = wave_tile(wave2, q, 0.36, fw);
        let g = vec2f(0.55 * t.x, t.y);
        s += w * (g.x * dir + g.y * vec2f(-dir.y, dir.x));
        v += w * (t.z - dot(t.xy, t.xy));
    }
    return Waves(s, v, 0.0);
}

struct Body { sigma: vec3f, color: vec3f, foam: f32, waves: Waves };

fn water_body(p: vec3f, uv: vec2f, fw: f32) -> Body {
    var b: Body;
    let outside = any(abs(uv - 0.5) > vec2f(0.4999));
    let ra = textureSampleLevel(river_a, lin, uv, 0.0);
    let rb = textureSampleLevel(river_b, lin, uv, 0.0);
    let hy = textureSampleLevel(hydro, lin, uv, 1.0);
    let depth = select(p.y - bed_h(uv, 1.0), 4.0, outside);
    // Meer statt Fluss: auf Meereshöhe und außerhalb eines Laufs oder schon tief.
    let sea = smoothstep(0.03, 0.0, abs(p.y - W.sea))
            * max(smoothstep(0.02, 0.15, textureSampleLevel(river_s, lin, uv, 0.0).x + 0.16), smoothstep(0.15, 0.5, depth));
    let k = select(sea, 1.0, outside);

    let sw = sea_waves(p.xz, fw);
    // Vor der Küste laufen die Wellen flacher und kürzer.
    let calm = mix(0.35, 1.0, smoothstep(0.0, 0.8, depth));
    var flow = vec2f(1.0, 0.0);
    let still = dot(ra.xy, ra.xy) < 0.05;
    if (!still) { flow = normalize(ra.xy); }
    let rough = select(0.25 + 0.55 * rb.x + 0.9 * rb.y, 0.10, still);
    let rw = river_waves(p.xz, flow, 1.0 + 2.0 * rb.z, fw);
    // Kehrwasser und Quellungen: lange, in Fließrichtung gezogene Beulen.
    let ax = vec2f(dot(p.xz, flow) * 0.45 - F.time * 0.03, dot(p.xz, vec2f(-flow.y, flow.x)));
    let be = 0.012;
    let b0 = n2(ax, 3.4, fw).x;
    let bulge = vec2f(n2(ax + vec2f(be, 0.0), 3.4, fw).x - b0, n2(ax + vec2f(0.0, be), 3.4, fw).x - b0) / be * 0.018 * (0.4 + rough);
    let bw = bulge.x * 0.45 * flow + bulge.y * vec2f(-flow.y, flow.x);
    b.waves.slope = mix(rw.slope * rough * $river_wave + bw, sw.slope * calm, k);
    b.waves.var_ = mix(rw.var_ * sq(rough * $river_wave), sw.var_ * calm * calm, k);

    let turbid = select(sat(hy.w) , 0.0, outside);
    let river_sigma = vec3f(6.5, 2.7, 2.6);
    let sea_sigma = vec3f(4.6, 0.95, 0.72);
    b.sigma = mix(river_sigma, sea_sigma, k) * $water_sigma + turbid * vec3f(4.0, 3.5, 5.5);
    b.color = mix(vec3f(0.020, 0.054, 0.056), vec3f(0.004, 0.028, 0.050), k);
    b.color = mix(b.color, vec3f(0.11, 0.15, 0.10), turbid * 0.7);

    // Schaum: Schnellen im Fluss, Brandungssaum an der Küste.
    let nz = n2(p.xz, 7.0, fw);
    let nf = n2(vec2f(dot(p.xz, flow) * 0.35 - F.time * 0.05, dot(p.xz, vec2f(-flow.y, flow.x))), 14.0, fw);
    // Gefälle des Spiegels selbst: Stufen und Fälle sind weiß.
    let we = 1.5 / 2880.0;
    let wx = vec2f(water_h(uv + vec2f(we, 0.0)), water_h(uv - vec2f(we, 0.0)));
    let wz = vec2f(water_h(uv + vec2f(0.0, we)), water_h(uv - vec2f(0.0, we)));
    var fall = 0.0;
    if (!outside && min(min(wx.x, wx.y), min(wz.x, wz.y)) > -50.0) {
        fall = smoothstep(0.05, 0.3, ra.z) * smoothstep(0.10, 0.45, length(vec2f(wx.x - wx.y, wz.x - wz.y)) / (2.0 * we * W.span));
    }
    let rapid = fall + (1.0 - fall) * select(sat(rb.y * 1.2 + rb.z * 0.5) * (1.0 - k) * smoothstep(0.05, 0.3, ra.z), 0.0, still);
    let fibre = n2(vec2f(dot(p.xz, flow) * 0.30 - F.time * 0.08, dot(p.xz, vec2f(-flow.y, flow.x))) + 0.4, 31.0, fw);
    b.foam = 0.9 * rapid * smoothstep(0.72 - 0.30 * rapid, 0.92 - 0.20 * rapid, nf.w * 0.45 + nf.x * 0.35 + fibre.x * 0.40);
    let swash = depth + 0.05 * (nz.x - 0.5);
    let line = smoothstep(0.050, 0.012, swash) * smoothstep(0.35, 0.65, nz.w + 0.25);
    let s2 = sin(depth * 42.0 - 5.0 * nz.x + F.time * 0.8);
    let breaker = smoothstep(0.86, 0.99, s2 + 0.3 * (nz.x - 0.5)) * smoothstep(0.30, 0.10, depth) * smoothstep(0.42, 0.62, nz.w);
    b.foam = max(b.foam, k * max(line * 0.85, breaker * 0.7));
    // Schaumkronen auf offener See.
    b.foam = max(b.foam, k * smoothstep(0.34, 0.46, length(sw.slope)) * smoothstep(0.55, 0.75, nz.x) * smoothstep(1.0, 2.5, depth) * 0.35);
    return b;
}

fn fresnel(c: f32) -> f32 { return 0.02 + 0.98 * pow(1.0 - c, 5.0); }

// Mittlerer Fresnel-Anteil einer rauen Fläche (Bruneton, Neyret, Holzschuch 2010).
fn fresnel_rough(c: f32, variance: f32) -> f32 {
    let s = sqrt(max(variance, 0.0));
    return 0.02 + 0.98 * pow(1.0 - c, 5.0 * exp(-2.69 * s)) / (1.0 + 22.7 * pow(s, 1.5));
}

// Kaustik nur im Flachen: weite, weiche Maschen, die mit der Tiefe zerlaufen.
fn caustic(p: vec3f, depth: f32, fw: f32) -> f32 {
    let q = p.xz + W.sun.xz * depth;
    let blur = fw + 0.10 * depth;
    let a = n2(q + F.time * 0.01, 8.0, blur).y;
    let b = n2(q * 1.31 - F.time * 0.013 + 4.7, 8.0, blur).y;
    let c = pow(sat(1.0 - 1.5 * abs(a - b)), 6.0);
    return 1.0 + $caustic * (2.6 * c - 0.75) * smoothstep(0.005, 0.04, depth) * smoothstep(0.30, 0.08, depth);
}

fn reflected(p: vec3f, r: vec3f, spread: f32) -> vec3f {
    let h = trace(p + vec3f(0.0, 0.004, 0.0), r, 0.01, 150.0, max(0.004, spread), SOLID);
    var c = vec3f(0.0);
    var far = 150.0;
    if (h.kind == MISS) { c = sky(r, log2(1.0 + spread * 500.0)); }
    else { far = h.t; c = shade_far(p + r * h.t, log2(max(h.t * max(0.004, spread) / W.d, 1.0))); }
    let l = canopy(p, r, 0.01, far, max(0.008, spread), 0.5);
    return c * l.tr + l.c;
}

fn shade_water(p: vec3f, rd: vec3f, t: f32) -> vec3f {
    let uv = to_uv(p.xz);
    let v = -rd;
    // Fußabdruck auf der Fläche, bei flachem Blick gestreckt.
    let fw = F.pixel * t / sqrt(max(v.y, 0.02));
    let b = water_body(p, uv, fw);
    let n = normalize(vec3f(-b.waves.slope.x, 1.0, -b.waves.slope.y));
    let c = max(dot(n, v), 0.03);
    let fr = fresnel_rough(c, b.waves.var_);
    let outside = any(abs(uv - 0.5) > vec2f(0.4999));
    let vis = select(sun_terrain(p) * textureSampleLevel(cangnd, lin, uv, 0.0).x, 1.0, outside);
    // Draußen gilt der Rand des Atlas weiter.
    let e_sky = irradiance(clamp(uv, vec2f(0.002), vec2f(0.998)), vec3f(0.0, 1.0, 0.0));

    // Spiegelung.
    var r = reflect(rd, n);
    r.y = max(r.y, 0.015);
    r = normalize(r);
    var col = fr * reflected(p, r, 0.6 * sqrt(b.waves.var_));
    // Sonnenglitzer: Beckmann mit der Steigungsvarianz unterhalb des Pixels.
    let hv = normalize(v + W.sun);
    // Untergrenze: Kapillarwellen, die kein Feld trägt; sie halten den Glanz breit.
    let s2 = b.waves.var_ + mix(0.004, 0.012, smoothstep(0.01, 0.1, fw));
    let hs = -hv.xz / max(hv.y, 0.05) - b.waves.slope;
    let d = exp(-dot(hs, hs) / s2) / (PI * s2 * pow(max(hv.y, 0.05), 4.0));
    col += sun_e() * vis * fresnel(sat(dot(hv, v))) * min(d, 400.0) / (4.0 * max(c, 0.12));

    // Brechung.
    let rf = refract(rd, n, 0.75);
    var len = 12.0;
    var under = vec3f(0.0);
    if (!outside) {
        let h = trace(p - vec3f(0.0, 0.001, 0.0), rf, 0.0, 6.0, F.pixel * 2.0, SOLID);
        if (h.kind != MISS) {
            let q = p + rf * h.t;
            len = h.t;
            let depth = max(p.y - q.y, 1e-3);
            under = shade_bed(q, rf, fw + F.pixel * len, depth, b.sigma, false) * caustic(q, depth, fw);
        }
    }
    // Am Rand des Inselquadrats läuft das Bett aus: kein sichtbares Ende der Welt.
    let rim = smoothstep(0.0, 0.07, 0.5 - max(abs(uv.x - 0.5), abs(uv.y - 0.5)));
    let tr = exp(-b.sigma * len) * rim;
    let body = b.color / PI * (sun_e() * W.sun.y * vis + e_sky);
    col += (1.0 - fr) * (under * tr + body * (1.0 - tr));

    let foam = vec3f(0.80, 0.84, 0.86) / PI * (sun_e() * max(dot(n, W.sun), 0.0) * vis + e_sky);
    return mix(col, foam, b.foam);
}
