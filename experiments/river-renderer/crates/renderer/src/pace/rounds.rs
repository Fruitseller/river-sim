//! Prüft `Pace` mit Zwischenbildern an einem gedachten Rechner: ein CPU-Faden, eine GPU, die Aufträge der Reihe nach
//! rechnet, drei Flächen und ein Schirm, der jedes fertige Bild zum nächsten Bildwechsel zeigt. Keine echte Uhr, keine
//! GPU. Der Ablauf eines Zugs ist der aus dem Moduldoku von `pace`.

use std::cell::Cell;
use std::rc::Rc;

use super::*;
use crate::between::{Plan, Why};

const MS: f64 = 1e6;
/// CPU (ms) je Hälfte einer Szene und je zusammengesetztem Bild, GPU für dessen Kopie.
const HALF: f64 = 1.6;
const SHOW: f64 = 1.5;
const COPY: f64 = 0.35;
/// GPU (ms) für Tiefe und Bewegung, der Interpolator je Zwischenbild, MetalFX für seines.
const INPUTS: f64 = 0.3;
const MIDDLE: f64 = 1.0;
const METAL: f64 = 3.35;
/// Eine Scheibe des nächsten Weltstands (GPU, ms).
const SLICE: f64 = 4.25;

/// Letzter Bildwechsel eines Schirms (ns), bis 0,1 ms daneben gemeldet.
pub fn flip(now: f64, period: f64) -> f64 {
    (now / period).floor() * period + (now * 1e-6).sin() * 1e5
}

/// Eine Uhr, die nur weitergeht, wenn jemand sie stellt oder schläft.
pub struct Fake {
    now: Rc<Cell<f64>>,
    period: Rc<Cell<f64>>,
    /// Meldet jemand die Bildwechsel?
    known: bool,
}

impl Fake {
    pub fn new(hertz: f64) -> (Fake, Rc<Cell<f64>>) {
        let now = Rc::new(Cell::new(1e9));
        (Fake { now: now.clone(), period: Rc::new(Cell::new(1e9 / hertz)), known: true }, now)
    }
}

impl Time for Fake {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn flip(&self) -> Option<f64> {
        self.known.then(|| flip(self.now.get(), self.period.get()))
    }

    fn sleep_until(&self, at: f64) {
        self.now.set(self.now.get().max(at));
    }
}

/// Ein Bild auf dem Schirm: Bildwechsel (ns), der geplante, Beginn seines Zugs, Augenblick der Welt darin, Platz.
#[derive(Clone, Copy, Debug)]
struct Frame {
    flip: f64,
    due: f64,
    begun: f64,
    content: f64,
    slot: Slot,
    /// So viele Takte soll in seiner Runde jedes Bild stehen.
    ticks: usize,
}

/// Zeitpunkt (s) eines Wechsels und was seitdem gilt.
#[derive(Clone, Copy, Debug)]
struct Change {
    at: f64,
    between: usize,
    interval: f64,
    scale: f32,
}

struct Machine {
    pace: Pace,
    now: Rc<Cell<f64>>,
    /// Wirklicher Takt des Schirms (ns).
    period: Rc<Cell<f64>>,
    most: usize,
    /// Um diesen Anteil eines Bildwechsels wird eine Fläche später frei, als ihr Bild vom Schirm geht.
    late: f64,
    /// Anteil der Szene, der vor dem wartenden echten Bild rechnet.
    first: f64,
    /// So weit (ns) geht die Uhr der GPU vor.
    skew: f64,
    /// Der Interpolator (ms) je Zwischenbild. MetalFX: Nach jedem Neubeginn rechnet zwei Runden lang auch der eigene.
    middle: f64,
    metal: bool,
    fed: u32,
    /// Wann (s) die GPU nebenher einen Weltstand rechnet, eine Scheibe je Runde, und Ende (ns) der letzten.
    slices: Option<fn(f64) -> bool>,
    slice: f64,
    /// Die Runde ist entschieden, aber noch nicht zu Ende.
    closing: bool,
    /// Statt der Zwischenbilder kommt das vorige echte noch einmal.
    again: bool,
    /// Ab hier (s) hängt die CPU einmal so lange (ms) vor einem ersten Zwischenbild.
    hang: Option<(f64, f64)>,
    /// Ab hier (s) rechnet der Interpolator eine Runde lang so viel länger (ms).
    dear: Option<(f64, f64)>,
    /// Beginn (ns) des laufenden Zugs.
    turn: f64,
    /// Bis dahin (ns) hat die GPU zu tun.
    busy: f64,
    serial: u64,
    /// Zeitstempel unterwegs, und wie oft schon jemand danach sah: Gelesen sind sie beim zweiten Mal.
    stamps: Vec<(Work, Done, u32)>,
    /// Augenblick (ns) der letzten beiden Szenen.
    scenes: [f64; 2],
    frames: Vec<Frame>,
    changes: Vec<Change>,
    /// Zeitpunkte (s) echter Bilder ohne Zwischenbild wegen `Why::Gap`.
    uneven: Vec<f64>,
    missed: Missed,
    noise: u32,
}

impl Machine {
    fn new(hertz: f64, most: usize) -> Machine {
        Machine::with(hertz, most, true)
    }

    /// Wie außerhalb von macOS: Niemand meldet die Bildwechsel, und die GPU stempelt auf ihrer eigenen Uhr.
    fn blind(hertz: f64, most: usize) -> Machine {
        Machine { skew: 7e12, ..Machine::with(hertz, most, false) }
    }

    fn with(hertz: f64, most: usize, known: bool) -> Machine {
        let (mut time, now) = Fake::new(hertz);
        time.known = known;
        let period = time.period.clone();
        Machine {
            pace: Pace::with(Box::new(time), hertz, true, 0.5),
            now,
            period,
            most,
            late: 0.0,
            first: 0.35,
            skew: 0.0,
            middle: MIDDLE,
            metal: false,
            fed: 0,
            slices: None,
            slice: 0.0,
            closing: false,
            again: false,
            hang: None,
            dear: None,
            turn: 0.0,
            busy: 0.0,
            serial: 0,
            stamps: Vec::new(),
            scenes: [1e9; 2],
            frames: Vec::new(),
            changes: Vec::new(),
            uneven: Vec::new(),
            missed: Missed::default(),
            noise: 1,
        }
    }

    /// Sekunden seit dem Start.
    fn time(&self) -> f64 {
        self.now.get() * 1e-9 - 1.0
    }

    fn cpu(&self, ms: f64) {
        self.now.set(self.now.get() + ms * MS);
    }

    /// Reicht Arbeit ein, liefert ihr Ende.
    fn gpu(&mut self, ms: f64) -> f64 {
        self.busy = self.busy.max(self.now.get()) + ms * MS;
        self.busy
    }

    fn take(&mut self, scene: bool) -> Vec<(Work, Done)> {
        let now = self.now.get();
        for (work, done, seen) in &mut self.stamps {
            *seen += ((*work == Work::Scene) == scene && done.end <= now) as u32;
        }
        let read = self.stamps.extract_if(.., |s| s.2 >= 2);
        let skewed = |mut done: Done| {
            (done.from, done.end) = (done.from + self.skew, done.end + self.skew);
            done.passes.iter_mut().flatten().for_each(|t| *t += self.skew);
            done
        };
        read.map(|s| (s.0, skewed(s.1))).collect()
    }

