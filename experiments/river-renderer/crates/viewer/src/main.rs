//! `rr`: Kommandozeile des River Renderers (Issue #344). Befehle und Schalter: `USAGE`.

mod bench;
mod film;
mod flicker;
mod glide;
mod lock;
mod path;
mod side;
mod steady;

use std::path::{Path, PathBuf};

use anyhow::{Context, bail, ensure};
use renderer::{Camera, Gpu, Offscreen, Renderer, Switches};

/// Bilder, bis der Verlauf des TAAU auf einer ruhenden Kamera steht.
const SETTLE_FRAMES: u32 = 64;

/// Geparste Kommandozeile: Positionsargumente und `--schlüssel wert`.
pub struct Args {
    pub positional: Vec<String>,
    pub sets: Vec<String>,
    opts: Vec<(String, String)>,
}

impl Args {
    /// Nimmt nur, was der Befehl `name` liest: höchstens `most` Positionsargumente und die Schalter aus `known`,
    /// ohne die, die neben den anderen nichts bewirken (`IDLE`).
    fn parse(mut raw: impl Iterator<Item = String>, name: &str, most: usize, known: &[&str]) -> anyhow::Result<Args> {
        let mut args = Args { positional: Vec::new(), sets: Vec::new(), opts: Vec::new() };
        while let Some(a) = raw.next() {
            let Some(key) = a.strip_prefix("--") else {
                args.positional.push(a);
                continue;
            };
            ensure!(known.contains(&key), "--{key} gibt es hier nicht, bekannt: --{}", known.join(" --"));
            // Der einzige Schalter ohne Wert.
            if key == "timings" {
                args.opts.push((key.to_string(), "1".to_string()));
                continue;
            }
            // Beginnt der Wert mit `--`, fehlt er: Das ist schon der nächste Schalter.
            let value = raw.next().filter(|v| !v.starts_with("--"));
            let value = value.with_context(|| format!("--{key} braucht einen Wert"))?;
            if key == "set" {
                args.sets.push(value);
            } else {
                args.opts.push((key.to_string(), value));
            }
        }
        ensure!(args.positional.len() <= most, "überzählig: {}", args.positional[most..].join(" "));
        for (commands, keys, why, idle) in IDLE {
            if let Some(key) = keys.iter().find(|k| commands.contains(&name) && args.on(k) && idle(&args)) {
                bail!("--{key} {why}");
            }
        }
        // Eine Stimmung, eine Optik oder ein Schalter, den es nicht gibt, fällt so vor der Arbeit auf.
        args.switches()?;
        Ok(args)
    }

