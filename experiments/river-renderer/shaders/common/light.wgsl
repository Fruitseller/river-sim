// Licht auf eine Fläche: EINE Stelle für Licht-Pass, Forward-Flächen (Meer,
// Wasser, Gischt) und Luft. Weltposition und Normale hinein, Licht heraus.
//
//   sun_visibility(punkt)       sichtbarer Anteil der Sonnenscheibe 0…1 (Gelände, Kronen, Wolken);
//                               `ShadePoint` aus shade_point(welt, n), Bildfelder nach Bedarf
//   sun_light(welt.y)           Sonne auf eine Fläche senkrecht zu ihr, E/π (mal Albedo =
//                               Leuchtdichte), ohne Schatten
//   terrain_sky_light(welt, n)     Himmelslicht nach Verdeckung durch Gelände, E/π
//   terrain_bounce_light(welt, n)  Licht von besonnten und hellen Hängen, E/π
//   crown_sky_transmit(punkt)      was die Kronen von beidem durchlassen, 0…1
//   scene_radiance(gelände, p, richtung, öffnung) Gelände, Wolken oder Himmel (Spiegelung)
//   scene_cone(gelände, p, richtung, öffnung)     dasselbe, weich über die Öffnung gemittelt
//   water_mirror(n, v, slope2)           Spiegelrichtung, Fresnel, Öffnung bewegten Wassers
//   sun_glint_lit(welt, n, v, slope2, sichtbar) Sonnenglanz auf bewegtem Wasser
//   sea_slope2(xz)                       Neigungsvarianz des offenen Meers aus dem Wind
//   wet_at(welt, n, minuten)             Nässe nach dem Schauer: Wasserfilm und Regen
#import "common/sky.wgsl"
#import "generated/classes.wgsl"
#import "common/clouds.wgsl"
#import "common/lift.wgsl"
#import "common/air.wgsl"

@group(4) @binding(21) var tree_shadow_map: texture_depth_2d;

// Was ein beleuchteter Punkt über sich weiß. Neue Schattenquellen bekommen
// neue Felder hier, nicht neue Parameter an den Funktionen.
struct ShadePoint {
    world: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,      // Bildkoordinate, x < 0 = keine (Rechen-Pässe, Luft)
    class_id: u32,      // CLASS_* aus dem G-Buffer, 0 = unbekannt
    flags: u32,         // FLAG_* aus dem G-Buffer
}

// Flag der Klasse `vegetation`: Laub, durchscheinend.
const FLAG_FOLIAGE: u32 = 1u;
// Klassen `vegetation` und `terrain`: eine Böe ändert gerade die Farbe, ohne dass sich etwas bewegt.
const FLAG_GUST: u32 = 4u;

fn shade_point(world: vec3<f32>, normal: vec3<f32>) -> ShadePoint {
    return ShadePoint(world, normal, vec2<f32>(-1.0), 0u, 0u);
}

// ---------------------------------------------------------------- Sonne

// Schattenhöhen (Welt-Y) an xz für vier Höhen auf der Sonnenscheibe, x = unterer
// Rand (höchster Schatten). Unter h.w liegt ein Punkt im Kernschatten, über
// h.x in voller Sonne.
fn sun_heights(xz: vec2<f32>, lod: f32) -> vec4<f32> {
    return sun_heights_of(field_sun_h, xz, lod);
}

fn sun_heights_of(map: texture_2d<f32>, xz: vec2<f32>, lod: f32) -> vec4<f32> {
    let rel = xz - light_info.sun_map.xy;
    let p = vec2<f32>(dot(rel, light_info.sun_axes.xy), dot(rel, light_info.sun_axes.zw));
    let edge = 0.5 * light_info.sun_map.w;
    if (p.x < -edge || abs(p.y) > edge) {
        return vec4<f32>(-1e3);
    }
    // Hinter der Insel (offenes Meer) fällt der Schatten linear weiter.
    let h = SUN_H_LOW + SUN_H_SPAN * textureSampleLevel(map, samp_linear, p * light_info.sun_map.z + 0.5, lod);
    return h - max(p.x - edge, 0.0) * light_info.sun_tan;
}

// Horizont an Höhe y auf der Scheibe: −1 unterer, +1 oberer Rand.
fn sun_horizon(h: vec4<f32>, y: f32) -> f32 {
    if (y >= h.x) {
        return -1.0;
    }
    if (y <= h.w) {
        return 1.0;
    }
    if (y >= h.y) {
        return mix(-1.0 / 3.0, -1.0, (y - h.y) / max(h.x - h.y, 1e-6));
    }
    if (y >= h.z) {
        return mix(1.0 / 3.0, -1.0 / 3.0, (y - h.z) / max(h.y - h.z, 1e-6));
    }
    return mix(1.0, 1.0 / 3.0, (y - h.w) / max(h.z - h.w, 1e-6));
}

// Anteil der Scheibe über einem waagerechten Horizont bei u.
fn disc_above(u: f32) -> f32 {
    let x = clamp(u, -1.0, 1.0);
    return (acos(x) - x * sqrt(1.0 - x * x)) / PI;
}

// `sun_h` speichert absolute Höhen des gebackenen Stands. Ein Punkt des Bilds wird dort ohne
// die Verschiebung abgefragt: abgesenkt läge er sonst unter seiner eigenen Schattenhöhe. Der
// Abpraller rechnet selbst im gebackenen Stand und schaltet das ab.
var<private> without_lift: bool = false;

fn sun_query_y(world: vec3<f32>) -> f32 {
    if (without_lift) {
        return world.y;
    }
    return world.y - lift_now(world.xz);
}

// Ein Abgriff, für Luft und grobe Empfänger.
fn sun_visibility_lod(world: vec3<f32>, lod: f32) -> f32 {
    return sun_seen_from(world.xz, sun_query_y(world), lod);
}

// Dasselbe in der Luft. Dort liegt nichts auf dem Boden, das sich selbst beschatten könnte, eine Uferkante im
// Übergang zählt nicht.
fn sun_visibility_air(world: vec3<f32>, lod: f32) -> f32 {
    var y = world.y;
    if (!without_lift) {
        y -= lift_coarse(world.xz);
    }
    return sun_seen_from(world.xz, y, lod);
}

// `y` im Bezugsraum des Stands (`sun_query_y`).
fn sun_seen_from(xz: vec2<f32>, y: f32, lod: f32) -> f32 {
    let v = disc_above(sun_horizon(sun_heights(xz, lod), y));
    let left = then_left();
    if (left <= 0.0) {
        return v;
    }
    return mix(v, disc_above(sun_horizon(sun_heights_of(then_sun_h, xz, lod), then_query_y(xz, y))), left);
}

