// Gruppe 3 des Geländes: Felder der Sim und Scans (Reihenfolge: `FIELDS` in
// renderer/src/passes/terrain/mod.rs) samt der Zugriffe darauf.
#import "common/surface.wgsl"
#import "common/geology.wgsl"
#import "common/channel.wgsl"

@group(3) @binding(0) var f_color: texture_2d<f32>;      // RGB Makrofarbe (linear), A Sand
@group(3) @binding(1) var f_surface: texture_2d<f32>;    // R Bewuchs, G Fels, B Schnee/Eis, A Härte
@group(3) @binding(2) var f_cover: texture_2d<f32>;      // R Schutt, G blankes Eis, B Rohboden, A Talwiese
@group(3) @binding(3) var f_bed: texture_2d<f32>;        // Schichtebene (Sim-Höhe)
@group(3) @binding(4) var f_province: texture_2d<f32>;   // Härte-Provinz −1…1
@group(3) @binding(5) var f_bar_age: texture_2d<f32>;    // Jahre seit Ablagerung, −1 keine Bank
@group(3) @binding(6) var f_maps: texture_2d<f32>;       // Synthese: R Abfluss, G Schutt, B Abtrag, A Korn
@group(3) @binding(7) var f_rain: texture_2d<f32>;
@group(3) @binding(8) var f_veg: texture_2d<f32>;       // Bewuchsdichte 0…1
@group(3) @binding(9) var f_forest: texture_2d<f32>;    // Waldmaske
@group(3) @binding(10) var f_ice: texture_2d<f32>;       // Eisdicke (Sim-Höhe)
@group(3) @binding(11) var f_delta: texture_2d<f32>;     // Deltas: G Deckung (scene/src/channel/delta.rs)

@group(3) @binding(20) var scan_albedo: texture_2d_array<f32>;  // rgb Albedo, a Höhe
@group(3) @binding(21) var scan_normal: texture_2d_array<f32>;  // rg Normale (OpenGL), b Rauheit
@group(3) @binding(22) var<uniform> scan_mean: array<vec4<f32>, 10>;
@group(3) @binding(23) var samp_repeat: sampler;
@group(3) @binding(24) var cloud_tex: texture_2d<f32>;       // kachelbares fbm, Periode 16 Zellen (clouds.rs)
@group(3) @binding(25) var raised_field: texture_2d<f32>;    // Striche: R Summe, G Summe der Beträge, BA Gefälle von R (`lift.rs`)

// Wird gerade Boden gebacken, den ein Strich verschoben hat? Setzt der Einsprung.
var<private> raising: bool = false;

// Verschiebung durch den Strich (Welt-Y) und ihr Gefälle, sonst null. Sie sagt nur, wie steil und
// wie hoch der Boden JETZT ist, also wo Fels ansteht. Muster und Versatz bleiben im Bezugsraum des
// Stands: Das Gestein steigt mit dem Boden, statt durch ihn hindurchzulaufen, und das Bild hebt
// beides mit `lift`.
fn raised_at(xz: vec2<f32>) -> vec3<f32> {
    if (!raising) {
        return vec3<f32>(0.0);
    }
    return textureSampleLevel(raised_field, samp_linear, sim_uv(xz), 0.0).xzw;
}

// Wie frisch ein Strich den Boden hier aufgebrochen hat, 0…1: Was darauf lag, ist weg, wie in der Sim
// (`disturb`): Rohboden statt Wiese und Strand, und wo es steil ist, Fels.
fn broken_ground(xz: vec2<f32>) -> f32 {
    if (!raising) {
        return 0.0;
    }
    return smoothstep(0.10, 0.80, textureSampleLevel(raised_field, samp_linear, sim_uv(xz), 0.0).g);
}

// Geländehöhe samt Strich.
fn ground_lod(xz: vec2<f32>, lod: f32) -> f32 {
    return surface_height_lod(xz, lod) + raised_at(xz).x;
}

// Bildpunkt in Welt; 0 im Vertex-Shader (dann Mip 0).
var<private> cloud_px: f32 = 0.0;

