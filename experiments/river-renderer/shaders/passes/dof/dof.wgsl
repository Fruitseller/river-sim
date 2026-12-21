// Tiefenschärfe in halber Ausgabegröße: Farbe + Zerstreuungsradius → Kacheln
// mit dem größten Vordergrund-Radius → Sammeln in getrennte Ebenen.
#import "common/gbuffer_read.wgsl"
#import "passes/dof/lens.wgsl"

@group(3) @binding(0) var source: texture_2d<f32>;
@group(3) @binding(1) var tiles: texture_2d<f32>;
@group(3) @binding(2) var out_a: texture_storage_2d<rgba16float, write>;
@group(3) @binding(3) var out_b: texture_storage_2d<rgba16float, write>;

const TILE: i32 = 16;
const GOLDEN: f32 = 2.39996323;
const MAX_TAPS: f32 = 80.0;

// Halbe Größe; A = Radius in Pixeln dieser Ebene, mit Vorzeichen.
@compute @workgroup_size(8, 8)
fn cs_prepare(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out_a);
    if (any(id.xy >= size)) {
        return;
    }
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size);
    let c = textureSampleLevel(source, samp_linear, uv, 0.0).rgb;
    textureStore(out_a, id.xy, vec4<f32>(c, lens_coc(uv, lens_depth(uv)) * f32(size.y)));
}

@compute @workgroup_size(8, 8)
fn cs_tiles(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= textureDimensions(out_a))) {
        return;
    }
    let last = vec2<i32>(textureDimensions(source)) - 1;
    var r = 0.0;
    for (var y = 0; y < TILE; y += 2) {
        for (var x = 0; x < TILE; x += 2) {
            r = max(r, -textureLoad(source, min(vec2<i32>(id.xy) * TILE + vec2<i32>(x, y), last), 0).a);
        }
    }
    textureStore(out_a, id.xy, vec4<f32>(r));
}

fn near_radius(pix: vec2<i32>) -> f32 {
    let last = vec2<i32>(textureDimensions(tiles)) - 1;
    var r = 0.0;
    // ±2 Kacheln decken den größten Radius (COC_MAX · 1052 px ≈ 19 px).
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            r = max(r, textureLoad(tiles, clamp(pix / TILE + vec2<i32>(x, y), vec2<i32>(0), last), 0).r);
        }
    }
    return r;
}

fn taps_for(radius: f32) -> f32 {
    return clamp(ceil(radius * radius * 1.5), 8.0, MAX_TAPS);
}

fn disc(k: f32, taps: f32) -> vec2<f32> {
    let a = k * GOLDEN;
    return sqrt((k + 0.5) / taps) * vec2<f32>(cos(a), sin(a));
}

// out_a Hintergrund, out_b Vordergrund, beide vormultipliziert.
@compute @workgroup_size(8, 8)
fn cs_gather(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out_a);
    if (any(id.xy >= size)) {
        return;
    }
    let texel = 1.0 / vec2<f32>(size);
    let uv = (vec2<f32>(id.xy) + 0.5) * texel;
    let own = textureLoad(source, id.xy, 0);

    // Hintergrund: nur Punkte hinter der Schärfeebene tragen bei, jeder nur, so
    // weit seine Scheibe reicht. Scharfes davor blutet nicht hinein.
    var far = vec4<f32>(0.0);
    if (own.a > 0.0) {
        far = vec4<f32>(own.rgb, 1.0);
        let taps = taps_for(own.a);
        for (var k = 0.0; k < taps; k += 1.0) {
            let o = disc(k, taps) * own.a;
            let s = textureSampleLevel(source, samp_linear, uv + o * texel, 0.0);
            let w = clamp(s.a - length(o) + 1.0, 0.0, 1.0) * step(0.0, s.a);
            far += vec4<f32>(s.rgb, 1.0) * w;
        }
        far = vec4<f32>(far.rgb / far.a, 1.0) * clamp(own.a * 4.0, 0.0, 1.0);
    }

    // Vordergrund: Scheiben laufen über ihre Kante hinaus. Deckung = Summe der
    // Scheibendichten, die diese Stelle treffen.
    var near = vec4<f32>(0.0);
    let reach = near_radius(vec2<i32>(id.xy));
    if (reach > 0.25) {
        let radius = max(reach, 1.0);
        let taps = taps_for(radius);
        for (var k = 0.0; k < taps; k += 1.0) {
            let o = disc(k, taps) * radius;
            let s = textureSampleLevel(source, samp_linear, uv + o * texel, 0.0);
            let r = max(-s.a, 0.0);
            let hit = clamp(r - length(o) + 1.0, 0.0, 1.0) * smoothstep(0.25, 1.0, r);
            near += vec4<f32>(s.rgb, 1.0) * hit / max(r * r, 1.0);
        }
        near *= radius * radius / taps;
        near /= max(near.a, 1.0);
    }
    textureStore(out_a, id.xy, far);
    textureStore(out_b, id.xy, near);
}
