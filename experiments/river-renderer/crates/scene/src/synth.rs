//! Kleine gültige Szene für Tests und solange kein echter Export da ist:
//! Kamm im Norden, Tal mit einem Fluss nach Süden, Meer im Süden. Schreibt
//! dasselbe Format wie der Exporter (Manifest + `buffers/*.bin`), damit der
//! Loader nichts Besonderes für sie kennt.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::json;

use crate::manifest::{BufferDesc, Camera, Light, Manifest, MeshDesc, World};
use crate::{DType, FORMAT, SceneError, VERSION};

/// Schreibt eine Synth-Szene mit `n`×`n` Zellen nach `dir` (wird angelegt).
pub fn write(dir: &Path, n: usize) -> Result<(), SceneError> {
    let io = |e: std::io::Error| SceneError::Io { path: dir.into(), reason: e.to_string() };
    std::fs::create_dir_all(dir.join("buffers")).map_err(io)?;

    let world_size = 100.0f32;
    let cell = world_size / (n as f32 - 1.0);
    let origin = [-world_size * 0.5, -world_size * 0.5];
    let height_scale = 12.0f32;
    let sea_level = 0.0f32;

    // Flusslauf: x als Funktion von z, Welt-Einheiten.
    let river_x = |z: f32| 8.0 * (z * 0.06).sin() + 3.0 * (z * 0.17).cos();
    let height = |x: f32, z: f32| -> f32 {
        // Nord (−z) hoch, Süd (+z) unter dem Meeresspiegel.
        let slope = 0.9 - (z + 50.0) / 100.0 * 1.4;
        let ridge = 0.9 * (-((z + 30.0) / 14.0).powi(2)).exp() * (1.0 + 0.4 * (x * 0.15).sin());
        let peak = 1.2 * (-(((x - 22.0).powi(2) + (z + 28.0).powi(2)) / 90.0)).exp();
        let hills = 0.08 * (x * 0.4).sin() * (z * 0.33).cos();
        let d = (x - river_x(z)).abs();
        let valley = 0.35 * (-(d / 6.0).powi(2)).exp();
        slope + ridge + peak + hills - valley
    };

    // Ein See in einer flachen Senke der Ebene, sonst filled = heights.
    let lake = height(-25.0, 25.0) + 0.02;
    let mut heights = Vec::with_capacity(n * n);
    let mut filled = Vec::with_capacity(n * n);
    let mut color = Vec::with_capacity(n * n * 4);
    for j in 0..n {
        for i in 0..n {
            let (x, z) = (origin[0] + i as f32 * cell, origin[1] + j as f32 * cell);
            let h = height(x, z);
            heights.push(h);
            let near = (x + 25.0).powi(2) + (z - 25.0).powi(2) < 40.0;
            filled.push(if near { h.max(lake) } else { h });
            let rgb: [f32; 3] = if h < sea_level + 0.03 {
                [0.76, 0.70, 0.52] // Sand
            } else if h > 1.6 {
                [0.92, 0.93, 0.95] // Schnee
            } else if h > 1.0 {
                [0.45, 0.42, 0.40] // Fels
            } else {
                [0.22, 0.34, 0.14] // Wiese
            };
            color.extend(rgb.iter().map(|c| (c * 255.0) as u8));
            color.push(0);
        }
    }

    // Band entlang des Flusses (Dreiecksliste) und ein breiterer Uferstreifen.
    let strip = |half: f32, lift: f32| -> (Vec<f32>, Vec<i32>) {
        let mut verts = Vec::new();
        let mut idx = Vec::new();
        let steps = 120;
        for s in 0..=steps {
            let z = -20.0 + s as f32 * 70.0 / steps as f32;
            let x = river_x(z);
            let dz = 0.01;
            let (tx, tz) = (river_x(z + dz) - x, dz);
            let len = (tx * tx + tz * tz).sqrt();
            let (nx, nz) = (tz / len, -tx / len);
            for side in [-1.0f32, 1.0] {
                let (px, pz) = (x + side * half * nx, z + side * half * nz);
                let y = height(x, z).max(sea_level) * height_scale + lift;
                verts.extend([px, y, pz]);
            }
            if s > 0 {
                let b = 2 * s - 2;
                idx.extend([b, b + 1, b + 2, b + 1, b + 3, b + 2]);
            }
        }
        (verts, idx)
    };
    let (ribbon_verts, ribbon_indices) = strip(1.2, 0.05);
    let (corridor_verts, corridor_indices) = strip(2.4, 0.0);
    let ribbon_colors: Vec<f32> = (0..ribbon_verts.len() / 3).flat_map(|_| [0.1, 0.3, 0.4, 1.0]).collect();

    let mut buffers = BTreeMap::new();
    let mut put = |name: &str, dtype: &str, shape: Vec<usize>, bytes: &[u8]| -> Result<(), SceneError> {
        let source = if name.starts_with("sim_") { "sim" } else { "synth" };
        let file = format!("buffers/{name}.bin");
        std::fs::write(dir.join(&file), bytes).map_err(io)?;
        buffers.insert(
            name.to_string(),
            BufferDesc { file, dtype: dtype.into(), shape, source: source.into(), desc: String::new() },
        );
        Ok(())
    };
    put("heights", "f32", vec![n, n, 1], bytemuck::cast_slice(&heights))?;
    put("color", "u8", vec![n, n, 4], &color)?;
    // Übrige Raster eines echten Exports, leer: jedes Modul findet seine Felder.
    put("filled", "f32", vec![n, n], bytemuck::cast_slice(&filled))?;
    for (names, dtype, shape) in EMPTY_FIELDS {
        let shape: Vec<usize> = [&[n, n], *shape].concat();
        let zero = vec![0u8; shape.iter().product::<usize>() * DType::parse(dtype).expect("bekannt").size()];
        for name in names.split_whitespace() {
            put(name, dtype, shape.clone(), &zero)?;
        }
    }
    // −1 = keine Bank; 0 hieße „ganze Welt gerade abgelagert".
    put("sim_barAge", "f32", vec![n, n], bytemuck::cast_slice(&vec![-1.0f32; n * n]))?;
    // Derselbe Lauf als Mittellinie der Sim (Zellkoordinaten, Quelle → Mündung).
    let nodes: Vec<f32> = (0..=90)
        .flat_map(|k| {
            let z = -20.0 + k as f32 * 0.75;
            [(river_x(z) - origin[0]) / cell, (z - origin[1]) / cell]
        })
        .collect();
    let discharge: Vec<f32> = (0..nodes.len() / 2).map(|k| 400.0 + 40.0 * k as f32).collect();
    put("sim_meander_cell", "f32", vec![nodes.len() / 2, 2], bytemuck::cast_slice(&nodes))?;
    put("sim_meander_discharge", "f32", vec![discharge.len()], bytemuck::cast_slice(&discharge))?;
    put("sim_meander_strip_starts", "u32", vec![2], bytemuck::cast_slice(&[0u32, discharge.len() as u32]))?;
    put("ribbon_verts", "f32", vec![ribbon_verts.len() / 3, 3], bytemuck::cast_slice(&ribbon_verts))?;
    put("ribbon_colors", "f32", vec![ribbon_colors.len() / 4, 4], bytemuck::cast_slice(&ribbon_colors))?;
    put("ribbon_indices", "i32", vec![ribbon_indices.len()], bytemuck::cast_slice(&ribbon_indices))?;
    put("corridor_verts", "f32", vec![corridor_verts.len() / 3, 3], bytemuck::cast_slice(&corridor_verts))?;
    put("corridor_indices", "i32", vec![corridor_indices.len()], bytemuck::cast_slice(&corridor_indices))?;

    let mesh = |pairs: &[(&str, &str)], indices: &str| MeshDesc {
        attributes: pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
        indices: indices.into(),
        desc: String::new(),
    };
    let meshes = BTreeMap::from([
        ("ribbon".to_string(), mesh(&[("position", "ribbon_verts"), ("color", "ribbon_colors")], "ribbon_indices")),
        ("corridor".to_string(), mesh(&[("position", "corridor_verts")], "corridor_indices")),
    ]);

    let manifest = Manifest {
        format: FORMAT.into(),
        version: VERSION,
        source: json!({ "synth": true }),
        world: World {
            seed: 0,
            year: 0.0,
            n,
            world_size,
            sea_level,
            height_scale,
            height_floor: heights.iter().copied().fold(f32::MAX, f32::min),
            height_ceiling: heights.iter().copied().fold(f32::MIN, f32::max),
            grid_origin: origin,
            cell,
            axes: "godot".into(),
        },
        camera: Camera {
            world_from_camera: look_at([18.0, 30.0, 62.0], [0.0, 4.0, -5.0]),
            fov_y_deg: 50.0,
            projection: None,
            near: 0.05,
            far: 1000.0,
            viewport: [960, 540],
            render_scale: 1.0,
            quality: "synth".into(),
            orbit: serde_json::Value::Null,
        },
        light: Light::default(),
        calibration: serde_json::Value::Null,
        buffers,
        meshes,
    };
    let text = serde_json::to_string_pretty(&manifest).expect("Manifest serialisierbar");
    std::fs::write(dir.join("manifest.json"), text).map_err(io)
}

