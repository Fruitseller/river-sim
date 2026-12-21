// Fluss-Bänder und Korridor, Positionen in Welt. MATERIAL setzt die Pipeline.
#import "common/frame.wgsl"
#import "common/gbuffer.wgsl"

override MATERIAL: f32 = 2.0;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
}

@vertex
fn vs_main(@location(0) position: vec3<f32>) -> VsOut {
    var o: VsOut;
    o.pos = frame.view_proj * vec4<f32>(position, 1.0);
    return o;
}

@fragment
fn fs_main(in: VsOut) -> GBufferOut {
    var albedo = vec3<f32>(0.04, 0.10, 0.12);       // Wasser
    if (MATERIAL == MAT_BANK) {
        albedo = vec3<f32>(0.33, 0.29, 0.22);       // Ufer
    }
    return gbuffer_write(albedo, vec3<f32>(0.0, 1.0, 0.0), MATERIAL);
}
