//! Verhalten der Brücke, headless. Kleine Welten (n = 128) bei der Zellgröße
//! der Produktion; nur der Vergleich mit `simexport` fährt das volle Gitter.

use simbridge::{Tool, World, fields, height_scale, saved_grid_size};
use std::path::{Path, PathBuf};
use std::process::Command;

const SEED: u32 = 1337;

fn small() -> World {
    World::with_grid(SEED, 128, Some(400.0)).unwrap()
}

/// Eigener leerer Ordner je Test unter `target/`.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn same_seed_same_fingerprint() {
    let run = |seed| {
        let mut world = World::with_grid(seed, 128, Some(400.0)).unwrap();
        world.step(200.0).unwrap();
        world.fingerprint().unwrap()
    };
    let first = run(SEED);
    assert_eq!(first, run(SEED));
    assert_ne!(first, run(SEED + 1));

    let mut world = small();
    world.generate(SEED, Some(400.0)).unwrap();
    world.step(200.0).unwrap();
    assert_eq!(first, world.fingerprint().unwrap(), "generate im selben Handle weicht vom frischen ab");
}

#[test]
fn background_step_equals_synchronous_step() {
    let (mut sync, mut background) = (small(), small());
    for years in [100.0, 37.5, 400.0] {
        sync.step(years).unwrap();
        background.begin_step(years).unwrap();
        background.finish_step().unwrap();
        assert_eq!(sync.year(), background.year());
        assert_eq!(sync.fingerprint().unwrap(), background.fingerprint().unwrap());
    }
    sync.prepare_frame().unwrap();
    background.prepare_frame().unwrap();
    for field in fields() {
        assert!(sync.field_bytes(field.name).unwrap() == background.field_bytes(field.name).unwrap(), "{}", field.name);
    }
}

#[test]
fn step_ready_does_not_block() {
    let mut world = small();
    assert!(!world.step_ready() && !world.step_in_flight());
    let before = world.year();
    world.begin_step(2000.0).unwrap();
    // Blockierte die Abfrage, käme sie erst mit `true` zurück.
    assert!(!world.step_ready(), "step_ready hat den Schritt abgewartet");
    assert!(world.step_in_flight());
    while !world.step_ready() {
        std::thread::yield_now();
    }
    let error = world.begin_step(1.0).unwrap_err();
    assert!(error.to_string().contains("unterwegs"), "{error}");
    world.finish_step().unwrap();
    assert!(!world.step_in_flight());
    assert_eq!(world.year(), before + 2000.0);
    assert!(world.finish_step().is_err(), "zweimal abgeholt");
}

#[test]
fn reading_and_dropping_wait_for_the_running_step() {
    let mut world = small();
    let before = world.year();
    world.begin_step(500.0).unwrap();
    assert_eq!(world.year(), before + 500.0);
    world.finish_step().unwrap();
    world.begin_step(500.0).unwrap();
    drop(world);
}

#[test]
fn every_tool_changes_heights_inside_the_radius_only() {
    let mut world = small();
    let n = world.grid_size();
    let (cell, half) = (world.cell_size(), world.world_size() / 2.0);
    let start = world.field::<f32>("sim_h").unwrap();
    let ice = world.field::<f32>("sim_ice").unwrap();
    // Höchste eisfreie Zelle mit Abstand zum Rand: dort ist Relief zum Glätten,
    // und unter Eis bliebe der Pinsel ohne Wirkung.
    let k = (0..n * n)
        .filter(|k| (20..n - 20).contains(&(k % n)) && (20..n - 20).contains(&(k / n)) && ice[*k] == 0.0)
        .max_by(|a, b| start[*a].total_cmp(&start[*b]))
        .unwrap();
    let position = |k: usize| ((k % n) as f64 * cell - half, (k / n) as f64 * cell - half);
    let (x, z) = position(k);
    let target = f64::from(start[k]) - 0.05;

    for tool in [Tool::Raise, Tool::Lower, Tool::Smooth, Tool::Flatten { target }, Tool::Roughen, Tool::Pickaxe] {
        let radius = 8.0 * cell;
        let before = world.field::<f32>("sim_h").unwrap();
        world.brush(tool, x, z, radius, 1.0).unwrap();
        let after = world.field::<f32>("sim_h").unwrap();
        let reach = if tool == Tool::Pickaxe { 3.0 * cell } else { radius };
        let mut changed = 0;
        for k in (0..n * n).filter(|k| before[*k] != after[*k]) {
            let (cx, cz) = position(k);
            let distance = (cx - x).hypot(cz - z);
            assert!(distance <= reach + 1e-9, "{tool:?} ändert Zelle {k} in {distance}, Reichweite {reach}");
            match tool {
                Tool::Raise => assert!(after[k] > before[k], "{tool:?}"),
                Tool::Lower | Tool::Pickaxe => assert!(after[k] < before[k], "{tool:?}"),
                _ => {}
            }
            changed += 1;
        }
        assert!(changed > 9, "{tool:?} ändert nur {changed} Zellen");
    }

    let before = world.fingerprint().unwrap();
    world.recompute_flow().unwrap();
    assert_ne!(before, world.fingerprint().unwrap(), "Nachzug ohne Wirkung");
}

