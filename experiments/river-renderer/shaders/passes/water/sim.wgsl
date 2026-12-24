// Löser: Saint-Venant, zweite Ordnung in Raum (begrenzte Rekonstruktion von
// Spiegel und Geschwindigkeit) und Zeit (Heun), HLLC-Fluss, hydrostatische
// Rekonstruktion nach Audusse u. a. 2004: ruhendes Wasser bleibt über jedem Bett
// ruhig, trockene Zellen bleiben trocken.
#import "common/surface.wgsl"
#import "common/channel.wgsl"
#import "passes/water/sim_common.wgsl"

@group(3) @binding(0) var<storage, read> tiles: array<SimTile>;
@group(3) @binding(1) var<storage, read_write> ground: array<Ground>;
@group(3) @binding(2) var<storage, read_write> state_a: array<vec4<f32>>;  // h, hu, hv, –
@group(3) @binding(3) var<storage, read_write> state_b: array<vec4<f32>>;
@group(3) @binding(4) var<storage, read_write> clock: array<f32>;          // Sekunden
@group(3) @binding(5) var quality_field: texture_2d<f32>;                  // A Bindung
@group(3) @binding(6) var coast_field: texture_2d<f32>;                    // Abstand, Laufzeit
@group(3) @binding(7) var<storage, read> active_tiles: array<u32>;         // Nummern der Kacheln dieses Bilds

const HALO: u32 = 2u;
const SPAN: u32 = 20u;

// Primitiv: Spiegel, Tiefe, Geschwindigkeit.
var<workgroup> prim: array<vec4<f32>, 400>;

fn slot(x: u32, y: u32) -> u32 {
    return y * SPAN + x;
}

fn cell_world(t: SimTile, l: vec2<u32>) -> vec2<f32> {
    let texel = vec2<f32>(vec2<u32>(t.x, t.z) * TILE + l) + 0.5;
    return frame.field_rect.xy + texel / f32(textureDimensions(water_level_field).x) * frame.field_rect.w;
}

// --- Boden und Ziel -----------------------------------------------------------

@compute @workgroup_size(16, 16)
fn cs_ground(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) l: vec3<u32>) {
    let tile = active_tiles[group.x];
    let t = tiles[tile];
    let xz = cell_world(t, l.xy);
    let c = channel_at(xz);
    let f = flow_at(xz);
    let coast = textureSampleLevel(coast_field, samp_linear, sim_uv(xz), 0.0).r;
    var g: Ground;
    g.bed = surface_height(xz);
    g.level = c.level;
    g.flow = f.xy;
    g.foam = f.z;
    let at_sea = smoothstep(0.06, 0.02, abs(c.level - frame.grid.w)) * smoothstep(-0.5, -0.05, coast);
    g.sea = at_sea;
    g.bed = max(g.bed, frame.grid.w - SEA_DEPTH_CAP);
    // Reibung aus dem Gleichgewicht g·h·S = c·u² des analytischen Felds.
    let e = 0.055;
    let grad = vec2<f32>(
        water_level_at(xz + vec2<f32>(e, 0.0)) - water_level_at(xz - vec2<f32>(e, 0.0)),
        water_level_at(xz + vec2<f32>(0.0, e)) - water_level_at(xz - vec2<f32>(0.0, e))) / (2.0 * e);
    let speed = length(f.xy);
    let fall = max(-dot(grad, f.xy / max(speed, 1e-3)), 0.0);
    let depth = clamp(c.depth, 0.02, 0.4);
    g.drag = mix(clamp(GRAVITY * depth * fall / max(speed * speed, 0.01), 0.015, 2.0), 0.012, at_sea);
    let hold = textureSampleLevel(quality_field, samp_linear, sim_uv(xz), 0.0).a;
    g.hold = max(hold * (1.0 - at_sea), smoothstep(1.55, 2.05, coast));
    let k = tile * CELLS + l.y * TILE + l.x;
    ground[k] = g;
    let h = max(g.level - g.bed, 0.0);
    state_a[k] = vec4<f32>(h, h * g.flow, 0.0);
    state_b[k] = state_a[k];
}

// --- Dünung am Außenrand ------------------------------------------------------

fn lattice(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn soft_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = smoothstep(vec2<f32>(0.0), vec2<f32>(1.0), p - i);
    return mix(mix(lattice(i), lattice(i + vec2<f32>(1.0, 0.0)), f.x),
        mix(lattice(i + vec2<f32>(0.0, 1.0)), lattice(i + vec2<f32>(1.0, 1.0)), f.x), f.y);
}

