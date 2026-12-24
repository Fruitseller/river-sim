//! Draufsichten der Mündungen, ohne GPU (Issue #344): Höhe wie `shaders/fields/height.wgsl` aus der Sim-Fläche, der Aue,
//! dem Relief der Deltas und dem Bett, dazu der Wasserspiegel.
//!
//! ```sh
//! cargo run --release -p scene --example delta-debug -- <export> [<export> …] --at x,z,kante [--out ordner] [--size 700]
//! ```
//!
//! Mehrere Exporte derselben Welt laufen als Folge: Das Gedächtnis reicht von einem in den nächsten. Je Stand entsteht ein
//! Bild `<name>-<x>-<z>.png`. Ohne `--at` druckt das Programm nur, wo Platten liegen.

use std::path::PathBuf;

use scene::channel::{PLATE_HIGH, PLATE_REACH, PLATE_SHARE, Params, WaterFields};
use scene::floodplain::{AueFields, read};
use scene::{Memory, Scene};

type Any = Box<dyn std::error::Error>;

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// `common/noise.wgsl`
fn pcg(v: u32) -> u32 {
    let s = v.wrapping_mul(747796405).wrapping_add(2891336453);
    let w = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277803737);
    (w >> 22) ^ w
}

fn vnoise(p: [f32; 2]) -> f32 {
    let hash = |i: i32, j: i32| (pcg((i as u32).wrapping_add(pcg(j as u32))) >> 8) as f32 / 16777216.0;
    let (i, j) = (p[0].floor(), p[1].floor());
    let u = [p[0] - i, p[1] - j].map(|f| f * f * f * (f * (f * 6.0 - 15.0) + 10.0));
    let (i, j) = (i as i32, j as i32);
    lerp(lerp(hash(i, j), hash(i + 1, j), u[0]), lerp(hash(i, j + 1), hash(i + 1, j + 1), u[0]), u[1])
}

fn fbm(mut p: [f32; 2], octaves: usize) -> f32 {
    let (mut a, mut s, mut n) = (0.5, 0.0, 0.0);
    for _ in 0..octaves {
        s += a * vnoise(p);
        n += a;
        a *= 0.5;
        p = [(0.8 * p[0] - 0.6 * p[1]) * 2.03 + 17.1, (0.6 * p[0] + 0.8 * p[1]) * 2.03 + 9.2];
    }
    s / n
}

struct Ground {
    n: usize,
    cell: f32,
    origin: [f32; 2],
    sea: f32,
    h: Vec<f32>,
}

impl Ground {
    fn cells(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|c| (p[c] - self.origin[c]) / self.cell)
    }

    fn at(&self, i: i64, j: i64) -> f32 {
        let c = |v: i64| v.clamp(0, self.n as i64 - 1) as usize;
        self.h[c(j) * self.n + c(i)]
    }

    fn linear(&self, p: [f32; 2]) -> f32 {
        let [x, z] = self.cells(p);
        let (i, j) = (x.floor() as i64, z.floor() as i64);
        let (u, v) = (x - x.floor(), z - z.floor());
        lerp(lerp(self.at(i, j), self.at(i + 1, j), u), lerp(self.at(i, j + 1), self.at(i + 1, j + 1), u), v)
    }

    /// `sim_surface`
    fn surface(&self, p: [f32; 2]) -> f32 {
        let [x, z] = self.cells(p);
        let (i, j) = (x.floor() as i64, z.floor() as i64);
        let weights = |t: f32| {
            let (t2, t3) = (t * t, t * t * t);
            [-t3 + 2.0 * t2 - t, 3.0 * t3 - 5.0 * t2 + 2.0, -3.0 * t3 + 4.0 * t2 + t, t3 - t2].map(|v| 0.5 * v)
        };
        let (wx, wz) = (weights(x - x.floor()), weights(z - z.floor()));
        let (mut h, mut lo, mut hi) = (0.0, f32::MAX, f32::MIN);
        for (b, wz) in wz.iter().enumerate() {
            for (a, wx) in wx.iter().enumerate() {
                let v = self.at(i + a as i64 - 1, j + b as i64 - 1);
                h += wx * wz * v;
                if (1..3).contains(&a) && (1..3).contains(&b) {
                    (lo, hi) = (lo.min(v), hi.max(v));
                }
            }
        }
        h.clamp(lo, hi)
    }
}

