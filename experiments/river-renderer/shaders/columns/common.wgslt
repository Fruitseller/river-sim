// Gemeinsam: Uniforms, Sampler, Koordinaten, Zufall, Rauschen.
//
// Alle Weltkarten (720² bis 5760²) teilen EINE uv: uv = (xz − org) / span.
// Ein Texel liegt immer in der Mitte seiner Kachel, deshalb passen die
// Auflösungen ohne Versatz aufeinander.

struct WorldU {
    org: vec2f,      // Welt-xz der uv 0
    span: f32,       // Kantenlänge der uv 0…1 (Welt)
    d: f32,          // Feingitter-Abstand (Welt)
    fine: f32,       // Stützstellen je Achse
    sea: f32,
    top: f32,        // höchster Punkt aller Schichten
    hscale: f32,
    sun: vec3f,      // zur Sonne
    sun_w: f32,      // Winkelradius
    sun_rgb: vec3f,
    seed: f32,
};
struct FrameU {
    cam: mat4x4f,       // Kamera → Welt
    view_proj: mat4x4f,
    prev_view_proj: mat4x4f,
    pos: vec3f,
    time: f32,
    tan_half: vec2f,    // tan(fov/2) je Achse
    size: vec2f,
    jitter: vec2f,      // Pixel, −0.5…0.5
    pixel: f32,         // Pixelbreite je Weltabstand
    index: u32,
    prev_pos: vec3f,
    history: f32,       // 0 = keine Vorgeschichte
};

@bind var<uniform> PAR: array<vec4f, 32>;
@bind var<uniform> W: WorldU;
@bind var<uniform> F: FrameU;
@bind var lin: sampler;       // bilinear/trilinear, geklemmt
@bind var rep: sampler;       // trilinear, gekachelt

const PI: f32 = 3.14159265;

fn to_uv(xz: vec2f) -> vec2f { return (xz - W.org) / W.span; }
fn from_uv(uv: vec2f) -> vec2f { return W.org + uv * W.span; }
fn sat(x: f32) -> f32 { return clamp(x, 0.0, 1.0); }
fn sat3(x: vec3f) -> vec3f { return clamp(x, vec3f(0.0), vec3f(1.0)); }
fn sq(x: f32) -> f32 { return x * x; }
fn lum(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }

// ── Zufall ──────────────────────────────────────────────────────────────────
fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}
fn pcg3(p: vec3u) -> vec3u {
    var v = p * 1664525u + 1013904223u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    v ^= v >> vec3u(16u);
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    return v;
}
fn hash22(c: vec2i, s: u32) -> vec2f {
    let h = pcg3(vec3u(bitcast<vec2u>(c), s));
    return vec2f(h.xy) * (1.0 / 4294967296.0);
}
fn hash32(c: vec2i, s: u32) -> vec3f {
    return vec3f(pcg3(vec3u(bitcast<vec2u>(c), s))) * (1.0 / 4294967296.0);
}
var<private> rng: u32;
fn seed_rng(p: vec2u, s: u32) { rng = pcg(p.x + pcg(p.y + pcg(s))); }
fn rnd() -> f32 {
    rng = pcg(rng);
    return f32(rng >> 8u) * (1.0 / 16777216.0);
}
fn rnd2() -> vec2f { return vec2f(rnd(), rnd()); }

// Interleaved Gradient Noise (Jimenez 2014), zeitlich mit dem Goldenen Schnitt.
fn ign(p: vec2f, k: u32) -> f32 {
    let q = p + 5.588238 * f32(k % 64u);
    return fract(52.9829189 * fract(dot(q, vec2f(0.06711056, 0.00583715))));
}

// ── Rauschen (analytisch, für Bakes) ────────────────────────────────────────
fn vnoise(p: vec2f, s: u32) -> f32 {
    let i = vec2i(floor(p));
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = hash22(i, s).x;
    let b = hash22(i + vec2i(1, 0), s).x;
    let c = hash22(i + vec2i(0, 1), s).x;
    let d = hash22(i + vec2i(1, 1), s).x;
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y) * 2.0 - 1.0;
}
fn gnoise(p: vec2f, s: u32) -> f32 {
    let i = vec2i(floor(p));
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let g00 = hash22(i, s) * 2.0 - 1.0;
    let g10 = hash22(i + vec2i(1, 0), s) * 2.0 - 1.0;
    let g01 = hash22(i + vec2i(0, 1), s) * 2.0 - 1.0;
    let g11 = hash22(i + vec2i(1, 1), s) * 2.0 - 1.0;
    let a = dot(g00, f);
    let b = dot(g10, f - vec2f(1.0, 0.0));
    let c = dot(g01, f - vec2f(0.0, 1.0));
    let d = dot(g11, f - vec2f(1.0, 1.0));
    return 1.4 * mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}
fn fbm2(p: vec2f, oct: u32, s: u32) -> f32 {
    var a = 0.5;
    var q = p;
    var r = 0.0;
    for (var i = 0u; i < oct; i++) {
        r += a * gnoise(q, s + i);
        q = vec2f(0.8 * q.x - 0.6 * q.y, 0.6 * q.x + 0.8 * q.y) * 2.03;
        a *= 0.5;
    }
    return r;
}

fn onb(n: vec3f) -> mat3x3f {
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    return mat3x3f(vec3f(1.0 + s * n.x * n.x * a, s * b, -s * n.x), vec3f(b, s + n.y * n.y * a, -n.y), n);
}
