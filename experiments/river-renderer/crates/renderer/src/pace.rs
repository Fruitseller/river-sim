//! Gleichmäßiger Bildtakt: dynamische Renderauflösung und fester Abstand der Bilder.
//!
//! Zwei Teile, beide nötig. `Governor` regelt die interne Auflösung nach der gemessenen
//! GPU-Zeit so, dass sie sicher unter der Stufe bleibt (16,7 ms, sonst fest 25 ms, auf einer schwachen GPU zur Not
//! 33,3). `Pace`
//! hält den Abstand der Bilder darauf: Ein Schirm mit 120 Hz zeigt ein Bild, das 12 ms
//! braucht, sonst abwechselnd 8,3 und 16,7 ms, und das ruckelt trotz schneller GPU.
//!
//! Die Bilder beginnen so, dass die GPU `MARGIN` vor dem gewünschten Bildwechsel fertig
//! ist. Dafür kennt `Pace` unter macOS die Lage der Bildwechsel (`CVDisplayLink`) und das
//! Ende jedes Bilds auf der GPU, beides auf derselben Uhr. Ohne diese Uhr bleibt ein fester
//! Abstand der Bildanfänge.
//!
//! Wer Eingaben annimmt, wartet nicht hier, sondern in seiner Ereignisschleife, so lange `spare` es nennt: Was bis kurz
//! vor dem Beginn des Bilds ankommt, zeigt es dann schon. `wait` nimmt nur den Rest.
//!
//! Aufruf je Bild: `wait` (vor dem Holen der Fläche) → `Renderer::set_scale(scale())` →
//! zeichnen → `begun` → `measured` mit dem, was der `GpuTimer` inzwischen weiß.
//!
//! **Mit Zwischenbildern** (`between`, s. `crate::between`) zeigt eine Runde n + 1 Bilder in gleichem Abstand: n
//! Zwischenbilder, dann das echte, zu dem sie führen. Ist `g` der Bildwechsel, zu dem dieses ohne sie erschiene, und
//! `s` der Abstand, dann steht Zug k (`Turn::Middle`, zuletzt `Slot::Held`) ab g + (k − 1)·s auf der Phase k/(n + 1).
//! Das echte Bild kommt also um n·s später, dazu um das, was der Interpolator davor rechnet, und um die Kopie des vorigen
//! mitten in seiner Szene (`later`).
//!
//! ```text
//! 60 → 120:  g Mitte, +1 Takt echt                     40 → 120:  g ein Drittel, +1 zwei Drittel, +2 echt
//! ```
//!
//! Der Schirm hat drei Flächen, die des echten Bilds wird erst zu g frei. Wartete die nächste Szene darauf, blieben ihr
//! bei 40 → 120 höchstens 18 ms der GPU. Deshalb liegt das echte Bild MITTEN in der nächsten Szene (`Renderer::halves`):
//! erste Hälfte, echtes Bild, zweite Hälfte. Im Modell (`rounds.rs`) trägt das 21 ms Szene, auch wenn die Fläche erst
//! einen halben Takt später frei wird. Bei einem ganzen Takt sind es noch 15 ms, für mehr fällt der Regler zurück.
//!
//! Die Stufe wählt der Regler wie ohne Zwischenbilder (`middles.rs`): Laufen 60 echte Bilder/s, gibt es 60 → 120 oder nur
//! die 60, und 40 → 120 nur, wo auch sonst 40 liefen. Die Szene gibt dafür höchstens Auflösung ab.
//!
//! Nach einem Ereignis (`Verdict::Begin`) steht das neue echte Bild ohne Zwischenbilder an, und nichts hält ihm in der
//! Schlange der Fläche den Platz frei. Damit es nicht zu früh erscheint, kommt auf deren Plätzen das vorige noch einmal
//! (`Verdict::repeats`). Ein einzelner Platz bleibt leer: Früher als an seinem ist es dann nicht fertig.
//!
//! Ohne die Uhr des Schirms (nicht macOS) läuft das Raster frei mit seiner gemeldeten Bildrate. Die Schlange der Fläche
//! (Fifo) zeigt jedes Bild einen Takt lang und gleicht aus, was das Raster danebenliegt. Deshalb gibt es dort nur
//! Zwischenbilder, die genau einen Takt stehen. Zu späte Bilder zählen dann nur, wo die CPU sie bemerkt.
//!
//! Aufruf je Zug: `between` → `spare`, `wait` sagt, was dran ist → Szene: `round`, zeichnen, `begun`, `measured`, bei
//! `held` erst `hold`, dann das echte Bild zeigen, `judged` | Zwischenbild: zeigen → nach jedem gezeigten Bild
//! `showing`, je Runde einmal `composed`.

use std::collections::VecDeque;
use std::time::Duration;

use crate::between::{Verdict, Why};
use crate::timer::{Done, Ledger, Share, Work};

mod middles;
#[cfg(test)]
mod rounds;

use middles::Middles;
pub use middles::{Choice, Lack};

/// Stufen der internen Auflösung je Achse. Grob genug, dass ein Wechsel selten ist, fein
/// genug, dass man ihn nicht sieht (rund 15 % der Pixel je Schritt).
pub const SCALES: [f32; 7] = [0.5, 0.54, 0.58, 0.625, 0.67, 0.71, 0.75];
/// Auflösung am Start, wie `render_scale`. In Ruhe (`Governor::rest`) nie weniger, außer `CLEAR` erspart die letzte Stufe.
const FIRST: usize = 4;
/// So scharf genügt ein ruhendes Bild, wenn es dafür 40 statt 30 Bilder/s gibt: 0,625.
const CLEAR: usize = 3;
/// Abstand der Bilder (ms), den die schnelle Stufe mindestens hat; die langsame hat einen Schirmtakt mehr.
const FAST_MS: f64 = 16.0;
/// Die letzte hat mindestens diesen, für GPUs, denen auch die langsame nicht reicht: 30 gleichmäßige Bilder/s statt 40, von
/// denen jedes dritte zu spät kommt. Mit 60 Hz ist das schon die langsame.
const LAST_MS: f64 = 29.5;
/// So weit unter der Stufe soll die GPU bleiben, und ab hier wird sie zu langsam.
const SPARE_MS: f64 = 1.5;
const TIGHT_MS: f64 = 0.7;
/// Anteil der GPU-Zeit, der nicht an der internen Auflösung hängt (gemessen in F3:
/// 17,2 ms bei 0,67, 14,9 ms bei 0,54; im Spiel in F1 19,0 gegen 15,0 bei 0,5).
const FIXED: f64 = 0.55;
/// Glättung der GPU-Zeit (s).
const SMOOTH: f64 = 0.25;
/// So lange muss es zu langsam bzw. schnell genug sein, bevor sich etwas ändert (s).
const DOWN_AFTER: f64 = 0.3;
const SLOWER_AFTER: f64 = 1.0;
const UP_AFTER: f64 = 2.0;
const FASTER_AFTER: f64 = 3.0;
/// In Ruhe steigt die Auflösung so oft (s) um eine Stufe: von 0,5 auf 0,67 in einer Sekunde.
const REST_STEP: f64 = 0.25;
/// So lange (s) nach der letzten Scheibe eines Weltstands rechnet der Regler noch mit der nächsten. Im Zeitraffer kommt
/// der nächste Stand nach zwei bis vier Sekunden: Bis er vorbei ist, bleibt es bei derselben Wahl.
const QUIET: f64 = 6.0;
/// Bilder nach einem Wechsel, deren Zeit noch zur alten Auflösung gehört.
const BLIND: u32 = 6;
/// So viele Ausreißer in Folge zählen nicht.
const ODD: u32 = 3;
/// Fertig vor dem Bildwechsel, als Anteil eines Takts des Schirms.
const MARGIN: f64 = 0.35;

/// Größter Abstand (ms) echter Bilder, zwischen denen Zwischenbilder noch taugen: 40 Bilder/s, auch auf einem Schirm, der
/// sich mit 118 Hz meldet. Darunter legt die Szene je Bild zu viel Weg zurück.
pub const LONGEST_MS: f64 = 25.5;
/// So lange vorher (ns) beginnt die CPU ein Bild, das nur noch zusammenzusetzen ist: Eingaben holen, Oberfläche
/// bauen, einreichen.
const COMPOSE: f64 = 3e6;
/// Rückfall nach so vielen gestörten Runden. Jede Runde baut etwas ab: Ein Riese alle paar Sekunden zählt nicht.
const FALL: f64 = 5.0;
const CALM: f64 = 0.05;
/// Ist die Szene dabei auch noch zu teuer, sinkt ihre Auflösung schon nach so vielen.
const HURRY: f64 = 1.5;
/// Um so viele Takte rückt das Raster nach einem zu späten Bild höchstens auf einmal.
const PUSH: u32 = 3;
/// Glättung der gemessenen Kosten.
const COST: f64 = 0.1;

