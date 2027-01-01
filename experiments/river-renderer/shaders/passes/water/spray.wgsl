// Gischt: ballistische Partikel und Nebel an Fällen, Aufschlägen und Felsküsten.
// Ohne Zustand, jede Bahn folgt aus Quelle, Nummer und Zeit; ob eine Felsküste
// spritzt, sagt der Schaum der Simulation davor.
#import "common/gbuffer_read.wgsl"
#import "common/surface.wgsl"
#import "common/light.wgsl"
#import "common/air.wgsl"
#import "common/wind.wgsl"
#import "common/live.wgsl"
#import "common/channel.wgsl"
#import "passes/water/sim_atlas.wgsl"

struct Emitter {
    pos: vec3<f32>,
    kind: f32,        // 0 Fall, 1 Aufschlag, 2 Felsküste
    dir: vec2<f32>,
    width: f32,
    strength: f32,    // negativ: Quelle des vorigen Stands
}

@group(3) @binding(0) var<storage, read> emitters: array<Emitter>;
@group(3) @binding(1) var<storage, read> particles: array<vec2<u32>>;  // Quelle, Nummer darin
@group(3) @binding(2) var sim_tracers: texture_2d<f32>;
@group(3) @binding(3) var noise_tile: texture_2d<f32>;
@group(3) @binding(4) var samp_repeat: sampler;
@group(3) @binding(5) var sim_index: texture_2d<u32>;

const STRAND: u32 = 12u;   // Teilchen je Schwade
const COMET: u32 = 0x80000000u;   // Marke in der Nummer: Fetzen des Falls (`vs_comet`)

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) light: vec3<f32>,
    @location(2) @interpolate(flat) alpha: f32,
    @location(3) @interpolate(flat) puff: vec3<f32>,   // Versatz im Rauschen, Radius
    @location(4) bow: vec3<f32>,                       // Sonne auf den Tropfen, für den Regenbogen
    @location(5) ray: vec3<f32>,                       // Blick zum Punkt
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

// Startzahl einer Quelle: hängt am Ort, nicht am Platz in der Liste, sonst finge mit jedem
// neuen Weltstand alle Gischt von vorn an. Ein Aufschlag steht allein und darf wandern, die
// Quellen eines Falls liegen dicht beieinander.
fn seed_of(e: Emitter) -> u32 {
    let at = vec2<u32>(vec2<i32>(floor(e.pos.xz * select(16.0, 2.0, e.kind == 1.0))) + 4096);
    return (at.x * 0x85ebca6bu) ^ (at.y * 0xc2b2ae35u) ^ (u32(e.kind) * 0x27d4eb2fu);
}

// Es spritzt erst, wo das Wasser angekommen ist, und nicht mehr, wo es fort ist.
fn running(e: Emitter) -> f32 {
    if (e.kind == 2.0) {
        return 1.0;
    }
    return front_at(e.pos.xz).fine;
}

// Beim Übergang klingen die alten Quellen aus, während die neuen einsetzen. Dieselbe Quelle in
// beiden Ständen hat dieselbe Startzahl: ihre Teilchen liegen übereinander, zu sehen ist nichts.
fn share_of(old: bool, xz: vec2<f32>) -> f32 {
    let g = settle_at(xz);
    let t = early(g.x);
    // Eine Quelle in einem Bett, das zugeht, versiegt mit dessen Zufluss.
    return select(t, 1.0 - select(t, max(t, cut_from_flow(g.w, g.x, g.z)), g.w > 0.0), old);
}

// Luftbewegung an einem Punkt der Schwade (Welt/s). In der Schlucht kanalisiert: unter
// dem Rand weht es nur längs des Laufs, darüber dreht die Schwade in den freien Wind.
fn draught(at: vec3<f32>, along: vec2<f32>, t: f32) -> vec3<f32> {
    let above = max(at.y - surface_height_lod(at.xz, 1.0), 0.0);
    let w = wind_at(at.xz, above, t);
    // Wände ringsum: Mittel der Höhen über dem Punkt, aus einer groben Stufe des Feldes.
    let walls = smoothstep(0.1, 1.2, surface_height_lod(at.xz, 6.0) - at.y);
    let channelled = along * select(-1.0, 1.0, dot(w.dir, along) >= -0.2);
    let dir = normalize(mix(w.dir, channelled, 0.85 * walls) + vec2<f32>(1e-4, 0.0));
    // In der Enge pfeift es: der Windschatten der Wände gilt dort nur halb.
    let force = 0.10 * w.mean + 1.25 * max(w.gust, 0.55 * walls * wind_gust_free(w));
    return vec3<f32>(dir.x, 0.0, dir.y) * force;
}