#[test]
fn save_and_load_keep_the_fingerprint() {
    let path = scratch("save-load").join("welt.rsworld");
    let mut world = small();
    world.step(150.0).unwrap();
    let bytes = world.save(&path).unwrap();
    assert_eq!(bytes as u64, std::fs::metadata(&path).unwrap().len());

    assert_eq!(saved_grid_size(&path).unwrap(), 128);
    let mut other = World::with_grid(4711, 64, Some(0.0)).unwrap();
    other.load(&path).unwrap();
    assert_eq!((other.grid_size(), other.seed()), (128, SEED));
    assert_eq!(other.fingerprint().unwrap(), world.fingerprint().unwrap());
    world.step(100.0).unwrap();
    other.step(100.0).unwrap();
    assert_eq!(other.fingerprint().unwrap(), world.fingerprint().unwrap(), "läuft nach dem Laden anders weiter");

    let before = other.fingerprint().unwrap();
    let error = other.load(Path::new("/gibt/es/nicht.rsworld")).unwrap_err();
    assert!(error.to_string().contains("nicht lesbar"), "{error}");
    assert_eq!(other.fingerprint().unwrap(), before, "gescheitertes Laden hat die Welt verändert");
}

#[test]
fn invalid_arguments_are_errors_with_a_message() {
    assert!(World::with_grid(1, 7, None).err().unwrap().to_string().contains("n = 7"));
    assert!(World::with_grid(1, 64, Some(f64::NAN)).is_err());
    let mut world = World::with_grid(1, 64, Some(0.0)).unwrap();
    for years in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(world.step(years).is_err() && world.begin_step(years).is_err(), "{years}");
    }
    assert!(world.brush(Tool::Raise, 0.0, 0.0, 0.0, 1.0).is_err());
    assert!(world.brush(Tool::Raise, f64::NAN, 0.0, 1.0, 1.0).is_err());
    assert!(world.field::<f32>("sim_nix").is_err());
    assert!(world.field::<u8>("sim_h").is_err());
}

/// Frame-Felder gibt es nur zum Stand, aus dem sie gerechnet sind.
#[test]
fn frame_fields_belong_to_one_state() {
    let mut world = small();
    let read = |world: &World| world.field::<f32>("heights");
    assert!(read(&world).unwrap_err().to_string().contains("prepare_frame"));
    let changes: [fn(&mut World); 4] = [
        |w| w.step(50.0).unwrap(),
        |w| {
            w.begin_step(50.0).unwrap();
            w.finish_step().unwrap();
        },
        |w| w.brush(Tool::Raise, 0.0, 0.0, 2.0, 1.0).unwrap(),
        |w| w.recompute_flow().unwrap(),
    ];
    for change in changes {
        world.prepare_frame().unwrap();
        assert_eq!(read(&world).unwrap(), world.field::<f32>("sim_h").unwrap());
        assert_eq!(world.field::<f32>("filled").unwrap(), world.field::<f32>("sim_waterLevel").unwrap());
        change(&mut world);
        assert!(read(&world).is_err(), "Frame hat eine Änderung überlebt");
    }
    // Overlays kommen auch beim zweiten Mal sofort (keine 0,3-s-Drossel).
    world.prepare_frame().unwrap();
    let cells = world.grid_size().pow(2);
    for (name, bytes) in [("water", 4), ("color", 4), ("surface", 4), ("cover", 4), ("flow", 1), ("forest", 1)] {
        assert_eq!(world.field::<u8>(name).unwrap().len(), cells * bytes, "{name}");
    }
    assert_eq!(world.field::<f32>("bands").unwrap().len(), 8);
}