/// Wählt Stufe und Auflösung aus der GPU-Zeit. Rein: Zeiten kommen von außen.
#[derive(Clone, Debug)]
pub struct Governor {
    /// Abstand der Bilder je Stufe (ms): schnell, langsam und, wo der Schirm es hergibt, `LAST_MS`.
    stages: Vec<f64>,
    /// Darf es auf die letzte Stufe? S. `Pace::weak`.
    weak: bool,
    stage: usize,
    scale: usize,
    /// Kleinste erlaubte Auflösung, Stelle in `SCALES`.
    least: usize,
    mean: Option<f64>,
    blind: u32,
    /// Seit wann es zu langsam ist, und seit wann eine bessere Wahl passte (s).
    slow: Option<f64>,
    roomy: Option<f64>,
    /// Je Art der Verbesserung (Auflösung, Stufe): Zeitpunkt der letzten und wie viel Geduld
    /// die nächste braucht. Wer kurz danach zurück muss, versucht es erst nach der doppelten
    /// Zeit wieder. Getrennt, sonst wartet die schnelle Stufe, weil die Auflösung pendelte.
    raised: [f64; 2],
    patience: [f64; 2],
    /// Ausreißer in Folge.
    odd: u32,
    /// GPU-Zeit je Bild, die neben dem Bild anfällt (ms), und die Wahl davor.
    background: f64,
    before: Option<(usize, usize)>,
    /// Die letzte Arbeit nebenher (ms) und wann (s) sie noch lief.
    beside: (f64, f64),
    rest: Option<Rest>,
}

#[derive(Clone, Debug)]
struct Rest {
    /// Zeitpunkt (s) der letzten Stufe der Auflösung.
    last: f64,
    /// So scharf soll es werden (Stelle in `SCALES`): 0,67, oder was die letzte Stufe noch trägt.
    sharp: usize,
    /// Die Wahl, die in Bewegung galt: Stufe und Auflösung.
    before: (usize, usize),
}

impl Governor {
    /// `period` = Takt des Schirms (ms), `least` = kleinste Auflösung je Achse (`dyn_min`); es
    /// gilt die nächste Stufe darüber.
    pub fn new(period: f64, least: f32) -> Governor {
        let least = SCALES.iter().position(|s| *s >= least - 1e-3).unwrap_or(SCALES.len() - 1);
        let fast = (FAST_MS / period).ceil().max(1.0);
        let last = (LAST_MS / period).ceil();
        let ticks = [fast, fast + 1.0, last];
        Governor {
            stages: ticks[..if last > fast + 1.0 { 3 } else { 2 }].iter().map(|t| t * period).collect(),
            weak: false,
            stage: 0,
            scale: FIRST.max(least),
            least,
            mean: None,
            blind: 0,
            slow: None,
            roomy: None,
            raised: [f64::MIN; 2],
            patience: [1.0; 2],
            odd: 0,
            background: 0.0,
            before: None,
            beside: (0.0, f64::MIN),
            rest: None,
        }
    }

    /// Kleinste Auflösung, die auf dieser Stufe gerade erlaubt ist.
    fn floor(&self, stage: usize) -> usize {
        let most = if stage == 1 && self.last() > 1 { CLEAR } else { SCALES.len() };
        self.rest.as_ref().map_or(self.least, |r| self.least.max(r.sharp.min(most)))
    }

    fn last(&self) -> usize {
        if self.weak { self.stages.len() - 1 } else { 1 }
    }

    /// Je Bild: Bewegt sich nichts (`still`), geht es in Stufen auf mindestens 0,67, auch wenn
    /// dann weniger Bilder kommen; ein stehendes Bild soll scharf sein. Nur auf einer schwachen GPU
    /// unterbleibt, was auch in die letzte Stufe nicht passt: Das Wasser fließt weiter und soll nicht ruckeln. Und bevor
    /// es auf die letzte ginge, genügt `CLEAR`. Sobald sich etwas bewegt, gilt wieder die Wahl von vorher. `true` = Auflösung oder Stufe neu.
    pub fn rest(&mut self, still: bool, now: f64) -> bool {
        if !still {
            let Some(Rest { before: (stage, scale), .. }) = self.rest.take() else { return false };
            return self.scale > scale && self.turn(stage, scale);
        }
        let Some(mean) = self.mean.filter(|_| self.background == 0.0) else { return false };
        let before = (self.stage, self.scale);
        let Rest { last, sharp, .. } = *self.rest.get_or_insert(Rest { last: now, sharp: FIRST, before });
        if self.scale >= sharp.max(self.least) || now - last < REST_STEP {
            return false;
        }
        let to = self.scale + 1;
        let clear = self.stage == 1 && self.scale >= CLEAR;
        let stage = self.fitting(mean, to).filter(|&k| k < 2 || !clear).or((!self.weak).then_some(1));
        if let Some(rest) = &mut self.rest {
            rest.last = now;
            if stage.is_none() {
                rest.sharp = self.scale;
            }
        }
        stage.is_some_and(|stage| self.turn(stage, to))
    }

    /// Schnellste Stufe ab der jetzigen, in die diese Auflösung passt.
    fn fitting(&self, mean: f64, scale: usize) -> Option<usize> {
        (self.stage..=self.last()).find(|&k| self.predict(mean, scale) <= self.room(k))
    }

    /// Ist die GPU doch nicht schwach, gibt es die letzte Stufe nicht mehr.
    fn weak(&mut self, weak: bool) -> bool {
        self.weak = weak;
        self.stage > self.last() && self.turn(self.stage, self.scale)
    }

    /// Neue Wahl ohne Folgen für die Geduld.
    fn turn(&mut self, stage: usize, scale: usize) -> bool {
        let stage = stage.min(self.last());
        self.mean = self.mean.map(|m| self.predict(m, scale));
        (self.stage, self.scale) = (stage, scale);
        (self.slow, self.roomy, self.blind) = (None, None, BLIND);
        true
    }

    /// Ab dem nächsten Bild rechnet die GPU je Bild `ms` nebenher (Felder des nächsten
    /// Weltstands in Scheiben), 0 = nichts mehr. Macht sofort Platz, statt der Messung
    /// hinterherzulaufen: erst über die Auflösung, sonst fest auf einer langsameren Stufe. Danach
    /// gilt wieder die Wahl von vorher. Nur die letzte Stufe bleibt, bis `measured` Luft sieht: Im
    /// Zeitraffer wechselte die Bildrate sonst zweimal je Stand.
    pub fn background(&mut self, ms: f64) {
        if (ms > 0.0) == (self.background > 0.0) {
            self.background = ms;
            return;
        }
        self.background = ms;
        let Some(mean) = self.mean else { return };
        let to = match self.before.take() {
            Some((stage, scale)) if ms <= 0.0 => (if self.stage > 1 { self.stage } else { stage }, scale),
            _ => {
                self.before = Some((self.stage, self.scale));
                let stage = self.fitting(mean, self.least).unwrap_or(self.last());
                (stage, self.best(mean, stage).min(self.scale))
            }
        };
        self.turn(to.0, to.1);
    }

    pub fn scale(&self) -> f32 {
        SCALES[self.scale]
    }

    /// Abstand der Bilder (ms).
    pub fn interval(&self) -> f64 {
        self.stages[self.stage]
    }

    /// Geglättete GPU-Zeit (ms).
    pub fn mean(&self) -> Option<f64> {
        self.mean
    }

    /// Erwartete GPU-Zeit bei einer anderen Auflösung.
    fn predict(&self, mean: f64, scale: usize) -> f64 {
        let ratio = (SCALES[scale] / SCALES[self.scale]).powi(2) as f64;
        mean * (FIXED + (1.0 - FIXED) * ratio)
    }

    /// GPU-Zeit, die ein Bild in einer Stufe haben darf (ms).
    fn room(&self, stage: usize) -> f64 {
        self.stages[stage] - SPARE_MS - self.background
    }

    /// Größte Auflösung, die in die Stufe passt.
    fn best(&self, mean: f64, stage: usize) -> usize {
        let room = self.room(stage);
        (self.floor(stage)..SCALES.len()).rev().find(|&k| self.predict(mean, k) <= room).unwrap_or(self.floor(stage))
    }

    /// GPU-Zeit eines Bilds (ms), gemessen bei `now` (s). `true` = Auflösung oder Stufe neu.
    pub fn measured(&mut self, ms: f64, now: f64) -> bool {
        if self.background > 0.0 {
            self.beside = (self.background, now);
        }
        if self.blind > 0 {
            self.blind -= 1;
            return false;
        }
        // Einzelne Riesen (neuer Weltstand) sagen nichts über das nächste Bild; bleibt es
        // dabei, ist die Ansicht so teuer.
        self.odd = if self.mean.is_some_and(|m| ms > 2.0 * m) { self.odd + 1 } else { 0 };
        if (1..=ODD).contains(&self.odd) || ms > 3.0 * self.interval() {
            return false;
        }
        let k = (self.interval() * 1e-3 / SMOOTH).min(1.0);
        let mean = self.mean.map_or(ms, |m| m + (ms - m) * k);
        self.mean = Some(mean);

        let since = |mark: &mut Option<f64>, holds: bool| {
            *mark = holds.then(|| mark.unwrap_or(now));
            mark.map_or(0.0, |t| now - t)
        };
        let limit = self.interval() - TIGHT_MS - self.background;
        let tight = since(&mut self.slow, mean > limit);
        if tight > 0.0 {
            self.roomy = None;
            let floor = self.floor(self.stage);
            if self.scale > floor && tight >= DOWN_AFTER {
                let to = self.best(mean, self.stage).min(self.scale - 1);
                return self.change(self.stage, to, now, false);
            }
            // Auch die kleinste Auflösung reicht nicht: lieber fest langsamer als wechselnd.
            if self.stage < self.last() && self.scale == floor && tight >= SLOWER_AFTER {
                let to = self.best(mean, self.stage + 1);
                return self.change(self.stage + 1, to, now, false);
            }
            // Langsamer geht es nicht: Auch in Ruhe zählt jetzt der Takt.
            if self.weak && self.stage == self.last() && self.scale > self.least && tight >= DOWN_AFTER {
                if let Some(rest) = &mut self.rest {
                    rest.sharp = self.least;
                }
                let to = self.best(mean, self.stage).min(self.scale - 1);
                if let Some(rest) = &mut self.rest {
                    rest.sharp = to;
                }
                return self.change(self.stage, to, now, false);
            }
            return false;
        }
        // Solange nebenher gerechnet wird, bleibt es bei der Wahl: Das dauert keine Sekunde.
        if self.background > 0.0 {
            return false;
        }
        // Zurück auf die schnellere Stufe mit Luft, sonst eine Auflösung höher. Von der letzten nur, wenn dort auch die
        // nächste Scheibe noch Platz hat.
        let (beside, at) = self.beside;
        let beside = if self.stage > 1 && now - at < QUIET {
            // Auf einer schwachen GPU wächst die Scheibe mit dem Abstand der Bilder.
            beside * self.stages[self.stage - 1] / self.interval()
        } else {
            0.0
        };
        let faster = self.stage > 0
            && self.predict(mean, self.floor(self.stage - 1)) <= self.room(self.stage - 1) - 0.3 - beside;
        let sharper = self.scale + 1 < SCALES.len() && self.predict(mean, self.scale + 1) <= self.room(self.stage);
        let roomy = since(&mut self.roomy, faster || sharper);
        if faster && roomy >= FASTER_AFTER * self.patience[1] {
            return self.change(self.stage - 1, self.best(mean, self.stage - 1), now, true);
        }
        if sharper && !faster && roomy >= UP_AFTER * self.patience[0] {
            return self.change(self.stage, self.scale + 1, now, true);
        }
        false
    }

