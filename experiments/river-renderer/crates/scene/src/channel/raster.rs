//! Gerinne, Seen und Küste in Raster schreiben. Kacheln laufen parallel über
//! disjunkte Bereiche, das Ergebnis hängt nicht von der Aufteilung ab.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::march::{contour_seeds, march, signed_distance};
use super::section::{self, bounds};
use super::station::Station;
use super::{Input, Params, lerp, smoothstep};
use crate::Scene;

/// Kein Wasser: weit unter jedem Gelände.
pub const NO_WATER: f32 = -100.0;
/// Ohne Gerinne: Spiegel − Tiefe liegt über jedem Gelände. Kein größerer Sprung als
/// nötig: der Shader zieht zwei getrennt gefilterte Texturen voneinander ab, und bei
/// 8 Bit Filtergewicht wird aus einem Sprung von 1000 ein Fehler von mehreren Einheiten.
const NO_CUT: f32 = NO_WATER - 60.0;

/// Felder über dem Weltquadrat der Sim-Raster (`fields::world_rect`).
pub struct WaterFields {
    pub res: usize,
    /// x Wasserspiegel W (Welt-Y), y Untergrenze des Geländes (Welt-Y).
    pub level: Vec<[f32; 2]>,
    /// x Solltiefe unter W (negativ = Obergrenze über W), y Abstand zur
    /// Uferlinie (negativ im Wasser), z Seite (−1 Gleithang … +1 Prallhang),
    /// w Riffel (0 Kolk … 1); Halbfloat-Bits.
    pub channel: Vec<[u16; 4]>,
    /// Halbe Auflösung, alle Mip-Stufen hintereinander: xy Geschwindigkeit
    /// (Welt/s), z Weißwasser, w Halbbreite.
    pub flow: Vec<[u16; 4]>,
    pub coast: Coast,
}

/// Küste auf dem Sim-Raster.
pub struct Coast {
    pub n: usize,
    /// x Abstand zur Küstenlinie (Welt, + im Meer), y Laufzeit der Wellen (s).
    pub data: Vec<[f32; 2]>,
}

/// Summen eines Texels über alle Gerinne.
#[derive(Clone, Copy)]
struct Acc {
    hi: f32,
    lo: f32,
    /// Spiegel stehenden Wassers; der der Gerinne steht in `sum`.
    level: f32,
    shore: f32,
    /// Seite, Riffel, vx, vz, Schaum, Halbbreite, Spiegel, gewichtet mit der Nähe
    /// zum Wasser: an Zusammenflüssen geht alles stetig ineinander über.
    sum: [f32; 7],
    weight: f32,
}

const EMPTY: Acc = Acc { hi: 1e3, lo: -1e3, level: NO_WATER, shore: 4.0, sum: [0.0; 7], weight: 0.0 };

const TILE: usize = 128;
/// Tiefste fließende Wassersäule (Kolk im engen Bogen).
const COLUMN_MAX: f32 = 0.34;

