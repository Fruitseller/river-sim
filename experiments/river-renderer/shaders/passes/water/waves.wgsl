// Periodische Wellenkacheln, jedes Bild neu: drei Stufen (Schichten) mit je
// `WAVES` ebenen Wellen, deren Wellenvektoren auf der Kachel aufgehen. Kanäle:
// xy Steigung, z Höhe, w |Steigung|². Die Mip-Kette mittelt alle vier; aus w
// minus |Mittel|² folgt die Steigungsvarianz, die unter dem Pixel verschwindet
// (LEAN), sie wird in water.wgsl zur Rauheit des Glanzes.
#import "common/frame.wgsl"

const LAYERS: u32 = 3u;
const WAVES: u32 = 56u;
const TILE: u32 = 256u;

@group(3) @binding(0) var<storage, read> waves: array<vec4<f32>>;  // kx, kz, Amplitude, Phase
@group(3) @binding(1) var src: texture_2d_array<f32>;
@group(3) @binding(2) var dst: texture_storage_2d_array<rgba16float, write>;
@group(3) @binding(3) var<storage, read> tile_size: array<vec4<f32>>;  // x Kantenlänge (Welt)

@compute @workgroup_size(8, 8)
fn cs_waves(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = (vec2<f32>(id.xy) + 0.5) / f32(TILE) * tile_size[id.z].x;
    var slope = vec2<f32>(0.0);
    var h = 0.0;
    for (var i = 0u; i < WAVES; i++) {
        let w = waves[id.z * WAVES + i];
        // Tiefwasser-Dispersion mit Schwere 1: eine Welle von 1 Einheit läuft 0,4/s.
        let phase = dot(w.xy, x) - sqrt(length(w.xy)) * frame.time.x + w.w;
        h += w.z * sin(phase);
        slope += w.xy * (w.z * cos(phase));
    }
    textureStore(dst, id.xy, id.z, vec4<f32>(slope, h, dot(slope, slope)));
}

@compute @workgroup_size(8, 8)
fn cs_mip(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = vec2<i32>(id.xy) * 2;
    let l = i32(id.z);
    let s = textureLoad(src, c, l, 0) + textureLoad(src, c + vec2<i32>(1, 0), l, 0)
        + textureLoad(src, c + vec2<i32>(0, 1), l, 0) + textureLoad(src, c + vec2<i32>(1, 1), l, 0);
    textureStore(dst, id.xy, id.z, 0.25 * s);
}