    fn change(&mut self, stage: usize, scale: usize, now: f64, better: bool) -> bool {
        let kind = (stage != self.stage) as usize;
        if better {
            self.raised[kind] = now;
        } else {
            let hasty = now - self.raised[kind] < 8.0;
            let patience = &mut self.patience[kind];
            *patience = if hasty { (*patience * 2.0).min(8.0) } else { (*patience * 0.5).max(1.0) };
        }
        self.turn(stage, scale)
    }
}

/// Bilder je gezeigter Dauer, in Takten des Schirms (Stelle 0 = ein Takt).
pub type Shown = [u32; 8];

/// Was als Nächstes dran ist.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Turn {
    /// Eine neue Runde: die nächste Szene, in ihrer Mitte das wartende echte Bild (`Pace::held`).
    #[default]
    Scene,
    /// Zwischenbild 1 … n zeigen, seine Phase nennt [`Round::phase`]. Nach einem Ereignis steht da statt seiner das
    /// vorige echte Bild noch einmal, s. [`Verdict::repeats`].
    Middle(usize),
}

/// Platz eines gezeigten Bilds in seiner Runde.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Middle(usize),
    /// Das echte, das die Zwischenbilder abgewartet hat. Es ist in der nächsten Szene dran.
    Held,
    /// Ein echtes, das gleich hinausgeht.
    Alone,
}

/// Die laufende Runde.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Round {
    /// Zwischenbilder vor dem neuen echten: 0, 1 oder 2.
    pub between: usize,
    /// Abstand (s), in dem das neue echte Bild auf das vorige folgen soll. Wechselt die Stufe, ist es noch einmal der
    /// alte: Den Unterschied verteilen die Zwischenbilder.
    pub interval: f32,
}

impl Round {
    /// Wo Zug `k` zwischen dem vorigen echten Bild (0) und dem neuen (1) steht.
    pub fn phase(&self, k: usize) -> f32 {
        k as f32 / (self.between + 1) as f32
    }
}

/// Was seit dem letzten Abholen schiefging.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Missed {
    /// Zwischenbilder, die ausfielen, weil die CPU zu spät kam.
    pub late: u32,
    /// Takte, um die das Raster nach hinten rückte.
    pub slipped: u32,
    /// Rückfälle auf nur echte Bilder.
    pub falls: u32,
}

/// Gemessene GPU-Zeiten (ms, geglättet) je Auftrag.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Costs {
    pub inputs: Option<f64>,
    pub middle: Option<f64>,
    pub show: Option<f64>,
    /// Alles zusammen je Runde, nur solange Zwischenbilder laufen.
    pub round: Option<f64>,
}

/// Ein gezeigtes Bild auf dem Weg zum Schirm.
struct Plate {
    /// Nummer im Timer von `between::Flow`.
    serial: u64,
    slot: Slot,
    round: u64,
    /// Bildwechsel, zu dem es erscheinen soll (ns).
    due: f64,
}

/// Alles, was es nur mit Zwischenbildern gibt.
#[derive(Default)]
struct Rounds {
    turn: Turn,
    /// Die laufende Runde: Nummer, Zwischenbilder, Abstand ihrer Bilder (ns).
    number: u64,
    between: usize,
    slot: f64,
    /// Geplanter Abstand (ns) ihrer Szene zur vorigen.
    gap: f64,
    /// Bildwechsel (ns), zu dem das wartende echte Bild erscheint.
    held: Option<f64>,
    /// Vom Ende der Szene bis zum Ende des ersten Bilds, das danach gezeigt wird (ns): ohne und mit Zwischenbildern.
    tail: [Option<f64>; 2],
    /// So lange (ns) braucht die CPU vom Beginn bis zur ersten Arbeit für die GPU und bis die ganze Szene aufgezeichnet
    /// ist.
    prelude: f64,
    record: f64,
    ledger: Ledger,
    plates: VecDeque<Plate>,
    /// Runde und Ende (ns) der letzten abgerechneten Szene, dahinter das Ende der letzten gemeldeten.
    scene: (u64, f64),
    heard: f64,
    /// GPU-Zeit (ms) neben der Szene seit der letzten, und Zwischenbilder darin.
    aside: (f64, usize),
    costs: Costs,
    /// Runden in Folge, in denen das echte Bild gleich hinausging.
    alone: u32,
    /// Um so viele Takte hängt der Schirm hinterher. Was vor `caught_up` (ns) erscheinen sollte, zählt nicht mehr.
    behind: u32,
    caught_up: f64,
    /// Seit der letzten Runde kam `interrupt`: Wie lange es bis zur nächsten dauert, sagt nichts über den Takt.
    broken: bool,
    /// Gestörte Runden, abklingend, und die letzte davon.
    trouble: f64,
    troubled: u64,
    missed: Missed,
}

impl Rounds {
    fn disturbed(&mut self, round: u64) {
        if round > self.troubled {
            self.troubled = round;
            self.trouble += 1.0;
        }
    }
}

/// Ein eingereichtes Bild.
struct Sent {
    /// Nummer im `GpuTimer`.
    serial: u64,
    /// Beginn (ns).
    start: f64,
    round: u64,
    /// Auflösung, Stelle in `SCALES`.
    scale: usize,
}

pub struct Pace {
    governor: Governor,
    middles: Middles,
    time: Box<dyn Time>,
    /// Takt des Schirms (ns).
    period: f64,
    on: bool,
    /// Schirm, auf den der Takt sich bezieht, s. `screen`.
    display: (Option<u32>, f64),
    /// Bildwechsel, für den die zuletzt geplante Szene gedacht ist (ns), und wo er ohne Verspätung läge.
    goal: f64,
    wanted: f64,
    /// Beginn des nächsten Zugs (ns), sobald er feststeht. Geplant wird je Zug nur einmal: Wer nach jedem Aufwachen neu
    /// zielte, verlöre mit jedem späten Wecker einen Bildwechsel.
    at: Option<f64>,
    /// Beginn der laufenden Szene (ns).
    start: f64,
    /// Szenen unterwegs.
    sent: VecDeque<Sent>,
    /// Beginn bis Ende auf der GPU, geglättet (ns).
    lead: f64,
    rounds: Rounds,
    /// Bildwechsel, zu dem das letzte fertige Bild erscheint, als Nummer des Takts.
    last_shown: Option<i64>,
    shown: Shown,
}

impl Pace {
    /// `display`: Kennung des Schirms (`CGDirectDisplayID`), `hertz` seine Bildrate. `on` =
    /// Schalter `dyn_scale`; ausgeschaltet zählt `Pace` nur mit. `least` = `dyn_min`.
    pub fn new(display: Option<u32>, hertz: f64, on: bool, least: f32) -> Pace {
        Pace { display: (display, hertz), ..Pace::with(Box::new(clock::Clock::start(display)), hertz, on, least) }
    }

    /// Auf diesem Schirm liegt das Fenster gerade (wie in `new`). Ist es ein anderer als bisher, gelten ab jetzt dessen
    /// Takt und Bildwechsel, die Auflösung bleibt.
    pub fn screen(&mut self, display: Option<u32>, hertz: f64) {
        if self.display != (display, hertz) {
            self.move_to(Box::new(clock::Clock::start(display)), hertz);
            self.display = (display, hertz);
        }
    }

    fn move_to(&mut self, time: Box<dyn Time>, hertz: f64) {
        let old = &self.governor;
        let mut new = Pace::with(time, hertz, self.on, SCALES[old.least]);
        new.middles.forced = self.middles.forced;
        (new.governor.scale, new.governor.mean, new.lead) = (old.scale, old.mean, self.lead);
        new.governor.weak = old.weak;
        *self = new;
    }

