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

fn fresnel(cos_v: f32) -> f32 {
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

fn wave_layer(xz: vec2<f32>, layer: u32, gain: f32, footprint: f32, acc: ptr<function, Waves>) {
    // Je Stufe gedreht, damit sich die Kacheln nicht aufeinander abbilden.
    let a = f32(layer) * 0.9 + 0.3;
    let r = mat2x2<f32>(cos(a), sin(a), -sin(a), cos(a));
    let size = tile_size[layer].x;
    let lod = log2(max(footprint / size * 256.0, 1.0));
    let s = textureSampleLevel(wave_tiles, samp_repeat, (r * xz) / size, layer, lod);
    (*acc).slope += gain * (transpose(r) * s.xy);
    (*acc).height += gain * s.z;
    (*acc).variance += gain * gain * max(s.w - dot(s.xy, s.xy), 0.0);
}

// Kachel mit der Strömung transportiert: drei Phasen mit sin²-Gewicht, die
// Summe hält die Varianz (kein Pulsieren des Kontrasts).
fn flow_waves(xz: vec2<f32>, v: vec2<f32>, layer: u32, gain: f32, footprint: f32, acc: ptr<function, Waves>) {
    let period = 1.6;
    var part = Waves(vec2<f32>(0.0), 0.0, 0.0);
    var w2 = 0.0;
    for (var i = 0u; i < 3u; i++) {
        let cycle = frame.time.x / period + f32(i) / 3.0;
        let ph = fract(cycle);
        let w = sin(PI * ph) * sin(PI * ph) / 1.5;
        let jump = vec2<f32>(0.37, 0.71) * (floor(cycle) + f32(i) * 5.0);
        wave_layer(xz - v * (ph - 0.5) * period + jump, layer, w * gain, footprint, &part);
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
    let cell = 1.35 * lambda;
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

// Mit der Strömung gezogenes Rauschen: entlang der Stromlinie gemittelt
// (Fäden), in drei Phasen transportiert. x Fäden, y Flocken.
fn flow_streaks(xz: vec2<f32>, v: vec2<f32>, footprint: f32) -> vec2<f32> {
    let period = 2.4;
    let speed = max(length(v), 1e-3);
    let dir = v / speed;
    let scale = 1.0 / 1.7;
    let lod = log2(max(footprint * scale * 512.0, 1.0));
    var acc = vec2<f32>(0.0);
    var w2 = 0.0;
    for (var i = 0u; i < 3u; i++) {
        let cycle = frame.time.x / period + f32(i) / 3.0;
        let ph = fract(cycle);
        let w = sin(PI * ph) * sin(PI * ph) / 1.5;
        // Rückverfolgung in zwei Schritten durch das Strömungsfeld.
        let dt = (ph - 0.5) * period;
        let mid = xz - v * dt * 0.5;
        let q = xz - flow_at(mid).xy * dt + vec2<f32>(0.31, 0.77) * (floor(cycle) + f32(i) * 3.0);
        var s = 0.0;
        for (var k = -2; k <= 2; k++) {
            s += textureSampleLevel(noise_tile, samp_repeat, (q + dir * f32(k) * 0.035) * scale, lod).g;
        }
        acc += w * vec2<f32>(s * 0.2 - 0.5, textureSampleLevel(noise_tile, samp_repeat, q * scale * 1.4, lod).b - 0.5);
        w2 += w * w;
    }
    return acc * inverseSqrt(w2) + 0.5;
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
    return frame.sun_color.rgb * PI * d * g * fresnel(dot(v, h)) * nl;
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

    let level = water_level_at(p.xz);
    if (level < NO_WATER) { discard; }
    let depth_p = level - p.y;

    // Deckung: nah der Schnitt mit dem Bett, fern (Lauf unter wenigen Pixeln)
    // analytisch aus Halbbreite und Uferabstand, mit Mindestbreite.
    let ch = channel_at(p.xz);
    let fl = flow_at(p.xz);
    let half_width = fl.w;
    var cover = smoothstep(0.0, 0.002 + 0.2 * footprint, depth_p);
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
    let at_sea = mix(1.0, smoothstep(-0.25, 0.7, coast.x), inside) * smoothstep(0.12, 0.02, abs(level - sea_y));
    let fe = flow_at(e.xz);
    let river = (1.0 - at_sea) * select(0.0, 1.0 - smoothstep(-0.02, 0.3, channel_at(e.xz).shore), fe.w > 1e-3);
    let lake = max(1.0 - at_sea - river, 0.0);
    let speed = length(fe.xy);
    let dir = fe.xy / max(speed, 1e-4);

    // Oberfläche.
    var w = Waves(vec2<f32>(0.0), 0.0, 0.0);
    var foam = 0.0;
    if (at_sea > 0.0 && sw_on(SW_WATER_WAVES)) {
        // Im Flachen wird die Dünung kürzer und leiser, die Brandung übernimmt.
        let calm = mix(0.35, 1.0, smoothstep(0.0, 3.0, mix(4.0, coast.x, inside)));
        for (var l = 0u; l < 3u; l++) {
            wave_layer(e.xz, l, at_sea * calm, footprint, &w);
        }
    }
    if (lake > 0.0 && sw_on(SW_WATER_WAVES)) {
        wave_layer(e.xz, 1u, lake * 0.16, footprint, &w);
        wave_layer(e.xz, 2u, lake * 0.35, footprint, &w);
    }
    var streak = vec2<f32>(0.5);
    if (river > 0.0) {
        let che = channel_at(e.xz);
        let rapid = river * clamp(max(fe.z, che.riffle * smoothstep(0.10, 0.45, speed) * 0.6), 0.0, 1.0);
        if (sw_on(SW_WATER_FLOW)) {
            flow_waves(e.xz, fe.xy, 2u, river * mix(0.45, 1.1, smoothstep(0.1, 0.6, speed)), footprint, &w);
            streak = flow_streaks(e.xz, fe.xy, footprint);
            // Glatte und gekräuselte Bahnen längs der Strömung.
            w.slope += river * dir.yx * vec2<f32>(-1.0, 1.0) * (streak.x - 0.5) * 0.35;
        }
        if (rapid > 0.01 && sw_on(SW_WATER_RAPIDS)) {
            let lambda = clamp(0.30 * fe.w + 0.02, 0.035, 0.11);
            let visible = 1.0 - smoothstep(0.25, 0.6, footprint / lambda);
            let s = standing_waves(e.xz, dir, lambda);
            w.slope += s.xy * rapid * 0.09 * visible;
            // Schaum auf den Kämmen und in Fäden stromab.
            let crest = mix(0.5, 0.5 + 0.35 * s.z, visible);
            foam += smoothstep(1.0 - 0.75 * rapid, 1.35 - 0.6 * rapid, crest * 0.7 + streak.x * 0.5 + streak.y * 0.25);
        }
        if (sw_on(SW_WATER_FLOW)) {
            // Schaumlinie am Prallhang: dort läuft die Oberfläche zusammen.
            let edge = exp(-pow((che.shore + 0.16 * fe.w) / (0.10 * fe.w + 0.01), 2.0)) * max(che.side, 0.0);
            foam += river * 0.7 * edge * smoothstep(0.52, 0.72, streak.x);
        }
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
            let s = project(q);
            let sp = vec2<i32>(s.xy * frame.viewport.xy);
            if (all(s.xy > vec2<f32>(0.0)) && all(s.xy < vec2<f32>(1.0))) {
                let hit = world_from_depth(s.xy, depth_at(sp));
                // Nur Grund, der dort wirklich unter Wasser liegt.
                if (depth_at(sp) > 0.0 && hit.y < e.y + 0.002 && distance(hit, q) < 0.15 + 0.5 * distance(q, e)) {
                    bed_color = textureSampleLevel(image_color, samp_linear, s.xy, 0.0).rgb;
                    path = distance(e, q);
                    column = max(e.y - q.y, 0.0);
                }
            }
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
    body.extinction = river * vec3<f32>(24.0, 10.0, 8.5) + lake * vec3<f32>(17.0, 6.0, 4.6)
        + at_sea * vec3<f32>(4.6, 0.80, 0.50) + plume * vec3<f32>(3.0, 3.0, 5.0);
    body.scatter = river * vec3<f32>(0.008, 0.050, 0.062) + lake * vec3<f32>(0.006, 0.040, 0.058)
        + at_sea * vec3<f32>(0.004, 0.034, 0.066);
    body.scatter = mix(body.scatter, vec3<f32>(0.13, 0.17, 0.12), plume * 0.7);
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
    let f = fresnel(nv);
    var r = reflect(ray, n);
    r = normalize(vec3<f32>(r.x, max(r.y, 0.02), r.z));
    var color = under;
    if (sw_on(SW_WATER_REFLECT)) {
        let a2 = clamp(0.0012 + 2.0 * w.variance, 0.0012, 0.5);
        color = mix(under, sky_radiance(r), f) + ggx_sun(n, v, a2) * sun_visibility(e);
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
