//! Was das Wasser mitführt: Fracht (Schwebstoff), Gletschermilch, Huminstoffe.
//! Jede Zelle gibt ihrem Abfluss einen Anteil mit, der D8-Baum summiert ihn
//! stromab, Seen klären. Ergebnis je Zelle: Konzentration 0…1.

use super::{Input, smoothstep};
use crate::{DType, Scene};

/// Fracht, Gletschermilch, Huminstoffe.
pub type Tint = [f32; 3];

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
        let land = |k: usize| input.h[k] > input.sea;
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
        let mut open = vec![0u32; n * n];
        for r in (0..n * n).filter_map(next) {
            open[r] += 1;
        }
        let mut ready: Vec<usize> = (0..n * n).filter(|&k| open[k] == 0).collect();
        while let Some(k) = ready.pop() {
            let Some(r) = next(k) else { continue };
            // Im See sinkt die Fracht ab, das feine Gesteinsmehl kaum.
            let lake = input.standing(k) > 0.05;
            let keep = if lake { [1.0, 0.80, 0.97, 0.999] } else { [1.0, 0.997, 0.9997, 0.999] };
            for c in 0..4 {
                load[r][c] += load[k][c] * keep[c];
            }
            open[r] -= 1;
            if open[r] == 0 {
                ready.push(r);
            }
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
        Quality((0..n * n).map(mean).collect())
    }

    /// An Zellkoordinaten; Extreme gedämpft, damit wenige Zellen nichts prägen.
    pub fn at(&self, input: &Input, x: f32, z: f32) -> Tint {
        let c = |v: f32| v.round().clamp(0.0, input.n as f32 - 1.0) as usize;
        let [sediment, glacial, humic] = self.0[c(z) * input.n + c(x)];
        [smoothstep(0.02, 0.65, sediment), smoothstep(0.02, 0.75, glacial), smoothstep(0.03, 0.55, humic)]
    }
}
