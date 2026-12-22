// Antwort der Pflanzen auf den Wind. Was je Pflanze gleich ist (Neigung, Böe, Blitz),
// rechnet die Auswahl (cull.wgsl) einmal; der Vertex-Shader biegt und flirrt damit.
#import "common/frame.wgsl"
#import "common/meadow_wind.wgsl"
#import "passes/vegetation/veg.wgsl"

// Blitz der Kronen: fast nur die Vorderkante, dafür kräftig (Gras: `meadow_flash`). Ein
// Bestand ist dunkler und unruhiger als Gras, dieselbe Kurve ginge in ihm unter.
fn crown_flash(w: Wind) -> f32 {
    // Im Tal ist die Böe halb so stark wie auf der Kuppe; umschlagen soll das Laub in beiden.
    return min(0.10 * w.gust + 3.50 * wind_edge(w), 1.0);
}

struct Stir {
    lean: vec2<u32>,    // jetzt, im Vorbild: snorm2x16, ×2
    air: u32,           // unorm4x8: Blitz der Front, Unruhe
}

// Neigung in Vielfachen des Ausschlags `Hull::wind.x`, etwa −0,4…1,6. Zustandslos:
// das Nachschwingen folgt aus dem Unterschied zur Böe eine Viertelschwingung früher.
// Trifft die Front, schießt die Krone über, dahinter federt sie zurück.
fn plant_lean(w: Wind, root: vec2<f32>, height: f32, hz: f32, time: f32) -> u32 {
    let before = wind_at(root, height, time - 0.25 / max(hz, 0.1));
    let ring = 0.15 * sin(TAU * hz * time + dot(root, vec2<f32>(3.1, 2.3)));
    return pack2x16snorm(w.dir * (0.5 * (0.25 * w.mean + w.gust * (0.8 + ring) + 0.5 * (w.gust - before.gust))));
}

// Nur für die Kamera: die Schattenkarte zeigt stehende Kronen. Ein bis vier Abfragen des
// Windfelds: unter `STILL_PX` Pixeln Höhe sähe man die Neigung nicht, dort nur der Blitz.
const STILL_PX: f32 = 7.0;

fn plant_stir(root: vec2<f32>, height: f32, hz: f32, crown: bool, px: f32) -> Stir {
    let t = frame.time.x;
    let w = wind_at(root, height, t);
    let flash = sw(SW_VEG_SHEEN) * select(meadow_flash(w), crown_flash(w), crown);
    var s = Stir(vec2<u32>(0u), pack4x8unorm(vec4<f32>(flash, 0.0, 0.0, 0.0)));
    if (px < STILL_PX) {
        return s;
    }
    s.air = pack4x8unorm(vec4<f32>(flash, 0.25 * w.mean + w.gust, 0.0, 0.0));
    s.lean = vec2<u32>(plant_lean(w, root, height, hz, t));
    if (frame.time.y != 0.0) {
        let old = t - frame.time.y;
        s.lean.y = plant_lean(wind_at(root, height, old), root, height, hz, old);
    }
    return s;
}

// Weg eines Punkts: `weight` ist die Biegelinie, `reach` = Hull::wind in Welteinheiten.
fn sway(lean: u32, stir: f32, weight: f32, phase: f32, reach: vec4<f32>, time: f32) -> vec3<f32> {
    let bend = unpack2x16snorm(lean) * 2.0 * weight * reach.x;
    let flutter = weight * reach.z * stir * sin(TAU * (reach.w * time + phase));
    return vec3<f32>(bend.x - flutter * 0.34, flutter * 0.4 - dot(bend, bend) / max(reach.x * 6.0, 1e-5),
        bend.y + flutter * 0.94);
}
