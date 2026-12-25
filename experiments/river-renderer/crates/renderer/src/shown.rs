//! Was wirklich am Schirm stand: je übergebenem Bild ein Eintrag mit Art, Zeitpunkt des Inhalts,
//! jüngster Eingabe, Übergabe und dem Bildwechsel, zu dem es erschien. Daraus echte und gezeigte
//! Bilder je Sekunde, Abstände am Schirm, Eingabe bis Schirm und Ruck.
//!
//! Alle Zeitpunkte sind ns auf der Uhr von `now`. Auf dem Mac ist das `mach_absolute_time`, dieselbe
//! Uhr wie in `pace.rs`, in den Stempeln der GPU, in `presentedTime` und in `NSEvent.timestamp`
//! (die letzten beiden in Sekunden).
//!
//! Den Bildwechsel meldet nur macOS (`MTLDrawable.presentedTime`). Anderswo und bei unbrauchbaren
//! Werten bleibt er unbekannt. Eine Übergabe ersetzt ihn nie: Sie sagt nicht, ob und wann ein Bild
//! erscheint. Auch `presentedTime` ist erst der Bildwechsel, Zeilenaufbau und Reaktion des Panels
//! kommen dazu.
//!
//! Aufruf: `input` je Eingabe → vor dem Rechnen der Szene `newest` merken → je Bild Fläche holen,
//! übergeben, `handed` → alle paar Sekunden `take`, am Ende `csv`.

use std::collections::VecDeque;
use std::fmt::Write;
use std::time::Instant;

/// So viele Bilder später muss ein Bildwechsel gemeldet sein.
const PATIENCE: usize = 16;
/// Weiter als das (ns) liegen Übergabe und Bildwechsel nie auseinander. Mehr meldet ein gesperrter
/// oder schlafender Schirm.
const ABSURD: f64 = 1e9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Gerechnete Szene, zum ersten Mal übergeben.
    Real,
    Between,
    /// Ein schon übergebenes Bild noch einmal, auch mit frischer Oberfläche.
    Repeat,
}

/// Was der Rufer über ein Bild weiß.
#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub kind: Kind,
    /// Zeitpunkt, den die Szene zeigt: `host(now)` des echten Bilds, beim Zwischenbild die Mitte
    /// seiner beiden Nachbarn. Kamera und Spielzeit laufen darauf.
    pub content: f64,
    /// `Shown::newest`, als die Szene gerechnet wurde. Ein Zwischenbild trägt die Eingabe des
    /// SPÄTEREN Nachbarn, es zeigt sie schon zur Hälfte.
    pub input: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fate {
    Open,
    At(f64),
    /// Nie am Schirm (`presentedTime` 0).
    Dropped,
    Unknown,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    image: Image,
    /// `drawableID`: Die Meldungen kommen in beliebiger Reihenfolge.
    drawable: Option<u64>,
    handed: f64,
    fate: Fate,
}

/// Mitschrift eines Fensters. Behält alle Bilder bis zum Ende, gedacht für Messläufe.
pub struct Shown {
    hertz: f64,
    tap: Option<tap::Tap>,
    inputs: Vec<f64>,
    open: VecDeque<Entry>,
    past: Vec<Entry>,
    tally: Tally,
}

impl Shown {
    /// Vor dem ersten Bild der Fläche. `hertz` = Bildrate des Schirms.
    pub fn new(surface: &wgpu::Surface<'_>, hertz: f64) -> Shown {
        Shown::with(tap::Tap::attach(surface), hertz)
    }

    fn with(tap: Option<tap::Tap>, hertz: f64) -> Shown {
        let (inputs, open, past, tally) = Default::default();
        Shown { hertz, tap, inputs, open, past, tally }
    }

    /// Eine Eingabe kommt im Programm an; `at` = `event_time()`.
    pub fn input(&mut self, at: f64) {
        self.tally.waits.push(now() - at);
        // Zwei Geräte können sich um Bruchteile einer Millisekunde überholen.
        self.inputs.push(self.newest().map_or(at, |last| at.max(last)));
    }

    /// Jüngste Eingabe bis jetzt.
    pub fn newest(&self) -> Option<f64> {
        self.inputs.last().copied()
    }

    /// Dieses Bild ist übergeben (`queue.present`), und zwar in der zuletzt geholten Fläche.
    pub fn handed(&mut self, image: Image) {
        let drawable = self.tap.as_ref().map(tap::Tap::drawable);
        self.hand(image, drawable, now());
    }

    fn hand(&mut self, image: Image, drawable: Option<u64>, handed: f64) {
        self.open.push_back(Entry { image, drawable, handed, fate: Fate::Open });
        let times = self.tap.as_ref().map(tap::Tap::times).unwrap_or_default();
        self.presented(&times);
    }

