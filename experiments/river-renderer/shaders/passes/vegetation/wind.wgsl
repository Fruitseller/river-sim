// Antwort der Pflanzen auf den Wind. Was je Pflanze gleich ist (Neigung, Böe, Blitz),
// rechnet die Auswahl (cull.wgsl) einmal; der Vertex-Shader biegt und flirrt damit.
#import "common/frame.wgsl"
#import "common/wind.wgsl"
#import "passes/vegetation/veg.wgsl"

// Neigung in Vielfachen des Ausschlags `Hull::wind.x`, etwa −0,4…1,6. Zustandslos:
// das Nachschwingen folgt aus dem Unterschied zur Böe eine Viertelschwingung früher.
// Trifft die Front, schießt die Krone über, dahinter federt sie zurück.
fn plant_lean(root: vec2<f32>, height: f32, hz: f32, time: f32) -> vec2<f32> {
    let w = wind_at(root, height, time);
    let before = wind_at(root, height, time - 0.25 / max(hz, 0.1));
    let ring = 0.15 * sin(TAU * hz * time + dot(root, vec2<f32>(3.1, 2.3)));
    return w.dir * ((0.25 * w.mean + w.gust * (0.8 + ring) + 0.5 * (w.gust - before.gust)));
}

// Blitz 0…1, für Kronen, Gras und den fernen Wiesenton dieselbe Kurve: die Vorderkante
// leuchtet auf und klingt ab, ein Rest bleibt, solange die Böe weht. Zieht nach
// common/meadow_wind.wgsl um, sobald die Datei da ist.
fn meadow_flash(w: Wind) -> f32 {
    let edge = smoothstep(-WIND_RISE, 0.0, w.front) * exp(-max(w.front, 0.0) / 1.6);
    return w.gust * (0.20 + 0.80 * edge);
}

struct Stir {
    lean: vec2<u32>,    // jetzt, im Vorbild: snorm2x16, ×2
    air: u32,           // unorm4x8: Blitz der Front, Unruhe
}

// Nur für die Kamera: die Schattenkarte zeigt stehende Kronen.
fn plant_stir(root: vec2<f32>, height: f32, hz: f32) -> Stir {
    let t = frame.time.x;
    let w = wind_at(root, height, t);
    let flash = sw(SW_VEG_SHEEN) * meadow_flash(w);
    return Stir(vec2<u32>(pack2x16snorm(plant_lean(root, height, hz, t) * 0.5),
        pack2x16snorm(plant_lean(root, height, hz, t - frame.time.y) * 0.5)),
        pack4x8unorm(vec4<f32>(flash, 0.25 * w.mean + w.gust, 0.0, 0.0)));
}

// Weg eines Punkts: `weight` ist die Biegelinie, `reach` = Hull::wind in Welteinheiten.
fn sway(lean: u32, stir: f32, weight: f32, phase: f32, reach: vec4<f32>, time: f32) -> vec3<f32> {
    let bend = unpack2x16snorm(lean) * 2.0 * weight * reach.x;
    let flutter = weight * reach.z * stir * sin(TAU * (reach.w * time + phase));
    return vec3<f32>(bend.x - flutter * 0.34, flutter * 0.4 - dot(bend, bend) / max(reach.x * 6.0, 1e-5),
        bend.y + flutter * 0.94);
}
