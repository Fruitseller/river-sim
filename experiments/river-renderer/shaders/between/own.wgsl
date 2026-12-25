// Zwischenbild zur Phase t zwischen zwei fertigen Bildern (0 = voriges, 1 = jetziges),
// eigenes Verfahren (`renderer/src/between/own.rs`). Bekannt ist die Bewegung nur auf dem
// Raster von JETZT, als Feld mit einem Texel je 2×2 Ausgabepixel (`field.wgsl`).
//
// Je Bildpaar einmal, nach `field.wgsl`:
//   cs_splat    mit t = 0: Was von jetzt lag wo im vorigen Bild, das Vorderste gewinnt.
// Je Zwischenbild:
//   cs_splat    dasselbe zur Phase t, in Zellen von 2×2 Texeln, damit keine Risse entstehen.
//   cs_flow     Je Texel des Zwischenbilds seine Bewegung und in welchen Bildern die Fläche zu sehen ist.
//   fs_picture  Beide Bilder an die Stelle ziehen und nach t mischen. Widersprechen sie sich,
//               zählt das zeitlich nähere allein: ein Bild von etwas ist besser als zwei halbe.
#import "common/fullscreen.wgsl"

@group(3) @binding(0) var<uniform> phase: f32;
@group(3) @binding(1) var field: texture_2d<f32>;             // xy Bewegung in Texeln, z Nähe
@group(3) @binding(2) var<storage, read_write> cells_out: array<atomic<u32>>;
@group(3) @binding(3) var<storage, read> cells: array<u32>;         // zur Phase t
@group(3) @binding(4) var<storage, read> cells_before: array<u32>;  // zum vorigen Bild
@group(3) @binding(5) var flow_out: texture_storage_2d<rgba16float, write>;
@group(3) @binding(6) var flow: texture_2d<f32>;              // xy Bewegung in Texeln, z ONLY_*
@group(3) @binding(7) var before_image: texture_2d<f32>;
@group(3) @binding(8) var now_image: texture_2d<f32>;
@group(3) @binding(9) var samp: sampler;

// Weiter gestreut wird nicht (Texel je Achse): 9 Bit je Achse in der Zelle.
const REACH: i32 = 256;
// Die Nähe im Feld (log2 der Tiefe) reicht von −DEEP bis 0.
const DEEP: f32 = 24.0;
// Zwei Bewegungen unter diesem Abstand (Texel) sind dieselbe Fläche.
const SAME: f32 = 0.75;
// Erst so viel näher (log2, rund 3 %) verdeckt eine Fläche die andere.
const NEARER: f32 = 0.04;
// Farbunterschied (Wurzel der linearen Werte), ab dem beide Bilder sich zu widersprechen beginnen
// und ab dem sie es ganz tun.
const CLASH = vec2<f32>(0.04, 0.12);

const BOTH: f32 = 0.0;
const ONLY_BEFORE: f32 = -1.0;
const ONLY_NOW: f32 = 1.0;

fn grid() -> vec2<i32> {
    return vec2<i32>(textureDimensions(field));
}

fn cell_index(cell: vec2<i32>) -> i32 {
    return cell.y * ((grid().x + 1) / 2) + cell.x;
}

// Auch für NaN `false`.
fn inside(at: vec2<f32>) -> bool {
    return all(at >= vec2<f32>(0.0)) && all(at < vec2<f32>(grid()));
}

@compute @workgroup_size(8, 8)
fn cs_splat(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(vec2<i32>(id.xy) >= grid())) {
        return;
    }
    let f = textureLoad(field, id.xy, 0);
    let at = vec2<f32>(id.xy) + 0.5 - (1.0 - phase) * f.xy;
    if (!inside(at)) {
        return;
    }
    let cell = vec2<i32>(at) / 2;
    let origin = vec2<i32>(id.xy) - 2 * cell + REACH;
    if (any(origin < vec2<i32>(0)) || any(origin >= vec2<i32>(2 * REACH))) {
        return;
    }
    // Oben die Nähe (14 Bit, nie 0 = leer), darunter, woher der Texel kam.
    let rank = 1u + u32((f.z / DEEP + 1.0) * 16382.0);
    atomicMax(&cells_out[cell_index(cell)], (rank << 18u) | (u32(origin.x) << 9u) | u32(origin.y));
}

// Der Texel des Felds hinter dem Eintrag einer Zelle.
fn source(code: u32, cell: vec2<i32>) -> vec3<f32> {
    let origin = vec2<i32>(vec2<u32>(code >> 9u, code) & vec2<u32>(511u)) - REACH;
    return textureLoad(field, 2 * cell + origin, 0).xyz;
}

fn field_at(at: vec2<f32>) -> vec3<f32> {
    return textureLoad(field, clamp(vec2<i32>(floor(at)), vec2<i32>(0), grid() - 1), 0).xyz;
}

// Lag an dieser Stelle des vorigen Bilds etwas vor `f`, das sich anders bewegt?
fn hidden_before(at: vec2<f32>, f: vec3<f32>) -> bool {
    let cell = vec2<i32>(at) / 2;
    let code = cells_before[cell_index(cell)];
    if (code == 0u) {
        return false;
    }
    let other = source(code, cell);
    return other.z > f.z + NEARER && distance(other.xy, f.xy) > SAME;
}

const STEPS = array<i32, 10>(1, 2, 3, 4, 6, 9, 13, 19, 27, 38);