    /// Holt eine der drei Flächen: Frei ist wieder eine, wenn das vorletzte Bild das davor abgelöst hat.
    fn acquire(&self) {
        if let [_, .., second, _] = self.frames[..] {
            self.now.set(self.now.get().max(second.flip + self.late * self.period.get()));
        }
    }

    fn show(&mut self, slot: Slot, content: f64) {
        if self.most > 0 {
            self.acquire();
        }
        self.cpu(SHOW);
        let from = self.now.get();
        let end = self.gpu(COPY);
        let period = self.period.get();
        let mut flip = (end / period).ceil() * period;
        if let Some(last) = self.frames.last() {
            flip = flip.max(((last.flip + 0.6 * period) / period).ceil() * period);
        }
        let ticks = (self.pace.rounds.slot / self.pace.period).round() as usize;
        self.frames.push(Frame { flip, due: self.pace.due(slot), begun: self.turn, content, slot, ticks });
        self.serial += 1;
        self.stamps.push((Work::Show, Done { serial: self.serial, ..Done::span(from, end) }, 0));
        self.pace.showing(self.serial, slot);
    }

    /// Bis `until` (s). `load(t, s)` = GPU (ms) der Szene, die bei t (s) beginnt, bei Auflösung s, `verdict(t)` = das
    /// Urteil über sie, wo Platz ist.
    fn run(&mut self, until: f64, load: impl Fn(f64, f64) -> f64, verdict: impl Fn(f64) -> Verdict) {
        while self.time() < until {
            self.pace.between(self.most);
            let now = self.time();
            if self.pace.rounds.turn == Turn::Middle(1)
                && let Some((_, ms)) = self.hang.take_if(|(from, _)| *from < now)
            {
                self.cpu(ms);
            }
            // Was nach dem letzten Bild einer Runde kommt (`Game::proceed`).
            if self.pace.rounds.turn == Turn::Scene {
                self.proceed();
            }
            let turn = self.pace.wait();
            self.turn = self.now.get();
            let round = self.pace.round();
            if let Turn::Middle(k) = turn {
                let [before, newest] = self.scenes;
                let phase = if self.again { 0.0 } else { round.phase(k) as f64 };
                self.show(Slot::Middle(k), before + (newest - before) * phase);
                continue;
            }
            self.proceed();
            let held = self.pace.held().then_some(self.scenes[1]);
            let [before, newest] = [self.scenes[1], self.now.get()];
            self.scenes = [before, newest];
            // Ohne den Schalter zeichnet das Spiel gleich auf die Fläche.
            if self.most == 0 {
                self.acquire();
            }
            self.noise = self.noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let scale = self.pace.scale().unwrap();
            let at = self.time();
            let ms = load(at, scale as f64) + (self.noise >> 24) as f64 / 255.0 - 0.5;

            // Nur wenn ein Bild wartet, geht die erste Hälfte voraus.
            self.cpu(HALF);
            let from = self.now.get().max(self.slice);
            let first = held.map(|_| self.gpu(ms * self.first));
            let handed = held.map(|_| self.now.get());
            self.cpu(HALF);
            self.serial += 1;
            let serial = self.serial;
            self.pace.begun(serial);
            let scenes = self.take(true);
            let mut changed = self.pace.measured(scenes.into_iter().map(|s| s.1));
            if let Some(content) = held {
                self.pace.hold();
                self.show(Slot::Held, content);
            }
            let then = self.now.get().max(self.slice);
            let end = self.gpu(ms * if held.is_some() { 1.0 - self.first } else { 1.0 });
            let (from, passes) = first.map_or((then, vec![[then, end]]), |t| (from, vec![[from, t], [then, end]]));
            self.stamps.push((Work::Scene, Done { serial, ms, from, end, handed, passes }, 0));

            let gap = ((newest - before) * 1e-9) as f32;
            let verdict = match (round.between, verdict(at)) {
                (0, _) => Verdict::Real(Why::Room),
                (n, Verdict::Between) if !(Plan { pictures: n as u32, interval: round.interval }).keeps(gap) => {
                    self.uneven.push(at);
                    Verdict::Real(Why::Gap)
                }
                (_, verdict) => verdict,
            };
            self.fed = match verdict {
                Verdict::Between => self.fed + 1,
                _ => 0,
            };
            if verdict == Verdict::Between {
                let own = self.middle * round.between as f64;
                let mut middle =
                    if self.metal && round.between == 1 { METAL + if self.fed < 3 { own } else { 0.0 } } else { own };
                if let Some((_, more)) = self.dear.take_if(|(from, _)| *from <= at) {
                    middle += more;
                }
                for (work, ms) in [(Work::Inputs, INPUTS), (Work::Middle, middle)] {
                    let from = self.now.get();
                    let end = self.gpu(ms);
                    self.stamps.push((work, Done::span(from, end), 0));
                }
            }
            self.again = verdict.repeats(round.between);
            if !self.pace.judged(verdict) {
                self.show(Slot::Alone, newest);
            }
            let parts = self.take(false);
            changed |= self.pace.composed(parts);
            let missed = self.pace.take_missed();
            self.missed.late += missed.late;
            self.missed.slipped += missed.slipped;
            self.missed.falls += missed.falls;
            self.closing = true;
            if changed {
                self.note();
            }
        }
    }

    /// Einmal je Runde: vielleicht eine Scheibe des nächsten Weltstands.
    fn proceed(&mut self) {
        if !std::mem::take(&mut self.closing) {
            return;
        }
        let Some(due) = self.slices else { return };
        let (before, slicing) = (self.pace.governor(), due(self.time()));
        self.pace.background(if slicing { SLICE } else { 0.0 });
        if slicing {
            self.slice = self.gpu(SLICE);
        }
        if !before.same(&self.pace.governor()) {
            self.note();
        }
    }

    fn note(&mut self) {
        let g = self.pace.governor();
        let (between, interval, scale) = (g.between(), g.interval(), g.scale());
        self.changes.push(Change { at: self.time(), between, interval, scale });
    }

    /// Was zwischen zwei Zeitpunkten (s) zu sehen war.
    fn seen(&self, from: f64, to: f64) -> Seen {
        let within = |f: &&Frame| (from..to).contains(&(f.flip * 1e-9 - 1.0));
        let frames: Vec<_> = self.frames.iter().filter(within).copied().collect();
        let gaps = frames.windows(2).map(|w| ((w[1].flip - w[0].flip) / self.period.get()).round() as usize).collect();
        // Dasselbe Bild noch einmal ist kein Schritt.
        let mut steps = frames.clone();
        steps.dedup_by_key(|f| f.content);
        let jerks = steps.windows(2).map(|w| ((w[1].flip - w[0].flip) - (w[1].content - w[0].content)).abs() / MS);
        let jerks: Vec<_> = jerks.collect();
        let real = frames.iter().filter(|f| !matches!(f.slot, Slot::Middle(_)));
        let ages: Vec<_> = real.map(|f| (f.flip - f.content) / MS).collect();
        let seconds = to - from;
        let seen = Seen {
            real: ages.len() as f64 / seconds,
            all: frames.len() as f64 / seconds,
            gaps,
            jerk: percentile(jerks.clone(), 0.95),
            worst: percentile(jerks, 1.0),
            age: [0.5, 0.95].map(|p| percentile(ages.clone(), p)),
        };
        // Steht nur bei einem Fehler im Protokoll.
        println!("{from}–{to} s: {seen} | {:?} {:?}", self.missed, self.pace.costs());
        println!("    {}", self.changes.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(", "));
        seen
    }