// --- Bergschatten des vorigen Stands. Während sein Gelände in das neue gleitet (`frame.settle`),
// zeigt das Bild beide Sonnensichten, gemischt: sonst läge der Schatten der neuen Form schon auf
// der alten, und alles wechselte in einem Bild. Beide Stände werden gleich abgefragt, jeder in
// seinem Bezugsraum.

// Was vom Übergang noch aussteht: 1 im Tausch-Bild … 0. Rechenpässe der Felder kennen nur den eigenen Stand.
fn glide_left() -> f32 {
    if (light_info.shower_axes.z == 0.0 || without_lift) {
        return 0.0;
    }
    return 1.0 - frame.settle.x;
}

// Anteil des vorigen Stands am Licht, s. `early`.
fn then_left() -> f32 {
    if (light_info.shower_axes.z == 0.0 || without_lift) {
        return 0.0;
    }
    return 1.0 - early(frame.settle.x);
}

// Ebenso hoch über dem Boden, den DIESER Stand hier hatte; `own` = die Höhe dort im Bezugsraum des eigenen Stands.
fn then_query_y(xz: vec2<f32>, own: f32) -> f32 {
    return own + rest_of(xz).w;
}

fn then_height(xz: vec2<f32>, lod: f32) -> f32 {
    return textureSampleLevel(then_ground, samp_linear, sim_uv(xz), lod).r;
}

fn then_normal(xz: vec2<f32>, lod: f32) -> vec3<f32> {
    let e = frame.field_rect.w / f32(textureDimensions(then_ground).x) * exp2(lod);
    let dx = then_height(xz + vec2<f32>(e, 0.0), lod) - then_height(xz - vec2<f32>(e, 0.0), lod);
    let dz = then_height(xz + vec2<f32>(0.0, e), lod) - then_height(xz - vec2<f32>(0.0, e), lod);
    return normalize(vec3<f32>(-dx, 2.0 * e, -dz));
}

// Steht nur noch da, weil ein Aufrufer sie um `sun_visibility_lod` legt; die gleitet jetzt selbst.
fn then_sun(v: f32, xz: vec2<f32>, ground: f32) -> f32 {
    return v;
}

// Gelände-Schatten mit dem Halbschatten der ganzen Scheibe: die Klammer trägt
// ihn entlang der Sonnenhöhe, fünf senkrechte Streifen quer dazu. Die
// Streifen liegen am Boden um Werferabstand × Winkel auseinander, der Abstand
// folgt aus der Breite der Klammer.
fn terrain_sun_visibility(world: vec3<f32>) -> f32 {
    let y = sun_query_y(world);
    let v = baked_sun(field_sun_h, world.xz, y);
    let left = then_left();
    if (left <= 0.0) {
        return v;
    }
    return mix(v, baked_sun(then_sun_h, world.xz, then_query_y(world.xz, y)), left);
}

// Nach den Schattenhöhen `map` eines Stands; `y` in seinem Bezugsraum.
fn baked_sun(map: texture_2d<f32>, xz: vec2<f32>, y: f32) -> f32 {
    let h = sun_heights_of(map, xz, 0.0);
    if (!sw_on(SW_SUN_PENUMBRA)) {
        return select(0.0, 1.0, y > 0.5 * (h.y + h.z));
    }
    let near = sun_heights_of(map, xz, 3.0);
    let r = light_info.sun_disc.x;
    let dist = max(near.x - near.w, h.x - h.w) * light_info.sun_disc.z / (2.0 * r);
    let side = light_info.sun_axes.zw * dist * r;
    var sum = 0.0;
    var weight = 0.0;
    for (var k = -2; k <= 2; k++) {
        let s = f32(k) * 0.4;
        let chord = sqrt(1.0 - s * s);
        let u = sun_horizon(select(sun_heights_of(map, xz + side * s, 0.0), h, k == 0), y);
        sum += clamp(chord - u, 0.0, 2.0 * chord) * 0.5;
        weight += chord;
    }
    return sum / weight;
}

// Kronenschicht, die der Marsch zur Sonne höchstens erfasst (Welteinheiten über Grund).
const CROWN_TOP: f32 = 1.1;
const CROWN_STEPS: i32 = 24;
// Extinktion bei field_crown.b = 1 (1/Welteinheit), Gegenstück CROWN_SIGMA_MAX
// in passes/vegetation/crown.wgsl.
const CROWN_SIGMA: f32 = 40.0;

// Was vom Kronenfeld über einem Aushub noch gilt: mit dem Grund sind seine Bäume weg, das Feld
// kennt sie bis zum nächsten Stand der Sim. Die frische Grube stünde sonst schwarz im Waldschatten.
fn crown_left(xz: vec2<f32>) -> f32 {
    var v = lift_sim(xz).x;
    let left = glide_left();
    if (left > 0.0 && frame.settle.z > 0.0) {
        // Der Übergang aus dem vorigen Stand ist kein Aushub.
        v += left * textureSampleLevel(then_step, samp_linear, sim_uv(xz), 0.0).r;
    }
    return smoothstep(-0.25, -0.05, v);
}

// Durchlass der Baumkronen zur Sonne: Beer-Lambert durch das Kronenfeld. Trägt die
// Ferne, wo Bäume kleiner als ein paar Pixel sind, und alles außerhalb der
// Schattenkarte. Laub steht in Büscheln und streut weiter, das mildert die
// Extinktion; im Laub selbst stärker, denn das Feld enthält auch die eigene Krone.
//
// Beim Ausgleiten nach einem neuen Stand mischen sich beide Durchlässe wie die Kronenflächen
// (`settle_scale` in passes/vegetation/veg.wgsl).
fn crown_field_transmit(s: ShadePoint) -> f32 {
    let now = crown_through(field_crown, s);
    let t = early(frame.settle.x);
    if (t >= 1.0) {
        return now;
    }
    return mix(crown_through(field_crown_then, s), now, t);
}

