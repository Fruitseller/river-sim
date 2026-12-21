// Fluss-Bänder und Korridor von oben in die Wassermaske:
// R fließend, G Korridor oder Wasser, B stehend (Altarm).
// `position.y` trägt den Band-Typ (0 Fluss, 0,5 Delta-Arm, 1 Altarm).
#import "common/surface.wgsl"

override CHANNEL: u32 = 0u;   // 0 Band, 1 Korridor

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) kind: f32,
}

@vertex
fn vs_main(@location(0) position: vec3<f32>) -> VsOut {
    let uv = sim_uv(position.xz);
    var o: VsOut;
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.5, 1.0);
    o.kind = position.y;
    return o;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (CHANNEL == 1u) {
        return vec4<f32>(0.0, 1.0, 0.0, 0.0);
    }
    let still = in.kind > 0.75;
    return vec4<f32>(select(1.0, 0.0, still), 1.0, select(0.0, 1.0, still), 0.0);
}
