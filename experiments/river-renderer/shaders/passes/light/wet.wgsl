// Nasse Flächen nach dem Schauer, im Licht-Pass auf den G-Buffer gerechnet: der bleibt
// trocken und kennt kein Wetter, Formen und Materialgrenzen können sich nicht
// bewegen. Wie nass, sagt `wet_at` (common/light.wgsl); hier steht, was Nässe mit einer
// Fläche macht. Poröses dunkelt stark, Glattes kaum, beides wird glänzend (Lagarde 2013).
#import "common/gbuffer_read.wgsl"
#import "common/light.wgsl"
#import "common/relief_shade.wgsl"

// Flags des Geländes (passes/terrain/terrain.wgsl): 1 Ufer (schon nass), 2 Schnee und Eis. 4 ist
// die Böe und zählt nicht: sonst bliebe die Wiese trocken, solange sie weht.
const WET_ALREADY: u32 = 3u;
const WET_LOOSE: u32 = 8u;      // Schutt, Kies, Sand

fn wet_surface(s: ptr<function, Surface>) {
    if (shower_strength() <= 0.0 || !sw_on(SW_SHOWER_WET)) {
        return;
    }
    let flags = (*s).flags;
    // Trockenzeit in Minuten voller Sonne: Wasserfilm geteilt durch Verdunstung.
    var minutes = 30.0;
    var dark = 0.80;
    var gloss = 0.50;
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
    // In Senken steht das Wasser: der Spiegel liegt waagerecht, nicht auf der Krume. Ohne das
    // streut die raue Normale die Spiegelung weg, und die Senke ist nur dunkel.
    let pool = 0.9 * film * smoothstep(0.35, 0.75, relief_moisture((*s).class_id, (*s).instance));
    if (pool > 0.0) {
        (*s).normal = normalize(mix((*s).normal, vec3<f32>(0.0, 1.0, 0.0), pool));
    }
    if ((*s).class_id == CLASS_VEGETATION && (flags & 1u) != 0u) {
        // Der Wasserfilm nimmt der Oberfläche den grauen Streuglanz, die Blattfarbe bleibt.
        let grey = dot((*s).albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
        (*s).albedo = max(mix(vec3<f32>(grey), (*s).albedo, 1.0 + 0.35 * film), vec3<f32>(0.0));
    }
    (*s).albedo *= mix(1.0, dark, film);
    (*s).roughness = mix((*s).roughness, min((*s).roughness, gloss), 0.85 * film);
}
