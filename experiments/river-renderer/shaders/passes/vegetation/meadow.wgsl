// Bodenbewuchs: Gras-, Kraut- und Blütenbüschel um die Kamera, jedes Bild neu
// ausgewählt, aber ortsfest (Hash je Gitterplatz). Drei Stufen mit doppeltem
// Abstand und doppelter Größe; an ihren Grenzen schrumpfen die Büschel auf 0,
// es springt und rastert nichts. Büschel = BLADES Dreiecke ohne Vertex-Puffer.
#import "passes/vegetation/veg.wgsl"
#import "common/gbuffer_write.wgsl"

struct Tuft {
    xz: vec2<f32>,
    y: f32,
    size: f32,
    color: u32,     // rgb Wurzel-kodiert, a Feuchte
    bits: u32,      // 0–7 Drehung, 8–15 Neigung, 16–23 Art, 24–31 Zufall
}

const MEADOW_LEVELS: u32 = 3u;
const CELL0: f32 = 0.0125;
const RANGE0: f32 = 6.0;
const BLADES: u32 = 6u;

@group(3) @binding(0) var site_tex: texture_2d<f32>;
@group(3) @binding(1) var ground_tex: texture_2d<f32>;
@group(3) @binding(2) var crown_tex: texture_2d<f32>;
@group(3) @binding(3) var field_color: texture_2d<f32>;
@group(3) @binding(4) var<storage, read_write> tufts: array<Tuft>;
@group(3) @binding(5) var<storage, read_write> draw: array<atomic<u32>, 4>;
@group(3) @binding(6) var<storage, read> tufts_in: array<Tuft>;

@compute @workgroup_size(1)
fn cs_begin() {
    atomicStore(&draw[0], BLADES * 3u);
    atomicStore(&draw[1], 0u);
    atomicStore(&draw[2], 0u);
    atomicStore(&draw[3], 0u);
}

@compute @workgroup_size(1)
fn cs_end() {
    atomicMin(&draw[1], arrayLength(&tufts));
}

fn in_view(p: vec3<f32>, r: f32) -> bool {
    let c = frame.view_proj_stable * vec4<f32>(p, 1.0);
    let rx = r * frame.proj[0][0] * 1.5;
    let ry = r * frame.proj[1][1] * 1.5;
    return c.w > 0.0 && abs(c.x) < c.w + rx && abs(c.y) < c.w + ry;
}

