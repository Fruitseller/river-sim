//! Hänger-Protokoll, immer an: jedes Bild über 50 ms als eine Zeile in einer kleinen,
//! rotierenden Logdatei (`renderer::resources::log_file`), alle 5 s eine Sammelzeile,
//! am Ende eine Zusammenfassung auf stderr.
//!
//! Bildzeit = Wanduhr von Bildbeginn zu Bildbeginn. Weil die GPU ein bis zwei Bilder
//! nachläuft, liegt die Ursache eines Hängers oft im Bild DAVOR: Die Zeile nennt
//! deshalb GPU-Zeiten und Ereignisse der letzten drei Bilder.
//!
//! Auf die Platte und nach stderr schreibt ein eigener Faden. Bauen andere Programme nebenher,
//! hält schon das Anhängen von 300 Byte seinen Rufer manchmal fest (M4 Max, 25.12.2026: bis
//! 146 ms), und im Bildtakt wäre das ein Hänger. Solange Bilder laufen, geht deshalb jede Zeile dieser
//! Kiste über `write` oder `say`, nie über `eprintln!`; so bleibt auch ihre Reihenfolge. Zwei Ausnahmen
//! gehen sofort hinaus: GPU-Fehler meldet der Renderer selbst, auch für `rr` (`renderer/src/gpu.rs`), und
//! jede Panik und was sonst das Programm beendet, schreibt [`last_words`].

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use renderer::pace::{Shown, shares};
use renderer::passes::SECOND_HALF;
use renderer::timer::FrameTimes;

use crate::machine::{self, Load, Meter};

const SLOW_MS: f64 = 50.0;
const LONG_MS: f64 = 33.3;
const COLLECT: Duration = Duration::from_secs(5);
const MAX_BYTES: u64 = 1 << 20;
/// Bilder vor dem Hänger, die die Zeile mit erklärt.
const BEFORE: usize = 2;
/// Unter dieser Priorität läuft kein Hauptfaden einer App, der jemand zusieht.
const THROTTLED: i32 = 20;
/// So viele Bilder wartet eine Zeile auf ihre GPU-Zeiten.
const PATIENCE: usize = 12;

/// Logdatei dieses Laufs für das, was ohne `Journal` hineinmuss: Fehler vor seinem Beginn und Panik in jedem Faden.
static LOG: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Wohin [`last_words`] schreibt. `None`: nirgendwohin.
pub fn log_to(path: Option<PathBuf>) {
    *LOG.lock().unwrap() = path;
}

/// Eine Zeile sofort und am schreibenden Faden vorbei: Danach endet vielleicht das Programm. Aus dem Bundle gestartet
/// liest niemand stderr. Der Ordner der Bilder entsteht erst mit ihnen: Bis dahin steht sie beim Spieler.
pub fn last_words(line: &str) {
    let Some(path) = LOG.lock().ok().and_then(|path| path.clone()) else { return };
    let line = format!("{} {}\n", utc(SystemTime::now()), line.replace('\n', " "));
    let file = File::options().append(true).create(true).open(path);
    let file = file.or_else(|_| appending(&renderer::resources::log_file(None)));
    let _ = file.and_then(|mut file| file.write_all(line.as_bytes()));
}

fn appending(path: &Path) -> std::io::Result<File> {
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    File::options().create(true).append(true).open(path)
}

/// Was `renderer::pace` über eine Reihe von Bildern erreicht hat.
#[derive(Clone, Copy, Default)]
pub struct Paced {
    shown: Shown,
    /// Takt des Schirms (ms).
    period: f64,
    /// Summe der Auflösungen je Achse und Zahl der Bilder.
    scale: f64,
    frames: u32,
    changes: u32,
    last: Option<f32>,
}

impl Paced {
    fn add(&mut self, shown: &Shown, period: f64, scale: f32) {
        self.shown.iter_mut().zip(shown).for_each(|(a, b)| *a += b);
        self.period = period;
        self.scale += scale as f64;
        self.frames += 1;
        self.changes += self.last.replace(scale).is_some_and(|l| l != scale) as u32;
    }

