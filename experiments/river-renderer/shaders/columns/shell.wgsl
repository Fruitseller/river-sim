// Felsschale: ein dünner Bereich um steilen Fels, in dem die Oberfläche keine
// Höhe mehr ist, sondern die Nullstelle eines Felds f(x, y, z).
//
// Harte Lagen springen vor, weiche treten zurück. Weil die Verschiebung von
// der HÖHE abhängt, entstehen echte Überhänge: eine Säule trifft den Fels
// mehrfach. Das kann keine Höhenkarte und kein verschobenes Netz.
#import "common.wgsl"
#import "noise3.wgsl"

@bind var bed: texture_2d<f32>;      // 5760², Mittelwert-Mips
@bind var shell: texture_2d<f32>;    // half²: Verschiebungsweite A (Welt, 0 = kein Fels), Hang dh/dx, dh/dz, Schichtebene
@bind var geo: texture_2d<f32>;      // Schichtebene, Provinz, Sediment, Temperatur
@bind var joints: texture_2d<f32>;   // Kluftnetz im Grundriss

fn bed_h(uv: vec2f, lod: f32) -> f32 { return textureSampleLevel(bed, lin, uv, lod).x; }
fn shell_a(uv: vec2f) -> f32 { return textureSampleLevel(shell, lin, uv, 0.0).x; }

fn n3(p: vec3f, freq: f32, fw: f32) -> vec4f {
    let k = freq / 4.0;
    return textureSampleLevel(noise3, rep, p * k, log2(max(fw * k * 128.0, 1e-3)));
}
// Koordinate senkrecht zur Schichtung, 1 = eine Schichtmächtigkeit der Sim.
fn strata_coord(p: vec3f, bed0: f32) -> f32 { return (p.y - bed0) / (0.06 * W.hscale); }

fn hash1(i: i32, s: u32) -> f32 { return f32(pcg(bitcast<u32>(i) * 2u + s * 7919u + 1u) >> 8u) / 16777216.0; }

// Eine Lagenfolge: jede Lage hat ihren Vorsprung und ihr EIGENES Kluftnetz,
// deshalb stehen die Blöcke versetzt wie Mauerwerk. Unterkante scharf
// unterschnitten, Oberkante abgeschrägt.
fn course(u: f32, xz: vec2f, s: u32, freq: f32, fw: f32, fine: bool) -> f32 {
    let i = i32(floor(u));
    let f = u - floor(u);
    let hard = hash1(i, s);
    let o = vec2f(hash1(i, s + 20u), hash1(i, s + 40u));
    let k = freq / 16.0;
    let j4 = textureSampleLevel(joints, rep, xz * k + o, log2(max(fw * k * 1024.0, 1e-3)));
    let j = select(j4.xy, j4.zw, fine);
    let crack = 1.0 - smoothstep(0.0, 0.14, j.x);
    let own = 1.5 * (hard - 0.5) + 0.75 * (j.y - 0.5) - 0.55 * crack - 0.35 * sq(f);
    // Bankfuge: zurückgewitterte Naht zur nächsten Lage.
    let seam = smoothstep(0.0, 0.06, f) * smoothstep(1.0, 0.93, f);
    return own - 0.5 * (1.0 - seam);
}

