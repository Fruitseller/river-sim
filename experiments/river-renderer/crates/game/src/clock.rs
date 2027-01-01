//! Anzeigezeit: das Jahr, das zu sehen ist. Es wächst mit jedem Bild und springt nie, die
//! Simulation läuft ihm voraus. Aus ihm folgen die gezeigten Höhen (zwischen zwei Takten der
//! Simulation gemischt) und wie weit der gezeigte Weltstand aus dem vorigen hervorgegangen ist
//! (`frame.settle`). So verteilt sich eine Übernahme über die ganze Strecke bis zur nächsten.
//!
//! Vorlauf: Ein Stand wird bestellt, sobald der vorige zu sehen ist, und braucht einen Umlauf
//! (`cycle`) bis er fertig ist. Danach soll er noch einen Umlauf lang hervorgleiten. Die
//! Anzeigezeit hält deshalb gut zwei Umläufe Abstand zur Simulation. Am Anfang des Zeitraffers
//! läuft sie langsamer und die Simulation schneller, bis er da ist.
//!
//! Wer das Tempo senkt, hat für das neue viel zu viel Vorlauf. Die Simulation wartet fast, bis er
//! abgebaut ist, und die Anzeigezeit klingt vom alten Tempo aufs neue ab.
//!
//! In der Pause hält die Simulation sofort, die Anzeigezeit rollt in der Zeit eines Vorlaufs bis
//! zu ihr aus, über die ausstehenden Stände. Danach ist die gezeigte Welt die, die der Pinsel
//! trifft.
//!
//! Bestellt wird in gleichen Abständen von einem halben Vorlauf (`due`). Bestellte man sofort
//! nach jedem Tausch, ergäben je zwei Abstände zusammen den Vorlauf, und ein ungleiches Paar
//! bliebe für immer ungleich: kurz, lang, kurz, lang. Früher geht nur hinaus, was sonst zu spät
//! käme: Ist der Vorlauf abgebaut, steht das Bild in weniger als einem Umlauf am zuletzt bestellten
//! Stand.
//!
//! Wo die GPU langsam ist, liegt zwischen zwei Ständen noch eine Pause (`calm`): Jedes Bild, neben dem einer entsteht,
//! kostet dort spürbar mehr. Jeder gleitet dann entsprechend länger hervor, und der Vorlauf ist um die Pause größer.
//!
//! Ein Pinselstrich wirkt in der Simulation, also in der Zukunft des Bilds. Sein Unterschied
//! liegt sofort auf allen gepufferten Höhen und fällt weg, wo sie ihn selbst enthalten.
//!
//! Ein Zeitsprung legt Tausende Jahre auf einmal in die Zukunft. Bis zu seinem Ende eilt die
//! Anzeigezeit (`leap`), sonst rollte sie minutenlang aus.

use std::collections::VecDeque;
use std::sync::Arc;

/// Vorlauf der Simulation in Umläufen.
const LEAD: f64 = 2.2;
/// Pause zwischen zwei Ständen auf einer langsamen GPU, in Umläufen.
pub const CALM: f64 = 0.5;
/// So träge (s) folgt die Anzeigezeit einem neuen Tempo.
const EASE: f64 = 0.3;
/// Auslaufen: Restweg durch diese Zeit (s) ist das Tempo.
const BRAKE: f64 = 0.4;
/// Dasselbe für den Rest eines Zeitsprungs.
const LEAP: f64 = 0.8;

struct Frame {
    year: f64,
    heights: Arc<[f32]>,
}

/// Unterschied durch Striche, fehlt allen Höhen vor der Nummer `until`. Nur der Streifen der
/// Zellen ab `from`, den sie änderten: Wer im Zeitraffer malt, legt je Takt eine Lage an, und
/// jedes Bild zählt alle zusammen.
struct Layer {
    until: u64,
    from: usize,
    delta: Vec<f32>,
}

impl Layer {
    /// Zählt `after − before` dazu.
    fn add(&mut self, before: &[f32], after: &[f32]) {
        let Some(first) = before.iter().zip(after).position(|(a, b)| a != b) else { return };
        let last = before.iter().zip(after).rposition(|(a, b)| a != b).expect("eben gefunden");
        if self.delta.is_empty() {
            self.from = first;
        }
        let (from, to) = (self.from.min(first), (self.from + self.delta.len()).max(last + 1));
        self.delta.splice(0..0, std::iter::repeat_n(0.0, self.from - from));
        self.delta.resize(to - from, 0.0);
        self.from = from;
        for (d, k) in self.delta[first - from..=last - from].iter_mut().zip(first..) {
            *d += after[k] - before[k];
        }
    }
}

