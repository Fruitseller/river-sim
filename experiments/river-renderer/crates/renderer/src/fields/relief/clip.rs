//! Fensterlogik der Relief-Clipmap, ohne GPU: welche Texel je Stufe gültig sind
//! und welche Rechtecke als Nächstes zu backen sind.
//!
//! Jede Stufe liegt auf einem festen Ganzzahlgitter der Welt (Stufe k hat
//! `n · 2^k` Texel je Weltkante) und hält ein Fenster von höchstens `n`². Der Platz
//! im Speicher ist `I mod n`; gültig ist immer genau ein Rechteck, das Strip für Strip zum
//! Zielfenster wächst. Was fehlt, zeichnet die gröbere Stufe.

/// Halboffenes Rechteck auf dem Texelgitter einer Stufe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub min: [i32; 2],
    pub max: [i32; 2],
}

impl Rect {
    pub fn new(min: [i32; 2], max: [i32; 2]) -> Rect {
        Rect { min, max }
    }

    pub fn size(&self) -> [i32; 2] {
        [0, 1].map(|a| (self.max[a] - self.min[a]).max(0))
    }

    pub fn area(&self) -> i64 {
        let s = self.size();
        s[0] as i64 * s[1] as i64
    }

    pub fn is_empty(&self) -> bool {
        self.area() == 0
    }

    pub fn intersect(&self, o: &Rect) -> Rect {
        let r = Rect { min: [0, 1].map(|a| self.min[a].max(o.min[a])), max: [0, 1].map(|a| self.max[a].min(o.max[a])) };
        if r.is_empty() { Rect::default() } else { r }
    }

    /// Je Seite um `by` kleiner, außer am Rand der Welt (`world`).
    fn shrink(&self, by: i32, world: &Rect) -> Rect {
        let r = Rect {
            min: [0, 1].map(|a| if self.min[a] <= world.min[a] { self.min[a] } else { self.min[a] + by }),
            max: [0, 1].map(|a| if self.max[a] >= world.max[a] { self.max[a] } else { self.max[a] - by }),
        };
        if r.is_empty() { Rect::default() } else { r }
    }

    /// Doppelt so feines Gitter.
    fn finer(&self) -> Rect {
        Rect { min: self.min.map(|v| 2 * v), max: self.max.map(|v| 2 * v) }
    }

    /// `self` ohne `inner` (muss darin liegen), als höchstens vier Rechtecke.
    fn minus(&self, inner: &Rect) -> Vec<Rect> {
        if inner.is_empty() {
            return vec![*self];
        }
        let [x0, z0] = self.min;
        let [x1, z1] = self.max;
        let (a, b) = (inner.min, inner.max);
        [
            Rect::new([x0, z0], [x1, a[1]]),
            Rect::new([x0, b[1]], [x1, z1]),
            Rect::new([x0, a[1]], [a[0], b[1]]),
            Rect::new([b[0], a[1]], [x1, b[1]]),
        ]
        .into_iter()
        .filter(|r| !r.is_empty())
        .collect()
    }
}

/// Was von einer Stufe gerechnet ist. `form` (Verschiebung) reicht `BORDER`
/// Texel weiter als `shade`: Normale und Verdeckung lesen Nachbarn.
#[derive(Clone, Copy, Debug, Default)]
pub struct Window {
    pub form: Rect,
    pub shade: Rect,
}

/// Größte Reichweite von Normale und Verdeckung in Texeln (Gegenstück `REACH` in bake.wgsl).
pub const BORDER: i32 = 8;
/// Breite eines Wachstums-Schritts.
const STEP: i32 = 256;

/// Ein Rechen-Auftrag einer Stufe: erst alle Formen, dann alle Schattierungen.
#[derive(Default, Debug)]
pub struct Jobs {
    pub form: Vec<Rect>,
    pub shade: Vec<Rect>,
}

/// Fenster von `n`² Texeln um `center` (Texel), in die Welt geschoben und auf 32 gerastet.
pub fn window(center: [f32; 2], n: i32, level: u32) -> Rect {
    let side = n << level;
    let min = center.map(|c| ((c as i32 - n / 2).div_euclid(32) * 32).clamp(0, side - n));
    Rect::new(min, min.map(|v| v + n))
}

