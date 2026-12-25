// Standort-Felder aus den Sim-Feldern (einmal je neuem Stand):
//   veg_site    r Baumdichte  g Nadelholz-Anteil  b Bestandsalter  a Wuchshöhe (Krummholz < 1)
//   veg_ground  r Gebüsch     g Schilf            b Gras/Kraut     a Feuchte
// Hier steht die Ökologie; `place.wgsl` zieht daraus nur noch Pflanzen.
#import "passes/vegetation/veg.wgsl"
#import "passes/vegetation/species.wgsl"
#import "common/channel.wgsl"
#import "passes/vegetation/succession.wgsl"
#import "passes/vegetation/memory.wgsl"

struct Bands {
    // Höhenbänder des Exports, Welt-Y: vegFull, vegNone, rockStart, rockFull
    veg_rock: vec4<f32>,
    // snowStart, snowFull, coniferLow, coniferHigh
    snow_conifer: vec4<f32>,
}

@group(3) @binding(0) var<uniform> bands: Bands;
@group(3) @binding(1) var shore: texture_2d<f32>;
@group(3) @binding(2) var field_veg: texture_2d<f32>;
@group(3) @binding(3) var field_riparian: texture_2d<f32>;
@group(3) @binding(4) var field_bar_age: texture_2d<f32>;
@group(3) @binding(5) var field_rain: texture_2d<f32>;
@group(3) @binding(6) var field_surface: texture_2d<f32>;
@group(3) @binding(7) var field_cover: texture_2d<f32>;
@group(3) @binding(8) var field_color: texture_2d<f32>;
@group(3) @binding(9) var field_flow: texture_2d<f32>;
@group(3) @binding(10) var site_out: texture_storage_2d<rgba8unorm, write>;
@group(3) @binding(11) var ground_out: texture_storage_2d<rgba8unorm, write>;

@group(3) @binding(14) var surface_top: texture_2d<f32>;      // sichtbare Fläche samt Fels (Welt-Y)
@group(3) @binding(15) var relief_weights: texture_2d<f32>;   // r Fels, g lose Steine, b nass
@group(3) @binding(21) var site_then: texture_2d<f32>;        // Standort des Vorgängers (memory.wgsl)
@group(3) @binding(22) var ground_then: texture_2d<f32>;

fn top_at(xz: vec2<f32>) -> f32 {
    return textureSampleLevel(surface_top, samp_linear, sim_uv(xz), 0.0).r;
}

fn forest_at(xz: vec2<f32>) -> f32 {
    return textureSampleLevel(forest_now, samp_linear, sim_uv(xz), 0.0).r;
}