// Fraktales Rauschen aus der Textur, Mittel 0,5. `q` = Ort · freq + Versatz; `freq`
// nur für die Mip-Stufe. Zwei gedrehte Abgriffe: die Kachel fällt nicht auf.
fn cloud(q: vec2<f32>, freq: f32) -> f32 {
    let lod = log2(max(cloud_px * freq * 32.0, 1.0));
    let a = textureSampleLevel(cloud_tex, samp_repeat, q / 16.0, lod).r;
    let b = textureSampleLevel(cloud_tex, samp_repeat, ROT2 * q * (0.73 / 16.0) + 0.37, lod).g;
    return 0.5 + 0.72 * (a + b - 1.0);
}

fn field(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t, samp_linear, uv, 0.0);
}

fn rock_site(xz: vec2<f32>) -> RockSite {
    let uv = sim_uv(xz);
    return RockSite(field(f_bed, uv).r, field(f_province, uv).r);
}

// Gefälle wie `smooth_grad`, aber ohne Striche: für alles, was weit hangauf nach den Rinnen und
// Wänden des Stands fragt. Gelesen über mehr als `STROKE_REACH` bliebe es am Rand des Strichs stehen.
fn state_grad(xz: vec2<f32>) -> vec2<f32> {
    let was = raising;
    raising = false;
    let grad = smooth_grad(xz);
    raising = was;
    return grad;
}

// Geglättetes Gefälle der Geländefläche (Welt), Fenster ≈ eine Sim-Zelle.
fn smooth_grad(xz: vec2<f32>) -> vec2<f32> {
    let lod = 2.0;
    let e = surface_texel() * exp2(lod);
    return vec2<f32>(
        ground_lod(xz + vec2<f32>(e, 0.0), lod) - ground_lod(xz - vec2<f32>(e, 0.0), lod),
        ground_lod(xz + vec2<f32>(0.0, e), lod) - ground_lod(xz - vec2<f32>(0.0, e), lod)) / (2.0 * e);
}

// Umgebung eines Punkts: Gefälle, Richtung der Verschiebung und das Gefälle,
// das für den Fels zählt. Auf einem Grat ist das örtliche Gefälle null, der Fels
// steht dort trotzdem an: auf Kuppen gilt das Gefälle der Flanken.
struct Lie {
    slope: f32,         // örtlich, geglättet
    rocky: f32,         // für den Fels: Flankengefälle auf Graten
    out_dir: vec3<f32>, // Verschiebung: an Wänden waagrecht in der Falllinie, auf Graten nach oben
}

fn lie_at(xz: vec2<f32>) -> Lie {
    var l: Lie;
    let grad = smooth_grad(xz);
    l.slope = length(grad);
    let r = 0.32;
    let lod = 2.5;
    let c = ground_lod(xz, lod);
    let e = ground_lod(xz + vec2<f32>(r, 0.0), lod);
    let w = ground_lod(xz - vec2<f32>(r, 0.0), lod);
    let s = ground_lod(xz + vec2<f32>(0.0, r), lod);
    let n = ground_lod(xz - vec2<f32>(0.0, r), lod);
    // Abfall zu den Seiten: auf einem Grat groß in einer Achse, in Tälern negativ.
    let drop = max(2.0 * c - e - w, 2.0 * c - s - n) / (2.0 * r);
    l.rocky = max(l.slope, 1.25 * drop);
    let flat_dir = vec3<f32>(-grad.x, 0.0, -grad.y) / max(l.slope, 1e-3);
    l.out_dir = normalize(mix(vec3<f32>(0.0, 1.0, 0.0), flat_dir, smoothstep(0.35, 1.1, l.slope)));
    return l;
}

// Härte der Bank, die auf der Höhe y ansteht (−1…1), leicht gewellt.
fn bank_hardness(xz: vec2<f32>, y: f32, site: RockSite) -> f32 {
    return strata_hardness(strata_layer(y + 0.35 * (cloud(xz * 1.4 + 81.0, 1.4) - 0.5), site.bed), site.province);
}

// Werte aus `SimCore.MaterialRender`, gleich gehalten von `scene/tests/rock_rule.rs`.
const ROCK_SLOPE_LO: f32 = 1.50;
const ROCK_SLOPE_HI: f32 = 2.60;
const CONVEX_REF: f32 = 0.12;
const CONVEX_SLOPE_SHIFT: f32 = 0.50;

