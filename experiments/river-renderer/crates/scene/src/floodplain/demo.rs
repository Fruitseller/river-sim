//! Kleine Aue mit bekannter Geschichte, als gültiger Szenen-Export: für die Tests
//! und für `aue-debug synth`.
//!
//! - Ein Fluss, dessen Bögen seit 5600 Jahren wachsen (200 Jahre je Zelle im
//!   Scheitel): junge Bänke, deren Altersbänder Sinuslinien sind.
//! - Ringsum ältere Aue mit geraden, schrägen Altersbändern (60 Jahre je Zelle);
//!   an der Startlinie der Bögen springt das Alter.
//! - Eine Fläche von einheitlichem Alter (Narbe eines verlegten Laufs).
//! - Vier Altarme: `ARMS`.

use std::path::Path;

use serde_json::json;

use crate::{Scene, SceneError, synth};

pub const N: usize = 256;
pub const CELL: f32 = 0.1564;
pub const YEAR: f32 = 20000.0;
/// Kanalbreite (Zellen).
pub const WIDTH: f32 = 5.5;
/// Mittellinie des Tals (Zellen).
const AXIS: f32 = 128.0;
/// Ausschlag der Bögen beim Start und heute (Zellen), Jahre je Zelle Wachstum.
const SWING: [f32; 2] = [6.0, 34.0];
pub const PACE: f32 = 200.0;
/// Halbe Breite des Gürtels (Zellen).
pub const BELT: f32 = 60.0;
/// Jahr der einheitlich alten Fläche und ihr Rechteck (Zellen).
pub const PLATEAU_YEAR: f32 = 4000.0;
pub const PLATEAU: [f32; 4] = [190.0, 70.0, 214.0, 100.0];
/// Ab hier (Zellen, x) liegt eine jüngere Bank über dem dritten Altarm.
pub const PATCH: [f32; 4] = [128.0, 72.0, 148.0, 112.0];
/// Mitte, Radius (Zellen), Alter: jung, alt, halb überschüttet, zu kurz.
pub const ARMS: [([f32; 2], f32, f32); 4] = [
    ([80.0, 165.0], 14.0, 3000.0),
    ([176.0, 165.0], 14.0, 13500.0),
    ([128.0, 92.0], 12.0, 8000.0),
    ([232.0, 92.0], 2.4, 5000.0),
];

fn wave(x: f32) -> f32 {
    ((x - 8.0) * std::f32::consts::TAU / 96.0).sin()
}

/// Achse des heutigen Laufs.
pub fn river(x: f32) -> f32 {
    AXIS + SWING[1] * wave(x)
}