// Die Böe ohne Windschatten: was über der Schlucht weht und in sie hineingreift.
fn wind_gust_free(w: Wind) -> f32 {
    return clamp(w.gust / max(1.0 - WIND_LEE * w.shelter, 0.15), 0.0, 1.0);
}

@vertex
fn vs_main(@builtin(vertex_index) corner: u32, @builtin(instance_index) k: u32) -> VsOut {
    var o: VsOut;
    o.pos = vec4<f32>(0.0, 0.0, -1.0, 1.0);
    let p = particles[k];
    var e = emitters[p.x];
    if ((p.y & COMET) != 0u) {
        return comet(e, p.y & 0xffffu, corner);
    }
    let share = share_of(e.strength < 0.0, e.pos.xz);
    e.strength = abs(e.strength);
    if (share <= 0.0) {
        return o;
    }
    // Weit außerhalb des Bilds lohnt keine Bahn.
    let origin = frame.view_proj * vec4<f32>(e.pos, 1.0);
    if (origin.w < -4.0 || any(abs(origin.xy) > vec2<f32>(1.3 * abs(origin.w) + 6.0))) {
        return o;
    }
    let own = seed_of(e) + p.y * 0x9e3779b1u;
    var a = random(own);
    let plunge = e.kind == 1.0;
    // Nebel in Schwaden: je `STRAND` Teilchen teilen Geburt, Ort und Bahn und folgen
    // einander wie Perlen auf der Schnur. Einzeln gestreut ergäben sie einen Ball.
    let link = f32(p.y % STRAND) / f32(STRAND);
    let shared_seed = seed_of(e) + (p.y / STRAND) * 0x6c078965u + 77u;
    let mist = random(shared_seed).x < select(0.38, 0.46, plunge);
    if (mist) {
        a = random(shared_seed + 1u);
    }
    let up = 1.7;   // Schwere im Bildmaßstab
    // Tropfen vom Aufprall fallen ins Becken zurück: ihr Leben endet auf dem Wasser.
    let toss = mix(0.22, 0.85, a.w * a.w) * mix(0.6, 1.0, e.strength);
    var life = mix(0.6, 1.0, a.y) * 0.55;
    if (mist) {
        life = mix(3.0, 6.4, a.y) * select(0.6, 1.0, plunge);
    } else if (e.kind > 0.5) {
        life = 2.0 * toss / up;
    }
    let phase = frame.time.x / life + a.z - select(0.0, 0.10 * link, mist);
    let t = fract(phase);
    let turn_no = u32(i32(floor(phase)) + 65536);
    let r = random(select(own, shared_seed, mist) ^ (turn_no * 0x9e3779b1u));
    let s = random(own + turn_no * 0x2545f491u);

    var strength = e.strength * running(e);
    if (e.kind == 2.0) {
        // Der Brecher vor dem Fels entscheidet; seine Stärke gilt für den ganzen Wurf.
        let foam = atlas_sample(sim_index, sim_tracers, sim_uv(e.pos.xz + e.dir * 0.10)).x;
        strength *= smoothstep(0.25, 0.9, foam);
    }
    let cross = vec2<f32>(-e.dir.y, e.dir.x);
    let ahead = vec3<f32>(e.dir.x, 0.0, e.dir.y);
    let turn = 6.2831853 * r.y;
    let ring = vec3<f32>(cos(turn), 0.0, sin(turn));
    var at = e.pos + vec3<f32>(cross.x, 0.0, cross.y) * (r.x - 0.5) * e.width * 1.05;
    var v = ahead * mix(0.15, 0.5, r.y) + vec3<f32>(0.0, mix(0.02, 0.22, r.z), 0.0);
    if (plunge) {
        // Vom Rand des Aufpralls, nicht aus seiner Mitte: das Becken bleibt offen.
        at = e.pos + ring * e.width * mix(0.35, 0.75, r.x) + ahead * 0.15 * e.width;
        v = ring * mix(0.05, 0.24, r.x) + ahead * 0.10 + vec3<f32>(0.0, toss, 0.0);
    } else if (e.kind == 2.0) {
        at += ahead * 0.05 * s.x;
        v = ahead * mix(-0.05, 0.18, r.y) + vec3<f32>(0.0, toss, 0.0);
    }
    let sec = t * life;
    var radius: f32;
    var alpha: f32;
    var speed = v;
    if (mist) {
        // Eine Schwade löst sich, steigt mit der verdrängten Luft und wird von da an von
        // der Böe geführt, die sie JETZT trifft: vier Schritte entlang ihrer Bahn.
        at += v * vec3<f32>(1.0, 0.35, 1.0) * (1.0 - exp(-2.5 * sec)) / 2.5;
        let dt = 0.25 * sec;
        let born = frame.time.x - sec;
        for (var i = 0; i < 4; i++) {
            speed = draught(at, e.dir, born + (f32(i) + 0.5) * dt);
            speed.y = mix(0.12, 0.24, r.w) * exp(-0.35 * f32(i) * dt) * select(0.4, 1.0, plunge) + 0.12 * length(speed.xz);
            at += speed * dt;
        }
        // Im Wind zerreißt sie schneller.
        let torn = clamp(length(speed.xz) / 0.9, 0.0, 1.0);
        radius = mix(0.024, 0.32, sqrt(t)) * mix(0.5, 1.4, s.y) * mix(0.6, 1.0, strength);
        at += (vec3<f32>(s.x, s.z, s.w) - 0.5) * vec3<f32>(1.0, 0.7, 1.0) * 1.1 * radius;
        // Am Aufprall noch klar, dicht wird sie erst im Aufsteigen: das Becken bleibt offen.
        // Dünn genug, dass man durch alle Schwaden zugleich noch den Aufprall sieht.
        alpha = mix(select(0.060, 0.050, plunge), 0.030, torn) * smoothstep(0.02, 0.45, t) * pow(1.0 - t, 1.2);
    } else {
        at += v * sec + vec3<f32>(0.0, -0.5 * up * sec * sec, 0.0);
        speed = v - vec3<f32>(0.0, up * sec, 0.0);
        radius = mix(0.006, 0.020, s.y * s.y);
        alpha = select(0.22, 0.30, plunge) * smoothstep(0.0, 0.05, t) * (1.0 - smoothstep(0.85, 1.0, t));
    }
    alpha *= smoothstep(0.0, 0.25, strength) * select(step(s.w, 0.25 + 0.75 * strength), 1.0, mist) * share * sw(SW_WATER_SPRAY);
    let clip = frame.view_proj * vec4<f32>(at, 1.0);
    // In der Ferne liegen Dutzende Teilchen auf einem Pixel: ein Teil blendet aus, der Rest deckt mehr.
    let kept = clamp(14.0 / max(clip.w, 1.0), 0.25, 1.0);
    alpha *= smoothstep(kept + 0.12, kept, 1.12 * s.z) * mix(1.0, 1.6, 1.0 - kept);
    if (alpha < 0.002 || clip.w < frame.camera_pos.w) {
        return o;
    }
    // Nie kleiner als ein Pixel, dafür entsprechend blasser.
    let pixel = 2.0 * clip.w / (frame.proj[1][1] * frame.viewport.y);
    let shown = max(radius, 0.8 * pixel);
    alpha *= pow(radius / shown, 2.0);
    // Längs der Bewegung gestreckt: Tropfen werden Striche, Schwaden Fahnen.
    let view = normalize(at - frame.camera_pos.xyz);
    let right = normalize(cross3(view, vec3<f32>(0.0, 1.0, 0.0)));
    let over = cross3(right, view);
    let flat_speed = vec2<f32>(dot(speed, right), dot(speed, over));
    let pace = length(flat_speed);
    let axis = select(vec2<f32>(1.0, 0.0), flat_speed / max(pace, 1e-4), pace > 0.02);
    let stretch = 1.0 + select(min(pace * 0.045 / shown, 4.0), min(0.9 + 3.0 * pace, 2.6), mist);
    let uv = vec2<f32>(f32(corner & 1u), f32(corner >> 1u)) * 2.0 - 1.0;
    let q = (axis * uv.x * stretch + vec2<f32>(-axis.y, axis.x) * uv.y) * shown;
    let point = at + right * q.x + over * q.y;
    o.pos = frame.view_proj * vec4<f32>(point, 1.0);
    o.uv = uv;
    o.alpha = alpha / sqrt(stretch);
    o.puff = vec3<f32>(s.xz, shown);

    // Tröpfchen streuen stark nach vorn. Die Sonne wird an den Ecken gefragt, nicht in der
    // Mitte: an der Schattenkante der Schlucht glüht eine Schwade halb auf.
    let mu = dot(view, frame.sun_dir.xyz);
    let g = 0.55;
    let forward = (1.0 - g * g) / pow(1.0 + g * g - 2.0 * g * mu, 1.5);
    let sun = select(0.0, terrain_sun_visibility(point) * cloud_sun_transmit(at), sw_on(SW_SUN));
    let sky = terrain_sky_light(at, vec3<f32>(0.0, 1.0, 0.0)) + terrain_bounce_light(at, vec3<f32>(0.0, 1.0, 0.0));
    // Im Schatten ist dünner Nebel fast unsichtbar: er zeigt nur das wenige Himmelslicht.
    let lit = sun_light(at.y) * sun * (0.55 + 0.45 * forward) + neutral(sky) * select(0.80, 0.55, mist);
    let air = air_between(at);
    o.light = lit * air.transmit + air.scatter;
    o.bow = sun_light(at.y) * sun * air.transmit * select(0.35, 1.0, mist) * sw(SW_WATER_RAINBOW);
    o.ray = point - frame.camera_pos.xyz;
    return o;
}

