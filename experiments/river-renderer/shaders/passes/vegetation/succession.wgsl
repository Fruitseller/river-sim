// Auengeschichte im Bewuchs (Schalter `veg_aue`): Man soll dem Bewuchs ansehen, wo der
// Fluss früher lief. Quelle ist allein `aue_at` (common/aue.wgsl).
//
//   Alter der Bank       Hauptachse, breite Stufen quer zur Schlinge:
//                        Kies → Pionierkraut → Weidengebüsch → Weichholz → Hartholz
//   Wall und Senke       Feinstruktur darin: Wall dichter und trockener, Senke offen und
//                        nass; durch Rauschen aufgerissen, nie Reihe für Reihe
//   Altarm               Röhricht im Bett, Weiden am alten Ufer, Narben als Krautbogen
//
// WO Wald steht, sagt weiter die Maske der Sim (`forest`): darin schließt das Dach auf jeder
// Bank, die jüngste trägt Weiden in Buschhöhe. Man liest das Alter an Höhe und Farbe des
// Dachs, nicht an fehlenden Bäumen. Außerhalb zeichnen Gebüsch, Röhricht und Kraut.
#import "passes/vegetation/veg.wgsl"
#import "common/aue.wgsl"

// Kronen sind 0,2–0,4 Welt breit: engere Wälle als dieser Abstand zählen nicht.
const AUE_CROWN_SPACING: f32 = 1.0;

struct Floodplain {
    on: f32,       // 0 keine Aue … 1
    stage: f32,    // 0 Kies · 1 Weidengebüsch · 2 Weichholz · 3 Hartholz (stetig dazwischen)
    lift: f32,     // Wall (+) gegen Senke (−), aufgerissen, etwa −0,8…0,8
    wall: f32,     // −1 Senke … +1 Wall, roh
    bed: f32,      // Altarm-Bett 0…1
    rim: f32,      // altes Ufer des Altarms 0…1
    fill: f32,     // Verlandung des Altarms 0…1
}

// Stufen auf den Vierteln der Bankalter (1200, 3800, 7800 Jahre), gegenüber der Natur rund
// 50-fach gedehnt. Kurze Übergänge: die Kante zweier Baumhöhen IST eine alte Uferlinie.
fn aue_stage(years: f32) -> f32 {
    return smoothstep(200.0, 500.0, years) + smoothstep(1300.0, 1700.0, years) + smoothstep(4800.0, 5800.0, years);
}

fn floodplain_at(xz: vec2<f32>, spacing: f32) -> Floodplain {
    var f: Floodplain;
    if (!sw_on(SW_VEG_AUE)) {
        return f;
    }
    let a = aue_at(xz, spacing / AUE_MIN_PX);
    if (a.on <= 0.0) {
        return f;
    }
    let broad = veg_fbm(xz * 0.95, 181u) - 0.5;
    let small = veg_fbm(xz * 2.6, 191u) - 0.5;
    f.on = a.on;
    // Verwackelt: der Bestand wächst nicht auf den Tag genau.
    f.stage = aue_stage(a.age * exp2(0.9 * broad + 0.5 * small));
    f.wall = a.line;
    f.lift = 0.60 * a.line + 1.1 * broad + 0.6 * small;
    f.bed = a.on * smoothstep(0.0, 0.25, a.oxbow);
    f.rim = a.on * smoothstep(0.95, 1.08, a.oxq) * (1.0 - smoothstep(1.4, 1.65, a.oxq));
    f.fill = a.fill;
    return f;
}

// Baumart: `u` je Horst, `v` je Baum.
fn pick_floodplain(f: Floodplain, u: f32, v: f32) -> u32 {
    if (f.bed > 0.5 || f.lift < -0.35) {
        return select(SP_ALDER, SP_WILLOW, v > 0.8);
    }
    if (f.rim > 0.5 || f.stage < 1.4) {
        return select(SP_WILLOW, SP_POPLAR, v > 0.88);
    }
    if (f.stage < 2.5) {
        let w = u * 0.6 + v * 0.4;
        if (w < 0.42) { return SP_POPLAR; }
        return select(SP_ALDER, SP_WILLOW, w < 0.72);
    }
    return select(SP_OAK, SP_ASH, u * 0.6 + v * 0.4 > 0.62);
}

// Bestandsalter wie `veg_site.b`.
fn floodplain_age(stage: f32) -> f32 {
    return 0.14 + 0.18 * smoothstep(0.9, 1.5, stage) + 0.26 * smoothstep(1.5, 2.0, stage) + 0.24 * smoothstep(2.3, 2.8, stage);
}

// ZIELHÖHE gegenüber dem Waldbaum, durch die des Meshes zu teilen (junge sind schon klein): Gebüsch niedrig, Pappeln am höchsten, Eichen breiter.
fn floodplain_height(f: Floodplain) -> f32 {
    // Schon das Gebüsch steigt vom Ufer weg an: der erste Jahresring.
    let grown = mix(mix(0.26, 0.56, smoothstep(0.3, 1.2, f.stage)), 1.16, smoothstep(1.3, 1.8, f.stage));
    return mix(grown, 0.90, smoothstep(2.3, 2.8, f.stage)) * (1.0 + 0.32 * clamp(f.lift, -1.0, 1.0));
}

// Farbe über die Art hinaus: silbrig junge Weiden, helles Weichholz, dunkles Hartholz.
fn floodplain_tone(f: Floodplain) -> vec3<f32> {
    let young = mix(vec3<f32>(0.92, 1.12, 0.98) * (1.0 + 0.22 * clamp(f.lift, -1.0, 1.0)), vec3<f32>(1.06, 1.12, 0.95), smoothstep(1.3, 1.8, f.stage));
    return mix(vec3<f32>(1.0), mix(young, vec3<f32>(0.60, 0.78, 0.80), smoothstep(2.3, 2.8, f.stage)), f.on);
}

fn toned(tint: u32, tone: vec3<f32>) -> u32 {
    let t = unpack4x8unorm(tint);
    return pack4x8unorm(vec4<f32>(t.rgb * tone, t.a));
}