impl Window {
    /// Ein Schritt auf `target` zu. `parent`: gültige Schattierung der gröberen
    /// Stufe (die Verdeckung baut darauf auf). `budget` in Texeln, wird verbraucht.
    pub fn advance(&mut self, target: Rect, parent: Rect, n: i32, level: u32, budget: &mut i64) -> Jobs {
        let world = Rect::new([0, 0], [n << level; 2]);
        let target = target.intersect(&parent.finer());
        let mut jobs = Jobs::default();
        let mut cur = self.form.intersect(&target);
        if cur.is_empty() && !target.is_empty() && *budget > 0 {
            cur = if *budget >= target.area() {
                target
            } else {
                let c = [0, 1].map(|a| (target.min[a] + target.max[a]) / 2);
                Rect::new(c.map(|v| v - STEP / 2), c.map(|v| v + STEP / 2)).intersect(&target)
            };
            *budget -= cur.area();
            jobs.form.push(cur);
        }
        while cur != target && *budget > 0 && !cur.is_empty() {
            // Seite mit der größten Lücke zuerst.
            let gaps = [
                cur.min[0] - target.min[0],
                target.max[0] - cur.max[0],
                cur.min[1] - target.min[1],
                target.max[1] - cur.max[1],
            ];
            let side = (0..4).max_by_key(|&k| gaps[k]).expect("vier Seiten");
            let step = gaps[side].min(STEP);
            let axis = side / 2;
            let mut strip = cur;
            if side % 2 == 0 {
                strip.max[axis] = cur.min[axis];
                strip.min[axis] = cur.min[axis] - step;
                cur.min[axis] -= step;
            } else {
                strip.min[axis] = cur.max[axis];
                strip.max[axis] = cur.max[axis] + step;
                cur.max[axis] += step;
            }
            *budget -= strip.area();
            jobs.form.push(strip);
        }
        self.form = cur;
        let shade = cur.shrink(BORDER, &world);
        jobs.shade = shade.minus(&self.shade.intersect(&shade));
        self.shade = shade;
        jobs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const N: i32 = 1024;

    /// Fährt Fenster über die Welt und prüft den Speicher Texel für Texel: jeder
    /// gültige Platz trägt den Weltpunkt, für den er gehalten wird, und jede
    /// Schattierung sah beim Rechnen gültige Nachbarn.
    #[test]
    fn valid_texels_hold_their_world_point() {
        let level = 2;
        let world = Rect::new([0, 0], [N << level; 2]);
        let parent = Rect::new([0, 0], [N << (level - 1); 2]);
        let mut w = Window::default();
        let (mut form, mut shade) = (HashMap::new(), HashMap::new());
        let slot = |i: i32, j: i32| (i.rem_euclid(N), j.rem_euclid(N));
        let step = 37;
        for (k, budget) in [(0, 200_000i64), (1, 600_000), (2, 5_000_000), (3, 100_000), (9, 90_000), (10, 9_000_000)] {
            let c = [1500.0 + 130.0 * k as f32, 1800.0 - 90.0 * k as f32];
            let mut b = budget;
            let jobs = w.advance(window(c, N, level), parent, N, level, &mut b);
            // Stichprobe auf einem festen Gitter genügt und bleibt schnell.
            let points = |r: &Rect| {
                let r = *r;
                (r.min[1]..r.max[1])
                    .filter(move |j| j % step == 0)
                    .flat_map(move |j| (r.min[0]..r.max[0]).filter(move |i| i % step == 0).map(move |i| (i, j)))
            };
            for r in &jobs.form {
                points(r).for_each(|(i, j)| drop(form.insert(slot(i, j), (i, j))));
            }
            for r in &jobs.shade {
                assert!(r.intersect(&w.form) == *r);
                points(r).for_each(|(i, j)| drop(shade.insert(slot(i, j), (i, j))));
            }
            assert!(w.form.size()[0] <= N && w.form.size()[1] <= N);
            for (i, j) in points(&w.form) {
                assert_eq!(form.get(&slot(i, j)), Some(&(i, j)), "Form, Schritt {k}");
            }
            for (i, j) in points(&w.shade) {
                assert_eq!(shade.get(&slot(i, j)), Some(&(i, j)), "Schattierung, Schritt {k}");
            }
            let grown = w.shade.shrink(-BORDER, &world);
            assert!(w.shade.is_empty() || grown.intersect(&w.form) == grown, "Nachbarn fehlen");
        }
        let target = window([1500.0 + 1300.0, 1800.0 - 900.0], N, level);
        assert_eq!(w.form, target, "genug Budget: Ziel erreicht");
    }

    #[test]
    fn windows_stay_in_the_world() {
        assert_eq!(window([-50.0, 9999.0], N, 1), Rect::new([0, N], [N, 2 * N]));
    }
}
