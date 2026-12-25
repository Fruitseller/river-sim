//! Regeln des Sim-Threads gegen eine Attrappe, ohne Swift.

use std::sync::Mutex;

use scene::{Buffer, Camera, DType, Light, Scene, World};

use super::*;
use crate::Tool;

type Log = Arc<Mutex<Vec<String>>>;

/// Darüber scheitert jeder Schritt.
const LAST_YEAR: f64 = 1e6;

/// Seed einer Welt, deren erstes volles Paket scheitert.
const BLIND_SEED: u32 = 13;

/// Schreibt jeden Aufruf mit. Die Höhe zählt die Hiebe.
#[derive(Default)]
struct Fake {
    log: Log,
    year: f64,
    height: f32,
    step_time: Duration,
    blind: bool,
    /// In diesem Jahr sind die Höhen nicht zu lesen.
    unreadable: Option<f64>,
}

impl Fake {
    fn note(&self, what: impl Into<String>) {
        self.log.lock().unwrap().push(what.into());
    }
}

impl Backend for Fake {
    fn generate(&mut self, seed: u32) -> Result<()> {
        self.note(format!("generate {seed}"));
        (self.year, self.height, self.blind) = (0.0, 0.0, seed == BLIND_SEED);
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
        if self.year + years > LAST_YEAR {
            return Err("Schritt".into());
        }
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
        if self.unreadable == Some(self.year) { Err("Höhen".into()) } else { Ok([self.height; 4].into()) }
    }
    fn water(&self) -> Result<Water> {
        Ok(Water { filled: Some([self.height; 4].into()), fields: Vec::new() })
    }
    fn scene(&mut self) -> Result<Scene> {
        self.note("scene");
        if std::mem::take(&mut self.blind) {
            return Err("Paket".into());
        }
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
        Scene::from_parts(world, camera, Light::fixed(), vec![heights]).map_err(|e| e.to_string())
    }
}

const DAB: Dab = Dab { tool: Tool::Raise, x: 0.0, z: 0.0, radius: 1.0, strength: 1.0, target: 0.0 };

/// Welt, deren Erzeugung auf `gate` wartet: alles, was vorher ankommt, liegt schon im
/// Eingang, wenn der Thread den ersten Befehl liest.
fn start(step_time: Duration) -> (Worker, Log, Sender<()>) {
    start_with(Fake { step_time, ..Fake::default() })
}

fn start_with(fake: Fake) -> (Worker, Log, Sender<()>) {
    let log = fake.log.clone();
    let (gate, wait) = mpsc::channel();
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
        Packet::Full { stamp, .. } => format!("full {:.0}", stamp.year),
        Packet::Halted => "halted".into(),
        Packet::Saved { bytes, .. } => format!("saved {bytes}"),
        Packet::Error(what, e) => format!("error {what:?} {e}"),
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
    assert_eq!(take(&mut worker, 2), ["full 0", "fast Settled 0"]);
    quiet(&mut worker);
}

#[test]
fn a_stroke_only_sends_heights_until_it_ends() {
    let (mut worker, log, gate) = start(Duration::ZERO);
    worker.send(Command::StrokeBegin);
    (0..50).for_each(|_| worker.send(Command::Dab(DAB)));
    drop(gate);
    assert_eq!(short(&next(&mut worker)), "full 0");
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
    assert_eq!(take(&mut worker, 2), ["fast Settled 0", "full 0"]);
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
    assert_eq!(take(&mut worker, 3), ["full 0", "saved 7", "fast Stroke 0"]);
    assert_eq!(log.lock().unwrap()[..], ["scene", "dab", "flow", "save"]);
}

#[test]
fn requests_for_full_packets_collapse() {
    let (mut worker, _, gate) = start(Duration::ZERO);
    (0..20).for_each(|_| worker.send(Command::RequestFull));
    drop(gate);
    assert_eq!(take(&mut worker, 2), ["full 0", "full 0"]);
    quiet(&mut worker);
}

