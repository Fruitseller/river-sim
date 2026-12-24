// Schaum und Farbstoffe mit der simulierten Strömung mitführen (Semi-Lagrange,
// Catmull-Rom). x Schaum, yzw Fracht, Gletschermilch, Huminstoffe.
#import "common/channel.wgsl"
#import "passes/water/sim_rim.wgsl"

@group(3) @binding(1) var<storage, read> ground: array<Ground>;
@group(3) @binding(2) var flow: texture_2d<f32>;           // sim_flow
@group(3) @binding(3) var before: texture_2d<f32>;
@group(3) @binding(4) var quality_field: texture_2d<f32>;
@group(3) @binding(5) var after: texture_storage_2d<rgba16float, write>;
@group(3) @binding(6) var<storage, read> carry: array<f32>;  // Zeitschritt, Beginn (s), 1 = Schwebstoffstoß
@group(3) @binding(7) var<storage, read> clock: array<f32>;  // Zeit der Simulation
@group(3) @binding(8) var<storage, read> active_tiles: array<u32>;
@group(3) @binding(9) var sim_index: texture_2d<u32>;
@group(3) @binding(10) var silt_field: texture_2d<f32>;      // Quelle des Stoßes, s. scene/src/channel/silt.rs

fn put(tile: u32, l: vec2<u32>, v: vec4<f32>) {
    textureStore(after, atlas_corner(tile) + vec2<i32>(l), v);
    var copies = rim_copies(tile, l);
    for (var i = 0; i < 3; i++) {
        if (copies[i].x >= 0) {
            textureStore(after, atlas_corner(u32(copies[i].x)) + copies[i].yz, v);
        }
    }
}