fn crown_through(field: texture_2d<f32>, s: ShadePoint) -> f32 {
    let foliage = (s.flags & FLAG_FOLIAGE) != 0u;
    let sun = frame.sun_dir.xyz;
    var start = s.world + s.normal * select(0.004, 0.03, foliage) + sun * 0.01;
    // Das Feld misst über dem gerechneten Gelände.
    start.y -= lift_now(start.xz);
    // Nicht höher suchen als die höchsten Kronen der Umgebung.
    let around = textureSampleLevel(field, samp_linear, sim_uv(start.xz + sun.xz * 0.5), 5.0);
    let top = select(CROWN_TOP, min(1.8 * around.g + 0.12, CROWN_TOP), around.a > 0.002);
    let over = surface_height_lod(start.xz, 1.0) + top - start.y;
    if (over <= 0.0 || around.a <= 0.0) {
        return 1.0;
    }
    // Mip-Stufe nach der Pixelgröße: fern zählt der Bestand, nicht der Baum.
    let pixel = distance(frame.camera_pos.xyz, s.world) * 2.0 / (frame.proj[1][1] * frame.viewport.y);
    let texel = frame.field_rect.w / f32(textureDimensions(field).x);
    let lod = clamp(log2(max(pixel / texel, 1e-3)) + lod_bias(), 0.0, 3.0);
    let dt = over / max(sun.y, 0.12) / f32(CROWN_STEPS);
    let soft = max(0.02, 0.6 * dt * sun.y);
    var tau = 0.0;
    for (var k = 0; k < CROWN_STEPS && tau < 0.35; k++) {
        let p = start + sun * (dt * (f32(k) + 0.5));
        let c = textureSampleLevel(field, samp_linear, sim_uv(p.xz), lod);
        if (c.a > 0.01) {
            let y = p.y - surface_height_lod(p.xz, 1.0);
            tau += dt * c.b * c.a * crown_left(p.xz) * smoothstep(c.r - soft, c.r + soft, y)
                * (1.0 - smoothstep(c.g - soft, c.g + soft, y));
        }
    }
    let strength = select(0.55 * sw(SW_CROWN_SHADOW), 0.38 * sw(SW_CROWN_SELF), foliage);
    let t = exp(-tau * CROWN_SIGMA * strength);
    // Im Laub bleibt derselbe Rest wie hinter der Schattenkarte.
    return select(t, mix(1.0, mix(0.06, 1.0, t), min(sw(SW_CROWN_SELF), 1.0)), foliage);
}

// Extinktion im Laub je Welteinheit, entlang der Tiefe hinter der ersten
// Fläche der Schattenkarte: die Krone wird nach innen dunkel statt schwarz.
const LEAF_SIGMA: f32 = 16.0;

// Sonne im Laub, `depth` Einheiten hinter der ersten Krone. Die Karte kennt nur diese
// eine Fläche: dahinter liegt höchstens eine Krone Laub, dann Luft bis zur nächsten.
// Durch eine ganze Krone kommen rund 10 % (Lücken, Streuung), mit jeder weiteren weniger.
fn leaf_transmit(depth: vec4<f32>) -> vec4<f32> {
    return 0.9 * exp(-depth * LEAF_SIGMA * sw(SW_CROWN_SELF)) + 0.1 * exp(-depth * 1.5 * sw(SW_CROWN_SELF));
}

// Die echten Bäume aus der Schattenkarte. x Durchlass, y Gewicht (0 = außerhalb).
fn tree_map_transmit(s: ShadePoint) -> vec2<f32> {
    if (light_info.tree_info.z < 0.5) {
        return vec2<f32>(1.0, 0.0);
    }
    let foliage = (s.flags & FLAG_FOLIAGE) != 0u;
    let texel = light_info.tree_info.x;
    let m = (light_info.tree_map * vec4<f32>(s.world + s.normal * (0.8 * texel), 1.0)).xyz;
    let edge = max(abs(m.x), abs(m.y));
    let weight = 1.0 - smoothstep(0.8, 0.97, edge);
    if (weight <= 0.0) {
        return vec2<f32>(1.0, 0.0);
    }
    let size = f32(textureDimensions(tree_shadow_map).x);
    let at = vec2<f32>(m.x, -m.y) * 0.5 + 0.5;
    let range = light_info.tree_info.y;
    let z = m.z + (0.012 + 1.2 * texel) / range;
    // Filter so breit wie das Pixel, mindestens zwei Texel.
    let pixel = distance(frame.camera_pos.xyz, s.world) * 2.0 / (frame.proj[1][1] * frame.viewport.y);
    let spread = max(pixel / texel, 1.0);
    let pos = at * size - 0.5;
    var sum = 0.0;
    var total = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let o = pos + vec2<f32>(f32(i), f32(j)) * spread;
            let base = floor(o);
            let f = o - base;
            let g = textureGather(tree_shadow_map, samp_nearest, (base + 1.0) / size);
            let behind = max(g - z, vec4<f32>(0.0)) * range;
            // Gather-Reihenfolge: (0,1) (1,1) (1,0) (0,0).
            let w = vec4<f32>((1.0 - f.x) * f.y, f.x * f.y, f.x * (1.0 - f.y), (1.0 - f.x) * (1.0 - f.y));
            var lit = select(vec4<f32>(1.0), vec4<f32>(0.06), behind > vec4<f32>(0.0));
            if (foliage) {
                lit = leaf_transmit(behind);
            }
            let k = f32((2 - abs(i)) * (2 - abs(j)));
            sum += k * dot(lit, w);
            total += k;
        }
    }
    let t = sum / total;
    return vec2<f32>(select(mix(1.0, t, min(sw(SW_CROWN_SHADOW), 1.0)), t, foliage), weight);
}

fn crown_sun_transmit(s: ShadePoint) -> f32 {
    if (!sw_on(SW_CROWN_SHADOW)) {
        return 1.0;
    }
    let near = tree_map_transmit(s);
    if (near.y >= 1.0) {
        return near.x;
    }
    return mix(crown_field_transmit(s), near.x, near.y);
}

// Fels hängt über, die Schattenhöhen kennen aber nur EINE Höhe je Ort: unter einer
// Leiste läge die ganze Wand im Schatten. Der Fernschatten wird deshalb vor der
// Wand abgefragt, um die größte Verschiebung nach außen versetzt; was das eigene
// Relief verdeckt, steht im G-Buffer (common/relief_shade.wgsl).
const WALL_CLEARANCE: f32 = 0.30;

fn wall_clearance(s: ShadePoint) -> vec3<f32> {
    if (s.class_id != CLASS_TERRAIN && s.class_id != CLASS_ROCK) {
        return vec3<f32>(0.0);
    }
    return wall_offset(surface_normal_lod(s.world.xz, 3.0));
}

fn wall_offset(n: vec3<f32>) -> vec3<f32> {
    let across = length(n.xz);
    let slope = across / max(n.y, 0.05);
    return vec3<f32>(n.x, 0.0, n.z) * (WALL_CLEARANCE * smoothstep(0.55, 1.5, slope) / max(across, 1e-3));
}

