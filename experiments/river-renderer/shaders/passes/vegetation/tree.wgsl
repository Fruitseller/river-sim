// Bäume, Büsche, Schilf in den G-Buffer (CLASS_VEGETATION). Opak, ohne `discard`.
// Flags: Bit 0 Laub (durchscheinend), Bit 1 Bodenbewuchs. Instanz = Pflanzennummer.
#import "passes/vegetation/veg.wgsl"
#import "common/gbuffer_write.wgsl"

@group(3) @binding(0) var<storage, read> plants: array<Plant>;
@group(3) @binding(1) var<storage, read> visible: array<u32>;
@group(3) @binding(2) var<storage, read> hulls: array<Hull>;

struct VsIn {
    @location(0) pos_wind: vec4<f32>,
    @location(1) anchor_phase: vec4<f32>,
    @location(2) normal_ao_leaf: vec4<f32>,
    @location(3) color: vec4<f32>,
}

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) sway: vec3<f32>,                    // Weg seit dem Vorbild
    @location(4) @interpolate(flat) id: u32,         // Pflanze | Flags << 24
}

fn wind_offset(root: vec3<f32>, weight: f32, phase: f32, time: f32) -> vec3<f32> {
    // Böen ziehen als Wellen über die Insel, darunter das Zittern der Äste.
    let dir = vec2<f32>(0.94, 0.34);
    let gust = 0.5 + 0.5 * sin(dot(root.xz, dir) * 0.9 - time * 1.1 + sin(root.z * 0.6 + time * 0.23) * 1.7);
    let flutter = sin(time * (2.6 + phase * 1.7) + phase * TAU) * 0.35;
    let a = weight * weight * (0.012 + 0.045 * gust) * (1.0 + flutter);
    return vec3<f32>(dir.x * a, -abs(a) * 0.15, dir.y * a + weight * flutter * 0.006);
}

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) instance: u32) -> VsOut {
    let entry = visible[instance];
    let index = entry & 0xffffffu;
    let weight = f32(entry >> 24u) / 255.0;
    let p = plants[index];
    let leaf = in.normal_ao_leaf.w > 0.5;
    var o: VsOut;

    // LOD-Übergang: Laub-Elemente schrumpfen auf ihren Anker, die der
    // Nachbarstufe wachsen; die Blattfläche bleibt in der Summe gleich.
    var local = mix(in.anchor_phase.xyz, in.pos_wind.xyz, sqrt(weight));
    if (!leaf) {
        local = select(vec3<f32>(0.0), in.pos_wind.xyz, weight >= 0.5);
    }
    let width = plant_width(p);
    local = local * vec3<f32>(width, 1.0, width);

    let yaw = plant_yaw(p);
    let cs = vec2<f32>(cos(yaw), sin(yaw));
    let dist = distance(frame.camera_pos.xyz, p.pos);
    let size = p.scale * symbol_size(p.rank, dist);
    var world = p.pos + size * vec3<f32>(local.x * cs.x + local.z * cs.y, local.y, local.z * cs.x - local.x * cs.y);
    var sway = vec3<f32>(0.0);
    if (sw_on(SW_VEG_WIND)) {
        let phase = fract(in.anchor_phase.w + plant_phase(p));
        let now = wind_offset(p.pos, in.pos_wind.w, phase, frame.time.x);
        world += now * size;
        sway = (now - wind_offset(p.pos, in.pos_wind.w, phase, frame.time.x - frame.time.y)) * size;
    }
    var m = octa_decode(in.normal_ao_leaf.xy);
    var albedo = in.color.rgb * in.color.rgb;
    var ao = in.normal_ao_leaf.z;
    if (leaf) {
        // Volumen statt Blattflitter: die Blattnormale neigt sich zur Hüllnormale
        // der Krone, je kleiner der Baum im Bild, desto stärker.
        let h = hulls[plant_mesh(p)];
        let center = vec3<f32>(0.0, mix(h.base, h.top, 0.42), 0.0);
        let radii = vec3<f32>(h.radius, 0.55 * (h.top - h.base), h.radius) + 0.02;
        let volume = normalize((in.anchor_phase.xyz - center) / (radii * radii) + vec3<f32>(0.0, 0.35, 0.0));
        let px = size * h.top * frame.proj[1][1] * frame.viewport.y * 0.5 / dist;
        m = normalize(mix(volume, m, mix(0.28, 0.65, smoothstep(30.0, 200.0, px))));
        // Ebenso die Farbe: fern zählt der Baum, nicht das Blatt. Hell oben, dunkel unten.
        let far = 1.0 - smoothstep(18.0, 90.0, px);
        albedo = mix(albedo, h.albedo.rgb, far * 0.75);
        let up = clamp((in.anchor_phase.y - h.base) / max(h.top - h.base, 1e-3), 0.0, 1.0);
        ao = mix(ao, 0.30 + 0.70 * up, far * 0.75);
    }
    o.normal = vec3<f32>(m.x * cs.x + m.z * cs.y, m.y, m.z * cs.x - m.x * cs.y);
    o.world = world;
    o.pos = frame.view_proj * vec4<f32>(world, 1.0);
    let tint = unpack4x8unorm(p.tint).rgb * 2.0;
    // Himmelslicht der eigenen Krone steckt in der Albedo, bis das Licht einen
    // eigenen Kanal dafür hat.
    o.color = albedo * select(vec3<f32>(1.0), tint, leaf) * mix(1.0, ao, sw(SW_VEG_AO));
    o.sway = sway;
    o.id = index | select(0u, 1u << 24u, leaf);
    return o;
}

