// Fluss-Bänder und Korridor von oben in die Wassermaske (R Wasser, G Korridor).
#import "common/surface.wgsl"

override CHANNEL: u32 = 0u;

@vertex
fn vs_main(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    let uv = sim_uv(position.xz);
    return vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.5, 1.0);
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(select(0.0, 1.0, CHANNEL == 0u), 1.0, 0.0, 0.0);
}