/// `plate_relief`
fn noise_relief(g: &Ground, xz: [f32; 2], h: f32, water: f32) -> f32 {
    let up = h - g.sea;
    let reached = smoothstep(-0.05, -0.005, water - g.sea);
    if !(-0.6..=2.0 * PLATE_HIGH).contains(&up) || reached == 0.0 {
        return 0.0;
    }
    let (mut flat, mut high) = (0.0, 0.0);
    for k in 0..16 {
        let (a, r) = (2.399963 * k as f32, PLATE_REACH * ((k as f32 + 0.5) / 16.0).sqrt());
        let v = g.linear([xz[0] + a.cos() * r, xz[1] + a.sin() * r]) - g.sea;
        flat += smoothstep(-0.05, -0.01, v) * (1.0 - smoothstep(PLATE_HIGH, 1.6 * PLATE_HIGH, v));
        high += smoothstep(1.4 * PLATE_HIGH, 2.2 * PLATE_HIGH, v);
    }
    let on = reached
        * smoothstep(PLATE_SHARE[0], PLATE_SHARE[1], flat / 16.0)
        * (1.0 - smoothstep(0.3, 2.0, high))
        * smoothstep(-0.6, -0.25, up)
        * (1.0 - smoothstep(PLATE_HIGH, 2.0 * PLATE_HIGH, up));
    if on == 0.0 {
        return 0.0;
    }
    let at = |q: [f32; 2], f: f32, o: f32, n: usize| fbm([q[0] * f + o, q[1] * f + o], n);
    let q = [xz[0] + 0.9 * (at(xz, 0.9, 5.1, 3) - 0.5), xz[1] + 0.9 * (at(xz, 0.9, 41.7, 3) - 0.5)];
    let way = (at(q, 0.55, 19.0, 2) - 0.5).abs();
    let side = (at(q, 1.5, 71.0, 2) - 0.5).abs();
    let channels = (1.0 - smoothstep(0.012, 0.085, way)).max(0.9 * (1.0 - smoothstep(0.010, 0.080, side)));
    let rim = 1.0 - smoothstep(0.55, 0.95, flat / 16.0);
    let low = smoothstep(0.55, 0.68, at(q, 0.8, 113.0, 3) + 0.04 * rim);
    let bars = at(q, 3.0, 7.0, 3) - 0.18;
    on * (0.08 * bars - 0.11 * channels - (0.09 + 0.10 * rim) * low)
}

/// `delta_field`, bilinear: Höhe über dem Meer × Deckung, Deckung.
fn delta(g: &Ground, w: &WaterFields, p: [f32; 2]) -> [f32; 2] {
    let d = &w.delta;
    if d.size == 0 {
        return [0.0; 2];
    }
    // Kubischer B-Spline: Bilinear zeichneten sich die Texel an den schmalen Bänken als Treppen ab.
    let weights = |t: f32| {
        let (t2, t3) = (t * t, t * t * t);
        [1.0 - 3.0 * t + 3.0 * t2 - t3, 4.0 - 6.0 * t2 + 3.0 * t3, 1.0 + 3.0 * t + 3.0 * t2 - 3.0 * t3, t3]
            .map(|v| v / 6.0)
    };
    let t = [0, 1].map(|c| ((p[c] - g.origin[c]) / g.cell + 0.5) * d.size as f32 / g.n as f32 - 0.5);
    let (wx, wz) = (weights(t[0] - t[0].floor()), weights(t[1] - t[1].floor()));
    let mut out = [0.0; 2];
    for (b, wz) in wz.iter().enumerate() {
        for (a, wx) in wx.iter().enumerate() {
            let c = |v: f32, o: usize| (v.floor() as i64 + o as i64 - 1).clamp(0, d.size as i64 - 1) as usize;
            let texel = d.data[c(t[1], b) * d.size + c(t[0], a)];
            (0..2).for_each(|k| out[k] += wx * wz * read::from_half(texel[k]));
        }
    }
    out
}