// Felsmaske auf dem jetzigen Boden nach der Regel der Sim (`TerrainColorRenderer.rockTarget`): Gefälle
// als Summe beider Achsen und Wölbung, beide über zwei Zellen nach jeder Seite.
fn sim_rock(xz: vec2<f32>) -> f32 {
    let d = 2.0 * frame.world.z;
    let lod = log2(frame.world.z / surface_texel());
    let e = ground_lod(xz + vec2<f32>(d, 0.0), lod);
    let w = ground_lod(xz - vec2<f32>(d, 0.0), lod);
    let s = ground_lod(xz + vec2<f32>(0.0, d), lod);
    let n = ground_lod(xz - vec2<f32>(0.0, d), lod);
    let convex = ground_lod(xz, lod) - 0.25 * (e + w + s + n);
    let shift = CONVEX_SLOPE_SHIFT * clamp(convex / CONVEX_REF, -1.0, 1.0);
    return smoothstep(ROCK_SLOPE_LO - shift, ROCK_SLOPE_HI - shift, (abs(e - w) + abs(s - n)) / (2.0 * d));
}

// Ein Delta ist aufgeschütteter Sand, 0…1, auch wo er zum tiefen Meer steil abfällt: Fels und Blöcke gibt es dort nicht.
fn delta_sand(xz: vec2<f32>) -> f32 {
    return smoothstep(0.1, 0.6, field(f_delta, sim_uv(xz)).g) * sw(SW_DELTA_RELIEF);
}

// Wo Fels ansteht, 0…1: die Felsmaske der Sim, dazu Köpfe harter Bänke, die
// aus steilem Grashang herausstechen. `slope` = `Lie.rocky`, `y` Höhe.
fn rock_amount(xz: vec2<f32>, y: f32, slope: f32, site: RockSite) -> f32 {
    let s = field(f_surface, sim_uv(xz));
    let hard = bank_hardness(xz, y, site);
    // Harte Bänke stehen schon im Grashang als Stufe an, weiche tragen Rasen, bis
    // es zu steil wird: Bänder statt einer geschlossenen Decke.
    let patchy = cloud(xz * 1.7 + 5.1, 1.7) - 0.5;
    let outcrop = 0.68 * smoothstep(0.65, 1.7, slope) + 0.42 * hard * smoothstep(0.55, 0.95, slope) + 0.7 * patchy;
    // Unter Wasser liegt Sand auf dem Hang.
    let dry = smoothstep(frame.grid.w - 0.5, frame.grid.w - 0.05, y + raised_at(xz).x);
    // Die Felsmaske der Sim kennt den Strich noch nicht.
    var mask = s.g;
    let broken = broken_ground(xz);
    if (broken > 0.0) {
        mask = max(mask, broken * sim_rock(xz));
    }
    return smoothstep(0.38, 0.62, mask * 1.1 + outcrop) * smoothstep(0.35, 0.8, slope) * dry * (1.0 - delta_sand(xz));
}

// Grenze Fels ↔ Rasen, scharf: Rasen endet an Kanten, er blendet nicht aus.
// `soft` aus `rock_amount` (weich, trägt die Form), `facet` Zufall je
// Bruchfläche: ganze Platten sind kahl oder bewachsen, feines Rauschen franst.
fn rock_edge(xz: vec2<f32>, soft: f32, facet: f32) -> f32 {
    let fray = 0.55 * (facet - 0.5) + 0.55 * (cloud(xz * 6.0 + 17.0, 6.0) - 0.5) + 0.45 * (cloud(xz * 23.0 + 3.0, 23.0) - 0.5);
    // An den Enden bleibt es, wie es war.
    let t = soft + 1.6 * fray * soft * (1.0 - soft) * 2.0;
    return smoothstep(0.42, 0.56, t);
}

