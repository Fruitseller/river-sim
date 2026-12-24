// Rauschen nur aus der Position (Ganzzahl-Hash, keine Zeit, kein Bild):
// gleicher Ort, gleicher Wert, in Compute, Vertex und Fragment.

fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

// Jarzynski & Olano 2020, pcg3d.
fn pcg3(p: vec3<i32>) -> vec3<u32> {
    var v = bitcast<vec3<u32>>(p) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3<u32>(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v;
}

fn hash33(p: vec3<i32>) -> vec3<f32> {
    return vec3<f32>(pcg3(p) >> vec3<u32>(8u)) * (1.0 / 16777216.0);
}

fn hash23(p: vec2<i32>, seed: i32) -> vec3<f32> {
    return hash33(vec3<i32>(p, seed));
}

fn hash11(k: i32, seed: i32) -> f32 {
    return f32(pcg(bitcast<u32>(k) + pcg(bitcast<u32>(seed))) >> 8u) * (1.0 / 16777216.0);
}

fn hash21(p: vec2<i32>) -> f32 {
    return f32(pcg(bitcast<u32>(p.x) + pcg(bitcast<u32>(p.y))) >> 8u) * (1.0 / 16777216.0);
}

// Wertrauschen 0…1 mit Ableitung: x Wert, yz d/dp (quintisch, C2).
fn vnoise_d(p: vec2<f32>) -> vec3<f32> {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let a = hash21(i);
    let b = hash21(i + vec2<i32>(1, 0));
    let c = hash21(i + vec2<i32>(0, 1));
    let d = hash21(i + vec2<i32>(1, 1));
    let k = a - b - c + d;
    return vec3<f32>(a + (b - a) * u.x + (c - a) * u.y + k * u.x * u.y,
                     du.x * (b - a + k * u.y), du.y * (c - a + k * u.x));
}

fn vnoise(p: vec2<f32>) -> f32 {
    return vnoise_d(p).x;
}

const ROT2: mat2x2<f32> = mat2x2<f32>(0.8, 0.6, -0.6, 0.8);

// Fraktales Wertrauschen, Mittel ≈ 0,5.
fn fbm(p0: vec2<f32>, octaves: i32) -> f32 {
    var p = p0;
    var a = 0.5;
    var s = 0.0;
    var n = 0.0;
    for (var k = 0; k < octaves; k++) {
        s += a * vnoise(p);
        n += a;
        a *= 0.5;
        p = ROT2 * p * 2.03 + vec2<f32>(17.1, 9.2);
    }
    return s / n;
}

// Büschel: runde Zellen. xy Ableitung, z Wölbung 0…1, w Zufall je Büschel.
fn tussocks(p: vec2<f32>, seed: i32) -> vec4<f32> {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    var best = vec4<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let h = hash23(i + vec2<i32>(x, y), seed);
            let c = f - vec2<f32>(f32(x), f32(y)) - h.xy;
            let r = mix(0.45, 0.95, h.z);
            let v = 1.0 - dot(c, c) / (r * r);
            if (v > best.z) {
                best = vec4<f32>(-2.0 * c / (r * r), v, fract(h.z * 7.13 + h.x));
            }
        }
    }
    return best;
}
