// Windschatten hinter Böschung, Kiesbank, Wand und Bestand, einmal je Weltstand
// (renderer/src/fields/wind.rs). Von jedem Punkt aus gegen den Wind gesucht, die
// Schrittweite wächst mit dem Abstand, die Mip-Stufe mit ihr. Stille ist die Ausnahme:
//   Bäume   wirken 1,5 Höhen weit voll, nach 6 weht es wieder; gebremst wird nach der
//           Deckung, ein einzelner kaum, lockerer Bestand zu 0,3 bis 0,6
//   Gelände nur, wo es steiler abfällt als rund 1 : 3,5; an flacheren Buckeln liegt die
//           Strömung an. Auf Wasser ist es dahinter still, auf Land kreist ein Wirbel
//           und bewegt das Gras weiter
#import "common/wind.wgsl"
#import "common/surface.wgsl"
#import "common/channel.wgsl"

@group(3) @binding(0) var shelter_out: texture_storage_2d<rgba8unorm, write>;
@group(3) @binding(1) var crown: texture_2d<f32>;       // g Kronendach über Grund, a Deckung
@group(3) @binding(2) var<uniform> strip: vec4<u32>;    // x = erste Zeile dieses Streifens
@group(3) @binding(3) var flow_next: texture_2d<f32>;     // `wind_flow` dieses Stands, das gebundene gleitet noch

const TREE_WAKE = vec2<f32>(1.5, 6.0);      // voll, zu Ende (in Hindernishöhen)
const GROUND_WAKE = vec2<f32>(1.0, 3.5);
// Größere Hindernisse umströmt der Wind, statt dahinter ganz abzureißen: Hänge und
// Massive bremsen über `wind_flow`. Hier zählt, was ein Fluss- oder Waldrand hat.
const OBSTACLE_MAX: f32 = 0.4;
// So viel nimmt ein Hindernis höchstens.
const BANK_ON_WATER: f32 = 0.9;
const BANK_ON_LAND: f32 = 0.45;
const STAND: f32 = 0.85;
// Über einem geschlossenen Dach weht der Wind frei: dass die Kronen ungleich hoch sind, ist
// Rauheit und kein Hindernis. Dort zählt erst, was deutlich darüber steht.
const ROUGH = vec2<f32>(0.015, 0.10);

// Boden bzw. Wasserspiegel (das Höhenfeld kennt unter Wasser nur das Bett), gemessen am
// Hang darunter (Mittel über 2,5 Einheiten): an ihm liegt die Strömung an. Ohne den Abzug
// läge jeder Hang, der mit dem Wind fällt, samt seinem Wald ganz im Lee.
fn floor_at(xz: vec2<f32>, lod: f32) -> f32 {
    return max(max(surface_height_lod(xz, lod), water_level_at(xz)), frame.grid.w)
        - max(surface_height_lod(xz, surface_level(2.5)), frame.grid.w);
}

// Wirkung eines Hindernisses, das `over` höher liegt, im Abstand s. Was weniger als
// `least` über den Punkt ragt, wirft auch keinen Schatten.
fn wake(s: f32, over: vec2<f32>, reach: vec2<f32>, least: vec2<f32>) -> vec2<f32> {
    let o = clamp(over, vec2<f32>(1e-3), vec2<f32>(OBSTACLE_MAX));
    return smoothstep(vec2<f32>(reach.y), vec2<f32>(reach.x), s / o) * smoothstep(least, least + 0.07, over);
}

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) invocation: vec3<u32>) {
    let id = invocation + vec3<u32>(0u, strip.x, 0u);
    let size = vec2<f32>(textureDimensions(shelter_out));
    let xz = frame.field_rect.xy + (vec2<f32>(id.xy) + 0.5) / size * frame.field_rect.w;
    let turn = textureSampleLevel(flow_next, samp_linear, sim_uv(xz), 0.0).b;
    let dir = vec2<f32>(WIND_DIR.x * cos(turn) - WIND_DIR.y * sin(turn), WIND_DIR.x * sin(turn) + WIND_DIR.y * cos(turn));
    let crown_texel = frame.field_rect.w / f32(textureDimensions(crown).x);
    // Zweite Höhe: das Kronendach am Ort, auch wenn es niedrig ist (Jungwuchs, Gebüsch). Im
    // Bestand trägt es den Wind, darunter ist es still.
    let own = textureSampleLevel(crown, samp_linear, sim_uv(xz), max(log2(0.3 / crown_texel), 0.0));
    let roof = mix(WIND_CROWN, clamp(0.9 * own.g, 0.04, 1.0), smoothstep(0.1, 0.4, own.a));
    let y = floor_at(xz, 0.0) + vec2<f32>(0.01, roof);
    let wet = max(water_level_at(xz), frame.grid.w) > surface_height(xz);
    let bank = select(BANK_ON_LAND, BANK_ON_WATER, wet);
    var lee = vec2<f32>(0.0);
    var s = 0.08;
    for (var k = 0; k < 20 && s < TREE_WAKE.y * OBSTACLE_MAX; k++) {
        let q = xz - dir * s;
        let uv = sim_uv(q);
        if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
            break;
        }
        let wide = 0.25 * s;
        let ground = floor_at(q, surface_level(wide));
        let trees = ground + 0.85 * textureSampleLevel(crown, samp_linear, uv, max(log2(wide / crown_texel), 1.0)).g;
        // Wie dicht der Bestand ist, sagt die Deckung über 0,6 Einheiten, nicht der Baum.
        let cover = textureSampleLevel(crown, samp_linear, uv, log2(0.6 / crown_texel)).a;
        lee = max(lee, bank * wake(s, ground - y, GROUND_WAKE, vec2<f32>(0.015)));
        lee = max(lee, STAND * smoothstep(0.15, 0.95, cover) * wake(s, trees - y, TREE_WAKE, ROUGH));
        s *= 1.24;
    }
    textureStore(shelter_out, id.xy, vec4<f32>(lee, roof, 1.0));
}
