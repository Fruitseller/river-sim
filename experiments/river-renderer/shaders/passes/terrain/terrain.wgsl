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
#import "passes/terrain/relief.wgsl"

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
            + relief_read(world_disp, clip_disp, xz, relief_coord(xz, 0.7 * spacing, false)).xyz;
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
    let now_rock = relief_read(world_disp, clip_disp, on.zw, relief_coord(on.zw, 0.7 * spacing, false)).xyz;
    let old_rock = relief_read(old_world_disp, old_clip_disp, on.xy, relief_coord(on.xy, 0.7 * spacing, true)).xyz;
    // Bezugshöhe dieses Stands minus die des vorigen.
    let up = textureSampleLevel(old_step, samp_linear, sim_uv(at.xy), 0.0).xyz;
    var lift = v.xy + left * up.x;
    var slope = v.zw + left.x * up.yz;
    var marked = g.struck > 0.0;
    if (!in_step(g)) {
        let t = frame.settle.xy;
        let sim = sim_of(at.xy);
        lift = vec2<f32>(extra_of(xz, g, t.x, v.x), extra_of(xz, g, t.y, v.y)) + left * (up.x + sim.z);
        // Der eigene Boden folgt V nicht: Dessen Gefälle ist hier das einer Mulde, die noch keiner sieht.
        slope *= 1.0 - own_share(g, t.x);
        marked = marked || g.edge || sim.y != 0.0;
    }
    if (tilts && marked) {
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
}

const SCAN_SCREE: i32 = 2;
const SCAN_MEADOW: i32 = 7;
const SCAN_CLIFF: i32 = 8;