    /// Gemeldete Bildwechsel: `drawableID`, Zeitpunkt (0 = nie gezeigt).
    fn presented(&mut self, times: &[(u64, f64)]) {
        for (id, at) in times {
            let Some(e) = self.open.iter_mut().find(|e| e.drawable == Some(*id)) else { continue };
            e.fate = match *at {
                0.0 => Fate::Dropped,
                at if (at - e.handed).abs() > ABSURD => Fate::Unknown,
                at => Fate::At(at),
            };
        }
        while self.open.front().is_some_and(|e| e.fate != Fate::Open) || self.open.len() > PATIENCE {
            self.settle();
        }
    }

    /// Verbucht das älteste offene Bild.
    fn settle(&mut self) {
        let Some(e) = self.open.pop_front() else { return };
        self.tally.add(&e, &self.inputs);
        self.past.push(e);
    }

    /// Niemand sieht das Fenster, oder die Bilder stehen: Die Lücke bis zum nächsten Bild zählt nicht.
    pub fn pause(&mut self) {
        while !self.open.is_empty() {
            self.settle();
        }
        (self.tally.last, self.tally.middle) = (None, None);
        self.tally.seen = [self.inputs.len(); 2];
    }

    /// Auswertung seit dem vorigen Aufruf. Die letzten paar Bilder sind noch unterwegs und zählen
    /// beim nächsten Mal.
    pub fn take(&mut self) -> Summary {
        self.tally.take(self.hertz)
    }

    /// Alle Bilder bisher, eine Zeile je Bild. `schirm_ms` ist leer, solange der Bildwechsel
    /// unbekannt ist.
    pub fn csv(&self) -> String {
        let mut out = String::from("art,drawable,inhalt_ms,eingabe_ms,uebergabe_ms,schirm_ms\n");
        let ms = |t: f64| format!("{:.3}", t * 1e-6);
        for Entry { image, drawable, handed, fate } in self.past.iter().chain(&self.open) {
            let kind = match image.kind {
                Kind::Real => "echt",
                Kind::Between => "zwischen",
                Kind::Repeat => "wiederholt",
            };
            let drawable = drawable.map_or(String::new(), |d| d.to_string());
            let input = image.input.map_or(String::new(), ms);
            let screen = match fate {
                Fate::At(t) => ms(*t),
                Fate::Dropped => "verworfen".into(),
                Fate::Open | Fate::Unknown => String::new(),
            };
            let _ = writeln!(out, "{kind},{drawable},{},{input},{},{screen}", ms(image.content), ms(*handed));
        }
        out
    }
}

/// Reine Rechnung über die Bilder in der Reihenfolge ihrer Übergabe.
#[derive(Default)]
struct Tally {
    /// Schirm und Inhalt des letzten gezeigten Bilds.
    last: Option<(f64, f64)>,
    /// Kleinster Abstand bisher am letzten Zwischenbild; der zum nächsten Bild fehlt noch.
    middle: Option<f64>,
    /// So viele Eingaben stecken schon in gezeigten Bildern: echte, Zwischenbilder.
    seen: [usize; 2],
    /// Gezeigt: echte, Zwischenbilder.
    shown: [u32; 2],
    repeats: u32,
    dropped: u32,
    unknown: u32,
    gaps: Vec<f64>,
    /// Je Zwischenbild der kleinere Abstand zu seinen Nachbarn.
    ticks: Vec<f64>,
    jerks: Vec<f64>,
    ages: Vec<f64>,
    real_ages: Vec<f64>,
    delays: [Vec<f64>; 2],
    waits: Vec<f64>,
}

impl Tally {
    fn add(&mut self, e: &Entry, inputs: &[f64]) {
        let at = match e.fate {
            Fate::At(at) => at,
            Fate::Dropped => {
                self.dropped += 1;
                // Hier hätte es gestanden: Dann zählt der ganze Abstand seiner Nachbarn.
                if e.image.kind == Kind::Between {
                    self.middle.get_or_insert(f64::INFINITY);
                }
                return;
            }
            Fate::Open | Fate::Unknown => return self.unknown += 1,
        };
        let Image { kind, content, input } = e.image;
        // Das erste Bild nach einer Pause ist nur der Anfang des ersten Abstands.
        if let Some((before, showed)) = self.last.replace((at, content)) {
            self.gaps.push(at - before);
            self.ticks.extend(self.middle.take().map(|m| m.min(at - before)));
            if kind == Kind::Between {
                self.middle = Some(at - before);
            }
            self.jerks.push(((at - before) - (content - showed)).abs());
            match kind {
                Kind::Repeat => self.repeats += 1,
                _ => {
                    self.shown[(kind == Kind::Between) as usize] += 1;
                    self.ages.push(at - content);
                    if kind == Kind::Real {
                        self.real_ages.push(at - content);
                    }
                }
            }
        }
        // Jede Eingabe zählt einmal: im ersten GEZEIGTEN Bild, das sie enthält. Steckte sie zuerst
        // in einem verworfenen, wartet sie weiter. Im Zwischenbild zählt sie nur, wenn sie noch in
        // keinem echten zu sehen war.
        let has = input.map_or(0, |u| inputs.partition_point(|i| *i <= u));
        let k = (kind == Kind::Between) as usize;
        let from = if k == 1 { self.seen[0].max(self.seen[1]) } else { self.seen[0] };
        if has > from {
            self.delays[k].extend(inputs[from..has].iter().map(|i| at - i));
            self.seen[k] = has;
        }
    }