    /// Leer ohne Bilder mit Takt.
    pub fn describe(&self) -> String {
        if self.frames == 0 {
            return String::new();
        }
        let mean = self.scale / self.frames as f64;
        let shown = shares(&self.shown, self.period);
        format!(" | gezeigt {shown}, Auflösung im Mittel {mean:.2}, {} Wechsel", self.changes)
    }
}

#[derive(Default)]
struct Frame {
    number: u64,
    at: f64,
    gap: f64,
    cpu: Vec<(&'static str, f64)>,
    events: Vec<String>,
    /// Nummer im GPU-Timer.
    serial: Option<u64>,
    gpu: Option<FrameTimes>,
    /// Rechenzeit des Hauptfadens. Weit unter `gap` minus Warten: Er stand still, gerechnet
    /// hat jemand anders.
    ran: f64,
    /// Baut der Worker gerade einen Stand?
    building: bool,
    /// Nur bei langsamen Bildern gelesen.
    load: Option<Load>,
}

/// Zeile, die später kommt, mit ihrem Zeitpunkt (s seit dem Start).
type Late = (f64, String);

/// Was der schreibende Faden zu tun bekommt.
enum Note {
    File(String),
    Console(String),
}

/// Die Logdatei. Gehört dem schreibenden Faden.
struct Sink {
    path: PathBuf,
    file: Option<File>,
    bytes: u64,
}

impl Sink {
    fn reopen(&mut self) -> std::io::Result<()> {
        if std::fs::metadata(&self.path).is_ok_and(|m| m.len() > MAX_BYTES / 2) {
            std::fs::rename(&self.path, self.path.with_extension("1.log"))?;
        }
        let file = appending(&self.path)?;
        self.bytes = file.metadata()?.len();
        self.file = Some(file);
        Ok(())
    }

    fn append(&mut self, text: &str) {
        if self.bytes > MAX_BYTES && self.reopen().is_err() {
            self.file = None;
        }
        if let Some(f) = &mut self.file {
            // Ein volles Dateisystem beendet das Spiel nicht.
            let _ = f.write_all(text.as_bytes());
            self.bytes += text.len() as u64;
        }
    }

