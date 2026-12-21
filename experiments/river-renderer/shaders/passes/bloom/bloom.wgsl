// Bloom-Kette (Jimenez 2014, „Next Generation Post Processing in Call of Duty:
// Advanced Warfare“). Alle Kerne summieren zu 1.
#import "common/frame.wgsl"

@group(3) @binding(0) var source: texture_2d<f32>;
@group(3) @binding(1) var same: texture_2d<f32>;       // Abwärtsstufe gleicher Größe
@group(3) @binding(2) var target_mip: texture_storage_2d<rgba16float, write>;

// Anteil der gröberen Stufen je Aufwärtsschritt: höher = breiterer Schein.
const SPREAD: f32 = 0.72;

fn tap(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(source, samp_linear, uv, 0.0).rgb;
}

@compute @workgroup_size(8, 8)
fn cs_down(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(target_mip);
    if (any(id.xy >= size)) {
        return;
    }
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size);
    let t = 1.0 / vec2<f32>(textureDimensions(source));
    var c = tap(uv) * 0.125;
    for (var k = 0u; k < 4u; k++) {
        let s = vec2<f32>(f32(k & 1u), f32(k >> 1u)) * 2.0 - 1.0;
        c += tap(uv + s * t) * 0.125;
        c += tap(uv + s * 2.0 * t) * 0.03125;
        let axis = select(vec2<f32>(0.0, s.y), vec2<f32>(s.y, 0.0), (k & 1u) == 1u);
        c += tap(uv + axis * 2.0 * t) * 0.0625;
    }
    textureStore(target_mip, id.xy, vec4<f32>(c, 1.0));
}

@compute @workgroup_size(8, 8)
fn cs_up(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(target_mip);
    if (any(id.xy >= size)) {
        return;
    }
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size);
    let t = 1.0 / vec2<f32>(textureDimensions(source));
    var c = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let w = f32((2 - abs(x)) * (2 - abs(y))) / 16.0;
            c += tap(uv + vec2<f32>(f32(x), f32(y)) * t) * w;
        }
    }
    let fine = textureLoad(same, id.xy, 0).rgb;
    textureStore(target_mip, id.xy, vec4<f32>(mix(fine, c, SPREAD), 1.0));
}
