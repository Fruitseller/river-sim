// Leben im Bild, klein und im Maßstab: Möwen vor der Küste, ein ferner Schwarm, dazu dicht um die
// Kamera Pollen im Gegenlicht, treibende Blätter und Glühwürmchen im Schatten. Ohne Zustand: jede
// Lage folgt aus Nummer und Zeit, ein Bild hängt also nur von seinem Zeitpunkt ab. Was um die
// Kamera schwebt, steht in der Welt und wiederholt sich in einem Kasten, dessen Rand ausblendet.
#import "common/gbuffer_read.wgsl"
#import "common/surface.wgsl"
#import "common/channel.wgsl"
#import "common/light.wgsl"
#import "common/air.wgsl"
#import "generated/life.wgsl"

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) light: vec3<f32>,
    @location(2) @interpolate(flat) alpha: f32,
}

fn random(seed: u32) -> vec4<f32> {
    var v = vec4<u32>(seed, seed ^ 0x9e3779b9u, seed * 0x85ebca6bu, seed + 0x6c078965u);
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.w;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v.w += v.y * v.z;
    v ^= v >> vec4<u32>(16u);
    v.x += v.y * v.w;
    v.y += v.z * v.x;
    return vec4<f32>(v & vec4<u32>(0xffffu)) / 65535.0;
}

fn hidden() -> VsOut {
    return VsOut(vec4<f32>(0.0, 0.0, -1.0, 1.0), vec2<f32>(0.0), vec3<f32>(0.0), 0.0);
}

// Kante eines Pixels am Punkt p (Welteinheiten).
fn pixel_at(p: vec3<f32>) -> f32 {
    return 2.0 * (frame.view_proj * vec4<f32>(p, 1.0)).w / (frame.proj[1][1] * frame.viewport.y);
}

// ---------------------------------------------------------------- Vögel

fn island_middle() -> vec2<f32> {
    return frame.field_rect.xy + 0.5 * frame.field_rect.w;
}

fn ground_or_sea(xz: vec2<f32>, lod: f32) -> f32 {
    return max(surface_height_lod(xz, lod), frame.grid.w);
}

// Möwe k: vier Gruppen zu vieren kreisen im Aufwind vor der Küste.
fn gull_at(k: u32, t: f32) -> vec3<f32> {
    let g = random(7001u + k / 4u);
    let r = random(7101u + k);
    let angle = 6.2831853 * (f32(k / 4u) + 0.6 * g.x) / f32(LIFE_GULLS / 4u);
    let home = island_middle() + (0.40 + 0.06 * g.y) * frame.field_rect.w * vec2<f32>(cos(angle), sin(angle));
    let wide = mix(1.6, 4.2, r.x);
    let turn = 6.2831853 * r.y + t * mix(0.34, 0.46, r.z) / wide * select(-1.0, 1.0, g.z > 0.5);
    let at = home + 0.8 * (r.zw - 0.5) + wide * vec2<f32>(cos(turn), 0.8 * sin(turn));
    return vec3<f32>(at.x, ground_or_sea(home, 6.0) + 0.6 + 1.7 * r.w + 0.35 * sin(0.21 * t + 6.0 * r.x), at.y);
}

fn swarm_middle(t: f32) -> vec2<f32> {
    return island_middle() + frame.field_rect.w * vec2<f32>(0.33 * cos(0.013 * t + 2.2), 0.27 * sin(0.019 * t + 0.4));
}

// Der Schwarm dehnt und dreht sich um seine Mitte; außen folgen die Vögel ihr verspätet.
fn swarm_at(k: u32, t: f32) -> vec3<f32> {
    let r = random(9001u + k);
    let q = random(9501u + k);
    let far = pow(r.x, 0.6);
    let turn = 6.2831853 * r.y + t * mix(0.55, 0.28, far) + 1.4 * sin(0.17 * t + 2.0 * far);
    let late = t - 1.6 * far * r.z;
    let middle = swarm_middle(late);
    let spread = vec2<f32>(2.6 + 0.9 * sin(0.23 * t), 1.5 + 0.6 * sin(0.31 * t + 1.0));
    let at = middle + far * spread * vec2<f32>(cos(turn), sin(turn)) + 0.12 * vec2<f32>(sin(1.3 * t + 9.0 * q.x), cos(1.1 * t + 9.0 * q.y));
    let y = ground_or_sea(swarm_middle(t), 7.0) + 3.2 + 0.9 * (q.z - 0.5) * (1.0 + 0.8 * sin(0.4 * t + 3.0 * far)) + 0.5 * sin(turn);
    return vec3<f32>(at.x, y, at.y);
}

