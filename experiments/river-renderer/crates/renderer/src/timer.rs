//! GPU-Zeit je Pass über Timestamp-Queries (`Features::TIMESTAMP_QUERY`). Das Spiel regelt
//! damit Auflösung und Bildtakt (`pace.rs`), `rr bench` und `rr glide --timings` weisen sie aus.
//! Ohne die Fähigkeit gibt es keinen Timer: Dann bleibt die Auflösung fest, `rr` nennt nur die
//! Bildzeit, und `riversim --still --timings` bricht ab.
//!
//! Ein Ring aus Messplätzen, damit das Auslesen nie auf die GPU wartet: Bilder
//! überlappen wie im Betrieb. Ein Platz wird erst aufgelöst, wenn SEIN Bild
//! fertig ist; im selben Befehlspuffer fehlte unter Metal der Endstempel des
//! letzten Passes (0).

use crate::memory::Tracked;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_PASSES: u32 = 128;
/// Bis zu fünf Bilder unterwegs, und neben jedem eine Scheibe des nächsten Weltstands.
const SLOTS: usize = 10;

/// Millisekunden je Pass eines Bilds in Aufzeichnungsreihenfolge, zuletzt `gesamt`.
pub type FrameTimes = Vec<(&'static str, f64)>;

/// Ein Bild oder Auftrag, den die GPU fertig hat. Zeitpunkte in ns, auf dem Mac auf der Systemuhr
/// (`mach_absolute_time`).
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    /// Nummer im Timer, s. [`GpuTimer::serial`].
    pub serial: u64,
    /// `gesamt` (ms).
    pub ms: f64,
    pub from: f64,
    pub end: f64,
    /// Wann (ns, Uhr der CPU) die erste Hälfte eingereicht war, s. [`GpuTimer::halved`].
    pub handed: Option<f64>,
    /// Anfang und Ende jedes Passes in der Reihenfolge der Aufzeichnung.
    pub passes: Vec<[f64; 2]>,
}

impl Done {
    /// Ein Stück ohne eigenen Timer, etwa ein Befehlspuffer von MetalFX.
    pub fn span(from: f64, end: f64) -> Done {
        let ms = (end - from).max(0.0) * 1e-6;
        Done { serial: 0, ms, from, end, handed: None, passes: vec![[from, end]] }
    }
}

/// Wofür die GPU rechnet, wenn Aufträge aus mehreren Timern nebeneinander laufen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Scene,
    /// Tiefe und Bewegung für den Interpolator.
    Inputs,
    /// Der Interpolator.
    Middle,
    /// Ein Bild auf seine Fläche bringen, samt Pinselring und Oberfläche.
    Show,
}

/// Teilt die GPU-Zeit unter Aufträge aus mehreren Timern auf. Metal stempelt den Anfang, sobald die Vertex-Arbeit
/// beginnt, und die läuft neben den Fragmenten des vorigen Auftrags: Anfang bis Ende zählte fremde Zeit mit. Deshalb
/// liegen alle Passenden in EINER Liste, und jedes bekommt nur die Zeit seit dem vorigen. Das stimmt auch, wenn ein
/// fertiges Bild mitten in einer Szene liegt (`Renderer::halves`). Kommt die zweite Hälfte erst später, etwa weil die CPU
/// auf eine Fläche wartete, zählt der Leerlauf davor nicht: Hinter einem fremden Auftrag gilt der eigene Anfang.
#[derive(Default)]
pub struct Ledger {
    open: Vec<Part>,
    /// Bis hier (ns) ist alles verteilt.
    until: f64,
    /// Auftrag, der zuletzt an der Reihe war.
    last: Option<(Work, u64)>,
    /// Angefangene Aufträge und ihre Summe (ms).
    sums: Vec<(Work, u64, f64)>,
}

/// Ein Pass. `last`: Mit ihm ist der Auftrag fertig.
struct Part {
    work: Work,
    serial: u64,
    from: f64,
    end: f64,
    last: bool,
}

