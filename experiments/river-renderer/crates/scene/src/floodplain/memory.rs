//! Was die Aue von Weltstand zu Weltstand mitnimmt. Koppelt die Sim ihre Mäander neu,
//! verschwinden Bänke, Kanten und Altarm-Betten in EINEM Schritt, und die Lappen daneben
//! ordnen sich neu. Gezeigt gleitet jedes Texel so langsam zu seinem neuen Wert, wie das
//! Wasser daneben versiegt (`channel::memory`): alte Wälle verflachen, wo neue aufwachsen.
//! Was unter Wasser liegt, sieht niemand wechseln, es ist sofort am Ziel. So folgt die Aue dem
//! Wasser, das sich zurückzieht, und was auftaucht, ist frisches Land.

use super::par_map;
use crate::channel::{lerp, smoothstep};
use crate::memory::ease;

/// Zeitkonstante (Sim-Jahre), wie `channel::memory` ein Bett versiegen lässt.
const SETTLE: f32 = 33.0;
/// So weit neben dem Wasser (Texel) wächst die Deckung noch sofort zu: dort lief sie zum Fluss
/// hin aus, und wo er sich zurückzieht, bliebe ein Saum.
pub(super) const SHORE: f32 = 3.0;
/// Lage eines Altarms, der noch oder schon nicht mehr zu sehen ist: das Bett öffnet und
/// schließt sich von der Achse her.
const SHUT: f32 = 2.2;

/// Werte je Texel. Die ersten drei entstehen aus nichts, die übrigen gelten dort, wo schon
/// Aue zu sehen war.
pub(super) const ON: usize = 0;
pub(super) const CUT: usize = 1;
pub(super) const Q: usize = 2;
pub(super) const FILL: usize = 3;
pub(super) const BANK: usize = 4;
pub(super) const YEAR: usize = 5;
pub(super) const LEVEL: usize = 6;
pub(super) const SET: usize = 7;
pub(super) const RUN: usize = 8;
pub(super) type Values = [f32; 9];

/// Teil `floodplain` von `scene::Memory`.
#[derive(Clone, Default)]
pub struct Memory {
    /// Jahr des letzten Stands, `None` = leer.
    year: Option<f64>,
    /// Je Zeile des Rasters die Texel, an denen etwas zu sehen ist oder war, aufsteigend.
    /// Höchstens jeder einmal, also nie mehr als das Raster (270 MiB); was ausgeglitten ist, fällt weg.
    rows: Vec<Vec<Texel>>,
}

#[derive(Clone, Copy)]
struct Texel {
    at: u32,
    /// 0 unter Flusswasser … 1 trocken, und dasselbe um `SHORE` weiter.
    dry: [f32; 2],
    /// `dry[0]` im Stand davor.
    kept: f32,
    values: [Glide; 9],
    /// Höhe über der glatten Geländefläche mit allen Wällen.
    height: Glide,
}

/// Gezeigter Wert, sein Rückstand zum Ziel und dessen Änderung je Jahr.
#[derive(Clone, Copy, Default)]
struct Glide {
    shown: f32,
    off: f32,
    rate: f32,
}

impl Glide {
    /// `keep`: Anteil des Rückstands, den man sehen konnte.
    fn toward(self, target: f32, passed: f32, keep: f32) -> Glide {
        // Ohne vergangene Zeit war es der Pinsel: das Ziel springt mit, der Rückstand bleibt.
        let off = if passed > 0.0 { self.shown - target } else { self.off };
        let (off, rate) = ease(off * keep, self.rate * keep, passed, SETTLE);
        Glide { shown: target + off, off, rate }
    }
}

/// Was der neue Stand an einem Texel zeigen will.
pub(super) struct Target {
    pub values: Values,
    /// Trocken, wie im Gedächtnis.
    pub dry: [f32; 2],
}

impl Memory {
    /// Nimmt die Ziele des Stands `year` auf und sagt, wie viele Jahre vergangen sind. `None`,
    /// wenn alles schon am Ziel ist: leer, oder die Uhr lief rückwärts, dann ist es eine andere
    /// Welt. `target(k, had)`: `None`, wo nichts ist und, ohne `had`, auch nichts war.
    pub(super) fn step(
        &mut self,
        year: f64,
        res: usize,
        target: impl Fn(usize, bool) -> Option<Target> + Sync,
    ) -> Option<f32> {
        let passed = self.year.filter(|&y| y <= year && self.rows.len() == res).map(|y| (year - y) as f32);
        let old = std::mem::take(&mut self.rows);
        self.rows = par_map(res, |row| {
            let old = passed.and(old.get(row)).into_iter().flatten();
            let mut old = old.filter(|t| t.visible()).peekable();
            let one = |k: usize| {
                let was = old.next_if(|t| t.at as usize == k);
                let to = target(k, was.is_some())?;
                Some(match passed {
                    Some(passed) => was.unwrap_or(&Texel::nothing(k)).toward(&to, passed, year as f32),
                    None => Texel::settled(k, &to),
                })
            };
            let mut texels: Vec<Texel> = (row * res..(row + 1) * res).filter_map(one).collect();
            // Bleibt bis zum nächsten Stand liegen, der Vorrat vom Wachsen wäre ein Drittel davon.
            texels.shrink_to_fit();
            texels
        });
        self.year = Some(year);
        passed
    }

