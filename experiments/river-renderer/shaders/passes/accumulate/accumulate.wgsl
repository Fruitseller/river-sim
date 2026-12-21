// Laufendes Mittel im linearen HDR (Kastenfilter über das Ausgabepixel); `frame.time.w` = schon summierte Bilder.
#import "common/gbuffer_read.wgsl"

@group(3) @binding(0) var<storage, read_write> sum: array<vec4<f32>>;
@group(3) @binding(1) var hdr_out: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<u32>(frame.viewport.xy);
    if (any(id.xy >= size)) {
        return;
    }
    let k = id.y * size.x + id.x;
    let done = frame.time.w;
    let total = select(sum[k].rgb, vec3<f32>(0.0), done == 0.0) + color_at(vec2<i32>(id.xy));
    sum[k] = vec4<f32>(total, 1.0);
    textureStore(hdr_out, id.xy, vec4<f32>(total / (done + 1.0), 1.0));
}
