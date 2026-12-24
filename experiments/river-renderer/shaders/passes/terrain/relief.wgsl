// Relief lesen (Gruppe 3 des Gelände-Passes): Stufe 0 = ganze Welt mit Mips,
// darüber Fenster um die Kamera (Rust: renderer/src/fields/relief/). Kanäle: s.
// fields/relief/bake.wgsl.
#import "common/surface.wgsl"

struct ReliefInfo {
    grid: vec4<f32>,                 // Fensterkante n, Texel der Stufe 0 (Welt), Zahl der Fenster-Stufen, 0
    rect: array<vec4<f32>, 8>,       // gültiger Bereich je Stufe in Welt: min xz, max xz
    hole: array<vec4<f32>, 8>,       // darin überholt durch einen Strich: dort gilt die gröbere Stufe
}

@group(3) @binding(0) var<uniform> relief: ReliefInfo;
@group(3) @binding(1) var world_disp: texture_2d<f32>;
@group(3) @binding(2) var world_light: texture_2d<f32>;
@group(3) @binding(3) var world_albedo: texture_2d<f32>;
@group(3) @binding(4) var world_weights: texture_2d<f32>;
@group(3) @binding(5) var clip_disp: texture_2d_array<f32>;
@group(3) @binding(6) var clip_light: texture_2d_array<f32>;
@group(3) @binding(7) var clip_albedo: texture_2d_array<f32>;
@group(3) @binding(8) var clip_weights: texture_2d_array<f32>;
@group(3) @binding(9) var samp_repeat: sampler;

// Der abgelöste Stand, solange ein Übergang läuft (`frame.settle`), sonst noch einmal der
// eigene: dieselben Texturen in derselben Auflösung, eigene Fenster (TerrainPass::glide_from).
@group(3) @binding(17) var<uniform> old_relief: ReliefInfo;
@group(3) @binding(18) var old_world_disp: texture_2d<f32>;
@group(3) @binding(19) var old_world_light: texture_2d<f32>;
@group(3) @binding(20) var old_world_albedo: texture_2d<f32>;
@group(3) @binding(21) var old_world_weights: texture_2d<f32>;
@group(3) @binding(22) var old_clip_disp: texture_2d_array<f32>;
@group(3) @binding(23) var old_clip_light: texture_2d_array<f32>;
@group(3) @binding(24) var old_clip_albedo: texture_2d_array<f32>;
@group(3) @binding(25) var old_clip_weights: texture_2d_array<f32>;
@group(3) @binding(26) var old_height: texture_2d<f32>;
@group(3) @binding(27) var old_province: texture_2d<f32>;
@group(3) @binding(28) var old_bed: texture_2d<f32>;
@group(3) @binding(29) var old_maps: texture_2d<f32>;
// Bezugshöhe des eigenen Stands minus die des alten (Welt-Y) und ihr Gefälle: so viel liegt
// das V des alten über dem eigenen.
@group(3) @binding(30) var old_step: texture_2d<f32>;

// Wo gelesen wird und welche Stufen dort gelten: `level` + `blend` zwischen dieser und der
// feineren; auf Stufe 0 dazu die Mip-Stufe. Der Ort reist mit: Woanders gelesen stünde am
// Rand eines Fensters ein Texel im Bild, das noch keinen Ton hat.
struct ReliefCoord {
    xz: vec2<f32>,
    level: i32,
    blend: f32,
    mip: f32,
}

// Feinste Stufe, die an xz gültig ist, zum Rand hin stetig auslaufend.
fn relief_available(xz: vec2<f32>, old: bool) -> f32 {
    var a = 0.0;
    let levels = i32(select(relief.grid.z, old_relief.grid.z, old));
    for (var k = 1; k <= levels; k++) {
        let r = select(relief.rect[k], old_relief.rect[k], old);
        let m = min(min(xz.x - r.x, xz.y - r.y), min(r.z - xz.x, r.w - xz.y));
        let h = select(relief.hole[k], old_relief.hole[k], old);
        let off = max(max(h.x - xz.x, xz.x - h.z), max(h.y - xz.y, xz.y - h.w));
        let t = clamp(min(m, off) / (relief.grid.y * exp2(f32(-k)) * 64.0), 0.0, 1.0);
        if (t <= 0.0) {
            break;
        }
        a = f32(k) - 1.0 + t;
        if (t < 1.0) {
            break;
        }
    }
    return a;
}

// `texel`: gewünschte Texelgröße in Welt. `old`: in den Fenstern des abgelösten Stands.
fn relief_coord(xz: vec2<f32>, texel: f32, old: bool) -> ReliefCoord {
    let q = log2(relief.grid.y / max(texel, 1e-6));
    if (q <= 0.0) {
        return ReliefCoord(xz, 0, 0.0, -q);
    }
    let c = min(q, relief_available(xz, old));
    let lo = floor(c);
    return ReliefCoord(xz, i32(lo), c - lo, 0.0);
}

// Texelgröße, die `c` tatsächlich liefert.
fn relief_texel(c: ReliefCoord) -> f32 {
    return relief.grid.y * exp2(c.mip - f32(c.level) - c.blend);
}

fn relief_uv(xz: vec2<f32>, level: i32) -> vec2<f32> {
    return (xz - frame.field_rect.xy) * exp2(f32(level)) / (relief.grid.y * relief.grid.x);
}

fn relief_read(world: texture_2d<f32>, clip: texture_2d_array<f32>, c: ReliefCoord) -> vec4<f32> {
    var v: vec4<f32>;
    if (c.level == 0) {
        v = textureSampleLevel(world, samp_linear, relief_uv(c.xz, 0), c.mip);
    } else {
        v = textureSampleLevel(clip, samp_repeat, relief_uv(c.xz, c.level), c.level - 1, 0.0);
    }
    if (c.blend > 0.02) {
        v = mix(v, textureSampleLevel(clip, samp_repeat, relief_uv(c.xz, c.level + 1), c.level, 0.0), c.blend);
    }
    return v;
}