// Auslenkung am Punkt mit Laufzeit `tau` zur Küste: konstante Phase t + τ läuft
// zum Strand. Zwei Perioden ergeben Sätze aus hohen und flachen Wellen.
fn swell(xz: vec2<f32>, tau: f32, t: f32) -> f32 {
    let bent = 0.55 * soft_noise(xz * 0.35) + 0.14 * soft_noise(xz * 1.3);
    let p = 6.2831853 * (t + tau + bent * 1.3);
    let sets = 0.55 + 0.45 * sin(p / 7.3 + 9.0 * soft_noise(xz * 0.16));
    return sw(SW_WATER_SWELL) * 0.040 * (0.75 * sin(p / 1.18) * sets + 0.35 * sin(p / 0.83 + 2.0));
}

// --- Fluss über eine Zellkante ------------------------------------------------

// Zustände links/rechts: x Tiefe, y Tempo quer zur Kante, z längs.
fn hllc(l: vec3<f32>, r: vec3<f32>) -> vec3<f32> {
    if (l.x < DRY && r.x < DRY) {
        return vec3<f32>(0.0);
    }
    let cl = sqrt(GRAVITY * l.x);
    let cr = sqrt(GRAVITY * r.x);
    // Bei kleiner Froude-Zahl dämpft der Riemann-Löser Wirbel weg; der
    // Geschwindigkeitssprung geht dort nur anteilig ein (Rieper 2011).
    let low = clamp(max(abs(l.y), abs(r.y)) / max(min(cl, cr), 1e-4), 0.12, 1.0);
    let mid = 0.5 * (l.y + r.y);
    let ul = mix(mid, l.y, low);
    let ur = mix(mid, r.y, low);
    let us = 0.5 * (ul + ur) + cl - cr;
    let cs = max(0.5 * (cl + cr) + 0.25 * (ul - ur), 0.0);
    var sl = min(ul - cl, us - cs);
    var sr = max(ur + cr, us + cs);
    if (l.x < DRY) { sl = ur - 2.0 * cr; }
    if (r.x < DRY) { sr = ul + 2.0 * cl; }
    let fl = vec2<f32>(l.x * ul, l.x * ul * ul + 0.5 * GRAVITY * l.x * l.x);
    let fr = vec2<f32>(r.x * ur, r.x * ur * ur + 0.5 * GRAVITY * r.x * r.x);
    var f: vec2<f32>;
    if (sl >= 0.0) {
        f = fl;
    } else if (sr <= 0.0) {
        f = fr;
    } else {
        f = (sr * fl - sl * fr + sl * sr * vec2<f32>(r.x - l.x, r.x * ur - l.x * ul)) / max(sr - sl, 1e-5);
    }
    return vec3<f32>(f, f.x * select(r.z, l.z, f.x > 0.0));
}

fn limited(a: vec4<f32>, b: vec4<f32>, c: vec4<f32>) -> vec4<f32> {
    // Monotonisiert-zentriert: scharf an Scherlinien, keine neuen Extrema.
    let l = b - a;
    let r = c - b;
    let m = min(abs(0.5 * (l + r)), 1.8 * min(abs(l), abs(r)));
    return select(vec4<f32>(0.0), sign(l) * m, l * r > vec4<f32>(0.0));
}

// Kante zwischen b und c mit Stützstellen a b c d. Liefert Fluss und die
// Druckkorrekturen für die Zelle links und rechts.
struct Face {
    flux: vec3<f32>,
    left: f32,
    right: f32,
    z_left: f32,   // Bett der linken Zelle an der Kante
    z_right: f32,
    h_left: f32,
    h_right: f32,
}

fn face(a: vec4<f32>, b: vec4<f32>, c: vec4<f32>, d: vec4<f32>, along_x: bool) -> Face {
    var l = b + 0.5 * limited(a, b, c);
    var r = c - 0.5 * limited(b, c, d);
    l.y = max(l.y, 0.0);
    r.y = max(r.y, 0.0);
    let zl = l.x - l.y;
    let zr = r.x - r.y;
    let z = max(zl, zr);
    let hl = max(l.x - z, 0.0);
    let hr = max(r.x - z, 0.0);
    let ul = select(l.wz, l.zw, along_x);
    let ur = select(r.wz, r.zw, along_x);
    var f: Face;
    f.flux = hllc(vec3<f32>(hl, ul), vec3<f32>(hr, ur));
    f.left = 0.5 * GRAVITY * (l.y * l.y - hl * hl);
    f.right = 0.5 * GRAVITY * (r.y * r.y - hr * hr);
    f.z_left = zl;
    f.z_right = zr;
    f.h_left = l.y;
    f.h_right = r.y;
    return f;
}