    fn take(&mut self, hertz: f64) -> Summary {
        let mut done = std::mem::take(self);
        (self.last, self.middle, self.seen) = (done.last, done.middle, done.seen);
        let seconds = done.gaps.iter().sum::<f64>() * 1e-9;
        let rate = |n: u32| if seconds > 0.0 { n as f64 / seconds } else { 0.0 };
        let [real, between] = done.delays;
        Summary {
            hertz,
            real: rate(done.shown[0]),
            shown: rate(done.shown[0] + done.shown[1]),
            between: done.shown[1],
            repeats: done.repeats,
            dropped: done.dropped,
            unknown: done.unknown,
            tick: percentile(&mut done.ticks, 0.5),
            gap: percentiles(done.gaps),
            age: percentiles(done.ages),
            real_age: percentiles(done.real_ages),
            real_delay: percentiles(real),
            between_delay: percentiles(between),
            wait: percentiles(done.waits),
            jerk: percentiles(done.jerks),
        }
    }
}

/// p50, p95, p99 in ms, `None` ohne Werte.
pub type Percentiles = Option<[f64; 3]>;

fn percentiles(mut v: Vec<f64>) -> Percentiles {
    let [a, b, c] = [0.5, 0.95, 0.99].map(|q| percentile(&mut v, q));
    Some([a?, b?, c?])
}

/// In ms. Sortiert `v`.
fn percentile(v: &mut [f64], q: f64) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    v.get((v.len().checked_sub(1)? as f64 * q).round() as usize).map(|t| t * 1e-6)
}

#[derive(Clone, Copy, Debug)]
pub struct Summary {
    /// Bildrate des Schirms.
    pub hertz: f64,
    /// Echte Bilder und alle verschiedenen Bilder je Sekunde, die am Schirm standen.
    pub real: f64,
    pub shown: f64,
    /// Zahl der gezeigten Zwischenbilder.
    pub between: u32,
    /// Bildwechsel ohne neuen Inhalt.
    pub repeats: u32,
    pub dropped: u32,
    /// Übergeben, Bildwechsel unbekannt.
    pub unknown: u32,
    /// Takt, den der Schirm an den Zwischenbildern wirklich hält (ms): Median des kleineren Abstands zu ihren
    /// Nachbarn. Bilder ohne Zwischenbild daneben sagen darüber nichts.
    pub tick: Option<f64>,
    /// Abstände am Schirm.
    pub gap: Percentiles,
    /// Alter des Inhalts, wenn er erscheint. Die Latenz einer laufenden Bewegung, auch ohne Eingaben (Prüfablauf).
    pub age: Percentiles,
    /// Dasselbe nur für echte Bilder: für den Vergleich mit und ohne Zwischenbilder die sauberste Zahl.
    pub real_age: Percentiles,
    /// Eingabe bis zum ersten echten Bild, das sie ganz zeigt.
    pub real_delay: Percentiles,
    /// Eingabe bis zum ersten Zwischenbild davor. Es zeigt sie erst zur Hälfte.
    pub between_delay: Percentiles,
    /// Davon: Gerät bis `Shown::input`, also bis winit sie zustellt.
    pub wait: Percentiles,
    /// Je Bildwechsel: um so viel weicht der Schritt am Schirm vom Schritt des Inhalts ab.
    /// 0 = gleichmäßige Bewegung, auch bei ungleichen Abständen.
    pub jerk: Percentiles,
}

impl Summary {
    /// Der Schirm wechselt seltener, als er kann, obwohl Zwischenbilder jeden Wechsel füllen sollten (ProMotion
    /// fällt im Fenster gern auf 60 Hz). Dann ist die Hälfte der Arbeit umsonst, und alles kommt später.
    pub fn slowed(&self) -> bool {
        self.tick.is_some_and(|t| t * self.hertz > 1500.0)
    }

