//! Loader-Wächter: die Synth-Szene lädt, und jeder im Format genannte
//! Ablehnungsgrund wird mit klarer Meldung abgelehnt.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{Scene, SceneError, synth};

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

#[test]
fn synth_scene_loads() {
    let t = TempScene::new();
    let scene = Scene::load(t.path()).unwrap();
    assert_eq!(scene.manifest.world.n, 32);
    assert_eq!(scene.buffer("heights").unwrap().f32s().unwrap().len(), 32 * 32);
    let (pos, idx) = scene.mesh("ribbon").unwrap();
    assert!(!pos.is_empty() && idx.len() % 3 == 0);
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
