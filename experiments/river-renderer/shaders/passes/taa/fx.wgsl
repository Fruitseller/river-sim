// Eingaben für MetalFX (`fx.rs`): Farbe, Bewegung und Reaktivität je internem Pixel, aus denselben
// Quellen, aus denen `taa.wgsl` sie je Ausgabepixel liest. Die Ziele sind größer als das Bild, es
// steht links oben; der Rand daneben wiederholt seine letzten Pixel, sonst stünde dort ein altes.
#import "passes/taa/motion.wgsl"

@group(3) @binding(0) var opaque_depth: texture_depth_2d;   // vor `forward`
@group(3) @binding(1) var water_surface: texture_2d<f32>;
@group(3) @binding(2) var color_out: texture_storage_2d<rgba16float, write>;
@group(3) @binding(3) var motion_out: texture_storage_2d<rg16float, write>;
@group(3) @binding(4) var reactive_out: texture_storage_2d<r8unorm, write>;

// Wie in `taa.wgsl`: Ein einziges Inf im HDR bliebe sonst für immer im Verlauf.
const LIMIT: f32 = 2000.0;

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= textureDimensions(color_out))) {
        return;
    }
    let pix = min(vec2<i32>(id.xy), vec2<i32>(frame.viewport.xy) - 1);
    let seen = textureLoad(image_color, pix, 0);
    let moving = visible_motion(pix, textureLoad(opaque_depth, pix, 0), textureLoad(water_surface, pix, 0));
    let world = world_from_depth(pixel_uv(pix), max(depth_at(pix), 1e-7));
    // Das Wasser schreibt dieselbe Zahl in beide Quellen (`water.wgsl`): Multipliziert zählte sie doppelt.
    let trust = min(trust_through_air(seen.a, world), 1.0 - moving.reactive);
    textureStore(color_out, id.xy, vec4<f32>(clamp(seen.rgb, vec3<f32>(0.0), vec3<f32>(LIMIT)), 1.0));
    textureStore(motion_out, id.xy, vec4<f32>(moving.motion, 0.0, 0.0));
    textureStore(reactive_out, id.xy, vec4<f32>((1.0 - trust) * sw(SW_METALFX_REACTIVE), 0.0, 0.0, 0.0));
}