// Sturzgebiet, 0…1: am Wandfuß. Wie viel dort liegt, bestimmen die Rinnen darüber:
// unter jeder ein dichter Haufen, unter geschlossener Wand nur einzelne Stücke. Blöcke
// (boulders.wgsl) und ihr Schuttsaum (material.wgsl) lesen dasselbe.
fn rockfall(xz: vec2<f32>, grad: vec2<f32>, scree: f32) -> f32 {
    let slope = length(grad);
    if (slope > 1.3 || (slope < 0.08 && scree < 0.02)) {
        return 0.0;
    }
    let up = grad / max(slope, 0.05);
    let side = vec2<f32>(-up.y, up.x);
    var wall = 0.0;
    for (var k = 1; k <= 4; k++) {
        wall = max(wall, smoothstep(1.0, 2.0, length(state_grad(xz + up * 0.30 * f32(k)))) * (1.0 - 0.15 * f32(k - 1)));
    }
    let source = max(wall, 0.8 * scree) * smoothstep(1.3, 0.95, slope);
    if (source < 0.02) {
        return 0.0;
    }
    // Rinnen sind wenige Texel breit: ein Fächer hangauf statt einzelner Punkte.
    var chute = 0.0;
    for (var k = 1; k <= 5; k++) {
        for (var j = -2; j <= 2; j++) {
            let q = xz + up * 0.28 * f32(k) + side * f32(j) * (0.05 + 0.03 * f32(k));
            let flow = textureSampleLevel(f_maps, samp_linear, sim_uv(q), 0.0).r;
            chute = max(chute, smoothstep(0.30, 0.52, flow) * (1.0 - 0.18 * f32(abs(j))));
        }
    }
    let heap = cloud(xz * 1.15 + 7.0, 1.15);
    return source * mix(0.18, 1.0, chute) * smoothstep(0.30, 0.52, heap + 0.30 * chute);
}

// Am Wasser tritt der Fels zurück: die Verschiebung schöbe den Wandfuß sonst
// über die Uferlinie. Höher in der Wand darf er überhängen.
fn dry_foot(xz: vec2<f32>, y: f32) -> f32 {
    let c = channel_at(xz);
    return max(smoothstep(0.0, 0.45, c.shore), smoothstep(0.12, 0.6, y - c.level)) * step(c.level, y);
}

// Krümmung der Höhenlinie an xz (1/Welt, + = Sporn, − = Rinne): begrenzt den
// Versatz auf den halben Radius, sonst kreuzten sich Nachbarn.
fn contour_curvature(xz: vec2<f32>) -> f32 {
    let r = 0.16;
    let dir = array<vec2<f32>, 4>(vec2<f32>(r, 0.0), vec2<f32>(-r, 0.0), vec2<f32>(0.0, r), vec2<f32>(0.0, -r));
    var div = 0.0;
    for (var k = 0; k < 4; k++) {
        let g = smooth_grad(xz + dir[k]);
        div -= dot(g / max(length(g), 0.05), dir[k]);
    }
    return div / (2.0 * r * r);
}

// Verschiebung: Betrag nur an Gefälle, sonst höbe sie die Ebene an.
fn wall_amount(slope: f32) -> f32 {
    return smoothstep(0.55, 1.5, slope) * sw(SW_SURFACE_ROCK);
}

// Wo der Schnee dichter und lückiger liegt, Mittel 0. Form (Dicke, bake.wgsl) und Farbe
// (material.wgsl) fragen dasselbe, sonst säße die Kante der Decke neben ihrer Farbe.
fn snow_patches(xz: vec2<f32>) -> f32 {
    return 0.7 * (cloud(xz * 2.6, 2.6) - 0.5) + 0.35 * (cloud(xz * 9.0 + 4.0, 9.0) - 0.5)
        // Der Wind (West) räumt in Strichen und reißt die Kante auf.
        + 0.55 * sw(SW_SURFACE_LOOSE) * (cloud(vec2<f32>(xz.x * 1.6, xz.y * 5.5) + 47.0, 5.5) - 0.5);
}

// Wie sicher hier eine Decke liegt: ab 0 beginnt sie, bei 1 ist sie voll.
fn snow_hold(xz: vec2<f32>, amount: f32, slope: f32) -> f32 {
    let maps = textureSampleLevel(f_maps, samp_linear, sim_uv(xz), 0.0);
    let hold = 1.35 * amount + 1.6 * max(0.5 - maps.b, 0.0) - 2.2 * max(maps.b - 0.5, 0.0)
        - 1.7 * smoothstep(0.62, 1.25, slope) - 0.16 + snow_patches(xz);
    return (hold - 0.30) / 0.75 - 1.0 + smoothstep(0.02, 0.16, amount);
}

// Dicke der Decke (Welt): in Mulden und Verwehungen tief, zum Rand hin gerundet auf null.
fn snow_depth(xz: vec2<f32>, hold: f32) -> f32 {
    let t = clamp(hold, 0.0, 1.0);
    let drift = smoothstep(0.30, 0.75, cloud(vec2<f32>(xz.x * 0.9, xz.y * 2.6) + 33.0, 2.6));
    return t * (2.0 - t) * (0.060 + 0.110 * drift);
}
