// Gelände: Instanz = Blatt der Zerlegung (renderer/src/passes/terrain/lod.rs).
// Form, Normale, Verdeckung und Material sind gebacken (Relief-Clipmap, s.
// relief.wgsl); hier wird nur gelesen. Der Vertex steht im RAUM: Fels rückt
// waagrecht aus der Wand, das Profil kann überhängen.
#import "common/surface.wgsl"
#import "common/gbuffer_write.wgsl"
#import "common/relief_shade.wgsl"
#import "common/geology.wgsl"
#import "common/fracture.wgsl"
#import "common/lift.wgsl"
#import "common/meadow_wind.wgsl"
#import "common/meadow_tone.wgsl"
#import "passes/terrain/relief.wgsl"
#import "passes/terrain/loose_detail.wgsl"

// Ganzzahl-Einheiten je Weltkante (lod::UNITS).
override LOD_UNITS: f32 = 1.0;
override LOD_SEG: f32 = 16.0;

// Unterarten in den 4 Flag-Bits des G-Buffers (für Licht und Bewuchs).
const GROUND_WET: u32 = 1u;
const GROUND_SNOW: u32 = 2u;    // auch blankes Eis
const GROUND_GUST: u32 = 4u;    // = FLAG_GUST (common/light.wgsl): die Böe ändert gerade die Farbe
const GROUND_LOOSE: u32 = 8u;   // Schutt, Kies, Sand

@group(3) @binding(10) var scan_albedo: texture_2d_array<f32>;
@group(3) @binding(11) var scan_normal: texture_2d_array<f32>;
@group(3) @binding(12) var<uniform> scan_mean: array<vec4<f32>, 10>;
@group(3) @binding(13) var f_province: texture_2d<f32>;
@group(3) @binding(14) var f_bed: texture_2d<f32>;
@group(3) @binding(15) var fracture_tile: texture_3d<f32>;   // fields/relief/fracture.rs
@group(3) @binding(16) var f_maps: texture_2d<f32>;          // Synthese: R Abfluss, B Abtrag

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,  // ohne `lift`: Ort der Muster, wie sie gebacken sind
    @location(1) xz: vec2<f32>,     // unverschobener Ort: Koordinate des Reliefs
    @location(2) @interpolate(flat) leaf: u32,
    @location(3) lift: vec3<f32>,   // so viel höher gezeichnet, und Gefälle dieses Zuschlags
    @location(4) prev: vec3<f32>,   // Ort im vorigen Bild
}

// Winkel eines Pixels: Pixelgröße in Welt = Abstand · Winkel.
fn pixel_angle() -> f32 {
    return 2.0 * tan(frame.camera.y * 0.5) * frame.viewport.w;
}

struct TerrainPoint {
    world: vec3<f32>,
    xz: vec2<f32>,
    lift: vec3<f32>,
    prev: vec3<f32>,
}

// Übergang aus dem abgelösten Stand: Form, Normale, Verdeckung und Material laufen
// gemeinsam herüber. x = 0 zeigt genau, was der alte Renderer zeigte.
fn settling() -> bool {
    return frame.settle.y < 1.0;
}

