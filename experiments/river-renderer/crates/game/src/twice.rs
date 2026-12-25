//! Ablauf mit Zwischenbildern (Schalter `between`, Taste I): Die Szene wird einmal gezeichnet, gezeigt werden zwei
//! oder drei Bilder. Fenster und Prüflauf (`--between`) gehen durch denselben Code, nur die Leinwand ist eine andere.
//!
//! Eine Runde besteht aus Zügen ([`Turn`]), jeder mit frisch geholten Eingaben, frischem Pinselring und frischer
//! Oberfläche:
//!
//! 1. **Szene:** Das neue echte Bild wird aufgezeichnet. Wartet noch das vorige, geht davon erst die Hälfte zur GPU.
//! 2. **Das wartende:** Es erscheint an seinem Platz, ohne auf die ganze neue Szene zu warten. Dann folgt deren Rest
//!    und die Entscheidung (`renderer::between::judge`).
//! 3. **Zwischenbilder:** eins oder zwei. Das neue echte wartet bis zur nächsten Runde. Gibt es keine, geht es sofort
//!    hinaus oder, wenn gleich wieder welche kommen, trotzdem erst an seinem Platz. Zwei Plätze davor füllt das vorige
//!    echte noch einmal (`Verdict::repeats`).
//!
//! Wie viele Zwischenbilder eine Runde hat und wann ein Zug beginnt, sagt `renderer::pace`. Einen eigenen Faden zum
//! Zeigen, wie ihn Apples Beispiel hat, gibt es nicht: Ring und Oberfläche brauchen den Stand des Spiels, und der
//! Hauptfaden muss nur rechtzeitig EINREICHEN, die GPU hält den Takt über die Schlange der Fläche. Wer das ändern will,
//! findet jede Übergabe in `Screen::present`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use glam::Vec2;
use renderer::Camera;
use renderer::between::{Flow, Picture, Plan, Verdict, Why};
use renderer::pace::{self, Costs, Missed, Pace, Slot};
use renderer::shown::{self, Image, Kind};
use renderer::timer::GpuTimer;

use crate::game::{Ask, Game, Painted};

/// So viele Zwischenbilder kann der eigene Interpolator (`renderer::own`) je Paar.
const MOST: usize = 2;
/// Abstand der Zeilen im Protokoll.
const REPORT: Duration = Duration::from_secs(5);
/// Wohin fertige Bilder gehen.
pub trait Canvas {
    /// Holt die nächste Fläche. `None`: Es gibt gerade keine.
    fn open(&mut self, game: &mut Game) -> Option<wgpu::TextureView>;
    /// Reicht die Oberfläche in dieses Rechteck?
    fn touches(&self, low: Vec2, high: Vec2) -> bool;
    /// Jüngste Eingabe bis jetzt, auf der Uhr von `renderer::shown`.
    fn newest(&self) -> Option<f64> {
        None
    }
    /// Legt die Oberfläche darüber, gemessen mit `timer`, und übergibt das Bild. `image`: was es zeigt.
    fn close(&mut self, game: &mut Game, which: Picture, image: Image, timer: Option<&GpuTimer>);
}

/// Zug, der an der Reihe ist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    Scene,
    /// Das wartende echte Bild, das neue ist erst zur Hälfte eingereicht.
    Held,
    /// Zwischenbild `k` von `n`.
    Middle {
        k: u32,
        n: u32,
    },
}

/// Die Folge der Züge, ohne Spiel, GPU und Uhr.
#[derive(Default)]
struct Round {
    /// Das neueste fertige echte Bild war noch nicht zu sehen.
    held: bool,
    /// Vom neuen fehlt noch die zweite Hälfte.
    half: bool,
    /// Nächstes Zwischenbild und wie viele es sind, `k` = 0: keins mehr.
    k: u32,
    n: u32,
    /// Statt der Zwischenbilder kommt das vorige echte noch einmal, s. `Verdict::repeats`.
    again: bool,
}

