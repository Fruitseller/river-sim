// Gruppe 3 des Geländes: Felder der Sim und Scans (Reihenfolge: `FIELDS` in
// renderer/src/passes/terrain/mod.rs) samt der Zugriffe darauf.
#import "common/surface.wgsl"
#import "common/geology.wgsl"

@group(3) @binding(0) var f_color: texture_2d<f32>;      // RGB Makrofarbe (linear), A Sand
@group(3) @binding(1) var f_surface: texture_2d<f32>;    // R Bewuchs, G Fels, B Schnee/Eis, A Härte
@group(3) @binding(2) var f_cover: texture_2d<f32>;      // R Schutt, G blankes Eis, B Rohboden, A Talwiese
@group(3) @binding(3) var f_bed: texture_2d<f32>;        // Schichtebene (Sim-Höhe)
@group(3) @binding(4) var f_province: texture_2d<f32>;   // Härte-Provinz −1…1
@group(3) @binding(5) var f_bar_age: texture_2d<f32>;    // Jahre seit Ablagerung, −1 keine Bank
@group(3) @binding(6) var f_maps: texture_2d<f32>;       // Synthese: R Abfluss, G Schutt, B Abtrag, A Korn
@group(3) @binding(7) var f_water: texture_2d<f32>;      // R Fluss-Intensität, G See-Gate
@group(3) @binding(8) var f_filled: texture_2d<f32>;     // Seespiegel (Sim-Höhe)
@group(3) @binding(9) var f_rain: texture_2d<f32>;
@group(3) @binding(10) var f_veg: texture_2d<f32>;       // Bewuchsdichte 0…1
@group(3) @binding(11) var f_forest: texture_2d<f32>;    // Waldmaske
@group(3) @binding(12) var f_bank: texture_2d<f32>;      // Lage zum Fluss (fields/bank.rs), nur für shore.wgsl

@group(3) @binding(20) var scan_albedo: texture_2d_array<f32>;  // rgb Albedo, a Höhe
@group(3) @binding(21) var scan_normal: texture_2d_array<f32>;  // rg Normale (OpenGL), b Rauheit
@group(3) @binding(22) var<uniform> scan_mean: array<vec4<f32>, 10>;
@group(3) @binding(23) var samp_repeat: sampler;

fn field(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t, samp_linear, uv, 0.0);
}

fn rock_site(xz: vec2<f32>) -> RockSite {
    let uv = sim_uv(xz);
    let e = 2.0 / frame.world.w;
    var s: RockSite;
    s.bed = field(f_bed, uv).r;
    s.bed_grad = vec2<f32>(field(f_bed, uv + vec2<f32>(e, 0.0)).r - field(f_bed, uv - vec2<f32>(e, 0.0)).r,
                           field(f_bed, uv + vec2<f32>(0.0, e)).r - field(f_bed, uv - vec2<f32>(0.0, e)).r)
                 / (4.0 * frame.world.z);
    s.province = field(f_province, uv).r;
    return s;
}

// Geglättetes Gefälle der Geländefläche (Welt), Fenster ≈ eine Sim-Zelle.
fn smooth_grad(xz: vec2<f32>) -> vec2<f32> {
    let lod = 2.0;
    let e = surface_texel() * exp2(lod);
    return vec2<f32>(
        surface_height_lod(xz + vec2<f32>(e, 0.0), lod) - surface_height_lod(xz - vec2<f32>(e, 0.0), lod),
        surface_height_lod(xz + vec2<f32>(0.0, e), lod) - surface_height_lod(xz - vec2<f32>(0.0, e), lod)) / (2.0 * e);
}

// Wo Fels ansteht, 0…1: die Felsmaske der Sim, dazu Köpfe harter Bänke, die
// aus steilem Grashang herausstechen. `slope` geglättetes Gefälle, `y` Höhe.
fn rock_amount(xz: vec2<f32>, y: f32, slope: f32, site: RockSite) -> f32 {
    let s = field(f_surface, sim_uv(xz));
    let hard = strata_hardness(strata_layer(y, site.bed), site.province);
    let patchy = fbm(xz * 1.7 + 5.1, 3) - 0.5;
    let outcrop = 0.62 * smoothstep(0.75, 1.9, slope) + 0.30 * hard * smoothstep(0.5, 1.1, slope) + 0.8 * patchy;
    // Unter Wasser liegt Sand auf dem Hang.
    let dry = smoothstep(frame.grid.w - 0.5, frame.grid.w - 0.05, y);
    return smoothstep(0.38, 0.62, s.g * 1.1 + outcrop) * smoothstep(0.35, 0.8, slope) * dry;
}

// Verschiebung: Betrag nur an Gefälle, sonst höbe sie die Ebene an.
fn wall_amount(slope: f32) -> f32 {
    return smoothstep(0.55, 1.5, slope) * sw(SW_SURFACE_ROCK);
}
