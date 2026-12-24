// Eine Kachel Wolkentürme (Cumulus congestus) als Abstandsfeld, einmal gerechnet: auf breiter,
// flacher Basis stehen je Wolke mehrere Säulen aus gestapelten Kugeln, die sich nach oben
// verjüngen und im Wind neigen, dazwischen kleinere Schultern. Zwei Größenklassen: Türme und
// Haufen. Maße: TOWER_TILE, TOWER_THICK in common/clouds.wgsl.
#import "common/frame.wgsl"

@group(3) @binding(0) var shape_out: texture_storage_3d<r32float, write>;

const TILE: f32 = 1152.0;
const THICK: f32 = 72.0;

fn rnd(p: vec3<i32>) -> vec3<f32> {
    var v = vec3<u32>(p + 65536) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3<u32>(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3<f32>(v >> vec3<u32>(8u)) / 16777215.0;
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * k * 0.25;
}

fn wrap(i: vec2<i32>, n: i32) -> vec2<i32> {
    return ((i % n) + n) % n;
}

// Wolken einer Klasse: `cells`² Zellen je Kachel, Radius r0…r1 der Basis, Höhe h0…h1.
fn clouds(p: vec3<f32>, cells: i32, chance: f32, r0: f32, r1: f32, h0: f32, h1: f32, columns: i32, salt: i32) -> f32 {
    let size = TILE / f32(cells);
    let base = vec2<i32>(floor(p.xz / size));
    var best = 60.0;
    for (var k = 0; k < 9; k++) {
        let c = base + vec2<i32>(k % 3, k / 3) - 1;
        let id = vec3<i32>(wrap(c, cells), salt);
        let a = rnd(id);
        if (a.x > chance) {
            continue;
        }
        let b = rnd(id + vec3<i32>(0, 0, 100));
        let e = rnd(id + vec3<i32>(0, 0, 150));
        let radius = mix(r0, r1, b.x);
        let height = mix(h0, h1, e.x * e.x) * mix(0.75, 1.0, b.x);
        let center = (vec2<f32>(c) + 0.5 + 0.6 * (a.yz - 0.5)) * size;
        let rel = p.xz - center;
        let angle = 3.1415927 * b.y;
        let axis = vec2<f32>(cos(angle), sin(angle));
        let stretch = 1.1 + 0.9 * b.z;
        let q = vec3<f32>(dot(rel, axis) / stretch, p.y, dot(rel, vec2<f32>(-axis.y, axis.x)));
        let far = length(q.xz) - radius * 1.5;
        if (far > 40.0) {
            best = min(best, far);
            continue;
        }
        // Sockel: breit, niedrig, hält die Säulen zusammen.
        let foot = vec3<f32>(0.85 * radius, 0.16 * height + 2.0, 0.75 * radius);
        var d = (length((q - vec3<f32>(0.0, 0.10 * height, 0.0)) / foot) - 1.0) * foot.y;
        for (var i = 0; i < columns; i++) {
            let u = rnd(id + vec3<i32>(17 * i + 7, 31 * i, 200 + i));
            let v = rnd(id + vec3<i32>(13 * i, 5 * i + 3, 400 + i));
            // Die erste Säule trägt den höchsten Turm, die übrigen bleiben als Schultern zurück.
            let main_ = i == 0;
            let r = select(radius * (0.25 + 0.6 * sqrt(u.x)), radius * 0.25 * u.x, main_);
            let phi = 6.2831853 * u.y;
            let top = height * select(mix(0.22, 0.80, u.z * u.z) * (1.0 - 0.35 * r / radius), 1.0, main_);
            let wide = select(mix(0.20, 0.34, v.x), 0.42, main_) * radius;
            var at = vec2<f32>(r * cos(phi), r * sin(phi));
            // Kugelstapel: jede Blase sitzt etwas versetzt auf der vorigen, oben kleiner.
            for (var j = 0; j < 5; j++) {
                let f = (f32(j) + 0.5) / 5.0;
                let w = rnd(id + vec3<i32>(41 * i + 3 * j, 7 * j + 11, 600 + i));
                let s = min(wide * mix(1.0, 0.62, f) * mix(0.75, 1.15, w.z), 0.42 * top + 1.0);
                at += (w.xy - 0.5) * 0.75 * s;
                let y = max(top * f, 0.45 * s);
                let ball = distance(q, vec3<f32>(at.x + 0.10 * y, min(y, top - 0.8 * s), at.y)) - s;
                d = smin(d, ball, 0.30 * s);
            }
        }
        best = smin(best, d, 3.0);
    }
    return best;
}

fn worley(x: vec3<f32>, period: vec3<i32>) -> f32 {
    let i = vec3<i32>(floor(x));
    var best = 1.0;
    for (var k = 0; k < 27; k++) {
        let c = i + vec3<i32>(k % 3, (k / 3) % 3, k / 9) - 1;
        let w = ((c % period) + period) % period;
        best = min(best, distance(vec3<f32>(c) + rnd(w + vec3<i32>(0, 0, 900)), x));
    }
    return 1.0 - best;
}

@compute @workgroup_size(4, 4, 4)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec3<f32>(textureDimensions(shape_out));
    let p = vec3<f32>((f32(id.x) + 0.5) / size.x * TILE, f32(id.z) / (size.z - 1.0) * THICK, (f32(id.y) + 0.5) / size.y * TILE);
    var d = clouds(p, 6, 0.80, 26.0, 54.0, 28.0, 70.0, 8, 1);
    d = smin(d, clouds(p, 13, 0.50, 9.0, 20.0, 7.0, 18.0, 5, 2), 3.0);
    if (d < 20.0) {
        // Quellkuppen von 18 und 9 Einheiten: oben kräftig, an der Basis kaum.
        let up = smoothstep(0.0, 9.0, p.y);
        let n0 = worley(p / 18.0, vec3<i32>(64, 1000, 64));
        let n1 = worley(p / 9.0, vec3<i32>(128, 1000, 128));
        d -= ((n0 - 0.45) * 5.5 + (n1 - 0.45) * 2.6) * mix(0.15, 1.0, up) * (1.0 - smoothstep(8.0, 20.0, d));
    }
    d = max(d, 0.6 - p.y);
    textureStore(shape_out, id, vec4<f32>(clamp(d, -20.0, 40.0), 0.0, 0.0, 0.0));
}