#[test]
fn timelapse_ticks_and_does_not_catch_up_on_pauses() {
    let (mut worker, log, gate) = start(Duration::ZERO);
    worker.send(Command::Rate(100.0));
    // Mehr Jahre, als seither vergangen sind, darf kein Schritt rechnen.
    let most = |since: Instant| 100.0 * since.elapsed().as_secs_f64();
    let start = Instant::now();
    drop(gate);
    next(&mut worker);
    let Packet::Fast { stamp, trigger: Trigger::Timelapse, .. } = next(&mut worker) else { panic!() };
    assert!((24.0..=most(start)).contains(&stamp.year), "ein Takt ergab {} Jahre", stamp.year);
    worker.send(Command::Rate(0.0));
    std::thread::sleep(Duration::from_millis(100));
    let mut last = stamp.year;
    let year = |p| if let Packet::Fast { stamp, .. } = p { stamp.year } else { panic!() };
    while let Some(p) = worker.try_recv() {
        if !matches!(p, Packet::Halted) {
            last = year(p);
        }
    }
    let before = steps(&log);
    quiet(&mut worker);
    assert_eq!(steps(&log), before);
    let end = Instant::now();
    worker.send(Command::Rate(100.0));
    let after = year(next(&mut worker));
    assert!(after > last && after - last <= most(end), "die Pause wurde nachgeholt: {last} → {after}");
    // Deckel je Schritt.
    worker.send(Command::Rate(1e6));
    let (a, b) = (year(next(&mut worker)), year(next(&mut worker)));
    assert!((b - a - 240.0).abs() < 1e-6, "{}", b - a);
    worker.send(Command::Rate(0.0));
    std::thread::sleep(Duration::from_millis(100));
    while worker.try_recv().is_some() {}
    quiet(&mut worker);
}

/// Pause mitten im Schritt, sofort gespeichert: Der Schritt kommt noch an, dann die Bestätigung, dann
/// der Spielstand. Wer sie abwartet, kennt das gesicherte Jahr.
#[test]
fn a_halt_is_answered_after_the_last_step() {
    let (mut worker, log, gate) = start(Duration::from_millis(300));
    worker.send(Command::Rate(100.0));
    drop(gate);
    next(&mut worker);
    while steps(&log) == 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
    worker.send(Command::Rate(0.0));
    worker.send(Command::Save("welt".into()));
    assert!(worker.try_recv().is_none(), "der Schritt rechnet noch");
    let packets = take(&mut worker, 3);
    assert!(packets[0].starts_with("fast Timelapse") && packets[1] == "halted", "{packets:?}");
    assert!(packets[2].starts_with("saved"), "{packets:?}");
    quiet(&mut worker);
    // Auch wer schon steht, bekommt seine Antwort.
    worker.send(Command::Rate(0.0));
    assert_eq!(take(&mut worker, 1), ["halted"]);
}