/// Mittelpunkte der Knoten eines Altarms: 270° eines Kreises, Abstand 1,5 Zellen.
pub fn arm_nodes(k: usize) -> Vec<[f32; 2]> {
    let (c, r, _) = ARMS[k];
    let count = (1.5 * std::f32::consts::PI * r / 1.5) as usize;
    (0..count)
        .map(|s| {
            let a = std::f32::consts::PI * (0.75 + 1.5 * s as f32 / (count - 1) as f32);
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect()
}

fn inside(p: [f32; 2], r: [f32; 4]) -> bool {
    p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3]
}

/// Welche Fläche liegt an `p` (Zellkoordinaten)? Unterschiedliche Nummern grenzen
/// mit einem Sprung im Alter aneinander. 0 = junger Bogen.
pub fn unit(p: [f32; 2]) -> u8 {
    let swing = (p[1] - AXIS) / wave(p[0]);
    if (SWING[0]..SWING[1]).contains(&swing) {
        0
    } else if inside(p, PATCH) {
        1
    } else if inside(p, PLATEAU) {
        2
    } else {
        3
    }
}

/// Wahres, ungestuftes Ablagerungsjahr an `p`, ohne Betten.
pub fn true_year(p: [f32; 2]) -> f32 {
    match unit(p) {
        0 => {
            let swing = (p[1] - AXIS) / wave(p[0]);
            (YEAR - PACE * (SWING[1] - 0.5 * WIDTH - swing)).min(YEAR)
        }
        1 => YEAR - 4000.0 + 80.0 * (p[0] - PATCH[0]),
        2 => PLATEAU_YEAR,
        _ => 3000.0 + 60.0 * (0.6 * p[0] + 0.8 * (p[1] - AXIS + BELT)),
    }
}

/// Abstand zu einer Punktfolge (Zellen).
fn away(p: [f32; 2], line: &[[f32; 2]]) -> f32 {
    line.windows(2)
        .map(|w| {
            let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
            let v = [p[0] - w[0][0], p[1] - w[0][1]];
            let u = ((v[0] * d[0] + v[1] * d[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
            (v[0] - u * d[0]).hypot(v[1] - u * d[1])
        })
        .fold(f32::MAX, f32::min)
}

pub fn river_nodes() -> Vec<[f32; 2]> {
    (0..=(N - 17) * 2).map(|k| 8.0 + 0.5 * k as f32).map(|x| [x, river(x)]).collect()
}

/// Schreibt den Export nach `dir`. `steps`: Breite der Altersstufen in Zellen
/// (die Sim stempelt je Teilschritt, höchstens etwa eine Zelle breit).
pub fn write(dir: &Path, steps: f32) -> Result<(), SceneError> {
    synth::write(dir, N)?;
    let height_scale = 24.0f32;
    let line = river_nodes();
    let arms: Vec<_> = (0..ARMS.len()).map(arm_nodes).collect();
    // Bankfull-Tiefe in Welt-Y (`meanderBeltDepthPerWidth`).
    let full = 0.0021 * height_scale * WIDTH * CELL;
    let (mut h, mut filled, mut age) = (Vec::new(), Vec::new(), Vec::new());
    for k in 0..N * N {
        let p = [(k % N) as f32, (k / N) as f32];
        let ground = 6.0 - 0.01 * p[0] * CELL;
        let bowl = |d: f32| (1.0 - (2.0 * d / WIDTH).powi(2)).max(0.0);
        let to_river = away(p, &line);
        let mut bed = to_river < 0.5 * WIDTH;
        let mut y = ground - 1.5 * full * bowl(to_river);
        let mut water = y;
        for (nodes, (_, _, years)) in arms.iter().zip(ARMS) {
            let d = away(p, nodes);
            if d < 0.5 * WIDTH && !(unit(p) == 1 && !bed) {
                bed = true;
                y = y.min(ground - 1.5 * full * (-years / 5500.0).exp() * bowl(d));
                water = if years < 4000.0 { y.max(ground - 0.02) } else { y };
            }
        }
        let on = (p[1] - AXIS).abs() < BELT && !bed && (8.0..=248.0).contains(&p[0]);
        let pace = [PACE, 80.0, 1.0, 60.0][unit(p) as usize];
        age.push(if on { ((YEAR - true_year(p)) / (steps * pace)).floor().max(0.0) * steps * pace } else { -1.0 });
        h.push(y / height_scale);
        filled.push(water / height_scale);
    }

    let flat = |v: &[[f32; 2]]| v.iter().flatten().copied().collect::<Vec<f32>>();
    let mut starts = vec![0u32];
    for a in &arms {
        starts.push(starts[starts.len() - 1] + a.len() as u32);
    }
    let q = (WIDTH / 0.0894).powi(2);
    let floats: [(&str, Vec<usize>, Vec<f32>); 9] = [
        ("heights", vec![N, N, 1], h.clone()),
        ("sim_h", vec![N, N], h),
        ("filled", vec![N, N], filled.clone()),
        ("sim_hf", vec![N, N], filled),
        ("sim_barAge", vec![N, N], age),
        ("sim_meander_cell", vec![line.len(), 2], flat(&line)),
        ("sim_meander_discharge", vec![line.len()], vec![q; line.len()]),
        ("sim_oxbow_cell", vec![starts[arms.len()] as usize, 2], flat(&arms.concat())),
        ("sim_oxbow_age", vec![arms.len()], ARMS.iter().map(|a| a.2).collect()),
    ];
    let lines: [(&str, Vec<u32>); 2] =
        [("sim_meander_strip_starts", vec![0, line.len() as u32]), ("sim_oxbow_strip_starts", starts)];

    let io = |e: std::io::Error| SceneError::Io { path: dir.into(), reason: e.to_string() };
    let path = dir.join("manifest.json");
    let mut m: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).map_err(io)?).expect("eben geschrieben");
    let mut put = |name: &str, dtype: &str, shape: Vec<usize>, bytes: &[u8]| {
        let file = format!("buffers/{name}.bin");
        m["buffers"][name] = json!({ "file": file, "dtype": dtype, "shape": shape, "source": "sim" });
        std::fs::write(dir.join(file), bytes).map_err(io)
    };
    for (name, shape, v) in floats {
        put(name, "f32", shape, bytemuck::cast_slice(&v))?;
    }
    for (name, v) in lines {
        put(name, "u32", vec![v.len()], bytemuck::cast_slice(&v))?;
    }
    let size = CELL * (N - 1) as f32;
    for (key, value) in [
        ("seed", json!(1337)),
        ("year", json!(YEAR)),
        ("world_size", json!(size)),
        ("cell", json!(CELL)),
        ("height_scale", json!(height_scale)),
        ("sea_level", json!(0.15)),
        ("grid_origin", json!([-0.5 * size, -0.5 * size])),
    ] {
        m["world"][key] = value;
    }
    std::fs::write(&path, m.to_string()).map_err(io)
}

/// Schreibt nach einem eigenen Ordner unter `$TMPDIR`, lädt und räumt auf.
pub fn scene(steps: f32) -> Result<Scene, SceneError> {
    let dir = std::env::temp_dir().join(format!("aue-demo-{}-{:?}", std::process::id(), std::thread::current().id()));
    write(&dir, steps)?;
    let scene = Scene::load(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    scene
}

/// Zellkoordinaten → Welt.
pub fn world(scene: &Scene, p: [f32; 2]) -> [f32; 2] {
    let o = scene.manifest.world.grid_origin;
    [o[0] + p[0] * CELL, o[1] + p[1] * CELL]
}