    /// Wie oft zwischen zwei Zeitpunkten (s) die Zahl der Zwischenbilder wechselte.
    fn flips(&self, from: f64, to: f64) -> usize {
        let before = self.changes.iter().rev().find(|c| c.at < from).map_or(0, |c| c.between);
        let counts =
            std::iter::once(before).chain(self.changed(from, to).iter().map(|c| c.between)).collect::<Vec<_>>();
        counts.windows(2).filter(|w| w[0] != w[1]).count()
    }

    /// Wechsel von Stufe oder Auflösung zwischen zwei Zeitpunkten (s).
    fn changed(&self, from: f64, to: f64) -> Vec<Change> {
        self.changes.iter().filter(|c| (from..to).contains(&c.at)).copied().collect()
    }
}

impl Seen {
    /// Bildwechsel, zu denen ein neues Bild fehlte, wenn jedes `ticks` Takte stehen soll.
    fn holes(&self, ticks: usize) -> usize {
        self.gaps.iter().map(|g| g.saturating_sub(ticks)).sum()
    }

    fn longest(&self) -> usize {
        self.gaps.iter().copied().max().unwrap_or(0)
    }
}

impl std::fmt::Display for Seen {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let mut gaps = [0; 9];
        self.gaps.iter().for_each(|g| gaps[(*g).min(8)] += 1);
        let Seen { real, all, jerk, worst, age: [mid, high], .. } = self;
        write!(
            f,
            "echt {real:.1}, gezeigt {all:.1}, Takte {gaps:?}, Ruck {jerk:.2}/{worst:.2}, Alter {mid:.1}/{high:.1}"
        )
    }
}

impl std::fmt::Display for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:.2}: {}× {:.1} ms {}", self.at, self.between, self.interval, self.scale)
    }
}

#[derive(Debug)]
struct Seen {
    /// Echte und alle Bilder je Sekunde.
    real: f64,
    all: f64,
    /// Abstände der Bilder in Takten.
    gaps: Vec<usize>,
    /// Wie weit (ms) der Schritt der Welt vom Schritt des Schirms abweicht, 95 %.
    jerk: f64,
    /// Dasselbe, der größte.
    worst: f64,
    /// Alter echter Bilder (ms): Median, 95 %.
    age: [f64; 2],
}

fn percentile(mut values: Vec<f64>, p: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(((values.len() as f64 - 1.0).max(0.0) * p).round() as usize).copied().unwrap_or(f64::NAN)
}

/// GPU-Zeit mit festem Anteil 55 %, `at` ms bei 0,67. Ohne Zwischenbilder laufen auf 120 Hz bis knapp 20 ms 60 echte
/// Bilder/s, darüber 40.
fn view(at: f64) -> impl Fn(f64, f64) -> f64 {
    move |_, s| at * (FIXED + (1.0 - FIXED) * (s / 0.67).powi(2))
}

fn always(_: f64) -> Verdict {
    Verdict::Between
}

/// Eine Ansicht mit 21 ms bei 0,67, wie auf dem M4 Max maximiert: 40 echte Bilder/s, 120 gezeigte, ohne Lücke.
#[test]
fn forty_become_a_hundred_and_twenty() {
    let mut m = Machine::new(120.0, 2);
    m.run(20.0, view(21.0), always);
    let seen = m.seen(4.0, 19.0);
    assert_eq!((seen.holes(1), seen.longest()), (0, 1));
    assert!((seen.real - 40.0).abs() < 0.5 && (seen.all - 120.0).abs() < 1.0, "{seen}");
    // Die Welt geht je Bild genau so weit wie die Zeit.
    assert!(seen.jerk < 0.7, "{seen}");
}

/// Der Schalter ändert nie, wie viele echte Bilder kommen, gleich wie viel eine Ansicht kostet: Er halbierte sonst
/// still, was er flüssiger machen soll.
#[test]
fn the_switch_keeps_the_rate_of_real_pictures() {
    // `known`: So viel hängt an der Auflösung, wie der Regler annimmt.
    let compared = |what: String, known: bool, load: &dyn Fn(f64, f64) -> f64| {
        let [plain, with] = [0, 2].map(|most| {
            let mut m = Machine::new(120.0, most);
            m.run(16.0, load, always);
            (m.seen(8.0, 15.0), m)
        });
        println!("{what}: {} gegen {}", with.0, plain.0);
        assert_eq!(with.1.pace.governor().interval(), plain.1.pace.governor().interval(), "{what}");
        assert!((with.0.real - plain.0.real).abs() < 0.3, "{what}: {} gegen {}", with.0, plain.0);
        assert_eq!(with.1.flips(6.0, 16.0), 0, "{what}: pendelt");
        // Ausgeschaltet gilt sofort die Wahl, die es ohne ihn auch gäbe.
        let mut both = [plain.1, with.1];
        both[1].most = 0;
        both[1].pace.between(0);
        let compare = |both: &[Machine; 2], far: i32| {
            let [plain, now] = both.each_ref().map(|m| m.pace.governor());
            let place = |g: Choice| SCALES.iter().position(|s| *s == g.scale()).unwrap() as i32;
            assert_eq!((now.between(), now.interval()), (0, plain.interval()), "{what}");
            assert!((place(now) - place(plain)).abs() <= far, "{what}: {} statt {}", now.scale(), plain.scale());
        };
        // Hängt anders viel daran, stimmt sofort nur die Stufe, die Auflösung nach ein paar Sekunden.
        compare(&both, if known { 1 } else { 9 });
        both.iter_mut().for_each(|m| m.run(26.0, load, always));
        compare(&both, 1);
    };
    for quarters in 4 * 8..=4 * 24 {
        let at = quarters as f64 / 4.0;
        compared(format!("{at} ms"), true, &view(at));
        // Hängt mehr oder weniger an der Auflösung, als der Regler annimmt, stimmt es abseits der Grenze.
        for fixed in [0.4, 0.75] {
            let load = |_: f64, s: f64| at * (fixed + (1.0 - fixed) * (s / 0.67).powi(2));
            if !(14.2..16.7).contains(&load(0.0, 0.5)) {
                compared(format!("{at} ms, davon {fixed} fest"), false, &load);
            }
        }
    }
    for (ms, s) in RECORDED {
        compared(format!("{ms} ms bei {s}"), true, &view(ms / view(1.0)(0.0, s)));
    }
}

