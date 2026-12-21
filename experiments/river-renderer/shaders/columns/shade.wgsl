// Bild: Material × Atlas-Licht, Wasser mit verfolgter Brechung und Spiegelung,
// Luft mit Schatten der Lichtsäulen.
#import "material.wgsl"
#import "light.wgsl"
#import "sky.wgsl"
#import "surface_light.wgsl"
#import "water.wgsl"
#import "air.wgsl"
#import "canopy_shade.wgsl"

@bind var ghit: texture_2d<f32>;
@bind var leaves: texture_2d<f32>;
@bind var leaves_t: texture_2d<f32>;
@bind var out_leaves: texture_storage_2d<rgba16float, write>;
@bind var out_leaves_t: texture_storage_2d<r32float, write>;
@bind var out_hdr: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn canopy_view(@builtin(global_invocation_id) g: vec3u) {
    if (any(vec2f(g.xy) >= F.size)) { return; }
    let h = textureLoad(ghit, g.xy, 0);
    let rd = camera_ray(vec2f(g.xy) + 0.5 + F.jitter);
    let far = select(1e4, h.x, h.y > 0.5);
    let l = canopy(F.pos, rd, 0.0, far, F.pixel, ign(vec2f(g.xy), F.index + 17u));
    textureStore(out_leaves, g.xy, vec4f(l.c, l.tr));
    textureStore(out_leaves_t, g.xy, vec4f(l.t));
}

@compute @workgroup_size(8, 8)
fn shade(@builtin(global_invocation_id) g: vec3u) {
    if (any(vec2f(g.xy) >= F.size)) { return; }
    let h = textureLoad(ghit, g.xy, 0);
    let rd = camera_ray(vec2f(g.xy) + 0.5 + F.jitter);
    var c = vec3f(0.0);
    var far = h.x;
    let lv = textureLoad(leaves, g.xy, 0);
    if (lv.a <= 0.0) {
        far = textureLoad(leaves_t, g.xy, 0).x;
    } else if (h.y < 0.5) {
        c = sky(rd, 0.0) + sun_disc(rd);
        far = 1e6;
    } else if (h.y != 2.0) {
        c = shade_bed(F.pos + rd * h.x, rd, F.pixel * h.x, 0.0, vec3f(0.0), h.y == 3.0);
    } else {
        c = shade_water(F.pos + rd * h.x, rd, h.x);
    }
    if (lv.a < 1.0) {
        c = c * lv.a + lv.rgb;
        far = mix(textureLoad(leaves_t, g.xy, 0).x, far, lv.a);
    }
    let jit = ign(vec2f(g.xy), F.index);
    let up = sky(vec3f(0.0, 1.0, 0.0), 6.0);
    let cl = clouds(F.pos, rd, far, jit, up * 1.6, up * 0.5 + vec3f(0.02, 0.03, 0.035), sun_e());
    c = through_air(c, F.pos, rd, far, jit);
    if (cl.tr < 1.0) {
        // Die Wolke steht vor dem Rest: ihre eigene Luftstrecke, dann überblenden.
        let front = through_air(cl.c / (1.0 - cl.tr), F.pos, rd, cl.t, jit);
        c = mix(front, c, cl.tr);
        far = mix(cl.t, far, cl.tr);
    }
    textureStore(out_hdr, g.xy, vec4f(c, min(far, 6e4)));
}
