// Verschiebung des gezeigten Stands gegen das Gebackene. Wer Geometrie des Geländes
// ausgibt, addiert sie; wer mit einem Punkt des Bilds ein gebackenes Feld liest, zieht sie
// vorher ab. Rechenpässe der Felder rufen das hier NIE: Die Verschiebung stünde sonst nach
// dem nächsten Stand doppelt im Gelände.
//
// - V: Sim-Höhe jetzt minus die, aus der der Stand gerechnet ist (renderer/src/fields/lift.rs).
// - Rest: feine Form des vorigen Stands minus die neue (fields/rest.rs). Er klingt nach dem
//   Tausch mit der Uhr `frame.settle` ab, von 0 (alter Stand) nach 1 (kein Übergang).
// - V folgt dabei überall den Jahren der Sim vom alten zum neuen Stand. Orte mit eigener Uhr
//   (`glide_at`) mischen stattdessen den Boden, den der vorige Stand zuletzt zeigte, mit dem neuen
//   und legen nur die Striche darauf. Sonst sänke das Land vor einem wandernden Ufer, ehe der Fluss da ist.
//   Zeiger und Pinsel rechnen dasselbe auf der CPU nach (fields/local.rs).
#import "common/surface.wgsl"
#import "generated/opening.wgsl"

@group(1) @binding(11) var lift_field: texture_2d<f32>;
@group(1) @binding(13) var rest_field: texture_2d<f32>;   // x Rest, yz Gefälle, w samt Sim-Höhe
// Wie sich neue Flussbetten öffnen (scene/src/channel/opening.rs): x Beginn, y Dauer in Anteilen
// von `frame.settle.x`; (0, 1) = im Takt aller, so auch das eine Texel ohne neues Bett.
@group(1) @binding(15) var opening_field: texture_2d<f32>;
// Wohin ein Lauf vom vorigen in diesen Stand gewandert ist (scene/src/channel/drift.rs): xy Versatz
// (Welt, xz), z wann sein vorderes Ufer ankommt (Anteil des Wegs, ab 1 nicht vor dem Ende), an einer
// weichenden Wand deren Kante (wall.rs), w wann das hintere abzieht (unter 0: Es war nie hier).
@group(1) @binding(17) var drift_field: texture_2d<f32>;
// Welt-Y: x so weit haben Striche den Boden seit der Übernahme dieses Stands bewegt (Betrag), y Striche, die ihm
// fehlen (samt Vorzeichen).
@group(1) @binding(16) var stroke_field: texture_2d<f32>;
@group(1) @binding(19) var swap_field: texture_2d<f32>;   // V beim Tausch ohne diese Striche, null ohne Vorgänger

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

// Uhr für alles, was den vorigen Stand nur für Licht, Fels, Farbe und Gischt liest. Auf einer langsamen GPU
// (`frame.camera.w` über 1) ist sie nach einem Teil des Übergangs fertig, und danach liest es nur noch einen Stand.
// Boden, Wasser und Bewuchs behalten die Uhr aller.
fn early(t: f32) -> f32 {
    return min(t * frame.camera.w, 1.0);
}

// Anteil, mit dem unter dem Pinsel für Fels und Farbe sofort der eigene Stand gilt: Die des neuen Bodens backt nur
// er. Die Höhe bleibt im Übergang, sonst spränge der Boden beim ersten Hieb.
fn struck_at(xz: vec2<f32>) -> f32 {
    if (frame.ambient.w == 0.0) {
        return 0.0;
    }
    return smoothstep(0.05, 0.60, textureSampleLevel(stroke_field, samp_linear, sim_uv(xz), 0.0).r);
}

// Wie sehr das Texel ein neues oder verlassenes Bett ist, 0…1.
fn bed_share(bed: vec2<f32>) -> f32 {
    return clamp((1.0 - bed.y) / (1.0 - OPENING_DURATION), 0.0, 1.0);
}

