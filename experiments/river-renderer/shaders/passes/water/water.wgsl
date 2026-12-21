// EINE Wasserfläche für Fluss, See und Meer: je Pixel wird der Eintritt des
// Sehstrahls in den Spiegel W gesucht (common/channel.wgsl). Die Uferlinie ist
// der Schnitt von W mit dem gezeichneten Bett, es gibt kein Wasser-Mesh.
// Grenze: der Sehstrahl fällt (Kamera über dem Wasser, Blick nicht nach oben).
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"
#import "common/surface.wgsl"
#import "common/channel.wgsl"
#import "common/light.wgsl"

@group(3) @binding(0) var wave_tiles: texture_2d_array<f32>;
@group(3) @binding(1) var samp_repeat: sampler;
@group(3) @binding(2) var coast_field: texture_2d<f32>;    // Abstand zur Küste, Laufzeit
@group(3) @binding(3) var plume_field: texture_2d<f32>;    // Sedimentfahne 0…1
@group(3) @binding(4) var noise_tile: texture_2d<f32>;     // Rauschen: grob, fein, Zellen, Zellen fein
@group(3) @binding(5) var<storage, read> tile_size: array<vec4<f32>>;

struct Out {
    @location(0) color: vec4<f32>,
    // Für zeitliche Filter: xy Bewegung der Oberfläche (uv), z wie stark sich das
    // Muster selbst ändert (reaktiv, 0…1), w Deckung des Wassers.
    @location(1) surface: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

const PI: f32 = 3.14159265;
const SEA_FLOOR: f32 = 3.6;       // Meerestiefe jenseits der Sim-Fläche
const ETA: f32 = 1.0 / 1.333;

fn fresnel_water(cos_v: f32) -> f32 {
    return 0.02 + 0.98 * pow(1.0 - clamp(cos_v, 0.0, 1.0), 5.0);
}

fn project(p: vec3<f32>) -> vec3<f32> {
    let c = frame.view_proj * vec4<f32>(p, 1.0);
    let n = c.xyz / c.w;
    return vec3<f32>(n.x * 0.5 + 0.5, 0.5 - n.y * 0.5, n.z);
}

// Kubischer B-Spline über vier bilineare Abgriffe: das Küstenfeld liegt auf dem
// Sim-Raster, bilinear träten dessen Zellen in den Wellenkämmen hervor.
fn coast_at(xz: vec2<f32>) -> vec2<f32> {
    let n = vec2<f32>(textureDimensions(coast_field));
    let t = sim_uv(xz) * n - 0.5;
    let f = fract(t);
    let b = floor(t);
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let g0 = w0 + w1;
    let p0 = (b - 0.5 + w1 / g0) / n;
    let p1 = (b + 1.5 + w3 / (w2 + w3)) / n;
    let s = textureSampleLevel(coast_field, samp_linear, vec2<f32>(p0.x, p0.y), 0.0).rg * g0.x * g0.y
        + textureSampleLevel(coast_field, samp_linear, vec2<f32>(p1.x, p0.y), 0.0).rg * (1.0 - g0.x) * g0.y
        + textureSampleLevel(coast_field, samp_linear, vec2<f32>(p0.x, p1.y), 0.0).rg * g0.x * (1.0 - g0.y)
        + textureSampleLevel(coast_field, samp_linear, vec2<f32>(p1.x, p1.y), 0.0).rg * (1.0 - g0.x) * (1.0 - g0.y);
    return s;
}

fn inside_world(xz: vec2<f32>) -> f32 {
    let uv = sim_uv(xz);
    let e = min(uv, 1.0 - uv) * frame.field_rect.w;
    return smoothstep(0.0, 4.0, min(e.x, e.y));
}

// --- Wellen -----------------------------------------------------------------

struct Waves {
    slope: vec2<f32>,
    height: f32,
    variance: f32,   // verlorene Steigungsvarianz unter dem Pixel
}

// Fußabdruck eines Pixels auf der Wasserfläche: Achsen quer und längs zum Blick.
struct Footprint {
    across: vec2<f32>,
    along: vec2<f32>,
    mean: f32,
}

fn wave_layer(xz: vec2<f32>, layer: u32, gain: f32, fp: Footprint, acc: ptr<function, Waves>) {
    // Je Stufe gedreht, damit sich die Kacheln nicht aufeinander abbilden.
    let a = f32(layer) * 0.9 + 0.3;
    let r = mat2x2<f32>(cos(a), sin(a), -sin(a), cos(a));
    let size = tile_size[layer].x;
    let s = textureSampleGrad(wave_tiles, samp_repeat, (r * xz) / size, layer, (r * fp.across) / size, (r * fp.along) / size);
    (*acc).slope += gain * (transpose(r) * s.xy);
    (*acc).height += gain * s.z;
    (*acc).variance += gain * gain * max(s.w - dot(s.xy, s.xy), 0.0);
}

// Kachel mit der Strömung transportiert: drei Phasen mit sin²-Gewicht, die
// Summe hält die Varianz (kein Pulsieren des Kontrasts).
fn flow_waves(xz: vec2<f32>, v: vec2<f32>, layer: u32, gain: f32, fp: Footprint, acc: ptr<function, Waves>) {
    let period = 1.6;
    var part = Waves(vec2<f32>(0.0), 0.0, 0.0);
    var w2 = 0.0;
    for (var i = 0u; i < 3u; i++) {
        let cycle = frame.time.x / period + f32(i) / 3.0;
        let ph = fract(cycle);
        let w = sin(PI * ph) * sin(PI * ph) / 1.5;
        let jump = vec2<f32>(0.37, 0.71) * (floor(cycle) + f32(i) * 5.0);
        wave_layer(xz - v * (ph - 0.5) * period + jump, layer, w * gain, fp, &part);
        w2 += w * w;
    }
    let k = inverseSqrt(w2);
    (*acc).slope += part.slope * k;
    (*acc).height += part.height * k;
    (*acc).variance += part.variance * k * k;
}

fn hash2(p: vec2<f32>) -> vec4<f32> {
    let q = fract(vec4<f32>(p.xyxy) * vec4<f32>(0.1031, 0.1030, 0.0973, 0.1099));
    let r = q + dot(q, q.wzxy + 33.33);
    return fract((r.xxyz + r.yzzw) * r.zywx);
}

// Stehende Wellen im Bezug des Betts: Wellenpakete an festen Orten, Kämme quer
// zur örtlichen Strömung. Die Phase zählt ab dem Paketort, deshalb darf sich die
// Richtung räumlich drehen, ohne dass das Muster schert. xy Steigung, z Höhe.
fn standing_waves(xz: vec2<f32>, dir: vec2<f32>, lambda: f32) -> vec3<f32> {
    // Feste Zellen: hinge ihre Größe am Ort, scherte das Raster fern vom
    // Ursprung zu feinen Riefen. Nur die Wellenlänge im Paket ist örtlich.
    let cell = 0.11;
    let base = floor(xz / cell);
    var out = vec3<f32>(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let c = base + vec2<f32>(f32(i), f32(j));
            let h = hash2(c + 17.0);
            let r = xz - (c + h.xy) * cell;
            let turn = (h.z - 0.5) * 1.5;
            let d = vec2<f32>(dir.x * cos(turn) - dir.y * sin(turn), dir.x * sin(turn) + dir.y * cos(turn));
            let k = 2.0 * PI / lambda * mix(0.8, 1.3, h.w);
            let w = exp(-dot(r, r) / (0.42 * cell * cell));
            // Die Pakete schwanken etwas am Ort, sie wandern nicht mit.
            let phase = k * dot(d, r) + h.w * 40.0 + 0.7 * sin(frame.time.x * mix(1.3, 2.4, h.z) + h.x * 6.3);
            out += w * vec3<f32>(-d * k * sin(phase), cos(phase)) * vec3<f32>(lambda, lambda, 1.0);
        }
    }
    return out;
}

