//! Der Sim-Thread: arbeitet Befehle in Reihenfolge ab und rechnet dazwischen je Runde
//! höchstens EINEN Schritt, am Ende eines langen Sprungs zwei. Die Regeln stehen hier, die Simulation steckt hinter
//! [`Backend`], damit die Tests ohne Swift auskommen.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use crate::{Command, Dab, Failed, Packet, Stamp, Trigger, WorldSource};

/// Zeitraffer: Takt und Deckel je Schritt.
const TICK: Duration = Duration::from_millis(250);
const MAX_STEP_YEARS: f64 = 240.0;
/// Stück eines Sprungs, dazwischen kommen Befehle an die Reihe.
const JUMP_CHUNK_YEARS: f64 = 2000.0;
/// So viele Jahre rechnet ein langer Sprung am Ende für sich. Die Sim gleicht ihre Mäander nur zu Beginn eines Schritts
/// mit dem Abfluss ab, sonst zeigte das Sprungende Läufe, die bis zu 2000 Jahre alt sind. Eine Ausnahme bleibt: Wer
/// kurz nach einem Abgleich, nach „Neue Insel“ oder nach einem Strich durch einen Fluss immer nur +1000 springt, bei dem
/// fällt der Abgleich (alle 1000 Jahre) stets an den Anfang des Sprungs.
const JUMP_TAIL_YEARS: f64 = 15.0;
/// Ab dieser Länge des letzten Stücks. Darunter ist der Abfluss höchstens so viele Jahre alt, wie das Stück lang ist,
/// die Läufe bis zu 1000 Jahre mehr: Öfter gleicht die Sim sie nicht ab, auch im Zeitraffer nicht.
const JUMP_TAIL_FROM: f64 = 500.0;
/// Holt das Spiel nichts ab (verdecktes Fenster), wartet die Sim nach so vielen Paketen,
/// statt je Takt 2 MB aufzustauen. Befehle führt sie weiter aus, und deren Antworten
/// gehen auch dann hinaus: es sind höchstens so viele, wie das Spiel Befehle schickt.
const OUTBOX: usize = 16;
/// So oft sieht ein voller Ausgang nach, ob wieder Platz ist.
const FULL_POLL: Duration = Duration::from_millis(20);

pub type Result<T> = std::result::Result<T, String>;

/// Was der Thread von einer Welt braucht. Nur er ruft es.
pub trait Backend {
    fn generate(&mut self, seed: u32) -> Result<()>;
    /// Bei Fehler bleibt die alte Welt.
    fn load(&mut self, path: &Path) -> Result<()>;
    fn save(&mut self, path: &Path) -> Result<usize>;
    fn step(&mut self, years: f64) -> Result<()>;
    fn dab(&mut self, dab: &Dab) -> Result<()>;
    fn recompute_flow(&mut self) -> Result<()>;
    fn year(&self) -> f64;
    fn heights(&self) -> Result<Arc<[f32]>>;
    /// Nach Hieben erst mit `recompute_flow` gültig.
    fn water(&self) -> Result<Water>;
    /// Alles aus dem jetzigen Stand, ohne ihn zu ändern.
    fn scene(&mut self) -> Result<scene::Scene>;
}

/// Was das `Fast` am Ende eines Strichs zusätzlich trägt, s. [`Packet::Fast`].
#[derive(Default)]
pub struct Water {
    pub filled: Option<Arc<[f32]>>,
    pub fields: Vec<scene::Buffer>,
}

/// Paket samt dem, was das Beenden über ein `Save` wissen muss.
struct Reply {
    packet: Packet,
    answer: Answer,
}

enum Answer {
    /// Gehört zu keinem `Save`.
    Other,
    /// Geschrieben oder daran gescheitert.
    Save,
    /// Nicht versucht, weil ein Sprung lief.
    Refused(PathBuf),
}

/// Verbindung des Hauptthreads zum Sim-Thread. Beenden ([`WorldSource::quit`] oder
/// `Drop`) wartet NICHT auf ihn, denn Schritt und Erzeugung lassen sich nicht abbrechen:
/// der Thread endet nach dem laufenden Aufruf von selbst, oder mit dem Prozess. Einzige
/// Ausnahme ist ein unbeantwortetes `Save`.
pub struct Worker {
    commands: Option<Sender<Command>>,
    packets: Receiver<Reply>,
    /// Pakete im Ausgang.
    waiting: Arc<AtomicUsize>,
    /// Geschickte `Save`, deren Antwort noch nicht abgeholt ist.
    saves: usize,
}