/// Höhe und Wasserspiegel an einem Ort.
fn look(g: &Ground, w: &WaterFields, aue: &AueFields, p: [f32; 2]) -> (f32, f32) {
    let texel = g.n as f32 * g.cell / w.res as f32;
    let t = [0, 1].map(|c| ((p[c] - g.origin[c] + 0.5 * g.cell) / texel - 0.5).clamp(0.0, w.res as f32 - 1.001));
    let (i, j, u, v) = (t[0] as usize, t[1] as usize, t[0].fract(), t[1].fract());
    let sample = |f: &dyn Fn(usize) -> f32| {
        let k = j * w.res + i;
        lerp(lerp(f(k), f(k + 1), u), lerp(f(k + w.res), f(k + w.res + 1), u), v)
    };
    let (level, floor) = (sample(&|k| w.level[k][0]), sample(&|k| w.level[k][1]));
    let depth = sample(&|k| read::from_half(w.channel[k][0]));
    let h = g.surface(p);
    let [form, on] = delta(g, w, p);
    let h = h + read::aue_relief(aue, p) + noise_relief(g, p, h, level) * (1.0 - on) + form - on * (h - g.sea);
    (h.max(floor).min(level - depth), level)
}

fn color(h: f32, level: f32, sea: f32, slope: [f32; 2]) -> [f32; 3] {
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|k| lerp(a[k], b[k], t));
    let lit = (0.62 - 0.55 * slope[0] - 0.55 * slope[1]) / (1.0 + slope[0].powi(2) + slope[1].powi(2)).sqrt();
    let sand = mix([0.80, 0.74, 0.58], [0.42, 0.50, 0.28], smoothstep(0.03, 0.16, h - sea));
    let ground = mix(sand, [0.55, 0.50, 0.42], smoothstep(1.0, 8.0, h - sea)).map(|v| v * (0.45 + 0.9 * lit.max(0.0)));
    let deep = level - h;
    if deep <= 0.0 {
        return ground;
    }
    let water = mix([0.50, 0.73, 0.70], [0.22, 0.50, 0.58], smoothstep(0.03, 0.25, deep));
    let water = mix(water, [0.06, 0.20, 0.36], smoothstep(0.15, 1.3, deep));
    mix(ground, water, smoothstep(0.0, 0.10, deep) * 0.75 + 0.25)
}