    /// Bis der letzte Absender geht.
    fn run(mut self, notes: Receiver<Note>) {
        if let Err(e) = self.reopen() {
            let _ = writeln!(std::io::stderr(), "Protokoll {} nicht schreibbar: {e}", self.path.display());
        }
        for note in notes {
            match note {
                Note::File(text) => self.append(&text),
                // `eprintln!` bräche ohne Leser ab, und mit dem Faden endete auch die Logdatei.
                Note::Console(line) => drop(writeln!(std::io::stderr(), "{line}")),
            }
        }
    }
}

pub struct Journal {
    path: PathBuf,
    /// Weg zum schreibenden Faden, `None` nach `close`.
    notes: Option<Sender<Note>>,
    writer: Option<JoinHandle<()>>,
    started: Instant,
    /// Beginn des laufenden Bilds.
    begun: Option<Instant>,
    /// Rechenzeit des Hauptfadens bis dahin.
    ran: Duration,
    current: Frame,
    count: u64,
    past: VecDeque<Frame>,
    /// Nummern der langsamen Bilder, deren Zeile noch aussteht.
    slow: VecDeque<u64>,
    bundle: Vec<f64>,
    bundle_since: Instant,
    /// Summe der GPU-Zeiten je Pass und Zahl der gemessenen Bilder im Bündel.
    bundle_gpu: (FrameTimes, u32),
    /// Im Bündel: GPU-Zeit vor der Teilung und im ganzen Bild, s. `halves`.
    bundle_halves: [f64; 2],
    /// Wie `bundle_gpu`, seit dem letzten `take_phase`.
    phase_gpu: (FrameTimes, u32),
    /// Bildtakt im Bündel und seit dem letzten `take_paced`.
    bundle_pace: Paced,
    phase_pace: Paced,
    /// Ereignisse im Bündel, nach ihrem Text vor der ersten Zahl oder Klammer.
    bundle_events: BTreeMap<String, u32>,
    all: Vec<f64>,
    /// Abgelesen je Sammelzeile und je langsamem Bild, nie in den übrigen.
    meter: Meter,
    mains: Option<bool>,
    /// Zeilen zur Stromquelle, die ein eigener Faden nachreicht, und wie viele noch fehlen.
    power: (Sender<Late>, Receiver<Late>),
    asked: u32,
    /// Hat macOS das Spiel gedrosselt (`machine::priority`)?
    throttled: bool,
}

impl Journal {
    pub fn open(path: PathBuf) -> Journal {
        let now = Instant::now();
        let (notes, taken) = channel();
        let sink = Sink { path: path.clone(), file: None, bytes: 0 };
        let writer = std::thread::spawn(move || sink.run(taken));
        Journal {
            path,
            notes: Some(notes),
            writer: Some(writer),
            started: now,
            begun: None,
            ran: Duration::ZERO,
            current: Frame::default(),
            count: 0,
            past: VecDeque::new(),
            slow: VecDeque::new(),
            bundle: Vec::new(),
            bundle_since: now,
            bundle_gpu: Default::default(),
            bundle_halves: Default::default(),
            phase_gpu: Default::default(),
            bundle_pace: Default::default(),
            phase_pace: Default::default(),
            bundle_events: BTreeMap::new(),
            all: Vec::new(),
            meter: Meter::new(),
            mains: machine::on_mains(),
            power: channel(),
            asked: 0,
            throttled: false,
        }
    }

    /// Netz oder Akku und der Energiemodus, für die erste Zeile.
    pub fn power(&self) -> String {
        machine::power(self.mains)
    }

    /// Eine Zeile mit Zeitpunkt (UTC und Sekunden seit dem Start).
    pub fn write(&self, line: &str) {
        let at = self.started.elapsed().as_secs_f64();
        self.write_at(at, line);
    }

    fn write_at(&self, at: f64, line: &str) {
        let ago = Duration::from_secs_f64((self.started.elapsed().as_secs_f64() - at).max(0.0));
        self.note(Note::File(format!("{} +{at:.3} s {line}\n", utc(SystemTime::now() - ago))));
    }

    /// Ein Fehler, im Protokoll und nach stderr.
    pub fn error(&self, what: impl std::fmt::Display) {
        self.write(&format!("FEHLER {what}"));
        self.say(format!("Fehler: {what}"));
    }

    /// Eine Zeile nach stderr, aus dem Bildtakt.
    pub fn say(&self, line: impl Into<String>) {
        self.note(Note::Console(line.into()));
    }

    fn note(&self, note: Note) {
        if let Some(notes) = &self.notes {
            let _ = notes.send(note);
        }
    }

    /// Wartet, bis alles geschrieben ist; danach nimmt das Protokoll nichts mehr an.
    fn flush(&mut self) {
        self.notes = None;
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }

    /// Ereignis des laufenden Bilds.
    pub fn event(&mut self, what: impl Into<String>) {
        self.current.events.push(what.into());
    }

    /// Rechnet der Worker während des laufenden Bilds?
    pub fn building(&mut self, building: bool) {
        self.current.building = building;
    }

    /// CPU-Abschnitt des laufenden Bilds.
    pub fn stage(&mut self, name: &'static str, took: Duration) {
        self.current.cpu.push((name, ms(took)));
    }

    /// Was der Renderer über dieses Bild weiß.
    pub fn rendered(&mut self, trace: &renderer::trace::Trace, serial: Option<u64>) {
        let (stages, events) = trace.take();
        self.current.cpu.extend(stages);
        self.current.events.extend(events);
        self.current.serial = serial;
    }

