//! Tests des ganzen Renderers mit GPU (nur mit `RR_GPU_TESTS=1`, sonst übersprungen; was `#[ignore]` trägt, läuft
//! auf Verlangen auch ohne): meist die Synth-Szene offscreen, einzelne auch gegen einen Export (`RR_TEST_EXPORT`).

use std::sync::Arc;

use glam::{Mat4, Vec3};
use renderer::fields::lift::Stroke;
use renderer::{Camera, Gpu, Offscreen, Renderer};

const SIZE: [u32; 2] = [320, 180];

struct Rig {
    gpu: Arc<Gpu>,
    r: Renderer,
    off: Offscreen,
    camera: Camera,
}

/// Ein eigenes Gerät je Aufruf, die Tests teilen sich keins. Ein gemeinsames übersetzte zwar nur einmal, dafür stünden alle an
/// einer Warteschlange: Die ganze Datei brauchte so 59 statt 49 s (M4 Max, je ein Lauf).
fn device() -> Arc<Gpu> {
    Arc::new(Gpu::headless().unwrap())
}

fn rig(name: &str, sets: &[&str]) -> Option<Rig> {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        eprintln!("übersprungen: RR_GPU_TESTS=1 setzen, um GPU-Tests zu fahren");
        return None;
    }
    Some(small_rig(synth(name), sets))
}

fn synth(name: &str) -> scene::Scene {
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-{name}-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let scene = scene::Scene::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    scene
}

/// `name=wert` oder `mood=name`.
fn apply(switches: &mut renderer::Switches, set: &str) {
    match set.strip_prefix("mood=") {
        Some(mood) => renderer::fields::light::set_mood(switches, mood).unwrap(),
        None => switches.set_from_arg(set).unwrap(),
    }
}

/// `mood=tag` ist das helle Licht für Tests, die Helligkeiten zählen: Bei tiefer Sonne ist Schaum golden statt weiß.
fn small_rig(scene: scene::Scene, sets: &[&str]) -> Rig {
    small_rig_on(device(), scene, sets)
}

fn small_rig_on(gpu: Arc<Gpu>, scene: scene::Scene, sets: &[&str]) -> Rig {
    small_rig_from(&renderer::resources::shaders(), gpu, scene, sets)
}

fn small_rig_from(shaders: &std::path::Path, gpu: Arc<Gpu>, scene: scene::Scene, sets: &[&str]) -> Rig {
    let camera = Camera::from_scene(&scene.manifest.camera);
    let mut switches = renderer::default_switches();
    for s in ["height_res=256", "render_scale=1", "taa=0", "bloom=0"].iter().chain(sets) {
        apply(&mut switches, s);
    }
    let r = Renderer::new(&gpu, scene, switches, shaders, Offscreen::FORMAT, SIZE).unwrap();
    let off = Offscreen::new(&gpu.device, SIZE);
    Rig { gpu, r, off, camera }
}

impl Rig {
    fn frame(&mut self, camera: &Camera) -> Vec<u8> {
        self.r.render(&self.gpu, camera, 0.0, 0.0, &self.off.view);
        let px = self.off.read(&self.gpu);
        renderer::gpu::check_errors().unwrap();
        px
    }

    /// Zeichnet, bis kein Feld mehr nachläuft; so viele Bilder hat es gebraucht.
    fn rest(&mut self, camera: &Camera) -> usize {
        let still = |_: &usize| {
            self.frame(camera);
            !self.r.catching_up()
        };
        (1..400).find(still).expect("das Relief kommt nicht zur Ruhe")
    }
}

/// Gleiches Bild. Nicht bitgleich: Pflanzen kommen über atomare Zähler in ihre
/// Listen, bei gleicher Tiefe entscheidet die Reihenfolge. Gemessen an drei Pixeln bis
/// 5 Bytes um höchstens 2, mit `vegetation=0` nie (je 20 Läufe). Rechnet daneben ein zweites
/// Programm auf der GPU, waren es bis 51 Bytes um höchstens 7: Diese Tests brauchen sie allein.
fn assert_same(a: &[u8], b: &[u8], what: &str) {
    let off: Vec<u8> = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).filter(|&d| d > 0).collect();
    let most = off.iter().max().copied().unwrap_or(0);
    assert!(off.len() <= 24 && most <= 6, "{what}: {} Bytes anders, höchstens um {most}", off.len());
}

/// Legt ein Bild ab, wenn `RR_SHOW` einen Ordner nennt.
fn show(name: &str, px: &[u8]) {
    if let Some(dir) = std::env::var_os("RR_SHOW") {
        let file = std::path::Path::new(&dir).join(name);
        image::RgbaImage::from_raw(SIZE[0], SIZE[1], px.to_vec()).unwrap().save(file).unwrap();
    }
}

/// Halbfloat. Normale Zahlen und null genügen hier.
fn half(v: f32) -> u16 {
    let bits = v.to_bits();
    if v == 0.0 { 0 } else { ((bits >> 16) & 0x8000 | (((bits >> 23 & 255) - 112) << 10) | (bits >> 13 & 1023)) as u16 }
}

/// Überall derselbe wandernde Lauf (Halbfloats wie in `drift`), wo zwei gleiche Stände keinen haben.
fn write_drift(gpu: &Gpu, next: &Renderer, texel: [u16; 4]) {
    let drift = &next.fields().get("drift").unwrap().texture;
    assert_eq!([drift.width(), drift.height()], [1; 2], "gleiche Stände haben keinen Versatz");
    gpu.queue.write_texture(
        drift.as_image_copy(),
        bytemuck::cast_slice(&texel),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(8), rows_per_image: None },
        drift.size(),
    );
}

fn at(px: &[u8], x: usize, y: usize) -> [u8; 3] {
    let k = (y * SIZE[0] as usize + x) * 4;
    [px[k], px[k + 1], px[k + 2]]
}

/// Die Testwelt, ihr Land um den Anteil `raise` höher.
fn raised(name: &str, raise: f32) -> scene::Scene {
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-{name}-{raise}-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let mut scene = scene::Scene::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    for name in ["heights", "filled"] {
        let mut h = scene.buffer(name).unwrap().f32s().unwrap();
        h.iter_mut().filter(|h| **h > 0.0).for_each(|h| *h *= 1.0 + raise);
        scene.buffers.get_mut(name).unwrap().bytes = bytemuck::cast_slice(&h).to_vec();
    }
    scene
}

/// Übernahme eines Stands: Der neue Renderer teilt sich Texturen mit dem alten
/// (`renderer::pool`). Sein Bild gleicht dem eines Renderers, der allein entstand, auch
/// wenn der alte während des Baus und danach noch ein Bild zeichnet, und auch, wenn der neue
/// währenddessen in Scheiben vorausrechnet.
#[test]
fn a_shared_successor_draws_like_a_fresh_renderer() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    // Ein Gerät für beide Läufe: Der zweite darf nichts mehr übersetzen.
    let gpu = device();
    successor(&gpu, false);
    let programs = gpu.programs.made();
    successor(&gpu, true);
    assert_eq!(gpu.programs.made(), programs, "der zweite Lauf übersetzt nichts neu");
}

/// Eine andere Welt übernimmt aus dem Vorrat nur, was für jede gilt: Rauschen und Wolkenformen rechnet ihr erstes Bild
/// nicht noch einmal, und trotzdem gleicht es bitgenau dem eines Renderers, der allein entstand. Nach einem
/// gescheiterten Bau rechnet es auch sie neu.
#[test]
fn another_world_keeps_only_what_fits_every_world() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    // Pflanzen und Blöcke zeichnen bei gleicher Tiefe in wechselnder Reihenfolge, s. `assert_same`.
    let sets = ["vegetation=0", "boulders=0"];
    let mut t = small_rig(raised("welt", 0.4), &sets);
    let camera = t.camera;
    let expected = [t.frame(&camera), t.frame(&camera)];
    let pool = renderer::pool::Pool::default();
    let build = |t: &Rig, raise| {
        let (switches, dir) = (t.r.switches.clone(), renderer::resources::shaders());
        pool.scope(|| Renderer::new(&t.gpu, raised("welt", raise), switches, &dir, Offscreen::FORMAT, SIZE)).unwrap()
    };
    for failed in [false, true] {
        t.r = build(&t, 0.0);
        assert_ne!(t.frame(&camera), expected[0], "die andere Welt sieht gleich aus");
        if failed {
            pool.forget();
        } else {
            pool.forget_world();
        }
        let mut next = build(&t, 0.4);
        next.fields_aside(&t.gpu, || camera);
        t.r = next;
        let timer = renderer::timer::GpuTimer::new(&t.gpu.device, &t.gpu.queue);
        t.r.timer = Some(timer.expect("GPU ohne Zeitstempel"));
        for (k, want) in expected.iter().enumerate() {
            let got = t.frame(&camera);
            let off = got.iter().zip(want).filter(|(a, b)| a != b).count();
            assert_eq!(off, 0, "Bytes anders in Bild {k}, nach einem gescheiterten Bau: {failed}");
        }
        let timer = t.r.timer.as_ref().expect("eben gesetzt");
        let mut first = Vec::new();
        for _ in 0..200 {
            for (n, times) in timer.collect_numbered(&t.gpu.device, &t.gpu.queue) {
                if n == 1 {
                    first.extend(times.into_iter().map(|(name, _)| name));
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(first.contains(&"fields/cloud-od"), "ohne Licht der neuen Welt: {first:?}");
        for name in ["fields/noise", "fields/cloud-shape", "fields/tower-shape"] {
            assert_eq!(first.contains(&name), failed, "{name} nach einem gescheiterten Bau: {failed}");
        }
    }
    renderer::gpu::check_errors().unwrap();
}

/// Nach der Übernahme eines Weltstands steht erst das geerbte Licht da: Die Schattenhöhen sind
/// schon vorher gerechnet, der Rest folgt in Stücken und endet beim Licht eines frischen
/// Renderers.
#[test]
fn light_of_a_successor_follows_in_slices() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let scene = |raise| raised("erbe", raise);
    let still = ["water_sim_budget=0", "wind_gust=0", "veg_wind=0"];
    // Auch ein stehendes Bild ändert sich von Bild zu Bild noch ein wenig: der frische
    // Renderer zeichnet mit, verglichen wird dasselbe Bild der Folge.
    let mut fresh = small_rig(scene(0.3), &[&still[..], &["light_budget=0"]].concat());
    let camera = fresh.camera;
    let expected: Vec<_> = (0..60).map(|_| fresh.frame(&camera)).collect();

    let mut t = small_rig(scene(0.0), &still);
    let pool = renderer::pool::Pool::default();
    let build = |t: &Rig, raise| {
        let (switches, dir) = (t.r.switches.clone(), renderer::resources::shaders());
        pool.scope(|| Renderer::new(&t.gpu, scene(raise), switches, &dir, Offscreen::FORMAT, SIZE)).unwrap()
    };
    t.r = build(&t, 0.0);
    t.frame(&camera);
    let mut next = build(&t, 0.3);
    while !next.advance(&t.gpu, &camera, 4.0) {}
    let retired = std::mem::replace(&mut t.r, next);
    let timer = renderer::timer::GpuTimer::new(&t.gpu.device, &t.gpu.queue);
    t.r.timer = Some(timer.expect("GPU ohne Zeitstempel"));
    let (mut frames, mut passes) = (Vec::new(), vec![Vec::new(); 60]);
    for _ in 0..60 {
        frames.push(t.frame(&camera));
        // Die Zeiten kommen ein, zwei Bilder später an, mit der Nummer ihres Bilds ab 1.
        for (n, times) in t.r.timer.as_ref().unwrap().collect_numbered(&t.gpu.device, &t.gpu.queue) {
            passes[n as usize - 1] = times.into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        }
    }
    drop(retired);
    let running = |name: &str| (0..passes.len()).filter(|&k| passes[k].contains(&name)).collect::<Vec<_>>();
    assert!(running("fields/sun_h").is_empty(), "die Schattenhöhen stehen schon vor dem Tausch");
    let mut rest = Vec::new();
    for name in
        ["fields/cloud-bank", "fields/fog-pool", "fields/wind-shelter", "light/horizon", "light/irr_sky", "light/gi"]
    {
        let at = running(name);
        println!("{name}: Bilder {at:?}");
        assert!(!at.is_empty() && at[0] > 0, "{name} in Bild {at:?}");
        rest.push(at);
    }
    assert_eq!(rest[2].len(), 4, "Windschatten in vier Streifen");
    assert!(rest[5].len() > 4, "Abpraller über mehrere Bilder");
    let last = rest.iter().flatten().max().unwrap();
    assert!(*last < 25, "Licht erst in Bild {last} fertig");
    // Kein Aufblitzen: jedes Bild liegt zwischen dem geerbten und dem fertigen Licht.
    let mean = |px: &[u8]| px.iter().map(|&v| v as f64).sum::<f64>() / px.len() as f64;
    let (lo, hi) = (mean(&frames[0]).min(mean(&expected[59])), mean(&frames[0]).max(mean(&expected[59])));
    for (k, px) in frames.iter().enumerate() {
        assert!((lo - 0.5..hi + 0.5).contains(&mean(px)), "Bild {k}: {} statt {lo} bis {hi}", mean(px));
    }
    let apart = |k: usize| {
        let sum = expected[k].iter().zip(&frames[k]).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>();
        sum / frames[k].len() as f64
    };
    println!("neben dem frischen Renderer: Bild 0 {}, 15 {}, 59 {}", apart(0), apart(15), apart(59));
    assert!(apart(59) < 0.02, "am Ende {} neben dem frischen Renderer", apart(59));
    let lee = |t: &Rig| t.r.read_field(&t.gpu, "wind_shelter").unwrap();
    let (sliced, whole) = (lee(&t), lee(&fresh));
    // Nicht bitgleich: das Kronenfeld darunter entsteht in wechselnder Reihenfolge (gemessen
    // 33 von 16,8 Mio. Bytes, um höchstens 2, je Lauf andere).
    let off = sliced.iter().zip(&whole).map(|(a, b)| a.abs_diff(*b)).filter(|d| *d > 0);
    let (many, most) = (off.clone().count(), off.max().unwrap_or(0));
    assert!(many < 1000 && most <= 2, "Windschatten in Streifen: {many} Bytes anders, höchstens um {most}");
    renderer::gpu::check_errors().unwrap();
}

fn successor(gpu: &Arc<Gpu>, ahead: bool) {
    let scene = |raise| raised("pool", raise);
    // Ohne Budget zieht das Licht gleich im ersten Bild nach statt über viele.
    let sets = ["water_sim_budget=0", "light_budget=0"];
    let fresh = |raise| {
        let mut t = small_rig(scene(raise), &sets);
        let camera = t.camera;
        [t.frame(&camera), t.frame(&camera)]
    };
    let (before, expected) = (fresh(0.0), fresh(0.4));
    assert!(rmse(&before[0], &expected[0]) > 5.0, "die Stände sehen gleich aus");
    let mut t = small_rig_on(gpu.clone(), scene(0.0), &sets);
    let (camera, pool, programs) = (t.camera, renderer::pool::Pool::default(), t.gpu.programs.made());
    assert!(programs > 100, "nur {programs} Shader, Layouts und Pipelines");
    let build = |t: &Rig, raise| {
        let (switches, dir) = (t.r.switches.clone(), renderer::resources::shaders());
        pool.scope(|| Renderer::new(&t.gpu, scene(raise), switches, &dir, Offscreen::FORMAT, SIZE)).unwrap()
    };
    t.r = build(&t, 0.0);
    t.frame(&camera);
    let mut next = build(&t, 0.4);
    assert_eq!(t.gpu.programs.made(), programs, "ein Nachfolger übersetzt nichts neu");
    let mut during = t.frame(&camera);
    // Gegenprobe Bild für Bild: Auch ohne Nachfolger ändert sich ein stehendes Bild noch.
    let mut alone = small_rig(scene(0.0), &sets);
    alone.frame(&camera);
    alone.frame(&camera);
    let mut slices = 0;
    while ahead && !next.advance(&t.gpu, &camera, 1.0) {
        slices += 1;
        during = t.frame(&camera);
        let expected = alone.frame(&camera);
        assert_same(&expected, &during, &format!("der alte zeichnet nach Scheibe {slices} weiter"));
    }
    let steady = if ahead {
        during = t.frame(&camera);
        alone.frame(&camera)
    } else {
        before[1].clone()
    };
    assert_same(&steady, &during, "der alte zeichnet beim Bau weiter");
    let retired = std::mem::replace(&mut t.r, next);
    let drawn = [t.frame(&camera), t.frame(&camera)];
    drop(retired);
    for (k, (a, b)) in expected.iter().zip(&drawn).enumerate() {
        assert_same(a, b, &format!("Nachfolger gegen frischen Renderer, Bild {k}"));
    }
}

/// Mit `carry`, wie im Spiel: Die erste Übernahme übersetzt noch, was nur mit Vorgänger läuft, die
/// zweite nichts mehr.
#[test]
fn only_the_first_takeover_translates() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-vorrat-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let mut t = small_rig_on(device(), islands(&dir, 0), &["clouds=0"]);
    let (camera, mut memory) = (t.camera, scene::Memory::default());
    let mut take_over = |t: &mut Rig, shift: usize| {
        // Erst das Bild füllt die Felder, die reisen.
        t.frame(&camera);
        let made = t.gpu.programs.made();
        let (switches, shaders) = (t.r.switches.clone(), renderer::resources::shaders());
        let (next, carry) = (islands(&dir, shift), Some(t.r.carry()));
        t.r =
            Renderer::following(&t.gpu, next, switches, &shaders, Offscreen::FORMAT, SIZE, carry, &mut memory).unwrap();
        t.gpu.programs.made() - made
    };
    // match.wgsl, rest.wgsl und past_water.wgsl: drei Module, fünf Pipelines, dazu höchstens je
    // Pipeline ein eigenes Layout für Gruppe 3 und eins für die Pipeline.
    let first = take_over(&mut t, 2);
    assert!((8..=18).contains(&first), "die erste Übernahme ergänzt {first}");
    assert_eq!(take_over(&mut t, 0), 0, "die zweite übersetzt nichts neu");
    t.frame(&camera);
    t.frame(&camera);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Fehlt einem Stand ein Feld, scheitert der Bau und nennt es. Sonst läse der Talnebel die Höhe als Temperatur.
#[test]
fn a_missing_field_is_named() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let mut scene = synth("feld");
    scene.buffers.remove("sim_temperature").expect("die Synth-Szene hat das Feld");
    let mut switches = renderer::default_switches();
    apply(&mut switches, "height_res=256");
    let shaders = renderer::resources::shaders();
    let Err(e) = Renderer::new(&device(), scene, switches, &shaders, Offscreen::FORMAT, SIZE) else {
        panic!("gebaut ohne `sim_temperature`");
    };
    assert!(format!("{e:#}").contains("sim_temperature"), "{e:#}");
}

