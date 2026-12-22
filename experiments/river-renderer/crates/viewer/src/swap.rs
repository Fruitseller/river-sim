//! `rr swap`: Was springt, wenn der gezeigte Weltstand wechselt? Prüfstand für M2/M3
//! (docs/LIVE_PLAN.md): eine Folge von Ständen (`exports/folge-*`, `folge.json`) bei
//! stehender Kamera, jeder Stand `HOLD` Sekunden, die Bildzeit läuft über den Wechsel weiter.
//!
//! Je Wechsel A → B, in Prozent der Pixel jeder Gruppe:
//! - `sprung`: Die Helligkeit des ersten Bilds von B liegt um mehr als `VISIBLE` außerhalb
//!   dessen, was A an dieser Stelle in seiner letzten Sekunde gezeigt hat. Strömung, Wellen und
//!   Wind bewegen sich in dieser Spanne und zählen deshalb nicht.
//! - `rauschen`: dasselbe mit A selbst, eine Sekunde früher. Das ist die Untergrenze.
//! - `netto`: Sprung − Rauschen, DIE Zahl für den Vergleich zweier Fassungen.
//! - `schritt`: größter Anteil, der sich binnen `WATCH` Bildern von einem Bild zum nächsten
//!   sichtbar ändert. Bei hartem Tausch das erste Bild; eine Überblendung senkt ihn, während
//!   `sprung` gleich bleibt. Ein Gedächtnis (Bäume, Flussarme) senkt beide.
//!
//! Die Gruppe folgt aus der Klasse vor und nach dem Wechsel (`group`): „neu“ und „weg“ sind
//! Pflanzen bzw. Binnenwasser, die an diesem Pixel erst seit B bzw. nur in A stehen.
//! Getauscht wird wie im Spiel: Der neue Renderer kennt die Bäume des alten
//! (`Renderer::carry`), rechnet seine Felder vorher und setzt dessen Bild fort
//! (`Renderer::continue_from`). `--cold 1` lässt das weg, sein Verlauf beginnt
//! leer. `--twin 1` tauscht den ersten Stand gegen sich selbst: Alles, was dann springt, kommt
//! vom Tausch und nicht von der Welt.
//!
//! Böen sind aus, sonst mischt sich ihre Front hinein (`--set wind_gust=1` holt sie zurück).

use std::path::{Path, PathBuf};

use anyhow::Context;
use glam::Vec3;
use renderer::orbit::Ground;
use renderer::passes::probe::FORWARD;
use renderer::{Camera, Gpu, Offscreen, Renderer};
use serde::Deserialize;

use crate::Args;
use crate::flicker::{VISIBLE, luma};

const FPS: u32 = 60;
/// Sekunden je Stand; die letzte davon gibt die Spanne.
const HOLD: u32 = 3;
/// So viele Bilder nach dem Wechsel zählt `schritt` (länger als jede geplante Blende).
const WATCH: u32 = 50;
/// Jedes wievielte Bild der letzten Sekunde in die Spanne eingeht.
const EVERY: u32 = 3;

#[derive(Deserialize)]
struct Folge {
    staende: Vec<State>,
}

#[derive(Deserialize, Clone)]
struct State {
    jahr: f64,
    ordner: String,
}

/// Was an einem Pixel steht, grob genug für die Tabelle.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Sky,
    Ground,
    Rock,
    Plant,
    River,
    Sea,
}

const GROUPS: [&str; 11] = [
    "Gelände",
    "Fels",
    "Pflanzen",
    "– bleiben",
    "– neu",
    "– weg",
    "Binnenwasser",
    "– bleibt",
    "– neu",
    "– weg",
    "Land gesamt",
];
/// Schlüssel im JSON, gleiche Reihenfolge.
const KEYS: [&str; 11] = [
    "ground",
    "rock",
    "plants",
    "plants_stay",
    "plants_new",
    "plants_gone",
    "river",
    "river_stays",
    "river_new",
    "river_gone",
    "land",
];
const LAND: usize = 10;

/// Zeilen der Tabelle, in die ein Pixel zählt; leer = Himmel oder Meer.
fn group(before: Kind, now: Kind) -> &'static [usize] {
    use Kind::*;
    match (before, now) {
        (Sky | Sea, Sky | Sea) => &[],
        (River, River) => &[6, 7, LAND],
        (_, River) => &[6, 8, LAND],
        (River, _) => &[6, 9, LAND],
        (Plant, Plant) => &[2, 3, LAND],
        (_, Plant) => &[2, 4, LAND],
        (Plant, _) => &[2, 5, LAND],
        (Rock, _) | (_, Rock) => &[1, LAND],
        _ => &[0, LAND],
    }
}

