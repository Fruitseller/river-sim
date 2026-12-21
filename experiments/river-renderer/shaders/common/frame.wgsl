// Gruppe 0: Frame-Uniforms, Schalter, Sampler. Spiegel von
// `FrameUniforms` in renderer/src/frame.rs (Feldreihenfolge identisch).
#import "generated/switches.wgsl"

struct Frame {
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
    inv_view: mat4x4<f32>,
    inv_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,   // xyz Position, w near
    camera: vec4<f32>,       // x far, y fov_y, z Seitenverhältnis
    sun_dir: vec4<f32>,      // xyz zur Sonne
    sun_color: vec4<f32>,    // rgb Farbe × Energie
    viewport: vec4<f32>,     // B, H, 1/B, 1/H
    time: vec4<f32>,         // Sekunden, dt, Bildnummer
    world: vec4<f32>,        // height_scale, sea_level (Sim), cell, n
    grid: vec4<f32>,         // origin.x, origin.z, world_size, Meeresspiegel Welt-Y
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<uniform> switches: array<vec4<f32>, 16>;
@group(0) @binding(2) var samp_linear: sampler;
@group(0) @binding(3) var samp_nearest: sampler;

// Schalterwert; Index als Konstante SW_<NAME> aus generated/switches.wgsl.
fn sw(i: u32) -> f32 {
    return switches[i / 4u][i % 4u];
}

fn sw_on(i: u32) -> bool {
    return sw(i) != 0.0;
}

// Bildkoordinate (0..1, y nach unten) + Reverse-Z-Tiefe → Weltpunkt.
fn world_from_depth(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let w = frame.inv_view_proj * ndc;
    return w.xyz / w.w;
}

// Blickrichtung (Welt, normiert) durch die Bildkoordinate uv.
fn view_ray(uv: vec2<f32>) -> vec3<f32> {
    return normalize(world_from_depth(uv, 0.5) - frame.camera_pos.xyz);
}