/// Taste R beim Bearbeiten: Ein geänderter Shader übersetzt nur sich selbst, ein kaputter
/// hinterlässt nichts, der alte liegt noch da.
#[test]
fn a_reload_translates_only_what_changed() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-neuladen-{}", std::process::id()));
    let (world, shaders) = (dir.join("welt"), dir.join("shaders"));
    scene::synth::write(&world, 64).unwrap();
    copy_dir(&renderer::resources::shaders(), &shaders);
    let file = shaders.join("passes/tonemap/tonemap.wgsl");
    let original = std::fs::read_to_string(&file).unwrap();
    let edit = |from: &str, to: &str| {
        assert!(original.contains(from), "`{from}` steht nicht mehr in tonemap.wgsl");
        std::fs::write(&file, original.replace(from, to)).unwrap();
    };
    // Ohne Budget hängt kein Bild an der GPU-Zeit.
    let sets = ["water_sim_budget=0", "light_budget=0"];
    let gpu = device();
    let mut t = small_rig_from(&shaders, gpu, scene::Scene::load(&world).unwrap(), &sets);
    let camera = t.camera;
    // Auch ein stehendes Bild ändert sich von Bild zu Bild noch. Neuladen beginnt die Folge von
    // vorn, verglichen wird je dasselbe Bild.
    let first = [t.frame(&camera), t.frame(&camera)];
    let before = t.gpu.programs.made();

    // Halbes Licht: überall dunkler, und kleine Unterschiede bleiben klein (`assert_same`).
    edit("dither(clamp(c,", "dither(clamp(0.5 * c,");
    t.r.reload_shaders(&t.gpu).unwrap();
    let changed = [t.frame(&camera), t.frame(&camera)];
    let darker = first[0].iter().zip(&changed[0]).filter(|(a, b)| a.saturating_sub(**b) > 8).count();
    assert!(darker * 4 > first[0].len(), "nur {darker} von {} Bytes sind dunkler", first[0].len());
    // Das Modul und seine drei Pipelines. Die Layouts hängen nicht am Text.
    let made = t.gpu.programs.made();
    assert_eq!(made - before, 4, "neu für einen Shader");

    t.r.reload_shaders(&t.gpu).unwrap();
    assert_same(&changed[0], &t.frame(&camera), "unverändert neu geladen");
    // Für sich ist das Modul gültig, naga meldet nichts. Erst wgpu weist die Pipeline ab, und das
    // erfährt nur `Gpu::validated` am Ende des Baus. Läge sie im Vorrat, gelänge der zweite Versuch.
    edit("fn fs_plain(", "fn fs_anders(");
    for _ in 0..2 {
        let error = t.r.reload_shaders(&t.gpu).unwrap_err().to_string();
        assert!(error.starts_with("wgpu: ") && error.contains("fs_plain"), "{error}");
        assert_eq!(t.gpu.programs.made(), made, "ein gescheiterter Bau hinterlässt nichts");
    }
    assert_same(&changed[1], &t.frame(&camera), "nach dem Fehler steht das vorige Bild");
    let anew = |t: &Rig, format| {
        let switches = t.r.switches.clone();
        Renderer::new(&t.gpu, scene::Scene::load(&world).unwrap(), switches, &shaders, format, SIZE)
    };
    assert!(anew(&t, Offscreen::FORMAT).is_err(), "ein neuer Renderer mit dem kaputten Shader");
    assert_eq!(t.gpu.programs.made(), made, "auch er hinterlässt nichts");

    std::fs::write(&file, &original).unwrap();
    t.r.reload_shaders(&t.gpu).unwrap();
    for (k, px) in first.iter().enumerate() {
        assert_same(px, &t.frame(&camera), &format!("wiederhergestellt, Bild {k}"));
    }
    assert_eq!(t.gpu.programs.made(), made, "der alte Shader liegt noch im Vorrat");
    // Beim Neuladen behält der Renderer seine gemeinsamen Layouts, ohne nach ihnen zu fragen. Dem nächsten
    // Weltstand müssen sie trotzdem noch liegen: Mit neuen verfehlten alle Pipelines ihren Schlüssel.
    for _ in 0..10 {
        t.r.reload_shaders(&t.gpu).unwrap();
    }
    anew(&t, Offscreen::FORMAT).unwrap();
    assert_eq!(t.gpu.programs.made(), made, "ein neuer Weltstand nach vielen Neuladungen");
    // Gegenprobe: Das waren genug, die Fassung mit halbem Licht ist verfallen.
    edit("dither(clamp(c,", "dither(clamp(0.5 * c,");
    t.r.reload_shaders(&t.gpu).unwrap();
    assert_eq!(t.gpu.programs.made(), made + 4, "die alte Fassung liegt noch, der Test oben sagt nichts");
    std::fs::write(&file, &original).unwrap();
    // Gleicher Shader, anderes Ziel: Das ist eine andere Pipeline.
    let other = [wgpu::TextureFormat::Rgba8UnormSrgb, wgpu::TextureFormat::Bgra8UnormSrgb];
    anew(&t, other.into_iter().find(|f| *f != Offscreen::FORMAT).unwrap()).unwrap();
    assert!(t.gpu.programs.made() > made + 4, "das Ausgabeformat fehlt im Schlüssel");
    let _ = std::fs::remove_dir_all(&dir);
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(|e| e.unwrap()) {
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// Der neue Stand beginnt mit der Form des alten und endet bei seiner eigenen, auch wenn die
/// Sim seit seinem Bau weiter ist.
#[test]
fn a_successor_glides_from_the_old_ground_to_its_own() {
    let Some(mut t) = rig("glide", &["vegetation=0", "clouds=0"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let world = t.r.scene().manifest.world.clone();
    let n = world.n;
    // Eine Grube auf Land, in der Szene des neuen Stands; die Sim ist schon etwas tiefer.
    let base = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    let dug = |depth: f32| -> Vec<f32> {
        let pit = |k: usize| (1.0 - ((k % n) as f32 - 32.0).hypot((k / n) as f32 - 30.0) / 8.0).clamp(0.0, 1.0);
        base.iter().enumerate().map(|(k, h)| h - depth * pit(k) / world.height_scale).collect()
    };
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-glide-next-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let mut scene = scene::Scene::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    scene.buffers.get_mut("heights").unwrap().bytes = bytemuck::cast_slice(&dug(2.0)).to_vec();
    let now = dug(2.5);
    t.r.set_heights(&now);
    t.frame(&camera);
    let probe = || Probe {
        fields: LIVE_FIELDS,
        import: "common/lift.wgsl",
        // Stufe 1: So fein ist `rest`.
        body: "data[id.x] = vec4<f32>(surface_height_lod(p.xy, 1.0) + lift_at(p.xy).x, \
               surface_height_lod(p.xy, 1.0) + lift_at(p.xy).y, surface_height_lod(p.xy, 1.0) + lift_sim(p.xy).x, 0.0);",
    };
    // Texelmitten von `rest` (128²).
    let points: Vec<[f32; 4]> = (0..64 * 64)
        .map(|k| {
            let at = |i: usize, o: f32| o - 0.5 * world.cell + (2.0 * i as f32 + 0.5) / 128.0 * n as f32 * world.cell;
            [at(k % 64, world.grid_origin[0]), at(k / 64, world.grid_origin[1]), 0.0, 0.0]
        })
        .collect();
    let ground = |t: &Rig| run_points_in(t, probe(), &points, *t.r.frame_uniforms());
    let apart = |a: &[[f32; 4]], b: &[[f32; 4]], [i, j]: [usize; 2]| {
        a.iter().zip(b).map(|(a, b)| (a[i] - b[j]).abs()).fold(0.0, f32::max)
    };
    let old = ground(&t);
    let (carry, dir) = (t.r.carry(), renderer::resources::shaders());
    let mut next = Renderer::following(
        &t.gpu,
        scene,
        t.r.switches.clone(),
        &dir,
        Offscreen::FORMAT,
        SIZE,
        Some(carry),
        &mut Default::default(),
    )
    .unwrap();
    while !next.advance(&t.gpu, &camera, 6.0) {}
    next.continue_from(&t.r);
    next.set_heights(&now);
    t.r = next;
    let draw = |t: &mut Rig, dt: f32| {
        t.r.render(&t.gpu, &camera, 0.0, dt, &t.off.view);
        renderer::gpu::check_errors().unwrap();
        ground(t)
    };
    let first = draw(&mut t, 0.5);
    assert!(apart(&old, &first, [0, 0]) < 0.02, "beim Tausch: {}", apart(&old, &first, [0, 0]));
    assert!(apart(&old, &first, [0, 1]) < 0.02, "Vorbild beim Tausch: {}", apart(&old, &first, [0, 1]));
    assert!(apart(&first, &first, [0, 2]) > 0.05, "die Stände unterscheiden sich in der feinen Form");
    let half = draw(&mut t, 0.5);
    assert!(apart(&first, &half, [0, 1]) < 1e-3, "Vorbild auf halbem Weg");
    assert!(apart(&half, &half, [0, 2]) > 0.02 && !t.r.settled(), "auf halbem Weg");
    draw(&mut t, 0.0);
    let last = draw(&mut t, 0.0);
    assert!(t.r.settled());
    assert_eq!(apart(&last, &last, [0, 2]), 0.0, "am Ende die eigene Form");
}

/// Was ein Nachfolger im ersten Bild hochlädt, Zelle für Zelle: V von jetzt, das vom Tausch als Vorbild, das Gefälle
/// auch dort, wo sich seit dem Tausch nichts mehr bewegt hat, und die Striche, die ihm fehlen.
#[test]
fn a_successor_uploads_the_ground_of_the_swap() {
    let Some(mut t) = rig("tauschfelder", &["vegetation=0", "clouds=0", "water=0"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let world = t.r.scene().manifest.world.clone();
    let (n, scale) = (world.n, world.height_scale);
    let base = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    // Zwei Hügel in getrennten Zeilen: Der erste steht beim Tausch schon, der zweite kommt danach.
    let hill = |h: &[f32], row: f32, by: f32| -> Vec<f32> {
        let share = |k: usize| (1.0 - ((k % n) as f32 - 30.0).hypot((k / n) as f32 - row) / 7.0).max(0.0);
        h.iter().enumerate().map(|(k, h)| h + by * share(k) / scale).collect()
    };
    let dab = |x: usize, z: usize| Stroke { min: [x, z], max: [x + 3, z + 3], by: vec![0.25; 9] };
    let struck = |h: &[f32], s: &Stroke| -> Vec<f32> {
        let inside = |k: usize| (0..2).all(|a| (s.min[a]..s.max[a]).contains(&[k % n, k / n][a]));
        h.iter().enumerate().map(|(k, h)| if inside(k) { h + 0.25 } else { *h }).collect()
    };
    let (known, late) = (dab(8, 10), dab(50, 40));
    let at_build = hill(&base, 15.0, 1.5);
    let at_swap = struck(&at_build, &known);
    let after = hill(&at_swap, 45.0, 2.0);
    t.r.set_heights(&at_build);
    t.frame(&camera);
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-tauschfelder-next-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let (scene, switches) = (scene::Scene::load(&dir).unwrap(), t.r.switches.clone());
    let _ = std::fs::remove_dir_all(&dir);
    let (shaders, carry, memory) = (renderer::resources::shaders(), Some(t.r.carry()), &mut Default::default());
    let next = Renderer::following(&t.gpu, scene, switches, &shaders, Offscreen::FORMAT, SIZE, carry, memory);
    let mut next = next.unwrap();
    while !next.advance(&t.gpu, &camera, 6.0) {}
    // Der Strich kommt zwischen Bau und Tausch, der Nachfolger muss ihn noch mitbekommen.
    t.r.set_heights(&at_swap);
    t.frame(&camera);
    next.continue_from(&t.r);
    next.strike(&known, true);
    next.set_heights(&after);
    let _old = std::mem::replace(&mut t.r, next);
    t.frame(&camera);
    let read = |t: &Rig, name, comps| read_f32(&t.gpu, &t.r.fields().get(name).unwrap().texture, 0, comps);
    // Dieselbe Rechnung wie in `Lift`, darum gilt überall Gleichheit.
    let above = |h: &[f32]| -> Vec<f32> {
        let v = h.iter().zip(&base).map(|(h, b)| (h - b) * scale);
        v.map(|v| if v.abs() < 1e-4 { 0.0 } else { v }).collect()
    };
    let missing = |strokes: &[&Stroke]| {
        strokes.iter().fold(vec![0.0f32; n * n], |sum, s| {
            sum.iter().zip(struck(&vec![0.0; n * n], s)).map(|(sum, by)| sum + by * scale).collect()
        })
    };
    let (v, then) = (above(&after), above(&at_swap));
    let steep = 0.5 / world.cell;
    let lift: Vec<f32> = (0..n * n)
        .flat_map(|k| {
            let (i, j) = (k % n, k / n);
            let x = v[j * n + (i + 1).min(n - 1)] - v[j * n + i.saturating_sub(1)];
            let z = v[(j + 1).min(n - 1) * n + i] - v[j.saturating_sub(1) * n + i];
            [v[k], then[k], x * steep, z * steep]
        })
        .collect();
    assert!((9 * n..20 * n).any(|k| lift[4 * k + 3].abs() > 0.05), "der Test sieht kein Gefälle am ersten Hügel");
    assert!(read(&t, "lift", 4) == lift, "V, sein Vorbild und das Gefälle");
    let check = |t: &Rig, strokes: &[&Stroke], what: &str| {
        let by = missing(strokes);
        let swap: Vec<f32> = then.iter().zip(&by).map(|(v, by)| v - by).collect();
        assert!(read(t, "swap", 1) == swap, "{what}: V beim Tausch ohne die Striche");
        let stroke: Vec<f32> = by.iter().flat_map(|by| [0.0, *by]).collect();
        assert!(read(t, "stroke", 2) == stroke, "{what}: Striche, die fehlen");
    };
    check(&t, &[&known], "erstes Bild");
    // Auch ein Strich, der erst danach gemeldet wird.
    t.r.strike(&late, true);
    t.frame(&camera);
    check(&t, &[&known, &late], "später");
}

/// Wie weit sein Boden über dem des Vorgängers liegt, bringt der Nachfolger vom Bau mit, Zelle für Zelle. Es gilt
/// nur gegen diesen einen: Aus einem fremden Stand geht er nicht hervor, sondern wechselt hart.
#[test]
fn a_successor_is_built_with_the_step_from_its_predecessor() {
    let sets = ["vegetation=0", "clouds=0", "water=0"];
    let Some(mut t) = rig("hoehensprung", &sets) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let (n, scale) = (t.r.scene().manifest.world.n, t.r.scene().manifest.world.height_scale);
    let base = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    let heights: Vec<f32> = base
        .iter()
        .enumerate()
        .map(|(k, h)| h + 0.05 * ((k % n) as f32 * 0.3).sin() + 0.001 * (k / n) as f32)
        .collect();
    let scene = |heights: &[f32]| {
        let dir = std::env::temp_dir().join(format!("rr-gpu-test-hoehensprung-next-{}", std::process::id()));
        scene::synth::write(&dir, n).unwrap();
        let mut scene = scene::Scene::load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        scene.buffers.get_mut("heights").unwrap().bytes = bytemuck::cast_slice(heights).to_vec();
        scene
    };
    let build = |t: &Rig| {
        let (switches, shaders, carry) = (t.r.switches.clone(), renderer::resources::shaders(), Some(t.r.carry()));
        let memory = &mut Default::default();
        Renderer::following(&t.gpu, scene(&heights), switches, &shaders, Offscreen::FORMAT, SIZE, carry, memory)
            .unwrap()
    };
    let (mut next, mut astray) = (build(&t), build(&t));
    let step = read_f32(&t.gpu, &next.fields().get("sim_step").unwrap().texture, 0, 1);
    let expected: Vec<f32> = heights.iter().zip(&base).map(|(new, old)| (new - old) * scale).collect();
    assert!(step == expected, "eigene Höhe minus die des Vorgängers");
    let mut stranger = small_rig_on(t.gpu.clone(), scene(&base), &sets);
    stranger.frame(&camera);
    astray.continue_from(&stranger.r);
    assert!(astray.settled(), "gleitet aus einem fremden Stand");
    next.continue_from(&t.r);
    assert!(!next.settled(), "gleitet nicht aus dem eigenen Vorgänger");
    renderer::gpu::check_errors().unwrap();
}

/// Ob neues Bett, wandernder Lauf oder Land davor: Am Ende des Übergangs steht überall genau der neue
/// Stand, und niemand holt ihn erst in den letzten Bildern ein. Sonst spränge das Bild beim Tausch.
#[test]
fn every_place_arrives_by_the_end_of_the_glide() {
    let Some(mut t) = rig("ankunft", &["height_res=512", "channel_res=512"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let probe = |body| Probe { fields: LIVE_FIELDS, import: "common/live.wgsl", body };
    let beds: Vec<[f32; 4]> = (0..12).map(|k| [0.05 * k as f32, 0.35 + 0.05 * (k % 3) as f32, 0.0, 0.0]).collect();
    // Ankunft 0…3, Versatz 0…2,5; das hintere Ufer folgt dem vorderen, dahinter war es nie.
    let walks = (0..61 * 11).map(|k| {
        let (arrives, far) = (0.05 * (k % 61) as f32, 0.25 * (k / 61) as f32);
        [far, 0.0, arrives, (arrives + 0.3).min(1.0)]
    });
    let behind = (0..12 * 11).map(|k| [0.25 * (k / 12) as f32, 0.0, 0.0, -0.5 + 0.07 * (k % 12) as f32]);
    let walks: Vec<[f32; 4]> = walks.chain(behind).collect();
    let bed = "let q = p.xy; data[id.x] = vec4<f32>(settle_of(q, vec4<f32>(0.0), vec2<f32>(0.0, 0.96)), settle_of(q, vec4<f32>(0.0), vec2<f32>(0.99, 1.0)));";
    let walk = "let q = vec2<f32>(0.0, 1.0); data[id.x] = vec4<f32>(settle_of(q, p, vec2<f32>(0.0)).x, settle_of(q, p, vec2<f32>(0.96)).x, settle_of(q, p, vec2<f32>(0.99)).x, settle_of(q, p, vec2<f32>(1.0)).x);";
    for (points, body, wanders) in [(beds, bed, false), (walks, walk, true)] {
        for (p, s) in points.iter().zip(run_points_in(&t, probe(body), &points, *t.r.frame_uniforms())) {
            assert!(s[0] == 0.0 && s[3] > 1.0 - 1e-6, "{p:?}: Anfang und Ende {s:?}");
            // Nur die Uferkante selbst (Ankunft 0,85…1) bricht so spät ab.
            assert!(s[2] > 0.95 || (wanders && (0.85..1.0).contains(&p[2])), "{p:?}: kurz vor Schluss erst {s:?}");
            assert!(s[1] <= s[2] && s[2] <= s[3], "{p:?}: rückwärts {s:?}");
        }
    }
}

/// Ein verlassenes Bett verliert seinen Zufluss über die ganze Breite zugleich: An seinem Rand, wo das Feld in den
/// gewöhnlichen Gang ausläuft, nicht früher als in der Mitte. Auch nicht mit den elf Bit, die ein Texel davon behält.
/// Wo diese den Beginn nicht mehr tragen, läuft der Verlust aus.
#[test]
fn an_abandoned_bed_loses_its_inflow_across_its_whole_width() {
    let Some(mut t) = rig("zufluss", &["height_res=512", "channel_res=512"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    // Zwei Beginne, 0,5 und 0,65, und Gewicht 1 … 0,1, wie `opening.rs` beide ins Texel mischt.
    let rest = 1.0 - scene::channel::opening::DURATION;
    let texel = |k: usize| (0.5 + 0.15 * (k / 10) as f32, 1.0 - 0.1 * (k % 10) as f32);
    let half = |x: f32| {
        let step = (x.log2().floor() - 10.0).exp2();
        (x / step).round() * step
    };
    let bed = |(start, w)| [half(w * start), half(1.0 - rest * w), 0.0, 0.0];
    let rim = (0..20).map(|k| (0.5, 0.1 - 0.005 * k as f32));
    let beds: Vec<[f32; 4]> = (0..20).map(texel).chain(rim).map(bed).collect();
    let body = "let c = vec3<f32>(0.45, 0.6, 0.75); let w = bed_share(p.xy); data[id.x] = vec4<f32>(cut_from_flow(w, 0.0, bed_age(p.xy, c.x)), cut_from_flow(w, 0.0, bed_age(p.xy, c.y)), cut_from_flow(w, 0.0, bed_age(p.xy, c.z)), 0.0);";
    let probe = Probe { fields: LIVE_FIELDS, import: "common/live.wgsl", body };
    let cut = run_points_in(&t, probe, &beds, *t.r.frame_uniforms());
    let (cut, rim) = cut.split_at(20);
    for bed in cut.chunks(10) {
        for (k, c) in bed.iter().enumerate() {
            assert!(
                (0..3).all(|i| (c[i] - bed[0][i]).abs() < 0.02),
                "Gewicht {}: {c:?} statt {:?}",
                texel(k).1,
                bed[0]
            );
        }
    }
    assert!(rim.windows(2).all(|w| w[1][2] <= w[0][2] + 1e-6) && rim[19][2] < 0.05, "{rim:?}");
    // Am Einlauf versiegt er zuerst, am Ende beide ganz. Die letzte Uhr trifft das Ende der Rampe, je nach
    // Treiber einen Rundungsschritt davor.
    let gone = cut[0][2].min(cut[10][2]) > 0.999;
    assert!((0..2).all(|i| cut[0][i] > cut[10][i] + 0.05) && gone, "{cut:?}");
}

/// Kommt die Kante eines wandernden Laufs bis zu einer Pflanze, die bleibt, steht die im letzten Bild des Übergangs so groß
/// da wie gleich danach, ob hoch oder niedrig, auch die größte am Ufer.
#[test]
fn plants_that_stay_end_the_glide_at_their_size() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let scene = || forest_scene("kante", vec![255; 64 * 64]);
    let mut t = small_rig(scene(), &["clouds=0", "veg_meadow=0", "veg_wind=0"]);
    let far = t.camera;
    t.frame(&far);
    // Die Pflanze, die am weitesten über dem steht, was `river_room` in ihrem Abstand zum Wasser zulässt: Gälte die
    // Regel auch für sie, schrumpfte sie am Ende des Übergangs darauf.
    let plants: Vec<_> = t.r.vegetation_plants(&t.gpu).into_iter().filter(|p| p[3] > 0.2).collect();
    let probe = Probe {
        fields: LIVE_FIELDS,
        import: "passes/vegetation/succession.wgsl",
        body: "let shore = channel_at(p.xz).shore; data[id.x] = vec4<f32>(shore, p.w / river_room(shore), 0.0, 0.0);",
    };
    let rule = run_points_in(&t, probe, &plants, *t.r.frame_uniforms());
    let ashore = plants.iter().zip(rule).filter(|(_, rule)| rule[0] > 0.02);
    let (at, [shore, over, ..]) = ashore.max_by(|a, b| a.1[1].total_cmp(&b.1[1])).unwrap();
    println!("{shore} vom Ufer steht eine {over}-mal so groß wie die Regel");
    let (place, at) = ([at[0].to_bits(), at[2].to_bits()], Vec3::from_slice(&at[..3]));
    let view = glam::camera::rh::view::look_at_mat4(at + Vec3::new(0.0, 1.2, 1.4), at, Vec3::Y);
    let camera = Camera { world_from_camera: view.inverse(), ..t.camera };
    t.frame(&camera);
    let (switches, carry) = (t.r.switches.clone(), Some(t.r.carry()));
    let (dir, memory) = (renderer::resources::shaders(), &mut Default::default());
    let next = Renderer::following(&t.gpu, scene(), switches, &dir, Offscreen::FORMAT, SIZE, carry, memory);
    let mut next = next.unwrap();
    next.continue_from(&t.r);
    // Überall rückt ein Lauf um 1,6 Welt nach +x, und seine Kante kommt erst am Ende an.
    write_drift(&t.gpu, &next, [half(1.6), 0, half(1.0), 0]);
    next.settle_at = Some(1.0);
    t.r = next;
    let mut seen = || -> std::collections::HashMap<[u32; 2], f32> {
        t.frame(&camera);
        t.r.vegetation_visible(&t.gpu).into_iter().map(|p| ([p[0].to_bits(), p[2].to_bits()], p[3])).collect()
    };
    let (last, rest) = (seen(), seen());
    assert!(t.r.settled(), "der Übergang läuft noch");
    let heights = t.r.vegetation_trees(&t.gpu).into_iter().filter(|p| rest.contains_key(&p.place)).map(|p| p.height);
    // Über und unter der Höhe, die `river_room` am Wasser zulässt.
    let (high, low): (Vec<f32>, Vec<f32>) = heights.partition(|h| *h > 0.13);
    let other = rest.iter().filter(|(k, size)| last.get(*k).is_none_or(|s| (s / **size - 1.0).abs() > 0.01)).count();
    println!("{} hohe und {} niedrige Pflanzen, {other} von {} springen", high.len(), low.len(), rest.len());
    assert!(high.len() > 100 && low.len() > 10, "{} hohe und {} niedrige Pflanzen", high.len(), low.len());
    assert!(over > 1.2 && rest.contains_key(&place), "keine sichtbare Pflanze steht über der Regel am Fluss");
    assert!(other == 0, "{other} von {} Pflanzen springen nach dem Übergang", rest.len());
}

/// Ist das Bild beim Tausch schon Jahre weiter als der vorige Stand, gehört dessen Verschiebung zum alten Boden. Auf dem
/// Weg eines wandernden Laufs, wo der noch steht, beleuchtet ihn im Tausch-Bild auch ihre Neigung, wie davor.
#[test]
fn old_ground_keeps_the_light_of_its_lift_at_the_swap() {
    let sets = ["vegetation=0", "clouds=0", "water=0", "boulders=0", "sun_elevation=20"];
    let Some(mut t) = rig("weiter", &sets) else { return };
    let camera = t.camera;
    let flat = t.frame(&camera);
    let (n, scale) = (t.r.scene().manifest.world.n, t.r.scene().manifest.world.height_scale);
    let mut ahead = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    for (k, h) in ahead.iter_mut().enumerate() {
        *h += 0.5 * ((k % n) as f32 * 0.2).sin() * ((k / n) as f32 * 0.2).sin() / scale;
    }
    t.r.set_heights(&ahead);
    t.frame(&camera);
    let old = t.frame(&camera);
    let (switches, carry, memory) = (t.r.switches.clone(), Some(t.r.carry()), &mut Default::default());
    let (dir, format) = (renderer::resources::shaders(), Offscreen::FORMAT);
    let next = Renderer::following(&t.gpu, synth("weiter"), switches, &dir, format, SIZE, carry, memory);
    let mut next = next.unwrap();
    while !next.advance(&t.gpu, &camera, 1e3) {}
    next.continue_from(&t.r);
    next.set_heights(&ahead);
    // Das Ufer kommt nirgends an, auch nicht in der Nähe: Überall steht das alte Land.
    write_drift(&t.gpu, &next, [half(1.6), 0, half(2.0), 0]);
    next.settle_at = Some(0.0);
    t.r = next;
    let swap = t.frame(&camera);
    for (name, px) in [("eben", &flat), ("alt", &old), ("tausch", &swap)] {
        show(&format!("weiter-{name}.png"), px);
    }
    let apart = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / a.len() as f32;
    let (seen, off) = (apart(&flat, &old), apart(&old, &swap));
    println!("die Verschiebung ändert das Bild um {seen}, der Tausch um {off}");
    assert!(seen > 1.0 && off < 0.2 * seen, "der Tausch ändert das Bild um {off}, die Verschiebung um {seen}");
}

/// Ein Bett, das vorher wie nachher Wasser führt, fällt unterwegs nicht trocken, auch wo sein Spiegel mit dem Boden
/// sinkt: Nur steigendes Wasser eilt dem Boden voraus. In einem neuen Bett steht es weiter, sobald das halb offen ist.
/// Beides gilt für den Spiegel über dem Boden wie für den aus den Wasserfeldern allein (`front_in`).
#[test]
fn a_bed_that_holds_water_in_both_states_never_runs_dry() {
    let Some(mut t) = rig("trocken", &["height_res=512", "channel_res=512"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    const DEEP: f32 = 0.05;
    // x Anteil neues Bett, y Uhr, z so weit sinkt der Boden (Welt), w Tiefe an beiden Enden.
    let points: Vec<[f32; 4]> = (0..5 * 21 * 9)
        .map(|k| [0.25 * (k % 5) as f32, 0.05 * (k / 5 % 21) as f32, 0.25 * (k / 105) as f32 - 0.5, DEEP])
        .collect();
    let body = "let g = Glide(p.yy, 0.0, p.x, vec2<f32>(0.0), 0.0, false, 0.0, 0.0); let wet = water_between(g, vec2<f32>(p.w, p.w - p.z), vec2<f32>(0.0, -p.z)).x + p.y * p.z; let dug = water_between(g, vec2<f32>(-60.0, 0.0), vec2<f32>(1.0, -0.2)).x; let here = vec2<f32>(0.0); let falls = front_in(here, Between(g, vec4<f32>(0.0), p.w - p.z, vec4<f32>(p.w, 0.0, 0.0, 0.0))).level + p.y * p.z; let fills = front_in(here, Between(g, vec4<f32>(0.0), 0.0, vec4<f32>(-60.0, 0.0, 0.0, 0.0))).level; data[id.x] = vec4<f32>(wet, dug, falls, fills);";
    let probe = Probe { fields: LIVE_FIELDS, import: "common/live.wgsl", body };
    for (p, [wet, dug, falls, fills]) in points.iter().zip(run_points_in(&t, probe, &points, *t.r.frame_uniforms())) {
        assert!(wet.min(falls) > DEEP - 1e-4, "{p:?}: nur noch {wet} tief, ohne Boden {falls}");
        let stands = dug.abs().max(fills.abs()) < 1e-4;
        assert!(p[0] < 1.0 || p[1] < 0.5 || stands, "{p:?}: im neuen Bett erst bei {dug}, ohne Boden {fills}");
    }
}

/// Zwischen einem wandernden Lauf und einem neuen Bett liegt keine Naht: Sind beide weiter als der
/// gewöhnliche Gang, ist es auch jeder Ort dazwischen. Sonst stünde dort altes Land als Nadel im Fluss.
#[test]
fn no_old_land_stands_between_a_wandering_river_and_a_new_bed() {
    let Some(mut t) = rig("naht", &["height_res=512", "channel_res=512"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    const FINE: usize = 64;
    // x Weg vom Lauf zum Bett, y und z Nummer von Lauf und Bett, w Uhr.
    let points: Vec<[f32; 4]> = (0..4 * 3 * 3)
        .flat_map(|m| {
            let clock = [0.4, 0.6, 0.8][m / 12];
            (0..=FINE).map(move |k| [k as f32 / FINE as f32, (m % 4) as f32, (m / 4 % 3) as f32, clock])
        })
        .collect();
    let probe = Probe {
        fields: LIVE_FIELDS,
        import: "common/live.wgsl",
        body: "var walks = array<vec4<f32>, 4>(vec4<f32>(1.5, 0.0, 0.1, 0.6), vec4<f32>(0.8, 0.0, 0.3, 0.9), vec4<f32>(2.0, 0.0, 0.0, 0.2), vec4<f32>(0.5, 0.0, 0.9, 1.0)); var beds = array<vec2<f32>, 3>(vec2<f32>(0.0, 0.35), vec2<f32>(0.2, 0.4), vec2<f32>(0.45, 0.55)); let q = mix(vec2<f32>(0.0, 1.0), beds[u32(p.z)], p.x); let d = mix(walks[u32(p.y)], vec4<f32>(0.0, 0.0, walks[u32(p.y)].zw), p.x); data[id.x] = vec4<f32>(settle_of(q, d, vec2<f32>(p.w)).x, 0.0, 0.0, 0.0);",
    };
    let clocks = run_points_in(&t, probe, &points, *t.r.frame_uniforms());
    for (way, points) in clocks.chunks(FINE + 1).zip(points.chunks(FINE + 1)) {
        let (from, to) = (way[0][0], way[FINE][0]);
        let least = way.iter().map(|c| c[0]).fold(f32::MAX, f32::min);
        assert!(
            least > from.min(to).min(points[0][3]) - 0.02,
            "Nadel {least} zwischen {from} und {to}: {:?}",
            points[0]
        );
        let step = way.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
        assert!(step < 0.12, "Sprung um {step} bei {:?}", points[0]);
    }
}

/// Schaum folgt dem Gefälle des Wassers. Eine weiterlaufende Schnelle behält es über den ganzen Übergang,
/// auch wenn der gezeigte Spiegel mit dem Boden sinkt; sonst springt ihr Schaum an Anfang und Ende. Ein
/// trockenfallender Arm wird nur flacher: Sein abtauchender Rand ist kein Wasserfall.
#[test]
fn foam_follows_the_river_through_a_glide() {
    let Some(mut t) = rig("schaum", &["height_res=512", "channel_res=512"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    // Gefälle beider Stände 0,30 und 0,34, des gezeigten Spiegels 0,46, seines Rands beim Abtauchen 5.
    let probe = |body| Probe { fields: LIVE_FIELDS, import: "common/live.wgsl", body };
    let steps: Vec<[f32; 4]> = (0..=20).map(|k| [k as f32 / 20.0, 0.0, 0.0, 0.0]).collect();
    let tilt = |body| -> Vec<f32> {
        run_points_in(&t, probe(body), &steps, *t.r.frame_uniforms()).iter().map(|v| v[0]).collect()
    };
    let rapid = tilt(
        "data[id.x] = vec4<f32>(tilt_between(vec2<f32>(1.0, 1.0), vec2<f32>(0.30, 0.0), vec2<f32>(0.34, 0.0), vec2<f32>(0.46, 0.0), p.x).x, 0.0, 0.0, 0.0);",
    );
    assert!(rapid.iter().all(|v| (v - 0.46).abs() < 1e-6), "weiterlaufende Schnelle: {rapid:?}");
    let arm = tilt(
        "data[id.x] = vec4<f32>(tilt_between(vec2<f32>(1.0, 0.0), vec2<f32>(0.30, 0.0), vec2<f32>(9.0, 0.0), vec2<f32>(5.0, 0.0), p.x).x, 0.0, 0.0, 0.0);",
    );
    assert!((arm[0] - 0.30).abs() < 1e-6 && arm[20].abs() < 1e-6, "trockenfallender Arm: {arm:?}");
    assert!(arm.windows(2).all(|w| w[1] < w[0] && w[0] - w[1] < 0.02), "trockenfallender Arm: {arm:?}");
    let opens = tilt(
        "data[id.x] = vec4<f32>(tilt_between(vec2<f32>(0.0, 1.0), vec2<f32>(9.0, 0.0), vec2<f32>(0.34, 0.0), vec2<f32>(5.0, 0.0), p.x).x, 0.0, 0.0, 0.0);",
    );
    assert!(opens[0].abs() < 1e-6 && (opens[20] - 0.34).abs() < 1e-6, "neuer Arm: {opens:?}");
}

/// Beim Tausch steht das Wasser noch, wo der vorige Stand es zeigte, am Ende des Übergangs, wo
/// der neue es hat: Spiegel, Uferabstand und Breite.
#[test]
fn a_successor_glides_from_the_old_water() {
    let sets = ["height_res=512", "channel_res=512"];
    let Some(mut t) = rig("wasserglide", &sets) else { return };
    let camera = t.camera;
    t.frame(&camera);
    // Derselbe Fluss auf anderer Höhe.
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-wasserglide-next-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let mut scene = scene::Scene::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    for name in ["heights", "filled"] {
        let mut h = scene.buffer(name).unwrap().f32s().unwrap();
        h.iter_mut().filter(|h| **h > 0.0).for_each(|h| *h *= 1.3);
        scene.buffers.get_mut(name).unwrap().bytes = bytemuck::cast_slice(&h).to_vec();
    }
    let [x, z, _, size] = renderer::fields::world_rect(&scene.manifest.world);
    let probe = || Probe {
        fields: LIVE_FIELDS,
        import: "common/live.wgsl",
        body: "data[id.x] = vec4<f32>(shown_level(p.xy), shown_channel(p.xy).shore, shown_channel(p.xy).side, 0.0);",
    };
    // Texelmitten von `past_water` (256²).
    let at = |k: usize| (k as f32 + 0.5) / 256.0 * size;
    let points: Vec<[f32; 4]> = (0..256 * 256).map(|k| [x + at(k % 256), z + at(k / 256), 0.0, 0.0]).collect();
    let water = |t: &Rig| run_points_in(t, probe(), &points, *t.r.frame_uniforms());
    let old = water(&t);
    let shaders = renderer::resources::shaders();
    let carry = Some(t.r.carry());
    let switches = t.r.switches.clone();
    let memory = &mut Default::default();
    let heights = scene.buffer("heights").unwrap().f32s().unwrap();
    let mut next =
        Renderer::following(&t.gpu, scene, switches, &shaders, Offscreen::FORMAT, SIZE, carry, memory).unwrap();
    next.continue_from(&t.r);
    // Die Höhen sind schon die neuen: hier zählt allein der Übergang des Wassers.
    next.set_heights(&heights);
    t.r = next;
    let draw = |t: &mut Rig, dt: f32| {
        t.r.render(&t.gpu, &camera, 0.0, dt, &t.off.view);
        renderer::gpu::check_errors().unwrap();
        water(t)
    };
    let steps = [draw(&mut t, 0.5), draw(&mut t, 0.5), draw(&mut t, 0.0), draw(&mut t, 0.0)];
    assert!(t.r.settled());
    let [first, half, _, last] = &steps;
    // Nur wo der Lauf in beiden Ständen steht; am Rand des Spiegels mitteln die Texel anders.
    let river: Vec<usize> = (0..points.len()).filter(|&k| old[k][1] < -0.05 && last[k][1] < -0.05).collect();
    let most =
        |a: &[[f32; 4]], b: &[[f32; 4]], c: usize| river.iter().map(|&k| (a[k][c] - b[k][c]).abs()).fold(0.0, f32::max);
    println!("{} Texel, Spiegel um bis zu {} verschoben", river.len(), most(&old, last, 0));
    assert!(river.len() > 50 && most(&old, last, 0) > 0.1);
    for c in 0..3 {
        assert!(most(&old, first, c) < 0.02, "Kanal {c} beim Tausch: {}", most(&old, first, c));
    }
    let between = |&k: &usize| (half[k][0] - 0.5 * (old[k][0] + last[k][0])).abs() < 0.02;
    assert!(river.iter().all(between), "auf halbem Weg in der Mitte");
}

/// Ein verlassenes Bett wird im Übergang zum Altarm mit Wasserlinsen, aber nicht, wenn ein See darüber aufstaut.
#[test]
fn a_lake_over_a_river_bed_is_no_oxbow() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        eprintln!("übersprungen: RR_GPU_TESTS=1 setzen, um GPU-Tests zu fahren");
        return;
    }
    let load = || {
        let dir = std::env::temp_dir().join(format!("rr-gpu-test-stau-{}", std::process::id()));
        scene::synth::write(&dir, 128).unwrap();
        let scene = scene::Scene::load(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        scene.unwrap()
    };
    let scene = load();
    let w = scene.manifest.world.clone();
    let place = |k: usize| [k % w.n, k / w.n].map(|c| c as f32 * w.cell - 0.5 * w.world_size);
    // Der Fluss liegt am tiefsten Punkt einer Reihe im Binnenland (z ≈ −10).
    let h = scene.buffer("heights").unwrap().f32s().unwrap();
    let row = w.n * 2 / 5 * w.n;
    let at = (row + w.n / 4..row + w.n * 3 / 4).min_by(|a, b| h[*a].total_cmp(&h[*b])).unwrap();
    let ([x, z], bed) = (place(at), h[at]);
    let next = |deep: f32| {
        let mut next = load();
        for name in ["sim_meander_cell", "sim_meander_discharge"] {
            next.buffers.get_mut(name).unwrap().bytes.clear();
        }
        next.buffers.get_mut("sim_meander_strip_starts").unwrap().bytes.fill(0);
        let filled = next.buffers.get_mut("filled").unwrap();
        let mut f = filled.f32s().unwrap();
        for (k, f) in f.iter_mut().enumerate() {
            let [a, b] = place(k);
            if deep > 0.0 && (a - x).hypot(b - z) < 10.0 {
                *f = f.max(bed + deep / w.height_scale);
            }
        }
        filled.bytes = bytemuck::cast_slice(&f).to_vec();
        next
    };
    let middle = |deep: f32, leave: &str| {
        let sets = ["channel_res=1024", "vegetation=0", "clouds=0", "boulders=0", "water_sim=0", leave];
        let mut t = small_rig(load(), &sets);
        let ground = Vec3::new(x, bed * w.height_scale, z);
        let look = glam::camera::rh::view::look_at_mat4(ground + Vec3::new(0.0, 9.0, 0.1), ground, Vec3::Z);
        let camera = Camera { world_from_camera: look.inverse(), ..t.camera };
        t.frame(&camera);
        let (dir, carry, switches) = (renderer::resources::shaders(), Some(t.r.carry()), t.r.switches.clone());
        let memory = &mut Default::default();
        let new = Renderer::following(&t.gpu, next(deep), switches, &dir, Offscreen::FORMAT, SIZE, carry, memory);
        let mut new = new.unwrap();
        new.continue_from(&t.r);
        new.settle_at = Some(0.6);
        t.r = new;
        t.frame(&camera)
    };
    // Bildpunkte, an denen der Übergang ein verlassenes Bett zeigt.
    let bed_shows = |deep: f32| {
        let (with, without) = (middle(deep, "water_leave=1"), middle(deep, "water_leave=0"));
        with.chunks(4).zip(without.chunks(4)).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 8)).count()
    };
    let (dry, drowned) = (bed_shows(0.0), bed_shows(3.0));
    println!("verlassenes Bett an {dry} Bildpunkten, unter dem See an {drowned}");
    assert!(dry > 500, "nur {dry}: Der Test sieht das Bett nicht");
    assert!(drowned < 5, "im See steht an {drowned} Bildpunkten ein Altarm");
}

/// Der Schatten wechselt mit der Form: Im Tausch-Bild steht noch der des alten Stands, danach
/// geht er Bild für Bild in den eigenen über. Der neue Stand hat eine Rinne und einen Hügel, die
/// der alte nicht kennt.
#[test]
fn shadows_glide_into_the_next_state() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let n = 64;
    let scene = |raise: f32| {
        let dir = std::env::temp_dir().join(format!("rr-gpu-test-schattengleiten-{raise}-{}", std::process::id()));
        scene::synth::write(&dir, n).unwrap();
        let mut scene = scene::Scene::load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let scale = scene.manifest.world.height_scale;
        for name in ["heights", "filled"] {
            let mut h = scene.buffer(name).unwrap().f32s().unwrap();
            for (k, h) in h.iter_mut().enumerate() {
                let (x, z) = ((k % n) as f32 - 32.0, (k / n) as f32 - 30.0);
                let bump = |r: f32| (1.0 - r * r).max(0.0).powi(2);
                *h += raise * (8.0 * bump(x.hypot(z) / 6.0) - 2.0 * bump((x - z - 12.0) / 4.0)) / scale;
            }
            scene.buffers.get_mut(name).unwrap().bytes = bytemuck::cast_slice(&h).to_vec();
        }
        scene
    };
    // Erst nur die Sonnensicht (0 im Schatten, 255 in voller Sonne), dann das ganze Bild.
    for (name, view, far) in [("Sonne", "debug_view=7", 64), ("Bild", "debug_view=0", 24)] {
        let sets = ["vegetation=0", "water=0", "boulders=0", "sun_elevation=20", "sun_azimuth=90", view];
        swap_frames(&scene, &sets, name, far, 20);
    }
}

/// Im Tausch-Bild darf höchstens der `share`-te Teil der Punkte springen, die sich zwischen den Ständen
/// um mehr als `far` von 255 ändern.
fn swap_frames(scene: &dyn Fn(f32) -> scene::Scene, sets: &[&str], what: &str, far: u8, share: usize) {
    let mut t = small_rig(scene(0.0), sets);
    let (camera, pool) = (t.camera, renderer::pool::Pool::default());
    let build = |t: &Rig, raise, carry| {
        let (switches, dir) = (t.r.switches.clone(), renderer::resources::shaders());
        let memory = &mut Default::default();
        let make = || Renderer::following(&t.gpu, scene(raise), switches, &dir, Offscreen::FORMAT, SIZE, carry, memory);
        pool.scope(make).unwrap()
    };
    t.r = build(&t, 0.0, None);
    t.frame(&camera);
    // Wie im Spiel: Die grobe Form des nächsten Stands zeigt der alte schon als Verschiebung.
    let now = scene(1.0).buffer("heights").unwrap().f32s().unwrap();
    t.r.set_heights(&now);
    t.frame(&camera);
    let old = t.frame(&camera);
    let mut alone = small_rig(scene(1.0), sets);
    let own = alone.frame(&camera);
    // Das Ende misst sich am eingeschwungenen Bild: Im allerersten rauschen die Wolkentürme noch.
    for _ in 0..40 {
        alone.r.render(&alone.gpu, &camera, 0.0, 1.0 / 60.0, &alone.off.view);
    }
    let settled = alone.off.read(&alone.gpu);
    drop(alone);
    // Punkte, die sich um mehr als `far` von 255 ändern.
    let jump = |a: &[u8], b: &[u8]| (0..a.len()).step_by(4).filter(|&k| a[k].abs_diff(b[k]) > far).count();
    let change = jump(&old, &own);
    assert!(change > 300, "{what}: die Stände unterscheiden sich: {change}");
    let mut next = build(&t, 1.0, Some(t.r.carry()));
    while !next.advance(&t.gpu, &camera, 6.0) {}
    next.settle_seconds = 0.5;
    next.continue_from(&t.r);
    next.set_heights(&now);
    let retired = std::mem::replace(&mut t.r, next);
    let mut last = old;
    let mut most = (0, 0);
    for k in 0..40 {
        t.r.render(&t.gpu, &camera, 0.0, 1.0 / 60.0, &t.off.view);
        let px = t.off.read(&t.gpu);
        renderer::gpu::check_errors().unwrap();
        let moved = jump(&last, &px);
        if k == 0 {
            for (name, image) in [("alt", &last), ("tausch", &px), ("eigen", &own)] {
                show(&format!("gleiten-{what}-{name}.png"), image);
            }
        }
        if k == 0 {
            println!("{what}, Tausch-Bild: {moved} von {change} Punkten springen");
            assert!(moved * share < change, "{what}: im Tausch-Bild springen {moved} von {change} Punkten");
        }
        most = most.max((moved, k));
        last = px;
    }
    drop(retired);
    println!(
        "{what}, danach höchstens {} in Bild {}; am Ende {} neben dem eigenen",
        most.0,
        most.1,
        jump(&last, &settled)
    );
    assert!(most.0 * 6 < change, "{what}: in Bild {} springen {} von {change} Punkten", most.1, most.0);
    assert!(
        jump(&last, &settled) * 20 < change,
        "{what}: am Ende {} Punkte neben dem eigenen Stand",
        jump(&last, &settled)
    );
}

/// Die Wolkenbank am Hang liegt auf dem Boden, und der wechselt beim Tausch nicht: Hebt ein
/// Strich einen Berg in ihr Niveau, entsteht sie Bild für Bild, und versinkt ebenso.
#[test]
fn cloud_banks_glide_into_the_next_state() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let n = 64;
    let scene = |raise: f32| {
        let dir = std::env::temp_dir().join(format!("rr-gpu-test-wolkenbank-{raise}-{}", std::process::id()));
        scene::synth::write(&dir, n).unwrap();
        let mut scene = scene::Scene::load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let scale = scene.manifest.world.height_scale;
        for name in ["heights", "filled"] {
            let mut h = scene.buffer(name).unwrap().f32s().unwrap();
            for (k, h) in h.iter_mut().enumerate() {
                let d = ((k % n) as f32 - 36.0).hypot((k / n) as f32 - 40.0) / 10.0;
                *h += raise * 7.0 * (1.0 - d * d).max(0.0).powi(2) / scale;
            }
            scene.buffers.get_mut(name).unwrap().bytes = bytemuck::cast_slice(&h).to_vec();
        }
        // Feuchte Luft: ohne sie kondensiert nichts.
        scene.buffers.get_mut("sim_rain").unwrap().bytes = bytemuck::cast_slice(&vec![1.0f32; n * n]).to_vec();
        scene
    };
    // Dicht, damit im kleinen Bild die Bank zählt und nicht der Berg (5 × 1,5 je Einheit Extinktion).
    let sets =
        ["height_res=2048", "vegetation=0", "water=0", "boulders=0", "clouds=0", "cloud_banks=5", "cloud_shift=140"];
    // Enger als beim Schatten, denn die meisten geänderten Punkte gehören dem Berg. Auf dem Boden
    // des neuen Stands sprangen 3,1 und 3,8 %, auf dem gleitenden 0,3 und 0,5 %.
    swap_frames(&scene, &sets, "Wolkenbank", 12, 100);
    swap_frames(&|raise| scene(1.0 - raise), &sets, "Wolkenbank abgetragen", 12, 100);
}

/// Große Uploads laufen über einen eigenen Puffer: jede Schicht und Stufe kommt an, auch mit
/// Zeilen, die nicht auf 256 Bytes aufgehen.
#[test]
fn large_uploads_arrive_whole() {
    use renderer::memory::Tracked;
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let gpu = device();
    let data: Vec<f32> = (0..(301 * 300 + 150 * 150) * 4).map(|k| k as f32).collect();
    let texture = gpu.device.texture_with(
        &gpu.queue,
        &wgpu::TextureDescriptor {
            label: Some("Probe"),
            size: wgpu::Extent3d { width: 301, height: 300, depth_or_array_layers: 1 },
            mip_level_count: 2,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        bytemuck::cast_slice(&data),
    );
    let (first, second) = data.split_at(301 * 300 * 4);
    assert!(read_f32(&gpu, &texture, 0, 4) == first, "Stufe 0");
    assert!(read_f32(&gpu, &texture, 1, 4) == second, "Stufe 1");
    renderer::gpu::check_errors().unwrap();
}

/// V = 0 ändert kein Bild, ein Hügel aus V ist zu sehen, und `lift=0` schaltet ihn ab.
#[test]
fn lift_raises_the_ground_at_once() {
    let Some(mut t) = rig("lift", &["vegetation=0", "clouds=0"]) else { return };
    let camera = t.camera;
    let n = 64;
    t.frame(&camera);
    let flat = t.frame(&camera);
    let world = t.r.scene().manifest.world.clone();
    let base = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    t.r.set_heights(&base);
    assert_same(&flat, &t.frame(&camera), "V = 0");
    let hill = |raise: f32| -> Vec<f32> {
        (0..n * n)
            .map(|k| {
                let d = ((k % n) as f32 - 32.0).hypot((k / n) as f32 - 30.0) / 10.0;
                raise * (1.0 - d * d).max(0.0).powi(2)
            })
            .collect()
    };
    let changed = |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > 8).count();
    for raise in [4.0, -4.0] {
        let raised: Vec<f32> = base.iter().zip(hill(raise)).map(|(h, v)| h + v / world.height_scale).collect();
        t.r.set_heights(&raised);
        let px = t.frame(&camera);
        assert!(changed(&flat, &px) > 3000, "V = {raise}: {} Bytes", changed(&flat, &px));
        // Abgesenkt darf der Grund nicht schwarz werden.
        let dark = |px: &[u8]| px.as_chunks::<4>().0.iter().filter(|p| p[..3].iter().all(|c| *c < 12)).count();
        assert!(dark(&px) <= dark(&flat) + 60, "V = {raise}: {} schwarze Punkte, vorher {}", dark(&px), dark(&flat));
    }
    t.r.switches.set("lift", 0.0).unwrap();
    let off = t.frame(&camera);
    assert!(changed(&flat, &off) < 200, "lift=0: {} Bytes", changed(&flat, &off));
}

/// Auf dem Boden, den ein Strich hebt, steht sofort Fels, ringsum bleibt alles, wie es war. Ohne
/// Verschiebung ergibt dasselbe Gebiet dasselbe Relief: Kein Zwischenwert der Form bleibt liegen.
#[test]
fn rock_stands_on_raised_ground_at_once() {
    let sets = ["vegetation=0", "clouds=0", "relief_res=512"];
    let Some(mut t) = rig("strichfels", &sets) else { return };
    let (camera, n, res) = (t.camera, 64usize, 512usize);
    let world = t.r.scene().manifest.world.clone();
    let base = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    let fields = |t: &Rig| ["relief_weights", "relief_albedo"].map(|f| t.r.read_field(&t.gpu, f).unwrap());
    t.rest(&camera);
    let before = fields(&t);
    let (min, max) = ([20usize, 18usize], [44usize, 42usize]);
    t.r.set_heights(&base);
    let area = (max[0] - min[0]) * (max[1] - min[1]);
    let nothing = |cells: usize| vec![f32::MIN_POSITIVE; cells];
    t.r.strike(&Stroke { min, max, by: nothing(area) }, false);
    t.rest(&camera);
    // Die Normale nimmt hier einen Umweg, gerundet wird auf acht Bit.
    let off = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    let still = fields(&t);
    let most = [0, 1].map(|f| off(&still[f], &before[f]));
    assert!(most.iter().all(|m| *m <= 2), "ohne Verschiebung ändert sich das Relief um bis zu {most:?} von 255");

    // Am Fuß Steigung 2, auf halbem Weg nach oben 1.
    let top = 11.0 * world.cell;
    let from_top = |i: f32, j: f32| (i - 32.0).hypot(j - 30.0) / 11.0;
    let raised: Vec<f32> = (0..n * n)
        .map(|k| {
            let d = from_top((k % n) as f32 + 0.5, (k / n) as f32 + 0.5);
            base[k] + top * (1.0 - d * d).max(0.0) / world.height_scale
        })
        .collect();
    t.r.set_heights(&raised);
    let stroke = Stroke::between(n, &base, &raised).unwrap();
    assert!((0..2).all(|a| stroke.min[a] >= min[a] && stroke.max[a] <= max[a]));
    t.r.strike(&stroke, false);
    t.rest(&camera);
    let after = fields(&t);
    let per_cell = res / n;
    // Eine Zelle Gefälle, dazu der Umkreis, den der Fels liest.
    let reach = per_cell * 2 + 8;
    let inside = |k: usize, grow: usize| {
        let c = [k % res, k / res];
        (0..2).all(|a| c[a] + grow >= min[a] * per_cell && c[a] < max[a] * per_cell + grow)
    };
    // Die Flanke, soweit sie über dem Meer steht.
    let (mut rock, mut flank) = ([0u64; 2], 0);
    for k in 0..res * res {
        if !inside(k, reach) {
            assert!((0..2).all(|f| before[f][k * 4..k * 4 + 4] == after[f][k * 4..k * 4 + 4]), "Texel {k} liegt fern");
        }
        let cell = [k % res, k / res].map(|c| (c as f32 + 0.5) / per_cell as f32);
        let high = raised[cell[1] as usize * n + cell[0] as usize] > world.sea_level + 0.5 / world.height_scale;
        if (0.75..0.95).contains(&from_top(cell[0], cell[1])) && high {
            flank += 1;
            for (sum, f) in rock.iter_mut().zip([&before, &after]) {
                *sum += f[0][k * 4] as u64;
            }
        }
    }
    let share = rock.map(|r| r as f32 / 255.0 / flank as f32);
    // Läuft der Zeitraffer, bewegt die Sim den Boden überall. Das ist kein Strich und ändert hier nichts.
    let drift = |k: usize| 0.5 * world.cell * ((k % n) as f32 * 0.4).sin() / world.height_scale;
    t.r.set_heights(&raised.iter().enumerate().map(|(k, h)| h + drift(k)).collect::<Vec<_>>());
    t.r.strike(&Stroke { by: nothing(stroke.by.len()), ..stroke }, false);
    t.rest(&camera);
    let drifted = fields(&t);
    let most = [0, 1].map(|f| off(&drifted[f], &after[f]));
    assert!(most.iter().all(|m| *m <= 2), "das Relief unter dem Strich hängt an der Drift der Sim: {most:?} von 255");
    assert!(flank > 1000 && share[0] < 0.2 && share[1] > 0.4, "Fels an der Flanke vorher, nachher: {share:.2?}");
}

/// Hiebe an entfernten Stellen lassen das Gelände dazwischen in Ruhe, auch als ein Strich: Dort
/// ändert sich kein Texel, und das knappe Budget geht nicht dafür drauf. Gemessen 2 Bilder, mit einem
/// Rechteck um beide waren es 15.
#[test]
fn strokes_far_apart_leave_the_ground_between() {
    let Some(mut t) = rig("entfernt", &["vegetation=0", "clouds=0", "relief_res=512"]) else { return };
    let camera = t.camera;
    t.r.switches.set("relief_budget", 0.2).unwrap();
    t.rest(&camera);
    let before = t.r.read_field(&t.gpu, "relief_weights").unwrap();
    let base = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    let dab = |x: usize, z: usize| Stroke { min: [x, z], max: [x + 5, z + 5], by: vec![0.4; 25] };
    let both = dab(6, 6).and(&dab(52, 52));
    let mut raised = base.clone();
    for (k, by) in both.by.iter().enumerate() {
        raised[(k / 51 + 6) * 64 + k % 51 + 6] += by;
    }
    t.r.set_heights(&raised);
    t.r.strike(&both, false);
    let frames = t.rest(&camera);
    let after = t.r.read_field(&t.gpu, "relief_weights").unwrap();
    // Acht Texel je Zelle; zwei Zellen und neun Texel weit reicht ein Hieb.
    let near = |c: usize, at: usize| (at * 8 - 27..(at + 5) * 8 + 27).contains(&c);
    let (mut struck, mut between) = (0, 0);
    for k in (0..512 * 512).filter(|k| before[k * 4..k * 4 + 4] != after[k * 4..k * 4 + 4]) {
        let (x, z) = (k % 512, k / 512);
        *if [6, 52].iter().any(|a| near(x, *a) && near(z, *a)) { &mut struck } else { &mut between } += 1;
    }
    assert!(struck > 1000 && between == 0, "geändert: {struck} Texel an den Hieben, {between} dazwischen");
    assert!(frames < 6, "{frames} Bilder für zwei Hiebe");
}

/// Rund um einen Strich ist so weit nachgebacken, wie irgendein Texel nach ihm fragt: Backt alles noch
/// einmal, ändert sich nichts. Ohne Rand wären es 686 Werte, bis zu acht Texel weit.
#[test]
fn the_rework_of_a_stroke_reaches_far_enough() {
    let Some(mut t) = rig("umkreis", &["vegetation=0", "clouds=0", "relief_res=256"]) else { return };
    let (camera, n) = (t.camera, 64usize);
    t.rest(&camera);
    let world = t.r.scene().manifest.world.clone();
    let base = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    // Ein Klotz mit steiler Kante: So weit wie hier wirkt kein Hieb des Pinsels.
    let inner = |k: &usize| (16..48).contains(&(k % n)) && (16..48).contains(&(k / n));
    let peak = (0..n * n).filter(inner).max_by(|a, b| base[*a].total_cmp(&base[*b])).unwrap();
    let lo = [peak % n - 6, peak / n - 6];
    let block = |k: usize| (lo[0]..lo[0] + 12).contains(&(k % n)) && (lo[1]..lo[1] + 12).contains(&(k / n));
    let raised: Vec<f32> =
        (0..n * n).map(|k| base[k] + if block(k) { 6.0 * world.cell / world.height_scale } else { 0.0 }).collect();
    t.r.set_heights(&raised);
    t.r.strike(&Stroke::between(n, &base, &raised).unwrap(), false);
    t.rest(&camera);
    let fields = |t: &Rig| ["relief_weights", "relief_albedo"].map(|f| t.r.read_field(&t.gpu, f).unwrap());
    let part = fields(&t);
    for on in [0.0, 1.0] {
        t.r.switches.set("surface_ledges", on).unwrap();
        t.rest(&camera);
    }
    let whole = fields(&t);
    // Auch neu gebaut (Taste R) kennt das Relief den Strich noch.
    t.r.reload_shaders(&t.gpu).unwrap();
    t.rest(&camera);
    let anew = fields(&t);
    for f in 0..2 {
        let off = |seen: &[u8]| seen.iter().zip(&whole[f]).filter(|(a, b)| a.abs_diff(**b) > 4).count();
        let off = [&part, &anew].map(|seen| off(&seen[f]));
        assert!(off == [0, 0], "Feld {f}: {off:?} Werte zeigen noch den Boden vor dem Strich");
    }
}

/// Ein Strich, den ein knappes Budget nur in Scheiben nacharbeitet, endet im selben Bild wie einer in
/// einem Zug: An den Grenzen der Scheiben bleibt keine Naht.
#[test]
fn a_stroke_reworked_in_slices_leaves_no_seam() {
    let sets = ["vegetation=0", "clouds=0", "relief_res=512"];
    let picture = |budget: f32| {
        let mut t = rig(&format!("scheiben-{budget}"), &sets)?;
        let (mut camera, n) = (t.camera, 64usize);
        let world = t.r.scene().manifest.world.clone();
        let base = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
        let inner = |k: &usize| (20..44).contains(&(k % n)) && (20..44).contains(&(k / n));
        let peak = (0..n * n).filter(inner).max_by(|a, b| base[*a].total_cmp(&base[*b])).unwrap();
        let place = |k: usize| glam::Vec2::new((k % n) as f32, (k / n) as f32);
        let hill = |k: usize| 1.0 - (place(k).distance(place(peak)) / 14.0).powi(2);
        let raised: Vec<f32> =
            (0..n * n).map(|k| base[k] + 9.0 * world.cell * hill(k).max(0.0) / world.height_scale).collect();
        // Dicht über der Flanke: Dort zeichnen die Fenster um die Kamera, nicht die Weltstufe.
        let flank = peak + 5 * n + 5;
        let at = place(flank) * world.cell + glam::Vec2::from(world.grid_origin);
        let at = Vec3::new(at.x, raised[flank] * world.height_scale, at.y);
        let view = glam::camera::rh::view::look_at_mat4(at + Vec3::new(1.2, 1.5, 1.2), at, Vec3::Y);
        camera.world_from_camera = view.inverse();
        t.rest(&camera);
        t.r.switches.set("relief_budget", budget).unwrap();
        t.r.set_heights(&raised);
        t.r.strike(&Stroke::between(n, &base, &raised).unwrap(), false);
        let frames = t.rest(&camera);
        let px = t.frame(&camera);
        show(&format!("scheiben-{budget}.png"), &px);
        Some((px, frames))
    };
    let (Some((whole, once)), Some((sliced, often))) = (picture(1000.0), picture(0.02)) else { return };
    assert!(once < 4 && often > once + 4, "in einem Zug {once} Bilder, in Scheiben {often}");
    let off = whole.iter().zip(&sliced).filter(|(a, b)| a.abs_diff(**b) > 1).count();
    assert!(off == 0, "{off} Werte weichen ab");
}

/// Neben einem wandernden Lauf kommt der Boden von der Seite, auch über den Rand eines feinen Fensters hinweg. Dort
/// steht ein Saum, der erst seine Form hat: Bis zur Schattierung liegen in der Albedo die Bankwerte des Felses, und die
/// darf kein Bild zeigen. Hier lesen zwei Läufe andere Bankwerte, ihre Schattierung kennt sie nicht.
#[test]
fn ground_from_aside_shows_no_texel_without_its_shade() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let picture = |raw: &str, shift: u16| {
        let dir = std::env::temp_dir().join(format!("rr-gpu-test-fensterrand-shader-{}", std::process::id()));
        copy_dir(&renderer::resources::shaders(), &dir);
        let bake = dir.join("fields/relief/bake.wgsl");
        let mut code = std::fs::read_to_string(&bake).unwrap();
        let (store, load) = ("textureStore(o_attr, slot(i), attr);", "let attr = textureLoad(o_albedo, slot(i));");
        for (line, by) in [
            (store, format!("textureStore(o_attr, slot(i), vec4<f32>({raw}));")),
            (load, "let attr = vec4<f32>(0.5, 0.5, 0.5, 0.0);".into()),
        ] {
            assert!(code.contains(line), "bake.wgsl kennt {line} nicht mehr");
            code = code.replace(line, &by);
        }
        std::fs::write(&bake, code).unwrap();
        let sets = ["vegetation=0", "clouds=0", "water=0", "relief_res=512"];
        let mut t = small_rig_from(&dir, device(), synth("fensterrand"), &sets);
        // So nah, dass die feinen Fenster zeichnen, und so weit, dass ihre Ränder im Bild liegen.
        let mut camera = t.camera;
        let world = t.r.scene().manifest.world.clone();
        let heights = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
        let cell = 40 * world.n + 40;
        let at = glam::Vec2::splat(40.0) * world.cell + glam::Vec2::from(world.grid_origin);
        let at = Vec3::new(at.x, heights[cell].max(world.sea_level) * world.height_scale, at.y);
        let view = glam::camera::rh::view::look_at_mat4(at + Vec3::new(6.0, 14.0, 6.0), at, Vec3::Y);
        camera.world_from_camera = view.inverse();
        t.rest(&camera);
        let (switches, carry, memory) = (t.r.switches.clone(), Some(t.r.carry()), &mut Default::default());
        let (scene, format) = (synth("fensterrand"), Offscreen::FORMAT);
        let next = Renderer::following(&t.gpu, scene, switches, &dir, format, SIZE, carry, memory);
        let mut next = next.unwrap();
        while !next.advance(&t.gpu, &camera, 1e3) {}
        next.continue_from(&t.r);
        // Überall wandert ein Lauf, der schon da ist: Mitten im Übergang kommt jeder Stand von der halben Strecke.
        write_drift(&t.gpu, &next, [shift, 0, 0, half(1.0)]);
        next.settle_at = Some(0.5);
        t.r = next;
        t.rest(&camera);
        let px = t.frame(&camera);
        show(&format!("fensterrand-{}-{shift}.png", &raw[..1]), &px);
        let _ = std::fs::remove_dir_all(&dir);
        px
    };
    let far = half(1.0);
    let (a, b) = (picture("0.0, 1.0, 0.0, 1.0", far), picture("1.0, 0.0, 1.0, 0.0", far));
    let still = picture("0.0, 1.0, 0.0, 1.0", 0);
    let moved = a.iter().zip(&still).filter(|(a, b)| a.abs_diff(**b) > 8).count();
    assert!(moved > 500, "der Test sieht keinen Versatz ({moved} Werte)");
    assert_same(&a, &b, "Bankwerte im Bild");
}

/// Bäume und Wiese gehen im selben Bild mit dem Boden mit; unter Wasser steht nichts.
#[test]
fn plants_follow_the_lift() {
    let Some(mut t) = green_rig("mitgehen", &["clouds=0"]) else { return };
    let camera = t.camera;
    let world = t.r.scene().manifest.world.clone();
    let base = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    let mut feet = |raise: f32| -> std::collections::HashMap<[u32; 2], f32> {
        let raised: Vec<f32> = base.iter().map(|h| h + raise / world.height_scale).collect();
        t.r.set_heights(&raised);
        t.frame(&camera);
        t.r.vegetation_visible(&t.gpu).into_iter().map(|p| ([p[0].to_bits(), p[2].to_bits()], p[1])).collect()
    };
    let flat = feet(0.0);
    assert!(flat.len() > 200, "nur {} Pflanzen im Bild", flat.len());
    let up = feet(0.5);
    let both: Vec<f32> = up.iter().filter_map(|(k, y)| Some(y - flat.get(k)?)).collect();
    assert!(both.len() * 2 > flat.len(), "{} von {} Pflanzen wiedergefunden", both.len(), flat.len());
    let worst = both.iter().map(|d| (d - 0.5).abs()).fold(0.0, f32::max);
    assert!(worst < 1e-3, "V = 0,5: bis {worst} daneben");
    assert_eq!(feet(-100.0).len(), 0, "Pflanzen unter dem Meer");
    assert_eq!(feet(0.0).len(), flat.len(), "zurück auf null");
}

/// Hebt sich der Boden, gehen die Baumschatten mit ihm, sobald die Karte neu ausgewählt ist
/// (`GROW_STEP`): Eine ebenso gehobene Kamera sieht dieselben.
#[test]
fn tree_shadows_follow_the_lift() {
    // Die tiefe Sonne des Abends wirft genug Baumschatten ins Bild.
    let sets =
        ["mood=abend", "clouds=0", "water=0", "taa=0", "render_scale=1", "debug_view=7", "veg_wind=0", "veg_meadow=0"];
    let Some(mut t) = green_rig("schattenmit", &sets) else { return };
    let camera = close_camera(&mut t);
    let scale = t.r.scene().manifest.world.height_scale;
    let base = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    // Einmal läuft die Uhr des Bilds, einmal steht sie wie bei Standbildern. Der Wind ist aus.
    let mut clock = 0.0;
    let mut raised = |tick: f32, by: f32, crowns: f32| {
        t.r.switches.set("crown_shadow", crowns).unwrap();
        t.r.set_heights(&base.iter().map(|h| h + by / scale).collect::<Vec<_>>());
        let mut above = camera;
        above.world_from_camera.w_axis.y += by;
        clock += tick;
        t.r.render(&t.gpu, &above, clock, 0.0, &t.off.view);
        let px = t.off.read(&t.gpu);
        renderer::gpu::check_errors().unwrap();
        px
    };
    let far = |a: &[u8], b: &[u8]| (0..a.len()).step_by(4).filter(|&k| a[k].abs_diff(b[k]) > 64).count();
    // Bei stehender Uhr so wenig, dass nicht schon die Kamera die Karte neu füllt.
    for (tick, by) in [(1.0, 0.3), (0.0, 0.07)] {
        let (flat, up, bare) = (raised(tick, 0.0, 1.0), raised(tick, by, 1.0), raised(tick, 0.0, 0.0));
        let (moved, shaded) = (far(&flat, &up), far(&flat, &bare));
        println!("{moved} Punkte anders beschattet, {shaded} liegen im Baumschatten");
        assert!(shaded > 2000, "nur {shaded} Punkte im Baumschatten");
        assert!(moved * 20 < shaded, "Takt {tick}: {moved} von {shaded} Punkten im Baumschatten wechseln");
    }
}

/// Löst ein Stand den anderen ab, steht im ersten Bild jede bleibende Pflanze noch auf ihrem alten
/// Fuß, auch wo der Fels unter ihr in jedem Stand anders vorsteht (`surface_top` gegen `height`).
#[test]
fn plants_keep_their_footing_at_the_swap() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let scene = |years: f32| {
        let mut scene = stirred_scene(years);
        for (name, v) in [("sim_veg", 0.9f32), ("sim_rain", 0.9)] {
            let bytes = std::iter::repeat_n(v.to_le_bytes(), 64 * 64).flatten().collect();
            scene.buffers.get_mut(name).unwrap().bytes = bytes;
        }
        scene.buffers.get_mut("forest").unwrap().bytes = vec![255; 64 * 64];
        scene
    };
    type Feet = std::collections::HashMap<[u32; 2], f32>;
    let feet = |t: &mut Rig| -> Feet {
        let camera = t.camera;
        t.frame(&camera);
        t.r.vegetation_visible(&t.gpu).into_iter().map(|p| ([p[0].to_bits(), p[2].to_bits()], p[1])).collect()
    };
    // Wie weit der Fels über dem Gelände steht.
    let rock = |t: &Rig| -> Vec<f32> {
        let [top, ground] =
            ["surface_top", "height"].map(|n| read_f32(&t.gpu, &t.r.fields().get(n).unwrap().texture, 0, 1));
        top.iter().zip(ground).map(|(a, b)| a - b).collect()
    };
    let sets = ["clouds=0", "veg_meadow=0", "surface_keep=0", "height_res=1024"];
    let mut t = small_rig(scene(0.0), &sets);
    let (before, old_rock) = (feet(&mut t), rock(&t));
    let shown = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    let (switches, carry) = (t.r.switches.clone(), Some(t.r.carry()));
    let (dir, memory) = (renderer::resources::shaders(), &mut Default::default());
    let next = Renderer::following(&t.gpu, scene(1.0), switches, &dir, Offscreen::FORMAT, SIZE, carry, memory);
    let mut next = next.unwrap();
    next.set_heights(&shown);
    next.continue_from(&t.r);
    t.r = next;
    t.r.switches.set("settle_hold", 0.0).unwrap();
    let first = feet(&mut t);
    let (new_rock, rect) = (rock(&t), t.r.fields().get("height").unwrap().rect);
    let res = (new_rock.len() as f32).sqrt() as usize;
    // Je Pflanze: wie weit ihr Fuß springt, und wie weit der Fels unter ihr.
    let moved: Vec<[f32; 2]> = first
        .iter()
        .filter_map(|(k, y)| {
            let cell = |c: usize| ((f32::from_bits(k[c]) - rect[c]) * rect[2] * res as f32) as usize;
            let at = cell(1).min(res - 1) * res + cell(0).min(res - 1);
            Some([(y - before.get(k)?).abs(), (new_rock[at] - old_rock[at]).abs()])
        })
        .filter(|m| m[1] > 0.02)
        .collect();
    let [foot, rock] = [0, 1].map(|c| moved.iter().map(|m| m[c]).sum::<f32>() / moved.len().max(1) as f32);
    println!("{} Pflanzen auf verändertem Fels: er springt im Mittel um {rock:.3}, ihr Fuß um {foot:.3}", moved.len());
    assert!(moved.len() > 30, "nur {} Pflanzen auf verändertem Fels", moved.len());
    assert!(foot < 0.3 * rock, "der Fuß springt um {foot:.3} bei {rock:.3}");
}

/// Hebt sich das Land von einem Stand zum nächsten, bleiben die Pflanzen im Tausch-Bild stehen: Der
/// Übergang ist kein Strich, der sie räumt (`without_glide`). Auch dann, wenn der dritte Stand den
/// zweiten schon abgleicht, während der noch gleitet.
#[test]
fn a_swap_clears_no_plants_where_the_land_rises() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let scene = |raise: f32| {
        let mut scene = forest_scene("stufe", vec![255; 64 * 64]);
        let world = scene.manifest.world.clone();
        let mut h = scene.buffer("heights").unwrap().f32s().unwrap();
        for (k, h) in h.iter_mut().enumerate().filter(|(_, h)| **h > world.sea_level) {
            let block = (k % 64 / 8 + k / 64 / 8) % 2;
            *h += raise * block as f32 * world.cell / world.height_scale;
        }
        scene.buffers.get_mut("heights").unwrap().bytes = bytemuck::cast_slice(&h).to_vec();
        scene
    };
    let heights = |r: &Renderer| r.scene().buffer("heights").unwrap().f32s().unwrap();
    type Seen = std::collections::HashMap<[u32; 2], f32>;
    let seen = |t: &mut Rig, x: f32, from: &[f32]| -> Seen {
        let (camera, to) = (t.camera, heights(&t.r));
        t.r.settle_at = Some(x);
        t.r.set_heights(&from.iter().zip(to).map(|(a, b)| a + (b - a) * x).collect::<Vec<_>>());
        t.frame(&camera);
        t.r.vegetation_visible(&t.gpu).into_iter().map(|p| ([p[0].to_bits(), p[2].to_bits()], p[3])).collect()
    };
    // Anteil der Pflanzen, die im Bild danach fehlen oder anders groß sind.
    let lost = |before: &Seen, after: &Seen| {
        let kept = |(k, size): &(&[u32; 2], &f32)| after.get(*k).is_some_and(|s| (s / *size - 1.0).abs() < 0.1);
        1.0 - before.iter().filter(kept).count() as f32 / before.len() as f32
    };
    let follow = |t: &Rig, raise: f32| {
        let (switches, carry) = (t.r.switches.clone(), Some(t.r.carry()));
        let (dir, memory) = (renderer::resources::shaders(), &mut Default::default());
        Renderer::following(&t.gpu, scene(raise), switches, &dir, Offscreen::FORMAT, SIZE, carry, memory).unwrap()
    };
    let mut t = small_rig(scene(0.0), &["clouds=0", "veg_meadow=0", "veg_wind=0"]);
    let camera = t.camera;
    let low = heights(&t.r);
    let first = seen(&mut t, 1.0, &low);
    assert!(first.len() > 200, "nur {} Pflanzen im Bild", first.len());

    let mut next = follow(&t, 6.0);
    next.continue_from(&t.r);
    t.r = next;
    let one = lost(&first, &seen(&mut t, 0.0, &low));

    seen(&mut t, 0.25, &low);
    let mut next = follow(&t, 6.01);
    while !next.advance(&t.gpu, &camera, 4.0) {}
    let last = seen(&mut t, 1.0, &low);
    let high = heights(&t.r);
    next.continue_from(&t.r);
    t.r = next;
    let two = lost(&last, &seen(&mut t, 0.0, &high));
    println!("im Tausch-Bild fehlen {:.1} %, beim Tausch danach {:.1} %", one * 100.0, two * 100.0);
    assert!(one < 0.05 && two < 0.05, "{one} und {two} der Pflanzen fehlen im Tausch-Bild");
}

/// Die Wiese kennt ihren alten Fuß nicht: Wo eine Wand entsteht, steht im Tausch-Bild keine, statt
/// in der Luft zu hängen.
#[test]
fn no_meadow_hangs_where_a_wall_rises() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let scene = |raise: f32| {
        let mut scene = forest_scene("wand", vec![0; 64 * 64]);
        let world = scene.manifest.world.clone();
        let mut h = scene.buffer("heights").unwrap().f32s().unwrap();
        for (k, h) in h.iter_mut().enumerate().filter(|(_, h)| **h > world.sea_level) {
            *h += raise * ((k % 64 / 8) % 2) as f32 * world.cell / world.height_scale;
        }
        scene.buffers.get_mut("heights").unwrap().bytes = bytemuck::cast_slice(&h).to_vec();
        scene
    };
    let mut t = small_rig(scene(0.0), &["clouds=0", "veg_wind=0"]);
    let world = t.r.scene().manifest.world.clone();
    let low = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    // Halme des letzten Bilds, deren Abstand von der Mitte der Wand (in Zellen) `wanted` gefällt. Die Wand steht
    // zwischen den Spalten `i` und `i + 1`, dort ist das Gefälle 3. Bis zur nächsten Spalte läuft es auf 0 aus, und erst
    // unter 1,2 lässt `dug_scale` (veg.wgsl) alles stehen: ab 1,1 Zellen von der Mitte.
    let halms = |t: &Rig, i: usize, wanted: &dyn Fn(f32) -> bool| {
        let set = t.r.vegetation_plants(&t.gpu).into_iter().map(|p| [p[0].to_bits(), p[2].to_bits()]);
        let set: std::collections::HashSet<_> = set.collect();
        let seen = t.r.vegetation_visible(&t.gpu).into_iter();
        let meadow = seen.filter(|p| !set.contains(&[p[0].to_bits(), p[2].to_bits()]));
        let middle = world.grid_origin[0] + (i as f32 + 0.5) * world.cell;
        meadow.filter(|p| wanted((p[0] - middle).abs() / world.cell)).count()
    };
    let count = |t: &Rig, i: usize| [halms(t, i, &|d| d < 0.5), halms(t, i, &|d| d > 1.1)];
    // Die tiefste Stelle an Land zuerst, bis eine Wiese trägt.
    let land = |k: &usize| (k - 1..k + 3).all(|k| (k - 128..=k + 128).step_by(64).all(|k| low[k] > world.sea_level));
    let mut walls: Vec<usize> = (3 * 64..61 * 64).filter(|k| k % 64 % 8 == 7 && k % 64 < 60).filter(land).collect();
    walls.sort_by(|a, b| low[*a].total_cmp(&low[*b]));
    let found = walls.into_iter().step_by(4).take(40).find_map(|k| {
        let [x, z] = [k % 64, k / 64].map(|c| c as f32 * world.cell);
        let at = Vec3::new(
            world.grid_origin[0] + x + 0.5 * world.cell,
            low[k] * world.height_scale,
            world.grid_origin[1] + z,
        );
        let view = glam::camera::rh::view::look_at_mat4(at + Vec3::new(0.0, 1.8, 1.2), at, Vec3::Y);
        let camera = Camera { world_from_camera: view.inverse(), ..t.camera };
        t.frame(&camera);
        let [grew, beside] = count(&t, k % 64);
        (grew > 50 && beside > 50).then_some((camera, k % 64, grew, beside))
    });
    let (camera, column, grew, beside) = found.expect("nirgends Wiese an der künftigen Wand");
    let (switches, carry) = (t.r.switches.clone(), Some(t.r.carry()));
    let (dir, memory) = (renderer::resources::shaders(), &mut Default::default());
    let next = Renderer::following(&t.gpu, scene(6.0), switches, &dir, Offscreen::FORMAT, SIZE, carry, memory);
    let mut next = next.unwrap();
    next.settle_at = Some(0.0);
    next.set_heights(&low);
    next.continue_from(&t.r);
    t.r = next;
    t.frame(&camera);
    let [hangs, rest] = count(&t, column);
    println!("Halme vor und nach dem Tausch: auf der Wand {grew} und {hangs}, daneben {beside} und {rest}");
    assert!(hangs * 50 < grew, "{hangs} von {grew} Halmen hängen an der Wand");
    assert!(rest * 10 > beside * 9, "daneben stehen nur noch {rest} von {beside} Halmen");
}

/// Synth-Szene aus `dir` mit Waldinseln; `shift` = ein anderer, ähnlicher Stand.
fn islands(dir: &std::path::Path, shift: usize) -> scene::Scene {
    let mut scene = scene::Scene::load(dir).unwrap();
    let bytes = |v: f32| std::iter::repeat_n(v.to_le_bytes(), 64 * 64).flatten().collect::<Vec<u8>>();
    for (name, v) in [("sim_veg", 0.9), ("sim_rain", 0.6), ("sim_barAge", -1.0)] {
        scene.buffers.get_mut(name).unwrap().bytes = bytes(v);
    }
    let island = |k: usize| if cell_noise(k + shift, 64, 9) > -0.2 { 255 } else { 0 };
    scene.buffers.get_mut("forest").unwrap().bytes = (0..64 * 64).map(island).collect();
    scene
}

/// Der Nachfolger lässt seinen Vorgänger los: Zehn Übernahmen brauchen nicht mehr Speicher als vier, nach
/// denen derselbe Stand steht. Der Treiber zählt den ganzen Prozess, nebenher laufende Tests zählten mit.
#[ignore = "braucht --test-threads=1"]
#[test]
fn ten_takeovers_do_not_grow() {
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-zehn-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let mut t = small_rig(islands(&dir, 0), &["clouds=0"]);
    let camera = t.camera;
    t.frame(&camera);
    let megabytes = |t: &Rig| {
        t.gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        renderer::memory::driver_bytes(&t.gpu.device).expect("niemand zählt den Speicher") / 1_000_000
    };
    let (mut after, mut peak) = (vec![megabytes(&t)], 0);
    let mut memory = scene::Memory::default();
    for k in 1..=10 {
        let (switches, shaders) = (t.r.switches.clone(), renderer::resources::shaders());
        let (next, carry) = (islands(&dir, k % 2 * 2), Some(t.r.carry()));
        let next =
            Renderer::following(&t.gpu, next, switches, &shaders, Offscreen::FORMAT, SIZE, carry, &mut memory).unwrap();
        peak = peak.max(megabytes(&t));
        drop(std::mem::replace(&mut t.r, next));
        t.frame(&camera);
        t.frame(&camera);
        after.push(megabytes(&t));
    }
    println!("Speicher nach jeder Übernahme (MB): {after:?}, Spitze beim Bau {peak}");
    assert!(after[10] <= after[4] + 20, "wächst: {after:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ist der Übergang zu Ende, hält der Nachfolger von seinem Vorgänger nur noch die Sim-Höhe (2 MiB), für die Pflanzen.
/// Sonst lebt genau das, was vor der Übernahme lebte. Nur der Allokator von wgpu nennt je Label, was noch lebt, unter
/// Metal gibt es ihn nicht.
#[cfg(not(target_os = "macos"))]
#[test]
fn nothing_of_the_predecessor_outlives_the_glide() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-losgelassen-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let mut t = small_rig(islands(&dir, 0), &["clouds=0"]);
    let camera = t.camera;
    let living = |t: &Rig| {
        t.gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let mut count = std::collections::BTreeMap::<String, i32>::new();
        // Was wgpu für sich anlegt, hat keinen Vorgänger.
        let all = t.gpu.device.generate_allocator_report().unwrap().allocations;
        let ours = all.into_iter().filter(|a| !a.name.starts_with("(wgpu"));
        // Die Blöcke der Synthese hat nur, wer von einem anderen erbt.
        let ours = ours.filter(|a| !["heights", "synth blocks"].contains(&&*a.name));
        ours.for_each(|a| *count.entry(a.name).or_default() += 1);
        count
    };
    (0..2).for_each(|_| drop(t.frame(&camera)));
    let before = living(&t);
    let (switches, shaders, carry) = (t.r.switches.clone(), renderer::resources::shaders(), Some(t.r.carry()));
    let (next, memory) = (islands(&dir, 2), &mut Default::default());
    let _ = std::fs::remove_dir_all(&dir);
    let next = Renderer::following(&t.gpu, next, switches, &shaders, Offscreen::FORMAT, SIZE, carry, memory);
    let mut next = next.unwrap();
    next.continue_from(&t.r);
    t.r = next;
    let more = |t: &Rig| -> Vec<String> {
        let now = living(t).into_iter().filter(|(name, n)| before.get(name).is_none_or(|b| n > b));
        now.map(|(name, _)| name).collect()
    };
    t.r.settle_at = Some(0.5);
    t.frame(&camera);
    assert!(more(&t).iter().any(|name| name == "crown"), "der Übergang braucht beide Kronenfelder");
    t.r.settle_at = Some(1.0);
    (0..2).for_each(|_| drop(t.frame(&camera)));
    // Frei gibt es ein eigener Faden.
    for _ in 0..500 {
        if more(&t).is_empty() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("es lebt noch {:?}", more(&t));
}

/// Passt etwas nicht mehr in den Grafikspeicher, sagt der Fehler genau das, auch wenn danach alles an der ungültigen
/// Textur scheitert. Das Gerät rechnet danach weiter. Die Schwelle hält den Treiber davon ab, es mit Auslagern zu
/// versuchen, das kann nur Vulkan.
#[cfg(not(target_os = "macos"))]
#[test]
fn full_memory_is_told_as_such() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    (desc.backends, desc.memory_budget_thresholds.for_resource_creation) = (wgpu::Backends::VULKAN, Some(70));
    let gpu = Gpu::with_instance(wgpu::Instance::new(desc), None).unwrap();
    let clear = |size: u32, layers: u32| {
        gpu.validated(|| {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("voll"),
                size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: layers },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                array_layer_count: Some(1),
                ..Default::default()
            });
            let ops = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store };
            let target = wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops };
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(target)],
                ..Default::default()
            }));
            gpu.queue.submit([encoder.finish()]);
            Ok(())
        })
    };
    // 128 GiB.
    let full = clear(16384, 64).unwrap_err();
    assert!(full.is::<renderer::gpu::OutOfMemory>(), "{full:#}");
    assert_eq!(full.to_string(), "Der Grafikspeicher ist voll");
    clear(64, 1).unwrap();
    renderer::gpu::check_errors().unwrap();
}

