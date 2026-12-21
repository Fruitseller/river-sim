// Dunst mit Schatten: jeder Schritt liest die Lichtsäule, Lichtschächte
// entstehen ohne eigenes Verfahren.
#import "light.wgsl"
#import "sky.wgsl"

const AIR_STEPS: i32 = 14;

fn air_density(y: f32) -> f32 { return exp(-max(y - W.sea, 0.0) / 9.0); }

fn through_air(c: vec3f, ro: vec3f, rd: vec3f, t: f32, jit: f32) -> vec3f {
    let br = vec3f(0.00058, 0.00135, 0.0033) * $air;
    let bm = vec3f(0.0011) * $air;
    let cs = dot(rd, W.sun);
    let pr = 3.0 / (16.0 * PI) * (1.0 + cs * cs);
    let g = 0.72;
    let pm = (1.0 - g * g) / (4.0 * PI * pow(1.0 + g * g - 2.0 * g * cs, 1.5));
    let tmax = min(t, 110.0);
    var tr = vec3f(1.0);
    var s = vec3f(0.0);
    let dt = tmax / f32(AIR_STEPS);
    let amb = sky(vec3f(0.0, 1.0, 0.0), 6.0) * 0.6 + sky(normalize(vec3f(rd.x, 0.12, rd.z)), 5.0) * 0.4;
    for (var i = 0; i < AIR_STEPS; i++) {
        let p = ro + rd * (f32(i) + jit) * dt;
        let q = air_density(p.y);
        let ex = (br + bm * 1.1) * q;
        let step = exp(-ex * dt);
        var vis = 1.0;
        let uv = to_uv(p.xz);
        if (all(abs(uv - 0.5) < vec2f(0.499))) { vis = smoothstep(-0.2, 0.2, p.y - textureSampleLevel(sunmap, lin, uv, 0.0).x); }
        vis *= cloud_shadow(p);
        let src = (br * pr + bm * pm) * q * sun_e() * vis + (br + bm) * q * amb;
        s += tr * src * (1.0 - step) / max(ex, vec3f(1e-6));
        tr *= step;
    }
    // Dahinter liegt nur noch Meer und Himmel: homogen bis zum Treffer.
    if (t > tmax && t < 9.9e5) {
        let q = air_density(max(ro.y + rd.y * (tmax + t) * 0.5, W.sea));
        let far = exp(-(br + bm * 1.1) * q * (t - tmax));
        s += tr * (1.0 - far) * sky(normalize(vec3f(rd.x, 0.004, rd.z)), 1.0);
        tr *= far;
    }
    return c * tr + s;
}
