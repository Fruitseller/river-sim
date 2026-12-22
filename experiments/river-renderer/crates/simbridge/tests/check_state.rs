//! Unabhängige Prüfung: was am Weltstand hängt und was nicht. Tests mit
//! `#[ignore = "Befund …"]` verlangen das SOLL und scheitern heute.

use std::path::Path;

use simbridge::{Tool, World, fields};

const N: i32 = 192;

fn world() -> World {
    World::with_grid(1337, N, Some(3000.0)).unwrap()
}

fn differing(a: &World, b: &World) -> Vec<String> {
    let mut out = Vec::new();
    for field in fields() {
        let (x, y) = (a.field_bytes(field.name).unwrap(), b.field_bytes(field.name).unwrap());
        if x != y {
            let cells = x.iter().zip(&y).filter(|(a, b)| a != b).count();
            out.push(format!("{} ({cells} von {} Byte, Länge {})", field.name, x.len(), y.len()));
        }
    }
    out
}

/// Größter Unterschied zweier f32-Felder und Zahl der abweichenden Zellen.
fn distance(a: &World, b: &World, name: &str) -> String {
    let (x, y) = (a.field::<f32>(name).unwrap(), b.field::<f32>(name).unwrap());
    let most = x.iter().zip(&y).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    format!("{name}: {} von {} Zellen, höchstens {most}", x.iter().zip(&y).filter(|(a, b)| a != b).count(), x.len())
}

fn reload(world: &mut World, name: &str) -> World {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("check-{name}.rsworld"));
    world.save(&path).unwrap();
    let mut other = World::with_grid(9, 64, Some(0.0)).unwrap();
    other.load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    other
}

/// Lesen, Zeichnen und Speichern ändern die Welt nicht.
#[test]
fn reading_never_changes_the_world() {
    let mut w = world();
    let before = w.fingerprint().unwrap();
    for _ in 0..2 {
        w.prepare_frame().unwrap();
        for field in fields() {
            w.field_bytes(field.name).unwrap();
        }
        reload(&mut w, "lesen");
    }
    assert_eq!(before, w.fingerprint().unwrap());
    let mut plain = world();
    w.step(130.0).unwrap();
    plain.step(130.0).unwrap();
    assert_eq!(w.fingerprint().unwrap(), plain.fingerprint().unwrap());
}

/// Speichern → Laden → weiter, über viele Takte und Zwischen-Spielstände.
#[test]
fn save_load_continue_equals_no_break() {
    let mut whole = world();
    let mut broken = world();
    for k in 0..12 {
        let years = 15.0 + 20.0 * f64::from(k);
        whole.step(years).unwrap();
        broken.step(years).unwrap();
        if k % 3 == 0 {
            broken = reload(&mut broken, "weiter");
        }
        assert_eq!(whole.fingerprint().unwrap(), broken.fingerprint().unwrap(), "Takt {k}");
    }
}

/// Wie oben, aber nach dem Laden kommt zuerst der Pinsel.
#[test]
#[ignore = "Befund: nach dem Laden wirkt der Pinsel auch unter Eis (SimCore: underIce fehlt bis zum nächsten Schritt)"]
fn brushing_after_load_equals_brushing_without_load() {
    let mut whole = world();
    whole.step(200.0).unwrap();
    let ice = whole.field::<u8>("sim_underIce").unwrap();
    let n = whole.grid_size();
    let k = ice.iter().position(|v| *v == 1).expect("die Welt braucht Eis");
    println!("{} Zellen unter Eis", ice.iter().filter(|v| **v == 1).count());
    let (cell, half) = (whole.cell_size(), whole.world_size() / 2.0);
    let (x, z) = ((k % n) as f64 * cell - half, (k / n) as f64 * cell - half);
    let mut loaded = reload(&mut whole, "eis");
    for w in [&mut whole, &mut loaded] {
        w.brush(Tool::Raise, x, z, 6.0 * cell, 1.0).unwrap();
    }
    assert_eq!(whole.fingerprint().unwrap(), loaded.fingerprint().unwrap());
}