impl Round {
    fn turn(&self) -> Turn {
        match self {
            Round { half: true, .. } => Turn::Held,
            Round { k: 0, .. } => Turn::Scene,
            &Round { k, n, .. } => Turn::Middle { k, n },
        }
    }

    /// Die Szene ist aufgezeichnet. `true`: Vor der Entscheidung ist erst das wartende Bild dran.
    fn painted(&mut self) -> bool {
        self.half = self.held;
        self.half
    }

    /// Das wartende ist hinaus oder verworfen.
    fn freed(&mut self) {
        (self.held, self.half) = (false, false);
    }

    /// `n` Zwischenbilder sieht der Takt vor. `true`: Das neue echte Bild geht gleich hinaus.
    fn decided(&mut self, verdict: Verdict, n: u32) -> bool {
        self.again = verdict.repeats(n as usize);
        match verdict {
            Verdict::Begin(_) if !self.again => self.held = true,
            Verdict::Between | Verdict::Begin(_) => (self.k, self.n) = (1, n),
            Verdict::Real(_) => {}
        }
        matches!(verdict, Verdict::Real(_))
    }

    /// Als Nächstes kommt Zwischenbild `k`, nach dem letzten wieder eine Szene.
    fn go(&mut self, k: u32) {
        self.k = if k <= self.n { k } else { 0 };
        self.held = self.k == 0;
    }
}

/// Was seit der letzten Zeile geschah.
#[derive(Default)]
struct Tally {
    since: Option<Instant>,
    real: u32,
    shown: u32,
    without: BTreeMap<Why, u32>,
}

pub struct Twice {
    flow: Flow,
    round: Round,
    /// Die aufgezeichnete Szene bis zur Entscheidung, `None` darin = Ladebild.
    pending: Option<(Option<Painted>, Option<Plan>, Image)>,
    /// Die beiden letzten echten Bilder, das neueste zuletzt.
    images: [Image; 2],
    /// Kamera der laufenden Runde, für alles nach ihrem letzten Bild (`Game::proceed`).
    camera: Option<Camera>,
    /// Fester Plan statt eines Takts, und die Interpolatoren sind immer da (Prüflauf).
    pub fixed: Option<Plan>,
    tally: Tally,
    /// Letzte Entscheidung (Prüflauf).
    pub verdict: Option<Verdict>,
}

impl Twice {
    pub fn new(game: &Game, format: wgpu::TextureFormat) -> anyhow::Result<Twice> {
        Ok(Twice {
            flow: Flow::new(game.gpu(), format, game.between() == 2.0)?,
            round: Round::default(),
            pending: None,
            images: [Image { kind: Kind::Real, content: 0.0, input: None }; 2],
            camera: None,
            fixed: None,
            tally: Tally::default(),
            verdict: None,
        })
    }

    /// Beginnt mit dem nächsten Zug ein neues echtes Bild?
    pub fn starts(&self) -> bool {
        self.round.turn() == Turn::Scene
    }

    /// So lange kann die Ereignisschleife vor dem nächsten Zug noch schlafen, `None` = gar nicht.
    pub fn spare(&self, pace: &mut Pace) -> Option<Duration> {
        // Das wartende Bild hat keinen eigenen Beginn: Es kommt gleich nach der ersten Hälfte der Szene.
        if self.round.half { None } else { pace.spare() }
    }

    /// Wartet auf den Beginn des nächsten Zugs. Wofür es zu spät ist, das fällt dabei aus.
    pub fn wait(&mut self, game: &mut Game) {
        let Some(pace) = game.pace.as_mut().filter(|_| !self.round.half) else { return };
        match pace.wait() {
            pace::Turn::Middle(k) => self.round.go(k as u32),
            pace::Turn::Scene if !self.starts() => {
                self.round.go(self.round.n + 1);
                self.close(game);
            }
            pace::Turn::Scene => {}
        }
    }

