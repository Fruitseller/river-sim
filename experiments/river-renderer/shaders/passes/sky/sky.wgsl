// Himmel dort, wo die Tiefe noch 0 ist (Tiefentest Equal in der Pipeline).
#import "common/fullscreen.wgsl"
#import "common/sky.wgsl"

@fragment
fn fs_main(in: FullscreenOut) -> @location(0) vec4<f32> {
    let dir = view_ray(in.uv);
    var c = sky_radiance(dir);
    if (sw_on(SW_SUN_DISK) && dot(dir, frame.sun_dir.xyz) > 0.99996) {
        c += frame.sun_color.rgb * 20.0;
    }
    return vec4<f32>(c, 1.0);
}
