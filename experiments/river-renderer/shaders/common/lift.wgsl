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
// Wohin ein Lauf vom vorigen in diesen Stand gewandert ist (scene/src/channel/drift.rs): xy Versatz
// (Welt, xz), z wann sein vorderes Ufer ankommt (Anteil des Wegs, ab 1 nie), w wann das hintere
// abzieht (unter 0: Es war nie hier).
@group(1) @binding(17) var drift_field: texture_2d<f32>;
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

// Wie sehr das Texel ein neues Bett ist, 0…1.
fn bed_share(bed: vec2<f32>) -> f32 {
    return clamp((1.0 - bed.y) / (1.0 - OPENING_DURATION), 0.0, 1.0);
}

// Örtlicher Fortschritt zu den Uhrzeiten `at` aus einem Texel von `opening_field` und `drift_field`.
fn settle_of(bed: vec2<f32>, drift: vec4<f32>, at: vec2<f32>) -> vec2<f32> {
    let share = bed_share(bed);
    // Durch den Rest geteilt, nicht durch die gerundete Dauer: am Ende steht genau 1.
    let p = clamp((at - bed.x) / max(min(bed.y, 1.0 - bed.x), 1e-3), vec2<f32>(0.0), vec2<f32>(1.0));
    // Das Bett setzt weich ein und aus, ringsum bleibt der Gang der Uhr.
    let opened = p + share * (p * p * (3.0 - 2.0 * p) - p);
    let far = length(drift.xy);
    if (far <= 0.1 || !sw_on(SW_SETTLE_DRIFT)) {
        return opened;
    }
    // Vor einem wandernden Ufer steht das alte Land still, bis es abbricht. Wohin es nie kommt, wird
    // es allmählich das neue, die neue Uferkante erst zum Schluss.
    let when = drift.z;
    let start = 1.0 - 0.35 * smoothstep(0.85, 1.0, when) - 0.65 * smoothstep(1.0, 1.7, when);
    let land = clamp((at - start) / max(1.0 - start, 1e-3), vec2<f32>(0.0), vec2<f32>(1.0));
    let ahead = mix(at, land, unspoilt(drift, at.x) * smoothstep(0.1, 0.5, far));
    // Hinter dem Fluss liegt neue Bank, wo sein Ufer war, sonst das alte Land im Gang aller.
    let moved = mix(ahead, mix(at, vec2<f32>(1.0), smoothstep(0.0, 0.2, drift.w)), left_behind(drift, at.x));
    // Gemischt werden die Uhren, nicht die Felder: Sind beide fertig, ist es auch die Naht dazwischen.
    return mix(moved, opened, max(smoothstep(0.0, 0.45, share), 1.0 - smoothstep(0.1, 0.5, far)));
}

// Übergang vom vorigen in diesen Stand der Sim an einem Ort, für alles, was beide mischt. Wer mehr
// als eines davon braucht, holt es einmal: Der Wasserpass fragt je Bildpunkt an vielen Orten.
struct Glide {
    clock: vec2<f32>, // x jetzt, y im vorigen Bild: 0 alter, 1 neuer Stand, nie später fertig als `frame.settle`
    age: f32,         // Uhr minus Ankunft des Wassers (negativ: es kommt noch), gilt nur mit `bed`
    bed: f32,         // Anteil neues Flussbett
    shift: vec2<f32>, // Versatz eines wandernden Laufs (Welt, xz), null fern davon
}

fn glide_at(xz: vec2<f32>) -> Glide {
    if (!gliding()) {
        return Glide(vec2<f32>(1.0), 1.0, 0.0, vec2<f32>(0.0));
    }
    let bed = textureSampleLevel(opening_field, samp_linear, sim_uv(xz), 0.0).xy;
    let drift = textureSampleLevel(drift_field, samp_linear, sim_uv(xz), 0.0);
    var g = Glide(mix(settle_of(bed, drift, frame.settle.xy), vec2<f32>(1.0), struck_at(xz)),
        frame.settle.x - bed.x - 0.5 * bed.y, bed_share(bed), vec2<f32>(0.0));
    let far = length(drift.xy);
    if (far > 0.0 && sw_on(SW_SETTLE_DRIFT)) {
        g.shift = drift.xy * (1.0 - unspoilt(drift, frame.settle.x) * smoothstep(0.1, 0.5, far))
            * (1.0 - left_behind(drift, frame.settle.x));
    }
    return g;
}