    fn with(time: Box<dyn Time>, hertz: f64, on: bool, least: f32) -> Pace {
        let period = 1e9 / hertz.clamp(24.0, 500.0);
        Pace {
            governor: Governor::new(period * 1e-6, least),
            middles: Middles::new(period * 1e-6),
            time,
            period,
            on,
            display: (None, hertz),
            goal: 0.0,
            wanted: 0.0,
            at: None,
            start: 0.0,
            sent: VecDeque::new(),
            lead: 0.0,
            rounds: Rounds::default(),
            last_shown: None,
            shown: Default::default(),
        }
    }

    /// Interne Auflösung fürs nächste Bild, `None` = Schalter `render_scale` gilt.
    pub fn scale(&self) -> Option<f32> {
        self.on.then(|| self.governor().scale())
    }

    /// Was der Regler gerade wählt, samt Zwischenbildern.
    pub fn governor(&self) -> Choice {
        self.middles.choice(&self.governor)
    }

    /// Je Bild: Ist die GPU deutlich langsamer als die, für die die Stufen gemacht sind (`GpuTimer::slow`)? Nur dann darf
    /// es auf die letzte Stufe. Anderen fehlen zu 40 Bildern/s nur im Zeitraffer 1 bis 2 ms, da wären 30 das größere Übel.
    pub fn weak(&mut self, weak: bool) {
        if self.governor.weak(weak) {
            self.middles.follow(&self.governor, self.rounds.scene.1 * 1e-9);
        }
    }

    /// S. `Governor::background`.
    pub fn background(&mut self, ms: f64) {
        let before = self.governor.background;
        self.governor.background(ms);
        self.middles.sliced(&self.governor, before);
    }

    /// S. `Governor::rest`, einmal je Bild.
    pub fn rest(&mut self, still: bool) -> bool {
        let changed = self.on && self.governor.rest(still, self.time.now() * 1e-9);
        if changed {
            self.middles.follow(&self.governor, self.rounds.scene.1 * 1e-9);
        }
        changed
    }

    /// Einmal je Runde, vor `wait`: So viele Zwischenbilder kann der Interpolator höchstens (0 = aus oder kaputt, 1 = nur
    /// die Mitte, 2 = auch Drittel). Wie viele es werden, steht in `round`. Ohne Takt (`dyn_scale` aus) gibt es keine.
    /// Mit 0 gilt sofort, was der Regler ohne sie gewählt hat.
    pub fn between(&mut self, most: usize) {
        let most = if self.on { most } else { 0 };
        if most == 0 && self.middles.most > 0 {
            self.interrupt();
            self.rounds = Rounds { missed: self.rounds.missed, ..Default::default() };
            self.sent.clear();
            let forced = self.middles.forced;
            self.middles = Middles::new(self.period());
            self.middles.forced = forced;
        }
        (self.middles.most, self.middles.known) = (most, self.time.flip().is_some());
    }

    /// 40 → 120 auch da, wo sonst 60 echte liefen, zum Vergleichen am Schirm (`between=3`).
    pub fn force(&mut self, on: bool) {
        self.middles.forced = on;
    }

    /// Um so viel (ms) erscheint ein echtes Bild derzeit später als ohne Zwischenbilder. `None` = es laufen keine.
    pub fn later(&self) -> Option<f64> {
        let now = self.governor();
        if now.between() == 0 || self.middles.idle || self.governor.rest.is_some() {
            return None;
        }
        let n = now.between();
        let wait = n as f64 * now.interval() / (n + 1) as f64;
        // So lange vor ihrem Bildwechsel beginnt eine Szene jetzt, und so lange ohne sie.
        let with = (self.before() - MARGIN * self.period) * 1e-6;
        let without = self.rounds.record * 1e-6 + self.governor.mean()?;
        Some(wait + with - without)
    }

    /// Weshalb der Takt keine vorsieht. Gilt nur, wenn `between` welche erlaubt und gerade keine laufen.
    pub fn lack(&self) -> Lack {
        if self.on { self.middles.lack(&self.governor) } else { Lack::Free }
    }

    /// Die Runde, die der letzte `Turn::Scene` begonnen hat.
    pub fn round(&self) -> Round {
        Round { between: self.rounds.between, interval: (self.rounds.gap * 1e-9) as f32 }
    }

    /// Wartet noch ein echtes Bild auf seinen Platz? Dann gehört es in die Mitte dieser Szene.
    pub fn held(&self) -> bool {
        self.rounds.held.is_some()
    }

    /// Bildwechsel, zu dem ein Bild der laufenden Runde erscheinen soll (ns, Uhr wie im `GpuTimer`).
    pub fn due(&self, slot: Slot) -> f64 {
        match slot {
            Slot::Middle(k) => self.goal + (k as f64 - 1.0) * self.rounds.slot,
            Slot::Held => self.rounds.held.unwrap_or(self.goal),
            Slot::Alone => self.goal,
        }
    }

    /// So lange (ns) dauert es von jetzt an noch bis dahin.
    pub fn until(&self, slot: Slot) -> f64 {
        self.due(slot) - self.time.now()
    }

    /// Das Urteil über das neue echte Bild. `true`: Es wartet. Nach einem Ereignis (`Verdict::Begin`) wartet es ohne
    /// Zwischenbilder auf denselben Platz, sonst käme es zu früh und die Bewegung spränge. `false`: Es geht gleich hinaus
    /// (`Slot::Alone`), etwa im Strich.
    pub fn judged(&mut self, verdict: Verdict) -> bool {
        let slack = self.slack();
        let r = &mut self.rounds;
        let waits = r.between > 0 && !matches!(verdict, Verdict::Real(_));
        if waits {
            r.alone = 0;
            r.held = Some(self.goal + r.between as f64 * r.slot);
            let fills = verdict == Verdict::Between || verdict.repeats(r.between);
            r.turn = if fills { Turn::Middle(1) } else { Turn::Scene };
        } else {
            r.alone += 1;
            if slack {
                (r.behind, r.caught_up) = (0, self.goal);
            }
        }
        self.middles.idle = r.alone > 1 && verdict != Verdict::Real(Why::Room);
        waits
    }

    /// Bleibt hinter einem echten Bild, das gleich hinausgeht, Platz, in dem ein Rückstand vergeht? Kommt zu jedem
    /// Bildwechsel eins (60 Hz), bleibt er in der Schlange der Fläche stehen, und jedes ist um einen Takt älter.
    fn slack(&self) -> bool {
        self.governor().interval() * 1e6 > 1.5 * self.period
    }

    /// Unmittelbar bevor das wartende Bild an der Reihe ist. Soll jedes mehrere Takte stehen (240 Hz), hält ihm die
    /// Schlange der Fläche seinen Platz nicht frei: Dann wartet es hier, bis es nicht mehr zu früh erscheinen kann.
    pub fn hold(&self) {
        if let Some(due) = self.rounds.held.filter(|_| self.rounds.slot > 1.5 * self.period) {
            self.time.sleep_until(due - 0.9 * self.period);
        }
    }

    /// Ein Bild ist eingereicht. `serial` = seine Nummer aus `between::Flow::show`.
    pub fn showing(&mut self, serial: u64, slot: Slot) {
        if self.middles.most == 0 {
            return;
        }
        let due = self.due(slot);
        let r = &mut self.rounds;
        if slot == Slot::Held {
            r.held = None;
        }
        r.plates.push_back(Plate { serial, slot, round: r.number, due });
        if r.plates.len() > 32 {
            r.plates.pop_front();
        }
    }

    /// Es gibt nichts mehr zu zeigen, was gewartet hat (Fenster verdeckt, andere Größe): Als Nächstes kommt eine Szene.
    pub fn interrupt(&mut self) {
        let r = &mut self.rounds;
        // Der Beginn eines verworfenen Zwischenbilds gilt nicht für sie. War schon sie geplant, bleibt es dabei: Ein
        // zweites `aim` ließe eine Runde aus.
        if r.turn != Turn::Scene {
            self.at = None;
        }
        (r.turn, r.held, r.behind, r.caught_up) = (Turn::Scene, None, 0, self.goal);
        r.broken = true;
    }

    /// Einmal je Runde, nach `measured`: was die GPU neben den Szenen fertig hat (`between::Flow::take_times`). `true` =
    /// neue Auflösung oder Stufe.
    pub fn composed(&mut self, parts: impl IntoIterator<Item = (Work, Done)>) -> bool {
        if self.middles.most == 0 {
            return false;
        }
        let (slack, before) = (self.slack(), self.governor());
        for (work, done) in parts {
            let plate = self.rounds.plates.iter().find(|p| work == Work::Show && p.serial == done.serial);
            if let Some(&Plate { slot, round, due, .. }) = plate {
                let known = self.time.flip().is_some();
                let r = &mut self.rounds;
                if known && !(slack && slot == Slot::Alone) && due >= r.caught_up && done.end > due {
                    r.behind = r.behind.max(((done.end - due) / self.period).ceil() as u32);
                    r.disturbed(round);
                }
                self.count(done.end);
            }
            self.rounds.ledger.add(work, &done);
        }
        // Bis zum Ende der letzten Szene ist alles gemeldet, was davor lag.
        let shares = self.rounds.ledger.settle(self.rounds.heard);
        for share in shares {
            self.settled(share);
        }
        // Hat der Regler eben selbst geantwortet, gilt der Rückstand noch der alten Wahl.
        let mut changed = !before.same(&self.governor());
        let most = if self.middles.dear(&self.governor) { HURRY } else { FALL };
        if !changed && self.middles.running() && self.rounds.trouble >= most {
            self.rounds.missed.falls += self.middles.fall(&self.governor) as u32;
            changed = true;
        }
        if changed || !self.middles.running() {
            (self.rounds.trouble, self.rounds.troubled) = (0.0, self.rounds.number + 1);
        }
        changed
    }