// Verschiebung in −1…1.
fn rock_disp(p: vec3f, bed0: f32, fw: f32, wall: f32) -> f32 {
    let w = n3(p, 0.62, fw);
    var q = strata_coord(p, bed0) + 0.30 * (w.x - 0.5);
    // Ungleiche Mächtigkeit: die Koordinate selbst wird gestaucht und gedehnt.
    q += 0.17 * sin(q * 5.1 + 1.3) + 0.06 * sin(q * 13.7);
    let k1 = 1.0 - smoothstep(0.12, 0.35, fw);
    let k2 = 1.0 - smoothstep(0.03, 0.10, fw);
    let j = n3(p, 3.7, fw);
    // Massige Partien neben gebankten.
    let massive = max(smoothstep(0.45, 0.62, w.w), 1.0 - wall);
    var d = mix(0.62, 0.22, massive) * k1 * course(q * 2.6, p.xz + 0.10 * (w.xw - 0.5), 3u, 2.6, fw, false);
    if (k2 > 0.0) { d += mix(0.26, 0.10, massive) * k2 * course(q * 9.7, p.xz, 5u, 2.9, fw, true); }
    d += 1.9 * (w.x - 0.5) - 0.7 * (w.y - 0.5) + 0.34 * (j.x - 0.5) * k1 + 0.20 * (j.w - 0.5) * k2;
    // Flacherer Fels ist kein Mauerwerk, sondern Blockwerk und Buckel.
    if (wall < 1.0 && k2 > 0.0) { d += (1.0 - wall) * k2 * (1.1 * (0.42 - n3(p, 7.0, fw).y) + 0.5 * (n3(p, 17.0, fw).x - 0.5)); }
    return clamp(d, -1.0, 1.0);
}

struct Rock { d: f32, a: f32, bed0: f32 };

// Abstand zur UNverschobenen Fläche; ein Lesezugriff liefert Weite, Hang und Schichtebene.
fn rock_base(p: vec3f) -> Rock {
    let uv = to_uv(p.xz);
    let s = textureSampleLevel(shell, lin, uv, 0.0);
    return Rock((p.y - bed_h(uv, 1.0)) / sqrt(1.0 + dot(s.yz, s.yz)), s.x, s.w);
}
// Näherung des Abstands zur verschobenen Oberfläche; < 0 = im Fels.
fn rock_sdf(p: vec3f, fw: f32) -> f32 {
    let r = rock_base(p);
    // Weiter weg als die Weite: das Lagenfeld muss niemand auswerten.
    if (r.d > r.a) { return r.d - r.a + 0.15 * r.a; }
    return r.d - r.a * rock_disp(p, r.bed0, fw, smoothstep(0.055, 0.12, r.a));
}
fn rock_normal(p: vec3f, fw: f32) -> vec3f {
    let e = max(0.7 * fw, 0.0045);
    let k = vec2f(1.0, -1.0);
    // Ohne die Abkürzung: der Gradient braucht das Feld auf beiden Seiten.
    let r = rock_base(p);
    let wall = smoothstep(0.055, 0.12, r.a);
    let a = rock_base(p + k.xyy * e).d - r.a * rock_disp(p + k.xyy * e, r.bed0, fw, wall);
    let b = rock_base(p + k.yyx * e).d - r.a * rock_disp(p + k.yyx * e, r.bed0, fw, wall);
    let c = rock_base(p + k.yxy * e).d - r.a * rock_disp(p + k.yxy * e, r.bed0, fw, wall);
    let d = rock_base(p + k.xxx * e).d - r.a * rock_disp(p + k.xxx * e, r.bed0, fw, wall);
    return normalize(k.xyy * a + k.yyx * b + k.yxy * c + k.xxx * d);
}
// Kurzer Strahl zur Sonne innerhalb der Schale: Schatten der Vorsprünge.
fn rock_sun(p: vec3f, n: vec3f, fw: f32) -> f32 {
    let o = p + n * (0.006 + 0.6 * fw);
    var vis = 1.0;
    var t = 0.012 + 0.5 * fw;
    for (var i = 0; i < 9; i++) {
        let d = rock_sdf(o + W.sun * t, fw);
        vis = min(vis, 0.5 + 9.0 * d / t);
        if (vis <= 0.0) { return 0.0; }
        if (d > 0.25) { break; }
        t = max(t * 1.42 + 0.006, t + 0.7 * d);
    }
    return smoothstep(0.0, 1.0, vis);
}
fn rock_ao(p: vec3f, n: vec3f, fw: f32) -> f32 {
    let s = 0.035 + fw; let l = 0.11 + 1.5 * fw;
    let x = sat(rock_sdf(p + n * s, fw) / s);
    let up = normalize(n + vec3f(0.0, 0.8, 0.0));
    let y = sat(rock_sdf(p + up * l, fw) / l + 0.15);
    return (0.50 + 0.50 * x) * (0.45 + 0.55 * y);
}
