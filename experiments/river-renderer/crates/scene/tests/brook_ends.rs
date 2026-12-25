//! Bäche unter 900 Zellen Abfluss müssen selbst bis ins Meer oder in den Fluss laufen: Was danach Lücken schließt
//! (`close_gaps`), hilft erst Flüssen.

use scene::channel::{Params, Station, rivers};
use scene::{Scene, synth};

const N: usize = 120;
/// Wie in der echten Welt (Welt je Zelle).
const CELL: f32 = 0.1564;
/// Küste (Zellen): ab hier liegt das Gelände unter dem Meer.
const COAST: f32 = 100.0;

type Point = [f32; 2];

fn dist(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Zellen auf dem Weg über die Ecken `corners`, gerade oder unter 45°.
fn trace(corners: &[Point]) -> Vec<Point> {
    let mut out = vec![corners[0]];
    for w in corners.windows(2) {
        let steps = (w[1][0] - w[0][0]).abs().max((w[1][1] - w[0][1]).abs()) as usize;
        let step = [0, 1].map(|c| (w[1][c] - w[0][c]) / steps as f32);
        out.extend((1..=steps).map(|k| [0, 1].map(|c| w[0][c] + step[c] * k as f32)));
    }
    out
}

/// Neue Insel (Jahr 0): `land` ist die Höhe über dem Meer (Welt), `water` die Wege des Abflusses, `strips` die Mäander der
/// Sim, je mit ihrem Abfluss in Zellen.
fn island(land: impl Fn(Point) -> f32, water: &[(Vec<Point>, f32)], strips: &[(Vec<Point>, f32)]) -> Scene {
    let mut scene = synth::with_delta(N);
    let world = &mut scene.manifest.world;
    (world.year, world.cell, world.world_size, world.grid_origin) = (0.0, CELL, CELL * N as f32, [0.0; 2]);
    let (sea, scale) = (world.sea_level, world.height_scale);
    let h: Vec<f32> = (0..N * N).map(|k| sea + land([(k % N) as f32, (k / N) as f32]) / scale).collect();
    let (mut area, mut receiver) = (vec![CELL * CELL; N * N], vec![-1i32; N * N]);
    let cell = |p: Point| p[1].round() as usize * N + p[0].round() as usize;
    for (path, flow) in water {
        for w in path.windows(2) {
            (area[cell(w[0])], receiver[cell(w[0])]) = (flow * CELL * CELL, cell(w[1]) as i32);
        }
    }
    let nodes: Vec<Point> = strips.iter().flat_map(|s| s.0.iter().copied()).collect();
    let flows: Vec<f32> = strips.iter().flat_map(|s| vec![s.1; s.0.len()]).collect();
    let mut starts = vec![0u32];
    for (strip, _) in strips {
        let end = starts[starts.len() - 1] + strip.len() as u32;
        starts.push(end);
    }
    let mut put = |name: &str, shape: &[usize], bytes: &[u8]| {
        let buffer = scene.buffers.get_mut(name).unwrap();
        (buffer.shape, buffer.bytes) = (shape.to_vec(), bytes.to_vec());
    };
    put("heights", &[N, N, 1], bytemuck::cast_slice(&h));
    put("filled", &[N, N], bytemuck::cast_slice(&h));
    put("sim_area", &[N, N], bytemuck::cast_slice(&area));
    put("sim_receiver", &[N, N], bytemuck::cast_slice(&receiver));
    put("sim_meander_cell", &[nodes.len(), 2], bytemuck::cast_slice(&nodes));
    put("sim_meander_discharge", &[flows.len()], bytemuck::cast_slice(&flows));
    put("sim_meander_strip_starts", &[starts.len()], bytemuck::cast_slice(&starts));
    scene
}

/// Die fließenden Läufe in Zellen.
fn flowing(scene: &Scene) -> Vec<Vec<Point>> {
    let all: Vec<Vec<Station>> = rivers(scene, &Params::default()).unwrap();
    let runs = all.iter().filter(|r| r.iter().any(|s| s.speed > 0.0));
    runs.map(|r| r.iter().map(|s| s.pos.map(|v| v / CELL)).collect()).collect()
}

fn near(path: &[Point], p: Point) -> f32 {
    path.iter().map(|&o| dist(o, p)).fold(f32::MAX, f32::min)
}

/// Die Schleife eines Bachs fällt trocken, und sein Wasser kommt kurz vor der Küste schräg ins alte Bett zurück.
#[test]
fn a_brook_that_returns_near_the_coast_reaches_the_sea() {
    let mut ends = Vec::new();
    for back in [90.0, 92.0, 94.0, 95.0, 96.0, 97.0, 98.0] {
        let old = trace(&[[5.0, 40.0], [40.0, 40.0], [40.0, 80.0], [70.0, 80.0], [70.0, 40.0], [104.0, 40.0]]);
        let new = trace(&[[5.0, 40.0], [40.0, 40.0], [50.0, 30.0], [back - 10.0, 30.0], [back, 40.0], [104.0, 40.0]]);
        // Beide Betten liegen in einer Rinne, sonst pendelt die gezeichnete Linie.
        let land = |p: Point| {
            let aside = near(&old, p).min(near(&new, p));
            0.15 * (COAST - 0.5 - p[0]) + if p[0] < COAST { (0.3 * aside).min(1.0) } else { 0.0 }
        };
        let scene = island(land, &[(new.clone(), 400.0)], &[(old.clone(), 400.0)]);
        let end = flowing(&scene).iter().map(|r| r.last().unwrap()[0]).fold(0.0, f32::max);
        ends.push((back, end));
    }
    let short: Vec<_> = ends.iter().filter(|e| e.1 < COAST - 1.5).collect();
    assert!(short.is_empty(), "Rückkehr und Ende bei x, Küste {COAST}: {short:?}");
}

/// Das Wasser kreuzt das alte Bett kurz vor der Küste nur: Der Bach bleibt bei ihm, statt in die trockene Mündung zu laufen.
#[test]
fn a_brook_that_only_crosses_its_old_bed_stays_with_its_water() {
    let mut lost = Vec::new();
    for at in [89.0, 91.0, 93.0] {
        let old = trace(&[[5.0, 40.0], [40.0, 40.0], [40.0, 80.0], [70.0, 80.0], [70.0, 40.0], [104.0, 40.0]]);
        let new = trace(&[[5.0, 40.0], [40.0, 40.0], [50.0, 30.0], [at, 30.0], [at, 60.0], [104.0, 60.0]]);
        let land = |p: Point| {
            let aside = near(&old, p).min(near(&new, p));
            0.15 * (COAST - 0.5 - p[0]) + if p[0] < COAST { (0.3 * aside).min(1.0) } else { 0.0 }
        };
        // Sein Abfluss wächst stromab wie in der Sim, sonst wäre an der Kreuzung offen, wohin er fließt.
        let water: Vec<_> = new.windows(2).zip(0..).map(|(w, i)| (w.to_vec(), 400.0 + 0.5 * i as f32)).collect();
        let runs = flowing(&island(land, &water, &[(old.clone(), 400.0)]));
        let behind = new.iter().filter(|p| p[1] > 41.0 && p[0] < COAST);
        lost.push((at, behind.filter(|&&p| runs.iter().all(|r| near(r, p) > 3.0)).count()));
    }
    assert!(lost.iter().all(|l| l.1 == 0), "Kreuzung bei x und Wasserzellen ohne Bach dahinter: {lost:?}");
}

/// Ein Bach mündet in die Spitze einer Falte, die nicht gezeichnet wird. Die flache lässt die Sim so stehen
/// (`applyBeltCutoffs`), die tiefe zeigt den Fehler deutlicher.
#[test]
fn a_brook_into_a_fold_reaches_the_river() {
    for (tip, flow) in [(47.0, 5000.0), (55.0, 2000.0)] {
        let mut river = trace(&[[5.0, 40.0], [59.0, 40.0], [59.0, tip]]);
        river.extend(trace(&[[61.0, tip], [61.0, 40.0], [104.0, 40.0]]));
        let straight = trace(&[[5.0, 40.0], [104.0, 40.0]]);
        let brook = trace(&[[60.0, 100.0], [60.0, tip]]);
        let mut down = trace(&[[60.0, 100.0], [60.0, 41.0]]);
        down.push([61.0, 40.0]);
        let land = |p: Point| 0.05 * (COAST - 0.5 - p[0]) + if p[0] < COAST { 0.01 * (p[1] - 40.0).abs() } else { 0.0 };
        // Der Bach zuerst, damit am Zusammenfluss der Fluss gilt.
        let scene = island(land, &[(down, 400.0), (straight, flow)], &[(river, flow), (brook, 400.0)]);
        let runs = flowing(&scene);
        let own = runs.iter().position(|r| dist(r[0], [60.0, 100.0]) < 3.0).expect("der Bach fehlt ganz");
        let end = *runs[own].last().unwrap();
        let others = runs.iter().enumerate().filter(|&(k, _)| k != own);
        let gap = others.map(|(_, r)| near(r, end)).fold(f32::MAX, f32::min);
        assert!(gap < 1.0, "Falte bis {tip}: Der Bach endet {gap:.1} Zellen neben dem Fluss, bei {end:?}");
    }
}
