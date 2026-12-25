//! Der Weg des Zeigers, damit der Pinselring bei zwei Zwischenbildern gleichmäßig läuft.
//!
//! Alle drei Bilder einer Runde gehen kurz nacheinander zur GPU, erscheinen aber je einen Takt auseinander. Mit dem
//! jeweils neuesten Ort ist der Ring deshalb auf jedem Platz anders alt, bei gleichmäßiger Maus rückt er 17, 3 und
//! 5 ms Weg statt dreimal 8,3. Hier bekommt jedes Bild den Ort, an dem der Zeiger gleich lange vorher war: so lange, wie
//! er es auf dem ungünstigsten Platz ohnehin wäre. In die Zukunft rechnet niemand. Gibt es keinen neueren Ort, gilt der
//! letzte, eine ruhende Maus hat den Ring also genau unter sich.
//!
//! Zeiten in ns auf der Uhr von `renderer::shown::now`.

use std::collections::VecDeque;

use glam::Vec2;

/// Nach so langer Ruhe (ns) beginnt eine neue Bewegung. Auch eine langsame Maus meldet sich öfter.
const REST: f64 = 25e6;
/// So lange (ns) vor ihrem ersten Ort stand die Maus noch still, der Abstand zweier Meldungen.
const STEP: f64 = 8e6;
/// So weit (ns) zurück braucht niemand einen Ort.
const PAST: f64 = 200e6;
/// So viele Bilder zählen für das Alter, eine halbe Sekunde: Maus und Schirm laufen langsam gegeneinander.
const PICTURES: usize = 64;
/// Um so viel (ns) je Bild wird der Ort höchstens wieder jünger. Als Sprung wäre das ein Ruck.
const EASE: f64 = 0.15e6;

#[derive(Default)]
pub struct Trail {
    /// Wann der Zeiger wo war.
    marks: VecDeque<(f64, Vec2)>,
    /// Bilder seit dem jüngsten Ort: wann gezeichnet, und wie lange vor ihrem Erscheinen. Erst der nächste Ort sagt, ob
    /// die Maus da noch in Bewegung war.
    open: Vec<(f64, f64)>,
    /// Alter des neuesten Orts, wenn das Bild erscheint, für die letzten Bilder in Bewegung.
    ages: VecDeque<f64>,
    /// So alt (ns) ist der gezeigte Ort, wenn sein Bild erscheint.
    age: f64,
    /// Zeitpunkt des zuletzt gezeigten Orts. Der Ring läuft nie zurück.
    seen: f64,
}

impl Trail {
    /// Der Zeiger ist seit `at` bei `to`.
    pub fn add(&mut self, at: f64, to: Vec2) {
        let mut at = at;
        if let Some(&(last, from)) = self.marks.back() {
            at = at.max(last);
            if at - last > REST {
                self.open.clear();
                self.marks.push_back((at - STEP, from));
            } else {
                self.ages.extend(self.open.drain(..).map(|(now, until)| until + (now - last).max(0.0)));
                self.ages.drain(..self.ages.len().saturating_sub(PICTURES));
            }
        }
        self.marks.push_back((at, to));
        while self.marks.get(1).is_some_and(|m| m.0 < at - PAST) {
            self.marks.pop_front();
        }
    }

    /// Ort des Rings auf einem Bild, das bei `now` gezeichnet wird und `until` (ns) später erscheint. `None`: Von `cursor`,
    /// dem neuesten Ort, weiß hier niemand (Prüflauf).
    pub fn even(&mut self, now: f64, until: f64, cursor: Vec2) -> Option<Vec2> {
        let &(last, _) = self.marks.back().filter(|m| m.1 == cursor)?;
        if now - last < REST {
            self.open.push((now, until));
        }
        let worst = self.ages.iter().copied().fold(until, f64::max);
        self.age = worst.max(self.age - EASE);
        self.seen = self.seen.max(now + until - self.age);
        let next = self.marks.partition_point(|m| m.0 <= self.seen);
        Some(match (next.checked_sub(1).map(|k| self.marks[k]), self.marks.get(next)) {
            (Some((from, a)), Some(&(to, b))) => a.lerp(b, ((self.seen - from) / (to - from)) as f32),
            (None, Some(&(_, only))) | (Some((_, only)), None) => only,
            (None, None) => cursor,
        })
    }

    /// Dieses Bild zeigt `cursor`, den neuesten Ort. Rechnet das nächste wieder mit `even`, fällt es nicht dahinter
    /// zurück.
    pub fn newest(&mut self, cursor: Vec2) -> Vec2 {
        if let Some(&(last, _)) = self.marks.back() {
            self.seen = self.seen.max(last);
        }
        cursor
    }