/// Malen im Zeitraffer: Die Jahre laufen im gewählten Tempo weiter, jeder Hieb wirkt vor dem
/// nächsten Schritt, volle Pakete kommen auch im Strich, und sein Ende kostet keinen Takt.
#[test]
fn the_timelapse_flows_through_a_stroke() {
    let (mut worker, log, gate) = start(Duration::from_millis(20));
    let begun = Instant::now();
    worker.send(Command::Rate(60.0));
    drop(gate);
    next(&mut worker);
    worker.send(Command::StrokeBegin);
    let (mut dabs, mut strokes, mut fulls) = (0, 0, 0);
    // Jahre der Schritte, je mit der Zeit, zu der sie hier ankamen.
    let mut years: Vec<(f64, Instant)> = Vec::new();
    while years.len() < 7 || fulls == 0 {
        assert!(begun.elapsed() < Duration::from_secs(20), "{years:?}, {fulls} voll");
        worker.send(Command::Dab(DAB));
        dabs += 1;
        if dabs == 30 {
            worker.send(Command::RequestFull);
        }
        std::thread::sleep(Duration::from_millis(16));
        while let Some(packet) = worker.try_recv() {
            match packet {
                Packet::Fast { stamp, trigger: Trigger::Timelapse, .. } => years.push((stamp.year, Instant::now())),
                Packet::Fast { trigger: Trigger::Stroke, filled: None, .. } => strokes += 1,
                Packet::Full { .. } => fulls += 1,
                other => panic!("{}", short(&other)),
            }
        }
    }
    assert!(fulls == 1 && strokes >= years.len(), "{years:?}, {fulls} voll, {strokes} Hiebe");
    let ended = Instant::now();
    worker.send(Command::StrokeEnd);
    loop {
        if let Packet::Fast { trigger: Trigger::Settled, heights, filled, .. } = next(&mut worker) {
            assert_eq!((heights[0], filled), (dabs as f32, None));
            break;
        }
    }
    let Packet::Fast { stamp, trigger: Trigger::Timelapse, .. } = next(&mut worker) else { panic!("kein Takt") };
    // Kein Jahr fehlt und keines kommt dazu. Beide Schranken folgen aus gemessenen Zeiten und gelten
    // auch, wenn der Rechner den Thread warten lässt: Dieser Schritt begann nach dem Strichende, der
    // erste vor seiner Ankunft.
    let (first, seen) = years[0];
    let least = 60.0 * (ended - seen).as_secs_f64();
    let most = 60.0 * begun.elapsed().as_secs_f64();
    assert!(stamp.year - first >= least && stamp.year <= most, "{first} → {}, {least} bis {most}", stamp.year);
    // Den Abfluss rechnet nur das volle Paket neu, sonst der Schritt.
    assert!(log.lock().unwrap().iter().filter(|l| *l == "flow").count() <= 1);

    // In der Pause hält der Strich die Welt an wie zuvor.
    worker.send(Command::StrokeBegin);
    worker.send(Command::Rate(0.0));
    worker.send(Command::Dab(DAB));
    std::thread::sleep(Duration::from_millis(100));
    while worker.try_recv().is_some() {}
    worker.send(Command::RequestFull);
    quiet(&mut worker);
    worker.send(Command::StrokeEnd);
    assert!(matches!(next(&mut worker), Packet::Fast { trigger: Trigger::Settled, filled: Some(_), .. }));
    assert!(matches!(next(&mut worker), Packet::Full { .. }));
}

/// Der Unterschied eines `Stroke`-Pakets zum vorigen ist reine Handarbeit, der eines Schritts
/// enthält keine: Daraus liest das Spiel, wo Fels freiliegt.
#[test]
fn a_packet_holds_either_dabs_or_years() {
    let (mut worker, _, gate) = start(Duration::from_millis(3));
    worker.send(Command::Rate(60.0));
    drop(gate);
    next(&mut worker);
    worker.send(Command::StrokeBegin);
    let (mut before, mut seen) = ((0.0, 0.0), (0, 0));
    let begun = Instant::now();
    while seen.0 <= 60 || seen.1 <= 6 {
        assert!(begun.elapsed() < Duration::from_secs(20), "{seen:?}");
        worker.send(Command::Dab(DAB));
        worker.send(Command::RequestFull);
        // Ab und zu holt das Spiel lange nichts ab.
        std::thread::sleep(Duration::from_millis(if seen.0 % 40 == 39 { 300 } else { 4 }));
        while let Some(packet) = worker.try_recv() {
            let (stamp, height, dabs) = match &packet {
                Packet::Fast { stamp, trigger, heights, .. } => (stamp, heights[0], *trigger == Trigger::Stroke),
                Packet::Full { stamp, scene, .. } => {
                    (stamp, scene.buffer("heights").unwrap().f32s().unwrap()[0], false)
                }
                other => panic!("{}", short(other)),
            };
            let now = (stamp.year, height);
            assert!(
                if dabs { now.0 == before.0 } else { now.1 == before.1 },
                "{}: {before:?} → {now:?}",
                short(&packet)
            );
            seen = (seen.0 + dabs as u32, seen.1 + !dabs as u32);
            before = now;
        }
    }
}

