// Meeresfläche: Quadrat um die Kamera auf Meeresspiegel, größer als far:
// wie in Godot schneidet die ferne Clip-Ebene sie ab, der Horizont wird
// damit eine gerade Linie (ohne Rolle der Kamera waagerecht).
#import "common/frame.wgsl"
#import "common/gbuffer.wgsl"

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0),
    );
    let r = frame.camera.x * 2.0;
    let xz = frame.camera_pos.xz + corners[i] * r;
    return frame.view_proj * vec4<f32>(xz.x, frame.grid.w, xz.y, 1.0);
}

@fragment
fn fs_main() -> GBufferOut {
    return gbuffer_write(vec3<f32>(0.02, 0.07, 0.10), vec3<f32>(0.0, 1.0, 0.0), MAT_SEA);
}