/// Ein Auftrag mit der Zeit (ms), die ihm allein gehört. `end` wie in [`Done`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Share {
    pub work: Work,
    pub serial: u64,
    pub ms: f64,
    pub end: f64,
}

impl Ledger {
    pub fn add(&mut self, work: Work, done: &Done) {
        // Ohne Abrechnung nicht wachsen.
        if self.open.len() > 4096 {
            self.open.clear();
        }
        let serial = done.serial;
        let last = (0..done.passes.len()).max_by(|a, b| done.passes[*a][1].total_cmp(&done.passes[*b][1]));
        let parts = done.passes.iter().enumerate();
        self.open.extend(parts.map(|(k, &[from, end])| Part { work, serial, from, end, last: Some(k) == last }));
    }

    /// Rechnet alles ab, was bis `until` (ns) endete, in der Reihenfolge der Enden. Wer danach noch etwas Früheres
    /// meldet, bekommt nichts mehr davon: `until` ist erst dran, wenn alle Timer so weit gelesen sind.
    pub fn settle(&mut self, until: f64) -> Vec<Share> {
        self.open.sort_by(|a, b| a.end.total_cmp(&b.end));
        let count = self.open.partition_point(|p| p.end <= until);
        let mut out = Vec::new();
        for p in self.open.drain(..count) {
            // Im eigenen Auftrag zählt mit, was zwischen den Passen ohne Stempel läuft.
            let goes_on = self.last.replace((p.work, p.serial)) == Some((p.work, p.serial));
            let from = if goes_on { self.until } else { p.from.max(self.until) };
            let ms = (p.end - from).max(0.0) * 1e-6;
            self.until = self.until.max(p.end);
            let k = self.sums.iter().position(|s| (s.0, s.1) == (p.work, p.serial)).unwrap_or_else(|| {
                self.sums.push((p.work, p.serial, 0.0));
                self.sums.len() - 1
            });
            self.sums[k].2 += ms;
            if p.last {
                let (work, serial, ms) = self.sums.swap_remove(k);
                out.push(Share { work, serial, ms, end: p.end });
            }
        }
        out
    }
}

/// Wie viel Mal so lange diese GPU je Pass braucht, wie seine geschätzten Kosten sagen. Geschätzt ist auf dem M4 Max; eine
/// langsamere GPU bräuchte für ein Budget in Millisekunden sonst ein Vielfaches. Je Pass für sich: Auf einer integrierten
/// Radeon 890M sind es beim Relief gut 2, bei den Horizonten 2,4 und beim indirekten Licht 7.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rates {
    all: Vec<Rate>,
    slow: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Rate {
    pass: &'static str,
    /// Die letzte Messung, und was geglättet gilt, ab der zweiten.
    last: f32,
    value: Option<f32>,
}

/// Darunter gilt die Schätzung: Auch der M4 Max schwankt mit seinem Takt und mit fremder Last.
const SAME: f32 = 2.0;
/// Erst darunter ist eine langsame GPU doch keine, sonst wechselte an der Grenze dauernd der Takt.
const BACK: f32 = 1.6;
/// Kürzere Arbeit (geschätzte ms) sagt nichts, da zählen Stempel und Übergänge mit.
const TELLING: f32 = 0.5;
/// Mehr glaubt niemand einer einzelnen Messung.
const MOST: f32 = 20.0;

