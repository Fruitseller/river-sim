//! Gleichmäßiger Bildtakt: dynamische Renderauflösung und fester Abstand der Bilder.
//!
//! Zwei Teile, beide nötig. `Governor` regelt die interne Auflösung nach der gemessenen
//! GPU-Zeit so, dass sie sicher unter der Stufe bleibt (16,7 ms, sonst fest 25 ms). `Pace`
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

use std::collections::VecDeque;
use std::time::Duration;

/// Stufen der internen Auflösung je Achse. Grob genug, dass ein Wechsel selten ist, fein
/// genug, dass man ihn nicht sieht (rund 15 % der Pixel je Schritt).
pub const SCALES: [f32; 7] = [0.5, 0.54, 0.58, 0.625, 0.67, 0.71, 0.75];
/// Auflösung am Start, wie `render_scale`. In Ruhe (`Governor::rest`) nie weniger.
const FIRST: usize = 4;
/// Abstand der Bilder (ms), den die schnelle und die langsame Stufe mindestens hat.
const FAST_MS: f64 = 16.0;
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
/// Bilder nach einem Wechsel, deren Zeit noch zur alten Auflösung gehört.
const BLIND: u32 = 6;
/// So viele Ausreißer in Folge zählen nicht.
const ODD: u32 = 3;
/// Fertig vor dem Bildwechsel, als Anteil eines Takts des Schirms.
const MARGIN: f64 = 0.35;

/// Wählt Stufe und Auflösung aus der GPU-Zeit. Rein: Zeiten kommen von außen.
#[derive(Clone, Debug)]
pub struct Governor {
    /// Abstand der Bilder je Stufe (ms): schnell, langsam.
    stages: [f64; 2],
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
    /// In Ruhe: Zeitpunkt der letzten Stufe und die Wahl, die in Bewegung galt.
    rest: Option<(f64, usize, usize)>,
}

impl Governor {
    /// `period` = Takt des Schirms (ms), `least` = kleinste Auflösung je Achse (`dyn_min`); es
    /// gilt die nächste Stufe darüber.
    pub fn new(period: f64, least: f32) -> Governor {
        let least = SCALES.iter().position(|s| *s >= least - 1e-3).unwrap_or(SCALES.len() - 1);
        let fast = (FAST_MS / period).ceil().max(1.0);
        Governor {
            stages: [fast * period, (fast + 1.0) * period],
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
            rest: None,
        }
    }

    /// Kleinste Auflösung, die gerade erlaubt ist.
    fn floor(&self) -> usize {
        if self.rest.is_some() { self.least.max(FIRST) } else { self.least }
    }

    /// Je Bild: Bewegt sich nichts (`still`), geht es in Stufen auf mindestens 0,67, auch wenn
    /// dann weniger Bilder kommen; ein stehendes Bild soll scharf sein. Sobald sich etwas
    /// bewegt, gilt wieder die Wahl von vorher. `true` = Auflösung oder Stufe neu.
    pub fn rest(&mut self, still: bool, now: f64) -> bool {
        if !still {
            let Some((_, stage, scale)) = self.rest.take() else { return false };
            return self.scale > scale && self.turn(stage, scale);
        }
        let Some(mean) = self.mean.filter(|_| self.background == 0.0) else { return false };
        let (last, ..) = *self.rest.get_or_insert((now, self.stage, self.scale));
        if self.scale >= self.floor() || now - last < REST_STEP {
            return false;
        }
        if let Some(rest) = &mut self.rest {
            rest.0 = now;
        }
        let to = self.scale + 1;
        let stage = if self.predict(mean, to) <= self.room(self.stage) { self.stage } else { 1 };
        self.turn(stage, to)
    }

    /// Neue Wahl ohne Folgen für die Geduld.
    fn turn(&mut self, stage: usize, scale: usize) -> bool {
        self.mean = self.mean.map(|m| self.predict(m, scale));
        (self.stage, self.scale) = (stage, scale);
        (self.slow, self.roomy, self.blind) = (None, None, BLIND);
        true
    }

