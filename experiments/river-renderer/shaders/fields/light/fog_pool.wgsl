// Kaltluftseen, einmal je Weltstand: nachts fließt kalte Luft hangabwärts und
// sammelt sich, wo das Gelände sie einschließt. Dort liegt am Morgen der Nebel.
// r Talboden (weich gemittelt), g Mächtigkeit in Welteinheiten, b Lücke über
// Flüssen (das fließende Wasser hält die Luft in Bewegung), a Feuchte 0…1.
#import "common/surface.wgsl"

@group(3) @binding(0) var pool_out: texture_storage_2d<rgba16float, write>;
@group(3) @binding(1) var rain: texture_2d<f32>;          // sim_rain
@group(3) @binding(2) var temperature: texture_2d<f32>;   // sim_temperature, °C
@group(3) @binding(3) var area: texture_2d<f32>;          // sim_area, Abfluss

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(textureDimensions(pool_out));
    let xz = frame.field_rect.xy + uv * frame.field_rect.w;
    let sea = frame.grid.w;
    // Weiches Minimum im Umkreis eines Tals: der Boden, zu dem die Luft abfließt.
    var low = 0.0;
    var weight = 0.0;
    var rim = 0.0;
    var shore = 0.0;
    let here = surface_height_lod(xz, 4.0);
    for (var k = 0; k < 48; k++) {
        let r = 3.4 * sqrt((f32(k) + 0.5) / 48.0);
        let a = f32(k) * 2.39996;
        let bare = surface_height_lod(xz + r * vec2<f32>(cos(a), sin(a)), 4.0);
        let h = max(bare, sea);
        shore += smoothstep(-0.3, 0.2, bare - sea) / 48.0;
        let w = exp(-(h - here) / 0.45) * (1.0 - 0.6 * r / 3.4);
        low += w * h;
        weight += w;
    }
    low /= weight;
    // Einschluss: wie viele Richtungen in 5 bis 13 Einheiten höher liegen.
    for (var k = 0; k < 24; k++) {
        let a = f32(k % 8) * 0.785398;
        let r = 5.0 + 4.0 * f32(k / 8);
        rim += smoothstep(0.4, 3.5, surface_height_lod(xz + r * vec2<f32>(cos(a), sin(a)), 5.0) - low) / 24.0;
    }
    let humid = textureSampleLevel(rain, samp_linear, uv, 0.0).r;
    let t = textureSampleLevel(temperature, samp_linear, uv, 0.0).r;
    // Unter etwa −3 °C fällt die Feuchte als Reif aus.
    let moist = smoothstep(0.15, 0.7, humid) * smoothstep(-3.0, 2.0, t);
    // Über dem Meer läuft der Nebel mit dem Landanteil im Umkreis aus. Nach der Tiefe hier allein
    // endete er an der Schelfkante wie abgeschnitten.
    let land = smoothstep(0.05, 0.65, shore);
    let depth = mix(0.35, 2.3, smoothstep(0.15, 0.75, rim)) * mix(0.55, 1.0, moist) * land;
    // Große Flüsse: größter Abfluss im Umkreis einer halben Einheit.
    let n = i32(frame.world.w);
    let c = sim_cell(xz);
    var gap = 0.0;
    for (var j = -4; j <= 4; j++) {
        for (var i = -4; i <= 4; i++) {
            let q = clamp(c + vec2<i32>(i, j), vec2<i32>(0), vec2<i32>(n - 1));
            let cells = textureLoad(area, q, 0).r / (frame.world.z * frame.world.z);
            gap = max(gap, smoothstep(1500.0, 9000.0, cells) * (1.0 - smoothstep(1.0, 4.8, length(vec2<f32>(f32(i), f32(j))))));
        }
    }
    textureStore(pool_out, id.xy, vec4<f32>(low, depth, gap * land, moist));
}