/// Ausgleiten nach einem neuen Stand: am Anfang steht der alte Bestand, am Ende genau der, der
/// ohne Übergang dastünde, dazwischen ändert sich jede Pflanze nur in der Größe.
#[test]
fn the_stock_glides_into_the_next_state() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-ausgleiten-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let scene = |shift: usize| islands(&dir, shift);
    type Stock = std::collections::HashMap<[u32; 2], f32>;
    // Ohne die Wiese: sie mischt ihre Felder und hat eigene Größen.
    let sets = ["clouds=0", "veg_meadow=0"];
    let stock = |t: &mut Rig| -> Stock {
        let camera = t.camera;
        t.frame(&camera);
        let seen = t.r.vegetation_visible(&t.gpu);
        // Im LOD-Übergang steht eine Pflanze zweimal in den Listen.
        seen.into_iter().map(|p| ([p[0].to_bits(), p[2].to_bits()], p[3])).collect()
    };
    let mut old = small_rig(scene(0), &sets);
    let before = stock(&mut old);
    // Wer in der Welt steht, auch zu klein zum Zeichnen.
    let places = |t: &Rig| -> std::collections::HashSet<[u32; 2]> {
        t.r.vegetation_plants(&t.gpu).iter().map(|p| [p[0].to_bits(), p[2].to_bits()]).collect()
    };
    let old_places = places(&old);
    let next = |old: &Rig, glide: f32| {
        let mut switches = old.r.switches.clone();
        switches.set("veg_settle", glide).unwrap();
        let shaders = renderer::resources::shaders();
        let carry = Some(old.r.carry());
        let memory = &mut Default::default();
        Renderer::following(&old.gpu, scene(2), switches, &shaders, Offscreen::FORMAT, SIZE, carry, memory).unwrap()
    };
    let (hard, soft) = (next(&old, 0.0), next(&old, 1.0));
    let apart = |a: &Stock, b: &Stock| -> (usize, f32) {
        let lone = a.keys().filter(|k| !b.contains_key(*k)).count() + b.keys().filter(|k| !a.contains_key(*k)).count();
        let sizes = a.iter().filter_map(|(k, v)| Some((v / b.get(k)? - 1.0).abs()));
        (lone, sizes.fold(0.0, f32::max))
    };
    old.r = hard;
    let after = stock(&mut old);
    let new_places = places(&old);
    let changed = apart(&before, &after).0;
    assert!(changed > 100, "der Wald muss sich ändern: {changed} von {}", before.len());
    old.r = soft;
    old.r.switches.set("settle_hold", 0.0).unwrap();
    let start = stock(&mut old);
    let (lone, size) = apart(&before, &start);
    println!(
        "Bestand {} → {}, {changed} verschieden; Uhr 0: {lone} verschieden, Größe bis {size}",
        before.len(),
        after.len()
    );
    assert!(lone * 50 < changed && size < 0.02, "Uhr 0: {lone} von {changed} springen, Größe bis {size}");
    old.r.switches.set("settle_hold", 0.5).unwrap();
    let middle = stock(&mut old);
    // Bleibende stehen still. Andere sind kleiner als in ihrem Stand; die kleinsten fallen dabei
    // unter die Grenze, ab der etwas gezeichnet wird.
    let stays = before.iter().filter(|(k, v)| after.get(*k).is_some_and(|w| (*v / w - 1.0).abs() < 1e-3));
    let moved = stays.clone().filter(|(k, v)| middle.get(*k).is_none_or(|w| (*v / w - 1.0).abs() > 1e-3)).count();
    let stays = stays.count();
    assert!(moved == 0 && stays > 1000, "{moved} von {stays} bleibenden Pflanzen");
    let full = |k: &[u32; 2]| old_places.contains(k) != new_places.contains(k);
    let grown = middle.iter().filter(|(k, _)| full(k));
    let grown: Vec<f32> = grown.filter_map(|(k, v)| Some(v / before.get(k).or(after.get(k))?)).collect();
    println!("Uhr 0,5: {} wachsen oder schrumpfen", grown.len());
    assert!(grown.len() * 4 > changed, "auf halbem Weg fehlen Pflanzen: {} von {changed}", grown.len());
    // Die Fläche der Krone ist halb so groß; was dabei nur noch wenige Pixel hoch ist, blendet
    // die Auswahl zusätzlich aus, ist also noch kleiner, nie größer.
    let half = 0.5f32.sqrt();
    let (exact, larger) = (|v: &&f32| (**v - half).abs() < 0.01, |v: &&f32| **v > half + 0.01);
    let (exact, larger) = (grown.iter().filter(exact).count(), grown.iter().filter(larger).count());
    assert!(larger == 0 && exact * 2 > grown.len(), "{larger} zu groß, {exact} von {} genau", grown.len());
    old.r.switches.set("settle_hold", 1.0).unwrap();
    // Die Größe erneuert sich nur langsam (match.wgsl): Sie liegt zwischen altem und neuem Stand.
    let end = stock(&mut old);
    // Knapp an der Zeichengrenze entscheidet die Größe, ob eine Pflanze im Bild ist.
    let lone = apart(&after, &end).0;
    assert!(lone * 50 < changed, "Uhr 1: {lone} Pflanzen anders als im neuen Bestand");
    let between = |(k, v): (&[u32; 2], &f32)| {
        let Some(b) = after.get(k) else { return true };
        let a = before.get(k).unwrap_or(b);
        *v > a.min(*b) * 0.99 && *v < a.max(*b) * 1.01
    };
    assert!(end.iter().all(between), "Uhr 1: Größe außerhalb beider Stände");

    // Was ein Strich unter Wasser gesetzt hat, ist schon weg und taucht beim Tausch nicht auf.
    let mut old = small_rig(scene(0), &sets);
    stock(&mut old);
    let base = old.r.scene().buffer("heights").unwrap().f32s().unwrap();
    let sunk: Vec<f32> = base.iter().map(|h| h - 100.0).collect();
    old.r.set_heights(&sunk);
    assert!(stock(&mut old).is_empty(), "Strich unter das Meer");
    old.r = next(&old, 1.0);
    old.r.switches.set("settle_hold", 0.0).unwrap();
    let back = stock(&mut old).into_iter().filter(|(k, _)| before.contains_key(k)).count();
    assert!(back * 20 < before.len(), "{back} geräumte Pflanzen tauchen wieder auf");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ein Stand, den niemand sieht, setzt seinen Bestand in die Puffer, die er mit dem gezeigten teilt. Der nächste macht
/// dort weiter und lässt den Wald für dieselben Jahre nicht noch einmal nachwachsen.
#[test]
fn a_discarded_state_does_not_age_the_forest_twice() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-verworfen-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let pool = renderer::pool::Pool::default();
    let gpu = device();
    // Anderer Regen, andere Bäume: Wer erneuert wird, sieht danach anders aus.
    let build = |year: f64, rain: f32, carry| {
        let mut scene = islands(&dir, 0);
        scene.manifest.world.year = year;
        scene.buffers.get_mut("sim_rain").unwrap().bytes =
            std::iter::repeat_n(rain.to_le_bytes(), 64 * 64).flatten().collect();
        let (mut switches, shaders) = (renderer::default_switches(), renderer::resources::shaders());
        for set in ["clouds=0", "veg_settle=0", "height_res=256", "relief_res=128"] {
            apply(&mut switches, set);
        }
        let memory = &mut Default::default();
        let build = || Renderer::following(&gpu, scene, switches, &shaders, Offscreen::FORMAT, SIZE, carry, memory);
        let mut r = pool.scope(build).unwrap();
        let camera = Camera::from_scene(&r.scene().manifest.camera);
        r.fields_aside(&gpu, || camera);
        r
    };
    let trees = |r: &Renderer| -> std::collections::HashMap<[u32; 2], (usize, f32)> {
        r.vegetation_trees(&gpu).iter().map(|t| (t.place, (t.species, t.height))).collect()
    };
    let apart = |a: &Renderer, b: &Renderer| {
        let (a, b) = (trees(a), trees(b));
        // Büsche hängen auch am Standort, und den rundet jeder Stand gewürfelt: Ihre Höhe schwankt um wenige Prozent.
        let same = |v: &(usize, f32), w: &(usize, f32)| v.0 == w.0 && (v.1 / w.1 - 1.0).abs() < 0.05;
        a.iter().filter(|(k, v)| !b.get(*k).is_some_and(|w| same(v, w))).count() as f32 / a.len() as f32
    };
    let shown = build(0.0, 0.6, None);
    let unseen = build(500.0, 0.1, Some(shown.carry()));
    let next = build(501.0, 0.1, Some(shown.carry()));
    let (aged, again) = (apart(&shown, &unseen), apart(&unseen, &next));
    println!("500 Jahre: {aged:.3} anders, ein Jahr danach {again:.3}");
    assert!(aged > 0.02, "der Wald muss sich ändern: {aged}");
    assert!(again < 0.1 * aged, "der verworfene Stand zählt doppelt: {again} gegen {aged}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn synth_scene_renders() {
    let Some(mut t) = rig("bild", &[]) else { return };
    let camera = t.camera;
    let px = t.frame(&camera);
    let (sky, ground) = (at(&px, 160, 2), at(&px, 160, 120));
    assert!(sky[2] > sky[0], "Himmel oben bläulich: {sky:?}");
    assert_ne!(sky, ground, "Gelände unterscheidet sich vom Himmel");
}