/// Namen, dtype, Komponenten-Achse (EXPORT_FORMAT.md § Sim-Felder und Frame-Puffer).
const EMPTY_FIELDS: &[(&str, &str, &[usize])] = &[
    ("surface cover water", "u8", &[4]),
    ("flow protect forest", "u8", &[]),
    ("plume", "f32", &[]),
    (
        "sim_h sim_rock sim_sed sim_upliftBase sim_rain sim_rainWeight sim_lithHardness sim_lithErodeK sim_lithBed \
         sim_lithProvince sim_temperature sim_snow sim_ice sim_veg sim_riparian sim_hf sim_waterLevel \
         sim_lakeBalance sim_saltCrust sim_endorheicInflow sim_area sim_areaMFD sim_streamMap sim_streamRate \
         sim_disturb sim_regenPending sim_flowWeight",
        "f32",
        &[],
    ),
    ("sim_vegClass sim_endorheicBasin sim_playaBed sim_isChannel sim_underIce", "u8", &[]),
    ("sim_receiver sim_floodParent sim_strahler", "i32", &[]),
];

/// Kamera → Welt (spaltenweise 4×4) für eine Kamera in `eye`, die auf
/// `target` blickt; Godot-Konvention: Blick entlang −Z, +Y oben.
pub(crate) fn look_at(eye: [f32; 3], target: [f32; 3]) -> [f32; 16] {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let norm = |a: [f32; 3]| {
        let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
        [a[0] / l, a[1] / l, a[2] / l]
    };
    let cross =
        |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let back = norm(sub(eye, target));
    let right = norm(cross([0.0, 1.0, 0.0], back));
    let up = cross(back, right);
    [
        right[0], right[1], right[2], 0.0, //
        up[0], up[1], up[2], 0.0, //
        back[0], back[1], back[2], 0.0, //
        eye[0], eye[1], eye[2], 1.0,
    ]
}

