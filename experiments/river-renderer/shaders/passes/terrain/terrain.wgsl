// Gelände: Instanz = Blatt der Zerlegung (renderer/src/passes/terrain/lod.rs).
// Form, Normale, Verdeckung und Material sind gebacken (Relief-Clipmap, s.
// relief.wgsl); hier wird nur gelesen. Der Vertex steht im RAUM: Fels rückt
// waagrecht aus der Wand, das Profil kann überhängen.
#import "common/surface.wgsl"
#import "common/gbuffer_write.wgsl"
#import "common/relief_shade.wgsl"
#import "common/noise.wgsl"
#import "passes/terrain/relief.wgsl"

// Ganzzahl-Einheiten je Weltkante (lod::UNITS).
override LOD_UNITS: f32 = 1.0;
override LOD_SEG: f32 = 16.0;

@group(3) @binding(10) var scan_albedo: texture_2d_array<f32>;
@group(3) @binding(11) var scan_normal: texture_2d_array<f32>;

// Unterarten in den 4 Flag-Bits des G-Buffers (für Licht und Bewuchs).
const GROUND_WET: u32 = 1u;
const GROUND_SNOW: u32 = 2u;
const GROUND_ICE: u32 = 4u;
const GROUND_LOOSE: u32 = 8u;   // Schutt, Kies, Sand

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) xz: vec2<f32>,     // unverschobener Ort: Koordinate des Reliefs
    @location(2) @interpolate(flat) leaf: u32,
}

// Winkel eines Pixels: Pixelgröße in Welt = Abstand · Winkel.
fn pixel_angle() -> f32 {
    return 2.0 * tan(frame.camera.y * 0.5) * frame.viewport.w;
}

struct TerrainPoint {
    world: vec3<f32>,
    xz: vec2<f32>,
}

// Fläche an einem Gitterpunkt (LOD-Einheiten). Hängt nur am Ort, nicht am Blatt:
// auf gemeinsamen Kanten liefern alle Blätter bitgleich dasselbe.
fn terrain_point(q: vec2<f32>) -> TerrainPoint {
    let xz = frame.grid.xy + q * ((frame.world.w - 1.0) * frame.world.z / LOD_UNITS);
    let h0 = surface_height_lod(xz, 2.0);
    let dist = distance(frame.camera_pos.xyz, vec3<f32>(xz.x, h0, xz.y));
    let spacing = dist * pixel_angle() * sw(SW_TERRAIN_PX) * 0.7;
    let d = relief_read(world_disp, clip_disp, xz, relief_coord(xz, 0.7 * spacing)).xyz;
    return TerrainPoint(vec3<f32>(xz.x, surface_height_lod(xz, surface_level(spacing) - 0.5), xz.y) + d, xz);
}

// `morph`: x Fortschritt, y Schenkel der Elter-Nachbarn (lod.rs `Leaf::morph`).
@vertex
fn vs_main(@location(0) ab: vec2<f32>, @location(1) v0: vec2<f32>, @location(2) v1: vec2<f32>,
           @location(3) v2: vec2<f32>, @location(4) morph: vec2<f32>, @builtin(instance_index) leaf: u32) -> VsOut {
    let q = v0 + ab.x * (v1 - v0) + ab.y * (v2 - v0);
    var p = terrain_point(q);
    let odd = (u32(round((ab.x + ab.y) * LOD_SEG)) & 1u) == 1u;
    if (odd && morph.x < 1.0 && sw_on(SW_TERRAIN_MORPH)) {
        // Neuer Vertex: von der Sehne des Elter-Dreiecks auf die Fläche.
        let step_ = select(v1 - v0, v2 - v0, morph.y > 0.5) / LOD_SEG;
        let a = terrain_point(q - step_);
        let b = terrain_point(q + step_);
        p.world = mix(0.5 * (a.world + b.world), p.world, morph.x);
        p.xz = mix(0.5 * (a.xz + b.xz), p.xz, morph.x);
    }
    var o: VsOut;
    o.world = p.world;
    o.xz = p.xz;
    o.leaf = leaf;
    o.pos = frame.view_proj * vec4<f32>(o.world, 1.0);
    return o;
}

// Feinstruktur an Wänden: dort deckt ein Relief-Texel in der Falllinie mehr als
// einen Bildpunkt. Ergänzt nur das fehlende Band: Scan in Bildpunkt-Auflösung
// gegen denselben Scan in Texel-Auflösung.
struct Band {
    tone: f32,
    bump: vec3<f32>,
}

fn scan_band(layer: i32, tile: f32, p: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>, n: vec3<f32>, coarse: f32) -> Band {
    let side = abs(n.x) > abs(n.z);
    let f = vec2<f32>(1.0, -1.0) / tile;
    let uv = select(p.xy, p.zy, side) * f;
    let gx = select(dx.xy, dx.zy, side) * f;
    let gy = select(dy.xy, dy.zy, side) * f;
    let a = textureSampleGrad(scan_albedo, samp_repeat, uv, layer, gx, gy).g;
    let b = textureSampleGrad(scan_albedo, samp_repeat, uv, layer, gx * coarse, gy * coarse).g;
    let t = (textureSampleGrad(scan_normal, samp_repeat, uv, layer, gx, gy).rg * 2.0 - 1.0)
        - (textureSampleGrad(scan_normal, samp_repeat, uv, layer, gx * coarse, gy * coarse).rg * 2.0 - 1.0);
    return Band(a / max(b, 0.02), select(vec3<f32>(t.x, t.y, 0.0), vec3<f32>(0.0, t.y, t.x), side));
}

@fragment
fn fs_main(in: VsOut) -> GBufferOut {
    let dx = dpdx(in.world);
    let dy = dpdy(in.world);
    let ax = dpdx(in.xz);
    let ay = dpdy(in.xz);
    // Bildpunkt im Relief: Fläche des Parallelogramms, höchstens 3:1 gestreckt.
    let major = max(length(ax), length(ay));
    let foot = max(sqrt(abs(ax.x * ay.y - ax.y * ay.x)), major / 3.0);
    let c = relief_coord(in.xz, 0.9 * foot);

    let light = relief_read(world_light, clip_light, in.xz, c);
    let alb = relief_read(world_albedo, clip_albedo, in.xz, c);
    let w = relief_read(world_weights, clip_weights, in.xz, c);
    var n = normalize(light.xyz);
    var albedo = alb.rgb * alb.rgb;

    let px = distance(frame.camera_pos.xyz, in.world) * pixel_angle();
    let coarse = relief_texel(c) / max(abs(n.y), 0.25) / px;
    let need = smoothstep(1.3, 2.6, coarse) * w.r;
    if (need > 0.02 && sw_on(SW_SURFACE_DETAIL)) {
        let b = scan_band(8, 0.42, in.world, dx, dy, n, coarse);
        albedo *= mix(1.0, clamp(b.tone, 0.4, 2.0), 0.8 * need);
        n = normalize(n + (b.bump - n * dot(b.bump, n)) * need);
    }

    var s = geo_surface(in.world, n, albedo, alb.a, select(CLASS_TERRAIN, CLASS_ROCK, w.r > 0.5));
    let snow = min(albedo.r, albedo.g) > 0.42;
    s.flags = select(0u, GROUND_WET, w.b > 0.5) | select(0u, GROUND_LOOSE, w.g > 0.5)
        | select(0u, select(GROUND_SNOW, GROUND_ICE, alb.a < 0.4), snow);
    if (sw_on(SW_SURFACE_SHADE)) {
        s.instance = relief_shade_pack(light.w, w.w);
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