    /// Ein Auftrag mit der GPU-Zeit, die ihm allein gehört.
    fn settled(&mut self, share: Share) {
        let smooth = |mean: &mut Option<f64>, new: f64| *mean = Some(mean.map_or(new, |m| m + (new - m) * COST));
        let r = &mut self.rounds;
        if share.work == Work::Scene {
            // Zwischen zwei Szenen liegt genau eine Runde. Unvollständige sagen nichts über ihre Kosten.
            let (ms, shown) = std::mem::take(&mut r.aside);
            if shown > 0 && shown == self.middles.choice(&self.governor).between() && !self.middles.shares() {
                self.middles.paid(shown, ms);
            }
            r.costs.round = self.middles.cost(&self.governor);
            while self.sent.front().is_some_and(|s| s.serial < share.serial) {
                self.sent.pop_front();
            }
            let Some(sent) = self.sent.pop_front_if(|s| s.serial == share.serial) else { return };
            r.scene = (sent.round, share.end);
            // Ohne Uhr des Schirms stempelt auch die GPU auf ihrer eigenen.
            let own = r.prelude + share.ms * 1e6;
            self.led(if self.time.flip().is_some() { share.end - sent.start } else { own });
            // Der Regler rechnet mit seiner eigenen Auflösung weiter, als liefen keine Zwischenbilder.
            let weight = |k: usize| FIXED + (1.0 - FIXED) * (SCALES[k] / SCALES[FIRST]).powi(2) as f64;
            let ms = share.ms * weight(self.governor.scale) / weight(sent.scale);
            self.governor.measured(ms, share.end * 1e-9);
            self.middles.follow(&self.governor, share.end * 1e-9);
            return;
        }
        r.aside.0 += share.ms;
        match share.work {
            Work::Inputs => smooth(&mut r.costs.inputs, share.ms),
            Work::Middle => smooth(&mut r.costs.middle, share.ms),
            _ => smooth(&mut r.costs.show, share.ms),
        }
        let Some(k) = r.plates.iter().position(|p| share.work == Work::Show && p.serial == share.serial) else {
            return;
        };
        let plate = r.plates.remove(k).expect("eben gefunden");
        let middle = matches!(plate.slot, Slot::Middle(_));
        r.aside.1 += middle as usize;
        if plate.round == r.scene.0 && matches!(plate.slot, Slot::Middle(1) | Slot::Alone) {
            smooth(&mut r.tail[middle as usize], (share.end - r.scene.1).max(0.0));
        }
    }

    /// Kosten der Zwischenbilder, fürs Protokoll.
    pub fn costs(&self) -> Costs {
        self.rounds.costs
    }

    pub fn take_missed(&mut self) -> Missed {
        std::mem::take(&mut self.rounds.missed)
    }

    /// So lange kann die Ereignisschleife noch schlafen, bevor `wait` an der Reihe ist. `None` = jetzt.
    pub fn spare(&mut self) -> Option<Duration> {
        if !self.on {
            return None;
        }
        self.left(self.time.now())
    }

    fn left(&mut self, now: f64) -> Option<Duration> {
        let left = self.plan(now) - now - SPIN.as_nanos() as f64;
        (left >= 1.0).then(|| Duration::from_nanos(left as u64))
    }

    /// Wartet auf den Beginn des nächsten Zugs und nennt ihn. Ein Zwischenbild, für das es zu spät ist, fällt aus, ein
    /// neues echtes nie. Ohne Zwischenbilder ist es immer die nächste Szene.
    pub fn wait(&mut self) -> Turn {
        loop {
            let turn = self.rounds.turn;
            let now = self.time.now();
            if turn == Turn::Scene {
                self.start = now;
                if !self.on {
                    return turn;
                }
            }
            let at = self.begin(now);
            self.time.sleep_until(at);
            let now = self.time.now();
            let Turn::Middle(k) = turn else {
                self.start = now;
                self.open();
                return turn;
            };
            self.rounds.turn = if k < self.rounds.between { Turn::Middle(k + 1) } else { Turn::Scene };
            if now < self.due(Slot::Middle(k)) - MARGIN * self.period {
                return turn;
            }
            self.rounds.missed.late += 1;
            self.rounds.disturbed(self.rounds.number);
        }
    }

    /// Nimmt den geplanten Beginn heraus. Liegt er mehr als einen Abstand zurück, etwa weil das Fenster verdeckt war, gilt
    /// er nicht mehr. Nur hier: Fragte `left` neu, schliefe eine Schleife, die immer zu spät aufwacht, ohne je zu zeichnen.
    fn begin(&mut self, now: f64) -> f64 {
        let interval = self.governor().interval() * 1e6;
        self.at = self.at.filter(|at| *at > now - interval);
        let at = self.plan(now);
        self.at = None;
        at
    }

    /// Legt den Beginn des nächsten Zugs fest (ns). Wie oft die Ereignisschleife danach fragt und wie spät sie aufwacht,
    /// ändert ihn nicht.
    fn plan(&mut self, now: f64) -> f64 {
        if let Some(at) = self.at {
            return at;
        }
        let at = match self.rounds.turn {
            Turn::Scene => self.aim(now, self.time.flip()),
            Turn::Middle(k) => {
                // So spät wie möglich, damit Ring und Oberfläche frisch sind, aber alle vor der nächsten Szene: Was
                // nach ihr eingereicht ist, wartet auf sie.
                let r = &self.rounds;
                let last = self.due(Slot::Middle(k)) - MARGIN * self.period - COMPOSE;
                let scene = self.goal + (r.between + 1) as f64 * r.slot - self.before();
                last.min(scene - (r.between - k + 1) as f64 * COMPOSE)
            }
        };
        *self.at.insert(at)
    }

    /// Eine neue Runde beginnt, ihr Bildwechsel steht in `goal`.
    fn open(&mut self) {
        let now = self.governor();
        let n = now.between();
        let slot = now.interval() * 1e6 / (n + 1) as f64;
        let queued = self.middles.most > 0 && !self.slack();
        let r = &mut self.rounds;
        let slipped = ((self.goal - self.wanted) / self.period).round();
        // Vor der ersten gab es noch kein Raster, und eine Unterbrechung ist kein Ruckeln.
        let broken = std::mem::take(&mut r.broken);
        if slipped > 0.0 && r.number > 0 && (r.between > 0 || queued) {
            if !broken {
                r.missed.slipped += slipped as u32;
                r.disturbed(r.number + 1);
            }
            (r.behind, r.caught_up) = (0, self.goal);
        }
        r.trouble = (r.trouble - CALM).max(0.0);
        (r.number, r.between, r.slot, r.turn) = (r.number + 1, n, slot, Turn::Scene);
    }

    /// So lange (ns) vor dem Bildwechsel beginnt eine Szene.
    fn before(&self) -> f64 {
        let margin = MARGIN * self.period;
        if self.middles.most == 0 {
            return self.lead + margin;
        }
        let (r, now) = (&self.rounds, self.governor());
        let n = now.between();
        // Im Strich rechnet kein Interpolator, dafür gibt es auch keinen Vorlauf. Ein einzelnes Bild ohne ihn zählt nicht.
        let middle = n > 0 && (r.between != n || r.alone < 2);
        let guess = if middle { self.middles.price(n) * 1e6 } else { 0.0 };
        let mut lead = self.lead + r.tail[middle as usize].unwrap_or(guess);
        if n > 0 {
            // Noch früher bringt nichts: Da rechnet die GPU an der vorigen Runde.
            lead = lead.min(now.interval() * 1e6 + r.prelude);
        }
        if r.held.is_some() {
            // Das wartende Bild kommt erst dran, wenn diese Szene aufgezeichnet ist.
            lead = lead.max(r.slot + COMPOSE + r.record);
        }
        lead + margin
    }

    /// Beginn der nächsten Szene (ns), dazu ihr Bildwechsel in `goal`. `phase` = ein Bildwechsel des Schirms.
    fn aim(&mut self, now: f64, phase: Option<f64>) -> f64 {
        let choice = self.governor();
        let interval = choice.interval() * 1e6;
        let before = self.before();
        let last = self.goal;
        self.goal = match self.rounds.held {
            Some(due) => due + self.rounds.slot,
            None => self.goal + interval,
        };
        (self.wanted, self.rounds.gap) = (self.goal, self.goal - last);
        // Der Schirm hängt hinterher: Eine Lücke holt ihn ein und gibt der GPU Zeit, es auch zu tun.
        if choice.between() > 0 || !self.slack() {
            self.goal += self.rounds.behind.min(PUSH) as f64 * self.period;
        }
        // Zu spät dran oder noch kein Takt: auf den nächsten erreichbaren Bildwechsel.
        if self.goal - before < now - 0.25 * self.period || self.goal - before > now + 2.0 * interval {
            self.goal = now + before;
        }
        if let Some(phase) = phase {
            self.goal = phase + ((self.goal - phase) / self.period - 0.25).ceil() * self.period;
        }
        self.goal - before
    }