    /// Nach `step`: was zu zeigen ist, je Texel.
    pub(super) fn shown(&self) -> impl Iterator<Item = (usize, Values)> {
        self.rows.iter().flatten().map(|t| (t.at as usize, t.values.map(|v| v.shown)))
    }

    /// Dasselbe für die Höhe, die erst aus den gezeigten Werten folgt.
    pub(super) fn heights(
        &mut self,
        passed: Option<f32>,
        target: impl Fn(usize) -> f32 + Sync,
    ) -> impl Iterator<Item = (usize, f32)> {
        let next = par_map(self.rows.len(), |row| {
            let one = |t: &Texel| match (target(t.at as usize), passed) {
                (to, Some(passed)) => t.height.toward(to, passed, t.kept),
                (to, None) => Glide { shown: to, ..Glide::default() },
            };
            self.rows[row].iter().map(one).collect::<Vec<_>>()
        });
        let texels = self.rows.iter_mut().flatten();
        texels.zip(next.into_iter().flatten()).for_each(|(t, height)| t.height = height);
        self.rows.iter().flatten().map(|t| (t.at as usize, t.height.shown))
    }
}

impl Texel {
    fn nothing(k: usize) -> Texel {
        let mut values = [Glide::default(); 9];
        values[Q].shown = SHUT;
        Texel { at: k as u32, dry: [1.0; 2], kept: 1.0, values, height: Glide::default() }
    }

    fn settled(k: usize, to: &Target) -> Texel {
        let mut values = to.values.map(|v| Glide { shown: v, ..Glide::default() });
        values[Q].shown = values[Q].shown.min(SHUT);
        Texel { at: k as u32, dry: to.dry, kept: 1.0, values, height: Glide::default() }
    }

    /// Es gibt etwas mitzunehmen.
    fn visible(&self) -> bool {
        let v = &self.values;
        v[ON].shown > 0.004
            || v[CUT].shown > 0.01
            || v[Q].shown < 2.0
            || self.height.shown.abs() > 2e-4
            || self.dry[1] < 1.0
    }

