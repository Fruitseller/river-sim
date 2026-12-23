// Gedächtnis des Walds: Folgt ein Weltstand auf einen anderen (`Renderer::following`), wächst
// der Wald weiter, statt neu gesetzt zu werden. Was die Sim nicht ändert, erneuert sich nur
// langsam: je Jahr der 1/RENEWAL-te Teil, auf jungen Bänken mehr. Wo ihre Waldmaske oder das
// Gelände wechselt, gilt sofort der neue Standort. Ohne Vorgänger ist die Rate überall 1.
#import "passes/vegetation/veg.wgsl"
#import "common/aue.wgsl"

struct Memory {
    years: f32,          // seit dem Vorgänger
    on: f32,             // 0 kein Vorgänger
    salt: u32,           // je Stand ein anderer Wurf
    left: f32,           // so viel vom Übergang des Vorgängers steht noch aus, wenn match.wgsl läuft
}

@group(3) @binding(16) var forest_now: texture_2d<f32>;
@group(3) @binding(17) var forest_then: texture_2d<f32>;
@group(3) @binding(18) var heights_now: texture_2d<f32>;
@group(3) @binding(19) var heights_then: texture_2d<f32>;
@group(3) @binding(20) var<uniform> memory: Memory;

// Jahre, in denen sich ein Bestand erneuert, ohne dass die Sim etwas ändert.
const RENEWAL: f32 = 1000.0;
const RENEWAL_YOUNG: f32 = 60.0;     // auf frischer Bank

// Die Sim-Zelle ist gröber als ein Waldrand: `forest` verwackelt gelesen.
fn forest_wobble(xz: vec2<f32>) -> vec2<f32> {
    return 0.34 * (vec2<f32>(veg_fbm(xz * 3.1, 11u), veg_fbm(xz * 3.1, 23u)) - 0.5);
}

// Anteil des Bestands bei xz, der dem neuen Standort folgt.
fn renewal(xz: vec2<f32>) -> f32 {
    if (memory.on < 0.5) {
        return 1.0;
    }
    let uv = sim_uv(xz + forest_wobble(xz));
    let mask = abs(textureSampleLevel(forest_now, samp_linear, uv, 0.0).r - textureSampleLevel(forest_then, samp_linear, uv, 0.0).r);
    let here = sim_uv(xz);
    let ground = abs(textureSampleLevel(heights_now, samp_linear, here, 0.0).r - textureSampleLevel(heights_then, samp_linear, here, 0.0).r)
        * frame.world.x;
    let at = channel_uv(xz);
    let age = max(aue_info().w - textureSampleLevel(aue_time, samp_linear, at, 0.0).r, 0.0);
    let span = mix(RENEWAL, clamp(0.5 * age, RENEWAL_YOUNG, RENEWAL), aue_form_at(at, 0.0).a);
    return clamp(max(1.0 - exp(-memory.years / span), max(4.0 * mask, 10.0 * (ground - 0.03))), 0.0, 1.0);
}