/// Flache Flächen knapp über dem Meer ab 30 Zellen und der nächste Fluss, der dort ins Meer mündet.
fn plates(g: &Ground, scene: &Scene) -> Result<(), Any> {
    let rivers = scene::channel::rivers(scene, &Params::default())?;
    let mouths: Vec<_> =
        rivers.iter().filter_map(|r| r.last()).filter(|s| s.open < 0.5 && s.discharge > 300.0).collect();
    let mut seen = vec![false; g.n * g.n];
    let low = |k: usize| (0.0..2.0 * PLATE_HIGH).contains(&(g.h[k] - g.sea));
    for start in 0..g.n * g.n {
        if seen[start] || !low(start) {
            continue;
        }
        let (mut stack, mut cells) = (vec![start], Vec::new());
        seen[start] = true;
        while let Some(k) = stack.pop() {
            cells.push(k);
            let (i, j) = (k % g.n, k / g.n);
            for (there, m) in
                [(i > 0, k.wrapping_sub(1)), (i + 1 < g.n, k + 1), (j > 0, k.wrapping_sub(g.n)), (j + 1 < g.n, k + g.n)]
            {
                if there && !seen[m] && low(m) {
                    seen[m] = true;
                    stack.push(m);
                }
            }
        }
        // Dick statt lang: Zellen, deren acht Nachbarn auch dazugehören.
        let inner = cells.iter().filter(|&&k| {
            let (i, j) = (k % g.n, k / g.n);
            (1..g.n - 1).contains(&i)
                && (1..g.n - 1).contains(&j)
                && [1, g.n, g.n + 1, g.n - 1].iter().all(|d| low(k - d) && low(k + d))
        });
        let inner = inner.count();
        if inner < 15 {
            continue;
        }
        let mean = |f: &dyn Fn(usize) -> usize| cells.iter().map(|&k| f(k) as f32).sum::<f32>() / cells.len() as f32;
        let at = [g.origin[0] + mean(&|k| k % g.n) * g.cell, g.origin[1] + mean(&|k| k / g.n) * g.cell];
        let far = |s: &scene::channel::Station| (s.pos[0] - at[0]).hypot(s.pos[1] - at[1]);
        let near = mouths.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
        let near = near.map_or(String::new(), |s| {
            format!(
                "Fluss q {:.0} endet {:.1};{:.1}, {:.1} Zellen entfernt",
                s.discharge,
                s.pos[0],
                s.pos[1],
                far(s) / g.cell
            )
        });
        println!("  Platte {:.1};{:.1}: {} Zellen, innen {inner}, {near}", at[0], at[1], cells.len());
    }
    Ok(())
}

fn main() -> Result<(), Any> {
    let (mut exports, mut out, mut at, mut size) = (Vec::new(), PathBuf::from("."), Vec::<[f32; 3]>::new(), 700u32);
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut value = || it.next().ok_or(format!("{a}: Wert fehlt"));
        match a.as_str() {
            "--out" => out = PathBuf::from(value()?),
            "--size" => size = value()?.parse()?,
            "--at" => {
                let v: Vec<f32> = value()?.split(',').map(str::parse).collect::<Result<_, _>>()?;
                at.push(<[f32; 3]>::try_from(v).map_err(|_| "--at erwartet x,z,kante")?);
            }
            _ => exports.push(PathBuf::from(a)),
        }
    }
    let mut memory = Memory::default();
    for dir in &exports {
        let scene = Scene::load(dir)?;
        let w = &scene.manifest.world;
        let h = scene.buffer("heights")?.f32s()?.into_iter().map(|v| v * w.height_scale).collect();
        let g = Ground { n: w.n, cell: w.cell, origin: w.grid_origin, sea: w.sea_level * w.height_scale, h };
        let name = dir.file_name().map_or("welt".into(), |n| n.to_string_lossy().into_owned());
        println!("{name}");
        if at.is_empty() {
            plates(&g, &scene)?;
            continue;
        }
        let (water, aue) = scene::channel::fields_with_floodplain(&scene, &Params::default(), &mut memory)?;
        for &[x, z, edge] in &at {
            let pixel = edge / size as f32;
            let view = |a: u32, b: u32| {
                let p = [x - 0.5 * edge + (a as f32 + 0.5) * pixel, z - 0.5 * edge + (b as f32 + 0.5) * pixel];
                look(&g, &water, &aue, p)
            };
            let row = |b: u32| (0..size).map(|a| view(a, b)).collect::<Vec<_>>();
            let rows: Vec<Vec<_>> = (0..size).map(row).collect();
            let picture = image::RgbImage::from_fn(size, size, |a, b| {
                let (a, b) = (a as usize, b as usize);
                let (h, level) = rows[b][a];
                let slope =
                    [(rows[b][(a + 1).min(size as usize - 1)].0 - h), (rows[(b + 1).min(size as usize - 1)][a].0 - h)];
                image::Rgb(color(h, level, g.sea, slope.map(|v| v / pixel)).map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8))
            });
            std::fs::create_dir_all(&out)?;
            picture.save(out.join(format!("{name}-{x}-{z}.png")))?;
        }
    }
    Ok(())
}
