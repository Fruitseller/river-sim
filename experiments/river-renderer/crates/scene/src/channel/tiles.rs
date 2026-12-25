//! Kacheln der Strömungssimulation: nur wo Wasser fließt oder brandet. Rund
//! fünf Prozent der Welt, deshalb trägt EIN Gitter das ganze Flussnetz samt
//! Küstenstreifen in der Auflösung des gezeichneten Betts.

use crate::floodplain::par_map;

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
pub fn build(
    res: usize,
    river: &[bool],
    level: &[[f32; 2]],
    coast: impl Fn(usize, usize) -> f32 + Sync,
) -> Vec<SimTile> {
    let n = res / TILE;
    // Gesucht wird je Kachel für sich, nummeriert erst danach.
    let kinds = par_map(n * n, |k| {
        let (x, z) = (k % n, k / n);
        let flows = (0..TILE).any(|j| {
            let row = (z * TILE + j) * res + x * TILE;
            river[row..row + TILE].contains(&true)
        });
        let corner = |i: usize, j: usize| coast(x * TILE + i, z * TILE + j);
        let surf = [corner(0, 0), corner(TILE - 1, 0), corner(0, TILE - 1), corner(TILE - 1, TILE - 1)]
            .iter()
            .any(|d| COAST.contains(d));
        flows as u32 + 2 * surf as u32
    });
    let mut index = vec![NONE; n * n];
    let mut out = Vec::new();
    for (k, kind) in kinds.into_iter().enumerate().filter(|(_, kind)| *kind > 0) {
        let (x, z) = (k % n, k / n);
        index[k] = out.len() as u32;
        out.push(SimTile {
            x: x as u32,
            z: z as u32,
            near: [NONE; 4],
            kind,
            level: level[(z * res + x) * TILE + (res + 1) * TILE / 2][0],
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Parallel gesucht sind es dieselben Kacheln in derselben Reihenfolge wie Texel für Texel.
    #[test]
    fn the_tiles_come_in_the_order_of_the_rows() {
        const RES: usize = 256;
        let river: Vec<bool> = (0..RES * RES).map(|k| (k % RES).abs_diff(k / RES) < 9 || k == 40 * RES + 255).collect();
        let level: Vec<[f32; 2]> = (0..RES * RES).map(|k| [k as f32, 0.0]).collect();
        let coast = |i: usize, j: usize| 0.05 * (i as f32 - 200.0) + 0.01 * j as f32;
        let n = RES / TILE;
        let kind = |x: usize, z: usize| {
            let flows = (0..TILE * TILE).any(|k| river[(z * TILE + k / TILE) * RES + x * TILE + k % TILE]);
            let ends = [(0, 0), (TILE - 1, 0), (0, TILE - 1), (TILE - 1, TILE - 1)];
            let surf = ends.iter().any(|(i, j)| COAST.contains(&coast(x * TILE + i, z * TILE + j)));
            flows as u32 + 2 * surf as u32
        };
        let places: Vec<_> = (0..n * n).map(|k| (k % n, k / n)).filter(|&(x, z)| kind(x, z) > 0).collect();
        let number = |x: usize, z: usize| places.iter().position(|p| *p == (x, z)).map_or(NONE, |k| k as u32);
        let tiles = places.iter().map(|&(x, z)| SimTile {
            x: x as u32,
            z: z as u32,
            // Vor der ersten Spalte und Zeile steht `usize::MAX`, dort liegt keine.
            near: [number(x.wrapping_sub(1), z), number(x + 1, z), number(x, z.wrapping_sub(1)), number(x, z + 1)],
            kind: kind(x, z),
            level: level[(z * TILE + TILE / 2) * RES + x * TILE + TILE / 2][0],
        });
        let tiles: Vec<_> = tiles.collect();
        assert!((1..=3).all(|kind| tiles.iter().any(|t| t.kind == kind)));
        assert_eq!(build(RES, &river, &level, coast), tiles);
    }
}