/// `_regen` und der Start in Main.gd rufen nach dem Erzeugen `recomputeFlow`
/// (Z. 712, 1690). Ist die Insel aus der Brücke dieselbe?
#[test]
#[ignore = "Befund: gleiche Seed-Nummer, andere Welt als im Godot-Spiel"]
fn generated_world_equals_the_godot_sequence() {
    let mut bridge = world();
    let mut godot = world();
    godot.recompute_flow().unwrap();
    bridge.prepare_frame().unwrap();
    godot.prepare_frame().unwrap();
    println!("direkt nach dem Erzeugen: {:#?}", differing(&bridge, &godot));
    println!("{}", distance(&bridge, &godot, "filled"));
    bridge.step(1000.0).unwrap();
    godot.step(1000.0).unwrap();
    bridge.prepare_frame().unwrap();
    godot.prepare_frame().unwrap();
    println!("nach 1000 Jahren: {:#?}", differing(&bridge, &godot));
    assert_eq!(bridge.fingerprint().unwrap(), godot.fingerprint().unwrap());
}

/// Der Nachzug zwischen Hieben darf am Ergebnis des Strichs nichts ändern: wann er
/// läuft, hängt im Sim-Thread an der Uhr und an `RequestFull`/`Save`.
#[test]
#[ignore = "Befund: jeder Nachzug im Strich verändert die Welt, sein Zeitpunkt hängt an der Uhr"]
fn flow_updates_inside_a_stroke_do_not_matter() {
    let stroke = |every: usize| {
        let mut w = world();
        w.step(100.0).unwrap();
        for k in 0..12 {
            w.brush(Tool::Raise, k as f64 * 0.3, 0.2, 2.0, 1.0).unwrap();
            w.brush(Tool::Smooth, k as f64 * 0.3, 0.2, 2.0, 0.6).unwrap();
            if k % every == every - 1 {
                w.recompute_flow().unwrap();
            }
        }
        w.recompute_flow().unwrap();
        w
    };
    let (mut once, mut often) = (stroke(100), stroke(1));
    for when in ["am Strichende", "2000 Jahre später", "4000 Jahre später"] {
        println!("{when}: {}, {}", distance(&once, &often, "sim_h"), distance(&once, &often, "sim_waterLevel"));
        println!("  {}, {}", distance(&once, &often, "sim_rain"), distance(&once, &often, "sim_area"));
        for w in [&mut once, &mut often] {
            w.prepare_frame().unwrap();
        }
        println!("  {:?}", differing(&once, &often));
        for w in [&mut once, &mut often] {
            (0..20).for_each(|_| w.step(100.0).unwrap());
        }
    }
    assert_eq!(once.fingerprint().unwrap(), often.fingerprint().unwrap());
}

/// README und Header: die Frame-Felder kommen „aus dem jetzigen Weltstand". Hängen sie
/// davon ab, wie oft vorher jemand gezeichnet hat?
#[test]
#[ignore = "Befund: Frame-Felder tragen ein Gedächtnis früherer prepare_frame-Aufrufe"]
fn frame_fields_do_not_depend_on_earlier_frames() {
    let (mut often, mut once) = (world(), world());
    for _ in 0..20 {
        for w in [&mut often, &mut once] {
            w.step(30.0).unwrap();
        }
        often.prepare_frame().unwrap();
    }
    assert_eq!(often.fingerprint().unwrap(), once.fingerprint().unwrap());
    once.prepare_frame().unwrap();
    assert_eq!(differing(&often, &once), Vec::<String>::new());
}

/// Dieselbe Frage nach Speichern und Laden.
#[test]
#[ignore = "Befund: derselbe Weltstand sieht nach dem Laden anders aus"]
fn frame_fields_survive_save_and_load() {
    let mut w = world();
    for _ in 0..20 {
        w.step(30.0).unwrap();
        w.prepare_frame().unwrap();
    }
    let mut loaded = reload(&mut w, "frame");
    loaded.prepare_frame().unwrap();
    let found: Vec<_> = differing(&w, &loaded).into_iter().filter(|f| !f.starts_with("sim_meander_born")).collect();
    assert_eq!(found, Vec::<String>::new());
}
