//! Kacheln der Strömungssimulation: nur wo Wasser fließt oder brandet. Rund
//! fünf Prozent der Welt, deshalb trägt EIN Gitter das ganze Flussnetz samt
//! Küstenstreifen in der Auflösung des gezeichneten Betts.

/// Zellen je Kachelkante, Gegenstück `TILE` in passes/water/sim.wgsl.
pub const TILE: usize = 16;
/// Kein Nachbar.
pub const NONE: u32 = u32::MAX;
/// Küstenstreifen: Abstand zur Küstenlinie in Welteinheiten (Land negativ).
const COAST: std::ops::Range<f32> = -0.30..2.3;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SimTile {
    /// Kachelkoordinate (Texel / `TILE`).
    pub x: u32,
    pub z: u32,
    /// Nummern der Nachbarn in −x, +x, −z, +z oder `NONE`.
    pub near: [u32; 4],
    /// 1 = enthält Fluss, 2 = enthält Küste, 3 = beides.
    pub kind: u32,
    /// Wasserspiegel in der Kachelmitte (Welt-Y), für den Test gegen das Blickfeld.
    pub level: f32,
}

/// `river` je Texel, `coast` liefert den Küstenabstand eines Texels.
pub fn build(res: usize, river: &[bool], level: &[[f32; 2]], coast: impl Fn(usize, usize) -> f32) -> Vec<SimTile> {
    let n = res / TILE;
    let mut index = vec![NONE; n * n];
    let mut out = Vec::new();
    for z in 0..n {
        for x in 0..n {
            let flows = (0..TILE).any(|j| {
                let row = (z * TILE + j) * res + x * TILE;
                river[row..row + TILE].contains(&true)
            });
            let corner = |i: usize, j: usize| coast(x * TILE + i, z * TILE + j);
            let surf = [corner(0, 0), corner(TILE - 1, 0), corner(0, TILE - 1), corner(TILE - 1, TILE - 1)]
                .iter()
                .any(|d| COAST.contains(d));
            let kind = flows as u32 + 2 * surf as u32;
            if kind > 0 {
                index[z * n + x] = out.len() as u32;
                out.push(SimTile {
                    x: x as u32,
                    z: z as u32,
                    near: [NONE; 4],
                    kind,
                    level: level[(z * res + x) * TILE + (res + 1) * TILE / 2][0],
                });
            }
        }
    }
    for t in &mut out {
        let (x, z) = (t.x as usize, t.z as usize);
        t.near = [
            if x > 0 { index[z * n + x - 1] } else { NONE },
            if x + 1 < n { index[z * n + x + 1] } else { NONE },
            if z > 0 { index[(z - 1) * n + x] } else { NONE },
            if z + 1 < n { index[(z + 1) * n + x] } else { NONE },
        ];
    }
    out
}