    /// Was der Takt für die Runde vorsieht, die eben begonnen hat.
    fn plan(&self, game: &Game) -> Option<Plan> {
        self.fixed.or_else(|| {
            let round = game.pace.as_ref()?.round();
            (round.between > 0).then_some(Plan { pictures: round.between as u32, interval: round.interval })
        })
    }

    /// Der Zug, der an der Reihe ist, begonnen bei `now`. `false`: Es gibt gerade keine Fläche.
    pub fn turn(&mut self, game: &mut Game, now: Instant, canvas: &mut dyn Canvas) -> bool {
        if !self.starts() && !self.flow.fits(game.size()) {
            // Am Fenster gezogen: Alle Bilder dieser Runde haben die alte Größe.
            self.interrupt(game);
            return true;
        }
        let shown = match self.round.turn() {
            Turn::Scene => self.scene(game, now, canvas),
            Turn::Held => self.held(game, canvas),
            Turn::Middle { k, n } => {
                let which = if self.round.again { Picture::Before } else { Picture::Middle(k as f32 / (n + 1) as f32) };
                let shown = self.show(game, which, Slot::Middle(k as usize), canvas);
                if shown {
                    self.round.go(k + 1);
                    self.close(game);
                }
                shown
            }
        };
        if !shown {
            // Verdeckt: Danach beginnt alles von vorn.
            self.interrupt(game);
            game.suspend();
        }
        self.report(game);
        shown
    }

    /// Verwirft, was noch zu zeigen wäre. Der nächste Zug ist eine neue Szene, die an nichts anschließt.
    pub fn interrupt(&mut self, game: &mut Game) {
        game.complete();
        self.flow.interrupt();
        self.forget(game);
        (self.round, self.pending, self.camera) = (Round::default(), None, None);
    }

    /// Das wartende Bild ist nicht mehr zu gebrauchen.
    fn forget(&mut self, game: &mut Game) {
        self.round.freed();
        game.look(None);
        if let Some(pace) = &mut game.pace {
            pace.interrupt();
        }
    }

    fn scene(&mut self, game: &mut Game, now: Instant, canvas: &mut dyn Canvas) -> bool {
        let gap = game.begin(now);
        let plan = self.plan(game);
        if self.round.held && !self.flow.fits(game.size()) {
            self.forget(game);
        }
        let view = self.flow.target(game.size(), game.switch("out_max"));
        if self.fixed.is_some() {
            self.flow.wait();
        }
        let ask = Ask { halves: self.round.held, moved: self.flow.takes_metal(plan) };
        let image = Image { kind: Kind::Real, content: shown::host(now), input: canvas.newest() };
        self.pending = Some((game.picture(gap, &view, ask), plan, image));
        self.tally.real += 1;
        self.round.painted() || self.decide(game, canvas)
    }

    fn held(&mut self, game: &mut Game, canvas: &mut dyn Canvas) -> bool {
        let new = self.pending.as_ref().and_then(|(painted, ..)| Some(painted.as_ref()?.moment.world));
        // Kam mit der neuen Szene eine andere Welt, gehören Ring und Oberfläche schon zu ihr.
        if new != self.flow.world() {
            self.forget(game);
        } else {
            if let Some(pace) = &game.pace {
                pace.hold();
            }
            if !self.show(game, Picture::Real, Slot::Held, canvas) {
                return false;
            }
        }
        self.round.freed();
        game.complete();
        self.decide(game, canvas)
    }

