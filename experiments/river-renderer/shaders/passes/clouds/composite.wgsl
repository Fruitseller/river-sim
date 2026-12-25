// Wolken über das Bild. `fs_main`: Ziel · Durchlass + Streulicht, HDR.a zur
// Verlässlichkeit der Wolken hin (Mischung der Pipeline). `fs_motion`: Bewegung
// deckender Wolken fürs TAAU, im Format von `WaterPass::surface_out`, nur steht in z
// negativ ihre Tiefe: Ihre Reaktivität steht schon in HDR.a, und der Tiefenpuffer hat
// hier den Grund dahinter.
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"
#import "common/clouds.wgsl"

@group(3) @binding(0) var clouds: texture_2d<f32>;        // Streulicht, Durchlass
@group(3) @binding(1) var cloud_dist: texture_2d<f32>;    // Szene, Wolke

struct Out {
    @location(0) hdr: vec4<f32>,
    @location(1) surface: vec4<f32>,
}

@fragment
fn fs_main(in: FullscreenOut) -> Out {
    let c = textureLoad(clouds, vec2<i32>(in.pos.xy), 0);
    return Out(vec4<f32>(c.rgb, 1.0 - c.a), vec4<f32>(0.0));
}

@fragment
fn fs_motion(in: FullscreenOut) -> Out {
    let pix = vec2<i32>(in.pos.xy);
    let cover = 1.0 - textureLoad(clouds, pix, 0).a;
    if (cover < 0.5) {
        discard;
    }
    let now = frame.camera_pos.xyz + view_ray(in.uv) * textureLoad(cloud_dist, pix, 0).g;
    let step_ = WIND_DIR * sw(SW_CLOUD_WIND) * frame.time.y;
    let before = now - vec3<f32>(step_.x, 0.0, step_.y);
    // Nie 0 oder darunter, auch hinter der Fernebene (Wolken reichen bis `CLOUD_FAR`): Am Vorzeichen
    // erkennt `visible_motion` die Wolke. Unten die kleinste normale Zahl der halben Genauigkeit.
    let clip = frame.view_proj_stable * vec4<f32>(now, 1.0);
    let depth = clamp(clip.z / clip.w, 6.2e-5, 1.0);
    return Out(vec4<f32>(0.0), vec4<f32>(motion_between(now, before), -depth, cover));
}
