// Härtetest: Kronen aus zufälligen Blatt-Dreiecken plus dünnem Stamm. Kein LOD
// und kein Filter mit Absicht: in der Totale liegen viele Dreiecke in einem Pixel.
#import "common/surface.wgsl"
#import "common/gbuffer_write.wgsl"

const SIDE: u32 = 640u;
const LEAVES: u32 = 14u;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) @interpolate(flat) tint: vec3<f32>,
    @location(2) @interpolate(flat) normal: vec3<f32>,
    @location(3) prev: vec3<f32>,
}

fn hash(n: u32) -> f32 {
    var x = n * 747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    return f32((x >> 22u) ^ x) / 4294967295.0;
}

fn hash3(n: u32) -> vec3<f32> {
    return vec3<f32>(hash(n * 3u), hash(n * 3u + 1u), hash(n * 3u + 2u));
}

fn wind(p: vec3<f32>, base: vec2<f32>, t: f32) -> vec3<f32> {
    let sway = sin(t * 2.6 + base.x * 1.7 + base.y * 1.3) + 0.4 * sin(t * 6.1 + p.x * 40.0 + p.y * 30.0);
    return vec3<f32>(0.035, 0.0, 0.02) * sway;
}

@vertex
fn vs_main(@builtin(vertex_index) k: u32, @builtin(instance_index) i: u32) -> VsOut {
    var o: VsOut;
    o.pos = vec4<f32>(0.0, 0.0, 0.0, -1.0);   // verworfen
    let r = hash3(i + 17u);
    let cell = vec2<f32>(f32(i % SIDE), f32(i / SIDE)) + r.xy;
    let xz = frame.grid.xy + cell / f32(SIDE) * frame.grid.z;
    let y = surface_height(xz);
    // Bestand nur über Wasser und nicht an Wänden, in Horsten mit Lücken.
    let patches = sin(xz.x * 0.9) * sin(xz.y * 1.1) + 0.5 * sin(xz.x * 2.3 + xz.y * 1.9);
    if (y < frame.grid.w + 0.1 || patches < r.z - 0.6 || surface_normal_lod(xz, 2.0).y < 0.6) {
        return o;
    }
    let height = 0.16 + 0.14 * r.z;
    let tri = k / 3u;
    let corner = k % 3u;
    var p = vec3<f32>(xz.x, y, xz.y);
    var n = vec3<f32>(0.0, 1.0, 0.0);
    if (tri < LEAVES) {
        let seed = i * 16u + tri;
        let c = hash3(seed) * 2.0 - 1.0;
        let center = normalize(c + 1e-3) * 0.075 * vec3<f32>(1.0, 1.25, 1.0);
        let a = normalize(hash3(seed + 91u) * 2.0 - 1.0 + 1e-3);
        let b = normalize(cross(a, normalize(c + vec3<f32>(0.3, 0.5, 0.1))) + 1e-3);
        let angle = f32(corner) * 2.0943951;
        p += center + vec3<f32>(0.0, height, 0.0) + (a * cos(angle) + b * sin(angle)) * 0.03;
        n = normalize(center + vec3<f32>(0.0, 0.04, 0.0));
        o.tint = mix(vec3<f32>(0.02, 0.06, 0.015), vec3<f32>(0.22, 0.36, 0.06), hash(seed + 5u));
    } else {
        // Stamm: zwei Dreiecke, 0,012 breit, zur Kamera gedreht.
        let side = frame.inv_view[0].xyz * 0.006;
        let q = (tri - LEAVES) * 3u + corner;
        let right = q == 1u || q == 3u || q == 4u;
        let top = q == 2u || q == 4u || q == 5u;
        p += select(-side, side, right) + vec3<f32>(0.0, select(0.0, height, top), 0.0);
        n = normalize(frame.inv_view[2].xyz + vec3<f32>(0.0, 0.5, 0.0));
        o.tint = vec3<f32>(0.45, 0.40, 0.32);
    }
    var prev = p;
    if (sw(SW_STRESS) > 1.5) {
        let lift = clamp((p.y - y) / height, 0.0, 1.0);
        prev += wind(p, xz, frame.time.x - frame.time.y) * lift;
        p += wind(p, xz, frame.time.x) * lift;
    }
    o.pos = frame.view_proj * vec4<f32>(p, 1.0);
    o.world = p;
    o.prev = prev;
    o.normal = n;
    return o;
}

@fragment
fn fs_main(in: VsOut) -> GBufferOut {
    var s = geo_surface(in.world, in.normal, in.tint, 0.8, CLASS_VEGETATION);
    s.world_prev = in.prev;
    return gbuffer_pack(s);
}