    /// Die Szene ist eingereicht: Kommen Zwischenbilder?
    fn decide(&mut self, game: &mut Game, canvas: &mut dyn Canvas) -> bool {
        let Some((painted, plan, image)) = self.pending.take() else { return true };
        self.images = [self.images[1], image];
        let since = Instant::now();
        let moment = painted.as_ref().map(|p| p.moment);
        let verdict = match self.flow.judge(moment, game.renderer(), plan, game.between() == 2.0) {
            // Das letzte Paket eines Strichs. In der Pause vor stehender Kamera ist kein Takt zu schützen, da soll es
            // sofort zu sehen sein.
            Verdict::Begin(Why::Stroke) if game.resting() => Verdict::Real(Why::Stroke),
            verdict => verdict,
        };
        self.verdict = Some(verdict);
        game.journal.stage("Zwischenbild", since.elapsed());
        if let Verdict::Real(why) | Verdict::Begin(why) = verdict {
            *self.tally.without.entry(why).or_default() += 1;
        }
        if !matches!(verdict, Verdict::Between | Verdict::Begin(Why::Swap | Why::Stroke)) {
            game.trail.cut();
        }
        self.camera = painted.map(|p| p.camera);
        if let Some(pace) = &mut game.pace {
            pace.judged(verdict);
        }
        let direct = self.round.decided(verdict, plan.map_or(0, |p| p.pictures));
        if direct && !self.show(game, Picture::Real, Slot::Alone, canvas) {
            return false;
        }
        game.composed(self.flow.take_times());
        self.close(game);
        true
    }

    /// Nach dem letzten Bild der Runde kommt, was sonst nach jedem Bild kommt.
    fn close(&mut self, game: &mut Game) {
        if !self.starts() {
            return;
        }
        let forced = game.between() == 3.0;
        if let Some(pace) = &mut game.pace {
            // Solange nichts rechnen kann, soll der Regler auch keinen Platz dafür freihalten.
            pace.between(if self.flow.built() == Some(true) { MOST } else { 0 });
            pace.force(forced);
        }
        if let Some(verdict) = self.verdict {
            game.announce(verdict);
        }
        if let Some(camera) = self.camera.take() {
            game.proceed(&camera);
        }
    }

    /// Wo der Ring auf diesem Platz steht. Nur bei zwei Zwischenbildern sind die Plätze so verschieden, dass er mit dem
    /// neuesten Ort ruckt (`trail.rs`). Was gleich hinausgeht, etwa im Strich, zeigt immer den.
    fn place(&self, game: &mut Game, slot: Slot) -> Option<Vec2> {
        let cursor = game.cursor?;
        let pace = game.pace.as_ref().filter(|p| slot != Slot::Alone && p.round().between == 2);
        let even = pace.map(|p| p.until(slot)).and_then(|until| game.trail.even(shown::now(), until, cursor));
        Some(even.unwrap_or_else(|| game.trail.newest(cursor)))
    }

    fn show(&mut self, game: &mut Game, which: Picture, slot: Slot, canvas: &mut dyn Canvas) -> bool {
        let Some(view) = canvas.open(game) else { return false };
        let serial = self.flow.show(which, &view);
        if let Some(camera) = self.flow.camera(which) {
            let place = self.place(game, slot);
            let pointer = game.aimed(&camera, place);
            game.ring(&view, &camera, pointer, &|low, high| canvas.touches(low, high), self.flow.timer());
        }
        canvas.close(game, which, shows(self.images, which), self.flow.timer());
        self.flow.shown();
        game.look(self.flow.camera(which));
        self.tally.shown += 1;
        if let Some(pace) = &mut game.pace {
            pace.showing(serial, slot);
        }
        true
    }

    /// Alle fünf Sekunden eine Zeile. Echte und gezeigte Bilder getrennt: Nur die echten machen das Spiel schneller.
    fn report(&mut self, game: &mut Game) {
        let since = *self.tally.since.get_or_insert_with(Instant::now);
        if since.elapsed() < REPORT {
            return;
        }
        let t = std::mem::replace(&mut self.tally, Tally { since: Some(Instant::now()), ..Default::default() });
        let (costs, missed) = game.pace.as_mut().map(|p| (p.costs(), p.take_missed())).unwrap_or_default();
        let later = game.pace.as_ref().and_then(Pace::later);
        let line = t.describe(since.elapsed().as_secs_f64(), later, &costs, &missed);
        game.journal.write(&line);
        game.journal.say(line);
    }
}

