// Oberfläche von egui auf ein sRGB-Ziel. Farben kommen in Gamma-Werten, mit Alpha
// vormultipliziert.

struct Out {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
}

// Größe des Bilds in logischen Pixeln.
@group(0) @binding(0) var<uniform> screen: vec4f;
@group(0) @binding(1) var image: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;

@vertex
fn vs_main(@location(0) at: vec2f, @location(1) uv: vec2f, @location(2) color: vec4f) -> Out {
    return Out(vec4f(at / screen.xy * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), uv, color);
}

fn linear(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c < vec3f(0.04045));
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4f {
    let c = in.color * textureSampleLevel(image, smooth_sampler, in.uv, 0.0);
    // egui rechnet mit Mischen in Gamma-Werten, das Ziel mischt linear: Ein Glas mit 80 %
    // Deckkraft wäre über heller Landschaft grau. So deckt es wie gedacht.
    return vec4f(linear(c.rgb), 1.0 - pow(1.0 - c.a, 2.2));
}