// --- Schaum -----------------------------------------------------------------

// Schaumfahnen: Quellen sitzen fest am Bett (Steine, Schwellen), der Schaum
// zieht stromab und zerfällt. Statt einer Simulation wird die Stromlinie
// rückwärts abgelaufen und eingesammelt, was sie an Quellen passiert hat, das
// ist die stationäre Lösung der Transportgleichung. Kein Zustand, kein Pulsieren.
fn foam_tails(xz: vec2<f32>, lod: f32) -> f32 {
    var q = xz;
    var sum = 0.0;
    var left = 1.0;
    let turn = frame.time.x * 0.45;
    for (var k = 0; k < 14; k++) {
        let f = flow_at(q);
        let speed = max(length(f.xy), 1e-3);
        let n = textureSampleLevel(noise_tile, samp_repeat, q / 2.7, lod);
        let m = textureSampleLevel(noise_tile, samp_repeat, q / 3.9 + 0.37, lod - 0.5);
        // Stein: Zellmitte; ob er schäumt, entscheidet das Weißwasser am Ort.
        // Die Schwelle wabert langsam, die Fahnen werden mal länger, mal kürzer.
        let stones = 0.75 * smoothstep(0.40, 0.05, n.b) + 0.55 * smoothstep(0.36, 0.05, m.a);
        let gate = smoothstep(0.90, 0.45, n.g - 0.75 * f.z + 0.55 + 0.05 * sin(turn + n.r * 40.0));
        sum += stones * gate * left * smoothstep(0.02, 0.15, f.z);
        let step_len = 0.022;
        left *= exp(-step_len / (0.05 + 0.32 * speed));
        q -= f.xy / speed * step_len;
    }
    return sum * 0.55;
}