// `glide_at` ohne den Versatz: xy Uhr, z `age`, w `bed`.
fn settle_at(xz: vec2<f32>) -> vec4<f32> {
    let g = glide_at(xz);
    return vec4<f32>(g.clock, g.age, g.bed);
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

// Land vor dem Ufer eines wandernden Laufs, das beim Fortschritt `s` noch unberührt ist, 0…1. Der
// Abbruch dazwischen ist eine Böschung breit, mehrere Texel: Schmaler zeichnet das Gelände Treppen.
fn unspoilt(drift: vec4<f32>, s: f32) -> f32 {
    return smoothstep(0.0, 0.32 / max(length(drift.xy), 0.1), drift.z - s);
}

// Land, über das der Lauf hinweg ist oder nie kam, 0…1: Es steht still. Rutschte es mit ihm, liefe es
// unter seinen Bäumen weg.
fn left_behind(drift: vec4<f32>, s: f32) -> f32 {
    let far = length(drift.xy);
    return smoothstep(0.0, 0.25 / max(far, 0.1), s - drift.w) * smoothstep(0.1, 0.5, far);
}

// Was beim Fortschritt `s` und Versatz `shift` an xz zu sehen ist, lag im vorigen Stand bei xy und
// liegt im eigenen bei zw: Wer Felder beider Stände liest, liest sie dort. Ohne Versatz ist beides xz.
fn drifted(xz: vec2<f32>, shift: vec2<f32>, s: f32) -> vec4<f32> {
    return vec4<f32>(xz - s * shift, xz + (1.0 - s) * shift);
}

// Gezeigter Boden ohne `V`, wo ein Lauf wandert.
fn drifting_ground(xz: vec2<f32>, d: vec2<f32>, s: f32) -> f32 {
    let was = xz - s * d;
    let old = surface_height(was) + textureSampleLevel(rest_field, samp_linear, sim_uv(was), 0.0).x;
    return mix(old, surface_height(xz + (1.0 - s) * d), s);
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
    let g = glide_at(xz);
    let d = g.shift;
    if (dot(d, d) > 1e-6) {
        let s = g.clock;
        let here = surface_height(xz);
        let e = 2.0 * surface_texel();
        let x = vec2<f32>(e, 0.0);
        let z = vec2<f32>(0.0, e);
        let slope = vec2<f32>(
            drifting_ground(xz + x, d, s.x) - surface_height(xz + x) - drifting_ground(xz - x, d, s.x) + surface_height(xz - x),
            drifting_ground(xz + z, d, s.x) - surface_height(xz + z) - drifting_ground(xz - z, d, s.x) + surface_height(xz - z)) / (2.0 * e);
        return v + vec4<f32>(drifting_ground(xz, d, s.x) - here, drifting_ground(xz, d, s.y) - here, slope);
    }
    let r = textureSampleLevel(rest_field, samp_linear, sim_uv(xz), 0.0).xyz;
    let left = 1.0 - g.clock;
    return v + vec4<f32>(left * r.x, left.x * r.yz - r.x * settle_slope(xz));
}

// Geländehöhe, wie sie gerade zu sehen ist: wie `lift_at`, ohne das Gefälle zu rechnen.
fn ground_at(xz: vec2<f32>) -> f32 {
    if (!gliding()) {
        return surface_height(xz) + lift_sim(xz).x;
    }
    return ground_in(xz, glide_at(xz));
}

fn ground_in(xz: vec2<f32>, g: Glide) -> f32 {
    let v = lift_sim(xz).x;
    if (frame.sun_dir.w == 0.0) {
        return surface_height(xz);
    }
    if (dot(g.shift, g.shift) > 1e-6) {
        return v + drifting_ground(xz, g.shift, g.clock.x);
    }
    return surface_height(xz) + v + (1.0 - g.clock.x) * textureSampleLevel(rest_field, samp_linear, sim_uv(xz), 0.0).x;
}

// Normale einer Fläche, die zusätzlich mit `slope` ansteigt.
fn lift_normal(n: vec3<f32>, slope: vec2<f32>) -> vec3<f32> {
    return normalize(vec3<f32>(n.x - slope.x * max(n.y, 0.0), n.y, n.z - slope.y * max(n.y, 0.0)));
}