pub(super) fn rasterize(scene: &Scene, input: &Input, rivers: &[Vec<Station>], params: &Params) -> WaterFields {
    let res = params.res;
    let lakes = Lakes::new(input);
    let closed = closed_ground(input);
    let sprays = spray_points(scene);
    let edge = input.n as f32 * input.cell;
    let texel = edge / res as f32;
    let corner = [input.origin[0] - 0.5 * input.cell, input.origin[1] - 0.5 * input.cell];

    let tiles = res.div_ceil(TILE);
    let mut bins: Vec<Vec<(u32, u32)>> = vec![Vec::new(); tiles * tiles];
    for (r, river) in rivers.iter().enumerate() {
        for (k, w) in river.windows(2).enumerate() {
            let far = section::reach(&w[0]).max(section::reach(&w[1]));
            let range = |c: usize| {
                let (a, b) = (w[0].pos[c].min(w[1].pos[c]) - far, w[0].pos[c].max(w[1].pos[c]) + far);
                let t = |v: f32| (((v - corner[c]) / texel) as i64 / TILE as i64).clamp(0, tiles as i64 - 1) as usize;
                t(a)..=t(b)
            };
            for tj in range(1) {
                for ti in range(0) {
                    bins[tj * tiles + ti].push((r as u32, k as u32));
                }
            }
        }
    }

    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |v| v.get());
    let tile = |t: usize| {
        let (ti, tj) = (t % tiles, t / tiles);
        let at = |i: usize, j: usize| [corner[0] + (i as f32 + 0.5) * texel, corner[1] + (j as f32 + 0.5) * texel];
        let mut acc: Vec<Acc> = (0..TILE * TILE)
            .map(|q| Acc { level: lakes.level(input, at(ti * TILE + q % TILE, tj * TILE + q / TILE)), ..EMPTY })
            .collect();
        let mut best = vec![(f32::MAX, 0u32, 0.0f32); TILE * TILE];
        for run in bins[t].chunk_by(|a, b| a.0 == b.0) {
            let river = &rivers[run[0].0 as usize];
            best.fill((f32::MAX, 0, 0.0));
            for &(_, k) in run {
                let (a, b) = (&river[k as usize], &river[k as usize + 1]);
                let far = section::reach(a).max(section::reach(b));
                let d = [b.pos[0] - a.pos[0], b.pos[1] - a.pos[1]];
                let len2 = (d[0] * d[0] + d[1] * d[1]).max(1e-12);
                let range = |c: usize, tile: usize| {
                    let lo = (a.pos[c].min(b.pos[c]) - far - corner[c]) / texel - (tile * TILE) as f32;
                    let hi = (a.pos[c].max(b.pos[c]) + far - corner[c]) / texel - (tile * TILE) as f32;
                    (lo.max(0.0) as usize)..(hi.max(0.0).ceil() as usize).min(TILE)
                };
                for j in range(1, tj) {
                    for i in range(0, ti) {
                        let p = at(ti * TILE + i, tj * TILE + j);
                        let v = [p[0] - a.pos[0], p[1] - a.pos[1]];
                        let u = (v[0] * d[0] + v[1] * d[1]) / len2;
                        // Vor der Quelle und hinter dem Ende hört das Gerinne auf,
                        // eine runde Kappe schnitte Dellen in den Hang.
                        if (k == 0 && u < 0.0) || (k as usize + 2 == river.len() && u > 1.0) {
                            continue;
                        }
                        let u = u.clamp(0.0, 1.0);
                        let e = [v[0] - u * d[0], v[1] - u * d[1]];
                        let dd = e[0] * e[0] + e[1] * e[1];
                        let slot = &mut best[j * TILE + i];
                        if dd < slot.0 {
                            *slot = (dd, k, u);
                        }
                    }
                }
            }
            for (q, &(dd, k, u)) in best.iter().enumerate() {
                if dd == f32::MAX {
                    continue;
                }
                let st = between(&river[k as usize], &river[k as usize + 1], u);
                let p = at(ti * TILE + q % TILE, tj * TILE + q / TILE);
                let e = [p[0] - st.pos[0], p[1] - st.pos[1]];
                let n = dd.sqrt() * (-st.tan[1] * e[0] + st.tan[0] * e[1]).signum();
                if n.abs() < section::reach(&st) {
                    let c = [(p[0] - input.origin[0]) / input.cell, (p[1] - input.origin[1]) / input.cell];
                    acc[q].add(&st, n, input.sample(&closed, c[0], c[1]));
                }
            }
        }
        for (q, a) in acc.iter_mut().enumerate() {
            let p = at(ti * TILE + q % TILE, tj * TILE + q / TILE);
            for s in &sprays {
                let d = (p[0] - s[0]).hypot(p[1] - s[1]) / (0.5 * s[2]).max(0.05);
                if d < 2.5 && a.weight > 0.0 {
                    a.sum[4] += a.weight * 0.9 * (-1.5 * d * d).exp();
                }
            }
        }
        acc
    };
    // Kacheln einsammeln, dann in die Raster kopieren.
    let mut parts: Vec<(usize, Vec<Acc>)> = std::thread::scope(|scope| {
        let work: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let t = next.fetch_add(1, Ordering::Relaxed);
                        if t >= tiles * tiles {
                            return out;
                        }
                        out.push((t, tile(t)));
                    }
                })
            })
            .collect();
        work.into_iter().flat_map(|w| w.join().expect("Kachel")).collect()
    });
    parts.sort_by_key(|p| p.0);

    let half = res / 2;
    let mut out = WaterFields {
        res,
        level: vec![[NO_WATER, -1e3]; res * res],
        channel: vec![[0; 4]; res * res],
        flow: Vec::new(),
        coast: coast(input),
    };
    let mut flow = vec![[0.0f32; 4]; half * half];
    for (t, acc) in &parts {
        let (ti, tj) = (t % tiles, t / tiles);
        for j in 0..TILE.min(res - tj * TILE) {
            for i in 0..TILE.min(res - ti * TILE) {
                let a = &acc[j * TILE + i];
                let (x, y) = (ti * TILE + i, tj * TILE + j);
                let k = y * res + x;
                let w = a.weight.max(1e-20);
                // Bezug der Solltiefe ist der Spiegel desselben Texels, auch wo W
                // jenseits des Ufers abfällt: W − Tiefe ergibt wieder `hi`.
                let mut level = if a.weight > 0.0 { a.level.max(a.sum[6] / w) } else { a.level };
                // Liegt das Bett eines tieferen Nachbarn darunter, fällt das Wasser
                // zu ihm hinab: fließend steht nirgends mehr als `COLUMN_MAX`.
                if a.weight > 0.0 {
                    level = level.min(a.hi + COLUMN_MAX).max(a.level);
                }
                // Schneidet ein tieferer Nachbar das Ufer an, endet das Wasser dort.
                if a.weight > 0.0 && a.shore > 0.0 && level > a.level {
                    level = level.min(a.hi - 0.003).max(a.level);
                }
                let depth = if a.weight > 0.0 { level - a.hi } else { NO_CUT };
                out.level[k] = [level, a.lo.min(a.hi)];
                out.channel[k] = [depth, a.shore, a.sum[0] / w, a.sum[1] / w].map(half_bits);
                if x % 2 == 0 && y % 2 == 0 && x / 2 < half && y / 2 < half {
                    let v = [a.sum[2] / w, a.sum[3] / w, (a.sum[4] / w).min(1.0), a.sum[5] / w];
                    flow[y / 2 * half + x / 2] = v;
                }
            }
        }
    }
    let mut size = half;
    loop {
        out.flow.extend(flow.iter().map(|v| v.map(half_bits)));
        if size == 1 {
            return out;
        }
        size /= 2;
        flow = (0..size * size)
            .map(|k| {
                let q = (k / size * 2) * (2 * size) + k % size * 2;
                std::array::from_fn(|c| {
                    0.25 * (flow[q][c] + flow[q + 1][c] + flow[q + 2 * size][c] + flow[q + 2 * size + 1][c])
                })
            })
            .collect();
    }
}