/// Dasselbe, wenn das Spiel genau zwischen den Hieben und dem Schritt Platz schafft.
#[test]
fn dabs_leave_before_the_step_when_the_outbox_clears() {
    let (packets, out) = mpsc::channel();
    let waiting = Arc::new(AtomicUsize::new(OUTBOX));
    let log = Log::default();
    let fake = Fake { log: log.clone(), step_time: Duration::ZERO, ..Fake::default() };
    let mut engine = Engine::new(fake, Outbox { packets, waiting: waiting.clone() });
    for command in [Command::Rate(60.0), Command::StrokeBegin, Command::Dab(DAB), Command::RequestFull] {
        assert!(engine.apply(command).is_ok());
    }
    engine.tick = Instant::now().checked_sub(TICK).unwrap();
    assert!(engine.flush_dabs().is_ok());
    waiting.store(0, Ordering::Relaxed);
    assert!(engine.work().is_ok() && out.try_recv().is_err() && steps(&log) == 0);
    for _ in 0..2 {
        assert!(engine.flush_dabs().is_ok() && engine.work().is_ok());
    }
    let sent: Vec<String> = out.try_iter().map(|r| short(&r.packet)).collect();
    assert!(sent[0] == "fast Stroke 0" && sent.len() == 3, "{sent:?}");

    // Auch der Abbruch eines Sprungs mitten im Strich nimmt keine Hiebe mit.
    for command in [Command::Jump(4000.0), Command::Dab(DAB), Command::CancelJump] {
        assert!(engine.apply(command).is_ok());
    }
    let sent: Vec<bool> = out.try_iter().map(|r| short(&r.packet).starts_with("fast Stroke")).collect();
    assert_eq!(sent, [true, false]);
}

/// Ein langer Sprung rechnet sein Ende als eigenen kleinen Schritt, der meist auch die Mäander der Sim abgleicht, und
/// zeigt nur das Ergebnis. Ein kurzer hat das nicht nötig.
#[test]
fn a_long_jump_ends_with_a_small_step() {
    let jumps = [(5000.0, vec![2000.0, 2000.0, 985.0, 15.0]), (500.0, vec![485.0, 15.0]), (499.0, vec![499.0])];
    for (jump, expected) in jumps {
        let (mut worker, log, gate) = start(Duration::ZERO);
        worker.send(Command::Jump(jump));
        drop(gate);
        let mut seen = 0;
        while !short(&next(&mut worker)).starts_with("fast JumpEnd") {
            seen += 1;
        }
        let taken: Vec<String> = log.lock().unwrap().iter().filter(|l| l.starts_with("step")).cloned().collect();
        assert_eq!(taken, expected.iter().map(|y| format!("step {y}")).collect::<Vec<_>>());
        // Das erste volle Paket, dann je Stück eines.
        assert_eq!(seen, 1 + (jump / 2000.0) as usize);
    }
}

/// Auch ein abgebrochener Sprung zeigt am Ende frisches Wasser, sofern schon ein Stück gerechnet ist: ebenso, wenn der
/// Abbruch einen Strich beendet („Speichern und beenden“), nicht aber mitten im Strich, und nie über das Ziel hinaus.
#[test]
fn a_cancelled_jump_ends_with_a_small_step_too() {
    use Command::{CancelJump, StrokeBegin, StrokeEnd};
    let cases: [(f64, &[Command], &str); 4] = [
        (1e5, &[CancelJump], "fast JumpEnd 2015"),
        (1e5, &[StrokeBegin, StrokeEnd, CancelJump], "fast JumpEnd 2015"),
        (1e5, &[StrokeBegin, CancelJump], "fast JumpEnd 2000"),
        (2001.0, &[CancelJump], "fast JumpEnd 2001"),
    ];
    for (jump, commands, expected) in cases {
        let (outbox, out) = mpsc::channel();
        let mut engine = Engine::new(Fake::default(), Outbox { packets: outbox, waiting: Arc::default() });
        assert!(engine.apply(Command::Jump(jump)).is_ok() && engine.work().is_ok());
        for command in commands {
            assert!(engine.apply(command.clone()).is_ok());
        }
        // Danach steht die Welt, und der nächste Sprung beginnt von vorn.
        assert!(engine.work().is_ok());
        let sent: Vec<String> = out.try_iter().map(|r| short(&r.packet)).collect();
        assert_eq!((&*sent[0], &**sent.last().unwrap()), ("fast JumpChunk 2000", expected));
        assert!([Command::Jump(1e5), StrokeEnd, CancelJump].into_iter().all(|c| engine.apply(c).is_ok()));
        let sent: Vec<String> = out.try_iter().map(|r| short(&r.packet)).collect();
        assert_eq!(sent.last().unwrap(), expected);
    }
}