/// Das Referenzbild glättet Kanten, lässt die Helligkeit aber stehen.
#[test]
fn the_reference_smooths_edges() {
    let Some(mut t) = rig("referenz", &[]) else { return };
    let camera = t.camera;
    let late = |t: &mut Rig| (0..16).map(|_| t.frame(&camera)).last().unwrap();
    let plain = late(&mut t);
    t.r.start_accumulation();
    let reference = late(&mut t);
    let mean = |p: &[u8]| p.iter().map(|&b| b as f64).sum::<f64>() / p.len() as f64;
    let edges = |p: &[u8]| p.windows(5).map(|w| w[0].abs_diff(w[4]) as f64).sum::<f64>() / p.len() as f64;
    let (before, after) = (edges(&plain), edges(&reference));
    assert!(after < 0.9 * before, "Kanten {after} statt {before}");
    assert!((mean(&plain) - mean(&reference)).abs() < 1.0, "{} gegen {}", mean(&plain), mean(&reference));
}

/// Neue interne Auflösung (Referenzbild, Fenstergröße) legt ALLE bildgroßen Ziele
/// neu an: das Bild bleibt da und kommt nach dem Rückweg unverändert zurück.
#[test]
fn accumulation_and_resize_keep_the_image() {
    // Mit allem, was eigene Ziele hat: Wasser samt Abziehbild, Wolken, Luft.
    let Some(mut t) = rig("groesse", &["render_scale=0.67", "water_bed=1", "cloud_grow=4", "cloud_temporal=0"]) else {
        return;
    };
    let camera = t.camera;
    let mean = |p: &[u8]| p.iter().map(|&b| b as f64).sum::<f64>() / p.len() as f64;
    let first = t.frame(&camera);
    assert!(mean(&first) > 100.0, "Bild leer: {}", mean(&first)); // Schwarz ergibt durch Alpha 64.

    t.r.start_accumulation();
    let mut reference = Vec::new();
    for _ in 0..4 {
        reference = t.frame(&camera);
    }
    assert_eq!(t.r.internal_size(), SIZE);
    assert!((mean(&reference) - mean(&first)).abs() < 4.0, "{} gegen {}", mean(&reference), mean(&first));

    // Mitten im Referenzbild beginnt das Mittel mit neuen Shadern und in neuer Größe von vorn.
    t.r.reload_shaders(&t.gpu).unwrap();
    let reloaded = mean(&t.frame(&camera));
    assert!((reloaded - mean(&first)).abs() < 4.0, "{reloaded} gegen {}", mean(&first));
    t.r.resize(&t.gpu, [240, 135]);
    let small = Offscreen::new(&t.gpu.device, [240, 135]);
    t.r.render(&t.gpu, &camera, 0.0, 0.0, &small.view);
    let px = small.read(&t.gpu);
    renderer::gpu::check_errors().unwrap();
    assert_eq!(t.r.internal_size(), [240, 135], "das Referenzbild folgt der neuen Größe nicht");
    assert!((mean(&px) - mean(&first)).abs() < 4.0, "{} gegen {}", mean(&px), mean(&first));
    t.r.stop_accumulation();
    t.r.resize(&t.gpu, SIZE);
    // Welches Pixel je 2×2-Block die Wolken rechnen, wechselt über vier Bilder.
    let back = (0..4).map(|_| rmse(&t.frame(&camera), &first)).fold(f64::MAX, f64::min);
    assert!(back < 1.0, "{back}");
}

/// Verschiebung UND Drehung: jeder Pixel (Gelände, Meer im Forward-Pass, Himmel)
/// trägt die Bewegung, die sich aus Abstand und beiden Kameras ergibt.
#[test]
fn motion_matches_camera_translation() {
    let Some(mut t) = rig("verschiebung", &["jitter=1", "clouds=0", "cloud_banks=0"]) else { return };
    let before = t.camera;
    let moved = Mat4::from_translation(Vec3::new(0.6, 0.2, -0.4)) * before.world_from_camera;
    let now = Camera { world_from_camera: moved * Mat4::from_rotation_y(0.01), ..before };
    t.frame(&before);
    t.frame(&now);
    let (w, h) = (SIZE[0] as f32, SIZE[1] as f32);
    let half = (now.fov_y * 0.5).tan();
    let mut seen = [0; 3];
    for (k, [u, v, z, class]) in t.r.probe(&t.gpu).into_iter().enumerate() {
        // Der Jitter (≤ 0,5 px) verschiebt nur, WELCHER Punkt im Pixel liegt.
        let (x, y) = ((k as u32 % SIZE[0]) as f32 + 0.5, (k as u32 / SIZE[0]) as f32 + 0.5);
        let ray = Vec3::new((2.0 * x / w - 1.0) * half * w / h, (1.0 - 2.0 * y / h) * half, -1.0);
        let world = if z > 0.0 {
            now.world_from_camera.transform_point3(ray * z)
        } else {
            before.position() + now.world_from_camera.transform_vector3(ray) * 100.0
        };
        let (ox, oy, _) = before.project(world, SIZE).unwrap();
        let off = Vec3::new(u * w - (x - ox), v * h - (y - oy), 0.0).length();
        assert!(off < 0.15, "Pixel ({x}, {y}), Klasse {class}, Abstand {z}: {off} px daneben");
        seen[if z == 0.0 { 0 } else { 1 + (class as u32 == renderer::passes::probe::FORWARD) as usize }] += 1;
    }
    assert!(seen.iter().all(|&n| n > 100), "Himmel, Grund, Wasser im Bild: {seen:?}");
}

fn rmse(a: &[u8], b: &[u8]) -> f64 {
    let sum: f64 = a.iter().zip(b).map(|(&x, &y)| (x as f64 - y as f64).powi(2)).sum();
    (sum / a.len() as f64).sqrt()
}

/// TAAU aus 0,67 kommt der nativen Referenz viel näher als das hochgezogene
/// Einzelbild und steht auf ruhender Kamera still.
#[test]
fn taau_converges_to_reference_and_holds_still() {
    // Ohne Schärfung (gewollte Abweichung) und Talnebel (sein Volumen hängt an
    // der internen Größe): gemessen wird nur das Sammeln.
    let Some(mut t) = rig("taau", &["stress=1", "sharpen=0", "air_mist=0"]) else { return };
    let camera = t.camera;
    t.r.start_accumulation();
    let mut reference = Vec::new();
    for _ in 0..64 {
        reference = t.frame(&camera);
    }
    t.r.stop_accumulation();
    t.r.switches.set("render_scale", 0.67).unwrap();
    let single = t.frame(&camera);
    assert_eq!(t.r.internal_size(), [214, 121]);
    t.r.switches.set("taa", 1.0).unwrap();
    for _ in 0..63 {
        t.frame(&camera);
    }
    let (a, b) = (t.frame(&camera), t.frame(&camera));
    let (raw, resolved, calm) = (rmse(&single, &reference), rmse(&b, &reference), rmse(&a, &b));
    eprintln!("Einzelbild {raw:.2}, TAAU {resolved:.2}, Bild zu Bild {calm:.2}");
    assert!(resolved < 0.6 * raw, "{resolved} gegen {raw}");
    assert!(calm < 0.25 * raw, "{calm} gegen {raw}");
}

/// In zwei Hälften eingereicht (`Renderer::halves`), fremde Arbeit auf der GPU dazwischen: dasselbe Bild, auch über
/// Bilder hinweg. Vergisst jemand `finish`, holt das nächste Bild den Rest nach.
#[test]
fn a_picture_in_two_halves_is_the_same_picture() {
    let sets = ["taa=1", "render_scale=0.67", "bloom=1", "stress=1", "cloud_grow=4"];
    let Some(mut whole) = rig("ganz", &sets) else { return };
    let mut halves = rig("haelften", &sets).unwrap();
    halves.r.halves = true;
    let other = Offscreen::new(&halves.gpu.device, SIZE);
    let mut camera = whole.camera;
    for n in 0..12 {
        camera.world_from_camera = Mat4::from_rotation_y(0.01) * camera.world_from_camera;
        whole.r.render(&whole.gpu, &camera, n as f32 / 60.0, 1.0 / 60.0, &whole.off.view);
        halves.r.render(&halves.gpu, &camera, n as f32 / 60.0, 1.0 / 60.0, &halves.off.view);
        other.read(&halves.gpu);
        if n != 5 {
            assert!(halves.r.finish(&halves.gpu).is_some(), "der Rest fehlte noch");
            assert!(halves.r.finish(&halves.gpu).is_none(), "nur einmal");
            assert_same(&whole.off.read(&whole.gpu), &halves.off.read(&halves.gpu), &format!("Bild {n}"));
        }
    }
    renderer::gpu::check_errors().unwrap();
}

/// Regelt `pace` die interne Auflösung, bleibt das Bild stehen: Der Verlauf überlebt den
/// Wechsel, und kein Weltfeld rechnet neu.
#[test]
fn a_new_internal_size_keeps_history_and_fields() {
    let Some(mut t) = rig("aufloesung", &["taa=1", "stress=1", "sharpen=0", "cloud_grow=4"]) else { return };
    let camera = t.camera;
    let settle = |t: &mut Rig, n: u32| (0..n).map(|_| t.frame(&camera)).last().unwrap();
    t.r.set_scale(Some(0.67));
    let before = settle(&mut t, 64);
    let _ = t.r.trace.take();
    t.r.set_scale(Some(0.5));
    let changed = t.frame(&camera);
    assert_eq!(t.r.internal_size(), [160, 90]);
    let (_, events) = t.r.trace.take();
    assert_eq!(events.len(), 1, "nur die neue Bildgröße: {events:?}");
    // Zum Vergleich dieselbe Auflösung ohne Verlauf: das rohe Einzelbild.
    t.r.set_scale(None);
    t.r.switches.set("render_scale", 0.5).unwrap();
    t.r.resize(&t.gpu, [SIZE[0] + 2, SIZE[1]]);
    t.r.resize(&t.gpu, SIZE);
    let fresh = t.frame(&camera);
    let (kept, lost) = (rmse(&changed, &before), rmse(&fresh, &before));
    eprintln!("Wechsel 0,67 → 0,5: {kept:.2}, ohne Verlauf {lost:.2}");
    assert!(kept < 0.35 * lost, "{kept} gegen {lost}");
}

