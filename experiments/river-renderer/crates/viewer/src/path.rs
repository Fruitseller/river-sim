//! Kamerafahrten (`paths/*.json`): Stützpunkte in Orbit-Größen, ausgedrückt
//! RELATIV zu den Kameras der drei Exporte einer Welt und zu ihrem Hauptlauf,
//! damit dieselbe Datei für jede Welt gilt. `resolve` rechnet daraus je Bild
//! einen absoluten Orbit; `rr path --resolved datei.json` schreibt diese
//! Tabelle, mit der sich dieselbe Fahrt in Godot nachstellen lässt.
//!
//! Werte eines Stützpunkts:
//! - `target`: `{"view": "nah"}` Ziel jener Export-Kamera, oder `{"river": s}`
//!   Punkt auf dem Hauptlauf, `s` Fluss-Strecke ab der Stelle nächst dem Ziel der
//!   Nahsicht, in Abständen der Nahsicht, positiv flussab.
//! - `dist`, `yaw`, `pitch`: Zahl oder `{"view": …, "times": 1, "plus": 0}`;
//!   `yaw` auch `{"river": w}`: Blick flussab, um `w` gedreht. Ohne `plus`
//!   dreht `yaw` den kürzeren Weg.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use glam::{Vec2, Vec3};
use renderer::Camera;
use renderer::orbit::{Ground, Orbit};
use serde::Deserialize;