/// Scheitert nur dieser kleine Schritt, endet der Sprung mit genau einem Fehler, und Speichern geht wieder.
#[test]
fn a_failed_small_step_ends_the_jump() {
    let cases: [(f64, f64, &[&str]); 2] =
        [(990.0, 1000.0, &["error Jump Schritt"]), (2010.0, 1e5, &["fast JumpChunk 999990", "error Jump Schritt"])];
    for (left, jump, expected) in cases {
        let (packets, out) = mpsc::channel();
        let fake = Fake { year: LAST_YEAR - left, ..Fake::default() };
        let mut engine = Engine::new(fake, Outbox { packets, waiting: Arc::default() });
        assert!(engine.apply(Command::Jump(jump)).is_ok() && engine.work().is_ok());
        assert!(engine.apply(Command::CancelJump).is_ok());
        assert_eq!(out.try_iter().map(|r| short(&r.packet)).collect::<Vec<_>>(), expected);
        assert!(engine.apply(Command::Save("welt".into())).is_ok());
        assert_eq!(out.try_iter().map(|r| short(&r.packet)).collect::<Vec<_>>(), ["saved 7"]);
    }
}

/// Ein Sprung ruht im Strich, auch wenn darunter der Zeitraffer läuft.
#[test]
fn a_jump_waits_for_the_end_of_a_stroke() {
    let (mut worker, log, gate) = start(Duration::from_millis(5));
    for command in [Command::Rate(60.0), Command::StrokeBegin, Command::Jump(4000.0)] {
        worker.send(command);
    }
    drop(gate);
    next(&mut worker);
    quiet(&mut worker);
    assert_eq!(steps(&log), 0);
    worker.send(Command::StrokeEnd);
    assert_eq!(take(&mut worker, 3), ["fast Settled 0", "fast JumpChunk 2000", "fast JumpEnd 4000"]);
}

#[test]
fn jump_runs_in_chunks_and_can_be_cancelled() {
    let (mut worker, log, gate) = start(Duration::from_millis(50));
    worker.send(Command::Jump(5000.0));
    drop(gate);
    let expected = ["full 0", "fast JumpChunk 2000", "fast JumpChunk 4000", "fast JumpEnd 5000"];
    assert_eq!(take(&mut worker, 4), expected);
    quiet(&mut worker);

    worker.send(Command::Jump(100_000.0));
    assert_eq!(take(&mut worker, 1), ["fast JumpChunk 7000"]);
    worker.send(Command::CancelJump);
    let mut last = next(&mut worker);
    while matches!(last, Packet::Fast { trigger: Trigger::JumpChunk, .. }) {
        last = next(&mut worker);
    }
    assert!(short(&last).starts_with("fast JumpEnd"), "{}", short(&last));
    quiet(&mut worker);
    // 4 im ersten Sprung, 3 bis 5 im abgebrochenen, je nachdem, wie schnell der Abbruch ankommt.
    assert!(steps(&log) < 10);
    // Ohne Sprung ist der Abbruch still.
    worker.send(Command::CancelJump);
    quiet(&mut worker);
}

