//! Loader-Wächter: die Synth-Szene lädt, und jeder im Format genannte
//! Ablehnungsgrund wird mit klarer Meldung abgelehnt.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{Camera, Light, Scene, SceneError, synth};

/// Frisches Verzeichnis mit Synth-Szene; wird beim Drop gelöscht.
struct TempScene(PathBuf);

impl TempScene {
    fn new() -> TempScene {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "rr-scene-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        synth::write(&dir, 32).expect("Synth-Szene schreibbar");
        TempScene(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// Manifest als JSON ändern und zurückschreiben.
    fn edit_manifest(&self, f: impl FnOnce(&mut serde_json::Value)) {
        let p = self.0.join("manifest.json");
        let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        f(&mut v);
        std::fs::write(&p, serde_json::to_string(&v).unwrap()).unwrap();
    }
}

impl Drop for TempScene {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn load_err(t: &TempScene) -> SceneError {
    Scene::load(t.path()).expect_err("Szene hätte abgelehnt werden müssen")
}

/// Raster kommen zeilenweise von Nord nach Süd an, Meshes als (x, y, z). Der Lauf ist von Hand
/// gerechnet: 8·sin(0,06 z) + 3·cos(0,17 z) ist −10,36 bei z = −20 und −0,68 bei z = 50.
#[test]
fn synth_scene_loads() {
    let t = TempScene::new();
    let scene = Scene::load(t.path()).unwrap();
    assert_eq!(scene.manifest.world.n, 32);
    let heights = scene.buffer("heights").unwrap().f32s().unwrap();
    assert!(heights[..32].iter().all(|&h| h > 0.0), "Nordrand ist Land: {:?}", &heights[..32]);
    assert!(heights[31 * 32..].iter().all(|&h| h < 0.0), "Südrand ist Meer: {:?}", &heights[31 * 32..]);
    let (pos, idx) = scene.mesh("ribbon").unwrap();
    assert_eq!((pos.len(), idx.len()), (2 * 121, 6 * 120));
    for (pair, x, z) in [(&pos[..2], -10.36, -20.0), (&pos[240..], -0.68, 50.0)] {
        let [a, b] = [pair[0], pair[1]];
        let middle = [(a[0] + b[0]) / 2.0, (a[2] + b[2]) / 2.0];
        assert!((middle[0] - x).hypot(middle[1] - z) < 0.02, "{middle:?} statt [{x}, {z}]");
    }
}

/// Aus Speicher-Puffern entsteht dieselbe Szene wie aus dem Ordner, nur ohne Meshes.
#[test]
fn parts_make_the_same_scene_as_files() {
    let t = TempScene::new();
    let disk = Scene::load(t.path()).unwrap();
    let m = &disk.manifest;
    let parts = || disk.buffers.values().cloned().collect::<Vec<_>>();
    let build = |parts| Scene::from_parts(m.world.clone(), m.camera.clone(), m.light.clone(), parts);
    let live = build(parts()).unwrap();
    assert_eq!(live.buffers, disk.buffers);
    let fields = |s: &Scene| crate::channel::fields(s, &crate::channel::Params { res: 256, ..Default::default() });
    assert_eq!(fields(&live).unwrap().level, fields(&disk).unwrap().level);
    for (name, desc) in &live.manifest.buffers {
        let file = &m.buffers[name];
        assert_eq!((&desc.dtype, &desc.shape, &desc.source), (&file.dtype, &file.shape, &file.source), "{name}");
    }

    // Und zurück auf die Platte.
    let copy = t.path().join("kopie");
    live.save(&copy).unwrap();
    assert_eq!(Scene::load(&copy).unwrap().buffers, live.buffers);

    let broken = |change: &dyn Fn(&mut Vec<crate::Buffer>)| {
        let mut p = parts();
        change(&mut p);
        build(p).expect_err("hätte abgelehnt werden müssen")
    };
    let heights = |p: &mut Vec<crate::Buffer>| p.iter().position(|b| b.name == "heights").unwrap();
    let e = broken(&|p| p.retain(|b| b.name != "heights"));
    assert!(matches!(e, SceneError::MissingBuffer { .. }), "{e}");
    let e = broken(&|p| {
        let k = heights(p);
        p[k].bytes.truncate(8)
    });
    assert!(matches!(e, SceneError::SizeMismatch { found: 8, .. }), "{e}");
    let e = broken(&|p| {
        let k = heights(p);
        p[k].shape = vec![16, 64];
    });
    assert!(matches!(e, SceneError::Invalid { .. }), "{e}");
    let e = broken(&|p| p.push(p[0].clone()));
    assert!(e.to_string().contains("doppelt"), "{e}");
}

/// Der Seespiegel eines Pakets stammt vom Anfang des letzten Sim-Schritts. Jede Szene hält nur, was
/// ihr Boden hält, gleich wer `filled` danach liest; der See der Synth-Szene bleibt Bit für Bit.
#[test]
fn a_scene_holds_no_water_its_ground_cannot() {
    let t = TempScene::new();
    let scene = Scene::load(t.path()).unwrap();
    let field = |s: &Scene, name: &str| s.buffer(name).unwrap().f32s().unwrap();
    let (before, lake) = (field(&scene, "heights"), field(&scene, "filled"));
    assert!(lake.iter().zip(&before).any(|(f, h)| f > h), "die Synth-Szene hat einen See");
    let file = std::fs::read(t.path().join("buffers/filled.bin")).unwrap();
    assert!(scene.buffer("filled").unwrap().bytes == file, "der See der Synth-Szene hat sich beim Laden verändert");
    // Der Schritt trägt überall gleich viel ab: Ringsum läuft alles ins Meer, kein Zentimeter bleibt.
    let mut parts: Vec<_> = scene.buffers.values().cloned().collect();
    let worn: Vec<f32> = before.iter().map(|h| h - 0.02).collect();
    let set = |parts: &mut Vec<crate::Buffer>, name: &str, v: &[f32]| {
        let b = parts.iter_mut().find(|b| b.name == name).unwrap();
        b.bytes = bytemuck::cast_slice(v).to_vec();
    };
    set(&mut parts, "heights", &worn);
    set(&mut parts, "filled", &before);
    let world = scene.manifest.world.clone();
    let sea = world.sea_level;
    let camera = Camera::overview(&world, sea * world.height_scale);
    let after = Scene::from_parts(world, camera, Light::fixed(), parts).unwrap();
    let ghosts = |f: &[f32]| f.iter().zip(&worn).filter(|(f, h)| **f > sea + 1e-3 && *f - *h > 0.01).count();
    let left = ghosts(&field(&after, "filled"));
    assert!(ghosts(&before) > 200 && left * 20 < ghosts(&before), "{left} von {} Zellen", ghosts(&before));
}

/// Die feste Sonne steht 26° hoch, die Kamera über der Welt.
#[test]
fn live_light_and_camera_are_usable() {
    let d = Light::fixed().sun_direction;
    assert!((d.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1e-6);
    assert!((d[1] - 26f32.to_radians().sin()).abs() < 1e-6 && d[0] < 0.0 && d[2] > 0.0, "{d:?}");
    let t = TempScene::new();
    let world = Scene::load(t.path()).unwrap().manifest.world;
    let m = Camera::overview(&world, 3.0).world_from_camera;
    assert!(m.iter().all(|v| v.is_finite()) && m[13] > 3.0 && m[9] > 0.0, "{m:?}");
}

#[test]
fn rejects_missing_file() {
    let t = TempScene::new();
    std::fs::remove_file(t.path().join("buffers/color.bin")).unwrap();
    let e = load_err(&t);
    assert!(matches!(&e, SceneError::MissingFile { buffer, .. } if buffer == "color"), "{e}");
    assert!(e.to_string().contains("color.bin"), "{e}");
}

#[test]
fn rejects_wrong_size() {
    let t = TempScene::new();
    let p = t.path().join("buffers/heights.bin");
    let mut bytes = std::fs::read(&p).unwrap();
    bytes.truncate(bytes.len() - 4);
    std::fs::write(&p, bytes).unwrap();
    let e = load_err(&t);
    match &e {
        SceneError::SizeMismatch { buffer, expected, found, .. } => {
            assert_eq!(buffer, "heights");
            assert_eq!((*expected, *found), (32 * 32 * 4, 32 * 32 * 4 - 4));
        }
        _ => panic!("falscher Fehler: {e}"),
    }
    assert!(e.to_string().contains("4096") && e.to_string().contains("4092"), "{e}");
}

#[test]
fn rejects_unknown_dtype() {
    let t = TempScene::new();
    t.edit_manifest(|v| v["buffers"]["color"]["dtype"] = "f64".into());
    let e = load_err(&t);
    assert!(matches!(&e, SceneError::UnknownDtype { buffer, dtype } if buffer == "color" && dtype == "f64"), "{e}");
}

#[test]
fn rejects_index_out_of_range() {
    let t = TempScene::new();
    let p = t.path().join("buffers/ribbon_indices.bin");
    let mut idx: Vec<i32> = bytemuck::pod_collect_to_vec(&std::fs::read(&p).unwrap());
    idx[5] = 100_000;
    std::fs::write(&p, bytemuck::cast_slice(&idx)).unwrap();
    let e = load_err(&t);
    assert!(matches!(&e, SceneError::IndexOutOfRange { mesh, at: 5, index: 100_000, .. } if mesh == "ribbon"), "{e}");
}

#[test]
fn rejects_negative_index() {
    let t = TempScene::new();
    let p = t.path().join("buffers/corridor_indices.bin");
    let mut idx: Vec<i32> = bytemuck::pod_collect_to_vec(&std::fs::read(&p).unwrap());
    idx[0] = -1;
    std::fs::write(&p, bytemuck::cast_slice(&idx)).unwrap();
    let e = load_err(&t);
    assert!(e.to_string().contains("negativer Index"), "{e}");
}

#[test]
fn rejects_foreign_version() {
    let t = TempScene::new();
    t.edit_manifest(|v| v["version"] = 2.into());
    let e = load_err(&t);
    assert!(matches!(e, SceneError::Version { found: 2, expected: 1 }), "{e}");
}

#[test]
fn rejects_foreign_format() {
    let t = TempScene::new();
    t.edit_manifest(|v| v["format"] = "something-else".into());
    assert!(matches!(load_err(&t), SceneError::Format { .. }));
}

#[test]
fn rejects_mesh_with_unknown_buffer() {
    let t = TempScene::new();
    t.edit_manifest(|v| v["meshes"]["ribbon"]["indices"] = "nope".into());
    let e = load_err(&t);
    assert!(matches!(&e, SceneError::MissingBuffer { buffer, .. } if buffer == "nope"), "{e}");
}

#[test]
fn rejects_grid_of_wrong_shape() {
    let t = TempScene::new();
    // Gleiche Bytezahl, falsche Form: 16×64 statt 32×32.
    t.edit_manifest(|v| v["buffers"]["heights"]["shape"] = serde_json::json!([16, 64, 1]));
    let e = load_err(&t);
    assert!(e.to_string().contains("heights"), "{e}");
}