@compute @workgroup_size(8, 8)
fn cs_site(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<f32>(textureDimensions(site_out));
    let uv0 = (vec2<f32>(id.xy) + 0.5) / size;
    let xz = frame.field_rect.xy + uv0 * frame.field_rect.w;
    let water = textureLoad(shore, id.xy, 0);
    let h = surface_height_lod(xz, 1.0);
    if (h < frame.grid.w + 0.01 || min(water.r, water.g) <= 0.0) {
        // Schilf steht mit den Füßen im Wasser: Saum in flachem, stehendem Süßwasser.
        let level = water_level_at(xz);
        let still = select(0.0, 1.0, water.g <= 0.0 && water.r > 0.05) * smoothstep(0.15, 0.4, water.a);
        let shallow = smoothstep(0.055, 0.02, level - h) * smoothstep(0.34, 0.46, veg_fbm(xz * 1.7, 91u))
            * smoothstep(0.80, 0.94, surface_normal_lod(xz, surface_level(0.16)).y)
            * smoothstep(bands.veg_rock.x, bands.veg_rock.x - 3.0, h);
        textureStore(site_out, id.xy, vec4<f32>(0.0, 0.0, 0.0, 1.0));
        textureStore(ground_out, id.xy, vec4<f32>(0.0, still * shallow, 0.0, 1.0));
        return;
    }

    // Die Sim-Zelle (156 m) ist gröber als ein Waldrand: verwackelt gelesen
    // folgen die Grenzen dem Gelände statt dem Raster.
    let wob = forest_wobble(xz);
    let uv = sim_uv(xz + wob);
    let veg = textureSampleLevel(field_veg, samp_linear, uv, 0.0).r;
    let rain = textureSampleLevel(field_rain, samp_linear, uv, 0.0).r;
    let rip = textureSampleLevel(field_riparian, samp_linear, uv, 0.0).r;
    let surf = textureSampleLevel(field_surface, samp_linear, uv, 0.0);
    let cover = textureSampleLevel(field_cover, samp_linear, uv, 0.0);
    let sand = textureSampleLevel(field_color, samp_linear, uv, 0.0).a;
    let flow = textureSampleLevel(field_flow, samp_linear, uv, 0.0).r;
    let bar = textureLoad(field_bar_age, sim_cell(xz + wob), 0).r;

    // Geländeform: Steigung im Baummaßstab und Lage (Rinne < 0 < Rippe).
    let n = surface_normal_lod(xz, surface_level(0.11));
    let slope = length(n.xz) / max(n.y, 0.05);
    let form = surface_height_lod(xz, surface_level(0.16)) - surface_height_lod(xz, surface_level(1.6));
    let ridge = clamp(form * 1.6, -1.0, 1.0);

    let big = veg_fbm(xz * 0.33, 31u) - 0.5;     // Landschaft (~3 E)
    let mid = veg_fbm(xz * 1.15, 37u) - 0.5;     // Lichtungen (~90 m)
    let fine = veg_fbm(xz * 3.7, 41u) - 0.5;     // Rand

    // --- Klima ---
    // Ferne vom Wasser zählt weniger als Regen; `veg` trägt Regen, Hang und Höhe der Sim.
    let gallery = smoothstep(0.62, 0.08, min(water.r, water.g)) * smoothstep(0.05, 0.4, rip + 0.25);
    let aue = floodplain_at(xz, AUE_CROWN_SPACING);
    let wetter = aue.on * (0.55 * aue.bed - 0.32 * aue.wall * (1.0 - aue.bed));
    let moist = clamp(wetter + rain * 0.75 + gallery * 0.45 + max(-ridge, 0.0) * 0.25 + cover.a * 0.10, 0.0, 1.0);
    // Waldgrenze: Höhenband der Sim, in Rinnen und an Rippen verschoben.
    let line = bands.veg_rock.x - 1.0;
    let above = (h - line + big * 1.8 + mid * 1.4 - ridge * 0.6) / 2.6;   // 0 Bergwald … 1 Matte
    let alpine = smoothstep(0.0, 1.0, above);

    // --- Boden ---
    let soil = (1.0 - smoothstep(0.22, 0.62, surf.g + fine * 0.35))
        * (1.0 - smoothstep(0.06, 0.25, surf.b))
        * (1.0 - smoothstep(1.10, 1.70, slope + max(ridge, 0.0) * 0.35 + mid * 0.5));
    // Was sichtbar daliegt, sagt das Relief: Neigung der Fläche samt vorstehendem Fels, dazu
    // Fels und lose Steine. Bänke und Köpfe tragen lichten Bewuchs, Wände und ihr Überhang nicht.
    let e = 0.12;      // Standfläche eines Baums, nicht der einzelne Bruch
    let rise = vec2<f32>(top_at(xz + vec2<f32>(e, 0.0)) - top_at(xz - vec2<f32>(e, 0.0)),
        top_at(xz + vec2<f32>(0.0, e)) - top_at(xz - vec2<f32>(0.0, e))) / (2.0 * e);
    let lies = textureSampleLevel(relief_weights, samp_linear, sim_uv(xz), 1.0).rg;
    let naked = smoothstep(0.45, 0.75, lies.r);
    let stones = smoothstep(0.45, 0.75, lies.g);
    // Wo die Sim Wald führt, hält er sich auch auf steinigem Hang; nur die Wand bleibt kahl.
    let held = smoothstep(0.25, 0.55, forest_at(xz));
    let clear_of_rock = (1.0 - smoothstep(mix(1.30, 1.80, held), mix(1.90, 2.50, held), length(rise)))
        * (1.0 - mix(0.58, 0.20, held) * naked) * (1.0 - mix(0.50, 0.20, held) * stones);
    let raw = smoothstep(0.1, 0.5, cover.b);
    let talus = smoothstep(0.10, 0.45, cover.r);

    let forest = forest_at(xz + wob);
    let stand = smoothstep(0.42, 0.62, forest);

    // --- Bank-Sukzession: Kies → Weidengebüsch → Erlen/Pappeln → Bestand ---
    // Scroll-Bars: Bewuchs in Bögen entlang der Isolinien des Bankalters.
    let on_bar = bar >= 0.0 && aue.on < 0.5;
    let bar_t = select(1.0, clamp(bar / 5000.0, 0.0, 1.0), on_bar);
    let bare = mix(select(smoothstep(0.25, 0.6, sand), 1.0 - smoothstep(0.03, 0.16, bar_t + fine * 0.10), on_bar),
        (1.0 - smoothstep(0.15, 0.6, aue.stage)) * (1.0 - stand), aue.on);
    let beach = smoothstep(0.55, 0.15, water.a) * smoothstep(0.10, 0.35, sand);

    // --- Bestand ---
    // Wald steht, wo die Sim ihn führt (`forest`), und dort schließt das Dach: die
    // Dichte ist 1 oder 0. Rauschen verschiebt die Grenze und schneidet Lichtungen
    // hinein, es entscheidet nicht, WO Wald ist.
    // Galeriewald, Ufersaum und Lichtungen stecken schon in der Maske der Sim
    // (ForestCanopyMask): was hier noch einmal dazukäme, stünde auf ihren Wiesen.
    // `sim_vegClass` taugt dafür nicht: sie führt im Tiefland fast überall Wald.
    var pot = forest;
    let shore_gap = min(water.r, water.g);
    let c = channel_at(xz);
    let half_width = flow_at(xz).w;
    // Lichtungen (~200 m) und offene Fluren (~500 m), bevorzugt auf trockenem Rücken
    // und auf der Talboden-Wiese der Sim.
    let open = 0.03 * max(ridge, 0.0) + 0.05 * cover.a * (1.0 - gallery) + 0.10 * (0.6 - moist);
    let glade = max(smoothstep(0.350, 0.315, veg_fbm(xz * 0.50, 107u) - open), smoothstep(0.370, 0.345, veg_fbm(xz * 0.23, 111u) - open));
    // Nur wo der Bestand der Sim selbst licht ist.
    let thin = 1.0 - smoothstep(0.55, 0.95, forest);
    pot -= glade * thin * 0.9 + alpine * 0.55 + raw * 0.8 + talus * 0.3;
    pot -= smoothstep(0.45, 0.85, flow) * smoothstep(0.7, 1.1, slope) * 0.5;  // Lawinen- und Rutschbahn
    pot += clamp(-ridge, 0.0, 1.0) * 0.15 - max(ridge, 0.0) * 0.20 + big * 0.35 + mid * 0.45 + fine * 0.25;
    // Aue: im Wald der Sim reißen die Senken streckenweise Gassen. Die jüngste Bank trägt
    // Dickicht statt Bäumen, das Bett eines Altarms bleibt als Sichel offen.
    let ripe = smoothstep(1.45, 1.55, aue.stage);
    pot = mix(pot, stand * smoothstep(-0.56, -0.50, aue.lift) * max(ripe, aue.rim) * (1.0 - aue.bed), aue.on);
    let edge_line = smoothstep(0.47, 0.53, pot);
    // Offenland: kleine, in sich geschlossene Haine und seltene Einzelbäume.
    let grove = smoothstep(0.685, 0.70, veg_fbm(xz * 1.9, 53u)) * smoothstep(0.30, 0.50, veg) * smoothstep(0.05, 0.25, forest) * (1.0 - aue.on);
    var trees = max(edge_line, max(grove, 0.008 * smoothstep(0.12, 0.40, veg)) * (1.0 - alpine));
    // Einzelne hohe Bäume durchstoßen das junge Dickicht (place.wgsl macht sie zu Weichholz),
    // zur nächsten Zone hin immer mehr.
    trees = max(trees, mix(0.012, 0.09, smoothstep(1.15, 1.45, aue.stage)) * aue.on * stand * (1.0 - ripe) * (1.0 - aue.bed) * smoothstep(0.80, 0.90, aue.stage));
    let site_ok = soil * clear_of_rock * (1.0 - bare * (1.0 - forest_at(xz))) * (1.0 - beach) * smoothstep(0.07, 0.13, shore_gap)
        * smoothstep(0.0, 0.03, water.b);
    trees *= smoothstep(0.30, 0.55, site_ok);

    // Tiefe im Bestand: Anteil Wald im Umkreis. Kern (0,6 E) und Saum (0,16 E).
    var core = 0.0;
    var fringe = 0.0;
    for (var k = 0u; k < 8u; k++) {
        let a = f32(k) * 0.785398 + 0.3;
        let d = vec2<f32>(cos(a), sin(a));
        core += smoothstep(0.35, 0.65, forest_at(xz + d * 0.55)) * 0.125;
        fringe = max(fringe, smoothstep(0.35, 0.65, forest_at(xz + wob + d * 0.16)));
    }
    core = smoothstep(0.35, 0.95, core) * edge_line;

    // --- Alter: alte, hohe Kerne, Flecken mit Jungwald, niedriger Rand ---
    let patch_ = stand_patch(xz);
    // Drei Stufen: Dickung, Stangenholz, Altholz. Die Flecken stoßen als Kante aneinander.
    var age = 0.46 + 0.18 * smoothstep(0.18, 0.21, patch_.x) + 0.30 * smoothstep(0.48, 0.51, patch_.x);
    age = mix(age * 0.85, age, core);
    // Höchstens so alt wie die Bank; wo die Sim dort schon Wald führt, kein Sämlingsfeld mehr.
    age = min(age, max(mix(0.06, 1.0, smoothstep(0.05, 0.55, bar_t)), 0.50 * edge_line));
    age = mix(age, floodplain_age(aue.stage), aue.on);
    age *= 1.0 - 0.7 * raw;
    let stature = mix(1.0, 0.42, smoothstep(-0.55, 0.7, above)) * mix(1.0, 0.8, talus);

    // --- Nadelholz: Höhe, Hang, Trockenheit, Region ---
    let alt = clamp((h - bands.snow_conifer.z) / max(bands.snow_conifer.w - bands.snow_conifer.z, 1e-3), 0.0, 1.0);
    let region = veg_fbm(xz * 0.21, 61u) - 0.5;
    // Je Fleck eine Hauptbaumart: der Anteil kippt, statt überall halb und halb zu sein.
    let lean = alt * 1.25 + 0.24 + smoothstep(0.30, 0.8, slope) * 0.35 + region * 1.2 + patch_.y * 0.95
        + (veg_fbm(xz * 1.6, 67u) - 0.5) * 0.25 - gallery * 0.70
        // Talboden: Laubholz. Sonst stünden zwischen den Bänken bekannten Alters Fichten.
        - select(0.0, 0.9 * cover.a * (1.0 - smoothstep(0.15, 0.40, slope)), sw_on(SW_VEG_AUE));
    let conifer = 0.06 + 0.88 * smoothstep(0.40, 0.60, lean);

    // --- Gebüsch: Mantel am Waldrand, Pioniere, Schutt, über der Waldgrenze ---
    // Saum: schmaler Gürtel aus Büschen und Jungwuchs vor der Baumlinie.
    // Außen folgt er der Waldmaske, an Lichtungen dem Streifen knapp unter der Schwelle.
    let rim = max(fringe * (1.0 - glade * thin), smoothstep(0.37, 0.46, pot));
    let saum = rim * (1.0 - edge_line) * smoothstep(0.30, 0.50, veg_fbm(xz * 3.0, 89u));
    let pioneer = select(0.0, smoothstep(0.02, 0.10, bar_t + fine * 0.06) * (1.0 - smoothstep(0.22, 0.50, bar_t + fine * 0.2)), on_bar);
    // Kante der Kiesbank zur Aue: der Streifen, in dem Weiden Fuß fassen.
    let on_bank = bar_position(c, half_width) + fine * 0.5;
    let willows = select(0.0, smoothstep(0.1, 0.5, -c.side), half_width > 1e-3) * smoothstep(0.75, 0.95, on_bank)
        * (1.0 - smoothstep(1.15, 1.5, on_bank)) * smoothstep(0.42, 0.58, veg_fbm(xz * 3.3, 79u));
    // Bögen der Gleithang-Rücken (Isolinien des Bankalters).
    let ridges = select(1.0, 0.12 + 0.88 * smoothstep(-0.1, 0.5, sin(bar / 300.0 + fine * 2.0)), on_bar);
    let dwarf = smoothstep(-0.25, 0.25, above) * (1.0 - smoothstep(0.75, 1.35, above));
    var shrubs = saum * 0.75;
    shrubs = max(shrubs, talus * 0.35);
    shrubs = max(shrubs, dwarf * (0.35 + 0.65 * smoothstep(-0.05, 0.15, mid)) * 0.8);
    shrubs = max(shrubs, smoothstep(0.68, 0.74, veg_fbm(xz * 2.6, 59u)) * 0.12 * smoothstep(0.15, 0.4, veg));
    // Horste statt gleichmäßig gestreuter Punkte.
    shrubs *= smoothstep(0.42, 0.60, veg_fbm(xz * 4.3, 73u)) * 1.7;
    shrubs = max(shrubs, 0.0015 * smoothstep(0.1, 0.3, veg));
    shrubs *= (1.0 - smoothstep(0.35, 0.75, surf.g)) * (1.0 - smoothstep(0.10, 0.35, surf.b)) * (1.0 - bare)
        * (1.0 - smoothstep(1.2, 1.9, slope));
    shrubs = max(shrubs, max(pioneer * ridges * 0.7, willows * 0.55 * (1.0 - aue.on)));
    // Aue: geschlossenes Dickicht mit harter Kante zur Senke. Auf der jungen Bank füllt es
    // den Wald der Sim ganz, auch wo sie für Bewuchs noch zu frisch wäre, daneben nur die Wälle; am alten Prallufer säumt es den Altarm.
    let young_bank = max(smoothstep(0.80, 0.90, aue.stage), stand) * (1.0 - ripe);
    let scrub = young_bank * smoothstep(-0.02, 0.02, aue.lift - mix(0.45, -0.46, stand));
    let hedge = ripe * smoothstep(0.54, 0.58, aue.lift);
    // Der Saum ist lückig: Gruppen von wenigen Weiden, dazwischen Kraut und Blick aufs Wasser.
    let bank = aue.rim * mix(0.10, 1.0, aue.steep) * smoothstep(0.46, 0.54, veg_fbm(xz * 2.4, 197u));
    let on_aue = 0.80 * max(max(scrub, hedge) * (1.0 - aue.bed), bank) * (1.0 - edge_line) * (1.0 - smoothstep(0.35, 0.75, surf.g));
    shrubs = mix(shrubs, on_aue, aue.on);
    shrubs *= clear_of_rock * smoothstep(0.02, 0.06, min(water.r, water.g)) * (1.0 - beach) * smoothstep(0.0, 0.02, water.b);

    // --- Schilf: flacher Saum stehenden Wassers, nicht am Meer ---
    let flat = 1.0 - smoothstep(0.35, 0.9, slope);
    let calm = smoothstep(0.17, 0.02, water.g) * smoothstep(0.15, 0.4, water.a);
    let slack = smoothstep(0.10, 0.03, water.r) * (1.0 - bare) * smoothstep(0.62, 0.70, veg_fbm(xz * 1.3, 97u)) * 0.6;
    // Röhricht in den nassesten Senken junger Bänke und in halb verlandeten Altarmen.
    let swale = smoothstep(0.35, 0.75, -aue.wall) * smoothstep(0.05, 0.35, -aue.lift) * smoothstep(0.5, 0.9, aue.stage)
        * (1.0 - smoothstep(2.0, 2.6, aue.stage)) * 0.45;
    // Altarm: ein Saum entlang der Uferlinie, breit am flachen Ufer, die Mitte bleibt frei
    // (Wasser oder Seggen, meadow.wgsl). Verwackelt gelesen und in Buchten zerlegt: das Feld
    // endet an geraden Kanten, und eine volle Fläche läse sich als Acker.
    let bay = vec2<f32>(veg_fbm(xz * 1.9, 229u), veg_fbm(xz * 1.9, 233u)) - 0.5;
    let arm = floodplain_at(xz + 0.55 * bay, AUE_CROWN_SPACING);
    let ragged = veg_fbm(xz * 2.7, 199u) - 0.5;
    let inner = mix(0.62, 0.84, arm.steep) + 0.9 * ragged;
    let outer = 1.12 + 0.7 * ragged;
    let belt = smoothstep(inner - 0.10, inner + 0.10, arm.q) * (1.0 - smoothstep(outer - 0.12, outer + 0.12, arm.q));
    let gaps_ = smoothstep(0.40, 0.48, veg_fbm(xz * 1.15, 239u));
    let mire = arm.on * belt * gaps_ * mix(0.8, 0.3, smoothstep(0.70, 0.90, arm.fill));
    let reed = max(max(calm * smoothstep(0.34, 0.46, veg_fbm(xz * 1.7, 91u)), slack * (1.0 - aue.on)), max(swale, mire) * (1.0 - edge_line)) * flat
        * (1.0 - smoothstep(0.25, 0.6, sand)) * (1.0 - alpine);

    let grass = clamp(0.35 + veg * 0.8, 0.0, 1.0) * (1.0 - smoothstep(0.25, 0.6, surf.g + fine * 0.3))
        * (1.0 - smoothstep(0.08, 0.3, surf.b)) * (1.0 - bare) * (1.0 - beach) * (1.0 - raw)
        * (1.0 - smoothstep(1.1, 1.7, slope)) * clear_of_rock * (1.0 - naked) * (1.0 - stones) * smoothstep(0.0, 0.03, min(min(water.r, water.g), water.b));

    var site = vec4<f32>(trees, conifer, age, stature);
    var ground = vec4<f32>(clamp(shrubs, 0.0, 1.0), reed, grass, moist);
    let fresh = renewal(xz);
    if (fresh < 1.0) {
        // Gewürfelt gerundet: kleine Schritte gingen in 8 Bit sonst verloren.
        let dice = 0.99 * (hash4(vec2<i32>(id.xy), 271u ^ memory.salt) - 0.5) / 255.0;
        site = mix(textureLoad(site_then, id.xy, 0), site, fresh) + dice;
        ground = mix(textureLoad(ground_then, id.xy, 0), ground, fresh) + dice.wzyx;
        // Das Ufer wartet nicht.
        site.r = min(site.r, smoothstep(0.30, 0.55, smoothstep(0.07, 0.13, shore_gap) * smoothstep(0.0, 0.03, water.b)));
        ground.r = min(ground.r, 1.7 * smoothstep(0.02, 0.06, shore_gap) * smoothstep(0.0, 0.02, water.b));
    }
    textureStore(site_out, id.xy, site);
    textureStore(ground_out, id.xy, ground);
}