/// Kleinste und größte Helligkeit je Pixel über die letzte Sekunde eines Stands.
#[derive(Clone)]
struct Span {
    low: Vec<f32>,
    high: Vec<f32>,
}

impl Span {
    fn new(image: &[f32]) -> Span {
        Span { low: image.to_vec(), high: image.to_vec() }
    }

    fn add(&mut self, image: &[f32]) {
        for ((low, high), &v) in self.low.iter_mut().zip(&mut self.high).zip(image) {
            (*low, *high) = (low.min(v), high.max(v));
        }
    }

    /// Um wie viel `v` außerhalb der Spanne liegt.
    fn beyond(&self, k: usize, v: f32) -> f32 {
        (self.low[k] - v).max(v - self.high[k]).max(0.0)
    }
}

/// Alles, was vom alten Stand für den Vergleich übrig bleibt.
struct Old {
    year: f64,
    kinds: Vec<Kind>,
    span: Span,
    last: Vec<f32>,
    earlier: Vec<f32>,
    renderer: Renderer,
}

#[derive(Clone, Copy, Default)]
struct Sums {
    pixels: f64,
    jump: f64,
    noise: f64,
    /// Bild zu Bild, ohne Spanne: der alte, einfache Vergleich.
    raw: f64,
}

/// Erstes Bild von B gegen A.
fn judge(
    old: &[Kind],
    span: &Span,
    [last, earlier]: [&[f32]; 2],
    first: &[f32],
    kinds: &[Kind],
) -> [Sums; GROUPS.len()] {
    let mut sums = [Sums::default(); GROUPS.len()];
    for (k, &v) in first.iter().enumerate() {
        let over = |d: f32| (d > VISIBLE) as u32 as f64;
        for &g in group(old[k], kinds[k]) {
            sums[g].pixels += 1.0;
            sums[g].jump += over(span.beyond(k, v));
            sums[g].noise += over(span.beyond(k, earlier[k]));
            sums[g].raw += over((v - last[k]).abs());
        }
    }
    sums
}

/// Anteil (%) sichtbar geänderter Pixel zwischen zwei Bildern, je Gruppe.
fn step(from: &[f32], to: &[f32], before: &[Kind], now: &[Kind]) -> [f64; GROUPS.len()] {
    let mut sums = [[0.0; 2]; GROUPS.len()];
    for (k, (a, b)) in from.iter().zip(to).enumerate() {
        for &g in group(before[k], now[k]) {
            sums[g][0] += 1.0;
            sums[g][1] += ((a - b).abs() > VISIBLE) as u32 as f64;
        }
    }
    sums.map(|[n, v]| 100.0 * v / f64::max(n, 1.0))
}

/// Klasse je AUSGABE-Pixel aus den Prüfwerten in interner Auflösung.
fn kinds(renderer: &Renderer, gpu: &Gpu, camera: &Camera, ground: &Ground) -> Vec<Kind> {
    let probe = renderer.probe(gpu);
    let ([w, h], [iw, ih]) = (renderer.size(), renderer.internal_size());
    let half = (camera.fov_y * 0.5).tan();
    let class = |name| renderer::targets::class_id(name);
    let (rock, plant, water) = (class("rock"), class("vegetation"), class("water"));
    let inner: Vec<Kind> = probe
        .iter()
        .enumerate()
        .map(|(k, &[_, _, z, id])| match id as u32 {
            0 => Kind::Sky,
            id if id == rock => Kind::Rock,
            id if id == plant => Kind::Plant,
            id if id == FORWARD || id == water => {
                let (x, y) = ((k as u32 % iw) as f32 + 0.5, (k as u32 / iw) as f32 + 0.5);
                let ray = Vec3::new(
                    (2.0 * x / iw as f32 - 1.0) * half * w as f32 / h as f32,
                    (1.0 - 2.0 * y / ih as f32) * half,
                    -1.0,
                );
                if ground.is_sea(camera.world_from_camera.transform_point3(ray * z)) { Kind::Sea } else { Kind::River }
            }
            _ => Kind::Ground,
        })
        .collect();
    (0..w * h).map(|k| inner[((k / w * ih / h) * iw + k % w * iw / w) as usize]).collect()
}

