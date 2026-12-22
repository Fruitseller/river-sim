// Bergschatten, den der abzulösende Stand zeigt (Erzeuger: renderer/src/fields/light/mod.rs).
// Während sein Gelände in das neue gleitet, geht der Schatten mit über (`then_sun` in
// common/light.wgsl): sonst läge der Schatten der neuen Form schon auf der alten, und alles
// wechselte in einem Bild.
//
//   cs_old   vor dem Tausch: Sonnensicht am Boden des alten Stands
//   cs_step  im Tausch-Bild, `sun_h` ist neu: alte minus neue Sonnensicht, 128 von 255 = null
//
// Beide Seiten des Unterschieds entstehen auf demselben Weg. Wo sich nichts geändert hat, ist
// er null, auch wenn diese Karte kleine Schatten im Fels anders sieht als das Bild.
//
// `cs_old` nimmt die Höhen des alten Stands aus eigenen Bindungen, Gruppe 1 zeigt schon den
// neuen. `lift_at` und `lift_sim` ruft hier niemand.
#import "common/light.wgsl"

@group(3) @binding(0) var dst: texture_storage_2d<r8unorm, write>;
@group(3) @binding(1) var ground_height: texture_2d<f32>;
@group(3) @binding(2) var ground_top: texture_2d<f32>;       // samt Fels, daraus stammt `sun_h`
@group(3) @binding(3) var old_sun: texture_2d<f32>;          // was `cs_old` schrieb

fn height_at(xz: vec2<f32>, lod: f32) -> f32 {
    return textureSampleLevel(ground_height, samp_linear, sim_uv(xz), lod).r;
}

// Sonnensicht am Boden, abgefragt wie in `sun_visibility`.
fn ground_sun(id: vec2<u32>) -> f32 {
    let xz = frame.field_rect.xy + (vec2<f32>(id) + 0.5) / vec2<f32>(textureDimensions(dst)) * frame.field_rect.w;
    let e = frame.field_rect.w / f32(textureDimensions(ground_height).x) * 8.0;
    let slope = vec2<f32>(height_at(xz + vec2<f32>(e, 0.0), 3.0) - height_at(xz - vec2<f32>(e, 0.0), 3.0),
        height_at(xz + vec2<f32>(0.0, e), 3.0) - height_at(xz - vec2<f32>(0.0, e), 3.0)) / (2.0 * e);
    let at = xz + wall_offset(normalize(vec3<f32>(-slope.x, 1.0, -slope.y))).xz;
    let top = textureSampleLevel(ground_top, samp_linear, sim_uv(xz), 0.0).r;
    return baked_sun_visibility(at, max(top, height_at(at, 0.0)) + 0.02);
}

@compute @workgroup_size(8, 8)
fn cs_old(@builtin(global_invocation_id) id: vec3<u32>) {
    textureStore(dst, id.xy, vec4<f32>(ground_sun(id.xy), 0.0, 0.0, 0.0));
}

@compute @workgroup_size(8, 8)
fn cs_step(@builtin(global_invocation_id) id: vec3<u32>) {
    let step = textureLoad(old_sun, id.xy, 0).x - ground_sun(id.xy);
    textureStore(dst, id.xy, vec4<f32>((128.0 + 127.0 * step) / 255.0, 0.0, 0.0, 0.0));
}