impl Worker {
    /// `make` läuft auf dem neuen Thread, denn eine Welt zu erzeugen dauert Sekunden.
    pub fn spawn<B: Backend>(make: impl FnOnce() -> Result<B> + Send + 'static) -> Worker {
        let (commands, inbox) = mpsc::channel();
        let (outbox, packets) = mpsc::channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let outbox = Outbox { packets: outbox, waiting: waiting.clone() };
        let run = move || {
            raise_priority();
            match make() {
                Ok(backend) => Engine::new(backend, outbox).run(&inbox),
                Err(error) => drop(outbox.send(Packet::Error(Failed::Thread, error), Answer::Other)),
            }
        };
        std::thread::Builder::new().name("river-sim".into()).spawn(run).expect("Thread startet");
        Worker { commands: Some(commands), packets, waiting, saves: 0 }
    }
}

impl WorldSource for Worker {
    fn send(&mut self, command: Command) {
        // Scheitert nur, wenn der Thread tot ist; das meldet `try_recv`.
        if let Some(commands) = &self.commands {
            self.saves += usize::from(matches!(command, Command::Save(_)));
            let _ = commands.send(command);
        }
    }

    fn try_recv(&mut self) -> Option<Packet> {
        match self.packets.try_recv() {
            Ok(reply) => {
                self.waiting.fetch_sub(1, Ordering::Relaxed);
                self.saves -= usize::from(!matches!(reply.answer, Answer::Other));
                Some(reply.packet)
            }
            Err(TryRecvError::Empty) => None,
            // Der Thread endet von selbst nur nach einem Fehler: einmal melden.
            Err(TryRecvError::Disconnected) => {
                self.commands.take()?;
                Some(Packet::Error(Failed::Thread, "Der Sim-Thread ist beendet, die Welt steht".into()))
            }
        }
    }

    fn quit(&mut self) -> Vec<String> {
        let mut failed = Vec::new();
        let Some(commands) = self.commands.take() else { return failed };
        if self.saves > 0 {
            // Ein Sprung sperrt das Speichern und liefe noch Minuten.
            let _ = commands.send(Command::CancelJump);
        }
        while self.saves > 0 {
            let Ok(reply) = self.packets.recv() else {
                failed.push(format!("Der Sim-Thread ist beendet, {} Spielstände nicht geschrieben", self.saves));
                break;
            };
            match (reply.answer, reply.packet) {
                (Answer::Other, _) => {}
                // Kam vor dem Abbruch an die Reihe; jetzt noch einmal.
                (Answer::Refused(path), _) => drop(commands.send(Command::Save(path))),
                (Answer::Save, packet) => {
                    self.saves -= 1;
                    if let Packet::Error(_, error) = packet {
                        failed.push(error);
                    }
                }
            }
        }
        failed
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Wer das Ergebnis anzeigen will, ruft `quit` selbst.
        for error in self.quit() {
            eprintln!("Speichern beim Beenden gescheitert: {error}");
        }
    }
}

/// Ausgang des Threads. Das Zählen ist nur eine Bremse, keine Synchronisation.
struct Outbox {
    packets: Sender<Reply>,
    waiting: Arc<AtomicUsize>,
}

impl Outbox {
    fn send(&self, packet: Packet, answer: Answer) -> Sent {
        self.waiting.fetch_add(1, Ordering::Relaxed);
        self.packets.send(Reply { packet, answer }).map_err(|_| Gone)
    }

    fn is_full(&self) -> bool {
        self.waiting.load(Ordering::Relaxed) >= OUTBOX
    }
}

struct Engine<B> {
    backend: B,
    outbox: Outbox,
    world: u32,
    state: u64,
    want_full: bool,
    /// Seit dem letzten vollen Paket kein Schritt: ein fälliger geht jetzt vor.
    full_last: bool,
    /// Jahre je Sekunde; `due`: seit `since` aufgelaufene, noch nicht gerechnete Jahre
    /// kommen zu ihnen hinzu.
    rate: f64,
    due: f64,
    since: Instant,
    /// Beginn des letzten Zeitrafferschritts oder Ende der letzten Pause.
    tick: Instant,
    jump: f64,
    /// Vom laufenden Sprung ist schon ein Stück gerechnet.
    chunked: bool,
    stroking: bool,
    /// Hiebe seit dem letzten Paket bzw. seit dem letzten Abfluss-Nachzug.
    unsent: bool,
    stale: bool,
}