// Fallendes Wasser zerfällt in Fetzen mit dichtem Kopf und ausfransendem Schweif. Ein jeder folgt dem
// Spiegel des Falls hinab, ein Stück vor dem Fels; einzelne lösen sich und fliegen im Bogen.
fn comet(e_: Emitter, k: u32, corner: u32) -> VsOut {
    var o: VsOut;
    o.pos = vec4<f32>(0.0, 0.0, -1.0, 1.0);
    var e = e_;
    let share = share_of(e.strength < 0.0, e.pos.xz);
    e.strength = abs(e.strength) * running(e);
    let origin = frame.view_proj * vec4<f32>(e.pos, 1.0);
    if (share <= 0.0 || e.strength < 0.05 || origin.w < -2.0 || any(abs(origin.xy) > vec2<f32>(1.2 * abs(origin.w) + 2.0))) {
        return o;
    }
    let kept = clamp(16.0 / max(origin.w, 1.0), 0.3, 1.0);
    let own = seed_of(e) + k * 0x9e3779b1u;
    let a = random(own);
    if (a.z > kept) {
        return o;
    }
    let life = mix(0.55, 0.95, a.y);
    let phase = frame.time.x / life + a.x;
    let t = fract(phase);
    let r = random(own ^ ((u32(i32(floor(phase)) + 65536)) * 0x9e3779b1u));
    let s = random(own + u32(i32(floor(phase)) + 65536) * 0x2545f491u);
    let sec = t * life;
    let cross = vec2<f32>(-e.dir.y, e.dir.x);
    // Zur Mitte dichter, am Rand einzelne.
    let off = (r.x + r.y - 1.0);
    let loose = step(0.86, s.w);
    // Breiter gestreut als die Quelle meint; was neben dem Wasser läge, entfällt.
    var xz = e.pos.xz + cross * off * e.width * 0.80;
    if (channel_at(xz).shore > mix(-0.012, 0.03, loose)) {
        return o;
    }
    var y = water_level_at(xz);
    var slope = 1.0;
    let pace = mix(1.0, 1.7, s.x) + 1.5 * sec;
    let dt = sec / 4.0;
    for (var i = 0; i < 4; i++) {
        let below = water_level_at(xz + e.dir * 0.04);
        slope = clamp((y - below) / 0.04, 0.0, 12.0);
        xz += e.dir * pace * dt / sqrt(1.0 + slope * slope);
        y = water_level_at(xz);
    }
    let fall = normalize(vec3<f32>(e.dir.x, -slope, e.dir.y));
    let out = normalize(vec3<f32>(e.dir.x * slope, 1.0, e.dir.y * slope));
    let at = vec3<f32>(xz.x, y, xz.y) + out * (mix(0.004, 0.045, r.z * r.z) + loose * 0.20 * sec * r.w)
        + vec3<f32>(cross.x, 0.0, cross.y) * loose * off * 0.25 * sec;
    let clip = frame.view_proj * vec4<f32>(at, 1.0);
    if (clip.w < 2.0 * frame.camera_pos.w || slope < 0.35) {
        return o;
    }
    let view = normalize(at - frame.camera_pos.xyz);
    let right = normalize(cross3(view, vec3<f32>(0.0, 1.0, 0.0)));
    let over = cross3(right, view);
    let flat_way = vec2<f32>(dot(fall, right), dot(fall, over));
    let axis = flat_way / max(length(flat_way), 1e-3);
    let pixel = 2.0 * clip.w / (frame.proj[1][1] * frame.viewport.y);
    let wide = mix(0.005, 0.030, s.y * s.y) * mix(1.0, 0.35, loose) * mix(1.4, 1.0, kept);
    let shown = max(wide, 0.8 * pixel);
    let long = shown * (1.0 + mix(6.0, 13.0, s.z) * length(flat_way) * (0.6 + 0.6 * sec));
    let uv = vec2<f32>(f32(corner & 1u), f32(corner >> 1u)) * 2.0 - 1.0;
    let q = axis * uv.y * long + vec2<f32>(-axis.y, axis.x) * uv.x * shown;
    let point = at + right * q.x + over * q.y;
    o.pos = frame.view_proj * vec4<f32>(point, 1.0);
    // Tiefe ein Stück weiter vorn: sonst schnitte die gewölbte Fläche des Falls die Köpfe gerade ab.
    let nearer = frame.view_proj * vec4<f32>(point - view * min(0.14, 0.3 * clip.w), 1.0);
    o.pos.z = nearer.z / nearer.w * o.pos.w;
    o.uv = uv;
    o.alpha = -mix(0.42, 0.75, r.w) * smoothstep(0.0, 0.25, t) * smoothstep(1.0, 0.70, t) * smoothstep(0.05, 0.4, e.strength)
        * smoothstep(0.35, 0.9, slope) * (wide / shown) * mix(0.55, 1.0, kept) * mix(0.18, 1.0, smoothstep(0.40, 0.58, textureSampleLevel(noise_tile, samp_repeat, e.pos.xz * 0.02 + cross * off * e.width / 1.3, 1.0).r)) / mix(1.0, 1.35, clamp(sw(SW_WATER_VEIL_COUNT) - 1.0, 0.0, 1.0)) * share * sw(SW_WATER_VEIL) * smoothstep(0.3, 0.8, clip.w);
    o.puff = vec3<f32>(s.xz, shown);
    let mu = max(dot(view, frame.sun_dir.xyz), 0.0);
    let sun = select(0.0, terrain_sun_visibility(at) * cloud_sun_transmit(at), sw_on(SW_SUN));
    let sky = terrain_sky_light(at, out) + terrain_bounce_light(at, out);
    // Vorn liegende Fetzen fangen mehr Himmel als die in der Tiefe.
    let lit = neutral(sky) * mix(0.72, 1.12, r.z) + sun_light(at.y) * sun * (0.45 + 1.2 * pow(mu, 4.0));
    let air = air_between(at);
    o.light = lit * 0.90 * air.transmit + air.scatter;
    o.bow = vec3<f32>(0.0);
    o.ray = vec3<f32>(0.0, 1.0, 0.0);
    return o;
}