pub struct Clock {
    now: f64,
    /// Jahre je Sekunde, gerade jetzt.
    speed: f64,
    /// Mindesttempo beim Ausrollen: Damit dauert es einen Vorlauf, auch wenn der noch von einem
    /// höheren Tempo stammt.
    coast: f64,
    /// Höhen der Simulation, nach Jahr aufsteigend; die ersten beiden umfassen `now`.
    frames: VecDeque<Frame>,
    /// Nummer von `frames[0]`.
    first: u64,
    layers: Vec<Layer>,
    /// Gezeigter Weltstand: sein Jahr und das des vorigen, wie weit er hervorgekommen ist (0…1), wie
    /// lange (s) das mindestens dauert, und ob mit weichen Enden.
    state: f64,
    before: f64,
    progress: f64,
    least: f64,
    soft: bool,
    /// So lange (s) braucht ein Stand von der Bestellung, bis er fertig ist.
    cycle: f64,
    /// So viele Umläufe bleibt danach Ruhe, s. `CALM`.
    calm: f64,
    /// Jahr des zuletzt bestellten Stands.
    ordered: f64,
    /// Ende des letzten Zeitsprungs (Jahr).
    leap: f64,
    /// In der Pause bis zur Simulation ausrollen? Sonst endet sie beim gezeigten Stand, und der
    /// erste Strich holt den Vorlauf nach.
    pub roll: bool,
    /// Fehlt Vorlauf, oder ist viel zu viel da?
    hungry: bool,
    sated: bool,
    changed: bool,
}

impl Clock {
    pub fn new(year: f64, heights: Arc<[f32]>) -> Clock {
        Clock {
            now: year,
            speed: 0.0,
            coast: 0.0,
            frames: VecDeque::from([Frame { year, heights }]),
            first: 0,
            layers: Vec::new(),
            state: year,
            before: year,
            progress: 1.0,
            least: 1.0,
            soft: false,
            cycle: 3.0,
            calm: 0.0,
            ordered: year,
            leap: year,
            roll: true,
            hungry: false,
            sated: false,
            changed: true,
        }
    }

    /// Vorlauf in Sekunden.
    fn lead(&self) -> f64 {
        (LEAD + self.calm) * self.cycle
    }

    /// Womit die Simulation laufen soll, wenn `rate` gewählt ist.
    pub fn sim_rate(&mut self, rate: f64) -> f64 {
        let lead = (self.last_year() - self.now) / (rate * self.lead());
        self.hungry = if self.hungry { lead < 1.0 } else { lead < 0.6 };
        self.sated = if self.sated { lead > 1.1 } else { lead > 1.6 };
        if self.hungry {
            2.0 * rate
        } else if self.sated {
            // Nicht ganz still: Wer dabei malt, malt weiter im laufenden Zeitraffer.
            0.1 * rate
        } else {
            rate
        }
    }

    pub fn now(&self) -> f64 {
        self.now
    }

    /// Läuft die Anzeigezeit noch, im Zeitraffer oder beim Ausrollen?
    pub fn rolling(&self, running: bool) -> bool {
        running || (self.roll && self.now < self.last_year())
    }

    /// Bis zu diesem Jahr läuft das Bild in der Pause noch, `None` = es ist da. Der letzte Weltstand
    /// kommt oft erst nach dem Jahr an: Bis er ganz zu sehen ist, wandern noch Flüsse.
    pub fn until(&self) -> Option<f64> {
        let last = self.last_year();
        let gliding = self.progress < 1.0 && self.before < last;
        (self.roll && (self.now < last || self.state < last || gliding)).then_some(last)
    }

    /// Ist im Zeitraffer der nächste Stand zu bestellen? Etwas früher als nach dem halben
    /// Vorlauf, damit das Warten nicht selbst zum Takt wird. Und spätestens, wenn das Bild den
    /// zuletzt bestellten in weniger als einem Umlauf erreicht: Wartet die Simulation nach einem
    /// Tempowechsel, stünde der Fluss sonst still, bis der nächste fertig ist.
    pub fn due(&self, rate: f64) -> bool {
        let new = self.last_year() - self.ordered;
        new >= (0.48 * LEAD + self.calm) * rate * self.cycle
            || (new > 0.0 && self.ordered - self.now < self.cycle * self.speed)
    }

    /// Der nächste Stand ist bestellt.
    pub fn order(&mut self) {
        self.ordered = self.last_year();
    }

    /// Letzte Höhen der Simulation.
    pub fn last(&self) -> &Arc<[f32]> {
        &self.frames.back().expect("nie leer").heights
    }

    pub fn last_year(&self) -> f64 {
        self.frames.back().expect("nie leer").year
    }

    /// Neue Höhen der Simulation. Zum selben Jahr hat sie ein Strich geändert.
    pub fn push(&mut self, year: f64, heights: Arc<[f32]>) {
        let number = self.first + self.frames.len() as u64;
        let last = self.frames.back_mut().expect("nie leer");
        if heights.len() != last.heights.len() {
            return;
        }
        if year > last.year {
            self.frames.push_back(Frame { year, heights });
            // Ein Zeitsprung eilt von selbst.
            self.coast = (year - self.now.max(self.leap)).max(0.0) / self.lead();
            return;
        }
        if self.layers.last().is_none_or(|l| l.until != number - 1) {
            self.layers.push(Layer { until: number - 1, from: 0, delta: Vec::new() });
        }
        self.layers.last_mut().expect("eben angelegt").add(&last.heights, &heights);
        last.heights = heights;
        self.changed = true;
        self.forget();
    }

