//! `rr`: Kommandozeile des River Renderers (Issue #344).
//!
//! ```text
//! rr shot    <export> --out bild.png [--size BxH] [--set name=wert]… [--accumulate N] [--timings]
//!            [--time sekunden] [--eye x,y,z --look x,y,z | --orbit x,z,abstand,yaw,pitch]   (eigene Kamera, auch bench, path, sweep)
//!            [--after <export>[,<export>…]]   frühere Stände derselben Welt: ihr Wald wächst weiter
//!            [--brush x,z,radius,höhe[/…]]    Pinselstriche, die der Stand noch nicht kennt (auch bench, path)
//! rr view    <export> [--set name=wert]…
//! rr bench   <export> [--seconds N] [--size BxH] [--path name] [--window 1 [--vsync 1]] [--json datei]
//! rr path    <export> [--path name|datei.json] [--out ordner] [--mp4 datei] [--resolved datei.json]
//! rr flicker <export> [--path name] [--reference N] [--frames ordner] [--json datei] [--map bild.png]
//! rr swap    <folge> [--orbit …] [--json datei] [--maps ordner]   (was beim Wechsel des Weltstands springt)
//! rr sweep   <export> --out ordner [--frames N] [--arc grad] [--zoom faktor] [--ramp schalter=a:b] [--orbit …]
//! rr glide   <Stand> --to <Stand>[,<Stand>…] [--gap 2.5] [--mp4 datei] [--curve datei.csv]   Zeitraffer als Film und Kurve
//! rr cover   <export> [--out deckung.png] [--aggregate 0..1]  Kronendeckung von oben
//! rr steady  <export> --path name godot=<ordner|mp4> rust=<ordner|mp4> [--sections 0,5,9]
//! rr locked  <befehl…>
//! rr compare <godot.png> <rust.png> --out ordner [--name nah] [--markers <export>]
//! rr side    <links.png> <rechts.png> --out bild.jpg [--width 1600]
//! rr synth   <ordner> [--n 256]
//! ```
//! `<export>` ist ein Export-Ordner oder `synth` (kleine Testszene im Temp-Ordner).
//! Allgemein: `--shaders <ordner>` (Vorgabe: shaders/ des Checkouts bzw. `RR_SHADERS`).

mod bench;
mod compare;
mod cover;
mod film;
mod flicker;
mod glide;
mod lock;
mod path;
mod steady;
mod swap;
mod sweep;
mod view;

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use renderer::{Camera, Gpu, Offscreen, Renderer, Switches};

/// Bilder, bis der Verlauf des TAAU auf einer ruhenden Kamera steht.
const SETTLE_FRAMES: u32 = 64;

/// Geparste Kommandozeile: Positionsargumente und `--schlüssel wert`.
pub struct Args {
    pub positional: Vec<String>,
    pub sets: Vec<String>,
    /// `--timings` (einziger Schalter ohne Wert).
    pub timings: bool,
    opts: Vec<(String, String)>,
}

impl Args {
    fn parse(raw: impl Iterator<Item = String>) -> anyhow::Result<Args> {
        let mut args = Args { positional: Vec::new(), sets: Vec::new(), timings: false, opts: Vec::new() };
        let mut raw = raw.peekable();
        while let Some(a) = raw.next() {
            if a == "--timings" {
                args.timings = true;
            } else if let Some(key) = a.strip_prefix("--") {
                let value = raw.next().with_context(|| format!("--{key} braucht einen Wert"))?;
                if key == "set" {
                    args.sets.push(value);
                } else {
                    args.opts.push((key.to_string(), value));
                }
            } else {
                args.positional.push(a);
            }
        }
        Ok(args)
    }

