// Nasse Flächen nach dem Schauer, im Licht-Pass auf den G-Buffer gerechnet: der bleibt
// trocken und kennt kein Wetter, Formen und Materialgrenzen können sich nicht
// bewegen. Wie nass, sagt `wet_at` (common/light.wgsl); hier steht, was Nässe mit einer
// Fläche macht. Poröses dunkelt stark, Glattes kaum, beides wird glänzend (Lagarde 2013).
#import "common/gbuffer_read.wgsl"
#import "common/light.wgsl"
#import "common/relief_shade.wgsl"
#import "common/aue.wgsl"
#import "common/channel.wgsl"

// Flags des Geländes (passes/terrain/terrain.wgsl): 1 Ufer (schon nass), 2 Schnee und Eis. 4 ist
// die Böe und zählt nicht: sonst bliebe die Wiese trocken, solange sie weht.
const WET_ALREADY: u32 = 3u;
const WET_LOOSE: u32 = 8u;      // Schutt, Kies, Sand

// Um Fälle und Schnellen hält die Gischt den Fels nass: dunkel, satt und glänzend. Wie weit, sagt
// das Weißwasser der Strömung, breit gemittelt; oben an der Wand zerfasert die Kante.
fn splash_wet(s: ptr<function, Surface>) {
    let c = (*s).class_id;
    if ((c != CLASS_TERRAIN && c != CLASS_ROCK) || ((*s).flags & WET_ALREADY) != 0u || !sw_on(SW_WATER_SPLASH)) {
        return;
    }
    let xz = (*s).world.xz;
    let white = max(flow_at_lod(xz, 2.5).b, 1.3 * flow_at_lod(xz, 4.0).b);
    if (white < 0.12) {
        return;
    }
    let p = (*s).world;
    let streak = textureSampleLevel(noise_volume, samp_wrap, vec3<f32>(p.x / 2.1, p.y / 9.0, p.z / 2.1), 0.0).a;
    let film = clamp(sw(SW_WATER_SPLASH), 0.0, 1.0) * smoothstep(0.32, 0.70, white + 0.7 * (streak - 0.5));
    let porous = clamp(((*s).roughness - 0.4) * 1.6, 0.0, 1.0);
    (*s).albedo *= mix(1.0, mix(0.78, 0.58, porous), film);
    // Matter Glanz: Glatter spiegelte schon der Fels im Schatten den Himmel um die Sonne und stand da
    // wie mit Blattgold belegt.
    (*s).roughness = mix((*s).roughness, min((*s).roughness, 0.66), 0.7 * film);
}

fn wet_surface(s: ptr<function, Surface>) {
    splash_wet(s);
    if (shower_strength() <= 0.0 || !sw_on(SW_SHOWER_WET)) {
        return;
    }
    let flags = (*s).flags;
    // Trockenzeit in Minuten voller Sonne: Wasserfilm geteilt durch Verdunstung.
    var minutes = 30.0;
    var dark = 0.80;
    var gloss = 0.50;
    var stand = 0.0;                // stehendes Wasser 0…1
    switch ((*s).class_id) {
        case CLASS_ROCK, CLASS_TERRAIN: {
            if ((flags & WET_ALREADY) != 0u) {
                return;
            }
            let porous = clamp(((*s).roughness - 0.4) * 1.6, 0.0, 1.0);
            if ((*s).class_id == CLASS_ROCK) {
                minutes = 4.0;
                dark = mix(0.75, 0.42, porous);
                gloss = 0.28;
            } else if ((flags & WET_LOOSE) != 0u) {
                minutes = 6.0;
                dark = mix(0.75, 0.50, porous);
                gloss = 0.35;
            } else {
                dark = 0.65;
                gloss = 0.55;
            }
            // Feuchter Grund (Senken und Altarme der Aue) ist schon dunkel, spiegelt nach dem
            // Regen als Erstes und trocknet zuletzt.
            let moist = relief_moisture((*s).class_id, (*s).instance);
            minutes *= 1.0 + 5.0 * moist;
            dark = mix(dark, 0.95, moist);
            gloss = mix(gloss, 0.16, moist);
            // In den tiefsten Senken und Altarmen steht es und versickert zuletzt.
            if (moist > 0.03) {
                let a = aue_at((*s).world.xz, 0.02);
                let low = a.on * max(smoothstep(0.12, 0.42, -a.line) * (1.0 - 0.5 * smoothstep(6000.0, 14000.0, a.age)), smoothstep(0.35, 0.70, a.oxbow));
                stand = smoothstep(0.25, 0.60, low * wet_at((*s).world, vec3<f32>(0.0, 1.0, 0.0), 180.0).film);
            }
        }
        case CLASS_VEGETATION: {
            minutes = 40.0;
            if ((flags & 1u) != 0u) {           // Laub: dunkler und satter, nicht glänzender
                dark = 0.72;
                gloss = 0.70;
            } else if ((flags & 2u) == 0u) {    // Holz
                dark = 0.55;
            }
        }
        default: { return; }
    }
    let film = wet_at((*s).world, (*s).normal, minutes).film;
    // Stehendes Wasser: der Spiegel liegt waagerecht, nicht auf der Krume. Ohne das streut die
    // raue Normale die Spiegelung weg, und die Senke ist nur dunkel.
    if (stand > 0.0) {
        (*s).normal = normalize(mix((*s).normal, vec3<f32>(0.0, 1.0, 0.0), 0.94 * stand));
    }
    if ((*s).class_id == CLASS_VEGETATION && (flags & 1u) != 0u) {
        // Der Wasserfilm nimmt der Oberfläche den grauen Streuglanz, die Blattfarbe bleibt.
        let grey = dot((*s).albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
        (*s).albedo = max(mix(vec3<f32>(grey), (*s).albedo, 1.0 + 0.35 * film), vec3<f32>(0.0));
    }
    (*s).albedo *= mix(1.0, dark, film);
    (*s).roughness = mix((*s).roughness, min((*s).roughness, gloss), 0.85 * film);
    // Der Film spiegelt den Himmel und verdunkelt den Boden darunter.
    (*s).albedo *= mix(1.0, 0.45, stand);
    (*s).roughness = mix((*s).roughness, 0.06, stand);
}