    /// Das Bild `serial` (Nummer im `GpuTimer`) ist eingereicht.
    pub fn begun(&mut self, serial: u64) {
        let Rounds { number: round, .. } = self.rounds;
        self.sent.push_back(Sent { serial, start: self.start, round, scale: self.governor().scale });
        if self.middles.most > 0 {
            let took = self.time.now() - self.start;
            self.rounds.record += (took - self.rounds.record) * COST;
        }
        if self.sent.len() > 16 {
            self.sent.pop_front();
        }
    }

    /// Gemessene Szenen (`GpuTimer::take_ends`). `true` = neue Auflösung oder Stufe. Mit Zwischenbildern rechnet erst
    /// `composed` sie ab.
    pub fn measured(&mut self, frames: impl IntoIterator<Item = Done>) -> bool {
        let mut changed = false;
        for done in frames {
            if self.middles.most > 0 {
                let r = &mut self.rounds;
                let start = self.sent.iter().find(|s| s.serial == done.serial).map(|s| s.start);
                let first = done.handed.zip(start).map_or(r.record, |(at, start)| at - start);
                r.prelude += (first - r.prelude) * COST;
                r.ledger.add(Work::Scene, &done);
                r.heard = done.end;
                continue;
            }
            while self.sent.front().is_some_and(|s| s.serial < done.serial) {
                self.sent.pop_front();
            }
            if let Some(start) = self.sent.front().filter(|s| s.serial == done.serial).map(|s| s.start) {
                self.led(done.end - start);
            }
            self.count(done.end);
            if self.on {
                changed |= self.governor.measured(done.ms, done.end * 1e-9);
            }
        }
        changed
    }

    /// So lange (ns) brauchte ein Bild vom Beginn bis zu seinem Ende auf der GPU.
    fn led(&mut self, lead: f64) {
        // Steigt schnell, fällt langsam: Zu spät fertig kostet einen ganzen Takt.
        let k = if lead > self.lead { 0.25 } else { 0.03 };
        if (0.0..10.0 * self.period).contains(&lead) {
            self.lead += (lead - self.lead) * if self.lead == 0.0 { 1.0 } else { k };
        }
    }

    /// Zählt, wie lange das vorige Bild stand, wenn dieses bei `end` (ns) fertig war.
    fn count(&mut self, end: f64) {
        let Some(phase) = self.time.flip() else { return };
        let mut at = ((end - phase) / self.period).ceil() as i64 + (phase / self.period).round() as i64;
        if let Some(last) = self.last_shown {
            at = at.max(last + 1);
            let gap = (at - last).clamp(1, self.shown.len() as i64);
            self.shown[gap as usize - 1] += 1;
        }
        self.last_shown = Some(at);
    }

    /// Wie lange die Bilder seit dem letzten Aufruf zu sehen waren (leer ohne Uhr des Schirms).
    pub fn take_shown(&mut self) -> Shown {
        std::mem::take(&mut self.shown)
    }

    /// Takt des Schirms (ms).
    pub fn period(&self) -> f64 {
        self.period * 1e-6
    }

    /// Eine Zeile fürs Protokoll.
    pub fn describe(&mut self) -> String {
        let shares = shares(&self.take_shown(), self.period());
        let scale = self.scale().map_or("fest".into(), |s| format!("{s}"));
        format!("gezeigt {shares} | Auflösung {scale}, Takt {:.1} ms", self.governor().interval())
    }
}

/// Anteile der Bilder je gezeigter Dauer: `16.7 ms 99.6 %, 25.0 ms 0.4 %`.
pub fn shares(shown: &Shown, period: f64) -> String {
    let all = shown.iter().sum::<u32>().max(1) as f64;
    let share = |(k, n): (usize, &u32)| format!("{:.1} ms {:.1} %", k as f64 * period, 100.0 * *n as f64 / all);
    let parts: Vec<_> = (1..).zip(shown).filter(|(_, n)| **n > 0).map(share).collect();
    if parts.is_empty() { "unbekannt".into() } else { parts.join(", ") }
}

/// Jetzt (ns), dieselbe Uhr, auf der `Pace` plant.
pub(crate) fn now() -> f64 {
    clock::now()
}

/// Die Uhr, eingespeist, damit Prüfungen nicht an der echten hängen. Zeiten in ns.
trait Time {
    fn now(&self) -> f64;
    /// Zeitpunkt eines Bildwechsels, die übrigen liegen ganze Takte daneben. `None`, solange niemand einen kennt.
    fn flip(&self) -> Option<f64>;
    fn sleep_until(&self, at: f64);
}

impl Time for clock::Clock {
    fn now(&self) -> f64 {
        clock::now()
    }

    fn flip(&self) -> Option<f64> {
        self.last()
    }

    fn sleep_until(&self, at: f64) {
        clock::sleep_until(at);
    }
}

/// Wartet nicht genau genug: Der Rest wird gedreht.
const SPIN: Duration = Duration::from_micros(1200);

#[cfg(target_os = "macos")]
mod clock {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[repr(C)]
    struct TimeStamp {
        version: u32,
        time_scale: i32,
        video_time: i64,
        host_time: u64,
        rate: f64,
        refresh_period: i64,
        smpte: [u8; 24],
        flags: u64,
        reserved: u64,
    }

    type Callback = extern "C" fn(*mut c_void, *const TimeStamp, *const TimeStamp, u64, *mut u64, *mut c_void) -> i32;

    #[link(name = "CoreVideo", kind = "framework")]
    unsafe extern "C" {
        fn CVDisplayLinkCreateWithCGDisplay(display: u32, link: *mut *mut c_void) -> i32;
        fn CVDisplayLinkSetOutputCallback(link: *mut c_void, callback: Callback, user: *mut c_void) -> i32;
        fn CVDisplayLinkStart(link: *mut c_void) -> i32;
        fn CVDisplayLinkStop(link: *mut c_void) -> i32;
        fn CVDisplayLinkRelease(link: *mut c_void);
    }

    unsafe extern "C" {
        fn mach_absolute_time() -> u64;
        fn mach_timebase_info(info: *mut [u32; 2]) -> i32;
    }

    fn ns_per_tick() -> f64 {
        static RATIO: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
        *RATIO.get_or_init(|| {
            let mut info = [1u32; 2];
            // SAFETY: schreibt zwei u32 (numer, denom) in das Feld.
            unsafe { mach_timebase_info(&mut info) };
            info[0] as f64 / info[1] as f64
        })
    }

    /// Jetzt (ns), dieselbe Uhr wie die Zeitstempel der GPU.
    pub fn now() -> f64 {
        // SAFETY: liest nur die Systemuhr.
        unsafe { mach_absolute_time() as f64 * ns_per_tick() }
    }

    /// Bildwechsel des Schirms, je Takt vom System gemeldet.
    pub struct Clock {
        link: *mut c_void,
        /// Letzter gemeldeter Bildwechsel (Takte der Systemuhr), 0 = noch keiner.
        last: Box<AtomicU64>,
    }

    extern "C" fn tick(
        _: *mut c_void,
        _: *const TimeStamp,
        output: *const TimeStamp,
        _: u64,
        _: *mut u64,
        user: *mut c_void,
    ) -> i32 {
        // SAFETY: `user` ist `Clock::last`, das bis nach `CVDisplayLinkStop` lebt; `output` gilt
        // für die Dauer des Rufs.
        unsafe { (*(user as *const AtomicU64)).store((*output).host_time, Ordering::Relaxed) };
        0
    }

    impl Clock {
        pub fn start(display: Option<u32>) -> Clock {
            let mut clock = Clock { link: std::ptr::null_mut(), last: Box::new(AtomicU64::new(0)) };
            let Some(display) = display else { return clock };
            // SAFETY: `link` wird nur bei Erfolg benutzt und in `drop` freigegeben.
            unsafe {
                let mut link = std::ptr::null_mut();
                if CVDisplayLinkCreateWithCGDisplay(display, &mut link) == 0 && !link.is_null() {
                    let user = &raw const *clock.last as *mut c_void;
                    CVDisplayLinkSetOutputCallback(link, tick, user);
                    CVDisplayLinkStart(link);
                    clock.link = link;
                }
            }
            clock
        }

        /// Zeitpunkt eines Bildwechsels (ns), die übrigen liegen ganze Takte daneben.
        pub fn last(&self) -> Option<f64> {
            let t = self.last.load(Ordering::Relaxed);
            (t > 0).then(|| t as f64 * ns_per_tick())
        }
    }

    impl Drop for Clock {
        fn drop(&mut self) {
            if !self.link.is_null() {
                // SAFETY: Stop wartet auf einen laufenden Ruf, danach fasst niemand `last` an.
                unsafe {
                    CVDisplayLinkStop(self.link);
                    CVDisplayLinkRelease(self.link);
                }
            }
        }
    }

    pub fn sleep_until(at: f64) {
        super::sleep(|| at - now());
    }
}

#[cfg(not(target_os = "macos"))]
mod clock {
    use std::sync::OnceLock;
    use std::time::Instant;

    pub fn now() -> f64 {
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_nanos() as f64 + 1.0
    }

    /// Hier unbekannt: Es bleibt beim festen Abstand der Bildanfänge.
    pub struct Clock;

    impl Clock {
        pub fn start(_: Option<u32>) -> Clock {
            Clock
        }

        pub fn last(&self) -> Option<f64> {
            None
        }
    }

    pub fn sleep_until(at: f64) {
        super::sleep(|| at - now());
    }
}