/// Wo Zwischenbilder passen, kommen sie eine gute Sekunde nach der Wahl der Stufe, und dabei bleibt es.
#[test]
fn no_load_keeps_the_choice_waiting() {
    for quarters in 4 * 8..=4 * 24 {
        let at = quarters as f64 / 4.0;
        let [plain, m] = [0, 2].map(|most| {
            let mut m = Machine::new(120.0, most);
            m.run(12.0, view(at), always);
            m
        });
        println!("{at} ms");
        // Bei der kleinsten Auflösung muss Platz für sie sein.
        let (stage, least) = (m.pace.governor().interval(), view(at)(0.0, 0.5));
        let (n, price) = if stage < 17.0 { (1, 4.0) } else { (2, 3.0) };
        let room = stage - SPARE_MS - 0.3 - price - least;
        if room.abs() < 0.1 {
            continue;
        }
        assert_eq!(m.pace.governor().between(), if room > 0.0 { n } else { 0 }, "{at} ms");
        let settled = plain.changes.iter().rfind(|c| c.interval > 17.0).map_or(0.0, |c| c.at);
        if room > 0.0 {
            let first = m.changes.iter().find(|c| c.between == n).expect("nie welche");
            assert!(first.at < settled + 1.2, "{at} ms: {first} nach {settled}");
            let seen = m.seen(first.at + 0.2, 11.0);
            assert_eq!(seen.holes(1), 0, "{at} ms: {seen}");
        }
    }
}

/// Zum Vergleichen lässt sich 40 → 120 erzwingen, auch wo 60 echte Bilder liefen. Im Strich gilt es nicht.
#[test]
fn forty_can_be_forced() {
    for at in [9.0, 13.0, 18.0, 22.0] {
        let mut m = Machine::new(120.0, 2);
        m.pace.force(true);
        let stroke = |t: f64| (10.0..12.0).contains(&t);
        m.run(16.0, view(at), |t| if stroke(t) { Verdict::Real(Why::Stroke) } else { Verdict::Between });
        println!("{at} ms");
        let [before, during, after] = [m.seen(5.0, 9.9), m.seen(10.5, 11.9), m.seen(13.0, 15.0)];
        for seen in [before, after] {
            assert!((seen.real - 40.0).abs() < 0.5 && seen.holes(1) == 0, "{at} ms: {seen}");
        }
        assert!((during.real - if at < 20.0 { 60.0 } else { 40.0 }).abs() < 1.5, "{at} ms: {during}");
        m.pace.force(false);
        m.run(20.0, view(at), always);
        assert_eq!(m.pace.governor().interval() < 17.0, at < 20.0, "{at} ms");
    }
}

/// GPU-Zeit (ms) und Auflösung aus 47 Bildprotokollen: M4 Max, maximiert (3456×2104), Ansichten des Eigners.
#[rustfmt::skip]
const RECORDED: [(f64, f64); 47] = [
    (19.5, 0.72), (22.1, 0.67), (19.3, 0.62), (18.8, 0.68), (18.2, 0.57), (23.5, 0.65), (19.0, 0.70), (19.5, 0.61),
    (22.3, 0.64), (18.8, 0.71), (20.9, 0.60), (22.6, 0.65), (19.4, 0.73), (21.0, 0.63), (19.4, 0.63), (20.1, 0.74),
    (16.6, 0.53), (16.5, 0.57), (20.5, 0.75), (20.8, 0.62), (19.0, 0.65), (17.6, 0.66), (21.2, 0.63), (20.4, 0.68),
    (17.1, 0.63), (22.1, 0.68), (19.8, 0.69), (14.6, 0.51), (23.7, 0.67), (20.1, 0.70), (16.6, 0.59), (22.8, 0.66),
    (18.7, 0.67), (16.3, 0.54), (22.9, 0.67), (18.9, 0.67), (17.7, 0.58), (22.9, 0.66), (19.1, 0.72), (22.2, 0.68),
    (20.4, 0.64), (19.7, 0.71), (20.0, 0.61), (21.5, 0.65), (18.6, 0.70), (20.1, 0.62), (21.1, 0.63),
];

/// Diese Ansichten nacheinander, jede vier Sekunden: So springt die Last, wenn jemand durch die Welt fliegt.
#[test]
fn recorded_views_one_after_the_other() {
    let at = |t: f64| {
        let (ms, s) = RECORDED[(t / 4.0) as usize % RECORDED.len()];
        ms / view(1.0)(0.0, s)
    };
    let end = 4.0 * RECORDED.len() as f64;
    let [plain_run, m] = [0, 2].map(|most| {
        let mut m = Machine::new(120.0, most);
        m.run(end, |t, s| view(at(t))(t, s), always);
        m
    });
    let (plain, seen) = (plain_run.seen(1.0, end - 1.0), m.seen(1.0, end - 1.0));
    // Lücken gegen das Raster, das je Bild gilt: wo Zwischenbilder laufen, samt Ein- und Ausstieg. Die übrigen Bilder
    // kommen wie ohne den Schalter.
    let runs = |w: &[Frame]| w[0].flip > 2e9 && w.iter().any(|f| f.ticks == 1);
    let holes = |m: &Machine, between: bool| -> (usize, usize) {
        let pairs: Vec<_> = m.frames.windows(2).filter(|w| w[0].flip > 2e9 && runs(w) == between).collect();
        let gap = |w: &[Frame]| ((w[1].flip - w[0].flip) * 120e-9).round() as usize;
        (pairs.iter().map(|w| gap(w).saturating_sub(w[0].ticks.max(w[1].ticks))).sum(), pairs.len())
    };
    let [(few, of), alone, before] = [holes(&m, true), holes(&m, false), holes(&plain_run, false)];
    println!("{few} Lücken auf {of} Bilder, daneben {alone:?}, ohne den Schalter {before:?}");
    assert!(few * 200 < of && alone.0 <= before.0, "{few} auf {of}, {alone:?} statt {before:?}");
    assert!((seen.real / plain.real - 1.0).abs() < 0.01, "{seen} gegen {plain}");
    assert!(m.missed.falls == 0 && seen.jerk < 0.7, "{:?} {seen}", m.missed);
}

/// Auf eine Stufe festgelegt, sonst verglichen Prüfungen zwei verschiedene Takte.
fn staying(hertz: f64, most: usize) -> Machine {
    let mut m = Machine::new(hertz, most);
    m.pace.governor.stages = vec![m.pace.governor.stages[1]; 2];
    m
}

/// Was `later` nennt, ist der Unterschied am Schirm.
#[test]
fn the_named_delay_is_the_real_one() {
    for at in [8.0, 11.0, 21.0, 22.5, 24.0] {
        let [plain, with] = [0, 2].map(|most| {
            let mut m = Machine::new(120.0, most);
            m.run(20.0, view(at), always);
            m
        });
        assert_eq!(plain.pace.later(), None);
        let later = with.pace.later().expect("es laufen welche");
        let [a, b] = [&plain, &with].map(|m| m.seen(12.0, 19.0).age[0]);
        println!("{at} ms: {later:.1} genannt, {:.1} gesehen", b - a);
        assert!((b - a - later).abs() < 1.0, "{at} ms: {later} genannt, {a} → {b}");
    }
}

/// Laufen keine, sagt der Takt, warum.
#[test]
fn it_names_what_is_lacking() {
    let after = |hertz, at| {
        let mut m = Machine::new(hertz, 2);
        m.run(12.0, view(at), always);
        assert_eq!(m.pace.later(), None, "{hertz} Hz, {at} ms");
        m.pace.lack()
    };
    assert_eq!(after(60.0, 8.0), Lack::Screen);
    assert_eq!(after(120.0, 40.0), Lack::Load);
    let mut m = Machine::new(120.0, 2);
    m.late = 1.0;
    while m.missed.falls == 0 {
        assert!(m.time() < 60.0);
        m.run(m.time() + 0.1, view(21.0), always);
    }
    assert_eq!(m.pace.lack(), Lack::Locked);
    m.pace.on = false;
    assert_eq!(m.pace.lack(), Lack::Free);
}