impl Acc {
    /// `closed`: Aue ohne schmale Gräben. Die Rinne der Sim liegt oft ein, zwei
    /// Zellen neben der Mittellinie und bliebe als trockener Doppelgraben stehen;
    /// an größeren Flüssen wird sie aufgefüllt.
    fn add(&mut self, st: &Station, n: f32, closed: f32) {
        let b = bounds(st, n);
        self.hi = self.hi.min(st.level + b.hi);
        // Wo schon ein See oder das Meer auf gleicher Höhe steht, gibt es kein Ufer.
        let bank = smoothstep(0.02, 0.05, st.level - self.level);
        self.lo = self.lo.max(st.level + b.lo - 6.0 * (1.0 - bank));
        if b.shore > 0.0 {
            let size = smoothstep(0.12, 0.35, st.half[0] + st.half[1]);
            let past = (b.shore - section::levee_reach(st)).max(0.0);
            self.lo = self.lo.max(closed - 0.01 - 1.5 * past * past - 4.0 * (1.0 - size * bank));
        }
        self.shore = self.shore.min(b.shore);
        let w = (-b.shore.max(-0.3) / 0.04).max(-60.0).exp() * st.discharge.sqrt();
        // Stromstrich über dem Thalweg (Manning: u ∝ h^(2/3)), im Bogen an der
        // Oberfläche nach außen; am Ufer bleibt das Wasser fast stehen.
        let u = st.speed * lerp(0.22, 1.0, b.share.max(0.0).powf(2.0 / 3.0));
        let out = 0.14 * st.bend * u;
        let v = [st.tan[0] * u - st.tan[1] * out, st.tan[1] * u + st.tan[0] * out];
        // Weißwasser: Schießen (Froude), Schwellen unter schnellem Wasser und der
        // Anprall am Prallhang.
        let riffle =
            0.85 * st.riffle * smoothstep(0.10, 0.36, st.speed) * smoothstep(0.10, 0.4, st.half[0] + st.half[1]);
        let against = 0.5 * smoothstep(0.55, 0.95, b.side) * smoothstep(0.15, 0.4, st.speed);
        let foam = (st.foam.max(riffle) * lerp(0.55, 1.0, b.share)).max(against);
        let level = st.level - section::level_drop(st, b.shore);
        for (s, v) in
            self.sum.iter_mut().zip([b.side, st.riffle, v[0], v[1], foam, 0.5 * (st.half[0] + st.half[1]), level])
        {
            *s += w * v;
        }
        self.weight += w;
    }
}