/// Strich im Sprung losgelassen und sofort abgebrochen: Das Ende des Strichs ist nicht das des Sprungs.
#[test]
fn the_end_of_a_stroke_is_not_the_end_of_a_jump() {
    let (mut worker, log, gate) = start(Duration::ZERO);
    for command in [Command::StrokeBegin, Command::Jump(1e5), Command::StrokeEnd, Command::CancelJump] {
        worker.send(command);
    }
    drop(gate);
    assert_eq!(take(&mut worker, 3), ["full 0", "fast Settled 0", "fast JumpEnd 0"]);
    quiet(&mut worker);
    assert_eq!(steps(&log), 0);
}

/// Ein Sprung endet auch, wenn sich die Höhen seines letzten Stands nicht lesen lassen, durchgelaufen
/// oder abgebrochen. Sonst sperrte er im Spiel für immer Speichern, Laden und Beenden.
#[test]
fn a_jump_ends_even_without_its_last_heights() {
    let through: (_, &[Command], &[&str]) =
        (3000.0, &[Command::Jump(3000.0)], &["full 0", "fast JumpChunk 2000", "error Jump Höhen"]);
    let cancelled: (_, &[Command], &[&str]) =
        (0.0, &[Command::Jump(1e5), Command::CancelJump], &["full 0", "error Jump Höhen"]);
    for (year, commands, expected) in [through, cancelled] {
        let (mut worker, _, gate) = start_with(Fake { unreadable: Some(year), ..Fake::default() });
        commands.iter().for_each(|c| worker.send(c.clone()));
        drop(gate);
        assert_eq!(take(&mut worker, expected.len()), expected);
        worker.send(Command::Save("ok".into()));
        assert_eq!(take(&mut worker, 1), ["saved 7"]);
    }
}

/// Im Sprung kein zweiter, kein Speichern, kein Laden.
#[test]
fn a_running_jump_locks_jump_save_and_load() {
    let (mut worker, log, gate) = start(Duration::ZERO);
    let welt = || PathBuf::from("welt");
    for command in [Command::Jump(3000.0), Command::Jump(1e9), Command::Save(welt()), Command::Load(welt())] {
        worker.send(command);
    }
    drop(gate);
    let expected = [
        "full 0",
        "error Save Zeitsprung läuft, später speichern",
        "error World Zeitsprung läuft, später laden",
        "fast JumpChunk 2000",
        "fast JumpEnd 3000",
    ];
    assert_eq!(take(&mut worker, 5), expected);
    quiet(&mut worker);
    assert_eq!(log.lock().unwrap()[..], ["scene", "step 2000", "step 985", "step 15"]);
}

/// „Neue Insel" lässt den Zeitraffer laufen, Laden hält ihn an.
#[test]
fn generate_keeps_the_rate_and_load_pauses() {
    let (mut worker, _, gate) = start(Duration::ZERO);
    worker.send(Command::Rate(100.0));
    worker.send(Command::Generate { seed: 5 });
    drop(gate);
    assert_eq!(take(&mut worker, 2), ["full 0", "full 0"]);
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
    assert_eq!(take(&mut worker, 2), ["error World nicht lesbar", "fast JumpEnd 10"]);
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
    assert!(take(&mut worker, 3).iter().all(|e| e.starts_with("error Part")));
    worker.send(Command::Dab(DAB));
    assert_eq!(short(&next(&mut worker)), "fast Stroke 0");
}

