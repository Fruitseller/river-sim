// Wolken als weiteres Intervall: Dichte und Sonnenlicht liegen als Gitter in
// der Welt, der Sehstrahl liest sie nur und raut den Rand auf.
#import "common.wgsl"
#import "noise3.wgsl"

@bind var cloudvol: texture_3d<f32>;   // r Dichte, g Sonnendurchlass, b Höhe im Turm
@bind var cloudsh: texture_2d<f32>;    // Durchlass am Boden, entlang der Sonne auf y = CL_REF

const CL_SPAN: f32 = 260.0;
const CL_Y0: f32 = 19.6;
const CL_Y1: f32 = 24.2;
const CL_REF: f32 = 5.0;
const CL_SIGMA: f32 = 5.5;

fn cloud_uvw(p: vec3f) -> vec3f { return vec3f(p.x / CL_SPAN + 0.5, (p.y - CL_Y0) / (CL_Y1 - CL_Y0), p.z / CL_SPAN + 0.5); }

fn cloud_shadow(p: vec3f) -> f32 {
    let q = p.xz - W.sun.xz * (p.y - CL_REF) / W.sun.y;
    return mix(1.0, textureSampleLevel(cloudsh, lin, q / CL_SPAN + 0.5, 0.0).x, $cloud_shadow);
}

struct Cloud { c: vec3f, tr: f32, t: f32 };

fn clouds(ro: vec3f, rd: vec3f, tmax: f32, jit: f32, top: vec3f, bottom: vec3f, sun: vec3f) -> Cloud {
    var o = Cloud(vec3f(0.0), 1.0, 0.0);
    if ($clouds <= 0.0) { return o; }
    let a = (CL_Y0 - ro.y) / rd.y; let b = (CL_Y1 - ro.y) / rd.y;
    var t0 = max(min(a, b), 0.0); var t1 = min(max(a, b), tmax);
    let inv = 1.0 / select(rd.xz, vec2f(1e-6), abs(rd.xz) < vec2f(1e-6));
    let e0 = (-0.5 * CL_SPAN - ro.xz) * inv; let e1 = (0.5 * CL_SPAN - ro.xz) * inv;
    t0 = max(t0, max(min(e0.x, e1.x), min(e0.y, e1.y)));
    t1 = min(t1, min(max(e0.x, e1.x), max(e0.y, e1.y)));
    if (t1 <= t0) { return o; }
    let cs = dot(rd, W.sun);
    let hg = 0.65 * 0.0796 * (1.0 - 0.49) / pow(1.49 - 1.4 * cs, 1.5) + 0.35 * 0.0796 * (1.0 - 0.06) / pow(1.06 + 0.5 * cs, 1.5);
    // Grobe Schritte durch leere Luft, feine in der Wolke.
    let coarse = clamp((t1 - t0) / 48.0, 0.45, 2.2);
    var t = t0 + jit * coarse;
    var ws = 0.0; var wt = 0.0;
    for (var i = 0; i < 110 && t < t1; i++) {
        let p = ro + rd * t;
        let v = textureSampleLevel(cloudvol, lin, cloud_uvw(p), 0.0);
        if (v.x < 0.02) { t += coarse; continue; }
        let step = coarse * 0.28;
        let fw = max(F.pixel * t, 0.02);
        let n = textureSampleLevel(noise3, rep, p * 0.31, log2(max(fw * 0.31 * 128.0, 1.0)));
        let m = textureSampleLevel(noise3, rep, p * 0.93, log2(max(fw * 0.93 * 128.0, 1.0)));
        let wear = 0.62 * n.y + 0.30 * m.y;
        let d = sat((v.x - wear * (0.62 - 0.25 * v.z) * (1.0 - 0.4 * v.x)) * 3.2) * smoothstep(1.0, 7.0, t);
        if (d > 0.0) {
            let tau = d * CL_SIGMA * step;
            let op = 1.0 - exp(-tau);
            // Mehrfachstreuung: gedämpfte Oktaven, dazu Himmel oben und Meer unten.
            let s = max(v.y, 1e-4);
            let lit = sun * (hg * s + 0.0796 * (0.55 * pow(s, 0.45) + 0.35 * pow(s, 0.18)));
            let amb = mix(bottom, top, 0.35 + 0.65 * v.z) * (0.55 + 0.45 * v.z);
            let l = (lit * 1.0 + amb * 0.75) * mix(0.75, 1.0, sat(1.0 - d * 0.4));
            o.c += o.tr * op * l;
            ws += o.tr * op; wt += o.tr * op * t;
            o.tr *= 1.0 - op;
            if (o.tr < 0.02) { o.tr = 0.0; break; }
        }
        t += step;
    }
    if (ws > 0.0) { o.t = wt / ws; }
    return o;
}
