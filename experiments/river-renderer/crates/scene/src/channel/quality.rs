//! Was das Wasser mitführt: Fracht (Schwebstoff), Gletschermilch, Huminstoffe.
//! Jede Zelle gibt ihrem Abfluss einen Anteil mit, der D8-Baum summiert ihn
//! stromab, Seen klären. Ergebnis je Zelle: Konzentration 0…1.

use super::still::areas;
use super::{Input, smoothstep};
use crate::floodplain::par_map;
use crate::{DType, Scene};

/// Fracht, Gletschermilch, Huminstoffe.
pub type Tint = [f32; 3];

/// Was ein See je Zelle weitergibt: Abfluss und die drei Stoffe. Fracht sinkt ab, das feine Gesteinsmehl kaum.
const LAKE: [f32; 4] = [1.0, 0.80, 0.97, 0.999];

/// Konzentrationen auf dem Sim-Raster, abflussgewichtet über ±2 Zellen gemittelt:
/// neben der Rinne gilt damit der Wert des Flusses, nicht der des Hangs.
pub struct Quality(Vec<Tint>);

impl Quality {
    /// Klares Wasser überall, für Tests an Läufen.
    #[cfg(test)]
    pub fn clear(n: usize) -> Quality {
        Quality(vec![[0.0; 3]; n * n])
    }

    pub fn new(scene: &Scene, input: &Input) -> Quality {
        let n = input.n;
        let field = |name: &str, default: f32| -> Vec<f32> {
            scene
                .buffers
                .get(name)
                .and_then(|b| b.f32s().ok())
                .filter(|v| v.len() == n * n)
                .unwrap_or(vec![default; n * n])
        };
        if input.area.is_empty() || input.receiver.len() != n * n {
            return Quality(vec![[0.0; 3]; n * n]);
        }
        let (weight, ice, veg, erode) =
            (field("sim_flowWeight", 1.0), field("sim_ice", 0.0), field("sim_veg", 0.5), field("sim_lithErodeK", 1.0));
        let class = scene.buffers.get("sim_vegClass").filter(|b| b.dtype == DType::U8 && b.bytes.len() == n * n);
        // Auch eine vom Meer abgeschnittene Bucht: Ihr Grund liegt tiefer als das Meer, ihr Spiegel nicht.
        let land = |k: usize| input.h[k] > input.sea || input.filled[k] > input.sea + 1e-3;
        let mut load = vec![[0.0f32; 4]; n * n]; // Abfluss, dann die drei Stoffe
        for (k, l) in load.iter_mut().enumerate().filter(|(k, _)| land(*k)) {
            let (i, j) = (k % n, k / n);
            let at = |i: usize, j: usize| input.h[j.min(n - 1) * n + i.min(n - 1)];
            let gx = at(i + 2, j) - at(i.saturating_sub(2), j);
            let gz = at(i, j + 2) - at(i, j.saturating_sub(2));
            let slope = gx.hypot(gz) / (4.0 * input.cell);
            // Auwald gibt am meisten Huminstoffe ab, kahler Boden fast keine.
            let peat = match class.map_or(1, |c| c.bytes[k]) {
                3 => 1.6,
                2 => 1.0,
                1 => 0.35,
                _ => 0.05,
            };
            let q = weight[k].max(0.05);
            *l = [
                q,
                q * (slope / 1.5).min(1.5) * (1.0 - 0.8 * veg[k]) * erode[k],
                if ice[k] > 0.002 { q } else { 0.0 },
                q * veg[k] * (1.0 - slope / 0.35).max(0.0) * peat,
            ];
        }
        // Stromab in Empfänger-Reihenfolge (jede Zelle nach all ihren Zuflüssen).
        let next = |k: usize| usize::try_from(input.receiver[k]).ok().filter(|&r| r < n * n && r != k && land(k));
        let lake = |k: usize| land(k) && input.standing(k) > 0.05;
        let mut open = vec![0u32; n * n];
        for r in (0..n * n).filter_map(next) {
            open[r] += 1;
        }
        let mut ready: Vec<usize> = (0..n * n).filter(|&k| open[k] == 0).collect();
        while let Some(k) = ready.pop() {
            let Some(r) = next(k) else { continue };
            let keep = if lake(k) { LAKE } else { [1.0, 0.997, 0.9997, 0.999] };
            for c in 0..4 {
                load[r][c] += load[k][c] * keep[c];
            }
            open[r] -= 1;
            if open[r] == 0 {
                ready.push(r);
            }
        }
        // Ein See hat eine Farbe, die seines Abflusses: Sonst zeichnete jeder Weg des D8-Baums eine eckige Bahn durch ihn,
        // und am Überlauf stünde eine Kante.
        let mut own = vec![0; n * n];
        for (id, cells) in areas(n, lake).iter().enumerate() {
            cells.iter().for_each(|&k| own[k] = id + 1);
            let mut out = [0.0f32; 4];
            for &k in cells.iter().filter(|&&k| next(k).is_none_or(|r| own[r] != id + 1)) {
                (0..4).for_each(|c| out[c] += load[k][c] * LAKE[c]);
            }
            cells.iter().for_each(|&k| load[k] = out.map(|v| v / out[0] * load[k][0]));
        }
        let mean = |k: usize| {
            let (i, j) = (k % n, k / n);
            let mut sum = [0.0f32; 4];
            for b in j.saturating_sub(2)..(j + 3).min(n) {
                for a in i.saturating_sub(2)..(i + 3).min(n) {
                    for c in 0..4 {
                        sum[c] += load[b * n + a][c];
                    }
                }
            }
            [1, 2, 3].map(|c| (sum[c] / sum[0].max(1e-6)).clamp(0.0, 1.0))
        };
        Quality(par_map(n * n, mean))
    }