/// Übernimmt ein neuer Renderer denselben Weltstand, steht das Bild; ohne `continue_from`
/// begänne es mit dem rohen Einzelbild. Beides, ob seine Felder am Stück entstehen oder in
/// Scheiben neben den Bildern des Vorgängers.
#[test]
fn a_successor_continues_the_picture() {
    let sets = ["taa=1", "render_scale=0.67", "stress=1", "sharpen=0", "cloud_grow=4"];
    // Derselbe Stand noch einmal, auf demselben Gerät.
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-nachfolger-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let shaders = renderer::resources::shaders();
    for sliced in [false, true] {
        // Je Lauf ein eigener Vorgänger: Der Nachfolger schreibt in dessen Verläufen weiter.
        let Some(mut a) = rig("vorgaenger", &sets) else { return };
        let camera = a.camera;
        let before = (0..64).map(|_| a.frame(&camera)).last().unwrap();
        let next = a.frame(&camera);
        let calm = rmse(&next, &before);
        let draw = |r: &mut Renderer| {
            r.render(&a.gpu, &camera, 0.0, 0.0, &a.off.view);
            a.off.read(&a.gpu)
        };
        let scene = scene::Scene::load(&dir).unwrap();
        let set = a.r.switches.clone();
        let format = Offscreen::FORMAT;
        let carry = Some(a.r.carry());
        let memory = &mut Default::default();
        let mut b = Renderer::following(&a.gpu, scene, set, &shaders, format, SIZE, carry, memory).unwrap();
        if sliced {
            assert!((0..2000).any(|_| b.advance(&a.gpu, &camera, 2.0)), "`advance` wird nicht fertig");
        } else {
            // Am Stück: `first_frame` rechnete die Felder auch in Scheiben.
            b.render(&a.gpu, &camera, 0.0, 0.0, &a.off.view);
        }
        b.continue_from(&a.r);
        let kept = rmse(&draw(&mut b), &next);
        b.mark_history_lost();
        let lost = rmse(&draw(&mut b), &next);
        renderer::gpu::check_errors().unwrap();
        eprintln!("Tausch {kept:.2} (Scheiben: {sliced}), Bild zu Bild {calm:.2}, ohne Verlauf {lost:.2}");
        assert!(kept < 2.0 * calm + 0.3 && kept < 0.2 * lost, "{kept} (ruhig {calm}, ohne Verlauf {lost})");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Nach einem langen Bild (Hänger, Zeitsprung) steht das neue Licht schneller im Bild
/// als mit demselben Verlauf nach einem kurzen: nichts zieht nach. Maß ist die mittlere
/// Helligkeit; der RMSE wäre vor allem das Rauschen des kurzen Verlaufs.
#[test]
fn taau_forgets_after_a_long_frame() {
    let sets =
        ["render_scale=0.67", "taa=1", "stress=1", "light_budget=0", "clouds=0", "air_mist=0", "sun_elevation=20"];
    let Some(mut t) = rig("langes-bild", &sets) else { return };
    let camera = t.camera;
    let run = |t: &mut Rig, frames: u32, dt: f32| {
        for _ in 0..frames {
            t.r.render(&t.gpu, &camera, 0.0, dt, &t.off.view);
        }
        t.off.read(&t.gpu)
    };
    let mut lag = |dt: f32| {
        t.r.switches.set("sun_elevation", 20.0).unwrap();
        run(&mut t, 80, 1.0 / 60.0);
        t.r.switches.set("sun_elevation", 50.0).unwrap();
        run(&mut t, 1, dt);
        let soon = run(&mut t, 1, 1.0 / 60.0);
        let settled = run(&mut t, 120, 1.0 / 60.0);
        let mean = |px: &[u8]| px.iter().map(|&v| v as f64).sum::<f64>() / px.len() as f64;
        (mean(&soon) - mean(&settled)).abs()
    };
    let (short, long) = (lag(1.0 / 60.0), lag(1.0));
    renderer::gpu::check_errors().unwrap();
    eprintln!("Abstand zum neuen Stand: kurzes Bild {short:.2}, langes {long:.2}");
    assert!(short > 1.0, "der Sonnensprung ist zu sehen: {short}");
    assert!(long < 0.5 * short, "langes Bild {long}, kurzes {short}");
}

/// Bloom verteilt Licht um, fügt aber keins hinzu.
#[test]
fn bloom_keeps_energy() {
    // Ohne Tonemapping und dunkel genug, dass nichts abgeschnitten wird.
    let Some(mut t) = rig("bloom", &["tonemap=0", "exposure=0.2"]) else { return };
    let camera = t.camera;
    let linear = |px: &[u8]| {
        let sum: f64 = px.iter().map(|&b| ((b as f64 / 255.0 + 0.055) / 1.055).powf(2.4)).sum();
        sum / px.len() as f64
    };
    let plain = t.frame(&camera);
    t.r.switches.set("bloom", 0.5).unwrap();
    let bloomed = t.frame(&camera);
    assert!(rmse(&plain, &bloomed) > 1.0, "Bloom wirkt");
    let (a, b) = (linear(&plain), linear(&bloomed));
    assert!((a - b).abs() < 0.02 * a, "{a} gegen {b}");
}

#[test]
fn height_field_interpolates_and_minmax_bounds() {
    let Some(mut t) = rig("hoehe", &["surface_synth=0"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let res = 256usize;
    let height = t.r.fields().get("height").unwrap().texture;
    let minmax = t.r.fields().get("height_minmax").unwrap().texture;
    let h = read_f32(&t.gpu, &height, 0, 1);
    let w = &t.r.scene().manifest.world;
    let sim = t.r.scene().buffer("heights").unwrap().f32s().unwrap();

    // Sim-Knoten (i, j) liegt zwischen den Texeln 4i+1 und 4i+2: Mittel der vier Nachbarn.
    for (i, j) in [(0, 0), (20, 31), (40, 12), (63, 63)] {
        let c = |a: usize, b: usize| h[(4 * j + b) * res + 4 * i + a];
        let mean = (c(1, 1) + c(2, 1) + c(1, 2) + c(2, 2)) / 4.0;
        let want = sim[j * w.n + i] * w.height_scale;
        assert!((mean - want).abs() < 0.12, "({i}, {j}): {mean} gegen {want}");
    }

    let (lo, hi) = h.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    let base = read_f32(&t.gpu, &minmax, 0, 2);
    for (k, &v) in h.iter().enumerate() {
        let c = (k / res / 2) * (res / 2) + (k % res) / 2;
        assert!(base[2 * c] <= v && v <= base[2 * c + 1], "Texel {k}");
    }
    assert_eq!(read_f32(&t.gpu, &minmax, 7, 2), [lo, hi]);
    let mean = h.iter().map(|&v| v as f64).sum::<f64>() / h.len() as f64;
    let top = read_f32(&t.gpu, &height, 8, 1)[0] as f64;
    assert!((top - mean).abs() < 1e-2, "{top} gegen {mean}");
}

/// Synth-Szene, deren Bewuchs-Felder auf „feucht und bewachsen" stehen.
fn green_rig(name: &str, sets: &[&str]) -> Option<Rig> {
    forest_rig(name, sets, vec![255u8; 64 * 64])
}

fn forest_rig(name: &str, sets: &[&str], forest: Vec<u8>) -> Option<Rig> {
    std::env::var_os("RR_GPU_TESTS")?;
    let scene = forest_scene(name, forest);
    let camera = Camera::from_scene(&scene.manifest.camera);
    let gpu = device();
    let mut switches = renderer::default_switches();
    for s in ["height_res=256"].iter().chain(sets) {
        apply(&mut switches, s);
    }
    let r = Renderer::new(&gpu, scene, switches, &renderer::resources::shaders(), Offscreen::FORMAT, SIZE).unwrap();
    let off = Offscreen::new(&gpu.device, SIZE);
    Some(Rig { gpu, r, off, camera })
}

fn forest_scene(name: &str, forest: Vec<u8>) -> scene::Scene {
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-{name}-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    for field in ["sim_veg", "sim_rain", "sim_barAge"] {
        let value = if field == "sim_barAge" { -1.0f32 } else { 0.9 };
        let bytes: Vec<u8> = std::iter::repeat_n(value.to_le_bytes(), 64 * 64).flatten().collect();
        std::fs::write(dir.join(format!("buffers/{field}.bin")), bytes).unwrap();
    }
    // Wald steht nur, wo die Sim ihn führt.
    std::fs::write(dir.join("buffers/forest.bin"), forest).unwrap();
    let scene = scene::Scene::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    scene
}

/// In Scheiben vorausgerechnet steht derselbe Bestand wie am Stück. Setzte ihn das erste Bild
/// noch einmal, liefe das ohne den Vorgänger und würfe den Wald um.
#[test]
fn plants_set_ahead_are_the_plants_set_at_once() {
    let island = |salt: u32| (0..64 * 64).map(|k| if cell_noise(k, 64, salt) > -0.2 { 255 } else { 0 }).collect();
    let Some(mut t) = forest_rig("vorab-wald", &[], island(9)) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let plants = |ahead: bool, carry: Option<renderer::Carry>| {
        let scene = forest_scene("vorab-wald-neu", island(10));
        let (switches, dir) = (t.r.switches.clone(), renderer::resources::shaders());
        let mut r =
            Renderer::following(&t.gpu, scene, switches, &dir, Offscreen::FORMAT, SIZE, carry, &mut Default::default())
                .unwrap();
        while ahead && !r.advance(&t.gpu, &camera, 1.0) {}
        for _ in 0..2 {
            r.render(&t.gpu, &camera, 0.0, 0.0, &t.off.view);
        }
        renderer::gpu::check_errors().unwrap();
        let mut plants: Vec<_> = r.vegetation_plants(&t.gpu).iter().map(|p| p.map(f32::to_bits)).collect();
        plants.sort();
        plants
    };
    let carry = t.r.carry();
    let whole = plants(false, Some(carry.clone()));
    assert!(whole.len() > 100, "nur {} Pflanzen", whole.len());
    assert!(whole == plants(true, Some(carry)), "in Scheiben steht ein anderer Bestand");
    assert!(whole != plants(true, None), "der Test sieht das Gedächtnis nicht");
}

/// Wald steht nur, wo die Maske der Sim ihn führt, auch wenn alles andere (Feuchte,
/// Vegetationsdichte, Ufer) dafür spräche.
#[test]
fn trees_follow_the_forest_mask() {
    let half: Vec<u8> = (0..64 * 64).map(|k| if k % 64 < 32 { 255 } else { 0 }).collect();
    let Some(mut t) = forest_rig("maske", &["veg_wind=0"], half) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let w = t.r.scene().manifest.world.clone();
    // Größer als jeder Busch.
    let mut trees = [0usize; 2];
    for p in t.r.vegetation_plants(&t.gpu).iter().filter(|p| p[3] > 0.33) {
        let i = (p[0] - w.grid_origin[0]) / w.cell;
        // Zwei Zellen Saum um die Grenze zählen nicht.
        if (i - 31.5).abs() > 2.0 {
            trees[(i > 31.5) as usize] += 1;
        }
    }
    eprintln!("Bäume im Wald {}, auf der Wiese {}", trees[0], trees[1]);
    assert!(trees[0] > 100 && trees[1] * 20 < trees[0], "{trees:?}");
}

/// Auf mehrere Render-Passes verteilt zeichnet der Bewuchs dasselbe Bild. Ein stehendes Bild
/// ändert sich von Bild zu Bild noch etwas: Maß ist, was zwei Bilder ohne Wechsel trennt.
#[test]
fn foliage_passes_do_not_change_the_picture() {
    let still = [
        "mood=abend",
        "veg_wind=0",
        "wind_gust=0",
        "clouds=0",
        "water_sim_budget=0",
        "light_budget=0",
        "taa=0",
        "veg_passes=0",
    ];
    let Some(mut t) = forest_rig("teile", &still, vec![255; 64 * 64]) else { return };
    let camera = t.camera;
    (0..8).for_each(|_| drop(t.frame(&camera)));
    let mut last = t.frame(&camera);
    let mut step = |t: &mut Rig, parts: f32| {
        t.r.switches.set("veg_passes", parts).unwrap();
        let now = t.frame(&camera);
        let far = now.iter().zip(&last).filter(|(a, b)| a.abs_diff(**b) > 6).count();
        let off = (rmse(&now, &last), far);
        last = now;
        off
    };
    let calm = [0.0; 4].map(|p| step(&mut t, p));
    let turns = [1.0, 0.0, 4.0, 5.0].map(|p| step(&mut t, p));
    eprintln!("ohne Wechsel {calm:?}, Wechsel 0-1-0-4-5 {turns:?}");
    let most = |s: [(f64, usize); 4]| s.into_iter().fold((0.0, 0), |m, s| (f64::max(m.0, s.0), m.1.max(s.1)));
    let ((calm, few), (turn, far)) = (most(calm), most(turns));
    assert!(turn < 1.5 * calm + 0.05 && far <= 2 * few + 24, "{turn} und {far} Bytes, ruhig {calm} und {few}");
    t.r.switches.set("vegetation", 0.0).unwrap();
    let bare = rmse(&t.frame(&camera), &last);
    assert!(bare > 5.0, "ohne Bewuchs muss es anders aussehen: {bare}");
}

/// Glattes Rauschen −1…1 über dem Sim-Raster, je Zelle ein Wert, je `salt` ein anderes.
fn cell_noise(k: usize, n: usize, salt: u32) -> f32 {
    let at = |i: usize, j: usize| {
        let mut v = (i as u32).wrapping_mul(0x9e37_79b1)
            ^ (j as u32).wrapping_mul(0x85eb_ca77)
            ^ salt.wrapping_mul(0xc2b2_ae3d);
        v = (v ^ (v >> 15)).wrapping_mul(0x2c1b_3c6d);
        ((v ^ (v >> 13)) & 0xffff) as f32 / 32767.5 - 1.0
    };
    let (i, j) = (k % n, k / n);
    let (fi, fj) = ((i % 4) as f32 / 4.0, (j % 4) as f32 / 4.0);
    let row = |j: usize| at(i / 4, j) * (1.0 - fi) + at(i / 4 + 1, j) * fi;
    row(j / 4) * (1.0 - fj) + row(j / 4 + 1) * fj
}

/// Kopie der Szene `from` (Verweise) in `to`, deren Sim ein wenig weitergelaufen ist:
/// Höhe ±0,02 Welt, Regen und Vegetation ±3 %, Bankalter +3 %, Waldrand um eine Zelle.
fn nudged(from: &std::path::Path, to: &std::path::Path, n: usize) {
    std::fs::create_dir_all(to.join("buffers")).unwrap();
    for sub in ["", "buffers"] {
        for file in std::fs::read_dir(from.join(sub)).unwrap().map(|f| f.unwrap()) {
            if file.file_type().unwrap().is_file() {
                let to = to.join(sub).join(file.file_name());
                #[cfg(unix)]
                std::os::unix::fs::symlink(file.path(), to).unwrap();
                // Unter Windows braucht ein Verweis besondere Rechte.
                #[cfg(not(unix))]
                std::fs::copy(file.path(), to).unwrap();
            }
        }
    }
    let write = |name: &str, bytes: Vec<u8>| {
        let path = to.join(format!("buffers/{name}.bin"));
        let _ = std::fs::remove_file(&path);
        std::fs::write(path, bytes).unwrap();
    };
    let read = |name: &str| std::fs::read(from.join(format!("buffers/{name}.bin"))).unwrap();
    let floats = |name: &str, f: &dyn Fn(usize, f32) -> f32| {
        let old = read(name);
        let cells = old.as_chunks::<4>().0.iter().enumerate();
        write(name, cells.flat_map(|(k, b)| f(k, f32::from_le_bytes(*b)).to_le_bytes()).collect());
    };
    // 24 Welteinheiten je Sim-Höhe.
    for name in ["heights", "filled", "sim_h", "sim_hf"] {
        floats(name, &|k, v| v + cell_noise(k, n, 1) * 0.02 / 24.0);
    }
    floats("sim_rain", &|k, v| v * (1.0 + 0.03 * cell_noise(k, n, 2)));
    floats("sim_veg", &|k, v| (v * (1.0 + 0.03 * cell_noise(k, n, 3))).min(1.0));
    floats("sim_barAge", &|_, v| if v < 0.0 { v } else { v * 1.03 });
    let old = read("forest");
    let moved = (0..n * n).map(|k| {
        let step = |salt| (cell_noise(k, n, salt) * 1.8).round() as isize;
        let at = |v: usize, d: isize| (v as isize + d).clamp(0, n as isize - 1) as usize;
        old[at(k / n, step(5)) * n + at(k % n, step(4))]
    });
    write("forest", moved.collect());
}

/// Ein gesetzter Stand: Bäume nach Platz, Waldmaske der Sim.
struct Stand {
    trees: std::collections::HashMap<[u32; 2], renderer::passes::vegetation::Tree>,
    forest: Vec<u8>,
    rect: [f32; 4],
}

impl Stand {
    /// Blieb die Waldmaske der Sim um diesen Platz gleich (3 × 3 Zellen)?
    fn calm(&self, other: &Stand, place: &[u32; 2]) -> bool {
        let n = self.forest.len().isqrt() as i32;
        let c = [0, 1].map(|a| ((f32::from_bits(place[a]) - self.rect[a]) * self.rect[2] * n as f32) as i32);
        (-1..=1).flat_map(|b| (-1..=1).map(move |a| (a, b))).all(|(a, b)| {
            let k = ((c[1] + b).clamp(0, n - 1) * n + (c[0] + a).clamp(0, n - 1)) as usize;
            self.forest[k].abs_diff(other.forest[k]) <= 25
        })
    }
}

/// Läuft die Sim ein Stück weiter, bleibt der Wald stehen: derselbe Baum am selben Platz,
/// nur wo sich die Waldmaske der Sim ändert, kommen und gehen welche. Sonst flackerte er im
/// Zeitraffer. Ohne das Gedächtnis (`carry`) springt er bei denselben Änderungen.
#[test]
fn small_changes_keep_the_forest() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let scratch = std::env::temp_dir().join(format!("rr-gpu-test-waldruhe-{}", std::process::id()));
    let [source, later] = ["synth", "neu"].map(|name| scratch.join(name));
    scene::synth::write(&source, 64).unwrap();
    let f32s = |f: &dyn Fn(usize) -> f32| (0..64 * 64).flat_map(|k| f(k).to_le_bytes()).collect::<Vec<u8>>();
    let fields: [(&str, &dyn Fn(usize) -> f32); 3] =
        [("sim_veg", &|_| 0.9), ("sim_rain", &|k| 0.25 + 0.5 * (k % 64) as f32 / 64.0), ("sim_barAge", &|_| -1.0)];
    for (name, f) in fields {
        std::fs::write(source.join(format!("buffers/{name}.bin")), f32s(f)).unwrap();
    }
    // Waldinseln statt einer Fläche: der Rand ist die Probe.
    let forest = (0..64 * 64).map(|k| if cell_noise(k, 64, 9) > -0.2 { 255 } else { 0 }).collect::<Vec<u8>>();
    std::fs::write(source.join("buffers/forest.bin"), forest).unwrap();
    nudged(&source, &later, 64);
    let gpu = device();
    let plant = |dir: &std::path::Path, carry: Option<renderer::Carry>| {
        let scene = scene::Scene::load(dir).unwrap();
        let camera = Camera::from_scene(&scene.manifest.camera);
        let forest = scene.buffer("forest").unwrap().u8s().unwrap().to_vec();
        let mut switches = renderer::default_switches();
        switches.set_from_arg("height_res=256").unwrap();
        let shaders = renderer::resources::shaders();
        let memory = &mut scene::Memory::default();
        let mut r =
            Renderer::following(&gpu, scene, switches, &shaders, Offscreen::FORMAT, SIZE, carry, memory).unwrap();
        // Mehrere Bilder: das erste darf nicht das einzige mit dem übernommenen Wald sein.
        for k in 0..3 {
            r.render(&gpu, &camera, k as f32 * 0.1, 0.1, &Offscreen::new(&gpu.device, SIZE).view);
        }
        let trees = r.vegetation_trees(&gpu).into_iter().map(|t| (t.place, t)).collect();
        let rect = r.fields().get("veg_site").unwrap().rect;
        (Stand { trees, forest, rect }, r)
    };
    let (before, old) = plant(&source, None);
    // Bäume, die gehen, kommen, die Art wechseln oder um über 10 % die Größe, in % des Bestands.
    let changes = |after: &Stand| {
        let lost = |a: &Stand, b: &Stand| {
            a.trees.keys().filter(|k| !b.trees.contains_key(*k) && before.calm(after, k)).count()
        };
        let both = before.trees.iter().filter(|(k, _)| before.calm(after, k));
        let both: Vec<_> = both.filter_map(|(k, a)| Some((a, after.trees.get(k)?))).collect();
        let species = both.iter().filter(|(a, b)| a.species != b.species).count();
        let size = both.iter().filter(|(a, b)| (b.height / a.height - 1.0).abs() > 0.10).count();
        [lost(&before, after), lost(after, &before), species, size]
            .map(|n| 100.0 * n as f32 / before.trees.len() as f32)
    };
    for memory in [false, true] {
        let after = |dir| changes(&plant(dir, memory.then(|| old.carry())).0);
        assert_eq!(after(&source), [0.0; 4], "gleiche Sim, anderer Wald");
        let row = after(&later);
        let jumps = row[0] + row[1];
        println!("Gedächtnis {memory}: gehen, kommen, Art, Größe {row:?} %");
        assert!(if memory { jumps < 0.1 } else { jumps > 0.5 }, "Wald springt, Gedächtnis {memory}: {row:?}");
    }
    let _ = std::fs::remove_dir_all(&scratch);
}

/// Pflanzen stehen ortsfest (zweimal gerechnet, andere Kamera: dieselben), auf
/// dem Land, und das Kronenfeld kennt sie; die Tiefenansicht zeichnet sie auch.
#[test]
fn plants_are_fixed_and_the_crown_field_matches_them() {
    let Some(mut t) = green_rig("wald", &["veg_wind=0", "veg_symbol=1"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let sorted = |mut p: Vec<[f32; 4]>| {
        p.sort_by(|a, b| a.partial_cmp(b).unwrap());
        p
    };
    let first = sorted(t.r.vegetation_plants(&t.gpu));
    assert!(first.len() > 200, "{} Pflanzen", first.len());
    let moved = Camera {
        world_from_camera: Mat4::from_translation(Vec3::new(0.7, 0.2, -0.4)) * camera.world_from_camera,
        ..camera
    };
    t.r.mark_fields_dirty();
    t.frame(&moved);
    assert_eq!(first, sorted(t.r.vegetation_plants(&t.gpu)));
    assert!(t.r.vegetation_stats(&t.gpu).instances.iter().flatten().sum::<u64>() > 0);

    let w = t.r.scene().manifest.world.clone();
    let sea = w.sea_level * w.height_scale;
    assert!(first.iter().all(|p| p[1] >= sea), "keine Pflanze im Meer");

    // Kronen von oben, im dichtesten Fenster aus WIN² Texeln des Kronenfelds.
    const WIN: usize = 512;
    let field = t.r.fields().get("crown").unwrap();
    let (rect, res) = (field.rect, field.texture.width() as usize);
    let texel = rect[3] / res as f32;
    let mut count = std::collections::BTreeMap::new();
    for p in &first {
        let k = [p[0] - rect[0], p[2] - rect[1]].map(|d| (d / texel) as usize / WIN);
        *count.entry(k).or_insert(0) += 1;
    }
    let ([wx, wz], _) = count.into_iter().max_by_key(|&(_, n)| n).unwrap();
    let half = WIN as f32 * texel * 0.5;
    let c = Vec3::new(rect[0] + (2 * wx + 1) as f32 * half, 0.0, rect[1] + (2 * wz + 1) as f32 * half);
    let far = 200.0;
    let look = glam::camera::rh::view::look_at_mat4(c + Vec3::Y * 100.0, c, Vec3::NEG_Z);
    // Reverse-Z: near und far vertauscht.
    let ortho = Mat4::from_cols_array(&[
        1.0 / half,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0 / half,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0 / far,
        0.0,
        0.0,
        0.0,
        1.0,
        1.0,
    ]);
    t.r.switches.set_from_arg("veg_full=1").unwrap();
    t.frame(&camera);
    // Das Feld steht für das volle Mesh, nicht für die ausgedünnte Fassung von 10 Pixeln.
    let second = |t: &Rig| t.r.vegetation_depth(&t.gpu, ortho * look, WIN as u32, 8.0 / texel, 0.0);
    let depth = second(&t);
    // Kamera und zweite Ansicht teilen den Zwischenspeicher der Auswahl: Was die eine hinterlässt, stört die andere nicht.
    t.frame(&camera);
    assert!(second(&t) == depth, "zweite Ansicht nach einem Kamerabild");
    let alpha = read_crown_mip(&t.gpu, &field.texture, 0);
    let crown: Vec<bool> =
        (0..WIN * WIN).map(|k| alpha[(wz * WIN + k / WIN) * res + wx * WIN + k % WIN] > 0.0).collect();
    let drawn = depth.iter().filter(|&&d| d > 0.0).count();
    let covered = crown.iter().filter(|&&a| a).count();
    let both = depth.iter().zip(&crown).filter(|&(&d, &a)| d > 0.0 && a).count();
    eprintln!("gezeichnet {drawn}, gedeckt {covered}, beides {both} von {}", WIN * WIN);
    assert!(drawn > 5000 && covered < WIN * WIN);
    // Beide Richtungen; nur eine bestünde auch ein Feld, das überall Krone meldet.
    // Die Hülle umschließt das Laub, deckt also mehr als die Blätter mit ihren Lücken.
    assert!(both as f32 > 0.85 * drawn as f32, "Kronenfeld deckt {both} von {drawn} gezeichneten Texeln");
    assert!(both as f32 > 0.55 * covered as f32, "nur {both} von {covered} gedeckten Texeln sind gezeichnet");

    // Ohne Pflanzen auch keine Kronen: das Feld wird nur bei neuem Stand gerechnet.
    t.r.switches.set_from_arg("vegetation=0").unwrap();
    t.frame(&camera);
    assert!(read_crown_mip(&t.gpu, &field.texture, 0).iter().all(|&a| a == 0.0), "Kronen ohne Pflanzen");
}

/// Steht der Stand, rechnet kein Bild mehr Weltfelder: weder Höhe noch Kronenfeld
/// noch Licht, auch nicht bei bewegter Kamera.
#[test]
fn world_fields_rest_once_the_world_stands() {
    let Some(mut t) = green_rig("ruhe", &["sun_res=1024"]) else { return };
    let timer = renderer::timer::GpuTimer::new(&t.gpu.device, &t.gpu.queue);
    t.r.timer = Some(timer.expect("GPU ohne Zeitstempel"));
    let mut last = std::collections::BTreeMap::new();
    for k in 0..60 {
        let camera = Camera {
            world_from_camera: Mat4::from_translation(Vec3::X * 0.01 * k as f32) * t.camera.world_from_camera,
            ..t.camera
        };
        t.frame(&camera);
        for (name, _) in t.r.timer.as_ref().unwrap().collect(&t.gpu.device, &t.gpu.queue).into_iter().flatten() {
            last.insert(name, k);
        }
    }
    let fields: Vec<_> = last.iter().filter(|(n, _)| n.starts_with("fields/")).collect();
    println!("letztes Bild je Stufe: {last:?}");
    assert!(fields.len() > 5 && fields.iter().all(|(_, k)| **k < 50), "{fields:?}");
    assert!(last["geometry"] > 55);

    // Eine wandernde Sonne rechnet Licht und Verdeckung neu, aber weder Pflanzen noch Blöcke.
    let (camera, mut again) = (t.camera, std::collections::BTreeSet::new());
    for k in 0..8 {
        t.r.switches.set("sun_elevation", 20.0 + k as f32).unwrap();
        t.frame(&camera);
        let times = t.r.timer.as_ref().unwrap().collect(&t.gpu.device, &t.gpu.queue);
        again.extend(times.into_iter().flatten().map(|(name, _)| name));
    }
    assert!(again.contains("fields/sun_h"), "{again:?}");
    for still in ["fields/veg_plants", "fields/crown", "fields/boulders", "fields/height"] {
        // Die Höhe steht schon seit dem Bau.
        assert_eq!(last.contains_key(still), still != "fields/height", "{still} im neuen Stand: {last:?}");
        assert!(!again.contains(still), "{still} bei jeder Sonne: {again:?}");
    }
}

/// Das verteilte indirekte Licht kommt beim selben Bild an wie das in einem
/// Bild gerechnete, und unterwegs springt nichts.
#[test]
fn amortized_light_converges_without_jumps() {
    let run = |budget: &str, frames: usize| {
        let mut t = rig("verteilt", &["sun_res=1024", "white_world=0.3", "clouds=0", "cloud_banks=0", budget])?;
        let camera = t.camera;
        t.frame(&camera);
        t.r.switches.set("sun_elevation", 12.0).unwrap();
        Some((0..frames).map(|_| t.frame(&camera)).collect::<Vec<_>>())
    };
    let diff = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as f64).sum::<f64>() / a.len() as f64;
    let Some(spread) = run("light_budget=4", 80) else { return };
    let once = run("light_budget=0", 1).unwrap();
    let last = spread.last().unwrap();
    assert!(diff(last, &once[0]) < 0.02, "{}", diff(last, &once[0]));
    // Die Sonne selbst springt mit dem Schalter, das indirekte Licht danach nicht.
    let whole = diff(&spread[0], last);
    let step = spread.windows(2).map(|w| diff(&w[0], &w[1])).fold(0.0, f64::max);
    assert!(whole > 0.05 && step < 0.5 * whole, "größter Schritt {step} von {whole}");
}

/// Lokale Belichtung öffnet Schattenflächen und lässt die hellen stehen.
#[test]
fn local_exposure_opens_shadows_only() {
    let run = |set: &str| {
        let mut t =
            rig("lokal", &["mood=tag", "clouds=0", "cloud_banks=0", "sun_elevation=12", "white_world=0.2", set])?;
        let camera = t.camera;
        let mut l: Vec<u32> = t
            .frame(&camera)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| 2 * p[0] as u32 + 7 * p[1] as u32 + p[2] as u32)
            .collect();
        l.sort_unstable();
        let mean = |s: &[u32]| s.iter().map(|&v| v as f64).sum::<f64>() / s.len() as f64 / 10.0;
        let tenth = l.len() / 10;
        Some((mean(&l[..tenth]), mean(&l[l.len() - tenth..])))
    };
    let Some((dark, bright)) = run("local_shadows=0.4") else { return };
    let (dark_off, bright_off) = run("local_shadows=0").unwrap();
    assert!(dark > dark_off + 1.0, "Schatten {dark} gegen {dark_off}");
    assert!((bright - bright_off).abs() < 4.0, "Licht {bright} gegen {bright_off}");
}

/// Der Schauer ist reines Licht: der G-Buffer bleibt über den ganzen Durchzug gleich,
/// unter der Decke kommt keine Sonne an, und abgeschaltet ändert sein Stand nichts.
#[test]
fn shower_changes_the_light_and_nothing_else() {
    let Some(mut t) = rig("schauer", &["shower=1", "clouds=0", "cloud_banks=0", "shower_t=0", "light_budget=0"]) else {
        return;
    };
    let camera = t.camera;
    let mut shot = |sets: &[&str]| {
        sets.iter().for_each(|s| t.r.switches.set_from_arg(s).unwrap());
        t.frame(&camera)
    };
    let clear = shot(&["shower=0"]);
    assert_same(&clear, &shot(&["shower_t=0.6"]), "ohne Schauer zählt sein Stand nicht");
    // Sichtbare Sonne je Pixel (`debug_view=7`), Mittel des Rotkanals.
    let mut sun = |sets: &[&str]| {
        let px = shot(&[&["debug_view=7"], sets].concat());
        px.as_chunks::<4>().0.iter().map(|p| p[0] as f64).sum::<f64>() * 4.0 / px.len() as f64
    };
    let (free, deck) = (sun(&["shower=0"]), sun(&["shower=1", "shower_t=0"]));
    assert!(free > 10.0 && deck < 0.1 * free, "Decke {deck} gegen freie Sonne {free}");
    for view in ["debug_view=1", "debug_view=2", "debug_view=5"] {
        assert_same(&shot(&[view, "shower_t=0"]), &shot(&[view, "shower_t=1"]), view);
    }
}

/// Die Trocknung ist eine geschlossene Formel: der g-Kanal der Karte muss die Sonne sein,
/// die beim Durchzug an einem Ort nach dem Regen vorbeikommt.
#[test]
fn shower_drying_is_the_sun_that_passed() {
    let Some(mut t) = rig("trocknung", &["shower=1"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let map = t.r.fields().get("shower_map").unwrap().texture;
    let texels = read_half(&t.gpu, &map);
    let (w, texel) = (map.width() as usize, 256.0 / map.width() as f32);
    let (mut open, mut shut) = (0, 0);
    for row in (0..map.height() as usize).step_by(17) {
        let mut dose = 0.0;
        for i in (0..w).rev() {
            let [sun, g, _, rain] = texels[row * w + i];
            let x = ((rain - 0.02) / 0.18).clamp(0.0, 1.0);
            dose += sun * (1.0 - x * x * (3.0 - 2.0 * x)) * texel;
            assert!((dose - g).abs() < 0.02 * dose + 0.1, "({i}, {row}): {g} statt {dose}");
            open += (sun > 0.9) as u32;
            shut += (sun < 0.01) as u32;
        }
    }
    assert!(open > 200 && shut > 2000, "{open} Texel offen, {shut} geschlossen");
}

/// Wolken nehmen dem Boden Sonne; ohne Schalter `cloud_shadow` nicht.
#[test]
fn clouds_shade_the_ground() {
    let mean = |set: &str| {
        let mut t = rig("wolken", &["debug_view=7", "cloud_grow=6", "cloud_clear=0", set])?;
        let camera = t.camera;
        let px = t.frame(&camera);
        Some(px.iter().map(|&b| b as f64).sum::<f64>() / px.len() as f64)
    };
    let Some(shaded) = mean("cloud_shadow=1") else { return };
    let free = mean("cloud_shadow=0").unwrap();
    assert!(shaded < free - 1.0, "mit Wolken {shaded}, ohne {free}");
}

/// Das weiche Spiegelbild der Berge in der See mischt Land und Himmel: dunkler als der Himmel allein, aber weder
/// schwarz noch heller als er.
#[test]
fn the_sea_mirrors_the_land_softly() {
    let sets = ["mood=tag", "clouds=0", "cloud_banks=0", "bloom=0", "water_spray=0", "life=0", "vegetation=0"];
    let Some(mut t) = rig("spiegelbild", &sets) else { return };
    let mut camera = t.camera;
    // Flach über das Meer: Von oben spiegelt es kaum.
    let ground = renderer::orbit::Ground::new(t.r.scene()).unwrap();
    let eye = Vec3::new(0.0, ground.sea() + 4.0, 0.75 * t.r.scene().manifest.world.world_size);
    camera.world_from_camera = glam::camera::rh::view::look_at_mat4(eye, Vec3::ZERO, Vec3::Y).inverse();
    let hits: Vec<Option<bool>> = (0..SIZE[0] * SIZE[1])
        .map(|k| camera.ray([k % SIZE[0], k / SIZE[0]].map(|v| v as f32 + 0.5), SIZE))
        .map(|ray| ground.trace(eye, ray, 300.0).map(|t| ground.is_sea(eye + ray * t)))
        .collect();
    let mut shot = |land: f32| {
        t.r.switches.set("water_terrain_reflection", land).unwrap();
        t.frame(&camera)
    };
    let (soft, sky, again) = (shot(1.0), shot(0.0), shot(1.0));
    assert_same(&soft, &again, "zweimal dasselbe Spiegelbild");
    let differ = |k: &usize| (0..3).any(|c| sky[4 * k + c].abs_diff(soft[4 * k + c]) > 2);
    let sea: Vec<usize> = (0..hits.len()).filter(|&k| hits[k] == Some(true)).collect();
    let mirrored: Vec<usize> = sea.iter().copied().filter(differ).collect();
    assert!(mirrored.len() > 1000, "Nur {} von {} Punkten der See spiegeln Land", mirrored.len(), sea.len());
    let mean = |px: &[u8]| mirrored.iter().map(|&k| px[4 * k + 1] as f64).sum::<f64>() / mirrored.len() as f64;
    let (share, soft, sky) = (mirrored.len() as f32 / sea.len() as f32, mean(&soft), mean(&sky));
    println!("Land spiegelt sich auf {share} der See ({} Punkte), {soft} statt Himmel {sky}", mirrored.len());
    assert!(share > 0.14, "Das Land spiegelt sich nur auf {share} der See");
    assert!(0.7 * sky < soft && soft < 0.9 * sky, "Spiegelbild {soft}, Himmel {sky}");
}

/// Kronen werfen Schatten: weniger Sonne im Bild, und ohne Bäume keiner.
#[test]
fn crowns_shade_the_sun() {
    let mean = |sets: &[&str]| {
        let mut t = green_rig("kronen", &[&["debug_view=7", "veg_meadow=0", "veg_size=1"], sets].concat())?;
        let camera = t.camera;
        let px = t.frame(&camera);
        Some(px.iter().map(|&b| b as f64).sum::<f64>() / px.len() as f64)
    };
    let Some(shaded) = mean(&[]) else { return };
    let free = mean(&["crown_shadow=0"]).unwrap();
    assert!(shaded < free - 1.0, "mit Kronen {shaded}, ohne {free}");
    let bare = |s| mean(&["vegetation=0", s]).unwrap();
    assert_eq!(bare("crown_shadow=1"), bare("crown_shadow=0"));
}

/// Wind: stehende Kamera, laufende Zeit. Der Bewegungsvektor ist nur mit Wind
/// ungleich null; bei gleicher Zeit ist das Bild auf das Byte gleich.
#[test]
fn wind_moves_plants_and_reports_the_motion() {
    let shot = |t: &mut Rig, camera: &Camera, time: f32, dt: f32| {
        t.r.render(&t.gpu, camera, time, dt, &t.off.view);
        t.off.read(&t.gpu)
    };
    let moving = |px: &[u8]| px.as_chunks::<4>().0.iter().filter(|p| p[0] > 0 || p[1] > 0).count();
    for (wind, dt, expect) in [("veg_wind=1", 0.5, true), ("veg_wind=0", 0.5, false), ("veg_wind=1", 0.0, false)] {
        let Some(mut t) = green_rig("wind", &["debug_view=6", "water=0", wind]) else { return };
        let camera = close_camera(&mut t);
        shot(&mut t, &camera, 2.0, dt);
        let n = moving(&shot(&mut t, &camera, 2.0 + dt, dt));
        assert_eq!(n > 200, expect, "{wind}, dt {dt}: {n} bewegte Pixel");
        assert!(expect || n == 0, "{wind}, dt {dt}: {n} bewegte Pixel");
    }
    // Ohne Gelände: dessen LOD-Blätter wechseln je Bild die Reihenfolge, einzelne
    // Geländepixel runden dann anders (gemessen bis 5/255), der Bewuchs nie. Nur die
    // Albedo: Licht und TAA mitteln gewollt über mehrere Bilder.
    let Some(mut t) = green_rig("wind", &["terrain=0", "taa=0", "debug_view=1"]) else { return };
    let camera = close_camera(&mut t);
    shot(&mut t, &camera, 3.0, 0.02);
    let a = shot(&mut t, &camera, 3.0, 0.02);
    assert_eq!(a, shot(&mut t, &camera, 3.0, 0.02), "gleiche Zeit, gleiches Bild");
    assert_ne!(a, shot(&mut t, &camera, 4.0, 0.02), "andere Zeit, anderes Bild");
}

/// Laub und Wiese in der Böe melden dem TAAU über HDR.a (`debug_view=12`), dass sich ihre
/// Farbe ändert; ohne Blitz (`veg_sheen=0`, `surface_gust=0`) und im Standbild nicht.
#[test]
fn gusts_mark_foliage_and_meadow_reactive() {
    let marked = |sets: [&str; 2], dt: f32| {
        let mut t = green_rig("boe-laub", &[&["debug_view=12", "clouds=0", "cloud_banks=0"], &sets[..]].concat())?;
        let camera = close_camera(&mut t);
        let mut most = 0;
        // Eine Böe trifft das Bild alle paar Sekunden: in 30 s kommt sicher eine kräftige vorbei.
        for k in 0..60 {
            t.r.render(&t.gpu, &camera, 0.5 * k as f32, dt, &t.off.view);
            let px = t.off.read(&t.gpu);
            // 0,5 linear sind 188 in sRGB. Einzelne Kantenpixel liegen immer dort (gemessen 9 bis 13).
            most = most.max(px.as_chunks::<4>().0.iter().filter(|p| (180..196).contains(&p[0])).count());
        }
        renderer::gpu::check_errors().unwrap();
        Some(most)
    };
    // Achtfacher Blitz: jedes Laub in der Böe zählt, nicht nur das an der Vorderkante, das
    // gerade zufällig im Bild steht. Laub und Wiese je für sich, das andere bleibt aus.
    for (what, on, off) in [
        ("Laub", ["surface_gust=0", "veg_sheen=8"], ["surface_gust=0", "veg_sheen=0"]),
        ("Wiese", ["vegetation=0", "surface_gust=8"], ["vegetation=0", "surface_gust=0"]),
    ] {
        let Some(gust) = marked(on, 0.02) else { return };
        let (calm, still) = (marked(off, 0.02).unwrap(), marked(on, 0.0).unwrap());
        println!("{what}, reaktive Pixel: Böe {gust}, ohne Blitz {calm}, Standbild {still}");
        assert!(gust > 60 && gust > 5 * calm.max(still), "{what}: {gust} {calm} {still}");
    }
}

/// Schräg auf die Mitte des dichtesten Weltquadrats, 3 Einheiten entfernt.
fn close_camera(t: &mut Rig) -> Camera {
    let camera = t.camera;
    t.frame(&camera);
    let mut count = std::collections::BTreeMap::new();
    for p in t.r.vegetation_plants(&t.gpu) {
        let e = count.entry([p[0], p[2]].map(|v| v.floor() as i32)).or_insert((0, Vec3::ZERO));
        *e = (e.0 + 1, Vec3::new(p[0], p[1], p[2]));
    }
    let (_, (_, at)) = count.into_iter().max_by_key(|(_, (n, _))| *n).unwrap();
    let eye = at + Vec3::new(0.0, 1.8, 2.4);
    let view = glam::camera::rh::view::look_at_mat4(eye, at, Vec3::Y);
    Camera { world_from_camera: view.inverse(), ..camera }
}

/// Deckung (A) einer Mip-Stufe von `crown` (Rgba16Float).
fn read_crown_mip(gpu: &Gpu, t: &wgpu::Texture, mip: u32) -> Vec<f32> {
    let raw = read_f32(gpu, t, mip, 2);
    raw.as_chunks::<2>().0.iter().map(|p| if p[1].to_bits() >> 16 != 0 { 1.0 } else { 0.0 }).collect()
}

/// Schattenhöhen im Sonnenraum: der parallele Scan muss über alle Texel (auch
/// über die Nähte seiner 256 Threads) die Rekursion H(i+1) = max(S(i), H(i)) − d
/// erfüllen, für jede der vier Höhen auf der Sonnenscheibe.
#[test]
fn sun_shadow_heights_follow_the_recursion() {
    let Some(mut t) = rig("sonne", &["sun_res=1024", "sun_elevation=20", "sun_azimuth=0"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let tex = t.r.fields().get("sun_h").unwrap().texture;
    let n = tex.width() as usize;
    let [low, span] = renderer::fields::light::SUN_H;
    let h: Vec<f32> = read_unorm16(&t.gpu, &tex).iter().map(|v| low + span * v).collect();
    let m = &t.r.scene().manifest;
    let edge = m.world.n as f32 * m.world.cell;
    let s = Vec3::from(m.light.sun_direction).normalize();
    let along = glam::Vec2::new(s.x, s.z).normalize();
    let texel = edge * (along.x.abs() + along.y.abs()) / n as f32;
    let radius = t.r.switches.get("sun_radius").to_radians();
    let drop = [-1.0, -1.0 / 3.0, 1.0 / 3.0, 1.0f32].map(|u| (20f32.to_radians() + u * radius).tan() * texel);
    let top = m.world.height_scale
        * t.r.scene().buffer("heights").unwrap().f32s().unwrap().iter().fold(0f32, |a, &b| a.max(b));
    let (mut shaded, mut casters) = (0, 0);
    for row in (0..n).step_by(37) {
        for i in 0..n - 1 {
            let at = |i: usize| &h[(row * n + i) * 4..][..4];
            let (now, next) = (at(i), at(i + 1));
            assert!(now[0] >= now[1] && now[1] >= now[2] && now[2] >= now[3], "Klammer ({i}, {row}): {now:?}");
            for k in 0..4 {
                let falling = (now[k] - drop[k]).max(low);
                assert!(next[k] >= falling - 2e-3, "({i}, {row}, {k}): {} unter {falling}", next[k]);
                let caster = next[k] + drop[k];
                assert!(caster <= top + 0.2, "Werfer {caster} über dem höchsten Gipfel {top}");
                shaded += (next[k] <= falling + 2e-3 && falling > low) as u32;
                casters += (next[k] > falling + 2e-3) as u32;
            }
        }
    }
    assert!(shaded > 100 && casters > 100, "{shaded} Schatten, {casters} Werfer");
}

/// Jeder Lichtanteil ist einzeln abschaltbar und trägt etwas bei.
#[test]
fn light_terms_switch_independently() {
    let mean = |sets: &[&str]| {
        let mut t = rig("schalter", &[&["sun_res=1024", "white_world=0.3", "air_ap=0"], sets].concat())?;
        let camera = t.camera;
        let px = t.frame(&camera);
        // Untere Bildhälfte: Gelände.
        let half = &px[px.len() / 2..];
        Some(half.iter().map(|&b| b as f64).sum::<f64>() / half.len() as f64)
    };
    let Some(full) = mean(&[]) else { return };
    for off in ["sun=0", "sky_light=0", "gi_bounce=0"] {
        let part = mean(&[off]).unwrap();
        assert!(part < full - 0.05, "{off}: {part} gegen {full}");
    }
}

/// Die Synthese bleibt an die Sim gebunden: Mittel über 16×16 Zellen, dazu
/// Küste (Vorzeichen gegen den Meeresspiegel an jeder Zelle). Mit
/// `RR_TEST_EXPORT=<ordner>` zusätzlich gegen einen echten Export, mit Zahlen.
#[test]
fn synthesis_stays_bound_to_the_sim() {
    // Ohne Bett: `channel_carve` senkt Mündungen gewollt unter den Meeresspiegel.
    let Some(small) = rig("synthese", &["channel_carve=0"]) else { return };
    let mut rigs = vec![small];
    rigs.extend(export_rig(&["channel_carve=0"]));
    let mut moved = Vec::new();
    for t in &mut rigs {
        let camera = t.camera;
        t.frame(&camera);
        let field = t.r.fields().get("height").unwrap().texture;
        let (res, h) = (field.width() as usize, read_f32(&t.gpu, &field, 0, 1));
        let w = t.r.scene().manifest.world.clone();
        let sim = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
        let sea = w.sea_level * w.height_scale;
        // Feldhöhe an der Zellmitte, bilinear wie im Shader.
        let at = |k: usize| {
            let c = |v: usize| ((v as f32 + 0.5) / w.n as f32 * res as f32 - 0.5).max(0.0);
            let (x, y) = (c(k % w.n), c(k / w.n));
            let (i, j) = ((x as usize).min(res - 2), (y as usize).min(res - 2));
            let (fx, fy) = (x - i as f32, y - j as f32);
            let r = |j: usize| h[j * res + i] * (1.0 - fx) + h[j * res + i + 1] * fx;
            r(j) * (1.0 - fy) + r(j + 1) * fy
        };
        let d: Vec<f32> = (0..w.n * w.n).map(|k| at(k) - sim[k] * w.height_scale).collect();
        let flipped = (0..d.len())
            .filter(|&k| {
                let s = sim[k] * w.height_scale - sea;
                s.abs() > 0.02 && (s > 0.0) != (s + d[k] > 0.0)
            })
            .count();
        // Seeufer: trockene Zellen neben tiefem Wasser, gegen dessen Spiegel.
        let filled = t.r.scene().buffer("filled").unwrap().f32s().unwrap();
        let depth = |k: usize| (filled[k] - sim[k]) * w.height_scale;
        let (mut banks, mut drowned) = (0, 0);
        for (k, h) in sim.iter().enumerate().take(w.n * (w.n - 1)).skip(w.n) {
            let lake = [k - 1, k + 1, k - w.n, k + w.n].into_iter().find(|&m| depth(m) > 0.1);
            let Some(lake) = lake.filter(|_| depth(k) < 1e-3) else { continue };
            let level = filled[lake] * w.height_scale;
            if h * w.height_scale > level + 0.02 {
                banks += 1;
                drowned += (at(k) < level) as u32;
            }
        }
        println!("n={}: {drowned} von {banks} Uferzellen unter dem Seespiegel", w.n);
        assert!(banks > 0 && drowned * 3 <= banks, "{drowned} von {banks} Uferzellen ertrinken");
        let mut windows: Vec<f32> = Vec::new();
        for bj in 0..w.n / 16 {
            for bi in 0..w.n / 16 {
                let sum: f32 = (0..256).map(|q| d[(bj * 16 + q / 16) * w.n + bi * 16 + q % 16]).sum();
                windows.push((sum / 256.0).abs());
            }
        }
        windows.sort_by(f32::total_cmp);
        let mean = d.iter().sum::<f32>() / d.len() as f32;
        let mut a: Vec<f32> = d.iter().map(|v| v.abs()).collect();
        a.sort_by(f32::total_cmp);
        let q = |v: &[f32], p: f32| v[((v.len() - 1) as f32 * p) as usize];
        println!(
            "n={}: Mittel {mean:+.4}, 16er-Fenster p50 {:.3} p99 {:.3} max {:.3}, je Zelle p50 {:.3} p99 {:.3}, Küste gekippt {flipped}",
            w.n,
            q(&windows, 0.5),
            q(&windows, 0.99),
            q(&windows, 1.0),
            q(&a, 0.5),
            q(&a, 0.99)
        );
        let part = |land: bool| {
            let sum = (0..d.len()).filter(|&k| (sim[k] * w.height_scale > sea) == land).map(|k| d[k]).sum::<f32>();
            sum / d.len() as f32
        };
        println!("n={}: Anteil am Mittel Land {:+.4}, Meeresgrund {:+.4}", w.n, part(true), part(false));
        moved.push((w.n, mean, q(&windows, 1.0)));
        assert!(flipped * 500 <= d.len(), "{flipped} Zellen wechseln zwischen Land und Meer");
    }
    // Fest: Pinsel, Wasser und Bewuchs rechnen mit den Sim-Höhen. Formen dürfen
    // umschichten, aber nicht heben oder senken (eine Zelle ist 0,156 breit).
    for (n, mean, window) in moved {
        assert!(mean.abs() <= 0.01, "n={n}: Mittel verschoben: {mean}");
        assert!(window <= 0.15, "n={n}: 16×16-Fenster verschoben: {window}");
    }
}

/// Rinnen erfinden keine Einzugsgebiete: Wasser, das auf der gezeichneten Fläche dem
/// steilsten Gefälle folgt, erreicht dieselbe Rinne wie der D8-Weg der Sim, mit
/// `surface_route` mindestens so oft wie ohne. Nur gegen einen echten Export.
#[ignore = "braucht RR_TEST_EXPORT"]
#[test]
fn gullies_keep_the_catchments_of_the_sim() {
    use renderer::fields::synth::{NO_LINK, STREAM_CELLS, catchments};
    let share = |set: &str| {
        let mut t = export_rig(&["channel_carve=0", "surface_talus=0", "aue_relief=0", "delta_relief=0", set])
            .expect("RR_TEST_EXPORT=<ordner>");
        let camera = t.camera;
        t.frame(&camera);
        let field = t.r.fields().get("height").unwrap().texture;
        let (res, h) = (field.width() as usize, read_f32(&t.gpu, &field, 0, 1));
        let scene = t.r.scene();
        let w = &scene.manifest.world;
        let (n, link) = (w.n, catchments(scene).unwrap());
        let area = scene.buffer("sim_area").unwrap().f32s().unwrap();
        let cell = |q: usize| (q / res * n / res) * n + q % res * n / res;
        let (mut same, mut other) = (0u32, 0u32);
        for start in (0..n * n).step_by(7) {
            let at = |v: usize| (2 * v + 1) * res / (2 * n);
            let mut q = at(start / n) * res + at(start % n);
            let steep = |k: usize| {
                let up = |a: usize, b: usize| (h[at(a / n) * res + at(a % n)] - h[at(b / n) * res + at(b % n)]).abs();
                !k.is_multiple_of(n)
                    && k % n + 1 < n
                    && k / n > 0
                    && k / n + 1 < n
                    && up(k - 1, k + 1).hypot(up(k - n, k + n)) / (2.0 * w.cell) > 0.4
            };
            if link[start] == NO_LINK || area[start] >= STREAM_CELLS * w.cell * w.cell || !steep(start) {
                continue;
            }
            for _ in 0..4000 {
                // Kleine Mulden überspringen: erst der nächste Ring, dann weitere.
                let (x, y) = (q % res, q / res);
                let lower = (1..=6usize).find_map(|r| {
                    let (x0, y0) = (x.checked_sub(r)?, y.checked_sub(r)?);
                    if x + r >= res || y + r >= res {
                        return None;
                    }
                    let ring = (0..=2 * r).flat_map(|a| [(x0 + a, y0), (x0 + a, y + r), (x0, y0 + a), (x + r, y0 + a)]);
                    let best = ring.map(|(a, b)| b * res + a).min_by(|a, b| h[*a].total_cmp(&h[*b]))?;
                    (h[best] < h[q]).then_some(best)
                });
                let Some(p) = lower else { break };
                q = p;
                let k = cell(q);
                if area[k] >= STREAM_CELLS * w.cell * w.cell {
                    if link[k] == link[start] {
                        same += 1
                    } else {
                        other += 1
                    }
                    break;
                }
            }
        }
        println!("{set}: {same} Wege wie in der Sim, {other} in ein anderes Einzugsgebiet");
        assert!(same + other > 5000, "zu wenige Wege: {}", same + other);
        other as f64 / (same + other) as f64
    };
    let (old, new) = (share("surface_route=0"), share("surface_route=1"));
    assert!(new <= old + 0.005, "Rinnen verlassen ihr Einzugsgebiet: {new:.3} gegen {old:.3}");
}

/// Der gezeichnete Grund (`height`, samt `channel_carve`) hält die Grenzen der
/// Gerinnefelder ein: im Lauf liegt das Bett unter dem Spiegel, jenseits der
/// Uferlinie das Gelände darüber. Mit `RR_TEST_EXPORT` auch am echten Export.
#[test]
fn carved_height_keeps_the_water_contract() {
    let Some(small) = rig("bett", &["channel_res=256"]) else { return };
    let mut rigs = vec![small];
    rigs.extend(export_rig(&[]));
    for t in &mut rigs {
        let camera = t.camera;
        t.frame(&camera);
        let field = |name| t.r.fields().get(name).unwrap().texture;
        let h = read_f32(&t.gpu, &field("height"), 0, 1);
        let w = read_f32(&t.gpu, &field("water_level"), 0, 2);
        let c = read_f32(&t.gpu, &field("channel"), 0, 2);
        assert_eq!(w.len(), 2 * h.len());
        let half = |bits: u32| {
            let e = (bits >> 10 & 31) as i32;
            let m = (bits & 1023) as f32 / 1024.0;
            let v = if e == 0 { m * 2f32.powi(-14) } else { (1.0 + m) * 2f32.powi(e - 15) };
            if bits >> 15 & 1 == 1 { -v } else { v }
        };
        let (mut wet, mut dry_bed, mut bank, mut drowned) = (0, 0, 0, 0);
        for (k, &h) in h.iter().enumerate() {
            let (level, floor) = (w[2 * k], w[2 * k + 1]);
            // `channel` ist Rgba16Float: r Solltiefe, g Uferabstand.
            let bits = c[2 * k].to_bits();
            let (depth, shore) = (half(bits & 0xffff), half(bits >> 16));
            // Die Obergrenze W − Tiefe trägt die Rundung des Halbfloats.
            let round = 1e-3 + depth.abs() / 1024.0;
            assert!(h >= floor - round, "Texel {k}: {h} unter {floor}, Tiefe {depth}");
            if level < -50.0 || depth < -50.0 {
                continue;
            }
            if shore < 0.0 && depth > 0.01 {
                wet += 1;
                dry_bed += (h >= level) as u32;
            } else if shore > 0.02 && shore < 0.1 && floor > level + 0.004 {
                bank += 1;
                drowned += (h <= level) as u32;
            }
        }
        println!("Lauf {wet} Texel, davon trocken {dry_bed}; Ufer {bank}, davon nass {drowned}");
        assert!(wet > 100 && bank > 5, "{wet} {bank}");
        assert_eq!((dry_bed, drowned), (0, 0));
    }
}

/// `common/aue.wgsl` liest auf der GPU dasselbe wie `floodplain::read` in Rust,
/// über die Bindungen, die auch der Höhen-Erzeuger bekommt.
#[test]
fn aue_reads_the_same_on_gpu_and_cpu() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    use scene::floodplain::{self, read};
    let demo = floodplain::demo::scene(0.75).unwrap();
    let mut rigs = vec![small_rig(demo, &["channel_res=512"])];
    rigs.extend(export_rig(&[]));
    for t in rigs {
        let f = floodplain::fields(t.r.scene()).unwrap();
        // Zufällige Punkte in der Aue (Goldener Schnitt über die Texel).
        let texel = f.rect[3] / f.res as f32;
        let points: Vec<[f32; 4]> = (0..400_000u64)
            .map(|k| [k * 0x9E37_79B1 % 1_000_003, k * 0x85EB_CA77 % 1_000_033].map(|v| v as f32 / 1_000_033.0))
            .map(|u| [f.rect[0] + u[0] * f.rect[3], f.rect[1] + u[1] * f.rect[3], 0.0, 0.0])
            .filter(|p| {
                let c = [0, 1].map(|a| (((p[a] - f.rect[a]) / texel) as usize).min(f.res - 1));
                read::from_half(f.form[c[1] * f.res + c[0]][3]) > 0.5
            })
            .take(20_000)
            .collect();
        assert!(points.len() > 2000, "{}", points.len());
        let got = run_points(&t, AUE_PROBE, &points);
        renderer::gpu::check_errors().unwrap();
        // Je Größe der Anteil der Punkte, die weiter abweichen als erlaubt: die
        // GPU mischt mit 8 Bit Anteil, am Altersbruch springt das Jahr.
        let limits = [0.02, 60.0, 0.12, 0.0015];
        let mut off = [0usize; 4];
        for (p, g) in points.iter().zip(&got) {
            let xz = [p[0], p[1]];
            let a = read::aue_at(&f, xz, 0.0);
            let want = [a.on, a.age, a.ridge, read::aue_relief(&f, xz)];
            for c in 0..4 {
                off[c] += ((g[c] - want[c]).abs() > limits[c]) as usize;
            }
        }
        println!("{} Punkte, Ausreißer Deckung/Alter/Rippe/Höhe {off:?}", points.len());
        assert!(off.iter().all(|&o| o * 50 < points.len()), "{off:?} von {}", points.len());
    }
}

/// `aue_at` und `aue_relief` am Punkt: Deckung, Alter, Rippe, Höhe. Gruppe 1 wie beim
/// Erzeuger der Höhe.
const AUE_PROBE: Probe = Probe {
    fields: &["water_level", "channel", "flow_velocity", "aue_time", "aue_form", "aue_chron"],
    import: "common/aue.wgsl",
    body: "let a = aue_at(p.xy, 0.0); data[id.x] = vec4<f32>(a.on, a.age, a.ridge, aue_relief(p.xy));",
};

/// `wind_at` am Punkt (xz, Höhe, t): Front, Böe, Windschatten, Tempo. Ganze Gruppe 1.
const WIND_PROBE: Probe = Probe {
    fields: LIVE_FIELDS,
    import: "common/wind.wgsl",
    body: "let w = wind_at(p.xy, p.z, p.w); data[id.x] = vec4<f32>(w.front, w.gust, w.shelter, w.mean);",
};

/// Übergang der Stände am Punkt: Uhr für Fels und Farbe und die Neigung, die 1 Welt Unterschied im Relief macht.
const SETTLE_PROBE: Probe = Probe {
    fields: WIND_PROBE.fields,
    import: "common/lift.wgsl",
    body: "let g = glide_at(p.xy); data[id.x] = vec4<f32>(rock_clock(g).x, settle_tilt(p.xy, g, 1.0, 0.0), 0.0);",
};

/// Am Saum eines Strichs, der in einen Übergang fällt, ist der Ort weiter als sein Nachbar. Die Normale
/// kennt diese Neigung.
#[test]
fn the_rim_of_a_stroke_tilts_with_its_height() {
    let Some(mut t) = rig("strichsaum", &[]) else { return };
    let world = t.r.scene().manifest.world.clone();
    let n = world.n;
    let by = (0..n * n).map(|k| 0.03 * (k % n) as f32 * world.cell / world.height_scale).collect();
    t.r.strike(&Stroke { min: [0, 0], max: [n, n], by }, false);
    let camera = t.camera;
    t.frame(&camera);
    let rect: glam::Vec4 = renderer::fields::world_rect(&world).into();
    let step = 0.05 * world.cell;
    let points: Vec<_> =
        (0..n * 20).map(|k| [rect.x + (k as f32 + 0.5) * step, rect.y + 0.4 * rect.w, 0.0, 0.0]).collect();
    let settle = glam::Vec4::new(0.3, 0.3, 1.0, 0.0);
    let uniforms = renderer::frame::FrameUniforms {
        field_rect: rect,
        settle,
        camera: glam::Vec4::W,
        ambient: glam::Vec4::W,
        ..bytemuck::Zeroable::zeroed()
    };
    let seen = run_points_in(&t, SETTLE_PROBE, &points, uniforms);
    let (mut most, mut off) = (0.0f32, 0.0f32);
    // Über dieselbe Strecke gemessen wie im Shader: eine Zelle voraus.
    for k in 20..seen.len() - 20 {
        let rise = (seen[k + 20][0] - seen[k][0]) / world.cell;
        most = most.max(rise);
        off = off.max((rise - seen[k][1]).abs());
    }
    assert!(most * world.cell > 0.02 && off < 0.1 * most, "Neigung bis {most}, daneben um bis zu {off}");
}

/// Unter Kronen sucht das Wasser den Boden den Sehstrahl entlang. Am Hang zum Auge hin pendelt der Schritt für
/// ebenes Land um ihn herum: Kommt die Suche nicht an, fehlt dort der Bach.
#[test]
fn the_ground_below_a_crown_is_found_on_a_slope() {
    let Some(mut t) = rig("kronenboden", &[]) else { return };
    let world = t.r.scene().manifest.world.clone();
    let n = world.n;
    // Das ganze Land steigt nach +x um die Hälfte.
    let rise = |k: usize| 0.5 * ((k % n) as f32 - 0.5 * n as f32) * world.cell / world.height_scale;
    let base = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    t.r.set_heights(&base.iter().enumerate().map(|(k, h)| h + rise(k)).collect::<Vec<_>>());
    let camera = t.camera;
    t.frame(&camera);
    let rect: glam::Vec4 = renderer::fields::world_rect(&world).into();
    // Blick 20 bis 55 Grad abwärts gegen den Hang, Kronen 0,1 bis 0,6 über dem Boden.
    let points: Vec<_> = (0..4096)
        .map(|k| {
            let at = |i: usize| 0.3 + 0.4 * i as f32 / 15.0;
            let (x, z) = (rect.x + at(k % 16) * rect.w, rect.y + at(k / 16 % 16) * rect.w);
            [x, z, 0.1 + 0.5 * (k / 256 % 4) as f32 / 3.0, (20.0 + 35.0 * (k / 1024) as f32 / 3.0).to_radians()]
        })
        .collect();
    let probe = Probe {
        fields: LIVE_FIELDS,
        import: "common/lift.wgsl",
        // Weg, Abstand zum Boden dort (nachgemessen, nicht der Suche geglaubt), Steigung des Hangs.
        body: "let start = vec3<f32>(p.x, ground_at(p.xy) + p.z, p.y); \
               let ray = vec3<f32>(cos(p.w), -sin(p.w), 0.0); \
               let way = ground_along(start, ray).x; \
               let q = start + ray * way; \
               let e = vec2<f32>(1.0, 0.0); \
               data[id.x] = vec4<f32>(way, q.y - ground_at(q.xz), 0.5 * (lift_sim(p.xy + e).x - lift_sim(p.xy - e).x), 0.0);",
    };
    let found = run_points_in(&t, probe, &points, *t.r.frame_uniforms());
    assert!(found.iter().all(|f| (f[2] - 0.5).abs() < 0.02), "der Hang fehlt: {:?}", found[0]);
    // Bis 0,03 Abstand malt das Wasser den Bach noch zu drei Vierteln, bei 0,05 nicht mehr.
    let share = found.iter().filter(|f| f[0] > 0.0 && f[1].abs() < 0.03).count() as f32 / found.len() as f32;
    assert!(share > 0.95, "nur {share} der Strahlen kommen am Boden an");
}

/// Das vordere Ufer eines wandernden Laufs ist eine Böschung aus altem Land: Hier noch der alte Stand, einen
/// Schritt weiter der neue. Diese Neigung steckt in keiner der beiden gemischten Normalen.
#[test]
fn the_bank_of_a_wandering_river_tilts_with_its_height() {
    let Some(mut t) = rig("wanderufer", &[]) else { return };
    let world = t.r.scene().manifest.world.clone();
    let camera = t.camera;
    t.frame(&camera);
    let rect = renderer::fields::world_rect(&world);
    // Der Lauf rückt um 2 Welt nach +x, sein altes Ufer bei `start`; davor liegt das alte Land 0,8 höher.
    const FINE: usize = 128;
    let (far, start) = (2.0, rect[0] + 0.4 * rect[3]);
    let x = |k: usize| rect[0] + ((k % FINE) as f32 + 0.5) / FINE as f32 * rect[3];
    let ramp = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let drift: Vec<[f32; 4]> = (0..FINE * FINE)
        .map(|k| {
            let ahead = (x(k) - start) / far;
            [far * (1.0 - ramp(1.5, 3.0, ahead)), 0.0, ahead.clamp(0.0, 3.0), (ahead + 0.5).clamp(-1.0, 1.0)]
        })
        .collect();
    let old = |k: usize| 0.8 * ramp(0.0, 0.4, x(k) - start) * (1.0 - ramp(1.8, 2.2, x(k) - start));
    // Die Hälfte davon kennt schon die Sim.
    let rest: Vec<[f32; 4]> = (0..FINE * FINE).map(|k| [0.5 * old(k), 0.0, 0.0, old(k)]).collect();
    let swap: Vec<[f32; 4]> = (0..FINE * FINE).map(|k| [0.5 * old(k), 0.0, 0.0, 0.0]).collect();
    use wgpu::TextureFormat as F;
    for (name, texels) in [("drift", &drift), ("rest", &rest), ("swap", &swap)] {
        t.r.fields().create(name, [FINE; 2], 1, F::Rgba32Float, bytemuck::cast_slice(texels), rect);
    }
    let points: Vec<[f32; 4]> =
        (0..600).map(|k| [start - 1.0 + 0.01 * k as f32, rect[1] + 0.4 * rect[3], 0.0, 0.0]).collect();
    let probe = || Probe {
        fields: LIVE_FIELDS,
        import: "common/lift.wgsl",
        // Gezeigter Boden, seine Neigung längs x, die der gemischten Normalen allein, die mit `settle_tilt`.
        body: "let g = glide_at(p.xy); let e = vec2<f32>(frame.field_rect.w / 128.0, 0.0); let s = g.clock.x; \
               let a = drifted(p.xy + e, g.shift, s); let b = drifted(p.xy, g.shift, s); \
               let old = surface_height(a.xy) + rest_of(a.xy).w - surface_height(b.xy) - rest_of(b.xy).w; \
               let mixed = mix(old, surface_height(a.zw) - surface_height(b.zw), s) / e.x; \
               data[id.x] = vec4<f32>(ground_at(p.xy), (ground_at(p.xy + e) - ground_at(p.xy)) / e.x, \
                   mixed, mixed + settle_tilt(p.xy, g, 0.0, 0.0).x);",
    };
    for clock in [0.3, 0.6, 0.85] {
        let uniforms = renderer::frame::FrameUniforms {
            field_rect: rect.into(),
            settle: glam::Vec4::new(clock, clock, 1.0, 0.0),
            sun_dir: glam::Vec4::W,
            camera: glam::Vec4::W,
            ..bytemuck::Zeroable::zeroed()
        };
        let seen = run_points_in(&t, probe(), &points, uniforms);
        let most = seen.iter().map(|v| v[1].abs()).fold(0.0, f32::max);
        let off = |c: usize| seen.iter().map(|v| (v[c] - v[1]).abs()).fold(0.0, f32::max);
        println!(
            "Uhr {clock}: Neigung bis {most:.2}, Mischung daneben um {:.2}, mit settle_tilt {:.2}",
            off(2),
            off(3)
        );
        assert!(off(2) > 0.15, "der Test sieht kein Ufer");
        assert!(off(3) < 0.02, "Uhr {clock}: Neigung bis {most}, daneben um bis zu {}", off(3));
    }
}

/// Vor einem wandernden Ufer steht der Boden still, wie er beim Tausch zu sehen war, auch wenn die Sim dort auf
/// ihrem eigenen Weg schon fällt und ein Strich dem neuen Stand fehlt. Der Zeiger (`Ground`) rechnet denselben
/// Boden, und ein Strich bewegt ihn überall nur um seine eigene Tiefe.
#[test]
fn the_pointer_finds_the_ground_before_a_wandering_bank() {
    let Some(mut t) = rig("zeiger", &["vegetation=0", "clouds=0", "water=0"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let world = t.r.scene().manifest.world.clone();
    let (n, scale) = (world.n, world.height_scale);
    let base = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    let disc = |h: &[f32], at: [f32; 2], wide: f32, by: f32| -> Vec<f32> {
        let share = |k: usize| (1.0 - ((k % n) as f32 - at[0]).hypot((k / n) as f32 - at[1]) / wide).clamp(0.0, 0.5);
        h.iter().enumerate().map(|(k, h)| h + 2.0 * by * share(k) / scale).collect()
    };
    let bed = |h: &[f32]| disc(h, [32.0, 30.0], 16.0, -1.0);
    // Ein Strich, den der alte Stand zeigt und der neue nicht kennt.
    let before = disc(&base, [36.0, 30.0], 6.0, -0.5);
    let known = Stroke::between(n, &base, &before).unwrap();
    t.r.set_heights(&before);
    t.r.strike(&known, false);
    t.frame(&camera);
    let probe = || Probe {
        fields: LIVE_FIELDS,
        import: "common/lift.wgsl",
        body: "data[id.x] = vec4<f32>(ground_at(p.xy), glide_at(p.xy).shift.x, 0.0, 0.0);",
    };
    let points: Vec<[f32; 4]> = (0..48 * 48)
        .map(|k| {
            let at = |i: usize, o: f32| o + (8.0 + i as f32) * world.cell;
            [at(k % 48, world.grid_origin[0]), at(k / 48, world.grid_origin[1]), 0.0, 0.0]
        })
        .collect();
    let seen = |t: &Rig| run_points_in(t, probe(), &points, *t.r.frame_uniforms());

    let dir = std::env::temp_dir().join(format!("rr-gpu-test-zeiger-next-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let mut scene = scene::Scene::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    scene.buffers.get_mut("heights").unwrap().bytes = bytemuck::cast_slice(&bed(&base)).to_vec();
    let mut pointer = renderer::orbit::Ground::new(&scene).unwrap();
    let (carry, shaders) = (t.r.carry(), renderer::resources::shaders());
    let (format, switches) = (Offscreen::FORMAT, t.r.switches.clone());
    let mut next =
        Renderer::following(&t.gpu, scene, switches, &shaders, format, SIZE, Some(carry), &mut Default::default())
            .unwrap();
    while !next.advance(&t.gpu, &camera, 6.0) {}
    next.continue_from(&t.r);
    next.strike(&known, true);
    // Der Lauf rückt um 2 Welt nach +x. Sein Ufer erreicht das neue Bett erst nach und nach.
    let (far, start, size) = (2.0, world.grid_origin[0] + 24.0 * world.cell, 2 * n);
    let arrives = |x: f32| (x - start) / far;
    let drift: Vec<[f32; 4]> = (0..size * size)
        .map(|k| {
            let ahead = arrives(world.grid_origin[0] + (0.5 * ((k % size) as f32 + 0.5) - 0.5) * world.cell);
            [far, 0.0, ahead.clamp(0.0, 3.0), (ahead + 0.5).clamp(-0.5, 1.0)]
        })
        .collect();
    // Im oberen Drittel geht zugleich ein neues Bett auf, zum Lauf hin mit weichem Rand.
    let beds: Vec<[f32; 2]> = (0..size * size)
        .map(|k| {
            let share = (1.0 - (k / size) as f32 / (0.5 * size as f32)).clamp(0.0, 0.5) * 2.0;
            [0.2 * share, 1.0 - 0.6 * share]
        })
        .collect();
    let drift: Vec<[u16; 4]> = drift.iter().map(|d| d.map(half)).collect();
    let beds: Vec<[u16; 2]> = beds.iter().map(|b| b.map(half)).collect();
    let rect = renderer::fields::world_rect(&world);
    // Ohne die feine Form, die der Zeiger nicht kennt, müssen beide genau dasselbe zeigen.
    let coarse: Vec<f32> = bed(&base).iter().map(|h| h * scale).collect();
    use wgpu::TextureFormat as F;
    let fields = next.fields();
    fields.create("drift", [size; 2], 1, F::Rgba16Float, bytemuck::cast_slice(&drift), rect);
    fields.create("opening", [size; 2], 1, F::Rg16Float, bytemuck::cast_slice(&beds), rect);
    fields.create("height", [n; 2], 1, F::R32Float, bytemuck::cast_slice(&coarse), rect);
    fields.create("rest", [1; 2], 1, F::Rgba32Float, &[0; 16], rect);
    let opening = renderer::fields::local::Opening { size, beds: beds.into(), drift: drift.into() };
    fields.set_opening(Some(opening));
    t.r = next;
    let mut show = |t: &mut Rig, clock: f32, heights: &[f32]| {
        t.r.settle_at = Some(clock);
        t.r.set_heights(heights);
        t.r.render(&t.gpu, &camera, 0.0, 0.0, &t.off.view);
        renderer::gpu::check_errors().unwrap();
        pointer.set_heights(heights, scale);
        pointer.local = t.r.local_ground(clock);
        let cpu: Vec<f32> = points.iter().map(|p| pointer.at(glam::Vec2::new(p[0], p[1]))).collect();
        (seen(t), cpu)
    };
    let (at_swap, cpu_at_swap) = show(&mut t, 0.0, &before);
    let sea = world.sea_level * scale + 0.1;
    let land: Vec<usize> = (0..points.len()).filter(|&k| cpu_at_swap[k] > sea).collect();
    let after = disc(&bed(&base), [36.0, 30.0], 6.0, -0.5);
    for (clock, sim) in [(0.0, &before), (0.37, &before), (0.5, &after), (0.62, &after), (0.95, &after)] {
        let (gpu, cpu) = show(&mut t, clock, sim);
        let off = |k: &&usize| (gpu[**k][0].max(world.sea_level * scale) - cpu[**k]).abs();
        let beside = land.iter().map(|k| off(&k)).fold(0.0, f32::max);
        // Noch nicht erreicht, aber im Bett, das kommt, und fern des neuen Betts.
        let ahead = |k: &&usize| {
            (clock + 0.2..0.8).contains(&arrives(points[**k][0]))
                && points[**k][1] > world.grid_origin[1] + 0.55 * rect[3]
        };
        let waits: Vec<_> = land.iter().filter(ahead).collect();
        let moved = waits.iter().map(|&&k| (gpu[k][0] - at_swap[k][0]).abs()).fold(0.0, f32::max);
        println!("Uhr {clock}: Zeiger bis {beside:.4} neben dem Bild, Boden vor dem Ufer bis {moved:.4} bewegt");
        assert!(beside < 0.01, "Uhr {clock}: Zeiger um {beside} daneben");
        assert!(!waits.is_empty() || clock > 0.6, "der Test sieht kein Land davor");
        assert!(moved < 0.01, "Uhr {clock}: Der Boden vor dem Ufer bewegt sich um {moved}");
        // Ein Hieb quer über das Ufer.
        let struck = disc(sim, [33.0, 34.0], 10.0, -0.6);
        let blow = Stroke::between(n, sim, &struck).unwrap();
        if clock == 0.62 {
            t.r.strike(&blow, false);
            let (after, below) = show(&mut t, clock, &struck);
            let depth = |k: usize| {
                let cell = |c: usize, o: f32| ((points[k][c] - o) / world.cell).round() as usize;
                let k = cell(1, world.grid_origin[1]) * n + cell(0, world.grid_origin[0]);
                (struck[k] - sim[k]) * scale
            };
            // Unter dem Meeresspiegel liegt der Zeiger auf dem Wasser.
            let off = (land.iter().filter(|&&k| below[k] > sea))
                .map(|&k| ((after[k][0] - gpu[k][0] - depth(k)).abs(), (below[k] - cpu[k] - depth(k)).abs()))
                .fold((0.0f32, 0.0f32), |m, o| (m.0.max(o.0), m.1.max(o.1)));
            println!("Hieb: Bild bis {:.3}, Zeiger bis {:.3} neben seiner Tiefe", off.0, off.1);
            assert!(off.0 < 0.02 && off.1 < 0.02, "der Boden springt beim Hieb: {off:?}");
        }
    }
}

/// Dasselbe für die Vorderkante: Front, Böe, `wind_edge`.
const EDGE_PROBE: Probe = Probe {
    fields: WIND_PROBE.fields,
    import: WIND_PROBE.import,
    body: "let w = wind_at(p.xy, p.z, p.w); data[id.x] = vec4<f32>(w.front, w.gust, wind_edge(w), 0.0);",
};

/// Felder für Proben mit `common/live.wgsl`.
const LIVE_FIELDS: &[&str] = &[
    "height",
    "height_minmax",
    "water_level",
    "channel",
    "flow_velocity",
    "aue_time",
    "aue_form",
    "aue_chron",
    "wind_flow",
    "wind_shelter",
];

/// Ein Stück WGSL je Punkt `p`, das sein Ergebnis nach `data[id.x]` schreibt.
struct Probe {
    fields: &'static [&'static str],
    import: &'static str,
    body: &'static str,
}

fn run_points(t: &Rig, probe: Probe, points: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let field_rect = renderer::fields::world_rect(&t.r.scene().manifest.world).into();
    run_points_in(t, probe, points, renderer::frame::FrameUniforms { field_rect, ..bytemuck::Zeroable::zeroed() })
}

fn run_points_in(
    t: &Rig,
    probe: Probe,
    points: &[[f32; 4]],
    uniforms: renderer::frame::FrameUniforms,
) -> Vec<[f32; 4]> {
    use renderer::frame;
    use wgpu::util::DeviceExt;
    let device = &t.gpu.device;
    let mut lib = renderer::shader_lib(&renderer::resources::shaders(), &renderer::default_switches());
    let code = format!(
        r#"
#import "{}"
@group(3) @binding(0) var<storage, read_write> data: array<vec4<f32>>;
@compute @workgroup_size(64)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {{
    if (id.x < arrayLength(&data)) {{
        let p = data[id.x];
        {}
    }}
}}
"#,
        probe.import, probe.body
    );
    lib.set_virtual("test/probe.wgsl", code);
    let module = lib.module(device, "test/probe.wgsl").unwrap();
    // Ohne die Höhe selbst ist es die Gruppe des Höhen-Erzeugers, Bindungen ab 2.
    let whole = probe.fields[0] == "height";
    let layouts = frame::Layouts::new(device);
    let own = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[frame::storage_buffer_entry(0)],
    });
    let layout = if whole { layouts.world(device, Some(&own)) } else { layouts.height_producer(device, &own) };
    let pipeline = frame::compute_pipeline(device, &module, &layout, "cs_main");
    let bindings = frame::FrameBindings::new(device, &layouts);
    bindings.update(&t.gpu.queue, &uniforms, &renderer::default_switches());
    let fields: Vec<_> = probe.fields.iter().map(|n| t.r.fields().get(n).unwrap()).collect();
    let mut entries: Vec<_> = fields.iter().zip(if whole { 0.. } else { 2.. }).map(|(f, b)| f.entry(b)).collect();
    let moving = ["lift", "live", "rest", "past_water", "opening", "stroke", "drift"]
        .map(|name| t.r.fields().get(name).unwrap());
    let [swap, delta] = ["swap", "delta"].map(|name| t.r.fields().get(name).unwrap());
    if whole {
        entries.extend(moving.iter().zip(11..).map(|(f, b)| f.entry(b)));
        entries.push(swap.entry(19));
    } else {
        entries.push(delta.entry(18));
    }
    let group = |layout, entries: &[wgpu::BindGroupEntry]| {
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries })
    };
    let surface = group(if whole { &layouts.surface } else { &layouts.channel }, &entries);
    let data = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(points),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    });
    let own = group(&own, &[wgpu::BindGroupEntry { binding: 0, resource: data.as_entire_binding() }]);
    let back = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: data.size(),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bindings.bind_group, &[]);
        pass.set_bind_group(1, &surface, &[]);
        pass.set_bind_group(3, &own, &[]);
        pass.dispatch_workgroups((points.len() as u32).div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&data, 0, &back, 0, data.size());
    t.gpu.queue.submit([encoder.finish()]);
    back.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    bytemuck::pod_collect_to_vec(&back.get_mapped_range(..).unwrap())
}

/// Böen sind Zellen: Flecken, die mit dem Wind ziehen und vergehen, keine Kante quer durchs
/// Tal. `front` zählt an jedem Ort die Zeit seit der Ankunft der Zelle, die dort weht.
#[test]
fn gust_cells_drift_and_fade() {
    use renderer::fields::wind::{DIR, FRONT_SPEED};
    let Some(mut t) = rig("boe", &[]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    // Raster von 1 Einheit im Windsystem: Zeile = quer zum Wind.
    const N: usize = 80;
    let points = |step: f32, time: f32| -> Vec<[f32; 4]> {
        let place = |k: usize| k as f32 - 0.5 * N as f32;
        let point = |k: usize| {
            let (along, across) = (place(k / N) + step, place(k % N));
            [along * DIR[0] - across * DIR[1], along * DIR[1] + across * DIR[0], 0.2, time]
        };
        (0..N * N).map(point).collect()
    };
    let at = |step: f32, time: f32| run_points(&t, WIND_PROBE, &points(step, time));
    let (now, later) = (at(0.0, 10.0), at(0.0, 10.2));
    renderer::gpu::check_errors().unwrap();
    // Wo es weht, ist die Front vorbei und läuft mit dem Tempo des Vertrags weiter.
    assert!(now.iter().all(|w| w[1] == 0.0 || w[0] >= 0.0), "Böe vor ihrer Front");
    let both: Vec<usize> = (0..now.len()).filter(|&k| now[k][1].min(later[k][1]) > 0.04).collect();
    let even = both.iter().filter(|&&k| (later[k][0] - now[k][0] - 0.2 * FRONT_SPEED).abs() < 0.02).count();
    assert!(both.len() > 100 && even as f32 > 0.97 * both.len() as f32, "Tempo stimmt an {even} von {}", both.len());
    // Die meiste Fläche ist ruhig, die meisten Böen sind schwach; über eine Minute gemittelt.
    let minute: Vec<[f32; 4]> = (0..12).flat_map(|k| at(0.0, 5.0 * k as f32)).collect();
    let share = |level: f32| minute.iter().filter(|w| w[1] > level).count() as f32 / minute.len() as f32;
    let (felt, strong) = (share(0.1), share(0.4));
    println!("Böe über 0,1 auf {felt}, über 0,4 auf {strong} der Fläche");
    assert!((0.02..0.2).contains(&felt) && strong < 0.35 * felt, "spürbar {felt}, stark {strong}");
    // Keine Kante quer durchs Tal: längste zusammenhängende Böe quer zum Wind.
    let run = |row: &[[f32; 4]]| row.split(|w| w[1] <= 0.1).map(<[_]>::len).max().unwrap();
    let widest = minute.chunks(N).map(run).max().unwrap();
    assert!(widest < 24, "Böe über {widest} Einheiten quer zum Wind");
    // Sie zieht mit: nach 1 s ist das Muster eine Sekunde Weg weiter. Und sie vergeht: nach
    // 9 s ist mitgezogen nichts mehr davon da.
    let likeness = |a: &[[f32; 4]], b: &[[f32; 4]]| {
        let dot = |a: &[[f32; 4]], b: &[[f32; 4]]| a.iter().zip(b).map(|(x, y)| x[1] * y[1]).sum::<f32>();
        dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
    };
    let moved = |time: f32| likeness(&now, &at(time * FRONT_SPEED, 10.0 + time));
    let (soon, stays, gone) = (moved(1.0), likeness(&now, &at(0.0, 11.0)), moved(9.0));
    println!("mitgezogen nach 1 s {soon}, am Ort {stays}, mitgezogen nach 9 s {gone}");
    assert!(soon > 0.75 && soon > stays + 0.1 && gone < 0.5 * soon, "{soon} {stays} {gone}");
    // Nirgends eine Naht: auf Linien längs des Winds, alle 0,02 Einheiten, springt nichts.
    let line = |k: usize| {
        let (along, across) = ((k % 4000) as f32 * 0.02 - 40.0, (k / 4000) as f32 * 7.0 - 24.0);
        [along * DIR[0] - across * DIR[1], along * DIR[1] + across * DIR[0], 0.2, 10.0]
    };
    let lines = run_points(&t, WIND_PROBE, &(0..8 * 4000).map(line).collect::<Vec<_>>());
    let steps = lines.chunks(4000).flat_map(|l| l.windows(2)).filter(|p| p[0][2].max(p[1][2]) < 0.02);
    let jump = steps.map(|p| (p[1][1] - p[0][1]).abs()).fold(0.0, f32::max);
    assert!(jump < 0.03, "Naht im Böenfeld: Sprung {jump}");
    // Und nirgends ein Ruck: an festen Orten über zwei Zell-Leben, alle 0,01 s. Löst eine
    // Zelle die andere ab, springt `front`, Böe und Blitz sind in dem Moment 0.
    const T: usize = 1800;
    let watch = |k: usize| {
        let (place, time) = (k / T, 20.0 + (k % T) as f32 * 0.01);
        [(place % 6) as f32 * 11.0 - 28.0, (place / 6) as f32 * 9.0 - 36.0, 0.2, time]
    };
    let tracks = run_points(&t, EDGE_PROBE, &(0..48 * T).map(watch).collect::<Vec<_>>());
    let ticks = || tracks.chunks(T).flat_map(|place| place.windows(2));
    let jerk = |c: usize| ticks().map(|p| (p[1][c] - p[0][c]).abs()).fold(0.0, f32::max);
    println!("größter Schritt in 0,01 s: Böe {}, Blitz {}", jerk(1), jerk(2));
    assert!(jerk(1) < 0.04 && jerk(2) < 0.04, "Ruck: Böe {}, Blitz {}", jerk(1), jerk(2));
    let swaps = ticks().filter(|p| p[1][0] < p[0][0] - 0.1 && p[1][0] < 90.0 && p[0][0] < 90.0);
    let loudest = swaps.clone().map(|p| p[0][1].max(p[1][1])).fold(0.0, f32::max);
    let swaps = swaps.count();
    println!("{swaps} Wechsel von Zelle zu Zelle, Böe dabei höchstens {loudest}");
    assert!(swaps > 5 && loudest < 0.04, "Böe {loudest} bei {swaps} Wechseln der Zelle");
    // Zwischen den Böen ist der Wind unruhig, nicht still.
    let calm: Vec<f32> = now.iter().filter(|w| w[1] < 0.01 && w[2] < 0.02).map(|w| w[3]).collect();
    let mean = calm.iter().sum::<f32>() / calm.len() as f32;
    let spread = (calm.iter().map(|m| (m - mean).powi(2)).sum::<f32>() / calm.len() as f32).sqrt();
    assert!(calm.len() > 500 && spread > 0.05 * mean, "Grundwind {mean} ± {spread}");
    // Aufblitzen ist die vordere Hälfte der Böe.
    let edge = run_points(&t, EDGE_PROBE, &points(0.0, 10.0));
    assert!(edge.iter().all(|w| w[2] <= w[1] && (w[0] < 9.0 || w[2] <= 0.05 * w[1])), "Blitz weit dahinter");
    // Und das Standbild steht: dieselbe Zeit gibt dasselbe Feld.
    assert_eq!(now, at(0.0, 10.0));
}

/// Windschatten und Grundwind an den Stellen `xs` einer Welt, deren Höhe (Einheiten) nur
/// von x abhängt. Nördlich der Quelle, dort gibt es keinen Fluss.
fn lee(name: &str, height: impl Fn(f32) -> f32, xs: [f32; 3]) -> Option<[[f32; 2]; 3]> {
    std::env::var_os("RR_GPU_TESTS")?;
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-{name}-{}", std::process::id()));
    let n = 400;
    scene::synth::write(&dir, n).unwrap();
    let cell = 100.0 / (n as f32 - 1.0);
    let heights: Vec<f32> = (0..n * n).map(|k| height((k % n) as f32 * cell - 50.0) / 12.0).collect();
    for name in ["heights", "filled"] {
        std::fs::write(dir.join(format!("buffers/{name}.bin")), bytemuck::cast_slice(&heights)).unwrap();
    }
    let scene = scene::Scene::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let mut t = small_rig(scene, &["vegetation=0", "surface_synth=0", "channel_carve=0", "height_res=2048"]);
    let camera = t.camera;
    t.frame(&camera);
    let got = run_points(&t, WIND_PROBE, &xs.map(|x| [x, -35.0, 0.0, 0.0]));
    Some([0, 1, 2].map(|k| [got[k][2], got[k][3]]))
}

/// Hinter einem Riegel quer zum Wind steht die Luft, nach einigen Höhen weht es wieder.
#[test]
fn a_bar_shelters_its_lee() {
    let bar = |x: f32| 2.4 + 0.4 * (1.0 - ((x.abs() - 0.25) / 0.25).clamp(0.0, 1.0));
    let Some([before, behind, far]) = lee("riegel", bar, [-6.0, 0.85, 4.0]) else { return };
    assert!(before[0] < 0.05 && far[0] < 0.05, "davor {before:?}, weit dahinter {far:?}");
    // Auf Land bleibt dahinter ein Wirbel: gebremst, nicht still.
    assert!((0.2..0.5).contains(&behind[0]) && behind[1] < 0.9 * far[1], "im Lee {behind:?} gegen {far:?}");
}

/// An einem Hang, der mit dem Wind fällt, liegt die Strömung an: Böen laufen ihn hinab.
#[test]
fn a_leeward_slope_is_not_sheltered() {
    let Some(got) = lee("hang", |x| 9.0 - 0.15 * x, [-20.0, 0.0, 20.0]) else { return };
    assert!(got.iter().all(|w| w[0] < 0.05), "{got:?}");
}

/// Im Bestand ist es am Boden still, über dem Kronendach weht es: dort läuft die Böe.
#[test]
fn the_canopy_carries_the_wind() {
    let Some(mut t) = green_rig("dach", &[]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let grid = |height: f32| -> Vec<[f32; 4]> {
        let points: Vec<_> =
            (0..60 * 60).map(|k| [(k % 60) as f32 - 30.0, (k / 60) as f32 - 45.0, height, 0.0]).collect();
        run_points(&t, WIND_PROBE, &points)
    };
    let (ground, roof) = (grid(0.0), grid(0.4));
    let still: Vec<usize> = (0..ground.len()).filter(|&k| ground[k][2] > 0.6).collect();
    assert!(still.len() > 200, "nur {} windstille Stellen", still.len());
    let mean = still.iter().map(|&k| roof[k][2]).sum::<f32>() / still.len() as f32;
    assert!(mean < 0.25, "Windschatten über dem Dach im Mittel {mean}");
}

/// Synth-Szene, deren Höhen sich über die Jahre überall ein wenig bewegen.
fn stirred_scene(years: f32) -> scene::Scene {
    let me = (std::process::id(), std::thread::current().id());
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-gleiten-{years}-{me:?}"));
    scene::synth::write(&dir, 64).unwrap();
    let mut scene = scene::Scene::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    for name in ["heights", "filled"] {
        let mut h = scene.buffer(name).unwrap().f32s().unwrap();
        for (k, h) in h.iter_mut().enumerate().filter(|(_, h)| **h > 0.0) {
            *h += years * 0.03 * ((k % 64) as f32 * 0.9).sin() * ((k / 64) as f32 * 0.7).cos();
        }
        scene.buffers.get_mut(name).unwrap().bytes = bytemuck::cast_slice(&h).to_vec();
    }
    scene
}

/// Beharrung (`surface_keep`): Hebt und senkt sich die Sim nur um Millimeter, behält das Gelände
/// seine Rinnen und Grate. Ohne sie formt jeder Stand den Fels neu.
#[test]
fn a_still_sim_keeps_the_form_of_the_ground() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let sets = ["vegetation=0", "clouds=0", "water=0", "channel_carve=0", "aue_relief=0", "delta_relief=0"];
    let mut old = small_rig(stirred_scene(0.0), &sets);
    let camera = old.camera;
    let height = |t: &mut Rig| {
        t.frame(&camera);
        read_f32(&t.gpu, &t.r.fields().get("height").unwrap().texture, 0, 1)
    };
    let before = height(&mut old);
    let years = 0.04;
    let most = years * 0.03 * old.r.scene().manifest.world.height_scale;
    let apart = |now: &[f32]| before.iter().zip(now).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    let [kept, anew] = [1.0, 0.0].map(|keep| {
        let (mut switches, dir) = (old.r.switches.clone(), renderer::resources::shaders());
        switches.set("surface_keep", keep).unwrap();
        let (carry, memory) = (Some(old.r.carry()), &mut Default::default());
        let format = Offscreen::FORMAT;
        let next = Renderer::following(&old.gpu, stirred_scene(years), switches, &dir, format, SIZE, carry, memory);
        let shown = std::mem::replace(&mut old.r, next.unwrap());
        let now = height(&mut old);
        old.r = shown;
        apart(&now)
    });
    println!("Die Sim bewegt sich um höchstens {most:.3}, die Form um {kept:.3}, ohne Beharrung um {anew:.3}");
    assert!(kept < 1.1 * most + 1e-3 && anew > 2.0 * most, "{kept} bzw. {anew} bei {most}");
}

/// Hebt sich nur ein Hügel, rechnen die feinen Stufen der Synthese nur um ihn herum (`synth.rs`, `Blocks`). Dort kommt
/// und am Saum zur alten Form dasselbe heraus wie bei der ganzen Welt (`surface_local=0`), und weiter weg bleibt jedes
/// Texel stehen.
#[test]
fn a_local_change_forms_like_the_whole_world() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let sets =
        ["height_res=1024", "vegetation=0", "clouds=0", "water=0", "channel_carve=0", "aue_relief=0", "delta_relief=0"];
    let mut old = small_rig(stirred_scene(0.0), &sets);
    let (camera, w) = (old.camera, old.r.scene().manifest.world.clone());
    // Abstand (Zellen) vom Hügel, mitten an einem Hang.
    let (n, hill) = (w.n, [0.3, 0.4]);
    let from = |x: f32, z: f32| (x - hill[0] * n as f32).hypot(z - hill[1] * n as f32);
    let raised = || {
        let mut scene = stirred_scene(0.0);
        for name in ["heights", "filled"] {
            let mut h = scene.buffer(name).unwrap().f32s().unwrap();
            for (k, h) in h.iter_mut().enumerate() {
                *h += 0.8 / w.height_scale * (1.0 - from((k % n) as f32, (k / n) as f32) / 5.0).max(0.0);
            }
            scene.buffers.get_mut(name).unwrap().bytes = bytemuck::cast_slice(&h).to_vec();
        }
        scene
    };
    let height = |t: &mut Rig| {
        t.frame(&camera);
        read_f32(&t.gpu, &t.r.fields().get("height").unwrap().texture, 0, 1)
    };
    let before = height(&mut old);
    let [part, whole, fresh] = [[1.0, 1.0], [1.0, 0.0], [0.0, 0.0]].map(|[keep, local]| {
        let (mut switches, dir) = (old.r.switches.clone(), renderer::resources::shaders());
        switches.set("surface_keep", keep).unwrap();
        switches.set("surface_local", local).unwrap();
        let (carry, memory) = (Some(old.r.carry()), &mut Default::default());
        let next = Renderer::following(&old.gpu, raised(), switches, &dir, Offscreen::FORMAT, SIZE, carry, memory);
        let shown = std::mem::replace(&mut old.r, next.unwrap());
        let now = height(&mut old);
        old.r = shown;
        now
    });
    let size = 1024;
    let most = |cells: std::ops::Range<f32>, a: &[f32], b: &[f32]| {
        let at = |k: usize| (k as f32 + 0.5) / size as f32 * n as f32 - 0.5;
        let near = (0..size * size).filter(|&k| cells.contains(&from(at(k % size), at(k / size))));
        near.map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max)
    };
    // Der Hügel reicht fünf Zellen weit, der Saum vier darüber hinaus.
    let rings = [0.0..4.0, 4.0..6.0, 6.0..8.0, 8.0..10.0, 10.0..f32::MAX].map(|cells| most(cells, &part, &whole));
    let (moved, outside) = (most(0.0..4.0, &part, &before), most(12.0..f32::MAX, &part, &before));
    // Ohne Beharrung formt sich auch weit weg etwas um: Sonst sagte „draußen" nichts.
    let elsewhere = most(12.0..f32::MAX, &fresh, &before);
    println!("Hügel {moved:.3}, neben der ganzen Welt {rings:.4?}, draußen {outside:.5} statt {elsewhere:.3}");
    assert!(moved > 0.6 && rings.iter().all(|&off| off < 0.01) && outside < 1e-3 && elsewhere > 0.1);
}

/// Abstand (Welt) von der Mitte der Mündungsplatte in `plate_rig`.
fn from_plate(x: f32, z: f32) -> f32 {
    x.hypot(z - 35.0)
}

/// Ein Strand quer durch die Welt, davor eine Mündungsplatte von 9 Einheiten Radius, um sie ein Ring der Höhe `rim` über
/// dem Meer.
fn plate_rig(rim: f32, sets: &[&str]) -> Rig {
    let mut scene = stirred_scene(0.0);
    let w = scene.manifest.world.clone();
    for name in ["heights", "filled"] {
        let mut h = scene.buffer(name).unwrap().f32s().unwrap();
        for (k, h) in h.iter_mut().enumerate() {
            let at = |c: usize, i: usize| w.grid_origin[c] + i as f32 * w.cell;
            let (x, z) = (at(0, k % w.n), at(1, k / w.n));
            let up = match from_plate(x, z) {
                0.0..9.0 => 0.02,
                9.0..11.0 => rim,
                _ => -0.12 * z,
            };
            *h = w.sea_level + up / w.height_scale;
        }
        scene.buffers.get_mut(name).unwrap().bytes = bytemuck::cast_slice(&h).to_vec();
    }
    let plain = ["vegetation=0", "clouds=0", "water=0", "channel_carve=0", "aue_relief=0"];
    small_rig(scene, &[&plain, sets].concat())
}

/// Eine Mündungsplatte zerfällt in Bänke, Rinnen und Lagunen, ein Strand daneben bleibt, wie er ist.
#[test]
fn a_delta_plate_gets_channels_and_a_beach_does_not() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let w = stirred_scene(0.0).manifest.world.clone();
    let height = |on: &str, wall: f32| {
        let mut t = plate_rig(wall, &["height_res=1024", "channel_res=1024", on]);
        let camera = t.camera;
        t.frame(&camera);
        let field = |name: &str, comps: u32| read_f32(&t.gpu, &t.r.fields().get(name).unwrap().texture, 0, comps);
        (field("height", 1), field("water_level", 2))
    };
    let ((with, level), (without, _)) = (height("delta_relief=1", -5.0), height("delta_relief=0", -5.0));
    let (size, sea) = (1024, w.sea_level * w.height_scale);
    let place = |k: usize| {
        let at = |i: usize| (i as f32 + 0.5) / size as f32 * w.cell * w.n as f32 - 0.5 * w.cell;
        from_plate(w.grid_origin[0] + at(k % size), w.grid_origin[1] + at(k / size))
    };
    let share = |from: f32, to: f32, is: &dyn Fn(usize) -> bool| {
        let all: Vec<usize> = (0..size * size).filter(|&k| (from..to).contains(&place(k))).collect();
        all.iter().filter(|&&k| is(k)).count() as f32 / all.len() as f32
    };
    let wet = |h: &[f32]| share(0.0, 4.5, &|k| h[k] < sea - 0.04);
    let (before, after) = (wet(&without), wet(&with));
    let touched = share(12.0, f32::MAX, &|k| without[k] > sea && (with[k] - without[k]).abs() > 0.01);
    println!("Platte unter Wasser: {before:.2} → {after:.2}, Strand verändert: {touched:.5}");
    assert!(before == 0.0 && (0.15..0.6).contains(&after), "Platte unter Wasser: {before} → {after}");
    assert!(touched < 2e-4, "auch der Strand verändert: {touched}");
    // Keine Rinne ohne Wasser, auch nicht am Rand.
    let dry = |h: &[f32], level: &[f32]| share(0.0, 12.0, &|k| h[k] < sea - 0.04 && level[2 * k] < sea - 0.02);
    assert_eq!(dry(&with, &level), 0.0, "trockene Senken unter dem Meeresspiegel");
    // Hinter einem Strandwall kommt das Meer nicht an. Dort bleibt die Platte, wie sie ist.
    let (behind, level) = height("delta_relief=1", 1.0);
    assert_eq!(dry(&behind, &level), 0.0, "trockene Senken hinter dem Strandwall");
}