    /// Eine Zeile fürs Protokoll. Dreiergruppen sind p50/p95/p99 in ms.
    pub fn describe(&self) -> String {
        let group = |p: Percentiles| p.map_or("–".into(), |p| p.map(|v| format!("{v:.1}")).join("/"));
        let Some(_) = self.gap else {
            return format!("Schirm unbekannt: {} Bilder übergeben, {} verworfen", self.unknown, self.dropped);
        };
        let mut line = format!("Schirm {:.1}/s gezeigt, davon {:.1}/s echt", self.shown, self.real);
        if let Some(tick) = self.tick.filter(|_| self.slowed()) {
            line = format!("SCHIRM NUR {:.0} VON {:.0} HZ | {line}", 1e3 / tick, self.hertz);
        }
        for (n, what) in [(self.dropped, "verworfen"), (self.repeats, "wiederholt"), (self.unknown, "unbekannt")] {
            if n > 0 {
                let _ = write!(line, ", {n} {what}");
            }
        }
        let _ = write!(line, " | Abstand {} ms, Ruck {}", group(self.gap), group(self.jerk));
        let _ = write!(line, " | Alter {} | Eingabe bis echtes Bild {}", group(self.age), group(self.real_delay));
        if self.between > 0 {
            let _ = write!(line, ", bis Zwischenbild {}", group(self.between_delay));
        }
        let _ = write!(line, ", davon bis zur Annahme {}", group(self.wait));
        line
    }
}

/// `at` auf der Uhr von `now`.
pub fn host(at: Instant) -> f64 {
    now() - at.elapsed().as_nanos() as f64
}

#[cfg(target_os = "macos")]
pub use tap::{event_time, now};

#[cfg(target_os = "macos")]
mod tap {
    //! Zugang zum Drawable. wgpu-hal 31 hält es in `metal::SurfaceTexture` privat, öffentlich ist nur die
    //! Ebene (`metal::Surface::render_layer`). Sie bekommt deshalb zur Laufzeit eine Unterklasse, deren
    //! `nextDrawable` das Drawable der Oberklasse holt, daran den Rückruf hängt und es unverändert
    //! weitergibt; so arbeitet auch Key-Value Observing. Ohne `Shown` geschieht nichts davon.

    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