impl Tally {
    /// `later` = [`Pace::later`].
    fn describe(&self, seconds: f64, later: Option<f64>, costs: &Costs, missed: &Missed) -> String {
        let rate = |n: u32| n as f64 / seconds;
        let mut line = format!("ZWISCHENBILDER echt {:.1}, gezeigt {:.1} Bilder/s", rate(self.real), rate(self.shown));
        if let Some(ms) = later {
            line += &format!(", echte rund {ms:.0} ms später als ohne");
        }
        let [round, inputs, show] =
            [costs.round, costs.inputs, costs.show].map(|c| c.map_or("?".into(), |ms| format!("{ms:.2}")));
        let metal = costs.middle.map_or(String::new(), |ms| format!(", MetalFX {ms:.2}"));
        line += &format!(" | GPU (ms) je Runde {round}: Vorarbeit {inputs}{metal}, je gezeigtem Bild {show}");
        let mut listed = |title: &str, parts: Vec<(u32, &str)>| {
            let parts: Vec<_> = parts.iter().filter(|p| p.0 > 0).map(|(n, what)| format!("{n}× {what}")).collect();
            if !parts.is_empty() {
                line += &format!(" | {title}: {}", parts.join(", "));
            }
        };
        listed("ohne", self.without.iter().map(|(why, n)| (*n, why.name())).collect());
        let Missed { late, slipped, falls } = *missed;
        listed("Takt", vec![(late, "zu spät"), (slipped, "Bildwechsel gerutscht"), (falls, "Rückfall")]);
        line
    }
}