// Feines Netz aus Blasenrändern, mit der Strömung in drei Phasen transportiert.
fn foam_net(xz: vec2<f32>, v: vec2<f32>, lod: f32) -> f32 {
    let period = 1.8;
    var acc = 0.0;
    var w2 = 0.0;
    for (var i = 0u; i < 3u; i++) {
        let cycle = frame.time.x / period + f32(i) / 3.0;
        let ph = fract(cycle);
        let w = sin(PI * ph) * sin(PI * ph) / 1.5;
        let q = xz - v * (ph - 0.5) * period + vec2<f32>(0.31, 0.77) * (floor(cycle) + f32(i) * 3.0);
        let n = textureSampleLevel(noise_tile, samp_repeat, q / 1.15, lod + 1.2);
        acc += w * (0.6 * n.a + 0.4 * n.g - 0.48);
        w2 += w * w;
    }
    return clamp(acc * inverseSqrt(w2) * 1.6 + 0.5, 0.0, 1.0);
}

// Glatte und gekräuselte Bahnen: entlang der Stromlinie gemitteltes Rauschen.
fn flow_lanes(xz: vec2<f32>, lod: f32) -> f32 {
    var q = xz;
    var s = 0.0;
    for (var k = 0; k < 8; k++) {
        let f = flow_at(q).xy;
        s += textureSampleLevel(noise_tile, samp_repeat, q / 2.1, lod).g;
        q -= f / max(length(f), 1e-3) * 0.075;
    }
    return clamp((s / 8.0 - 0.5) * 2.6 + 0.5, 0.0, 1.0);
}

// --- Brandung ---------------------------------------------------------------

// Wellenzüge laufen auf den Isolinien der Laufzeit zur Küste (coast.y): im
// Flachen langsamer, deshalb drehen die Kämme zum Strand. x seit dem Kamm
// vergangene Phase 0…1 am festen Ort, y Stärke des Zugs.
fn breaker(coast: vec2<f32>, xz: vec2<f32>) -> vec2<f32> {
    let period = 3.4;
    let n = textureSampleLevel(noise_tile, samp_repeat, xz / 7.3, 0.0);
    let m = textureSampleLevel(noise_tile, samp_repeat, xz / 2.1 + 0.3, 1.0);
    // Kämme sind nie exakt parallel: Versatz und Lücken längs der Küste.
    let phase = (frame.time.x + coast.y) / period + 0.9 * n.r + 0.22 * m.r;
    let group = textureSampleLevel(noise_tile, samp_repeat, xz / 9.7 + vec2<f32>(0.17, 0.53) * floor(phase), 0.0).g;
    return vec2<f32>(fract(phase), smoothstep(0.38, 0.62, group + 0.25 * (m.g - 0.5)));
}

// Auf- und Ablauf am Strand: der Meeresspiegel hebt sich mit jedem Kamm, die
// Uferlinie wandert über den echten Hang.
fn swash(coast: vec2<f32>, xz: vec2<f32>, level: f32) -> f32 {
    if (!sw_on(SW_WATER_SURF) || abs(coast.x) > 0.6 || abs(level - frame.grid.w) > 0.02) {
        return 0.0;
    }
    let b = breaker(vec2<f32>(coast.x, 0.0), xz);
    let up = pow(1.0 - b.x, 2.0) * smoothstep(0.0, 0.12, b.x);
    return 0.020 * up * (0.4 + 0.6 * b.y) * (1.0 - smoothstep(0.1, 0.6, abs(coast.x)));
}

// --- Spiegelung des Geländes ------------------------------------------------