    use block2::RcBlock;
    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, Sel};
    use objc2::{MainThreadMarker, class, msg_send, sel};

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}

    unsafe extern "C" {
        fn clock_gettime_nsec_np(clock: u32) -> u64;
    }

    /// Jetzt: `mach_absolute_time` in ns.
    pub fn now() -> f64 {
        const UPTIME_RAW: u32 = 8;
        // SAFETY: Kennt keine Zeiger.
        unsafe { clock_gettime_nsec_np(UPTIME_RAW) as f64 }
    }

    /// Zeitpunkt des Ereignisses, das AppKit gerade zustellt; nur in einem Ereignis von winit rufen. winit selbst
    /// lässt ihn weg. Ohne brauchbaren Stempel (selbst erzeugtes Ereignis) `now()`.
    pub fn event_time() -> f64 {
        let now = now();
        if MainThreadMarker::new().is_none() {
            return now;
        }
        // SAFETY: Auf dem Hauptfaden, das Ereignis lebt mindestens bis zum nächsten.
        let event = unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let event: *mut AnyObject = msg_send![app, currentEvent];
            event.as_ref()
        };
        event.map_or(now, |event| stamp(event, now))
    }

    /// `event` ist ein `NSEvent`.
    fn stamp(event: &AnyObject, now: f64) -> f64 {
        // SAFETY: `timestamp` hat jedes Ereignis.
        let seconds: f64 = unsafe { msg_send![event, timestamp] };
        let at = seconds * 1e9;
        // Älter als jeder Hänger: ein Rest von früher, nicht dieses Ereignis.
        if (0.0..10e9).contains(&(now - at)) { at } else { now }
    }

    #[derive(Default)]
    struct State {
        /// Zuletzt geholtes Drawable.
        drawable: AtomicU64,
        times: Mutex<Vec<(u64, f64)>>,
    }

    /// Wer gerade mitschreibt. Ein Prozess hat ein Fenster.
    static LISTENER: Mutex<Option<Arc<State>>> = Mutex::new(None);
    /// Unsere Klasse und die darüber.
    static CLASS: OnceLock<Option<[&AnyClass; 2]>> = OnceLock::new();

    pub struct Tap(Arc<State>);

    impl Tap {
        /// `None`, wenn die Fläche nicht über Metal läuft.
        pub fn attach(surface: &wgpu::Surface<'_>) -> Option<Tap> {
            // SAFETY: Die Fläche wird nur gelesen.
            let surface = unsafe { surface.as_hal::<wgpu::hal::api::Metal>() }?;
            let layer = surface.render_layer().lock();
            let layer: &AnyObject = &layer;
            let [ours, above] = (*CLASS.get_or_init(|| subclass(layer.class())))?;
            if layer.class() != ours {
                if layer.class() != above {
                    return None;
                }
                // SAFETY: `ours` erbt von genau dieser Klasse, hat keine eigenen Felder und überschreibt eine Methode mit
                // gleicher Signatur. Die Sperre von wgpu hält andere Rufer von `nextDrawable` fern.
                unsafe { AnyObject::set_class(layer, ours) };
            }
            let state = Arc::<State>::default();
            *lock(&LISTENER) = Some(state.clone());
            Some(Tap(state))
        }

        /// `drawableID` der zuletzt geholten Fläche.
        pub fn drawable(&self) -> u64 {
            self.0.drawable.load(Ordering::Relaxed)
        }

        /// Seit dem vorigen Aufruf gemeldete Bildwechsel (ns), 0 = nie gezeigt.
        pub fn times(&self) -> Vec<(u64, f64)> {
            std::mem::take(&mut *lock(&self.0.times))
        }
    }

    impl Drop for Tap {
        fn drop(&mut self) {
            lock(&LISTENER).take_if(|state| Arc::ptr_eq(state, &self.0));
        }
    }

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn subclass(above: &'static AnyClass) -> Option<[&'static AnyClass; 2]> {
        let mut builder = ClassBuilder::new(c"RiverSimShownLayer", above)?;
        // SAFETY: Signatur wie `-[CAMetalLayer nextDrawable]`.
        unsafe { builder.add_method(sel!(nextDrawable), next_drawable as extern "C-unwind" fn(_, _) -> _) };
        Some([builder.register(), above])
    }

    extern "C-unwind" fn next_drawable(layer: &AnyObject, _: Sel) -> *mut AnyObject {
        let [_, above] = CLASS.get().copied().flatten().expect("angelegt vor `set_class`");
        // SAFETY: Aufruf der Oberklasse; das Ergebnis liegt im Autorelease-Pool des Rufers und geht so weiter.
        let drawable: *mut AnyObject = unsafe { msg_send![super(layer, above), nextDrawable] };
        let state = lock(&LISTENER).clone();
        // SAFETY: Lebt im Pool des Rufers.
        if let (Some(state), Some(found)) = (state, unsafe { drawable.as_ref() }) {
            listen(found, state);
        }
        drawable
    }

    /// `found` ist ein `MTLDrawable`.
    fn listen(found: &AnyObject, state: Arc<State>) {
        // SAFETY: Beide Methoden gibt es seit macOS 10.15.4. Metal kopiert den Block und ruft ihn auf einem eigenen Faden
        // mit einem gültigen Drawable, er fasst nur `State` an.
        unsafe {
            let id: usize = msg_send![found, drawableID];
            state.drawable.store(id as u64, Ordering::Relaxed);
            let told = RcBlock::new(move |shown: NonNull<AnyObject>| {
                let at: f64 = msg_send![shown.as_ref(), presentedTime];
                lock(&state.times).push((id as u64, at * 1e9));
            });
            let () = msg_send![found, addPresentedHandler: &*told];
        }
    }

    /// Attrappe für Drawable und Ereignis: Das System nennt beide Zeitpunkte in Sekunden.
    #[test]
    fn seconds_of_the_system_become_nanoseconds() {
        use objc2::rc::Retained;

        extern "C-unwind" fn id(_: &AnyObject, _: Sel) -> usize {
            7
        }
        extern "C-unwind" fn at(_: &AnyObject, _: Sel) -> f64 {
            12.5
        }
        extern "C-unwind" fn add(this: &AnyObject, _: Sel, told: &block2::Block<dyn Fn(NonNull<AnyObject>)>) {
            told.call((NonNull::from(this),));
        }
        let mut fake = ClassBuilder::new(c"RiverSimFakeDrawable", class!(NSObject)).unwrap();
        // SAFETY: Signaturen wie bei `MTLDrawable` und `NSEvent`.
        let fake: Retained<AnyObject> = unsafe {
            fake.add_method(sel!(drawableID), id as extern "C-unwind" fn(_, _) -> _);
            fake.add_method(sel!(presentedTime), at as extern "C-unwind" fn(_, _) -> _);
            fake.add_method(sel!(timestamp), at as extern "C-unwind" fn(_, _) -> _);
            fake.add_method(sel!(addPresentedHandler:), add as extern "C-unwind" fn(_, _, _) -> _);
            msg_send![fake.register(), new]
        };
        let tap = Tap(Arc::default());
        listen(&fake, tap.0.clone());
        assert_eq!((tap.drawable(), tap.times()), (7, vec![(7, 12.5e9)]));
        assert_eq!(stamp(&fake, 12.6e9), 12.5e9);
        assert_eq!(stamp(&fake, 12.4e9), 12.4e9, "aus der Zukunft");
        assert_eq!(stamp(&fake, 60e9), 60e9, "ein Rest von früher");
    }
}