fn between(a: &Station, b: &Station, t: f32) -> Station {
    let l = |x: f32, y: f32| lerp(x, y, t);
    let l2 = |x: [f32; 2], y: [f32; 2]| [l(x[0], y[0]), l(x[1], y[1])];
    Station {
        pos: l2(a.pos, b.pos),
        tan: l2(a.tan, b.tan),
        s: l(a.s, b.s),
        discharge: l(a.discharge, b.discharge),
        level: l(a.level, b.level),
        half: l2(a.half, b.half),
        bend: l(a.bend, b.bend),
        riffle: l(a.riffle, b.riffle),
        depth: l(a.depth, b.depth),
        bar: l2(a.bar, b.bar),
        slope: l(a.slope, b.slope),
        speed: l(a.speed, b.speed),
        foam: l(a.foam, b.foam),
        open: l(a.open, b.open),
    }
}

/// Seen (`filled` über `heights`) und das Meer: waagerechte Spiegel, die ein
/// Stück ins Ufer reichen und dann unter das Gelände fallen.
struct Lakes {
    /// Abstand zum nächsten Seepunkt (Zellen) und dessen Spiegel.
    dist: Vec<f32>,
    level: Vec<f32>,
    sea: Vec<f32>,
}

impl Lakes {
    fn new(input: &Input) -> Lakes {
        let n = input.n;
        // Zusammenhängende Flächen mit nennenswerter Tiefe; dünne Filme sind
        // nasse Wiesen, keine Seen.
        let wet = |k: usize| input.filled[k] - input.h[k] > 0.01 && input.filled[k] > input.sea + 1e-3;
        let mut seen = vec![false; n * n];
        let mut seeds = Vec::new();
        for start in 0..n * n {
            if seen[start] || !wet(start) {
                continue;
            }
            seen[start] = true;
            let (mut stack, mut cells, mut deepest) = (vec![start], Vec::new(), 0.0f32);
            while let Some(k) = stack.pop() {
                cells.push(k);
                deepest = deepest.max(input.filled[k] - input.h[k]);
                let (i, j) = (k % n, k / n);
                let near =
                    [(i > 0, k.wrapping_sub(1)), (i + 1 < n, k + 1), (j > 0, k.wrapping_sub(n)), (j + 1 < n, k + n)];
                for (_, m) in near.into_iter().filter(|x| x.0) {
                    if !seen[m] && wet(m) {
                        seen[m] = true;
                        stack.push(m);
                    }
                }
            }
            if cells.len() >= 8 && deepest > 0.1 {
                seeds.extend(cells.iter().map(|&k| (k, 0.0f32)));
            }
        }
        let (dist, origin) = march(n, &seeds, |_| 1.0, 6.0);
        let level = origin.iter().map(|&o| if o == u32::MAX { NO_WATER } else { input.filled[o as usize] }).collect();
        // Meer: vom Rand her zusammenhängend unter dem Meeresspiegel.
        let mut wet = vec![false; n * n];
        let mut stack: Vec<usize> = (0..n).flat_map(|k| [k, (n - 1) * n + k, k * n, k * n + n - 1]).collect();
        while let Some(k) = stack.pop() {
            if wet[k] || input.h[k] >= input.sea {
                continue;
            }
            wet[k] = true;
            let (i, j) = (k % n, k / n);
            let near = [(i > 0, k.wrapping_sub(1)), (i + 1 < n, k + 1), (j > 0, k.wrapping_sub(n)), (j + 1 < n, k + n)];
            stack.extend(near.into_iter().filter(|x| x.0).map(|x| x.1));
        }
        let seeds: Vec<_> = (0..n * n).filter(|&k| wet[k]).map(|k| (k, 0.0)).collect();
        let (sea, _) = march(n, &seeds, |_| 1.0, 6.0);
        Lakes { dist, level, sea }
    }

    /// Spiegel stehenden Wassers an einem Weltpunkt.
    fn level(&self, input: &Input, p: [f32; 2]) -> f32 {
        let c = [(p[0] - input.origin[0]) / input.cell, (p[1] - input.origin[1]) / input.cell];
        let drop = |d: f32| {
            let y = (d.min(1e3) - 1.6).max(0.0);
            y * y * 1.5 + y * 0.3
        };
        let sea = input.sea - drop(input.sample_far(&self.sea, c));
        let near = (c[1].round().clamp(0.0, input.n as f32 - 1.0) as usize) * input.n
            + c[0].round().clamp(0.0, input.n as f32 - 1.0) as usize;
        let lake = if self.level[near] > NO_WATER {
            self.level[near] - drop(input.sample_far(&self.dist, c))
        } else {
            NO_WATER
        };
        sea.max(lake).max(NO_WATER)
    }
}

