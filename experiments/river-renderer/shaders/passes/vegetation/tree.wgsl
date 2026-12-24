// Alle Pflanzen in den G-Buffer (CLASS_VEGETATION). Opak, ohne `discard`.
// Flags: Bit 0 Laub (durchscheinend), Bit 1 Bodenbewuchs, Bit 2 eine Böe ändert die Farbe.
// Instanz (24 Bit): 16–23 Himmelslicht der eigenen Krone (`surface_ao`), 0–7 Nummer.
#import "passes/vegetation/veg_view.wgsl"
#import "passes/vegetation/wind.wgsl"
#import "common/meadow_tone.wgsl"
#import "common/gbuffer_write.wgsl"

@group(3) @binding(1) var<storage, read> visible: array<Instance>;
@group(3) @binding(2) var<storage, read> hulls: array<Hull>;

// Himmel auf dem sichtbaren Laub der unteren Kronenhälfte, aus den Strahlproben von
// `flora` (`ao`, gewichtet mit sich selbst: so wahrscheinlich sieht man das Blatt).
// Gemessen 0,21–0,27, ohne Ordnung nach Art oder Dichte, also EIN Wert.
const BELLY_SKY: f32 = 0.25;

// Blattunterseite gegenüber der Oberseite desselben Blatts: heller, matter, kühler.
const UNDERSIDE: vec3<f32> = vec3<f32>(2.50, 2.60, 2.75);

struct VsIn {
    @location(0) position_ao: vec4<f32>,
    @location(1) anchor_rank: vec4<f32>,
    @location(2) color_leaf: vec4<f32>,
    @location(3) normal_wind: vec4<f32>,
}

// Knapp halten: Millionen kleiner Dreiecke, jeder Wert mehr kostet messbar (README § Vegetation).
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color_ao: vec4<f32>,
    @location(2) @interpolate(linear) motion: vec2<f32>,
    @location(3) @interpolate(flat) id: u32,         // 0–7 Nummer, 8–15 Mesh, 24–27 Flags
}

// --- Halme der Wiese (Meshes aus blades.rs) --------------------------------
// Spindel statt Fläche: die Mittellinie biegt sich als Bogen um den Fuß, die Breite steht immer
// quer zum Blick und wird im Bild nie schmaler als ein Bruchteil eines Pixels.
// Nach storm-meadow/{meadow,wind}.js, s. README § Vegetation.
const BLADE_WIDEST: f32 = 0.01;
const BLADE_LEAST: f32 = 0.34;      // halbe Mindestbreite in Pixeln
// Neigung (rad) der Spitze: im ruhenden Gras, je Einheit `Stir::lean`, höchstens.
const BLADE_COMB: f32 = 0.50;
const BLADE_GIVE: f32 = 1.30;
const BLADE_MOST: f32 = 1.50;

struct Bent {
    at: vec3<f32>,        // Weg des Punkts gegenüber dem geraden Halm
    way: vec2<f32>,
    angle: f32,
}

// `up` Länge vom Fuß bis hierher, `t` dasselbe als Anteil.
fn blade_bend(up: f32, t: f32, lean: u32, stir: f32, phase: f32, time: f32) -> Bent {
    // Horste legen sich mit dem Wind, aber jeder ein wenig anders; darin zittert jeder Halm.
    let own = vec2<f32>(cos(TAU * phase), sin(TAU * phase));
    let shiver = sin(TAU * ((0.75 + 0.5 * phase) * time + 5.0 * phase)) * (0.04 + 0.10 * stir) * min(sw(SW_VEG_WIND), 1.0);
    let curve = WIND_DIR * BLADE_COMB + 0.22 * own + BLADE_GIVE * 2.0 * unpack2x16snorm(lean)
        + vec2<f32>(-WIND_DIR.y, WIND_DIR.x) * shiver;
    let size = max(length(curve), 1e-3);
    let angle = max(BLADE_MOST * tanh(size / BLADE_MOST) * t, 1e-3);
    let way = curve / size;
    let slide = way * (up * (1.0 - cos(angle)) / angle);
    return Bent(vec3<f32>(slide.x, up * (sin(angle) / angle - 1.0), slide.y), way, angle);
}

