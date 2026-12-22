//! Der Sim-Thread (`docs/LIVE_PLAN.md` § 1.2): arbeitet Befehle in Reihenfolge ab und
//! rechnet dazwischen je Runde höchstens EINEN Schritt. Die Regeln stehen hier, die
//! Simulation steckt hinter [`Backend`], damit die Tests ohne Swift auskommen.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::{Command, Dab, Packet, Stamp, Trigger, WorldSource};

/// Zeitraffer wie `Main.gd`: Takt und Deckel je Schritt (`SIM_TICK_SECONDS`, 240).
const TICK: Duration = Duration::from_millis(250);
const MAX_STEP_YEARS: f64 = 240.0;
/// Stück eines Sprungs, dazwischen kommen Befehle an die Reihe.
const JUMP_CHUNK_YEARS: f64 = 2000.0;
/// Abfluss-Nachzug im Strich (`Main.gd`: `SCULPT_REFRESH_SECONDS`).
const STROKE_FLOW: Duration = Duration::from_millis(150);
/// Holt das Spiel nichts ab (verdecktes Fenster), wartet die Sim nach so vielen Paketen,
/// statt je Takt 2 MB aufzustauen.
const OUTBOX: usize = 16;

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
    /// Alles aus dem jetzigen Stand, ohne ihn zu ändern.
    fn scene(&mut self) -> Result<scene::Scene>;
}

/// Verbindung des Hauptthreads zum Sim-Thread. `Drop` beendet ihn und wartet dabei
/// höchstens den Schritt (oder die Erzeugung) ab, der gerade rechnet; Befehle davor,
/// etwa ein `Save`, führt er noch aus.
pub struct Worker {
    commands: Option<Sender<Command>>,
    packets: Receiver<Packet>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// `make` läuft auf dem neuen Thread, denn eine Welt zu erzeugen dauert Sekunden.
    pub fn spawn<B: Backend>(make: impl FnOnce() -> Result<B> + Send + 'static) -> Worker {
        let (commands, inbox) = mpsc::channel();
        let (outbox, packets) = mpsc::sync_channel(OUTBOX);
        let run = move || {
            raise_priority();
            match make() {
                Ok(backend) => Engine::new(backend, outbox).run(&inbox),
                Err(error) => drop(outbox.send(Packet::Error(error))),
            }
        };
        let thread = std::thread::Builder::new().name("river-sim".into()).spawn(run).expect("Thread startet");
        Worker { commands: Some(commands), packets, thread: Some(thread) }
    }
}

impl WorldSource for Worker {
    fn send(&mut self, command: Command) {
        // Scheitert nur, wenn der Thread tot ist; das meldet `try_recv`.
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }

    fn try_recv(&mut self) -> Option<Packet> {
        match self.packets.try_recv() {
            Ok(packet) => Some(packet),
            Err(TryRecvError::Empty) => None,
            // Der Thread endet von selbst nur nach einem Fehler: einmal melden.
            Err(TryRecvError::Disconnected) => {
                self.commands.take()?;
                Some(Packet::Error("Der Sim-Thread ist beendet, die Welt steht".into()))
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.commands = None;
        // Bis der Thread endet: sein voller Ausgang darf ihn nicht aufhalten.
        while self.packets.recv().is_ok() {}
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Engine<B> {
    backend: B,
    packets: SyncSender<Packet>,
    world: u32,
    state: u64,
    /// Auslöser der letzten Änderung, für `Full`.
    last: Trigger,
    want_full: bool,
    /// Jahre je Sekunde; `due`: seit `since` aufgelaufene, noch nicht gerechnete Jahre
    /// kommen zu ihnen hinzu.
    rate: f64,
    due: f64,
    since: Instant,
    /// Beginn des letzten Zeitrafferschritts oder Ende der letzten Pause.
    tick: Instant,
    jump: f64,
    stroking: bool,
    /// Hiebe seit dem letzten Paket bzw. seit dem letzten Abfluss-Nachzug.
    unsent: bool,
    stale: bool,
    last_flow: Instant,
}

/// Der Empfänger ist weg: aufhören.
struct Gone;
type Sent = std::result::Result<(), Gone>;

impl<B: Backend> Engine<B> {
    fn new(backend: B, packets: SyncSender<Packet>) -> Self {
        let now = Instant::now();
        Engine {
            backend,
            packets,
            world: 0,
            state: 0,
            last: Trigger::Settled,
            want_full: false,
            rate: 0.0,
            due: 0.0,
            since: now,
            tick: now,
            jump: 0.0,
            stroking: false,
            unsent: false,
            stale: false,
            last_flow: now,
        }
    }

    fn run(mut self, inbox: &Receiver<Command>) {
        // `Err` heißt immer: die Gegenseite ist weg.
        let mut open = self.new_world();
        while open.is_ok() {
            open = self.round(inbox);
        }
    }

    /// Alle wartenden Befehle, dann das angeforderte Paket, dann ein Schritt.
    fn round(&mut self, inbox: &Receiver<Command>) -> Sent {
        let first = match self.idle() {
            None => inbox.recv().map_err(|_| Gone)?,
            Some(wait) => match inbox.recv_timeout(wait) {
                Ok(command) => command,
                Err(RecvTimeoutError::Timeout) => return self.work(),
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
        if self.want_full {
            Some(Duration::ZERO)
        } else if self.stroking {
            // Der letzte Nachzug steht noch aus: der Zeiger ruht mit gedrückter Taste.
            self.stale.then(|| STROKE_FLOW.saturating_sub(self.last_flow.elapsed()))
        } else if self.jump > 0.0 {
            Some(Duration::ZERO)
        } else if self.rate > 0.0 {
            Some(TICK.saturating_sub(self.tick.elapsed()))
        } else {
            None
        }
    }

    fn work(&mut self) -> Sent {
        if self.want_full {
            self.want_full = false;
            self.fresh_flow()?;
            return self.send_full();
        }
        if self.idle() != Some(Duration::ZERO) {
            return Ok(());
        }
        if self.stroking {
            self.fresh_flow()
        } else if self.jump > 0.0 {
            let years = self.jump.min(JUMP_CHUNK_YEARS);
            self.jump -= years;
            let done = self.jump <= 0.0;
            if done {
                self.rest();
            }
            self.step(years, if done { Trigger::Settled } else { Trigger::JumpChunk })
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
            }
            Command::Rate(rate) => self.fail(format!("Tempo {rate} ist keine Zahl ab 0"))?,
            Command::StrokeBegin => {
                self.stroking = true;
                self.last_flow = Instant::now();
            }
            Command::Dab(dab) if self.stroking => {
                let done = self.backend.dab(&dab);
                if self.check(done)?.is_some() {
                    (self.unsent, self.stale) = (true, true);
                }
            }
            Command::Dab(_) => {}
            Command::StrokeEnd if self.stroking => {
                self.stroking = false;
                self.rest();
                self.fresh_flow()?;
                self.changed(Trigger::Settled)?;
            }
            Command::StrokeEnd => {}
            Command::RequestFull => self.want_full = true,
            Command::Generate { seed } => {
                let done = self.backend.generate(seed);
                if self.check(done)?.is_some() {
                    self.new_world()?;
                }
            }
            Command::Load(path) => {
                let done = self.backend.load(&path);
                if self.check(done)?.is_some() {
                    self.new_world()?;
                }
            }
            Command::Save(path) => self.save(path)?,
            Command::Jump(years) if years.is_finite() && years > 0.0 => self.jump += years,
            Command::Jump(years) => self.fail(format!("Sprung um {years} Jahre geht nicht"))?,
            Command::CancelJump => {
                if std::mem::take(&mut self.jump) > 0.0 {
                    self.rest();
                    self.changed(Trigger::Settled)?;
                }
            }
        }
        Ok(())
    }

    /// Auch die erste Welt. Ihr `Full` geht vor allem anderen hinaus.
    fn new_world(&mut self) -> Sent {
        self.world += 1;
        self.state += 1;
        self.last = Trigger::Settled;
        self.want_full = false;
        self.rate = 0.0;
        self.jump = 0.0;
        self.rest();
        (self.stroking, self.unsent, self.stale) = (false, false, false);
        self.send_full()
    }

    fn save(&mut self, path: PathBuf) -> Sent {
        self.fresh_flow()?;
        let done = self.backend.save(&path);
        match self.check(done)? {
            Some(bytes) => self.send(Packet::Saved { path, bytes }),
            None => Ok(()),
        }
    }

    fn step(&mut self, years: f64, trigger: Trigger) -> Sent {
        let done = self.backend.step(years);
        if self.check(done)?.is_none() {
            // Sonst scheiterte er in jeder Runde neu.
            (self.rate, self.jump) = (0.0, 0.0);
            return Ok(());
        }
        // Der Schritt rechnet seinen Abfluss selbst.
        self.stale = false;
        self.changed(trigger)
    }

    fn flush_dabs(&mut self) -> Sent {
        if !self.unsent {
            return Ok(());
        }
        if self.last_flow.elapsed() >= STROKE_FLOW {
            self.fresh_flow()?;
        }
        self.changed(Trigger::Stroke)
    }

    /// Zieht Abfluss, Seen und Höhenbänder nach Hieben nach.
    fn fresh_flow(&mut self) -> Sent {
        if std::mem::take(&mut self.stale) {
            let done = self.backend.recompute_flow();
            self.check(done)?;
            self.last_flow = Instant::now();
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

    /// Der Zeitraffer holt Pausen, Striche und Sprünge nicht nach.
    fn rest(&mut self) {
        let now = Instant::now();
        (self.due, self.since, self.tick) = (0.0, now, now);
    }

    fn stamp(&self) -> Stamp {
        Stamp { world: self.world, state: self.state, year: self.backend.year() }
    }

    /// Neuer Stand: schnelles Paket.
    fn changed(&mut self, trigger: Trigger) -> Sent {
        self.state += 1;
        self.last = trigger;
        self.unsent = false;
        let heights = self.backend.heights();
        match self.check(heights)? {
            Some(heights) => self.send(Packet::Fast { stamp: self.stamp(), trigger, heights }),
            None => Ok(()),
        }
    }

    fn send_full(&mut self) -> Sent {
        let scene = self.backend.scene();
        match self.check(scene)? {
            Some(scene) => self.send(Packet::Full { stamp: self.stamp(), trigger: self.last, scene }),
            None => Ok(()),
        }
    }

    /// Fehler gehen als Paket hinaus, die Welt läuft weiter.
    fn check<T>(&mut self, result: Result<T>) -> std::result::Result<Option<T>, Gone> {
        match result {
            Ok(value) => Ok(Some(value)),
            Err(error) => self.fail(error).map(|()| None),
        }
    }

    fn fail(&mut self, error: String) -> Sent {
        self.send(Packet::Error(error))
    }

    fn send(&mut self, packet: Packet) -> Sent {
        self.packets.send(packet).map_err(|_| Gone)
    }
}

/// Wie `SimRender/BackgroundJob.swift`: sonst rechnet macOS den Thread womöglich auf
/// den sparsamen Kernen. Auf macOS UNGETESTET.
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
