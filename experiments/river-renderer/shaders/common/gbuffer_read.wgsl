// Gruppe 2: Bild lesen (alle Stufen nach `geometry`). Was hinter Tiefe und
// Farbe liegt, hängt an der Stufe (`Targets::read_*`):
//   light, air  Tiefe des Bilds,          scene_color
//   forward     Kopie ohne Forward-Wasser, scene_color (beleuchtet, ohne Wasser)
//   post        Tiefe des Bilds,          HDR intern (`read_hdr`) bzw. fertiges HDR in
//                                         AUSGABEGRÖSSE (`read_post`, Tonemapping)
#import "common/frame.wgsl"
#import "common/octa.wgsl"
#import "generated/classes.wgsl"

@group(2) @binding(0) var gb_albedo: texture_2d<f32>;
@group(2) @binding(1) var gb_normal: texture_2d<f32>;
@group(2) @binding(2) var gb_id: texture_2d<u32>;
@group(2) @binding(3) var gb_motion: texture_2d<f32>;
@group(2) @binding(4) var image_depth: texture_depth_2d;
@group(2) @binding(5) var image_color: texture_2d<f32>;

struct Surface {
    albedo: vec3<f32>,
    roughness: f32,
    normal: vec3<f32>,
    class_id: u32,     // CLASS_*, CLASS_NONE = Himmel
    flags: u32,
    instance: u32,
    depth: f32,        // Reverse-Z, 0 = nichts getroffen
    world: vec3<f32>,
}

fn pixel_uv(pix: vec2<i32>) -> vec2<f32> {
    return (vec2<f32>(pix) + 0.5) * frame.viewport.zw;
}

fn depth_at(pix: vec2<i32>) -> f32 {
    return textureLoad(image_depth, pix, 0);
}

fn world_at(pix: vec2<i32>) -> vec3<f32> {
    return world_from_depth(pixel_uv(pix), depth_at(pix));
}

fn color_at(pix: vec2<i32>) -> vec3<f32> {
    return textureLoad(image_color, pix, 0).rgb;
}

fn gbuffer_load(pix: vec2<i32>) -> Surface {
    let a = textureLoad(gb_albedo, pix, 0);
    let id = textureLoad(gb_id, pix, 0).r;
    var s: Surface;
    s.albedo = a.rgb;
    s.roughness = a.a;
    s.normal = octa_decode(textureLoad(gb_normal, pix, 0).rg);
    s.class_id = id >> 28u;
    s.flags = (id >> 24u) & 15u;
    s.instance = id & 0xffffffu;
    s.depth = depth_at(pix);
    s.world = world_from_depth(pixel_uv(pix), s.depth);
    return s;
}

// Himmelslicht, das durch die eigene Krone ankommt, 0…1: `vegetation` legt es in
// die Bits 16–23 der Instanz, alle anderen Klassen haben 1. Gehört auf Himmel und
// Abpraller, nicht auf die Sonne.
fn surface_ao(s: Surface) -> f32 {
    return select(1.0, f32((s.instance >> 16u) & 255u) / 255.0, s.class_id == CLASS_VEGETATION);
}

// Bewegung uv(jetzt) − uv(Vorbild). Wo der G-Buffer nichts hat (Himmel, Meer
// über leerem Grund), nur aus der Kamerabewegung.
fn motion_at(pix: vec2<i32>) -> vec2<f32> {
    if (textureLoad(gb_id, pix, 0).r >> 28u == CLASS_NONE) {
        if (depth_at(pix) == 0.0) {
            return motion_of_direction(view_ray(pixel_uv(pix)));
        }
        let p = world_at(pix);
        return motion_between(p, p);
    }
    return textureLoad(gb_motion, pix, 0).rg;
}