impl Input {
    /// Bilinear, unendliche Abstände auf einen großen Wert gekappt.
    fn sample_far(&self, a: &[f32], c: [f32; 2]) -> f32 {
        let m = self.n as f32 - 1.001;
        let (x, z) = (c[0].clamp(0.0, m), c[1].clamp(0.0, m));
        let (i, j) = (x as usize, z as usize);
        let v = |di: usize, dj: usize| a[(j + dj) * self.n + i + di].min(40.0);
        let (u, w) = (x - i as f32, z - j as f32);
        lerp(lerp(v(0, 0), v(1, 0), u), lerp(v(0, 1), v(1, 1), u), w)
    }
}

/// Morphologisches Schließen mit Radius 2 Zellen, danach geglättet: füllt
/// Gräben unter vier Zellen Breite, lässt Hänge und Täler stehen.
fn closed_ground(input: &Input) -> Vec<f32> {
    let n = input.n as i32;
    let filter = |a: &[f32], pick: fn(f32, f32) -> f32| -> Vec<f32> {
        let mut out = a.to_vec();
        for j in 0..n {
            for i in 0..n {
                let mut v = a[(j * n + i) as usize];
                for dj in -2..=2i32 {
                    for di in -2..=2i32 {
                        let (x, y) = (i + di, j + dj);
                        if di * di + dj * dj <= 5 && x >= 0 && y >= 0 && x < n && y < n {
                            v = pick(v, a[(y * n + x) as usize]);
                        }
                    }
                }
                out[(j * n + i) as usize] = v;
            }
        }
        out
    };
    let closed = filter(&filter(&input.h, f32::max), f32::min);
    let mut out = closed.clone();
    for j in 1..n - 1 {
        for i in 1..n - 1 {
            let at = |di: i32, dj: i32| closed[((j + dj) * n + i + di) as usize];
            let ring = at(-1, 0) + at(1, 0) + at(0, -1) + at(0, 1);
            let diagonal = at(-1, -1) + at(1, -1) + at(-1, 1) + at(1, 1);
            out[(j * n + i) as usize] = 0.25 * at(0, 0) + 0.125 * ring + 0.0625 * diagonal;
        }
    }
    out
}

/// Gischt-Quellen des Exports: x, z, Breite.
fn spray_points(scene: &Scene) -> Vec<[f32; 3]> {
    let Some(b) = scene.buffers.get("spray") else { return Vec::new() };
    let c = b.components();
    if c < 9 {
        return Vec::new();
    }
    b.f32s().map(|v| v.chunks_exact(c).map(|e| [e[0], e[2], e[6]]).collect()).unwrap_or_default()
}

/// Abstand zur Küste und Laufzeit der Wellen: im Flachen läuft die Welle
/// langsamer, die Kämme (Isolinien) drehen sich dadurch zum Strand.
fn coast(input: &Input) -> Coast {
    let n = input.n;
    let f: Vec<f32> = input.h.iter().map(|h| input.sea - h).collect();
    let dist = signed_distance(n, &f, 200.0);
    let speed = |k: usize| (0.9 * f[k].max(0.02)).sqrt().min(1.1);
    let seeds: Vec<_> = contour_seeds(n, &f).into_iter().map(|(k, d)| (k, d * input.cell / speed(k))).collect();
    let (time, _) = march(n, &seeds, |k| if f[k] > 0.0 { input.cell / speed(k) } else { f32::INFINITY }, 120.0);
    let data = (0..n * n)
        .map(|k| {
            let d = dist[k] * input.cell;
            // Landseitig läuft die Zeit stetig weiter (Auflauf am Strand).
            [d, if d > 0.0 { time[k].min(120.0) } else { d / speed(k) }]
        })
        .collect();
    Coast { n, data }
}

/// f32 → IEEE-Halbfloat (gerundet, gekappt auf den endlichen Bereich).
pub fn half_bits(x: f32) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let e = ((b >> 23) & 0xff) as i32 - 112;
    if e >= 31 {
        return sign | 0x7bff;
    }
    let m = b & 0x7f_ffff;
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = m | 0x80_0000;
        let shift = 14 - e;
        return sign | ((m + (1 << (shift - 1))) >> shift) as u16;
    }
    let v = ((e as u32) << 10) + ((m + 0x1000) >> 13);
    sign | (v as u16).min(0x7bff)
}