    /// Die letzten Höhen gehören zu einem Zeitsprung: dorthin eilen.
    pub fn leap(&mut self) {
        self.leap = self.last_year();
        self.coast = 0.0;
    }

    /// Ein Bild weiter. `rate`: gewähltes Tempo (Jahre/s); läuft der Zeitraffer nicht, rollt
    /// die Anzeigezeit aus (`roll`) und steht dann ohne Mischung auf dem letzten Stand.
    pub fn step(&mut self, dt: f64, running: bool, rate: f64) {
        let lead = self.last_year() - self.now;
        let left = self.state - self.now;
        let (target, most) = if running {
            let want = rate * self.lead();
            let off = ((lead - want) / want.max(1e-9)).max(-1.0);
            // Nach einem höheren Tempo klingt es ab, schneller als doppelt wird es nie.
            let most = self.speed.max(2.0 * rate);
            ((rate * (1.0 + if off < 0.0 { 0.6 * off } else { off })).min(most), lead)
        } else if self.roll {
            (rate.max(self.coast), lead)
        } else {
            // Nach einem Strich in der Pause liegt sein Stand etwas in der Zukunft.
            let rate = rate.max(left / self.least);
            (rate, left.min(lead))
        };
        let target = target.max((self.leap - self.now) / LEAP);
        let target = target.min(most / BRAKE).max(if running || most <= 0.0 { 0.0 } else { 0.08 * rate });
        self.speed += (target - self.speed) * (1.0 - (-dt / EASE).exp());
        let moved = (self.speed * dt).clamp(0.0, most.max(0.0));
        if moved > 0.0 {
            self.now += moved;
            // Am Ziel ohne Rundungsrest: Danach zählt nur noch, ob es erreicht ist.
            if self.last_year() - self.now < 1e-6 {
                self.now = self.last_year();
            }
            self.changed = true;
            self.forget();
        } else if most <= 0.0 {
            self.speed = 0.0;
        }
        let by_time = dt / self.least;
        let by_year = if left > 0.0 && lead > 0.0 { (1.0 - self.progress) * moved / left } else { by_time };
        self.progress = (self.progress + by_year.min(by_time)).min(1.0);
        if 1.0 - self.progress < 1e-6 {
            self.progress = 1.0;
        }
    }

    fn forget(&mut self) {
        while self.frames.len() > 1 && self.frames[1].year <= self.now {
            self.frames.pop_front();
            self.first += 1;
        }
        self.layers.retain(|l| l.until > self.first);
    }

    /// Ein neuer Stand ist zu sehen, sein Jahr liegt im Zeitraffer in der Zukunft.
    pub fn show(&mut self, year: f64, running: bool) {
        let rolling = self.rolling(running);
        (self.before, self.state) = (self.state, year);
        self.progress = 0.0;
        self.soft = !rolling;
        // Der neue Renderer kennt die Höhen noch nicht.
        self.changed = true;
        // Der nächste kommt frühestens nach einem Umlauf samt Pause: So lange gleitet dieser mindestens. Sonst holten
        // die ersten nach dem Start ihren Rückstand hastig auf, und der Fluss stünde bis zum nächsten still.
        self.least = if running {
            (1.0 + self.calm) * self.cycle
        } else if rolling {
            0.6 * self.cycle
        } else {
            1.0
        };
    }

    /// Wie lange (s) der letzte Stand von der Bestellung bis fertig brauchte, und wie viel Pause (Umläufe) zwischen zweien
    /// liegen soll. Beides nur nach und nach: Der Vorlauf wächst mit.
    pub fn took(&mut self, seconds: f64, calm: f64) {
        self.calm += 0.5 * (calm - self.calm);
        self.cycle += 0.5 * (seconds.clamp(0.5, 12.0) - self.cycle);
    }

    /// `frame.settle`: 0 = noch der vorige Stand, 1 = ganz der gezeigte.
    pub fn settle(&self) -> f32 {
        let x = self.progress as f32;
        if self.soft { x * x * (3.0 - 2.0 * x) } else { x }
    }

    pub fn settled(&self) -> bool {
        self.progress >= 1.0
    }

    /// Ist die Anzeigezeit am gezeigten Stand vorbei? Dann trägt ihn nur noch die Grobform.
    pub fn beyond(&self) -> bool {
        self.now > self.state + 1e-6
    }