// Bewegung für eine Stelle, an die nichts von jetzt kam: Der Vordergrund gibt sie frei, oder sie
// liegt am Bildrand. Vom Rand der Lücke zählt der nächste Fund, der hinter dem vordersten liegt.
fn around(p: vec2<f32>) -> vec3<f32> {
    let home = vec2<i32>(p) / 2;
    let count = (grid() + 1) / 2;
    var found: array<vec4<f32>, 8>;   // w = Abstand, 0 = nichts
    var front = vec3<f32>(0.0, 0.0, -DEEP - 1.0);
    for (var k = 0; k < 8; k++) {
        let q = select(k, k + 1, k > 3);
        let along = vec2<i32>(q % 3, q / 3) - 1;
        for (var s = 0; s < 10; s++) {
            let cell = home + along * STEPS[s];
            if (any(cell < vec2<i32>(0)) || any(cell >= count)) {
                break;
            }
            let code = cells[cell_index(cell)];
            if (code != 0u) {
                found[k] = vec4<f32>(source(code, cell), f32(STEPS[s]) * length(vec2<f32>(along)));
                if (found[k].z > front.z) {
                    front = found[k].xyz;
                }
                break;
            }
        }
    }
    if (front.z < -DEEP) {
        return field_at(p);
    }
    var best = front;
    var reach = 1e9;
    for (var k = 0; k < 8; k++) {
        let f = found[k];
        if (f.w > 0.0 && f.w < reach && f.z < front.z - NEARER && distance(f.xy, front.xy) > SAME) {
            reach = f.w;
            best = f.xyz;
        }
    }
    return best;
}

@compute @workgroup_size(8, 8)
fn cs_flow(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(vec2<i32>(id.xy) >= grid())) {
        return;
    }
    let p = vec2<f32>(id.xy) + 0.5;
    let ahead = 1.0 - phase;
    let count = (grid() + 1) / 2;
    let corner = vec2<i32>(floor(0.5 * p - 0.5));
    // Kandidaten aus den vier nächsten Zellen. Es gilt der vorderste, dessen Weg wirklich durch p
    // führt: Am Ende des Wegs muss im Feld dieselbe Bewegung stehen.
    var best = vec3<f32>(0.0, 0.0, -DEEP - 1.0);
    var loose = best;
    var off_least = 1e9;
    var gap = false;
    for (var k = 0; k < 4; k++) {
        let cell = corner + vec2<i32>(k % 2, k / 2);
        if (any(cell < vec2<i32>(0)) || any(cell >= count)) {
            continue;
        }
        let code = cells[cell_index(cell)];
        if (code == 0u) {
            gap = true;
            continue;
        }
        let s = source(code, cell);
        let there = field_at(p + ahead * s.xy);
        let off = ahead * distance(there.xy, s.xy);
        if (off < SAME) {
            if (there.z > best.z) {
                best = there;
            }
        } else if (off < off_least) {
            off_least = off;
            loose = s;
        }
    }
    var hole = false;
    if (best.z < -DEEP) {
        if (gap || off_least == 1e9) {
            best = around(p);
            hole = ahead * distance(field_at(p + ahead * best.xy).xy, best.xy) >= SAME;
        } else {
            // Bewegungen durcheinander, etwa Laub im Wind: der am wenigsten falsche Weg.
            best = loose;
        }
    }
    let before = p - phase * best.xy;
    let seen_now = !hole && inside(p + ahead * best.xy);
    let seen_before = inside(before) && (hole || !hidden_before(before, best));
    let only = select(select(ONLY_BEFORE, ONLY_NOW, seen_now), BOTH, seen_now == seen_before);
    textureStore(flow_out, id.xy, vec4<f32>(best.xy, only, 0.0));
}

// Catmull-Rom über 5 bilineare Abfragen (Ecken weggelassen, Jimenez 2016): Zwischen zwei scharfen
// Bildern fiele ein bilinear gezogenes als weich auf.
fn sharp(image: texture_2d<f32>, uv: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(image));
    let p = uv * size;
    let c = floor(p - 0.5) + 0.5;
    let f = p - c;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let t0 = (c - 1.0) / size;
    let t12 = (c + w2 / w12) / size;
    let t3 = (c + 2.0) / size;
    var sum = vec4<f32>(textureSampleLevel(image, samp, t12, 0.0).rgb, 1.0) * w12.x * w12.y;
    sum += vec4<f32>(textureSampleLevel(image, samp, vec2<f32>(t12.x, t0.y), 0.0).rgb, 1.0) * w12.x * w0.y;
    sum += vec4<f32>(textureSampleLevel(image, samp, vec2<f32>(t0.x, t12.y), 0.0).rgb, 1.0) * w0.x * w12.y;
    sum += vec4<f32>(textureSampleLevel(image, samp, vec2<f32>(t3.x, t12.y), 0.0).rgb, 1.0) * w3.x * w12.y;
    sum += vec4<f32>(textureSampleLevel(image, samp, vec2<f32>(t12.x, t3.y), 0.0).rgb, 1.0) * w12.x * w3.y;
    return clamp(sum.rgb / sum.a, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_picture(in: FullscreenOut) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(flow));
    let f = textureLoad(flow, vec2<i32>(in.uv * size), 0);
    let way = f.xy / size;
    let at_before = in.uv - phase * way;
    let at_now = in.uv + (1.0 - phase) * way;
    if (f.z == ONLY_BEFORE) {
        return vec4<f32>(sharp(before_image, at_before), 1.0);
    }
    if (f.z == ONLY_NOW) {
        return vec4<f32>(sharp(now_image, at_now), 1.0);
    }
    let before = sharp(before_image, at_before);
    let now = sharp(now_image, at_now);
    let off = abs(sqrt(before) - sqrt(now));
    let clash = smoothstep(CLASH.x, CLASH.y, max(off.r, max(off.g, off.b)));
    let nearer = select(0.0, 1.0, phase >= 0.5);
    return vec4<f32>(mix(before, now, mix(phase, nearer, clash)), 1.0);
}
