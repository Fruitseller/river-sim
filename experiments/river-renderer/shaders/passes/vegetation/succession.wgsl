// Auengeschichte im Bewuchs (Schalter `veg_aue`): Man soll dem Bewuchs ansehen, wo der
// Fluss früher lief. Quelle ist allein `aue_at` (common/aue.wgsl).
//
//   Altarm               das deutlichste Zeichen: Sichel aus hohem Röhricht im Bett, am
//                        steilen alten Ufer dichte Weiden, am flachen Seggen
//   Alter der Bank       breite Zonen mit klarem Sprung in Höhe und Farbe:
//                        Kies → silbriges Weidendickicht → helles Weichholz → dunkles Hartholz
//   Wall und Senke       nur Feinstruktur: Senken schneiden Gassen mit harter Kante, durch
//                        Rauschen aufgerissen, nie Reihe für Reihe
//
// WO Wald steht, sagt weiter die Maske der Sim (`forest`). Die Geschichte wählt darin Art,
// Höhe und Farbe des Dachs; auf der jüngsten Bank ist es ein Dickicht statt Bäumen.
// Außerhalb zeichnen Gebüsch, Röhricht und Kraut.
#import "passes/vegetation/veg.wgsl"
#import "common/aue.wgsl"

// Kronen sind 0,2–0,4 Welt breit: engere Wälle als dieser Abstand zählen nicht.
const AUE_CROWN_SPACING: f32 = 1.0;

struct Floodplain {
    on: f32,       // 0 keine Aue … 1
    stage: f32,    // 0 Kies · 1 Weidendickicht · 2 Weichholz · 3 Hartholz (stetig dazwischen)
    lift: f32,     // Wall (+) gegen Senke (−), aufgerissen, etwa −0,8…0,8
    wall: f32,     // −1 Senke … +1 Wall, roh
    bed: f32,      // Altarm-Bett 0…1
    q: f32,        // Abstand von seiner Achse in halben Breiten
    rim: f32,      // Streifen außen am Bett 0…1
    steep: f32,    // 0 flaches Gleitufer … 1 altes Prallufer
    fill: f32,     // Verlandung des Altarms 0…1
}

// Stufen auf Dritteln der Altersskala (rund 1600 und 5900 Jahre), Pioniere ab etwa 400.
// Die Kante zweier Baumhöhen ist eine alte Uferlinie, aber einige Kronen breit.
// `ripe` Vorsprung der Pioniere an dieser Stelle.
fn aue_stage(age01: f32, ripe: f32) -> f32 {
    return smoothstep(0.02, 0.09, age01 + ripe) + smoothstep(0.29, 0.38, age01) + smoothstep(0.61, 0.71, age01);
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
    // Der Unterschied innerhalb EINER Bank zählt anderthalbfach: vom Ufer landein durchläuft
    // sie so mehrere Stufen, und deren Grenzen zeichnen den Bogen.
    // Feines Rauschen verzahnt die Zonen: ihre Grenze ist ein Saum, keine Linie.
    let fine = veg_fbm(xz * 6.5, 241u) - 0.5;
    // Kahl ist nur, was wirklich frisch liegt: nach unten zählt höchstens das wahre Alter.
    let spread = max(a.set01 + 1.5 * (a.age01 - a.set01), min(a.age01, 0.14));
    f.stage = aue_stage(spread + 0.06 * broad + 0.04 * small + 0.06 * fine, aue_age01(aue_ripe(xz, a.age)) - a.age01);
    f.wall = a.line;
    // Der Wall führt: Säume laufen dem alten Ufer entlang und brechen nur hier und da ab. Mit
    // festem Gewicht stünden sie wie Rebzeilen, mit mehr Rauschen läse man keinen Bogen.
    let lead = mix(0.65, 1.25, smoothstep(0.38, 0.60, veg_fbm(xz * 0.62, 223u)));
    f.lift = lead * a.line + 0.8 * broad + 0.35 * small;
    f.bed = a.on * smoothstep(0.0, 0.2, a.oxbow);
    f.q = a.oxq;
    f.rim = a.on * smoothstep(0.92, 1.05, a.oxq) * (1.0 - smoothstep(1.34, 1.60, a.oxq));
    f.steep = smoothstep(-0.25, 0.25, a.oxbank);
    f.fill = a.fill;
    return f;
}

