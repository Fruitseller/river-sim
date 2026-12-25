//! Was am Weltstand hängt und was nicht.

use std::path::Path;

use simbridge::{Tool, World, fields, saved_grid_size};

const N: i32 = 192;

fn world() -> World {
    World::with_grid(1337, N, Some(3000.0)).unwrap()
}

fn reload(world: &mut World, name: &str) -> World {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("check-{name}.rsworld"));
    world.save(&path).unwrap();
    assert_eq!(saved_grid_size(&path).unwrap(), world.grid_size());
    let mut other = World::with_grid(9, 64, Some(0.0)).unwrap();
    other.load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    other
}

/// Lesen, Zeichnen und Speichern ändern die Welt nicht, obwohl mehrere Felder erst beim Lesen
/// gerechnet werden, `sim_flowWeight` sogar in der Welt selbst.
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
fn brushing_after_load_equals_brushing_without_load() {
    let mut whole = world();
    whole.step(200.0).unwrap();
    let ice = whole.field::<f32>("sim_ice").unwrap();
    let n = whole.grid_size();
    // Ab `SimConfig.iceMinThickness` (0,002) sperrt das Eis das Bett.
    let k = (0..ice.len()).max_by(|&a, &b| ice[a].total_cmp(&ice[b])).unwrap();
    assert!(ice[k] > 0.002, "das Eis sperrt kein Bett: {}", ice[k]);
    let (cell, half) = (whole.cell_size(), whole.world_size() / 2.0);
    let (x, z) = ((k % n) as f64 * cell - half, (k / n) as f64 * cell - half);
    let mut loaded = reload(&mut whole, "eis");
    for w in [&mut whole, &mut loaded] {
        w.brush(Tool::Raise, x, z, 6.0 * cell, 1.0).unwrap();
    }
    assert_eq!(whole.fingerprint().unwrap(), loaded.fingerprint().unwrap());
}

/// Namen der abweichenden Felder.
fn names(a: &World, b: &World) -> Vec<&'static str> {
    let same = |name| a.field_bytes(name).unwrap() == b.field_bytes(name).unwrap();
    fields().iter().map(|f| f.name).filter(|name| !same(name)).collect()
}

/// Ein Nachzug zwischen Hieben (im Sim-Thread durch `Save` im Strich) ändert Höhe und
/// Wasser nie. Zwei Reste sind gewollt: der Abfluss liest die
/// Temperatur vom vorigen Nachzug (Schmelze), das gleicht der nächste Schritt aus; und
/// `sim_lakeBalance` merkt sich den Seestand eines Beckens, das mitten im Strich bestand.
#[test]
fn flow_updates_inside_a_stroke_leave_height_and_water() {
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
    for name in ["sim_h", "sim_hf", "sim_waterLevel"] {
        assert_eq!(once.field_bytes(name).unwrap(), often.field_bytes(name).unwrap(), "{name}");
    }
    for w in [&mut once, &mut often] {
        (0..20).for_each(|_| w.step(100.0).unwrap());
        w.prepare_frame().unwrap();
    }
    let rest = names(&once, &often);
    assert!(rest.iter().all(|f| *f == "sim_lakeBalance"), "{rest:?}");
}

/// Sechs Frame-Felder erinnern sich an frühere Frames, mit Absicht (Waldmaske: Issue
/// #167, Wasserfeld und Schutzmaske: Stand der Flussbänder, Farbe und Material: nasse Wiese
/// aus dem Wasserfeld). Alle anderen kommen nur aus dem Weltstand, und die Welt selbst
/// merkt vom Zeichnen nichts.
#[test]
fn only_water_material_and_masks_remember_earlier_frames() {
    let (mut often, mut once) = (world(), world());
    for _ in 0..20 {
        for w in [&mut often, &mut once] {
            w.step(30.0).unwrap();
        }
        often.prepare_frame().unwrap();
    }
    assert_eq!(often.fingerprint().unwrap(), once.fingerprint().unwrap());
    let mut loaded = reload(&mut often, "frame");
    often.prepare_frame().unwrap();
    for w in [&mut once, &mut loaded] {
        w.prepare_frame().unwrap();
        let found = names(&often, w);
        // `sim_meander_born` steht nicht im Spielstand.
        let known = ["water", "color", "surface", "cover", "protect", "forest", "sim_meander_born"];
        assert!(found.iter().all(|f| known.contains(f)), "{found:?}");
        assert!(found.contains(&"forest"), "kein Gedächtnis mehr? Doku und Header anpassen");
    }
}
