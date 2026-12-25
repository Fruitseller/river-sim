//! Zwischenbild-Betrieb an einer echten Szene (nur mit `RR_GPU_TESTS=1`). MetalFX prüft er nur, wo Gerät und System es
//! können.

use std::sync::Arc;

use glam::Mat4;
use renderer::between::{Flow, Moment, Picture, Plan, Verdict, Why, along};
use renderer::timer::Work;
use renderer::{Camera, Gpu, Offscreen, Renderer};

const SIZE: [u32; 2] = [640, 360];
const HZ60: f32 = 1.0 / 60.0;

fn gpu() -> Option<Arc<Gpu>> {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        eprintln!("übersprungen: RR_GPU_TESTS=1 setzen, um GPU-Tests zu fahren");
        return None;
    }
    Some(Arc::new(Gpu::headless().unwrap()))
}

fn plan(pictures: u32) -> Option<Plan> {
    Some(Plan { pictures, interval: HZ60 })
}

fn moment(camera: Camera, follows: bool) -> Moment {
    Moment {
        camera,
        reach: 40.0,
        size: SIZE,
        world: 1,
        state: 1,
        running: false,
        speed: 0,
        jumping: false,
        stroking: false,
        strikes: 0,
        still: false,
        follows,
        gap: HZ60,
    }
}

/// Mittlerer Unterschied je Byte.
fn apart(a: &[u8], b: &[u8]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / a.len() as f64
}

/// Ein echtes Bild kommt so auf die Fläche, als hätte der Renderer gleich dorthin gezeichnet.
#[test]
fn a_real_picture_arrives_unchanged() {
    let Some(gpu) = gpu() else { return };
    let mut flow = Flow::new(&gpu, Offscreen::FORMAT, true).unwrap();
    let off = Offscreen::new(&gpu.device, SIZE);
    let clear = |view: &wgpu::TextureView, v: f64| {
        let color = wgpu::Color { r: v, g: v * v, b: 1.0 - v, a: 1.0 };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(color), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        gpu.queue.submit([encoder.finish()]);
    };
    let camera = Camera { world_from_camera: Mat4::IDENTITY, fov_y: 1.0, near: 0.1, far: 100.0 };
    for v in [0.0, 0.001, 0.02, 0.18, 0.5, 0.73, 1.0] {
        clear(&flow.target(SIZE, 0.0), v);
        flow.judge(Some(moment(camera, false)), None, None, false);
        flow.show(Picture::Real, &off.view);
        let through = off.read(&gpu);
        clear(&off.view, v);
        assert_eq!(through, off.read(&gpu), "{v}");
    }
    renderer::gpu::check_errors().unwrap();
}

/// Eine Kamera auf einer Bahn: `at` in echten Bildern.
struct Path {
    start: Camera,
    /// Drehung je echtem Bild (rad): zur Seite, nach oben.
    turn: [f32; 2],
}

impl Path {
    fn camera(&self, at: f32) -> Camera {
        let turned = Mat4::from_rotation_y(self.turn[0] * at) * Mat4::from_rotation_x(self.turn[1] * at);
        Camera { world_from_camera: self.start.world_from_camera * turned, ..self.start }
    }
}

struct Rig {
    gpu: Arc<Gpu>,
    r: Renderer,
    off: Offscreen,
}

impl Rig {
    /// `name`: Die Tests laufen im selben Prozess nebeneinander, jeder braucht seinen Ordner.
    fn new(gpu: &Arc<Gpu>, name: &str) -> (Rig, Camera) {
        Rig::with(gpu, name, &["between=1"])
    }

    fn with(gpu: &Arc<Gpu>, name: &str, sets: &[&str]) -> (Rig, Camera) {
        let dir = std::env::temp_dir().join(format!("rr-between-{name}-{}", std::process::id()));
        scene::synth::write(&dir, 64).unwrap();
        let scene = scene::Scene::load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let camera = Camera::from_scene(&scene.manifest.camera);
        let mut switches = renderer::default_switches();
        sets.iter().for_each(|s| switches.set_from_arg(s).unwrap());
        let shaders = renderer::resources::shaders();
        let r = Renderer::new(gpu, scene, switches, &shaders, Offscreen::FORMAT, SIZE).unwrap();
        (Rig { gpu: gpu.clone(), r, off: Offscreen::new(&gpu.device, SIZE) }, camera)
    }

    /// Zeichnet nach `flow` und lässt ihn urteilen.
    fn draw(&mut self, flow: &mut Flow, camera: &Camera, k: usize, plan: Option<Plan>) -> Verdict {
        let now = self.begin(flow, camera, k);
        self.decide(flow, now, plan)
    }

