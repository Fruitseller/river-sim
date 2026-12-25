//! Der Sim-Thread mit der echten Simulation: gleich der Brücke, gleich der Datei.
//! Kleine Welt (n = 128) bei der Zellgröße der Produktion, nur der Vergleich mit
//! `simexport` fährt das volle Gitter.

use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::time::{Duration, Instant};

use sim::{Command, Dab, Failed, LiveWorld, Packet, Tool, Trigger, WorldSource};
use simbridge::World;

const SEED: u32 = 1337;

fn small() -> LiveWorld {
    LiveWorld::with_grid(SEED, 128, Some(400.0))
}

fn next(world: &mut LiveWorld) -> Packet {
    let end = Instant::now() + Duration::from_secs(300);
    while Instant::now() < end {
        match world.try_recv() {
            Some(Packet::Error(_, error)) => panic!("{error}"),
            Some(packet) => return packet,
            None => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    panic!("kein Paket");
}

/// Wartet das nächste volle Paket ab.
fn full(world: &mut LiveWorld) -> (sim::Stamp, scene::Scene) {
    loop {
        if let Packet::Full { stamp, scene, .. } = next(world) {
            return (stamp, scene);
        }
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Sprung, Strich, Sprung über den Thread ergeben dieselbe Welt wie dieselben Aufrufe
/// direkt an der Brücke.
#[test]
fn thread_equals_the_bridge() {
    let dab = Dab { tool: Tool::Raise, x: 1.0, z: -2.0, radius: 1.5, strength: 0.7, target: 0.0 };
    let path = scratch("thread").join("welt.rsworld");
    let mut live = small();
    assert_eq!(full(&mut live).0.world, 1);
    let jump = |live: &mut LiveWorld, years: f64| {
        live.send(Command::Jump(years));
        while !matches!(next(live), Packet::Fast { trigger: Trigger::JumpEnd, .. }) {}
    };
    jump(&mut live, 300.0);
    live.send(Command::StrokeBegin);
    live.send(Command::Dab(dab));
    live.send(Command::StrokeEnd);
    while !matches!(next(&mut live), Packet::Fast { trigger: Trigger::Settled, .. }) {}
    jump(&mut live, 100.0);
    live.send(Command::Save(path.clone()));
    let Packet::Saved { bytes, .. } = next(&mut live) else { panic!("nicht gespeichert") };
    assert_eq!(bytes as u64, std::fs::metadata(&path).unwrap().len());

    let mut direct = World::with_grid(SEED, 128, Some(400.0)).unwrap();
    direct.recompute_flow().unwrap(); // wie `LiveWorld` nach dem Erzeugen
    direct.step(300.0).unwrap();
    direct.brush(simbridge::Tool::Raise, 1.0, -2.0, 1.5, f64::from(0.7f32)).unwrap();
    direct.recompute_flow().unwrap();
    direct.step(100.0).unwrap();
    let mut saved = World::with_grid(1, 64, Some(0.0)).unwrap();
    saved.load(&path).unwrap();
    assert_eq!(saved.fingerprint().unwrap(), direct.fingerprint().unwrap());
}

/// Der Prozess endet mitten in der Erzeugung (rund 18 s) sofort und sauber. Nur ein
/// eigener Prozess zeigt das: er ruft diesen Test mit gesetzter Variablen noch einmal.
#[test]
fn quitting_during_generation_is_immediate() {
    const CHILD: &str = "SIM_TEST_QUIT";
    if std::env::var_os(CHILD).is_some() {
        let world = LiveWorld::start(SEED);
        std::thread::sleep(Duration::from_millis(500));
        drop(world);
        return;
    }
    for _ in 0..5 {
        let start = Instant::now();
        let status = Process::new(std::env::current_exe().unwrap())
            .args(["--exact", "quitting_during_generation_is_immediate"])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    }
}

/// `sim_meander_born` im vollen Paket: frische Welt ganz ausgewachsen (−∞), nach einer
/// Kopplung tragen die eingesetzten Knoten ihr Jahr.
#[test]
fn full_packets_carry_the_birth_years_of_new_arms() {
    let mut live = small();
    let born = |scene: &scene::Scene| {
        let born = scene.buffers["sim_meander_born"].f32s().unwrap();
        assert_eq!(born.len(), scene.buffers["sim_meander_cell"].rows());
        born
    };
    assert!(born(&full(&mut live).1).iter().all(|b| *b == f32::NEG_INFINITY));
    // Zwei Stücke, die Kopplung läuft im zweiten ab Jahr 2000.
    live.send(Command::Jump(2100.0));
    while !matches!(next(&mut live), Packet::Fast { trigger: Trigger::JumpEnd, .. }) {}
    live.send(Command::RequestFull);
    let born = born(&full(&mut live).1);
    assert!(born.contains(&2000.0), "keine neuen Arme");
    assert!(born.iter().all(|b| [f32::NEG_INFINITY, 0.0, 2000.0].contains(b)));
}

/// Ein Graben aus einem See den Abfluss hinab: das `Fast` am Strichende trägt den
/// gesunkenen Spiegel und den neuen Fließweg, bitgleich dem vollen Paket danach und mit
/// demselben Stempel.
#[test]
fn the_end_of_a_stroke_carries_the_new_water_level() {
    let mut live = small();
    let before = full(&mut live).1;
    let at = &before.manifest.world;
    let (old_h, old_filled) = (before.buffers["heights"].f32s().unwrap(), before.buffers["filled"].f32s().unwrap());
    let depth = |k: usize| if old_filled[k] > at.sea_level + 0.01 { old_filled[k] - old_h[k] } else { 0.0 };
    let lake = (0..old_h.len()).max_by(|a, b| depth(*a).total_cmp(&depth(*b))).unwrap();
    assert!(depth(lake) > 0.01, "kein See in der Testwelt");

    let receiver = before.buffers["sim_receiver"].bytes.as_chunks::<4>().0;
    let trench = std::iter::successors(Some(lake), |k| usize::try_from(i32::from_le_bytes(receiver[*k])).ok());
    live.send(Command::StrokeBegin);
    for k in trench.take_while(|k| old_filled[*k] > at.sea_level) {
        let world = |cell: usize, origin: f32| origin + cell as f32 * at.cell;
        let (x, z) = (world(k % at.n, at.grid_origin[0]), world(k / at.n, at.grid_origin[1]));
        let target = old_h[lake];
        live.send(Command::Dab(Dab { tool: Tool::Flatten, x, z, radius: 2.0 * at.cell, strength: 50.0, target }));
    }
    live.send(Command::StrokeEnd);
    live.send(Command::RequestFull);
    let (stamp, filled, fields) = loop {
        match next(&mut live) {
            Packet::Fast { stamp, trigger: Trigger::Settled, filled, fields, .. } => {
                break (stamp, filled.expect("Spiegel"), fields);
            }
            Packet::Fast { filled, fields, .. } => {
                assert!(filled.is_none() && fields.is_empty(), "Wasser im Strich")
            }
            other => panic!("{other:?}"),
        }
    };
    let (after, scene) = full(&mut live);
    assert_eq!(stamp, after);
    let bytes: Vec<u8> = filled.iter().flat_map(|v| v.to_le_bytes()).collect();
    assert!(bytes == scene.buffers["filled"].bytes, "Spiegel weicht vom vollen Paket ab");
    assert_eq!(fields.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["sim_receiver", "sim_area"]);
    for field in &fields {
        assert!(*field == scene.buffers[&field.name], "{} weicht vom vollen Paket ab", field.name);
        assert!(*field != before.buffers[&field.name], "{} ist alt", field.name);
    }
    assert!(filled[lake] < old_filled[lake] - 0.5 * depth(lake), "{} → {}", old_filled[lake], filled[lake]);
}

/// Land um den höchsten Punkt, der nicht am Rand liegt und kein Eis trägt: Platz der Zelle
/// und ihr Ort in Welteinheiten.
fn dry_ground(scene: &scene::Scene) -> (usize, f32, f32) {
    let w = &scene.manifest.world;
    let field = |name: &str| scene.buffers[name].f32s().unwrap();
    let (h, ice) = (field("heights"), field("sim_ice"));
    let inside = |k: &usize| (12..w.n - 12).contains(&(k % w.n)) && (12..w.n - 12).contains(&(k / w.n));
    let free = |k: &usize| ice.get(*k).is_none_or(|i| *i <= 0.0);
    let k = (0..h.len()).filter(inside).filter(free).max_by(|a, b| h[*a].total_cmp(&h[*b])).unwrap();
    (k, w.grid_origin[0] + (k % w.n) as f32 * w.cell, w.grid_origin[1] + (k / w.n) as f32 * w.cell)
}

/// Alle sechs Werkzeuge ändern über Befehl, Thread, Brücke und `BrushTool` das echte Gelände so,
/// wie sie heißen, und nur dort, wo der Pinsel war.
#[test]
fn every_tool_shapes_the_real_world() {
    let mut live = small();
    let scene = full(&mut live).1;
    let w = &scene.manifest.world;
    let (peak, x, z) = dry_ground(&scene);
    let mut before = scene.buffers["heights"].f32s().unwrap().to_vec();
    let radius = 6.0 * w.cell;
    let off = |k: usize| {
        let d = |a: usize, b: usize| a as f32 - b as f32;
        d(k % w.n, peak % w.n).hypot(d(k / w.n, peak / w.n))
    };
    // Rauheit: mittlere Abweichung vom Mittel der vier Nachbarn, im Kern des Pinsels.
    let rough = |h: &[f32]| {
        let core: Vec<usize> = (0..h.len()).filter(|k| off(*k) < 4.0).collect();
        let bend = |k: &usize| (h[*k] - 0.25 * (h[k - 1] + h[k + 1] + h[k - w.n] + h[k + w.n])).abs();
        core.iter().map(bend).sum::<f32>() / core.len() as f32
    };
    let target = before[peak] - 0.03;
    for tool in [Tool::Raise, Tool::Lower, Tool::Roughen, Tool::Smooth, Tool::Flatten, Tool::Pickaxe] {
        live.send(Command::StrokeBegin);
        for _ in 0..if tool == Tool::Pickaxe { 1 } else { 12 } {
            live.send(Command::Dab(Dab { tool, x, z, radius, strength: 1.5, target }));
        }
        live.send(Command::StrokeEnd);
        let after = loop {
            if let Packet::Fast { trigger: Trigger::Settled, heights, .. } = next(&mut live) {
                break heights;
            }
        };
        let change = after[peak] - before[peak];
        let far = (0..after.len()).filter(|k| off(*k) > 6.01).all(|k| after[k] == before[k]);
        assert!(far, "{tool:?} wirkt neben dem Pinsel");
        let ok = match tool {
            Tool::Raise => (change - 12.0 * 0.009).abs() < 1e-3,
            Tool::Lower => (change + 12.0 * 0.009).abs() < 1e-3,
            Tool::Roughen => rough(&after) > rough(&before),
            Tool::Smooth => rough(&after) < 0.7 * rough(&before),
            Tool::Flatten => (after[peak] - target).abs() < 0.05 * (before[peak] - target).abs(),
            // Schmal, gleich wie groß der Radius ist.
            Tool::Pickaxe => {
                let narrow = (0..after.len()).filter(|k| off(*k) > 3.01).all(|k| after[k] == before[k]);
                (change + 0.03).abs() < 1e-3 && narrow
            }
        };
        assert!(ok, "{tool:?}: {change:+.4}, Rauheit {:.5} → {:.5}", rough(&before), rough(&after));
        before = after.to_vec();
    }
}

/// Malen im laufenden Zeitraffer der echten Simulation: Die Jahre laufen im Tempo weiter, kein
/// Stand springt zurück, und was der Pinsel hebt, ist gleich im nächsten Paket.
#[test]
fn the_real_timelapse_flows_through_a_stroke() {
    let mut live = small();
    let scene = full(&mut live).1;
    let (peak, x, z) = dry_ground(&scene);
    let radius = 6.0 * scene.manifest.world.cell;
    let start = scene.buffers["heights"].f32s().unwrap()[peak];
    let mut height = start;
    for rate in [30.0, 60.0] {
        live.send(Command::Rate(rate));
        let mut last = loop {
            if let Packet::Fast { stamp, trigger: Trigger::Timelapse, heights, .. } = next(&mut live) {
                break (stamp, heights[peak]);
            }
        };
        let (first, begun) = (last, Instant::now());
        let (mut ticks, mut hits) = (0, 0);
        live.send(Command::StrokeBegin);
        while ticks < 9 || hits < 9 {
            assert!(begun.elapsed() < Duration::from_secs(30), "{ticks} Schritte, {hits} Hiebe");
            live.send(Command::Dab(Dab { tool: Tool::Raise, x, z, radius, strength: 0.2, target: 0.0 }));
            std::thread::sleep(Duration::from_millis(16));
            while let Some(packet) = live.try_recv() {
                let Packet::Fast { stamp, trigger, heights, .. } = packet else { panic!("{packet:?}") };
                assert!(stamp.year >= last.0.year && stamp.state > last.0.state, "Rücksprung bei {rate}");
                match trigger {
                    Trigger::Timelapse => ticks += 1,
                    Trigger::Stroke => {
                        hits += 1;
                        assert!(heights[peak] > last.1, "der Hieb fehlt im Paket");
                    }
                    other => panic!("{other:?}"),
                }
                last = (stamp, heights[peak]);
            }
        }
        let ended = Instant::now();
        live.send(Command::StrokeEnd);
        let settled = |p: &Packet| matches!(p, Packet::Fast { trigger: Trigger::Settled, .. });
        while !settled(&next(&mut live)) {}
        let Packet::Fast { stamp, trigger: Trigger::Timelapse, .. } = next(&mut live) else { panic!("kein Takt") };
        // Dieser Schritt begann nach dem Strichende, der erste vor seiner Ankunft: Weniger Jahre
        // heißt, der Strich hat Zeit gekostet, gleich wie langsam der Rechner ist.
        let (years, least) = (stamp.year - first.0.year, rate * (ended - begun).as_secs_f64());
        assert!(years >= least, "{years} statt {least} Jahre bei {rate}");
        assert!(last.1 > first.1 + 0.05, "{} → {}", first.1, last.1);
        // Hält auch an: Kein Schritt im alten Tempo zählt in der nächsten Runde.
        height = live_height(&mut live, peak);
    }
    assert!(height > start + 0.1);
}

fn live_height(live: &mut LiveWorld, cell: usize) -> f32 {
    live.send(Command::Rate(0.0));
    live.send(Command::RequestFull);
    full(live).1.buffers["heights"].f32s().unwrap()[cell]
}

/// Laden bringt die Welt samt Seed und Jahr zurück; ein anderes Gitter wird abgelehnt.
#[test]
fn loading_makes_a_new_world_or_an_error() {
    let dir = scratch("laden");
    let (good, other) = (dir.join("gut.rsworld"), dir.join("anders.rsworld"));
    World::with_grid(4711, 64, Some(0.0)).unwrap().save(&other).unwrap();
    let mut live = small();
    let (first, before) = full(&mut live);
    live.send(Command::Save(good.clone()));
    live.send(Command::Generate { seed: 99 });
    let (stamp, scene) = full(&mut live);
    assert_eq!((stamp.world, scene.manifest.world.seed), (2, 99));
    assert_ne!(scene.buffers["heights"], before.buffers["heights"]);
    live.send(Command::Load(good));
    let (stamp, scene) = full(&mut live);
    assert_eq!((stamp.world, stamp.year, scene.manifest.world.seed), (3, first.year, SEED.into()));
    assert_eq!(scene.buffers["heights"], before.buffers["heights"]);

    live.send(Command::Load(other));
    let error = loop {
        match live.try_recv() {
            Some(Packet::Error(Failed::World, error)) => break error,
            Some(_) => panic!("anderes Gitter angenommen"),
            None => std::thread::yield_now(),
        }
    };
    assert!(error.contains("64×64"), "{error}");
    live.send(Command::RequestFull);
    let (after, same) = full(&mut live);
    assert_eq!((after.world, &same.buffers["heights"]), (3, &scene.buffers["heights"]));
}

/// Ein Zeitsprung mitten im Werkzeugzug, wie ihn das Spiel schickt: Der Hieb steht genau einmal in der Sicherung davor.
/// Was die gehaltene Maus noch nachschickt, formt weder die Zukunft noch die Welt nach dem Zurückspringen.
#[test]
fn a_jump_in_a_drag_keeps_the_stroke_once() {
    let backup = scratch("zug").join("zurueck-a.rsworld");
    let dab = Command::Dab(Dab { tool: Tool::Raise, x: 1.0, z: -2.0, radius: 1.5, strength: 0.7, target: 0.0 });
    let run = |stray: &[Command]| {
        let mut live = small();
        full(&mut live);
        let drag = [Command::StrokeBegin, dab.clone(), dab.clone(), Command::StrokeEnd];
        drag.into_iter().for_each(|c| live.send(c));
        live.send(Command::Save(backup.clone()));
        live.send(Command::Jump(300.0));
        stray.iter().for_each(|c| live.send(c.clone()));
        let mut before = None;
        let after = loop {
            match next(&mut live) {
                // Das Letzte vor der Sicherung ist der Boden mit dem ganzen Zug.
                Packet::Fast { trigger: Trigger::Settled, heights, .. } => before = Some(heights),
                Packet::Fast { trigger: Trigger::JumpEnd, heights, .. } => break heights,
                _ => {}
            }
        };
        stray.iter().for_each(|c| live.send(c.clone()));
        live.send(Command::Load(backup.clone()));
        stray.iter().for_each(|c| live.send(c.clone()));
        let back = full(&mut live).1.buffer("heights").unwrap().f32s().unwrap();
        (before.expect("der Zug endet mit einem Paket"), after, back)
    };
    let clean = run(&[]);
    assert!(clean.0 != clean.1 && clean.0[..] == clean.2[..], "die Sicherung ist nicht der Boden vor dem Sprung");
    let held = run(&[dab.clone(), Command::StrokeEnd]);
    assert!(held == clean, "die gehaltene Maus hat geformt");
}

/// Hin und zurück über zwei Dateien, wie es das Spiel macht: Jede Welt wird geschrieben, bevor die andere kommt, und
/// steht bei jeder Rückkehr bitgleich da, samt allen Feldern der Simulation. Fehlt die Datei, ist sie beschädigt oder
/// lässt sich keine schreiben, bleibt die Welt, wie sie ist.
#[test]
fn two_files_lead_there_and_back() {
    let dir = scratch("zurueck");
    let files = [dir.join("a.rsworld"), dir.join("b.rsworld")];
    let build = |live: &mut LiveWorld, x: f32| {
        live.send(Command::StrokeBegin);
        live.send(Command::Dab(Dab { tool: Tool::Raise, x, z: -2.0, radius: 1.5, strength: 0.7, target: 0.0 }));
        live.send(Command::StrokeEnd);
    };
    let look = |live: &mut LiveWorld| {
        live.send(Command::RequestFull);
        let (stamp, scene) = full(live);
        let fields = scene.buffers.into_iter().filter(|(name, _)| name == "heights" || name.starts_with("sim_"));
        (stamp.year, fields.map(|(name, b)| (name, b.bytes)).collect::<Vec<_>>())
    };
    let mut live = small();
    full(&mut live);
    build(&mut live, 1.0);
    let before = look(&mut live);
    live.send(Command::Save(files[0].clone()));
    live.send(Command::Jump(300.0));
    // Auch was nach dem Sprung gebaut ist, gehört zur Welt.
    while !matches!(next(&mut live), Packet::Fast { trigger: Trigger::JumpEnd, .. }) {}
    build(&mut live, 3.0);
    let after = look(&mut live);
    assert!(before.1.len() > 20 && before != after, "die Welten sind gleich, der Test sieht nichts");

    for k in 0..4 {
        let (to, other) = (&files[1 - k % 2], &files[k % 2]);
        live.send(Command::Save(to.clone()));
        while !matches!(next(&mut live), Packet::Saved { .. }) {}
        live.send(Command::Load(other.clone()));
        full(&mut live);
        let expected = if k % 2 == 0 { &before } else { &after };
        assert!(look(&mut live) == *expected, "Rückkehr {k} bringt eine andere Welt");
    }

    let mut broken = std::fs::read(&files[0]).unwrap();
    let middle = broken.len() / 2;
    broken[middle] ^= 1;
    std::fs::write(&files[0], broken).unwrap();
    std::fs::remove_file(&files[1]).unwrap();
    let no_folder = files[0].join("c.rsworld");
    for (command, what) in [
        (Command::Load(files[0].clone()), Failed::World),
        (Command::Load(files[1].clone()), Failed::World),
        (Command::Save(no_folder), Failed::Save),
    ] {
        live.send(command.clone());
        let failed = loop {
            match live.try_recv() {
                Some(Packet::Error(failed, _)) => break failed,
                Some(packet) => assert!(!matches!(packet, Packet::Saved { .. } | Packet::Full { .. }), "{command:?}"),
                None => std::thread::yield_now(),
            }
        };
        assert_eq!(failed, what, "{command:?}");
        assert!(look(&mut live) == after, "{command:?}: die Welt ist nicht mehr dieselbe");
    }
}

/// Start mit Spielstand: Schon die erste Welt ist die der Datei, samt Gitter. Eine
/// Datei, die nicht lädt, gibt gar keine Welt.
#[test]
fn a_saved_world_is_the_first_one_or_none() {
    let path = scratch("start").join("welt.rsworld");
    let mut saved = World::with_grid(4711, 64, Some(200.0)).unwrap();
    saved.save(&path).unwrap();
    let mut live = LiveWorld::load(&path).unwrap();
    let Packet::Full { stamp, scene, .. } = next(&mut live) else { panic!("das erste Paket ist kein volles") };
    assert_eq!((stamp.world, stamp.year), (1, saved.year()));
    assert_eq!((scene.manifest.world.seed, scene.manifest.world.n), (4711, 64));
    saved.prepare_frame().unwrap();
    assert_eq!(scene.buffer("heights").unwrap().f32s().unwrap()[..], saved.field::<f32>("heights").unwrap()[..]);

    let mut broken = std::fs::read(&path).unwrap();
    let middle = broken.len() / 2;
    broken[middle] ^= 1;
    std::fs::write(&path, broken).unwrap();
    assert!(LiveWorld::load(&path).err().unwrap().contains("Prüfsumme"));
    assert!(LiveWorld::load(&path.with_file_name("fehlt.rsworld")).is_err());
}

/// Die Welt zu Seed 1337 (Produktionsgitter samt Einlauf) über den Sim-Thread und über
/// Spielstand und `simexport`: jedes Sim-Feld gleich in Bytes, dtype, Form und Quelle,
/// ebenso die Weltbeschreibung. Die Szene genügt dem Gerinne und der Aue.
#[test]
fn full_scene_equals_the_file() {
    let dir = scratch("datei");
    let path = dir.join("welt.rsworld");
    let mut live = LiveWorld::start(SEED);
    let (stamp, scene) = full(&mut live);
    live.send(Command::Save(path.clone()));
    assert!(matches!(next(&mut live), Packet::Saved { .. }));
    drop(live);

    simexport(&path, &dir);
    let text = std::fs::read_to_string(dir.join("manifest.json")).unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&text).unwrap();
    let own = serde_json::to_value(&scene.manifest).unwrap();
    for (key, value) in own["world"].as_object().unwrap() {
        let file = &manifest["world"][key];
        // Die Höhengrenzen schreibt `simexport` nicht.
        assert!(file.is_null() && key.starts_with("height_") || near(value, file), "world.{key}: {value} ≠ {file}");
    }
    assert_eq!(stamp.year, scene.manifest.world.year);

    let mut sim_fields = 0;
    for (name, buffer) in &scene.buffers {
        if !name.starts_with("sim_") {
            assert_eq!(buffer.source, "frame", "{name}");
            continue;
        }
        let entry = &manifest["buffers"][name];
        let file = std::fs::read(dir.join(entry["file"].as_str().unwrap())).unwrap();
        assert!(buffer.bytes == file, "{name} weicht ab");
        assert_eq!((buffer.dtype.name(), buffer.source.as_str()), (entry["dtype"].as_str().unwrap(), "sim"), "{name}");
        assert_eq!(serde_json::to_value(&buffer.shape).unwrap(), entry["shape"], "{name}");
        sim_fields += 1;
    }
    assert_eq!(sim_fields, 22);
    // Höhe und Seespiegel des Frames sind Sim-Felder unter anderem Namen.
    for (frame, sim) in [("heights", "sim_h"), ("filled", "sim_waterLevel")] {
        assert!(
            scene.buffers[frame].bytes == std::fs::read(dir.join(format!("buffers/{sim}.bin"))).unwrap(),
            "{frame}"
        );
    }

    let params = scene::channel::Params { res: 1024, ..Default::default() };
    let (water, aue) = scene::channel::fields_with_floodplain(&scene, &params, &mut Default::default()).unwrap();
    assert!(!water.sim.is_empty() && !aue.info.lobes.is_empty());
}

/// Gleich bis auf die Verengung auf f32.
fn near(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    match (a.as_array(), b.as_array()) {
        (Some(a), Some(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| near(a, b)),
        _ => a == b || matches!((a.as_f64(), b.as_f64()), (Some(a), Some(b)) if a as f32 == b as f32),
    }
}

fn simexport(world: &Path, dir: &Path) {
    let Some(program) = option_env!("SIMBRIDGE_SWIFT") else {
        panic!("dieser Test baut simexport und braucht Swift");
    };
    let run = |command: &mut Process| {
        let out = command.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let swift = |last: &[&str]| {
        let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../simexport");
        let mut command = Process::new(program);
        command.env("LD_LIBRARY_PATH", option_env!("SIMBRIDGE_SWIFT_LIBS").unwrap_or_default());
        run(command.args(["build", "-c", "release", "--package-path"]).arg(package).args(last))
    };
    swift(&["--product", "simexport"]);
    let bin = swift(&["--show-bin-path"]);
    run(Process::new(Path::new(bin.trim()).join("simexport")).arg(world).arg(dir));
}
