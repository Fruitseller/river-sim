// Gruppe 1: Feld-Texturen der Szene, texelgenau n×n wie das Sim-Gitter
// (Zelle (i, j) = Texel (i, j), Zeile j). Spiegel von `SceneFields`.
#import "common/frame.wgsl"

@group(1) @binding(0) var field_heights: texture_2d<f32>;  // Sim-Höhe (R32F)
@group(1) @binding(1) var field_color: texture_2d<f32>;    // RGB Makrofarbe linear, A Sandgewicht

fn grid_n() -> i32 {
    return i32(frame.world.w);
}

fn clamp_cell(c: vec2<i32>) -> vec2<i32> {
    return clamp(c, vec2<i32>(0), vec2<i32>(grid_n() - 1));
}

fn sim_height(c: vec2<i32>) -> f32 {
    return textureLoad(field_heights, clamp_cell(c), 0).r;
}

// Weltpunkt der Zelle (i, j): Manifest-Zuordnung, Y = Höhe × height_scale.
fn cell_world(c: vec2<i32>) -> vec3<f32> {
    let xz = frame.grid.xy + vec2<f32>(c) * frame.world.z;
    return vec3<f32>(xz.x, sim_height(c) * frame.world.x, xz.y);
}

// Welt-xz → Texturkoordinate, texelzentriert wie Godots `grid_uv`.
fn grid_uv(xz: vec2<f32>) -> vec2<f32> {
    let n = f32(grid_n());
    return ((xz - frame.grid.xy) / frame.world.z + 0.5) / n;
}

// Geländenormale aus zentralen Differenzen (Welt-Einheiten).
fn terrain_normal(c: vec2<i32>) -> vec3<f32> {
    let hs = frame.world.x;
    let dx = (sim_height(c + vec2<i32>(1, 0)) - sim_height(c - vec2<i32>(1, 0))) * hs;
    let dz = (sim_height(c + vec2<i32>(0, 1)) - sim_height(c - vec2<i32>(0, 1))) * hs;
    return normalize(vec3<f32>(-dx, 2.0 * frame.world.z, -dz));
}