// dU/dt der Zelle; `prim` muss geladen sein.
fn rate(l: vec2<u32>) -> vec3<f32> {
    let x = l.x + HALO;
    let y = l.y + HALO;
    let c = prim[slot(x, y)];
    let w = face(prim[slot(x - 2u, y)], prim[slot(x - 1u, y)], c, prim[slot(x + 1u, y)], true);
    let e = face(prim[slot(x - 1u, y)], c, prim[slot(x + 1u, y)], prim[slot(x + 2u, y)], true);
    let n = face(prim[slot(x, y - 2u)], prim[slot(x, y - 1u)], c, prim[slot(x, y + 1u)], false);
    let s = face(prim[slot(x, y - 1u)], c, prim[slot(x, y + 1u)], prim[slot(x, y + 2u)], false);
    let inv = f32(textureDimensions(water_level_field).x) / frame.field_rect.w;
    let bed_x = -0.5 * GRAVITY * (w.h_right + e.h_left) * (e.z_left - w.z_right);
    let bed_z = -0.5 * GRAVITY * (n.h_right + s.h_left) * (s.z_left - n.z_right);
    return inv * vec3<f32>(
        w.flux.x - e.flux.x + n.flux.x - s.flux.x,
        w.flux.y + w.right - e.flux.y - e.left + n.flux.z - s.flux.z + bed_x,
        w.flux.z - e.flux.z + n.flux.y + n.right - s.flux.y - s.left + bed_z);
}

// Reibung (implizit) und Bindung an das analytische Feld.
fn settle(u_in: vec3<f32>, g: Ground, xz: vec2<f32>, dt: f32) -> vec4<f32> {
    var u = u_in;
    u.x = max(u.x, 0.0);
    if (u.x < DRY) {
        u.y = 0.0;
        u.z = 0.0;
    }
    var v = speed_of(u.x, u.yz);
    v /= 1.0 + dt * g.drag * length(v) / max(u.x, 0.01);
    v *= min(1.0, 1.5 / max(length(v), 1e-4));
    var level = g.level;
    var flow = g.flow;
    // Lange Zeitkonstante im freien Lauf, kurze an Quellen und Rändern.
    var tight = mix(sw(SW_WATER_SIM_BIND), 7.0, g.hold);
    if (g.sea > 0.0) {
        if (g.hold > 0.0) {
            let uv = sim_uv(xz);
            let e = 1.5 / f32(textureDimensions(coast_field).x);
            let c = textureSampleLevel(coast_field, samp_linear, uv, 0.0).rg;
            let grad = vec2<f32>(
                textureSampleLevel(coast_field, samp_linear, uv + vec2<f32>(e, 0.0), 0.0).g - textureSampleLevel(coast_field, samp_linear, uv - vec2<f32>(e, 0.0), 0.0).g,
                textureSampleLevel(coast_field, samp_linear, uv + vec2<f32>(0.0, e), 0.0).g - textureSampleLevel(coast_field, samp_linear, uv - vec2<f32>(0.0, e), 0.0).g);
            // Die Dünung kommt mit dem Westwind der Sim: Luvküsten bekommen sie
            // ganz, im Lee bleibt, was um die Insel herumläuft.
            let seaward = normalize(grad + vec2<f32>(1e-6, 0.0));
            let exposed = mix(0.30, 1.0, smoothstep(-0.7, 0.6, dot(seaward, vec2<f32>(-0.94, -0.34))));
            // Um einen einzelnen Felsen liefe sie von allen Seiten auf ihn zu und stünde als Zielscheibe
            // da: Je enger sich die Linien gleichen Abstands krümmen, desto weniger. Übrig bleibt, was
            // vom offenen Meer hereinläuft.
            let wide = 1.6 / frame.field_rect.w;
            let around = textureSampleLevel(coast_field, samp_linear, uv + vec2<f32>(wide, 0.0), 0.0).r
                + textureSampleLevel(coast_field, samp_linear, uv - vec2<f32>(wide, 0.0), 0.0).r
                + textureSampleLevel(coast_field, samp_linear, uv + vec2<f32>(0.0, wide), 0.0).r
                + textureSampleLevel(coast_field, samp_linear, uv - vec2<f32>(0.0, wide), 0.0).r;
            let open_coast = 1.0 - 0.9 * smoothstep(0.16, 0.34, (around - 4.0 * c.x) / (1.6 * 1.6));
            let eta = swell(xz, c.y, clock[0]) * exposed * open_coast;
            let deep = max(g.level - g.bed, 0.02);
            level += eta;
            flow = -seaward * eta * sqrt(GRAVITY / deep);
        } else {
            tight = 0.02;
        }
    }
    let k = 1.0 - exp(-dt * tight);
    // Der Spiegel hängt fester als das Tempo: Kiesbänke sollen trocken bleiben.
    let k_level = 1.0 - exp(-dt * max(tight, select(6.0 * sw(SW_WATER_SIM_BIND), 0.0, g.sea > 0.0)));
    let want = max(level - g.bed, 0.0);
    var h = max(u.x + k_level * (want - u.x), 0.0);
    // Wo das Gelände deutlich über dem Spiegel liegt, versickert Übergelaufenes:
    // sonst füllten Wellen jede Senke hinter dem Strand.
    h *= exp(-dt * 6.0 * smoothstep(0.08, 0.30, g.bed - g.level));
    v += k * (flow - v);
    return vec4<f32>(h, select(vec2<f32>(0.0), v * h, h >= DRY), 0.0);
}