/// Das echte Bild kommt nur um die Zwischenbilder später, um das, was der Interpolator davor rechnet, und um die Kopie des
/// vorigen mitten in seiner Szene.
#[test]
fn a_real_picture_is_late_by_the_known_delay() {
    for ms in [12.0, 16.0, 18.0, 20.0] {
        let [plain, with] = [0, 2].map(|most| {
            let mut m = staying(120.0, most);
            m.run(12.0, |_, _| ms, always);
            m.seen(5.0, 11.0)
        });
        assert_eq!((plain.holes(3), with.holes(1)), (0, 0), "{ms} ms");
        let known = 2.0 * 1000.0 / 120.0 + INPUTS + 2.0 * MIDDLE + COPY;
        for (a, b) in plain.age.iter().zip(&with.age) {
            assert!(b - a < known + 0.5, "{ms} ms: {plain} gegen {with}");
        }
    }
}

/// Eine einzelne Szene mit 40 ms: eine Lücke, dahinter ein Bild ohne Zwischenbilder (`Why::Gap`), dann geht es weiter,
/// ohne Rückfall und ohne andere Auflösung.
#[test]
fn a_single_long_scene_costs_one_gap() {
    for at in [21.0, 22.5, 24.0] {
        let load = |t: f64, s| if (8.0..8.025).contains(&t) { 40.0 } else { view(at)(t, s) };
        let mut m = Machine::new(120.0, 2);
        m.run(14.0, load, always);
        println!("{at} ms");
        let (during, after) = (m.seen(7.9, 8.4), m.seen(8.4, 13.0));
        assert!(during.longest() <= 4 && during.holes(1) <= 3 + 2, "{during}");
        assert_eq!((after.holes(1), m.missed.falls, m.changed(5.0, 14.0).len()), (0, 0, 0), "{after}");
    }
}

/// Alles kostet auf einmal 30 % mehr und bleibt so: Die Antwort kommt nicht später als ohne den Schalter, und sie
/// pendelt nicht. Reicht es nicht für Zwischenbilder, läuft es wie ohne ihn. Bei 24 ms sind das auch mit der kleinsten
/// Auflösung 25,3 ms je Bild: Da stauen sich die Bilder vor den Flächen, so oder so.
#[test]
fn a_lasting_load_is_answered_once() {
    for (at, noise) in [10.0, 16.0, 18.0, 21.0, 22.0, 24.0].into_iter().flat_map(|at| [1, 2, 3, 4].map(|n| (at, n))) {
        let load = |t: f64, s| view(at)(t, s) * if t > 8.0 { 1.3 } else { 1.0 };
        let [plain, m] = [0, 2].map(|most| {
            let mut m = Machine { noise, ..Machine::new(120.0, most) };
            m.run(60.0, load, always);
            m
        });
        println!("{at} ms, Rauschen {noise}");
        let (before, after) = (plain.seen(12.0, 59.0), m.seen(12.0, 59.0));
        let [was, changes] = [&plain, &m].map(|m| m.changed(8.0, 60.0));
        println!("    {after} gegen {before} / {}", changes.len());
        assert!(changes[0].at < 9.0, "{at} ms: {}", changes[0]);
        if let Some(was) = was.first() {
            assert!(changes[0].at < was.at + 0.1, "{at} ms: {} gegen {was}", changes[0]);
        }
        assert!(changes.len() <= 6 && m.flips(8.0, 60.0) <= 2, "{at} ms: pendelt");
        assert!(after.all > before.all - 0.1, "{at} ms: {after} gegen {before}");
        if m.pace.governor().between() > 0 {
            assert_eq!(after.holes(1), 0, "{at} ms: {after}");
            continue;
        }
        // Vor den Flächen wartet ein Bild hier erst nach seiner Szene, um deren CPU-Zeit ist es dann älter.
        for (a, b) in before.age.iter().zip(&after.age) {
            assert!(b - a < 2.0 * HALF + 0.7, "{at} ms: {after} gegen {before}");
        }
    }
}

/// Alle anderthalb Sekunden ein neuer Weltstand: Sein Bild bekommt keine Zwischenbilder, erscheint aber an seinem Platz,
/// nicht früher und nicht später, auch wenn es 4 ms mehr kostet, bei 8 ms mehr höchstens einen Takt später.
#[test]
fn a_new_world_state_keeps_the_grid() {
    let new = |t: f64| t > 8.0 && t % 1.5 < 0.025;
    let screens =
        [(120.0, 21.0), (120.0, 22.5), (120.0, 24.0), (120.0, 9.0), (120.0, 12.0), (144.0, 13.0), (240.0, 9.0)];
    for ((hertz, at), more) in screens.into_iter().flat_map(|v| [0.0, 2.0, 4.0, 8.0].map(|more| (v, more))) {
        let load = |t: f64, s| view(at)(t, s) + if new(t) { more } else { 0.0 };
        let mut m = Machine::new(hertz, 2);
        m.run(33.0, load, |t| if new(t) { Verdict::Begin(Why::Swap) } else { Verdict::Between });
        println!("{hertz} Hz, {at} ms, {more} mehr");
        let seen = m.seen(8.0, 32.0);
        assert!(m.pace.governor().between() > 0, "{hertz} Hz, {at} ms");
        assert_eq!((m.missed.falls, m.changed(8.0, 33.0).len()), (0, 0), "{hertz} Hz, {at} ms, {more} mehr");
        let held = m.frames.iter().filter(|f| f.slot == Slot::Held && f.flip > 9e9);
        let off: Vec<_> = held.map(|f| ((f.flip - f.due) * hertz * 1e-9).round() as i32).filter(|t| *t != 0).collect();
        println!("    daneben {off:?}");
        if more == 0.0 {
            assert!(off.is_empty() && seen.worst < 1.0, "{hertz} Hz, {at} ms: {off:?}, {seen}");
        }
        // Höchstens 33 ms: vier Takte bei 120 Hz.
        let longest = seen.longest() as f64 / hertz;
        assert!(longest < 0.034, "{hertz} Hz, {at} ms: {seen}");
        let late = if more < 8.0 { off.is_empty() } else { off.iter().all(|t| *t == 1) };
        assert!(late, "{hertz} Hz, {at} ms, {more} mehr: {off:?}");
        let rate = 1000.0 / m.pace.governor().interval();
        assert!((seen.real - rate).abs() < 0.5, "{hertz} Hz, {at} ms, {more} mehr: {seen} statt {rate:.1}");
    }
}

/// Der Interpolator von MetalFX kostet mehr, und nach jedem Neubeginn rechnet zwei Runden lang auch der eigene. Dafür
/// reichen Schätzung und Vorlauf.
#[test]
fn metalfx_starts_over_without_a_gap() {
    let new = |t: f64| t > 5.0 && t % 1.5 < 0.017;
    for at in [8.0, 10.0, 12.0, 13.0] {
        let mut m = Machine { metal: true, ..Machine::new(120.0, 2) };
        m.run(30.0, view(at), |t| if new(t) { Verdict::Begin(Why::Cut) } else { Verdict::Between });
        println!("{at} ms");
        let seen = m.seen(5.0, 29.0);
        assert_eq!((m.pace.governor().between(), m.missed.falls, seen.holes(2)), (1, 0, 0), "{at} ms: {seen}");
        assert_eq!((m.flips(0.0, 30.0), m.changed(12.0, 30.0).len()), (1, 0), "{at} ms");
    }
}

