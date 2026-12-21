// Meer und Seen: glatte Fläche über dem beleuchteten Grund (`image_color`,
// Tiefe ohne Wasser). Absorption entlang des Sehstrahls, Himmel per Fresnel.
#import "common/gbuffer_read.wgsl"
#import "common/light.wgsl"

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
    let water = mix(body, color_at(pix), transmit);
    return vec4<f32>(mix(water, sky_radiance(reflect(-v, n)), fresnel_water(dot(n, v))), 1.0);
}