/// Wie in `pace.rs`: Hier meldet niemand den Bildwechsel.
#[cfg(not(target_os = "macos"))]
mod tap {
    pub enum Tap {}

    impl Tap {
        pub fn attach(_: &wgpu::Surface<'_>) -> Option<Tap> {
            None
        }

        pub fn drawable(&self) -> u64 {
            match *self {}
        }

        pub fn times(&self) -> Vec<(u64, f64)> {
            match *self {}
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn now() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as f64 + 1.0
}

/// Hier ohne Stempel des Geräts: der Zeitpunkt der Annahme.
#[cfg(not(target_os = "macos"))]
pub fn event_time() -> f64 {
    now()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: f64 = 1e6;
    /// Takt eines Schirms mit 120 Hz.
    const T: f64 = 1e9 / 120.0;

    /// Mitschrift ohne Fenster. `show` übergibt ein Bild und meldet gleich, wann es erschien.
    struct Rig(Shown, u64);

    impl Rig {
        fn new(inputs: &[f64]) -> Rig {
            let mut shown = Shown::with(None, 120.0);
            shown.inputs = inputs.to_vec();
            Rig(shown, 0)
        }

        fn show(&mut self, kind: Kind, content: f64, input: Option<f64>, at: f64) {
            self.1 += 1;
            self.0.hand(Image { kind, content, input }, Some(self.1), at.max(1.0));
            self.0.presented(&[(self.1, at)]);
        }

        fn take(&mut self) -> Summary {
            self.0.take()
        }
    }

    fn near(a: Percentiles, b: [f64; 3]) {
        let a = a.expect("keine Werte");
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01), "{a:?} statt {b:?}");
    }

    /// 60 echte Bilder/s auf 120 Hz, dazwischen je ein Zwischenbild, das 40 ms nach dem Inhalt des
    /// späteren Nachbarn erscheint.
    #[test]
    fn sixty_real_frames_make_a_hundred_and_twenty_shown() {
        let inputs: Vec<f64> = (0..100).map(|n| n as f64 * 2.0 * T).collect();
        let mut r = Rig::new(&inputs);
        for (n, input) in inputs.iter().enumerate() {
            let start = n as f64 * 2.0 * T;
            r.show(Kind::Between, start - T, Some(*input), start + 40.0 * MS);
            r.show(Kind::Real, start, Some(*input), start + 40.0 * MS + T);
        }
        let s = r.take();
        assert!((s.shown - 120.0).abs() < 0.5 && (s.real - 60.0).abs() < 0.5, "{s:?}");
        assert!(!s.slowed());
        near(s.gap, [8.33; 3]);
        near(s.age, [48.33; 3]);
        near(s.real_age, [48.33; 3]);
        near(s.jerk, [0.0; 3]);
        near(s.between_delay, [40.0; 3]);
        near(s.real_delay, [48.33; 3]);
        assert_eq!((s.dropped, s.repeats, s.unknown), (0, 0, 0));
    }

    /// 40 echte Bilder/s: Die Mitte liegt zwischen zwei Bildwechseln. Der Ruck zeigt es. Dieselben
    /// ungleichen Abstände mit passendem Inhalt sind kein Ruck.
    #[test]
    fn a_middle_between_two_refreshes_jerks() {
        let run = |half: f64| {
            let mut r = Rig::new(&[]);
            for n in 0..60 {
                let start = n as f64 * 3.0 * T;
                r.show(Kind::Between, start - half, None, start + 5.0 * T);
                r.show(Kind::Real, start, None, start + 6.0 * T);
            }
            r.take()
        };
        near(run(1.5 * T).jerk, [4.17; 3]);
        // Das Zwischenbild zeigt hier 6,5 Takte alten Inhalt, das echte 6.
        near(run(1.5 * T).age, [50.0, 54.17, 54.17]);
        near(run(1.5 * T).real_age, [50.0; 3]);
        assert!(!run(1.5 * T).slowed(), "80 von 120 sind hier alle");
        near(run(T).jerk, [0.0; 3]);
        near(run(T).gap, [8.33, 16.67, 16.67]);
    }

    /// Gleichmäßige Abstände, aber der Inhalt läuft ungleich.
    #[test]
    fn even_gaps_hide_an_uneven_content() {
        let mut r = Rig::new(&[]);
        for n in 0..50 {
            let late = if n % 2 == 0 { 0.0 } else { 3.0 * MS };
            r.show(Kind::Real, n as f64 * 2.0 * T + late, None, n as f64 * 2.0 * T + 30.0 * MS);
        }
        let s = r.take();
        near(s.gap, [16.67; 3]);
        near(s.jerk, [3.0; 3]);
    }