/// Im Zeitraffer rechnet die GPU je Weltstand eine Weile an Scheiben. Passen die nicht neben die Zwischenbilder, bleibt es
/// bei echten Bildern, statt je Stand zweimal zu wechseln. Danach kommen sie wieder.
#[test]
fn slices_of_the_next_state_do_not_flip_the_rate() {
    let lapse = |t: f64| (8.0..38.0).contains(&t) && t % 1.5 < 0.7;
    for at in [9.0, 12.0, 14.0, 18.0, 21.0, 22.0, 24.0] {
        let [plain, m] = [0, 2].map(|most| {
            let mut m = Machine { slices: Some(lapse), ..Machine::new(120.0, most) };
            m.run(60.0, view(at), always);
            m
        });
        println!("{at} ms");
        let (seen, before) = (m.seen(10.0, 37.0), plain.seen(10.0, 37.0));
        println!("    gegen {before}");
        assert!((seen.real / before.real - 1.0).abs() < 0.02, "{at} ms: {seen} gegen {before}");
        assert_eq!((m.missed.falls, plain.missed.falls), (0, 0));
        // Mit Zwischenbildern sind es immer 120, ohne sie immer nur die echten.
        let shown = m.changed(9.6, 37.0).iter().map(|c| c.between > 0).collect::<Vec<_>>();
        assert!(shown.windows(2).all(|w| w[0] == w[1]), "{at} ms: wechselt je Stand");
        assert!(!shown[0] || seen.holes(1) == 0, "{at} ms: {seen}");
        assert_eq!(m.flips(48.0, 60.0), 0, "{at} ms");
        assert_eq!(m.changes.iter().rfind(|c| c.at < 8.0).map(|c| c.between), m.changes.last().map(|c| c.between));
    }
}

/// Kostet der Interpolator mehr als geschätzt, merkt sich das der Regler: Er versucht es nicht alle paar Sekunden neu.
#[test]
fn a_dear_interpolator_is_not_tried_again_and_again() {
    let mut m = Machine { middle: 2.0, ..Machine::new(120.0, 2) };
    m.run(120.0, view(24.0), always);
    m.seen(1.0, 119.0);
    assert!(m.flips(0.0, 120.0) <= 4, "{} Wechsel", m.flips(0.0, 120.0));
}

/// Eine einzelne teure Runde, gleich nach dem Einschalten oder später, nimmt die Zwischenbilder nicht für Minuten weg.
#[test]
fn a_dear_round_does_not_lock_them_out() {
    let mut ran = 0;
    let loads = (24..=48).flat_map(|at| [1, 2, 3, 4].map(|n| (at as f64 * 0.5, n)));
    for (at, noise, metal) in loads.flat_map(|(at, noise)| [false, true].map(|m| (at, noise, m))) {
        let run = |dear| {
            let mut m = Machine { noise, metal, dear, ..Machine::new(120.0, 2) };
            m.run(20.0, view(at), always);
            m
        };
        let calm = run(None).pace.governor().between();
        ran += (calm > 0) as u32;
        for dear in [(0.0, 10.0), (0.0, 30.0), (8.0, 30.0), (8.0, 50.0)] {
            let m = run(Some(dear));
            let what = format!("{at} ms, Rauschen {noise}, MetalFX {metal}, {dear:?}");
            assert_eq!(m.pace.governor().between(), calm, "{what}: {:?}", m.changes);
        }
    }
    assert!(ran > 80, "{ran}");
}

/// Dasselbe ohne Rechner drumherum: 33 statt 3,35 ms in der ersten Runde.
#[test]
fn one_dear_round_says_little_about_the_next() {
    let (mut g, mut m) = (Governor::new(1000.0 / 120.0, 0.5), Middles::new(1000.0 / 120.0));
    (g.stage, g.mean) = (1, Some(20.0));
    (m.most, m.known) = (2, true);
    m.follow(&g, 1.0);
    m.follow(&g, 1.4);
    assert!(m.running());
    m.paid(2, 33.0);
    for k in 1..=20 {
        m.paid(2, 3.35);
        m.follow(&g, 1.4 + k as f64 * 0.025);
    }
    assert!(m.running(), "gemerkt: {:.1} ms", m.price(2));
}

/// Wechselt die Stufe, geht die Bewegung glatt weiter: Die Zwischenbilder verteilen, was der Übergang ausmacht.
#[test]
fn another_stage_does_not_jerk() {
    let load = |t: f64, s| view(if (10.0..25.0).contains(&t) { 9.0 } else { 21.5 })(t, s);
    let mut m = Machine::new(120.0, 2);
    m.run(40.0, load, always);
    let stages: Vec<_> = m
        .changed(5.0, 40.0)
        .windows(2)
        .filter(|w| w[0].between.min(w[1].between) > 0 && w[0].interval != w[1].interval)
        .map(|w| w[1].at)
        .collect();
    println!("{stages:?} {:?}", m.uneven);
    assert!(!stages.is_empty());
    for at in stages {
        let near = m.uneven.iter().filter(|t| (*t - at).abs() < 0.2).count();
        assert_eq!(near, 0, "bei {at} fällt eine Runde aus");
        let seen = m.seen(at - 0.2, at + 0.3);
        // Ein Takt Unterschied auf zwei Bilder verteilt, dazu der andere Vorlauf der neuen Szene.
        assert!(seen.worst < 0.5 * 1000.0 / 120.0 + 1.0 && seen.holes(1) == 0, "bei {at}: {seen}");
    }
}

/// Kommt die CPU zu spät, fallen Zwischenbilder aus. Das echte wartet nicht auf sie.
#[test]
fn a_late_cpu_drops_what_lies_between() {
    for at in [9.0, 21.0] {
        let mut m = Machine { hang: Some((8.0, 20.0)), ..Machine::new(120.0, 2) };
        m.run(12.0, view(at), always);
        println!("{at} ms");
        let (during, after) = (m.seen(7.9, 8.4), m.seen(8.4, 11.9));
        assert!(m.missed.late > 0 && m.missed.falls == 0, "{:?}", m.missed);
        assert!(during.longest() <= 4 && after.holes(1) == 0, "{during} / {after}");
        assert!((after.real - 1000.0 / m.pace.governor().interval()).abs() < 0.5, "{after}");
    }
}

/// Kommt etwas dazwischen (Fenster verdeckt, andere Größe), folgt die nächste Szene genau einen Abstand auf die vorige,
/// gleich welcher Zug schon geplant war.
#[test]
fn an_interruption_leaves_no_plan_behind() {
    for (at, turn) in [12.0, 21.0].into_iter().flat_map(|at| [Turn::Middle(1), Turn::Scene].map(|t| (at, t))) {
        let mut m = Machine::new(120.0, 2);
        m.run(12.0, view(at), always);
        assert!(m.pace.governor().between() > 0);
        while m.pace.rounds.turn != turn {
            m.run(m.time() + 1e-6, view(at), always);
        }
        let goal = m.pace.goal;
        m.pace.spare();
        assert!(m.pace.at.is_some());
        m.pace.interrupt();
        assert_eq!(m.pace.wait(), Turn::Scene);
        let (step, interval) = ((m.pace.goal - goal) / MS, m.pace.governor().interval());
        assert!((step - interval).abs() < 1.0, "{at} ms, {turn:?}: {step:.1} statt {interval:.1} ms");
    }
}