    /// An Zellkoordinaten; Extreme gedämpft, damit wenige Zellen nichts prägen.
    pub fn at(&self, input: &Input, x: f32, z: f32) -> Tint {
        let c = |v: f32| v.round().clamp(0.0, input.n as f32 - 1.0) as usize;
        let [sediment, glacial, humic] = self.0[c(z) * input.n + c(x)];
        [smoothstep(0.02, 0.65, sediment), smoothstep(0.02, 0.75, glacial), smoothstep(0.03, 0.55, humic)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eine vom Meer abgeschnittene Bucht, in die von oben ein steiler und darunter ein flacher Hang entwässert: Sie hat
    /// EINE Farbe, obwohl jeder Weg durch sie andere Stoffe bringt, und der Fluss, der sie verlässt, hat dieselbe.
    #[test]
    fn a_cut_off_bay_has_one_colour_and_so_has_its_outflow() {
        const N: usize = 32;
        const SEA: f32 = 3.6;
        const OUT: usize = N / 2;
        let cells = || (0..N * N).map(|k| (k % N, k / N));
        let bay = |i: usize| (12..20).contains(&i);
        let hill = |i: usize, j: usize| SEA + 1.0 + (12 - i) as f32 * if j < OUT { 0.2 } else { 0.01 };
        let ground = |(i, j): (usize, usize)| {
            if bay(i) {
                SEA - 0.1
            } else if i < 12 {
                hill(i, j)
            } else {
                SEA + 0.3
            }
        };
        let h: Vec<f32> = cells().map(ground).collect();
        // Nach rechts, an der letzten Spalte der Bucht zu ihrem einen Überlauf.
        let next = |(i, j): (usize, usize)| match i {
            19 if j != OUT => (if j < OUT { j + 1 } else { j - 1 }) * N + i,
            _ => j * N + i + 1,
        };
        let input = Input {
            n: N,
            cell: 0.15,
            origin: [0.0; 2],
            sea: SEA,
            filled: cells().zip(&h).map(|((i, _), &h)| if bay(i) { SEA + 0.5 } else { h }).collect(),
            h,
            ice: vec![0.0; N * N],
            floodplain: vec![false; N * N],
            area: vec![1.0; N * N],
            receiver: cells().map(|(i, j)| if i + 1 < N { next((i, j)) as i32 } else { -1 }).collect(),
            disturb: Vec::new(),
        };
        // Ihre Felder passen nicht zu diesem Raster, also gilt überall derselbe Bewuchs.
        let quality = Quality::new(&crate::synth::with_delta(64), &input);
        let at = |i: usize, j: usize| quality.0[j * N + i];
        let off = |a: Tint, b: Tint| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(at(4, 4)[0] > at(4, 24)[0] + 0.3, "die Hänge unterscheiden sich nicht");
        let first = at(16, OUT);
        assert!(first[0] > 0.01, "die Bucht bleibt klar: {first:?}");
        for (i, j) in cells().filter(|&(i, _)| (14..18).contains(&i)) {
            assert!(off(at(i, j), first) < 1e-4, "Zelle {i}, {j}: {:?} statt {first:?}", at(i, j));
        }
        let below = at(23, OUT);
        assert!(
            off(below, first) < 0.2 * first[0],
            "der Abfluss {below:?} hat eine andere Farbe als die Bucht {first:?}"
        );
    }
}
