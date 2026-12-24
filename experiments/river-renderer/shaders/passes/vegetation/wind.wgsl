// Antwort der Pflanzen auf den Wind. Was je Pflanze gleich ist (Neigung, Böe, Blitz),
// rechnet die Auswahl (cull.wgsl) einmal; der Vertex-Shader biegt und flirrt damit.
#import "common/frame.wgsl"
#import "common/meadow_wind.wgsl"
#import "passes/vegetation/veg.wgsl"

struct Stir {
    lean: vec2<u32>,    // jetzt, im Vorbild: snorm2x16, ×2
    air: u32,           // unorm4x8: Unruhe der Böe im Laub, Flirren
}

// Ein gedämpfter Schwinger (Dämpfung 0,25) antwortet auf den Verlauf der Böe: drei Proben aus
// ihrer Vergangenheit, in Schwingungsdauern T, gewichtet mit seiner Impulsantwort. Eine
// ankommende Böe neigt ihn so in T/4, schwingt über (1,4) und pendelt aus. Aus der Zeit
// seit der Front gerechnet spränge er, wo eine Böe die andere ablöst.
const LAG = vec3<f32>(0.15, 0.37, 0.75);
const PULL = vec3<f32>(0.79, 0.65, -0.44);

// Neigung in Vielfachen des Ausschlags `Hull::wind.x`, etwa −0,3…1,3. `r` je Pflanze:
// Verzug, Anteil, Takt, Phase. So schwingen Nachbarn nicht im Gleichschritt.
fn plant_lean(dir: vec2<f32>, mean: f32, gusts: vec3<f32>, r: vec4<f32>, hz: f32, time: f32) -> u32 {
    // Grundunruhe aus zwei Takten ohne gemeinsame Periode: nie still, nie gleichmäßig.
    let idle = 0.6 * sin(TAU * (hz * time + r.w)) + 0.4 * sin(TAU * (1.7 * hz * time + 3.7 * r.w));
    let calm = 0.3 + 0.7 * mean + 0.6 * gusts.x;
    let along = 0.26 * mean + 1.15 * mix(0.6, 1.0, r.y) * dot(PULL, gusts * (1.6 - 0.6 * gusts)) + 0.11 * calm * idle;
    let across = 0.08 * calm * sin(TAU * (1.3 * hz * time + 5.3 * r.w));
    return pack2x16snorm(0.5 * sw(SW_VEG_WIND) * (dir * along + vec2<f32>(-dir.y, dir.x) * across));
}

// Nur für die Kamera: die Schattenkarte zeigt stehende Kronen. `px` Höhe im Bild, `unit`
// Bildpunkt in Welt. Eine Abfrage des Windfelds, drei, wo man die Neigung sieht.
const STILL_PX: f32 = 7.0;

fn plant_stir(root: vec2<f32>, height: f32, species_hz: f32, crown: bool, px: f32, unit: f32) -> Stir {
    let t = frame.time.x;
    let r = hash4(vec2<i32>(round(root * 512.0)), 251u);
    let hz = species_hz * (0.85 + 0.30 * r.z);
    let period = min(1.0 / max(hz, 0.1), 5.0);
    let late = t - 0.45 * r.x;
    // Gras liest den Wind in der Höhe der fernen Wiese: gleiche Stärke, gleiche Flecken.
    let y = select(MEADOW_WIND_HEIGHT, height, crown);
    let w = wind_at(root, y, select(t, late - LAG.x * period, crown));
    let shimmer = select(meadow_shimmer(root, w, t, unit), w.gust, crown);
    let share = select(1.0, mix(0.35, 1.0, r.y), crown);
    if (px < STILL_PX) {
        return Stir(vec2<u32>(0u), pack4x8unorm(vec4<f32>(sw(SW_VEG_SHEEN) * share * shimmer, 0.0, 0.0, 0.0)));
    }
    let dt = frame.time.y;
    var gusts = vec3<f32>(w.gust, wind_at(root, y, late - LAG.y * period).gust, wind_at(root, y, late - LAG.z * period).gust);
    // Vorbild: jede Probe rückt ein Bild weit auf die nächstältere zu.
    let back = clamp(vec2<f32>(dt) / (max(LAG.yz - LAG.xy, vec2<f32>(0.01)) * period), vec2<f32>(0.0), vec2<f32>(1.0));
    var before = vec3<f32>(mix(gusts.xy, gusts.yz, back), gusts.z);
    var way = w;
    var way_before = w;
    if (!crown) {
        // Ein langer Halm legt je Bild mehrere Pixel zurück: Stimmt sein Vorbild nicht genau,
        // verschmiert ihn das TAAU. Darum hier noch einmal gefragt statt genähert.
        way_before = wind_at(root, y, t - dt);
        before.x = way_before.gust;
        // Gras biegt sich auch mit den Wellen der Wiese, und dort, wo sie schimmert.
        let at = late - LAG * period;
        gusts = clamp(max(gusts, 0.72 * waves(root, w, at)), vec3<f32>(0.0), vec3<f32>(1.0));
        before = clamp(max(before, 0.72 * waves(root, way_before, at - dt)), vec3<f32>(0.0), vec3<f32>(1.0));
        way = swath(root, w);
        way_before = swath(root, way_before);
    }
    // Blätter drehen sich, wenn der Ast sich bewegt: dieselben Proben wie die Neigung, je Baum
    // verschieden stark. Gras schimmert wie die Wiese dahinter (common/meadow_wind.wgsl).
    let leaves = select(shimmer, mix(gusts.x, gusts.y, 0.35), crown);
    let air = pack4x8unorm(vec4<f32>(sw(SW_VEG_SHEEN) * share * leaves, (0.14 + 0.28 * w.mean + 0.8 * gusts.x) * min(sw(SW_VEG_WIND), 1.5), 0.0, 0.0));
    return Stir(vec2<u32>(plant_lean(way.dir, way.mean, gusts, r, hz, t), plant_lean(way_before.dir, way_before.mean, before, r, hz, t - dt)), air);
}