    pub fn opt(&self, key: &str) -> Option<&str> {
        self.opts.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// Angegeben und nicht mit `0` abgeschaltet?
    pub fn on(&self, key: &str) -> bool {
        self.opt(key).is_some_and(|v| v != "0")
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
            // Neben `--eye` ist `--look x,y,z` das Kameraziel, sonst nennt `--look` die Optik.
            if option == "look" && self.on("eye") {
                continue;
            }
            let Some(name) = self.opt(option) else { continue };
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

const USAGE: &str = "\
rr shot    <export> --out bild.png [--accumulate N] [--time S]
rr path    <export> [--out ordner [--big 1]] [--mp4 datei [--mp4-width B] [--crf N]] [--accumulate N] [--time S] [--sun von:bis]
rr bench   <export> [--seconds N] [--warmup N] [--sun von:bis] [--wall 1] [--window 1 [--vsync 1]] [--json datei]
rr flicker <export> [--reference N] [--json datei] [--map bild.png]
rr film    <export> --list paths/film-abend.json --out ordner [--samples N] [--only name,...] [--stills 1] [--crf N]
rr glide   <Stand> --to <Stand>[,<Stand>...] [--gap S] [--fps N] [--mp4 datei [--crf N]] [--curve datei.csv] [--timings]
rr glide   <Stand> --to <Stand> --stills ordner   (Standbilder des Übergangs)
rr steady  <export> <name>=<ordner|mp4>... [--sections 0,5,9] [--every N] [--json datei]
rr side    <links.png> <rechts.png> --out bild.jpg [--width 1600]
rr synth   <ordner> [--n 256]
rr locked  <befehl…>      (fremden Befehl unter der gemeinsamen Sperre /tmp/rr-schwer.lock ausführen)
rr foreign [pid]          (Zahl laufender fremder Renderer, ohne Verwandte von pid)
<export> = Export-Ordner oder `synth` (kleine Testszene im Temp-Ordner)

Kamera (shot, path, bench, flicker):
  --size BxH                       auch film, glide, steady
  --orbit x,z,abstand,yaw,pitch    auch glide, steady; auf einer Fahrt nur mit `--path kamera`
  --eye x,y,z --look x,y,z         nur shot und bench, ohne --orbit und --path
  --after <export>[,<export>...]   frühere Stände derselben Welt: ihr Wald wächst weiter; auch film, nicht flicker
  --brush x,z,radius,höhe[/...]    Pinselstriche, die der Stand noch nicht kennt; auch film, nicht flicker
                                   `bench --window 1` kennt davon nur --orbit
Fahrt (path, bench, flicker, steady):
  --path name|datei.json|kamera    paths/*.json, Vorgabe `fluss`; `kamera` steht `--to` Sekunden lang still.
                                   `bench` ohne --path: stehende Kamera
  --fps N --from S --to S
Bild (alles, was rendert):
  --set name=wert                  Schalter des Renderers, mehrfach
  --mood nachmittag|abend|morgen|sturm|tag|gegenlicht|schauer
  --look klar|natur|diorama
  --quality spiel|film
  --shaders ordner                 Vorgabe: RR_SHADERS bzw. shaders/ des Checkouts";

/// Befehle, ihre Angaben, was daran nicht passt, und wann das gilt.
type Idle = (&'static [&'static str], &'static [&'static str], &'static str, fn(&Args) -> bool);

/// Was ein Befehl zwar kennt, neben den übrigen Angaben aber nicht liest. Eine mit `0` abgeschaltete Angabe
/// zählt nicht. `bench --seconds` mit `--path` bleibt erlaubt: Messreihen geben beides an.
const IDLE: &[Idle] = &[
    (&["bench"], &["size", "eye", "after", "brush"], "verträgt sich nicht mit --window", |a| a.on("window")),
    (&["bench"], &["vsync"], "braucht --window 1", |a| !a.on("window")),
    (&["bench"], &["fps", "from", "to"], "braucht --path", |a| !a.on("path")),
    (&["bench"], &["eye"], "verträgt sich nicht mit --path", |a| a.on("path")),
    (&["bench"], &["orbit"], "braucht --path kamera oder gar kein --path", |a| {
        a.opt("path").is_some_and(|p| p != "kamera")
    }),
    // Ohne `--path` fahren sie `fluss`.
    (&["path", "flicker", "steady"], &["orbit"], "braucht --path kamera", |a| a.opt("path") != Some("kamera")),
    (&["path", "bench", "flicker", "steady"], &["from"], "verträgt sich nicht mit --path kamera", |a| {
        a.opt("path") == Some("kamera")
    }),
    // Sonst misst es ein einziges Bild.
    (&["bench"], &["path"], "kamera braucht --to", |a| a.opt("path") == Some("kamera") && !a.on("to")),
    (&["shot", "bench"], &["orbit"], "verträgt sich nicht mit --eye", |a| a.on("eye")),
    (&["shot", "bench"], &["look"], "x,y,z braucht --eye", |a| {
        !a.on("eye") && a.opt("look").is_some_and(|v| v.contains(','))
    }),
    (&["path", "glide"], &["mp4-width", "crf"], "braucht --mp4", |a| !a.on("mp4")),
    (&["path"], &["big"], "braucht --out", |a| !a.on("out")),
    (&["glide"], &["gap", "fps", "mp4", "curve", "timings"], "verträgt sich nicht mit --stills", |a| a.on("stills")),
    (&["glide"], &["stills"], "zeigt nur einen Stand aus --to", |a| a.opt("to").is_some_and(|to| to.contains(','))),
    (&["film"], &["crf"], "verträgt sich nicht mit --stills", |a| a.on("stills")),
];

type Run = fn(&Args) -> anyhow::Result<()>;

/// Was ein Befehl ausführt, wie viele Positionsargumente er höchstens nimmt und welche Schalter er liest.
fn command(name: &str) -> Option<(Run, usize, Vec<&'static str>)> {
    const PICTURE: &[&str] = &["set", "mood", "look", "quality", "shaders"];
    const CAMERA: &[&str] = &["size", "orbit"];
    const WORLD: &[&str] = &["after", "brush"];
    const PATH: &[&str] = &["path", "fps", "from", "to"];
    let (run, most, switches): (Run, usize, &[&[&str]]) = match name {
        "shot" => (shot, 1, &[PICTURE, CAMERA, WORLD, &["eye", "out", "accumulate", "time"]]),
        "path" => {
            const OWN: &[&str] = &["out", "big", "mp4", "mp4-width", "crf", "accumulate", "time", "sun"];
            (path::run, 1, &[PICTURE, CAMERA, WORLD, PATH, OWN])
        }
        "bench" => {
            const OWN: &[&str] = &["eye", "seconds", "warmup", "sun", "wall", "window", "vsync", "json"];
            (bench::run, 1, &[PICTURE, CAMERA, WORLD, PATH, OWN])
        }
        // Ohne `WORLD`: Der Vergleichs-Renderer zeigt den Export selbst, jeder Unterschied zählte als Flimmern.
        "flicker" => (flicker::run, 1, &[PICTURE, CAMERA, PATH, &["reference", "json", "map"]]),
        // Die Kamera steht in der Drehliste.
        "film" => {
            const OWN: &[&str] = &["size", "list", "out", "samples", "only", "stills", "crf"];
            (film::run, 1, &[PICTURE, WORLD, OWN])
        }
        "glide" => {
            const OWN: &[&str] = &["size", "orbit", "to", "gap", "fps", "mp4", "crf", "curve", "timings", "stills"];
            (glide::run, 1, &[PICTURE, OWN])
        }
        "steady" => (steady::run, usize::MAX, &[PATH, &["size", "orbit", "sections", "every", "json"]]),
        "side" => (side::run, 2, &[&["out", "width"]]),
        "synth" => (synth, 1, &[&["n"]]),
        _ => return None,
    };
    Some((run, most, switches.concat()))
}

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
    let Some((run, most, known)) = command(&cmd) else {
        eprintln!("{USAGE}");
        bail!("unbekannter Befehl `{cmd}`")
    };
    let args = Args::parse(raw, &cmd, most, &known).map_err(|e| anyhow::anyhow!("rr {cmd}: {e}"))?;
    run(&args).and_then(|()| renderer::gpu::check_errors())
}

fn synth(args: &Args) -> anyhow::Result<()> {
    let dir = args.positional.first().context("Zielordner fehlt")?;
    scene::synth::write(Path::new(dir), args.num("n", 256)?)?;
    println!("Synth-Szene: {dir}");
    Ok(())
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
        let target = args.vec3("look")?.context("--eye braucht --look x,y,z")?;
        camera.world_from_camera = glam::Mat4::from_cols_array(&scene::synth::look_at(eye.into(), target.into()));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> anyhow::Result<Args> {
        let mut words = line.split_whitespace().map(String::from);
        let name = words.next().unwrap();
        let (_, most, known) = command(&name).expect(line);
        Args::parse(words, &name, most, &known)
    }

    /// Ein Vertipper darf kein Bild mit Vorgabewerten ergeben.
    #[test]
    fn what_a_command_does_not_read_is_an_error() {
        for (line, hint) in [
            ("shot synth --out a.png --szie 800x600", "--szie gibt es hier nicht"),
            ("shot synth --out a.png --force --shaders x", "--force gibt es hier nicht"),
            ("shot synth --out a.png --timings", "--timings gibt es hier nicht"),
            ("glide a --to b --eye 1,2,3", "--eye gibt es hier nicht"),
            ("film a --list b.json --out c --orbit 1,2,3,4,5", "--orbit gibt es hier nicht"),
            ("flicker a --reference 8 --after b", "--after gibt es hier nicht"),
            ("flicker a --reference 8 --brush 1,2,3,0.1", "--brush gibt es hier nicht"),
            ("shot synth --out --size 8x8", "--out braucht einen Wert"),
            ("shot synth --out", "--out braucht einen Wert"),
            ("shot synth b --out a.png", "überzählig: b"),
            ("side a.png b.png c.png --out d.jpg", "überzählig: c.png"),
            ("path a --mp4 b.mp4 --eye 1,2,3 --look 4,5,6", "--eye gibt es hier nicht"),
        ] {
            let error = parse(line).err().expect(line).to_string();
            assert!(error.contains(hint), "{line}: {error}");
        }
    }

    /// Eine Angabe, die neben den anderen nichts bewirkt, darf keine Messung mit etwas anderem ergeben.
    #[test]
    fn what_has_no_effect_next_to_the_rest_is_an_error() {
        for (line, hint) in [
            ("bench a --window 1 --size 8x8", "--size verträgt sich nicht mit --window"),
            ("bench a --window 1 --eye 1,2,3 --look 4,5,6", "--eye verträgt sich nicht mit --window"),
            ("bench a --window 1 --after b", "--after verträgt sich nicht mit --window"),
            ("bench a --window 1 --brush 1,2,3,0.1", "--brush verträgt sich nicht mit --window"),
            ("bench a --vsync 1", "--vsync braucht --window 1"),
            ("bench a --window 0 --vsync 1", "--vsync braucht --window 1"),
            ("bench a --fps 30", "--fps braucht --path"),
            ("bench a --from 1", "--from braucht --path"),
            ("bench a --to 1", "--to braucht --path"),
            ("bench a --path fluss --eye 1,2,3 --look 4,5,6", "--eye verträgt sich nicht mit --path"),
            ("bench a --path fluss --orbit 1,2,3,4,5", "--orbit braucht --path kamera"),
            ("path a --mp4 b.mp4 --orbit 1,2,3,4,5", "--orbit braucht --path kamera"),
            ("flicker a --path fluss --orbit 1,2,3,4,5", "--orbit braucht --path kamera"),
            ("steady a --path fluss --orbit 1,2,3,4,5 b=c", "--orbit braucht --path kamera"),
            ("path a --path kamera --mp4 b.mp4 --from 1 --to 2", "--from verträgt sich nicht mit --path kamera"),
            ("shot a --out b.png --orbit 1,2,3,4,5 --eye 1,2,3 --look 4,5,6", "--orbit verträgt sich nicht mit --eye"),
            ("bench a --path kamera --from 1 --to 2", "--from verträgt sich nicht mit --path kamera"),
            ("flicker a --path kamera --from 1 --to 2", "--from verträgt sich nicht mit --path kamera"),
            ("steady a --path kamera --from 1 --to 2 b=c", "--from verträgt sich nicht mit --path kamera"),
            ("bench a --path kamera --seconds 10", "--path kamera braucht --to"),
            ("bench a --orbit 1,2,3,4,5 --eye 1,2,3 --look 4,5,6", "--orbit verträgt sich nicht mit --eye"),
            ("path a --out b --crf 18", "--crf braucht --mp4"),
            ("path a --out b --mp4-width 640", "--mp4-width braucht --mp4"),
            ("glide a --to b --crf 18", "--crf braucht --mp4"),
            ("path a --mp4 b.mp4 --big 1", "--big braucht --out"),
            ("glide a --to b --stills c --timings", "--timings verträgt sich nicht mit --stills"),
            ("glide a --to b --stills c --gap 1", "--gap verträgt sich nicht mit --stills"),
            ("glide a --to b --stills c --fps 30", "--fps verträgt sich nicht mit --stills"),
            ("glide a --to b --stills c --mp4 d.mp4", "--mp4 verträgt sich nicht mit --stills"),
            ("glide a --to b --stills c --curve d.csv", "--curve verträgt sich nicht mit --stills"),
            ("glide a --to b,c --stills d", "--stills zeigt nur einen Stand aus --to"),
            ("film a --list b.json --out c --stills 1 --crf 18", "--crf verträgt sich nicht mit --stills"),
        ] {
            let error = parse(line).err().expect(line).to_string();
            assert!(error.contains(hint), "{line}: {error}");
        }
    }

    /// Ein Kameraziel ohne Kamera und eine Güte mit Komma fielen sonst still weg.
    #[test]
    fn an_unknown_look_or_quality_is_an_error() {
        for (line, hint) in [
            ("shot a --out b.png --look 1,2,3", "--look x,y,z braucht --eye"),
            ("bench a --look 1,2,3", "--look x,y,z braucht --eye"),
            ("film a --list b.json --out c --look 1,2,3", "--look 1,2,3: bekannt sind"),
            ("glide a --to b --look 1,2,3", "--look 1,2,3: bekannt sind"),
            ("shot a --out b.png --quality film,spiel", "--quality film,spiel: bekannt sind"),
        ] {
            let error = parse(line).err().expect(line).to_string();
            assert!(error.contains(hint), "{line}: {error}");
        }
    }

    /// Je Skript und je Zeile der README ein Aufruf, mit allem, was dort vorkommt.
    #[test]
    fn calls_in_use_are_accepted() {
        for line in [
            // shots.sh, motion.sh, clips.sh
            "shot 1337-nah --out a.png --size 1728x1052 --mood abend --set sun=0 --accumulate 16",
            "path 1337-nah --path fluss --mp4 a.mp4 --mp4-width 1728 --set stress=1 --set taa=0",
            "flicker 1337-nah --path fluss --from 2.0 --to 2.3 --reference 32 --json a.json --map a.png --set taa=1",
            "path 1337-nah --mp4 a.mp4 --crf 16 --path kamera --size 3456x2104 --orbit 17,10,20,2.27,0.45 --to 1 --time 3",
            // ab.py
            "shot a --orbit -3,2,5,0.1,0.4 --size 6016x3384 --set sun=0 --mood abend --look klar --quality film \
             --accumulate 8 --time 2 --after b,c --brush -1,2,3,0.1 --shaders d --out e.png",
            "glide a --orbit -3,2,5,0.1,0.4 --size 1728x1052 --set sun=0 --mood abend --look klar --quality film \
             --shaders d --to b --stills e",
            // README
            "shot a --out b.png --eye 1,2,3 --look -4,5,6",
            "bench a --seconds 10 --warmup 60",
            "bench a --window 1 --vsync 1 --wall 1 --path fluss --sun 5:40 --json b.json",
            "bench a --window 1 --seconds 6 --path fluss --json b.json --set stress=1",
            "bench a --window 0 --size 3456x2104 --seconds 5 --orbit 1,2,3,4,5",
            "bench a --path kamera --orbit 1,2,3,4,5 --to 5",
            "path a --path fluss --out b --big 1 --from 1 --to 2 --fps 30 --accumulate 4 --sun 5:40",
            "side a.png b.png --out c.jpg --width 1600",
            "synth a --n 256",
            "steady a --path fluss --size 1728x1052 alt=a.mp4 neu=b.mp4 --sections 0,5,9,14.5 --every 1 --json c.json",
            "film a --quality film --mood abend --list b.json --out c --samples 48 --stills 1",
            "glide a --to b,c --gap 2.5 --fps 60 --mp4 d.mp4 --crf 18 --curve e.csv --timings",
        ] {
            assert!(parse(line).is_ok(), "{line}: {}", parse(line).err().unwrap());
        }
    }

    #[test]
    fn usage_names_every_switch() {
        for name in ["shot", "path", "bench", "flicker", "film", "glide", "steady", "side", "synth"] {
            for key in command(name).unwrap().2 {
                assert!(USAGE.contains(&format!("--{key}")), "{name}: --{key} fehlt");
            }
        }
    }
}