/// `left` = Rest in ns.
fn sleep(left: impl Fn() -> f64) {
    let rest = Duration::from_nanos(left().max(0.0) as u64);
    if rest > SPIN {
        std::thread::sleep(rest - SPIN);
    }
    while left() > 0.0 {
        std::hint::spin_loop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ120: f64 = 1000.0 / 120.0;

    /// Regler gegen eine gedachte GPU: `cost(t, s)` = ms zur Zeit t bei Auflösung s.
    /// Ergebnis: Wechsel (Zeit, Auflösung, Stufe).
    fn run(g: &mut Governor, seconds: f64, cost: impl Fn(f64, f64) -> f64) -> Vec<(f64, f32, f64)> {
        let (mut t, mut changes) = (0.0, Vec::new());
        let mut noise = 0u32;
        while t < seconds {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let ms = cost(t, g.scale() as f64) + (noise >> 24) as f64 / 255.0 - 0.5;
            t += g.interval() * 1e-3;
            if g.measured(ms, t) {
                changes.push((t, g.scale(), g.interval()));
            }
        }
        changes
    }

    fn weak() -> Governor {
        Governor { weak: true, ..Governor::new(HZ120, 0.5) }
    }

    /// GPU-Zeit mit festem Anteil 60 %, `at` ms bei 0,67.
    fn gpu(at: f64) -> impl Fn(f64, f64) -> f64 {
        move |_, s| at * (0.6 + 0.4 * (s / 0.67).powi(2))
    }

    #[test]
    fn settles_below_the_stage_and_stays() {
        let mut g = Governor::new(HZ120, 0.5);
        let changes = run(&mut g, 60.0, gpu(18.0));
        assert!((g.interval() - 2.0 * HZ120).abs() < 1e-9, "60 Bilder/s");
        let ms = gpu(18.0)(0.0, g.scale() as f64);
        assert!((12.0..=15.6).contains(&ms), "{ms} ms bei {}", g.scale());
        assert!(changes.len() <= 3, "pumpt: {changes:?}");
        assert!(changes.iter().all(|c| c.0 < 10.0), "{changes:?}");
    }

    #[test]
    fn a_hopeless_load_takes_the_slow_stage_for_good() {
        let mut g = Governor::new(HZ120, 0.5);
        let changes = run(&mut g, 60.0, gpu(24.0));
        assert!((g.interval() - 3.0 * HZ120).abs() < 1e-9, "40 Bilder/s");
        assert!(changes.iter().all(|c| c.0 < 12.0), "wechselt weiter: {changes:?}");
        // Wird es leicht, kommt die schnelle Stufe zurück.
        run(&mut g, 30.0, gpu(12.0));
        assert!((g.interval() - 2.0 * HZ120).abs() < 1e-9);
        assert_eq!(g.scale(), 0.75);
    }

    /// Eine Last, die alle zwei Sekunden um die Grenze pendelt, darf die Auflösung nicht
    /// mitnehmen; ein einzelnes Riesenbild (neuer Weltstand) ändert gar nichts.
    #[test]
    fn breathing_load_and_single_spikes_do_not_pump() {
        let mut g = Governor::new(HZ120, 0.5);
        let changes = run(&mut g, 120.0, |t, s| gpu(17.0 + 1.5 * (std::f64::consts::PI * t).sin())(t, s));
        assert!(changes.iter().filter(|c| c.0 > 30.0).count() <= 4, "{changes:?}");
        let (scale, interval) = (g.scale(), g.interval());
        assert!(!g.measured(390.0, 121.0));
        // 65 ms wie nach einem Hänger: zieht auch das Mittel nicht mit.
        let mean = g.mean();
        assert!(!g.measured(65.0, 121.1));
        assert_eq!((g.scale(), g.interval(), g.mean()), (scale, interval, mean));
    }

    /// In Ruhe steigt sie binnen gut einer Sekunde stufenweise auf 0,67 und bleibt dort, auch
    /// wenn die GPU dafür zu langsam ist; in Bewegung gilt sofort wieder die alte Wahl.
    #[test]
    fn a_resting_picture_is_sharp() {
        for cost in [18.0, 24.0, 31.0] {
            let mut g = weak();
            run(&mut g, 60.0, gpu(cost));
            let before = (g.scale(), g.interval());
            let (mut t, mut last) = (100.0, g.scale());
            while t < 130.0 {
                t += g.interval() * 1e-3;
                g.rest(true, t);
                g.measured(gpu(cost)(t, g.scale() as f64), t);
                let step = SCALES.iter().position(|s| *s == g.scale()).unwrap() as i32
                    - SCALES.iter().position(|s| *s == last).unwrap() as i32;
                assert!((0..=1).contains(&step) || g.scale() >= 0.67, "{cost}: {last} → {}", g.scale());
                let least = if g.interval() < 26.0 && cost > 20.0 { 0.625 } else { 0.67 };
                assert!(t < 101.4 || g.scale() >= least, "{cost}: {} nach {t}", g.scale());
                last = g.scale();
            }
            g.rest(false, t);
            assert!(g.scale() <= before.0.max(0.67));
            if before.0 < 0.67 {
                assert_eq!((g.scale(), g.interval()), before, "{cost}");
            }
        }
    }

    /// Was 25 ms auch bei 0,5 nicht hält, läuft mit gleichmäßigen 33,3 und kommt zurück, wenn es leichter wird.
    #[test]
    fn a_load_too_heavy_for_40_runs_at_an_even_30() {
        for cost in [32.0, 34.0, 38.0] {
            let mut g = weak();
            let changes = run(&mut g, 60.0, gpu(cost));
            assert!((g.interval() - 4.0 * HZ120).abs() < 1e-9, "{cost}: {}", g.interval());
            assert!(gpu(cost)(0.0, g.scale() as f64) < g.interval() - 0.5, "{cost} bei {}", g.scale());
            assert!(changes.len() <= 6 && changes.iter().all(|c| c.0 < 20.0), "{cost}: {changes:?}");
            run(&mut g, 60.0, gpu(24.0));
            assert!((g.interval() - 3.0 * HZ120).abs() < 1e-9, "{cost}: 40 kommen zurück");
        }
        for (hertz, stages) in [(60.0, 2), (90.0, 2), (120.0, 3), (144.0, 3), (240.0, 3)] {
            let g = Governor::new(1000.0 / hertz, 0.5);
            assert_eq!(g.stages.len(), stages, "{hertz}");
            assert!(g.stages[1..].iter().all(|ms| *ms < 35.0) && g.stages.is_sorted(), "{hertz}: {:?}", g.stages);
        }
    }

    /// Eine GPU, der nur neben den Scheiben etwas fehlt, bleibt bei 40 Bildern/s und ruht mit 0,67, auch wenn es knapp ist.
    #[test]
    fn a_strong_gpu_never_drops_to_30() {
        for cost in [24.5, 27.0, 40.0] {
            let mut g = Governor::new(HZ120, 0.5);
            let (mut t, mut longest) = (0.0, 0.0f64);
            while t < 60.0 {
                t += g.interval() * 1e-3;
                g.background(if t < 30.0 && t % 4.0 < 1.5 { 6.4 } else { 0.0 });
                g.rest(t > 40.0, t);
                g.measured(gpu(cost)(t, g.scale() as f64), t);
                longest = longest.max(g.interval());
            }
            assert!((longest - 3.0 * HZ120).abs() < 1e-9 && g.scale() >= 0.67, "{cost}: {longest} {}", g.scale());
        }
    }

    /// 40 Bilder/s gehen in Ruhe vor Schärfe, solange 0,625 dafür reicht, auch wenn die Ansicht davor nur 30 hergab.
    #[test]
    fn a_resting_picture_prefers_40_to_sharpness() {
        for (cost, before, ms) in [(24.0, 24.0, 25.0), (24.5, 24.5, 25.0), (24.5, 38.0, 25.0), (27.0, 27.0, 33.3)] {
            let mut g = weak();
            run(&mut g, 60.0, gpu(before));
            (g.mean, g.raised) = (None, [f64::MIN; 2]);
            let (mut t, mut changes) = (100.0, 0);
            while t < 160.0 {
                t += g.interval() * 1e-3;
                let changed = g.rest(true, t) | g.measured(gpu(cost)(t, g.scale() as f64), t);
                changes += (changed && t > 120.0) as u32;
            }
            assert!((g.interval() - ms).abs() < 0.1, "{cost} nach {before}: {}", g.interval());
            assert!(
                g.scale() >= if ms < 26.0 { 0.625 } else { 0.67 } && changes == 0,
                "{cost}: {} {changes}",
                g.scale()
            );
        }
    }

    /// Was bei 0,67 auch in die letzte Stufe nicht passt, bleibt in Ruhe etwas weicher, dafür im Takt und ohne Pendeln.
    #[test]
    fn a_resting_picture_keeps_the_pace_of_the_last_stage() {
        for cost in [34.0, 38.0] {
            let mut g = weak();
            run(&mut g, 60.0, gpu(cost));
            let (mut t, mut changes, mut late) = (100.0, 0, 0);
            while t < 160.0 {
                t += g.interval() * 1e-3;
                let ms = gpu(cost)(t, g.scale() as f64);
                late += (ms > g.interval()) as u32;
                changes += (g.rest(true, t) | g.measured(ms, t)) as u32;
            }
            assert!(g.scale() < 0.67 && late == 0 && changes <= 4, "{cost}: {} {late} {changes}", g.scale());
        }
    }

    /// Zeitraffer: Passt neben eine Scheibe nur die letzte Stufe, bleibt sie auch zwischen zwei Ständen. Danach kommt die
    /// schnellere wieder.
    #[test]
    fn slices_do_not_flip_between_40_and_30() {
        let mut g = weak();
        run(&mut g, 20.0, gpu(26.0));
        assert!((g.interval() - 3.0 * HZ120).abs() < 1e-9);
        let (mut t, mut rates) = (20.0, Vec::new());
        while t < 80.0 {
            t += g.interval() * 1e-3;
            g.background(if t < 60.0 && t % 4.0 < 1.5 { 4.25 * g.interval() / 16.7 } else { 0.0 });
            g.measured(gpu(26.0)(t, g.scale() as f64), t);
            if rates.last().is_none_or(|(_, ms)| *ms != g.interval()) {
                rates.push((t, g.interval()));
            }
        }
        assert_eq!(rates.len(), 2, "{rates:?}");
        assert!((rates[1].1 - 3.0 * HZ120).abs() < 1e-9 && rates[1].0 > 63.0, "{rates:?}");
    }

    /// Pendelt auf der langsamen Stufe nur die Auflösung, kommt die schnelle trotzdem sofort
    /// zurück, sobald die Ansicht leicht ist (Exportkamera nach F3).
    #[test]
    fn the_fast_stage_returns_at_once_when_the_view_gets_light() {
        let mut g = Governor::new(HZ120, 0.5);
        run(&mut g, 60.0, |t, s| gpu(if t % 6.0 < 3.0 { 21.5 } else { 25.5 })(t, s));
        assert!((g.interval() - 3.0 * HZ120).abs() < 1e-9);
        // `run` beginnt die Zeit von vorn, die Marken im Regler gehören zur alten.
        (g.raised, g.roomy, g.slow) = ([f64::MIN; 2], None, None);
        let changes = run(&mut g, 5.0, gpu(17.5));
        assert!(changes.iter().any(|c| c.0 < 4.0 && c.2 < 17.0), "{changes:?}");
    }

    #[test]
    fn work_beside_the_frame_makes_room_at_once_and_gives_it_back() {
        let mut g = Governor::new(HZ120, 0.5);
        run(&mut g, 20.0, gpu(18.0));
        let calm = (g.scale(), g.interval());
        g.background(6.0);
        let ms = gpu(18.0)(0.0, g.scale() as f64) + 6.0;
        assert!(ms < g.interval() - 0.5, "{ms} ms bei Takt {}", g.interval());
        assert!(run(&mut g, 0.8, gpu(18.0)).is_empty(), "ruhig, solange es läuft");
        g.background(6.0);
        g.background(0.0);
        assert_eq!((g.scale(), g.interval()), calm);
    }

    /// Mit höherer Untergrenze wird das Bild nie weicher als sie: Was bei 0,5 noch in die
    /// schnelle Stufe passt, läuft dann ruhig auf der langsamen.
    #[test]
    fn the_least_scale_holds() {
        let mut g = Governor::new(HZ120, 0.58);
        let changes = run(&mut g, 60.0, gpu(18.8));
        assert!(changes.iter().all(|c| c.1 >= 0.58), "{changes:?}");
        assert!((g.interval() - 3.0 * HZ120).abs() < 1e-9);
        let mut g = Governor::new(HZ120, 0.5);
        run(&mut g, 60.0, gpu(18.8));
        assert!((g.interval() - 2.0 * HZ120).abs() < 1e-9 && g.scale() < 0.58);
    }

    /// Takt eines Schirms mit 120 Hz (ns).
    const T: f64 = 1e9 / 120.0;

    /// Bildanfänge (ns) einer Ereignisschleife. Eingaben wecken sie `asked`-mal je Bild, ihr Wecker kommt `late` zu spät.
    fn looped(asked: u32, late: impl Fn(u32) -> f64) -> Vec<f64> {
        let (time, now) = rounds::Fake::new(120.0);
        let mut p = Pace::with(Box::new(time), 120.0, true, 0.5);
        p.lead = 14e6;
        let mut starts = Vec::new();
        for n in 0..200 {
            if let Some(left) = p.left(now.get()) {
                let (from, left) = (now.get(), left.as_nanos() as f64);
                for k in 1..=asked {
                    now.set(from + left * k as f64 / (asked + 1) as f64);
                    let again = p.left(now.get()).expect("noch nicht dran").as_nanos() as f64;
                    assert!((now.get() + again - from - left).abs() < 2.0, "Bild {n}: der Beginn wandert");
                }
                now.set(from + left + 1.0 + late(n));
                assert_eq!(p.left(now.get()), None, "Bild {n}: schläft noch einmal, statt zu zeichnen");
            }
            now.set(p.begin(now.get()).max(now.get()));
            starts.push(now.get());
            now.set(now.get() + 5e6);
        }
        starts
    }

    /// Dasselbe ohne Schleife: einmal zielen, einmal schlafen, zeichnen, egal wie spät.
    fn slept_through(late: impl Fn(u32) -> f64) -> Vec<f64> {
        let (interval, before) = (2.0 * T, 14e6 + MARGIN * T);
        let (mut goal, mut now, mut starts) = (0.0, 1e9, Vec::new());
        for n in 0..200 {
            goal += interval;
            if goal - before < now - 0.25 * T || goal - before > now + 2.0 * interval {
                goal = now + before;
            }
            let phase = rounds::flip(now, T);
            goal = phase + ((goal - phase) / T - 0.25).ceil() * T;
            let woken = goal - before - SPIN.as_nanos() as f64;
            if woken >= now + 1.0 {
                now = woken + late(n);
            }
            now = now.max(goal - before);
            starts.push(now);
            now += 5e6;
        }
        starts
    }

    /// Wer in der Ereignisschleife schläft, beginnt jedes Bild, wann `wait` allein es begänne, gleich wie oft Eingaben
    /// ihn wecken. Kommt der Wecker bis zu einem Bildabstand zu spät, verschiebt das nur dieses Bild, auch wenn es jedes
    /// Mal geschieht. Darüber zielt `begin` neu.
    #[test]
    fn waking_early_often_or_late_moves_no_frame() {
        let odd = |n: u32| if n % 50 == 49 { 5e6 } else { 0.0 };
        let lates: [&dyn Fn(u32) -> f64; 5] =
            [&|_| 0.0, &odd, &|_| 4e6, &|n| 3.5e6 + (n * 7 % 10) as f64 * 0.25e6, &|n| 5e6 + (n * 7 % 10) as f64 * 1e6];
        for (k, late) in lates.iter().enumerate() {
            let alone = slept_through(late);
            for asked in [0, 1, 9] {
                let starts = looped(asked, late);
                let off = starts.iter().zip(&alone).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
                assert!(off < 10.0, "Wecker {k}, {asked} Eingaben je Bild: {off} ns daneben");
            }
        }
        for gap in looped(9, |_| 0.0).windows(2).skip(1).map(|w| w[1] - w[0]) {
            assert!((gap - 2.0 * T).abs() < 3e5, "{} ms", gap * 1e-6);
        }
    }

    /// Nach einer Pause (Fenster verdeckt) gilt der alte Plan nicht mehr: Das erste Bild trifft wieder einen
    /// Bildwechsel, und das zweite folgt im gewohnten Abstand statt sofort.
    #[test]
    fn a_plan_from_before_a_pause_is_void() {
        let (time, now) = rounds::Fake::new(120.0);
        let mut p = Pace::with(Box::new(time), 120.0, true, 0.5);
        p.lead = 14e6;
        now.set(p.begin(now.get()).max(now.get()) + 5e6);
        assert!(p.left(now.get()).is_some());
        now.set(now.get() + 60e9);
        assert_eq!(p.left(now.get()), None);
        let first = p.begin(now.get());
        assert!((-0.25 * T..=0.76 * T).contains(&(first - now.get())), "{} ms", (first - now.get()) * 1e-6);
        now.set(first.max(now.get()) + 5e6);
        let second = p.begin(now.get());
        assert!((second - first - 2.0 * T).abs() < 3e5, "{} ms", (second - first) * 1e-6);
    }

    /// Mit der echten Uhr: Jedes `wait` verbraucht den Beginn, den `spare` nannte, und kehrt nicht vorher zurück. Fremde
    /// Last macht die Abstände nur länger.
    #[test]
    fn every_frame_uses_up_its_plan() {
        let mut p = Pace::new(None, 120.0, true, 0.5);
        p.wait();
        let (first, mut slept) = (p.goal, 0);
        for _ in 0..12 {
            if let Some(left) = p.spare() {
                std::thread::sleep(left);
                slept += 1;
            }
            p.wait();
            let early = p.goal - MARGIN * p.period - p.start;
            assert!(early <= 0.0, "das Bild beginnt {} ms zu früh", early * 1e-6);
        }
        assert!(slept > 0, "die Ereignisschleife schläft nie");
        assert!(p.goal - first > 23.9 * T, "{} Takte statt 24", (p.goal - first) / T);
    }

    /// Ohne `dyn_scale` gibt allein der Schirm den Takt vor, niemand schläft davor.
    #[test]
    fn a_fixed_pace_never_sleeps() {
        for on in [false, true] {
            let mut p = Pace::new(None, 120.0, on, 0.5);
            p.at = Some(clock::now() + 1e10);
            assert_eq!(p.spare().is_some(), on);
        }
    }

    #[test]
    fn a_60_hz_screen_has_whole_frames() {
        let g = Governor::new(1000.0 / 60.0, 0.5);
        assert!((g.interval() - 1000.0 / 60.0).abs() < 1e-9);
    }
}
