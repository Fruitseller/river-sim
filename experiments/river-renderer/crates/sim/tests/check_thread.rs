//! Unabhängige Prüfung des Sim-Threads mit der echten Welt. Tests mit
//! `#[ignore = "Befund …"]` verlangen das SOLL und scheitern heute.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sim::{Command, Dab, LiveWorld, Packet, Stamp, Tool, Trigger, WorldSource};
use simbridge::World;

fn live(n: i32) -> LiveWorld {
    // Eine junge Produktionswelt rechnet große Schritte um ein Vielfaches langsamer.
    LiveWorld::with_grid(1337, n, (n != 0).then_some(300.0))
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("check-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn wait(world: &mut LiveWorld, mut done: impl FnMut(&Packet) -> bool) -> Packet {
    let end = Instant::now() + Duration::from_secs(300);
    while Instant::now() < end {
        match world.try_recv() {
            Some(packet) if done(&packet) => return packet,
            Some(Packet::Error(error)) => panic!("{error}"),
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    panic!("300 s ohne das erwartete Paket: verklemmt?");
}

fn stamp(packet: &Packet) -> Option<Stamp> {
    match packet {
        Packet::Fast { stamp, .. } | Packet::Full { stamp, .. } => Some(*stamp),
        _ => None,
    }
}

fn fingerprint(path: &Path) -> u64 {
    let mut world = World::with_grid(1, 64, Some(0.0)).unwrap();
    world.load(path).unwrap();
    world.fingerprint().unwrap()
}

const DAB: Dab = Dab { tool: Tool::Raise, x: 0.5, z: -0.5, radius: 1.5, strength: 0.5, target: 0.3 };

/// xorshift, damit ein Fehlschlag mit seinem Seed wiederkommt.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// Ein Hauptthread, der nie wartet, schickt zufällige Befehle; Kaputtes ist dabei. Jeder
/// Speicherbefehl braucht seine Antwort, in Reihenfolge, die Stempel wachsen nur.
/// Dauer: `CHECK_SECONDS` (15), Würfel: `CHECK_SEED`.
#[test]
fn storm_of_commands() {
    let number = |key: &str, default: u64| std::env::var(key).map_or(default, |v| v.parse().unwrap());
    let seconds = number("CHECK_SECONDS", 15);
    let seed = number("CHECK_SEED", 42);
    let mut dice = Dice(seed);
    let dir = scratch("sturm");
    let mut world = live(64);
    let (mut sent, mut saves, mut worlds, mut bad) = (0u64, Vec::new(), 1u32, 0u32);
    let (mut saved, mut errors, mut fulls, mut fasts) = (Vec::new(), 0u32, 0u32, 0u32);
    let (mut save_refused, mut load_refused) = (0usize, 0u32);
    let mut last = Stamp { world: 0, state: 0, year: 0.0 };
    let mut longest = Duration::ZERO;
    let mut take = |world: &mut LiveWorld| -> bool {
        let start = Instant::now();
        let packet = world.try_recv();
        longest = longest.max(start.elapsed());
        let Some(packet) = packet else { return false };
        if let Some(now) = stamp(&packet) {
            assert!(now.world >= last.world && now.state >= last.state, "Stempel zurück: {last:?} → {now:?}");
            if now.world == last.world {
                assert!(now.year >= last.year, "Jahr zurück: {last:?} → {now:?}");
            } else {
                assert!(matches!(packet, Packet::Full { .. }), "neue Welt beginnt ohne Full");
            }
            if matches!(packet, Packet::Fast { .. }) {
                assert!(now.state > last.state, "Fast ohne neuen Stand");
            }
            last = now;
        }
        match packet {
            Packet::Saved { path, .. } => saved.push(path),
            // Im Zeitsprung lehnt der Thread beides ab, auch das Laden einer kaputten Datei.
            Packet::Error(e) if e.contains("später speichern") => save_refused += 1,
            Packet::Error(e) if e.contains("später laden") => load_refused += 1,
            Packet::Error(_) => errors += 1,
            Packet::Full { scene, stamp, .. } => {
                assert_eq!(scene.manifest.world.year, stamp.year);
                fulls += 1;
            }
            Packet::Fast { heights, .. } => {
                assert!(heights.iter().all(|h| h.is_finite()));
                fasts += 1;
            }
        }
        true
    };
    world.send(Command::Save(dir.join("start")));
    saves.push(dir.join("start"));
    let end = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < end {
        for _ in 0..dice.roll(12) {
            sent += 1;
            world.send(match dice.roll(100) {
                0..=14 => Command::Rate(dice.roll(400) as f64),
                15..=24 => Command::StrokeBegin,
                25..=54 => Command::Dab(Dab {
                    tool: [Tool::Raise, Tool::Lower, Tool::Smooth, Tool::Flatten, Tool::Roughen, Tool::Pickaxe]
                        [dice.roll(6) as usize],
                    x: dice.roll(20) as f32 - 10.0,
                    z: dice.roll(20) as f32 - 10.0,
                    ..DAB
                }),
                55..=64 => Command::StrokeEnd,
                65..=79 => Command::RequestFull,
                80..=84 => {
                    let path = dir.join(format!("{}", saves.len()));
                    saves.push(path.clone());
                    Command::Save(path)
                }
                85..=86 => {
                    worlds += 1;
                    Command::Load(dir.join("start"))
                }
                87 => {
                    worlds += 1;
                    Command::Generate { seed: dice.roll(1 << 32) as u32 }
                }
                88..=92 => Command::Jump(dice.roll(3000) as f64 + 1.0),
                93..=96 => Command::CancelJump,
                97 => {
                    bad += 1;
                    Command::Load("/gibt/es/nicht".into())
                }
                98 => {
                    bad += 1;
                    Command::Rate(f64::NAN)
                }
                _ => {
                    bad += 1;
                    Command::Jump(-1.0)
                }
            });
        }
        while take(&mut world) {}
        std::thread::sleep(Duration::from_millis(dice.roll(20)));
    }
    // Schlusszeichen: danach ist alles davor abgearbeitet.
    world.send(Command::StrokeEnd);
    world.send(Command::CancelJump);
    world.send(Command::Rate(0.0));
    let finish = dir.join("ende");
    saves.push(finish.clone());
    world.send(Command::Save(finish.clone()));
    let limit = Instant::now() + Duration::from_secs(300);
    while !finish.exists() || take(&mut world) {
        assert!(Instant::now() < limit, "verklemmt");
        take(&mut world);
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(300));
    while take(&mut world) {}
    println!(
        "Seed {seed}: {sent} Befehle, {fasts} Fast, {fulls} Full, {} Saved, {worlds} Welten, {errors} Fehler, abgelehnt {save_refused} Speichern, {load_refused} Laden; längstes try_recv {longest:?}",
        saved.len()
    );
    assert_eq!(saved.len() + save_refused, saves.len(), "Speicherbefehl verloren");
    let mut order = saves.iter();
    assert!(saved.iter().all(|path| order.any(|p| p == path)), "Speicherbefehle vertauscht");
    assert_eq!(last.world + errors + load_refused, worlds + bad, "Welt oder Fehler verloren");
}

/// Dieselbe Befehlsfolge, `sleep` zwischen zwei Bildern, `extra`: `RequestFull` je Bild.
/// Jeder Sprung wird abgewartet, seine Stückelung hängt also nicht an der Uhr.
fn play(name: &str, sleep: u64, extra: bool, strokes: bool) -> u64 {
    let sleep = Duration::from_millis(sleep);
    let path = scratch(name).join("welt");
    let mut world = live(128);
    for k in 0..4 {
        if strokes {
            world.send(Command::StrokeBegin);
            for d in 0..10 {
                world.send(Command::Dab(Dab { x: d as f32 * 0.4 - 2.0, ..DAB }));
                if extra {
                    world.send(Command::RequestFull);
                }
                std::thread::sleep(sleep);
            }
            world.send(Command::StrokeEnd);
            wait(&mut world, |p| matches!(p, Packet::Fast { trigger: Trigger::Settled, .. }));
        }
        world.send(Command::Jump(2500.0 + f64::from(k)));
        if extra {
            (0..5).for_each(|_| world.send(Command::RequestFull));
        }
        std::thread::sleep(sleep);
        wait(&mut world, |p| matches!(p, Packet::Fast { trigger: Trigger::Settled, .. }));
    }
    world.send(Command::Save(path.clone()));
    wait(&mut world, |p| matches!(p, Packet::Saved { .. }));
    fingerprint(&path)
}

#[test]
fn jumps_do_not_depend_on_the_reader() {
    let greedy = play("sprung-gierig", 0, false, false);
    assert_eq!(greedy, play("sprung-traege", 40, false, false));
    assert_eq!(greedy, play("sprung-voll", 5, true, false));
}

#[test]
fn strokes_do_not_depend_on_the_frame_rate() {
    assert_eq!(play("strich-schnell", 0, false, true), play("strich-langsam", 40, false, true));
}

/// Ein volles Paket ist lesend gemeint (`Backend::scene`: „ohne ihn zu ändern").
#[test]
fn requesting_full_in_a_stroke_does_not_change_the_world() {
    assert_eq!(play("voll-ohne", 2, false, true), play("voll-mit", 2, true, true));
}

/// Ein zweiter Sprung verfällt, solange einer läuft, und lässt keine Spur.
#[test]
fn a_second_jump_leaves_no_trace() {
    let run = |name: &str, extra: usize| {
        let path = scratch(name).join("welt");
        let mut world = live(128);
        wait(&mut world, |p| matches!(p, Packet::Full { .. }));
        (0..=extra).for_each(|_| world.send(Command::Jump(5000.0)));
        wait(&mut world, |p| matches!(p, Packet::Fast { trigger: Trigger::Settled, .. }));
        world.send(Command::Save(path.clone()));
        wait(&mut world, |p| matches!(p, Packet::Saved { .. }));
        fingerprint(&path)
    };
    assert_eq!(run("sprung-a", 0), run("sprung-b", 3));
}

/// Beenden mitten im Sprung: `CancelJump`, `Save`, `Drop` sichert den Stand; `Save` allein
/// nicht, und niemand erfährt davon, weil `Drop` die Pakete verwirft.
#[test]
fn quitting_in_a_jump_saves_only_after_cancel() {
    for cancel in [true, false] {
        let path = scratch(&format!("beenden-{cancel}")).join("welt");
        let mut world = live(64);
        world.send(Command::Jump(1e9));
        wait(&mut world, |p| matches!(p, Packet::Fast { .. }));
        if cancel {
            world.send(Command::CancelJump);
        }
        world.send(Command::Save(path.clone()));
        drop(world);
        assert_eq!(path.exists(), cancel);
    }
}

/// Verlangt das Spiel in jedem Bild ein volles Paket (laut `Command::RequestFull` erlaubt:
/// „fallen zu EINER zusammen"), muss der Zeitraffer trotzdem laufen.
/// Der Schritt kommt nur dran, wenn der Eingang nach einem vollen Paket leer ist: Dauert
/// ein (wiederholtes) Paket länger als ein Bild, steht die Zeit. Bild: `CHECK_FRAME_MS`
/// (4), Gitter: `CHECK_N` (0 = Produktion).
#[test]
#[ignore = "Befund: schnell wiederholtes RequestFull hält Zeitraffer und Sprung an"]
fn requesting_full_every_frame_does_not_stop_time() {
    let number = |key: &str, default: i32| std::env::var(key).map_or(default, |v| v.parse().unwrap());
    let (n, frame) = (number("CHECK_N", 0), number("CHECK_FRAME_MS", 4) as u64);
    let mut results = Vec::new();
    for (name, command) in [("Zeitraffer 100 J./s", Command::Rate(100.0)), ("Sprung 100.000 J.", Command::Jump(1e5))] {
        for ask in [false, true] {
            let mut world = live(n);
            let Packet::Full { stamp: first, .. } = wait(&mut world, |p| matches!(p, Packet::Full { .. })) else {
                unreachable!()
            };
            world.send(command.clone());
            let (mut fulls, mut year) = (0, first.year);
            let end = Instant::now() + Duration::from_secs(8);
            while Instant::now() < end {
                if ask {
                    world.send(Command::RequestFull);
                }
                while let Some(packet) = world.try_recv() {
                    fulls += u32::from(matches!(packet, Packet::Full { .. }));
                    year = stamp(&packet).map_or(year, |s| s.year);
                }
                std::thread::sleep(Duration::from_millis(frame));
            }
            let years = year - first.year;
            println!("{name}, RequestFull je Bild {ask}: {years:.0} Jahre in 8 s, {fulls} volle Pakete");
            results.push((ask, years));
        }
    }
    assert!(results.iter().all(|(_, years)| *years > 100.0), "{results:?}");
}

/// Verdecktes Fenster: niemand holt ab. Ein Speicherbefehl (Autosave) soll trotzdem wirken.
#[test]
#[ignore = "Befund: bei vollem Ausgang bleibt auch Speichern liegen, bis jemand abholt"]
fn saving_works_while_nobody_reads() {
    let path = scratch("verdeckt").join("welt");
    let mut world = live(64);
    wait(&mut world, |p| matches!(p, Packet::Full { .. }));
    world.send(Command::Rate(100.0));
    // 16 Pakete zu 0,25 s füllen den Ausgang.
    std::thread::sleep(Duration::from_secs(6));
    world.send(Command::Save(path.clone()));
    std::thread::sleep(Duration::from_secs(4));
    let written = path.exists();
    drop(world);
    assert!(path.exists(), "auch das Beenden hat nicht gespeichert");
    assert!(written, "4 s nach dem Befehl nichts geschrieben");
}

/// Beenden mitten im Betrieb: kein Hänger; wie lange?
#[test]
fn dropping_never_hangs() {
    let mut slowest = Duration::ZERO;
    for k in 0..12u64 {
        let mut world = live(64);
        world.send(Command::Rate(300.0));
        world.send(Command::StrokeBegin);
        (0..k * 5).for_each(|_| world.send(Command::Dab(DAB)));
        if k % 2 == 0 {
            world.send(Command::StrokeEnd);
            world.send(Command::Jump(1e7));
        }
        world.send(Command::RequestFull);
        std::thread::sleep(Duration::from_millis(37 * k));
        let start = Instant::now();
        drop(world);
        slowest = slowest.max(start.elapsed());
    }
    println!("längstes Beenden: {slowest:?}");
    assert!(slowest < Duration::from_secs(20));
}

/// Gleiches Gitter, andere Weltgröße: Main.gd lehnt ab (`_world_geometry_mismatch`).
#[test]
#[ignore = "Befund: geprüft wird nur n, nicht die Weltgröße"]
fn a_file_with_another_world_size_is_refused() {
    let dir = scratch("weltgroesse");
    let (good, other) = (dir.join("gut"), dir.join("anders"));
    let mut source = World::with_grid(4711, 64, Some(0.0)).unwrap();
    source.save(&good).unwrap();
    let mut bytes = std::fs::read(&good).unwrap();
    // Weltgröße im binären Plist: 0x23 + 8 Byte big-endian. Prüfsumme danach neu.
    let mut key = vec![0x23];
    key.extend(source.world_size().to_be_bytes());
    let at = bytes.windows(9).position(|w| w == key).expect("Weltgröße im Plist") + 1;
    bytes[at..at + 8].copy_from_slice(&(source.world_size() * 2.0).to_be_bytes());
    let sum =
        bytes[28..].iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01B3));
    bytes[20..28].copy_from_slice(&sum.to_le_bytes());
    std::fs::write(&other, bytes).unwrap();
    let mut world = live(64);
    wait(&mut world, |p| matches!(p, Packet::Full { .. }));
    world.send(Command::Load(other));
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        match world.try_recv() {
            Some(Packet::Error(e)) => return println!("abgelehnt: {e}"),
            Some(Packet::Full { scene, .. }) => {
                panic!("angenommen, Welt jetzt {} statt {}", scene.manifest.world.world_size, source.world_size())
            }
            _ => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    panic!("keine Antwort");
}
