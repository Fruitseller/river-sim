// Eine Kachel Kumuli als Abstandsfeld, einmal gerechnet: jede Wolke ist ein Haufen
// verschmolzener Kugeln (große im Kern, kleine am Rand, nach oben gestaffelt)
// auf flacher Basis, darüber zwei Oktaven Quellkuppen. Drei Größenklassen:
// Bänke, Haufen, Fetzen.
#import "common/frame.wgsl"

@group(3) @binding(0) var shape_out: texture_storage_3d<r32float, write>;

const TILE: f32 = 384.0;
const THICK: f32 = 7.0;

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

// Wolken einer Größenklasse: Raster aus `cells`² Zellen je Kachel, `chance` je
// Zelle, Radius r0…r1, `puffs` Kugeln.
fn clouds(p: vec3<f32>, cells: i32, chance: f32, r0: f32, r1: f32, puffs: i32, salt: i32) -> f32 {
    let size = TILE / f32(cells);
    let base = vec2<i32>(floor(p.xz / size));
    var best = 8.0;
    for (var k = 0; k < 9; k++) {
        let c = base + vec2<i32>(k % 3, k / 3) - 1;
        let id = vec3<i32>(wrap(c, cells), salt);
        let a = rnd(id);
        // Felder statt gleichmäßiger Streuung: die Chance folgt einer groben Welle.
        let wave = 0.5 + 0.5 * sin(6.2831853 * (f32(id.x) * 2.0 / f32(cells) + 0.7 * sin(6.2831853 * f32(id.y) / f32(cells)) + f32(salt) * 0.13));
        if (a.x > chance * (0.35 + 1.3 * wave)) {
            continue;
        }
        let b = rnd(id + vec3<i32>(0, 0, 100));
        let radius = mix(r0, r1, b.x * b.x);
        let center = (vec2<f32>(c) + 0.5 + 0.55 * (a.yz - 0.5)) * size;
        let e = rnd(id + vec3<i32>(0, 0, 150));
        // Längs des Westwinds gezogen, um höchstens 25° gedreht.
        let angle = 0.2 + 0.85 * (b.y - 0.5);
        let axis = vec2<f32>(cos(angle), sin(angle));
        let stretch = 1.3 + 1.3 * b.z;
        let rel = p.xz - center;
        // In die lange Achse der Wolke gedreht und gestaucht.
        let q = vec3<f32>(dot(rel, axis) / stretch, p.y, dot(rel, vec2<f32>(-axis.y, axis.x)));
        let far = length(q.xz) - radius * 1.35;
        if (far > 6.0) {
            best = min(best, far);
            continue;
        }
        // Schönwetterwolken sind flach: ein Viertel bis halb so hoch wie breit.
        let height = min(radius * mix(0.28, 0.55, e.x * e.x), THICK - 1.6);
        // Kern: hält die Wolke zusammen, auch wenn sie über der Insel schrumpft.
        let core = vec3<f32>(0.62 * radius, 0.5 * height, 0.62 * radius);
        let k0 = length((q - vec3<f32>(0.0, 0.3 * height, 0.0)) / core);
        var d = (k0 - 1.0) * min(core.x, core.y);
        for (var i = 0; i < puffs; i++) {
            let u = rnd(id + vec3<i32>(17 * i + 7, 31 * i, 200 + i));
            let v = rnd(id + vec3<i32>(13 * i, 5 * i + 3, 400 + i));
            let r = sqrt(u.x) * radius * 0.9;
            let phi = 6.2831853 * u.y;
            let f = r / radius;
            // Türme stehen nicht in der Mitte: eine zweite Welle über dem Grundriss.
            let tower = 0.55 + 0.45 * sin(phi * 2.0 + b.x * 20.0 + f * 5.0);
            let top = height * (1.0 - pow(f, 2.2)) * mix(0.5, 1.0, tower);
            // Nach der Höhe bemessen: am Rand zerfällt die Wolke in einzelne Fetzen.
            let size_i = height * mix(0.28, 0.62, v.x) * (1.0 - 0.45 * f);
            let y = max(top - size_i, 0.12 * size_i) * mix(0.35, 1.0, sqrt(v.y));
            let at = vec3<f32>(r * cos(phi), y, r * sin(phi));
            d = smin(d, distance(q, at) - size_i, 0.45 * size_i);
        }
        best = smin(best, d, 0.8);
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
    // Bänke von 1 bis 4 km Länge, dazu Fetzen.
    var d = clouds(p, 9, 0.36, 5.0, 10.0, 48, 1);
    d = smin(d, clouds(p, 17, 0.36, 2.4, 5.0, 26, 2), 0.6);
    d = min(d, clouds(p, 37, 0.24, 0.9, 2.0, 9, 3));
    if (d < 6.0) {
        // Quellkuppen: 5,3 und 2,7 Einheiten, an der Basis schwächer.
        let up = smoothstep(0.0, 2.5, p.y);
        let n0 = worley(p / 5.3333, vec3<i32>(72, 1000, 72));
        let n1 = worley(p / 2.6667, vec3<i32>(144, 1000, 144));
        // Nach außen stetig ausgeblendet: Thermik verschiebt die Oberfläche
        // um bis zu zwei Einheiten, ein Sprung im Feld stünde dort als Riss.
        d -= ((n0 - 0.5) * 0.9 + (n1 - 0.5) * 0.6) * mix(0.25, 1.0, up) * (1.0 - smoothstep(2.5, 6.0, d));
    }
    // Flache Basis, leicht gewellt.
    d = max(d, 0.35 - p.y);
    textureStore(shape_out, id, vec4<f32>(clamp(d, -4.0, 8.0), 0.0, 0.0, 0.0));
}
