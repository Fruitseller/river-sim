//! Beharrung der Form (`surface_keep`, renderer/src/fields/synth.rs) über einen langen Zeitraffer:
//! Bleibt der Fels stehen, ohne sich von der frisch gerechneten Form zu entfernen? Je Weltstand
//! zwei Renderer, einer mit dem Vorgänger, einer ohne.
//!
//! ```sh
//! cargo run --release -p sim --features bridge --example form -- [Jahre, 5000] [Abstand der Stände, 180] [Seed, 1337]
//! ```
//!
//! Alles auf Land, wo die Synthese formt. Höhen in Tausendsteln der Welteinheit, `Form` ist die
//! Höhe über der Sim-Fläche:
//! - `bewegt`: Anteil, dessen Form sich seit dem vorigen Stand um mehr als 0,02 ändert, mit und
//!   ohne Beharrung; `Umbau`: wie weit dort (Median, p95).
//! - `neben frisch`: Abstand der behaltenen Form zur frischen (Median, p95). Wächst er, driftet sie.
//! - `Krümmung`: Median und p95 über benachbarte Texel, behalten und frisch. Sinkt die behaltene
//!   unter die frische, verschleift das Behalten den Fels.

use renderer::fields::synth::Prepared;
use renderer::{Camera, Carry, Gpu, Offscreen, Renderer};
use sim::build_scene;

/// Jedes wievielte Texel je Achse zählt.
const EVERY: usize = 3;

struct Shape {
    height: Vec<f32>,
    /// Sim-Fläche an denselben Stellen.
    sim: Vec<f32>,
}

fn quantiles(mut v: Vec<f32>) -> [f32; 2] {
    if v.is_empty() {
        return [0.0; 2];
    }
    v.sort_unstable_by(f32::total_cmp);
    [0.5, 0.95].map(|q| 1000.0 * v[((v.len() - 1) as f64 * q) as usize])
}

fn main() -> anyhow::Result<()> {
    let args: Vec<f64> = std::env::args().skip(1).map(|v| v.parse()).collect::<Result<_, _>>()?;
    let arg = |k: usize, default: f64| args.get(k).copied().unwrap_or(default);
    let (years, gap, seed) = (arg(0, 5000.0), arg(1, 180.0), arg(2, 1337.0) as u32);
    let gpu = Gpu::headless()?;
    let mut switches = renderer::default_switches();
    for s in ["vegetation=0", "water=0", "boulders=0", "clouds=0", "channel_carve=0", "aue_relief=0", "taa=0"] {
        switches.set_from_arg(s).map_err(anyhow::Error::msg)?;
    }
    let mut world = simbridge::World::new(seed)?;
    let mut kept: Option<Carry> = None;
    let mut last: Option<[Shape; 2]> = None;
    let mut memories = [scene::Memory::default(), scene::Memory::default()];
    println!(
        "{:>7} | {:>17} | {:>9} {:>9} | {:>12} | {:>9} {:>9}",
        "Jahr", "bewegt % mit/ohne", "Umbau", "frisch", "neben frisch", "Krümmung", "frisch"
    );
    for _ in 0..=(years / gap).round() as usize {
        let carries = [kept.take(), None];
        let mut land = Vec::new();
        let mut shapes = Vec::new();
        for (carry, memory) in carries.into_iter().zip(&mut memories) {
            let scene = build_scene(&mut world).map_err(anyhow::Error::msg)?;
            let input = Prepared::new(&scene, 1.0)?;
            let (camera, w) = (Camera::from_scene(&scene.manifest.camera), scene.manifest.world.clone());
            let (format, dir) = (Offscreen::FORMAT, renderer::resources::shaders());
            let mut r = Renderer::following(&gpu, scene, switches.clone(), &dir, format, [320, 200], carry, memory)?;
            while !r.advance(&gpu, &camera, 1e3) {}
            let height: Vec<f32> = bytemuck::pod_collect_to_vec(&r.read_field(&gpu, "height")?);
            let res = height.len().isqrt();
            let at = |k: usize| {
                let c = |v: usize| ((v as f32 + 0.5) / res as f32 * w.n as f32 - 0.5).clamp(0.0, w.n as f32 - 1.001);
                (c(k % res), c(k / res))
            };
            let picked = || {
                (EVERY..res - EVERY)
                    .step_by(EVERY)
                    .flat_map(move |j| (EVERY..res - EVERY).step_by(EVERY).map(move |i| j * res + i))
            };
            let sim = picked()
                .map(|k| {
                    let (x, y) = at(k);
                    let (i, j, fx, fy) = (x as usize, y as usize, x.fract(), y.fract());
                    let s = |a: usize, b: usize| input.sim[(j + b) * w.n + i + a];
                    (s(0, 0) * (1.0 - fx) + s(1, 0) * fx) * (1.0 - fy) + (s(0, 1) * (1.0 - fx) + s(1, 1) * fx) * fy
                })
                .collect();
            if land.is_empty() {
                // Land, auf dem die Synthese abtragen darf und Neigung hat; dazu die Krümmung.
                land = picked()
                    .map(|k| {
                        let (x, y) = at(k);
                        let c = y as usize * w.n + x as usize;
                        let slope = (input.sim[c + 1] - input.sim[c]).hypot(input.sim[c + w.n] - input.sim[c]) / w.cell;
                        input.mask[c][0] > 128 && slope > 0.4
                    })
                    .collect::<Vec<_>>();
            }
            let bend = |k: usize| {
                (height[k - 2] + height[k + 2] + height[k - 2 * res] + height[k + 2 * res] - 4.0 * height[k]).abs()
            };
            let bend = quantiles(picked().zip(&land).filter(|(_, land)| **land).map(|(k, _)| bend(k)).collect());
            shapes.push((Shape { height: picked().map(|k| height[k]).collect(), sim }, bend));
            if kept.is_none() {
                kept = Some(r.carry());
            }
        }
        let [(a, bend), (b, plain)]: [_; 2] = shapes.try_into().ok().expect("zwei");
        let on: Vec<usize> = (0..land.len()).filter(|&k| land[k]).collect();
        let beside = quantiles(on.iter().map(|&k| (a.height[k] - b.height[k]).abs()).collect());
        let moved = |now: &Shape, then: &Shape| {
            let step = |k: usize| (now.height[k] - now.sim[k] - then.height[k] + then.sim[k]).abs();
            let far: Vec<f32> = on.iter().map(|&k| step(k)).filter(|d| *d > 0.02).collect();
            (100.0 * far.len() as f64 / on.len() as f64, quantiles(far))
        };
        let ((ma, qa), (mb, qb)) =
            last.as_ref().map_or_else(Default::default, |[la, lb]| (moved(&a, la), moved(&b, lb)));
        println!(
            "{:>7.0} | {ma:>8.1} {mb:>8.1} | {:>4.0} {:>4.0} {:>4.0} {:>4.0} | {:>5.1} {:>6.1} | {:>4.1} {:>4.0} {:>4.1} {:>4.0}",
            world.year(),
            qa[0],
            qa[1],
            qb[0],
            qb[1],
            beside[0],
            beside[1],
            bend[0],
            bend[1],
            plain[0],
            plain[1]
        );
        last = Some([a, b]);
        world.step(gap)?;
    }
    Ok(())
}