/// Ausgeblichenes Bild, darüber jeder Sprung in der Farbe seiner Gruppe.
fn map(old: &Old, first: &[f32], kinds: &[Kind]) -> Vec<u8> {
    let color = |k: usize| match group(old.kinds[k], kinds[k]) {
        [6, ..] => [40, 120, 255],
        [_, 4, _] => [60, 230, 60],
        [_, 5, _] => [255, 60, 200],
        [2, ..] => [240, 200, 40],
        [1, ..] => [255, 90, 30],
        _ => [255, 255, 255],
    };
    first
        .iter()
        .enumerate()
        .flat_map(|(k, &v)| {
            let grey = (v * 0.35) as u8;
            let land = !group(old.kinds[k], kinds[k]).is_empty();
            let [r, g, b] = if land && old.span.beyond(k, v) > VISIBLE { color(k) } else { [grey; 3] };
            [r, g, b, 255]
        })
        .collect()
}

pub fn run(args: &Args) -> anyhow::Result<()> {
    let _lock = crate::lock::heavy()?;
    let dir = PathBuf::from(args.positional.first().context("Ordner der Folge fehlt (mit folge.json)")?);
    let text = std::fs::read_to_string(dir.join("folge.json")).with_context(|| dir.display().to_string())?;
    let mut states = serde_json::from_str::<Folge>(&text)?.staende;
    let twin = args.num("twin", 0)? != 0;
    if twin {
        states = vec![states[0].clone(); 2];
    }
    let cold = args.num("cold", 0)? != 0;
    states.truncate(args.num("max", usize::MAX)?);
    anyhow::ensure!(states.len() > 1, "mindestens zwei Stände nötig");
    let size = args.size([3456, 2104])?;
    let mut switches = crate::still_switches(args)?;
    if !args.sets.iter().any(|s| s.starts_with("wind_gust")) {
        switches.set("wind_gust", 0.0).map_err(anyhow::Error::msg)?;
    }
    let gpu = Gpu::headless()?;
    let target = Offscreen::new(&gpu.device, size);
    let dt = 1.0 / FPS as f32;
    let mut camera: Option<Camera> = None;
    let mut old: Option<Old> = None;
    let mut memory = scene::Memory::default();
    let mut rows = Vec::new();
    println!(
        "Standwechsel in {}: {}×{}, {HOLD} s je Stand, sichtbar ab {VISIBLE} von 255 | {}",
        dir.display(),
        size[0],
        size[1],
        switches.describe()
    );
    for (n, state) in states.iter().enumerate() {
        let scene = scene::Scene::load(dir.join(&state.ordner)).with_context(|| state.ordner.clone())?;
        // Die Kamera des ersten Stands für alle: `--orbit` stünde sonst auf dessen Gelände.
        if camera.is_none() {
            camera = Some(crate::camera(args, &scene)?);
        }
        let camera = camera.expect("gerade gesetzt");
        let ground = Ground::new(&scene)?;
        let carry = old.as_ref().filter(|_| !cold).map(|old| old.renderer.carry());
        let (set, shaders) = (switches.clone(), args.shader_dir());
        if cold {
            memory = Default::default();
        }
        let mut renderer =
            Renderer::following(&gpu, scene, set, &shaders, Offscreen::FORMAT, size, carry, &mut memory)?;
        let start = n as u32 * HOLD * FPS;
        match &old {
            Some(old) => {
                renderer.first_frame(&gpu, &camera);
                if cold {
                    renderer.mark_history_lost();
                } else {
                    renderer.continue_from(&old.renderer);
                }
            }
            None => crate::settle(&gpu, &mut renderer, &camera, start as f32 * dt, &target),
        }
        renderer.render(&gpu, &camera, start as f32 * dt, dt, &target.view);
        let first = luma(&target.read(&gpu));
        let kinds = kinds(&renderer, &gpu, &camera, &ground);
        let mut draw = |f: u32| {
            renderer.render(&gpu, &camera, (start + f) as f32 * dt, dt, &target.view);
            luma(&target.read(&gpu))
        };

        let judged = old.as_ref().map(|old| {
            (
                judge(&old.kinds, &old.span, [&old.last, &old.earlier], &first, &kinds),
                step(&old.last, &first, &old.kinds, &kinds),
            )
        });
        if let (Some(old), Some(out)) = (&old, args.opt("maps")) {
            let file = Path::new(out).join(format!("{:.0}-{:.0}.png", old.year, state.jahr));
            crate::save_png(&file, size, map(old, &first, &kinds))?;
        }
        let (mut largest, mut calm) = (judged.map_or([0.0; GROUPS.len()], |j| j.1), [0.0; GROUPS.len()]);
        let (mut last, mut span, mut earlier) = (first, None::<Span>, Vec::new());
        for f in 1..HOLD * FPS {
            let image = draw(f);
            if f < WATCH {
                let s = step(&last, &image, &kinds, &kinds);
                largest.iter_mut().zip(s).for_each(|(l, s)| *l = l.max(s));
                calm = s;
            }
            if f >= (HOLD - 1) * FPS && f.is_multiple_of(EVERY) || f + 1 == HOLD * FPS {
                match &mut span {
                    Some(span) => span.add(&image),
                    None => span = Some(Span::new(&image)),
                }
            }
            if f == (HOLD - 2) * FPS {
                earlier.clone_from(&image);
            }
            last = image;
        }
        if let (Some(old), Some((sums, _))) = (&old, judged) {
            report(old.year, state.jahr, &sums, &largest, &calm, &mut rows);
        }
        old = Some(Old { year: state.jahr, kinds, span: span.expect("letzte Sekunde"), last, earlier, renderer });
    }
    if let Some(file) = args.opt("json") {
        let json = serde_json::json!({
            "sequence": dir.file_name().map(|n| n.to_string_lossy()), "output": size, "hold_seconds": HOLD,
            "visible_above": VISIBLE, "switches": crate::switch_json(&switches), "rows": rows,
        });
        std::fs::write(file, serde_json::to_string_pretty(&json)?)?;
        println!("{file}");
    }
    Ok(())
}