    /// Zeichnet nach `flow`, mit `halves` erst zur Hälfte. Wie im Spiel steht der [`Moment`] schon jetzt fest.
    fn begin(&mut self, flow: &mut Flow, camera: &Camera, k: usize) -> Moment {
        let view = flow.target(SIZE, 0.0);
        self.r.render(&self.gpu, camera, k as f32 * HZ60, HZ60, &view);
        moment(*camera, self.r.follows())
    }

    fn decide(&mut self, flow: &mut Flow, now: Moment, plan: Option<Plan>) -> Verdict {
        self.r.finish(&self.gpu);
        assert!(flow.wait(), "der eigene Interpolator entsteht nicht");
        flow.judge(Some(now), Some(&self.r), plan, false)
    }

    fn read(&self, flow: &mut Flow, which: Picture) -> Vec<u8> {
        flow.show(which, &self.off.view);
        flow.shown();
        self.off.read(&self.gpu)
    }
}

/// Wer den Schalter nicht anfasst, bekommt keinen Shader mehr. Geht er später an, kommt nach, was MetalFX braucht.
#[test]
fn motion_for_metalfx_comes_with_the_switch() {
    let Some(gpu) = gpu() else { return };
    let (mut rig, camera) = Rig::with(&gpu, "schalter", &["between=0"]);
    let there = cfg!(target_os = "macos");
    for (name, on) in [("between", 1.0), ("metalfx", 2.0)] {
        let made = gpu.programs.made();
        let mut render = |value| {
            rig.r.switches.set(name, value).unwrap();
            rig.r.render(&gpu, &camera, 0.0, HZ60, &rig.off.view);
            (rig.r.moved().is_some() || rig.r.metalfx(), gpu.programs.made() > made)
        };
        assert_eq!(render(0.0), (false, false), "{name}");
        assert_eq!(render(on), (there, there), "{name}");
        assert_eq!(render(0.0), (false, there), "{name}");
    }
    renderer::gpu::check_errors().unwrap();
}

/// Nach dem Anfang und nach einem Schnitt fehlen die Zwischenbilder genau einmal. Danach ist jedes wirklich eins:
/// MetalFX gibt am Anfang einer Folge das neue echte Bild zurück.
#[test]
fn a_cut_costs_one_picture_between() {
    let Some(gpu) = gpu() else { return };
    let (mut rig, start) = Rig::new(&gpu, "schnitt");
    let path = Path { start, turn: [0.012, 0.0] };
    // Zuletzt löst auch MetalFX das Bild auf.
    for (metal, upscaler) in [(true, 0.0), (false, 0.0), (true, 2.0)] {
        rig.r.switches.set("metalfx", upscaler).unwrap();
        let mut flow = Flow::new(&gpu, Offscreen::FORMAT, metal).unwrap();
        let mut before = Vec::new();
        for k in 0..10 {
            let camera = path.camera(k as f32 + if k >= 5 { 80.0 } else { 0.0 });
            let verdict = rig.draw(&mut flow, &camera, k, plan(1));
            let wanted = match k {
                0 => Verdict::Begin(Why::Start),
                5 => Verdict::Begin(Why::Cut),
                _ => Verdict::Between,
            };
            assert_eq!(verdict, wanted, "MetalFX {metal}, Bild {k}");
            let now = rig.read(&mut flow, Picture::Real);
            if verdict == Verdict::Between {
                let middle = rig.read(&mut flow, Picture::Middle(0.5));
                let [old, new, whole] =
                    [(&before, &middle), (&middle, &now), (&before, &now)].map(|(a, b)| apart(a, b));
                assert!(old.min(new) > 0.25 * whole, "MetalFX {metal}, Bild {k}: {old:.2} {new:.2} {whole:.2}");
            }
            before = now;
        }
        rig.read(&mut flow, Picture::Real);
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let mut seen = Vec::new();
        for _ in 0..3 {
            seen.extend(flow.take_times());
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        }
        for work in [Work::Inputs, Work::Show] {
            assert!(seen.iter().any(|(w, done)| *w == work && done.end > done.from), "MetalFX {metal}: {work:?}");
        }
        let by_metal = metal && renderer::metalfx::support(&gpu.device).between;
        assert_eq!(seen.iter().any(|(w, _)| *w == Work::Middle), by_metal);
        // Ohne Welt im Bild und nach einer anderen Größe beginnt es von vorn.
        flow.target(SIZE, 0.0);
        assert_eq!(flow.judge(None, None, plan(1), false), Verdict::Real(Why::Loading));
        assert!(flow.camera(Picture::Real).is_none());
        flow.target([320, 180], 0.0);
        assert!(!flow.fits(SIZE));
        assert_eq!(rig.r.metalfx(), upscaler > 0.0 && renderer::metalfx::support(&gpu.device).temporal);
    }
    renderer::gpu::check_errors().unwrap();
}