use crate::Args;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathFile {
    name: String,
    #[serde(default, rename = "doc")]
    _doc: String,
    fps: u32,
    keys: Vec<Key>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    t: f32,
    target: Target,
    dist: Value,
    yaw: Value,
    pitch: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Target {
    View(String),
    River(f32),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Value {
    Number(f32),
    #[serde(rename_all = "lowercase")]
    View {
        view: String,
        #[serde(default = "one")]
        times: f32,
        plus: Option<f32>,
    },
    River {
        river: f32,
    },
}

fn one() -> f32 {
    1.0
}

/// Ein Lauf als Polylinie mit Bogenlänge, Quelle → Mündung.
struct River {
    points: Vec<Vec2>,
    arc: Vec<f32>,
    /// Bogenlänge der Stelle nächst dem Ziel der Nahsicht.
    zero: f32,
}

impl River {
    fn new(points: Vec<Vec2>, near: Vec2) -> River {
        let mut arc = vec![0.0];
        for w in points.windows(2) {
            arc.push(arc[arc.len() - 1] + w[0].distance(w[1]));
        }
        let k = (0..points.len()).min_by(|&a, &b| points[a].distance(near).total_cmp(&points[b].distance(near)));
        let zero = arc[k.unwrap_or(0)];
        River { points, arc, zero }
    }

    /// Hauptlauf: größter Abfluss unter den Läufen, die der Nahsicht näher
    /// kommen als deren Kameraabstand.
    fn main(scene: &scene::Scene, near: &Orbit) -> Option<River> {
        let xz = scene.buffers.get("sim_meander_world")?.f32s().ok()?;
        let discharge = scene.buffers.get("sim_meander_discharge")?.f32s().ok()?;
        let starts = scene.buffers.get("sim_meander_strip_starts")?.indices().ok()?;
        let target = Vec2::new(near.target.x, near.target.z);
        let points: Vec<Vec2> = xz.as_chunks::<2>().0.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        starts
            .windows(2)
            .map(|w| w[0] as usize..w[1] as usize)
            .filter(|r| r.len() > 8 && points[r.clone()].iter().any(|p| p.distance(target) < near.dist))
            .max_by(|a, b| {
                let q = |r: &std::ops::Range<usize>| discharge[r.clone()].iter().copied().fold(0.0, f32::max);
                q(a).total_cmp(&q(b))
            })
            .map(|r| River::new(points[r].to_vec(), target))
    }

    fn raw(&self, s: f32) -> Vec2 {
        let s = s.clamp(0.0, self.arc[self.arc.len() - 1]);
        let k = self.arc.partition_point(|&a| a <= s).clamp(1, self.arc.len() - 1);
        let t = (s - self.arc[k - 1]) / (self.arc[k] - self.arc[k - 1]).max(1e-6);
        self.points[k - 1].lerp(self.points[k], t)
    }

    /// Über ±`window` geglättet: die Kamera folgt dem Tal, nicht jedem Bogen.
    fn at(&self, s: f32, window: f32) -> Vec2 {
        let (mut sum, mut weight) = (Vec2::ZERO, 0.0);
        for k in -12..=12 {
            let u = k as f32 / 12.0;
            let w = (1.0 - u * u).powi(2);
            sum += self.raw(self.zero + s + u * window) * w;
            weight += w;
        }
        sum / weight
    }

    /// Gier, mit der die Kamera flussab blickt: Richtung über eine Strecke von
    /// `reach`, also der Zug des Tals, nicht die Tangente im Bogen.
    fn yaw(&self, s: f32, window: f32, reach: f32) -> f32 {
        let d = self.at(s + 0.6 * reach, window) - self.at(s - 0.4 * reach, window);
        (-d.x).atan2(-d.y)
    }
}

/// Stetig differenzierbare Interpolation ohne Überschwinger (Fritsch-Carlson),
/// Steigung 0 an beiden Enden: die Fahrt fährt weich an und hält weich.
fn interpolate(ts: &[f32], vs: &[f32], t: f32) -> f32 {
    let n = ts.len();
    if n == 1 || t <= ts[0] {
        return vs[0];
    }
    if t >= ts[n - 1] {
        return vs[n - 1];
    }
    let slope = |k: usize| (vs[k + 1] - vs[k]) / (ts[k + 1] - ts[k]);
    let tangent = |k: usize| {
        if k == 0 || k == n - 1 {
            return 0.0;
        }
        let (a, b) = (slope(k - 1), slope(k));
        if a * b <= 0.0 {
            return 0.0;
        }
        let (h0, h1) = (ts[k] - ts[k - 1], ts[k + 1] - ts[k]);
        let (w1, w2) = (2.0 * h1 + h0, h1 + 2.0 * h0);
        (w1 + w2) / (w1 / a + w2 / b)
    };
    let k = ts.partition_point(|&x| x <= t) - 1;
    let h = ts[k + 1] - ts[k];
    let u = (t - ts[k]) / h;
    let (u2, u3) = (u * u, u * u * u);
    vs[k] * (2.0 * u3 - 3.0 * u2 + 1.0)
        + tangent(k) * h * (u3 - 2.0 * u2 + u)
        + vs[k + 1] * (3.0 * u2 - 2.0 * u3)
        + tangent(k + 1) * h * (u3 - u2)
}

/// Gauß-Glättung einer Reihe, `sigma` in Bildern.
fn smooth(v: &[f32], sigma: f32) -> Vec<f32> {
    let r = (sigma * 3.0).ceil() as i64;
    (0..v.len() as i64)
        .map(|i| {
            let (mut s, mut w) = (0.0, 0.0);
            for d in -r..=r {
                let g = (-0.5 * (d as f32 / sigma).powi(2)).exp();
                s += v[(i + d).clamp(0, v.len() as i64 - 1) as usize] * g;
                w += g;
            }
            s / w
        })
        .collect()
}

pub struct Fahrt {
    pub name: String,
    pub fps: u32,
    pub frames: Vec<Orbit>,
}

/// Rechnet die Datei auf eine Welt um: `views` liefert den Orbit je Export-Name.
fn resolve(
    file: &PathFile,
    fps: u32,
    views: &dyn Fn(&str) -> anyhow::Result<Orbit>,
    river: Option<&River>,
    ground: &Ground,
) -> anyhow::Result<Fahrt> {
    let near = views("nah")?;
    let window = 0.35 * near.dist;
    let need_river = || river.context("die Fahrt braucht einen Fluss-Lauf (sim_meander_*), der Export hat keinen");
    let ts: Vec<f32> = file.keys.iter().map(|k| k.t).collect();
    anyhow::ensure!(ts.windows(2).all(|w| w[0] < w[1]) && !ts.is_empty(), "Zeiten müssen steigen");

    // Ziel = Mischung der Anker beider Nachbar-Stützpunkte; auf dem Fluss läuft
    // dabei die Bogenlänge weiter, statt dass die Kamera Bögen abkürzt.
    let mut arcs: Vec<Option<f32>> = Vec::new();
    let mut anchors: Vec<Vec2> = Vec::new();
    for k in &file.keys {
        let (arc, p) = match &k.target {
            Target::View(v) => (None, views(v)?.target),
            Target::River(s) => {
                need_river()?;
                (Some(s * near.dist), Vec3::ZERO)
            }
        };
        arcs.push(arc);
        anchors.push(Vec2::new(p.x, p.z));
    }
    let hold = |k: usize| {
        let nearest = (0..arcs.len()).filter(|&j| arcs[j].is_some()).min_by_key(|&j| j.abs_diff(k));
        nearest.and_then(|j| arcs[j]).unwrap_or(0.0)
    };
    let arc_values: Vec<f32> = (0..arcs.len()).map(hold).collect();

    let scalar = |v: &Value, get: fn(&Orbit) -> f32| -> anyhow::Result<f32> {
        Ok(match v {
            Value::Number(x) => *x,
            Value::View { view, times, plus } => get(&views(view)?) * times + plus.unwrap_or(0.0),
            Value::River { .. } => bail!("`river` gilt nur für target und yaw"),
        })
    };
    let (mut dist, mut yaw, mut pitch) = (Vec::new(), Vec::<f32>::new(), Vec::new());
    for (j, k) in file.keys.iter().enumerate() {
        dist.push(scalar(&k.dist, |o| o.dist)?.max(0.1).ln());
        pitch.push(scalar(&k.pitch, |o| o.pitch)?);
        let mut y = match &k.yaw {
            Value::River { river: w } => need_river()?.yaw(arc_values[j], window, near.dist) + w,
            v => scalar(v, |o| o.yaw)?,
        };
        let literal = matches!(k.yaw, Value::View { plus: Some(_), .. } | Value::Number(_));
        if let Some(last) = yaw.last().filter(|_| !literal) {
            y -= ((y - last) / std::f32::consts::TAU).round() * std::f32::consts::TAU;
        }
        yaw.push(y);
    }

    let count = (ts[ts.len() - 1] * fps as f32).round() as usize + 1;
    // Zwischen zwei Fluss-Stützpunkten dreht sich der Blick mit dem Fluss mit.
    let river_turn: Vec<Option<f32>> =
        file.keys.iter().map(|k| if let Value::River { river } = k.yaw { Some(river) } else { None }).collect();
    let mut river_yaw: Vec<f32> = Vec::with_capacity(count);
    for f in 0..count {
        let s = interpolate(&ts, &arc_values, f as f32 / fps as f32);
        let mut y = river.map_or(0.0, |r| r.yaw(s, window, near.dist));
        let last = river_yaw.last().copied().or(yaw.first().copied()).unwrap_or(0.0);
        y -= ((y - last) / std::f32::consts::TAU).round() * std::f32::consts::TAU;
        river_yaw.push(y);
    }
    let river_yaw = smooth(&river_yaw, 0.5 * fps as f32);

    let mut frames: Vec<Orbit> = (0..count)
        .map(|f| {
            let t = f as f32 / fps as f32;
            let on_river = river.map_or(Vec2::ZERO, |r| r.at(interpolate(&ts, &arc_values, t), window));
            let (mut target, mut turn) = (Vec2::ZERO, 0.0);
            for k in 0..ts.len() {
                let one_hot: Vec<f32> = (0..ts.len()).map(|j| (j == k) as u32 as f32).collect();
                let w = interpolate(&ts, &one_hot, t);
                target += w * if arcs[k].is_some() { on_river } else { anchors[k] };
                turn += w * river_turn[k].map_or(yaw[k], |offset| river_yaw[f] + offset);
            }
            let dist = interpolate(&ts, &dist, t).exp();
            Orbit {
                target: Vec3::new(target.x, ground.mean(target, 0.1 * dist), target.y),
                dist,
                yaw: turn,
                pitch: interpolate(&ts, &pitch, t),
            }
        })
        .collect();

    // Zielhöhe ruhig führen, dann den Blick anheben, wo Gelände im Weg steht.
    let sigma = 0.4 * fps as f32;
    let set = |frames: &mut Vec<Orbit>, v: Vec<f32>, put: fn(&mut Orbit, f32)| {
        frames.iter_mut().zip(v).for_each(|(o, v)| put(o, v));
    };
    let y = smooth(&frames.iter().map(|o| o.target.y).collect::<Vec<_>>(), sigma);
    set(&mut frames, y, |o, y| o.target.y = y);
    let lift: Vec<f32> = frames
        .iter()
        .map(|o| {
            let free = |d: &f32| ground.clear(&Orbit { pitch: o.pitch + d, ..*o }, 0.06 * o.dist);
            (0..120).map(|k| k as f32 * 0.01).find(free).unwrap_or(0.0)
        })
        .collect();
    let reach = (2.0 * sigma) as usize;
    let widest: Vec<f32> = (0..lift.len())
        .map(|i| lift[i.saturating_sub(reach)..(i + reach + 1).min(lift.len())].iter().copied().fold(0.0, f32::max))
        .collect();
    let pitch = frames.iter().zip(smooth(&widest, sigma)).map(|(o, l)| (o.pitch + l).min(1.5)).collect();
    set(&mut frames, pitch, |o, p| o.pitch = p);
    Ok(Fahrt { name: file.name.clone(), fps, frames })
}

impl Fahrt {
    /// `--path name|datei.json|kamera` (Vorgabe `fluss`), `--fps`, `--from`/`--to` in Sekunden.
    pub fn load(args: &Args, scene: &scene::Scene) -> anyhow::Result<Fahrt> {
        let name = args.opt("path").unwrap_or("fluss");
        if name == "kamera" {
            // Stehende Kamera (Export oder `--orbit`): `--to` Sekunden lang, sonst ein
            // Bild, als Tabelle für Standmessungen in Godot.
            let own = crate::orbit(args, scene)?.unwrap_or_else(|| Orbit::from_manifest(&scene.manifest));
            let fps: u32 = args.num("fps", 60)?;
            let count = (args.num("to", 0.0f32)? * fps as f32).round().max(1.0) as usize;
            return Ok(Fahrt { name: name.into(), fps, frames: vec![own; count] });
        }
        let file = if name.ends_with(".json") {
            PathBuf::from(name)
        } else {
            renderer::resources::paths().join(format!("{name}.json"))
        };
        let text = std::fs::read_to_string(&file).with_context(|| format!("Fahrt {} nicht lesbar", file.display()))?;
        let spec: PathFile = serde_json::from_str(&text).with_context(|| file.display().to_string())?;
        let dir = PathBuf::from(args.positional.first().context("Export-Ordner fehlt")?);
        let own = Orbit::from_manifest(&scene.manifest);
        let has_orbit = !scene.manifest.camera.orbit.is_null();
        let views = |view: &str| -> anyhow::Result<Orbit> {
            if !has_orbit {
                return Ok(own); // Synth-Szene: eine Kamera für alles
            }
            let base = dir.canonicalize()?;
            let stem =
                base.file_name().and_then(|n| n.to_str()).and_then(|n| n.rsplit_once('-')).map(|(world, _)| world);
            let sibling = base.with_file_name(format!("{}-{view}", stem.unwrap_or_default()));
            let m = scene::Manifest::read(&sibling.join("manifest.json"))
                .with_context(|| format!("Kamera `{view}`: Export {} fehlt", sibling.display()))?;
            Ok(Orbit::from_manifest(&m))
        };
        let river = River::main(scene, &views("nah")?);
        let mut fahrt = resolve(&spec, args.num("fps", spec.fps)?, &views, river.as_ref(), &Ground::new(scene)?)?;
        let fps = fahrt.fps as f32;
        let from = (args.num("from", 0.0)? * fps).round() as usize;
        let to = args.num("to", f32::MAX)? * fps;
        fahrt.frames = fahrt
            .frames
            .into_iter()
            .enumerate()
            .filter(|&(k, _)| k >= from && k as f32 <= to)
            .map(|(_, o)| o)
            .collect();
        anyhow::ensure!(!fahrt.frames.is_empty(), "kein Bild zwischen --from und --to");
        Ok(fahrt)
    }

    pub fn seconds(&self) -> f32 {
        self.frames.len() as f32 / self.fps as f32
    }

    /// Schreibt `--resolved datei.json`, falls verlangt.
    fn save_table(&self, args: &Args, lens: &Camera) -> anyhow::Result<()> {
        if let Some(file) = args.opt("resolved") {
            std::fs::write(file, serde_json::to_string_pretty(&self.table(lens))?)?;
            println!("{file}: {} Orbits", self.frames.len());
        }
        Ok(())
    }

    /// Absolute Orbit-Tabelle je Bild, zum Nachfahren in Godot
    /// (`cam_target`, `cam_dist`, `cam_yaw`, `cam_pitch`).
    fn table(&self, lens: &Camera) -> serde_json::Value {
        let row = |(k, o): (usize, &Orbit)| {
            serde_json::json!({
                "t": k as f32 / self.fps as f32, "target": o.target.to_array(),
                "dist": o.dist, "yaw": o.yaw, "pitch": o.pitch,
            })
        };
        serde_json::json!({
            "name": self.name, "fps": self.fps, "fov_y_deg": lens.fov_y.to_degrees(),
            "frames": self.frames.iter().enumerate().map(row).collect::<Vec<_>>(),
        })
    }
}

/// Nur die Tabelle, ohne GPU.
fn resolved_only(args: &Args) -> anyhow::Result<()> {
    if args.opt("resolved").is_none() {
        bail!("nichts zu tun: --out ordner, --mp4 datei oder --resolved datei.json angeben");
    }
    let scene = args.scene()?;
    Fahrt::load(args, &scene)?.save_table(args, &Camera::from_scene(&scene.manifest.camera))
}

/// Clips erscheinen in dieser Breite; volle Größe nur mit `--mp4-width`.
const CLIP_WIDTH: u32 = 1728;
/// Einzelbilder ohne `--big 1` höchstens so viele GB (rund 2 Byte je Pixel als PNG).
const FRAMES_MAX_GB: f64 = 1.0;

/// Bildfolge als H.264 über ffmpeg; Bilder gehen roh in die Pipe.
pub struct Mp4 {
    child: std::process::Child,
    file: PathBuf,
}

impl Mp4 {
    pub fn start(file: &Path, size: [u32; 2], fps: u32, width: u32, crf: u32) -> anyhow::Result<Mp4> {
        if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let child = std::process::Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba"])
            .args(["-s", &format!("{}x{}", size[0], size[1]), "-r", &fps.to_string(), "-i", "-"])
            .args(["-vf", &format!("scale={width}:-2:flags=area:out_color_matrix=bt709:out_range=tv")])
            .args(["-c:v", "libx264", "-preset", "medium", "-crf", &crf.to_string()])
            .args(["-pix_fmt", "yuv420p"])
            .args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"])
            .args(["-movflags", "+faststart"])
            .arg(file)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .context("ffmpeg nicht startbar (installieren: brew install ffmpeg); Bildfolge geht ohne: --out ordner")?;
        Ok(Mp4 { child, file: file.into() })
    }

    pub fn push(&mut self, rgba: &[u8]) -> anyhow::Result<()> {
        use std::io::Write;
        self.child.stdin.as_mut().expect("Pipe").write_all(rgba).context("ffmpeg bricht ab")
    }

    pub fn finish(mut self) -> anyhow::Result<()> {
        drop(self.child.stdin.take());
        anyhow::ensure!(self.child.wait()?.success(), "ffmpeg: Fehler beim Schreiben von {}", self.file.display());
        println!("{}", self.file.display());
        Ok(())
    }
}

/// `rr path`: Fahrt als Bildfolge (`--out ordner`) und/oder MP4 (`--mp4 datei`,
/// 1728 breit, crf 23; braucht keine Einzelbilder). `--out` schreibt PNGs, die
/// der Aufrufer wieder löscht; ganze Fahrten nur mit `--big 1`.
pub fn run(args: &Args) -> anyhow::Result<()> {
    if args.opt("out").is_none() && args.opt("mp4").is_none() {
        return resolved_only(args);
    }
    let _lock = crate::lock::heavy()?;
    let (gpu, mut renderer, offscreen, lens) = crate::offscreen_renderer(args)?;
    let fahrt = Fahrt::load(args, renderer.scene())?;
    let (out, mp4) = (args.opt("out").map(PathBuf::from), args.opt("mp4").map(PathBuf::from));
    fahrt.save_table(args, &lens)?;
    let size = renderer.size();
    let gb = fahrt.frames.len() as f64 * size[0] as f64 * size[1] as f64 * 2.0 / 1e9;
    anyhow::ensure!(
        out.is_none() || gb <= FRAMES_MAX_GB || args.num("big", 0)? != 0,
        "{} Einzelbilder brauchen rund {gb:.0} GB: --from/--to eingrenzen, --mp4 nehmen oder --big 1",
        fahrt.frames.len()
    );
    let mut video = match &mp4 {
        Some(f) => Some(Mp4::start(
            f,
            size,
            fahrt.fps,
            args.num("mp4-width", CLIP_WIDTH.min(size[0]) & !1)?,
            args.num("crf", 23)?,
        )?),
        None => None,
    };
    let dt = 1.0 / fahrt.fps as f32;
    // `--time s`: Bildzeit am Anfang, damit Wind, Wolken und Wasser über Schnitte weiterlaufen.
    let start: f32 = args.num("time", 0.0)?;
    let samples: u32 = args.num("accumulate", 0)?;
    // `--sun von:bis`: die Sonne wandert über die Fahrt.
    let sun = args.sun_path()?;
    let elevation = |f: usize| sun.map(|[a, b]| a + (b - a) * f as f32 / (fahrt.frames.len() - 1).max(1) as f32);
    if let Some(e) = elevation(0) {
        renderer.switches.set("sun_elevation", e).map_err(anyhow::Error::msg)?;
    }
    crate::settle(&gpu, &mut renderer, &fahrt.frames[0].camera(&lens), start, &offscreen);
    for (f, o) in fahrt.frames.iter().enumerate() {
        renderer.focus = o.dist;
        if let Some(e) = elevation(f) {
            renderer.switches.set("sun_elevation", e).map_err(anyhow::Error::msg)?;
        }
        if samples > 0 {
            renderer.start_accumulation();
        }
        for _ in 0..samples.max(1) {
            renderer.render(&gpu, &o.camera(&lens), start + f as f32 * dt, dt, &offscreen.view);
        }
        let rgba = offscreen.read(&gpu);
        if let Some(v) = &mut video {
            v.push(&rgba)?;
        }
        if let Some(dir) = &out {
            crate::save_png(&dir.join(format!("{f:04}.png")), size, rgba)?;
        }
    }
    println!("{}: {} Bilder, {:.1} s, {}×{}", fahrt.name, fahrt.frames.len(), fahrt.seconds(), size[0], size[1]);
    video.map_or(Ok(()), Mp4::finish)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn views(name: &str) -> anyhow::Result<Orbit> {
        Ok(match name {
            "nah" => Orbit { target: Vec3::new(0.0, 1.0, 3.0), dist: 10.0, yaw: 0.0, pitch: 0.5 },
            _ => Orbit { target: Vec3::new(5.0, 1.0, 5.0), dist: 50.0, yaw: 0.7, pitch: 0.6 },
        })
    }

    fn file(name: &str) -> PathFile {
        let path = renderer::resources::paths().join(name);
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// Die mitgelieferten Fahrten lösen sich auf, beginnen auf dem Fluss, enden
    /// auf der Übersicht und ruckeln nicht.
    #[test]
    fn shipped_paths_resolve_smoothly() {
        // Lauf in Richtung +x, mit Mäandern.
        let points = (0..200).map(|k| Vec2::new(k as f32 * 0.5 - 50.0, (k as f32 * 0.3).sin() * 2.0)).collect();
        let river = River::new(points, Vec2::new(0.0, 3.0));
        let fahrt = resolve(&file("fluss.json"), 60, &views, Some(&river), &Ground::flat(1.0)).unwrap();
        assert_eq!(fahrt.frames.len(), 20 * 60 + 31);
        let (first, last) = (fahrt.frames[0], fahrt.frames[fahrt.frames.len() - 1]);
        assert!(first.target.z.abs() < 2.0 && first.target.x < 0.0, "{first:?}");
        // Blick flussab (+x): die Kamera steht flussauf vom Ziel.
        assert!(first.eye().x < first.target.x, "{first:?}");
        assert!((last.target - Vec3::new(5.0, 1.0, 5.0)).length() < 1e-3 && (last.dist - 50.0).abs() < 1e-2);
        for w in fahrt.frames.windows(3) {
            let jerk = (w[2].eye() - 2.0 * w[1].eye() + w[0].eye()).length() / w[1].dist;
            assert!(jerk < 0.002, "{jerk} bei {:?}", w[1]);
        }
        let fahrt = resolve(&file("umkreisung.json"), 60, &views, None, &Ground::flat(1.0)).unwrap();
        let turn = fahrt.frames[fahrt.frames.len() - 1].yaw - fahrt.frames[0].yaw;
        assert!((turn - std::f32::consts::TAU).abs() < 1e-3, "{turn}");
    }

    #[test]
    fn interpolation_hits_keys_without_overshoot() {
        let (ts, vs) = ([0.0, 1.0, 2.0, 4.0], [1.0, 1.0, 3.0, 3.5]);
        for (t, v) in ts.iter().zip(vs) {
            assert!((interpolate(&ts, &vs, *t) - v).abs() < 1e-6);
        }
        let mut last = 0.0;
        for k in 0..=400 {
            let v = interpolate(&ts, &vs, k as f32 / 100.0);
            assert!((1.0..=3.5001).contains(&v) && v >= last - 1e-5, "{k}: {v}");
            last = v;
        }
    }
}