@fragment
fn fs_main(in: VsOut) -> GBufferOut {
    var s = geo_surface(in.world, in.normal, clamp(in.color, vec3<f32>(0.0), vec3<f32>(1.0)), 0.75, CLASS_VEGETATION);
    s.world_prev = in.world - in.sway;
    s.flags = in.id >> 24u;
    s.instance = in.id & 0xffffffu;
    if (sw_on(SW_VEG_DEBUG)) {
        s.albedo = debug_color(plants[s.instance]);
    }
    return gbuffer_pack(s);
}

// Falschfarben: 1 Art, 2 Alter (Stufe), 3 Rang.
fn debug_color(p: Plant) -> vec3<f32> {
    let mesh = plant_mesh(p);
    let species = mesh / (FLORA_STAGES * FLORA_VARIANTS);
    let stage = (mesh / FLORA_VARIANTS) % FLORA_STAGES;
    if (sw(SW_VEG_DEBUG) > 2.5) {
        return vec3<f32>(p.rank);
    }
    if (sw(SW_VEG_DEBUG) > 1.5) {
        if (mesh >= MESH_REED) { return vec3<f32>(0.3); }
        return mix(vec3<f32>(1.0, 0.85, 0.1), vec3<f32>(0.05, 0.1, 0.6), f32(stage) / 3.0);
    }
    switch (species) {
        case SP_SPRUCE: { return vec3<f32>(0.00, 0.13, 0.16); }
        case SP_FIR: { return vec3<f32>(0.00, 0.25, 0.45); }
        case SP_LARCH: { return vec3<f32>(0.85, 0.75, 0.10); }
        case SP_PINE: { return vec3<f32>(0.85, 0.25, 0.05); }
        case SP_MOUNTAINPINE: { return vec3<f32>(0.45, 0.00, 0.45); }
        case SP_BIRCH: { return vec3<f32>(0.95, 0.95, 0.85); }
        case SP_WILLOW: { return vec3<f32>(0.10, 0.80, 0.85); }
        case SP_ALDER: { return vec3<f32>(0.05, 0.15, 0.95); }
        case SP_POPLAR: { return vec3<f32>(0.50, 0.40, 1.00); }
        case SP_BEECH: { return vec3<f32>(0.05, 0.60, 0.05); }
        case SP_MAPLE: { return vec3<f32>(0.45, 0.95, 0.15); }
        case SP_SHRUB: { return vec3<f32>(0.95, 0.35, 0.60); }
        case SP_SNAG: { return vec3<f32>(0.9, 0.0, 0.0); }
        default: { return vec3<f32>(0.6, 0.5, 0.3); }
    }
}
