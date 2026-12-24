// Fertiges HDR (compose.wgsl) → Ausgabe. Ausgabeziel ist sRGB, also hier linear schreiben.
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"
#import "common/light_fields.wgsl"
#import "common/wind.wgsl"
#import "common/surface.wgsl"
#import "common/channel.wgsl"
#import "passes/compose/compose.wgsl"

@group(3) @binding(0) var local_base: texture_2d<f32>;    // a, b (s. local.wgsl)

// Lokale Belichtung: wo der Berg die Sonne nimmt, wird die Fläche als Ganzes um einen
// Teil des fehlenden Lichts (Blenden) aufgehellt. Was auf ihr heller oder dunkler
// ist, behält sein Verhältnis: offene Schatten ohne flaues Bild.
fn local_exposure(c: vec3<f32>, uv: vec2<f32>) -> f32 {
    let k = textureSampleLevel(local_base, samp_linear, uv, 0.0).rg;
    let l = clamp(log2(max(dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)), 1e-5)), -12.0, 6.0);
    return exp2(clamp(-sw(SW_LOCAL_SHADOWS) * (k.x * l + k.y), 0.0, 2.5));
}

fn s_curve(x: vec3<f32>, contrast: f32) -> vec3<f32> {
    let pivot = 0.46;
    // Der Fuß flacher als die Schulter: Schattenhänge behalten Zeichnung.
    let low = pivot * pow(x / pivot, vec3<f32>(1.0 + (contrast - 1.0) * sw(SW_AGX_TOE)));
    let high = 1.0 - (1.0 - pivot) * pow((1.0 - x) / (1.0 - pivot), vec3<f32>(contrast));
    return select(high, low, x < vec3<f32>(pivot));
}

// AgX (Troy Sobotka) als Polynomnäherung nach Wrensch: Eingang log2 über
// 16,5 Blenden, Kurve je Kanal in einem Raum, der gesättigte Lichter weich
// entsättigt statt den Farbton zu kippen. `contrast`/`saturation` sind der
// Look zwischen Kurve und Rückweg.
fn agx(color: vec3<f32>, contrast: f32, saturation: f32) -> vec3<f32> {
    let inset = mat3x3<f32>(
        0.842479062253094, 0.0423282422610123, 0.0423756549057051,
        0.0784335999999992, 0.878468636469772, 0.0784336,
        0.0792237451477643, 0.0791661274605434, 0.879142973793104);
    let outset = mat3x3<f32>(
        1.19687900512017, -0.0528968517574562, -0.0529716355144438,
        -0.0980208811401368, 1.15190312990417, -0.0980434501171241,
        -0.0990297440797205, -0.0989611768448433, 1.15107367264116);
    var x = log2(max(inset * color, vec3<f32>(1e-10)));
    x = clamp((x + 12.47393) / 16.5, vec3<f32>(0.0), vec3<f32>(1.0));
    let x2 = x * x;
    let x4 = x2 * x2;
    x = 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.00232;
    // Kontrast als S-Kurve um mittleres Grau (Kurvenwert von 0,18): Schwarz,
    // Graukarte und Weiß bleiben stehen, Schnee und Sonnenhof behalten Zeichnung.
    // Je Kanal gerechnet zieht die Kurve die Kanäle auseinander: Kontrast 1,75
    // verstärkt die Buntheit ebenso, Wiesen werden giftgrün. Der größere Teil
    // läuft deshalb über die Helligkeit und lässt die Farbe stehen.
    x = clamp(x, vec3<f32>(0.0), vec3<f32>(1.0));
    let light = dot(x, vec3<f32>(0.2126, 0.7152, 0.0722));
    let kept = x * (s_curve(vec3<f32>(light), contrast).x / max(light, 1e-4));
    x = mix(s_curve(x, contrast), min(kept, vec3<f32>(1.0)), sw(SW_AGX_HUE));
    let luma = dot(x, vec3<f32>(0.2126, 0.7152, 0.0722));
    // Zu den Lichtern hin entsättigt AgX stark: Himmel, fernes Meer und besonnter Fels
    // würden blass. Dort kommt Farbe zurück, reines Weiß bleibt weiß.
    x = luma + (x - luma) * (saturation + sw(SW_AGX_LIGHTS) * smoothstep(0.4, 0.85, luma));
    return pow(max(outset * x, vec3<f32>(0.0)), vec3<f32>(2.2));
}

