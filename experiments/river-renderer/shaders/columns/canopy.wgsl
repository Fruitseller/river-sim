// Kronenraum: Bäume aus Feldern und Hash, als Dichtevolumen durchmarschiert.
//
// Zelle c des DUALEN Gitters liegt zwischen vier Slot-Mitten; nur diese vier
// Bäume können in sie hineinragen (Versatz + halbe Krone < 1 Slot).
#import "common.wgsl"

@bind var slots: texture_2d<f32>;     // xz-Versatz+Variante+Ton gepackt, Fuß-Y, Höhe, Breite
@bind var canpyr: texture_2d<f32>;    // höchste Krone je Zelle, Max-Mips; −100 = leer
@bind var trees: texture_3d<f32>;
@bind var cangnd: texture_2d<f32>;    // Sonnendurchlass am Boden, 5760²
@bind var cansun: texture_2d<f32>;    // Sonnendurchlass in vier Höhen
@bind var cansky: texture_2d<f32>;    // Himmelsanteil in vier Höhen

const CAN_H: f32 = 0.42;              // Höhe der obersten Atlas-Ebene über dem Bett
const TREE_N: f32 = 16.0;
const TREE_SIGMA: f32 = 85.0;
const TREE_NEAR: f32 = 0.06;

struct Tree { pos: vec3f, h: f32, w: f32, kind: f32, tone: f32, alive: bool };

fn unpack_tree(s: vec4f, slot: vec2i, res: f32) -> Tree {
    var t: Tree;
    t.alive = s.z > 0.0;
    let b = bitcast<u32>(s.x);
    let o = vec2f(f32(b & 255u), f32((b >> 8u) & 255u)) / 255.0 - 0.5;
    let xz = from_uv((vec2f(slot) + 0.5 + o * 0.7) / res);
    t.pos = vec3f(xz.x, s.y, xz.y);
    t.h = s.z; t.w = s.w;
    t.kind = f32((b >> 16u) & 15u);
    t.tone = f32((b >> 20u) & 255u) / 255.0;
    return t;
}

// Ausschnitt des Strahls in der Box eines Baums.
fn tree_span(t: Tree, ro: vec3f, inv: vec3f) -> vec2f {
    let a = (t.pos - vec3f(0.5 * t.w, 0.0, 0.5 * t.w) - ro) * inv;
    let b = (t.pos + vec3f(0.5 * t.w, t.h, 0.5 * t.w) - ro) * inv;
    let n = min(a, b); let f = max(a, b);
    return vec2f(max(n.x, max(n.y, n.z)), min(f.x, min(f.y, f.z)));
}

fn tree_sample(t: Tree, p: vec3f, lod: f32) -> vec4f {
    var q = (p - t.pos) / vec3f(t.w, t.h, t.w) + vec3f(0.5, 0.0, 0.5);
    let m = 0.5 * exp2(lod) / 48.0;
    q.x = clamp(q.x, m, 1.0 - m);
    return textureSampleLevel(trees, lin, vec3f((q.x + t.kind) / TREE_N, q.y, q.z), lod);
}

fn layered(v: vec4f, h: f32) -> f32 {
    let x = clamp(h / CAN_H, 0.0, 1.0) * 3.0;
    if (x < 1.0) { return mix(v.x, v.y, x); }
    if (x < 2.0) { return mix(v.y, v.z, x - 1.0); }
    return mix(v.z, v.w, x - 2.0);
}

struct Grove { i: i32, t: array<Tree, 4>, span: array<vec2f, 4>, n: i32, lo: f32, hi: f32 };

fn grove(c: vec2i, ro: vec3f, inv: vec3f, ta: f32, tb: f32, res: f32) -> Grove {
    var g: Grove;
    g.n = 0; g.lo = 1e9; g.hi = -1e9;
    for (var k = 0; k < 4; k++) {
        let s = c + vec2i(k & 1, k >> 1);
        let t = unpack_tree(textureLoad(slots, clamp(s, vec2i(0), vec2i(i32(res) - 1)), 0), s, res);
        if (!t.alive) { continue; }
        var e = tree_span(t, ro, inv);
        e = vec2f(max(e.x, ta), min(e.y, tb));
        if (e.x >= e.y) { continue; }
        g.t[g.n] = t; g.span[g.n] = e;
        g.lo = min(g.lo, e.x); g.hi = max(g.hi, e.y);
        g.n++;
    }
    return g;
}

