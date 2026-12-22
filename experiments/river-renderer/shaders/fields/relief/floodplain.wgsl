// Boden der Aue nach seinem Alter (research/konzept-auengeschichte.md § 4a): frischer
// Kies → Sand → Schluff → Rohboden → Wiese, Senken nass und dunkel, Kämme
// trocken. Quelle ist allein `aue_at`: jede Grenze liegt auf einem früheren Ufer.
// Die Zeiten sind rund 50× gedehnt, sonst wäre fast der ganze Gürtel alte Wiese.
#import "fields/relief/fields.wgsl"
#import "common/aue.wgsl"

struct AueGround {
    on: f32,        // Deckung 0…1, 0 bei `aue_ground=0`
    gravel: f32,    // frischer Kies und Sand 0…1
    grain: f32,     // 0 Sand … 1 Geröll
    grown: f32,     // so alt, dass kein Kies mehr offen liegt
    silt: f32,      // Schluff und Auelehm, noch offen
    raw: f32,       // Rohboden auf den Kämmen
    mud: f32,       // Schlick am Stillwasser statt Kies
    wet: f32,       // nasse Senke, Altarm
    dark: f32,      // humos, Fuß alter Uferkanten
    ridge: f32,     // −1 Senke … +1 Kamm: Feuchte und Ton der Wiese
}

// `px` Texel in Welt, `y` Höhe des Punkts.
fn aue_ground(xz: vec2<f32>, px: f32, y: f32) -> AueGround {
    var o = AueGround(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    if (!sw_on(SW_AUE_GROUND)) {
        return o;
    }
    // Verwackelt gelesen: wo das Alter springt, stünde sonst die Zellkante im Boden.
    let wobble = (vec2<f32>(cloud(xz * 3.1 + 7.0, 3.1), cloud(xz * 3.1 + 53.0, 3.1)) - 0.5) * 0.30;
    var a = aue_at(xz + wobble, px);
    // Unter dem Meer ist keine Aue mehr: ein ertrunkener Altarm stünde als dunkler Fleck im
    // hellen Schelf.
    a.on *= smoothstep(-0.02, 0.06, y - frame.grid.w);
    if (a.on < 0.01) {
        return o;
    }
    o.on = a.on;
    o.ridge = a.on * a.ridge;
    let swale = max(-a.ridge, 0.0);
    let crest = max(a.ridge, 0.0);
    // Grenzen fransen in der ZEIT: Hochwasser räumen und bedecken stückweise, aber
    // die Grenze bleibt ein Ufer. Kämme trocknen zuerst ab und wachsen eher zu.
    let ragged = cloud(xz * 2.3 + 5.0, 2.3) + 0.5 * cloud(xz * 8.0 + 31.0, 8.0) - 0.75;
    let age = a.age * exp2(1.6 * ragged + 0.5 * a.ridge);
    // Kahl bleibt, was jedes Hochwasser überströmt: knapp über dem Fluss auch nicht
    // mehr ganz junge Bänke. Alte Mulden im Hinterland sind Wiese, so tief sie liegen.
    let above = y - a.w_near;
    let low = (1.0 - smoothstep(0.02, 0.05, above + 0.02 * ragged)) * (1.0 - smoothstep(700.0, 1600.0, age));
    let bare = max(1.0 - smoothstep(220.0, 420.0, age), low);
    let bed = 1.0 - a.oxbow;
    o.gravel = a.on * bare * bed;
    o.grain = mix(0.60, 0.12, smoothstep(40.0, 260.0, age)) - 0.15 * swale;
    o.grown = a.on * smoothstep(300.0, 1200.0, age) * (1.0 - bare);
    o.silt = a.on * bed * smoothstep(180.0, 420.0, age) * (1.0 - smoothstep(700.0, 1500.0, age)) * (0.75 + 0.25 * swale);
    o.raw = 0.6 * a.on * bed * smoothstep(400.0, 800.0, age) * (1.0 - smoothstep(1000.0, 1900.0, age)) * crest;
    // Nur an stehendem Wasser: am Lauf bleibt der Kies.
    let c = channel_at(xz);
    let still = select(1.0, smoothstep(0.5, 0.9, c.shore), flow_at(xz).w > 1e-3);
    o.mud = a.on * still * (1.0 - smoothstep(0.0, 0.05, y - c.level + 0.02 * ragged));
    o.wet = a.on * clamp(max(swale * (1.0 - smoothstep(2000.0, 12000.0, a.age)), a.oxbow * (1.0 - 0.6 * a.fill)), 0.0, 1.0);
    o.dark = 0.5 * o.wet + 0.25 * a.on * max(-a.scarp, 0.0);
    return o;
}
