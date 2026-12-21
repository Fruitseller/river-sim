#import "material.wgsl"
@bind var out_albedo: texture_storage_2d<rgba16float, write>;

// Mittlere Albedo je Atlas-Texel: für Mehrfachlicht und Spiegelbilder.
@compute @workgroup_size(8, 8)
fn albedo_bake(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_albedo));
    let n = bed_normal(uv, 1.0);
    let xz = from_uv(uv);
    let m = material(vec3f(xz.x, bed_h(uv, 1.0), xz.y), uv, 2.0, n);
    textureStore(out_albedo, g.xy, vec4f(m.albedo, m.rough));
}
