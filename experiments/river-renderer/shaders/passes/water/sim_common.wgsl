// Flachwassersimulation auf Kacheln (Gegenstück scene/src/channel/tiles.rs und
// renderer/src/passes/water/sim.rs). Ein Gitter in der Auflösung des gezeichneten
// Betts, besetzt nur, wo Wasser fließt oder brandet.

const TILE: u32 = 16u;
const CELLS: u32 = 256u;
const NO_TILE: u32 = 0xffffffffu;
const GRAVITY: f32 = 2.2;      // Bildmaßstab, wie in scene/src/channel/station.rs
const DRY: f32 = 0.0015;       // darunter gilt eine Zelle als trocken
const DT: f32 = 1.0 / 180.0;   // Gegenstück `DT` in sim.rs
const SEA_DEPTH_CAP: f32 = 0.55;  // tieferes Meer rechnet mit dieser Tiefe (Zeitschritt)

struct SimTile {
    x: u32,
    z: u32,
    near: array<u32, 4>,   // −x, +x, −z, +z
    kind: u32,             // Bit 0 Fluss, Bit 1 Küste
    level: f32,
}

// Was am Ort feststeht (cs_ground): Bett und analytischer Zielzustand.
struct Ground {
    bed: f32,
    level: f32,     // Spiegel W des analytischen Felds
    drag: f32,      // so, dass die gleichförmige Strömung dessen Tempo hat
    hold: f32,      // Bindung an das analytische Feld 0…1
    flow: vec2<f32>,
    foam: f32,      // Weißwasser aus dem Gerinne
    sea: f32,       // 0 Fluss … 1 offenes Wasser vor der Küste
}

fn speed_of(h: f32, m: vec2<f32>) -> vec2<f32> {
    // Division ohne Ausreißer an der Wasserlinie.
    let e = 0.006;
    return m * (2.0 * h / (h * h + max(h * h, e * e)));
}
