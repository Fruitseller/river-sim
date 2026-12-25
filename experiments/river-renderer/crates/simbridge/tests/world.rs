//! Verhalten der Brücke, headless. Kleine Welten (n = 128) bei der Zellgröße
//! der Produktion; nur der Vergleich mit dem Spielstand fährt das volle Gitter.

use simbridge::{ElementType, Tool, World, fields, height_scale, saved_grid_size};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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

/// Dieselbe Folge aus Schritten und Pinsel ergibt in zwei Handles dieselbe Welt, und
/// jedes Feld kommt aus ihr, auch die des Frames.
#[test]
fn same_calls_same_fields() {
    let mut worlds = [small(), small()];
    for w in &mut worlds {
        for years in [100.0, 37.5, 400.0] {
            let before = w.year();
            w.step(years).unwrap();
            assert_eq!(w.year(), before + years);
            w.brush(Tool::Raise, 0.0, 0.0, 2.0, 1.0).unwrap();
            w.recompute_flow().unwrap();
        }
        w.prepare_frame().unwrap();
    }
    let [a, b] = &worlds;
    assert_eq!(a.fingerprint().unwrap(), b.fingerprint().unwrap());
    for field in fields() {
        assert!(a.field_bytes(field.name).unwrap() == b.field_bytes(field.name).unwrap(), "{}", field.name);
    }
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
        assert!(world.step(years).is_err(), "{years}");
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
    let changes: [fn(&mut World); 3] = [
        |w| w.step(50.0).unwrap(),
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
    // Nach jeder Änderung liefert der nächste Frame wieder alle Felder.
    world.prepare_frame().unwrap();
    let cells = world.grid_size().pow(2);
    for (name, bytes) in [("water", 4), ("color", 4), ("surface", 4), ("cover", 4), ("flow", 1), ("forest", 1)] {
        assert_eq!(world.field::<u8>(name).unwrap().len(), cells * bytes, "{name}");
    }
    assert_eq!(world.field::<f32>("bands").unwrap().len(), 8);
}

/// Liest einen Spielstand ohne Swift (Aufbau: Kopf von `WorldSnapshot.swift`). So teilt der
/// Vergleich unten keinen Fehler mit `WorldField.swift` und `Bridge.swift`.
struct Save<'a>(&'a [u8]);

impl<'a> Save<'a> {
    fn take(&mut self, bytes: usize) -> &'a [u8] {
        let (head, rest) = self.0.split_at(bytes);
        self.0 = rest;
        head
    }

    fn count(&mut self) -> usize {
        u32::from_le_bytes(self.take(4).try_into().unwrap()) as usize
    }

    fn f64s(&mut self, count: usize) -> Vec<f64> {
        self.take(8 * count).as_chunks().0.iter().map(|v| f64::from_le_bytes(*v)).collect()
    }
}

/// Was die Brücke zu einem Feld liefern soll: Elementtyp, Komponenten, Karte oder Liste, Bytes.
type Expected = (ElementType, usize, bool, Vec<u8>);

/// Seed, Jahr und alle Felder, deren Werte im Spielstand stehen.
fn read_save(file: &[u8], cell: f64, half: f64) -> (u32, f64, BTreeMap<String, Expected>) {
    use ElementType::{F32, I32, U8, U32};
    let f32s = |values: &[f64]| values.iter().flat_map(|v| (*v as f32).to_le_bytes()).collect::<Vec<u8>>();
    let mut file = Save(file);
    let mut fields = BTreeMap::new();
    file.take(28); // Kopf
    let config = file.count();
    file.take(config);
    let (seed, year) = (file.count() as u32, file.f64s(1)[0]);
    file.take(93); // Zähler und Höhenbänder
    for _ in 0..file.count() {
        let length = file.count();
        let name = format!("sim_{}", str::from_utf8(file.take(length)).unwrap());
        let (kind, constant) = (file.take(1)[0], file.take(1)[0] == 1);
        let count = file.count();
        let (stored, repeat) = if constant { (count.min(1), count) } else { (count, 1) };
        let (element, bytes) = match kind {
            0 => (F32, f32s(&file.f64s(stored))),
            1 => (I32, file.take(4 * stored).to_vec()),
            _ => (U8, file.take(stored).to_vec()),
        };
        // Die Reihenfolge des Priority-Flood ist die einzige Liste.
        let is_grid = name != "sim_order";
        fields.insert(name, (element, 1, is_grid, bytes.repeat(repeat)));
    }
    let mut list = |name: &str, element, components, bytes| {
        fields.insert(format!("sim_{name}"), (element, components, false, bytes));
    };
    for name in ["meander", "oxbow"] {
        let (mut nodes, mut discharge, mut starts) = (Vec::new(), Vec::new(), vec![0; 4]);
        let lines = file.count();
        for _ in 0..lines {
            let count = file.count();
            nodes.extend(file.f64s(2 * count));
            if name == "meander" {
                discharge.extend(file.f64s(count));
            }
            starts.extend((nodes.len() as u32 / 2).to_le_bytes());
        }
        list(&format!("{name}_cell"), F32, 2, f32s(&nodes));
        list(&format!("{name}_strip_starts"), U32, 1, starts);
        if name == "meander" {
            let world: Vec<f64> = nodes.iter().map(|v| v * cell - half).collect();
            list("meander_world", F32, 2, f32s(&world));
            list("meander_discharge", F32, 1, f32s(&discharge));
        } else {
            list("oxbow_age", F32, 1, f32s(&file.f64s(lines)));
        }
    }
    assert!(file.0.is_empty(), "{} Bytes übrig, hat sich das Format geändert?", file.0.len());
    (seed, year, fields)
}