    /// Schreibt die gezeigten Höhen nach `out`, wenn sie sich geändert haben.
    pub fn heights(&mut self, out: &mut Vec<f32>) -> bool {
        if !std::mem::take(&mut self.changed) {
            return false;
        }
        let a = &self.frames[0];
        out.clear();
        match self.frames.get(1) {
            Some(b) => {
                let s = ((self.now - a.year) / (b.year - a.year)).clamp(0.0, 1.0) as f32;
                out.extend(a.heights.iter().zip(b.heights.iter()).map(|(a, b)| a + (b - a) * s));
                for l in &self.layers {
                    let share = if l.until > self.first + 1 { 1.0 } else { 1.0 - s };
                    out[l.from..].iter_mut().zip(&l.delta).for_each(|(h, d)| *h += d * share);
                }
            }
            None => out.extend_from_slice(&a.heights),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(h: f32) -> Arc<[f32]> {
        vec![h; 4].into()
    }

    const DT: f64 = 1.0 / 60.0;

    /// Ein Bild: Jahr, Fortschritt, Höhe, Jahr des gezeigten Stands und das des vorigen.
    type Shown = (f64, f32, f32, f64, f64);

    /// Simulation und Spiel im Kleinen: Höhe = Jahr / 1000, Takt 0,25 s, ein Stand braucht `cycle` Sekunden.
    struct Play {
        cycle: f64,
        calm: f64,
        seconds: f64,
        /// Danach hält die Simulation.
        pause: f64,
        /// Der Stand, der beim Start schon bestellt ist, und der, der doppelt so lange braucht.
        order: Option<f64>,
        late: usize,
        /// Zu dieser Zeit springt sie um 2000 Jahre.
        leap: f64,
        /// Bestellt immer erst nach dem halben Vorlauf, auch wenn das Bild vorher am letzten Stand ankommt.
        stubborn: bool,
    }

    impl Play {
        fn new(cycle: f64, seconds: f64) -> Play {
            Play {
                cycle,
                calm: 0.0,
                seconds,
                pause: f64::MAX,
                order: None,
                late: usize::MAX,
                leap: f64::MAX,
                stubborn: false,
            }
        }

        /// `rate`: Tempo zur Zeit t. `each` sieht jedes Bild: Zeit, Uhr und Jahr der Simulation. Liefert die Uhr,
        /// die Zeiten der Tausche und das Jahr der Simulation.
        fn run(self, rate: impl Fn(f64) -> f64, mut each: impl FnMut(f64, &mut Clock, f64)) -> (Clock, Vec<f64>, f64) {
            let mut c = Clock::new(0.0, flat(0.0));
            let (mut sim, mut tick, mut since, mut order) = (0.0, 0.0, 0.0, self.order);
            let mut shown = Vec::new();
            for k in 0..(self.seconds / DT) as usize {
                let t = k as f64 * DT;
                let (rate, running) = (rate(t), t < self.pause);
                (tick, since) = (tick + DT, since + DT);
                if tick >= 0.25 && running {
                    let leaps = t >= self.leap && c.leap == 0.0;
                    (sim, tick) = (sim + if leaps { 2000.0 } else { c.sim_rate(rate) * tick }, 0.0);
                    c.push(sim, flat((sim / 1000.0) as f32));
                    if leaps {
                        c.leap();
                    }
                }
                c.step(DT, running, rate);
                let takes = if shown.len() == self.late { 2.0 * self.cycle } else { self.cycle };
                if since >= takes
                    && c.settled()
                    && let Some(year) = order.take()
                {
                    c.show(year, running);
                    shown.push(t);
                }
                let half = sim - c.ordered >= 0.48 * LEAD * rate * c.cycle;
                let due = if running { c.due(rate) && (half || !self.stubborn) } else { c.state < sim };
                if order.is_none() && due {
                    c.order();
                    c.took(self.cycle, self.calm);
                    (since, order) = (0.0, Some(sim));
                }
                each(t, &mut c, sim);
            }
            (c, shown, sim)
        }
    }

    /// Nach `pause` Sekunden hält die Simulation. Liefert die Bilder, die Zeiten der Tausche und das Jahr der
    /// Simulation.
    fn play(cycle: f64, rate: f64, seconds: f64, pause: f64) -> (Vec<Shown>, Vec<f64>, f64) {
        let (mut path, mut out, mut old) = (Vec::new(), Vec::new(), 0.0);
        // Der dritte braucht länger: So entsteht ein ungleiches Paar.
        let play = Play { pause, order: Some(0.0), late: 2, ..Play::new(cycle, seconds) };
        let (_, shown, sim) = play.run(
            |_| rate,
            |_, c, _| {
                old = c.before;
                c.heights(&mut out);
                path.push((c.now(), c.settle(), out[0], c.state, old));
            },
        );
        (path, shown, sim)
    }

    /// Die Anzeigezeit springt nie und ruht nie, und die Höhe folgt ihr.
    #[test]
    fn the_shown_year_grows_every_frame() {
        for (cycle, rate) in [(2.6, 60.0), (4.0, 60.0), (2.6, 30.0)] {
            let (path, _, _) = play(cycle, rate, 60.0, 60.0);
            for w in path[60..].windows(2) {
                let step = w[1].0 - w[0].0;
                assert!(step > 0.2 * rate * DT && step < 2.1 * rate * DT, "{step} bei {}", w[0].0);
                assert!((w[1].2 - (w[1].0 / 1000.0) as f32).abs() < 1e-4);
            }
            let late = &path[path.len() - 600..];
            let mean = (late[599].0 - late[0].0) / (599.0 * DT);
            assert!((mean / rate - 1.0).abs() < 0.1, "Tempo {mean} statt {rate}");
        }
    }

    /// Eingeschwungen gleitet jeder Stand fast die ganze Strecke bis zum nächsten.
    #[test]
    fn a_state_glides_until_the_next_one() {
        let (path, shown, _) = play(2.6, 60.0, 90.0, 90.0);
        // In gleichen Abständen, nicht kurz, lang, kurz, lang.
        for w in shown[shown.len() - 9..].windows(2) {
            assert!((2.85..3.0).contains(&(w[1] - w[0])), "{shown:?}");
        }
        let late = &path[path.len() - 1800..];
        let resting = late.iter().filter(|p| p.1 >= 1.0).count();
        assert!(resting < 1800 / 20, "{resting} von 1800 Bildern ohne Bewegung");
        let most = late.windows(2).map(|w| w[1].1 - w[0].1).fold(0.0, f32::max);
        assert!(most < 2.5 * DT as f32 / 2.6, "größter Schritt {most}");
    }

    /// Nach dem Start holt der Fluss den Vorlauf auf, ohne zwischen den ersten Ständen zu ruhen.
    #[test]
    fn the_first_states_glide_without_a_rest() {
        for (cycle, rate) in [(2.6, 60.0), (3.1, 60.0), (2.6, 30.0), (2.6, 10.0)] {
            let mut path = Vec::new();
            let (_, shown, _) = Play::new(cycle, 20.0).run(|_| rate, |_, c, _| path.push(c.settle()));
            let frame = |t: f64| (t / DT).round() as usize;
            let resting = path[frame(shown[0])..frame(shown[2])].iter().filter(|p| **p >= 1.0).count();
            assert!((resting as f64) * DT < 0.35, "{cycle} s, {rate}: {} s Stillstand", resting as f64 * DT);
        }
    }

    /// Ein Strich liegt sofort auf dem Bild, auch wenn die Simulation weit voraus ist, und
    /// bleibt stehen, während die Anzeigezeit an ihm vorbeizieht.
    #[test]
    fn a_stroke_shows_at_once_and_stays() {
        let mut c = Clock::new(0.0, flat(1.0));
        let mut out = Vec::new();
        (1..=20).for_each(|k| c.push(k as f64 * 15.0, flat(1.0)));
        (0..60).for_each(|_| c.step(DT, true, 60.0));
        assert!(c.heights(&mut out) && out[0] == 1.0);
        c.push(300.0, flat(1.5));
        c.push(300.0, flat(2.0));
        assert!(c.heights(&mut out) && (out[0] - 2.0).abs() < 1e-6, "{}", out[0]);
        (21..=60).for_each(|k| c.push(k as f64 * 15.0, flat(2.0)));
        while c.now() < 400.0 {
            c.step(DT, true, 60.0);
            c.heights(&mut out);
            assert!((out[0] - 2.0).abs() < 1e-5, "{} im Jahr {}", out[0], c.now());
        }
        assert!(c.layers.is_empty());
    }

    /// Malen im laufenden Zeitraffer: Zwischen zwei Takten kommen Hiebe an wechselnden Orten. Das
    /// Bild zeigt jeden sofort und verliert keinen, während die Anzeigezeit an ihnen vorbeizieht.
    #[test]
    fn strokes_between_ticks_never_step_back() {
        const N: usize = 40;
        let mut c = Clock::new(0.0, vec![0.0; N].into());
        // Die Welt hebt sich um 0,001 je Jahr, dazu die Hiebe.
        let mut painted = vec![0.0f32; N];
        let world =
            |year: f64, painted: &[f32]| -> Arc<[f32]> { painted.iter().map(|p| p + (year / 1000.0) as f32).collect() };
        let (mut out, mut before, mut sim) = (Vec::new(), vec![0.0f32; N], 0.0);
        for k in 0..1800 {
            if k % 15 == 0 {
                sim += 15.0;
                c.push(sim, world(sim, &painted));
            }
            let stroking = k > 500 && k < 1100;
            if stroking {
                painted[k / 20 % N] += 0.01;
                c.push(sim, world(sim, &painted));
            }
            c.step(DT, true, 60.0);
            c.heights(&mut out);
            for (cell, (now, old)) in out.iter().zip(&before).enumerate() {
                assert!(now - old > -1e-5, "Bild {k}, Zelle {cell}: {old} → {now}");
                let want = painted[cell] + (c.now() / 1000.0) as f32;
                assert!((now - want).abs() < 1e-4, "Bild {k}, Zelle {cell}: {now} statt {want}");
            }
            assert!(out.iter().zip(&before).all(|(a, b)| a - b < 0.012));
            before.clone_from(&out);
        }
        assert!(c.layers.is_empty() && c.now() > 1300.0);
    }

    /// Ein Zeitsprung ist nach Sekunden im Bild, nicht nach Minuten, und danach läuft die Zeit
    /// wieder im gewählten Tempo.
    #[test]
    fn a_leap_is_shown_in_seconds() {
        for running in [false, true] {
            let mut c = Clock::new(0.0, flat(0.0));
            for k in 1..=5 {
                c.push(k as f64 * 2000.0, flat(k as f32));
                c.leap();
            }
            let (mut frames, mut last) = (0, 0.0);
            while c.now() < 9999.0 {
                c.step(DT, running, 30.0);
                assert!(c.now() >= last && frames < 600, "{} nach {frames} Bildern", c.now());
                (frames, last) = (frames + 1, c.now());
            }
            // Mit Vorlauf dahinter wie im laufenden Zeitraffer.
            (1..=40).for_each(|k| c.push(10_000.0 + k as f64 * 7.5, flat(5.0)));
            (0..120).for_each(|_| c.step(DT, running, 30.0));
            let from = c.now();
            (0..60).for_each(|_| c.step(DT, running, 30.0));
            assert!((c.now() - from) < 2.1 * 30.0, "{running}: {} Jahre je Sekunde", c.now() - from);
        }
    }

    /// In der Pause rollt sie bis zur Simulation aus, über alle Stände, die noch kommen, und
    /// kein Bild ändert sich dabei stärker als im laufenden Zeitraffer.
    #[test]
    fn a_pause_rolls_out_to_the_simulation() {
        // Zu verschiedenen Zeiten zwischen zwei Tauschen angehalten.
        for pause in [40.0, 40.7, 41.4, 42.1, 42.8] {
            for (cycle, rate) in [(2.6, 60.0), (4.0, 60.0), (2.6, 30.0)] {
                let (path, _, sim) = play(cycle, rate, pause + 25.0, pause);
                let at = (pause / DT) as usize;
                let most = |p: &[Shown], f: fn(&Shown, &Shown) -> f64| {
                    p.windows(2).map(|w| f(&w[0], &w[1])).fold(0.0, f64::max)
                };
                let years = |a: &Shown, b: &Shown| b.0 - a.0;
                // Ein Stand, der nur wenige Jahre bringt, darf schneller gleiten.
                let glide = |a: &Shown, b: &Shown| (b.1 - a.1) as f64 * (b.3 - b.4);
                let (before, after) = (&path[at - 1200..at], &path[at..]);
                assert!(most(after, years) <= 1.05 * most(before, years), "{pause}: Jahre");
                assert!(most(after, glide) <= 1.25 * most(before, glide), "{pause}: {}", most(after, glide));
                assert!(after.windows(2).all(|w| w[1].0 >= w[0].0));
                let end = path.last().unwrap();
                assert!(end.0 == sim && end.3 == sim && end.1 == 1.0, "{pause}: {end:?} statt {sim}");
                assert!((end.2 - (sim / 1000.0) as f32).abs() < 1e-6);
                let rolled = after.iter().position(|p| p.0 == sim).unwrap() as f64 * DT;
                assert!(rolled < 3.5 * cycle, "{pause}: {rolled} s");
            }
        }
    }

    /// Wer das Tempo senkt, sieht die Welt stetig langsamer werden, und die Simulation wartet so lange.
    /// Sonst träfe der Pinsel noch lange einen Fluss, der im Bild woanders liegt.
    #[test]
    fn a_slower_rate_sheds_the_lead() {
        for cycle in [2.6, 4.0] {
            for (fast, slow) in [(60.0, 30.0), (60.0, 10.0), (30.0, 10.0)] {
                let mut c = Clock::new(0.0, flat(0.0));
                let (mut sim, mut tick, mut met) = (0.0, 0.0, None);
                for k in 0..(120.0 / DT) as usize {
                    let after = k as f64 * DT - 60.0;
                    let rate = if after < 0.0 { fast } else { slow };
                    tick += DT;
                    if tick >= 0.25 {
                        (sim, tick) = (sim + c.sim_rate(rate) * tick, 0.0);
                        c.push(sim, flat(0.0));
                    }
                    if k % 60 == 0 && k < 600 {
                        c.took(cycle, 0.0);
                    }
                    c.step(DT, true, rate);
                    let want = LEAD * rate * c.cycle;
                    if after > 0.0 {
                        assert!(c.speed < 1.1 * fast, "{fast} → {slow}: {} Jahre/s nach {after:.1} s", c.speed);
                        assert!(c.speed > 0.5 * slow, "{fast} → {slow}: {} Jahre/s nach {after:.1} s", c.speed);
                        if sim - c.now() < 1.3 * want {
                            met.get_or_insert(after);
                        }
                    }
                }
                let met = met.expect("holt nie auf");
                assert!(met < 5.0 * cycle, "{cycle} s, {fast} → {slow}: {met:.1} s");
            }
        }
    }

    /// Auch nach dem Start und nach einem Zeitsprung, wo jeder Stand sofort nach dem Tausch fällig ist, pendelt sich
    /// ein gleicher Abstand ein, nicht kurz, lang, kurz, lang.
    #[test]
    fn states_come_evenly_after_the_start_and_after_a_leap() {
        for rate in [60.0, 30.0, 10.0] {
            let (_, start, _) = Play::new(2.6, 45.0).run(|_| rate, |_, _, _| ());
            let (leapt, leap, _) = Play { leap: 40.0, ..Play::new(2.6, 85.0) }.run(|_| rate, |_, _, _| ());
            assert!(leapt.leap > 2000.0, "{rate}: kein Zeitsprung");
            assert!(start[0] < 3.0, "{rate}: der erste nach {:.1} s", start[0]);
            for (shown, from) in [(start, 0.0), (leap, 40.0)] {
                let shown: Vec<f64> = shown.into_iter().filter(|t| *t > from).collect();
                let gaps: Vec<f64> = shown.windows(2).map(|w| w[1] - w[0]).collect();
                assert!(gaps.len() > 12 && gaps.iter().all(|g| (2.6..3.4).contains(g)), "{rate}: {gaps:.2?}");
                assert!(gaps[6..].iter().all(|g| (2.85..3.0).contains(g)), "{rate}: {gaps:.2?}");
            }
        }
    }

    /// Mit Pause kommen die Stände halb so oft, in gleichen Abständen, und jeder gleitet trotzdem bis zum nächsten.
    #[test]
    fn a_slow_gpu_gets_a_rest_between_states() {
        for (cycle, rate) in [(2.6, 60.0), (5.0, 60.0), (5.0, 30.0)] {
            let mut path = Vec::new();
            let play = Play { calm: CALM, ..Play::new(cycle, 200.0) };
            let (_, shown, _) = play.run(|_| rate, |_, c, _| path.push((c.now(), c.settle())));
            let gaps: Vec<f64> = shown.windows(2).map(|w| w[1] - w[0]).collect();
            let even = ((0.95 + CALM) * cycle)..((1.3 + CALM) * cycle);
            assert!(gaps.len() > 12 && gaps[gaps.len() - 8..].iter().all(|g| even.contains(g)), "{cycle}: {gaps:.2?}");
            let late = &path[path.len() / 2..];
            let resting = late.iter().filter(|p| p.1 >= 1.0).count();
            assert!(resting < late.len() / 12, "{cycle}: {resting} von {} Bildern ohne Bewegung", late.len());
            assert!(path[60..].windows(2).all(|w| w[1].0 - w[0].0 > 0.2 * rate * DT), "{cycle}: die Zeit steht");
        }
    }

    /// Wer das Tempo kurz senkt und wieder hebt, sieht den Fluss weiterfließen, gleich wann zwischen zwei
    /// Bestellungen er umschaltet.
    #[test]
    fn a_short_slowdown_does_not_stop_the_river() {
        for cycle in [2.6, 4.0] {
            // Wie lange das Bild ab dem Umschalten insgesamt steht, im ungünstigsten Zeitpunkt.
            let resting = |stubborn| {
                let rests = (0..12).map(|k| {
                    let (slow, mut rest) = (40.0 + k as f64 * 0.37, 0.0);
                    let rate = |t| if (slow..slow + 10.0).contains(&t) { 10.0 } else { 60.0 };
                    let play = Play { stubborn, ..Play::new(cycle, slow + 35.0) };
                    play.run(rate, |t, c, _| rest += if t > slow && c.settled() { DT } else { 0.0 });
                    rest
                });
                rests.fold(0.0, f64::max)
            };
            assert!(resting(false) < 1.4, "Umlauf {cycle} s: {:.1} s Stillstand", resting(false));
            assert!(resting(true) > 2.2, "der Test sieht den Fall nicht: {:.1} s", resting(true));
        }
    }

    /// „Angehalten" heißt: Das Bild ist fertig. Bis dahin steht das Jahr der Simulation als Ziel da, auch
    /// wenn die Jahreszahl schon dort ist und nur der letzte Weltstand fehlt.
    #[test]
    fn the_goal_stands_until_the_picture_is_whole() {
        let mut early = 0.0f64;
        for pause in (0..20).map(|k| 40.0 + k as f64 * 0.37) {
            let mut waited = 0.0;
            let play = Play { pause, ..Play::new(2.6, pause + 25.0) };
            let (mut c, _, sim) = play.run(
                |_| 60.0,
                |t, c, sim| {
                    if t >= pause {
                        let whole = c.now() == sim && c.state == sim && c.settled();
                        let left = c.settle();
                        assert_eq!(c.until(), (!whole).then_some(sim), "{pause}: {} von {sim}, {left}", c.now());
                        waited += if c.now() == sim && !whole { DT } else { 0.0 };
                    }
                },
            );
            assert_eq!(c.until(), None);
            early = early.max(waited);
            // Der Stand nach einem Strich in der Pause bringt kein neues Jahr.
            c.show(sim, false);
            assert!(!c.settled() && c.until().is_none());
        }
        assert!(early > 0.5, "der Test sieht den Fall nicht: {early}");
    }

    /// Beim Anhalten rechnet noch ein Schritt: Sein Paket kommt danach, das Ziel rückt um ihn weiter, und
    /// dort endet das Bild.
    #[test]
    fn a_step_after_the_pause_moves_the_goal() {
        let mut c = Clock::new(0.0, flat(0.0));
        c.push(340.0, flat(0.0));
        c.step(DT, false, 60.0);
        assert_eq!(c.until(), Some(340.0));
        c.push(355.0, flat(0.0));
        assert_eq!(c.until(), Some(355.0));
        (0..1200).for_each(|_| c.step(DT, false, 60.0));
        assert_eq!((c.now(), c.until()), (355.0, Some(355.0)), "der Weltstand fehlt noch");
        c.show(355.0, false);
        (0..120).for_each(|_| c.step(DT, false, 60.0));
        assert_eq!(c.until(), None);
    }

    /// Wer das Tempo senkt und anhält, gleich in welcher Reihenfolge, wartet nicht länger als
    /// sonst, und schneller als zuvor läuft die Welt dabei nicht.
    #[test]
    fn a_slower_rate_does_not_drag_out_the_pause() {
        for (fast, slow) in [(60.0, 60.0), (60.0, 30.0), (60.0, 10.0), (30.0, 10.0)] {
            // So lange nach dem Umschalten hält die Simulation.
            for wait in [-0.1, 0.1, 1.0, 5.0, 20.0] {
                let mut c = Clock::new(0.0, flat(0.0));
                let (mut sim, mut tick, mut rolled) = (0.0, 0.0, 0.0);
                for k in 0.. {
                    let t = k as f64 * DT;
                    let (rate, running) = (if t < 24.0 { fast } else { slow }, t < 24.0 + wait);
                    tick += DT;
                    if tick >= 0.25 && running {
                        (sim, tick) = (sim + c.sim_rate(rate) * tick, 0.0);
                        c.push(sim, flat(0.0));
                    }
                    let before = c.now();
                    c.step(DT, running, rate);
                    if !running {
                        rolled += DT;
                        assert!(c.now() - before < 1.05 * fast * DT, "{fast} → {slow}, {wait} s: zu schnell");
                        if !c.rolling(false) {
                            break;
                        }
                    }
                }
                assert!((6.0..7.5).contains(&rolled), "{fast} → {slow}, {wait} s: {rolled:.1} s");
            }
        }
    }

    /// Vor dem ersten Bild angehalten und dann langsamer gestellt: Der ganze Vorlauf liegt schon da,
    /// die Anzeigezeit hat im Zeitraffer noch keinen Schritt getan.
    #[test]
    fn a_pause_before_the_first_picture_rolls_out_in_one_lead() {
        for (years, rate) in [(154.0, 10.0), (154.0, 60.0), (396.0, 10.0)] {
            let mut c = Clock::new(0.0, flat(0.0));
            c.push(years, flat(1.0));
            let mut rolled = 0.0;
            while c.rolling(false) && rolled < 60.0 {
                c.step(DT, false, rate);
                rolled += DT;
            }
            assert!(rolled < 7.5, "{years} Jahre bei {rate}: {rolled:.1} s");
        }
    }

    /// Mitten im Zeitsprung angehalten: Die Jahre danach eilen nicht mit.
    #[test]
    fn a_leap_does_not_hurry_the_years_after_it() {
        let mut c = Clock::new(0.0, flat(0.0));
        c.push(10_000.0, flat(1.0));
        c.leap();
        (1..=40).for_each(|k| c.push(10_000.0 + k as f64 * 7.5, flat(1.0)));
        (0..60).for_each(|_| c.step(DT, true, 30.0));
        assert!(c.now() < 10_000.0);
        let mut after = 0.0;
        while c.rolling(false) {
            c.step(DT, false, 30.0);
            after += if c.now() > 10_000.0 { DT } else { 0.0 };
        }
        assert!((2.0..8.0).contains(&after), "{after:.1} s");
    }

    /// Ein Strich beim Ausrollen liegt sofort auf dem Bild und treibt die Zeit nicht an.
    #[test]
    fn a_stroke_while_rolling_out_does_not_hurry_the_world() {
        let mut c = Clock::new(0.0, flat(1.0));
        let mut out = Vec::new();
        (1..=20).for_each(|k| c.push(k as f64 * 15.0, flat(1.0)));
        (0..60).for_each(|_| c.step(DT, false, 60.0));
        let before = c.now();
        c.push(300.0, flat(2.0));
        assert!(c.heights(&mut out) && (out[0] - 2.0).abs() < 1e-6 && c.now() == before);
        for _ in 0..600 {
            let last = c.now();
            c.step(DT, false, 60.0);
            c.heights(&mut out);
            assert!(c.now() - last <= 1.01 * 60.0 * DT && (out[0] - 2.0).abs() < 1e-5);
        }
        assert!(c.now() == 300.0 && !c.rolling(false));
    }

    /// Ohne Ausrollen läuft sie beim gezeigten Stand aus und bleibt dort stehen.
    #[test]
    fn without_rollout_a_pause_ends_on_the_shown_state() {
        let mut c = Clock::new(0.0, flat(0.0));
        c.roll = false;
        (1..=40).for_each(|k| c.push(k as f64 * 15.0, flat(k as f32)));
        c.show(200.0, true);
        (0..60).for_each(|_| c.step(DT, true, 60.0));
        let mut last = c.now();
        for _ in 0..600 {
            c.step(DT, false, 60.0);
            assert!(c.now() >= last && c.now() <= 200.0);
            last = c.now();
        }
        assert!(c.settled() && !c.beyond() && (c.now() - 200.0).abs() < 1e-6, "{}", c.now());
        // Ein Strich in der Pause: Sein Stand liegt am Ende des Vorlaufs, hier 400 Jahre, und
        // kommt in rund 3 s.
        c.show(600.0, false);
        (0..200).for_each(|_| c.step(DT, false, 60.0));
        assert!(c.settled() && (c.now() - 600.0).abs() < 1e-3, "{} {}", c.now(), c.settle());
    }
}