    pub fn opt(&self, key: &str) -> Option<&str> {
        self.opts.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn num<T: std::str::FromStr>(&self, key: &str, default: T) -> anyhow::Result<T> {
        match self.opt(key) {
            None => Ok(default),
            Some(v) => v.parse().map_err(|_| anyhow::anyhow!("--{key} {v}: keine Zahl")),
        }
    }

    pub fn size(&self, default: [u32; 2]) -> anyhow::Result<[u32; 2]> {
        let Some(s) = self.opt("size") else { return Ok(default) };
        let (w, h) = s.split_once('x').with_context(|| format!("--size {s}: erwartet BxH"))?;
        Ok([w.parse()?, h.parse()?])
    }

    /// `--key x,y,z` (Welt).
    pub fn vec3(&self, key: &str) -> anyhow::Result<Option<glam::Vec3>> {
        let Some(s) = self.opt(key) else { return Ok(None) };
        let v = s.split(',').map(|p| p.trim().parse::<f32>()).collect::<Result<Vec<_>, _>>()?;
        let v: [f32; 3] = v.try_into().map_err(|_| anyhow::anyhow!("--{key} {s}: erwartet x,y,z"))?;
        Ok(Some(v.into()))
    }

    /// `--sun von:bis`: Sonnenhöhe in Grad über den ganzen Lauf.
    pub fn sun_path(&self) -> anyhow::Result<Option<[f32; 2]>> {
        let Some(s) = self.opt("sun") else { return Ok(None) };
        let (a, b) = s.split_once(':').with_context(|| format!("--sun {s}: erwartet von:bis (Grad)"))?;
        Ok(Some([a.trim().parse()?, b.trim().parse()?]))
    }

    pub fn shader_dir(&self) -> PathBuf {
        self.opt("shaders").map(PathBuf::from).unwrap_or_else(renderer::resources::shaders)
    }

    pub fn switches(&self) -> anyhow::Result<Switches> {
        let mut s = renderer::default_switches();
        if let Some(name) = self.opt("mood") {
            renderer::fields::light::set_mood(&mut s, name).map_err(anyhow::Error::msg)?;
        }
        let presets = [("quality", renderer::QUALITY), ("look", renderer::passes::compose::LOOKS)];
        for (option, known) in presets {
            // `--look x,y,z` ist das Kameraziel zu `--eye`, `--look <name>` die Optik.
            let Some(name) = self.opt(option).filter(|v| !v.contains(',')) else { continue };
            let sets = known.iter().find(|m| m.0 == name).with_context(|| {
                format!("--{option} {name}: bekannt sind {}", known.iter().map(|m| m.0).collect::<Vec<_>>().join(", "))
            })?;
            for (switch, value) in sets.1 {
                s.set(switch, *value).map_err(anyhow::Error::msg)?;
            }
        }
        for a in &self.sets {
            s.set_from_arg(a).map_err(anyhow::Error::msg)?;
        }
        Ok(s)
    }

    /// Erstes Positionsargument als Szene; `synth` erzeugt eine Testszene.
    pub fn scene(&self) -> anyhow::Result<scene::Scene> {
        let p = self.positional.first().context("Export-Ordner fehlt")?;
        let dir = if p == "synth" {
            let dir = std::env::temp_dir().join("rr-synth");
            scene::synth::write(&dir, 256)?;
            dir
        } else {
            PathBuf::from(p)
        };
        scene::Scene::load(&dir).with_context(|| format!("Export {} nicht ladbar", dir.display()))
    }
}

const USAGE: &str =
    "rr shot    <export> --out bild.png [--size BxH] [--set name=wert]... [--accumulate N] [--time S] [--timings] [--after <export>[,<export>...]]
           [--eye x,y,z --look x,y,z | --orbit x,z,abstand,yaw,pitch] [--mood nachmittag|abend|morgen|sturm|tag|gegenlicht|schauer]
           [--look klar|natur|diorama] [--quality spiel|film] (auch bench, path, sweep; --mood, --look und --quality überall)
rr view    <export> [--set name=wert]...
rr bench   <export> [--seconds N] [--warmup N] [--path name] [--window 1 [--vsync 1]] [--wall 1] [--sun von:bis] [--json datei]
rr path    <export> [--path name|datei.json] [--out ordner] [--mp4 datei [--mp4-width B] [--crf N]] [--big 1] [--resolved datei.json] [--accumulate N]
rr film    <export> --mood abend --list paths/film-abend.json --out ordner [--samples N] [--only name,...] [--stills 1] [--crf N]
rr flicker <export> [--path name] [--reference N] [--max N] [--frames ordner] [--json datei] [--map bild.png]
rr steady  <export> --path name godot=<ordner|mp4> rust=<ordner|mp4> [--sections 0,5,9] [--every N] [--json datei]
rr locked  <befehl…>                    (fremden Befehl unter der gemeinsamen Sperre /tmp/rr-schwer.lock ausführen)
rr foreign [pid]                        (Zahl laufender fremder Renderer, ohne Verwandte von pid)
    Fahrten (paths/*.json, `kamera` = stehende Kamera, auch mit --orbit): [--fps N] [--from s] [--to s]; path auch [--sun von:bis]
rr swap    <folge> [--orbit ...] [--size BxH] [--max N] [--twin 1] [--cold 1] [--json datei] [--maps ordner]
rr sweep   <export> --out ordner [--frames N] [--arc grad] [--zoom faktor] [--ramp schalter=a:b] [--orbit ...]
rr glide   <Stand> --to <Stand>[,<Stand>...] [--gap S] [--fps N] [--mp4 datei] [--curve datei.csv] [--orbit ...]
rr cover   <export> [--out deckung.png]
rr compare <godot.png> <rust.png> --out ordner [--name nah] [--markers <export>]
rr side    <links.png> <rechts.png> --out bild.jpg [--width 1600]
rr synth   <ordner> [--n 256]
<export> = Export-Ordner oder `synth`; --shaders <ordner> überschreibt shaders/";

fn main() -> anyhow::Result<()> {
    let mut raw = std::env::args().skip(1);
    let cmd = raw.next().unwrap_or_default();
    if cmd == "locked" {
        return lock::run(&raw.collect::<Vec<_>>());
    }
    if cmd == "foreign" {
        println!("{}", lock::foreign(raw.next().map_or(Ok(std::process::id()), |p| p.parse())?));
        return Ok(());
    }
    let args = Args::parse(raw)?;
    let done = match cmd.as_str() {
        "shot" => shot(&args),
        "path" => path::run(&args),
        "film" => film::run(&args),
        "flicker" => flicker::run(&args),
        "steady" => steady::run(&args),
        "view" => view::run(&args),
        "bench" => bench::run(&args),
        "swap" => swap::run(&args),
        "sweep" => sweep::run(&args),
        "glide" => glide::run(&args),
        "cover" => cover::run(&args),
        "compare" => compare::run(&args),
        "side" => compare::side(&args),
        "synth" => {
            let dir = args.positional.first().context("Zielordner fehlt")?;
            scene::synth::write(Path::new(dir), args.num("n", 256)?)?;
            println!("Synth-Szene: {dir}");
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            bail!("unbekannter Befehl `{cmd}`")
        }
    };
    done.and_then(|()| renderer::gpu::check_errors())
}

/// Kamera → Welt mit Blick von `eye` auf `target`.
fn look_at(eye: glam::Vec3, target: glam::Vec3) -> glam::Mat4 {
    let back = (eye - target).normalize();
    let right = glam::Vec3::Y.cross(back).normalize();
    glam::Mat4::from_cols(right.extend(0.0), back.cross(right).extend(0.0), back.extend(0.0), eye.extend(1.0))
}

/// Renderer + Offscreen-Ziel in Exportgröße (oder `--size`).
fn offscreen_renderer(args: &Args) -> anyhow::Result<(Gpu, Renderer, Offscreen, Camera)> {
    let scene = args.scene()?;
    let size = args.size(scene.manifest.camera.viewport)?;
    let camera = camera(args, &scene)?;
    let gpu = Gpu::headless()?;
    let switches = still_switches(args)?;
    let (mut older, mut memory) = (None, scene::Memory::default());
    for dir in args.opt("after").iter().flat_map(|v| v.split(',')) {
        let scene = scene::Scene::load(Path::new(dir)).with_context(|| format!("--after {dir}"))?;
        let small = [64, 64];
        let (switches, shaders) = (switches.clone(), args.shader_dir());
        let mut r = Renderer::following(&gpu, scene, switches, &shaders, Offscreen::FORMAT, small, older, &mut memory)?;
        r.render(&gpu, &camera, 0.0, 0.0, &Offscreen::new(&gpu.device, small).view);
        older = Some(r.carry());
    }
    let shaders = args.shader_dir();
    let mut renderer =
        Renderer::following(&gpu, scene, switches, &shaders, Offscreen::FORMAT, size, older, &mut memory)?;
    brush(args, &mut renderer)?;
    let offscreen = Offscreen::new(&gpu.device, size);
    Ok((gpu, renderer, offscreen, camera))
}

/// Schalter für Standbild und Film: Sie haben keine Uhr im Nacken, die Strömung läuft ganz ein.
fn still_switches(args: &Args) -> anyhow::Result<Switches> {
    let mut switches = args.switches()?;
    if !args.sets.iter().any(|s| s.starts_with("water_sim_budget")) {
        switches.set("water_sim_budget", 0.0).map_err(anyhow::Error::msg)?;
    }
    Ok(switches)
}

/// Kamera des Exports, `--orbit` oder `--eye` mit `--look`.
fn camera(args: &Args, scene: &scene::Scene) -> anyhow::Result<Camera> {
    let mut camera = Camera::from_scene(&scene.manifest.camera);
    if let Some(own) = orbit(args, scene)? {
        camera = own.camera(&camera);
    }
    if let Some(eye) = args.vec3("eye")? {
        camera.world_from_camera = look_at(eye, args.vec3("look")?.context("--eye braucht --look x,y,z")?);
    }
    Ok(camera)
}

/// `--orbit x,z,abstand,yaw,pitch`: eigene Kamera um einen Geländepunkt, Winkel
/// (rad) wie `camera.orbit` im Manifest.
fn orbit(args: &Args, scene: &scene::Scene) -> anyhow::Result<Option<renderer::orbit::Orbit>> {
    let Some(text) = args.opt("orbit") else { return Ok(None) };
    let v: Vec<f32> =
        text.split(',').map(str::parse).collect::<Result<_, _>>().context("--orbit x,z,abstand,yaw,pitch")?;
    let [x, z, dist, yaw, pitch] = v[..] else { bail!("--orbit {text}: erwartet x,z,abstand,yaw,pitch") };
    let w = &scene.manifest.world;
    let cell = |p: f32, o: f32| (((p - o) / w.cell).round().max(0.0) as usize).min(w.n - 1);
    let k = cell(z, w.grid_origin[1]) * w.n + cell(x, w.grid_origin[0]);
    let y = scene.buffer("heights")?.f32s()?[k].max(w.sea_level) * w.height_scale;
    Ok(Some(renderer::orbit::Orbit { target: glam::Vec3::new(x, y, z), dist, yaw, pitch }))
}

/// `--brush x,z,radius,höhe[/…]`: runde Pinselstriche (Welt), die der gezeigte Stand noch nicht
/// kennt: das Gelände zeigt sie als Verschiebung `V`.
fn brush(args: &Args, renderer: &mut Renderer) -> anyhow::Result<()> {
    let Some(text) = args.opt("brush") else { return Ok(()) };
    let w = renderer.scene().manifest.world.clone();
    let mut heights = renderer.scene().buffer("heights")?.f32s()?;
    let before = heights.clone();
    for stroke in text.split('/') {
        let v: Vec<f32> = stroke.split(',').map(str::parse).collect::<Result<_, _>>().context("--brush")?;
        let [x, z, radius, height] = v[..] else { bail!("--brush {stroke}: erwartet x,z,radius,höhe") };
        for (k, h) in heights.iter_mut().enumerate() {
            let at = [w.grid_origin[0] + (k % w.n) as f32 * w.cell, w.grid_origin[1] + (k / w.n) as f32 * w.cell];
            let d = (at[0] - x).hypot(at[1] - z) / radius;
            *h += height / w.height_scale * (1.0 - d * d).max(0.0).powi(2);
        }
    }
    // Wie im Spiel: Unter dem Strich steht sofort sein eigener Fels.
    if let Some(stroke) = renderer::fields::lift::Stroke::between(w.n, &before, &heights) {
        renderer.strike(&stroke, false);
    }
    renderer.set_heights(&heights);
    Ok(())
}

fn save_png(path: &Path, size: [u32; 2], rgba: Vec<u8>) -> anyhow::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    image::RgbaImage::from_raw(size[0], size[1], rgba)
        .context("Bildgröße passt nicht")?
        .save(path)
        .with_context(|| format!("{} nicht schreibbar", path.display()))
}

fn shot(args: &Args) -> anyhow::Result<()> {
    let out = PathBuf::from(args.opt("out").context("--out fehlt")?);
    let _lock = lock::heavy()?;
    let (gpu, mut renderer, offscreen, camera) = offscreen_renderer(args)?;
    // Referenzbild: N gejitterte Bilder, im linearen HDR gemittelt.
    let samples: u32 = args.num("accumulate", 0)?;
    if samples > 0 {
        renderer.start_accumulation();
    }
    let time = args.num("time", 0.0)?;
    if samples == 0 {
        settle(&gpu, &mut renderer, &camera, time, &offscreen);
    }
    for _ in 0..samples {
        renderer.render(&gpu, &camera, time, 0.0, &offscreen.view);
    }
    let size = renderer.size();
    save_png(&out, size, offscreen.read(&gpu))?;
    let [iw, ih] = renderer.internal_size();
    println!(
        "{} ({}×{}, intern {iw}×{ih}, {}) [{}]",
        out.display(),
        size[0],
        size[1],
        gpu.describe(),
        renderer.switches.describe()
    );
    if args.timings {
        // Die Messung zeigt den Betrieb: ohne die Ausnahmen fürs Standbild.
        renderer.switches = args.switches()?;
        bench::after_shot(&gpu, &mut renderer, &offscreen, camera)?;
    }
    Ok(())
}

/// Lässt das TAAU auf einer Kamera einschwingen; ohne TAAU genügt ein Bild
/// (Vorbild für die Bewegungsvektoren).
fn settle(gpu: &Gpu, renderer: &mut Renderer, camera: &Camera, time: f32, target: &Offscreen) {
    let frames = if renderer::passes::taa::active(&renderer.switches, false) { SETTLE_FRAMES } else { 1 };
    for _ in 0..frames {
        renderer.render(gpu, camera, time, 0.0, &target.view);
    }
}

/// Schalter als JSON-Objekt für die Messprotokolle.
fn switch_json(s: &Switches) -> serde_json::Value {
    s.decls().iter().zip(s.values()).map(|(d, v)| (d.name.to_string(), serde_json::json!(v))).collect()
}