// Verlauf in den Lichtern wie ein Grauverlaufsfilter: über mittlerem Weiß staucht er die Helligkeit
// und lässt den Farbton stehen. Der Himmel um eine tiefe Sonne ist zehnmal heller als das Land;
// ohne ihn bleichte die Tonkurve ihn samt Glitzerpfad zu leerem Weiß aus.
fn hold_lights(c: vec3<f32>) -> vec3<f32> {
    let l = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    let knee = 0.35;
    let k = sw(SW_HOLD_LIGHTS);
    if (l <= knee || k <= 0.0) {
        return c;
    }
    let x = l - knee;
    // Logarithmisch, nie waagerecht: das Glühen behält bis zur Scheibe seinen Verlauf.
    let kept = (knee + log(1.0 + k * x) / k) / l;
    // Warme Lichter kippen beim Stauchen ins Zitronengelbe, weil Rot und Grün zugleich anschlagen:
    // je stärker gestaucht, desto weiter rückt der Ton nach Gold. Weiß und Blau bleiben.
    let warm = smoothstep(0.02, 0.40, (c.r - c.b) / max(c.r, 1e-4)) * (1.0 - exp(-3.5 * (1.0 - kept)));
    return c * kept * mix(vec3<f32>(1.0), vec3<f32>(1.10, 0.70, 0.40), warm * sw(SW_GOLD_LIGHTS));
}

// ACES-Näherung nach Narkowicz (2015), zum Vergleich.
fn aces(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Belichtung nach dem Licht, das einfällt (Graukarte, `light_globals.meter`):
// unabhängig von Kamera und Motiv, flackert nicht. Bei tiefer Sonne wird das
// Bild trotzdem dunkler (Exponent < 1), wie das Auge es kennt.
fn exposure() -> f32 {
    let meter = max(light_globals.meter.x, 1e-4);
    return sw(SW_EXPOSURE) * 0.18 / meter * pow(meter / 0.62, 1.0 - sw(SW_EXPOSURE_ADAPT));
}

// Rauschen von ±½ Stufe der 8-Bit-Ausgabe (im sRGB-Raum, je Kanal versetzt):
// ohne es zeigen Himmel und Dunst Stufen.
fn dither(c: vec3<f32>, pix: vec2<f32>) -> vec3<f32> {
    let s = select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, 12.92 * c, c <= vec3<f32>(0.0031308));
    let n = vec3<f32>(
        fract(52.9829189 * fract(dot(pix, vec2<f32>(0.06711056, 0.00583715)))),
        fract(52.9829189 * fract(dot(pix + 47.0, vec2<f32>(0.06711056, 0.00583715)))),
        fract(52.9829189 * fract(dot(pix + 113.0, vec2<f32>(0.06711056, 0.00583715)))));
    let d = clamp(s + (n - 0.5) / 255.0, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(pow((d + 0.055) / 1.055, vec3<f32>(2.4)), d / 12.92, d <= vec3<f32>(0.04045));
}

@fragment
fn fs_resolved(in: FullscreenOut) -> @location(0) vec4<f32> {
    return shown(in, RESOLVED);
}

// Das Fenster ist größer als die Ausgabe des TAAU (`out_max`).
@fragment
fn fs_scaled(in: FullscreenOut) -> @location(0) vec4<f32> {
    return shown(in, SCALED);
}

@fragment
fn fs_plain(in: FullscreenOut) -> @location(0) vec4<f32> {
    return shown(in, PLAIN);
}

fn shown(in: FullscreenOut, kind: u32) -> vec4<f32> {
    // Ausgabegröße aus der Lage im Bild: die Quelle hat sie nur mit TAAU.
    var c = composed(vec2<i32>(in.pos.xy), in.uv, in.pos.xy / in.uv, kind);
    if (sw_on(SW_DEBUG_VIEW)) {
        return vec4<f32>(c, 1.0);
    }
    if (sw_on(SW_TONEMAP)) {
        c *= local_exposure(c, in.uv);
    }
    c = hold_lights(c * exposure() * light_globals.balance.rgb);
    switch (u32(sw(SW_TONEMAP))) {
        case 0u: {}
        case 1u: { c = agx(c, sw(SW_AGX_CONTRAST), sw(SW_AGX_SATURATION)); }
        default: { c = aces(c); }
    }
    if (sw_on(SW_WIND_DEBUG)) {
        let at = vec2<i32>(in.uv * frame.viewport.xy);
        if (depth_at(at) > 0.0) {
            let p = world_at(at);
            // Pflanzen fragen mit der Höhe ihres Dachs, nicht mit der des Pixels.
            let plant = textureLoad(gb_id, vec2<i32>(in.uv * vec2<f32>(textureDimensions(gb_id))), 0).r >> 28u == CLASS_VEGETATION;
            let roof = select(0.0, textureSampleLevel(wind_shelter, samp_linear, sim_uv(p.xz), 0.0).b, plant);
            c = wind_debug(c, p.xz, max(p.y - max(surface_height(p.xz), water_level_at(p.xz)), roof));
        }
    }
    return vec4<f32>(dither(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), in.pos.xy), 1.0);
}