/// Unter Wasser läuft das Relief einer Platte aus. Bräche es an seiner unteren Grenze ab, stünde ringsum eine Kante im
/// Grund.
#[test]
fn the_relief_of_a_delta_fades_into_the_seabed() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    // Der Rand fällt wie in echten Ständen, gut eine Einheit je Einheit, aufgelöst wie im Spiel.
    let height = |on: &str| {
        let mut t = plate_rig(-1.9, &["height_res=4096", on]);
        let (camera, w) = (t.camera, t.r.scene().manifest.world.clone());
        t.frame(&camera);
        (read_f32(&t.gpu, &t.r.fields().get("height").unwrap().texture, 0, 1), w.sea_level * w.height_scale)
    };
    let ((with, sea), (without, _)) = (height("delta_relief=1"), height("delta_relief=0"));
    let size = 4096;
    let dug = |k: usize| with[k] - without[k];
    let below = |k: usize| (sea - 0.65..sea - 0.55).contains(&without[k]) && !k.is_multiple_of(size);
    let step = |k: usize| (dug(k) - dug(k - 1)).abs().max((dug(k) - dug(k - size)).abs());
    let steps: Vec<f32> = (size..size * size).filter(|&k| below(k)).map(step).collect();
    let most = steps.iter().copied().fold(0.0, f32::max);
    println!("Größter Unterschied von Texel zu Texel: {most:.3}, {} Texel", steps.len());
    assert!(!steps.is_empty() && most < 0.02, "Kante im Meeresgrund: {most}");
    let deep = (0..size * size).filter(|&k| (sea - 0.4..sea).contains(&without[k])).map(|k| dug(k).abs());
    assert!(deep.fold(0.0, f32::max) > 0.05, "weiter oben bleibt es");
}