fn waves(root: vec2<f32>, w: Wind, at: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(meadow_wave(root, w, at.x), meadow_wave(root, w, at.y), meadow_wave(root, w, at.z));
}

// Hohes Gras liegt schon in Schwaden, jeder Schlag etwas anders gekämmt.
fn swath(root: vec2<f32>, w: Wind) -> Wind {
    let own = vec2<f32>(vnoise(root * 1.1 + 17.0), vnoise(root * 0.8 + 59.0)) - 0.5;
    var out = w;
    out.dir = normalize(w.dir + 1.3 * own.x * vec2<f32>(-w.dir.y, w.dir.x));
    out.mean = max(w.mean + 1.6 * own.y, 0.0);
    return out;
}

// Weg eines Punkts: `weight` ist die Biegelinie, `reach` = Hull::wind in Welteinheiten.
fn sway(lean: u32, stir: f32, weight: f32, phase: f32, reach: vec4<f32>, time: f32) -> vec3<f32> {
    let bend = unpack2x16snorm(lean) * 2.0 * weight * reach.x;
    // Blätter zittern in Schüben, nicht als Metronom.
    let bout = 0.65 + 0.35 * sin(TAU * (0.31 * reach.w * time + 2.3 * phase));
    let flutter = weight * reach.z * stir * bout * sin(TAU * (reach.w * time + phase));
    return vec3<f32>(bend.x - flutter * 0.34, flutter * 0.4 - dot(bend, bend) / max(reach.x * 6.0, 1e-5),
        bend.y + flutter * 0.94);
}

// Wie weit ein Blatt gerade auf seine Unterseite gedreht ist, 0…1. `out` ab Stamm (Kronen-
// radien, Welt-xz), `up` 0…1 in der Krone, `id` je Blatt. Luv und Wipfel zuerst, in Flecken
// von Astgröße, die mit dem Wind durch die Krone laufen; `fine` 0…1 löst Blätter auf.
fn leaf_turn(stir: f32, out: vec2<f32>, up: f32, id: f32, hz: f32, phase: f32, fine: f32) -> f32 {
    let exposed = clamp(0.40 - 0.45 * dot(out, WIND_DIR) + 0.55 * up, 0.0, 1.0);
    // Zwei Wellen ohne gemeinsame Periode: unregelmäßig, je Vertex billiger als Rauschen.
    let along = dot(out, WIND_DIR);
    let side = dot(out, vec2<f32>(-WIND_DIR.y, WIND_DIR.x));
    let patch_ = 0.5 + 0.28 * sin(TAU * (0.45 * frame.time.x - 0.7 * along + 0.9 * up + phase))
        + 0.22 * sin(TAU * (0.29 * frame.time.x - 0.4 * along + 1.1 * side - 0.5 * up + 2.7 * phase));
    let leaf = 0.5 + 0.5 * sin(TAU * (0.6 * hz * frame.time.x + 7.0 * id));
    return stir * exposed * mix(1.0, (0.3 + 1.4 * patch_) * (0.4 + 1.2 * leaf), fine);
}