/// Die Szene mit gerader Küste quer durch die Welt, davor flaches, dann tiefes Meer und vor der Mündung (x ≈ 4, z = 12)
/// eine Platte, aus der ein Delta wird.
pub fn with_delta(n: usize) -> crate::Scene {
    static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rr-synth-delta-{}-{count}", std::process::id()));
    write(&dir, n).expect("Synth-Szene");
    let mut scene = crate::Scene::load(&dir).expect("Synth-Szene");
    let _ = std::fs::remove_dir_all(&dir);
    let w = scene.manifest.world.clone();
    let up = |k: usize| {
        let [x, z] = [w.grid_origin[0] + (k % w.n) as f32 * w.cell, w.grid_origin[1] + (k / w.n) as f32 * w.cell];
        match (z - 12.0) / w.cell {
            _ if ((x - 3.5) / 3.5).hypot((z - 18.6) / 3.8) < 1.0 => 0.02,
            off if off < 0.0 => 0.03 - 0.06 * off,
            off => -(0.15 * off).min(0.3).max(0.12 * (off - 14.0)).min(3.0),
        }
    };
    for name in ["heights", "filled"] {
        let h: Vec<f32> = (0..w.n * w.n).map(|k| w.sea_level + up(k) / w.height_scale).collect();
        scene.buffers.get_mut(name).expect("Höhen").bytes = bytemuck::cast_slice(&h).to_vec();
    }
    scene
}