// Fläche an einem Gitterpunkt (LOD-Einheiten). Hängt nur am Ort, nicht am Blatt:
// auf gemeinsamen Kanten liefern alle Blätter bitgleich dasselbe.
// `tilts`: auch die Neigung an wandernden Ufern rechnen, sie ist das Teuerste hier.
fn terrain_point(q: vec2<f32>, tilts: bool) -> TerrainPoint {
    let xz = frame.grid.xy + q * ((frame.world.w - 1.0) * frame.world.z / LOD_UNITS);
    let h0 = surface_height_lod(xz, 2.0);
    let dist = distance(frame.camera_pos.xyz, vec3<f32>(xz.x, h0, xz.y));
    let spacing = dist * 2.0 * tan(frame.camera.y * 0.5) * lod_texel() * sw(SW_TERRAIN_PX) * 0.7;
    let lod = surface_level(spacing) - 0.5;
    let v = lift_sim(xz);
    if (!settling()) {
        let now = vec3<f32>(xz.x, surface_height_lod(xz, lod), xz.y)
            + relief_read(world_disp, clip_disp, relief_coord(xz, 0.7 * spacing, false)).xyz;
        return TerrainPoint(now, xz, v.xzw, now + vec3<f32>(0.0, v.y, 0.0));
    }
    let g = glide_at(xz);
    let at = drifted(xz, g.shift, g.clock.x);
    let left = 1.0 - g.clock;
    let now = surface_height_lod(at.zw, lod);
    let old = textureSampleLevel(old_height, samp_linear, sim_uv(at.xy), lod).r;
    // Unter einem Strich gilt sofort der Fels des eigenen Stands.
    let rock = 1.0 - rock_clock(g);
    let on = drifted(xz, (1.0 - g.struck) * g.shift, 1.0 - rock.x);
    let now_rock = relief_read(world_disp, clip_disp, relief_coord(on.zw, 0.7 * spacing, false)).xyz;
    // Bezugshöhe dieses Stands minus die des vorigen.
    let up = textureSampleLevel(old_step, samp_linear, sim_uv(at.xy), 0.0).xyz;
    var lift = v.xy + left * up.x;
    var slope = v.zw + left.x * up.yz;
    var marked = g.struck > 0.0;
    if (!in_step(g)) {
        let t = frame.settle.xy;
        lift = vec2<f32>(extra_of(xz, g, t.x, v.x), extra_of(xz, g, t.y, v.y)) + left * (up.x + swap_of(at.xy));
        // Der eigene Boden folgt V nicht: Dessen Gefälle ist hier das einer Mulde, die noch keiner sieht.
        slope *= 1.0 - own_share(g, t.x);
        // Ebenso das des alten Bodens, wenn das Bild beim Tausch schon weiter war als sein Stand.
        marked = marked || g.edge || missing_of(at.xy) != 0.0 || abs(up.x + swap_of(at.xy)) > 0.02;
    }
    let tilted = tilts && marked;
    var old_rock = now_rock;
    if (tilted || any(rock > vec2<f32>(0.0))) {
        old_rock = relief_read(old_world_disp, old_clip_disp, relief_coord(on.xy, 0.7 * spacing, true)).xyz;
    }
    if (tilted) {
        slope = settle_tilt(xz, g, now_rock.y - old_rock.y, spacing);
    }
    // Der Boden eines wandernden Laufs kam in diesem Bild ein Stück von der Seite.
    let aside = (left.y - left.x) * (at.zw - at.xy);
    let flat = vec3<f32>(xz.x, 0.0, xz.y);
    return TerrainPoint(flat + vec3<f32>(0.0, mix(now, old, left.x), 0.0) + mix(now_rock, old_rock, rock.x), xz,
        vec3<f32>(lift.x, slope),
        flat + vec3<f32>(-aside.x, mix(now, old, left.y) + lift.y, -aside.y) + mix(now_rock, old_rock, rock.y));
}

// `morph`: x Fortschritt, y Schenkel der Elter-Nachbarn (lod.rs `Leaf::morph`).
@vertex
fn vs_main(@location(0) ab: vec2<f32>, @location(1) v0: vec2<f32>, @location(2) v1: vec2<f32>,
           @location(3) v2: vec2<f32>, @location(4) morph: vec2<f32>, @builtin(instance_index) leaf: u32) -> VsOut {
    let q = v0 + ab.x * (v1 - v0) + ab.y * (v2 - v0);
    var p = terrain_point(q, true);
    let odd = (u32(round((ab.x + ab.y) * LOD_SEG)) & 1u) == 1u;
    if (odd && morph.x < 1.0 && sw_on(SW_TERRAIN_MORPH)) {
        // Neuer Vertex: von der Sehne des Elter-Dreiecks auf die Fläche.
        let step_ = select(v1 - v0, v2 - v0, morph.y > 0.5) / LOD_SEG;
        let a = terrain_point(q - step_, false);
        let b = terrain_point(q + step_, false);
        p.world = mix(0.5 * (a.world + b.world), p.world, morph.x);
        p.xz = mix(0.5 * (a.xz + b.xz), p.xz, morph.x);
        // Das Gefälle bleibt das eigene, es gilt am selben Ort.
        p.lift.x = mix(0.5 * (a.lift.x + b.lift.x), p.lift.x, morph.x);
        p.prev = mix(0.5 * (a.prev + b.prev), p.prev, morph.x);
    }
    var o: VsOut;
    o.world = p.world;
    o.xz = p.xz;
    o.leaf = leaf;
    o.lift = p.lift;
    o.prev = p.prev;
    o.pos = frame.view_proj * vec4<f32>(o.world + vec3<f32>(0.0, o.lift.x, 0.0), 1.0);
    return o;
}

struct SpaceScan {
    albedo: vec3<f32>,   // Struktur um 1
    bump: vec3<f32>,
    pit: f32,            // Tiefe unter der mittleren Oberfläche, 0…1: Ritzen und Lücken
}

const BEDS_FAR: f32 = 0.030;
const SCAN_ROCK_BEDDED: i32 = 0;
const SCAN_ROCK_JOINTED: i32 = 1;
const SCAN_SCREE: i32 = 2;
const SCAN_SAND: i32 = 4;
const SCAN_MEADOW: i32 = 7;
const SCAN_CLIFF: i32 = 8;