fn primitive(s: vec4<f32>, bed: f32) -> vec4<f32> {
    return vec4<f32>(s.x + bed, s.x, speed_of(s.x, s.yz));
}

// Zelle (x, y) relativ zur Kachel w, bis zwei Zellen über den Rand.
fn neighbor(w: u32, side: u32, x: u32, y: u32, own: u32) -> u32 {
    let n = tiles[w].near[side];
    return select(n * CELLS + y * TILE + x, own, n == NO_TILE);
}

@compute @workgroup_size(16, 16)
fn cs_stage1(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) l: vec3<u32>) {
    let tile = active_tiles[group.x];
    let k = tile * CELLS + l.y * TILE + l.x;
    let s = state_a[k];
    let own = primitive(s, ground[k].bed);
    prim[slot(l.x + HALO, l.y + HALO)] = own;
    if (l.x < HALO) {
        let m = neighbor(tile, 1u, l.x, l.y, k);
        prim[slot(l.x + TILE + HALO, l.y + HALO)] = primitive(state_a[m], ground[m].bed);
    }
    if (l.x >= TILE - HALO) {
        let m = neighbor(tile, 0u, l.x, l.y, k);
        prim[slot(l.x + HALO - TILE, l.y + HALO)] = primitive(state_a[m], ground[m].bed);
    }
    if (l.y < HALO) {
        let m = neighbor(tile, 3u, l.x, l.y, k);
        prim[slot(l.x + HALO, l.y + TILE + HALO)] = primitive(state_a[m], ground[m].bed);
    }
    if (l.y >= TILE - HALO) {
        let m = neighbor(tile, 2u, l.x, l.y, k);
        prim[slot(l.x + HALO, l.y + HALO - TILE)] = primitive(state_a[m], ground[m].bed);
    }
    workgroupBarrier();
    let change = DT * rate(l.xy);
    state_b[k] = vec4<f32>(max(s.x + change.x, 0.0), s.yz + change.yz, 0.0);
}

@compute @workgroup_size(16, 16)
fn cs_stage2(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) l: vec3<u32>) {
    let tile = active_tiles[group.x];
    let k = tile * CELLS + l.y * TILE + l.x;
    let s = state_b[k];
    prim[slot(l.x + HALO, l.y + HALO)] = primitive(s, ground[k].bed);
    if (l.x < HALO) {
        let m = neighbor(tile, 1u, l.x, l.y, k);
        prim[slot(l.x + TILE + HALO, l.y + HALO)] = primitive(state_b[m], ground[m].bed);
    }
    if (l.x >= TILE - HALO) {
        let m = neighbor(tile, 0u, l.x, l.y, k);
        prim[slot(l.x + HALO - TILE, l.y + HALO)] = primitive(state_b[m], ground[m].bed);
    }
    if (l.y < HALO) {
        let m = neighbor(tile, 3u, l.x, l.y, k);
        prim[slot(l.x + HALO, l.y + TILE + HALO)] = primitive(state_b[m], ground[m].bed);
    }
    if (l.y >= TILE - HALO) {
        let m = neighbor(tile, 2u, l.x, l.y, k);
        prim[slot(l.x + HALO, l.y + HALO - TILE)] = primitive(state_b[m], ground[m].bed);
    }
    workgroupBarrier();
    let half = 0.5 * (state_a[k].xyz + s.xyz + DT * rate(l.xy));
    state_a[k] = settle(half, ground[k], cell_world(tiles[tile], l.xy), DT);
}

@compute @workgroup_size(1)
fn cs_tick() {
    clock[0] += DT;
}