/// Der Empfänger ist weg: aufhören.
struct Gone;
type Sent = std::result::Result<(), Gone>;

impl<B: Backend> Engine<B> {
    fn new(backend: B, outbox: Outbox) -> Self {
        let now = Instant::now();
        Engine {
            backend,
            outbox,
            world: 0,
            state: 0,
            want_full: false,
            full_last: false,
            rate: 0.0,
            due: 0.0,
            since: now,
            tick: now,
            jump: 0.0,
            chunked: false,
            stroking: false,
            unsent: false,
            stale: false,
        }
    }

    fn run(mut self, inbox: &Receiver<Command>) {
        // `Err` heißt immer: die Gegenseite ist weg.
        let mut open = self.new_world();
        while open.is_ok() {
            open = self.round(inbox);
        }
    }

    /// Alle wartenden Befehle, dann das angeforderte Paket ODER ein Schritt. Ist beides
    /// fällig, wechseln sie sich ab: wer in jedem Bild ein volles Paket verlangt, hielte
    /// sonst die Zeit an.
    fn round(&mut self, inbox: &Receiver<Command>) -> Sent {
        let first = match self.idle() {
            None => inbox.recv().map_err(|_| Gone)?,
            Some(wait) => match inbox.recv_timeout(wait) {
                Ok(command) => command,
                Err(RecvTimeoutError::Timeout) => {
                    self.flush_dabs()?;
                    return self.work();
                }
                Err(RecvTimeoutError::Disconnected) => return Err(Gone),
            },
        };
        self.apply(first)?;
        while let Ok(command) = inbox.try_recv() {
            self.apply(command)?;
        }
        self.flush_dabs()?;
        self.work()
    }

    /// Wie lange höchstens auf Befehle zu warten ist; `None` = bis einer kommt.
    fn idle(&self) -> Option<Duration> {
        let next = if self.unsent || (self.want_full && !self.held()) { Some(Duration::ZERO) } else { self.step_in() };
        if self.outbox.is_full() { next.map(|wait| wait.max(FULL_POLL)) } else { next }
    }

    /// Läuft der Zeitraffer? Ein Sprung geht ihm vor.
    fn lapsing(&self) -> bool {
        self.rate > 0.0 && self.jump <= 0.0
    }

    /// Hält ein Strich die Welt an? Den Zeitraffer nicht: Er liefe sonst bei jedem Strich auf
    /// das Ende seines Vorlaufs zu, und das Bild bliebe stehen.
    fn held(&self) -> bool {
        self.stroking && !self.lapsing()
    }

    /// Bis zum nächsten Schritt; `None` = es läuft keine Zeit.
    fn step_in(&self) -> Option<Duration> {
        if self.held() {
            None
        } else if self.jump > 0.0 {
            Some(Duration::ZERO)
        } else if self.rate > 0.0 {
            Some(TICK.saturating_sub(self.tick.elapsed()))
        } else {
            None
        }
    }

    fn work(&mut self) -> Sent {
        // Hiebe gehen erst für sich hinaus (`Trigger::Stroke`), auch wenn der Ausgang eben noch
        // voll war und jetzt nicht mehr.
        if self.held() || self.unsent || self.outbox.is_full() {
            return Ok(());
        }
        let due = self.step_in() == Some(Duration::ZERO);
        if self.want_full && !(due && self.full_last) {
            (self.want_full, self.full_last) = (false, true);
            self.fresh_flow()?;
            return self.send_full().map(|_| ());
        }
        if !due {
            return Ok(());
        }
        self.full_last = false;
        if self.jump > 0.0 {
            let years = self.jump.min(JUMP_CHUNK_YEARS);
            self.jump -= years;
            let done = self.jump <= 0.0;
            self.chunked = true;
            if done {
                self.rest();
            }
            self.step(years, if done { Trigger::JumpEnd } else { Trigger::JumpChunk })
        } else {
            self.accrue();
            let years = std::mem::take(&mut self.due).min(MAX_STEP_YEARS);
            self.tick = self.since;
            self.step(years, Trigger::Timelapse)
        }
    }