/// Eine Minute hinter einem verdeckten Fenster ist kein Ruckeln, ein Hänger danach schon.
#[test]
fn a_covered_window_does_not_count_as_slipping() {
    let mut m = Machine::new(120.0, 2);
    m.run(12.0, view(21.0), always);
    while m.pace.rounds.turn != Turn::Scene {
        m.run(m.time() + 1e-6, view(21.0), always);
    }
    let trouble = m.pace.rounds.trouble;
    m.pace.interrupt();
    m.cpu(60e3);
    assert_eq!(m.pace.wait(), Turn::Scene);
    assert_eq!(m.pace.take_missed(), Missed::default());
    assert!(m.pace.rounds.trouble <= trouble);
    m.cpu(100.0);
    assert_eq!(m.pace.wait(), Turn::Scene);
    assert!(m.pace.take_missed().slipped > 0);
}

/// Zwischenbilder beginnen so spät wie möglich, damit Ring und Oberfläche frisch sind. Früher nur, wenn sonst die
/// nächste Szene vor ihnen an der Reihe wäre.
#[test]
fn a_picture_between_begins_late() {
    let waits = |at: f64| {
        let mut m = Machine::new(120.0, 2);
        m.run(12.0, view(at), always);
        assert!(m.pace.governor().between() > 0);
        let late = m.frames.iter().filter(|f| f.flip > 6e9 && matches!(f.slot, Slot::Middle(_)));
        percentile(late.map(|f| (f.due - f.begun) / MS).collect(), 0.95)
    };
    let latest = MARGIN * 1000.0 / 120.0 + COMPOSE / MS;
    let [light, heavy] = [8.0, 21.0].map(waits);
    println!("{light:.1} und {heavy:.1} ms vor dem Bildwechsel");
    assert!(light < latest + 0.3 && heavy < latest + 1000.0 / 120.0, "{light} {heavy} {latest}");
}

/// Der Schirm zeigt nur noch 60 Bilder/s, meldet es aber nicht (Stromsparen): Rückfall, bevor es jemand stört, und
/// immer seltenere Versuche. Sagt es das Fenster, gibt es keine mehr.
#[test]
fn a_screen_that_slows_down_ends_it() {
    let mut m = Machine::new(120.0, 2);
    m.run(8.0, view(21.0), always);
    m.period.set(1e9 / 60.0);
    m.run(68.0, view(21.0), always);
    m.seen(8.0, 68.0);
    let changes = m.changed(8.0, 68.0);
    assert!(changes[0].between == 0 && changes[0].at < 8.6, "{}", changes[0]);
    assert!((1..=5).contains(&m.missed.falls), "{:?}", m.missed);

    let (time, scale) = (Fake { now: m.now.clone(), period: m.period.clone(), known: true }, m.pace.scale());
    m.pace.move_to(Box::new(time), 60.0);
    assert_eq!(m.pace.scale(), scale);
    m.run(80.0, view(21.0), always);
    let seen = m.seen(70.0, 79.0);
    assert!(m.changed(68.0, 80.0).iter().all(|c| c.between == 0) && seen.real == seen.all, "{seen}");
}

/// Welcher Schirm welche Zwischenbilder trägt: Alle Bilder müssen gleich viele ganze Takte stehen.
#[test]
fn every_screen_has_its_own_grid() {
    // Hertz, GPU (ms bei 0,67), Zwischenbilder, Takte je gezeigtem Bild.
    let screens = [
        (60.0, 14.0, 0, 1),
        (75.0, 20.0, 0, 2),
        (100.0, 12.0, 1, 1),
        (119.0, 21.5, 2, 1),
        (120.0, 10.0, 1, 1),
        (120.0, 21.0, 2, 1),
        (144.0, 13.0, 2, 1),
        (240.0, 6.0, 1, 2),
        (240.0, 10.0, 1, 2),
    ];
    for (hertz, at, between, ticks) in screens {
        let mut m = Machine::new(hertz, 2);
        m.run(60.0, view(at), always);
        println!("{hertz} Hz, {at} ms");
        let seen = m.seen(5.0, 59.0);
        assert_eq!(m.missed.falls, 0, "{hertz} Hz, {at} ms");
        assert_eq!(m.pace.governor().between(), between, "{hertz} Hz");
        assert_eq!(seen.holes(ticks), 0, "{hertz} Hz: {seen}");
        assert!(seen.jerk < 0.7, "{hertz} Hz: {seen}");
        if between == 0 {
            // Wo keine passen, ändert der Schalter nichts.
            let mut plain = Machine::new(hertz, 0);
            plain.run(60.0, view(at), always);
            let plain = plain.seen(5.0, 59.0);
            assert!(
                (seen.age[1] - plain.age[1]).abs() < 0.7 && seen.real == plain.real,
                "{hertz} Hz: {seen} gegen {plain}"
            );
        }
        // MetalFX kann nur die Mitte.
        let mut m = Machine::new(hertz, 1);
        m.run(12.0, view(at), always);
        assert_eq!(m.pace.governor().between(), between % 2, "{hertz} Hz");
    }
}

/// Größte Szene (ms), die 40 → 120 ohne Lücke trägt. Der Regler ist aus dem Spiel, nur der Ablauf zählt.
fn carries(late: f64, first: f64) -> f64 {
    let fits = |ms: f64| {
        let mut m = staying(120.0, 2);
        (m.late, m.first) = (late, first);
        for step in 0..160 {
            m.pace.governor.mean = Some(10.0);
            m.pace.rounds.trouble = 0.0;
            m.run(step as f64 * 0.05, |_, _| ms, always);
        }
        let seen = m.seen(4.0, 7.9);
        m.pace.governor().between() == 2 && seen.holes(1) * 100 <= seen.gaps.len()
    };
    (20..=50).map(|half| half as f64 / 2.0).take_while(|ms| fits(*ms)).last().unwrap_or(0.0)
}

/// Wofür die Szene in zwei Hälften geteilt ist, s. Moduldoku von `pace`: Käme das wartende Bild vor ihr, stünde die GPU
/// still, bis seine Fläche frei wird.
#[test]
fn two_halves_leave_the_gpu_to_the_scene() {
    let table =
        [0.0, 0.35, 0.5, 0.65].map(|first| (first, [0.0, 0.25, 0.5, 0.75, 1.0].map(|late| carries(late, first))));
    println!("{table:?}");
    let [whole, halves, ..] = table.map(|t| t.1);
    assert!(halves[0] >= 21.0 && halves[2] >= 21.0, "{halves:?}");
    assert!(halves[2] >= whole[2] + 4.0, "{whole:?} {halves:?}");
}

/// Wird eine Fläche erst einen ganzen Bildwechsel später frei, trägt es eine schwere Szene nicht: Dann bleibt es nach
/// kurzer Zeit bei echten Bildern.
#[test]
fn surfaces_that_come_back_late_end_it() {
    let mut m = Machine::new(120.0, 2);
    m.late = 1.0;
    m.run(60.0, view(21.0), always);
    m.seen(1.0, 59.0);
    assert!((1..=5).contains(&m.missed.falls), "{:?}", m.missed);
}

