// Erzeuger von `past_water` (renderer/src/fields/past_water.rs): das Wasser des vorigen Stands
// in halber Auflösung.
#import "common/frame.wgsl"

@group(3) @binding(0) var level_old: texture_2d<f32>;
@group(3) @binding(1) var channel_old: texture_2d<f32>;
@group(3) @binding(2) var flow_old: texture_2d<f32>;      // halbe Auflösung wie das Ziel
@group(3) @binding(3) var dst: texture_storage_2d<rgba32float, write>;

const DRY_BELOW: f32 = -50.0;   // wie NO_WATER in common/channel.wgsl

@compute @workgroup_size(8, 8)
fn cs_past_water(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    if (any(id.xy >= size)) {
        return;
    }
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size);
    // Mittel nur über Texel mit Wasser: das Loch daneben zöge den Spiegel in die Tiefe.
    let w = textureGather(0, level_old, samp_linear, uv);
    let wet = step(vec4<f32>(DRY_BELOW), w);
    let count = dot(wet, vec4<f32>(1.0));
    let level = select(-100.0, dot(w, wet) / max(count, 1.0), count > 0.0);
    let c = textureSampleLevel(channel_old, samp_linear, uv, 0.0);
    let half_width = textureSampleLevel(flow_old, samp_linear, uv, 0.0).w;
    textureStore(dst, id.xy, vec4<f32>(level, c.g, half_width, min(c.a, 1.0)));
}