// Strahl über das Höhenfeld, Schrittweite wächst; Treffer im Bild nachschlagen,
// sonst die mittlere Hangfarbe. w = 1 bei Treffer.
fn terrain_reflection(e: vec3<f32>, r: vec3<f32>) -> vec4<f32> {
    var t = 0.05;
    var before = 0.0;
    for (var i = 0; i < 28; i++) {
        let q = e + r * t;
        let gap = q.y - surface_height_lod(q.xz, clamp(log2(t * 6.0), 0.0, 5.0));
        if (gap < 0.0) {
            // Treffer eingrenzen, sonst zeichnen die Schritte Höhenlinien.
            var far = t;
            for (var j = 0; j < 6; j++) {
                let mid = 0.5 * (before + far);
                let c = e + r * mid;
                if (c.y < surface_height_lod(c.xz, clamp(log2(t * 6.0), 0.0, 5.0))) { far = mid; } else { before = mid; }
            }
            let hit = e + r * far;
            // Flache Küste und der eigene Beckenrand spiegeln sich nicht.
            if (hit.y < e.y + 0.02) { before = t; t += 0.06 + 0.12 * t; continue; }
            let s = project(hit);
            var c = vec3<f32>(0.045, 0.055, 0.035) * irradiance(hit, normalize(vec3<f32>(-r.x, 0.8, -r.z)));
            if (all(s.xy > vec2<f32>(0.0)) && all(s.xy < vec2<f32>(1.0)) && s.z > 0.0) {
                let d = depth_at(vec2<i32>(s.xy * frame.viewport.xy));
                let seen = world_from_depth(s.xy, d);
                let ok = 1.0 - smoothstep(0.3, 1.2, distance(seen, hit) / (0.2 + 0.25 * t));
                c = mix(c, textureSampleLevel(image_color, samp_linear, s.xy, 0.0).rgb, ok * step(1e-7, d));
            }
            return vec4<f32>(c, 1.0);
        }
        before = t;
        t += max(0.5 * gap, 0.06 + 0.12 * t);
        if (t > 60.0 || q.y > 20.0) { break; }
    }
    return vec4<f32>(0.0);
}

// --- Optik ------------------------------------------------------------------

struct Body {
    extinction: vec3<f32>,   // je Welteinheit
    scatter: vec3<f32>,      // Rückstreu-Albedo der unendlichen Säule
}

fn ggx_sun(n: vec3<f32>, v: vec3<f32>, a2: f32) -> vec3<f32> {
    let l = frame.sun_dir.xyz;
    let h = normalize(l + v);
    let nl = max(dot(n, l), 0.0);
    let nv = max(dot(n, v), 0.02);
    let nh = max(dot(n, h), 0.0);
    let d = a2 / (PI * pow(nh * nh * (a2 - 1.0) + 1.0, 2.0));
    let g = 0.5 / (nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2) + 1e-5);
    // Godots Konvention: sun_color enthält das π der Bestrahlung schon.
    return frame.sun_color.rgb * PI * d * g * fresnel_water(dot(v, h)) * nl;
}