@compute @workgroup_size(8, 8)
fn cs_scatter(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let level = id.z;
    let cell = CELL0 * exp2(f32(level));
    let range = RANGE0 * exp2(f32(level));
    let window = vec2<i32>(groups.xy * 8u);
    let origin = vec2<i32>(floor((frame.camera_pos.xz - frame.field_rect.xy) / cell)) - window / 2;
    let c = origin + vec2<i32>(id.xy);
    let salt = 500u + level * 16u;
    let r = hash4(c, salt);
    let xz = frame.field_rect.xy + (vec2<f32>(c) + r.xy) * cell;
    let uv = sim_uv(xz);
    if (any(uv <= vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0))) {
        return;
    }
    let g = textureSampleLevel(ground_tex, samp_linear, uv, 0.0);
    if (r.z > g.b * 1.1) {
        return;
    }
    let p = vec3<f32>(xz.x, surface_height(xz), xz.y);
    if (!in_view(p, cell * 2.0)) {
        return;
    }
    let d = distance(p, frame.camera_pos.xyz);
    // Ring der Stufe: außen ausblenden, innen übernimmt die feinere.
    var fade = 1.0 - smoothstep(range * 0.70, range, d + (r.w - 0.5) * range * 0.12);
    if (level > 0u) {
        fade *= smoothstep(range * 0.33, range * 0.50, d);
    }
    if (fade <= 0.02) {
        return;
    }
    let q = hash4(c, salt + 1u);
    let shade = textureSampleLevel(crown_tex, samp_linear, uv, 2.0).a;
    let s = textureSampleLevel(site_tex, samp_linear, uv, 0.0);
    // Wiesen sind fleckig: hohe Horste, kurzer Rasen, Hochstauden im Feuchten.
    let lush = fbm(xz * 2.2, 149u);
    let tall = smoothstep(0.42, 0.68, lush) * mix(0.5, 1.0, g.a);
    let size = cell * mix(0.95, 2.1, tall) * (0.7 + 0.6 * q.x) * fade * mix(1.0, 0.55, shade) * mix(1.0, 0.6, 1.0 - s.a);

    let base = textureSampleLevel(field_color, samp_linear, uv, 0.0).rgb;
    let dry = clamp(1.15 - g.a * 1.3 + (fbm(xz * 0.9, 151u) - 0.5) * 0.9, 0.0, 1.0);
    var c1 = mix(vec3<f32>(0.075, 0.150, 0.028), vec3<f32>(0.215, 0.190, 0.070), dry * 0.75);
    c1 *= 0.75 + 0.5 * q.y;
    c1 = mix(c1, base * 1.3, 0.45);
    // Blüten in Flecken auf hellen Wiesen.
    var kind = 0u;
    let bloom = smoothstep(0.62, 0.72, fbm(xz * 1.7, 157u)) * (1.0 - shade);
    if (q.z < bloom * 0.16) {
        kind = 1u + u32(fbm(xz * 0.8, 163u) * 5.99) % 3u;
    }
    let i = atomicAdd(&draw[1], 1u);
    if (i < arrayLength(&tufts)) {
        tufts[i] = Tuft(xz, p.y, size, pack4x8unorm(vec4<f32>(sqrt(c1), g.a)),
            u32(q.w * 255.0) | (u32(tall * 255.0) << 8u) | (kind << 16u) | (u32(r.w * 255.0) << 24u));
    }
}

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) k: u32, @builtin(instance_index) instance: u32) -> VsOut {
    let t = tufts_in[instance];
    let blade = k / 3u;
    let corner = k % 3u;
    let r = hash4(vec2<i32>(i32(t.bits >> 24u) + i32(t.bits & 255u) * 256, i32(blade)), 7u);
    let a = (f32(blade) + r.x) / f32(BLADES) * TAU + f32(t.bits & 255u) * 0.0245;
    let dir = vec2<f32>(cos(a), sin(a));
    let height = t.size * (0.65 + 0.6 * r.y);
    let foot = dir * t.size * 0.45 * r.z;
    let lean = dir * height * (0.35 + 0.55 * r.w);
    var o: VsOut;
    let n = surface_normal_lod(t.xz, 2.0);
    var local = vec3<f32>(foot.x, 0.0, foot.y);
    let ground = unpack4x8unorm(t.color).rgb;
    let kind = (t.bits >> 16u) & 255u;
    var tip = 0.0;
    if (corner == 2u) {
        local += vec3<f32>(lean.x, height, lean.y);
        tip = 1.0;
        if (sw_on(SW_VEG_WIND)) {
            let w = sin(frame.time.x * 1.9 + t.xz.x * 2.3 + t.xz.y * 1.1 + r.x * 2.0) * 0.12 * height;
            local += vec3<f32>(w, 0.0, w * 0.4);
        }
    } else {
        let side = vec2<f32>(-dir.y, dir.x) * t.size * 0.15 * (f32(corner) * 2.0 - 1.0);
        local += vec3<f32>(side.x, 0.0, side.y);
    }
    // Füße folgen dem Hang.
    local.y -= dot(n.xz, local.xz) / max(n.y, 0.3) * (1.0 - tip * 0.5);
    o.world = vec3<f32>(t.xz.x, t.y, t.xz.y) + local;
    o.normal = normalize(n + vec3<f32>(dir.x, 0.0, dir.y) * 0.35);
    o.color = ground * ground * mix(0.55, 1.25, tip);
    if (kind > 0u && tip > 0.5) {
        var bloom = vec3<f32>(0.75, 0.72, 0.60);
        if (kind == 2u) { bloom = vec3<f32>(0.72, 0.50, 0.06); }
        if (kind == 3u) { bloom = vec3<f32>(0.38, 0.17, 0.46); }
        o.color = mix(o.color, bloom, 0.75);
    }
    o.pos = frame.view_proj * vec4<f32>(o.world, 1.0);
    return o;
}

@fragment
fn fs_main(in: VsOut) -> GBufferOut {
    var s = geo_surface(in.world, in.normal, in.color, 0.85, CLASS_VEGETATION);
    s.flags = 2u;   // Bodenbewuchs, s. tree.wgsl
    return gbuffer_pack(s);
}
