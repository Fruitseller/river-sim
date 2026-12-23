// Verschiebung des gezeigten Stands gegen das Gebackene. Wer Geometrie des Geländes
// ausgibt, addiert sie; wer mit einem Punkt des Bilds ein gebackenes Feld liest, zieht sie
// vorher ab. Rechenpässe der Felder rufen das hier NIE: Die Verschiebung stünde sonst nach
// dem nächsten Stand doppelt im Gelände.
//
// - V: Sim-Höhe jetzt minus die, aus der der Stand gerechnet ist (renderer/src/fields/lift.rs).
// - Rest: feine Form des vorigen Stands minus die neue (fields/rest.rs). Er klingt nach dem
//   Tausch mit der Uhr `frame.settle` ab, von 0 (alter Stand) nach 1 (kein Übergang).
#import "common/surface.wgsl"
#import "generated/opening.wgsl"

@group(1) @binding(11) var lift_field: texture_2d<f32>;
@group(1) @binding(13) var rest_field: texture_2d<f32>;   // x Rest, yz Gefälle
// Wie sich neue Flussbetten öffnen (scene/src/channel/opening.rs): x Beginn, y Dauer in Anteilen
// von `frame.settle.x`; (0, 1) = im Takt aller, so auch das eine Texel ohne neues Bett.
@group(1) @binding(15) var opening_field: texture_2d<f32>;
// So weit haben Striche den Boden seit der Übernahme dieses Stands bewegt (Welt-Y, Betrag).
@group(1) @binding(16) var stroke_field: texture_2d<f32>;

// Wie lift_at, aber nur V: für das Gelände, wenn es beide Stände selbst mischt.
fn lift_sim(xz: vec2<f32>) -> vec4<f32> {
    if (frame.settle.z == 0.0) {
        return vec4<f32>(0.0);
    }
    return textureSampleLevel(lift_field, samp_linear, sim_uv(xz), 0.0);
}

fn gliding() -> bool {
    return frame.settle.y < 1.0;
}

// Anteil, mit dem unter dem Pinsel sofort der eigene Stand gilt: Den Fels des neuen Bodens backt nur er.
fn struck_at(xz: vec2<f32>) -> f32 {
    if (frame.ambient.w == 0.0) {
        return 0.0;
    }
    return smoothstep(0.05, 0.60, textureSampleLevel(stroke_field, samp_linear, sim_uv(xz), 0.0).r);
}

// Fortschritt vom vorigen in diesen Stand der Sim an einem Ort, für alles, was beide mischt. x jetzt,
// y im vorigen Bild: 0 alter, 1 neuer Stand, nie später fertig als `frame.settle`. z Uhr minus Ankunft
// des Wassers (negativ: es kommt noch), w Anteil neues Flussbett (0: z gilt nicht).
fn settle_at(xz: vec2<f32>) -> vec4<f32> {
    if (!gliding()) {
        return vec4<f32>(1.0, 1.0, 1.0, 0.0);
    }
    let o = textureSampleLevel(opening_field, samp_linear, sim_uv(xz), 0.0).xy;
    let share = (1.0 - o.y) / (1.0 - OPENING_DURATION);
    // Durch den Rest geteilt, nicht durch die gerundete Dauer: am Ende steht genau 1.
    let p = clamp((frame.settle.xy - o.x) / min(o.y, 1.0 - o.x), vec2<f32>(0.0), vec2<f32>(1.0));
    // Das Bett setzt weich ein und aus, ringsum bleibt der Gang der Uhr.
    let clock = p + share * (p * p * (3.0 - 2.0 * p) - p);
    return vec4<f32>(mix(clock, vec2<f32>(1.0), struck_at(xz)), frame.settle.x - o.x - 0.5 * o.y, share);
}

// Gefälle von `settle_at(xz).x`: gehört, mal Höhenunterschied der Stände, zur Normalen. Null, wo weder ein
// Bett aufgeht noch ein Strich war.
fn settle_slope(xz: vec2<f32>) -> vec2<f32> {
    if (settle_at(xz).w == 0.0 && struck_at(xz) == 0.0) {
        return vec2<f32>(0.0);
    }
    // Ohne neues Bett ist `opening` ein einziges Texel, das Raster der Striche steht immer.
    let e = frame.field_rect.w / f32(max(textureDimensions(opening_field).x, textureDimensions(stroke_field).x));
    return vec2<f32>(settle_at(xz + vec2<f32>(e, 0.0)).x - settle_at(xz - vec2<f32>(e, 0.0)).x,
        settle_at(xz + vec2<f32>(0.0, e)).x - settle_at(xz - vec2<f32>(0.0, e)).x) / (2.0 * e);
}

// x Verschiebung jetzt, y im vorigen Bild (Welt-Y), zw Gefälle d/dx, d/dz. Alles null,
// solange nichts verschoben ist (`frame.sun_dir.w` = Schranke des Betrags).
fn lift_at(xz: vec2<f32>) -> vec4<f32> {
    if (frame.sun_dir.w == 0.0) {
        return vec4<f32>(0.0);
    }
    let v = lift_sim(xz);
    if (!gliding()) {
        return v;
    }
    let r = textureSampleLevel(rest_field, samp_linear, sim_uv(xz), 0.0).xyz;
    let left = 1.0 - settle_at(xz).xy;
    return v + vec4<f32>(left * r.x, left.x * r.yz - r.x * settle_slope(xz));
}

// Geländehöhe, wie sie gerade zu sehen ist.
fn ground_at(xz: vec2<f32>) -> f32 {
    return surface_height(xz) + lift_at(xz).x;
}

// Normale einer Fläche, die zusätzlich mit `slope` ansteigt.
fn lift_normal(n: vec3<f32>, slope: vec2<f32>) -> vec3<f32> {
    return normalize(vec3<f32>(n.x - slope.x * max(n.y, 0.0), n.y, n.z - slope.y * max(n.y, 0.0)));
}