    /// Ab dem nächsten Bild rechnet die GPU je Bild `ms` nebenher (Felder des nächsten
    /// Weltstands in Scheiben), 0 = nichts mehr. Macht sofort Platz, statt der Messung
    /// hinterherzulaufen: erst über die Auflösung, sonst fest auf der langsamen Stufe. Danach
    /// gilt wieder die Wahl von vorher.
    pub fn background(&mut self, ms: f64) {
        if (ms > 0.0) == (self.background > 0.0) {
            self.background = ms;
            return;
        }
        self.background = ms;
        let Some(mean) = self.mean else { return };
        let to = match self.before.take() {
            Some(before) if ms <= 0.0 => before,
            _ => {
                self.before = Some((self.stage, self.scale));
                let fits = |stage: usize| self.predict(mean, self.least) <= self.room(stage);
                let stage = if self.stage == 0 && fits(0) { 0 } else { 1 };
                (stage, self.best(mean, stage).min(self.scale))
            }
        };
        self.mean = Some(self.predict(mean, to.1));
        (self.stage, self.scale) = to;
        (self.slow, self.roomy, self.blind) = (None, None, BLIND);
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
        (self.floor()..SCALES.len()).rev().find(|&k| self.predict(mean, k) <= room).unwrap_or(self.floor())
    }

    /// GPU-Zeit eines Bilds (ms), gemessen bei `now` (s). `true` = Auflösung oder Stufe neu.
    pub fn measured(&mut self, ms: f64, now: f64) -> bool {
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
            let floor = self.floor();
            if self.scale > floor && tight >= DOWN_AFTER {
                let to = self.best(mean, self.stage).min(self.scale - 1);
                return self.change(self.stage, to, mean, now, false);
            }
            // Auch die kleinste Auflösung reicht nicht: lieber fest langsamer als wechselnd.
            if self.stage == 0 && self.scale == floor && tight >= SLOWER_AFTER {
                let to = self.best(mean, 1);
                return self.change(1, to, mean, now, false);
            }
            return false;
        }
        // Solange nebenher gerechnet wird, bleibt es bei der Wahl: Das dauert keine Sekunde.
        if self.background > 0.0 {
            return false;
        }
        // Zurück auf die schnelle Stufe mit Luft, sonst eine Auflösung höher.
        let faster = self.stage == 1 && self.predict(mean, self.floor()) <= self.room(0) - 0.3;
        let sharper = self.scale + 1 < SCALES.len() && self.predict(mean, self.scale + 1) <= self.room(self.stage);
        let roomy = since(&mut self.roomy, faster || sharper);
        if faster && roomy >= FASTER_AFTER * self.patience[1] {
            return self.change(0, self.best(mean, 0), mean, now, true);
        }
        if sharper && !faster && roomy >= UP_AFTER * self.patience[0] {
            return self.change(self.stage, self.scale + 1, mean, now, true);
        }
        false
    }

    fn change(&mut self, stage: usize, scale: usize, mean: f64, now: f64, better: bool) -> bool {
        let kind = (stage != self.stage) as usize;
        if better {
            self.raised[kind] = now;
        } else {
            let hasty = now - self.raised[kind] < 8.0;
            let patience = &mut self.patience[kind];
            *patience = if hasty { (*patience * 2.0).min(8.0) } else { (*patience * 0.5).max(1.0) };
        }
        self.mean = Some(self.predict(mean, scale));
        (self.stage, self.scale) = (stage, scale);
        (self.slow, self.roomy, self.blind) = (None, None, BLIND);
        true
    }
}

/// Bilder je gezeigter Dauer, in Takten des Schirms (Stelle 0 = ein Takt).
pub type Shown = [u32; 6];

pub struct Pace {
    governor: Governor,
    clock: clock::Clock,
    /// Takt des Schirms (ns).
    period: f64,
    on: bool,
    /// Bildwechsel, für den das zuletzt geplante Bild gedacht ist (ns).
    goal: f64,
    /// Beginn des nächsten Bilds (ns), sobald er feststeht.
    at: Option<f64>,
    /// Beginn des laufenden Bilds (ns).
    start: f64,
    /// Bilder unterwegs: Nummer im `GpuTimer`, Beginn.
    sent: VecDeque<(u64, f64)>,
    /// Beginn bis Ende auf der GPU, geglättet (ns).
    lead: f64,
    /// Bildwechsel, zu dem das letzte fertige Bild erscheint, als Nummer des Takts.
    last_shown: Option<i64>,
    shown: Shown,
}

impl Pace {
    /// `display`: Kennung des Schirms (`CGDirectDisplayID`), `hertz` seine Bildrate. `on` =
    /// Schalter `dyn_scale`; ausgeschaltet zählt `Pace` nur mit. `least` = `dyn_min`.
    pub fn new(display: Option<u32>, hertz: f64, on: bool, least: f32) -> Pace {
        let clock = clock::Clock::start(display);
        let period = 1e9 / hertz.clamp(24.0, 500.0);
        Pace {
            governor: Governor::new(period * 1e-6, least),
            clock,
            period,
            on,
            goal: 0.0,
            at: None,
            start: 0.0,
            sent: VecDeque::new(),
            lead: 0.0,
            last_shown: None,
            shown: Default::default(),
        }
    }

