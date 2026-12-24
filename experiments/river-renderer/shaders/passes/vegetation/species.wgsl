// Artwahl und Färbung der Pflanzen, ohne Bindungen.
#import "passes/vegetation/veg.wgsl"

fn flora_mesh(species: u32, stage: u32, variant: u32) -> u32 {
    return (species * FLORA_STAGES + stage) * FLORA_VARIANTS + variant;
}

// Bestandsfleck: Voronoi-Zelle mit gemeinsamer Geschichte (Windwurf, Rutschung und
// Brand räumen Flächen, keine Einzelbäume). x Alter 0…1, y Nadelholz-Neigung
// −0,5…0,5, z Farbton 0…1, w Hauptbaumart 0…1.
fn stand_patch(xz: vec2<f32>) -> vec4<f32> {
    let q = xz * 0.42 + (veg_fbm(xz * 0.9, 71u) - 0.5) * 1.3;
    let i = vec2<i32>(floor(q));
    var nearest = 1e9;
    var cell = i;
    var stand = vec2<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = i + vec2<i32>(x, y);
            let r = hash4(c, 83u);
            let d = distance(q, vec2<f32>(c) + 0.15 + 0.7 * r.xy);
            if (d < nearest) {
                nearest = d;
                cell = c;
                stand = vec2<f32>(r.z, r.w - 0.5);
            }
        }
    }
    return vec4<f32>(stand, hash4(cell, 84u).xy);
}

// Zug für die Artwahl: meist die Hauptbaumart des Flecks, dazwischen Beimischung in
// kleinen Horsten. `roll` 0…1 je Baum.
fn horst(xz: vec2<f32>, roll: f32) -> f32 {
    let mixed = smoothstep(0.22, 0.78, veg_fbm(xz * 1.35, 113u)) * 0.8 + roll * 0.2;
    return select(stand_patch(xz).w, mixed, roll > 0.72);
}

fn ground_mesh(kind: u32, u: f32) -> u32 {
    return MESH_GROUND + kind * GROUND_VARIANTS + min(u32(u * f32(GROUND_VARIANTS)), GROUND_VARIANTS - 1u);
}

fn pack_bits(mesh: u32, yaw: f32, width: f32, phase: f32) -> u32 {
    return mesh | (u32(yaw * 255.99) << 8u) | (u32(clamp(width - 0.5, 0.0, 1.0) * 255.0) << 16u)
        | (u32(phase * 255.99) << 24u);
}

// Artwahl: `u` ist räumlich zusammenhängend (Horste), `v` je Baum.
fn pick_tree(conifer: f32, moist: f32, wet: f32, age: f32, stature: f32, u: f32, v: f32) -> u32 {
    if (wet > 0.0 && v < wet) {
        // Auwald: Weide jung, Erle nass, Pappel und Esche im Bestand, Eiche im alten.
        if (age < 0.22) { return select(SP_WILLOW, SP_ALDER, u > 0.70); }
        if (u < 0.34) { return SP_ALDER; }
        if (u < 0.48) { return SP_WILLOW; }
        if (u < 0.72) { return SP_POPLAR; }
        return select(SP_ASH, SP_OAK, age > 0.6 && u > 0.86);
    }
    // Nadelholz- und Laubholz-Horste mit schmaler Mischzone.
    let is_conifer = u * 0.72 + v * 0.28 < conifer;
    let w = fract(u * 7.31 + v * 0.35);
    if (is_conifer) {
        if (stature < 0.62) {
            // Kampfzone.
            if (w < 0.38) { return SP_LARCH; }
            if (w < 0.70) { return SP_SPRUCE; }
            return SP_MOUNTAINPINE;
        }
        if (moist < 0.32) {
            if (w < 0.12) { return SP_PINE; }
            return select(SP_SPRUCE, SP_LARCH, w > 0.84);
        }
        if (w < 0.56) { return SP_SPRUCE; }
        if (w < 0.80) { return SP_FIR; }
        if (w < 0.96) { return SP_LARCH; }
        return SP_PINE;
    }
    if (age < 0.2) { return select(SP_BIRCH, SP_MAPLE, w > 0.7); }
    if (moist < 0.38) {
        if (w < 0.36) { return SP_BIRCH; }
        if (w < 0.72) { return SP_OAK; }
        return select(SP_MAPLE, SP_BEECH, w > 0.80);
    }
    if (w < 0.46) { return SP_BEECH; }
    if (w < 0.62) { return SP_OAK; }
    if (w < 0.76) { return SP_ASH; }
    if (w < 0.88) { return SP_MAPLE; }
    return SP_BIRCH;
}