// Wie lange (Anteil des Übergangs) ein verlassenes Bett zur Uhr `now` schon zugeht. Im Texel steht sein Beginn mit
// `bed_share` gewichtet, sonst begänne es an seinem Rand früher als in der Mitte. Das setzt seine Dauer voraus, immer
// `OPENING_DURATION`: Am Saum zu einem neuen Bett, das schneller aufgeht, kommt der Beginn etwas zu früh heraus.
fn bed_age(bed: vec2<f32>, now: f32) -> f32 {
    return now - bed.x / max(bed_share(bed), 1e-3);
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

// Wie weit ein altes Bett keinen Zufluss mehr hat, 0…1: Der neue Weg nimmt ihm das Wasser, ehe es verlandet, von
// seinem Einlauf stromab. `bed`, `clock` und `age` wie in `Glide`. Ohne eigene Uhr verlandet es von Anfang an: Bis sein
// Zufluss trockenfällt, strömt es aus. Zum Rand des Felds läuft das aus: Unter einem Zehntel Anteil trägt der Beginn im
// Halbfloat des Texels nicht mehr.
fn cut_from_flow(bed: f32, clock: f32, age: f32) -> f32 {
    let t = smoothstep(-0.15, 0.10, age);
    return max(smoothstep(0.15, 0.5, clock), t * smoothstep(0.0, 0.1, bed));
}

// Übergang vom vorigen in diesen Stand der Sim an einem Ort, für alles, was beide mischt. Wer mehr
// als eines davon braucht, holt es einmal: Der Wasserpass fragt je Bildpunkt an vielen Orten.
struct Glide {
    clock: vec2<f32>, // x jetzt, y im vorigen Bild: 0 alter, 1 neuer Stand, nie später fertig als `frame.settle`
    age: f32,         // s. `bed_age` (negativ: noch nicht), gilt nur mit `bed`
    bed: f32,         // s. `bed_share`
    shift: vec2<f32>, // Versatz eines wandernden Laufs (Welt, xz), null fern davon
    struck: f32,      // s. `struck_at`
    edge: bool,       // ändert sich die Uhr von hier zum Nachbarn? Dann neigt sich der Boden (`settle_tilt`)
    far: f32,         // dessen ganzer Weg an diesem Ort
    front: f32,       // Weg seines vorderen Ufers, an einer weichenden Wand ihrer Kante, bis hierher (Welt), 0: schon da
}

fn glide_at(xz: vec2<f32>) -> Glide {
    if (!gliding()) {
        return Glide(vec2<f32>(1.0), 1.0, 0.0, vec2<f32>(0.0), 0.0, false, 0.0, 0.0);
    }
    let drift = textureSampleLevel(drift_field, samp_linear, sim_uv(xz), 0.0);
    // Fast überall: weder Bett noch wandernder Lauf.
    if (all(drift == vec4<f32>(0.0))) {
        return Glide(frame.settle.xy, frame.settle.x, 0.0, vec2<f32>(0.0), struck_at(xz), false, 0.0, 0.0);
    }
    let bed = textureSampleLevel(opening_field, samp_linear, sim_uv(xz), 0.0).xy;
    var g = Glide(settle_of(bed, drift, frame.settle.xy), bed_age(bed, frame.settle.x), bed_share(bed),
        vec2<f32>(0.0), struck_at(xz), bed.y < 1.0, 0.0, 0.0);
    let far = length(drift.xy);
    if (far > 0.0 && sw_on(SW_SETTLE_DRIFT)) {
        g.far = far;
        g.front = drift.z * far;
        let ahead = unspoilt(drift, frame.settle.x);
        let behind = left_behind(drift, frame.settle.x);
        g.shift = shift_of(drift, frame.settle.x);
        // An der Abbruchkante, im Saum der neuen Uferkante und wo sich das Land hinter dem Lauf beruhigt.
        let soon = ahead > 0.0 && (ahead < 1.0 || (drift.z > 0.85 && drift.z < 1.7));
        let calms = behind > 0.0 && (behind < 1.0 || (drift.w > 0.0 && drift.w < 0.2));
        g.edge = g.edge || (far > 0.1 && (soon || calms));
    }
    return g;
}

// `glide_at` ohne den Versatz: xy Uhr, z `age`, w `bed`.
fn settle_at(xz: vec2<f32>) -> vec4<f32> {
    let g = glide_at(xz);
    return vec4<f32>(g.clock, g.age, g.bed);
}

// Uhr für Fels und Farbe.
fn rock_clock(g: Glide) -> vec2<f32> {
    return mix(vec2<f32>(early(g.clock.x), early(g.clock.y)), vec2<f32>(1.0), g.struck);
}

// Geht der Ort im Takt aller, ohne neues Bett und wandernden Lauf?
fn in_step(g: Glide) -> bool {
    return g.bed == 0.0 && g.far < 0.02;
}

// Anteil, zu dem ein Ort beide Böden selbst mischt, statt V zu folgen. Zuletzt überall null: V hört nicht genau dann
// auf, wenn der Übergang endet.
fn own_share(g: Glide, t: f32) -> f32 {
    return max(smoothstep(0.0, 0.15, g.bed), smoothstep(0.02, 0.2, g.far)) * (1.0 - smoothstep(0.85, 1.0, t));
}

// V beim Tausch, ohne die Striche.
fn swap_of(xz: vec2<f32>) -> f32 {
    return textureSampleLevel(swap_field, samp_linear, sim_uv(xz), 0.0).r;
}

// Striche, die diesem Stand fehlen.
fn missing_of(xz: vec2<f32>) -> f32 {
    return textureSampleLevel(stroke_field, samp_linear, sim_uv(xz), 0.0).g;
}

fn rest_of(xz: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(rest_field, samp_linear, sim_uv(xz), 0.0);
}

// Was zu beiden Böden noch dazukommt, bei der Uhr `t` aller: Striche und, wo der Ort V folgt, dessen Rest.
fn extra_of(xz: vec2<f32>, g: Glide, t: f32, v: f32) -> f32 {
    return mix(v - (1.0 - t) * swap_of(xz), missing_of(xz), own_share(g, t));
}

// Boden aus beiden Ständen an den Orten `at` (`drifted`), der vorige so, wie er zuletzt zu sehen war.
fn ground_between(at: vec4<f32>, s: f32) -> f32 {
    return mix(surface_height(at.xy) + rest_of(at.xy).x + swap_of(at.xy), surface_height(at.zw), s);
}

// Gezeigter Boden bei der örtlichen Uhr `s` und der `t` aller; `v` = V dazu.
fn ground_of(xz: vec2<f32>, g: Glide, s: f32, t: f32, v: f32) -> f32 {
    let extra = extra_of(xz, g, t, v);
    if (dot(g.shift, g.shift) > 1e-6) {
        return extra + ground_between(drifted(xz, g.shift, s), s);
    }
    return extra + surface_height(xz) + (1.0 - s) * (rest_of(xz).x + swap_of(xz));
}

// Gefälle, das zur Mischung der gebackenen Normalen hinzukommt. `relief`: das des eigenen Stands minus das des
// vorigen, `reach`: Abstand der Nachbarn, mindestens ein Texel. Nachbarn haben eine andere Uhr und einen anderen
// Versatz, deshalb zählen die gezeigten Höhen selbst.
fn settle_tilt(xz: vec2<f32>, g: Glide, relief: f32, reach: f32) -> vec2<f32> {
    // Ohne neues Bett ist `opening` ein einziges Texel, das Raster von `swap_field` steht immer.
    let e = max(reach, frame.field_rect.w / f32(max(textureDimensions(opening_field).x, textureDimensions(swap_field).x)));
    let x = xz + vec2<f32>(e, 0.0);
    let z = xz + vec2<f32>(0.0, e);
    return (vec2<f32>(settle_beside(x, glide_at(x), g, relief), settle_beside(z, glide_at(z), g, relief))
        - settle_beside(xz, g, g, relief)) / e;
}

// Gezeigter Boden an `xz` (`own`) über dem, dessen Normale der Nachbar `g` dort läse.
fn settle_beside(xz: vec2<f32>, own: Glide, g: Glide, relief: f32) -> f32 {
    let rock = rock_clock(g).x;
    let at = drifted(xz, (1.0 - g.struck) * g.shift, rock);
    let read = mix(surface_height(at.xy) + rest_of(at.xy).w, surface_height(at.zw), rock);
    return ground_of(xz, own, own.clock.x, frame.settle.x, lift_sim(xz).x) - read + (rock_clock(own).x - rock) * relief;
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

// Versatz (Welt, xz) aus einem Texel von `drift_field`, wie er zur Uhr `t` aller gilt.
fn shift_of(drift: vec4<f32>, t: f32) -> vec2<f32> {
    let still = unspoilt(drift, t) * smoothstep(0.1, 0.5, length(drift.xy));
    return drift.xy * (1.0 - still) * (1.0 - left_behind(drift, t));
}

// Was beim Fortschritt `s` und Versatz `shift` an xz zu sehen ist, lag im vorigen Stand bei xy und
// liegt im eigenen bei zw: Wer Felder beider Stände liest, liest sie dort. Ohne Versatz ist beides xz.
fn drifted(xz: vec2<f32>, shift: vec2<f32>, s: f32) -> vec4<f32> {
    return vec4<f32>(xz - s * shift, xz + (1.0 - s) * shift);
}

// x Verschiebung jetzt, y im vorigen Bild (Welt-Y), zw Gefälle d/dx, d/dz. Alles null,
// solange nichts verschoben ist (`frame.sun_dir.w` = Schranke des Betrags).
fn lift_at(xz: vec2<f32>) -> vec4<f32> {
    if (frame.sun_dir.w == 0.0) {
        return vec4<f32>(0.0);
    }
    if (!gliding()) {
        return lift_sim(xz);
    }
    return lift_in(xz, glide_at(xz));
}

// `lift_at` mitten im Übergang, für den, der `glide_at(xz)` schon hat. Die Schranke
// `frame.sun_dir.w == 0.0` prüft er selbst vorher.
fn lift_in(xz: vec2<f32>, g: Glide) -> vec4<f32> {
    let v = lift_sim(xz);
    if (in_step(g)) {
        let r = rest_of(xz);
        return v + vec4<f32>((1.0 - g.clock) * r.x, (1.0 - g.clock.x) * r.yz);
    }
    let here = surface_height(xz);
    let now = ground_of(xz, g, g.clock.x, frame.settle.x, v.x) - here;
    let e = 2.0 * surface_texel();
    let slope = (vec2<f32>(lift_now(xz + vec2<f32>(e, 0.0)), lift_now(xz + vec2<f32>(0.0, e))) - now) / e;
    return vec4<f32>(now, ground_of(xz, g, g.clock.y, frame.settle.y, v.y) - here, slope);
}

// `lift_now`, als ginge jeder Ort im Takt aller: für grobe Abfragen, die eine Uferkante nicht sehen.
fn lift_coarse(xz: vec2<f32>) -> f32 {
    if (frame.sun_dir.w == 0.0) {
        return 0.0;
    }
    let v = lift_sim(xz).x;
    if (!gliding()) {
        return v;
    }
    return v + (1.0 - frame.settle.x) * rest_of(xz).x;
}

// Nur `lift_at(xz).x`, für Abfragen je Bildpunkt.
fn lift_now(xz: vec2<f32>) -> f32 {
    if (frame.sun_dir.w == 0.0) {
        return 0.0;
    }
    let v = lift_sim(xz).x;
    if (!gliding()) {
        return v;
    }
    let g = glide_at(xz);
    if (in_step(g)) {
        return v + (1.0 - g.clock.x) * rest_of(xz).x;
    }
    return ground_of(xz, g, g.clock.x, frame.settle.x, v) - surface_height(xz);
}

// Geländehöhe, wie sie gerade zu sehen ist: wie `lift_at`, ohne das Gefälle zu rechnen.
fn ground_at(xz: vec2<f32>) -> f32 {
    if (!gliding()) {
        return surface_height(xz) + lift_sim(xz).x;
    }
    return ground_in(xz, glide_at(xz));
}

fn ground_in(xz: vec2<f32>, g: Glide) -> f32 {
    if (frame.sun_dir.w == 0.0) {
        return surface_height(xz);
    }
    let v = lift_sim(xz).x;
    if (in_step(g)) {
        return surface_height(xz) + v + (1.0 - g.clock.x) * rest_of(xz).x;
    }
    return ground_of(xz, g, g.clock.x, frame.settle.x, v);
}

// Von `p` den Strahl entlang zum Boden: x Weg, y wie hoch der Strahl dort noch über ihm liegt (nahe null, sonst kam
// die Suche nicht an). Am Hang schießt der Schritt für ebenes Land über ihn hinaus oder pendelt um ihn: Sobald ein
// Punkt über und einer unter dem Boden liegt, geht es auf der Sehne dazwischen weiter.
fn ground_along(p: vec3<f32>, ray: vec3<f32>) -> vec2<f32> {
    let steep = max(-ray.y, 0.08);
    var at = vec2<f32>(0.0);
    var over = vec2<f32>(0.0);     // wie `at`, 0 = noch keiner
    var below = vec2<f32>(0.0);
    var next = 0.0;
    for (var i = 0; i < 7; i++) {
        let q = p + ray * next;
        at = vec2<f32>(next, q.y - ground_at(q.xz));
        if (abs(at.y) < 0.01) { break; }
        if (at.y > 0.0) { over = at; } else { below = at; }
        next += at.y / steep;
        if (over.y > 0.0 && below.y < 0.0) { next = mix(over.x, below.x, over.y / (over.y - below.y)); }
    }
    return at;
}

// Normale einer Fläche, die zusätzlich mit `slope` ansteigt.
fn lift_normal(n: vec3<f32>, slope: vec2<f32>) -> vec3<f32> {
    return normalize(vec3<f32>(n.x - slope.x * max(n.y, 0.0), n.y, n.z - slope.y * max(n.y, 0.0)));
}