/// Fällt MetalFX mitten in einem Bild aus, steht noch das vorige da: Dazwischen gibt es nichts, auch wenn das Spiel vor
/// der zweiten Hälfte noch nichts davon weiß.
#[test]
fn a_picture_metalfx_did_not_finish_is_no_new_one() {
    let Some(gpu) = gpu() else { return };
    if !renderer::metalfx::support(&gpu.device).temporal {
        return;
    }
    let (mut rig, start) = Rig::with(&gpu, "ausfall", &["between=1", "metalfx=2"]);
    rig.r.halves = true;
    let path = Path { start, turn: [0.012, 0.0] };
    let mut flow = Flow::new(&gpu, Offscreen::FORMAT, false).unwrap();
    for k in 0..8 {
        let now = rig.begin(&mut flow, &path.camera(k as f32), k);
        if k == 5 {
            assert!(now.follows);
            rig.r.give_up_metalfx();
        }
        let wanted = match k {
            0 => Verdict::Begin(Why::Start),
            // Danach beginnt das TAAU ohne Verlauf.
            5 | 6 => Verdict::Begin(Why::History),
            _ => Verdict::Between,
        };
        assert_eq!(rig.decide(&mut flow, now, plan(1)), wanted, "Bild {k}");
    }
    renderer::gpu::check_errors().unwrap();
}

/// Das Zwischenbild gegen das, was der Renderer aus der Kamera an dieser Stelle zeichnet: Es kommt ihm deutlich näher
/// als beide echten Bilder, nur gemischt. Mit falschem Vorzeichen, falscher Einheit oder vertauschter Phase läge es
/// weiter weg. Der Schwenk prüft die waagerechte, die Neigung die senkrechte Achse.
#[test]
fn a_picture_between_shows_what_lies_between() {
    let Some(gpu) = gpu() else { return };
    let [(mut rig, start), (mut truth, _)] = ["mitte", "wahrheit"].map(|name| Rig::new(&gpu, name));
    let has_metal = renderer::metalfx::support(&gpu.device).between;
    const LAST: usize = 9;
    let mut worst = Vec::new();
    // Zuletzt dasselbe mit Bildern, die MetalFX aufgelöst hat.
    for (turn, upscaler) in [([0.015, 0.0], 0.0), ([0.0, 0.015], 0.0), ([0.015, 0.0], 2.0), ([0.0, 0.015], 2.0)] {
        for t in [&mut rig, &mut truth] {
            t.r.switches.set("metalfx", upscaler).unwrap();
        }
        let path = Path { start, turn };
        for (metal, n) in [(true, 1), (false, 1), (false, 2)] {
            if metal && !has_metal {
                continue;
            }
            // Was wirklich dazwischen läge, mit einem Verlauf auf derselben Bahn.
            let steps = n as usize + 1;
            let mut wanted = Vec::new();
            for k in 0..LAST * steps {
                let at = k as f32 / steps as f32;
                let (time, dt) = (at * HZ60, HZ60 / steps as f32);
                truth.r.render(&gpu, &path.camera(at), time, dt, &truth.off.view);
                if k > (LAST - 1) * steps {
                    wanted.push(truth.off.read(&gpu));
                }
            }
            let mut flow = Flow::new(&gpu, Offscreen::FORMAT, metal).unwrap();
            let mut before = Vec::new();
            for k in 0..=LAST {
                let verdict = rig.draw(&mut flow, &path.camera(k as f32), k, plan(n));
                if k < LAST {
                    before = rig.read(&mut flow, Picture::Real);
                } else {
                    assert_eq!(verdict, Verdict::Between);
                }
            }
            // Die letzten beiden echten sind LAST − 1 und LAST; `wanted` liegt dazwischen.
            let now = rig.read(&mut flow, Picture::Real);
            for (k, wanted) in wanted.iter().enumerate() {
                let t = (k + 1) as f32 / steps as f32;
                let mixed: Vec<u8> = before
                    .iter()
                    .zip(&now)
                    .map(|(a, b)| (*a as f32 * (1.0 - t) + *b as f32 * t).round() as u8)
                    .collect();
                let got = rig.read(&mut flow, Picture::Middle(t));
                let [got, mixed] = [got, mixed].map(|p| apart(&p, wanted));
                eprintln!(
                    "Drehung {turn:?}, metalfx={upscaler}, MetalFX dazwischen {metal}, Phase {t:.2}: {got:.2}, gemischt {mixed:.2}"
                );
                worst.push(got / mixed);
                let camera = flow.camera(Picture::Middle(t)).unwrap();
                let there = along(&path.camera((LAST - 1) as f32), &path.camera(LAST as f32), t);
                assert!(camera.world_from_camera.abs_diff_eq(there.world_from_camera, 1e-5));
            }
        }
    }
    renderer::gpu::check_errors().unwrap();
    assert!(worst.iter().all(|w| *w < 0.8), "{worst:.2?}");
}