/// Eine Zahl aus den Quellen von SimCore: `name` ist alles vor ` = `.
fn config(name: &str) -> f64 {
    let sources = [
        include_str!("../../../../../SimCore/Sources/SimCore/Config.swift"),
        include_str!("../../../../../SimCore/Sources/SimCore/RenderContract.swift"),
    ];
    let value = sources.iter().find_map(|s| s.split(&format!("{name} = ")).nth(1)).unwrap();
    value.split_whitespace().next().unwrap().parse().unwrap()
}

/// Jedes `sim_*`-Feld der laufenden Welt gegen ihren Spielstand, vor und nach dem Laden:
/// Seed 1337, Produktionsgitter und -einlauf plus 200 Jahre. Drei Felder stehen nicht in der
/// Datei, für sie gilt, was die Sim zusagt.
#[test]
fn fields_equal_the_saved_world() {
    let path = scratch("spielstand").join("welt.rsworld");
    let mut world = World::new(SEED).unwrap();
    world.step(200.0).unwrap();
    world.save(&path).unwrap();
    let (n, cell, size) = (world.grid_size(), world.cell_size(), world.world_size());
    assert_eq!(n, 720);
    assert!((size / 719.0 - cell).abs() < 1e-12);
    assert_eq!((world.sea_level(), height_scale()), (config("sea: Double"), config("let heightScale")));

    let (seed, year, saved) = read_save(&std::fs::read(&path).unwrap(), cell, size / 2.0);
    let compare = |world: &World| {
        assert_eq!((seed, year), (world.seed(), world.year()));
        for (name, expected) in &saved {
            let field =
                fields().iter().find(|f| f.name == name).unwrap_or_else(|| panic!("{name} fehlt in der Brücke"));
            assert_eq!(
                (field.element, field.components, field.is_grid),
                (expected.0, expected.1, expected.2),
                "{name}"
            );
            assert!(world.field_bytes(name).unwrap() == expected.3, "{name} weicht ab");
        }
        let missing = fields().iter().map(|f| f.name).filter(|f| f.starts_with("sim_") && !saved.contains_key(*f));
        assert_eq!(missing.collect::<Vec<_>>(), ["sim_flowWeight", "sim_meander_width", "sim_meander_born"]);

        let field = |name| world.field::<f32>(name).unwrap();
        let (h, rock, sed) = (field("sim_h"), field("sim_rock"), field("sim_sed"));
        assert!((0..n * n).all(|k| (h[k] - rock[k] - sed[k]).abs() < 1e-6), "Höhe ist nicht Fels plus Sediment");
        // Regen und Schmelze, die der nächste Schritt verteilt: im Mittel 1 je Landzelle, im Meer genau 1.
        let (weight, rain) = (field("sim_flowWeight"), field("sim_rainWeight"));
        let (sea, land): (Vec<usize>, Vec<usize>) = (0..n * n).partition(|k| f64::from(h[*k]) <= world.sea_level());
        let mean = land.iter().map(|k| f64::from(weight[*k])).sum::<f64>() / land.len() as f64;
        assert!((mean - 1.0).abs() < 1e-5 && sea.iter().all(|k| weight[*k] == 1.0), "Abfluss-Gewicht im Mittel {mean}");
        // Genau 1 hat auch frisches Land, dessen Regen noch vom Meer stammt: Das ist keine Schmelze.
        let melt = land.iter().filter(|k| rain[**k] != 1.0 && weight[**k] > 1.1 * rain[**k]).count();
        assert!(melt > 100, "nur {melt} Zellen mit Schmelzwasser");
        // Dieselbe Kurve wie `width_cells` in `crates/scene/src/channel/station.rs`.
        let (discharge, width) = (field("sim_meander_discharge"), field("sim_meander_width"));
        assert!(width.len() > 1000 && width.len() == discharge.len(), "{} Knoten", width.len());
        for (q, width) in discharge.iter().zip(&width) {
            let expected = (0.0894 * q.sqrt()).clamp(0.24, 6.4);
            assert!((width - expected).abs() < 0.01, "Breite {width} bei Abfluss {q}");
        }
    };
    compare(&world);
    // Das Geburtsjahr steht nicht im Spielstand: Nach dem Laden war jeder Knoten schon immer da.
    let old = |world: &World| world.field::<f32>("sim_meander_born").unwrap().iter().all(|b| *b == f32::NEG_INFINITY);
    assert!(!old(&world), "keine jungen Knoten");
    let weight = world.field_bytes("sim_flowWeight").unwrap();
    world.load(&path).unwrap();
    assert!(old(&world));
    compare(&world);
    assert!(world.field_bytes("sim_flowWeight").unwrap() == weight, "Abfluss-Gewicht hängt am vorigen Schritt");
}

#[test]
fn every_field_is_described() {
    let format = include_str!("../../../docs/EXPORT_FORMAT.md");
    for field in fields() {
        assert!(format.contains(&format!("\n| `{}` |", field.name)), "{} fehlt in EXPORT_FORMAT.md", field.name);
    }
}

/// Ohne Angabe läuft eine Welt so lange ein wie im Spiel, beim Erzeugen wie bei „Neu".
#[test]
fn a_world_settles_like_the_game_by_default() {
    let years = config("productionSettleYears");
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