    pub fn gpu(&mut self, times: Vec<(u64, FrameTimes)>) {
        for (serial, t) in times {
            let [first, whole] = halves(&t).unwrap_or_default();
            self.bundle_halves[0] += first;
            self.bundle_halves[1] += whole;
            for (sums, frames) in [&mut self.bundle_gpu, &mut self.phase_gpu] {
                *frames += 1;
                for (name, ms) in &t {
                    match sums.iter_mut().find(|(n, _)| n == name) {
                        Some((_, sum)) => *sum += ms,
                        None => sums.push((name, *ms)),
                    }
                }
            }
            if let Some(f) = self.past.iter_mut().find(|f| f.serial == Some(serial)) {
                f.gpu = Some(t);
            }
        }
    }

    /// Beginn eines Bilds. Liefert die Dauer des vorigen.
    pub fn begin(&mut self, now: Instant) -> Option<Duration> {
        let gap = self.begun.replace(now).map(|t| now - t);
        let ran = thread_time();
        self.current.ran = ms(ran.saturating_sub(std::mem::replace(&mut self.ran, ran)));
        match gap {
            Some(gap) => self.finish(ms(gap), now),
            // Die Last des nächsten langsamen Bilds reicht nicht in die Pause zurück, seine Abschnitte auch nicht.
            None => {
                self.meter.restart();
                self.current.cpu.clear();
            }
        }
        self.current.at = (now - self.started).as_secs_f64();
        gap
    }

    /// Das Fenster ist verdeckt: Die Pause zählt nicht als Bild.
    pub fn suspend(&mut self) {
        self.begun = None;
    }

    fn finish(&mut self, gap: f64, now: Instant) {
        self.count += 1;
        let load = if gap > SLOW_MS { self.meter.read() } else { None };
        let frame = Frame { number: self.count, gap, load, ..std::mem::take(&mut self.current) };
        for e in &frame.events {
            let kind = e.split(|c: char| c.is_ascii_digit() || c == '(').next().unwrap_or(e).trim_end();
            *self.bundle_events.entry(kind.into()).or_default() += 1;
        }
        self.past.push_back(frame);
        self.past.truncate_front(PATIENCE + BEFORE + 2);
        self.bundle.push(gap);
        // Genug für Perzentile, begrenzt für lange Sitzungen.
        if self.all.len() < 1_000_000 {
            self.all.push(gap);
        }
        if gap > SLOW_MS {
            self.slow.push_back(self.count);
            self.prioritized(machine::priority());
        }
        while let Some(&n) = self.slow.front() {
            let known = |f: &Frame| f.gpu.is_some() || f.serial.is_none();
            let explained = self.past.iter().filter(|f| f.number <= n && f.number + BEFORE as u64 >= n).all(known);
            if !explained && self.count < n + PATIENCE as u64 {
                break;
            }
            self.report(n);
        }
        if now - self.bundle_since >= COLLECT {
            let mut line = format!("SAMMEL {}", describe(&mut std::mem::take(&mut self.bundle)));
            let mut gpu = mean(std::mem::take(&mut self.bundle_gpu));
            if let Some((_, total)) = gpu.iter().find(|(n, _)| *n == "gesamt").copied() {
                gpu.retain(|(n, _)| *n != "gesamt");
                line += &format!(" | GPU im Mittel {total:.1} ms: {}", all(&gpu));
            }
            let [first, whole] = std::mem::take(&mut self.bundle_halves);
            if whole > 0.0 {
                line += &format!(" | Teilung bei {:.0} %", 100.0 * first / whole);
            }
            line += &std::mem::take(&mut self.bundle_pace).describe();
            let events = std::mem::take(&mut self.bundle_events);
            if !events.is_empty() {
                let events: Vec<_> = events.iter().map(|(name, n)| format!("{n}× {name}")).collect();
                line += &format!(" | Ereignisse {}", events.join(", "));
            }
            self.write(&line);
            self.bundle_since = now;
            // Ab hier zählt die Last des nächsten langsamen Bilds.
            self.meter.read();
            self.plugged(machine::on_mains());
            self.prioritized(machine::priority());
        }
    }

