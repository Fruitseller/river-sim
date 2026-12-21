// Licht: Sonne (Lambert) + Himmelslicht; Wasser spiegelt den Himmel (Fresnel).
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"
#import "common/sky.wgsl"

@fragment
fn fs_main(in: FullscreenOut) -> @location(0) vec4<f32> {
    let s = gbuffer_load(vec2<i32>(in.pos.xy));
    if (s.depth <= 0.0) {
        discard;
    }
    let view = sw(SW_DEBUG_VIEW);
    if (view == 1.0) { return vec4<f32>(s.albedo, 1.0); }
    if (view == 2.0) { return vec4<f32>(s.normal * 0.5 + 0.5, 1.0); }
    if (view == 3.0) { return vec4<f32>(vec3<f32>(pow(s.depth, 0.2)), 1.0); }
    if (view == 4.0) { return vec4<f32>(vec3<f32>(s.material / 4.0), 1.0); }

    let n = normalize(s.normal);
    let l = frame.sun_dir.xyz;
    var light = vec3<f32>(0.0);
    if (sw_on(SW_SUN)) {
        light += frame.sun_color.rgb * max(dot(n, l), 0.0);
    }
    if (sw_on(SW_SKY_LIGHT)) {
        light += sky_irradiance(n);
    }
    var c = s.albedo * light;
    if (s.material == MAT_WATER || s.material == MAT_SEA) {
        let v = normalize(frame.camera_pos.xyz - s.world);
        let r = reflect(-v, n);
        let fresnel = 0.02 + 0.98 * pow(1.0 - max(dot(n, v), 0.0), 5.0);
        c = mix(c, sky_radiance(r), fresnel);
    }
    return vec4<f32>(c, 1.0);
}
