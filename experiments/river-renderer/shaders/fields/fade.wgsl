// Ein Feld zwischen zwei Weltständen, s. renderer/src/fields/fade.rs.
struct Fade {
    k: f32,         // 0 voriger … 1 nächster Stand
    first: u32,     // erste Zeile des Streifens
    a: f32,
    b: f32,
}

@group(3) @binding(0) var<uniform> fade: Fade;
@group(3) @binding(1) var prev: texture_2d<f32>;
@group(3) @binding(2) var next: texture_2d<f32>;
@group(3) @binding(3) var half_out: texture_storage_2d<rgba16float, write>;
@group(3) @binding(4) var unorm_out: texture_storage_2d<rgba8unorm, write>;

fn mixed(at: vec2<u32>) -> vec4<f32> {
    return mix(textureLoad(prev, at, 0), textureLoad(next, at, 0), fade.k);
}

@compute @workgroup_size(8, 8)
fn cs_half(@builtin(global_invocation_id) id: vec3<u32>) {
    let at = id.xy + vec2<u32>(0u, fade.first);
    textureStore(half_out, at, mixed(at));
}

@compute @workgroup_size(8, 8)
fn cs_unorm(@builtin(global_invocation_id) id: vec3<u32>) {
    let at = id.xy + vec2<u32>(0u, fade.first);
    textureStore(unorm_out, at, mixed(at));
}