    /// Eine eigene Zeile, wenn macOS das Spiel zu drosseln beginnt oder damit aufhört. Messungen
    /// dazwischen sagen nichts über das Spiel.
    fn prioritized(&mut self, priority: Option<i32>) {
        let Some(priority) = priority else { return };
        let throttled = priority < THROTTLED;
        if std::mem::replace(&mut self.throttled, throttled) != throttled {
            let what = if throttled { "GEDROSSELT von macOS" } else { "nicht mehr gedrosselt" };
            self.write(&format!("{what}: Hauptfaden mit Priorität {priority}"));
        }
    }

    /// Eine eigene Zeile, wenn das Netzteil kam oder ging. Der Energiemodus kostet einen Prozess,
    /// und der darf kein Bild aufhalten: Die Zeile kommt mit einem der nächsten Aufrufe.
    fn plugged(&mut self, mains: Option<bool>) {
        self.powered(Duration::ZERO);
        if std::mem::replace(&mut self.mains, mains) != mains {
            let (out, at) = (self.power.0.clone(), self.started.elapsed().as_secs_f64());
            std::thread::spawn(move || out.send((at, machine::power(mains))));
            self.asked += 1;
        }
    }

    /// Schreibt die nachgereichten Zeilen, wartet auf jede höchstens `patience`.
    fn powered(&mut self, patience: Duration) {
        while self.asked > 0
            && let Ok((at, line)) = self.power.1.recv_timeout(patience)
        {
            self.asked -= 1;
            self.write_at(at, &line);
        }
    }

    /// Seit dem vorigen Bild gezeigte Dauern, Takt des Schirms (ms), Auflösung dieses Bilds.
    pub fn paced(&mut self, shown: &Shown, period: f64, scale: f32) {
        for sum in [&mut self.bundle_pace, &mut self.phase_pace] {
            sum.add(shown, period, scale);
        }
    }

    /// Bildtakt seit dem vorigen Aufruf.
    pub fn take_paced(&mut self) -> Paced {
        std::mem::take(&mut self.phase_pace)
    }

    /// Mittlere GPU-Zeit je Pass seit dem vorigen Aufruf.
    pub fn take_phase(&mut self) -> FrameTimes {
        mean(std::mem::take(&mut self.phase_gpu))
    }

    fn report(&mut self, n: u64) {
        self.slow.pop_front();
        if let Some(k) = self.past.iter().position(|f| f.number == n) {
            let line = slow_line(self.past.range(k.saturating_sub(BEFORE)..=k));
            let at = self.past[k].at;
            self.write_at(at, &line);
        }
    }