// Bergschatten auf dem Gelände selbst, ein Abgriff: für Felder und grobe Fragen (Abpraller,
// Belichtung, Trocknung). Mit demselben Vorhalt, sonst gälte jede Wand unter ihrer
// eigenen Leiste als beschattet. Beim Gleiten für jeden Stand vor SEINER Wand: Mit der neuen
// für beide sprang im Tausch-Bild die örtliche Belichtung, wo ein Ufer gewandert ist.
fn ground_sun_visibility(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let at = world + n * 0.04;
    let p = at + wall_offset(surface_normal_lod(world.xz, 3.0));
    let v = disc_above(sun_horizon(sun_heights(p.xz, 1.0), sun_query_y(p)));
    let left = then_left();
    if (left <= 0.0) {
        return v;
    }
    let q = at + wall_offset(then_normal(world.xz, 3.0));
    return mix(v, disc_above(sun_horizon(sun_heights_of(then_sun_h, q.xz, 1.0), then_query_y(q.xz, sun_query_y(q)))), left);
}

// Mitten im Übergang steht die Form zwischen beiden Ständen: Ragt der Fels eines Stands weiter
// heraus als der gezeigte, läge der Punkt in ihm, also in seinem Schatten. `y` rückt deshalb auf
// die oberste Fläche `top` dieses Stands, wo sich die Form ändert, und umso mehr, je weiter das
// Bild von ihm weg ist (`away` 0 … 1).
fn out_of_rock(y: f32, xz: vec2<f32>, top: f32, away: f32) -> f32 {
    let form = abs(textureSampleLevel(rest_field, samp_linear, sim_uv(xz), 0.0).x);
    return mix(y, max(y, top), smoothstep(0.02, 0.10, form) * min(4.0 * away, 1.0));
}

fn sun_visibility(s: ShadePoint) -> f32 {
    // Entlang der Normalen angehoben: die Fläche beschattet sich nicht selbst.
    // Grobe Dreiecke schneiden zudem unter dem Höhenfeld durch, aus dem der
    // Schatten stammt; darunter liegt nie eine sichtbare Fläche.
    let xz = s.world.xz;
    let uv = sim_uv(xz);
    let left = select(0.0, 1.0 - frame.settle.x, gliding());
    let own = sun_query_y(s.world);
    var y = own;
    if (left > 0.0) {
        y = out_of_rock(y, xz, textureSampleLevel(field_top, samp_linear, uv, 0.0).r, left);
    }
    let q = xz + wall_clearance(s).xz;
    var v = baked_sun(field_sun_h, q + s.normal.xz * 0.02, max(y, surface_height(q)) + s.normal.y * 0.02);
    if (then_left() > 0.0) {
        let there = out_of_rock(then_query_y(xz, own), xz, textureSampleLevel(then_top, samp_linear, uv, 0.0).r, 1.0 - left);
        var r = xz;
        if (s.class_id == CLASS_TERRAIN || s.class_id == CLASS_ROCK) {
            r += wall_offset(then_normal(xz, 3.0)).xz;
        }
        let before = baked_sun(then_sun_h, r + s.normal.xz * 0.02, max(there, then_height(r, 0.0)) + s.normal.y * 0.02);
        v = mix(v, before, then_left());
    }
    if (v <= 0.0) {
        return 0.0;
    }
    return v * crown_sun_transmit(s) * cloud_sun_transmit(s.world);
}

// Sonnenfarbe aus dem Durchlass der Luft: Gipfel stehen in hellerem, weißerem
// Licht als das Meer.
fn sun_light(y: f32) -> vec3<f32> {
    var e = ATM_SUN_E * atm_transmittance(altitude_km(y), light_info.sun_disc.w);
    let layer = sw(SW_AIR_LAYER);
    if (layer > 0.0) {
        // Der Weg durch die Dunstschicht dämpft und rötet: unten goldenes Licht,
        // über der Inversion klares. Die Hälfte der Streuung geht geradeaus weiter.
        let above = max(frame.grid.w + sw(SW_AIR_LAYER_TOP) - y, 0.0) / max(light_info.sun_disc.w, 0.05);
        e *= exp(-0.5 * layer * min(above, 90.0) * ATM_FINE_TINT);
    }
    return e;
}

// ------------------------------------------------- Himmel und Abpraller

// 1 über dem Feld, 0 außerhalb (offenes Meer).
fn light_field_weight(xz: vec2<f32>) -> f32 {
    let d = abs(sim_uv(xz) - 0.5);
    return 1.0 - smoothstep(0.47, 0.5, max(d.x, d.y));
}

// Wie weit ein Punkt `y` über dem Boden unter dem Kronendach steckt, mal dessen Deckung.
fn crown_over(field: texture_2d<f32>, xz: vec2<f32>, y: f32) -> f32 {
    let c = textureSampleLevel(field, samp_linear, sim_uv(xz), 2.5);
    return c.a * clamp((c.g - y) / max(c.g, 0.05), 0.0, 1.0);
}

// Was von Himmel und Hängen durch das Kronendach kommt, weich über einen
// Kronendurchmesser. Nie 0: Laub streut Licht nach unten.
fn crown_sky_transmit(s: ShadePoint) -> f32 {
    if (!sw_on(SW_CROWN_SHADOW)) {
        return 1.0;
    }
    let y = s.world.y - lift_now(s.world.xz) - surface_height_lod(s.world.xz, 1.0);
    var stand = crown_over(field_crown, s.world.xz, y);
    let t = early(frame.settle.x);
    if (t < 1.0) {
        stand = mix(crown_over(field_crown_then, s.world.xz, y), stand, t);
    }
    let least = select(0.20, 0.34, (s.flags & FLAG_FOLIAGE) != 0u);
    return mix(1.0, least, stand * crown_left(s.world.xz) * min(sw(SW_CROWN_SHADOW), 1.0));
}

// Zenit der geschlossenen Schauerdecke (Leuchtdichte): unter ihr bleibt ein knappes
// Drittel der Globalstrahlung (dichte Bewölkung: ein Viertel, Kasten und Czeplak 1980; am
// Rand eines Schauers ist sie dünner), grau statt blau.
fn overcast_zenith(y: f32) -> vec3<f32> {
    let clear = sun_light(y) * frame.sun_dir.y + sky_irradiance(vec3<f32>(0.0, 1.0, 0.0));
    return 0.41 * dot(clear, vec3<f32>(0.2126, 0.7152, 0.0722)) * vec3<f32>(0.97, 1.0, 1.05);
}

// Himmelslicht ohne Verdeckung, unter der Decke der bedeckte Normhimmel
// L = Lz · (1 + 2 sin γ) / 3 (CIE): seine Bestrahlung ist fast linear in n.y.
fn free_sky_light(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let clear = sky_irradiance(n);
    if (shower_strength() <= 0.0) {
        return clear;
    }
    return mix(overcast_zenith(world.y) * max(0.308 + 0.470 * n.y, 0.0), clear, sky_open(world));
}

