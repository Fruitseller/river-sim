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
    raised: u32,        // 1: ein Strich hat hier den Boden verschoben (`raised_field`)
}

@group(3) @binding(30) var<uniform> par: Params;
@group(3) @binding(31) var o_disp: texture_storage_2d<rgba16float, write>;
@group(3) @binding(32) var o_attr: texture_storage_2d<rgba8unorm, write>;
@group(3) @binding(33) var i_disp: texture_2d<f32>;
@group(3) @binding(35) var parent_light: texture_2d<f32>;
@group(3) @binding(36) var parent_weights: texture_2d<f32>;
@group(3) @binding(37) var o_light: texture_storage_2d<rgba8snorm, write>;
@group(3) @binding(38) var o_albedo: texture_storage_2d<rgba8unorm, read_write>;   // vorher: attr der Form
@group(3) @binding(39) var o_weights: texture_storage_2d<rgba8unorm, write>;

fn slot(i: vec2<i32>) -> vec2<i32> {
    return ((i % par.n) + par.n) % par.n;
}

fn lattice_xz(i: vec2<i32>) -> vec2<f32> {
    return frame.field_rect.xy + (vec2<f32>(i) + 0.5) * par.texel;
}

// Geländehöhe als B-Spline (vier bilineare Abgriffe). Feiner als `height` gelesen,
// knickt die bilineare Fläche an jedem Texel: Höhenlinien und damit Bankkanten
// liefen in Zähnen, die Normale zeigte Facetten.
fn smooth_height(xz: vec2<f32>) -> f32 {
    let size = vec2<f32>(textureDimensions(height_field));
    let p = sim_uv(xz) * size - 0.5;
    let i = floor(p);
    let f = p - i;
    let g = 1.0 - f;
    let w0 = g * g * g / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let s0 = w0 + w1;
    let s1 = w2 + w3;
    let a = (i - 0.5 + w1 / s0) / size;
    let b = (i + 1.5 + w3 / s1) / size;
    return s0.y * (s0.x * textureSampleLevel(height_field, samp_linear, vec2<f32>(a.x, a.y), 0.0).r
                 + s1.x * textureSampleLevel(height_field, samp_linear, vec2<f32>(b.x, a.y), 0.0).r)
         + s1.y * (s0.x * textureSampleLevel(height_field, samp_linear, vec2<f32>(a.x, b.y), 0.0).r
                 + s1.x * textureSampleLevel(height_field, samp_linear, vec2<f32>(b.x, b.y), 0.0).r);
}

// Kerbe samt ihren Rändern, 0…1: neben der Rinne weicht der Fels auf 0,25 Welt stetig zurück.
// Zöge sich nur ihr Grund zurück, kreuzten sich die vorstehenden Ränder über ihm, die Fläche
// stülpte sich um, und in der Wand stünde ein Loch.
fn gully_near(xz: vec2<f32>, out_dir: vec2<f32>) -> f32 {
    if (!sw_on(SW_SURFACE_BREACH)) {
        return 0.0;
    }
    let along = out_dir / max(length(out_dir), 1e-3);
    let side = vec2<f32>(-along.y, along.x);
    var cut = 0.0;
    for (var i = -3; i <= 3; i++) {
        let t = f32(i) / 3.0;
        let fall = 1.0 - 0.75 * t * t;
        cut = max(cut, fall * gully_cut(textureSampleLevel(f_maps, samp_linear, sim_uv(xz + side * (0.24 * t)), 0.0)));
        cut = max(cut, 0.6 * fall * gully_cut(textureSampleLevel(f_maps, samp_linear, sim_uv(xz + along * (0.12 * t)), 0.0)));
    }
    return cut;
}

