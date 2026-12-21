// Backen des Reliefs (Rust: renderer/src/fields/relief/): Felsform, Normale,
// Verdeckung und Material je Texel statt je Bildpunkt. Eine reine Funktion des
// Orts und der Sim-Felder: jede Stufe enthält nur Formen, die ihr Texel auflöst.
//
//   cs_form   → disp   xyz Versatz gegen (x, height(xz), z), w Fels 0…1
//               attr   Bankton, Härte, Flächenton, Fuge
//   cs_shade  → light  xyz Normale, w Himmelssicht (nur eigenes Relief)
//               albedo rgb √Albedo, a Rauheit
//               weights Fels, Steine, Nässe, Sonnensicht (nur eigenes Relief)
#import "fields/relief/material.wgsl"

struct Params {
    base: vec2<i32>,    // erstes Texel (Weltgitter der Stufe)
    size: vec2<u32>,
    texel: f32,
    n: i32,             // Fensterkante, Platz = I mod n
    level: i32,
    side: i32,          // Texel je Weltkante auf dieser Stufe
}

@group(3) @binding(30) var<uniform> par: Params;
@group(3) @binding(31) var o_disp: texture_storage_2d<rgba16float, write>;
@group(3) @binding(32) var o_attr: texture_storage_2d<rgba8unorm, write>;
@group(3) @binding(33) var i_disp: texture_2d<f32>;
@group(3) @binding(34) var i_attr: texture_2d<f32>;
@group(3) @binding(35) var parent_light: texture_2d<f32>;
@group(3) @binding(36) var parent_weights: texture_2d<f32>;
@group(3) @binding(37) var o_light: texture_storage_2d<rgba16float, write>;
@group(3) @binding(38) var o_albedo: texture_storage_2d<rgba8unorm, write>;
@group(3) @binding(39) var o_weights: texture_storage_2d<rgba8unorm, write>;

fn slot(i: vec2<i32>) -> vec2<i32> {
    return ((i % par.n) + par.n) % par.n;
}

fn lattice_xz(i: vec2<i32>) -> vec2<f32> {
    return frame.field_rect.xy + (vec2<f32>(i) + 0.5) * par.texel;
}

@compute @workgroup_size(8, 8)
fn cs_form(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= par.size)) {
        return;
    }
    let i = par.base + vec2<i32>(id.xy);
    let xz = lattice_xz(i);
    let base = vec3<f32>(xz.x, surface_height(xz), xz.y);
    cloud_px = par.texel;
    var offset = vec3<f32>(0.0);
    var rock = 0.0;
    var attr = vec4<f32>(0.5, 0.5, 0.5, 0.0);
    let lie = lie_at(xz);
    if (lie.rocky > 0.3) {
        let site = rock_site(xz);
        rock = rock_amount(xz, base.y, lie.rocky, site);
        let amount = rock * wall_amount(lie.rocky) * dry_foot(xz, base.y);
        if (amount > 0.0) {
            // In der Falllinie deckt ein Texel mehr Wand als quer dazu.
            let soft = 1.2 * par.texel * mix(1.0, sqrt(1.0 + lie.slope * lie.slope), 0.6);
            let form = rock_form(base, site, soft);
            offset = lie.out_dir * (form.d * amount);
            attr = vec4<f32>(form.bed_id, form.hard, form.facet_id, form.crack);
        }
    }
    textureStore(o_disp, slot(i), vec4<f32>(offset, rock));
    textureStore(o_attr, slot(i), attr);
}

// Punkt der gezeichneten Fläche an Gitterplatz i.
fn point_at(i_in: vec2<i32>) -> vec3<f32> {
    let i = clamp(i_in, vec2<i32>(0), vec2<i32>(par.side - 1));
    let xz = lattice_xz(i);
    return vec3<f32>(xz.x, surface_height(xz), xz.y) + textureLoad(i_disp, slot(i), 0).xyz;
}