impl Rates {
    fn learn(&mut self, pass: &'static str, expected: f32, ms: f64) {
        if expected < TELLING {
            return;
        }
        let new = (ms as f32 / expected).clamp(1.0, MOST);
        let Some(r) = self.all.iter_mut().find(|r| r.pass == pass) else {
            return self.all.push(Rate { pass, last: new, value: None });
        };
        // Von zweien die kleinere: Ein einzelner Ausreißer sagt nichts, auch nicht der erste.
        let sure = new.min(std::mem::replace(&mut r.last, new));
        r.value = Some(r.value.map_or(sure, |v| v + (sure - v) * 0.2));
        // Zwei Passe müssen es zeigen: Einer allein kommt auch auf dem M4 Max im Zeitraffer auf das Doppelte. Auf der
        // Radeon 890M sind es immer mindestens Relief und indirektes Licht.
        let least = if self.slow { BACK } else { SAME };
        self.slow = self.known().filter(|r| r.1 >= least).count() > 1;
    }

    fn known(&self) -> impl Iterator<Item = (&'static str, f32)> {
        self.all.iter().filter_map(|r| Some((r.pass, r.value?)))
    }

    /// 1 = wie geschätzt. Gilt auch, wo nur ein Pass aus der Reihe fällt (`slow` ist dann falsch): Der Timer des Workers
    /// misst nur die Höhe und braucht ihr Verhältnis ab dem ersten Bau. Solange ein Pass nicht gemessen ist, so langsam
    /// wie der langsamste bekannte.
    fn of(&self, pass: &str) -> f32 {
        let known = self.known().find(|r| r.0 == pass).map(|r| r.1);
        let rate = known.unwrap_or_else(|| self.known().map(|r| r.1).fold(1.0, f32::max));
        if rate < SAME { 1.0 } else { rate }
    }

    fn slow(&self) -> bool {
        self.slow
    }
}

impl std::fmt::Display for Rates {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let all: Vec<_> = self.known().map(|(pass, rate)| format!("{pass} {rate:.1}×")).collect();
        f.write_str(&all.join(", "))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Free,
    /// Bild eingereicht, `done` meldet sein Ende.
    Submitted,
    /// Stempel aufgelöst, `done` meldet den gemappten Puffer.
    Mapping,
}

struct Slot {
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    names: RefCell<Vec<&'static str>>,
    /// So viele Passe hat die erste Hälfte, und wann (ns) sie eingereicht war, s. [`GpuTimer::halved`].
    seam: Cell<Option<(usize, f64)>>,
    serial: Cell<u64>,
    /// Arbeit neben den Bildern, s. [`GpuTimer::begin_aside`].
    aside: Cell<bool>,
    /// Reihenfolge, in der Bilder und Scheiben begannen.
    order: Cell<u64>,
    /// Geschätzte Kosten (ms) je Pass, s. [`GpuTimer::expect`].
    expected: RefCell<Vec<(&'static str, f32)>>,
    phase: Cell<Phase>,
    done: RefCell<Arc<AtomicBool>>,
}

pub struct GpuTimer {
    /// Die Stempel aller Plätze hintereinander: Metal erlaubt je Gerät nur wenige Zählerpuffer, danach ist es verloren.
    query_set: wgpu::QuerySet,
    slots: Vec<Slot>,
    /// Platz des Bilds, das gerade aufgezeichnet wird.
    current: Cell<Option<usize>>,
    /// Begonnene Bilder, und Bilder und Scheiben zusammen.
    count: Cell<u64>,
    begun: Cell<u64>,
    /// Spätestes Ende (Ticks) aller schon gelesenen Bilder, und dasselbe samt Scheiben.
    ended: Cell<u64>,
    ended_any: Cell<u64>,
    period_ns: f32,
    ends: RefCell<Vec<Done>>,
    asides: RefCell<Vec<f64>>,
    rates: RefCell<Rates>,
}

impl GpuTimer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<GpuTimer> {
        GpuTimer::with_slots(device, queue, SLOTS)
    }