/// Vor einem Fluss zeigt das Höhenfeld die Arme und Bänke aus `scene::channel::delta`, ringsum bleibt alles, wie es ist.
#[test]
fn the_height_shows_the_delta_of_a_river() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let plate_scene = || scene::synth::with_delta(256);
    let (scene, res) = (plate_scene(), 1024);
    let w = scene.manifest.world.clone();
    let params = scene::channel::Params { res: 1024, ..Default::default() };
    let form = scene::channel::fields(&scene, &params).unwrap().delta;
    assert_eq!(form.size, 2 * w.n, "kein Delta");
    let sea = w.sea_level * w.height_scale;
    let plain = ["vegetation=0", "clouds=0", "water=0", "channel_carve=0", "aue_relief=0", "surface_synth=0"];
    let height = |on: &str| {
        let mut t = small_rig(plate_scene(), &[&plain[..], &["height_res=1024", "channel_res=1024", on]].concat());
        let camera = t.camera;
        t.frame(&camera);
        read_f32(&t.gpu, &t.r.fields().get("height").unwrap().texture, 0, 1)
    };
    let (with, without) = (height("delta_relief=1"), height("delta_relief=0"));
    let (mut off, mut land, mut covered, mut beside) = (0.0, 0, 0, 0.0f32);
    for k in 0..res * res {
        // Texel des Felds um diesen Ort.
        let [i, j] = [k % res, k / res].map(|t| (t * form.size / res).clamp(2, form.size - 3));
        let near = (0..25).map(|m| form.data[(j + m / 5 - 2) * form.size + i + m % 5 - 2]);
        let near: Vec<[f32; 2]> = near.map(|v| v.map(scene::floodplain::read::from_half)).collect();
        if near.iter().all(|v| v[1] == 0.0) {
            beside = beside.max((with[k] - without[k]).abs());
        } else if near.iter().all(|v| v[1] > 0.999) {
            covered += 1;
            off += (with[k] - sea - near[12][0]).abs();
            land += (with[k] > sea) as u32;
        }
    }
    println!(
        "{covered} Texel im Delta, {land} davon Land, im Mittel {:.4} daneben, ringsum {beside:.4}",
        off / covered as f32
    );
    assert!(covered > 1000 && off / (covered as f32) < 0.02, "das Höhenfeld zeigt etwas anderes");
    assert!((covered / 5..covered * 4 / 5).contains(&land), "{land} von {covered} Texeln Land");
    assert!(beside < 0.01, "neben dem Delta um {beside} verändert");
}

/// Ein Delta ist Sand, auch wo seine Platte zum tiefen Meer steil abfällt: Dort bricht kein Fels aus der Bank, und keine
/// Blöcke liegen darauf. Vor einem Bach oder ohne `delta_relief` ist dieselbe Platte kein Delta, und an ihrem Rand steht
/// Fels.
#[test]
fn no_rock_stands_on_a_delta() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    const PLATE: Vec3 = Vec3::new(3.5, 0.0, 18.6);
    let cliff_scene = |discharge: f32| {
        let mut scene = scene::synth::with_delta(256);
        let flow = scene.buffers.get_mut("sim_meander_discharge").unwrap();
        flow.bytes = bytemuck::cast_slice(&vec![discharge; flow.len()]).to_vec();
        let w = scene.manifest.world.clone();
        for name in ["heights", "filled"] {
            let buffer = scene.buffers.get_mut(name).unwrap();
            let mut h = buffer.f32s().unwrap();
            for (k, h) in h.iter_mut().enumerate() {
                let [x, z] = [k % w.n, k / w.n].map(|c| c as f32 * w.cell - 0.5 * w.world_size);
                // Vor der Platte gleich tief, ringsum auch.
                if z > 13.5 && ((x - PLATE.x) / 3.5).hypot((z - PLATE.z) / 3.8) >= 1.0 {
                    *h = w.sea_level - 2.5 / w.height_scale;
                }
            }
            buffer.bytes = bytemuck::cast_slice(&h).to_vec();
        }
        // So malt die Sim jede steile Kante: Fels.
        scene.buffers.get_mut("surface").unwrap().bytes.as_chunks_mut::<4>().0.iter_mut().for_each(|s| s[1] = 255);
        scene
    };
    let eye = PLATE + Vec3::new(0.0, 14.0, 0.1);
    let shape = |discharge: f32, relief: &str, rock: &str, blocks: &str| {
        let sets = ["vegetation=0", "clouds=0", "water=0", "taa=0", "debug_view=2", relief, rock, blocks];
        let mut t = small_rig(cliff_scene(discharge), &sets);
        let look = glam::camera::rh::view::look_at_mat4(eye, PLATE, Vec3::Z);
        let camera = Camera { world_from_camera: look.inverse(), ..t.camera };
        t.frame(&camera);
        t.off.read(&t.gpu)
    };
    // Bildpunkte mit Fels und mit Blöcken.
    let rock = |discharge: f32, relief: &str| {
        let bare = shape(discharge, relief, "surface_rock=0", "boulders=0");
        [("surface_rock=1", "boulders=0"), ("surface_rock=0", "boulders=1")].map(|(rock, blocks)| {
            let with = shape(discharge, relief, rock, blocks);
            // Ganz unten im Bild beginnt das Festland, dort liegen Blöcke.
            let sea = with.chunks(4).zip(bare.chunks(4)).take((SIZE[0] * SIZE[1] * 4 / 5) as usize);
            sea.filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 8)).count()
        })
    };
    let on = "delta_relief=1";
    let (delta, plate, off) = (rock(9000.0, on), rock(500.0, on), rock(9000.0, "delta_relief=0"));
    println!("Bildpunkte mit Fels und Blöcken: Delta {delta:?}, vor dem Bach {plate:?}, abgeschaltet {off:?}");
    assert!(delta.iter().all(|n| *n < 5), "Fels und Blöcke auf dem Delta: {delta:?}");
    assert!(plate.iter().all(|n| *n > 50), "ohne Delta nur {plate:?}: Der Test sieht die Kante nicht");
    assert!(off.iter().all(|n| *n > 50), "`delta_relief=0` hält Fels und Blöcke weiter zurück: {off:?}");
}

/// Übernahme als Ausgleiten: Im ersten Bild zeigt das Gelände des neuen Renderers, was der alte
/// zeigte (Farbe, Normale, Tiefe), am Ende genau das, was er ohne Vorgänger zeigt.
#[test]
fn the_ground_glides_from_the_old_state_into_the_new() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let scene = stirred_scene;
    let sets = ["vegetation=0", "clouds=0", "water=0", "boulders=0", "surface_gust=0", "surface_keep=0"];
    let now = scene(1.0).buffer("heights").unwrap().f32s().unwrap();
    let views = |t: &mut Rig, dt: f32| {
        let camera = t.camera;
        [1.0, 2.0, 3.0].map(|view| {
            t.r.switches.set("debug_view", view).unwrap();
            t.r.render(&t.gpu, &camera, 0.0, dt, &t.off.view);
            t.off.read(&t.gpu)
        })
    };
    // Der alte Stand ist aus früheren Höhen gerechnet und zeigt den Unterschied als V.
    let mut t = small_rig(scene(0.0), &sets);
    let camera = t.camera;
    t.frame(&camera);
    t.r.set_heights(&now);
    let old = views(&mut t, 0.0);
    let dir = renderer::resources::shaders();
    let build = |t: &Rig| {
        Renderer::following(
            &t.gpu,
            scene(1.0),
            t.r.switches.clone(),
            &dir,
            Offscreen::FORMAT,
            SIZE,
            Some(t.r.carry()),
            &mut Default::default(),
        )
        .unwrap()
    };
    let mut alone = small_rig(scene(1.0), &sets);
    alone.frame(&camera);
    let expected = views(&mut alone, 0.0);
    let mut next = build(&t);
    next.set_heights(&now);
    next.continue_from(&t.r);
    drop(std::mem::replace(&mut t.r, next));
    let first = views(&mut t, 0.0);
    let half = {
        views(&mut t, 0.5 / 3.0);
        views(&mut t, 0.0)
    };
    let last = {
        views(&mut t, 1.0);
        views(&mut t, 1.0)
    };
    renderer::gpu::check_errors().unwrap();
    // Anteil der Bildpunkte, die sich merklich unterscheiden.
    let apart = |a: &[u8], b: &[u8]| {
        let (a, b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
        a.iter().zip(b).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 8)).count() as f32 / a.len() as f32
    };
    for (k, what) in ["Farbe", "Normale", "Tiefe"].iter().enumerate() {
        let [cut, start, end] =
            [apart(&old[k], &expected[k]), apart(&old[k], &first[k]), apart(&expected[k], &last[k])];
        let mid = [apart(&old[k], &half[k]), apart(&expected[k], &half[k])];
        println!("Ausgleiten, {what}: harter Schnitt {cut:.4}, erstes Bild {start:.4}, Mitte {mid:.3?}, Ende {end:.4}");
        assert!(k == 2 || (mid[0] > 0.0 && mid[0] < cut), "{what}: auf halbem Weg nichts dazwischen ({mid:?})");
        assert!(end < 0.001, "{what}: am Ende nicht der neue Stand ({end})");
        assert!(start < 0.01 && start < 0.2 * cut.max(0.01), "{what}: das erste Bild springt ({start} von {cut})");
    }
    assert!(apart(&old[1], &expected[1]) > 0.05, "der Test sieht keinen Unterschied der Stände");
}

/// Dasselbe für das Wasser: Muster, Schaum, Farbe und Brandung hängen an Feldern des Stands und
/// wechseln trotzdem nicht im Tauschbild. Ohne Strömungssimulation, die trägt sich selbst weiter.
#[test]
fn the_water_glides_from_the_old_state_into_the_new() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let sets = ["vegetation=0", "clouds=0", "air_mist=0", "boulders=0", "channel_res=512", "water_sim=0"];
    let frame = |t: &mut Rig, dt: f32| {
        let camera = t.camera;
        t.r.render(&t.gpu, &camera, 50.0, dt, &t.off.view);
        t.off.read(&t.gpu)
    };
    let wet = |t: &Rig| -> Vec<bool> {
        t.r.probe(&t.gpu).iter().map(|p| p[3] as u32 == renderer::passes::probe::FORWARD).collect()
    };
    let mut alone = small_rig(stirred_scene(4.0), &sets);
    frame(&mut alone, 0.0);
    let (expected, now) = (frame(&mut alone, 0.0), wet(&alone));
    let mut t = small_rig(stirred_scene(0.0), &sets);
    // Wie im Spiel teilen sich beide Stände den Texturvorrat.
    let pool = renderer::pool::Pool::default();
    let build = |t: &Rig, years: f32, carry| {
        let (switches, dir) = (t.r.switches.clone(), renderer::resources::shaders());
        let mut memory = Default::default();
        pool.scope(|| {
            let format = Offscreen::FORMAT;
            Renderer::following(&t.gpu, stirred_scene(years), switches, &dir, format, SIZE, carry, &mut memory)
        })
        .unwrap()
    };
    t.r = build(&t, 0.0, None);
    frame(&mut t, 0.0);
    let (old, before) = (frame(&mut t, 0.0), wet(&t));
    let mut next = build(&t, 4.0, Some(t.r.carry()));
    let camera = t.camera;
    while !next.advance(&t.gpu, &camera, 4.0) {}
    next.continue_from(&t.r);
    drop(std::mem::replace(&mut t.r, next));
    let first = frame(&mut t, 0.0);
    // Wie im Spiel: Die gezeigten Höhen ziehen auf die des neuen Stands nach.
    t.r.set_heights(&stirred_scene(4.0).buffer("heights").unwrap().f32s().unwrap());
    frame(&mut t, 1.0);
    frame(&mut t, 1.0);
    let last = frame(&mut t, 1.0);
    renderer::gpu::check_errors().unwrap();
    // Anteil der Wasserpixel beider Stände, die sich merklich unterscheiden.
    let both: Vec<usize> = (0..now.len()).filter(|&k| now[k] && before[k]).collect();
    let apart = |a: &[u8], b: &[u8]| {
        both.iter().filter(|&&k| (0..3).any(|c| a[4 * k + c].abs_diff(b[4 * k + c]) > 8)).count() as f32
            / both.len() as f32
    };
    let [cut, start, end] = [apart(&old, &expected), apart(&old, &first), apart(&expected, &last)];
    println!("Wasser, {} Pixel: harter Schnitt {cut:.4}, erstes Bild {start:.4}, Ende {end:.4}", both.len());
    assert!(both.len() > 1000 && cut > 0.02, "der Test sieht keinen Unterschied ({cut})");
    assert!(start < 0.2 * cut, "das erste Bild springt ({start} von {cut})");
    assert!(end < 0.01, "am Ende nicht der neue Stand ({end})");
}

/// Hebt sich der Boden zwischen zwei Ständen schneller, als neues Wasser aus ihm auftaucht (Schutt
/// am Fuß einer Kuppe aus dem Pinsel), steht es unterwegs nicht als Lappen über Land, das im alten
/// wie im neuen Stand trocken ist.
#[test]
fn rising_ground_stays_dry_beside_new_water() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    // Auf einer Hochfläche, die um 6 Einheiten wächst, entsteht ein kleiner See.
    let (middle, rise) = ([44.0f32, 34.0], 0.5);
    let world = |later: bool| {
        let mut scene = stirred_scene(0.0);
        let mut heights = scene.buffer("heights").unwrap().f32s().unwrap();
        let mut filled = scene.buffer("filled").unwrap().f32s().unwrap();
        let base = heights[34 * 64 + 44];
        for k in 0..64 * 64 {
            let d = ((k % 64) as f32 - middle[0]).hypot((k / 64) as f32 - middle[1]);
            let flat = 1.0 - ((d - 7.0) / 3.0).clamp(0.0, 1.0);
            heights[k] += (base - heights[k]) * flat + if later { rise * flat } else { 0.0 };
            filled[k] = filled[k].max(heights[k]);
            if later && d < 2.5 {
                heights[k] -= 0.05;
            }
        }
        for (name, v) in [("heights", heights), ("filled", filled)] {
            scene.buffers.get_mut(name).unwrap().bytes = bytemuck::cast_slice(&v).to_vec();
        }
        scene
    };
    let sets = ["vegetation=0", "clouds=0", "boulders=0", "channel_res=512", "water_sim=0"];
    let look = glam::camera::rh::view::look_at_mat4(Vec3::new(19.8, 60.0, 30.0), Vec3::new(19.8, 6.0, 4.0), Vec3::Y);
    let camera = Camera { world_from_camera: look.inverse(), ..Camera::from_scene(&world(false).manifest.camera) };
    let wet = |t: &mut Rig| -> Vec<bool> {
        t.r.render(&t.gpu, &camera, 50.0, 0.0, &t.off.view);
        t.r.probe(&t.gpu).iter().map(|p| p[3] as u32 == renderer::passes::probe::FORWARD).collect()
    };
    let mut alone = small_rig(world(true), &sets);
    let new = wet(&mut alone);
    let mut t = small_rig(world(false), &sets);
    let old = wet(&mut t);
    let mut next = Renderer::following(
        &t.gpu,
        world(true),
        t.r.switches.clone(),
        &renderer::resources::shaders(),
        Offscreen::FORMAT,
        SIZE,
        Some(t.r.carry()),
        &mut Default::default(),
    )
    .unwrap();
    next.continue_from(&t.r);
    drop(std::mem::replace(&mut t.r, next));
    let [from, to] = [false, true].map(|later| world(later).buffer("heights").unwrap().f32s().unwrap());
    let dry: Vec<usize> = (0..new.len()).filter(|&k| !old[k] && !new[k]).collect();
    let mut most = 0;
    // Wie im Spiel wächst der Boden mit der Anzeigezeit.
    for k in 0..=8 {
        let settle = k as f32 / 8.0;
        let shown: Vec<f32> = from.iter().zip(&to).map(|(a, b)| a + (b - a) * settle).collect();
        t.r.set_heights(&shown);
        t.r.settle_at = Some(settle);
        let now = wet(&mut t);
        let false_wet = dry.iter().filter(|&&k| now[k]).count();
        println!("Übergang {settle:.2}: {false_wet} von {} trockenen Punkten nass", dry.len());
        most = most.max(false_wet);
    }
    renderer::gpu::check_errors().unwrap();
    let lake = (0..new.len()).filter(|&k| new[k] && !old[k]).count();
    assert!(lake > 100, "der neue See fehlt ({lake})");
    assert!(most < lake / 10, "{most} trockene Punkte werden unterwegs nass, der See hat {lake}");
}

/// Senkt ein Strich Küste und Meeresgrund, steht darüber überall Meer: Weder das versiegende Wasser
/// der Sim noch der Rand einer Grube zieht den Spiegel unter Normalnull. Vor der Übernahme, beim
/// Ausgleiten danach und wenn der Strich in ein laufendes Ausgleiten fällt.
#[test]
fn land_a_stroke_lowers_below_the_sea_floods() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let world = stirred_scene(0.0).manifest.world;
    let (n, cell) = (world.n, world.cell);
    let shore = stirred_scene(0.0).buffer("heights").unwrap().f32s().unwrap();
    // Mitten auf der Küste: die Zelle mit Land im Norden und Meer im Süden, am nächsten der Mitte.
    let coast = (0..n * (n - 1)).filter(|&k| shore[k] > 0.0 && shore[k + n] <= 0.0);
    let middle = coast.min_by_key(|&k| (k % n).abs_diff(n / 2)).unwrap();
    // `stroke`: das Land nach dem Strich. Vorher läuft ein Fluss darüber ins Meer.
    let scene = |stroke: bool| {
        let mut scene = stirred_scene(0.0);
        let mut put = |name: &str, change: &dyn Fn(usize, f32) -> f32| {
            let v: Vec<f32> =
                (scene.buffer(name).unwrap().f32s().unwrap().iter().enumerate()).map(|(k, &v)| change(k, v)).collect();
            scene.buffers.get_mut(name).unwrap().bytes = bytemuck::cast_slice(&v).to_vec();
        };
        let lowered = |k: usize, h: f32| {
            let d = ((k % n) as f32 - (middle % n) as f32).hypot((k / n) as f32 - (middle / n) as f32);
            if stroke && d < 10.0 { h.min(0.0) - 0.05 * (1.0 - d / 10.0) - 0.02 } else { h }
        };
        put("heights", &lowered);
        put("filled", &lowered);
        let runs = |k: usize| !stroke && k % n == middle % n && (k / n).abs_diff(middle / n) < 10;
        put("sim_area", &|k, _| if runs(k) { (4000.0 + (k / n) as f32) * cell * cell } else { cell * cell });
        let next: Vec<i32> = (0..n * n).map(|k| if runs(k) { (k + n) as i32 } else { -1 }).collect();
        scene.buffers.get_mut("sim_receiver").unwrap().bytes = bytemuck::cast_slice(&next).to_vec();
        scene
    };
    let after = scene(true);
    let strike = |t: &mut Rig| {
        let [heights, filled] = ["heights", "filled"].map(|name| after.buffer(name).unwrap().f32s().unwrap());
        t.r.set_heights(&heights);
        t.r.set_water(50.0, &heights, &filled, &["sim_receiver", "sim_area"].map(|b| after.buffer(b).unwrap().clone()))
            .unwrap();
    };
    let follow = |t: &mut Rig, scene: scene::Scene| {
        let (switches, dir, carry) = (t.r.switches.clone(), renderer::resources::shaders(), Some(t.r.carry()));
        let memory = &mut Default::default();
        let mut next =
            Renderer::following(&t.gpu, scene, switches, &dir, Offscreen::FORMAT, SIZE, carry, memory).unwrap();
        next.continue_from(&t.r);
        t.r = next;
    };
    let place = world.grid_origin.iter().zip([middle % n, middle / n]).map(|(o, k)| o + k as f32 * cell);
    let [x, z] = *place.collect::<Vec<_>>() else { unreachable!() };
    let look = glam::camera::rh::view::look_at_mat4(Vec3::new(x, 40.0, z + 12.0), Vec3::new(x, 0.0, z), Vec3::Y);
    let camera = Camera { world_from_camera: look.inverse(), ..Camera::from_scene(&after.manifest.camera) };
    let tan = (0.5 * camera.fov_y).tan();
    let wide = SIZE[0] as usize;
    let check = |t: &mut Rig, time: f32, what: &str| {
        t.r.render(&t.gpu, &camera, time, 0.0, &t.off.view);
        let px = t.off.read(&t.gpu);
        show(&format!("flut-{what}.png"), &px);
        let foam = px.as_chunks::<4>().0.iter().filter(|p| p[..3].iter().all(|&c| c > 200)).count();
        let sea = t.r.frame_uniforms().grid[3];
        let (mut wet, mut bare) = (0, Vec::new());
        for (k, p) in t.r.probe(&t.gpu).iter().enumerate().filter(|(_, p)| p[2] > 0.0) {
            let [u, v] = [(k % wide) as f32 / SIZE[0] as f32, (k / wide) as f32 / SIZE[1] as f32];
            let side = tan * SIZE[0] as f32 / SIZE[1] as f32;
            let ray = Vec3::new((2.0 * u - 1.0) * side, (1.0 - 2.0 * v) * tan, -1.0);
            let place = camera.world_from_camera.transform_point3(ray * p[2]);
            // Nur unter dem Strich: Daneben hat die Testwelt Senken, die trocken unter dem Meer liegen.
            if (place.x - x).hypot(place.z - z) > 10.0 * cell {
                continue;
            }
            if p[3] as u32 == renderer::passes::probe::FORWARD {
                wet += 1;
            } else if place.y < sea - 0.1 {
                bare.push([k % wide, k / wide]);
            }
        }
        renderer::gpu::check_errors().unwrap();
        println!("{what}: {wet} Bildpunkte Wasser, {} trockener Meeresgrund, {foam} Schaum", bare.len());
        assert!(wet > 5_000, "{what}: der Test sieht das Meer nicht");
        assert!(bare.is_empty(), "{what}: trockener Meeresgrund, z. B. {:?}", &bare[..bare.len().min(8)]);
        foam
    };
    let sets = ["mood=tag", "vegetation=0", "clouds=0", "boulders=0", "channel_res=512"];
    let mut t = small_rig(scene(false), &sets);
    t.frame(&camera);
    strike(&mut t);
    // Gleich nach dem Strich und wenn der Fluss leer ist.
    check(&mut t, 50.0, "vor der Übernahme");
    let before = check(&mut t, 60.0, "leer gelaufen");
    follow(&mut t, scene(true));
    strike(&mut t);
    for settle in [0.0, 0.5, 0.9] {
        t.r.settle_at = Some(settle);
        let foam = check(&mut t, 60.0, &format!("Übernahme {settle}"));
        // Der Strand von vorher liegt unter Wasser, die Übernahme bringt seine Brandung nicht zurück.
        // Unterwegs kommt die der neuen Küste dazu, der überflutete Grund dazwischen schäumt nicht.
        let most = if settle > 0.0 { 3 * before } else { before + before / 2 };
        assert!(foam < most, "Übernahme {settle}: Brandung auf überflutetem Land, {foam} statt {before}");
    }
    let mut t = small_rig(scene(false), &sets);
    t.frame(&camera);
    follow(&mut t, scene(false));
    strike(&mut t);
    for settle in [0.0, 0.5, 0.9] {
        t.r.settle_at = Some(settle);
        check(&mut t, 60.0, &format!("Strich im Ausgleiten {settle}"));
    }
}

/// Zwei Striche kurz hintereinander: Der See des zweiten wächst um den des ersten herum. Das Wasser
/// eines Strichs kommt überall zugleich, also ist die Grenze dazwischen keine Welle: An ihr schäumt nichts.
#[test]
fn two_quick_strokes_leave_no_foam_where_they_meet() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let world = stirred_scene(0.0).manifest.world;
    let (n, cell) = (world.n, world.cell);
    // Eine Mulde, die sich mit jedem Strich fünf Zellen weiter füllt: Höhe und Spiegel nach `strokes`.
    let state = |strokes: usize| -> [Vec<f32>; 2] {
        let away = |k: usize| ((k % n).abs_diff(n / 2) as f32).hypot((k / n).abs_diff(n / 2) as f32);
        let dug = |k: usize| if away(k) < 1.0 { 0.01 * strokes as f32 } else { 0.0 };
        let heights: Vec<f32> = (0..n * n).map(|k| 1.0 + 0.02 * away(k) - dug(k)).collect();
        let filled = heights.iter().map(|h| h.max(1.0 + 0.1 * strokes as f32)).collect();
        [heights, filled]
    };
    let scene = || {
        let mut scene = stirred_scene(0.0);
        let mut put = |name: &str, bytes: &[u8]| scene.buffers.get_mut(name).unwrap().bytes = bytes.to_vec();
        let [heights, filled] = state(0);
        put("heights", bytemuck::cast_slice(&heights));
        put("filled", bytemuck::cast_slice(&filled));
        put("sim_receiver", bytemuck::cast_slice(&vec![-1i32; n * n]));
        put("sim_area", bytemuck::cast_slice(&vec![cell * cell; n * n]));
        scene
    };
    let [x, z] = [0, 1].map(|c| world.grid_origin[c] + (n / 2) as f32 * cell);
    let look = glam::camera::rh::view::look_at_mat4(Vec3::new(x, 55.0, z + 12.0), Vec3::new(x, 12.0, z), Vec3::Y);
    let camera = Camera { world_from_camera: look.inverse(), ..Camera::from_scene(&scene().manifest.camera) };
    // Schaum eine halbe Sekunde nach dem zweiten Strich, der `gap` Sekunden nach dem ersten endete.
    let foam = |gap: f32| {
        let mut t = small_rig(scene(), &["mood=tag", "vegetation=0", "clouds=0", "boulders=0", "channel_res=512"]);
        t.frame(&camera);
        let fields = ["sim_receiver", "sim_area"].map(|b| t.r.scene().buffer(b).unwrap().clone());
        for (strokes, time) in [(1, 50.0 - gap), (2, 50.0)] {
            let [heights, filled] = state(strokes);
            t.r.set_heights(&heights);
            t.r.set_water(time, &heights, &filled, &fields).unwrap();
        }
        t.r.render(&t.gpu, &camera, 50.5, 0.0, &t.off.view);
        let px = t.off.read(&t.gpu);
        renderer::gpu::check_errors().unwrap();
        show(&format!("zwei-striche-{gap}.png"), &px);
        // Beide Seen füllen hier rechnerisch rund 9.400 Bildpunkte, der des ersten Strichs mit dem Fluss der
        // Testwelt nur 4.200.
        let wet = t.r.probe(&t.gpu).iter().filter(|p| p[3] as u32 == renderer::passes::probe::FORWARD).count();
        println!("Pause {gap}: {wet} Bildpunkte Wasser");
        assert!(wet > 6_000, "Pause {gap}: die beiden Seen fehlen, {wet} Bildpunkte Wasser");
        px.as_chunks::<4>().0.iter().filter(|p| p[..3].iter().all(|&c| c > 200)).count()
    };
    let [quick, slow] = [foam(0.35), foam(0.8)];
    println!("Schaum: {quick} nach schnellen Strichen, {slow} nach langsamen");
    assert!(quick < slow + 30, "Schaum zwischen zwei Strichen: {quick} statt {slow}");
    // Die Grenze zwischen beiden Seen ist rechnerisch rund 270 Bildpunkte lang.
    assert!(quick.max(slow) < 200, "Schaum auf stillem Wasser: {quick} und {slow}");
}

/// Blöcke stehen auf dem verschobenen Gelände: Hebt `V` die ganze Welt und die Kamera mit
/// ihr, decken sie dieselben Bildpunkte. In der Albedo, ohne Licht. Braucht die echte Welt, am
/// kleinen Raster liegt keiner.
#[ignore = "braucht RR_TEST_EXPORT"]
#[test]
fn boulders_ride_on_the_lift() {
    let sets = ["vegetation=0", "clouds=0", "water=0", "taa=0", "render_scale=1", "debug_view=1", "bloom=0"];
    let mut t = export_rig(&sets).expect("RR_TEST_EXPORT=<ordner>");
    let scale = t.r.scene().manifest.world.height_scale;
    let sim = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    let camera = t.camera;
    t.frame(&camera);
    let mut covered = |v: f32, eye: f32| -> Vec<bool> {
        let mut camera = camera;
        camera.world_from_camera.w_axis.y += eye;
        t.r.set_heights(&sim.iter().map(|h| h + v / scale).collect::<Vec<_>>());
        let mut shot = |on: f32| {
            t.r.switches.set("boulders", on).unwrap();
            t.frame(&camera);
            t.frame(&camera)
        };
        let (with, without) = (shot(1.0), shot(0.0));
        let apart = |(a, b): (&[u8; 4], &[u8; 4])| (0..3).any(|c| a[c].abs_diff(b[c]) > 3);
        with.as_chunks::<4>().0.iter().zip(without.as_chunks::<4>().0).map(apart).collect()
    };
    let (rest, raised, left) = (covered(0.0, 0.0), covered(0.8, 0.8), covered(0.0, 0.8));
    let count = |a: &[bool]| a.iter().filter(|p| **p).count();
    let shared = |a: &[bool], b: &[bool]| {
        a.iter().zip(b).filter(|(a, b)| **a && **b).count() as f32 / count(a).max(count(b)).max(1) as f32
    };
    println!("Blöcke auf {} Bildpunkten, mit V deckungsgleich {:.2}", count(&rest), shared(&rest, &raised));
    // Aus dem Tal und von weit oben sind es nur wenige Bildpunkte, aus der Nähe einige hundert.
    assert!(count(&rest) >= 10, "keine Blöcke im Bild");
    assert!(shared(&rest, &raised) > 0.8, "Blöcke folgen V nicht: {}", shared(&rest, &raised));
    assert!(
        count(&rest) < 100 || shared(&rest, &left) < 0.5,
        "die Kamerahöhe allein ändert nichts, der Test sieht V nicht"
    );
}

/// Echter Export aus `RR_TEST_EXPORT` mit den Vorgaben und `sets`.
fn export_rig(sets: &[&str]) -> Option<Rig> {
    Some(folder_rig(std::env::var_os("RR_TEST_EXPORT")?, sets))
}

fn folder_rig(dir: impl AsRef<std::path::Path>, sets: &[&str]) -> Rig {
    let scene = scene::Scene::load(dir.as_ref()).unwrap();
    let camera = Camera::from_scene(&scene.manifest.camera);
    let gpu = device();
    let dir = renderer::resources::shaders();
    let mut switches = renderer::default_switches();
    for s in sets {
        switches.set_from_arg(s).unwrap();
    }
    let r = Renderer::new(&gpu, scene, switches, &dir, Offscreen::FORMAT, SIZE).unwrap();
    let off = Offscreen::new(&gpu.device, SIZE);
    Rig { gpu, r, off, camera }
}

/// Strömungssimulation: Ruhe bleibt Ruhe (Meer ohne Dünung über unebenem Grund),
/// der Fluss läuft im Mittel wie das analytische Feld, nichts läuft davon.
#[test]
fn simulated_water_is_balanced_and_flows_downstream() {
    let sets = ["height_res=512", "channel_res=512", "water_swell=0", "water_sim_budget=0", "water_sim_warmup=6"];
    let Some(mut t) = rig("stroemung", &sets) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let sim = simulated_flow(&t, 512);
    let still = read_f32(&t.gpu, &t.r.fields().get("coast").unwrap().texture, 0, 2);
    let level = read_f32(&t.gpu, &t.r.fields().get("water_level").unwrap().texture, 0, 2); // Meer der Synth-Szene: 0
    let flow = read_half(&t.gpu, &t.r.fields().get("flow_velocity").unwrap().texture);
    let (res, n) = (512usize, 64usize);
    let (mut sea, mut agree, mut river) = (0, 0.0f64, 0.0f64);
    for (k, c) in sim.iter().enumerate().filter(|(_, c)| c[3] >= 1.0) {
        assert!(c.iter().all(|v| v.is_finite()) && c[0].hypot(c[1]) < 1.7 && c[2].abs() < 0.45, "Texel {k}: {c:?}");
        let (x, z) = (k % res, k / res);
        let off = still[2 * (z * n / res * n + x * n / res)];
        let f = flow[(z / 2) * (res / 2) + x / 2];
        // Fern der Mündung (der Fluss läuft bei |x| < 12 ins Meer).
        let far = (x as f32 / res as f32 - 0.5).abs() * 100.0 > 25.0;
        if off > 0.8 && far && level[2 * k].abs() < 0.005 {
            sea += 1;
            assert!(c[2].abs() < 0.01 && c[0].hypot(c[1]) < 0.05, "Meer bei Abstand {off}: {c:?}");
        }
        if off < -1.0 && f[0].hypot(f[1]) > 0.05 {
            agree += (c[0] * f[0] + c[1] * f[1]) as f64;
            river += (f[0] * f[0] + f[1] * f[1]) as f64;
        }
    }
    println!("Meer {sea} Texel; Strömung entlang des analytischen Felds: {:.2}", agree / river);
    assert!(sea > 50 && river > 0.0 && (0.4..1.8).contains(&(agree / river)), "{sea} {agree} {river}");
}

/// Kein Bild rechnet Arbeit im Verhältnis zur Lücke davor: nicht das erste, nicht das nach
/// einem Hänger, nicht das nach einem Schalterwechsel. Der Zustand bleibt über den Hänger,
/// danach läuft die Simulation weiter.
#[test]
fn a_time_jump_does_not_flood_the_simulation() {
    // Die Testbilder sind klein: ohne die Grenze der Reichweite läuft alles im Bild.
    let sets = ["height_res=512", "channel_res=512", "water_sim_px=0"];
    let Some(mut t) = rig("zeitsprung", &sets) else { return };
    time_jump(&mut t);
    // Dasselbe an der echten Welt.
    let Some(mut t) = export_rig(&["water_sim_px=0"]) else { return };
    time_jump(&mut t);
}

fn time_jump(t: &mut Rig) {
    let camera = t.camera;
    let budget = t.r.switches.get("water_sim_budget") as u32;
    let frame = |t: &mut Rig, time: f32, dt: f32| {
        t.r.render(&t.gpu, &camera, time, dt, &t.off.view);
        t.gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        renderer::gpu::check_errors().unwrap();
        let work = t.r.water_sim_work();
        assert!(work.steps * work.tiles <= budget.max(work.tiles), "{work:?}");
        work
    };
    let flow = |t: &Rig| simulated_flow(t, t.r.fields().get("water_level").unwrap().texture.width() as usize);
    // Das erste Bild belegt alle Kacheln und rechnet keinen Schritt.
    let first = frame(t, 100.0, 1.0 / 60.0);
    assert!(first.tiles > 0 && first.steps == 0, "{first:?}");
    let mut now = 100.0;
    for _ in 0..60 {
        now += 1.0 / 60.0;
        assert!(frame(t, now, 1.0 / 60.0).steps > 0);
    }
    let before = flow(t);
    // Fünf Sekunden Hänger: Arbeit wie sonst, und das Wasser steht noch, wo es war.
    now += 5.0;
    let jump = frame(t, now, 5.0);
    assert!(jump.steps > 0 && jump.steps <= 18, "{jump:?}");
    let after = flow(t);
    let wet = before.iter().zip(&after).filter(|(b, _)| b[3] >= 1.0);
    let (moved, count) =
        wet.fold((0.0f64, 0u32), |(sum, n), (b, a)| (sum + (a[0] - b[0]).hypot(a[1] - b[1]) as f64, n + 1));
    println!("nach dem Hänger im Mittel {:.4} Welt/s anders ({count} Texel)", moved / count as f64);
    assert!(count > 0 && moved / (count as f64) < 0.05, "{moved} auf {count}");
    // Danach im Takt weiter, ohne nachzuholen.
    let mut steps = 0;
    for _ in 0..30 {
        now += 1.0 / 60.0;
        steps += frame(t, now, 1.0 / 60.0).steps;
    }
    assert!((30..=108).contains(&steps), "{steps} Schritte in einer halben Sekunde");
    // Ein Schalter, der neu belegt, kostet auch nur ein Bild ohne Schritte.
    t.r.switches.set("water_foam_life", 3.0).unwrap();
    assert_eq!(frame(t, now, 1.0 / 60.0).steps, 0);
}

/// Dieselbe Synth-Welt noch einmal, auf demselben Gerät mit denselben Schaltern.
fn rebuilt(t: &Rig, name: &str) -> Renderer {
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-{name}-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let scene = scene::Scene::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (switches, shaders) = (t.r.switches.clone(), renderer::resources::shaders());
    Renderer::new(&t.gpu, scene, switches, &shaders, Offscreen::FORMAT, SIZE).unwrap()
}

