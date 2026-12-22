// Kronenfeld `crown`: dieselben Pflanzen von oben, jede als Drehkörper ihrer
// Hülle. Der Tiefentest behält je Texel die höchste Krone.
//   r Kronenbasis, g Kronendach (Welteinheiten über dem Gelände DIESES Texels),
//   b Extinktion σ / CROWN_SIGMA_MAX, a Deckung. Mips: Mittel nach Deckung.
#import "passes/vegetation/veg.wgsl"

const CROWN_SIGMA_MAX: f32 = 40.0;   // 1/Welteinheit

@group(3) @binding(0) var<storage, read> plants: array<Plant>;
@group(3) @binding(1) var<storage, read> hulls: array<Hull>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) offset: vec2<f32>,                    // xz ab Stamm, Welt
    @location(1) @interpolate(flat) instance: u32,
    @location(2) @interpolate(flat) size: f32,
}

@vertex
fn vs_main(@builtin(vertex_index) k: u32, @builtin(instance_index) instance: u32) -> VsOut {
    let p = plants[instance];
    // Weltfest: echte Größe, ohne Kartensymbol der Kamera.
    let size = p.scale;
    let corner = vec2<f32>(f32((0x32u >> k) & 1u), f32((0x2cu >> k) & 1u)) * 2.0 - 1.0;
    var o: VsOut;
    if ((p.extra & (PLANT_CLUMP | PLANT_GROUND)) != 0u || settle_role(p.extra) == SETTLE_GONE) {
        // Bestands-Körper vertreten Bäume, die schon im Feld stehen; Kraut ist keine Krone, und das Feld gilt
        // für den neuen Stand.
        o.pos = vec4<f32>(0.0, 0.0, -1.0, 1.0);
        return o;
    }
    o.offset = corner * hulls[plant_mesh(p)].radius * plant_width(p) * size * 1.05;
    o.instance = instance;
    o.size = size;
    let uv = sim_uv(p.pos.xz + o.offset);
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.5, 1.0);
    return o;
}

struct FsOut {
    @location(0) crown: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fs_main(in: VsOut) -> FsOut {
    let p = plants[in.instance];
    let h = hulls[plant_mesh(p)];
    // Zurück in Mesh-Einheiten; höchstes und tiefstes Achtel, das so weit reicht.
    let r = length(in.offset) / max(in.size * plant_width(p), 1e-6);
    var lo = -1.0;
    var hi = -1.0;
    for (var i = 0u; i < 16u; i++) {
        let t = (f32(i) + 0.5) / 16.0;
        // Hülle umschließt ALLE Blätter; die Masse liegt etwas weiter innen.
        if (hull_radius(h, t) * 0.92 >= r) {
            if (lo < 0.0) { lo = f32(i) / 16.0; }
            hi = f32(i + 1u) / 16.0;
        }
    }
    if (lo < 0.0) {
        discard;
    }
    let ground = surface_height(p.pos.xz + in.offset);
    let y = p.pos.y - ground;
    let base = y + mix(h.base, h.top, lo) * in.size;
    let top = y + mix(h.base, h.top, hi) * in.size;
    var o: FsOut;
    o.crown = vec4<f32>(max(base, 0.0), max(top, 0.0), min(h.extinction / in.size / CROWN_SIGMA_MAX, 1.0), 1.0);
    o.depth = clamp(top / 4.0, 0.001, 1.0);
    return o;
}