    /// `slots`: so viele Bilder dürfen zugleich unterwegs sein, die übrigen bleiben ungemessen.
    pub(crate) fn with_slots(device: &wgpu::Device, queue: &wgpu::Queue, slots: usize) -> Option<GpuTimer> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let count = MAX_PASSES * 2;
        let buffer = |label, usage| device.buffer(label, count as u64 * 8, usage);
        use wgpu::BufferUsages as U;
        let slot = || Slot {
            resolve: buffer("timestamp resolve", U::QUERY_RESOLVE | U::COPY_SRC),
            readback: buffer("timestamp readback", U::MAP_READ | U::COPY_DST),
            names: Default::default(),
            seam: Default::default(),
            serial: Default::default(),
            aside: Default::default(),
            order: Default::default(),
            expected: Default::default(),
            phase: Cell::new(Phase::Free),
            done: Default::default(),
        };
        Some(GpuTimer {
            query_set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("pass timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: count * slots as u32,
            }),
            slots: (0..slots).map(|_| slot()).collect(),
            current: Cell::new(None),
            count: Cell::new(0),
            begun: Cell::new(0),
            ended: Cell::new(0),
            ended_any: Cell::new(0),
            period_ns: queue.get_timestamp_period(),
            ends: Default::default(),
            asides: Default::default(),
            rates: Default::default(),
        })
    }

    /// Vor dem Aufzeichnen eines Bilds. Ohne freien Platz bleibt es ungemessen.
    pub fn begin(&self) {
        self.count.set(self.count.get() + 1);
        self.reset(false);
    }

    /// Statt `begin` für Arbeit neben den Bildern (`Renderer::advance`). Sie zählt nicht als Bild: Ihre Zeit steht allein
    /// in [`GpuTimer::take_asides`], und die Passe lernen daraus (`rate`).
    pub fn begin_aside(&self) {
        self.reset(true);
    }

    fn reset(&self, aside: bool) {
        let free = self.slots.iter().position(|s| s.phase.get() == Phase::Free);
        self.begun.set(self.begun.get() + 1);
        if let Some(slot) = free.map(|k| &self.slots[k]) {
            slot.names.borrow_mut().clear();
            slot.expected.borrow_mut().clear();
            slot.seam.set(None);
            slot.serial.set(self.count.get());
            slot.aside.set(aside);
            slot.order.set(self.begun.get());
        }
        self.current.set(free);
    }

    /// Dieser Pass kostet im laufenden Bild geschätzt `ms`. Aus dem Vergleich mit den Stempeln lernt [`GpuTimer::rate`].
    pub fn expect(&self, pass: &'static str, ms: f32) {
        let Some(slot) = self.current.get().map(|k| &self.slots[k]) else { return };
        let mut expected = slot.expected.borrow_mut();
        match expected.iter_mut().find(|e| e.0 == pass) {
            Some(e) => e.1 += ms,
            None => expected.push((pass, ms)),
        }
    }

    /// Wie viel Mal so lange dieser Pass hier braucht wie geschätzt, mindestens 1, s. [`Rates`].
    pub fn rate(&self, pass: &str) -> f32 {
        self.rates.borrow().of(pass)
    }

    /// Ist diese GPU deutlich langsamer als die, auf der die Kosten geschätzt sind?
    pub fn slow(&self) -> bool {
        self.rates.borrow().slow()
    }

    /// Für Prüfungen: Ab jetzt gilt die GPU als langsam, bis viele Messungen das Gegenteil sagen.
    #[doc(hidden)]
    pub fn pretend_slow(&self) {
        for pass in ["fields/relief", "light/gi"] {
            (0..30).for_each(|_| self.rates.borrow_mut().learn(pass, 1.0, MOST as f64));
        }
    }

    /// Alle gemessenen Verhältnisse, fürs Protokoll.
    pub fn rates(&self) -> String {
        self.rates.borrow().to_string()
    }

    /// GPU-Zeiten (ms) der Scheiben seit dem letzten Abholen.
    pub fn take_asides(&self) -> Vec<f64> {
        std::mem::take(&mut self.asides.borrow_mut())
    }

    /// Die erste Hälfte des Bilds ist eingereicht. Dazwischen liegt fremde Arbeit, und die GPU kann warten.
    pub fn halved(&self) {
        if let Some(slot) = self.current.get().map(|k| &self.slots[k]) {
            slot.seam.set(Some((slot.names.borrow().len(), crate::pace::now())));
        }
    }

    /// Nach dem Einreichen dieses Bilds.
    pub fn submitted(&self, queue: &wgpu::Queue) {
        let Some(slot) = self.current.take().map(|k| &self.slots[k]) else { return };
        let done = Arc::new(AtomicBool::new(false));
        *slot.done.borrow_mut() = done.clone();
        slot.phase.set(Phase::Submitted);
        queue.on_submitted_work_done(move || done.store(true, Ordering::Release));
    }

    /// Platz und Query-Index für den Anfang eines Passes.
    fn reserve(&self, name: &'static str) -> Option<(&wgpu::QuerySet, u32)> {
        let at = self.current.get()?;
        let slot = &self.slots[at];
        let mut names = slot.names.borrow_mut();
        let k = names.len() as u32;
        if k >= MAX_PASSES {
            return None;
        }
        names.push(name);
        Some((&self.query_set, 2 * (at as u32 * MAX_PASSES + k)))
    }

    pub fn pass(&self, name: &'static str) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let (query_set, k) = self.reserve(name)?;
        Some(wgpu::RenderPassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: Some(k),
            end_of_pass_write_index: Some(k + 1),
        })
    }

    pub fn compute_pass(&self, name: &'static str) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let (query_set, k) = self.reserve(name)?;
        Some(wgpu::ComputePassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: Some(k),
            end_of_pass_write_index: Some(k + 1),
        })
    }

    /// Nummer des zuletzt gezeichneten Bilds, s. `collect_numbered`.
    pub fn serial(&self) -> u64 {
        self.count.get()
    }

    /// Bringt fertige Bilder voran und liefert die inzwischen lesbaren Zeiten.
    /// Blockiert nie.
    pub fn collect(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<FrameTimes> {
        self.collect_numbered(device, queue).into_iter().map(|(_, times)| times).collect()
    }

    /// Die inzwischen ausgelesenen Bilder. Leert die Liste.
    pub fn take_ends(&self) -> Vec<Done> {
        let mut ends = std::mem::take(&mut *self.ends.borrow_mut());
        ends.sort_by_key(|e| e.serial);
        ends
    }

    /// Wie `collect`, mit der Nummer des Bilds (`serial`).
    pub fn collect_numbered(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<(u64, FrameTimes)> {
        let _ = device.poll(wgpu::PollType::Poll);
        let mut out = Vec::new();
        // In der Reihenfolge der Bilder: jedes zählt ab dem Ende des vorigen.
        let mut slots: Vec<(usize, &Slot)> = self.slots.iter().enumerate().collect();
        slots.sort_by_key(|(_, s)| s.order.get());
        for (at, slot) in slots {
            if slot.phase.get() == Phase::Free || !slot.done.borrow().load(Ordering::Acquire) {
                continue;
            }
            let count = slot.names.borrow().len();
            let bytes = count as u64 * 16;
            if slot.phase.get() == Phase::Submitted && count > 0 {
                let mut encoder =
                    device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("timestamps") });
                let from = 2 * at as u32 * MAX_PASSES;
                encoder.resolve_query_set(&self.query_set, from..from + count as u32 * 2, &slot.resolve, 0);
                encoder.copy_buffer_to_buffer(&slot.resolve, 0, &slot.readback, 0, bytes);
                queue.submit([encoder.finish()]);
                let done = Arc::new(AtomicBool::new(false));
                *slot.done.borrow_mut() = done.clone();
                // Auch ein Fehler zählt als fertig, etwa wenn der Renderer währenddessen geht: Dann lässt sich unten nichts
                // lesen, diese Zeiten fehlen, und der Platz wird wieder frei.
                slot.readback.map_async(wgpu::MapMode::Read, 0..bytes, move |_| done.store(true, Ordering::Release));
                slot.phase.set(Phase::Mapping);
                continue;
            }
            let read = || slot.readback.get_mapped_range(0..bytes).ok().map(|r| bytemuck::pod_collect_to_vec(&r));
            let ticks: Option<Vec<u64>> = if count > 0 { read() } else { None };
            if let Some(ticks) = ticks {
                slot.readback.unmap();
                let (seam, handed) = slot.seam.get().unzip();
                let aside = slot.aside.get();
                let before = if aside { &self.ended_any } else { &self.ended };
                let times = frame_times(&slot.names.borrow(), &ticks, seam, before.get(), self.period_ns);
                let end = ticks.iter().copied().fold(0, u64::max);
                self.ended_any.set(self.ended_any.get().max(end));
                for &(pass, expected) in slot.expected.borrow().iter() {
                    if let Some((_, ms)) = times.iter().find(|t| t.0 == pass) {
                        self.rates.borrow_mut().learn(pass, expected, *ms);
                    }
                }
                let total = times.last().map_or(0.0, |t| t.1);
                if aside {
                    let mut asides = self.asides.borrow_mut();
                    // Ohne Abnehmer nicht wachsen.
                    if asides.len() < 1024 {
                        asides.push(total);
                    }
                    slot.phase.set(Phase::Free);
                    continue;
                }
                self.ended.set(self.ended.get().max(end));
                let ns = |t: u64| t as f64 * self.period_ns as f64;
                let pairs = ticks.as_chunks::<2>().0;
                let done = Done {
                    serial: slot.serial.get(),
                    ms: total,
                    from: ns(pairs.iter().map(|t| t[0]).min().unwrap_or(0)),
                    end: ns(ticks.iter().max().copied().unwrap_or(0)),
                    handed,
                    passes: pairs.iter().map(|t| t.map(ns)).collect(),
                };
                let mut ends = self.ends.borrow_mut();
                ends.push(done);
                // Ohne Abnehmer (`rr bench`) nicht wachsen.
                if ends.len() > 64 {
                    ends.remove(0);
                }
                out.push((slot.serial.get(), times));
            }
            slot.phase.set(Phase::Free);
        }
        out
    }
}