// Kiefern säumen die offene Küste, in Gruppen. `shore` = `veg_shore` am Ort.
fn coast_pine(shore: vec4<f32>, u: f32, v: f32) -> bool {
    return shore.a > 0.02 && shore.a < 0.80 && shore.r > 0.3 && u * 0.6 + v * 0.4 > 0.42;
}

fn stage_of(age: f32) -> u32 {
    if (age < 0.16) { return 0u; }
    if (age < 0.46) { return 1u; }
    if (age < 0.88) { return 2u; }
    return 3u;
}

// Farbton je Bestand und je Baum (Faktor auf die Albedo, 0,5 = unverändert); a Windschutz.
fn tint_of(xz: vec2<f32>, r: vec4<f32>, moist: f32, species: u32, density: f32) -> u32 {
    // Der Fleck trägt einen eigenen Ton, das Rauschen spielt darin.
    let stand = (veg_fbm(xz * 0.8, 103u) - 0.5) * 0.6 + (stand_patch(xz).z - 0.5) * 0.45;
    let value = 0.62 + (r.x - 0.5) * 0.70 + stand * 0.55;
    // Nadelbäume streuen stärker, sonst gleicht im Bestand einer dem anderen.
    let own = select(0.36, 0.50, species <= SP_PINE);
    let warm = (r.y - 0.5) * own + stand * 0.34 + (0.5 - moist) * 0.22;
    var c = vec3<f32>(0.84 + warm, 0.76 + warm * 0.25, 1.50 - warm * 0.7) * value;
    // Vereinzelt früher Herbst bei Laubholz, gehäuft auf trockenem Grund.
    let broad = species == SP_BIRCH || species == SP_MAPLE || species == SP_BEECH;
    if (broad && r.z < 0.012 + 0.10 * smoothstep(0.6, 0.75, veg_fbm(xz * 1.1, 139u))) {
        c *= vec3<f32>(1.75, 1.0, 0.55);
    }
    // Laub der Bibliothek ist sehr gelb: tiefer und grüner, je Art verschieden stark.
    switch (species) {
        case SP_SPRUCE, SP_FIR: { c *= vec3<f32>(0.40, 0.80, 0.95); }
        case SP_PINE, SP_MOUNTAINPINE: { c *= vec3<f32>(0.70, 1.08, 1.00); }
        case SP_ALDER: { c *= vec3<f32>(0.78, 0.95, 1.05); }
        case SP_POPLAR: { c *= vec3<f32>(1.05, 1.08, 0.95); }
        case SP_WILLOW: { c *= vec3<f32>(0.62, 0.84, 0.46); }
        case SP_LARCH: { c *= vec3<f32>(0.95, 1.05, 0.75); }
        case SP_MAPLE: { c *= vec3<f32>(0.72, 0.84, 0.85); }
        case SP_SHRUB: { c *= vec3<f32>(0.66, 0.90, 0.66); }
        case SP_BIRCH: { c *= vec3<f32>(0.90, 1.02, 0.85); }
        case SP_OAK: { c *= vec3<f32>(0.78, 0.94, 0.90); }
        case SP_ASH: { c *= vec3<f32>(0.86, 0.90, 0.72); }
        case SP_BEECH: { c *= vec3<f32>(0.92, 1.00, 0.95); }
        default: {}
    }
    return pack4x8unorm(vec4<f32>(c * 0.5, smoothstep(0.4, 0.95, density)));
}
