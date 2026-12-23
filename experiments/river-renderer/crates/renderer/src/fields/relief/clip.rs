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

    /// Kleinstes Rechteck um beide.
    pub fn union(&self, o: &Rect) -> Rect {
        match (self.is_empty(), o.is_empty()) {
            (true, _) => *o,
            (_, true) => *self,
            _ => Rect::new([0, 1].map(|a| self.min[a].min(o.min[a])), [0, 1].map(|a| self.max[a].max(o.max[a]))),
        }
    }

    /// Lohnt es, beide als ein Gebiet zu backen? Das gemeinsame Rechteck ist höchstens doppelt so groß.
    pub fn near(&self, o: &Rect) -> bool {
        self.union(o).area() <= 2 * (self.area() + o.area())
    }

    /// Je Seite um `by` größer.
    pub fn grown(&self, by: i32) -> Rect {
        Rect::new(self.min.map(|v| v - by), self.max.map(|v| v + by))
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
    pub fn finer(&self) -> Rect {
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

/// So viele getrennte Gebiete hält eine Liste höchstens.
const APART: usize = 6;

/// Nimmt `r` in eine Liste getrennter Gebiete auf. Vereint wird, was nah beieinander liegt; ist die
/// Liste voll, was am wenigsten Fläche dazwischen mitnimmt.
pub fn gather(list: &mut Vec<Rect>, mut r: Rect) {
    while let Some(k) = (0..list.len()).min_by_key(|k| list[*k].union(&r).area() - list[*k].area() - r.area()) {
        if !list[k].near(&r) && list.len() < APART {
            break;
        }
        r = r.union(&list.swap_remove(k));
    }
    list.push(r);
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
/// Breite eines Wachstums-Schritts und die kleinste, auf die ein knappes Budget ihn drückt.
const STEP: i32 = 256;
pub const LEAST: i32 = 32;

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
    /// Form zur Schattierung von `part` (liegt in `shade`): dazu nur der Rand, den noch keine
    /// Schattierung gelesen hat. Neben `part` stünden sonst die Bankwerte der Form in der Albedo.
    pub fn with_rim(&self, part: &Rect) -> Rect {
        Rect::new(
            [0, 1].map(|a| if part.min[a] == self.shade.min[a] { self.form.min[a] } else { part.min[a] }),
            [0, 1].map(|a| if part.max[a] == self.shade.max[a] { self.form.max[a] } else { part.max[a] }),
        )
    }

    /// Die obersten `rows` Zeilen von `open` (liegt in `shade`) neu: Form und Schattierung. Die Form
    /// läuft `BORDER` Zeilen vor, denn die Schattierung liest sie dort. Diese Zeilen gehören noch zum
    /// Rest von `open`, bis dahin zeichnet sie die gröbere Stufe.
    pub fn slice(&self, open: &Rect, rows: i32) -> (Rect, Rect) {
        let upto = |z: i32| Rect::new(open.min, [open.max[0], z.min(open.max[1])]);
        let end = open.min[1] + rows;
        (self.with_rim(&upto(end + BORDER)), upto(end))
    }

    /// Ein Schritt auf `target` zu. `parent`: gültige Schattierung der gröberen
    /// Stufe (die Verdeckung baut darauf auf). `cost` schätzt ein Rechteck, `budget` in
    /// derselben Einheit wird verbraucht und höchstens um einen schmalsten Streifen überzogen.
    pub fn advance(
        &mut self,
        target: Rect,
        parent: Rect,
        n: i32,
        level: u32,
        budget: &mut f32,
        cost: impl Fn(&Rect) -> f32,
    ) -> Jobs {
        let world = Rect::new([0, 0], [n << level; 2]);
        let target = target.intersect(&parent.finer());
        let mut jobs = Jobs::default();
        let mut cur = self.form.intersect(&target);
        if cur.is_empty() && !target.is_empty() && *budget > 0.0 {
            cur = target;
            let c = [0, 1].map(|a| (target.min[a] + target.max[a]) / 2);
            let mut half = STEP / 2;
            while cost(&cur) > *budget && half >= LEAST {
                cur = Rect::new(c.map(|v| v - half), c.map(|v| v + half)).intersect(&target);
                half /= 2;
            }
            *budget -= cost(&cur);
            jobs.form.push(cur);
        }
        while cur != target && *budget > 0.0 && !cur.is_empty() {
            // Seite mit der größten Lücke zuerst.
            let gaps = [
                cur.min[0] - target.min[0],
                target.max[0] - cur.max[0],
                cur.min[1] - target.min[1],
                target.max[1] - cur.max[1],
            ];
            let side = (0..4).max_by_key(|&k| gaps[k]).expect("vier Seiten");
            let axis = side / 2;
            let strip = |step: i32| {
                let mut s = cur;
                if side % 2 == 0 {
                    s.max[axis] = cur.min[axis];
                    s.min[axis] = cur.min[axis] - step;
                } else {
                    s.min[axis] = cur.max[axis];
                    s.max[axis] = cur.max[axis] + step;
                }
                s
            };
            let mut step = gaps[side].min(STEP);
            while step > LEAST && cost(&strip(step)) > *budget {
                step = (step / 2).max(LEAST);
            }
            let strip = strip(step);
            for a in 0..2 {
                cur.min[a] = cur.min[a].min(strip.min[a]);
                cur.max[a] = cur.max[a].max(strip.max[a]);
            }
            *budget -= cost(&strip);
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

    /// Scheibe für Scheibe überarbeitet, sieht jede Schattierung nur Formen, die den Strich kennen.
    #[test]
    fn reworked_slices_leave_no_seam() {
        let w = Window { form: Rect::new([0, 0], [400, 400]), shade: Rect::new([8, 8], [392, 392]) };
        for open in [Rect::new([60, 50], [300, 250]), Rect::new([8, 8], [392, 392]), Rect::new([8, 200], [90, 392])] {
            let stale = w.with_rim(&open);
            let (mut known, mut left) = (vec![false; 400 * 400], open);
            let cells = |r: Rect| (r.min[1]..r.max[1]).flat_map(move |j| (r.min[0]..r.max[0]).map(move |i| [i, j]));
            let at = |c: [i32; 2]| (c[1] * 400 + c[0]) as usize;
            while !left.is_empty() {
                let (form, shade) = w.slice(&left, 40);
                cells(form).for_each(|c| known[at(c)] = true);
                let read = shade.grown(BORDER).intersect(&stale);
                assert!(cells(read).all(|c| known[at(c)]), "{shade:?} von {open:?} liest eine alte Form");
                left.min[1] = shade.max[1];
            }
            assert!(cells(stale).all(|c| known[at(c)]), "{open:?} blieb unvollständig");
        }
    }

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
        for (k, budget) in [(0, 200_000f32), (1, 600_000.0), (2, 5e6), (3, 100_000.0), (9, 90_000.0), (10, 9e6)] {
            let c = [1500.0 + 130.0 * k as f32, 1800.0 - 90.0 * k as f32];
            let mut b = budget;
            let jobs = w.advance(window(c, N, level), parent, N, level, &mut b, |r| r.area() as f32);
            assert!(b >= -(LEAST as f32 * N as f32), "überzogen um {}", -b);
            // Stichprobe auf einem festen Gitter genügt und bleibt schnell.
            let points = |r: &Rect| {
                let r = *r;
                (r.min[1]..r.max[1])
                    .filter(move |j| j % step == 0)
                    .flat_map(move |j| (r.min[0]..r.max[0]).filter(move |i| i % step == 0).map(move |i| (i, j)))
            };
            for r in &jobs.form {
                form.extend(points(r).map(|(i, j)| (slot(i, j), (i, j))));
            }
            for r in &jobs.shade {
                assert!(r.intersect(&w.form) == *r);
                shade.extend(points(r).map(|(i, j)| (slot(i, j), (i, j))));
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
    fn a_reworked_part_leaves_no_form_without_its_shade() {
        let w = Window { form: Rect::new([0, 0], [100, 100]), shade: Rect::new([8, 0], [92, 92]) };
        assert_eq!(w.with_rim(&Rect::new([20, 30], [40, 50])), Rect::new([20, 30], [40, 50]));
        // Am Rand des Fensters liegt außerhalb der Schattierung nur, was noch auf sie wartet.
        assert_eq!(w.with_rim(&Rect::new([8, 0], [92, 50])), Rect::new([0, 0], [100, 50]));
    }

    #[test]
    fn strokes_far_apart_stay_apart() {
        let dab = |x: i32, z: i32| Rect::new([x, z], [x + 20, z + 20]);
        let mut list = Vec::new();
        // Ein Strich schräg über die Karte ist ein Gebiet, einer weit weg ein zweites.
        (0..10).for_each(|k| gather(&mut list, dab(5 * k, 5 * k)));
        assert_eq!(list, [Rect::new([0, 0], [65, 65])]);
        gather(&mut list, dab(600, 600));
        assert_eq!(list.len(), 2);
        (0..40).for_each(|k| gather(&mut list, dab(97 * k % 700, 211 * k % 700)));
        assert!(list.len() <= APART);
        let kept = |r: Rect| list.iter().any(|l| l.intersect(&r) == r);
        assert!((0..40).all(|k| kept(dab(97 * k % 700, 211 * k % 700))) && kept(dab(600, 600)));
    }

    #[test]
    fn windows_stay_in_the_world() {
        assert_eq!(window([-50.0, 9999.0], N, 1), Rect::new([0, N], [N, 2 * N]));
    }
}