    /// Interne Auflösung fürs nächste Bild, `None` = Schalter `render_scale` gilt.
    pub fn scale(&self) -> Option<f32> {
        self.on.then(|| self.governor.scale())
    }

    pub fn governor(&self) -> &Governor {
        &self.governor
    }

    /// S. `Governor::background`.
    pub fn background(&mut self, ms: f64) {
        self.governor.background(ms);
    }

    /// S. `Governor::rest`, einmal je Bild.
    pub fn rest(&mut self, still: bool) -> bool {
        self.on && self.governor.rest(still, clock::now() * 1e-9)
    }

    /// So lange kann die Ereignisschleife noch schlafen, bevor `wait` an der Reihe ist. `None` = jetzt.
    pub fn spare(&mut self) -> Option<Duration> {
        if !self.on {
            return None;
        }
        self.left(clock::now(), self.clock.last())
    }

    fn left(&mut self, now: f64, phase: Option<f64>) -> Option<Duration> {
        let left = self.plan(now, phase) - now - SPIN.as_nanos() as f64;
        (left >= 1.0).then(|| Duration::from_nanos(left as u64))
    }

    /// Wartet auf den Beginn des nächsten Bilds.
    pub fn wait(&mut self) {
        let now = clock::now();
        self.start = now;
        if !self.on {
            return;
        }
        let at = self.begin(now, self.clock.last());
        clock::sleep_until(at);
        self.start = clock::now();
    }

    /// Nimmt den geplanten Beginn heraus. Liegt er mehr als einen Abstand zurück, etwa weil das Fenster verdeckt war, gilt
    /// er nicht mehr. Nur hier: Fragte `left` neu, schliefe eine Schleife, die immer zu spät aufwacht, ohne je zu zeichnen.
    fn begin(&mut self, now: f64, phase: Option<f64>) -> f64 {
        let interval = self.governor.interval() * 1e6;
        self.at = self.at.filter(|at| *at > now - interval);
        let at = self.plan(now, phase);
        self.at = None;
        at
    }

    /// Legt den Beginn des nächsten Bilds fest (ns), einmal je Bild. Wie oft die Ereignisschleife danach fragt und wie
    /// spät sie aufwacht, ändert ihn nicht. `phase` = ein Bildwechsel des Schirms.
    fn plan(&mut self, now: f64, phase: Option<f64>) -> f64 {
        if let Some(at) = self.at {
            return at;
        }
        let interval = self.governor.interval() * 1e6;
        let before = self.lead + MARGIN * self.period;
        self.goal += interval;
        // Zu spät dran oder noch kein Takt: auf den nächsten erreichbaren Bildwechsel.
        if self.goal - before < now - 0.25 * self.period || self.goal - before > now + 2.0 * interval {
            self.goal = now + before;
        }
        if let Some(phase) = phase {
            self.goal = phase + ((self.goal - phase) / self.period - 0.25).ceil() * self.period;
        }
        *self.at.insert(self.goal - before)
    }

    /// Das Bild `serial` (Nummer im `GpuTimer`) ist eingereicht.
    pub fn begun(&mut self, serial: u64) {
        self.sent.push_back((serial, self.start));
        if self.sent.len() > 16 {
            self.sent.pop_front();
        }
    }

    /// Gemessene Bilder: Nummer, GPU-Zeit (ms), Ende auf der GPU (ns). `true` = neue Auflösung.
    pub fn measured(&mut self, frames: impl IntoIterator<Item = (u64, f64, f64)>) -> bool {
        let mut changed = false;
        for (serial, ms, end) in frames {
            while self.sent.front().is_some_and(|s| s.0 < serial) {
                self.sent.pop_front();
            }
            if let Some(&(_, start)) = self.sent.front().filter(|s| s.0 == serial) {
                let lead = end - start;
                // Steigt schnell, fällt langsam: Zu spät fertig kostet einen ganzen Takt.
                let k = if lead > self.lead { 0.25 } else { 0.03 };
                if (0.0..10.0 * self.period).contains(&lead) {
                    self.lead += (lead - self.lead) * if self.lead == 0.0 { 1.0 } else { k };
                }
            }
            if let Some(phase) = self.clock.last() {
                let mut at = ((end - phase) / self.period).ceil() as i64 + (phase / self.period).round() as i64;
                if let Some(last) = self.last_shown {
                    at = at.max(last + 1);
                    let gap = (at - last).clamp(1, self.shown.len() as i64);
                    self.shown[gap as usize - 1] += 1;
                }
                self.last_shown = Some(at);
            }
            if self.on {
                changed |= self.governor.measured(ms, end * 1e-9);
            }
        }
        changed
    }