@fragment
fn fs_main(in: FullscreenOut) -> Out {
    let pix = vec2<i32>(in.pos.xy);
    let cam = frame.camera_pos.xyz;
    let ray = view_ray(in.uv);
    let raw_depth = depth_at(pix);
    let sea_y = frame.grid.w;

    // Getroffener Grund P; über leerem Himmel der Meeresboden.
    var p: vec3<f32>;
    var on_ground = false;
    if (raw_depth > 0.0) {
        p = world_at(pix);
        let cls = textureLoad(gb_id, pix, 0).r >> 28u;
        on_ground = cls == CLASS_TERRAIN || cls == CLASS_ROCK || cls == CLASS_BED;
    } else {
        if (ray.y > -1e-4) { discard; }
        let t = (sea_y - cam.y) / ray.y;
        if (t > frame.camera.x) { discard; }
        p = cam + ray * (t + SEA_FLOOR / -ray.y);
    }
    let dist = distance(cam, p);
    let pixel = 2.0 * tan(0.5 * frame.camera.y) * frame.viewport.w * dist;
    let steep = max(-ray.y, 0.08);
    let footprint = pixel / sqrt(steep);
    let ground_dir = normalize(ray.xz + vec2<f32>(1e-6, 0.0));
    let fp = Footprint(vec2<f32>(-ground_dir.y, ground_dir.x) * pixel, ground_dir * pixel / max(-ray.y, 0.01), footprint);

    // Uferlinie vom Höhenfeld statt vom Geländegitter: ein paar Schritte
    // entlang des Strahls auf die feinste Fläche.
    if (on_ground && footprint < 0.06) {
        var t = 0.0;
        for (var i = 0; i < 3; i++) {
            let q = p + ray * t;
            let e = 0.5 * surface_texel();
            let gx = surface_height(q.xz + vec2<f32>(e, 0.0)) - surface_height(q.xz - vec2<f32>(e, 0.0));
            let gz = surface_height(q.xz + vec2<f32>(0.0, e)) - surface_height(q.xz - vec2<f32>(0.0, e));
            let slope = min(ray.y - dot(vec2<f32>(gx, gz) / (2.0 * e), ray.xz), -0.1);
            t = clamp(t - (q.y - surface_height(q.xz)) / slope, -0.12, 0.12);
        }
        p += ray * t;
    }

    var level = water_level_at(p.xz);
    if (level < NO_WATER) { discard; }
    let coast_p = coast_at(p.xz);
    level += swash(coast_p, p.xz, level);

    // Deckung: nah der Schnitt mit dem Bett, fern (Lauf unter wenigen Pixeln)
    // analytisch aus Halbbreite und Uferabstand, mit Mindestbreite.
    let ch = channel_at(p.xz);
    let fl = flow_at(p.xz);
    let half_width = fl.w;
    var depth_p = level - p.y;
    // Steiles Ufer: die Wand ist schmaler als ein Texel und stünde als Treppe im
    // Wasser. Dort zählt der (glatte) Uferabstand an der Stelle, wo der Strahl
    // die Spiegelebene trifft; davor liegendes Gelände verdeckt weiter.
    let plane = cam + ray * ((level - cam.y) / min(ray.y, -1e-3));
    let edge = channel_at(plane.xz);
    // Ebenso Bäche von zwei, drei Texeln Breite: ihr Bett kennt das Raster nur als
    // Perlenschnur, der Uferabstand ist dagegen linear und bleibt eine Linie.
    let narrow = select(0.0, 1.0 - smoothstep(0.06, 0.11, half_width), half_width > 1e-3);
    let wall = max(smoothstep(0.0, 0.3, edge.side) * select(0.0, 1.0, half_width > 0.04), narrow)
        * (1.0 - smoothstep(1.5, 3.0, abs(edge.shore) / surface_texel()))
        * select(0.0, 1.0, distance(cam, plane) < dist + 2.5 * surface_texel());
    var cover = smoothstep(0.0, 0.002 + 0.2 * footprint, depth_p);
    cover = mix(cover, clamp(0.5 - edge.shore / footprint, 0.0, 1.0), wall);
    depth_p = max(depth_p, 0.0);
    let is_channel = half_width > 1e-3 && ch.shore < 1.0;
    if (is_channel) {
        let near = smoothstep(2.5, 6.0, 2.0 * half_width / footprint);
        let min_half = 0.5 * sw(SW_WATER_MIN_PX) * footprint;
        let r = ch.shore + half_width;
        let far_cover = clamp((max(half_width, min_half) - r) / footprint + 0.5, 0.0, 1.0)
            * min(half_width / min_half, 1.0);
        cover = mix(max(far_cover, cover * step(0.05, ch.shore)), cover, near);
    }
    if (cover < 0.004) { discard; }

    // Eintritt in den Spiegel, zwei Newton-Schritte (Spiegelgefälle).
    var t_in = dist - max(depth_p, 0.0) / steep;
    for (var i = 0; i < 2; i++) {
        let q = cam + ray * t_in;
        t_in = clamp(t_in + (q.y - max(water_level_at(q.xz), p.y)) / steep, max(dist - 40.0, 0.0), dist);
    }
    let e = cam + ray * t_in;

    // Was für ein Wasser ist das?
    let coast = coast_at(e.xz);
    let inside = inside_world(e.xz);
    let fe = flow_at(e.xz);
    let near_sea = smoothstep(0.12, 0.03, abs(level - sea_y));
    let river = select(0.0, 1.0 - smoothstep(-0.02, 0.3, channel_at(e.xz).shore), fe.w > 1e-3) * inside
        * (1.0 - near_sea * smoothstep(-0.25, 0.12, coast.x));
    let at_sea = near_sea * (1.0 - river);
    let lake = 1.0 - at_sea - river;
    let speed = length(fe.xy);
    let dir = fe.xy / max(speed, 1e-4);

    // Oberfläche.
    var w = Waves(vec2<f32>(0.0), 0.0, 0.0);
    var foam = 0.0;
    var aeration = 0.0;
    if (at_sea > 0.0 && sw_on(SW_WATER_WAVES)) {
        // Im Flachen wird die Dünung kürzer und leiser, die Brandung übernimmt.
        let calm = mix(0.35, 1.0, smoothstep(0.0, 3.0, mix(4.0, coast.x, inside)));
        // Böen: Felder rauen und glatten Wassers, viel größer als die Wellen.
        let drift = frame.time.x * vec2<f32>(0.004, 0.0025);
        let gust = textureSampleLevel(noise_tile, samp_repeat, e.xz / 137.0 + drift, log2(max(footprint / 137.0 * 512.0, 1.0))).r;
        let wind = mix(0.45, 1.35, smoothstep(0.35, 0.65, gust));
        wave_layer(e.xz, 0u, at_sea * calm, fp, &w);
        wave_layer(e.xz, 1u, at_sea * calm * wind, fp, &w);
        wave_layer(e.xz, 2u, at_sea * calm * wind, fp, &w);
    }
    if (lake > 0.0 && sw_on(SW_WATER_WAVES)) {
        wave_layer(e.xz, 1u, lake * 0.16, fp, &w);
        wave_layer(e.xz, 2u, lake * 0.35, fp, &w);
    }
    if (river > 0.0) {
        let che = channel_at(e.xz);
        // Gefälle des Spiegels selbst: Rutschen und Stufen kippen die Fläche.
        let h = 0.03;
        let tilt = vec2<f32>(water_level_at(e.xz + vec2<f32>(h, 0.0)) - water_level_at(e.xz - vec2<f32>(h, 0.0)),
            water_level_at(e.xz + vec2<f32>(0.0, h)) - water_level_at(e.xz - vec2<f32>(0.0, h))) / (2.0 * h);
        let fall = length(tilt) * step(che.shore, -h);
        // Kleine Spiegelunterschiede (Zusammenflüsse) bleiben unsichtbar.
        w.slope += river * clamp(tilt, vec2<f32>(-3.0), vec2<f32>(3.0)) * smoothstep(0.15, 0.6, fall);

        let lod = log2(max(footprint / 2.7 * 512.0, 1.0));
        if (sw_on(SW_WATER_FLOW)) {
            let lane = flow_lanes(e.xz, lod);
            // Transport mit geglätteter Strömung: an Zusammenflüssen und Ufern
            // staucht das volle Gefälle der Geschwindigkeit das Muster zu Riefen.
            let v = flow_at_lod(e.xz, 2.5).xy;
            let ruffle = mix(0.35, 1.5, lane) * mix(0.4, 1.0, smoothstep(0.08, 0.5, speed));
            flow_waves(e.xz, v, 2u, river * ruffle, fp, &w);
            flow_waves(e.xz * 0.45, v * 0.45, 2u, river * ruffle * 0.7, fp, &w);
            // Luftblasen: hinter Schwellen und in schnellen Bahnen streut das
            // Wasser heller.
            aeration = river * clamp(0.55 * smoothstep(0.05, 0.6, flow_at_lod(e.xz, 3.0).z)
                + 0.45 * smoothstep(0.55, 1.0, lane) * smoothstep(0.12, 0.4, speed), 0.0, 1.0);
        }
        if (sw_on(SW_WATER_RAPIDS)) {
            let white = clamp(fe.z, 0.0, 1.0);
            if (white > 0.02) {
                let lambda = clamp(0.22 * fe.w + 0.035, 0.04, 0.10);
                let visible = 1.0 - smoothstep(0.25, 0.6, footprint / lambda);
                w.slope += river * standing_waves(e.xz, dir, lambda).xy * white * 0.10 * visible;
            }
            let tails = foam_tails(e.xz, lod);
            let net = foam_net(e.xz, fe.xy, lod);
            foam = river * smoothstep(0.08, 0.95, tails * mix(0.25, 1.6, net * net));
            // Im freien Fall ist alles weiß, nur in Strähnen dichter.
            let drop = smoothstep(mix(0.4, 0.5, smoothstep(0.03, 0.12, fe.w)), 1.8, fall);
            let solid = max(drop, smoothstep(0.75, 1.0, fe.z));
            foam = max(foam, river * solid * (0.45 + 0.55 * net));
        }
    }
    var surf = 0.0;
    if (at_sea > 0.0 && inside > 0.0 && coast.x < 2.5 && sw_on(SW_WATER_SURF)) {
        let b = breaker(coast, e.xz);
        let bed = sea_y - surface_height_lod(e.xz, 2.0);
        // Der Kamm bricht, wo das Wasser flacher als etwa seine Höhe wird, und
        // zieht dahinter einen Schaumteppich nach, der in Zellen zerfällt.
        let gate = smoothstep(0.30, 0.10, bed) * b.y * (1.0 - fe.w * 2.0);
        let q = e.xz + 0.05 * vec2<f32>(sin(frame.time.x * 0.9), cos(frame.time.x * 0.7));
        let net = textureSampleLevel(noise_tile, samp_repeat, q / 1.3, log2(max(footprint / 1.3 * 512.0, 1.0)) + 0.5);
        let torn = 0.5 * net.g + 0.5 * net.b;
        let crest = smoothstep(0.0, 0.03, b.x) * exp(-b.x * 11.0);
        let carpet = exp(-b.x * 2.6) * 0.75;
        let wash = smoothstep(0.045, 0.0, depth_p) * 0.9;
        surf = at_sea * max(gate * max(smoothstep(0.75 - crest, 1.0 - 0.7 * crest, torn + 0.35 * crest),
            smoothstep(1.0 - carpet, 1.25 - carpet, torn + 0.12)), wash * smoothstep(0.35, 0.65, torn + 0.25 * b.y));
        // Steile Front, flacher Rücken: Neigung entlang der Laufzeit.
        let d = 0.12;
        let g = vec2<f32>(coast_at(e.xz + vec2<f32>(d, 0.0)).y - coast.y, coast_at(e.xz + vec2<f32>(0.0, d)).y - coast.y) / d;
        let shape = (crest * 1.6 - 0.25) * smoothstep(1.2, 0.1, bed) * (0.3 + 0.7 * b.y);
        w.slope += at_sea * 0.05 * shape * g;
    }
    foam = max(foam, surf);
    // Totale: ein Bach unter wenigen Pixeln zeigt keine Fahnen mehr, wohl aber
    // deren Mittel. Sonst bliebe nur ein dunkler Faden.
    if (is_channel) {
        let far = 1.0 - smoothstep(2.5, 6.0, 2.0 * half_width / footprint);
        foam = max(foam, far * river * (0.10 + 0.35 * smoothstep(0.1, 0.5, fe.z)) * smoothstep(0.08, 0.3, speed));
    }

    let n = normalize(vec3<f32>(-w.slope.x, 1.0, -w.slope.y));
    let v = -ray;

    // Brechung: Sehstrahl unter Wasser verfolgen, im Bild nachsehen, prüfen.
    var bed_color = vec3<f32>(0.0);
    var path = 0.0;
    var column = 0.0;
    if (raw_depth > 0.0 && inside > 0.0) {
        bed_color = color_at(pix);
        path = max(dist - t_in, 0.0);
        column = max(depth_p, 0.0);
        if (sw_on(SW_WATER_REFRACTION) && on_ground) {
            let tr = refract(ray, n, ETA);
            var q = e;
            for (var i = 0; i < 3; i++) {
                let d = max(e.y - surface_height(q.xz), 0.0);
                q = e + tr * (d / max(-tr.y, 0.2));
            }
            // Am Bildrand läuft der Versatz aus, statt ins Leere zu greifen.
            var uv = project(q).xy;
            let margin = min(min(in.uv.x, 1.0 - in.uv.x), min(in.uv.y, 1.0 - in.uv.y));
            uv = in.uv + (uv - in.uv) * smoothstep(0.0, 0.03, margin);
            let d = depth_at(vec2<i32>(uv * frame.viewport.xy));
            let hit = world_from_depth(uv, d);
            // Nur was dort unter dem Spiegel liegt, nicht Ufer oder Baum davor.
            if (d > 0.0 && hit.y < e.y + 0.001 && distance(cam, hit) > t_in) {
                bed_color = textureSampleLevel(image_color, samp_linear, uv, 0.0).rgb;
                path = distance(e, hit);
                column = max(e.y - hit.y, 0.0);
            }
        }
        if (sw_on(SW_WATER_CAUSTICS) && column > 0.0) {
            // Lichtnetz auf dem Grund: zwei gegenläufige Zellmuster, nur im
            // klaren Flachen und in der Nähe.
            let g = p.xz / 0.8;
            let l = log2(max(footprint / 0.8 * 512.0, 1.0));
            let c1 = textureSampleLevel(noise_tile, samp_repeat, g + frame.time.x * vec2<f32>(0.031, 0.022) + 0.25 * w.slope, l).b;
            let c2 = textureSampleLevel(noise_tile, samp_repeat, g * 1.31 - frame.time.x * vec2<f32>(0.024, 0.035), l).b;
            let net = smoothstep(0.38, 0.72, min(c1, c2) + 0.12);
            let gain = smoothstep(0.004, 0.05, column) * exp(-column * 5.0) * (1.0 - smoothstep(0.5, 2.2, l)) * sun_visibility(p);
            bed_color *= 1.0 + gain * (1.3 * net - 0.3);
        }
        if (is_channel && ch.shore < 0.0) {
            // Fern trägt die Solltiefe, das Gitter kennt den Bach nicht mehr.
            column = max(column, ch.depth * (1.0 - smoothstep(2.5, 6.0, 2.0 * half_width / footprint)));
            path = max(path, column);
        }
    }

    // Wasserkörper: Beer-Lambert mit Einfachstreuung, je Gewässer andere Fracht.
    let plume = textureSampleLevel(plume_field, samp_linear, sim_uv(e.xz), 0.0).r * inside * at_sea;
    var body: Body;
    body.extinction = river * vec3<f32>(20.0, 8.5, 7.4) + lake * vec3<f32>(17.0, 6.0, 4.6)
        + at_sea * vec3<f32>(5.2, 1.15, 0.95) + plume * vec3<f32>(3.0, 3.0, 5.0);
    body.scatter = river * vec3<f32>(0.006, 0.036, 0.050) + lake * vec3<f32>(0.005, 0.032, 0.050)
        + at_sea * vec3<f32>(0.003, 0.030, 0.060);
    body.scatter = mix(body.scatter, vec3<f32>(0.13, 0.17, 0.12), plume * 0.7);
    body.scatter = mix(body.scatter, vec3<f32>(0.045, 0.135, 0.145), 0.55 * aeration);
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let light = irradiance(e, up);
    var under: vec3<f32>;
    if (sw_on(SW_WATER_ABSORB)) {
        let deep = body.scatter * light;
        // Das Bett im Bild ist beleuchtet, als läge es trocken: der Weg des
        // Sonnenlichts hinab dämpft zusätzlich.
        let through = exp(-body.extinction * (path + 0.8 * column)) * inside;
        under = mix(deep, bed_color, through * step(1e-6, raw_depth));
    } else {
        under = bed_color;
    }

    // Spiegelung und Glanz.
    let nv = max(dot(n, v), 0.0);
    let f = fresnel_water(nv);
    var r = reflect(ray, n);
    r = normalize(vec3<f32>(r.x, max(r.y, 0.02), r.z));
    var color = under;
    if (sw_on(SW_WATER_REFLECT)) {
        let a2 = clamp(0.0012 + 2.0 * w.variance, 0.0012, 0.5);
        var mirror = sky_radiance(r);
        if (sw_on(SW_WATER_TERRAIN_REFLECTION) && f > 0.025 && inside > 0.0) {
            let t = terrain_reflection(e, r);
            // Schmale Bäche sähen nur ihre eigene Böschung.
            mirror = mix(mirror, t.rgb, t.a * mix(1.0, smoothstep(0.05, 0.16, fe.w), river));
        }
        color = mix(under, mirror, f) + ggx_sun(n, v, a2) * sun_visibility(e);
    }

    foam = clamp(foam, 0.0, 1.0) * sw(SW_WATER_FOAM);
    color = mix(color, vec3<f32>(0.78, 0.82, 0.82) * irradiance(e, normalize(mix(up, n, 0.6))), foam * 0.9);

    let debug = u32(sw(SW_WATER_DEBUG));
    if (debug == 1u) {
        // W − Bett: blau im Wasser, rot knapp trocken.
        color = mix(vec3<f32>(0.6, 0.9, 1.0), vec3<f32>(0.0, 0.05, 0.6), clamp(depth_p / 0.25, 0.0, 1.0));
    } else if (debug == 2u) {
        color = vec3<f32>(fe.xy * 0.8 + 0.5, fe.z);
    } else if (debug == 3u) {
        color = n * 0.5 + 0.5;
    }

    var o: Out;
    o.color = vec4<f32>(mix(color_at(pix), color, cover), 1.0);
    o.depth = max(project(e).z, raw_depth);
    let moved = vec3<f32>(fe.x, 0.0, fe.y) * river * frame.time.y;
    o.surface = vec4<f32>(motion_between(e, e - moved), clamp(foam + 0.4 * river * speed + 0.3, 0.0, 1.0), cover);
    return o;
}
