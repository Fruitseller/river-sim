// Periodische Wellenkacheln, jedes Bild neu: vier Stufen (Schichten) mit je
// `WAVES` ebenen Wellen, deren Wellenvektoren auf der Kachel aufgehen. Kanäle:
// xy Steigung, z Kamm (Stauchung der Fläche, + am Kamm, − im Tal), w |Steigung|².
// Die Mip-Kette mittelt alle vier; aus w minus |Mittel|² folgt die
// Steigungsvarianz, die unter dem Pixel verschwindet (LEAN), sie wird in
// water.wgsl zur Rauheit des Glanzes.
//
// Kämme sind spitz, Täler flach: Jede Welle schiebt das Wasser waagrecht zu ihrem
// Kamm hin (Gerstner). Gesucht ist, was an einem festen Ort steht, also wird der
// Versatz einmal zurückgerechnet. Wo er die Fläche staucht, bricht die Welle.
#import "common/frame.wgsl"

const LAYERS: u32 = 4u;
const WAVES: u32 = 40u;
const CHOP: f32 = 1.9;       // Versatz zum Kamm, 1 = Gerstner
const TILE: u32 = 256u;

@group(3) @binding(0) var<storage, read> waves: array<vec4<f32>>;  // kx, kz, Amplitude, Phase
@group(3) @binding(1) var src: texture_2d_array<f32>;
@group(3) @binding(2) var dst: texture_storage_2d_array<rgba16float, write>;
@group(3) @binding(3) var<storage, read> tile_size: array<vec4<f32>>;  // x Kantenlänge (Welt)

@compute @workgroup_size(8, 8)
fn cs_waves(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = (vec2<f32>(id.xy) + 0.5) / f32(TILE) * tile_size[id.z].x;
    var shift = vec2<f32>(0.0);
    for (var i = 0u; i < WAVES; i++) {
        let w = waves[id.z * WAVES + i];
        let k = length(w.xy);
        // Tiefwasser-Dispersion mit Schwere 1: eine Welle von 1 Einheit läuft 0,4/s.
        shift += w.xy * (w.z / k * cos(dot(w.xy, x) - sqrt(k) * frame.time.x + w.w));
    }
    let at = x - CHOP * shift;
    var slope = vec2<f32>(0.0);
    var crest = 0.0;
    for (var i = 0u; i < WAVES; i++) {
        let w = waves[id.z * WAVES + i];
        let k = length(w.xy);
        let phase = dot(w.xy, at) - sqrt(k) * frame.time.x + w.w;
        crest += k * w.z * sin(phase);
        slope += w.xy * (w.z * cos(phase));
    }
    slope /= max(1.0 - CHOP * crest, 0.45);
    textureStore(dst, id.xy, id.z, vec4<f32>(slope, crest, dot(slope, slope)));
}

@compute @workgroup_size(8, 8)
fn cs_mip(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = vec2<i32>(id.xy) * 2;
    let l = i32(id.z);
    let s = textureLoad(src, c, l, 0) + textureLoad(src, c + vec2<i32>(1, 0), l, 0)
        + textureLoad(src, c + vec2<i32>(0, 1), l, 0) + textureLoad(src, c + vec2<i32>(1, 1), l, 0);
    textureStore(dst, id.xy, id.z, 0.25 * s);
}