// Mittlere Leuchtdichte ringsum, für Nebel und Wolken.
fn weather_average(p: vec3<f32>) -> vec3<f32> {
    if (shower_strength() <= 0.0) {
        return sky_average();
    }
    return mix(0.4 * overcast_zenith(p.y), sky_average(), sky_open(p));
}

// Himmelslicht nach Verdeckung durch das Gelände, ohne Kronen.
fn terrain_sky_light(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let w = light_field_weight(world.xz);
    if (w <= 0.0 || !sw_on(SW_SKY_SH)) {
        return free_sky_light(world, n);
    }
    let free = sky_irradiance(n);
    let uv = sim_uv(world.xz);
    let sh = irr_sky_at(uv);
    let e = vec3<f32>(sh_irradiance(sh.r, n), sh_irradiance(sh.g, n), sh_irradiance(sh.b, n));
    // Kosinusgewichtet nimmt selbst eine Schlucht ihrem Boden nur ein Fünftel
    // des Himmels; der Exponent hebt den Unterschied Tal gegen Grat an.
    let open = clamp(e.g / max(free.g, 1e-5), 0.0, 1.0);
    let clear = mix(free, e * pow(open, sw(SW_SKY_CONTRAST) - 1.0), w);
    if (shower_strength() <= 0.0) {
        return clear;
    }
    let overcast = overcast_zenith(world.y) * max(0.308 + 0.470 * n.y, 0.0) * mix(1.0, open, w);
    return mix(overcast, clear, sky_open(world));
}

// Abpraller der Hänge, ohne Kronen.
fn terrain_bounce_light(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let w = light_field_weight(world.xz);
    if (w <= 0.0 || !sw_on(SW_GI_BOUNCE)) {
        return vec3<f32>(0.0);
    }
    let uv = sim_uv(world.xz);
    let sh = irr_gi_at(uv);
    return w * sw(SW_GI_GAIN) * shower_ground(world) * vec3<f32>(sh_irradiance(sh.r, n), sh_irradiance(sh.g, n), sh_irradiance(sh.b, n));
}

// ----------------------------------------------------------------- Nässe

struct Wet {
    film: f32,      // Wasser auf der Fläche, 0 trocken … 1 nass
    rain: f32,      // Regen, der hier gerade fällt, 0…1
}

// Die EINE Auskunft über Nässe, für Gelände, Laub und Wasser. `minutes`: so lange
// braucht die Fläche in voller Sonne zum Trocknen (Fels 4, Kies 6, Wiese 30, Laub 40,
// Lehm und Senken 200). Ohne Schauer kostet der Aufruf nichts und liefert 0.
fn wet_at(world: vec3<f32>, n: vec3<f32>, minutes: f32) -> Wet {
    let k = shower_strength();
    if (k <= 0.0) {
        return Wet(0.0, 0.0);
    }
    let dose = shower_at(world, sun_lean(), light_info.shower.x, 0.0).g;
    let sun = max(dot(n, frame.sun_dir.xyz), 0.0) * ground_sun_visibility(world, n);
    // Eine Einheit Weg sind 100 m, bei 10 m/s also 1/6 Minute.
    return Wet(k * exp(-dose * (0.15 + 0.85 * sun) / (6.0 * minutes)), rain_at(world));
}

// ---------------------------------------------------------------- Zirren

// Zirren: Eisschleier in 9 km Höhe, eine Fläche ohne Dicke, nur vor leerem Himmel. Zum Horizont
// hin bleiben die breiten Bänder, die Fasern wären dort feiner als ein Pixel.
const CIRRUS_Y: f32 = 90.0;

fn cirrus(origin: vec3<f32>, dir: vec3<f32>, sky: vec3<f32>) -> vec3<f32> {
    let low = smoothstep(0.012, 0.05, dir.y);
    if (!sw_on(SW_CIRRUS) || low <= 0.0 || origin.y >= CIRRUS_Y) {
        return sky;
    }
    let g = origin.xz + dir.xz * ((CIRRUS_Y - origin.y) / dir.y) - 2.0 * cloud_drift();
    let q = vec2<f32>(dot(g, WIND_DIR), dot(g, vec2<f32>(-WIND_DIR.y, WIND_DIR.x)));
    let wide = textureSampleLevel(noise_volume, samp_wrap, vec3<f32>(q.x / 2600.0, 0.13, q.y / 1100.0), 0.0).a;
    var fibre = 0.5;
    let near = smoothstep(0.05, 0.16, dir.y);
    if (near > 0.0) {
        // Die Fasern liegen längs des Winds und krümmen sich mit dem breiten Muster.
        let r = vec3<f32>(q.x / 1500.0, 0.61, (q.y + 260.0 * wide) / 330.0);
        fibre = mix(0.5, textureSampleLevel(noise_volume, samp_wrap, r, 0.0).a, near);
    }
    let veil = low * smoothstep(0.42, 0.68, wide) * smoothstep(0.30, 0.72, fibre) * 0.6 * sw(SW_CIRRUS);
    let mu = dot(dir, frame.sun_dir.xyz);
    let light = sun_light(CIRRUS_Y) * PI * (0.6 * phase_mie(mu, 0.6) + 0.085) + 0.65 * sky_average();
    return mix(sky, light, min(veil, 1.0));
}

// ------------------------------------------------------------ Spiegelung

// Der Himmel über p in Richtung `dir`, davor die Decke des Schauers. `spread` = Öffnung
// des Strahls (rad), `clear` = derselbe Himmel ohne Wetter.
fn shower_sky(p: vec3<f32>, dir: vec3<f32>, clear: vec3<f32>, spread: f32) -> vec3<f32> {
    let k = shower_strength();
    let deck = light_info.shower_axes.y;
    if (k <= 0.0 || p.y >= deck) {
        return clear;
    }
    let up = max(dir.y, 0.02);
    let t = (deck - p.y) / up;
    let hit = vec3<f32>(p.x + dir.x * t, deck, p.z + dir.z * t);
    let lod = log2(max(t * spread * 4.0, 1.0));
    let open = shower_at(hit, sun_lean(), light_info.shower.x, lod).r;
    // Die Unterseite der Decke hat Wülste; im rauen Spiegel und in der Ferne verwischen sie.
    let wave = textureSampleLevel(noise_volume, samp_wrap, vec3<f32>((hit.xz - WIND_DIR * light_info.shower.x) / 90.0, 0.7), 0.0).a - 0.5;
    let grey = overcast_zenith(p.y) * (1.0 + 2.0 * up) / 3.0 * (1.0 + 1.6 * wave * exp(-10.0 * spread - t / 900.0));
    // Dünne Ränder streuen die Sonne nach vorn: der helle Saum um das Fenster.
    let rim = 4.0 * open * (1.0 - open) * 0.3 * PI * phase_mie(dot(dir, frame.sun_dir.xyz), 0.6) * sun_light(deck);
    return mix(clear, mix(grey, clear, open) + rim, k);
}