    fn toward(&self, to: &Target, passed: f32, now: f32) -> Texel {
        let was = &self.values;
        let mut goal = to.values;
        let (arm, had_arm) = (goal[Q] < SHUT && goal[FILL] >= 0.0, was[Q].shown < 2.0);
        if !arm {
            // Das Bett behält Verlandung und Ufer, während es sich schließt.
            (goal[Q], goal[FILL], goal[BANK]) = (SHUT, was[FILL].shown, was[BANK].shown);
        }
        let seen = smoothstep(0.0, 0.2, was[ON].shown * self.dry[0]);
        let keep = |v: usize| match v {
            ON if goal[ON] > was[ON].shown => self.dry[1],
            ON | CUT | Q => self.dry[0],
            FILL | BANK => self.dry[0] * f32::from(had_arm),
            _ => seen,
        };
        let mut values = std::array::from_fn(|v| was[v].toward(goal[v], passed, keep(v)));
        // Was der Fluss freigibt, ist von heute und altert dann zu dem, was ringsum liegt.
        let bare = smoothstep(0.5, 1.0, 1.0 - self.dry[0]);
        if bare > 0.0 {
            let (off, rate) = (lerp(values[YEAR].off, now - goal[YEAR], bare), values[YEAR].rate * (1.0 - bare));
            values[YEAR] = Glide { shown: goal[YEAR] + off, off, rate };
        }
        Texel { at: self.at, dry: to.dry, kept: self.dry[0], values, height: self.height }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Raster aus einem Texel: Deckung, Altarm-Lage, Jahr und Höhe.
    fn show(memory: &mut Memory, year: f64, [on, q, laid, height]: [f32; 4], dry: f32) -> [f32; 4] {
        let dry = [dry; 2];
        let mut values = [0.0; 9];
        (values[ON], values[Q], values[FILL], values[YEAR]) = (on, q, if q < 2.0 { 0.2 } else { -1.0 }, laid);
        let step = memory.step(year, 1, |_, had| (had || on > 0.0 || dry[1] < 1.0).then_some(Target { values, dry }));
        let height = memory.heights(step, |_| height).next().map_or(0.0, |h| h.1);
        memory.shown().next().map_or([0.0, SHUT, laid, 0.0], |(_, v)| [v[ON], v[Q], v[YEAR], height])
    }

    const BANK: [f32; 4] = [1.0, 4.0, 15000.0, 0.05];
    const ARM: [f32; 4] = [1.0, 0.0, 19000.0, -0.2];
    const NOTHING: [f32; 4] = [0.0, 4.0, 0.0, 0.0];

    #[test]
    fn the_first_state_is_shown_as_it_is() {
        let mut memory = Memory::default();
        assert_eq!(show(&mut memory, 20000.0, ARM, 1.0), ARM);
        // Läuft die Uhr rückwärts, ist es eine andere Welt.
        assert_eq!(show(&mut memory, 100.0, [0.5, 1.0, 50.0, 0.1], 1.0), [0.5, 1.0, 50.0, 0.1]);
    }

    /// Eine Bank vergeht, ein Altarm entsteht: nie in einem Schritt, nach 300 Jahren ganz.
    #[test]
    fn nothing_jumps_and_everything_arrives() {
        for (from, to) in [(BANK, NOTHING), (NOTHING, BANK), (BANK, ARM), (ARM, NOTHING)] {
            let mut memory = Memory::default();
            let mut last = show(&mut memory, 20000.0, from, 1.0);
            last[1] = last[1].min(SHUT);
            for step in 1..=60 {
                let now = show(&mut memory, 20000.0 + 5.0 * f64::from(step), to, 1.0);
                for (k, most) in [(0, 0.08), (1, 0.16), (3, 0.02)] {
                    assert!((now[k] - last[k]).abs() < most, "{from:?} -> {to:?}, Schritt {step}: {last:?} {now:?}");
                }
                last = now;
            }
            let goal = [to[0], to[1].min(SHUT), to[2], to[3]];
            let near = |k: usize| (last[k] - goal[k]).abs() < 0.01;
            assert!(near(0) && near(1) && near(3), "{from:?} -> {to:?}: {last:?}");
        }
    }

    #[test]
    fn many_small_steps_equal_one_big_step() {
        let run = |steps: u32| {
            let mut memory = Memory::default();
            show(&mut memory, 20000.0, BANK, 1.0);
            let each = 60.0 / f64::from(steps);
            (1..=steps).map(|s| show(&mut memory, 20000.0 + each * f64::from(s), ARM, 1.0)).last().unwrap()
        };
        let (one, many) = (run(1), run(24));
        assert!((0..4).all(|k| (one[k] - many[k]).abs() < 2e-3 * one[k].abs().max(1.0)), "{one:?} {many:?}");
    }

    /// Eine Aue, die mit jedem Stand weiterwandert, lässt nichts liegen.
    #[test]
    fn the_memory_does_not_grow_with_the_states() {
        const RES: usize = 64;
        let mut memory = Memory::default();
        let mut bytes = Vec::new();
        for state in 0..=200 {
            let target = |k: usize, had: bool| {
                let on = f32::from((k + RES - state % RES) % RES < 8);
                let values = [on, 0.0, 4.0, -1.0, 0.0, 15000.0, 0.0, 0.0, 0.0];
                (had || on > 0.0).then_some(Target { values, dry: [1.0; 2] })
            };
            let passed = memory.step(20000.0 + 20.0 * state as f64, RES, target);
            memory.heights(passed, |k| 0.05 * f32::from((k + RES - state % RES) % RES < 8)).for_each(drop);
            // Je Zeile liegt genau, was sie braucht: Der Vorrat vom Sammeln kostete rund 25 MiB.
            assert!(memory.rows.iter().all(|r| r.capacity() == r.len()), "Vorrat in Stand {state}");
            bytes.push(memory.rows.iter().map(|r| r.capacity() * size_of::<Texel>()).sum::<usize>());
        }
        assert!(bytes[20] > bytes[0] && bytes[200] <= bytes[20], "{bytes:?}");
    }

    /// Was aus dem Wasser auftaucht, war vorher nicht zu sehen und ist sofort am Ziel, aber
    /// frisch. Ein Pinselstrich wirkt sofort und nimmt den Rückstand mit.
    #[test]
    fn hidden_and_painted_ground_needs_no_time() {
        let mut memory = Memory::default();
        show(&mut memory, 20000.0, NOTHING, 0.0);
        assert_eq!(show(&mut memory, 20005.0, BANK, 1.0), [1.0, SHUT, 20005.0, BANK[3]]);
        let before = show(&mut memory, 20010.0, ARM, 1.0);
        let painted = show(&mut memory, 20010.0, [1.0, 0.0, 19000.0, 0.1], 1.0);
        assert!((painted[3] - before[3] - 0.3).abs() < 1e-5 && painted[1] == before[1], "{before:?} {painted:?}");
    }
}
