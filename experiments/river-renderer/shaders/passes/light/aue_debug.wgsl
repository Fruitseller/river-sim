// debug_view=11: Geschichte der Aue in Falschfarben über dem beleuchteten Bild.
// Farbton = Ablagerungsjahr (Umlauf 2000 Jahre, hell jung, dunkel alt), hell und
// dunkel darin = Rippen, weiß = Schnittkanten, Altarme blau (offen) bis
// braun (verlandet). Gleiche Farben wie scene/examples/aue-debug.rs.
#import "common/aue.wgsl"
#import "common/light_fields.wgsl"

fn aue_debug(lit: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    // Debug-Ansichten laufen ohne Tonemapping: hier grob belichten.
    let x = lit * 0.36 / max(light_globals.meter.x, 1e-4);
    let image = x / (1.0 + x);
    let px = 2.0 * tan(0.5 * frame.camera.y) * frame.viewport.w * distance(world, frame.camera_pos.xyz);
    let a = aue_at(world.xz, px);
    let year = aue_info().w - a.age;
    let hue = 0.55 + 0.4 * cos(6.2831853 * (year / 2000.0 + vec3<f32>(0.0, 1.0, 2.0) / 3.0));
    var c = hue * (0.35 + 0.65 * exp(-a.age / 6000.0)) * (1.0 + 0.6 * a.line);
    if (a.oxq < 1.0) {
        c = mix(vec3<f32>(0.1, 0.35, 0.9), vec3<f32>(0.55, 0.42, 0.2), a.fill);
    }
    let edge = a.cut * (1.0 - smoothstep(0.04, 0.09, abs(a.disc)));
    // Die Karte ist in sRGB gedacht, das Ziel linear.
    return mix(mix(image, pow(c, vec3<f32>(2.2)), 0.75 * a.on), vec3<f32>(1.0), smoothstep(0.1, 0.4, edge));
}
