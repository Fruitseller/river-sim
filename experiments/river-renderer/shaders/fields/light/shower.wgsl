// Das Wettermuster des Schauers im Windsystem (common/shower.wgsl), einmal gerechnet:
// voraus die geschlossene Decke mit Regen, in der Mitte das Sonnenfenster, dahinter
// eine Decke, die in Lücken aufreißt.
#import "common/clouds.wgsl"

@group(3) @binding(0) var shower_out: texture_storage_2d<rgba16float, write>;
@group(3) @binding(1) var shower_src: texture_2d<f32>;

// Nachlauf der Sonne für den Dampf: 12 Einheiten, rund zwei Minuten Wetterzeit.
const LATE: f32 = 12.0;

fn rough(q: vec2<f32>, scale: f32, slice: f32) -> f32 {
    return textureSampleLevel(noise_volume, samp_wrap, vec3<f32>(q / scale, slice), 0.0).a - 0.5;
}

// Deckung 0 offen … 1 geschlossen.
fn deck_cover(q: vec2<f32>) -> f32 {
    let radii = 0.5 * vec2<f32>(sw(SW_SHOWER_LENGTH), sw(SW_SHOWER_WIDTH));
    // Fenster: schräge Ellipse, der Rand um rund ein Drittel verbeult. Ein glatter Rand
    // läse sich als Scheinwerfer.
    let e = (length(vec2<f32>(q.x - 0.25 * q.y, q.y) / radii) - 1.0) * radii.x;
    let edge = e + 11.0 * rough(q, 23.0, 0.13) + 4.0 * rough(q, 7.0, 0.61);
    let deck = smoothstep(-2.5, 5.5, edge);
    // Voraus ist sie geschlossen, hinter dem Fenster reißt sie über 60 Einheiten auf.
    let behind = clamp((-radii.x - q.x) / 60.0, 0.0, 1.0);
    let gaps = rough(q, 31.0, 0.37) + 0.4 * rough(q, 9.0, 0.83);
    let torn = deck * smoothstep(-0.09, 0.16, gaps + mix(0.20, 0.70, smoothstep(0.0, 12.0, q.x)) - 0.42 * behind);
    // Am Rand der Karte ein Mittelwert: Blicke zum Horizont lesen ihn bis ins Unendliche
    // weiter, ein Muster stünde dort als Balken am Himmel.
    let outside = max(smoothstep(44.0, 60.0, abs(q.y)), smoothstep(-96.0, -124.0, q.x));
    return mix(torn, mix(0.03, 1.0, smoothstep(-20.0, 8.0, q.x)), outside);
}

fn rain_rate(q: vec2<f32>) -> f32 {
    let begin = sw(SW_SHOWER_RAIN_EDGE) + 7.0 * rough(q, 17.0, 0.47);
    return smoothstep(begin, begin + 13.0, q.x) * (0.75 + 0.8 * rough(q, 11.0, 0.21));
}

// Eine Zeile je Aufruf, von vorn nach hinten: was vorn liegt, ist an einem Ort schon
// vorbeigezogen. Die Sonne, die er seit dem Regen bekommen hat, ist damit eine laufende
// Summe, und die Trocknung braucht kein Gedächtnis.
@compute @workgroup_size(1, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(shower_out));
    let texel = SHOWER_RECT.zw / vec2<f32>(size);
    let keep = exp(-texel.x / LATE);
    var dose = 0.0;
    var late = 0.0;
    for (var i = size.x - 1; i >= 0; i--) {
        let q = SHOWER_RECT.xy + (vec2<f32>(f32(i), f32(id.y)) + 0.5) * texel;
        // Kein Beer-Lambert: das drängte den ganzen Übergang in den dünnsten Rand, und der
        // Schatten läge mit harter Kante als Tintenfleck auf dem Meer.
        let open = 1.0 - deck_cover(q);
        let sun = open * sqrt(open);
        let rain = clamp(rain_rate(q), 0.0, 1.0);
        dose += sun * (1.0 - smoothstep(0.02, 0.2, rain)) * texel.x;
        late = mix(sun, late, keep);
        textureStore(shower_out, vec2<i32>(i, i32(id.y)), vec4<f32>(sun, dose, late, rain));
    }
}

@compute @workgroup_size(8, 8)
fn cs_mip(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= textureDimensions(shower_out))) {
        return;
    }
    let c = vec2<i32>(id.xy) * 2;
    let s = textureLoad(shower_src, c, 0) + textureLoad(shower_src, c + vec2<i32>(1, 0), 0)
        + textureLoad(shower_src, c + vec2<i32>(0, 1), 0) + textureLoad(shower_src, c + vec2<i32>(1, 1), 0);
    textureStore(shower_out, id.xy, 0.25 * s);
}
