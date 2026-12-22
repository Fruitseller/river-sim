//! Regeln des Sim-Threads gegen eine Attrappe, ohne Swift.

use std::sync::Mutex;

use scene::{Buffer, Camera, DType, Light, Scene, World};

use super::*;
use crate::Tool;

type Log = Arc<Mutex<Vec<String>>>;

/// Schreibt jeden Aufruf mit. Die Höhe zählt die Hiebe.
struct Fake {
    log: Log,
    year: f64,
    height: f32,
    step_time: Duration,
}

impl Fake {
    fn note(&self, what: impl Into<String>) {
        self.log.lock().unwrap().push(what.into());
    }
}

impl Backend for Fake {
    fn generate(&mut self, seed: u32) -> Result<()> {
        self.note(format!("generate {seed}"));
        (self.year, self.height) = (0.0, 0.0);
        Ok(())
    }
    fn load(&mut self, path: &Path) -> Result<()> {
        self.note("load");
        if path == Path::new("fehlt") { Err("nicht lesbar".into()) } else { Ok(()) }
    }
    fn save(&mut self, path: &Path) -> Result<usize> {
        self.note("save");
        if path == Path::new("voll") { Err("Platte voll".into()) } else { Ok(7) }
    }
    fn step(&mut self, years: f64) -> Result<()> {
        self.note(format!("step {years:.0}"));
        std::thread::sleep(self.step_time);
        self.year += years;
        Ok(())
    }
    fn dab(&mut self, dab: &Dab) -> Result<()> {
        if !dab.x.is_finite() {
            return Err("Pinsel".into());
        }
        self.note("dab");
        self.height += 1.0;
        Ok(())
    }
    fn recompute_flow(&mut self) -> Result<()> {
        self.note("flow");
        Ok(())
    }
    fn year(&self) -> f64 {
        self.year
    }
    fn heights(&self) -> Result<Arc<[f32]>> {
        Ok([self.height; 4].into())
    }
    fn water(&self) -> Result<Water> {
        Ok(Water { filled: Some([self.height; 4].into()), fields: Vec::new() })
    }
    fn scene(&mut self) -> Result<Scene> {
        self.note("scene");
        let world = World {
            seed: 0,
            year: self.year,
            n: 2,
            world_size: 1.0,
            sea_level: 0.0,
            height_scale: 1.0,
            height_floor: 0.0,
            height_ceiling: 1.0,
            grid_origin: [-0.5; 2],
            cell: 1.0,
            axes: String::new(),
        };
        let heights = Buffer {
            name: "heights".into(),
            dtype: DType::F32,
            shape: vec![2, 2],
            bytes: [self.height; 4].iter().flat_map(|h| h.to_le_bytes()).collect(),
            source: "frame".into(),
            desc: String::new(),
        };
        let camera = Camera::overview(&world, 0.0);
        Scene::from_parts(world, camera, Light::godot(), vec![heights]).map_err(|e| e.to_string())
    }
}

const DAB: Dab = Dab { tool: Tool::Raise, x: 0.0, z: 0.0, radius: 1.0, strength: 1.0, target: 0.0 };

/// Welt, deren Erzeugung auf `gate` wartet: alles, was vorher ankommt, liegt schon im
/// Eingang, wenn der Thread den ersten Befehl liest.
fn start(step_time: Duration) -> (Worker, Log, Sender<()>) {
    let log = Log::default();
    let (gate, wait) = mpsc::channel();
    let fake = Fake { log: log.clone(), year: 0.0, height: 0.0, step_time };
    let worker = Worker::spawn(move || {
        let _ = wait.recv();
        Ok(fake)
    });
    (worker, log, gate)
}