fn bird_at(k: u32, t: f32) -> vec3<f32> {
    if (k < LIFE_GULLS) {
        return gull_at(k, t);
    }
    return swarm_at(k - LIFE_GULLS, t);
}

fn cross3(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    return a.yzx * b.zxy - a.zxy * b.yzx;
}

// Zwölf Ecken: je Flügel ein inneres und ein äußeres Dreieck, die Spitze nach hinten geknickt.
@vertex
fn vs_bird(@builtin(vertex_index) corner: u32, @builtin(instance_index) k: u32) -> VsOut {
    let t = frame.time.x;
    let at = bird_at(k, t);
    let clip = frame.view_proj * vec4<f32>(at, 1.0);
    if (clip.w < frame.camera_pos.w || any(abs(clip.xy) > vec2<f32>(1.1 * clip.w))) {
        return hidden();
    }
    let gull = k < LIFE_GULLS;
    let r = random(5003u + k);
    let half_ = select(0.030, 0.048, gull) * mix(0.85, 1.15, r.x);
    // Nie schmaler als gut zwei Pixel, dafür blasser: ein ferner Vogel flimmert nicht.
    let pixel = pixel_at(at);
    let shown = max(half_, 2.2 * pixel);
    let ahead = bird_at(k, t + 0.15) - at;
    let forward = normalize(ahead + vec3<f32>(1e-5, 0.0, 0.0));
    let later = normalize(bird_at(k, t + 0.6) - bird_at(k, t + 0.45) + vec3<f32>(1e-5, 0.0, 0.0));
    let flat_right = normalize(cross3(forward, vec3<f32>(0.0, 1.0, 0.0)));
    // In die Kurve gelegt.
    let bank = clamp(6.0 * dot(later - forward, flat_right), -0.7, 0.7);
    let up0 = cross3(flat_right, forward);
    let right = normalize(flat_right * cos(bank) - up0 * sin(bank));
    let up = cross3(right, forward);
    // Möwen gleiten und schlagen nur zwischendurch, der Schwarm schlägt fast immer.
    let effort = select(0.75, smoothstep(0.45, 0.9, sin(0.5 * t + 6.2831853 * r.y)), gull);
    let beat = sin(6.2831853 * (select(3.4, 2.1, gull) * t + r.z));
    let inner = 0.34 + 0.55 * effort * beat;
    let outer = inner - 0.30 + 0.35 * effort * cos(6.2831853 * (select(3.4, 2.1, gull) * t + r.z));
    let side = select(-1.0, 1.0, corner >= 6u);
    let elbow = right * side * 0.5 * cos(inner) + up * 0.5 * sin(inner);
    let tip = elbow + right * side * 0.55 * cos(outer) + up * 0.55 * sin(outer) - forward * 0.22;
    var q = array<vec3<f32>, 6>(forward * 0.24, elbow + forward * 0.14, -forward * 0.26,
        elbow + forward * 0.14, tip, elbow - forward * 0.12)[corner % 6u];
    // Von der Seite gesehen ist ein Flügel nur ein Strich: Rumpf und Hinterkante hängen etwas tiefer
    // und nie weniger als gut ein Pixel, sonst verschwände der Vogel genau in Augenhöhe.
    let thick = max(0.16 * shown, 1.3 * pixel) * select(0.0, 1.0, corner % 6u == 2u || corner % 6u == 5u);
    let point = at + q * shown - vec3<f32>(0.0, thick, 0.0);
    var o: VsOut;
    o.pos = frame.view_proj * vec4<f32>(point, 1.0);
    o.uv = vec2<f32>(0.0);
    let sun = select(0.0, terrain_sun_visibility(at) * cloud_sun_transmit(at), sw_on(SW_SUN));
    let mu = dot(normalize(at - frame.camera_pos.xyz), frame.sun_dir.xyz);
    // Gegen die Sonne scheinen die Schwingen durch.
    let lit = sun_light(at.y) * sun * (0.45 + 0.5 * pow(max(mu, 0.0), 4.0)) + 0.8 * sky_irradiance(vec3<f32>(0.0, 1.0, 0.0));
    let air = air_between(at);
    o.light = lit * select(0.04, 0.36, gull) * air.transmit + air.scatter;
    // Dicht vor der Linse deckte ein Vogel für ein Bild den halben Ausschnitt zu.
    o.alpha = min(pow(half_ / shown, 2.0), 1.0) * smoothstep(1.2, 2.6, distance(at, frame.camera_pos.xyz)) * sw(SW_LIFE_BIRDS);
    return o;
}

