// Grundhelligkeit für die lokale Belichtung: ein Führungsfilter (He, Sun, Tang
// 2010) über log2 der Leuchtdichte in 1/8 der Auflösung. Er mittelt über Flächen,
// nicht über Schattengrenzen und Bergkanten: dort bleiben keine hellen Säume.
// Ablauf: Verkleinern → Mittel und Varianz → Koeffizienten a, b → Mitteln.
#import "common/frame.wgsl"

@group(3) @binding(0) var src: texture_2d<f32>;
@group(3) @binding(1) var dst: texture_storage_2d<rg32float, write>;

// Schwelle der Varianz (Blendenstufen²): darunter Fläche, darüber Kante.
const EDGE: f32 = 0.35;

fn radius(size: vec2<f32>) -> i32 {
    // Rund 4 % der Bildhöhe, unabhängig von der Auflösung.
    return max(i32(round(0.04 * size.y)), 2);
}

@compute @workgroup_size(8, 8)
fn cs_down(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    if (any(id.xy >= size)) {
        return;
    }
    let full = vec2<f32>(textureDimensions(src));
    var m = vec2<f32>(0.0);
    for (var k = 0; k < 16; k++) {
        let o = (vec2<f32>(f32(k % 4), f32(k / 4)) + 0.5) / 4.0;
        let c = textureSampleLevel(src, samp_linear, (vec2<f32>(id.xy) + o) / vec2<f32>(size), 0.0).rgb;
        let l = clamp(log2(max(dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)), 1e-5)), -12.0, 6.0);
        m += vec2<f32>(l, l * l) / 16.0;
    }
    textureStore(dst, id.xy, vec4<f32>(m, 0.0, 0.0));
}

fn blur(id: vec2<u32>, along: vec2<i32>) -> vec2<f32> {
    let size = vec2<i32>(textureDimensions(src));
    let r = radius(vec2<f32>(size));
    var sum = vec2<f32>(0.0);
    var weight = 0.0;
    for (var k = -r; k <= r; k++) {
        let w = 1.0 - abs(f32(k)) / f32(r + 1);
        sum += w * textureLoad(src, clamp(vec2<i32>(id) + along * k, vec2<i32>(0), size - 1), 0).rg;
        weight += w;
    }
    return sum / weight;
}

@compute @workgroup_size(8, 8)
fn cs_blur_x(@builtin(global_invocation_id) id: vec3<u32>) {
    if (all(id.xy < textureDimensions(dst))) {
        textureStore(dst, id.xy, vec4<f32>(blur(id.xy, vec2<i32>(1, 0)), 0.0, 0.0));
    }
}

@compute @workgroup_size(8, 8)
fn cs_coefficients(@builtin(global_invocation_id) id: vec3<u32>) {
    if (all(id.xy < textureDimensions(dst))) {
        let m = blur(id.xy, vec2<i32>(0, 1));
        let variance = max(m.y - m.x * m.x, 0.0);
        let a = variance / (variance + EDGE);
        textureStore(dst, id.xy, vec4<f32>(a, m.x * (1.0 - a), 0.0, 0.0));
    }
}

@compute @workgroup_size(8, 8)
fn cs_blur_y(@builtin(global_invocation_id) id: vec3<u32>) {
    if (all(id.xy < textureDimensions(dst))) {
        textureStore(dst, id.xy, vec4<f32>(blur(id.xy, vec2<i32>(0, 1)), 0.0, 0.0));
    }
}