    /// Letzte Zeilen und die Zusammenfassung, geschrieben, wenn der Ruf zurückkommt.
    pub fn close(&mut self) {
        while let Some(&n) = self.slow.front() {
            self.report(n);
        }
        self.plugged(machine::on_mains());
        self.powered(Duration::from_millis(200));
        if !self.all.is_empty() {
            let line = format!("ENDE {}", describe(&mut std::mem::take(&mut self.all)));
            self.write(&line);
            self.say(format!("Bildzeiten: {}\nProtokoll: {}", &line[5..], self.path.display()));
        }
        self.flush();
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        self.flush();
    }
}

/// GPU-Zeit (ms) bis dahin, wo `Renderer::halves` ein Bild teilt, und die des ganzen Bilds. Kopien haben keinen Stempel
/// und zählen zur ersten Hälfte: Dort liegen zwei der drei. Wird wirklich geteilt, liegt an der Stelle noch das
/// wartende Bild und zählt mit, genau ist der Wert deshalb nur ohne Zwischenbilder.
fn halves(times: &[(&'static str, f64)]) -> Option<[f64; 2]> {
    let ((_, whole), passes) = times.split_last()?;
    let k = passes.iter().position(|(name, _)| SECOND_HALF.iter().any(|s| name.starts_with(s)))?;
    let second: f64 = passes[k..].iter().map(|(_, ms)| ms).sum();
    Some([whole - second, *whole])
}

fn mean((mut sums, frames): (FrameTimes, u32)) -> FrameTimes {
    sums.iter_mut().for_each(|(_, sum)| *sum /= frames.max(1) as f64);
    sums
}

trait TruncateFront {
    fn truncate_front(&mut self, len: usize);
}

impl<T> TruncateFront for VecDeque<T> {
    fn truncate_front(&mut self, len: usize) {
        self.drain(..self.len().saturating_sub(len));
    }
}

fn slow_line<'a>(frames: impl Iterator<Item = &'a Frame> + Clone) -> String {
    let last = frames.clone().last().expect("mindestens das Bild selbst");
    let known: f64 = last.cpu.iter().map(|c| c.1).sum();
    let mut line = format!("LANGSAM Bild {}: {:.0} ms | CPU {}", last.number, last.gap, top(&last.cpu));
    line += &format!(", außerhalb {:.0}, davon gerechnet {:.1}", (last.gap - known).max(0.0), last.ran);
    if last.building {
        line += ", Worker rechnet";
    }
    if let Some(load) = &last.load {
        line += &format!(" | {}", load.describe());
    }
    line += " | GPU";
    for f in frames.clone() {
        let Some(gpu) = &f.gpu else {
            line += &format!(" [{}: unbekannt]", f.number);
            continue;
        };
        let (total, passes) = gpu.split_last().expect("zuletzt `gesamt`");
        let detail = if total.1 > 25.0 { format!(": {}", top(passes)) } else { String::new() };
        line += &format!(" [{}: {:.0} ms{detail}]", f.number, total.1);
    }
    line += " | Ereignisse";
    let mut none = true;
    for f in frames.filter(|f| !f.events.is_empty()) {
        line += &format!(" [{}: {}]", f.number, f.events.join("; "));
        none = false;
    }
    if none {
        line += " keine";
    }
    line
}

/// Alle Posten, der größte zuerst.
fn all(items: &[(&'static str, f64)]) -> String {
    let mut v = items.to_vec();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.iter().map(|(name, t)| format!("{name} {t:.2}")).collect::<Vec<_>>().join(", ")
}

/// Die größten sieben Posten ab 0,5 ms.
fn top(items: &[(&'static str, f64)]) -> String {
    let mut v: Vec<_> = items.iter().filter(|i| i.1 >= 0.5).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.iter().take(7).map(|(name, t)| format!("{name} {t:.1}")).collect::<Vec<_>>().join(", ")
}

/// Anzahl, Median, p95, Maximum, Bilder über 33 und 50 ms.
pub fn describe(v: &mut [f64]) -> String {
    let [m, p, max] = [0.5, 0.95, 1.0].map(|q| quantile(v, q));
    let over = |limit: f64| v.iter().filter(|t| **t > limit).count();
    format!(
        "{} Bilder, Median {m:.1}, p95 {p:.1}, Maximum {max:.1} ms, über 33 ms: {}, über 50 ms: {}",
        v.len(),
        over(LONG_MS),
        over(SLOW_MS)
    )
}

/// Sortiert `v`. Leer = 0.
pub fn quantile(v: &mut [f64], q: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get((v.len().saturating_sub(1) as f64 * q).round() as usize).copied().unwrap_or(0.0)
}

/// Rechenzeit des rufenden Fadens, ohne Warten und Verdrängung.
fn thread_time() -> Duration {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn clock_gettime_nsec_np(clock: u32) -> u64;
        }
        const THREAD_CPUTIME: u32 = 16;
        // Kennt keine Zeiger, liefert bei unbekannter Uhr 0.
        Duration::from_nanos(unsafe { clock_gettime_nsec_np(THREAD_CPUTIME) })
    }
    #[cfg(not(target_os = "macos"))]
    Duration::ZERO
}

pub fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// `2026-12-22T14:03:11Z`. Tage → Datum nach Howard Hinnant, `civil_from_days`.
fn utc(t: SystemTime) -> String {
    let s = t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let z = s / 86_400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + (month <= 2) as u64;
    format!("{year}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", s / 3600 % 24, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_dates() {
        let at = |s| utc(UNIX_EPOCH + Duration::from_secs(s));
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
        assert_eq!(at(951_782_399), "2000-02-28T23:59:59Z");
        assert_eq!(at(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(at(1_798_761_599), "2026-12-31T23:59:59Z");
    }

    #[test]
    fn quantiles() {
        assert_eq!([0.0, 0.5, 1.0].map(|q| quantile(&mut [5.0, 1.0, 3.0], q)), [1.0, 3.0, 5.0]);
        assert_eq!(quantile(&mut [], 0.5), 0.0);
    }

    #[test]
    fn a_frame_is_split_before_the_water() {
        let mut times =
            vec![("geometry", 5.0), ("light", 2.5), ("forward/water", 3.0), ("taau", 4.0), ("gesamt", 15.0)];
        assert_eq!(halves(&times), Some([8.0, 15.0]));
        times.insert(2, ("water/sim", 2.0));
        times[5].1 = 17.0;
        assert_eq!(halves(&times), Some([8.0, 17.0]), "die Strömung rechnet hinter der Teilung");
        assert_eq!(halves(&[("light", 2.0), ("gesamt", 2.0)]), None, "ohne Wasser unbekannt");
        assert_eq!(halves(&[]), None);
    }

    /// Der Hänger zeigt sich ein Bild nach seiner Ursache; die Zeile nennt sie trotzdem.
    #[test]
    fn a_slow_frame_names_the_frame_that_caused_it() {
        let path = std::env::temp_dir().join(format!("riversim-journal-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut j = Journal::open(path.clone());
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        j.begin(at(0));
        #[cfg(target_os = "macos")]
        j.meter.wait();
        j.event("Strömung neu gestartet");
        j.current.serial = Some(1);
        j.begin(at(16));
        j.stage("Warten", Duration::from_millis(1800));
        j.current.serial = Some(2);
        j.begin(at(1820));
        j.gpu(vec![(1, vec![("water/sim", 1790.0), ("gesamt", 1800.0)]), (2, vec![("light", 9.0), ("gesamt", 14.0)])]);
        j.begin(at(1836));
        j.close();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let slow: Vec<_> = text.lines().filter(|l| l.contains("LANGSAM")).collect();
        assert_eq!(slow.len(), 1, "{text}");
        for part in
            ["Bild 2: 1804 ms", "Warten 1800.0", "[1: 1800 ms: water/sim 1790.0]", "[1: Strömung neu gestartet]"]
        {
            assert!(slow[0].contains(part), "{part} fehlt in {}", slow[0]);
        }
        #[cfg(target_os = "macos")]
        assert!(slow[0].contains(" | CPU-Last Rechner "), "{}", slow[0]);
        assert!(text.contains("ENDE 3 Bilder"));
    }

    /// Das erste Bild nach einer Pause nennt nur seine eigenen Abschnitte, nicht die des letzten davor.
    #[test]
    fn a_slow_frame_after_a_pause_counts_only_itself() {
        let path = std::env::temp_dir().join(format!("riversim-pause-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut j = Journal::open(path.clone());
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        j.begin(at(0));
        j.stage("davor", Duration::from_millis(30));
        j.suspend();
        j.stage("Takt", Duration::from_millis(12));
        assert_eq!(j.begin(at(5000)), None);
        j.stage("danach", Duration::from_millis(70));
        j.begin(at(5080));
        j.close();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let slow: Vec<_> = text.lines().filter(|l| l.contains("LANGSAM")).collect();
        assert!(slow.len() == 1 && slow[0].contains("danach 70.0, außerhalb 10"), "{text}");
        assert!(!slow[0].contains("davor") && !slow[0].contains("Takt"), "{}", slow[0]);
    }

    /// Ein Rohr, das niemand liest, nimmt 64 KB und hält dann jeden Schreiber an, wie eine Platte unter
    /// fremder Last. Das Bild darf davon nichts merken, und am Ende steht trotzdem jede Zeile da.
    #[cfg(unix)]
    #[test]
    fn a_stuck_disk_does_not_hold_up_the_frame() {
        use std::io::Read;
        const LINES: usize = 100;
        let path = std::env::temp_dir().join(format!("riversim-rohr-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
        // Lesend und schreibend: Sonst wartete schon das Öffnen auf die Gegenseite.
        let mut pipe = File::options().read(true).write(true).open(&path).unwrap();
        let (done, frame) = channel();
        let to = path.clone();
        std::thread::spawn(move || {
            let j = Journal::open(to);
            for k in 0..LINES {
                j.write(&format!("Zeile {k} {}", "x".repeat(2000)));
            }
            let _ = done.send(j);
        });
        const PATIENCE: Duration = Duration::from_secs(10);
        let j = frame.recv_timeout(PATIENCE);
        // Das Rohr hat nie ein Ende, `read` wartete auf eine fehlende Zeile ewig.
        let (to, parts) = channel();
        std::thread::spawn(move || {
            let mut part = [0; 1 << 14];
            while let Ok(n) = pipe.read(&mut part)
                && to.send(part[..n].to_vec()).is_ok()
            {}
        });
        let first = parts.recv_timeout(PATIENCE);
        std::fs::remove_file(path).unwrap();
        drop(j.expect("das Bild wartet auf die Platte"));
        let mut bytes = first.expect("niemand schreibt");
        while bytes.iter().filter(|b| **b == b'\n').count() < LINES {
            bytes.extend(parts.recv_timeout(PATIENCE).expect("Zeilen fehlen"));
        }
        let text = String::from_utf8(bytes).unwrap();
        let order: Vec<_> = text.lines().filter_map(|l| l.split(' ').nth(4)?.parse::<usize>().ok()).collect();
        assert_eq!(order, (0..LINES).collect::<Vec<_>>());
    }

    #[test]
    fn a_line_when_the_power_source_changes_and_only_then() {
        let path = std::env::temp_dir().join(format!("riversim-strom-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut j = Journal::open(path.clone());
        j.mains = Some(true);
        for (mains, changed) in [(true, 0), (false, 1), (false, 0), (true, 1)] {
            j.plugged(Some(mains));
            assert_eq!(j.asked, changed);
            j.powered(Duration::from_secs(10));
        }
        drop(j);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let lines: Vec<_> = text.lines().filter_map(|l| l.split_once(" s ")).map(|l| &l.1[..11]).collect();
        assert_eq!(lines, ["Strom: Akku", "Strom: Netz"], "{text}");
    }

    #[test]
    fn a_line_when_the_system_throttles_the_game() {
        let path = std::env::temp_dir().join(format!("riversim-drossel-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut j = Journal::open(path.clone());
        for priority in [Some(47), Some(4), None, Some(4), Some(54)] {
            j.prioritized(priority);
        }
        drop(j);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let lines: Vec<_> = text.lines().filter_map(|l| l.split_once(" s ")).map(|l| l.1).collect();
        assert_eq!(
            lines,
            ["GEDROSSELT von macOS: Hauptfaden mit Priorität 4", "nicht mehr gedrosselt: Hauptfaden mit Priorität 54"]
        );
    }
}
