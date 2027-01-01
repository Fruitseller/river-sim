// Erzeuger von `past_water` und `past_shore` (renderer/src/fields/past_water.rs): das Wasser des vorigen Stands.
// Ein Texel fasst vier der Wasserfelder: ihre Spiegel einzeln, das Übrige gemittelt. Gemittelte
// Spiegel hätten im Tausch-Bild andere Ufer, wo zwei auf verschiedener Höhe aneinander grenzen.
#import "common/frame.wgsl"
#import "common/past_water.wgsl"

@group(3) @binding(0) var level_old: texture_2d<f32>;
@group(3) @binding(1) var channel_old: texture_2d<f32>;
@group(3) @binding(2) var dst: texture_storage_2d<rgba32uint, write>;
@group(3) @binding(3) var shore: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8)
fn cs_past_water(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    if (any(id.xy >= size)) {
        return;
    }
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size);
    let levels = textureGather(0, level_old, samp_linear, uv).wzxy; // Texel zeilenweise
    let shape = textureSampleLevel(channel_old, samp_linear, uv, 0.0).gba;
    textureStore(dst, id.xy, pack_water(levels, shape));
    textureStore(shore, id.xy, vec4<f32>(shape.x));
}
