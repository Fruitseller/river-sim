// Härtetest: ungefiltertes Schachbrett-Rauschen (Zellen 0,02 Welt) auf dem Gelände.
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"

@fragment
fn fs_main(in: FullscreenOut) -> @location(0) vec4<f32> {
    let s = gbuffer_load(vec2<i32>(in.pos.xy));
    if (s.class_id != CLASS_TERRAIN) {
        return vec4<f32>(1.0);
    }
    let q = vec2<u32>(vec2<i32>(floor(s.world.xz / 0.02)) + 100000);
    var h = q.x * 1597334677u ^ q.y * 3812015801u;
    h = (h ^ (h >> 15u)) * 2246822519u;
    h ^= h >> 13u;
    return vec4<f32>(vec3<f32>(mix(0.35, 1.65, f32(h & 1023u) / 1023.0)), 1.0);
}