@compute @workgroup_size(8, 8)
fn cs_form(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= par.size)) {
        return;
    }
    raising = par.raised != 0u;
    let i = par.base + vec2<i32>(id.xy);
    let xz = lattice_xz(i);
    let base = vec3<f32>(xz.x, smooth_height(xz), xz.y);
    cloud_px = par.texel;
    var offset = vec3<f32>(0.0);
    var rock = 0.0;
    var attr = vec4<f32>(0.5, 0.5, 0.5, 0.0);
    let lie = lie_at(xz);
    if (lie.rocky > 0.3) {
        let site = rock_site(xz);
        rock = rock_amount(xz, base.y, lie.rocky, site);
        let amount = rock * wall_amount(lie.rocky) * dry_foot(xz, base.y + raised_at(xz).x);
        if (amount > 0.0) {
            // Höhe, die ein Texel an der Wand deckt: aus der Fläche selbst, das
            // geglättete Gefälle unterschätzt Wände um das Mehrfache.
            let e = max(par.texel, surface_texel());
            let gx = ground_lod(xz + vec2<f32>(e, 0.0), 0.0) - ground_lod(xz - vec2<f32>(e, 0.0), 0.0);
            let gz = ground_lod(xz + vec2<f32>(0.0, e), 0.0) - ground_lod(xz - vec2<f32>(0.0, e), 0.0);
            let steep = max(max(length(vec2<f32>(gx, gz)) / (2.0 * e), lie.slope), 1.0);
            let cut = gully_near(xz, lie.out_dir.xz);
            let form = rock_form(base, site, 1.2 * par.texel, 3.0 * par.texel * steep, cut);
            let k = contour_curvature(xz) * smoothstep(0.35, 1.1, lie.slope);
            let d = min(form.d * amount, 0.5 / max(-k, 1e-3));
            // Der Schuttfächer in der Kerbe ist nur Material: höbe er sie an, stülpte sich die Fläche in
            // der engen Rinne um, und in der Wand stünde ein Loch.
            offset = lie.out_dir * d;
            attr = vec4<f32>(form.tone, form.hard, form.facet, form.crack);
        }
        rock = rock_edge(xz, rock, attr.z);
    }
    let snow = field(f_surface, sim_uv(xz)).b;
    if (snow > 0.05) {
        // Auflage rundet flache Stellen; Wächten bauen nach Lee aus (Westwind der Sim).
        let lay = smoothstep(0.1, 0.6, snow) * (1.0 - smoothstep(0.7, 1.4, lie.slope));
        let crest = smoothstep(0.25, 0.9, lie.rocky - lie.slope);
        offset.y += select(lay * (0.05 + 0.05 * cloud(xz * 1.7 + 5.0, 1.7)), snow_depth(xz, snow_hold(xz, snow, lie.slope)), sw_on(SW_SURFACE_LOOSE));
        offset.x += 0.20 * lay * crest * smoothstep(0.35, 0.65, cloud(xz * 0.8 + 61.0, 0.8));
        rock *= 1.0 - 0.8 * lay;
    }
    textureStore(o_disp, slot(i), vec4<f32>(offset, rock));
    textureStore(o_attr, slot(i), attr);
}

// Punkt der gezeichneten Fläche an Gitterplatz i.
fn point_at(i_in: vec2<i32>) -> vec3<f32> {
    let i = clamp(i_in, vec2<i32>(0), vec2<i32>(par.side - 1));
    let xz = lattice_xz(i);
    return vec3<f32>(xz.x, smooth_height(xz), xz.y) + textureLoad(i_disp, slot(i), 0).xyz;
}

// Derselbe Punkt, wie er im Bild steht: samt Strich.
fn seen_at(i: vec2<i32>) -> vec3<f32> {
    var p = point_at(i);
    if (raising) {
        p.y += raised_at(lattice_xz(i)).x;
    }
    return p;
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
            let v = seen_at(i + dirs[a] * s) - p;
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
    // Über der Fläche beginnen, so hoch wie der feine Bruch: eine Wand, die nur
    // streift, beschattet sich nicht selbst; das leistet die Normale.
    let q = p + n * (0.7 * par.texel + 0.05);
    for (var s = 1; s < REACH; s++) {
        let v = seen_at(i + vec2<i32>(round(dir * f32(s)))) - q;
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
    raising = par.raised != 0u;
    let i = par.base + vec2<i32>(id.xy);
    let xz = lattice_xz(i);
    let p = point_at(i);
    let up = raised_at(xz);
    let pu = 0.5 * (point_at(i + vec2<i32>(1, 0)) - point_at(i - vec2<i32>(1, 0)));
    let pv = 0.5 * (point_at(i + vec2<i32>(0, 1)) - point_at(i - vec2<i32>(0, 1)));
    var n = normalize(cross(pv, pu));
    if (raising) {
        n = normalize(vec3<f32>(n.x - up.y * n.y, n.y, n.z - up.z * n.y));
    }
    let attr = textureLoad(o_albedo, slot(i));
    let lie = lie_at(xz);
    cloud_px = par.texel;

    var g: GroundPoint;
    g.world = p + vec3<f32>(0.0, up.x, 0.0);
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
    var m = ground_material(g);

    if (raising) {
        // Das Bild neigt die Fläche selbst um das Gefälle des Strichs (`lift_normal`).
        let bent = m.normal;
        m.normal = normalize(vec3<f32>(bent.x + up.y * bent.y, bent.y, bent.z + up.z * bent.y));
    }

    var occ = occlusion(i, g.world, n);
    if (par.level > 0) {
        let uv = (xz - frame.field_rect.xy) / (2.0 * par.texel * f32(par.n));
        occ.x *= textureSampleLevel(parent_light, samp_repeat, uv, 0.0).w;
        occ.y = min(occ.y, textureSampleLevel(parent_weights, samp_repeat, uv, 0.0).w);
    }
    // Acht Bit je Achse, die Rundung verrauscht: auf glatten Hängen stünden sonst Stufen im Licht.
    let dither = (hash23(i, 911) - 0.5) / 127.0;
    textureStore(o_light, slot(i), vec4<f32>(clamp(m.normal + dither, vec3<f32>(-1.0), vec3<f32>(1.0)), occ.x));
    textureStore(o_albedo, slot(i), vec4<f32>(sqrt(m.albedo), m.roughness));
    textureStore(o_weights, slot(i), vec4<f32>(m.rock, m.stones, m.wet, occ.y));
}
