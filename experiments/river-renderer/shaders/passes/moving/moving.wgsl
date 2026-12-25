// Bewegung je Pixel in interner Auflösung, für MetalFX: dieselben Quellen, aus denen `taa.wgsl` sie
// je Ausgabepixel liest.
#import "passes/taa/motion.wgsl"

@group(3) @binding(0) var opaque_depth: texture_depth_2d;   // vor `forward`
@group(3) @binding(1) var water_surface: texture_2d<f32>;
@group(3) @binding(2) var motion_out: texture_storage_2d<rg16float, write>;

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(vec2<f32>(id.xy) >= frame.viewport.xy)) {
        return;
    }
    let pix = vec2<i32>(id.xy);
    let moving = visible_motion(pix, textureLoad(opaque_depth, pix, 0), textureLoad(water_surface, pix, 0));
    textureStore(motion_out, pix, vec4<f32>(moving.motion, 0.0, 0.0));
}