/// Im Strich geht jedes echte Bild gleich hinaus, nicht später als ganz ohne Zwischenbilder.
#[test]
fn a_stroke_has_no_delay() {
    let ms = |_: f64, _: f64| 18.0;
    let mut plain = staying(120.0, 0);
    plain.run(12.0, ms, always);
    let mut m = staying(120.0, 2);
    m.run(14.0, ms, |t| if (8.0..10.0).contains(&t) { Verdict::Real(Why::Stroke) } else { Verdict::Between });
    let (plain, stroke, after) = (plain.seen(5.0, 11.0), m.seen(8.2, 9.9), m.seen(10.2, 13.0));
    assert!(stroke.age[1] < plain.age[1] + 0.7, "{stroke} gegen {plain}");
    assert_eq!((stroke.holes(3), after.holes(1), m.missed.falls), (0, 0, 0));
}

/// Auch ein langer Strich läuft mit so vielen echten Bildern und so frisch wie ohne den Schalter, wenn der Regler frei
/// wählt.
#[test]
fn a_long_stroke_runs_as_without_the_switch() {
    for at in [9.0, 12.0, 16.0, 19.0, 21.0, 23.0] {
        let [plain, m] = [0, 2].map(|most| {
            let mut m = Machine::new(120.0, most);
            let stroke = |t: f64| (8.0..20.0).contains(&t);
            m.run(26.0, view(at), |t| if stroke(t) { Verdict::Real(Why::Stroke) } else { Verdict::Between });
            m
        });
        println!("{at} ms");
        let (stroke, before) = (m.seen(8.3, 19.9), plain.seen(8.3, 19.9));
        assert!((stroke.real - before.real).abs() < 0.3, "{at} ms: {stroke} gegen {before}");
        assert!(stroke.age[1] < before.age[1] + 0.7, "{at} ms: {stroke} gegen {before}");
        assert_eq!((m.flips(8.0, 26.0), m.missed.falls), (0, 0), "{at} ms");
    }
}

/// Aus heißt aus: Der Takt ist sofort wieder der ohne Zwischenbilder. An beginnt es von vorn.
#[test]
fn switched_off_nothing_is_left() {
    let mut m = Machine::new(120.0, 2);
    m.run(5.0, view(21.0), always);
    let round = m.pace.costs().round.expect("gemessen");
    let real = INPUTS + 2.0 * MIDDLE + 3.0 * COPY;
    assert!((round - real).abs() < 0.4, "{round} ms statt {real}");
    m.most = 0;
    m.run(8.0, view(21.0), always);
    assert_eq!((m.pace.costs(), m.pace.held(), m.pace.round().between), (Costs::default(), false, 0));
    let seen = m.seen(5.1, 7.9);
    assert!(seen.real == seen.all, "{seen}");
    m.most = 2;
    m.run(12.0, view(21.0), always);
    let seen = m.seen(9.0, 11.0);
    assert_eq!((seen.holes(1), m.pace.governor().between()), (0, 2), "{seen}");
}

/// Auch wer mitten in den Scheiben eines Weltstands ausschaltet, ist danach da, wo er ohne den Schalter wäre.
#[test]
fn switched_off_beside_a_slice_nothing_is_left() {
    let [plain, m] = [0, 2].map(|most| {
        let mut m = Machine { slices: Some(|t| (10.0..10.7).contains(&t)), ..Machine::new(120.0, most) };
        m.run(10.3, view(23.0), always);
        assert_eq!(m.changes.iter().any(|c| c.between > 0), most > 0);
        m.most = 0;
        m.run(12.0, view(23.0), always);
        let heavy = m.pace.governor();
        m.run(40.0, view(12.0), always);
        [heavy, m.pace.governor()].map(|g| (g.between(), g.interval(), g.scale()))
    });
    assert_eq!(m, plain);
    assert!(m[1].1 < 17.0, "{m:?}");
}

/// Ohne Uhr des Schirms läuft das Raster frei, auch wenn die gemeldete Bildrate nicht ganz stimmt. Nach einer langen
/// Szene findet es zurück, und ein zu langsamer Schirm fällt am Stau vor den Flächen auf.
#[test]
fn without_the_clock_of_the_screen() {
    for off in [1.0, 0.999, 1.001] {
        let mut m = Machine::blind(120.0, 2);
        m.period.set(1e9 / 120.0 * off);
        m.run(30.0, |t, s| if (8.0..8.025).contains(&t) { 40.0 } else { view(21.0)(t, s) }, always);
        println!("blind, Schirm {off}");
        let (before, after) = (m.seen(4.0, 7.9), m.seen(9.0, 29.0));
        assert_eq!((m.pace.governor().between(), m.missed.falls), (2, 0));
        assert!(before.holes(1) <= 1 && after.holes(1) <= 4, "{off}: {before} / {after}");
    }
    let mut m = Machine::blind(120.0, 2);
    m.run(8.0, view(21.0), always);
    m.period.set(1e9 / 60.0);
    m.run(30.0, view(21.0), always);
    println!("blind, 60 Hz");
    m.seen(8.0, 29.0);
    assert!(m.missed.falls > 0);
}

/// Ohne Uhr hält nur die Schlange der Fläche den Abstand, und die zeigt jedes Bild einen Takt lang. Wo sie zwei stehen
/// müssten, stünden sie sonst abwechselnd einen und drei.
#[test]
fn without_the_clock_every_picture_stands_as_long() {
    for (hertz, at) in [(165.0, 12.0), (165.0, 18.0), (165.0, 22.0), (240.0, 7.0), (240.0, 12.0), (240.0, 20.0)] {
        println!("blind, {hertz} Hz, {at} ms");
        let [plain, with] = [0, 2].map(|most| {
            let mut m = Machine::blind(hertz, most);
            m.period.set(1e9 / hertz * 1.0002);
            m.run(60.0, view(at), always);
            let (seen, g) = (m.seen(6.0, 59.0), m.pace.governor());
            let ticks = (g.interval() * hertz * 1e-3).round() as usize / (g.between() + 1);
            let odd = seen.gaps.iter().filter(|gap| **gap != ticks).count();
            println!("    {odd} von {} nicht {ticks}", seen.gaps.len());
            (odd, seen.gaps.len(), g.between())
        });
        // Echte Bilder allein rutschen ohne die Uhr auch sonst, wenn das Raster am Bildwechsel vorbeiläuft.
        let allowed = with.1 / 200 + if with.2 == 0 { plain.0 * 3 / 2 } else { 0 };
        assert!(with.0 < allowed, "{hertz} Hz, {at} ms: {} von {}, sonst {}", with.0, with.1, plain.0);
    }
}

/// Wartet die CPU zwischen den Hälften der Szene auf eine Fläche, steht die GPU. Das macht die Szene nicht teurer.
#[test]
fn waiting_for_a_surface_costs_no_resolution() {
    for (hertz, at) in [(144.0, 14.0), (120.0, 21.5)] {
        let mut m = Machine::blind(hertz, 2);
        m.period.set(1e9 / hertz * 1.001);
        m.run(60.0, view(at), always);
        println!("blind, {hertz} Hz, {at} ms");
        m.seen(10.0, 59.0);
        assert_eq!((m.pace.governor().between(), m.changed(10.0, 60.0).len()), (2, 0), "{hertz} Hz, {at} ms");
    }
}