/// Was ein Bild zeigt. Ein Zwischenbild trägt die Eingabe des späteren Nachbarn, es zeigt sie schon zum Teil.
fn shows([before, new]: [Image; 2], which: Picture) -> Image {
    match which {
        Picture::Real => new,
        Picture::Middle(t) => {
            let content = before.content + f64::from(t) * (new.content - before.content);
            Image { kind: Kind::Between, content, ..new }
        }
        Picture::Before => Image { kind: Kind::Repeat, ..before },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::tests::{island, playing_between, proceeded, shown_world};
    use renderer::Offscreen;
    use sim::{Packet, Stamp, Trigger};

    /// Das wartende Bild steht immer zwischen den Hälften der nächsten Szene, und jedes echte kommt genau einmal.
    #[test]
    fn a_round_never_loses_a_picture() {
        let (begin, still) = (Verdict::Begin(Why::Start), Verdict::Real(Why::Still));
        let mut round = Round::default();
        let mut seen = String::new();
        let swap = Verdict::Begin(Why::Swap);
        for (verdict, n) in [
            (begin, 1),
            (Verdict::Between, 1),
            (swap, 1),
            (Verdict::Between, 2),
            (swap, 2),
            (still, 2),
            (still, 0),
            (begin, 2),
        ] {
            assert_eq!(round.turn(), Turn::Scene);
            seen.push('|');
            if round.painted() {
                assert_eq!(round.turn(), Turn::Held);
                seen.push('w');
                round.freed();
            }
            if round.decided(verdict, n) {
                seen.push('e');
            }
            while let Turn::Middle { k, n } = round.turn() {
                seen += &if round.again { "v".to_string() } else { format!("{k}/{}", n + 1) };
                round.go(k + 1);
            }
        }
        assert_eq!(seen, "||w1/2|w|w1/32/3|wvv|we|e|");
        assert!(round.held);
        // Für die übrigen ist es zu spät: Das echte wartet trotzdem.
        round.freed();
        round.decided(Verdict::Between, 2);
        round.go(3);
        assert!(round.held && round.turn() == Turn::Scene);
    }

    /// Leinwand, die mitschreibt: das Bild und die Welt, zu der Ring und Oberfläche gerade gehören.
    struct Listed {
        target: Offscreen,
        seen: Vec<(Picture, Option<u32>)>,
        images: Vec<Image>,
        blind: bool,
    }

    impl Canvas for Listed {
        fn open(&mut self, _: &mut Game) -> Option<wgpu::TextureView> {
            (!self.blind).then(|| self.target.view.clone())
        }

        fn touches(&self, _: Vec2, _: Vec2) -> bool {
            false
        }

        fn close(&mut self, game: &mut Game, which: Picture, image: Image, _: Option<&GpuTimer>) {
            self.seen.push((which, shown_world(game)));
            self.images.push(image);
        }
    }

    struct Run {
        game: Game,
        twice: Twice,
        canvas: Listed,
        now: Instant,
        /// Die Kamera steht.
        steady: bool,
    }

    impl Run {
        fn new(game: Game) -> Run {
            let twice = Twice::new(&game, Offscreen::FORMAT).unwrap();
            let target = Offscreen::new(&game.gpu().device, game.size());
            Run {
                game,
                twice,
                canvas: Listed { target, seen: Vec::new(), images: Vec::new(), blind: false },
                now: Instant::now(),
                steady: false,
            }
        }

        fn plan(&mut self, n: u32) {
            self.twice.fixed = Some(Plan { pictures: n, interval: (n + 1) as f32 / 120.0 });
        }

        fn turn(&mut self) -> bool {
            self.twice.wait(&mut self.game);
            if self.twice.starts() {
                self.now = match self.twice.fixed {
                    Some(plan) => self.now + Duration::from_secs_f32(plan.interval),
                    None => Instant::now(),
                };
                // Sonst ruhte das Bild.
                self.game.camera.turn(Vec2::new(if self.steady { 0.0 } else { 8.0 }, 0.0));
            }
            let before = (self.twice.starts(), self.twice.flow.world(), self.canvas.seen.len());
            let shown = self.twice.turn(&mut self.game, self.now, &mut self.canvas);
            for (which, under) in &self.canvas.seen[before.2..] {
                assert!(before.0 || *under == before.1, "{which:?} unter der Oberfläche einer anderen Welt");
            }
            // Jedes zeigt etwas Späteres als das davor, auch das wartende unter einer schon gezeichneten Szene. Nur eine
            // Wiederholung zeigt dasselbe.
            let later = |a: &Image, b: &Image| match b.kind {
                Kind::Repeat => a.content == b.content,
                _ => a.content < b.content,
            };
            assert!(self.canvas.images.is_sorted_by(later), "{:?}", self.canvas.images);
            shown
        }

        /// Eine Runde: was sie zeigte, und die Entscheidung.
        fn round(&mut self) -> (Vec<Picture>, Verdict) {
            let from = self.canvas.seen.len();
            loop {
                assert!(self.turn());
                if self.twice.starts() {
                    break;
                }
            }
            renderer::gpu::check_errors().unwrap();
            (self.canvas.seen[from..].iter().map(|s| s.0).collect(), self.twice.verdict.unwrap())
        }
    }

    const REAL: Picture = Picture::Real;
    const HALF: Picture = Picture::Middle(0.5);

    /// Ein ganzes Spiel ohne Fenster: Reihenfolge, Strich, verlorene Fläche, anderes Fenster, andere Welt, Takt.
    #[test]
    fn every_real_picture_is_shown_once() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (game, packets, log) = playing_between("reihe");
        let mut run = Run::new(game);
        let begin = |why| Verdict::Begin(why);
        for n in [1, 2] {
            run.plan(n);
            run.twice.interrupt(&mut run.game);
            let middles = (1..=n).map(|k| Picture::Middle(k as f32 / (n + 1) as f32));
            let whole: Vec<_> = std::iter::once(REAL).chain(middles).collect();
            let done = proceeded(&run.game);
            assert_eq!(run.round(), (vec![], begin(Why::Start)), "das erste wartet auf seinen Platz");
            assert_eq!(run.round(), (whole.clone(), Verdict::Between));
            assert_eq!(run.round(), (whole, Verdict::Between));
            assert_eq!(proceeded(&run.game), done + 3, "je echtem Bild einmal");
        }
        // Nach einem Ereignis hält das vorige dem neuen beide Plätze frei.
        run.game.change_speed(1);
        assert_eq!(run.round(), (vec![REAL, Picture::Before, Picture::Before], begin(Why::Clock)));
        assert_eq!(run.round().1, Verdict::Between);

        // Im Strich gehen echte Bilder sofort hinaus, das wartende davor.
        run.plan(1);
        run.game.cursor = Some(Vec2::new(32.0, 18.0));
        run.game.begin_stroke();
        assert!(run.game.stroking());
        assert_eq!(run.round(), (vec![REAL, REAL], Verdict::Real(Why::Stroke)));
        assert_eq!(run.round(), (vec![REAL], Verdict::Real(Why::Stroke)));
        run.game.end_stroke();
        assert_eq!(run.round(), (vec![HALF], Verdict::Between));
        // Sein letztes Paket kommt nach dem Loslassen: Der Boden springt, dazwischen gibt es nichts.
        let heights = run.game.renderer().unwrap().scene().buffer("heights").unwrap().f32s().unwrap().to_vec();
        let last = |state| {
            let packet = Packet::Fast {
                stamp: Stamp { world: 1, state, year: 0.0 },
                trigger: Trigger::Settled,
                heights: heights.iter().map(|h| h + 0.01 * state as f32).collect(),
                filled: None,
                fields: Vec::new(),
            };
            packets.send(packet).unwrap();
        };
        last(1);
        assert_eq!(run.round(), (vec![REAL], begin(Why::Stroke)));
        assert_eq!(run.round(), (vec![REAL, HALF], Verdict::Between));

        // Wer klickt, trifft, was der Ring im gezeigten Bild umfasst, auch wenn die Szene schon weiter ist.
        while run.twice.starts() || run.twice.round.half {
            assert!(run.turn());
        }
        assert!(run.turn());
        let seen = run.twice.flow.camera(HALF).unwrap();
        assert_eq!(run.game.pointer(), run.game.aimed(&seen, run.game.cursor));
        let newest = run.twice.flow.camera(REAL).unwrap();
        assert_ne!(run.game.pointer(), run.game.aimed(&newest, run.game.cursor));

        // Im Zeitraffer steckt der erste Strich noch in keinem Weltstand, wenn der zweite endet: Auch dessen letztes
        // Paket ist ein Sprung.
        run.game.set_running(true);
        for state in [2, 3] {
            run.game.begin_stroke();
            run.round();
            run.game.end_stroke();
            run.round();
            last(state);
            assert_eq!(run.round().1, begin(Why::Stroke), "Strich {state}");
        }
        run.game.set_running(false);

        // In der Pause vor stehender Kamera wartet das letzte Paket nicht auf einen Platz.
        run.steady = true;
        for _ in 0..600 {
            if run.game.resting() {
                break;
            }
            run.round();
        }
        last(4);
        assert_eq!(run.round().1, Verdict::Real(Why::Stroke));
        run.steady = false;

        // Keine Fläche: Danach beginnt es von vorn, und nichts Altes erscheint mehr.
        run.canvas.blind = true;
        while run.turn() {}
        assert!(run.twice.starts());
        run.canvas.blind = false;
        assert_eq!(run.round(), (vec![], begin(Why::Start)));
        assert_eq!(run.round(), (vec![REAL, HALF], Verdict::Between));

        // Mitten in der Runde ein anderes Fenster.
        while run.twice.starts() || run.twice.round.half {
            assert!(run.turn());
        }
        run.canvas.target = Offscreen::new(&run.game.gpu().device, [96, 54]);
        run.game.resize([96, 54]);
        assert_eq!(run.round().0, []);
        assert_eq!(run.round(), (vec![], begin(Why::Start)));
        assert_eq!(run.round(), (vec![REAL, HALF], Verdict::Between));

        // Eine andere Welt löst die gezeigte ab: Deren wartendes Bild kommt nicht mehr.
        let stamp = Stamp { world: 2, state: 0, year: 0.0 };
        packets.send(Packet::Full { stamp, trigger: Trigger::Settled, scene: island("andere") }).unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let (seen, verdict) = run.round();
            if shown_world(&run.game) == Some(2) {
                assert_eq!((seen, verdict), (vec![], begin(Why::World)));
                break;
            }
            assert!(Instant::now() < end, "die andere Welt kommt nicht");
        }
        assert_eq!(run.round(), (vec![REAL, HALF], Verdict::Between));

        // Mit einem Takt statt des festen Plans, in echter Zeit: Hängt die CPU vor einem Zwischenbild, fällt es aus,
        // und das echte der Runde kommt trotzdem in der nächsten Szene.
        std::thread::sleep(run.now.saturating_duration_since(Instant::now()));
        run.twice.fixed = None;
        run.game.pace = Some(Pace::new(None, 120.0, true, 0.5));
        run.twice.interrupt(&mut run.game);
        let end = Instant::now() + Duration::from_secs(60);
        while !matches!(run.twice.round.turn(), Turn::Middle { .. }) {
            assert!(run.turn() && Instant::now() < end, "der Takt sieht kein Zwischenbild vor");
        }
        let (from, waiting) = (run.canvas.seen.len(), run.twice.images[1].content);
        std::thread::sleep(Duration::from_millis(100));
        assert!(run.turn());
        assert!(run.twice.round.half && run.canvas.seen.len() == from, "zu spät und doch gezeigt");
        assert!(run.turn());
        assert_eq!((run.canvas.seen[from].0, run.canvas.images[from].content), (REAL, waiting));
        // Danach geht es im Takt weiter.
        while run.canvas.seen[from..].iter().all(|s| s.0 != HALF) {
            assert!(run.turn() && Instant::now() < end, "kein Zwischenbild mehr");
        }
        renderer::gpu::check_errors().unwrap();
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn a_picture_between_shows_a_moment_between() {
        let real = |content, input| Image { kind: Kind::Real, content, input: Some(input) };
        let images = [real(100.0, 90.0), real(130.0, 125.0)];
        let shown = |which| {
            let Image { kind, content, input } = shows(images, which);
            (kind, content.round(), input)
        };
        assert_eq!(shown(Picture::Real), (Kind::Real, 130.0, Some(125.0)));
        assert_eq!(shown(Picture::Middle(1.0 / 3.0)), (Kind::Between, 110.0, Some(125.0)));
        assert_eq!(shown(Picture::Middle(2.0 / 3.0)), (Kind::Between, 120.0, Some(125.0)));
        assert_eq!(shown(Picture::Before), (Kind::Repeat, 100.0, Some(90.0)));
    }

    #[test]
    fn the_line_keeps_real_and_shown_apart() {
        let without = BTreeMap::from([(Why::Swap, 2), (Why::Stroke, 40)]);
        let t = Tally { real: 300, shown: 558, without, ..Default::default() };
        let costs = Costs { inputs: Some(0.1), middle: Some(1.5), ..Default::default() };
        let line = t.describe(5.0, Some(7.4), &costs, &Missed { late: 1, ..Default::default() });
        assert!(line.contains("echt 60.0, gezeigt 111.6 Bilder/s, echte rund 7 ms später als ohne |"), "{line}");
        assert!(line.contains("je Runde ?: Vorarbeit 0.10, MetalFX 1.50, je gezeigtem Bild ?"), "{line}");
        assert!(line.ends_with("ohne: 40× Strich, 2× Weltstand | Takt: 1× zu spät"), "{line}");
    }
}