// Wie `white_balance` in water.wgsl: Weiß im Abendschatten steht nicht blau da.
fn neutral(light: vec3<f32>) -> vec3<f32> {
    return mix(light, dot(light, vec3<f32>(0.25, 0.60, 0.15)) * vec3<f32>(0.985, 1.0, 1.01), 0.62);
}

fn cross3(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    return a.yzx * b.zxy - a.zxy * b.yzx;
}

// Regenbogen: Tropfen werfen die Sonne unter 42° um ihren Gegenpunkt zurück, Rot außen, Blau
// innen; innerhalb des Bogens ist die Gischt heller, unter 51° steht schwach und verkehrt herum
// der zweite. Die Breite trägt Sonnenscheibe und Tropfengröße.
fn rainbow(ray: vec3<f32>) -> vec3<f32> {
    let theta = degrees(acos(clamp(dot(normalize(ray), -frame.sun_dir.xyz), -1.0, 1.0)));
    let first = (vec3<f32>(theta) - vec3<f32>(42.6, 41.4, 40.2)) / 0.75;
    let second = (vec3<f32>(theta) - vec3<f32>(50.2, 51.6, 53.0)) / 1.1;
    let arc = exp(-first * first) + 0.22 * exp(-second * second);
    // Die Farben überlappen: rein wie aus dem Prisma sind sie nie.
    return mix(arc, vec3<f32>(dot(arc, vec3<f32>(0.33))), 0.28) + 0.10 * smoothstep(41.0, 38.0, theta);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (in.alpha < 0.0) {
        // uv.y läuft mit dem Fall: vorn (1) der dichte Kopf, dahinter Fäden, die sich verlieren.
        let y = 0.5 + 0.5 * in.uv.y;
        // Vier Größen von Fasern, alle längs gestreckt; sie fressen den Umriss auf, auch den Kopf.
        let seed = in.puff.xy;
        let bow = textureSampleLevel(noise_tile, samp_repeat, vec2<f32>(in.uv.y * 0.05, 0.3) + seed, 1.0).g - 0.5;
        let x = in.uv.x + 0.6 * bow;
        let broad = textureSampleLevel(noise_tile, samp_repeat, vec2<f32>(x * 0.07, in.uv.y * 0.035) + seed, 0.0).g - 0.5;
        let fibre = textureSampleLevel(noise_tile, samp_repeat, vec2<f32>(x * 0.21, in.uv.y * 0.060) + seed.yx, 0.0).g - 0.5;
        let hair = textureSampleLevel(noise_tile, samp_repeat, vec2<f32>(x * 0.55, in.uv.y * 0.17) + seed + 0.4, 0.0).g - 0.5;
        let head = clamp((y + 0.55 * fibre + 0.35 * hair - 0.55) / 0.45, 0.0, 1.0);
        let width = mix(0.35, 0.95, clamp(y / 0.55, 0.0, 1.0)) * sqrt(max(1.0 - head * head, 0.0)) + 1e-3;
        let body = max(1.0 - x * x / (width * width), -0.6) * (0.30 + 0.45 * y);
        let grain = 1.6 * broad + 1.9 * fibre + 1.5 * hair;
        var c = -in.alpha * smoothstep(0.02, 0.95, body + grain) * smoothstep(1.0, 0.75, abs(in.uv.x)) * smoothstep(0.0, 0.40, y) * smoothstep(1.0, 0.90, y);
        let there = 1.0 / max(depth_at(vec2<i32>(in.pos.xy)), 1e-6);
        let here = 1.0 / max(in.pos.z, 1e-6);
        c *= clamp((there - here) * frame.camera_pos.w / 0.02 + 0.35, 0.0, 1.0);
        if (c < 0.002) { discard; }
        return vec4<f32>(in.light * clamp(0.94 + 0.55 * grain, 0.6, 1.2) * c, c);
    }
    let r = length(in.uv);
    let n = textureSampleLevel(noise_tile, samp_repeat, in.uv * 0.09 + in.puff.xy, 2.0).g;
    // Fransig bis in den Kern: keine Schwade ist ein runder Körper.
    var a = min(in.alpha, 0.95) * smoothstep(1.0, 0.15, r + 1.3 * (n - 0.42));
    // Weicher Schnitt mit dem Gelände dahinter.
    let there = 1.0 / max(depth_at(vec2<i32>(in.pos.xy)), 1e-6);
    let here = 1.0 / max(in.pos.z, 1e-6);
    a *= clamp((there - here) * frame.camera_pos.w / max(in.puff.z, 0.01) + 0.15, 0.0, 1.0);
    if (a < 0.001) { discard; }
    var light = in.light;
    if (dot(in.bow, vec3<f32>(1.0)) > 1e-3) {
        light += 1.3 * in.bow * rainbow(in.ray);
    }
    return vec4<f32>(light * a, a);
}