/// Die Felder der laufenden Welt gegen die Puffer, die `simexport` aus ihrem
/// Spielstand schreibt: Seed 1337, Produktionsgitter und -einlauf plus 200
/// Jahre. `simexport` läuft selbst nicht ein, es liest nur die Datei; der
/// Weltstand ist also derselbe.
///
/// Die eine Ausnahme ist `sim_meander_born`: das Geburtsjahr steht nicht im
/// Spielstand, `simexport` sieht überall −∞, die laufende Welt die echten Jahre.
/// Nach dem Laden desselben Spielstands stimmt auch dieses Feld überein.
#[test]
fn fields_equal_simexport() {
    let dir = scratch("simexport");
    let path = dir.join("welt.rsworld");
    let mut world = World::new(SEED).unwrap();
    world.step(200.0).unwrap();
    world.save(&path).unwrap();

    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../simexport");
    let swift = |args: &[&str]| {
        let Some(program) = option_env!("SIMBRIDGE_SWIFT") else {
            panic!("dieser Test baut simexport und braucht Swift");
        };
        let libs = option_env!("SIMBRIDGE_SWIFT_LIBS").unwrap_or_default();
        let mut command = Command::new(program);
        command.env("LD_LIBRARY_PATH", libs).args(args).arg("--package-path").arg(&package);
        let out = command.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    swift(&["build", "-c", "release", "--product", "simexport"]);
    let bin = swift(&["build", "-c", "release", "--show-bin-path"]);
    let export = Command::new(Path::new(bin.trim()).join("simexport")).arg(&path).arg(&dir).output().unwrap();
    assert!(export.status.success(), "{}", String::from_utf8_lossy(&export.stderr));

    let exported = |name: &str| std::fs::read(dir.join(format!("buffers/{name}.bin")));
    // Beide Richtungen: kein Puffer des Exports fehlt in der Feldliste.
    for entry in std::fs::read_dir(dir.join("buffers")).unwrap() {
        let file = entry.unwrap().file_name().into_string().unwrap();
        let name = file.strip_suffix(".bin").unwrap();
        assert!(fields().iter().any(|f| f.name == name), "{name} fehlt in der Brücke");
    }
    for field in fields().iter().filter(|f| f.name.starts_with("sim_") && f.name != "sim_meander_born") {
        // Ein leeres Feld schreibt simexport nicht.
        let expected = exported(field.name).unwrap_or_default();
        assert!(world.field_bytes(field.name).unwrap() == expected, "{} weicht ab", field.name);
    }
    let born = exported("sim_meander_born").unwrap();
    assert!(!born.is_empty(), "ohne Mäander-Lauf prüft der Vergleich zu wenig");
    assert!(world.field_bytes("sim_meander_born").unwrap() != born, "Ausnahme überholt, Kommentar anpassen");
    world.load(&path).unwrap();
    assert!(world.field_bytes("sim_meander_born").unwrap() == born);

    assert_eq!(world.grid_size(), 720);
    assert!((world.world_size() / 719.0 - world.cell_size()).abs() < 1e-12);
    assert!(world.sea_level() > 0.0 && height_scale() > 1.0);
}

/// Ohne Angabe läuft eine Welt so lange ein wie im Spiel, beim Erzeugen wie bei „Neu".
#[test]
fn a_world_settles_like_the_game_by_default() {
    let config = include_str!("../../../../../SimCore/Sources/SimCore/Config.swift");
    let years = config.split("productionSettleYears = ").nth(1).unwrap().lines().next().unwrap().parse().unwrap();
    let create = |settle| World::with_grid(SEED, 64, settle).unwrap();
    let renew = |settle| {
        let mut world = World::with_grid(SEED + 1, 64, Some(0.0)).unwrap();
        world.generate(SEED, settle).unwrap();
        world
    };
    let read = |mut world: World| {
        world.prepare_frame().unwrap();
        fields().iter().map(|f| (f.name, world.field_bytes(f.name).unwrap())).collect::<Vec<_>>()
    };
    for (way, world) in [("Erzeugen", &create as &dyn Fn(Option<f64>) -> World), ("Neu", &renew)] {
        let (default, settled, raw) = (read(world(None)), read(world(Some(years))), read(world(Some(0.0))));
        for (found, expected) in default.iter().zip(&settled) {
            assert!(found == expected, "{way}: {} weicht vom Einlauf über {years} Jahre ab", found.0);
        }
        assert!(default != raw, "{way}: kein Einlauf");
    }
}