fn blade_vertex(in: VsIn, inst: Instance, h: Hull) -> VsOut {
    let f = f32((inst.mesh >> 8u) & 255u) / 255.0;
    let weight = f32((inst.mesh >> 16u) & 255u) / 255.0;
    let t = in.normal_wind.z;
    // Ausdünnen und Stufenwechsel wie beim Laub: der Halm schrumpft auf seinen Fuß.
    let s = sqrt(weight) * clamp((f * 1.08 - in.anchor_rank.w) / 0.08, 0.0, 1.0);
    let own = h.center.xyz + in.position_ao.xyz * h.extent.xyz;
    let anchor = h.center.xyz + in.anchor_rank.xyz * h.extent.xyz;
    let local = anchor + (own - anchor) * s;
    let cs = unpack2x16snorm(inst.rot) * 2.0;
    let slope = unpack_lean(inst.extra);
    var offset = vec3<f32>(local.x * cs.x + local.z * cs.y, local.y, local.z * cs.x - local.x * cs.y);
    offset.y += dot(slope, offset.xz);

    let up = local.y * inst.size;
    let phase = fract(in.normal_wind.w + f32(inst.mesh >> 24u) / 256.0);
    let air = unpack4x8unorm(inst.air);
    let bent = blade_bend(up, t, inst.lean.x, air.y, phase, frame.time.x);
    let before = blade_bend(up, t, inst.lean.y, air.y, phase, frame.time.x - frame.time.y);
    var world = inst.pos + inst.size * offset + bent.at;

    let to_eye = frame.camera_pos.xyz - world;
    let pixels = veg_pixels(length(to_eye));
    let tangent = vec3<f32>(bent.way.x * sin(bent.angle), cos(bent.angle), bent.way.y * sin(bent.angle));
    var side = cross(tangent, to_eye);
    side /= max(length(side), 1e-4);
    let edge = sign(in.position_ao.w);
    let half_ = max(abs(in.position_ao.w) * BLADE_WIDEST * inst.size * s, BLADE_LEAST / pixels * min(1.0, 4.0 * s));
    world += side * (edge * half_);

    // Fern zählt der Rasen: Farbe und Licht des Bodens darunter, sonst stünde der Ring als Kante da.
    let near = meadow_near(pixels);
    let ground = unpack4x8unorm(inst.tint).rgb;
    var albedo = ground * ground;
    let hue = mix(vec3<f32>(0.76, 1.00, 0.72), vec3<f32>(1.20, 1.08, 1.12), in.color_leaf.g * in.color_leaf.g);
    let value = 2.0 * in.color_leaf.r * in.color_leaf.r * mix(0.26, 1.30, t);
    albedo *= mix(vec3<f32>(1.0), hue * value, near);
    // Ähren: helles Stroh, fern verlieren sie sich.
    albedo = mix(albedo, vec3<f32>(0.160, 0.158, 0.080) * (2.0 * in.color_leaf.r * in.color_leaf.r), in.color_leaf.b * near);
    let sheen = air.x * (0.6 + 0.8 * t);
    albedo = meadow_laid(albedo, sheen);

    var o: VsOut;
    // Rund über die Breite, dazu die Neigung der gelegten Spitze: das weiche Licht der Splats.
    let floor_ = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
    o.normal = normalize(floor_ + near * (0.45 * edge * side + 0.35 * t * vec3<f32>(bent.way.x, 0.0, bent.way.y) * sin(bent.angle)));
    o.pos = veg_view_proj() * vec4<f32>(world, 1.0);
    let ao = mix(1.0, mix(0.45, 1.0, t), near * sw(SW_VEG_AO));
    o.color_ao = vec4<f32>(albedo, ao);
    let shift = unpack_moved(inst.copy);
    let way = bent.at - before.at + vec3<f32>(0.0, shift.x, 0.0) + inst.size * (1.0 - shift.y) * offset;
    o.motion = motion_between(world, world - way);
    o.id = (inst.extra >> 24u) | ((inst.mesh & 255u) << 8u) | (3u << 24u) | select(0u, 4u << 24u, sheen > 0.80);
    return o;
}

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) index: u32) -> VsOut {
    let inst = visible[index];
    let mesh = inst.mesh & 255u;
    let h = hulls[mesh];
    if (h.albedo.w > 0.5) {
        return blade_vertex(in, inst, h);
    }
    let f = f32((inst.mesh >> 8u) & 255u) / 255.0;
    let weight = f32((inst.mesh >> 16u) & 255u) / 255.0;
    let leaf = in.color_leaf.a > 0.5;
    let clump = (inst.extra & PLANT_CLUMP) != 0u;
    var own = h.center.xyz + in.position_ao.xyz * h.extent.xyz;
    var anchor = h.center.xyz + in.anchor_rank.xyz * h.extent.xyz;
    var m = octa_decode(in.normal_wind.xy);
    let copy = inst.copy & 255u;
    if (leaf && copy > 0u) {
        // Kopie: jedes Blatt sitzt ein Stück neben seinem Vorbild und um sich selbst
        // gedreht, je Kopie anders, über die Zeit fest.
        let id = vec4<i32>(round(in.anchor_rank * 127.0)) + 128;
        let r = hash4(id.xy, u32(id.z) * 2048u + u32(id.w) * 8u + copy);
        let cr = vec2<f32>(cos(3.0 * (r.w - 0.5)), sin(3.0 * (r.w - 0.5)));
        let d = own - anchor;
        // Nur um die Weite eines Büschels: weiter gestreut füllt es die Lücken zwischen den
        // Zweigen, und die Blätter schweben um die Krone.
        anchor += (r.xyz - 0.5) * vec3<f32>(0.115, 0.095, 0.115) * h.radius;
        own = anchor + vec3<f32>(d.x * cr.x + d.z * cr.y, d.y, d.z * cr.x - d.x * cr.y);
        m = vec3<f32>(m.x * cr.x + m.z * cr.y, m.y, m.z * cr.x - m.x * cr.y);
    }

    // Drei Formen je Art und Alter sähe man als Kopien: jeder zweite Baum ist gespiegelt, die
    // Krone verschieden breit und tief, der Stamm leicht geneigt. Fest am Ort, nicht an der Nummer: die wechselt mit jedem Setzen.
    var slant = vec2<f32>(0.0);
    if ((inst.extra & (PLANT_CLUMP | PLANT_GROUND)) == 0u) {
        let r = hash4(vec2<i32>(round(inst.pos.xz * 512.0)), 257u);
        let wide = mix(0.84, 1.16, r.y);
        let shape = vec2<f32>(wide, (2.0 - wide) * select(-1.0, 1.0, r.x > 0.5));
        own = vec3<f32>(own.x * shape.x, own.y, own.z * shape.y);
        anchor = vec3<f32>(anchor.x * shape.x, anchor.y, anchor.z * shape.y);
        m = normalize(vec3<f32>(m.x / shape.x, m.y, m.z / shape.y));
        slant = (r.zw - 0.5) * 0.16;
        // Kiefern an der Küste stehen im Wind: Stamm und Schirm neigen sich mit ihm, nach oben mehr.
        let species = mesh / (FLORA_STAGES * FLORA_VARIANTS);
        if (species == SP_PINE || species == SP_MOUNTAINPINE) {
            slant += WIND_DIR * 0.42 * (1.0 - smoothstep(0.8, 3.2, inst.pos.y - frame.grid.w));
        }
    }

    // Element: unter dem Laub-Anteil f volle Größe (Fläche ausgeglichen), darüber 0,
    // dazwischen stetig; beim Stufenwechsel zusätzlich nach Gewicht.
    var s = sqrt(weight);
    if (leaf) {
        s *= clamp((f * 1.08 - in.anchor_rank.w) / 0.08, 0.0, 1.0);
        if (!clump) { s /= sqrt(f); }
    } else {
        s = select(0.0, 1.0, weight >= 0.5);
        if ((inst.extra & PLANT_SPLIT) != 0u) {
            s = select(1.0, 0.0, (inst.extra & PLANT_LEAF_COPY) != 0u);
        }
    }
    if (leaf && !clump && (inst.extra & PLANT_GROUND) == 0u && !own_view()) {
        // Dicht vor der Kamera reicht auch die feinste Teilung nicht: die Blätter werden kleiner,
        // zwischen den Büscheln öffnen sich Durchblicke.
        s *= mix(1.0, 0.70, smoothstep(420.0, 1100.0, inst.size * h.top * veg_pixels(distance(frame.camera_pos.xyz, inst.pos))));
    }
    var local = select(own * s, anchor + (own - anchor) * s, leaf);

    let cs = unpack2x16snorm(inst.rot) * 2.0;
    if (leaf && !clump && (inst.extra & PLANT_GROUND) == 0u && !own_view() && sw(SW_VEG_LEAF_FACE) > 0.0) {
        // Blattkarten drehen sich ein Stück zur Kamera, wie die Spindeln der Wiese: keine steht mehr
        // als Strich auf der Kante, die Krone schließt sich und behält einen weichen Umriss. Weil jede mehr
        // Fläche zeigt, darf sie kleiner sein. Die Normale bleibt: am Licht ändert sich nichts.
        let eye = frame.camera_pos.xyz - inst.pos;
        let to_eye = normalize(vec3<f32>(eye.x * cs.x - eye.z * cs.y, eye.y * dot(cs, cs), eye.x * cs.y + eye.z * cs.x));
        let d = local - anchor;
        let flat_ = d - to_eye * (dot(d, to_eye) * sw(SW_VEG_LEAF_FACE));
        local = anchor + flat_ * (length(d) * (1.0 - 0.24 * sw(SW_VEG_LEAF_FACE)) / max(length(flat_), 1e-5));
    }
    var offset = vec3<f32>(local.x * cs.x + local.z * cs.y, local.y, local.z * cs.x - local.x * cs.y);
    offset += vec3<f32>(slant.x, 0.0, slant.y) * local.y;
    if ((inst.extra & (PLANT_CLUMP | PLANT_GROUND)) != 0u) {
        // Breite Körper folgen dem Hang.
        offset.y += dot(unpack_lean(inst.extra), offset.xz);
    }
    var world = inst.pos + inst.size * offset;
    let tint = unpack4x8unorm(inst.tint);
    let ground = (inst.extra & PLANT_GROUND) != 0u;
    // Bäume bringen die Biegelinie mit, Halme nur ihre Höhe. Holz zittert nicht.
    let bend = select(in.normal_wind.z, in.normal_wind.z * in.normal_wind.z, ground);
    let reach = h.wind * vec4<f32>(inst.size, 1.0, select(0.0, inst.size, leaf), 1.0);
    let phase = in.normal_wind.w + f32(inst.mesh >> 24u) / 256.0;
    let air = unpack4x8unorm(inst.air);
    let moved = sway(inst.lean.x, air.y, bend, phase, reach, frame.time.x);
    let moved_before = sway(inst.lean.y, air.y, bend, phase, reach, frame.time.x - frame.time.y);
    world += moved;

    var albedo = in.color_leaf.rgb * in.color_leaf.rgb;
    var ao = in.position_ao.w;
    let px = inst.size * h.top * veg_pixels(distance(frame.camera_pos.xyz, inst.pos));
    if (leaf && !clump && !ground) {
        // Volumen statt Blattflitter: die Blattnormale neigt sich zur Hüllnormale
        // der Krone, je kleiner der Baum im Bild, desto stärker.
        let center = vec3<f32>(0.0, mix(h.base, h.top, 0.42), 0.0);
        let radii = vec3<f32>(h.radius, 0.55 * (h.top - h.base), h.radius) + 0.02;
        let volume = normalize((anchor - center) / (radii * radii) + vec3<f32>(0.0, 0.35, 0.0));
        m = normalize(mix(volume, m, mix(0.12, 0.60, smoothstep(70.0, 420.0, px))));
        // Nah wölbt sich jedes Blatt: die Normale kippt zum Rand hin nach außen, sonst
        // steht es als eine gleichmäßig helle Fläche da.
        let to_edge = own - anchor;
        let bow = 0.28 * smoothstep(24.0, 60.0, px) + 0.27 * smoothstep(90.0, 260.0, px);
        m = normalize(m + to_edge * (bow / max(length(to_edge), 1e-4)));
        // Ebenso die Farbe: fern zählt der Baum, nicht das Blatt. Hell oben, dunkel unten.
        let far = 1.0 - smoothstep(60.0, 320.0, px);
        albedo = mix(albedo, h.albedo.rgb, far * 0.80);
        // Jede Karte behält einen eigenen Ton, sonst verschmilzt ein Kronenteil zu EINEM
        // Blatt. Unter ~20 Pixeln zählt wieder die ganze Krone.
        albedo *= 1.0 + (fract(in.anchor_rank.w * 7.31) - 0.5) * mix(0.20, 0.46, smoothstep(120.0, 360.0, px)) * smoothstep(16.0, 40.0, px);
        let up = clamp((anchor.y - h.base) / max(h.top - h.base, 1e-3), 0.0, 1.0);
        // Krone als Körper: die Kuppel frei, Flanken und Bauch dunkel. So trennt sich
        // im geschlossenen Dach jede Krone von der nächsten.
        ao = mix(ao, BELLY_SKY + (1.0 - BELLY_SKY) * smoothstep(0.15, 1.05, 0.55 * volume.y + 0.60 * up), far * 0.85);
        // `ao` zählt über den ganzen Himmel. Die Hälfte, die eine Flanke gar nicht ansieht,
        // zieht im Licht-Pass schon ihre Normale ab: hier bleibt nur die Verdeckung.
        ao = min(ao / (0.5 + 0.5 * max(m.y, 0.0)), 1.0);
    }
    if (ground) {
        // Fern zählt der Rasen, nicht das Blatt: Licht und Farbe des Bodens, sonst
        // liegen die Büschel als dunkles Konfetti auf der Wiese.
        let far = 1.0 - smoothstep(5.0, 24.0, px);
        if ((inst.extra & PLANT_OWN_COLOR) != 0u) {
            if (h.wind.x <= 0.0) {
                albedo *= tint.rgb * 2.0;
            } else {
                // Schilf: vom Mesh nur Hell und Dunkel, sonst färben seine rötlichen Rispen fern
                // die ganze Fläche. Fuß grün, ab etwa 20 Einheiten der Ton der Wiese.
                let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
                let shade = clamp(dot(albedo, luma) / max(dot(h.albedo.rgb, luma), 1e-3), 0.55, 1.45);
                let tip = tint.rgb * tint.rgb;
                albedo = mix(tip * vec3<f32>(0.42, 0.62, 0.42), tip, smoothstep(0.1, 0.8, in.normal_wind.z)) * shade;
                albedo = mix(albedo, meadow_tone(0.55), smoothstep(0.35, 0.95, far));
            }
        } else {
            // Am Fuß und mit der Entfernung geht der Bewuchs in die Bodenfarbe über.
            // Laub der Bibliothek ist gelber und heller als der Boden der Insel; Blüten bleiben.
            let green = smoothstep(0.0, 0.03, in.color_leaf.g - max(in.color_leaf.r, in.color_leaf.b));
            let blend = mix(0.60, 0.20, in.normal_wind.z) * mix(0.5, 1.0, green);
            albedo = mix(albedo, tint.rgb * tint.rgb, clamp(blend + far * 0.65, 0.0, 0.92));
            albedo *= mix(vec3<f32>(0.62, 0.68, 0.74), vec3<f32>(0.62, 0.80, 0.80), green);
        }
        m = normalize(m * (1.0 - 0.8 * far) + vec3<f32>(0.0, 0.6 + far, 0.0));
        ao = mix(ao, 1.0, 0.85 * far);
    } else if (!leaf) {
        // Rinde fern: grau und dunkel, sonst blitzen Kiefernstämme orange durchs Dach.
        let far = 1.0 - smoothstep(60.0, 260.0, px);
        albedo = mix(albedo, vec3<f32>(dot(albedo, vec3<f32>(0.33))) * vec3<f32>(0.50, 0.45, 0.39), 0.55 + far * 0.38);
    } else if (clump) {
        albedo *= tint.rgb * tint.rgb;   // Farbe der Art, Wurzel-kodiert (clump_tint)
    } else if (leaf) {
        albedo *= tint.rgb * 2.0;
    }

    // Die Front dreht Blätter auf ihre helle Unterseite: Weide, Pappel und Esche blitzen,
    // Nadelholz kaum. Welche Blätter drehen, bleibt gleich, sonst flimmerte es.
    var sheen = 0.0;
    if (leaf) {
        if (ground) {
            // Dieselbe Aufhellung wie auf der Wiese dahinter, sonst springt die Übergabe. Über
            // die Halmhöhe verteilt, im Mittel gleich viel.
            if (h.center.w > 0.0) {
                sheen = air.x * (0.6 + 0.8 * clamp(in.normal_wind.z, 0.0, 1.0));
                albedo = meadow_laid(albedo, sheen);
            }
        } else {
            // Blattweise und maßvoll: im Mittel wird eine Weide oder Pappel in der Böe rund ein
            // Viertel heller und etwas kühler, eine Eiche halb so viel, Nadelholz kaum.
            let axis = vec2<f32>(anchor.x * cs.x + anchor.z * cs.y, anchor.z * cs.x - anchor.x * cs.y)
                / max(h.radius * length(cs), 1e-3);
            let up = clamp((anchor.y - h.base) / max(h.top - h.base, 1e-3), 0.0, 1.0);
            sheen = h.center.w * clamp(leaf_turn(air.x, axis, up, in.anchor_rank.w, h.wind.w, phase,
                smoothstep(16.0, 45.0, px)), 0.0, 1.0);
            let light = dot(albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
            albedo = mix(albedo, UNDERSIDE * light, sheen);
        }
    }

    var o: VsOut;
    o.normal = normalize(normalize(vec3<f32>(m.x * cs.x + m.z * cs.y, m.y * length(cs), m.z * cs.x - m.x * cs.y))
        + vec3<f32>(WIND_DIR.x, 0.0, WIND_DIR.y) * sheen * select(0.35, 0.0, ground));
    o.pos = veg_view_proj() * vec4<f32>(world, 1.0);
    ao = mix(1.0, ao, sw(SW_VEG_AO));
    // Himmelslicht dämpft der Licht-Pass (`surface_ao`); in die Albedo nur zum Vergleich.
    o.color_ao = vec4<f32>(albedo * select(1.0, ao, sw_on(SW_VEG_AO_BAKED)), ao);
    // Weg seit dem Vorbild: Wind, Boden, Wachsen.
    let shift = unpack_moved(inst.copy);
    let way = moved - moved_before + vec3<f32>(0.0, shift.x, 0.0) + inst.size * (1.0 - shift.y) * offset;
    o.motion = motion_between(world, world - way);
    o.id = (inst.extra >> 24u) | (mesh << 8u) | select(0u, 1u << 24u, leaf) | select(0u, 2u << 24u, ground)
        | select(0u, 4u << 24u, sheen > select(0.08, 0.30, ground));
    return o;
}

@fragment
fn fs_main(in: VsOut) -> GBufferOut {
    let albedo = clamp(in.color_ao.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    var s = geo_surface(vec3<f32>(0.0), in.normal, albedo, 0.75, CLASS_VEGETATION);
    s.flags = in.id >> 24u;
    s.instance = (u32(round(clamp(in.color_ao.a, 0.0, 1.0) * 255.0)) << 16u) | (in.id & 255u);
    if (sw_on(SW_VEG_DEBUG)) {
        s.albedo = debug_color((in.id >> 8u) & 255u);
    }
    var o = gbuffer_pack(s);
    o.motion = in.motion;
    return o;
}

// Falschfarben: 1 Art, 2 Alter (Stufe); Bestands-Körper magenta.
fn debug_color(mesh: u32) -> vec3<f32> {
    let species = mesh / (FLORA_STAGES * FLORA_VARIANTS);
    let stage = (mesh / FLORA_VARIANTS) % FLORA_STAGES;
    if (mesh >= MESH_CLUMP) { return vec3<f32>(1.0, 0.0, 1.0); }
    if (sw(SW_VEG_DEBUG) > 1.5) {
        if (mesh >= MESH_GROUND) { return vec3<f32>(0.3); }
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
        case SP_OAK: { return vec3<f32>(0.40, 0.45, 0.00); }
        case SP_ASH: { return vec3<f32>(0.45, 0.85, 0.60); }
        case SP_SNAG: { return vec3<f32>(0.9, 0.0, 0.0); }
        default: { return vec3<f32>(0.6, 0.5, 0.3); }
    }
}