// Baumart: `u` je Horst, `v` je Baum.
fn pick_floodplain(f: Floodplain, u: f32, v: f32) -> u32 {
    if (f.rim > 0.5) { return select(SP_WILLOW, SP_ALDER, v > 0.70); }
    if (f.bed > 0.5 || f.lift < -0.35) { return select(SP_ALDER, SP_WILLOW, v > 0.8); }
    if (f.stage < 1.5) { return select(SP_WILLOW, SP_POPLAR, v > 0.92); }
    if (f.stage < 2.5) {
        let w = u * 0.6 + v * 0.4;
        if (w < 0.50) { return SP_POPLAR; }
        return select(SP_ALDER, SP_WILLOW, w < 0.74);
    }
    return select(SP_OAK, SP_ASH, u * 0.6 + v * 0.4 > 0.62);
}

// Strauch im Dickicht: Weiden, fleckenweise Erlen.
fn pick_scrub(xz: vec2<f32>, v: f32) -> u32 {
    return select(SP_WILLOW, SP_ALDER, v > mix(0.98, 0.45, smoothstep(0.52, 0.64, veg_fbm(xz * 1.4, 227u))));
}

// Bestandsalter wie `veg_site.b`.
fn floodplain_age(stage: f32) -> f32 {
    return 0.14 + 0.18 * smoothstep(0.9, 1.5, stage) + 0.26 * smoothstep(1.5, 2.0, stage) + 0.24 * smoothstep(2.3, 2.8, stage);
}

// ZIELHÖHE gegenüber dem Waldbaum, durch die des Meshes zu teilen (junge sind schon klein).
// Weichholz überragt alles, Hartholz steht niedriger und breiter.
fn floodplain_height(f: Floodplain) -> f32 {
    let grown = mix(0.60, 1.32, smoothstep(1.4, 1.6, f.stage));
    return mix(grown, 0.88, smoothstep(2.4, 2.6, f.stage)) * (1.0 + 0.18 * clamp(f.lift, -1.0, 1.0)) * (1.0 - 0.35 * f.rim);
}

// Dickicht: niedrig am Wasser, steigt zur älteren Seite und auf den Wällen an.
fn scrub_height(f: Floodplain) -> f32 {
    return (0.22 + 0.10 * smoothstep(0.7, 1.3, f.stage) + 0.14 * f.rim * f.steep) * (1.0 + 0.25 * clamp(f.lift, -1.0, 1.0));
}

// Höchste Pflanze am Altarm (Welt), wie `river_cap` am Fluss: höhere Bäume deckten das Bett
// im Schrägblick zu, und gerade die Sichel soll man sehen. Eine halbe Breite ist ~0,5 Welt.
// `v` je Pflanze: bei gleichem Deckel für alle stünde der Saum als glatt geschorene Fläche da.
fn arm_cap(f: Floodplain, v: f32) -> f32 {
    return mix(9.0, (0.13 + 0.22 * max(f.q - 1.0, 0.0)) * (0.60 + 0.65 * v), f.on * smoothstep(2.5, 2.2, f.q));
}

// Farbe über die Art hinaus. Weiden silbergrau und entsättigt, Weichholz frisch und hell,
// Hartholz dunkel und stumpf.
fn floodplain_tone(f: Floodplain) -> vec3<f32> {
    let silver = vec3<f32>(1.32, 1.20, 1.12);
    let fresh = vec3<f32>(1.20, 1.20, 0.80);
    let dark = vec3<f32>(0.58, 0.64, 0.66);
    let tone = mix(mix(silver, fresh, smoothstep(1.4, 1.6, f.stage)), dark, smoothstep(2.4, 2.6, f.stage));
    return mix(vec3<f32>(1.0), mix(tone, silver, f.rim * f.steep), f.on);
}

fn toned(tint: u32, tone: vec3<f32>) -> u32 {
    let t = unpack4x8unorm(tint);
    return pack4x8unorm(vec4<f32>(t.rgb * tone, t.a));
}