fn report(
    from: f64,
    to: f64,
    sums: &[Sums; GROUPS.len()],
    largest: &[f64; GROUPS.len()],
    calm: &[f64; GROUPS.len()],
    rows: &mut Vec<serde_json::Value>,
) {
    println!("\n  Jahr {from:.0} → {to:.0}");
    println!(
        "  {:<14}{:>8}{:>9}{:>10}{:>8}{:>9}{:>8}{:>8}",
        "Gruppe", "Land %", "sprung", "rauschen", "netto", "schritt", "ruhe", "roh"
    );
    for (k, s) in sums.iter().enumerate() {
        let p = 100.0 / s.pixels.max(1.0);
        let area = 100.0 * s.pixels / sums[LAND].pixels.max(1.0);
        let [jump, noise, raw] = [s.jump, s.noise, s.raw].map(|v| v * p);
        let net = jump - noise;
        println!(
            "  {:<14}{area:>8.2}{jump:>9.2}{noise:>10.2}{net:>8.2}{:>9.2}{:>8.2}{raw:>8.2}",
            GROUPS[k], largest[k], calm[k]
        );
        rows.push(serde_json::json!({
            "from": from, "to": to, "group": KEYS[k], "land_percent": area, "jump_percent": jump,
            "noise_percent": noise, "net_percent": net, "largest_step_percent": largest[k],
            "calm_step_percent": calm[k], "raw_percent": raw,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Zwei Zustände, zwischen denen eine Stelle in Ruhe pendelt (Schaum), sind kein Sprung;
    /// ein Wert außerhalb der Spanne schon.
    #[test]
    fn motion_within_the_last_second_is_no_jump() {
        let mut span = Span::new(&[100.0, 100.0, 100.0, 100.0]);
        span.add(&[160.0, 100.0, 100.0, 100.0]);
        let kinds = [Kind::River, Kind::Ground, Kind::Plant, Kind::Sea];
        let (last, earlier) = ([100.0; 4], [130.0, 100.0, 120.0, 0.0]);
        let now = [Kind::River, Kind::Plant, Kind::River, Kind::Sea];
        let s = judge(&kinds, &span, [&last, &earlier], &[155.0, 130.0, 104.0, 0.0], &now);
        let row = |key| s[KEYS.iter().position(|k| *k == key).unwrap()];
        let stays = row("river_stays");
        assert_eq!((stays.pixels, stays.jump, stays.raw), (1.0, 0.0, 1.0), "Schaum pendelt in der Spanne");
        assert_eq!((row("plants_new").pixels, row("plants_new").jump), (1.0, 1.0));
        // Fluss, wo eine Pflanze stand: zählt beim Wasser, und das Rauschen von A steht daneben.
        assert_eq!((row("river_new").jump, row("river_new").noise), (0.0, 1.0));
        assert_eq!(row("land").pixels, 3.0, "Meer zählt nicht");
    }

    #[test]
    fn every_pair_lands_in_one_family() {
        use Kind::*;
        for a in [Sky, Ground, Rock, Plant, River, Sea] {
            for b in [Sky, Ground, Rock, Plant, River, Sea] {
                let families = group(a, b).iter().filter(|g| [0, 1, 2, 6].contains(*g)).count();
                let empty = matches!((a, b), (Sky | Sea, Sky | Sea));
                assert_eq!(families, !empty as usize, "{a:?} → {b:?}");
            }
        }
    }
}
