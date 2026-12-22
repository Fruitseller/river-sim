// Mips (2×2-Mittel): Weltstufe des Reliefs und `surface_top`.
@group(3) @binding(0) var src: texture_2d<f32>;
@group(3) @binding(1) var dst16: texture_storage_2d<rgba16float, write>;
@group(3) @binding(2) var dst8: texture_storage_2d<rgba8unorm, write>;
@group(3) @binding(3) var dst32: texture_storage_2d<r32float, write>;
@group(3) @binding(4) var dst8s: texture_storage_2d<rgba8snorm, write>;

fn mean(id: vec2<u32>) -> vec4<f32> {
    let c = vec2<i32>(id) * 2;
    return 0.25 * (textureLoad(src, c, 0) + textureLoad(src, c + vec2<i32>(1, 0), 0)
        + textureLoad(src, c + vec2<i32>(0, 1), 0) + textureLoad(src, c + vec2<i32>(1, 1), 0));
}

@compute @workgroup_size(8, 8)
fn cs_mip16(@builtin(global_invocation_id) id: vec3<u32>) {
    if (all(id.xy < textureDimensions(dst16))) {
        textureStore(dst16, id.xy, mean(id.xy));
    }
}

@compute @workgroup_size(8, 8)
fn cs_mip8(@builtin(global_invocation_id) id: vec3<u32>) {
    if (all(id.xy < textureDimensions(dst8))) {
        textureStore(dst8, id.xy, mean(id.xy));
    }
}

@compute @workgroup_size(8, 8)
fn cs_mip8s(@builtin(global_invocation_id) id: vec3<u32>) {
    if (all(id.xy < textureDimensions(dst8s))) {
        textureStore(dst8s, id.xy, mean(id.xy));
    }
}

@compute @workgroup_size(8, 8)
fn cs_mip32(@builtin(global_invocation_id) id: vec3<u32>) {
    if (all(id.xy < textureDimensions(dst32))) {
        textureStore(dst32, id.xy, mean(id.xy));
    }
}