@fragment
fn fs_bird(in: VsOut) -> @location(0) vec4<f32> {
    let a = clamp(in.alpha, 0.0, 1.0);
    return vec4<f32>(in.light * a, a);
}

// ------------------------------------------------- Pollen, Blätter, Glühwürmchen

// Punkt `home` (0…1) mit Versatz `way`, wiederholt im Kasten `box` um die Kamera.
fn around_camera(home: vec3<f32>, way: vec3<f32>, box: vec3<f32>) -> vec3<f32> {
    let cam = frame.camera_pos.xyz;
    return cam + (fract(home + (way - cam) / box) - 0.5) * box;
}

fn box_fade(p: vec3<f32>, box: vec3<f32>) -> f32 {
    let e = abs(p - frame.camera_pos.xyz) / (0.5 * box);
    return (1.0 - smoothstep(0.70, 1.0, max(e.x, max(e.y, e.z)))) * smoothstep(0.35, 1.0, distance(p, frame.camera_pos.xyz));
}

@vertex
fn vs_mote(@builtin(vertex_index) corner: u32, @builtin(instance_index) k: u32) -> VsOut {
    let cam = frame.camera_pos.xyz;
    // Aus der Höhe gesehen gibt es keins davon.
    if (cam.y - ground_or_sea(cam.xz, 2.0) > 5.0) {
        return hidden();
    }
    let t = frame.time.x;
    let r = random(3001u + k);
    let s = random(4001u + k);
    let leaf = k >= LIFE_POLLEN && k < LIFE_POLLEN + LIFE_LEAVES;
    let fly = k >= LIFE_POLLEN + LIFE_LEAVES;
    let wind = vec3<f32>(WIND_DIR.x, 0.0, WIND_DIR.y);
    var p: vec3<f32>;
    var alpha: f32;
    var radius: f32;
    var tint: vec3<f32>;
    var axis_x = vec3<f32>(frame.inv_view[0].xyz);
    var axis_y = vec3<f32>(frame.inv_view[1].xyz);
    let sway = 0.05 * vec3<f32>(sin(0.7 * t + 9.0 * s.x), 1.4 * sin(0.5 * t + 9.0 * s.y), cos(0.6 * t + 9.0 * s.z));
    if (fly) {
        // Eine jede hält sich an ihrem Fleck auf, dicht über dem Boden.
        let box = vec3<f32>(6.0, 1.0, 6.0);
        p = around_camera(r.xyz, 2.4 * sway, box);
        let ground = surface_height(p.xz);
        p.y = ground + 0.05 + 0.35 * s.w * s.w + 0.04 * sin(0.8 * t + 9.0 * s.x);
        let e = abs(p.xz - cam.xz) / 3.0;
        let wood = textureSampleLevel(field_crown, samp_linear, sim_uv(p.xz), 4.0).a;
        alpha = (1.0 - smoothstep(0.70, 1.0, max(e.x, e.y))) * smoothstep(0.02, 0.12, wood)
            * step(water_level_at(p.xz), ground) * smoothstep(0.14, 0.07, frame.sun_dir.y)
            * pow(max(sin(mix(0.7, 1.2, s.y) * t + 6.2831853 * s.z), 0.0), 3.0) * sw(SW_LIFE_FLIES);
        alpha *= smoothstep(0.5, 1.1, distance(p, cam));
        radius = 0.0030;
        tint = vec3<f32>(0.80, 1.0, 0.22);
    } else if (leaf) {
        let box = vec3<f32>(5.0, 3.0, 5.0);
        p = around_camera(r.xyz, wind * 0.16 * t + vec3<f32>(0.0, -0.075 * t, 0.0) + 2.2 * sway, box);
        let wood = textureSampleLevel(field_crown, samp_linear, sim_uv(p.xz), 4.5).a;
        alpha = box_fade(p, box) * smoothstep(0.6, 1.3, distance(p, cam)) * smoothstep(0.03, 0.15, wood) * sw(SW_LIFE_LEAVES);
        radius = mix(0.009, 0.015, s.w);
        tint = mix(vec3<f32>(0.42, 0.22, 0.03), vec3<f32>(0.22, 0.28, 0.04), s.x);
        // Taumelnd.
        let a = 2.1 * t + 6.2831853 * s.x;
        let b = 1.3 * t + 6.2831853 * s.y;
        axis_x = vec3<f32>(cos(a), sin(a) * sin(b), sin(a) * cos(b));
        axis_y = vec3<f32>(0.0, cos(b), -sin(b)) * 0.6;
    } else {
        let box = vec3<f32>(4.4, 2.6, 4.4);
        p = around_camera(r.xyz, wind * 0.055 * t + vec3<f32>(0.0, 0.012 * t, 0.0) + sway, box);
        alpha = box_fade(p, box) * 0.8 * sw(SW_LIFE_POLLEN);
        radius = mix(0.0026, 0.0062, s.w * s.w);
        tint = vec3<f32>(1.0, 0.92, 0.72);
    }
    if (!fly && alpha > 0.0) {
        // Nahe am Boden und über Land; über Wasser und in der Höhe dünnt es aus.
        let above = p.y - ground_or_sea(p.xz, 1.0);
        alpha *= smoothstep(0.0, 0.05, above) * (1.0 - smoothstep(1.1, 2.0, above));
    }
    if (alpha < 0.004) {
        return hidden();
    }
    let shown = max(radius, 1.1 * pixel_at(p));
    alpha *= pow(radius / shown, 1.5);
    let view = normalize(p - cam);
    var o: VsOut;
    if (fly) {
        o.light = tint * light_globals.meter.x * 22.0;
    } else {
        let up = vec3<f32>(0.0, 1.0, 0.0);
        let sun = select(0.0, terrain_sun_visibility(p) * crown_sun_transmit(shade_point(p, up)) * cloud_sun_transmit(p), sw_on(SW_SUN));
        let mu = max(dot(view, frame.sun_dir.xyz), 0.0);
        // Härchen und Flügel der Samen streuen nach vorn: im Gegenlicht glühen sie, sonst sieht man sie kaum.
        let forward = select(0.10 + 3.6 * pow(mu, 7.0) + 0.9 * mu * mu, 0.5 + 0.9 * mu * mu, leaf);
        o.light = tint * (sun_light(p.y) * sun * forward + select(0.05, 0.8, leaf) * terrain_sky_light(p, up));
        if (!leaf) {
            alpha *= clamp(3.0 * sun * (0.15 + mu), 0.05, 1.0);
        }
    }
    let uv = array<vec2<f32>, 6>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0))[corner % 6u];
    let grown = select(1.0, 1.8, fly);
    o.pos = frame.view_proj * vec4<f32>(p + (axis_x * uv.x + axis_y * uv.y) * shown * grown, 1.0);
    o.uv = uv;
    o.alpha = select(alpha, -alpha, leaf);
    return o;
}

@fragment
fn fs_mote(in: VsOut) -> @location(0) vec4<f32> {
    let r = length(in.uv);
    if (in.alpha < 0.0) {
        // Blatt: spitz zulaufend, fester Rand.
        let a = -in.alpha * smoothstep(1.0, 0.8, abs(in.uv.y) / max(1.0 - in.uv.x * in.uv.x, 0.02));
        return vec4<f32>(in.light * a, a);
    }
    // Heller Kern, weicher Schein: Pollen wie Glühwürmchen.
    let a = in.alpha * (0.25 * exp(-3.5 * r * r) + 0.75 * exp(-14.0 * r * r)) * smoothstep(1.0, 0.7, r);
    return vec4<f32>(in.light * a, min(a, 1.0));
}