/// Wer einen Sprung zeigt, muss wissen, ob ein Fehler ihn beendet hat: Ein Hieb und ein Schritt des Zeitraffers davor tun
/// es nicht, einer im Sprung schon.
#[test]
fn an_error_says_what_it_ended() {
    let log = Log::default();
    let fake = Fake { log, year: LAST_YEAR - 5000.0, ..Fake::default() };
    let mut worker = Worker::spawn(move || Ok(fake));
    next(&mut worker);
    let bad = Command::Dab(Dab { x: f32::NAN, ..DAB });
    for command in [Command::StrokeBegin, Command::Jump(1e4), bad, Command::StrokeEnd] {
        worker.send(command);
    }
    let seen: Vec<String> =
        take(&mut worker, 5).iter().map(|s| s.split(' ').take(2).collect::<Vec<_>>().join(" ")).collect();
    assert_eq!(seen, ["error Part", "fast Settled", "fast JumpChunk", "fast JumpChunk", "error Jump"]);
    quiet(&mut worker);
    // Zeitraffer und Sprung scheitern je für sich.
    worker.send(Command::Rate(1e6));
    let end = std::iter::repeat_with(|| take(&mut worker, 1).remove(0)).find(|s| !s.starts_with("fast Timelapse"));
    assert!(end.unwrap().starts_with("error Step"));
    quiet(&mut worker);
}

/// Auch die Zeit eines Sprungs, der scheitert, holt der Zeitraffer nicht nach.
#[test]
fn a_failed_jump_is_not_caught_up() {
    let (packets, out) = mpsc::channel();
    let fake = Fake { year: LAST_YEAR, ..Fake::default() };
    let mut engine = Engine::new(fake, Outbox { packets, waiting: Arc::default() });
    for command in [Command::Rate(100.0), Command::Jump(5000.0)] {
        assert!(engine.apply(command).is_ok());
    }
    let before = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
    (engine.since, engine.tick) = (before, before);
    while engine.jump > 0.0 {
        assert!(engine.work().is_ok());
    }
    assert_eq!(out.try_iter().last().map(|r| short(&r.packet)), Some("error Jump Schritt".into()));
    engine.accrue();
    assert!(engine.due < 3000.0, "holt {} Jahre nach", engine.due);
}

/// Scheitert nur das volle Paket einer neuen Welt, ist die alte trotzdem weg. Das Spiel erfährt es
/// durch ein `Fast` und fordert den Stand selbst an.
#[test]
fn a_world_without_its_full_packet_is_still_announced() {
    let (mut worker, _, gate) = start(Duration::ZERO);
    drop(gate);
    next(&mut worker);
    worker.send(Command::Generate { seed: BLIND_SEED });
    assert_eq!(take(&mut worker, 1), ["error Full Paket"]);
    let Packet::Fast { stamp, trigger: Trigger::Settled, .. } = next(&mut worker) else { panic!("kein Fast") };
    assert_eq!(stamp.world, 2);
    worker.send(Command::RequestFull);
    let Packet::Full { stamp, .. } = next(&mut worker) else { panic!("kein volles Paket") };
    assert_eq!(stamp.world, 2);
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

/// Verlangt das Spiel in jedem Bild ein volles Paket, geht trotzdem jedes zweite Mal ein Schritt vor,
/// im Sprung wie im Zeitraffer: Sonst stünde das Jahr still.
#[test]
fn full_packets_and_steps_take_turns() {
    for command in [Command::Jump(1e5), Command::Rate(60.0)] {
        let (packets, _out) = mpsc::channel();
        let log = Log::default();
        let fake = Fake { log: log.clone(), ..Fake::default() };
        let mut engine = Engine::new(fake, Outbox { packets, waiting: Arc::default() });
        assert!(engine.apply(command.clone()).is_ok());
        for _ in 0..6 {
            // Der Takt ist fällig, bevor die Anforderung kommt: Sie darf ihn nicht zurückstellen.
            engine.tick = Instant::now().checked_sub(TICK).unwrap();
            assert!(engine.apply(Command::RequestFull).is_ok());
            assert!(engine.work().is_ok());
        }
        let log = log.lock().unwrap();
        let turns: Vec<_> =
            log.iter().filter_map(|l| ["scene", "step"].into_iter().find(|k| l.starts_with(k))).collect();
        assert_eq!(turns, ["scene", "step", "scene", "step", "scene", "step"], "{command:?}");
    }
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
    assert_eq!(take(&mut worker, 1), ["error Thread keine Welt"]);
    assert!(short(&next(&mut worker)).contains("beendet"));
    worker.send(Command::RequestFull);
    quiet(&mut worker);
}
