// Fluss-Bänder und Korridor, Positionen in Welt. CLASS_ID setzt die Pipeline.
#import "common/gbuffer_write.wgsl"

override CLASS_ID: u32 = 0u;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>) -> VsOut {
    var o: VsOut;
    o.pos = frame.view_proj * vec4<f32>(position, 1.0);
    o.world = position;
    o.normal = normal;
    return o;
}

@fragment
fn fs_main(in: VsOut) -> GBufferOut {
    if (CLASS_ID == CLASS_WATER) {
        return gbuffer_pack(geo_surface(in.world, in.normal, vec3<f32>(0.02, 0.09, 0.11), 0.1, CLASS_ID));
    }
    return gbuffer_pack(geo_surface(in.world, in.normal, vec3<f32>(0.30, 0.26, 0.20), 0.9, CLASS_ID));
}
