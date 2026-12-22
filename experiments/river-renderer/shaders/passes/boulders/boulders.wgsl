// Blöcke zeichnen (Stufe `geometry`, Klasse `rock`). Ton aus dem Gestein am Ort,
// Struktur aus der Flächenart des Meshes und denselben Bruch-Oktaven wie die Wand.
#import "passes/boulders/common.wgsl"
#import "common/gbuffer_write.wgsl"
#import "common/relief_shade.wgsl"
#import "common/surface.wgsl"
#import "common/fracture.wgsl"

@group(3) @binding(0) var<storage, read> boulders: array<Boulder>;
@group(3) @binding(1) var<storage, read> visible: array<u32>;
@group(3) @binding(2) var<storage, read> meshes: array<Mesh>;
@group(3) @binding(3) var<storage, read> lifts: array<vec2<f32>>;
@group(3) @binding(4) var fracture_tile: texture_3d<f32>;
@group(3) @binding(5) var samp_repeat: sampler;

struct VsIn {
    @location(0) position_ao: vec4<f32>,
    @location(1) normal: vec2<f32>,
    @location(2) color_face: vec4<f32>,
    @location(3) up_edge: vec2<f32>,
}

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,                      // ohne V, wie Gelände und Fels gebacken sind
    @location(1) normal: vec3<f32>,
    @location(2) tone: vec3<f32>,
    @location(3) shade: vec4<f32>,                      // ao, up, edge, Nässe
    @location(4) local: vec3<f32>,
    @location(5) @interpolate(flat) face_scale: vec2<f32>,
    @location(6) @interpolate(flat) lift: vec2<f32>,    // V jetzt, im Vorbild
}

fn lithos_octa(e: vec2<f32>) -> vec3<f32> {
    let z = 1.0 - abs(e.x) - abs(e.y);
    let t = max(-z, 0.0);
    return normalize(vec3<f32>(e - select(vec2<f32>(-t), vec2<f32>(t), e >= vec2<f32>(0.0)), z));
}

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) k: u32) -> VsOut {
    let v = visible[k];
    let b = boulders[v & 0x0fffffffu];
    let m = meshes[(b.mesh & 0xffffu) * LITHOS_LODS + (v >> 28u)];
    let p = m.center.xyz + in.position_ao.xyz * m.extent.xyz;
    let a = f32(b.mesh >> 16u) / 65536.0 * 6.2831853;
    let up = octa_decode(unpack2x16snorm(b.normal));
    // Drehung um die Hochachse, dann Hochachse auf `up`.
    let side = normalize(cross(up, vec3<f32>(sin(a), 0.0, cos(a))));
    let front = cross(side, up);
    let r = mat3x3<f32>(side, up, front);
    let tone = unpack4x8unorm(b.tone);
    var o: VsOut;
    o.local = p * b.scale;
    o.world = b.pos + r * o.local;
    o.normal = r * lithos_octa(in.normal);
    let c = in.color_face.rgb;
    o.tone = tone.rgb * tone.rgb * (2.0 * c * c);
    o.lift = lifts[k];
    let y = o.world.y + o.lift.x;
    let wet = 1.0 - smoothstep(0.0, 0.03, y - b.level);
    o.shade = vec4<f32>(in.position_ao.w, in.up_edge, wet);
    o.face_scale = vec2<f32>(round(in.color_face.a * 5.0), b.scale);
    o.pos = frame.view_proj * vec4<f32>(o.world.x, y, o.world.z, 1.0);
    return o;
}

@fragment
fn fs_main(in: VsOut) -> GBufferOut {
    let px = distance(frame.camera_pos.xyz, in.world) * 2.0 * tan(frame.camera.y * 0.5) * frame.viewport.w;
    var n = normalize(in.normal);
    var c = in.tone;
    var rough = 0.85;
    let f = fracture_at(fracture_tile, samp_repeat, in.world, 1.3 * px, 0.0, 0.0, 1.0);
    c *= f.w;
    n = normalize(n - (f.xyz - n * dot(f.xyz, n)) * 0.6);
    // Kanten hell gescheuert, Fugen dunkel.
    c *= mix(0.72, 1.18, in.shade.z);
    let face = in.face_scale.x;
    if (face == 1.0) {
        // Verwittert: Flechten, oben auch Moos.
        let grow = smoothstep(0.45, 0.70, vnoise(in.world.xz * 31.0 + in.world.y * 17.0));
        c = mix(c, vec3<f32>(0.150, 0.148, 0.098), 0.40 * grow);
        c = mix(c, vec3<f32>(0.055, 0.075, 0.025), 0.55 * grow * in.shade.y * (1.0 - in.shade.w));
    } else if (face == 3.0) {
        c *= 0.62;
    } else if (face == 5.0) {
        // Feinmaterial zwischen den Steinen: Erde und Sand vom Ufer.
        c = mix(c, vec3<f32>(0.190, 0.155, 0.112), 0.75);
    }
    // Am Fuß Erde und Moos, ausgefranst: der Stein steckt im Boden.
    let above = in.world.y - surface_height(in.world.xz);
    let ragged = vnoise(in.world.xz * 26.0) + 0.5 * vnoise(in.world.xz * 71.0) - 0.75;
    let foot = 1.0 - smoothstep(0.0, 0.05 * min(in.face_scale.y * 5.0, 1.0) + 1e-3, above + 0.03 * ragged * min(in.face_scale.y * 5.0, 1.0));
    c = mix(c, mix(vec3<f32>(0.105, 0.085, 0.056), vec3<f32>(0.085, 0.088, 0.032), step(0.0, ragged)), 0.75 * foot * (1.0 - in.shade.w));
    let wet = in.shade.w;
    c *= mix(1.0, 0.50, wet);
    rough = mix(rough, 0.28, wet);
    var s = geo_surface(in.world + vec3<f32>(0.0, in.lift.x, 0.0), n, c, rough, CLASS_ROCK);
    s.world_prev = in.world + vec3<f32>(0.0, in.lift.y, 0.0);
    s.flags = select(0u, 1u, wet > 0.5);
    s.instance = relief_shade_pack(in.shade.x, 1.0);
    return gbuffer_pack(s);
}
