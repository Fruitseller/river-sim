// Wo Hangwolken entstehen: der Westwind der Simulation (+x) hebt feuchte Luft an den
// Hängen, sie kondensiert auf der Luvseite, treibt über den Kamm und
// verdunstet im Absinken (Föhn). Je Texel wird stromauf summiert, was der
// Anstieg dort hergab. Einmal je Weltstand.
#import "common/surface.wgsl"

@group(3) @binding(0) var bank_out: texture_storage_2d<rgba16float, write>;
@group(3) @binding(1) var rain: texture_2d<f32>;    // Feuchte 0,18…1 (sim_rain)

// Die Feuchte ist zeilenweise gerechnet: quer zum Wind glätten.
fn moisture(uv: vec2<f32>) -> f32 {
    var sum = 0.0;
    for (var j = -3; j <= 3; j++) {
        for (var i = -1; i <= 1; i++) {
            sum += textureSampleLevel(rain, samp_linear, uv + vec2<f32>(f32(i), f32(j) * 1.5) / 90.0, 0.0).r;
        }
    }
    return sum / 21.0;
}

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(textureDimensions(bank_out));
    let xz = frame.field_rect.xy + uv * frame.field_rect.w;
    let lod = 6.0;                      // 1,8 Einheiten: Berge, nicht Rinnen
    let ds = 1.2;
    var water = 0.0;
    for (var k = 0; k < 20; k++) {
        let s = f32(k) * ds;
        // Fächer: die Luft weicht seitlich aus.
        let side = f32((k * 7) % 5 - 2) * 0.12 * s;
        let q = xz - vec2<f32>(s, side);
        let rise = surface_height_lod(q + vec2<f32>(ds, 0.0), lod) - surface_height_lod(q - vec2<f32>(ds, 0.0), lod);
        let m = moisture(sim_uv(q));
        water += (max(rise, 0.0) * m * 0.55 - max(-rise, 0.0) * 0.5) * exp(-s / 6.0);
    }
    let m = moisture(uv);
    let ground = surface_height_lod(xz, 5.0);
    // Kondensationsniveau: feuchte Luft kondensiert tiefer.
    let level = frame.grid.w + mix(8.5, 4.2, m);
    textureStore(bank_out, id.xy, vec4<f32>(smoothstep(0.15, 1.6, water), level, m, ground));
}