// Ein Abgriff: rgb Struktur um 1, a Höhe; dazu die Normale.
fn scan_tap(layer: i32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, axis: i32, w: f32, o: ptr<function, SpaceScan>) {
    let c = textureSampleGrad(scan_albedo, samp_repeat, uv, layer, dx, dy);
    (*o).albedo += w * c.rgb;
    (*o).pit += w * clamp((scan_mean[layer].a - c.a) * 3.0, 0.0, 1.0);
    // Fern sind die Normalen über ihre Mips flach gemittelt: der Abgriff lohnt nicht.
    if (dot(dx, dx) + dot(dy, dy) > 1.6e-5) {
        return;
    }
    let t = textureSampleGrad(scan_normal, samp_repeat, uv, layer, dx, dy).rg * 2.0 - 1.0;
    if (axis == 0) {
        (*o).bump += w * vec3<f32>(0.0, t.y, t.x);
    } else if (axis == 1) {
        (*o).bump += w * vec3<f32>(t.x, 0.0, t.y);
    } else {
        (*o).bump += w * vec3<f32>(t.x, t.y, 0.0);
    }
}

// Scan am Punkt der VERSCHOBENEN Fläche, in zwei Projektionen nach deren Normale (Quilez,
// „Biplanar Mapping"), aufrecht; in der Ferne läuft er über die Mips in sein
// Mittel, also in den gebackenen Ton. `tile` Kachel in Welt.
fn scan_in_space(layer: i32, tile: f32, p: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>, n: vec3<f32>) -> SpaceScan {
    let f = vec2<f32>(1.0, -1.0) / tile;
    let a = abs(n);
    // Wände: xy oder zy; flache Stellen: xz. Die schwächste Achse entfällt.
    // Die Aufsicht gewinnt bis 55°: seitlich projiziert zögen sich die Lagen des Scans über die Flanke.
    // Scharfe Grenze: zwei halb durchsichtige Scans übereinander sehen verwaschen aus.
    var w = pow(a * vec3<f32>(1.0, 1.45, 1.0), vec3<f32>(12.0));
    w = max(w - min(w.x, min(w.y, w.z)), vec3<f32>(0.0));
    w /= w.x + w.y + w.z;
    w *= step(vec3<f32>(0.18), w);
    var o = SpaceScan(vec3<f32>(0.0), vec3<f32>(0.0), 0.0);
    if (w.x > 0.0) {
        scan_tap(layer, p.zy * f + 0.37, dx.zy * f, dy.zy * f, 0, w.x, &o);
    }
    if (w.y > 0.0) {
        scan_tap(layer, p.xz * f, dx.xz * f, dy.xz * f, 1, w.y, &o);
    }
    if (w.z > 0.0) {
        scan_tap(layer, p.xy * f, dx.xy * f, dy.xy * f, 2, w.z, &o);
    }
    let sum = w.x + w.y + w.z;
    return SpaceScan(o.albedo / sum / scan_mean[layer].rgb, o.bump / sum, o.pit / sum);
}

// Oktave dazu: Farbe malnehmen, Kontrast `c` steiler oder flacher als im Scan, Ritzen dunkel.
fn scan_add(o: SpaceScan, s: SpaceScan, w: f32, c: f32) -> SpaceScan {
    let tone = pow(max(s.albedo, vec3<f32>(0.05)), vec3<f32>(c)) * (1.0 - 0.50 * s.pit) * 1.10;
    return SpaceScan(o.albedo * mix(vec3<f32>(1.0), tone, w), o.bump + w * s.bump, max(o.pit, w * s.pit));
}

// Fels in drei Maßstäben, jeder nur, wo er mehr als ein paar Bildpunkte je Merkmal hat: die Wand als Ganzes
// (gebankter Scan, 4,6 Welt), Klüfte (1,05) und Korn (0,24). Ohne den großen
// stünden ab mittlerer Entfernung nur weiche Flecken da. `long` Bildpunkt an der Fläche.
fn rock_scan(p: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>, n: vec3<f32>, long: f32) -> SpaceScan {
    var o = SpaceScan(vec3<f32>(1.0), vec3<f32>(0.0), 0.0);
    // Zwei Gesichter in Flecken, sonst wiederholt sich die Kachel auf jedem Rücken.
    let other = smoothstep(0.485, 0.515, vnoise(p.xz * 0.55 + p.y * 0.35 + 5.0));
    let wide = 1.0 - smoothstep(0.05, 0.16, long);
    if (wide > 0.02) {
        if (other < 0.98) {
            o = scan_add(o, scan_in_space(SCAN_ROCK_BEDDED, 4.6, p, dx, dy, n), wide * (1.0 - other), 1.25);
        }
        if (other > 0.02) {
            o = scan_add(o, scan_in_space(SCAN_CLIFF, 5.7, p + 1.7, dx, dy, n), wide * other, 1.35);
        }
    }
    let mid = 1.0 - smoothstep(0.007, 0.016, long);
    if (mid > 0.02) {
        o = scan_add(o, scan_in_space(select(SCAN_CLIFF, SCAN_ROCK_BEDDED, other > 0.5), 1.05, p + 0.61, dx, dy, n), mid, 1.1);
    }
    let near = near_detail(long);
    if (near > 0.02) {
        o = scan_add(o, scan_in_space(SCAN_ROCK_JOINTED, 0.24, p + 0.23, dx, dy, n), 0.8 * near, 1.0);
    }
    return o;
}

