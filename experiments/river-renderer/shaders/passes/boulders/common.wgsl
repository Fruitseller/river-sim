// Gemeinsame Typen der Blöcke. Gesetzt in fields/relief/boulders.wgsl, Meshes aus
// dem Crate `lithos` (renderer/src/passes/boulders/library.rs).
#import "common/frame.wgsl"
#import "common/lift.wgsl"
#import "generated/lithos.wgsl"

struct Boulder {
    pos: vec3<f32>,
    scale: f32,
    normal: u32,
    mesh: u32,
    tone: u32,      // √Albedo rgb8
    level: f32,     // Wasserspiegel, der den Stein nässt (Welt-Y), sonst weit darunter
}

// Ort und Größe im Übergang aus dem vorigen Stand `was`. Was es dort nicht gab, hat Größe null und
// wächst aus dem Boden, was jetzt fehlt, umgekehrt.
fn boulder_place(b: Boulder, was: Boulder, t: f32) -> vec4<f32> {
    return mix(vec4<f32>(was.pos, was.scale), vec4<f32>(b.pos, b.scale), t);
}

// Je Mesh × Stufe: Entpacken und fester Teil des Zeichenaufrufs.
struct Mesh {
    center: vec4<f32>,
    extent: vec4<f32>,
    index_count: u32,
    first_index: u32,
    base_vertex: i32,
    pad: u32,
}
