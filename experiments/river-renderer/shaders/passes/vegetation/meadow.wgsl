// Bodenbewuchs um die Kamera, je Bild ausgewählt, aber ortsfest (Hash je
// Gitterplatz): hängt Pflanzen aus `flora::ground_library` hinter die der Welt an,
// danach laufen beide durch dieselbe Auswahl (cull.wgsl).
//
// Ringe mit doppeltem Abstand und größeren, lockereren Flecken. An den Grenzen
// schrumpfen sie auf 0; der äußerste geht in die Bodenfarbe über (tree.wgsl).
#import "common/lift.wgsl"
#import "passes/vegetation/species.wgsl"
#import "common/meadow_tone.wgsl"
#import "passes/vegetation/succession.wgsl"

@group(3) @binding(0) var site_tex: texture_2d<f32>;
@group(3) @binding(1) var ground_tex: texture_2d<f32>;
@group(3) @binding(2) var crown_tex: texture_2d<f32>;
@group(3) @binding(3) var surface_top: texture_2d<f32>;
@group(3) @binding(4) var shore: texture_2d<f32>;
@group(3) @binding(5) var<storage, read_write> plants: array<Plant>;
@group(3) @binding(6) var<storage, read_write> counter: array<atomic<u32>>;   // s. place.wgsl
// Standort des vorigen Stands, solange der neue ausgleitet (sonst leer).
@group(3) @binding(7) var site_then: texture_2d<f32>;
@group(3) @binding(8) var ground_then: texture_2d<f32>;

@group(3) @binding(9) var shore_then: texture_2d<f32>;
@group(3) @binding(10) var crown_then: texture_2d<f32>;

fn settled(now: texture_2d<f32>, then: texture_2d<f32>, uv: vec2<f32>, lod: f32) -> vec4<f32> {
    let v = textureSampleLevel(now, samp_linear, uv, lod);
    let s = veg_settle(frame.field_rect.xy + uv * frame.field_rect.w).x;
    if (s >= 1.0 || textureDimensions(then).x == 1u) {
        return v;
    }
    return mix(textureSampleLevel(then, samp_linear, uv, lod), v, s);
}

const CELL0: f32 = 0.0175;
const RANGE0: f32 = 2.6;
// Fleckgröße je Ring (× Baummaßstab).
const RING_SIZE: vec4<f32> = vec4<f32>(1.0, 1.4, 1.85, 2.3);

@compute @workgroup_size(1)
fn cs_begin() {
    atomicStore(&counter[1], atomicLoad(&counter[0]));
}

@compute @workgroup_size(1)
fn cs_end() {
    let n = min(atomicLoad(&counter[1]), arrayLength(&plants));
    atomicStore(&counter[1], n);
    atomicStore(&counter[4], (n + 255u) / 256u);
}

fn in_view(p: vec3<f32>, r: f32) -> bool {
    let c = frame.view_proj_stable * vec4<f32>(p, 1.0);
    let rx = r * frame.proj[0][0] * 1.5;
    let ry = r * frame.proj[1][1] * 1.5;
    return c.w > 0.0 && abs(c.x) < c.w + rx && abs(c.y) < c.w + ry;
}

// Wie hoch die Wiese steht, 0 kurz … 1 hüfthoch: hohe Schläge und niedrige Bahnen, kurz am Ufer,
// auf flachem Boden über Fels und zur Waldgrenze hin.
fn meadow_tall(xz: vec2<f32>, s: vec4<f32>, water: f32) -> f32 {
    let field_ = 0.65 * veg_fbm(xz * 0.55, 151u) + 0.35 * veg_fbm(xz * 2.1, 153u);
    return smoothstep(0.36, 0.60, field_) * smoothstep(0.30, 0.75, water) * smoothstep(0.70, 0.86, s.a);
}