    fn apply(&mut self, command: Command) -> Sent {
        // Hiebe wirken sofort, ihr Paket kommt erst nach dem letzten wartenden. Was
        // selbst ein Paket schickt oder die Welt ersetzt, macht es überflüssig.
        match command {
            Command::Rate(rate) if rate.is_finite() && rate >= 0.0 => {
                self.accrue();
                if self.rate == 0.0 {
                    self.rest();
                }
                self.rate = rate;
                if rate == 0.0 {
                    self.send(Packet::Halted)?;
                }
            }
            Command::Rate(rate) => self.fail(Failed::Part, format!("Tempo {rate} ist keine Zahl ab 0"))?,
            Command::StrokeBegin => self.stroking = true,
            Command::Dab(dab) if self.stroking => {
                let done = self.backend.dab(&dab);
                if self.check(Failed::Part, done)?.is_some() {
                    (self.unsent, self.stale) = (true, true);
                }
            }
            Command::Dab(_) => {}
            Command::StrokeEnd if self.stroking => {
                self.stroking = false;
                if self.lapsing() {
                    // Der nächste Schritt rechnet den Abfluss ohnehin, höchstens einen Takt später.
                    return self.changed(Trigger::Settled);
                }
                self.fresh_flow()?;
                let water = if self.stale { Ok(Water::default()) } else { self.backend.water() };
                let water = self.check(Failed::Part, water)?.unwrap_or_default();
                self.changed_with(Trigger::Settled, water)?;
            }
            Command::StrokeEnd => {}
            Command::RequestFull => self.want_full = true,
            Command::Generate { seed } => {
                let done = self.backend.generate(seed);
                if self.check(Failed::World, done)?.is_some() {
                    self.new_world()?;
                }
            }
            Command::Load(_) if self.jump > 0.0 => self.fail(Failed::World, "Zeitsprung läuft, später laden".into())?,
            Command::Load(path) => {
                let done = self.backend.load(&path);
                if self.check(Failed::World, done)?.is_some() {
                    self.rate = 0.0;
                    self.new_world()?;
                }
            }
            Command::Save(path) => self.save(path)?,
            Command::Jump(years) if years.is_finite() && years > 0.0 => {
                if self.jump <= 0.0 {
                    (self.jump, self.chunked) = (years, false);
                }
            }
            Command::Jump(years) => self.fail(Failed::Part, format!("Sprung um {years} Jahre geht nicht"))?,
            Command::CancelJump => {
                let left = std::mem::take(&mut self.jump);
                if left > 0.0 {
                    self.rest();
                    if self.unsent {
                        self.changed(Trigger::Stroke)?;
                    }
                    // Nach einem Stück endet auch der Abbruch mit dem kleinen Schritt, außer im Strich: Dort steht die
                    // Welt, oder der Zeitraffer rechnet gleich weiter.
                    return if self.chunked && !self.stroking {
                        self.step(left.min(JUMP_TAIL_YEARS), Trigger::JumpEnd)
                    } else {
                        self.changed(Trigger::JumpEnd)
                    };
                }
            }
        }
        Ok(())
    }

    /// Auch die erste Welt. Ihr `Full` geht vor allem anderen hinaus.
    fn new_world(&mut self) -> Sent {
        self.world += 1;
        self.state += 1;
        self.want_full = false;
        self.jump = 0.0;
        self.rest();
        (self.stroking, self.unsent, self.stale) = (false, false, false);
        if self.send_full()? {
            return Ok(());
        }
        // Die alte Welt ist weg: Das Spiel erfährt von der neuen und fordert ihren Stand an.
        self.changed(Trigger::Settled)
    }

    fn save(&mut self, path: PathBuf) -> Sent {
        if self.jump > 0.0 {
            let error = Packet::Error(Failed::Save, "Zeitsprung läuft, später speichern".into());
            return self.outbox.send(error, Answer::Refused(path));
        }
        self.fresh_flow()?;
        let packet = match self.backend.save(&path) {
            Ok(bytes) => Packet::Saved { path, bytes },
            Err(error) => Packet::Error(Failed::Save, error),
        };
        self.outbox.send(packet, Answer::Save)
    }