fn next(worker: &mut Worker) -> Packet {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if let Some(packet) = worker.try_recv() {
            return packet;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("kein Paket nach 10 s");
}

/// Kurzform eines Pakets: Art, Auslöser, Jahr.
fn short(packet: &Packet) -> String {
    match packet {
        Packet::Fast { stamp, trigger, .. } => format!("fast {trigger:?} {:.0}", stamp.year),
        Packet::Full { stamp, trigger, .. } => format!("full {trigger:?} {:.0}", stamp.year),
        Packet::Saved { bytes, .. } => format!("saved {bytes}"),
        Packet::Error(e) => format!("error {e}"),
    }
}

fn take(worker: &mut Worker, count: usize) -> Vec<String> {
    (0..count).map(|_| short(&next(worker))).collect()
}

fn quiet(worker: &mut Worker) {
    std::thread::sleep(Duration::from_millis(400));
    let packet = worker.try_recv();
    assert!(packet.is_none(), "unerwartet: {}", short(&packet.unwrap()));
}

fn steps(log: &Log) -> usize {
    log.lock().unwrap().iter().filter(|l| l.starts_with("step")).count()
}

#[test]
fn first_packet_is_full_even_if_commands_wait() {
    let (mut worker, _, gate) = start(Duration::ZERO);
    for command in [Command::StrokeBegin, Command::Dab(DAB), Command::StrokeEnd] {
        worker.send(command);
    }
    assert!(worker.try_recv().is_none());
    drop(gate);
    assert_eq!(take(&mut worker, 2), ["full Settled 0", "fast Settled 0"]);
    quiet(&mut worker);
}

#[test]
fn a_stroke_only_sends_heights_until_it_ends() {
    let (mut worker, log, gate) = start(Duration::ZERO);
    worker.send(Command::StrokeBegin);
    (0..50).for_each(|_| worker.send(Command::Dab(DAB)));
    drop(gate);
    assert_eq!(short(&next(&mut worker)), "full Settled 0");
    let Packet::Fast { trigger: Trigger::Stroke, heights, filled, .. } = next(&mut worker) else {
        panic!("kein Strich")
    };
    assert_eq!((heights[0], filled), (50.0, None));
    // Kein Abfluss und kein volles Paket hält den Strich auf.
    worker.send(Command::RequestFull);
    quiet(&mut worker);
    let rest = |log: &Log| log.lock().unwrap().iter().filter(|l| *l != "dab").cloned().collect::<Vec<_>>();
    assert_eq!(rest(&log), ["scene"]);
    worker.send(Command::StrokeEnd);
    assert_eq!(take(&mut worker, 2), ["fast Settled 0", "full Settled 0"]);
    assert_eq!(rest(&log), ["scene", "flow", "scene"]);
}

#[test]
fn saving_in_a_stroke_sees_fresh_flow() {
    let (mut worker, log, gate) = start(Duration::ZERO);
    let path = PathBuf::from("welt");
    for command in [Command::StrokeBegin, Command::Dab(DAB), Command::Save(path)] {
        worker.send(command);
    }
    drop(gate);
    assert_eq!(take(&mut worker, 3), ["full Settled 0", "saved 7", "fast Stroke 0"]);
    assert_eq!(log.lock().unwrap()[..], ["scene", "dab", "flow", "save"]);
}

#[test]
fn requests_for_full_packets_collapse() {
    let (mut worker, _, gate) = start(Duration::ZERO);
    (0..20).for_each(|_| worker.send(Command::RequestFull));
    drop(gate);
    assert_eq!(take(&mut worker, 2), ["full Settled 0", "full Settled 0"]);
    quiet(&mut worker);
}

#[test]
fn timelapse_ticks_and_rests_during_a_stroke() {
    let (mut worker, log, gate) = start(Duration::ZERO);
    worker.send(Command::Rate(100.0));
    // Mehr Jahre, als seither vergangen sind, darf kein Schritt rechnen.
    let most = |since: Instant| 100.0 * since.elapsed().as_secs_f64();
    let start = Instant::now();
    drop(gate);
    next(&mut worker);
    let Packet::Fast { stamp, trigger: Trigger::Timelapse, .. } = next(&mut worker) else { panic!() };
    assert!((24.0..=most(start)).contains(&stamp.year), "ein Takt ergab {} Jahre", stamp.year);
    worker.send(Command::StrokeBegin);
    std::thread::sleep(Duration::from_millis(100));
    while worker.try_recv().is_some() {}
    let before = steps(&log);
    quiet(&mut worker);
    assert_eq!(steps(&log), before);
    let end = Instant::now();
    worker.send(Command::StrokeEnd);
    let year = |p| if let Packet::Fast { stamp, .. } = p { stamp.year } else { panic!() };
    let (settled, after) = (year(next(&mut worker)), year(next(&mut worker)));
    assert!(after > settled && after - settled <= most(end), "die Strichzeit wurde nachgeholt: {settled} → {after}");
    // Deckel je Schritt.
    worker.send(Command::Rate(1e6));
    let (a, b) = (year(next(&mut worker)), year(next(&mut worker)));
    assert!((b - a - 240.0).abs() < 1e-6, "{}", b - a);
    worker.send(Command::Rate(0.0));
    std::thread::sleep(Duration::from_millis(100));
    while worker.try_recv().is_some() {}
    quiet(&mut worker);
}

#[test]
fn jump_runs_in_chunks_and_can_be_cancelled() {
    let (mut worker, log, gate) = start(Duration::from_millis(50));
    worker.send(Command::Jump(5000.0));
    drop(gate);
    let expected = ["full Settled 0", "fast JumpChunk 2000", "fast JumpChunk 4000", "fast Settled 5000"];
    assert_eq!(take(&mut worker, 4), expected);
    quiet(&mut worker);

    worker.send(Command::Jump(100_000.0));
    assert_eq!(take(&mut worker, 1), ["fast JumpChunk 7000"]);
    worker.send(Command::CancelJump);
    let mut last = next(&mut worker);
    while matches!(last, Packet::Fast { trigger: Trigger::JumpChunk, .. }) {
        last = next(&mut worker);
    }
    assert!(short(&last).starts_with("fast Settled"), "{}", short(&last));
    quiet(&mut worker);
    assert!(steps(&log) < 8);
    // Ohne Sprung ist der Abbruch still.
    worker.send(Command::CancelJump);
    quiet(&mut worker);
}

/// Wie Godot: im Sprung kein zweiter, kein Speichern, kein Laden.
#[test]
fn a_running_jump_locks_jump_save_and_load() {
    let (mut worker, log, gate) = start(Duration::ZERO);
    let welt = || PathBuf::from("welt");
    for command in [Command::Jump(3000.0), Command::Jump(1e9), Command::Save(welt()), Command::Load(welt())] {
        worker.send(command);
    }
    drop(gate);
    let expected = [
        "full Settled 0",
        "error Zeitsprung läuft, später speichern",
        "error Zeitsprung läuft, später laden",
        "fast JumpChunk 2000",
        "fast Settled 3000",
    ];
    assert_eq!(take(&mut worker, 5), expected);
    quiet(&mut worker);
    assert_eq!(log.lock().unwrap()[..], ["scene", "step 2000", "step 1000"]);
}

/// Wie Godot: „Neue Insel" lässt den Zeitraffer laufen, Laden hält ihn an.
#[test]
fn generate_keeps_the_rate_and_load_pauses() {
    let (mut worker, _, gate) = start(Duration::ZERO);
    worker.send(Command::Rate(100.0));
    worker.send(Command::Generate { seed: 5 });
    drop(gate);
    assert_eq!(take(&mut worker, 2), ["full Settled 0", "full Settled 0"]);
    assert!(matches!(next(&mut worker), Packet::Fast { trigger: Trigger::Timelapse, .. }));
    worker.send(Command::Load("welt".into()));
    while !matches!(next(&mut worker), Packet::Full { .. }) {}
    quiet(&mut worker);
    assert_eq!([crate::next_seed(1337), crate::next_seed(2_147_483_646)], [22_470_960, 2_147_466_841]);
}

#[test]
fn a_new_world_ends_stroke_and_jump_and_starts_with_full() {
    let (mut worker, log, gate) = start(Duration::ZERO);
    let old = [Command::StrokeBegin, Command::Dab(DAB), Command::Jump(1e5)];
    old.into_iter().for_each(|c| worker.send(c));
    worker.send(Command::Generate { seed: 5 });
    worker.send(Command::Dab(DAB));
    worker.send(Command::StrokeEnd);
    drop(gate);
    next(&mut worker);
    let Packet::Full { stamp, scene, .. } = next(&mut worker) else { panic!("kein Full der neuen Welt") };
    assert_eq!((stamp.world, stamp.year), (2, 0.0));
    assert_eq!(scene.buffer("heights").unwrap().f32s().unwrap()[0], 0.0);
    quiet(&mut worker);
    assert_eq!(log.lock().unwrap()[..], ["scene", "dab", "generate 5", "scene"]);

    // Ein gescheitertes Laden hält nichts an.
    worker.send(Command::Load("fehlt".into()));
    worker.send(Command::Jump(10.0));
    assert_eq!(take(&mut worker, 2), ["error nicht lesbar", "fast Settled 10"]);
    worker.send(Command::Load("welt".into()));
    let Packet::Full { stamp, .. } = next(&mut worker) else { panic!() };
    assert_eq!(stamp.world, 3);
}

#[test]
fn states_only_grow() {
    let (mut worker, _, gate) = start(Duration::ZERO);
    let commands = [
        Command::StrokeBegin,
        Command::Dab(DAB),
        Command::StrokeEnd,
        Command::Jump(10.0),
        Command::Generate { seed: 1 },
        Command::Jump(5000.0),
    ];
    commands.into_iter().for_each(|c| worker.send(c));
    drop(gate);
    let mut states = Vec::new();
    while states.len() < 6 {
        match next(&mut worker) {
            Packet::Fast { stamp, .. } | Packet::Full { stamp, .. } => states.push((stamp.world, stamp.state)),
            other => panic!("{}", short(&other)),
        }
    }
    assert!(states.windows(2).all(|w| w[0].1 < w[1].1 && w[0].0 <= w[1].0), "{states:?}");
}

#[test]
fn bad_values_are_errors_and_the_world_goes_on() {
    let (mut worker, _, gate) = start(Duration::ZERO);
    drop(gate);
    next(&mut worker);
    worker.send(Command::StrokeBegin);
    let bad = [Command::Rate(f64::NAN), Command::Jump(-1.0), Command::Dab(Dab { x: f32::NAN, ..DAB })];
    bad.into_iter().for_each(|c| worker.send(c));
    assert!(take(&mut worker, 3).iter().all(|e| e.starts_with("error")));
    worker.send(Command::Dab(DAB));
    assert_eq!(short(&next(&mut worker)), "fast Stroke 0");
}

/// Beenden wartet weder Schritt noch Erzeugung ab, ein offenes Speichern aber schon,
/// auch bei vollem Ausgang.
#[test]
fn drop_only_waits_for_an_open_save() {
    let long = Duration::from_secs(3);
    let (mut worker, log, gate) = start(long);
    let begin = Instant::now();
    drop(worker);
    let (mut busy, steps_log, open) = start(long);
    busy.send(Command::Jump(1e6));
    drop(open);
    while steps(&steps_log) == 0 {
        std::thread::yield_now();
    }
    drop(busy);
    assert!(begin.elapsed() < long / 2, "Drop hat gewartet");
    drop(gate);
    assert!(log.lock().unwrap().len() <= 1);

    let (next_worker, log, gate) = start(Duration::ZERO);
    worker = next_worker;
    // Der Ausgang läuft voll, bevor Abbruch und Speichern an die Reihe kommen.
    worker.send(Command::Jump(1e9));
    drop(gate);
    std::thread::sleep(Duration::from_millis(200));
    assert!(steps(&log) <= OUTBOX + 1, "der Ausgang staut sich nicht");
    worker.send(Command::CancelJump);
    worker.send(Command::Save("welt".into()));
    drop(worker);
    assert_eq!(log.lock().unwrap().last().unwrap(), "save");
}

/// Die Attrappe rechnet einen Schritt in 0 s: ohne Abwechslung stünde das Jahr still.
#[test]
fn full_packets_and_steps_take_turns() {
    let (mut worker, log, gate) = start(Duration::ZERO);
    worker.send(Command::Jump(6000.0));
    drop(gate);
    for _ in 0..200 {
        worker.send(Command::RequestFull);
        while worker.try_recv().is_some() {}
        std::thread::sleep(Duration::from_millis(1));
    }
    let log = log.lock().unwrap();
    let at = |k: usize| log.iter().enumerate().filter(|l| l.1.starts_with("step")).nth(k).unwrap().0;
    assert!(at(2) - at(0) <= 4, "mehr als ein volles Paket zwischen zwei Schritten: {log:?}");
}

#[test]
fn saves_and_strokes_work_while_nobody_reads() {
    let (mut worker, log, gate) = start(Duration::ZERO);
    worker.send(Command::Jump(1e9));
    drop(gate);
    std::thread::sleep(Duration::from_millis(200));
    for command in [Command::CancelJump, Command::Save("welt".into()), Command::StrokeBegin] {
        worker.send(command);
    }
    for _ in 0..50 {
        worker.send(Command::Dab(DAB));
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(log.lock().unwrap().iter().filter(|l| *l == "save" || *l == "dab").count(), 51);
    // Der Strich staut keine Pakete; die letzte Höhe kommt an, sobald wieder Platz ist.
    let mut last = None;
    let mut count = 0;
    let end = Instant::now() + Duration::from_millis(400);
    while Instant::now() < end {
        if let Some(packet) = worker.try_recv() {
            count += 1;
            if let Packet::Fast { trigger: Trigger::Stroke, heights, .. } = packet {
                last = Some(heights[0]);
            }
        }
    }
    assert!(count <= OUTBOX + 4, "{count} Pakete gestaut");
    assert_eq!(last, Some(50.0));
}

#[test]
fn quitting_cancels_a_jump_and_reports_failed_saves() {
    for early in [true, false] {
        let (mut worker, log, gate) = start(Duration::from_millis(5));
        worker.send(Command::Jump(1e9));
        worker.send(Command::Save("welt".into()));
        worker.send(Command::Save("voll".into()));
        drop(gate);
        // Spät: die Absage liegt schon ungelesen im Ausgang.
        if !early {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(worker.quit(), ["Platte voll"]);
        assert_eq!(log.lock().unwrap().iter().filter(|l| *l == "save").count(), 2);
        assert!(worker.try_recv().is_none() && worker.quit().is_empty());
    }
    let mut dead = Worker::spawn(|| Err::<Fake, _>("keine Welt".into()));
    dead.send(Command::Save("welt".into()));
    // Je nach Zeitpunkt nahm der Kanal den Befehl noch an; gemeldet wird er immer.
    assert_eq!(dead.quit().len(), 1);
}

#[test]
fn a_dead_thread_is_reported_once() {
    let mut worker = Worker::spawn(|| Err::<Fake, _>("keine Welt".into()));
    assert_eq!(take(&mut worker, 1), ["error keine Welt"]);
    assert!(short(&next(&mut worker)).contains("beendet"));
    worker.send(Command::RequestFull);
    quiet(&mut worker);
}
