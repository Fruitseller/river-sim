//! Stehendes Wasser gegen die echte Simulation: Ihr Seespiegel stammt vom Anfang des letzten
//! Schritts, ihr Boden von dessen Ende. `scene::channel::held` gleicht das aus; die Gegenprobe ist
//! der Spiegel, den die Sim selbst auf dem neuen Boden findet (`recompute_flow`).

use simbridge::{Tool, World};

/// Ab dieser Tiefe (Welt) zählt eine Zelle hier als See. So tief muss auch in `scene::channel::still`
/// die tiefste Stelle eines Sees sein; dessen Mindestfläche prüft der Test nicht mit.
const LAKE: f32 = 0.1;
/// Spiegel bis hierhin über dem Meer gehören zum Meer, wie in `held`.
const SHORE: f32 = 1e-3;

/// Höhe und Seespiegel in Welteinheiten.
fn state(world: &World) -> [Vec<f32>; 2] {
    ["sim_h", "sim_waterLevel"].map(|name| {
        let field: Vec<f32> = world.field(name).unwrap();
        field.iter().map(|v| v * simbridge::height_scale() as f32).collect()
    })
}

/// Frisch gehobenes Land an der Küste trägt ein Schritt so stark ab, dass am Hang Seen stünden.
#[test]
fn a_step_leaves_no_water_on_raised_slopes() {
    let mut world = World::with_grid(1337, 192, Some(200.0)).unwrap();
    let (n, sea) = (world.grid_size(), world.sea_level() as f32 * simbridge::height_scale() as f32);
    // Die Zelle am Rand des Landes, die am weitesten in der Mitte ihrer Zeile liegt.
    let [h, _] = state(&world);
    let coast = (1..n / 2).find(|&i| h[n / 2 * n + i] > sea).expect("Land in der mittleren Zeile");
    let at = |cell: usize| (cell as f64 + 0.5) * world.cell_size() - 0.5 * world.world_size();
    let (x, z) = (at(coast), at(n / 2));
    for _ in 0..40 {
        world.brush(Tool::Raise, x, z, 5.0, 1.0).unwrap();
    }
    world.recompute_flow().unwrap();

    let deep =
        |level: &[f32], h: &[f32]| level.iter().zip(h).filter(|(f, h)| **f > sea + SHORE && *f - *h > LAKE).count();
    let (mut before, mut after) = (0, 0);
    for _ in 0..6 {
        world.step(30.0).unwrap();
        let [h, stale] = state(&world);
        let mut held = stale.clone();
        scene::channel::held(n, &h, &mut held, sea);
        // Dieselbe Welt, ohne einen Schritt weiter: nur der Spiegel wird neu gefunden.
        world.recompute_flow().unwrap();
        let [same, exact] = state(&world);
        assert_eq!(h, same, "der Nachzug hat den Boden bewegt");
        let ghost =
            |level: &[f32]| (0..n * n).filter(|&k| level[k] > sea + SHORE && level[k] - exact[k] > LAKE).count();
        (before, after) = (before + ghost(&stale), after + ghost(&held));
        // Echte Seen bleiben: höchstens, was der alte Spiegel nicht schon hatte, fehlt.
        let should: Vec<f32> = stale.iter().zip(&exact).map(|(a, b)| a.min(*b)).collect();
        let (had, kept) = (deep(&should, &h), deep(&held, &h));
        assert!(kept * 100 >= had * 97, "{kept} von {had} Seezellen übrig");
    }
    assert!(before > 50, "ohne Ausgleich nur {before} Zellen: der Test prüft nichts");
    assert_eq!(after, 0, "Wasser, das der Boden nicht hält (vorher {before} Zellen)");
}