// Pflanzengesellschaft: xy = Art, Größenfaktor. `u` ist fleckenweise gleich, `v` je Pflanze.
fn community(xz: vec2<f32>, s: vec4<f32>, moist: f32, shade: f32, water: f32, v: vec4<f32>) -> vec2<f32> {
    let u = veg_fbm(xz * 2.4, 149u);
    let tall = meadow_tall(xz, s, water);
    if (s.a < 0.74 && shade < 0.4) {
        // Matte und Zwergstrauchheide an der Waldgrenze.
        if (u > 0.52 && v.x < 0.40) { return vec2<f32>(f32(select(GK_HEATH, GK_ALPENROSE, u > 0.62 && v.y < 0.4)), 0.95); }
        if (v.x < 0.10) { return vec2<f32>(f32(GK_FLOWERS), 0.8); }
        return vec2<f32>(f32(select(GK_GRASSSHORT, GK_GRASSDRY, v.y < 0.35)), 0.85);
    }
    if (shade > 0.45) {
        // Waldboden: Farn im Feuchten, Jungwuchs in Lücken, sonst karg.
        if (u > 0.44 && v.x < 0.25 + 0.45 * moist) { return vec2<f32>(f32(GK_FERN), 0.9); }
        if (v.x > 0.975) { return vec2<f32>(f32(GK_SAPLINGS), 0.7); }
        return vec2<f32>(f32(GK_GRASSSHORT), select(0.0, 0.8, v.y < 0.42));
    }
    if (water < 0.30) {
        // Ufer: Seggen, dahinter Hochstauden.
        if (u > 0.46 && v.x < 0.45) { return vec2<f32>(f32(GK_TALLHERB), 0.85); }
        if (v.x < 0.75) { return vec2<f32>(f32(GK_SEDGE), 0.95); }
        return vec2<f32>(f32(GK_GRASSLONG), 0.62);
    }
    // Wiese: Rasen und hohe Horste in Flecken, Blüten in Schwärmen.
    let swarm = smoothstep(0.48, 0.60, veg_fbm(xz * 1.7, 157u));
    if (v.x < 0.012 + 0.15 * swarm) { return vec2<f32>(f32(GK_FLOWERS), mix(0.85, 1.45, tall)); }
    if (v.x > 0.993) { return vec2<f32>(f32(GK_TALLHERB), mix(0.75, 1.0, tall)); }
    // Strohige Horste dort, wo auch der Boden strohig ist.
    let dry = clamp(0.55 * (1.25 - moist * 1.5) + 1.6 * (meadow_dryness(xz, 0.0) - 0.40), 0.0, 1.0);
    if (v.y < dry * 0.55) { return vec2<f32>(f32(GK_GRASSDRY), mix(0.62, 1.10, tall)); }
    return vec2<f32>(f32(select(GK_GRASSSHORT, GK_GRASSLONG, v.z < tall)), mix(0.72, 1.12, tall));
}

// Aue: Krautbänder nach Wall und Senke. Die Halmhöhe verstärkt das Relief: hohe dunkle
// Seggen unten, kurzer trockener Rasen mit Blüten oben, Hochstauden auf junger Bank.
fn floodplain_community(xz: vec2<f32>, f: Floodplain, other: vec2<f32>, shade: f32, v: vec4<f32>) -> vec2<f32> {
    let wet = max(clamp(-f.wall * 1.3 - 0.5 * f.lift, 0.0, 1.0), max(f.bed, f.rim * (1.0 - f.steep)));
    if (v.x < wet * 0.92) {
        return vec2<f32>(f32(select(GK_SEDGE, GK_TALLHERB, v.y > 0.94)), 1.25);
    }
    if (shade > 0.45) {
        return other;
    }
    if (f.stage < 1.0 && v.y < 0.55) {
        return vec2<f32>(f32(select(GK_GRASSLONG, GK_TALLHERB, v.y < 0.05)), 0.95);
    }
    let dry = clamp(f.wall * 1.1 + 0.4 * f.lift, 0.0, 1.0);
    if (v.y < dry * 0.75) {
        return vec2<f32>(f32(select(GK_GRASSDRY, GK_FLOWERS, v.z > 0.96)), 0.72);
    }
    return vec2<f32>(other.x, other.y * (1.0 - 0.3 * dry));
}

