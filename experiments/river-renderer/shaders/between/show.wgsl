// Zwischenbild-Betrieb (between/mod.rs): ein fertiges Bild auf die Fläche, und Tiefe und Bewegung in
// der festen Größe, für die der Interpolator gebaut ist.

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var depth_in: texture_depth_2d;
@group(0) @binding(2) var motion_in: texture_2d<f32>;

struct Corner {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vs_main(@builtin(vertex_index) k: u32) -> Corner {
    let uv = vec2f(f32((k << 1u) & 2u), f32(k & 2u));
    return Corner(vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), uv);
}

@fragment
fn fs_over(in: Corner) -> @location(0) vec4f {
    return vec4f(textureLoad(picture, vec2i(in.pos.xy), 0).rgb, 1.0);
}

struct Fitted {
    @location(0) motion: vec2f,
    @builtin(frag_depth) depth: f32,
}

// Der nächste Punkt, nie ein Mittel: Zwischen zwei Flächen gemischt gehörte die Tiefe zu keiner. Die Bewegung
// zählt in Bildbreiten und ändert sich mit der Größe nicht.
@fragment
fn fs_fit(in: Corner) -> Fitted {
    let at = vec2i(in.uv * vec2f(textureDimensions(motion_in)));
    return Fitted(textureLoad(motion_in, at, 0).rg, textureLoad(depth_in, at, 0));
}