// Verdeckung durch das eigene Relief, bis `REACH` Texel weit: x Himmel, y Sonne.
// Was weiter reicht, trägt die gröbere Stufe bei, darüber hinaus `surface_top`.
const REACH: i32 = 8;

fn occlusion(i: vec2<i32>, p: vec3<f32>, n: vec3<f32>) -> vec2<f32> {
    let dirs = array<vec2<i32>, 8>(vec2<i32>(1, 0), vec2<i32>(1, 1), vec2<i32>(0, 1), vec2<i32>(-1, 1),
                                   vec2<i32>(-1, 0), vec2<i32>(-1, -1), vec2<i32>(0, -1), vec2<i32>(1, -1));
    var open = 0.0;
    for (var a = 0; a < 8; a++) {
        var h = 0.0;
        for (var s = 1; s <= 5; s += 2) {
            // 1, 3, 5 Texel (diagonal gleiche Weite in Texeln, also etwas weiter).
            let v = point_at(i + dirs[a] * s) - p;
            h = max(h, dot(n, v) / max(length(v), 1e-5) - 0.04);
        }
        open += 1.0 - h * h * 1.08;
    }
    // Sonne: ein Strahl durch die Nachbartexel, weich über eine Texelhöhe.
    let sun = frame.sun_dir.xyz;
    let flat_len = max(length(sun.xz), 1e-3);
    let dir = sun.xz / flat_len;
    let rise = sun.y / flat_len;
    var lit = 1.0;
    let q = p + n * (0.7 * par.texel);
    for (var s = 1; s < REACH; s++) {
        let v = point_at(i + vec2<i32>(round(dir * f32(s)))) - q;
        let ahead = dot(v.xz, dir);
        if (ahead > 0.25 * par.texel) {
            lit = min(lit, 0.5 - (v.y - ahead * rise) / (1.6 * par.texel));
        }
    }
    return vec2<f32>(open / 8.0, clamp(lit, 0.0, 1.0));
}

@compute @workgroup_size(8, 8)
fn cs_shade(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= par.size)) {
        return;
    }
    let i = par.base + vec2<i32>(id.xy);
    let xz = lattice_xz(i);
    let p = point_at(i);
    let pu = 0.5 * (point_at(i + vec2<i32>(1, 0)) - point_at(i - vec2<i32>(1, 0)));
    let pv = 0.5 * (point_at(i + vec2<i32>(0, 1)) - point_at(i - vec2<i32>(0, 1)));
    let n = normalize(cross(pv, pu));
    let attr = textureLoad(i_attr, slot(i), 0);
    let lie = lie_at(xz);
    cloud_px = par.texel;

    var g: GroundPoint;
    g.world = p;
    g.base = vec3<f32>(xz.x, surface_height(xz), xz.y);
    g.at = p;
    g.px = par.texel;
    g.dx = pu;
    g.dy = pv;
    g.slope = lie.slope;
    g.n = n;
    g.rock = textureLoad(i_disp, slot(i), 0).w;
    g.tone = attr.x;
    g.hard = attr.y;
    g.facet = attr.z;
    g.crack = attr.w;
    g.site = rock_site(xz);
    let m = ground_material(g);

    var occ = occlusion(i, p, n);
    if (par.level > 0) {
        let uv = (xz - frame.field_rect.xy) / (2.0 * par.texel * f32(par.n));
        occ.x *= textureSampleLevel(parent_light, samp_repeat, uv, 0.0).w;
        occ.y = min(occ.y, textureSampleLevel(parent_weights, samp_repeat, uv, 0.0).w);
    }
    textureStore(o_light, slot(i), vec4<f32>(m.normal, occ.x));
    textureStore(o_albedo, slot(i), vec4<f32>(sqrt(m.albedo), m.roughness));
    textureStore(o_weights, slot(i), vec4<f32>(m.rock, m.stones, m.wet, occ.y));
}
