// Bewegung und Reaktivität je Pixel in interner Auflösung, für MetalFX: dieselben Quellen,
// aus denen `taa.wgsl` sie je Ausgabepixel liest.
#import "passes/taa/motion.wgsl"

@group(3) @binding(0) var opaque_depth: texture_depth_2d;   // vor `forward`
@group(3) @binding(1) var water_surface: texture_2d<f32>;
@group(3) @binding(2) var motion_out: texture_storage_2d<rg16float, write>;
@group(3) @binding(3) var reactive_out: texture_storage_2d<r8unorm, write>;

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(vec2<f32>(id.xy) >= frame.viewport.xy)) {
        return;
    }
    let pix = vec2<i32>(id.xy);
    let moving = visible_motion(pix, textureLoad(opaque_depth, pix, 0), textureLoad(water_surface, pix, 0));
    // Das Wasser schreibt dieselbe Zahl in beide Quellen (`water.wgsl`): Multipliziert zählte sie doppelt.
    let trust = min(textureLoad(image_color, pix, 0).a, 1.0 - moving.reactive);
    textureStore(motion_out, pix, vec4<f32>(moving.motion, 0.0, 0.0));
    textureStore(reactive_out, pix, vec4<f32>(1.0 - trust, 0.0, 0.0, 0.0));
}