    /// Eine Eingabe, deren Bild nie am Schirm stand, zählt bis zum nächsten gezeigten.
    #[test]
    fn a_dropped_frame_keeps_its_input_waiting() {
        let mut r = Rig::new(&[10.0 * MS, 20.0 * MS]);
        r.show(Kind::Real, 0.0, None, 5.0 * MS);
        r.show(Kind::Real, 12.0 * MS, Some(10.0 * MS), 0.0);
        r.show(Kind::Real, 25.0 * MS, Some(20.0 * MS), 50.0 * MS);
        let s = r.take();
        assert_eq!((s.dropped, s.unknown), (1, 0));
        near(s.gap, [45.0; 3]);
        near(s.real_delay, [40.0, 40.0, 40.0]);
        assert_eq!(r.0.csv().lines().filter(|l| l.ends_with(",verworfen")).count(), 1);
    }

    /// Dasselbe Bild noch einmal ist kein weiteres gezeigtes und bringt keine Eingabe näher.
    #[test]
    fn a_repeated_frame_is_no_new_one() {
        let mut r = Rig::new(&[MS]);
        for n in 0..60 {
            let start = n as f64 * 2.0 * T;
            r.show(Kind::Real, start, Some(MS), start + 2.0 * T);
            r.show(Kind::Repeat, start, Some(MS), start + 3.0 * T);
        }
        let s = r.take();
        assert!((s.shown - 60.0).abs() < 1.0 && s.repeats == 60, "{s:?}");
        near(s.real_delay, [2.0 * T / MS - 1.0; 3]);
        near(s.jerk, [8.33; 3]);
    }

    /// Nach einer Zeit ohne Zwischenbilder (Strich) zählt das erste nicht als Antwort auf alles,
    /// was die echten längst gezeigt haben. Die Auswertung läuft über die Grenze zweier Abschnitte.
    #[test]
    fn a_between_frame_answers_only_what_is_new() {
        let mut r = Rig::new(&[MS, 100.0 * MS]);
        r.show(Kind::Real, 2.0 * MS, Some(MS), 20.0 * MS);
        near(r.take().real_delay, [19.0; 3]);
        r.show(Kind::Between, 90.0 * MS, Some(100.0 * MS), 120.0 * MS);
        r.show(Kind::Real, 101.0 * MS, Some(100.0 * MS), 128.0 * MS);
        let s = r.take();
        near(s.between_delay, [20.0; 3]);
        near(s.real_delay, [28.0; 3]);
        near(s.gap, [100.0, 100.0, 100.0]);
    }

    /// Der Schirm fällt auf 60 Hz. Übergeben werden weiter 120 Bilder/s, davon verschwindet die
    /// Hälfte; oder die Fläche bremst alles auf 60, davon 30 echte. Beides steht vorn in der Zeile.
    #[test]
    fn a_screen_that_slowed_down_stands_out() {
        for lost in [true, false] {
            let mut r = Rig::new(&[]);
            for n in 0..100 {
                let start = n as f64 * if lost { 2.0 } else { 4.0 } * T;
                r.show(Kind::Between, start, None, start + 5.0 * T);
                r.show(Kind::Real, start + T, None, if lost { 0.0 } else { start + 7.0 * T });
            }
            let s = r.take();
            assert!((s.shown - 60.0).abs() < 1.0 && s.slowed(), "{s:?}");
            assert!(s.describe().starts_with("SCHIRM NUR 60 VON 120 HZ | Schirm 60.0/s gezeigt"), "{}", s.describe());
            assert_eq!(s.dropped, if lost { 100 } else { 0 });
        }
    }

    /// Verschwinden auf 60 Hz gerade die Zwischenbilder, bleiben 60 echte: Auch das ist ein langsamer Schirm.
    #[test]
    fn a_screen_that_skips_every_between_frame_is_slow() {
        let mut r = Rig::new(&[]);
        for n in 0..60 {
            let start = n as f64 * 2.0 * T;
            r.show(Kind::Between, start - T, None, 0.0);
            r.show(Kind::Real, start, None, start + 4.0 * T);
        }
        let s = r.take();
        assert!((s.real - 60.0).abs() < 1.0 && s.between == 0 && s.dropped == 60 && s.slowed(), "{s:?}");
    }