// Kumuli im Spiegel: die grobe Form verfolgt, am Treffer einmal beleuchtet. Reicht
// für bewegtes Wasser und kostet wenige Abgriffe.
fn cloud_mirror(origin: vec3<f32>, dir: vec3<f32>, spread: f32, sky: vec3<f32>) -> vec3<f32> {
    let base = cloud_base();
    if (!sw_on(SW_CLOUDS) || dir.y < 0.015 || origin.y > base) {
        return sky;
    }
    var t = (base - origin.y) / dir.y;
    let leave = min(t + CLOUD_THICK / dir.y, 700.0);
    var closest = 1e3;
    var at = t;
    for (var k = 0; k < 14 && t < leave; k++) {
        let d = cloud_distance(origin + dir * t);
        if (d < closest) {
            closest = d;
            at = t;
        }
        if (d < -0.3) {
            break;
        }
        // Ein breiter Strahl braucht den Rand nicht genauer, als er ihn verwischt.
        t += max(d, max(1.5, select(0.0, 0.35 * min(spread * t, 12.0), sw_on(SW_WATER_LEAN))));
    }
    // Raues Wasser verwischt sie: der Rand wird so breit wie der Strahl dort.
    let blur = min(spread * at, 60.0);
    // Das Abstandsfeld endet bei 8: ein breiterer Saum läge als Grauschleier überall.
    let soft = 0.5 * min(blur, 12.0);
    let cover = smoothstep(0.9 + soft, -0.3 - soft, closest) * (1.0 - smoothstep(350.0, 700.0, at))
        / (1.0 + 0.05 * blur);
    if (cover <= 0.0) {
        return sky;
    }
    let p = origin + dir * at;
    // Das Wasser sieht die Wolken von unten: je steiler, desto mehr graue Unterseite,
    // hinter der die ganze Wolke zur Sonne liegt.
    let under = dir.y / (dir.y + 0.4 * length(dir.xz));
    let depth = cloud_sun_depth(p + frame.sun_dir.xyz * 0.8) + 0.5 + 12.0 * under;
    let mu = dot(dir, frame.sun_dir.xyz);
    let light = sun_light(p.y) * PI * scatter_sun(depth, mu, 0.9) * sw(SW_CLOUD_LIGHT) * 0.8 + sky_average() * 0.8;
    return mix(sky, light, cover);
}

// Was bewegtes Wasser im Mittel spiegelt, wenn die Wellen kleiner sind als ein
// Pixel. Ein glatter Spiegel zeigte bei streifendem Blick den fahlen Horizont
// und läse sich als Nebelbank. Sichtbar sind aber vor allem die dem Betrachter
// zugewandten Wellenflanken: sie spiegeln höheren, blaueren Himmel und lassen
// mehr vom Wasserkörper durch.
//   n       Normale der Wellen, die das Bild auflöst
//   slope2  Neigungsvarianz der übrigen (gesamt über beide Achsen)
struct WaterMirror {
    dir: vec3<f32>,     // mittlere Spiegelrichtung, für scene_radiance
    fresnel: f32,       // mittlerer Spiegelanteil
    spread: f32,        // Öffnung, für scene_radiance
}

fn water_mirror(n: vec3<f32>, v: vec3<f32>, slope2: f32) -> WaterMirror {
    if (!sw_on(SW_SEA_ROUGH)) {
        let r = reflect(-v, n);
        return WaterMirror(normalize(vec3<f32>(r.x, max(r.y, 0.004), r.z)), 0.02 + 0.98 * pow(1.0 - max(dot(n, v), 0.0), 5.0), 0.12);
    }
    let c = clamp(dot(n, v), 1e-3, 1.0);
    let s = sqrt(max(1.0 - c * c, 1e-6));
    let sigma = sqrt(max(0.5 * slope2, 1e-7));
    // Mittlere Neigung zum Betrachter hin, gewichtet mit der sichtbaren Fläche:
    // Gaußsche Neigungen s, Gewicht max(cos θ + s·sin θ, 0).
    let a = min(c / (s * sigma), 20.0);
    let below = 1.0 / (1.0 + exp(-1.702 * a));
    let tilt = sigma * below / (a * below + 0.39894 * exp(-0.5 * a * a));
    let toward = (v - n * c) / s;
    let m = normalize(n + toward * tilt);
    // Mittlerer Fresnel rauer See (Bruneton, Neyret, Holzschuch 2010).
    let f = 0.02 + 0.98 * pow(1.0 - c, 5.0 * exp(-2.69 * sigma)) / (1.0 + 22.7 * pow(sigma, 1.5));
    var dir = reflect(-v, m);
    dir.y = max(dir.y, 0.02);
    return WaterMirror(normalize(dir), clamp(f, 0.0, 1.0), 1.5 * sigma);
}

// Neigungsvarianz des offenen Meers nach Cox und Munk 1954 aus dem Wind: Böen
// ziehen als Streifen mit dem Westwind, im Lee der Insel liegt das Wasser glatter.
// `SEA_SLOPE2_MEAN` ist ihr Mittel über freiem Wasser.
const SEA_SLOPE2_MEAN: f32 = 0.030;

fn sea_slope2(xz: vec2<f32>) -> f32 {
    let q = vec3<f32>(xz - WIND_DIR * 0.5 * frame.time.x, 0.0).xzy;
    let gust = textureSampleLevel(noise_volume, samp_wrap, q * vec3<f32>(1.0, 1.0, 2.6) / 190.0, 0.0).a
        + 0.6 * textureSampleLevel(noise_volume, samp_wrap, q * vec3<f32>(1.0, 1.0, 2.2) / 47.0 + 0.4, 0.0).a;
    var wind = 6.5 * mix(0.35, 1.45, smoothstep(0.62, 0.98, gust));
    var lee = 0.0;
    for (var k = 1; k <= 4; k++) {
        let p = xz - vec2<f32>(f32(k) * 7.0, 0.0);
        lee = max(lee, light_field_weight(p) * smoothstep(1.0, 9.0, surface_height_lod(p, 7.0) - frame.grid.w) * (1.0 - 0.18 * f32(k)));
    }
    wind *= 1.0 - 0.65 * lee;
    return 0.003 + 0.00512 * wind;
}

