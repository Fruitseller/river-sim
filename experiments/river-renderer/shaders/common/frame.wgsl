// Gruppe 0: Frame-Uniforms, Schalter, Sampler. Spiegel von
// `FrameUniforms` in renderer/src/frame.rs (Feldreihenfolge identisch).
#import "generated/switches.wgsl"

struct Frame {
    view: mat4x4<f32>,
    proj: mat4x4<f32>,             // proj, view_proj und Inverse mit Jitter
    view_proj: mat4x4<f32>,
    inv_view: mat4x4<f32>,
    inv_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,   // Vorbild, ohne Jitter
    camera_pos: vec4<f32>,   // xyz Position, w near
    camera: vec4<f32>,       // x far, y fov_y, z Seitenverhältnis, w über 1 = langsame GPU, Eile (`early` in common/lift.wgsl)
    sun_dir: vec4<f32>,      // xyz zur Sonne, w Schranke der Verschiebung (common/lift.wgsl)
    sun_color: vec4<f32>,    // rgb Farbe × Energie, w 1 / Bildhöhe für Detailstufen (`lod_texel`)
    viewport: vec4<f32>,     // B, H, 1/B, 1/H
    time: vec4<f32>,         // Sekunden, dt, Bildnummer, gemittelte Bilder
    world: vec4<f32>,        // height_scale, sea_level (Sim), cell, n
    grid: vec4<f32>,         // origin.x, origin.z, world_size, Meeresspiegel Welt-Y
    view_proj_stable: mat4x4<f32>, // ohne Jitter
    jitter: vec4<f32>,       // xy Pixel (rechts, unten), z Mip-Versatz, w Vorbild gültig
    ambient: vec4<f32>,      // rgb Umgebungslicht, w 1 = Striche seit der Übernahme (common/lift.wgsl)
    field_rect: vec4<f32>,   // Sim-Raster-Felder: Ecke xz, 1/Kante, Kante (s. surface.wgsl)
    settle: vec4<f32>,       // Übergang vom vorigen Stand: x jetzt, y im Vorbild (0 alt … 1 keiner), z größtes |V|, w Wasser unterwegs (common/live.wgsl)
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<uniform> switches: array<vec4<f32>, 64>;
@group(0) @binding(2) var samp_linear: sampler;
@group(0) @binding(3) var samp_nearest: sampler;

// Schalterwert; Index als Konstante SW_<NAME> aus generated/switches.wgsl.
fn sw(i: u32) -> f32 {
    return switches[i / 4u][i % 4u];
}

fn sw_on(i: u32) -> bool {
    return sw(i) != 0.0;
}

// Auf jede selbst gewählte Mip-Stufe addieren: das TAAU sammelt mehr Detail,
// als ein internes Pixel zeigt (≤ 0).
fn lod_bias() -> f32 {
    return frame.jitter.z;
}

// 1 / Bildhöhe, nach der Geometrie ihre Detailstufe wählt: die gewählte interne Auflösung,
// auch während `pace.rs` die wirkliche regelt.
fn lod_texel() -> f32 {
    return frame.sun_color.w;
}

// Versatz für Bildrauschen (auf fract addieren): das TAAU und das Referenzbild
// mitteln es weg, ein ungefiltertes Einzelbild behält ein festes Muster.
fn noise_phase() -> f32 {
    if (sw_on(SW_TAA) && frame.time.w == 0.0) {
        return 0.618034 * (frame.time.z % 64.0);
    }
    return 0.618034 * frame.time.w;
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

// Bewegungsvektor eines unendlich fernen Punkts (Himmel): nur die Drehung zählt.
fn motion_of_direction(dir: vec3<f32>) -> vec2<f32> {
    let a = frame.view_proj_stable * vec4<f32>(dir, 0.0);
    let b = frame.prev_view_proj * vec4<f32>(dir, 0.0);
    return (a.xy / a.w - b.xy / b.w) * vec2<f32>(0.5, -0.5);
}

// Bewegungsvektor eines Punkts in uv (jetzt − Vorbild), ohne Jitter.
fn motion_between(now: vec3<f32>, before: vec3<f32>) -> vec2<f32> {
    let a = frame.view_proj_stable * vec4<f32>(now, 1.0);
    let b = frame.prev_view_proj * vec4<f32>(before, 1.0);
    return (a.xy / a.w - b.xy / b.w) * vec2<f32>(0.5, -0.5);
}
