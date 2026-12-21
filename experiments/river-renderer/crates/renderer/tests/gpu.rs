//! Mit GPU (nur mit `RR_GPU_TESTS=1`, sonst übersprungen): Synth-Szene
//! offscreen rendern, Bild ist nicht leer, Himmel oben, Gelände unten;
//! Shader neu laden klappt.

use renderer::{Camera, Gpu, Offscreen, Renderer};

#[test]
fn synth_scene_renders() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        eprintln!("übersprungen: RR_GPU_TESTS=1 setzen, um GPU-Tests zu fahren");
        return;
    }
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let scene = scene::Scene::load(&dir).unwrap();
    let camera = Camera::from_scene(&scene.manifest.camera);
    let size = [320, 180];
    let gpu = Gpu::headless().unwrap();
    let mut r = Renderer::new(
        &gpu,
        scene,
        renderer::default_switches(),
        &renderer::default_shader_dir(),
        Offscreen::FORMAT,
        size,
    )
    .unwrap();
    let off = Offscreen::new(&gpu.device, size);
    r.render(&gpu, &camera, 0.0, 0.0, &off.view);
    let px = off.read(&gpu);
    let at = |x: usize, y: usize| &px[(y * size[0] as usize + x) * 4..][..3];
    let sky = at(160, 2);
    let ground = at(160, 120);
    assert!(sky[2] > sky[0], "Himmel oben bläulich: {sky:?}");
    assert_ne!(sky, ground, "Gelände unterscheidet sich vom Himmel");
    r.reload_shaders(&gpu).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