// Dem Glanz gesetzte Grenze: das so Vielfache einer weißen Fläche in voller Sonne.
const GLINT_WHITE: f32 = 0.4;

// Glanz der Sonne auf bewegtem Wasser, als Leuchtdichte: Mikrofacetten mit der
// Neigungsvarianz `slope2` der Wellen, die kleiner sind als ein Pixel (Cox und
// Munk 1954: 0,003 + 0,005 · Wind in m/s). Breite Varianz ergibt den
// Glitzerpfad der Totalen, schmale Einzelblitze je Welle. `visible` ist die
// Sichtbarkeit der Sonne, `n` die Normale der sichtbaren Wellen.
fn sun_glint_lit(world: vec3<f32>, n: vec3<f32>, v: vec3<f32>, slope2: f32, visible: f32) -> vec3<f32> {
    let s = frame.sun_dir.xyz;
    let ndv = dot(n, v);
    if (dot(n, s) <= 0.0 || ndv <= 0.0 || !sw_on(SW_SUN)) {
        return vec3<f32>(0.0);
    }
    let h = normalize(s + v);
    let c = max(dot(n, h), 1e-3);
    // Die Sonnenscheibe selbst verbreitert den Glanz.
    let var2 = slope2 + light_info.sun_disc.x * light_info.sun_disc.x;
    let d = exp(-(1.0 - c * c) / (c * c * var2)) / (PI * var2 * c * c * c * c);
    let f = 0.02 + 0.98 * pow(1.0 - max(dot(h, v), 0.0), 5.0);
    let sun = sun_light(world.y);
    let glint = PI * visible * f * d / (4.0 * max(ndv, 0.05));
    // Weiche Schulter: über dem Weiß des Bilds bliebe vom Glitzerpfad eine leere Fläche. So
    // behält er seine Farbe und die Wellen darin.
    return sun * glint / (1.0 + glint / GLINT_WHITE);
}

// Leuchtdichte, die aus Richtung `dir` an `origin` ankommt: ein Strahl durch
// das Höhenfeld (hierarchisch über die Maxima), am Treffer die Abstrahlung
// aus dem Lichtfeld, sonst der Himmel. `spread` = Öffnung des Strahls (rad,
// 0 = Spiegel) wählt die Mip-Stufe des Treffers.
// Bewegtes Wasser (`spread` > 0,05) mittelt senkrecht über den Kegel, sonst stünde eine
// Felswand als Fläche mit harter Kante im Fluss. `heights`, `bounds`: das Gelände, `height_field`
// und `height_minmax` oder die des vorigen Stands.
fn scene_radiance(heights: texture_2d<f32>, bounds: texture_2d<f32>, origin: vec3<f32>, dir: vec3<f32>, spread: f32) -> vec3<f32> {
    let mid = scene_ray(heights, bounds, origin, dir, spread);
    if (spread <= 0.05) {
        return mid;
    }
    let up = normalize(dir + vec3<f32>(0.0, 0.9 * spread, 0.0));
    let low = normalize(vec3<f32>(dir.x, max(dir.y - 0.9 * spread, 0.02), dir.z));
    return 0.4 * mid + 0.3 * scene_ray(heights, bounds, origin, up, spread) + 0.3 * scene_ray(heights, bounds, origin, low, spread);
}

fn scene_ray(heights: texture_2d<f32>, bounds: texture_2d<f32>, origin: vec3<f32>, dir: vec3<f32>, spread: f32) -> vec3<f32> {
    let sky = shower_sky(origin, dir, sky_radiance(vec3<f32>(dir.x, max(dir.y, 0.004), dir.z)), spread);
    let t = trace_cone(heights, bounds, origin, dir, 160.0, select(0.0, spread, sw_on(SW_WATER_LEAN)));
    if (t < 0.0) {
        return cloud_mirror(origin, dir, spread, sky);
    }
    let hit = origin.xz + dir.xz * t;
    let texel = frame.field_rect.w / f32(textureDimensions(field_rad).x);
    let lod = log2(max(t * spread / texel, 1.0));
    return rad_at(sim_uv(hit), lod).rgb * shower_ground(origin + dir * t);
}

