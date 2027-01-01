// Wie viel Licht der Fläche im Bergschatten fehlt, in Blenden (≤ 0), für die lokale
// Belichtung: grob aus den Lichtfeldern gerechnet und mit einem Führungsfilter (He,
// Sun, Tang 2010) an die Kanten des Bilds gelegt. Geführt wird nach log2 der
// Leuchtdichte, in 1/10 der Auflösung: an Schattengrenzen und Bergkanten bleiben
// keine hellen Säume. Ablauf: Verkleinern → Mittel → Koeffizienten a, b → Mitteln.
#import "common/gbuffer_read.wgsl"
#import "common/light.wgsl"

@group(3) @binding(0) var src: texture_2d<f32>;
@group(3) @binding(1) var dst: texture_storage_2d<rgba32float, write>;

// Schwelle der Varianz (Blendenstufen²): darunter Fläche, darüber Kante.
const EDGE: f32 = 0.15;
const LUMA = vec3<f32>(0.2126, 0.7152, 0.0722);

fn radius(size: vec2<f32>) -> i32 {
    // Rund 4 % der Bildhöhe, unabhängig von der Auflösung.
    return max(i32(round(0.04 * size.y)), 2);
}

// Licht auf den Boden an `uv` gegen freie Fläche in der Sonne. Nur der Berg zählt:
// Wolken- und Baumschatten sollen als Schatten stehen bleiben.
fn missing_light(uv: vec2<f32>) -> f32 {
    let pix = min(vec2<i32>(uv * frame.viewport.xy), vec2<i32>(frame.viewport.xy) - 1);
    if (depth_at(pix) <= 0.0) {
        return 0.0;
    }
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let p = world_at(pix) + 0.15 * up;
    let sun = sun_light(p.y) * frame.sun_dir.y;
    let here = sun * ground_sun_visibility(p, up) + terrain_sky_light(p, up) + terrain_bounce_light(p, up);
    // Unter der Decke eines Schauers nimmt nicht der Berg das Licht.
    return min(log2(max(dot(here, LUMA), 1e-4) / dot(sun + sky_irradiance(up), LUMA)), 0.0) * shower_sun(p);
}

@compute @workgroup_size(8, 8)
fn cs_down(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    if (any(id.xy >= size)) {
        return;
    }
    // x, y Führung und ihr Quadrat, z fehlendes Licht, w beider Produkt.
    var m = vec4<f32>(0.0);
    // Auf einer langsamen GPU (`frame.camera.w` über 1) genügt dafür eine Probe statt vier, geglättet wird ohnehin.
    var dark = 0.0;
    for (var q = 0; q < 4; q++) {
        let corner = vec2<f32>(f32(q % 2), f32(q / 2)) * 0.5;
        var l = vec2<f32>(0.0);
        for (var k = 0; k < 4; k++) {
            let o = corner + (vec2<f32>(f32(k % 2), f32(k / 2)) + 0.5) * 0.25;
            let c = textureSampleLevel(src, samp_linear, (vec2<f32>(id.xy) + o) / vec2<f32>(size), 0.0).rgb;
            let v = clamp(log2(max(dot(c, LUMA), 1e-5)), -12.0, 6.0);
            l += vec2<f32>(v, v * v) * 0.25;
        }
        if (q == 0 || frame.camera.w <= 1.0) {
            dark = missing_light((vec2<f32>(id.xy) + select(corner + 0.25, vec2<f32>(0.5), frame.camera.w > 1.0)) / vec2<f32>(size));
        }
        m += vec4<f32>(l, dark, l.x * dark) * 0.25;
    }
    textureStore(dst, id.xy, m);
}

fn blur(id: vec2<u32>, along: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(src));
    let r = radius(vec2<f32>(size));
    var sum = vec4<f32>(0.0);
    var weight = 0.0;
    for (var k = -r; k <= r; k++) {
        let w = 1.0 - abs(f32(k)) / f32(r + 1);
        sum += w * textureLoad(src, clamp(vec2<i32>(id) + along * k, vec2<i32>(0), size - 1), 0);
        weight += w;
    }
    return sum / weight;
}

@compute @workgroup_size(8, 8)
fn cs_blur_x(@builtin(global_invocation_id) id: vec3<u32>) {
    if (all(id.xy < textureDimensions(dst))) {
        textureStore(dst, id.xy, blur(id.xy, vec2<i32>(1, 0)));
    }
}

@compute @workgroup_size(8, 8)
fn cs_coefficients(@builtin(global_invocation_id) id: vec3<u32>) {
    if (all(id.xy < textureDimensions(dst))) {
        let m = blur(id.xy, vec2<i32>(0, 1));
        let a = max(m.w - m.x * m.z, 0.0) / (max(m.y - m.x * m.x, 0.0) + EDGE);
        textureStore(dst, id.xy, vec4<f32>(a, m.z - a * m.x, 0.0, 0.0));
    }
}

@compute @workgroup_size(8, 8)
fn cs_blur_y(@builtin(global_invocation_id) id: vec3<u32>) {
    if (all(id.xy < textureDimensions(dst))) {
        textureStore(dst, id.xy, blur(id.xy, vec2<i32>(0, 1)));
    }
}