fn lattice(p: vec3<f32>) -> f32 {
    var q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Wertrauschen in Ort und Zeit, 0…1.
fn bursts(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = smoothstep(vec3<f32>(0.0), vec3<f32>(1.0), p - i);
    let e = vec2<f32>(0.0, 1.0);
    let a = mix(mix(lattice(i), lattice(i + e.yxx), f.x), mix(lattice(i + e.xyx), lattice(i + e.yyx), f.x), f.y);
    let b = mix(mix(lattice(i + e.xxy), lattice(i + e.yxy), f.x), mix(lattice(i + e.xyy), lattice(i + e.yyy), f.x), f.y);
    return mix(a, b, f.z);
}

// Catmull-Rom über neun bilineare Abgriffe, an die Nachbarschaft geklemmt.
fn sharp(p: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(f32(textureDimensions(sim_index).x * TILE));
    let t = p - 0.5;
    let f = fract(t);
    let b = floor(t) + 0.5;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let p0 = (b - 1.0) / size;
    let p12 = (b + w2 / w12) / size;
    let p3 = (b + 2.0) / size;
    var s = vec4<f32>(0.0);
    s += atlas_sample(sim_index, before, vec2<f32>(p12.x, p0.y)) * w12.x * w0.y;
    s += atlas_sample(sim_index, before, vec2<f32>(p0.x, p12.y)) * w0.x * w12.y;
    s += atlas_sample(sim_index, before, p12) * w12.x * w12.y;
    s += atlas_sample(sim_index, before, vec2<f32>(p3.x, p12.y)) * w3.x * w12.y;
    s += atlas_sample(sim_index, before, vec2<f32>(p12.x, p3.y)) * w12.x * w3.y;
    let total = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    let c = vec2<i32>(floor(t));
    let q00 = atlas_load(sim_index, before, c);
    let q10 = atlas_load(sim_index, before, c + vec2<i32>(1, 0));
    let q01 = atlas_load(sim_index, before, c + vec2<i32>(0, 1));
    let q11 = atlas_load(sim_index, before, c + vec2<i32>(1, 1));
    return clamp(s / total, min(min(q00, q10), min(q01, q11)), max(max(q00, q10), max(q01, q11)));
}

// So viel länger als dichter Schaum halten seine letzten Fetzen.
const FOAM_SHREDS: f32 = 4.0;

@compute @workgroup_size(16, 16)
fn cs_carry(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) l: vec3<u32>) {
    let tile = active_tiles[group.x];
    let texel = vec2<u32>(tiles[tile].x, tiles[tile].z) * TILE + l.xy;
    let size = f32(textureDimensions(sim_index).x * TILE);
    let at = atlas_corner(tile) + vec2<i32>(l.xy);
    let uv = (vec2<f32>(texel) + 0.5) / size;
    let g = ground[tile * CELLS + l.y * TILE + l.x];
    // Das Feld reicht zwei Zellen weit vom Land ins Meer, dort gilt es nicht.
    let q = textureSampleLevel(quality_field, samp_linear, uv, 0.0) * (1.0 - g.sea);
    let dt = carry[0];
    let inv = size / frame.field_rect.w;
    let here = textureLoad(flow, at, 0);
    // Mittelpunktsregel rückwärts.
    let mid = atlas_sample(sim_index, flow, uv - here.xy * (0.5 * dt * inv / size));
    let origin = vec2<f32>(texel) + 0.5 - mid.xy * dt * inv;
    var v = sharp(origin);
    // Außerhalb der Kacheln steht nichts: dort gilt das eigene Ziel.
    let known = atlas_sample(sim_index, flow, origin / size).w;
    v = select(vec4<f32>(v.x * 0.5, q.rgb), v, known >= 0.999);

    // Schaum treibt oben: wo die Strömung zusammenläuft, verdichtet er sich.
    let e = textureLoad(flow, at + vec2<i32>(1, 0), 0);
    let o = textureLoad(flow, at - vec2<i32>(1, 0), 0);
    let s = textureLoad(flow, at + vec2<i32>(0, 1), 0);
    let n = textureLoad(flow, at - vec2<i32>(0, 1), 0);
    let div = 0.5 * inv * (e.x - o.x + s.y - n.y);
    let curl = 0.5 * inv * (e.y - o.y - s.x + n.x);
    var foam = v.x * exp(clamp(-div, -1.0, 1.0) * dt);
    // Dichter Schaum fällt schnell zusammen, die Fetzen danach treiben noch lange: An ihnen sieht man, wie ein
    // Zufluss in den Hauptlauf einbiegt.
    let shreds = mix(FOAM_SHREDS, 1.0, smoothstep(0.10, 0.55, v.x));
    let life = mix(sw(SW_WATER_FOAM_LIFE) * shreds, 1.0, g.sea) * (1.0 + 0.8 * smoothstep(0.8, 3.0, abs(curl)));
    // Luft reißt in Schüben ein: die Ballen wandern mit der Strömung und machen
    // deren Richtung und Tempo sichtbar.
    let p = uv * frame.field_rect.w;
    let t = clock[0];
    let burst = 0.6 * bursts(vec3<f32>(p / 0.11, t * 3.5)) + 0.4 * bursts(vec3<f32>(p / 0.055 + 7.0, t * 6.0));
    // Wo das Gerinne selbst ruhig ist, kräuselt ein Zusammenfluss das Wasser nur.
    let lively = max(mix(0.30, 1.0, smoothstep(0.04, 0.30, g.foam)), g.sea);
    let source = (max(here.w - 1.0, 0.0) * lively + 0.16 * g.foam * g.foam * (1.0 - g.sea))
        * mix(3.4 * smoothstep(0.42, 0.72, burst), 1.0, 0.5 * g.sea)
        // Einzelne Flocken treiben auf jedem fließenden Wasser: der Tracer, an dem
        // man auch im glatten Lauf Richtung und Tempo sieht.
        + 0.6 * smoothstep(0.86, 0.94, bursts(vec3<f32>(p / 0.034 + 31.0, t * 3.0))) * smoothstep(0.10, 0.30, length(here.xy)) * (1.0 - g.sea);
    foam = foam * exp(-dt / life) + source * dt * 2.6;
    v.x = min(foam, 1.5);

    let bind = 1.0 - exp(-dt * mix(0.04, 5.0, g.hold * (1.0 - g.sea)));
    // Eine Schlammfahne soll die ganze Strecke zeigen: ihre Fracht setzt sich langsamer ab.
    let settle_silt = select(bind, 1.0 - exp(-dt * mix(0.012, 5.0, g.hold * (1.0 - g.sea))), carry[2] > 0.0);
    v = vec4<f32>(v.x, mix(v.yzw, q.rgb, vec3<f32>(settle_silt, bind, bind)));
    if (carry[2] > 0.0) {
        // Durchstich: der frische Boden löst sich in den ersten zehn Sekunden, danach zieht die
        // Fahne mit der Strömung ab und das Wasser wird wieder klar.
        let mud = textureSampleLevel(silt_field, samp_linear, uv, 0.0).r;
        let left = exp(-max(clock[0] - carry[1], 0.0) / 10.0);
        v.y = mix(v.y, 1.0, 1.0 - exp(-dt * 9.0 * mud * left));
    }
    if (g.sea > 0.0) {
        // Draußen verdünnt sich die Fahne.
        v = vec4<f32>(v.x, v.yzw * exp(-dt * mix(0.35, 3.0, g.hold) * g.sea * vec3<f32>(1.0, 1.0, 2.5)));
    }
    put(tile, l.xy, v);
}

// Anfang: kein Schaum, Stoffe aus dem analytischen Feld.
@compute @workgroup_size(16, 16)
fn cs_seed(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) l: vec3<u32>) {
    let tile = active_tiles[group.x];
    let texel = vec2<u32>(tiles[tile].x, tiles[tile].z) * TILE + l.xy;
    let uv = (vec2<f32>(texel) + 0.5) / f32(textureDimensions(sim_index).x * TILE);
    let sea = ground[tile * CELLS + l.y * TILE + l.x].sea;
    put(tile, l.xy, vec4<f32>(0.0, textureSampleLevel(quality_field, samp_linear, uv, 0.0).rgb * (1.0 - sea)));
}
