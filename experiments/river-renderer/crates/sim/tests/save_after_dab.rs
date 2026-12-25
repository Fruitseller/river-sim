//! F5 direkt nach dem letzten Hieb und sofort F9, gegen einen Kontrollstand: dieselben Hiebe an der Brücke, ohne
//! Speichern und Laden dazwischen. Alles geht in einem Stoß an den Sim-Thread, wie bei schnellen Fingern.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sim::{Command, Dab, LiveWorld, Packet, Tool, Trigger, WorldSource};
use simbridge::World;

const TOOLS: [Tool; 6] = [Tool::Raise, Tool::Lower, Tool::Smooth, Tool::Flatten, Tool::Roughen, Tool::Pickaxe];

fn wait(live: &mut LiveWorld, what: &str, mut is: impl FnMut(&Packet) -> bool) {
    let end = Instant::now() + Duration::from_secs(120);
    while Instant::now() < end {
        match live.try_recv() {
            Some(Packet::Error(_, e)) => panic!("{what}: {e}"),
            Some(p) if is(&p) => return,
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    panic!("{what} kommt nicht");
}

fn saved(live: &mut LiveWorld, path: &Path) {
    wait(live, &path.display().to_string(), |p| matches!(p, Packet::Saved { path: p, .. } if p == path));
}

fn brush(w: &mut World, d: &Dab) {
    let tool = match d.tool {
        Tool::Raise => simbridge::Tool::Raise,
        Tool::Lower => simbridge::Tool::Lower,
        Tool::Smooth => simbridge::Tool::Smooth,
        Tool::Roughen => simbridge::Tool::Roughen,
        Tool::Flatten => simbridge::Tool::Flatten { target: d.target.into() },
        Tool::Pickaxe => simbridge::Tool::Pickaxe,
    };
    w.brush(tool, d.x.into(), d.z.into(), d.radius.into(), d.strength.into()).unwrap();
}

fn load(n: i32, path: &Path) -> World {
    let mut w = World::with_grid(1, n, Some(0.0)).unwrap();
    w.load(path).unwrap();
    w
}

/// Eine Zeile je Fall, und wie viele nicht passen.
fn check(n: i32, settle: Option<f64>, tools: &[Tool], strikes: u32) -> usize {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("letzter-hieb-{n}-{strikes}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str| -> PathBuf { dir.join(name) };
    let mut live = LiveWorld::with_grid(1337, n, settle);
    let cell = 112.4789 / 719.0_f32;
    let half = if n == 0 { 40.0 } else { 0.35 * n as f32 * cell };
    let mut wrong = 0;
    let mut spot = 1u32;
    for (k, tool) in tools.iter().enumerate() {
        for running in [false, true] {
            for ended in [true, false] {
                let [before, after, again, later] = ["vor", "f5", "nach-f9", "weiter"].map(&file);
                for tries in 0.. {
                    spot = (spot.wrapping_mul(16807) + 1) % 2147483647;
                    let at = |s: u32| (s % 1000) as f32 / 500.0 - 1.0;
                    let (x, z) = (half * at(spot), half * at(spot / 1000));
                    let dabs: Vec<Dab> = (0..strikes)
                        .map(|i| Dab {
                            tool: *tool,
                            x: x + 0.2 * i as f32,
                            z,
                            radius: 6.0 * cell,
                            strength: 1.0,
                            target: 0.3,
                        })
                        .collect();
                    live.send(Command::Rate(if running { 60.0 } else { 0.0 }));
                    if running {
                        // Erst wenn das Jahr weitergeht, läuft die Zeit. Eine feste Pause wäre auf einem langsamen
                        // Rechner zu kurz, und der Fall prüfte still dasselbe wie der in der Pause.
                        let mut from = None;
                        wait(&mut live, "der Zeitraffer", |p| match p {
                            Packet::Fast { stamp, .. } => stamp.year > *from.get_or_insert(stamp.year),
                            _ => false,
                        });
                    } else {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    while live.try_recv().is_some() {}
                    live.send(Command::Save(before.clone()));
                    live.send(Command::StrokeBegin);
                    dabs.iter().for_each(|d| live.send(Command::Dab(*d)));
                    if ended {
                        live.send(Command::StrokeEnd);
                    }
                    live.send(Command::Save(after.clone()));
                    // Das Spiel beendet den Strich, hält an und lädt.
                    live.send(Command::StrokeEnd);
                    live.send(Command::Rate(0.0));
                    live.send(Command::Load(after.clone()));
                    live.send(Command::Save(again.clone()));
                    // Kürzer als 500 Jahre: Ein langer Sprung hätte am Ende einen Schritt mehr als die Kontrolle.
                    live.send(Command::Jump(400.0));
                    saved(&mut live, &again);
                    wait(&mut live, "das Ende des Sprungs", |p| {
                        matches!(p, Packet::Fast { trigger: Trigger::JumpEnd, .. })
                    });
                    live.send(Command::Save(later.clone()));
                    saved(&mut live, &later);

                    let mut control = load(n, &before);
                    let [f5, f9] = [&after, &again].map(|p| load(n, p));
                    if control.year() != f5.year() && tries < 5 {
                        // Ein Takt rutschte in den Stoß: kein Vergleich, noch einmal.
                        continue;
                    }
                    let untouched = control.fingerprint().unwrap();
                    dabs.iter().for_each(|d| brush(&mut control, d));
                    control.recompute_flow().unwrap();
                    let print = |w: &World| w.fingerprint().unwrap();
                    let (kept, back) = (print(&control) == print(&f5), print(&f5) == print(&f9));
                    let shaped = print(&control) != untouched;
                    // Ein Hieb mehr fiele auf.
                    let mut more = load(n, &before);
                    dabs.iter().chain(dabs.last()).for_each(|d| brush(&mut more, d));
                    more.recompute_flow().unwrap();
                    let counted = print(&more) != print(&f9);
                    control.step(400.0).unwrap();
                    let onward = print(&control) == print(&load(n, &later));
                    let ok = shaped && kept && back && onward && counted;
                    wrong += usize::from(!ok);
                    println!(
                        "H\t{n}\t{k} {tool:?}\t{}\t{}\tHiebe wirken {shaped}\tF5 = Kontrolle {kept}\tF9 = F5 {back}\t400 Jahre weiter gleich {onward}\teiner mehr fiele auf {counted}\tHiebe {strikes}",
                        if running { "Zeitraffer" } else { "Pause" },
                        if ended { "losgelassen" } else { "Taste noch gedrückt" }
                    );
                    break;
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    wrong
}

#[test]
fn the_last_dab_survives_saving_and_loading() {
    assert_eq!(check(128, Some(400.0), &TOOLS, 12), 0);
}

#[test]
fn a_single_dab_stays_single_after_saving_and_loading() {
    assert_eq!(check(128, Some(400.0), &TOOLS, 1), 0);
}

#[test]
#[ignore = "zwei Minuten"]
fn the_last_dab_survives_in_the_full_world() {
    assert_eq!(check(0, None, &[Tool::Raise, Tool::Pickaxe], 1), 0);
}