/// Metal lässt die Vertex-Arbeit eines Passes neben den Fragmenten des
/// vorigen laufen; Anfang bis Ende zählte diese Zeit doppelt. Ein Pass
/// bekommt deshalb nur die Zeit seit dem Ende aller früheren, auch derer des
/// vorigen Bilds (`before`): sonst trüge der erste Pass dessen Rest. Letzter
/// Eintrag `gesamt`: erster Anfang bis letztes Ende, samt Kopien (die haben
/// keine eigenen Stempel, `gesamt` − Summe ist ihr Rest). Kam das Bild in zwei
/// Hälften, die zweite ab Pass `seam`, zählt die Lücke dazwischen nicht: Dort
/// lief das wartende Bild, oder die GPU stand.
fn frame_times(names: &[&'static str], ticks: &[u64], seam: Option<usize>, before: u64, period_ns: f32) -> FrameTimes {
    let ms = |a: u64, b: u64| b.saturating_sub(a) as f64 * period_ns as f64 * 1e-6;
    let mut out = FrameTimes::with_capacity(names.len() + 1);
    let (mut first, mut last, mut gap) = (u64::MAX, before, 0.0);
    let passes = ticks.as_chunks::<2>().0;
    for (k, (name, t)) in names.iter().zip(passes).enumerate() {
        if seam == Some(k) && k > 0 {
            let begin = passes[k..].iter().map(|t| t[0]).min().unwrap_or(last);
            gap = ms(last, begin);
        }
        let time = ms(t[0].max(last), t[1]);
        match out.iter_mut().find(|(n, _)| n == name) {
            Some((_, sum)) => *sum += time,
            None => out.push((name, time)),
        }
        first = first.min(t[0]);
        last = last.max(t[1]);
    }
    out.push(("gesamt", ms(first.max(before), last) - gap));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Passe, die alle bei `from` beginnen, mit ihrem Ende (ms).
    fn done(serial: u64, from: f64, ends: &[f64]) -> Done {
        passes(serial, &ends.iter().map(|end| [from, *end]).collect::<Vec<_>>())
    }

    fn passes(serial: u64, passes: &[[f64; 2]]) -> Done {
        let ns: Vec<_> = passes.iter().map(|p| p.map(|t| t * 1e6)).collect();
        Done { serial, ms: 0.0, passes: ns.clone(), ..Done::span(ns[0][0], ns.last().expect("ein Pass")[1]) }
    }

    fn settled(ledger: &mut Ledger, until: f64) -> Vec<(Work, u64, f64)> {
        ledger.settle(until * 1e6).iter().map(|s| (s.work, s.serial, (s.ms * 1e6).round() / 1e6)).collect()
    }

    /// Eingaben, Interpolator und Kopie beginnen ihre Vertex-Arbeit, während die Szene noch rechnet. Wie lange die
    /// braucht, ändert nichts an ihren Kosten, und die Summe ist die Zeit, die wirklich verging.
    #[test]
    fn work_from_several_timers_is_counted_once() {
        for scene in [5.0, 20.0] {
            let mut ledger = Ledger::default();
            // Gemeldet wird in beliebiger Reihenfolge.
            ledger.add(Work::Show, &done(7, scene - 1.0, &[scene + 1.75, scene + 2.0]));
            ledger.add(Work::Inputs, &done(3, 1.0, &[scene + 0.25]));
            ledger.add(Work::Scene, &done(1, 0.0, &[2.0, scene]));
            ledger.add(Work::Middle, &done(0, 0.5, &[scene + 1.5]));
            assert_eq!(settled(&mut ledger, scene), [(Work::Scene, 1, scene)]);
            let rest = [(Work::Inputs, 3, 0.25), (Work::Middle, 0, 1.25), (Work::Show, 7, 0.5)];
            assert_eq!(settled(&mut ledger, 100.0), rest);
        }
    }

    /// Ein fertiges Bild zwischen den Hälften einer Szene: Es bekommt seine Zeit, die Szene beide Hälften, samt dem, was
    /// zwischen ihren Passen ohne Stempel läuft.
    #[test]
    fn a_picture_in_the_middle_of_a_scene_is_not_part_of_it() {
        let mut ledger = Ledger::default();
        ledger.add(Work::Scene, &done(1, 0.0, &[4.0, 10.0, 16.5, 20.5]));
        ledger.add(Work::Show, &done(9, 6.0, &[10.5]));
        assert_eq!(settled(&mut ledger, 20.5), [(Work::Show, 9, 0.5), (Work::Scene, 1, 20.0)]);
        // Die nächste zählt ab dem Ende der vorigen.
        ledger.add(Work::Scene, &done(2, 15.0, &[22.5]));
        assert_eq!(settled(&mut ledger, 30.0), [(Work::Scene, 2, 2.0)]);
    }

    /// Wartet die CPU vor der zweiten Hälfte auf eine Fläche, steht die GPU. Das ist keine Zeit der Szene. Was in einer
    /// Hälfte zwischen den Passen liegt, schon.
    #[test]
    fn an_idle_gpu_between_the_halves_costs_nothing() {
        let mut ledger = Ledger::default();
        ledger.add(Work::Scene, &passes(1, &[[0.0, 4.0], [3.0, 7.0], [11.5, 17.0], [18.0, 24.5]]));
        ledger.add(Work::Show, &done(9, 6.0, &[7.5]));
        assert_eq!(settled(&mut ledger, 24.5), [(Work::Show, 9, 0.5), (Work::Scene, 1, 20.0)]);
    }

    /// Eine schnelle GPU rechnet weiter mit der Schätzung, auch wenn sie schwankt. Eine langsame lernt je Pass, und ein
    /// noch ungemessener gilt als so langsam wie der langsamste.
    #[test]
    fn rates_follow_a_lasting_measurement() {
        let mut fast = Rates::default();
        for ms in [0.3, 4.0, 6.5, 3.0, 9.0, 4.0] {
            fast.learn("licht", 4.0, ms);
            assert_eq!((fast.of("licht"), fast.of("anderes"), fast.slow()), (1.0, 1.0, false));
        }
        // Riesen gleich zu Beginn, und ein Pass, der allein aus der Reihe fällt.
        let mut fast = Rates::default();
        for ms in [40.0, 4.0, 90.0, 5.0] {
            fast.learn("licht", 4.0, ms);
            fast.learn("horizont", 4.0, ms);
            fast.learn("relief", 1.5, 3.3);
            assert!(!fast.slow() && fast.of("licht") == 1.0);
        }
        let mut slow = Rates::default();
        slow.learn("licht", 0.1, 50.0);
        assert!(!slow.slow(), "zu kurz, um etwas zu sagen");
        for _ in 0..3 {
            slow.learn("relief", 1.5, 3.3);
            slow.learn("licht", 4.0, 28.0);
        }
        assert!(slow.slow() && (slow.of("relief") - 2.2).abs() < 1e-3 && (slow.of("licht") - 7.0).abs() < 1e-3);
        assert_eq!(slow.of("anderes"), slow.of("licht"));
        // Ein einzelner Riese verzieht wenig, und fällt die Last ab, gilt bald wieder die Schätzung.
        slow.learn("relief", 1.5, 300.0);
        assert!(slow.of("relief") < 6.0);
        (0..30).for_each(|_| slow.learn("relief", 1.5, 1.5));
        assert!(slow.of("relief") == 1.0 && !slow.slow());
        // An der Grenze bleibt es dabei.
        (0..9).for_each(|_| slow.learn("relief", 1.5, 3.3));
        assert!(!slow.slow());
        (0..30).for_each(|_| slow.learn("relief", 1.5, 3.3));
        assert!(slow.slow());
        (0..30).for_each(|_| slow.learn("relief", 1.5, 2.7));
        assert!(slow.slow() && slow.of("relief") == 1.0);
    }

    #[test]
    fn a_frame_counts_from_the_end_of_the_previous_one() {
        let ticks = [2_000_000, 6_000_000, 5_000_000, 9_000_000];
        let times = |before| frame_times(&["a", "b"], &ticks, None, before, 1.0);
        assert_eq!(times(0), [("a", 4.0), ("b", 3.0), ("gesamt", 7.0)]);
        assert_eq!(times(5_000_000), [("a", 1.0), ("b", 3.0), ("gesamt", 4.0)]);
    }

    /// Dasselbe im Protokoll: Zwischen den Hälften lief das wartende Bild, und dann nichts.
    #[test]
    fn a_frame_in_two_halves_leaves_out_what_lies_between() {
        let ticks = [0, 7_000_000, 11_500_000, 24_500_000];
        let total = |seam| frame_times(&["a", "b"], &ticks, seam, 0, 1.0)[2];
        assert_eq!((total(Some(1)), total(None)), (("gesamt", 20.0), ("gesamt", 24.5)));
        // Ganz ohne Passe in der ersten Hälfte gibt es keine Lücke, und überlappen sie, auch nicht.
        assert_eq!(total(Some(0)), ("gesamt", 24.5));
        let ticks = [0, 7_000_000, 6_500_000, 20_000_000];
        assert_eq!(frame_times(&["a", "b"], &ticks, Some(1), 0, 1.0)[2], ("gesamt", 20.0));
    }
}
