//! Fast Marching (`|∇τ| = 1/c`) auf dem Sim-Raster: Abstände zu Küste und Seen,
//! Laufzeit der Wellen von der Küste seewärts.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// Zelle mit ihrem Wert; die Warteschlange gibt den kleinsten zuerst.
pub(super) struct Item(pub f32, pub u32);

impl PartialEq for Item {
    fn eq(&self, o: &Item) -> bool {
        self.0 == o.0
    }
}
impl Eq for Item {}
impl PartialOrd for Item {
    fn partial_cmp(&self, o: &Item) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Item {
    fn cmp(&self, o: &Item) -> Ordering {
        o.0.total_cmp(&self.0)
    }
}

/// Laufzeit ab `seeds` (Zelle, Startwert) mit Kosten je Zelle `cost`
/// (1/Geschwindigkeit; unendlich = gesperrt). Dazu je Zelle ihr Startpunkt.
pub fn march(n: usize, seeds: &[(usize, f32)], cost: impl Fn(usize) -> f32, max: f32) -> (Vec<f32>, Vec<u32>) {
    let mut t = vec![f32::INFINITY; n * n];
    let mut origin = vec![u32::MAX; n * n];
    let mut done = vec![false; n * n];
    let mut heap = BinaryHeap::new();
    for &(k, v) in seeds {
        if v < t[k] {
            t[k] = v;
            origin[k] = k as u32;
            heap.push(Item(v, k as u32));
        }
    }
    while let Some(Item(v, k)) = heap.pop() {
        let k = k as usize;
        if done[k] || v > max {
            continue;
        }
        done[k] = true;
        let (i, j) = (k % n, k / n);
        let near = [(i > 0, k.wrapping_sub(1)), (i + 1 < n, k + 1), (j > 0, k.wrapping_sub(n)), (j + 1 < n, k + n)];
        for (_, m) in near.into_iter().filter(|x| x.0) {
            let c = cost(m);
            if done[m] || !c.is_finite() {
                continue;
            }
            let (a, b) = (m % n, m / n);
            let at = |ok: bool, q: usize| if ok && done[q] { t[q] } else { f32::INFINITY };
            let x = at(a > 0, m.wrapping_sub(1)).min(at(a + 1 < n, (m + 1).min(n * n - 1)));
            let y = at(b > 0, m.wrapping_sub(n)).min(at(b + 1 < n, (m + n).min(n * n - 1)));
            let (lo, hi) = (x.min(y), x.max(y));
            // Zwei Nachbarn: quadratische Gleichung; sonst nur entlang einer Achse.
            let v = if hi - lo < c { 0.5 * (lo + hi + (2.0 * c * c - (hi - lo) * (hi - lo)).sqrt()) } else { lo + c };
            if v < t[m] {
                t[m] = v;
                origin[m] = origin[k];
                heap.push(Item(v, m as u32));
            }
        }
    }
    (t, origin)
}

/// Abstand (Zellen) zur Fläche `cells`, wie `march` mit all ihren Zellen als Start. Nur ihr Rand
/// geht durch die Warteschlange, das Innere (das halbe Raster ist Meer) wäre dort nur Last.
pub fn distance_to(n: usize, cells: &[usize], max: f32) -> Vec<f32> {
    let mut inside = vec![false; n * n];
    cells.iter().for_each(|&k| inside[k] = true);
    let rim = |k: &usize| {
        let (i, j) = (k % n, k / n);
        let near = [(i > 0, k.wrapping_sub(1)), (i + 1 < n, k + 1), (j > 0, k.wrapping_sub(n)), (j + 1 < n, k + n)];
        near.into_iter().any(|(there, m)| there && !inside[m])
    };
    let seeds: Vec<_> = cells.iter().copied().filter(rim).map(|k| (k, 0.0)).collect();
    let (mut t, _) = march(n, &seeds, |k| if inside[k] { f32::INFINITY } else { 1.0 }, max);
    cells.iter().for_each(|&k| t[k] = 0.0);
    t
}

/// Startwerte an der Nulllinie von `f` (in Zellen) für die Seite `side(f) > 0`:
/// Abstand zur linear interpolierten Kontur statt ganzer Zellen.
pub fn contour_seeds(n: usize, f: &[f32]) -> Vec<(usize, f32)> {
    let mut out = Vec::new();
    for k in 0..n * n {
        if f[k] <= 0.0 {
            continue;
        }
        let (i, j) = (k % n, k / n);
        let axis = |a: Option<usize>, b: Option<usize>| {
            [a, b]
                .into_iter()
                .flatten()
                .filter(|&m| f[m] <= 0.0)
                .map(|m| f[k] / (f[k] - f[m]))
                .fold(f32::INFINITY, f32::min)
        };
        let x = axis((i > 0).then(|| k - 1), (i + 1 < n).then(|| k + 1));
        let y = axis((j > 0).then(|| k - n), (j + 1 < n).then(|| k + n));
        let inv = 1.0 / (x * x).max(1e-6) + 1.0 / (y * y).max(1e-6);
        if x.is_finite() || y.is_finite() {
            out.push((k, inv.sqrt().recip()));
        }
    }
    out
}

/// Vorzeichenbehafteter Abstand zur Nulllinie von `f` in Zellen, positiv wo f > 0.
pub fn signed_distance(n: usize, f: &[f32], max: f32) -> Vec<f32> {
    let neg: Vec<f32> = f.iter().map(|v| -v).collect();
    let (a, b) = std::thread::scope(|scope| {
        let b = scope.spawn(|| {
            crate::step_back();
            march(n, &contour_seeds(n, &neg), |k| if f[k] <= 0.0 { 1.0 } else { f32::INFINITY }, max).0
        });
        let a = march(n, &contour_seeds(n, f), |k| if f[k] > 0.0 { 1.0 } else { f32::INFINITY }, max).0;
        (a, b.join().expect("Abstand"))
    });
    (0..n * n).map(|k| if f[k] > 0.0 { a[k].min(max) } else { -b[k].min(max) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rim_of_an_area_gives_the_same_distances() {
        let n = 60;
        let cells: Vec<usize> = (0..n * n)
            .filter(|k: &usize| (k % n).pow(2) + (k / n).pow(2) < 900 || (k % 17 == 3 && k / n > 40))
            .collect();
        let seeds: Vec<_> = cells.iter().map(|&k| (k, 0.0)).collect();
        for max in [6.0, 100.0] {
            assert_eq!(distance_to(n, &cells, max), march(n, &seeds, |_| 1.0, max).0);
        }
    }
}