// Scan am Punkt der VERSCHOBENEN Fläche, in zwei Projektionen nach deren Normale (Quilez,
// „Biplanar Mapping"), aufrecht; in der Ferne läuft er über die Mips in sein
// Mittel, also in den gebackenen Ton. `tile` Kachel in Welt.
fn scan_in_space(layer: i32, tile: f32, p: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>, n: vec3<f32>) -> SpaceScan {
    let f = vec2<f32>(1.0, -1.0) / tile;
    let a = abs(n);
    // Wände: xy oder zy; flache Stellen: xz. Die schwächste Achse entfällt.
    // Die Aufsicht gewinnt bis 55°: seitlich projiziert zögen sich die Lagen des Scans über die Flanke.
    var w = pow(a * vec3<f32>(1.0, 1.45, 1.0), vec3<f32>(6.0));
    w = max(w - min(w.x, min(w.y, w.z)), vec3<f32>(0.0));
    w /= w.x + w.y + w.z;
    w *= step(vec3<f32>(0.03), w);
    var alb = vec3<f32>(0.0);
    var bump = vec3<f32>(0.0);
    if (w.x > 0.0) {
        let uv = p.zy * f + 0.37;
        let t = textureSampleGrad(scan_normal, samp_repeat, uv, layer, dx.zy * f, dy.zy * f).rg * 2.0 - 1.0;
        alb += w.x * textureSampleGrad(scan_albedo, samp_repeat, uv, layer, dx.zy * f, dy.zy * f).rgb;
        bump += w.x * vec3<f32>(0.0, t.y, t.x);
    }
    if (w.y > 0.0) {
        let t = textureSampleGrad(scan_normal, samp_repeat, p.xz * f, layer, dx.xz * f, dy.xz * f).rg * 2.0 - 1.0;
        alb += w.y * textureSampleGrad(scan_albedo, samp_repeat, p.xz * f, layer, dx.xz * f, dy.xz * f).rgb;
        bump += w.y * vec3<f32>(t.x, 0.0, t.y);
    }
    if (w.z > 0.0) {
        let t = textureSampleGrad(scan_normal, samp_repeat, p.xy * f, layer, dx.xy * f, dy.xy * f).rg * 2.0 - 1.0;
        alb += w.z * textureSampleGrad(scan_albedo, samp_repeat, p.xy * f, layer, dx.xy * f, dy.xy * f).rgb;
        bump += w.z * vec3<f32>(t.x, t.y, 0.0);
    }
    return SpaceScan(alb / (w.x + w.y + w.z) / scan_mean[layer].rgb, bump * 0.9);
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
    var c = relief_coord(in.xz, 0.9 * foot, false);
    // Der vorige Stand hat eigene Fenster. Wie fein das Relief hier steht, gleitet mit, sonst
    // schaltete der Tausch die Schärfe um, wenn die Kamera inzwischen weiter ist.
    var c_old = c;
    var texel = relief_texel(c);
    if (left > 0.0) {
        c_old = relief_coord(in.xz, 0.9 * foot, true);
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
        c = relief_coord(in.xz, relief_texel(c) * coarser, false);
        texel = relief_texel(c);
        if (left > 0.0) {
            c_old = relief_coord(in.xz, relief_texel(c_old) * coarser, true);
            texel = mix(texel, relief_texel(c_old), left);
        }
    }

    // Wo ein Lauf wandert, kommt der Boden beider Stände von der Seite.
    let at = drifted(in.xz, (1.0 - glides.struck) * glides.shift, rock);
    var light = relief_read(world_light, clip_light, at.zw, c);
    var alb = relief_read(world_albedo, clip_albedo, at.zw, c);
    var w = relief_read(world_weights, clip_weights, at.zw, c);
    if (left > 0.0) {
        light = mix(light, relief_read(old_world_light, old_clip_light, at.xy, c_old), left);
        alb = mix(alb, relief_read(old_world_albedo, old_clip_albedo, at.xy, c_old), left);
        w = mix(w, relief_read(old_world_weights, old_clip_weights, at.xy, c_old), left);
    }
    var n = normalize(light.xyz);
    var albedo = alb.rgb * alb.rgb;
    var sky = light.w;
    var sunlit = w.w;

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
        if (wall > 0.0 && soft_y < 0.12) {
            let at = rock_frame(solid, site);
            let step_ = max(soft_y, 0.012);
            let ds = step_ / strata_period();
            let beds = bed_forms(vec2<f32>(at.s + ds, at.s - ds), solid.xz, massive, soft_y);
            let thick = beds.thick.x;
            let k = w.r * wall * (1.0 - beds_baked(thick, 3.0 * texel * steep)) * resolves(thick, soft_y);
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
                * (1.0 - 0.8 * resolves(0.30, 3.0 * texel * steep));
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
        var g = scan_in_space(SCAN_CLIFF, 0.95, solid, dx * sharper, dy * sharper, n);
        // Zweiter Maßstab in Flecken: eine Kachel allein wiederholt sich auf jedem Rücken sichtbar.
        let other = smoothstep(0.38, 0.62, vnoise(solid.xz * 1.1 + solid.y * 0.7 + 5.0));
        if (other > 0.02) {
            let b = scan_in_space(SCAN_CLIFF, 1.53, solid.zyx + 0.61, dx.zyx * sharper, dy.zyx * sharper, n.zyx);
            g.albedo = mix(g.albedo, b.albedo, other);
            g.bump = mix(g.bump, b.bump.zyx, other);
        }
        // Bruchflächen: aus dem Würfel, in der Qualitätsstufe (2) im Raum gerechnet.
        // Bruch und Korn nur, solange eine Bruchfläche gut zwanzig Bildpunkte misst. Darunter
        // läse sich das Muster als Knitter; fern tragen Pfeiler, Stufen und die großen Platten.
        let fine = mix(0.35, 1.0, 1.0 - smoothstep(0.010, 0.030, long));
        var broken: vec4<f32>;
        if (sw(SW_SURFACE_DETAIL) < 1.5) {
            broken = fracture_at(fracture_tile, samp_repeat, solid, 1.3 * long, massive, lost * smoothstep(1.5, 3.0, stretch), fine);
        } else {
            let f = rock_fracture(solid, 1.3 * long, massive);
            broken = vec4<f32>(f.slope * fine, mix(1.0, 1.15 * (1.0 + 0.50 * f.tone) * (1.0 - 0.35 * f.edge) * (1.0 + 0.30 * f.depth), fine));
        }
        albedo *= mix(vec3<f32>(1.0), g.albedo, 0.85 * fine * w.r);
        albedo *= mix(1.0, broken.w, w.r);
        // Versatz nach außen: die Normale kippt gegen die Ableitung.
        let tilt = g.bump * fine - broken.xyz;
        n = normalize(n + (tilt - n * dot(tilt, n)) * w.r);
    }

    // Rasen und Schutt ebenso, wo das Relief zu grob oder gestreckt ist. Kies und Sand
    // liegen flach und bleiben beim Gebackenen, Schnee hat kein Korn.
    let loose = w.g > 0.5;
    let soft = (1.0 - w.r) * lost * select(1.0, smoothstep(1.15, 1.5, stretch), loose)
        * (1.0 - smoothstep(0.30, 0.42, min(albedo.r, albedo.g)));
    if (soft > 0.03 && sw_on(SW_SURFACE_DETAIL)) {
        var g = scan_in_space(select(SCAN_MEADOW, SCAN_SCREE, loose), 0.40, solid, dx * sharper, dy * sharper, n);
        // In der Wand braucht der Schutt grobe Steine, die feinen verschwimmen zur Schliere.
        let coarse = smoothstep(1.4, 2.2, stretch);
        if (loose && coarse > 0.0) {
            let big = scan_in_space(SCAN_SCREE, 1.25, solid, dx * sharper, dy * sharper, n);
            g.albedo = mix(g.albedo, big.albedo, 0.8 * coarse);
            g.bump = mix(g.bump, 1.3 * big.bump, 0.8 * coarse);
        }
        let grey = dot(g.albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
        albedo *= mix(vec3<f32>(1.0), mix(vec3<f32>(grey), g.albedo, 0.25), 0.8 * soft);
        n = normalize(n + (g.bump - n * dot(g.bump, n)) * (0.6 * soft));
    }

    let snow = min(albedo.r, albedo.g) > 0.42;
    // Böe auf der Wiese, auch wo kein Halm mehr steht. Grün genug und flach heißt Wiese: Rohboden,
    // Schlick und Sand legen sich nicht, dünner Rasen auf einer Felskuppe auch nicht.
    var rough = alb.a;
    var gusty = false;
    let turf = (1.0 - smoothstep(0.05, 0.35, w.r)) * (1.0 - w.g) * smoothstep(0.82, 0.94, albedo.g / max(albedo.r, 1e-4))
        * smoothstep(0.86, 0.95, normalize(light.xyz).y) * select(1.0, 0.0, snow);
    if (turf > 0.05 && sw_on(SW_SURFACE_GUST)) {
        let wind = wind_at(in.world.xz, MEADOW_WIND_HEIGHT, frame.time.x);
        let shimmer = sw(SW_SURFACE_GUST) * turf * meadow_shimmer(in.world.xz, wind, frame.time.x, px);
        albedo = meadow_laid(albedo, shimmer);
        rough = mix(rough, 0.7, 0.3 * min(shimmer, 1.0));
        // Erst was sich merklich ändert, kürzt dem TAAU den Verlauf.
        gusty = shimmer > 0.30;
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
