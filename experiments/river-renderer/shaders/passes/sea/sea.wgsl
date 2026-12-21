// Meer und Seen: glatte Fläche über dem beleuchteten Grund (`image_color`,
// Tiefe ohne Wasser). Absorption entlang des Sehstrahls, Himmel per Fresnel.
#import "common/gbuffer_read.wgsl"
#import "common/light.wgsl"
#import "common/air.wgsl"

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
}

@vertex
fn vs_main(@location(0) position: vec3<f32>) -> VsOut {
    var o: VsOut;
    o.pos = frame.view_proj * vec4<f32>(position, 1.0);
    o.world = position;
    return o;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let pix = vec2<i32>(in.pos.xy);
    let n = vec3<f32>(0.0, 1.0, 0.0);
    let v = normalize(frame.camera_pos.xyz - in.world);
    var transmit = vec3<f32>(0.0);
    if (depth_at(pix) > 0.0) {
        transmit = exp(-distance(world_at(pix), in.world) * vec3<f32>(2.4, 0.7, 0.55));
    }
    let body = vec3<f32>(0.008, 0.05, 0.085) * irradiance(in.world, n);
    // Der Grund aus `scene_color` trägt seine Luft schon, nur der Rest bekommt sie.
    let f = fresnel_water(dot(n, v));
    let own = body * (1.0 - transmit) * (1.0 - f) + scene_radiance(in.world, reflect(-v, n), 0.02) * f;
    let ground = color_at(pix) * transmit * (1.0 - f);
    let a = air_between(in.world);
    return vec4<f32>(ground + own * a.transmit + a.scatter * (1.0 - transmit * (1.0 - f)), 1.0);
}