// Bodenfarbe unter der Pflanze: die Töne von `meadow` und `forest_floor` in
// fields/relief/material.wgsl. Büschel gehen am Fuß und in der Ferne darin auf.
fn soil_color(xz: vec2<f32>, moist: f32, stature: f32, shade: f32, straw: f32) -> vec3<f32> {
    let wet = clamp(moist * 0.85 + (veg_fbm(xz * 0.9, 167u) - 0.5) * 0.5, 0.0, 1.0);
    var c = meadow_tone(wet) * meadow_weave(meadow_dryness(xz, 0.0) + straw);
    c = mix(c, vec3<f32>(0.118, 0.120, 0.056), 0.55 * smoothstep(0.85, 0.55, stature));
    return mix(c, vec3<f32>(0.056, 0.057, 0.024), shade);
}

@compute @workgroup_size(8, 8)
fn cs_scatter(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let level = id.z;
    let cell = CELL0 * exp2(f32(level));
    let range = RANGE0 * exp2(f32(level));
    let window = vec2<i32>(groups.xy * 8u);
    let origin = vec2<i32>(floor((frame.camera_pos.xz - frame.field_rect.xy) / cell)) - window / 2;
    let c = origin + vec2<i32>(id.xy);
    let salt = 500u + level * 16u;
    let r = hash4(c, salt);
    let xz = frame.field_rect.xy + (vec2<f32>(c) + r.xy) * cell;
    let uv = sim_uv(xz);
    if (any(uv <= vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0))) {
        return;
    }
    let g = settled(ground_tex, ground_then, uv, 0.0);
    if (r.z > smoothstep(0.18, 0.62, g.b)) {
        return;
    }
    let p = vec3<f32>(xz.x, textureSampleLevel(surface_top, samp_linear, uv, 0.0).r, xz.y);
    // Gesetzt wird im Bezugsraum des Stands, `placed` (cull.wgsl) hebt an.
    let seen = p + vec3<f32>(0.0, lift_now(xz), 0.0);
    if (seen.y < frame.grid.w || p.y < frame.grid.w || !in_view(seen, cell * 3.0)) {
        return;
    }
    // Ring der Stufe: außen ausblenden, innen übernimmt die feinere.
    let d = distance(seen, frame.camera_pos.xyz);
    var fade = 1.0 - smoothstep(range * 0.72, range, d + (r.w - 0.5) * range * 0.14);
    if (level > 0u) {
        fade *= smoothstep(range * 0.34, range * 0.50, d);
    }
    if (fade <= 0.05) {
        return;
    }
    let s = settled(site_tex, site_then, uv, 0.0);
    let w = settled(shore, shore_then, uv, 0.0);
    let shade = settled(crown_tex, crown_then, uv, 2.0).a;
    let q = hash4(c, salt + 1u);
    var kind = community(xz, s, g.a, shade, min(w.r, w.g) + (1.0 - smoothstep(0.1, 0.3, w.a)), q);
    let aue = floodplain_at(xz, 0.0);
    if (aue.on > 0.5) { kind = floodplain_community(xz, aue, kind, shade, q); }
    let size = 0.52 * sw(SW_VEG_SIZE) * RING_SIZE[level] * kind.y * (0.75 + 0.5 * r.w) * fade;
    if (size <= 0.0) {
        return;
    }
    // Blütenfarbe je Schwarm, nicht je Pflanze.
    let variant = select(q.w, fract(veg_fbm(xz * 0.9, 163u) * 5.0 + q.w * 0.3), u32(kind.x) == GK_FLOWERS || u32(kind.x) == GK_TALLHERB);
    let i = atomicAdd(&counter[1], 1u);
    if (i < arrayLength(&plants)) {
        let soil = soil_color(xz, g.a, s.a, shade, select(0.0, 0.18, u32(kind.x) == GK_GRASSDRY));
        plants[i] = Plant(p, size, pack_bits(ground_mesh(u32(kind.x), variant), hash4(c, salt + 2u).x, 1.0, q.z), pack_rank(0.0),
            pack4x8unorm(vec4<f32>(sqrt(soil), smoothstep(0.3, 0.8, shade))),
            PLANT_GROUND | pack_lean(surface_normal_lod(xz, 1.0)));
    }
}
