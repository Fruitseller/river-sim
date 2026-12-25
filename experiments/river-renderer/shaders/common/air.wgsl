// Luft zwischen Kamera und Fläche: ein Volumen im Kamerakegel (Froxel), je
// Bild einmal gerechnet (fields/light/air.wgsl), mit derselben Streuung wie der
// Himmel und derselben Schattenhöhen-Klammer wie der Boden. Jede Fläche nimmt
// ihre Luft hier mit, opak im Licht-Pass, Wasser in seinem eigenen.
//
//   apply_air(farbe, welt)                 farbe · Durchlass + Streulicht
//   apply_air_weighted(farbe, welt, w)     Streulicht nur zum Anteil w, wenn der
//                                          Rest der Farbe (gebrochener Grund aus
//                                          `scene_color`) seine Luft schon trägt
//   apply_air_mirrored(farbe, spiegel, welt)  nur die Luft hinter dem Spiegel
#import "common/light_fields.wgsl"

@group(4) @binding(15) var air_scatter: texture_3d<f32>;
@group(4) @binding(16) var air_transmit: texture_3d<f32>;

const AIR_FAR: f32 = 1000.0;
const AIR_SPLIT: f32 = 0.78;     // Anteil der Scheiben, der über der Insel liegt

// Abstände (Beginn der Insel, Ende der Insel): dazwischen liegen die Scheiben dicht.
fn air_range() -> vec2<f32> {
    let lo = vec3<f32>(frame.field_rect.x, frame.grid.w - 0.5, frame.field_rect.y);
    let hi = lo + vec3<f32>(frame.field_rect.w, 18.0, frame.field_rect.w);
    let cam = frame.camera_pos.xyz;
    let near = max(distance(cam, clamp(cam, lo, hi)), 1.5);
    let corner = max(abs(cam - lo), abs(cam - hi));
    return vec2<f32>(near, min(max(length(corner), near * 1.5), AIR_FAR * 0.6));
}

// Abstand der Scheibe s (0…1) und Umkehrung.
fn air_distance(s: f32, r: vec2<f32>) -> f32 {
    if (s <= AIR_SPLIT) {
        return r.x * pow(r.y / r.x, s / AIR_SPLIT);
    }
    return r.y * pow(AIR_FAR / r.y, (s - AIR_SPLIT) / (1.0 - AIR_SPLIT));
}

fn air_slice(d: f32, r: vec2<f32>) -> f32 {
    if (d <= r.y) {
        return AIR_SPLIT * log(max(d, r.x) / r.x) / log(r.y / r.x);
    }
    return AIR_SPLIT + (1.0 - AIR_SPLIT) * log(min(d, AIR_FAR) / r.y) / log(AIR_FAR / r.y);
}

struct Air {
    transmit: vec3<f32>,
    scatter: vec3<f32>,
}

fn air_between(world: vec3<f32>) -> Air {
    if (!sw_on(SW_AIR_AP)) {
        return Air(vec3<f32>(1.0), vec3<f32>(0.0));
    }
    let clip = frame.view_proj * vec4<f32>(world, 1.0);
    let uv = clip.xy / max(clip.w, 1e-4) * vec2<f32>(0.5, -0.5) + 0.5;
    let r = air_range();
    let d = distance(world, frame.camera_pos.xyz);
    let n = f32(textureDimensions(air_scatter).z);
    let p = vec3<f32>(uv, (air_slice(d, r) * (n - 1.0) + 0.5) / n);
    let before = min(d / r.x, 1.0);
    let t = textureSampleLevel(air_transmit, samp_linear, p, 0.0).rgb;
    let s = textureSampleLevel(air_scatter, samp_linear, p, 0.0).rgb;
    return Air(mix(vec3<f32>(1.0), t, before), s * before);
}

// Luft auf dem Weg vom Spiegel (`near`) zum gespiegelten Ort: was der Blick auf `far` hinter der Entfernung des
// Spiegels noch durchquert. Beide Abgriffe liegen auf DIESEM Blick: Der Blick auf den Spiegel streut weniger, wenn die
// Sonne hinter dem Berg steht, und die Differenz der beiden zählte das als Dunst vor dem Berg.
fn apply_air_mirrored(color: vec3<f32>, near: vec3<f32>, far: vec3<f32>) -> vec3<f32> {
    let cam = frame.camera_pos.xyz;
    let a = air_between(mix(cam, far, min(distance(near, cam) / distance(far, cam), 1.0)));
    let b = air_between(far);
    let left = max(a.transmit, vec3<f32>(1e-3));
    return color * min(b.transmit / left, vec3<f32>(1.0)) + max(b.scatter - a.scatter, vec3<f32>(0.0)) / left;
}

fn apply_air_weighted(color: vec3<f32>, world: vec3<f32>, weight: f32) -> vec3<f32> {
    let a = air_between(world);
    return color * a.transmit + a.scatter * weight;
}

fn apply_air(color: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    return apply_air_weighted(color, world, 1.0);
}