    fn step(&mut self, years: f64, trigger: Trigger) -> Sent {
        let tail = if trigger == Trigger::JumpEnd && years >= JUMP_TAIL_FROM { JUMP_TAIL_YEARS } else { 0.0 };
        let mut done = self.backend.step(years - tail);
        if tail > 0.0 && done.is_ok() {
            done = self.backend.step(tail);
        }
        let lapses = trigger == Trigger::Timelapse;
        if self.check(if lapses { Failed::Step } else { Failed::Jump }, done)?.is_none() {
            // Sonst scheiterte er in jeder Runde neu.
            if lapses {
                self.rate = 0.0;
            } else {
                self.jump = 0.0;
                self.rest();
            }
            return Ok(());
        }
        // Der Schritt rechnet seinen Abfluss selbst.
        self.stale = false;
        self.changed(trigger)
    }

    fn flush_dabs(&mut self) -> Sent {
        if self.unsent && !self.outbox.is_full() { self.changed(Trigger::Stroke) } else { Ok(()) }
    }

    /// Zieht Abfluss, Seen und Höhenbänder nach Hieben nach.
    fn fresh_flow(&mut self) -> Sent {
        if self.stale {
            let done = self.backend.recompute_flow();
            self.stale = self.check(Failed::Part, done)?.is_none();
            self.state += 1;
        }
        Ok(())
    }

    /// Bucht die seit `since` vergangene Zeit im bisherigen Tempo.
    fn accrue(&mut self) {
        let now = Instant::now();
        self.due += self.rate * (now - self.since).as_secs_f64();
        self.since = now;
    }

    /// Der Zeitraffer holt Pausen und Sprünge nicht nach.
    fn rest(&mut self) {
        let now = Instant::now();
        (self.due, self.since, self.tick) = (0.0, now, now);
    }

    fn stamp(&self) -> Stamp {
        Stamp { world: self.world, state: self.state, year: self.backend.year() }
    }

    /// Neuer Stand: schnelles Paket.
    fn changed(&mut self, trigger: Trigger) -> Sent {
        self.changed_with(trigger, Water::default())
    }

    fn changed_with(&mut self, trigger: Trigger, water: Water) -> Sent {
        self.state += 1;
        self.unsent = false;
        let heights = self.backend.heights();
        // An diesem Paket hängt das Ende des Sprungs: Ohne ein Wort davon wartete das Spiel ewig.
        let lost = if trigger == Trigger::JumpEnd { Failed::Jump } else { Failed::Part };
        match self.check(lost, heights)? {
            Some(heights) => {
                let Water { filled, fields } = water;
                self.send(Packet::Fast { stamp: self.stamp(), trigger, heights, filled, fields })
            }
            None => Ok(()),
        }
    }

    /// `false`: gescheitert und gemeldet.
    fn send_full(&mut self) -> std::result::Result<bool, Gone> {
        let scene = self.backend.scene();
        let Some(scene) = self.check(Failed::Full, scene)? else { return Ok(false) };
        self.send(Packet::Full { stamp: self.stamp(), scene }).map(|()| true)
    }

    /// Fehler gehen als Paket hinaus, die Welt läuft weiter.
    fn check<T>(&mut self, what: Failed, result: Result<T>) -> std::result::Result<Option<T>, Gone> {
        match result {
            Ok(value) => Ok(Some(value)),
            Err(error) => self.fail(what, error).map(|()| None),
        }
    }

    fn fail(&mut self, what: Failed, error: String) -> Sent {
        self.send(Packet::Error(what, error))
    }

    fn send(&mut self, packet: Packet) -> Sent {
        self.outbox.send(packet, Answer::Other)
    }
}

/// Sonst rechnet macOS den Thread womöglich auf den sparsamen Kernen. Unter Windows bleibt er, samt den Helfern der
/// Simulation, auf normal: Dort steht der Hauptthread eine Stufe darüber (`presence.rs` im Spiel).
fn raise_priority() {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
        }
        const USER_INITIATED: u32 = 0x19;
        // SAFETY: ändert nur den aufrufenden Thread.
        unsafe { pthread_set_qos_class_self_np(USER_INITIATED, 0) };
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