    /// Nur die Abstände an Zwischenbildern sagen etwas über den Schirm: Wenige Paare unter vielen echten Bildern sind
    /// kein langsamer Schirm, und fällt er im Abschnitt auf 60 Hz, verdecken es die schnellen Bilder davor nicht.
    #[test]
    fn only_the_neighbours_of_a_between_frame_count() {
        let mut r = Rig::new(&[]);
        let mut at = 0.0;
        for n in 0..300 {
            if n % 30 == 1 {
                r.show(Kind::Between, at + T, None, at + T);
            }
            at += 2.0 * T;
            r.show(Kind::Real, at, None, at);
        }
        let s = r.take();
        assert!(s.between == 10 && !s.slowed(), "{s:?}");

        for n in 0..200 {
            let step = if n < 40 { T } else { 2.0 * T };
            r.show(Kind::Between, at + step, None, at + step);
            at += 2.0 * step;
            r.show(Kind::Real, at, None, at);
        }
        assert!(r.take().slowed());
        // Ohne Zwischenbilder sind 60 in Ordnung.
        (0..60).for_each(|n| r.show(Kind::Real, at, None, at + (n + 1) as f64 * 2.0 * T));
        assert_eq!(r.take().tick, None);
    }

    /// Meldungen kommen in beliebiger Reihenfolge, auch gar nicht oder mit Unsinn (Schirm schläft).
    #[test]
    fn reports_find_their_frame_by_its_drawable() {
        let mut s = Shown::with(None, 120.0);
        let image = |n: u64| Image { kind: Kind::Real, content: n as f64 * T, input: None };
        (0..3).for_each(|n| s.hand(image(n), Some(n), n as f64 * T + 1.0));
        s.presented(&[(2, 5.0 * T), (1, 4.0 * T)]);
        assert_eq!((s.past.len(), s.open.len()), (0, 3), "Bild 0 fehlt noch");
        s.presented(&[(0, 3.0 * T), (77, 9.0 * T)]);
        assert_eq!((s.past.len(), s.open.len()), (3, 0));
        near(s.take().gap, [8.33; 3]);

        s.hand(image(3), Some(3), 3.0 * T);
        s.presented(&[(3, 7e12)]);
        assert_eq!(s.take().unknown, 1);
        // Nie gemeldet: Es hält die übrigen nicht ewig auf.
        (4..4 + 2 * PATIENCE as u64).for_each(|n| {
            s.hand(image(n), Some(n), n as f64 * T);
            if n > 4 {
                s.presented(&[(n, 0.0)]);
            }
        });
        let sum = s.take();
        assert_eq!((sum.unknown, sum.dropped), (1, 2 * PATIENCE as u32 - 1));
    }

    /// Ohne Bildwechsel (kein macOS) behauptet die Zeile nichts über den Schirm.
    #[test]
    fn an_unknown_screen_stays_unknown() {
        let mut s = Shown::with(None, 120.0);
        for n in 0..60 {
            s.input(now());
            s.handed(Image { kind: Kind::Real, content: n as f64 * T, input: s.newest() });
        }
        s.pause();
        let sum = s.take();
        assert_eq!((sum.unknown, sum.gap, sum.real_delay), (60, None, None));
        assert!(sum.describe().starts_with("Schirm unbekannt: 60 Bilder übergeben"), "{}", sum.describe());
        assert!(s.csv().lines().skip(1).all(|l| l.ends_with(',')) && s.csv().lines().count() == 61);
    }

    /// Eine Pause ist kein langes Bild, und was währenddessen getippt wurde, keine Latenz.
    #[test]
    fn a_pause_is_no_gap() {
        let mut r = Rig::new(&[]);
        r.show(Kind::Real, 0.0, None, T);
        r.show(Kind::Real, T, None, 2.0 * T);
        r.0.inputs.push(3.0 * T);
        r.0.pause();
        r.show(Kind::Real, 500.0 * T, Some(3.0 * T), 501.0 * T);
        r.show(Kind::Real, 501.0 * T, Some(3.0 * T), 502.0 * T);
        let s = r.take();
        near(s.gap, [8.33; 3]);
        assert_eq!(s.real_delay, None);
    }

    #[test]
    fn percentiles_in_milliseconds() {
        near(percentiles((0..=100).rev().map(|v| v as f64 * MS).collect()), [50.0, 95.0, 99.0]);
        assert_eq!(percentiles(Vec::new()), None);
    }

    /// `presentedTime` steht auf der Uhr von `CACurrentMediaTime` und muss zu `now` passen.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_screen_and_the_frames_share_a_clock() {
        #[link(name = "QuartzCore", kind = "framework")]
        unsafe extern "C" {
            fn CACurrentMediaTime() -> f64;
        }
        let before = now();
        // SAFETY: Liest nur die Systemuhr.
        let screen = unsafe { CACurrentMediaTime() } * 1e9;
        // Ein f64 in Sekunden löst nach Wochen Laufzeit noch gut 1 ns auf.
        assert!((before - 1e3..=now() + 1e3).contains(&screen), "{before} {screen}");
        assert!((host(Instant::now()) - now()).abs() < MS);
        // Kein laufendes Ereignis: die Uhr selbst.
        assert!((event_time() - now()).abs() < MS);
    }
}
