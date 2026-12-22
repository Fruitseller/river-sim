// Gischt: ballistische Partikel und Nebel an Fällen, Aufschlägen und Felsküsten.
// Ohne Zustand, jede Bahn folgt aus Quelle, Nummer und Zeit; ob eine Felsküste
// spritzt, sagt der Schaum der Simulation davor.
#import "common/gbuffer_read.wgsl"
#import "common/surface.wgsl"
#import "common/light.wgsl"
#import "common/air.wgsl"

struct Emitter {
    pos: vec3<f32>,
    kind: f32,        // 0 Fall, 1 Aufschlag, 2 Felsküste
    dir: vec2<f32>,
    width: f32,
    strength: f32,
}

@group(3) @binding(0) var<storage, read> emitters: array<Emitter>;
@group(3) @binding(1) var<storage, read> particles: array<vec2<u32>>;  // Quelle, Zufallszahl
@group(3) @binding(2) var sim_tracers: texture_2d<f32>;
@group(3) @binding(3) var noise_tile: texture_2d<f32>;
@group(3) @binding(4) var samp_repeat: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) light: vec3<f32>,
    @location(2) @interpolate(flat) alpha: f32,
    @location(3) @interpolate(flat) puff: vec3<f32>,   // Versatz im Rauschen, Radius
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

@vertex
fn vs_main(@builtin(vertex_index) corner: u32, @builtin(instance_index) k: u32) -> VsOut {
    var o: VsOut;
    o.pos = vec4<f32>(0.0, 0.0, -1.0, 1.0);
    let p = particles[k];
    let e = emitters[p.x];
    let a = random(p.y);
    let mist = a.x < select(0.45, 0.6, e.kind == 1.0);
    let life = mix(0.6, 1.0, a.y) * select(select(0.55, 0.85, e.kind == 1.0), 2.6, mist);
    let phase = frame.time.x / life + a.z;
    let t = fract(phase);
    let r = random(p.y ^ (u32(i32(floor(phase)) + 65536) * 0x9e3779b1u));
    let s = random(p.y + u32(i32(floor(phase)) + 65536) * 0x2545f491u);

    var strength = e.strength;
    if (e.kind == 2.0) {
        // Der Brecher vor dem Fels entscheidet; seine Stärke gilt für den ganzen Wurf.
        let foam = textureSampleLevel(sim_tracers, samp_linear, sim_uv(e.pos.xz + e.dir * 0.10), 0.0).x;
        strength *= smoothstep(0.25, 0.9, foam);
    }
    let cross = vec2<f32>(-e.dir.y, e.dir.x);
    var at = e.pos + vec3<f32>(cross.x, 0.0, cross.y) * (r.x - 0.5) * e.width * 1.05;
    var v = vec3<f32>(e.dir.x, 0.0, e.dir.y) * mix(0.15, 0.5, r.y) + vec3<f32>(0.0, mix(0.02, 0.22, r.z), 0.0);
    if (e.kind == 1.0) {
        let turn = 6.2831853 * r.y;
        v = vec3<f32>(cos(turn) * 0.28 + e.dir.x * 0.15, mix(0.15, 0.62, r.z * r.z), sin(turn) * 0.28 + e.dir.y * 0.15);
    } else if (e.kind == 2.0) {
        at += vec3<f32>(e.dir.x, 0.0, e.dir.y) * 0.05 * s.x;
        v = vec3<f32>(e.dir.x, 0.0, e.dir.y) * mix(-0.05, 0.18, r.y) + vec3<f32>(0.0, mix(0.25, 0.85, r.z * r.z), 0.0);
    }
    let sec = t * life;
    var radius: f32;
    var alpha: f32;
    if (mist) {
        // Feiner Nebel bremst sofort ab, steigt etwas und zieht mit dem Wind.
        let slow = (1.0 - exp(-3.0 * sec)) / 3.0;
        at += v * slow * vec3<f32>(1.0, 1.3, 1.0) + vec3<f32>(0.10, 0.045, 0.036) * sec;
        radius = mix(0.035, 0.21, sqrt(t)) * mix(0.7, 1.4, s.y) * mix(0.6, 1.0, strength);
        alpha = 0.16 * smoothstep(0.0, 0.12, t) * (1.0 - t) * (1.0 - t);
    } else {
        at += v * sec + vec3<f32>(0.0, -0.5 * 1.7 * sec * sec, 0.0);
        radius = mix(0.008, 0.034, s.y * s.y) * (1.0 + 1.6 * t);
        alpha = 0.50 * smoothstep(0.0, 0.08, t) * (1.0 - smoothstep(0.6, 1.0, t));
    }
    alpha *= smoothstep(0.0, 0.25, strength) * step(s.w, 0.25 + 0.75 * strength) * sw(SW_WATER_SPRAY);
    let clip = frame.view_proj * vec4<f32>(at, 1.0);
    if (alpha < 0.002 || clip.w < frame.camera_pos.w) {
        return o;
    }
    // Nie kleiner als ein Pixel, dafür entsprechend blasser.
    let pixel = 2.0 * clip.w / (frame.proj[1][1] * frame.viewport.y);
    let shown = max(radius, 0.8 * pixel);
    alpha *= pow(radius / shown, 2.0);
    let uv = vec2<f32>(f32(corner & 1u), f32(corner >> 1u)) * 2.0 - 1.0;
    let scale = vec2<f32>(frame.proj[0][0], frame.proj[1][1]) * shown;
    o.pos = clip + vec4<f32>(uv * scale, 0.0, 0.0);
    o.uv = uv;
    o.alpha = alpha;
    o.puff = vec3<f32>(s.xz, shown);

    // Tröpfchen streuen stark nach vorn: gegen die Sonne leuchtet Gischt auf.
    let view = normalize(at - frame.camera_pos.xyz);
    let mu = dot(view, frame.sun_dir.xyz);
    let g = 0.55;
    let forward = (1.0 - g * g) / pow(1.0 + g * g - 2.0 * g * mu, 1.5);
    let sun = select(0.0, terrain_sun_visibility(at) * cloud_sun_transmit(at), sw_on(SW_SUN));
    let lit = 0.80 * (sun_light(at.y) * sun * (0.45 + 0.35 * forward) + terrain_sky_light(at, vec3<f32>(0.0, 1.0, 0.0))
        + terrain_bounce_light(at, vec3<f32>(0.0, 1.0, 0.0)) + terrain_bounce_light(at, vec3<f32>(0.0, -1.0, 0.0)));
    let air = air_between(at);
    o.light = lit * air.transmit + air.scatter;
    return o;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let r = length(in.uv);
    let n = textureSampleLevel(noise_tile, samp_repeat, in.uv * 0.09 + in.puff.xy, 2.0).g;
    var a = min(in.alpha, 0.95) * smoothstep(1.0, 0.25, r + 0.9 * (n - 0.5));
    // Weicher Schnitt mit dem Gelände dahinter.
    let there = 1.0 / max(depth_at(vec2<i32>(in.pos.xy)), 1e-6);
    let here = 1.0 / max(in.pos.z, 1e-6);
    a *= clamp((there - here) * frame.camera_pos.w / max(in.puff.z, 0.01) + 0.15, 0.0, 1.0);
    if (a < 0.001) { discard; }
    return vec4<f32>(in.light * a, a);
}
