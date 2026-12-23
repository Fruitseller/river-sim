// Boden der Aue: was frühere Uferlinien und Altarme hinterlassen haben, auch ohne
// Bewuchs an Farbe und Körnung ablesbar. Quelle ist allein `aue_at` (common/aue.wgsl, dort
// auch die Definition der Wälle); hier steht nur, woraus der Boden besteht.
//
//   jung → alt   heller Kies → Sand und Schluff → dünner, fahler Rasen → satte Wiese auf dunklem Lehm
//   Wall         grob und trocken: Kies liegt dort bis etwa 1000 Jahre offen
//   Senke        Auelehm: feucht, dunkel, glänzt; mit dem Alter schwächer
//   Altarm       Torf und Schlamm, ein Bogen aus eigenem Bodenton, trockener Uferwall darum
//
// Die Zeiten sind gegenüber der Natur gedehnt, sonst wäre fast der ganze Gürtel alte Wiese.
#import "fields/relief/fields.wgsl"
#import "common/aue.wgsl"

struct AueGround {
    on: f32,        // Deckung 0…1, 0 bei `aue_ground=0`
    gravel: f32,    // offener Kies und Sand 0…1
    grain: f32,     // 0 Sand … 1 Geröll
    grown: f32,     // so alt, dass kein Kies mehr offen liegt
    loam: f32,      // Sand und Schluff, noch lückig bewachsen
    peat: f32,      // Bett eines Altarms
    mud: f32,       // Schlick am Stillwasser statt Kies
    wet: f32,       // Senke, Altarm
    dark: f32,      // humos, Fuß alter Uferkanten
    dry: f32,       // Wall, Uferwall eines Altarms
    young: f32,     // dünner Rasen auf hellem Boden
    old: f32,       // tiefgründiger, dunkler Lehm
    levee: f32,     // davon der Uferwall um einen Altarm
}

// `px` Texel in Welt, `y` Höhe des Punkts.
fn aue_ground(xz: vec2<f32>, px: f32, y: f32) -> AueGround {
    var o = AueGround(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    if (!sw_on(SW_AUE_GROUND)) {
        return o;
    }
    // Kaum verwackelt: Wälle und Senken müssen auf denen des Reliefs liegen.
    let wobble = (vec2<f32>(cloud(xz * 3.1 + 7.0, 3.1), cloud(xz * 3.1 + 53.0, 3.1)) - 0.5) * 0.08;
    var a = aue_at(xz + wobble, px);
    // Unter dem Meer ist keine Aue mehr: ein ertrunkener Altarm stünde als dunkler Fleck im
    // hellen Schelf.
    a.on *= smoothstep(-0.02, 0.06, y - frame.grid.w);
    if (a.on < 0.01) {
        return o;
    }
    o.on = a.on;
    let swale = max(-a.line, 0.0);
    let crest = max(a.line, 0.0);
    // `oxbow` gilt nur mit Deckung; am Rand des Betts läuft das Alter durch, also weich.
    let bed = smoothstep(0.03, 0.25, a.oxbow);
    let faded = smoothstep(2500.0, 9000.0, a.age);
    let ragged = cloud(xz * 2.3 + 5.0, 2.3) + 0.5 * cloud(xz * 8.0 + 31.0, 8.0) - 0.75;
    // Wälle und Senken zeichnen sich nur stellenweise ab. Als durchgehende Linien läsen sich
    // die alten Ufer von weitem als Reisterrassen, auch ohne jedes Relief.
    let trace = mix(0.20, 1.0, smoothstep(0.40, 0.62, cloud(xz * 0.55 + 11.0, 0.55) + 0.25 * ragged)) * (1.0 - 0.65 * faded);
    // Grenzen fransen in der ZEIT: so bleiben sie auf früheren Ufern.
    let age = aue_ripe(xz, a.age) * exp2(1.4 * ragged);

    // Kahl bleibt, was jedes Hochwasser überströmt, aber nie, wo die Sim schon Bewuchs führt.
    // Nur auf Wällen liegt der grobe Kies länger offen: in Stücken, nie als durchgehende Linie.
    let green = smoothstep(0.20, 0.75, field(f_veg, sim_uv(xz)).r + 0.25 * ragged);
    let above = y - a.w_near;
    let low = (1.0 - smoothstep(0.02, 0.05, above + 0.02 * ragged)) * (1.0 - smoothstep(700.0, 1600.0, age));
    let fresh = max(1.0 - smoothstep(180.0, 420.0, age), low) * (1.0 - green);
    let stretch = smoothstep(0.42, 0.62, cloud(xz * 0.9 + 73.0, 0.9) + 0.35 * ragged);
    let wall = smoothstep(0.15, 0.80, a.line + 0.5 * ragged) * (1.0 - smoothstep(650.0, 1300.0, age)) * stretch * mix(0.60, 0.35, green);
    let bare = max(fresh, wall);
    o.gravel = a.on * (1.0 - bed) * bare;
    o.grain = clamp(mix(0.60, 0.18, smoothstep(40.0, 400.0, age)) + 0.30 * crest - 0.20 * swale, 0.0, 1.0);
    o.grown = a.on * smoothstep(300.0, 1200.0, age) * (1.0 - bare);
    o.loam = a.on * (1.0 - bed) * (1.0 - bare) * (1.0 - smoothstep(900.0, 2600.0, age)) * (0.45 + 0.30 * swale)
        * mix(0.35, 1.0, smoothstep(0.35, 0.65, cloud(xz * 1.4 + 19.0, 1.4) + 0.3 * ragged));

    // Nur an stehendem Wasser: am Lauf bleibt der Kies.
    let c = channel_at(xz);
    let still = select(1.0, smoothstep(0.5, 0.9, c.shore), flow_at(xz).w > 1e-3);
    o.mud = a.on * still * (1.0 - smoothstep(0.0, 0.05, y - c.level + 0.02 * ragged));
    // Ein Altarm bleibt eine Sichel, auch nach Jahrtausenden: moorig im Bett, außen der trockene Uferwall.
    o.peat = a.on * bed * (1.0 - 0.2 * faded);
    o.wet = a.on * max(trace * smoothstep(0.05, 0.80, swale), bed * (1.0 - 0.2 * faded) * (1.0 - 0.25 * a.fill));
    o.dark = 0.6 * o.wet + 0.25 * a.on * max(-a.scarp, 0.0);
    let levee = smoothstep(0.95, 1.20, a.oxq) * (1.0 - smoothstep(1.35, 1.75, a.oxq));
    o.levee = a.on * levee * (1.0 - 0.35 * faded);
    o.dry = max(a.on * trace * crest, o.levee);
    o.young = a.on * (1.0 - bed) * (1.0 - smoothstep(1500.0, 5500.0, age));
    o.old = a.on * smoothstep(6000.0, 14000.0, age);
    return o;
}
