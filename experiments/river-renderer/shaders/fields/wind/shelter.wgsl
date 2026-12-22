// Windschatten hinter Gelände, Uferböschung, Kiesbank und Bestand, einmal je Weltstand
// (renderer/src/fields/wind.rs). Von jedem Punkt aus gegen den Wind gesucht: ein
// Hindernis der Höhe o im Abstand s nimmt den Wind bis s = 2,5·o ganz, bei 8·o liegt die
// Strömung wieder an. Die Schrittweite wächst mit dem Abstand, die Mip-Stufe mit ihr.
#import "common/wind.wgsl"
#import "common/surface.wgsl"
#import "common/channel.wgsl"

@group(3) @binding(0) var shelter_out: texture_storage_2d<rgba8unorm, write>;
@group(3) @binding(1) var crown: texture_2d<f32>;       // g Kronendach über Grund, a Deckung

const WAKE_FULL: f32 = 2.5;
const WAKE_END: f32 = 8.0;
// Größere Hindernisse umströmt der Wind, statt dahinter ganz abzureißen: Hänge und
// Massive bremsen über `wind_flow`, sonst läge die ganze Insel im Windschatten. Hier
// zählt, was ein Fluss- oder Waldrand hat: Böschung, Bank, Baumreihe.
const OBSTACLE_MAX: f32 = 0.4;

// Boden bzw. Wasserspiegel (das Höhenfeld kennt unter Wasser nur das Bett), gemessen am
// Hang darunter (Mittel über 2,5 Einheiten): an ihm liegt die Strömung an. Ohne den Abzug
// läge jeder Hang, der mit dem Wind fällt, samt seinem Wald ganz im Lee.
fn floor_at(xz: vec2<f32>, lod: f32) -> f32 {
    return max(max(surface_height_lod(xz, lod), water_level_at(xz)), frame.grid.w)
        - max(surface_height_lod(xz, surface_level(2.5)), frame.grid.w);
}

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<f32>(textureDimensions(shelter_out));
    let xz = frame.field_rect.xy + (vec2<f32>(id.xy) + 0.5) / size * frame.field_rect.w;
    let turn = textureSampleLevel(wind_flow, samp_linear, sim_uv(xz), 0.0).b;
    let dir = vec2<f32>(WIND_DIR.x * cos(turn) - WIND_DIR.y * sin(turn), WIND_DIR.x * sin(turn) + WIND_DIR.y * cos(turn));
    let crown_texel = frame.field_rect.w / f32(textureDimensions(crown).x);
    // Zweite Höhe: das Kronendach am Ort. Im Bestand trägt es den Wind, darunter ist es still.
    let own = textureSampleLevel(crown, samp_linear, sim_uv(xz), max(log2(0.3 / crown_texel), 0.0));
    let y = floor_at(xz, 0.0) + vec2<f32>(0.01, max(WIND_CROWN, 0.9 * own.g));
    var lee = vec2<f32>(0.0);
    var s = 0.08;
    for (var k = 0; k < 20 && s < WAKE_END * OBSTACLE_MAX; k++) {
        let q = xz - dir * s;
        let uv = sim_uv(q);
        if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
            break;
        }
        let wide = 0.25 * s;
        let ground = floor_at(q, surface_level(wide));
        // Bestand: dichter als ein Einzelbaum, aber nie ganz dicht.
        let c = textureSampleLevel(crown, samp_linear, uv, max(log2(wide / crown_texel), 1.0));
        let trees = ground + 0.85 * c.g;
        let solid = min(vec2<f32>(OBSTACLE_MAX), ground - y);
        let leafy = min(vec2<f32>(OBSTACLE_MAX), trees - y);
        let far = vec2<f32>(s);
        lee = max(lee, smoothstep(vec2<f32>(WAKE_END), vec2<f32>(WAKE_FULL), far / max(solid, vec2<f32>(1e-3))));
        lee = max(lee, 0.85 * smoothstep(0.25, 0.75, c.a)
            * smoothstep(vec2<f32>(WAKE_END), vec2<f32>(WAKE_FULL), far / max(leafy, vec2<f32>(1e-3))));
        s *= 1.24;
    }
    textureStore(shelter_out, id.xy, vec4<f32>(lee, 0.0, 1.0));
}