// Was raues Wasser spiegelt, gemittelt über alle Steigungen `dir.y` ± `spread`: EIN Kegel, der am Gelände
// hochklettert. Er beginnt an der flachsten Steigung und hebt sich an jedem Hang, den er trifft, bis er über dem
// Grat frei ist oder die steilste erreicht. Was er dabei überstreicht, ist der Anteil des Lands, darüber steht
// Himmel. Die Höhen liest er so grob, wie der Kegel dort breit ist, das verwischt auch senkrechte Umrisse. Der
// Anteil folgt Ort und Richtung ohne Kante und Rauschen, nur die Schrittfolge trifft einen Kamm mal etwas höher,
// mal tiefer (meist 1 bis 3 % des Anteils, bei flachem Blick in der Fahrt bis 10 %).
fn scene_cone(heights: texture_2d<f32>, bounds: texture_2d<f32>, origin: vec3<f32>, dir: vec3<f32>, spread: f32) -> vec3<f32> {
    // Steigung und Strecke `r` waagerecht gemessen.
    let flat_len = max(length(dir.xz), 1e-4);
    let go = dir.xz / flat_len;
    let low = max(dir.y - spread, 0.01) / flat_len;
    let high = (dir.y + spread) / flat_len;
    let middle = 0.5 * (low + high);
    let stretch = length(vec2<f32>(1.0, middle));
    // Breite der gelesenen Höhen je Strecke. Quer streuen Wellen nur sin(Blickwinkel) mal so weit wie in der Höhe.
    let width = max(0.25 * spread * stretch, 0.8 * spread * dir.y / flat_len);
    let texel = surface_texel();
    let peak = textureLoad(bounds, vec2<i32>(0), i32(textureNumLevels(bounds)) - 1).y - origin.y;
    // Außerhalb des Felds beginnt er an seinem Rand.
    let inv = 1.0 / select(go, vec2<f32>(1e-6), abs(go) < vec2<f32>(1e-6));
    let ea = (frame.field_rect.xy - origin.xz) * inv;
    let eb = (frame.field_rect.xy + frame.field_rect.w - origin.xz) * inv;
    var r = max(max(min(ea.x, eb.x), min(ea.y, eb.y)), 0.0) + 2.0 * texel;
    var slope = low;
    // Überstrichenes Land der unteren und oberen Hälfte: x Steigung, y Steigung · Strecke.
    var under = vec2<f32>(0.0);
    var over = vec2<f32>(0.0);
    // Weiter weg als `peak / slope` reicht kein Gipfel mehr an ihn heran. Im Mittel sind es 20 bis 40 Schritte, auf
    // glatter See mit engem Kegel vereinzelt über 100: Ein knapper Deckel ließe dort Land weg.
    for (var k = 0; k < 160 && slope < high && slope * r < peak && r * stretch < 160.0; k++) {
        let at = sim_uv(origin.xz + go * r);
        if (any(at < vec2<f32>(0.0)) || any(at > vec2<f32>(1.0))) {
            break;
        }
        let wide = width * r;
        let h = textureSampleLevel(heights, samp_linear, at, log2(max(wide / texel, 1.0))).r - origin.y;
        let gap = slope * r - h;
        let seen = min(h / r, high);
        if (seen > slope) {
            under += max(min(seen, middle) - slope, 0.0) * vec2<f32>(1.0, r);
            over += max(seen - max(slope, middle), 0.0) * vec2<f32>(1.0, r);
            slope = seen;
        }
        // Hoch über dem Boden weit voraus, am Hang um die Breite des Kegels. Nicht den ganzen Abstand: Ein Fünftel
        // des Lands und mehr steigt steiler als 45 Grad, dort übersprang er Grate.
        r += min(max(0.7 * gap, max(1.4 * wide, texel)), 0.6 * r + 2.0 * texel);
    }
    var light = vec3<f32>(0.0);
    if (slope < high) {
        // Ohne Land im Weg genau `dir`: So schließt der Himmel nahtlos an Wasser an, das nur ihn spiegelt.
        let open = normalize(vec3<f32>(dir.x, dir.y + 0.5 * (slope - low) * flat_len, dir.z));
        light = (high - slope) * cloud_mirror(origin, open, spread, shower_sky(origin, open, sky_radiance(open), spread));
    }
    if (slope > low) {
        let blur = spread * stretch * f32(textureDimensions(field_rad).x) / frame.field_rect.w;
        if (under.x > 0.0) {
            light += under.x * cone_land(origin, go, under.y / under.x, low + 0.5 * under.x, blur);
        }
        if (over.x > 0.0) {
            light += over.x * cone_land(origin, go, over.y / over.x, middle + 0.5 * over.x, blur);
        }
    }
    return light / (high - low);
}

// Land, das `scene_cone` in der Entfernung `r` unter `slope` sieht. `blur`: Breite des Kegels je Entfernung (Texel).
fn cone_land(origin: vec3<f32>, go: vec2<f32>, r: f32, slope: f32, blur: f32) -> vec3<f32> {
    let hit = origin + r * vec3<f32>(go.x, slope, go.y);
    let color = rad_at(sim_uv(hit.xz), log2(max(r * blur, 1.0))).rgb * shower_ground(hit);
    // Ohne die Luft dazwischen stünde der Kamm im Spiegel dunkler und schärfer als der echte darüber.
    return apply_air_mirrored(color, origin, hit);
}

// Strecke bis zum Gelände, −1 = verfehlt. Ein Strahl der Öffnung `spread` (rad) prüft das
// Gelände nur so fein, wie er dort breit ist, 0 = auf den Texel genau.
fn trace_cone(heights: texture_2d<f32>, bounds: texture_2d<f32>, origin: vec3<f32>, dir: vec3<f32>, t_max: f32, spread: f32) -> f32 {
    let flat_len = max(length(dir.xz), 1e-4);
    let top = f32(textureNumLevels(bounds)) - 1.0;
    let cell0 = 2.0 * surface_texel();       // Kante eines Texels von height_minmax, Stufe 0
    // Außerhalb des Felds beginnt der Strahl an seinem Rand.
    let inv = 1.0 / select(dir.xz, vec2<f32>(1e-6), abs(dir.xz) < vec2<f32>(1e-6));
    let ea = (frame.field_rect.xy - origin.xz) * inv;
    let eb = (frame.field_rect.xy + frame.field_rect.w - origin.xz) * inv;
    let enter = max(min(ea.x, eb.x), min(ea.y, eb.y));
    if (enter > min(max(ea.x, eb.x), max(ea.y, eb.y))) {
        return -1.0;
    }
    var t = max(enter, 0.0) + cell0 / flat_len;
    var level = 3.0;
    for (var k = 0; k < 140 && t < t_max; k++) {
        let p = origin + dir * t;
        let uv = sim_uv(p.xz);
        if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
            return -1.0;
        }
        let size = vec2<f32>(textureDimensions(bounds, i32(level)));
        let c = floor(uv * size);
        let hi = textureLoad(bounds, vec2<i32>(clamp(c, vec2<f32>(0.0), size - 1.0)), i32(level)).y;
        // Austritt aus dieser Zelle.
        let next = (c + select(vec2<f32>(0.0), vec2<f32>(1.0), dir.xz > vec2<f32>(0.0))) / size;
        let to = (next - uv) * frame.field_rect.w / select(dir.xz, vec2<f32>(1e-6), abs(dir.xz) < vec2<f32>(1e-6));
        let dt = max(min(to.x, to.y), 0.0) + 1e-3 / flat_len;
        let low = min(p.y, p.y + dir.y * dt);
        let fine = min(floor(log2(max(0.35 * spread * t / cell0, 1.0))), top);
        if (low > hi) {
            t += dt;
            level = min(level + 1.0, top);
        } else if (level > fine) {
            level -= 1.0;
        } else {
            let q = p + dir * dt;
            let lod = select(0.0, fine + 1.0, fine > 0.0);
            let a = p.y - textureSampleLevel(heights, samp_linear, sim_uv(p.xz), lod).r;
            let b = q.y - textureSampleLevel(heights, samp_linear, sim_uv(q.xz), lod).r;
            if (a <= 0.0) {
                return t;
            }
            if (b <= 0.0) {
                return t + dt * a / (a - b);
            }
            t += dt;
        }
    }
    // Schritte erschöpft: streifender Strahl dicht am Hang.
    let p = origin + dir * t;
    return select(-1.0, t, t < t_max && p.y - textureSampleLevel(heights, samp_linear, sim_uv(p.xz), 0.0).r < 0.5);
}

// Albedo, mit der gerechnet wird (Licht-Pass und Lichtfeld gleich).
// `white_world`: überall Grau, um nur das Licht zu beurteilen.
fn surface_albedo(a: vec3<f32>) -> vec3<f32> {
    return select(a, vec3<f32>(sw(SW_WHITE_WORLD)), sw_on(SW_WHITE_WORLD));
}