fn luma3(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Anteil der feinsten Oktave, 0…1: erst wo ein Texel der 0,95er-Kachel (512²) mehr als einen
// Bildpunkt deckt. `px` Bildpunkt in Welt.
fn near_detail(px: f32) -> f32 {
    return sw(SW_SURFACE_NEAR) * (1.0 - smoothstep(0.0010, 0.0032, px));
}

@fragment
fn fs_main(in: VsOut) -> GBufferOut {
    // Muster im Raum liegen unter einem Strich am gezeigten Ort, sonst zöge er den Fels wie ein Tuch.
    // Dort liegen sie auch im nächsten Stand, der den Strich enthält.
    let solid = in.world + vec3<f32>(0.0, in.lift.x * struck_at(in.xz), 0.0);
    let dx = dpdx(solid);
    let dy = dpdy(solid);
    let ax = dpdx(in.xz);
    let ay = dpdy(in.xz);
    // Bildpunkt im Relief: Fläche des Parallelogramms, höchstens 3:1 gestreckt.
    let major = max(length(ax), length(ay));
    // Schärfer, wie das TAAU auflöst (`lod_bias`).
    let sharper = exp2(lod_bias());
    let foot = max(sqrt(abs(ax.x * ay.y - ax.y * ay.x)), major / 3.0) * sharper;
    let glides = glide_at(in.xz);
    let rock = rock_clock(glides).x;
    let left = 1.0 - rock;
    // Wo ein Lauf wandert, kommt der Boden beider Stände von der Seite.
    let at = drifted(in.xz, (1.0 - glides.struck) * glides.shift, rock);
    var c = relief_coord(at.zw, 0.9 * foot, false);
    // Der vorige Stand hat eigene Fenster. Wie fein das Relief hier steht, gleitet mit, sonst
    // schaltete der Tausch die Schärfe um, wenn die Kamera inzwischen weiter ist.
    var c_old = c;
    var texel = relief_texel(c);
    if (left > 0.0) {
        c_old = relief_coord(at.xy, 0.9 * foot, true);
        texel = mix(texel, relief_texel(c_old), left);
    }
    let px = distance(frame.camera_pos.xyz, in.world) * pixel_angle() * sharper;
    // Das Relief liegt in der Aufsicht: an einer Wand deckt ein Texel `stretch`-mal so
    // viel Höhe wie Breite, sein feines Muster stünde als senkrechte Schliere. Dort
    // zählt nur die grobe Form, das Feine kommt je Bildpunkt aus dem Raum. `lost`: wie viel
    // das Relief hier schuldig bleibt, auch wo die Kamera näher ist als seine feinste Stufe.
    var lost = 0.0;
    var stretch = 1.0;
    if (sw_on(SW_SURFACE_SPACE)) {
        stretch = clamp(length(cross(dx, dy)) / max(abs(ax.x * ay.y - ax.y * ay.x), 1e-12), 1.0, 16.0);
        lost = smoothstep(1.4, 3.5, texel * stretch / px);
        let coarser = mix(1.0, clamp(0.4 * stretch, 1.0, 4.0), lost);
        c = relief_coord(at.zw, relief_texel(c) * coarser, false);
        texel = relief_texel(c);
        if (left > 0.0) {
            c_old = relief_coord(at.xy, relief_texel(c_old) * coarser, true);
            texel = mix(texel, relief_texel(c_old), left);
        }
    }

    var light = relief_read(world_light, clip_light, c);
    var alb = relief_read(world_albedo, clip_albedo, c);
    var w = relief_read(world_weights, clip_weights, c);
    if (left > 0.0) {
        light = mix(light, relief_read(old_world_light, old_clip_light, c_old), left);
        alb = mix(alb, relief_read(old_world_albedo, old_clip_albedo, c_old), left);
        w = mix(w, relief_read(old_world_weights, old_clip_weights, c_old), left);
    }
    var n = normalize(light.xyz);
    var albedo = alb.rgb * alb.rgb;
    var sky = light.w;
    var sunlit = w.w;
    var pit = 0.0;
    let face = normalize(cross(dx, dy) + vec3<f32>(0.0, 1e-9, 0.0));
    // Was hier liegt, sagt der Ton: Schnee ist hell, Sand warm und locker.
    // Heller Kies ist locker (`w.g`), Schnee nie.
    let white = smoothstep(0.24, 0.54, min(albedo.r, albedo.g)) * (1.0 - smoothstep(0.05, 0.40, w.g)) * (1.0 - smoothstep(1.55, 1.95, albedo.r / max(albedo.b, 1e-3)));
    let sand = w.g * (1.0 - w.r) * smoothstep(1.36, 1.48, albedo.r / max(albedo.b, 1e-3))
        * smoothstep(0.07, 0.11, albedo.g) * smoothstep(0.60, 0.80, n.y) * sw(SW_SURFACE_LOOSE);

    // Fels: Bruch und Scan-Struktur je Bildpunkt im Raum, an Wänden unverzerrt.
    if (w.r > 0.05 && sw_on(SW_SURFACE_DETAIL)) {
        let uv = sim_uv(in.xz);
        var site = RockSite(textureSampleLevel(f_bed, samp_linear, uv, 0.0).r, textureSampleLevel(f_province, samp_linear, uv, 0.0).r);
        if (left > 0.0) {
            site.bed = mix(site.bed, textureSampleLevel(old_bed, samp_linear, uv, 0.0).r, left);
            site.province = mix(site.province, textureSampleLevel(old_province, samp_linear, uv, 0.0).r, left);
        }
        let massive = smoothstep(-0.2, 0.8, site.province);
        // Bänke, soweit das Relief sie in der Höhe nicht auflöst: Neigung aus der
        // Differenz über einen Bildpunkt, nur an Wänden (auf Absätzen gibt es keine).
        let steep = 1.0 / max(abs(n.y), 0.1);
        // Erst ab 50° Neigung: auf flacheren Flanken laufen die Lagen als Höhenlinien, von oben
        // gesehen steht dort Holzmaserung.
        let wall = smoothstep(0.64, 0.38, abs(n.y));
        // Von oben auf eine Wand gesehen deckt ein Bildpunkt viel mehr Höhe als Breite. Was dazwischen
        // liegt, bliebe als Haarlinie entlang der Höhenlinien stehen, die Flanke sähe gemasert aus.
        let long = max(px, 0.75 * sharper * max(length(dx), length(dy)));
        let soft_y = 1.3 * long;
        // Fern tragen Terrassen der Höhe und der große Scan die Schichtung, die Rechnung lohnt nur bis hier.
        if (wall > 0.0 && soft_y < BEDS_FAR) {
            let at = rock_frame(solid, site);
            let step_ = max(soft_y, 0.012);
            let ds = step_ / strata_period();
            let beds = bed_forms(vec2<f32>(at.s + ds, at.s - ds), solid.xz, massive, soft_y);
            let thick = beds.thick.x;
            let k = w.r * wall * (1.0 - beds_baked(thick, 3.0 * texel * steep)) * resolves(thick, soft_y) * (1.0 - smoothstep(0.6 * BEDS_FAR, BEDS_FAR, soft_y));
            let tilt = clamp((beds.d.x - beds.d.y) / (2.0 * step_), -1.2, 1.2);
            n = normalize(n - vec3<f32>(0.0, tilt * k, 0.0));
            // Unter einem Vorsprung liegt Schatten, die Fuge ist dunkel.
            albedo *= 1.0 - k * (0.35 * max(beds.throat.x, beds.throat.y) + 0.20 * clamp(tilt, 0.0, 1.0));
            albedo *= 1.0 + 0.30 * k * (0.5 * (beds.tone.x + beds.tone.y) - 0.5);
            // Schichtstufe: was das Relief von ihrer Kante verschleift, dazu der Schatten, den
            // sie unter sich wirft. Er wandert mit der Sonne.
            let ledge = ledge_at(at, solid.xz);
            // In der Rinne ist die Bank durchbrochen, Kante und Schatten enden an der Kerbe.
            var cut = gully_cut(textureSampleLevel(f_maps, samp_linear, uv, 0.0));
            if (left > 0.0) {
                cut = mix(cut, gully_cut(textureSampleLevel(old_maps, samp_linear, uv, 0.0)), left);
            }
            let rest = w.r * wall * ledge.live * (1.0 - smoothstep(0.10, 0.50, cut))
                * (1.0 - 0.8 * resolves(0.30, 3.0 * texel * steep)) * (1.0 - smoothstep(0.6 * BEDS_FAR, BEDS_FAR, soft_y));
            if (rest > 0.02) {
                let rise = LEDGE * (ledge_profile(ledge.s + ds, ledge.foot, soft_y) - ledge_profile(ledge.s - ds, ledge.foot, soft_y)) / (2.0 * step_);
                n = normalize(n - vec3<f32>(0.0, clamp(rise, -1.0, 1.0) * rest, 0.0));
                let sun = frame.sun_dir.xyz;
                let facing = max(dot(sun.xz, n.xz) / max(length(n.xz), 0.1), 0.2);
                let reach = LEDGE * clamp(sun.y / facing, 0.3, 2.0) / strata_period();
                let below = ledge.foot - fract(ledge.s + 0.5);
                let edge = max(soft_y / strata_period(), 0.015);
                let shade = rest * smoothstep(-edge, edge, below) * (1.0 - smoothstep(0.6 * reach, reach + edge, below));
                sunlit *= 1.0 - 0.9 * shade;
                sky *= 1.0 - 0.45 * shade;
            }
        }
        // Die Projektion wählt die glatte Fläche, nicht der Bruch darauf: sonst wechselt sie im Korn.
        let g = rock_scan(solid, dx * sharper, dy * sharper, face, long);
        // Bruchflächen: aus dem Würfel, in der Qualitätsstufe (2) im Raum gerechnet.
        // Bruch und Korn nur, solange eine Bruchfläche gut zwanzig Bildpunkte misst. Darunter
        // läse sich das Muster als Knitter; fern tragen Pfeiler, Stufen und die großen Platten.
        let fine = 1.0 - smoothstep(0.008, 0.022, long);
        var broken: vec4<f32>;
        if (sw(SW_SURFACE_DETAIL) < 1.5) {
            broken = fracture_at(fracture_tile, samp_repeat, solid, 1.3 * long, massive, lost * smoothstep(1.5, 3.0, stretch), fine);
        } else {
            let f = rock_fracture(solid, 1.3 * long, massive);
            broken = vec4<f32>(f.slope * fine, mix(1.0, 1.15 * (1.0 + 0.50 * f.tone) * (1.0 - 0.35 * f.edge) * (1.0 + 0.30 * f.depth), fine));
        }
        albedo *= mix(vec3<f32>(1.0), g.albedo, w.r);
        albedo *= mix(1.0, broken.w, w.r);
        // Ritzen des Scans sehen weniger Himmel und keine flache Sonne.
        pit = g.pit;
        sky *= 1.0 - 0.45 * g.pit * w.r;
        sunlit *= 1.0 - 0.35 * g.pit * w.r;
        // Versatz nach außen: die Normale kippt gegen die Ableitung.
        let tilt = g.bump - broken.xyz;
        n = normalize(n + (tilt - n * dot(tilt, n)) * w.r);
    }

    // Moos und dünner Rasen auf Absätzen: per Bildpunkt, denn es sitzt auf den Schultern der
    // Bruchflächen, die das Relief nicht kennt. Feucht (Rinne, Ufer) dichter, in der Höhe keins.
    // Die grobe Form entscheidet mit: an der Wand selbst hält sich nur in Rissen etwas.
    let seat = 0.6 * normalize(light.xyz).y + 0.4 * n.y + 0.15 * w.b;
    let low = 1.0 - smoothstep(0.40, 0.58, in.world.y / frame.world.x);
    if (w.r > 0.05 && seat > 0.45 && low > 0.0 && sw_on(SW_SURFACE_MOSS)) {
        var patches_ = vnoise(in.world.xz * 2.3 + 71.0) - 0.5;
        var tone = 0.5;
        if (px < 0.02) {
            patches_ += 0.5 * vnoise(in.world.xz * 9.0 + in.world.y * 5.0) - 0.25;
            tone = vnoise(in.world.xz * 14.0);
        }
        let moss = low * smoothstep(0.66, 0.84, seat + 0.38 * patches_) * smoothstep(0.05, 0.4, w.r);
        albedo = mix(albedo, mix(vec3<f32>(0.074, 0.080, 0.026), vec3<f32>(0.118, 0.122, 0.036), tone), 0.72 * moss * min(sw(SW_SURFACE_MOSS), 1.0));
    }

    // Rasen und Schutt ebenso, wo das Relief zu grob oder gestreckt ist. Flacher Kies bleibt
    // in der Ferne beim Gebackenen und bekommt sein Korn erst nah; Sand und Schnee: unten.
    let loose = w.g > 0.5;
    let soft = (1.0 - w.r) * (1.0 - sand) * lost * select(1.0 - smoothstep(0.30, 0.42, min(albedo.r, albedo.g)),
        max(smoothstep(1.15, 1.5, stretch), near_detail(px)), loose);
    // Weiter weg bliebe von der Kachel nur ihr dunkelster Fleck übrig, als Punktraster auf der Kuppe.
    let grained = soft * (1.0 - smoothstep(0.007, 0.018, px));
    if (grained > 0.03 && sw_on(SW_SURFACE_DETAIL)) {
        let soft = grained;
        // Grundstruktur und dicht vor der Kamera eine Körnung. An der steilen Böschung steht der
        // Anbruch als Fels mit Krümeln an: Kiesel lägen dort wie ein Mosaik in der Wand.
        let coarse = smoothstep(1.4, 2.2, stretch);
        let near = near_detail(px);
        let steep_bank = loose && coarse > 0.5;
        let layer = select(select(SCAN_MEADOW, SCAN_SCREE, loose), SCAN_CLIFF, steep_bank);
        let tile = select(0.40, 0.85, steep_bank);
        // Zwei Lagen der Kachel in Flecken, damit sie sich am Hang nicht in Reihen wiederholt.
        let other = smoothstep(0.42, 0.58, vnoise(solid.xz * 4.3 + solid.y * 3.1));
        var g = SpaceScan(vec3<f32>(0.0), vec3<f32>(0.0), 0.0);
        if (other < 0.98) {
            g = scan_in_space(layer, tile, solid, dx * sharper, dy * sharper, face);
        }
        if (other > 0.02) {
            let h = scan_in_space(layer, 1.31 * tile, solid.zyx + 0.17, dx.zyx * sharper, dy.zyx * sharper, face.zyx);
            let k = select(1.0, other, other < 0.98);
            g = SpaceScan(mix(g.albedo, h.albedo, k), mix(g.bump, h.bump.zyx, k), mix(g.pit, h.pit, k));
        }
        if (near > 0.02) {
            let c = scan_in_space(select(select(SCAN_MEADOW, SCAN_SCREE, loose), SCAN_ROCK_JOINTED, steep_bank), select(0.11, 0.21, steep_bank), solid.zyx + 0.41,
                dx.zyx * sharper, dy.zyx * sharper, face.zyx);
            g.albedo *= mix(vec3<f32>(1.0), c.albedo, near * select(0.9, 0.55, steep_bank));
            g.bump += 0.8 * near * c.bump.zyx;
            g.pit = max(g.pit, near * c.pit * select(1.0, 0.6, steep_bank));
        }
        // Eine Böschung aus Schutt ist Anbruch: kantige Brocken statt Körnung.
        if (loose && coarse > 0.0 && sw(SW_SURFACE_NEAR) > 0.0) {
            let broken = fracture_at(fracture_tile, samp_repeat, solid, 1.3 * px, 0.0, 0.7, 1.0);
            g.albedo *= mix(1.0, broken.w, coarse);
            g.bump -= 1.5 * coarse * broken.xyz;
        }
        let grey = dot(g.albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
        albedo *= mix(vec3<f32>(1.0), mix(vec3<f32>(grey), g.albedo, 0.45) * (1.0 - 0.6 * g.pit), soft);
        sky *= 1.0 - 0.4 * g.pit * soft;
        n = normalize(n + (g.bump - n * dot(g.bump, n)) * (0.95 * soft));
    }

    var rough = alb.a;
    if (sand > 0.02 && px < 0.014) {
        // Korn: der Strand-Scan klein gekachelt, dicht davor ein feinerer.
        let g = scan_in_space(SCAN_SAND, 0.21, solid, dx * sharper, dy * sharper, vec3<f32>(0.0, 1.0, 0.0));
        var grain = dot(g.albedo, vec3<f32>(0.333));
        let near = near_detail(px);
        if (near > 0.02) {
            let c = scan_in_space(SCAN_ROCK_JOINTED, 0.05, solid, dx * sharper, dy * sharper, vec3<f32>(0.0, 1.0, 0.0));
            grain *= mix(1.0, dot(c.albedo, vec3<f32>(0.333)), 0.8 * near);
        }
        let d = sand_detail(in.world.xz, in.world.y - frame.grid.w, w.b, grain, px, albedo, rough);
        let on = sand * (1.0 - smoothstep(0.008, 0.014, px));
        albedo = mix(albedo, d.albedo, on);
        rough = mix(rough, d.rough, on);
        let bump = d.bump + 0.35 * g.bump;
        n = normalize(n + (bump - n * dot(bump, n)) * on);
    }
    // Gefälle der Schneedeckung auf der Fläche, aus den Nachbarpixeln (Mikkelsen, „Bump Mapping
    // Unparametrized Surfaces on the GPU"): so bekommt die Decke eine gerundete Kante.
    let wx = dpdx(white);
    let wy = dpdy(white);
    if (white > 0.01 && sw_on(SW_SURFACE_LOOSE)) {
        let cover = snow_cover(in.world.xz, white, pit, n.y, px);
        // Unter dem Rand liegt Fels: gemischte Texel in Schnee und Gestein trennen.
        // Der gemischte Texel ist glatt, das Korn kommt aus dem Fels-Scan: ohne es zöge sich eine
        // gemalte Linie um jeden Fleck.
        var grain = 1.0;
        if (cover < 0.98 && px < 0.03) {
            let g = scan_in_space(SCAN_ROCK_JOINTED, 0.55, solid, dx * sharper, dy * sharper, face);
            grain = mix(clamp(luma3(g.albedo) * (1.0 - 0.6 * g.pit), 0.25, 1.8), 1.0, w.r);
        }
        let bare = min(albedo / max(luma3(albedo), 1e-3), vec3<f32>(1.6)) * min(luma3(albedo), 0.22) * grain * mix(vec3<f32>(1.0), vec3<f32>(1.10, 1.0, 0.88), smoothstep(0.0, 0.3, white));
        let s = snow_detail(in.world.xz, px, max(albedo, vec3<f32>(0.70, 0.735, 0.79) * smoothstep(0.35, 0.9, white)), rough);
        albedo = mix(bare, max(s.albedo, vec3<f32>(0.62, 0.66, 0.72)), cover);
        rough = mix(0.85, s.rough, cover);
        // Schnee füllt auf: der Bruch darunter verschwindet mit der Decke.
        let up = normalize(light.xyz);
        let r1 = cross(dy, up);
        let r2 = cross(up, dx);
        let det = dot(dx, r1);
        var rise = (wx * r1 + wy * r2) * sign(det) / max(abs(det), 1e-9);
        rise *= min(1.0, 40.0 / max(length(rise), 1e-3));
        let shoulder = 1.0 - smoothstep(0.45, 1.0, white);
        let smooth_n = normalize(up + s.bump - up * dot(s.bump, up) - rise * (0.075 * shoulder));
        n = normalize(mix(n, smooth_n, 0.95 * cover));
        // Neben der Decke liegt ihr Schatten auf dem Fels, wenn sie zur Sonne hin steht.
        let toward = dot(normalize(rise + vec3<f32>(1e-5)), normalize(vec3<f32>(frame.sun_dir.x, 0.0, frame.sun_dir.z)));
        let rim = (1.0 - cover) * smoothstep(0.02, 0.50, white);
        sunlit *= 1.0 - 0.85 * rim * smoothstep(0.0, 0.5, toward);
        sky *= 1.0 - 0.40 * rim;
    }
    let snow = min(albedo.r, albedo.g) > 0.42;
    // Böe auf der Wiese, auch wo kein Halm mehr steht. Grün genug und flach heißt Wiese: Rohboden,
    // Schlick und Sand legen sich nicht, dünner Rasen auf einer Felskuppe auch nicht.
    var gusty = false;
    let green = (1.0 - smoothstep(0.05, 0.35, w.r)) * (1.0 - w.g) * smoothstep(0.82, 0.94, albedo.g / max(albedo.r, 1e-4))
        * select(1.0, 0.0, snow);
    let turf = green * smoothstep(0.72, 0.88, normalize(light.xyz).y);
    if (green > 0.0 && sw_on(SW_VEG_MEADOW)) {
        // Zwischen den Halmen ist es dunkel: der Boden darunter schließt die Lücken im Grün. Auch an
        // der Böschung, wo keine mehr stehen: sonst leuchtete sie zwischen ihnen hervor.
        albedo *= 1.0 - 0.38 * green * meadow_near(1.0 / px);
    }
    if (turf > 0.05 && sw_on(SW_SURFACE_GUST)) {
        let wind = wind_at(in.world.xz, MEADOW_WIND_HEIGHT, frame.time.x);
        let shimmer = sw(SW_SURFACE_GUST) * turf * meadow_shimmer(in.world.xz, wind, frame.time.x, px);
        albedo = meadow_laid(albedo, shimmer);
        rough = mix(rough, 0.7, 0.3 * min(shimmer, 1.0));
        // Erst was sich merklich ändert, kürzt dem TAAU den Verlauf.
        gusty = shimmer > 0.80;
    }

    // Boden, der mit einem wandernden Ufer rutscht, während die Pflanzen darauf stehen: Über einen langen
    // Verlauf zöge er deren Bild als Schlieren mit.
    gusty = gusty || length(glides.shift) * (frame.settle.x - frame.settle.y) > 0.1 * px;

    // V erst hier: Relief, Schichten und Scans kennen nur den gebackenen Stand.
    if (frame.sun_dir.w > 0.0 || left > 0.0) {
        n = lift_normal(n, in.lift.yz);
    }
    var s = geo_surface(in.world + vec3<f32>(0.0, in.lift.x, 0.0), n, albedo, rough, select(CLASS_TERRAIN, CLASS_ROCK, w.r > 0.5));
    s.world_prev = in.prev;
    s.flags = select(0u, GROUND_WET, w.b > 0.8) | select(0u, GROUND_LOOSE, w.g > 0.5)
        | select(0u, GROUND_SNOW, snow) | select(0u, GROUND_GUST, gusty);
    if (sw_on(SW_SURFACE_SHADE)) {
        s.instance = relief_shade_pack(sky, sunlit) | relief_moist_pack(w.b);
    }
    if (u32(sw(SW_SURFACE_DEBUG)) == 5u) {
        s.albedo = 0.1 + 0.8 * hash33(vec3<i32>(i32(in.leaf), 1, 2));
    } else if (u32(sw(SW_SURFACE_DEBUG)) == 6u) {
        s.albedo = 0.5 + 0.45 * cos(vec3<f32>(0.0, 2.1, 4.2) + 1.3 * (f32(c.level) + c.blend - c.mip));
    } else if (u32(sw(SW_SURFACE_DEBUG)) == 7u) {
        s.albedo = vec3<f32>(light.w, w.w, 0.0);
    }
    return gbuffer_pack(s);
}