    /// Wie lange die Bilder seit dem letzten Aufruf zu sehen waren (leer ohne Uhr des Schirms).
    pub fn take_shown(&mut self) -> Shown {
        std::mem::take(&mut self.shown)
    }

    /// Beginnt die Zählung von `take_shown` neu.
    pub fn restart(&mut self) {
        self.shown = Default::default();
    }

    /// Takt des Schirms (ms).
    pub fn period(&self) -> f64 {
        self.period * 1e-6
    }

    /// Eine Zeile fürs Protokoll.
    pub fn describe(&mut self) -> String {
        let shares = shares(&self.take_shown(), self.period());
        let scale = self.scale().map_or("fest".into(), |s| format!("{s}"));
        format!("gezeigt {shares} | Auflösung {scale}, Takt {:.1} ms", self.governor.interval())
    }
}

/// Anteile der Bilder je gezeigter Dauer: `16.7 ms 99.6 %, 25.0 ms 0.4 %`.
pub fn shares(shown: &Shown, period: f64) -> String {
    let all = shown.iter().sum::<u32>().max(1) as f64;
    let share = |(k, n): (usize, &u32)| format!("{:.1} ms {:.1} %", k as f64 * period, 100.0 * *n as f64 / all);
    let parts: Vec<_> = (1..).zip(shown).filter(|(_, n)| **n > 0).map(share).collect();
    if parts.is_empty() { "unbekannt".into() } else { parts.join(", ") }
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
        for cost in [18.0, 24.0, 40.0] {
            let mut g = Governor::new(HZ120, 0.5);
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
                assert!(t < 101.4 || g.scale() >= 0.67, "{cost}: {} nach {t}", g.scale());
                last = g.scale();
            }
            g.rest(false, t);
            assert!(g.scale() <= before.0.max(0.67));
            if before.0 < 0.67 {
                assert_eq!((g.scale(), g.interval()), before, "{cost}");
            }
        }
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

    /// Takt eines Schirms mit 120 Hz (ns). Er meldet seine Bildwechsel bis 0,1 ms daneben.
    const T: f64 = 1e9 / 120.0;

    fn phase(t: f64) -> Option<f64> {
        Some((t / T).floor() * T + (t * 1e-6).sin() * 1e5)
    }

    /// Bildanfänge (ns) einer Ereignisschleife. Eingaben wecken sie `asked`-mal je Bild, ihr Wecker kommt `late` zu spät.
    fn looped(asked: u32, late: impl Fn(u32) -> f64) -> Vec<f64> {
        let mut p = Pace::new(None, 120.0, true, 0.5);
        p.lead = 14e6;
        let (mut now, mut starts) = (1e9, Vec::new());
        for n in 0..200 {
            if let Some(left) = p.left(now, phase(now)) {
                let (from, left) = (now, left.as_nanos() as f64);
                for k in 1..=asked {
                    now = from + left * k as f64 / (asked + 1) as f64;
                    let again = p.left(now, phase(now)).expect("noch nicht dran").as_nanos() as f64;
                    assert!((now + again - from - left).abs() < 2.0, "Bild {n}: der Beginn wandert");
                }
                now = from + left + 1.0 + late(n);
                assert_eq!(p.left(now, phase(now)), None, "Bild {n}: schläft noch einmal, statt zu zeichnen");
            }
            now = p.begin(now, phase(now)).max(now);
            starts.push(now);
            now += 5e6;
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
            let phase = phase(now).unwrap();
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
        let mut p = Pace::new(None, 120.0, true, 0.5);
        p.lead = 14e6;
        let mut now = p.begin(1e9, phase(1e9)).max(1e9) + 5e6;
        assert!(p.left(now, phase(now)).is_some());
        now += 60e9;
        assert_eq!(p.left(now, phase(now)), None);
        let first = p.begin(now, phase(now));
        assert!((-0.25 * T..=0.76 * T).contains(&(first - now)), "{} ms", (first - now) * 1e-6);
        now = first.max(now) + 5e6;
        let second = p.begin(now, phase(now));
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