// Laufender Durchgang durchs duale Gitter.
struct Walk { q0: vec2f, dq: vec2f, inv: vec2f, pos: vec2<bool>, res: f32, t: f32, te: f32, lvl: u32 };

fn walk_begin(ro: vec3f, rd: vec3f, tmin: f32, tmax: f32, lvl: u32) -> Walk {
    var w: Walk;
    w.res = f32(textureDimensions(canpyr).x);
    let k = w.res / W.span;
    w.q0 = (ro.xz - W.org) * k - 0.5;
    w.dq = select(rd.xz, vec2f(1e-9), abs(rd.xz) < vec2f(1e-9)) * k;
    w.inv = 1.0 / w.dq;
    w.pos = w.dq > vec2f(0.0);
    let a = -w.q0 * w.inv;
    let b = (vec2f(w.res) - w.q0) * w.inv;
    let n = min(a, b); let f = max(a, b);
    w.t = max(tmin, max(n.x, n.y));
    w.te = min(tmax, min(f.x, f.y));
    let top = W.top + 0.5;
    if (rd.y < 0.0) { w.t = max(w.t, (top - ro.y) / rd.y); } else if (rd.y > 0.0) { w.te = min(w.te, (top - ro.y) / rd.y); }
    w.lvl = lvl;
    return w;
}

struct Cell { ta: f32, tb: f32, c: vec2i, full: bool };

// Nächste belegte Zelle; `full = false` heißt Ende.
fn walk_next(w: ptr<function, Walk>, ro: vec3f, rd: vec3f, budget: ptr<function, i32>) -> Cell {
    let nudge = select(vec2f(-1e-3), vec2f(1e-3), (*w).pos);
    let ahead = select(vec2i(0), vec2i(1), (*w).pos);
    while (*budget > 0 && (*w).t < (*w).te) {
        *budget -= 1;
        let t = (*w).t; let lvl = (*w).lvl;
        let c = clamp(vec2i(floor((*w).q0 + (*w).dq * t + nudge)), vec2i(0), vec2i(i32((*w).res) - 1)) >> vec2u(lvl);
        let e = (vec2f((c + ahead) << vec2u(lvl)) - (*w).q0) * (*w).inv;
        let t1 = max(min(e.x, e.y), t + 1e-5);
        let top = textureLoad(canpyr, c, i32(lvl)).x;
        if (ro.y + min(rd.y * t, rd.y * t1) <= top) {
            if (lvl > 0u) { (*w).lvl = lvl - 1u; continue; }
            (*w).t = t1;
            return Cell(t, min(t1, (*w).te), c, true);
        }
        let ax = e.x <= e.y;
        if (((select(c.y, c.x, ax) & 1) == 1) == select((*w).pos.y, (*w).pos.x, ax) && lvl < 9u) { (*w).lvl = lvl + 1u; }
        (*w).t = t1;
    }
    return Cell(0.0, 0.0, vec2i(0), false);
}

fn safe_inv(d: vec3f) -> vec3f { return 1.0 / select(d, vec3f(1e-9), abs(d) < vec3f(1e-9)); }

// Nur Durchlass: Schatten und Himmelsanteil.
fn canopy_transmit(ro: vec3f, rd: vec3f, tmin: f32, tmax: f32, ds: f32, lod: f32) -> f32 {
    var w = walk_begin(ro, rd, tmin, tmax, 1u);
    let inv = safe_inv(rd);
    var budget = 96;
    var tau = 0.0;
    for (var it = 0; it < 48; it++) {
        let c = walk_next(&w, ro, rd, &budget);
        if (!c.full || tau > 5.0) { break; }
        var g = grove(c.c, ro, inv, c.ta, c.tb, w.res);
        for (var k = 0; k < g.n; k++) {
            let e = g.span[k];
            let n = clamp(i32(ceil((e.y - e.x) / ds)), 1, 16);
            let h = (e.y - e.x) / f32(n);
            for (var s = 0; s < n; s++) { tau += tree_sample(g.t[k], ro + rd * (e.x + (f32(s) + 0.5) * h), lod).x * h * TREE_SIGMA; }
        }
    }
    return exp(-tau);
}
