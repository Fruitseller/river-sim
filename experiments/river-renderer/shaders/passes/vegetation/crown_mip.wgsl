// Mip-Stufe des Kronenfelds: Höhen und Dichte nach Deckung gewichtet.
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn cs_mip(@builtin(global_invocation_id) id: vec3<u32>) {
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        let c = textureLoad(src, vec2<i32>(id.xy) * 2 + vec2<i32>(k & 1, k >> 1u), 0);
        sum += vec4<f32>(c.rgb * c.a, c.a);
    }
    textureStore(dst, id.xy, vec4<f32>(sum.rgb / max(sum.a, 1e-4), sum.a * 0.25));
}