/// Das Bild der Übernahme zeigt das Wasser des Vorgängers, wie es zuletzt war, und rechnet keinen
/// Schritt; das nächste holt die Zeit nach. Ohne Deckel (Standbild, Film) rechnet schon das erste.
#[test]
fn the_swap_frame_shows_the_old_water_without_a_step() {
    let sets = ["height_res=512", "channel_res=512", "water_sim_px=0", "clouds=0", "air_mist=0"];
    let Some(mut t) = rig("tauschbild", &sets) else { return };
    let camera = t.camera;
    let frame = |t: &mut Rig, k: u32| {
        t.r.render(&t.gpu, &camera, 100.0 + k as f32 / 60.0, 1.0 / 60.0, &t.off.view);
        renderer::gpu::check_errors().unwrap();
        (t.r.water_sim_work(), simulated_flow(t, 512))
    };
    // Anteil der Texel mit Wasser, deren Spiegel sich geändert hat. Das Tempo taugt dafür nicht: In
    // Zellen unter 0,006 Tiefe rechnet die Übernahme es noch einmal klein (`speed_of`).
    let changed = |a: &[[f32; 4]], b: &[[f32; 4]]| {
        let wet: Vec<_> = a.iter().zip(b).filter(|(a, _)| a[3] >= 1.0).collect();
        wet.iter().filter(|(a, b)| a[2] != b[2]).count() as f64 / wet.len() as f64
    };
    for k in 0..239 {
        frame(&mut t, k);
    }
    let (_, before) = frame(&mut t, 239);
    let (work, last) = frame(&mut t, 240);
    assert_eq!(work.steps, 3, "{work:?}");
    let (mut next, mut film) = (rebuilt(&t, "tauschbild"), rebuilt(&t, "tauschbild"));
    film.switches.set("water_sim_budget", 0.0).unwrap();
    next.continue_from(&t.r);
    film.continue_from(&t.r);

    t.r = next;
    let (swap, shown) = frame(&mut t, 241);
    let (usual, at_swap) = (changed(&before, &last), changed(&last, &shown));
    println!("Spiegel geändert: {:.1} % je Bild, {:.1} % im Tausch-Bild", usual * 100.0, at_swap * 100.0);
    assert!(swap.steps == 0 && swap.tiles > 0, "{swap:?}");
    assert!(at_swap < 0.25 * usual, "{at_swap} gegen {usual} von Bild zu Bild");
    let (caught_up, _) = frame(&mut t, 242);
    assert_eq!(caught_up.steps, 6, "{caught_up:?}");

    t.r = film;
    let (work, _) = frame(&mut t, 241);
    assert_eq!(work.steps, 3, "ohne Deckel {work:?}");
}

/// Der Nachfolger führt das Wasser weiter: Sein erstes Bild gleicht dem nächsten des
/// Vorgängers in Strömung und Aussehen, bis auf das eine Bild, in dem das Wasser steht. Ohne
/// Übernahme begänne es beim analytischen Feld.
#[test]
fn a_successor_continues_the_water() {
    let sets = ["height_res=512", "channel_res=512", "water_sim_px=0", "clouds=0", "air_mist=0"];
    let Some(mut t) = rig("warmstart", &sets) else { return };
    let camera = t.camera;
    let frame = |t: &mut Rig, time: f32| {
        t.r.render(&t.gpu, &camera, time, 1.0 / 60.0, &t.off.view);
        let px = t.off.read(&t.gpu);
        renderer::gpu::check_errors().unwrap();
        (px, simulated_flow(t, 512))
    };
    let mut now = 100.0;
    for _ in 0..240 {
        frame(&mut t, now);
        now += 1.0 / 60.0;
    }
    let (mut warm, cold) = (rebuilt(&t, "warm"), rebuilt(&t, "warm"));
    warm.continue_from(&t.r);
    let expected = frame(&mut t, now);
    let mut apart = |next: Renderer| {
        t.r = next;
        let (px, flow) = frame(&mut t, now);
        // In Blöcken gemittelt und erst ab einer Sechstelstufe je Wert: das Rauschmuster hängt
        // an der Bildnummer.
        let mut blocks = vec![[0i32; 2]; (SIZE[0].div_ceil(8) * SIZE[1].div_ceil(8)) as usize];
        for (k, (a, b)) in px.iter().zip(&expected.0).enumerate() {
            let (x, y) = (k as u32 / 4 % SIZE[0], k as u32 / 4 / SIZE[0]);
            let block = &mut blocks[(y / 8 * SIZE[0].div_ceil(8) + x / 8) as usize];
            *block = [block[0] + *a as i32, block[1] + *b as i32];
        }
        let image: i32 = blocks.iter().map(|[a, b]| ((a - b).abs() - 32).max(0)).sum();
        let wet = flow.iter().zip(&expected.1).filter(|(_, b)| b[3] >= 1.0);
        let water: f64 = wet.map(|(a, b)| ((a[0] - b[0]).hypot(a[1] - b[1]) + (a[2] - b[2]).abs()) as f64).sum();
        (image as f64, water)
    };
    let (warm, cold) = (apart(warm), apart(cold));
    println!("Bild und Strömung daneben: {warm:?} mit Übernahme, {cold:?} ohne");
    assert!(warm.0 < 0.2 * cold.0 && warm.1 < 0.2 * cold.1, "{warm:?} gegen {cold:?}");
}

/// `sim_flow` aus dem Kachelatlas über das Raster der ganzen Welt, `res`².
fn simulated_flow(t: &Rig, res: usize) -> Vec<[f32; 4]> {
    use renderer::passes::water::sim::{ATLAS_COLUMNS, ATLAS_EDGE};
    let atlas = read_half(&t.gpu, &t.r.fields().get("sim_flow").unwrap().texture);
    let (columns, edge) = (ATLAS_COLUMNS as usize, ATLAS_EDGE as usize);
    let tiles: Vec<scene::channel::SimTile> = t.r.fields().list("sim_tiles");
    let mut out = vec![[0.0; 4]; res * res];
    for (k, tile) in tiles.iter().enumerate() {
        let from = ((k / columns) * edge + 1) * columns * edge + (k % columns) * edge + 1;
        for j in 0..scene::channel::SIM_TILE {
            let to =
                (tile.z as usize * scene::channel::SIM_TILE + j) * res + tile.x as usize * scene::channel::SIM_TILE;
            let row = from + j * columns * edge;
            out[to..to + scene::channel::SIM_TILE].copy_from_slice(&atlas[row..row + scene::channel::SIM_TILE]);
        }
    }
    out
}

/// Stufe `mip` einer Textur, `texel` Bytes je Texel, ohne die Auffüllung der Zeilen.
fn read_bytes(gpu: &Gpu, t: &wgpu::Texture, mip: u32, texel: u32) -> Vec<u8> {
    let [width, height] = [t.width(), t.height()].map(|s| (s >> mip).max(1));
    let row = (width * texel).next_multiple_of(256);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { mip_level: mip, ..t.as_image_copy() },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
        },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    gpu.queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = buffer.get_mapped_range(..).unwrap();
    data.chunks_exact(row as usize).flat_map(|r| &r[..(width * texel) as usize]).copied().collect()
}

/// Alle Kanäle einer Rgba16Unorm-Textur, Stufe 0, je 0…1.
fn read_unorm16(gpu: &Gpu, t: &wgpu::Texture) -> Vec<f32> {
    let values: Vec<u16> = bytemuck::pod_collect_to_vec(&read_bytes(gpu, t, 0, 8));
    values.into_iter().map(|v| v as f32 / 65535.0).collect()
}

fn read_half(gpu: &Gpu, t: &wgpu::Texture) -> Vec<[f32; 4]> {
    let texels: Vec<[u16; 4]> = bytemuck::pod_collect_to_vec(&read_bytes(gpu, t, 0, 8));
    texels.into_iter().map(|c| c.map(scene::floodplain::read::from_half)).collect()
}

fn read_f32(gpu: &Gpu, t: &wgpu::Texture, mip: u32, comps: u32) -> Vec<f32> {
    bytemuck::pod_collect_to_vec(&read_bytes(gpu, t, mip, comps * 4))
}

/// Ein Schalter der Höhe wirkt bei laufender Ansicht im nächsten Bild, bitgleich mit einem frischen Aufbau.
#[test]
fn a_height_switch_applies_to_the_next_frame() {
    let read = |t: &Rig| read_f32(&t.gpu, &t.r.fields().get("height").unwrap().texture, 0, 1);
    let Some(mut fresh) = rig("hoehenschalter-frisch", &["surface_synth=0.5"]) else { return };
    let camera = fresh.camera;
    fresh.frame(&camera);
    let mut t = rig("hoehenschalter", &[]).unwrap();
    t.frame(&camera);
    let (before, want) = (read(&t), read(&fresh));
    t.r.switches.set("surface_synth", 0.5).unwrap();
    t.frame(&camera);
    assert!(before != want && read(&t) == want, "die Höhe folgt dem Schalter nicht");
}

/// Der Bau rechnet die Höhe und `advance` Karten und Fels in Scheiben bitgleich mit einem Bild am Stück,
/// und das erste Bild rechnet sie dann nicht noch einmal. Mit `RR_TEST_EXPORT` auch an der
/// echten Welt.
#[test]
fn advancing_in_slices_equals_the_first_frame() {
    let fields = ["height", "terrain_maps", "surface_top", "relief_albedo", "relief_weights"];
    let read = |t: &Rig| {
        fields.map(|name| {
            let texels = read_f32(&t.gpu, &t.r.fields().get(name).unwrap().texture, 0, 1);
            texels.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        })
    };
    for (export, budget) in [(false, 0.05), (true, 6.0)] {
        let new = |name| if export { export_rig(&[]) } else { rig(name, &[]) };
        let Some(mut whole) = new("vorab-ganz") else { continue };
        let camera = whole.camera;
        whole.frame(&camera);
        let built = |r: &mut Renderer| {
            let (_, events) = r.trace.take();
            ["Höhe fertig", "Relief"].map(|name| events.iter().any(|e| e.contains(name)))
        };
        assert_eq!(built(&mut whole.r), [false, true], "die Höhe steht seit dem Bau");
        whole.r.mark_fields_dirty();
        whole.frame(&camera);
        assert_eq!(built(&mut whole.r), [true; 2], "das Bild am Stück rechnet beides");
        let Some(mut t) = new("vorab") else { continue };
        // Wie bei der Übernahme im Spiel: der alte Stand lebt, der neue rechnet voraus.
        let scene = match std::env::var_os("RR_TEST_EXPORT").filter(|_| export) {
            Some(dir) => scene::Scene::load(std::path::Path::new(&dir)).unwrap(),
            None => synth("vorab"),
        };
        let (switches, shaders, slices) =
            (t.r.switches.clone(), renderer::resources::shaders(), std::cell::Cell::new(0));
        let next = || {
            slices.set(slices.get() + 1);
            Ok(Some(budget))
        };
        let (format, memory) = (Offscreen::FORMAT, &mut Default::default());
        let timer = renderer::timer::GpuTimer::new(&t.gpu.device, &t.gpu.queue);
        let timer = timer.as_ref();
        t.r = Renderer::in_turns(&t.gpu, scene, switches, &shaders, format, SIZE, None, memory, &next, timer).unwrap();
        let mut calls = 0;
        loop {
            let done = t.r.advance(&t.gpu, &camera, budget);
            t.gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            calls += 1;
            if done {
                break;
            }
            assert!(calls < 5000, "wird nicht fertig");
        }
        assert!(slices.get() > 5, "Höhe in {} Scheiben", slices.get());
        let ahead = read(&t);
        t.frame(&camera);
        let (first, want) = (read(&t), read(&whole));
        for (k, name) in fields.iter().enumerate() {
            let wrong = |a: &[u32]| a.iter().zip(&want[k]).filter(|(x, y)| x != y).count();
            assert_eq!((wrong(&ahead[k]), wrong(&first[k])), (0, 0), "{name}");
        }
        assert_eq!(built(&mut t.r), [false; 2], "das erste Bild rechnet noch einmal");
    }
}

/// Auf einer langsamen GPU spart schon der erste Stand an Dunst und Tonwerten, nicht erst der nach einer Übernahme: Sonst
/// wechselte das ruhende Bild beim ersten Tausch sein Aussehen. Ohne Pflanzen und Blöcke, sie zeichnen nicht bitgleich.
#[test]
fn a_slow_gpu_saves_from_the_first_state_on() {
    let picture = |slow: bool| {
        let mut t = rig("langsam", &["vegetation=0", "boulders=0"])?;
        let timer = renderer::timer::GpuTimer::new(&t.gpu.device, &t.gpu.queue).expect("GPU ohne Zeitstempel");
        if slow {
            timer.pretend_slow();
        }
        t.r.timer = Some(timer);
        let camera = t.camera;
        Some(t.frame(&camera))
    };
    let Some(fast) = picture(false) else { return };
    assert!(picture(false).unwrap() == fast, "das Bild ist nicht wiederholbar");
    assert!(picture(true).unwrap() != fast, "der erste Stand spart nicht");
}

/// Das erste Bild in Stücken (`first_frame`) und die Felder auf einem eigenen Faden (`fields_aside`) lassen jedes Bild
/// danach bitgleich. Ohne Pflanzen und Blöcke, sie zeichnen bei gleicher Tiefe in wechselnder Reihenfolge
/// (`assert_same`), und ohne Bloom, wie jeder `rig`. Danach gilt nichts mehr als vorausgerechnet: Wer die Felder neu
/// verlangt (`rr bench`), bekommt auch den Bewuchs neu.
#[test]
fn a_world_computed_aside_draws_the_same_pictures() {
    let new = || rig("nebenher", &["taa=1", "render_scale=0.67", "vegetation=0", "boulders=0"]);
    let (Some(mut whole), Some(mut parts), Some(mut fields)) = (new(), new(), new()) else { return };
    let camera = whole.camera;
    parts.r.first_frame(&parts.gpu, &camera);
    fields.r.fields_aside(&fields.gpu, || camera);
    for k in 0..4 {
        let want = whole.frame(&camera);
        assert!(fields.frame(&camera) == want, "`fields_aside`, Bild {k}");
        assert!(k == 0 || parts.frame(&camera) == want, "`first_frame`, Bild {k}");
    }
    for (what, t) in [("fields_aside", &mut fields), ("first_frame", &mut parts)] {
        t.r.mark_fields_dirty();
        t.frame(&camera);
        let events = t.r.trace.take().1;
        assert!(events.iter().any(|e| e == "Pflanzen gesetzt"), "nach `{what}`: {events:?}");
    }
}

/// Bewegt sich die Kamera, während ein eigener Faden die Felder rechnet, liegen die Relief-Fenster dort, wo das erste
/// Bild sie braucht.
#[test]
fn a_moving_camera_finds_its_rock_ready() {
    let Some(mut t) = rig("fahrt", &["vegetation=0", "clouds=0"]) else { return };
    let near = |x: f32| Camera {
        world_from_camera: glam::camera::rh::view::look_at_mat4(
            Vec3::new(x, 14.0, 10.0),
            Vec3::new(x, 2.0, 0.0),
            Vec3::Y,
        )
        .inverse(),
        ..t.camera
    };
    let (from, to, asked) = (near(-30.0), near(30.0), std::cell::Cell::new(0));
    t.r.fields_aside(&t.gpu, || if asked.replace(asked.get() + 1) < 2 { from } else { to });
    t.frame(&to);
    let events = t.r.trace.take().1;
    assert!(asked.get() > 2 && !t.r.catching_up(), "nach {} Scheiben rechnet der Fels noch nach", asked.get());
    assert!(!events.iter().any(|e| e.contains("Relief")), "{events:?}");
    // Gegenprobe: Hier braucht es Fenster.
    t.frame(&from);
    let events = t.r.trace.take().1;
    assert!(events.iter().any(|e| e.contains("Relief")), "an keinem Ort liegen Fenster: {events:?}");
}

/// Die Fenster um die Kamera entstehen erst, wenn sie nah genug kommt. Danach steht dasselbe Bild da, als wäre sie von
/// Anfang an dort gewesen: auch das, was die alten Fenster schon gebacken hatten.
#[test]
fn a_closer_camera_gets_the_missing_windows() {
    let new = || rig("naeher", &["vegetation=0", "boulders=0", "clouds=0", "relief_res=512"]);
    let (Some(mut t), Some(mut want)) = (new(), new()) else { return };
    let from = |y: f32| Camera {
        world_from_camera: glam::camera::rh::view::look_at_mat4(Vec3::new(0.0, y, 10.0), Vec3::Y * 2.0, Vec3::Y)
            .inverse(),
        ..t.camera
    };
    let views = [300.0, 40.0, 20.0, 8.0].map(from);
    t.frame(&views[0]);
    let frames = views[1..].iter().map(|view| t.rest(view)).max().unwrap();
    assert!(frames > 3, "nirgends kommen Fenster dazu");
    let near = views.last().unwrap();
    assert!(t.frame(near) == want.frame(near), "nach dem Wachsen steht ein anderes Bild");
}

/// Backt ein Nachfolger seine Fenster erst nach dem Tausch (`windows_later`), sieht man es nicht: Beim Tausch steht noch
/// der Fels des Vorgängers da, und bis der eigene zu sehen ist, sind sie fertig.
#[test]
fn windows_baked_after_the_takeover_stay_unseen() {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    let run = |later: bool| {
        let mut t = small_rig(raised("fenster", 0.0), &["vegetation=0", "clouds=0", "water_sim=0", "relief_res=512"]);
        let camera = t.camera;
        t.rest(&camera);
        let (switches, carry) = (t.r.switches.clone(), Some(t.r.carry()));
        let (dir, memory) = (renderer::resources::shaders(), &mut Default::default());
        let next = raised("fenster", 0.3);
        let next = Renderer::following(&t.gpu, next, switches, &dir, Offscreen::FORMAT, SIZE, carry, memory);
        let mut next = next.unwrap();
        next.windows_later(later);
        while !next.advance(&t.gpu, &camera, 4.0) {}
        next.continue_from(&t.r);
        t.r = next;
        t.r.settle_at = Some(0.0);
        let first = t.frame(&camera);
        assert_eq!(t.r.catching_up(), later, "fehlen nach dem Tausch Fenster?");
        (0..20).for_each(|_| drop(t.frame(&camera)));
        assert!(!t.r.catching_up());
        t.r.settle_at = Some(1.0);
        [first, t.frame(&camera), t.frame(&camera)]
    };
    for (k, (ahead, later)) in run(false).iter().zip(&run(true)).enumerate() {
        assert_same(ahead, later, ["beim Tausch", "danach", "ohne Vorgänger"][k]);
    }
}

/// Den Speicher, den `advance` nullt, nullt wgpu im ersten Bild nicht noch einmal. Der Test legt an
/// wgpu vorbei Werte hinein und liest sie über wgpu: Sie überleben nur, wo der Speicher schon als
/// belegt gilt. Ohne `advance` löscht wgpu sie, das prüft der erste Durchgang. Der dritte nullt in
/// mehreren Scheiben, wie auf einer großen Welt. Im letzten geht die Strömung dabei an und aus, wie wenn
/// jemand den Zeitraffer anhält und weiterlaufen lässt: Nur ihre Zellen dürfen dann fehlen.
#[cfg(target_os = "macos")]
#[test]
fn memory_cleared_ahead_is_not_cleared_again() {
    use renderer::fresh::Fresh;
    let mut calls = Vec::new();
    for (budget, flip) in [(None, false), (Some(1e3), false), (Some(1.0), false), (Some(1.0), true)] {
        let Some(mut t) = rig("speicher", &["height_res=512", "channel_res=512"]) else { return };
        let (camera, ahead) = (t.camera, budget.is_some());
        let sim = |r: &mut Renderer, on: bool| r.switches.set("water_sim", on.into()).unwrap();
        let mut step = |k: &u32, ms| {
            sim(&mut t.r, !flip || k.is_multiple_of(2));
            t.r.advance(&t.gpu, &camera, ms)
        };
        calls.push(budget.map_or(0, |ms| (1..).find(|k| step(k, ms)).unwrap()));
        sim(&mut t.r, false);
        let always = t.r.fresh();
        sim(&mut t.r, true);
        let fresh = t.r.fresh();
        assert!(fresh.starts_with(&always) && always.len() < fresh.len(), "Zellen der Strömung hinten");
        let fresh = if flip { always } else { fresh };
        let textures = fresh.iter().filter(|f| matches!(f, Fresh::Texture(_))).count();
        assert_eq!((textures, fresh.len()), (3, if flip { 8 } else { 11 }), "Atlanten und alles zusammen");
        for (k, memory) in fresh.iter().enumerate() {
            let kept = match memory {
                Fresh::Buffer(b) => buffer_keeps(&t.gpu, b),
                Fresh::Texture(v) => {
                    let other = behind_wgpu::texture(&t.gpu, v.texture());
                    // Außerhalb der Kacheln muss null stehen, auch in A. Über den zweiten Griff gelesen,
                    // sonst nullte wgpu hier und merkte es sich.
                    let empty = read_half(&t.gpu, &other).iter().all(|c| *c == [0.0; 4]);
                    assert!(empty || !ahead, "Atlas {k} ist nicht null");
                    texture_keeps(&t.gpu, v.texture(), &other)
                }
            };
            assert_eq!(kept, ahead, "Stück {k}, Budget {budget:?}");
        }
        renderer::gpu::check_errors().unwrap();
    }
    println!("Aufrufe von `advance`: {calls:?}");
}

/// Zweite Griffe auf denselben Metal-Speicher: Was über sie hineinkommt, weiß wgpu vom ersten nicht.
#[cfg(target_os = "macos")]
mod behind_wgpu {
    use objc2::Message;
    use wgpu::hal::{api::Metal, metal};

    pub fn buffer(gpu: &super::Gpu, b: &wgpu::Buffer) -> wgpu::Buffer {
        let usage = wgpu::BufferUsages::COPY_DST;
        let desc = wgpu::BufferDescriptor { label: None, size: b.size(), usage, mapped_at_creation: false };
        // SAFETY: derselbe Speicher auf demselben Gerät, gleich groß; er lebt so lange wie der Griff.
        unsafe {
            let raw = b.as_hal::<Metal>().unwrap().raw_handle().retain();
            gpu.device.create_buffer_from_hal::<Metal>(metal::Device::buffer_from_raw(raw), &desc)
        }
    }

    /// Eine Stufe, eine Schicht.
    pub fn texture(gpu: &super::Gpu, t: &wgpu::Texture) -> wgpu::Texture {
        let desc = wgpu::TextureDescriptor {
            label: None,
            size: t.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: t.format(),
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        };
        let kind = objc2_metal::MTLTextureType::Type2D;
        // SAFETY: wie bei `buffer`; `true`, damit wgpu über diesen Griff nichts nullt.
        unsafe {
            let raw = t.as_hal::<Metal>().unwrap().raw_handle().retain();
            let raw = metal::Device::texture_from_raw(raw, t.format(), kind, 1, 1, t.size().into(), None);
            gpu.device.create_texture_from_hal::<Metal>(raw, &desc, wgpu::TextureUses::UNINITIALIZED, true)
        }
    }
}

/// Steht noch da, was an acht Stellen hineinkam, wenn wgpu `b` danach zum ersten Mal liest?
#[cfg(target_os = "macos")]
fn buffer_keeps(gpu: &Gpu, b: &wgpu::Buffer) -> bool {
    use wgpu::BufferUsages as U;
    const VALUE: u32 = 0x5a5a_5a5a;
    let device = &gpu.device;
    let other = behind_wgpu::buffer(gpu, b);
    for k in 0..8 {
        gpu.queue.write_buffer(&other, b.size() / 32 * 4 * k, &VALUE.to_ne_bytes());
    }
    gpu.queue.submit([]);

    let code = "
@group(0) @binding(0) var<storage, read> data: array<u32>;
@group(0) @binding(1) var<storage, read_write> seen: array<u32>;
@compute @workgroup_size(8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    seen[id.x] = data[arrayLength(&data) / 8u * id.x];
}
";
    let source = wgpu::ShaderSource::Wgsl(code.into());
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("cs_main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 32, usage, mapped_at_creation: false })
    };
    let (seen, back) = (buffer(U::STORAGE | U::COPY_SRC), buffer(U::COPY_DST | U::MAP_READ));
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: seen.as_entire_binding() },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&seen, 0, &back, 0, 32);
    gpu.queue.submit([encoder.finish()]);
    back.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let seen: Vec<u32> = bytemuck::pod_collect_to_vec(&back.get_mapped_range(..).unwrap());
    assert!(seen.iter().all(|v| *v == seen[0]), "teils gelöscht: {seen:x?}");
    seen[0] == VALUE
}

/// Dasselbe für eine ganze Rgba16Float-Textur; `other` ist ihr zweiter Griff.
#[cfg(target_os = "macos")]
fn texture_keeps(gpu: &Gpu, t: &wgpu::Texture, other: &wgpu::Texture) -> bool {
    let row = t.width() * 8;
    let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None };
    // 0x3c3c = 1,06
    gpu.queue.write_texture(other.as_image_copy(), &vec![0x3c; (row * t.height()) as usize], layout, t.size());
    gpu.queue.submit([]);
    let seen = read_half(gpu, t);
    assert!(seen.iter().all(|v| *v == seen[0]), "teils gelöscht");
    seen[0][0] > 1.0
}

/// Blöcke im Übergang zwischen zwei Ständen: im ersten Bild die des alten, am Ende genau die, die
/// der neue Stand ohne Vorgänger zeigt. Braucht die echte Welt.
#[ignore = "braucht RR_TEST_EXPORT"]
#[test]
fn boulders_grow_and_sink_between_states() {
    let sets = [
        "vegetation=0",
        "clouds=0",
        "water=0",
        "taa=0",
        "render_scale=1",
        "debug_view=1",
        "surface_gust=0",
        "surface_keep=0",
    ];
    let mut old = export_rig(&sets).expect("RR_TEST_EXPORT=<ordner>");
    let dir = std::env::var_os("RR_TEST_EXPORT").unwrap();
    let w = old.r.scene().manifest.world.clone();
    // Der neue Stand: das Land sacht gewellt, Halden und Ufer verschieben sich.
    let next = || {
        let mut scene = scene::Scene::load(&dir).unwrap();
        for name in ["heights", "filled"] {
            let mut h = scene.buffer(name).unwrap().f32s().unwrap();
            for (k, h) in h.iter_mut().enumerate().filter(|(_, h)| (**h - w.sea_level) * w.height_scale > 0.2) {
                *h += 0.25 / w.height_scale * ((k % w.n) as f32 * 0.35).sin() * ((k / w.n) as f32 * 0.3).cos();
            }
            scene.buffers.get_mut(name).unwrap().bytes = bytemuck::cast_slice(&h).to_vec();
        }
        scene
    };
    let now = next().buffer("heights").unwrap().f32s().unwrap();
    let camera = old.camera;
    let mask = |t: &mut Rig| -> Vec<bool> {
        let [with, without] = [1.0, 0.0].map(|on| {
            t.r.switches.set("boulders", on).unwrap();
            t.frame(&camera)
        });
        let apart = |(a, b): (&[u8; 4], &[u8; 4])| (0..3).any(|c| a[c].abs_diff(b[c]) > 3);
        with.as_chunks::<4>().0.iter().zip(without.as_chunks::<4>().0).map(apart).collect()
    };
    let build = |gpu: &Gpu, switches: &renderer::Switches, carry| {
        let (shaders, memory) = (renderer::resources::shaders(), &mut Default::default());
        Renderer::following(gpu, next(), switches.clone(), &shaders, Offscreen::FORMAT, SIZE, carry, memory).unwrap()
    };
    old.frame(&camera);
    old.r.set_heights(&now);
    let before = mask(&mut old);
    let mut switches = old.r.switches.clone();
    switches.set("boulders", 1.0).unwrap();
    let mut follower = build(&old.gpu, &switches, Some(old.r.carry()));
    follower.set_heights(&now);
    follower.continue_from(&old.r);
    let fresh = build(&old.gpu, &switches, None);
    let mut t = old;
    t.r = follower;
    let first = mask(&mut t);
    for _ in 0..2 {
        t.r.render(&t.gpu, &camera, 0.0, 1.0, &t.off.view);
    }
    let last = mask(&mut t);
    t.r = fresh;
    t.r.set_heights(&now);
    t.frame(&camera);
    let alone = mask(&mut t);
    let count = |a: &[bool]| a.iter().filter(|p| **p).count();
    let shared = |a: &[bool], b: &[bool]| {
        a.iter().zip(b).filter(|(a, b)| **a && **b).count() as f32 / count(a).max(count(b)).max(1) as f32
    };
    let [states, start, end] = [shared(&before, &alone), shared(&before, &first), shared(&alone, &last)];
    println!(
        "Blöcke im Übergang: {} → {} Bildpunkte, die Stände teilen {states:.2}, erstes Bild {start:.2}, Ende {end:.2}",
        count(&before),
        count(&alone)
    );
    assert!(count(&before) > 100 && states < 0.9, "der Test sieht keinen Unterschied der Stände");
    assert!(start > 0.93 && end > 0.97, "erstes Bild {start}, Ende {end}");
}

/// Messung, kein Wächter: Was neue Relief-Fenster kosten, nach einem Sprung der Kamera über Fels
/// und über Land. Daraus stammt `MS_PER_MILLION`.
#[ignore = "braucht RR_TEST_EXPORT"]
#[test]
fn relief_cost_by_ground() {
    let sets = ["vegetation=0", "clouds=0", "water=0", "taa=0", "bloom=0", "shower=0"];
    let mut t = export_rig(&sets).expect("RR_TEST_EXPORT=<ordner>");
    let w = t.r.scene().manifest.world.clone();
    let h = t.r.scene().buffer("heights").unwrap().f32s().unwrap();
    let (n, land) = (w.n, |k: usize| (h[k] - w.sea_level) * w.height_scale > 0.3);
    let slope = |i: usize, j: usize| {
        let at = |i: usize, j: usize| h[j * n + i] * w.height_scale;
        (at(i + 1, j) - at(i - 1, j)).hypot(at(i, j + 1) - at(i, j - 1)) / (2.0 * w.cell)
    };
    // Mittlere Steigung über gut sechs Welteinheiten, nur wo ringsum Land ist.
    let mut spots = Vec::new();
    for j in (24..n - 24).step_by(12) {
        for i in (24..n - 24).step_by(12) {
            let cells: Vec<_> = (0..400).map(|k| (i + 2 * (k % 20) - 20, j + 2 * (k / 20) - 20)).collect();
            if cells.iter().all(|&(i, j)| land(j * n + i)) {
                spots.push((cells.iter().map(|&(i, j)| slope(i, j)).sum::<f32>() / 400.0, i, j));
            }
        }
    }
    spots.sort_by(|a, b| a.0.total_cmp(&b.0));
    let look = |t: &Rig, i: usize, j: usize| {
        let at = Vec3::new(
            w.grid_origin[0] + i as f32 * w.cell,
            h[j * n + i] * w.height_scale,
            w.grid_origin[1] + j as f32 * w.cell,
        );
        let view = glam::camera::rh::view::look_at_mat4(at + Vec3::new(0.5, 3.0, 2.0), at, Vec3::Y);
        Camera { world_from_camera: view.inverse(), ..t.camera }
    };
    let frame = |t: &mut Rig, camera: &Camera| {
        let start = std::time::Instant::now();
        t.r.render(&t.gpu, camera, 0.0, 0.0, &t.off.view);
        t.gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let ms = start.elapsed().as_secs_f64() * 1e3;
        let event = t.r.trace.take().1.into_iter().find(|e| e.contains("Relief"));
        (ms, event)
    };
    let picks = [0, spots.len() - 1, spots.len() / 4, spots.len() * 3 / 4, spots.len() / 2, spots.len() - 5];
    for (slope, i, j) in picks.map(|k| spots[k]) {
        let camera = look(&t, i, j);
        let mut seen = Vec::new();
        loop {
            let (ms, event) = frame(&mut t, &camera);
            let Some(event) = event else { break };
            seen.push((ms, event));
            assert!(seen.len() < 400, "kommt nicht zur Ruhe");
        }
        let mut quiet: Vec<f64> = (0..9).map(|_| frame(&mut t, &camera).0).collect();
        quiet.sort_by(f64::total_cmp);
        println!("Steigung {slope:.2} bei {i},{j}: {} Bilder, ruhend {:.1} ms", seen.len(), quiet[4]);
        for (ms, event) in seen {
            println!("  Relief {:.1} ms: {event}", ms - quiet[4]);
        }
    }
}

/// Der Haken an `nextDrawable` (`shown.rs`) an einer Ebene ohne Fenster: Jede Fläche behält ihre Nummer, wird
/// gemalt und gemeldet, und ein zweites Anhängen stört nicht. Ohne Fenster zeigt sie niemand (`presentedTime` 0).
#[cfg(target_os = "macos")]
#[test]
fn every_presented_drawable_reports_back() {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use renderer::shown::{Image, Kind, Shown, now};
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        return;
    }
    // SAFETY: `new` ohne Argumente; die Ebene lebt länger als die Fläche.
    let layer: Retained<AnyObject> = unsafe { msg_send![class!(CAMetalLayer), new] };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let target = wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(Retained::as_ptr(&layer) as *mut _);
    // SAFETY: gültige `CAMetalLayer`.
    let surface = unsafe { instance.create_surface_unsafe(target) }.unwrap();
    let gpu = Gpu::with_instance(instance, Some(&surface)).unwrap();
    let config = surface.get_default_config(&gpu.adapter, 64, 64).unwrap();
    surface.configure(&gpu.device, &config);
    drop(Shown::new(&surface, 120.0));
    let mut shown = Shown::new(&surface, 120.0);
    for _ in 0..40 {
        let wgpu::CurrentSurfaceTexture::Success(frame) = surface.get_current_texture() else {
            panic!("keine Fläche")
        };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: Default::default(),
            })],
            ..Default::default()
        }));
        gpu.queue.submit([encoder.finish()]);
        gpu.queue.present(frame);
        shown.handed(Image { kind: Kind::Real, content: now(), input: None });
        std::thread::sleep(std::time::Duration::from_millis(9));
    }
    let csv = shown.csv();
    println!("{csv}{}", shown.take().describe());
    let ids: Vec<u64> = csv.lines().skip(1).map(|l| l.split(',').nth(1).unwrap().parse().unwrap()).collect();
    assert!(ids.is_sorted_by(|a, b| a < b), "{ids:?}");
    let told = csv.lines().skip(1).filter(|l| !l.ends_with(',')).count();
    assert!(told >= 30, "nur {told} von 40 gemeldet");
}

#[allow(dead_code)]
#[path = "../../scene/examples/anschluss-folge.rs"]
mod anschluss_folge;

/// Das Beispiel `anschluss-folge` zählt Risse im Fluss mit einer Abschrift dieser Formeln. Geprüft sind ihre Bausteine:
/// Uhr und Versatz eines Texels, `span_of`, `front_settle`, `water_between` und `tied`. Wie `front_between` sie
/// zusammensetzt, steht hier ein zweites Mal und ist nicht bewacht.
#[test]
fn the_count_of_torn_rivers_follows_the_shader() {
    let Some(mut t) = rig("abschrift", &["height_res=512", "channel_res=512"]) else { return };
    let camera = t.camera;
    t.frame(&camera);
    let uniforms = *t.r.frame_uniforms();
    let sea = uniforms.grid[3];
    let time = |k: usize| (k % 21) as f32 / 20.0;
    let same = |a: [f32; 4], b: [f32; 4], what: String| {
        assert!((0..4).all(|c| (a[c] - b[c]).abs() < 2e-3), "{what}: Shader {a:?}, Beispiel {b:?}");
    };
    // Beginn, Dauer, Versatz, Ankunft; der Abzug folgt ihr.
    let clocks: Vec<[f32; 4]> = (0..21 * 3 * 5 * 6)
        .map(|k| [k / 21 % 3, k / 63 % 5, k / 315])
        .map(|[bed, far, when]| {
            let [start, takes] = [[0.0, 1.0], [0.45, 0.35], [0.15, 0.85]][bed];
            [start, takes, [0.0, 0.08, 0.3, 0.9, 2.5][far], 0.3 * when as f32]
        })
        .collect();
    let body = "let d = vec4<f32>(p.z, 0.0, p.w, 0.7 * p.w - 0.2); let t = f32(id.x % 21u) / 20.0; data[id.x] = vec4<f32>(settle_of(p.xy, d, vec2<f32>(t)).x, bed_share(p.xy), shift_of(d, t));";
    let probe = Probe { fields: LIVE_FIELDS, import: "common/live.wgsl", body };
    for (k, (p, got)) in clocks.iter().zip(run_points_in(&t, probe, &clocks, uniforms)).enumerate() {
        let (clock, bed, shift) = anschluss_folge::glide([p[0], p[1]], [p[2], 0.0, p[3], 0.7 * p[3] - 0.2], time(k));
        same(got, [clock, bed, shift[0], 0.0], format!("{p:?} zur Zeit {}", time(k)));
    }
    // Spiegel im vorigen und im neuen Stand (-60: keiner), dann beide Böden. Wie tief er ohne Wasser in beiden Ständen
    // liegt, ist egal. Die beiden oberen liegen so nah beieinander, dass das Wasser dem Boden nur zum Teil vorauseilt.
    let levels = [-60.0, sea, sea + 0.57, sea + 0.6];
    // Krumm, damit der Boden zu keiner Uhr genau auf Normalnull liegt: Dort entscheidet das letzte Bit.
    let grounds = [sea - 0.23, sea + 0.047, sea + 0.51];
    let waters: Vec<[f32; 4]> = (0..21 * 9 * 4 * 4 * 3 * 3)
        .map(|k| k / 189)
        .map(|k| [levels[k % 4], levels[k / 4 % 4], grounds[k / 16 % 3], grounds[k / 48]])
        .collect();
    let body = "let t = f32(id.x % 21u) / 20.0; let g = Glide(vec2<f32>(t), 0.0, f32(id.x / 21u % 3u) / 2.0, vec2<f32>(0.0), 0.0, false, 0.0, 0.0); let sea = frame.grid.w; let ground = mix(p.z, p.w, t); let coastal = may_flood(p.w, p.y) && may_flood(p.z, p.x); let span = span_of(p.x, p.y); var level = mix(span.x, span.y, front_settle(g, span.y - span.x)); if (coastal && ground < sea) { level = max(level, sea); } if (max(p.x, p.y) > NO_WATER && abs(level - sea) >= 1e-3) { let water = water_between(g, p.xy, p.zw); level = tied(water.x, ground, water.y, 1.5 * f32(id.x / 63u % 3u), coastal); } data[id.x] = vec4<f32>(max(level, NO_WATER), 0.0, 0.0, 0.0);";
    let probe = Probe { fields: LIVE_FIELDS, import: "common/live.wgsl", body };
    for (k, (p, got)) in waters.iter().zip(run_points_in(&t, probe, &waters, uniforms)).enumerate() {
        let (bed, shore) = ((k / 21 % 3) as f32 / 2.0, 1.5 * (k / 63 % 3) as f32);
        let level = anschluss_folge::level(time(k), bed, [p[0], p[1]], [p[2], p[3]], shore, sea);
        same(got, [level.max(-50.0), 0.0, 0.0, 0.0], format!("{p:?} zur Uhr {}, Bett {bed}, Ufer {shore}", time(k)));
    }
}