    /// Hier schließt nichts an (andere Welt, Schnitt, Pause, Strich): Nur der neueste Ort gilt noch.
    pub fn cut(&mut self) {
        self.marks.drain(..self.marks.len().saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: f64 = 1e6;
    /// Takt eines Schirms mit 120 Hz (ms).
    const T: f64 = 1e3 / 120.0;
    /// So lange (ms) vor seinem Erscheinen wird jedes Bild einer Runde gezeichnet: das wartende echte, die zwei
    /// dazwischen. Gerechnet mit `Pace` bei 40 → 120.
    const UNTIL: [f64; 3] = [18.0, 9.0, 14.0];

    /// Schritte des Rings (ms Mausweg) von Bild zu Bild. Die Maus läuft gleichmäßig 1 Pixel je ms, meldet sich alle
    /// `every` ms und hält bei `stop`. Dazu die Schritte mit dem jeweils neuesten Ort.
    fn steps(every: f64, stop: f64) -> [Vec<f64>; 2] {
        let mut trail = Trail::default();
        let mut events = (0..).map(|k| 0.37 + k as f64 * every).take_while(|t| *t <= stop).peekable();
        let mut newest = Vec2::ZERO;
        let mut seen = [Vec::new(), Vec::new()];
        for k in 0..360 {
            let until = UNTIL[k % 3];
            let now = 30.0 + k as f64 * T - until;
            while let Some(t) = events.next_if(|t| *t <= now) {
                newest = Vec2::new(t as f32, 0.0);
                trail.add(t * MS, newest);
            }
            let ring = trail.even(now * MS, until * MS, newest).unwrap_or(newest);
            assert!(ring.x <= newest.x, "in die Zukunft");
            seen[0].push(ring.x as f64);
            seen[1].push(newest.x as f64);
        }
        seen.map(|s| s.windows(2).map(|w| w[1] - w[0]).collect())
    }

    fn range(of: &[f64]) -> [f64; 2] {
        of.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], s| [a.min(*s), b.max(*s)])
    }

    /// Bei gleichmäßiger Maus rückt der Ring je gezeigtem Bild gleich weit, egal wie oft sie sich meldet.
    #[test]
    fn a_steady_mouse_moves_the_ring_in_equal_steps() {
        for every in [1.0, T, 8.0, 11.1] {
            let [even, newest] = steps(every, f64::INFINITY);
            let [low, high] = range(&even[150..]);
            assert!(low > T - 0.2 && high < T + 0.2, "alle {every} ms: {low:.2} bis {high:.2}");
            let [low, high] = range(&newest[150..]);
            assert!(high - low > 8.0, "alle {every} ms, neuester Ort: {low:.2} bis {high:.2}");
        }
    }

    /// Hält die Maus, holt der Ring sie ein und steht genau unter ihr. Zurück läuft er nie.
    #[test]
    fn the_ring_comes_to_rest_under_the_mouse() {
        let [even, newest] = steps(T, 1500.0);
        assert!(range(&even)[0] >= 0.0);
        let way = |s: &[f64]| s.iter().sum::<f64>();
        assert!((way(&even) - way(&newest)).abs() < 1e-3);
        let last = |s: &[f64]| s.iter().rposition(|s| *s > 0.0).unwrap();
        assert!(last(&even) - last(&newest) <= 3, "{} statt {}", last(&even), last(&newest));
    }

    /// Wechselt es von 40 → 120 für eine Sekunde auf 60 → 120, das immer den neuesten Ort zeigt, und wieder zurück,
    /// geht es auch an den Übergängen nie rückwärts.
    #[test]
    fn another_stage_does_not_set_the_ring_back() {
        for (every, shift) in [1.0, 8.0, 11.1].into_iter().flat_map(|e| (0..8).map(move |k| (e, e * k as f64 / 8.0))) {
            let mut trail = Trail::default();
            let mut events = (0..).map(|k| shift + k as f64 * every).peekable();
            let (mut now, mut newest, mut last) = (0.0_f64, Vec2::ZERO, 0.0);
            for k in 0..360 {
                let direct = (120..240).contains(&k);
                let shown = 30.0 + k as f64 * T;
                // Kein Bild wird vor dem vorigen gezeichnet.
                now = now.max(shown - if direct { 6.0 } else { UNTIL[k % 3] });
                while let Some(t) = events.next_if(|t| *t <= now) {
                    newest = Vec2::new(t as f32, 0.0);
                    trail.add(t * MS, newest);
                }
                let even = if direct { None } else { trail.even(now * MS, (shown - now) * MS, newest) };
                let ring = even.unwrap_or_else(|| trail.newest(newest)).x;
                assert!(ring > last - 1e-3, "alle {every} ms ab {shift}, Bild {k}: {ring} nach {last}");
                last = ring;
            }
        }
    }

    /// Nach einer Pause beginnt er nicht unterwegs, und nach einem Schnitt nicht am alten Ort.
    #[test]
    fn a_new_movement_starts_where_the_mouse_stood() {
        let [a, b] = [Vec2::ZERO, Vec2::new(100.0, 0.0)];
        let mut trail = Trail::default();
        assert_eq!(trail.even(0.0, 9.0 * MS, a), None);
        trail.add(0.0, a);
        trail.ages.push_back(18.0 * MS);
        assert_eq!(trail.even(500.0 * MS, 9.0 * MS, a), Some(a));
        trail.add(1000.0 * MS, b);
        assert_eq!(trail.even(1000.0 * MS, 9.0 * MS, b), Some(a), "eben noch stand sie dort");
        assert_eq!(trail.even(1005.0 * MS, 9.0 * MS, b), Some(b.lerp(a, 0.5)));
        trail.cut();
        assert_eq!(trail.even(1005.0 * MS, 9.0 * MS, b), Some(b));
        assert_eq!(trail.even(1006.0 * MS, 9.0 * MS, a), None, "der Zeiger wurde ohne Meldung versetzt");
    }
}
