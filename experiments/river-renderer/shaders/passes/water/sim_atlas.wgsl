// Kachelatlas der Strömungssimulation (Gegenstück `Atlas` in renderer/src/passes/water/sim.rs):
// nur Kacheln mit Wasser belegen Speicher, je 16² Zellen und ein Texel Rand mit den Werten der
// Nachbarn, damit bilinear lesen über die Kante stimmt. `index` ist die Textur `sim_index`: je
// Kachel der Welt ihre Nummer + 1, 0 = keine.
#import "common/frame.wgsl"

const ATLAS_COLUMNS: u32 = 128u;
const ATLAS_EDGE: u32 = 18u;

// Erstes eigenes Texel der Kachel `k`.
fn atlas_corner(k: u32) -> vec2<i32> {
    return vec2<i32>(vec2<u32>(k % ATLAS_COLUMNS, k / ATLAS_COLUMNS) * ATLAS_EDGE + 1u);
}

// Nummer + 1 der Kachel an dieser Stelle des Weltrasters.
fn atlas_slot(index: texture_2d<u32>, cell: vec2<i32>) -> u32 {
    let n = vec2<i32>(textureDimensions(index));
    if (any(cell < vec2<i32>(0)) || any(cell >= n)) {
        return 0u;
    }
    return textureLoad(index, cell, 0).r;
}

// Wie `textureSampleLevel` über das ganze Weltquadrat; ohne Kachel 0.
fn atlas_sample(index: texture_2d<u32>, tex: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    let cell = uv * f32(textureDimensions(index).x);
    let k = atlas_slot(index, vec2<i32>(floor(cell)));
    if (k == 0u) {
        return vec4<f32>(0.0);
    }
    let p = vec2<f32>(atlas_corner(k - 1u)) + fract(cell) * 16.0;
    return textureSampleLevel(tex, samp_linear, p / vec2<f32>(textureDimensions(tex)), 0.0);
}

// Wie `textureLoad` im Raster der ganzen Welt.
fn atlas_load(index: texture_2d<u32>, tex: texture_2d<f32>, texel: vec2<i32>) -> vec4<f32> {
    let k = atlas_slot(index, texel >> vec2<u32>(4u));
    if (k == 0u) {
        return vec4<f32>(0.0);
    }
    return textureLoad(tex, atlas_corner(k - 1u) + (texel & vec2<i32>(15)), 0);
}
