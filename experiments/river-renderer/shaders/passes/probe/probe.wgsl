// Prüfwerte je internem Pixel: Bewegung (uv), Abstand entlang der Blickachse
// (0 = Himmel), Klasse (16 = Forward-Fläche).
#import "passes/taa/motion.wgsl"

@group(3) @binding(0) var<storage, read_write> probe: array<vec4<f32>>;
@group(3) @binding(1) var opaque_depth: texture_depth_2d;
@group(3) @binding(2) var water_surface: texture_2d<f32>;

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<u32>(frame.viewport.xy);
    if (any(id.xy >= size)) {
        return;
    }
    let pix = vec2<i32>(id.xy);
    let depth = depth_at(pix);
    let moving = visible_motion(pix, textureLoad(opaque_depth, pix, 0), textureLoad(water_surface, pix, 0));
    let z = select(0.0, -(frame.view * vec4<f32>(world_at(pix), 1.0)).z, depth > 0.0);
    let class_id = select(textureLoad(gb_id, pix, 0).r >> 28u, 16u, moving.forward);
    probe[id.y * size.x + id.x] = vec4<f32>(moving.motion, z, f32(class_id));
}
