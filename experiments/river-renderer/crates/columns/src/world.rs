//! Export → Felder des Säulenatlas (CPU-Teil). Nur Umrechnen und Rastern;
//! alles, was erfindet oder verfeinert, steht in den Bake-Shadern.
//!
//! Feingitter: `FINE` = 8 Stützstellen je Sim-Zelle. Stützstelle `t` liegt bei
//! `x0 + d·t`, Sim-Zelle `i` bei `(8i + 3,5)`. Fluss-Raster und Wasser haben
//! halbe Auflösung (`HALF`), Texel `k` liegt bei `2k + 0,5`.

use anyhow::Context;
use scene::Scene;

pub const UP: usize = 8;
/// „Kein Wasser" im Spiegelfeld.
pub const DRY: f32 = -100.0;

pub struct World {
    pub n: usize,
    pub fine: usize,
    pub half: usize,
    /// Weltkoordinate der Feingitter-Stützstelle 0 (x und z).
    pub x0: f32,
    pub z0: f32,
    /// Feingitter-Abstand (Welt).
    pub d: f32,
    pub sea: f32,
    pub height_scale: f32,

    /// n²: Geländehöhe (Welt-Y).
    pub base: Vec<f32>,
    /// n²: Spiegel stehender Gewässer (Welt-Y) oder `DRY`.
    pub still: Vec<f32>,
    /// n²×4 (u8): Bewuchs, freier Fels, Schnee, Härte.
    pub surface: Vec<u8>,
    /// n²×4 (u8): Schutthalde, Gletschereis, Nähe zu stehendem Wasser (ersetzt
    /// den hier leeren Rohboden), Talboden-Wiese.
    pub cover: Vec<u8>,
    /// n²×4 (u8): Waldmaske, Vegetation, Flussnähe, Sand.
    pub bio: Vec<u8>,
    /// n²×4 (f32): Schichtebene (Welt-Y), Härte-Provinz, Sediment (Welt), Temperatur.
    pub geo: Vec<f32>,
    /// n²×4 (f32): Regen, Bankalter (Jahre, −1 = keine), Abfluss (Zellen, log2), Fahne.
    pub hydro: Vec<f32>,

    /// half²×4: Flussbett, Flussspiegel (`DRY`), Obergrenze, Untergrenze des Geländes daneben.
    pub river_h: Vec<f32>,
    /// half²×4: Fließrichtung x, z, Gewicht des Korridors, Kiesbank-Anteil.
    pub river_a: Vec<f32>,
    /// half²×4: Riffel, Weißwasser, Gefälle, Bandbreite.
    pub river_b: Vec<f32>,
    /// half²: Abstand zur Uferlinie (Welt, negativ = unter Wasser, 1 = fern).
    pub river_s: Vec<f32>,
}

/// Steigung der Schluchtwand über dem eingeschnittenen Fluss.
const GORGE_SLOPE: f32 = 4.0;
/// Steigung der Uferböschung, wo der Fluss nur flach eingesenkt ist.
const BANK_SLOPE: f32 = 0.45;
const BANK_WIDTH: f32 = 0.28;
/// Abfall des Damms, der den Spiegel seitlich hält.
const LEVEE_SLOPE: f32 = 0.3;

impl World {
    pub fn new(scene: &Scene) -> anyhow::Result<World> {
        let w = &scene.manifest.world;
        let n = w.n;
        let hs = w.height_scale;
        let f = |name: &str| -> anyhow::Result<Vec<f32>> { Ok(scene.buffer(name)?.f32s()?) };
        let b = |name: &str| -> anyhow::Result<Vec<u8>> { Ok(scene.buffer(name)?.u8s()?.to_vec()) };
        let d = w.cell / UP as f32;
        let x0 = w.grid_origin[0] - 3.5 * d;
        let z0 = w.grid_origin[1] - 3.5 * d;
        let sea = w.sea_level * hs;
        let base: Vec<f32> = f("heights")?.iter().map(|h| h * hs).collect();
        let mut filled: Vec<f32> = f("filled")?.iter().map(|h| h * hs).collect();
        let raster_water = b("water")?;

        let color = b("color")?;
        let forest = b("forest")?;
        let veg = f("sim_veg")?;
        let riparian = f("sim_riparian")?;
        let bio = (0..n * n).flat_map(|k| [forest[k], unit8(veg[k]), unit8(riparian[k]), color[4 * k + 3]]).collect();

        let bed = f("sim_lithBed")?;
        let prov = f("sim_lithProvince")?;
        let sed = f("sim_sed")?;
        let temp = f("sim_temperature")?;
        let geo = (0..n * n).flat_map(|k| [bed[k] * hs, prov[k], sed[k] * hs, temp[k]]).collect();

        let rain = f("sim_rain")?;
        let bar = f("sim_barAge")?;
        let area = f("sim_area")?;
        let plume = f("plume")?;
        let hydro = (0..n * n)
            .flat_map(|k| [rain[k], bar[k], (area[k] / (w.cell * w.cell)).max(1.0).log2(), plume[k]])
            .collect();

        let half = n * UP / 2;
        let mut world = World {
            n,
            fine: n * UP,
            half,
            x0,
            z0,
            d,
            sea,
            height_scale: hs,
            still: Vec::new(),
            base,
            surface: b("surface")?,
            cover: b("cover")?,
            bio,
            geo,
            hydro,
            river_h: vec![0.0; half * half * 4],
            river_a: vec![0.0; half * half * 4],
            river_b: vec![0.0; half * half * 4],
            river_s: vec![1.0; half * half],
        };
        world.rasterize_rivers(scene).context("Flüsse rastern")?;
        // Wo die Korridor-Geometrie liegt, malt das Raster-Wasserfeld nichts.
        let near_river: Vec<bool> = (0..n * n)
            .map(|k| {
                let (i, j) = ((k % n) * UP / 2 + 1, (k / n) * UP / 2 + 1);
                world.river_s[j * half + i] < 0.15
            })
            .collect();
        let raster: Vec<RasterCell> = (0..n * n)
            .map(|k| RasterCell {
                strength: if near_river[k] { 0 } else { raster_water[4 * k] },
                moving: {
                    let (x, z) = (raster_water[4 * k + 2] as i32 - 127, raster_water[4 * k + 3] as i32 - 127);
                    x * x + z * z > 40 * 40 && (raster_water[4 * k + 2] > 0 || raster_water[4 * k + 3] > 0)
                },
            })
            .collect();
        carve_raster_water(n, &mut world.base, &mut filled, &raster, sea);
        world.still = still_water(n, &world.base, &filled, sea);
        let wet: Vec<f32> =
            (0..n * n).map(|k| if world.still[k] - world.base[k] > 0.015 { 1.0 } else { 0.0 }).collect();
        let mut near = wet.clone();
        smooth(n, &mut near, &vec![true; n * n], 3);
        for k in 0..n * n {
            world.cover[4 * k + 2] = unit8(near[k]);
        }
        Ok(world)
    }

    /// Weltpunkt → Texelkoordinate des halben Rasters.
    fn to_half(&self, x: f32, z: f32) -> [f32; 2] {
        [((x - self.x0) / self.d - 0.5) * 0.5, ((z - self.z0) / self.d - 0.5) * 0.5]
    }

    /// Sim-Höhe am Texel `k` des halben Rasters.
    fn base_half(&self, k: usize) -> f32 {
        let f = UP / 2;
        self.base[(k / self.half) / f * self.n + (k % self.half) / f]
    }

    fn rasterize_rivers(&mut self, scene: &Scene) -> anyhow::Result<()> {
        let h = self.half;
        let mut acc = RiverRaster::new(h);

        // Korridor: Bett und Ufer als echte Geometrie. Spiegel = Höhe + Tiefe,
        // gilt damit auch über dem trockenen Ufer; die Uferlinie ergibt sich
        // später aus Bett ∩ Spiegel.
        if scene.manifest.meshes.contains_key("corridor") {
            let (pos, idx) = scene.mesh("corridor")?;
            let cust = scene.buffer("corridor_custom")?.f32s()?;
            let col = scene.buffer("corridor_colors")?.f32s()?;
            let uv = scene.buffer("corridor_uvs")?.f32s()?;
            let uv2 = scene.buffer("corridor_uv2s")?.f32s()?;
            let vert: Vec<[f32; 9]> = (0..pos.len())
                .map(|k| {
                    let q = self.to_half(pos[k][0], pos[k][2]);
                    [
                        q[0],
                        q[1],
                        pos[k][1],
                        pos[k][1] + cust[4 * k],
                        uv[2 * k],
                        uv2[2 * k + 1],
                        col[4 * k] * 2.0 - 1.0,
                        col[4 * k + 1] * 2.0 - 1.0,
                        cust[4 * k + 2].abs() - cust[4 * k + 3] * shore_share(uv2[2 * k + 1]),
                    ]
                })
                .collect();
            for t in idx.as_chunks::<3>().0 {
                raster(h, t.map(|k| vert[k as usize]), |k, a| acc.corridor(k, a));
            }
        }

        // Bänder: Lauf-Größen; ohne Korridor (Delta-Arme, Altarme) auch Bett.
        if scene.manifest.meshes.contains_key("ribbons") {
            let (pos, idx) = scene.mesh("ribbons")?;
            let flows = scene.buffer("ribbon_flows")?.f32s()?;
            let prof = scene.buffer("ribbon_profile")?.f32s()?;
            let col = scene.buffer("ribbon_colors")?.f32s()?;
            let uv = scene.buffer("ribbon_uvs")?.f32s()?;
            let vert: Vec<[f32; 12]> = (0..pos.len())
                .map(|k| {
                    let q = self.to_half(pos[k][0], pos[k][2]);
                    [
                        q[0],
                        q[1],
                        pos[k][1],
                        uv[2 * k],
                        flows[4 * k],
                        flows[4 * k + 1],
                        flows[4 * k + 2],
                        flows[4 * k + 3],
                        prof[4 * k],
                        col[4 * k] * 2.0 - 1.0,
                        col[4 * k + 1] * 2.0 - 1.0,
                        col[4 * k + 3],
                    ]
                })
                .collect();
            for t in idx.as_chunks::<3>().0 {
                raster(h, t.map(|k| vert[k as usize]), |k, a| acc.ribbon(k, a));
            }
        }
        acc.finish(self);
        Ok(())
    }
}

/// Wo im Querprofil des Korridors die Tiefe null wird, als Anteil der
/// Bandbreite: außen 0,875, am Gleithang weit innen (dort liegt die Kiesbank).
/// Aus den Profilen der Exporte abgelesen.
fn shore_share(inner: f32) -> f32 {
    0.875 - 0.87 * inner.clamp(0.0, 1.0)
}

/// Sammelt überlappende Läufe: tiefstes Bett, mittlerer Spiegel.
struct RiverRaster {
    h: usize,
    bed: Vec<f32>,
    level: Vec<f32>,
    weight: Vec<f32>,
    edge: Vec<f32>,
    gravel: Vec<f32>,
    flow: Vec<[f32; 2]>,
    run: Vec<[f32; 4]>,
    run_w: Vec<f32>,
    shore: Vec<f32>,
}

impl RiverRaster {
    fn new(h: usize) -> RiverRaster {
        let n = h * h;
        RiverRaster {
            h,
            bed: vec![f32::INFINITY; n],
            level: vec![0.0; n],
            weight: vec![0.0; n],
            edge: vec![0.0; n],
            gravel: vec![0.0; n],
            flow: vec![[0.0; 2]; n],
            run: vec![[0.0; 4]; n],
            run_w: vec![0.0; n],
            shore: vec![1.0; n],
        }
    }

    fn corridor(&mut self, k: usize, a: [f32; 9]) {
        let mid = 1.0 - a[4].abs();
        let w = mid.max(0.0) + 0.02;
        self.bed[k] = self.bed[k].min(a[2]);
        self.level[k] += a[3] * w;
        self.weight[k] += w;
        self.edge[k] = self.edge[k].max(mid);
        self.gravel[k] = self.gravel[k].max(a[5]);
        self.flow[k][0] += a[6] * w;
        self.flow[k][1] += a[7] * w;
        self.shore[k] = self.shore[k].min(a[8]);
    }

    fn ribbon(&mut self, k: usize, a: [f32; 12]) {
        let across = 2.0 * a[3] - 1.0;
        let mid = (1.0 - across * across).max(0.0);
        let w = mid + 0.02;
        for (r, v) in self.run[k].iter_mut().zip(&a[4..8]) {
            *r += v * w;
        }
        self.run_w[k] += w;
        // Volle Korridor-Strecken haben ihr Bett schon.
        if a[8] < 0.5 && a[11] > 0.15 && self.weight[k] == 0.0 {
            let depth = (0.12 * a[7]).clamp(0.012, 0.10);
            self.bed[k] = self.bed[k].min(a[2] - depth * mid);
            self.level[k] = a[2] * 1e-3;
            self.weight[k] = 1e-3;
            self.edge[k] = 0.6;
            self.flow[k] = [a[9] * w, a[10] * w];
            self.shore[k] = (across.abs() - 1.0) * 0.5 * a[7];
        }
    }

    fn finish(mut self, out: &mut World) {
        let h = self.h;
        let step = 2.0 * out.d;
        // Die Querprofile stehen 4 Texel auseinander und wechseln die Uferlage
        // sprunghaft: längs geglättet, sonst wird die Uferlinie ein Sägeblatt.
        let mask: Vec<bool> = self.weight.iter().map(|w| *w > 0.0).collect();
        for (l, w) in self.level.iter_mut().zip(&self.weight) {
            *l /= w.max(1e-9);
        }
        for f in [&mut self.shore, &mut self.level, &mut self.bed, &mut self.gravel] {
            smooth(h, f, &mask, 4);
        }
        let near = nearest(h, |k| self.weight[k] > 0.0);
        // Ein Ring über den Korridor hinaus, damit bilineares Lesen am Rand nie
        // einen leeren Texel einmischt.
        let level: Vec<f32> = (0..h * h).map(|k| if mask[k] { self.level[k] } else { DRY }).collect();
        let ring = |k: usize| -> Option<(f32, f32, f32)> {
            let (i, j) = (k % h, k / h);
            let (mut b, mut l, mut s, mut n) = (0.0, 0.0, 0.0, 0.0);
            for y in j.saturating_sub(1)..=(j + 1).min(h - 1) {
                for x in i.saturating_sub(1)..=(i + 1).min(h - 1) {
                    let q = y * h + x;
                    if self.weight[q] > 0.0 {
                        b += self.bed[q];
                        l += level[q];
                        s += self.shore[q];
                        n += 1.0;
                    }
                }
            }
            (n > 0.0).then(|| (b / n, l / n, s / n + step))
        };
        for k in 0..h * h {
            let w = self.weight[k];
            let valid = w > 0.0;
            let (bed, lev, shore) =
                if valid { (self.bed[k], level[k], self.shore[k]) } else { ring(k).unwrap_or((0.0, DRY, 1.0)) };
            out.river_s[k] = shore;
            let (src, dist) = near[k];
            let (mut upper, mut lower) = (1e3, DRY);
            if src != NONE {
                let (q, r) = (src as usize, dist * step);
                // Flach eingesenkte Läufe bekommen erst ein sanftes Ufer, tiefe
                // gleich eine Schluchtwand.
                let cut = out.base_half(q) - level[q];
                let bank = (1.6 * cut).clamp(BANK_SLOPE, GORGE_SLOPE);
                upper = self.bed[q].max(level[q]) + bank * r.min(BANK_WIDTH) + GORGE_SLOPE * (r - BANK_WIDTH).max(0.0);
                lower = level[q] - LEVEE_SLOPE * r;
            }
            let f = self.flow[k];
            let len = f[0].hypot(f[1]);
            let dir = if len > 1e-6 { [f[0] / len, f[1] / len] } else { [0.0; 2] };
            out.river_h[4 * k..4 * k + 4].copy_from_slice(&[bed, lev, upper, lower]);
            out.river_a[4 * k..4 * k + 4].copy_from_slice(&[
                dir[0],
                dir[1],
                if valid { self.edge[k].max(0.01) } else { 0.0 },
                self.gravel[k],
            ]);
            if self.run_w[k] > 0.0 {
                for c in 0..4 {
                    out.river_b[4 * k + c] = self.run[k][c] / self.run_w[k];
                }
            }
        }
    }
}

/// Kasten-Glättung (3×3, `rounds`-mal) nur über maskierte Texel.
fn smooth(h: usize, v: &mut [f32], mask: &[bool], rounds: usize) {
    let cells: Vec<usize> = (0..h * h).filter(|&k| mask[k]).collect();
    let mut next = vec![0.0; cells.len()];
    for _ in 0..rounds {
        for (n, &k) in next.iter_mut().zip(&cells) {
            let (i, j) = (k % h, k / h);
            let (mut s, mut w) = (0.0, 0.0);
            for y in j.saturating_sub(1)..=(j + 1).min(h - 1) {
                for x in i.saturating_sub(1)..=(i + 1).min(h - 1) {
                    let q = y * h + x;
                    if mask[q] {
                        s += v[q];
                        w += 1.0;
                    }
                }
            }
            *n = s / w;
        }
        for (n, &k) in next.iter().zip(&cells) {
            v[k] = *n;
        }
    }
}

const NONE: u32 = u32::MAX;

/// Nächste Quelle und Abstand in Texeln, zwei Chamfer-Durchgänge.
fn nearest(h: usize, source: impl Fn(usize) -> bool) -> Vec<(u32, f32)> {
    const DIAG: f32 = std::f32::consts::SQRT_2;
    let mut v: Vec<(u32, f32)> =
        (0..h * h).map(|k| if source(k) { (k as u32, 0.0) } else { (NONE, f32::INFINITY) }).collect();
    let hi = h as i32;
    let mut pass = |cells: &mut dyn Iterator<Item = usize>, near: [(i32, i32, f32); 4]| {
        for k in cells {
            let (i, j) = ((k % h) as i32, (k / h) as i32);
            for (di, dj, w) in near {
                let (a, b) = (i + di, j + dj);
                if a >= 0 && b >= 0 && a < hi && b < hi {
                    let (src, d) = v[(b * hi + a) as usize];
                    if d + w < v[k].1 {
                        v[k] = (src, d + w);
                    }
                }
            }
        }
    };
    pass(&mut (0..h * h), [(-1, 0, 1.0), (0, -1, 1.0), (-1, -1, DIAG), (1, -1, DIAG)]);
    pass(&mut (0..h * h).rev(), [(1, 0, 1.0), (0, 1, 1.0), (1, 1, DIAG), (-1, 1, DIAG)]);
    v
}

/// Zelle des Raster-Wasserfelds (Altarme, Zubringer): Stärke 0…255, fließend?
#[derive(Clone, Copy)]
struct RasterCell {
    strength: u8,
    moving: bool,
}

/// Altarme und Zubringer gibt es in der Sim nur als gemaltes Feld über dem
/// Gelände. Hier bekommen sie eine Mulde mit Spiegel: Altarme je Komponente
/// eben, Zubringer folgen dem Gefälle.
fn carve_raster_water(n: usize, base: &mut [f32], filled: &mut [f32], raster: &[RasterCell], sea: f32) {
    const ON: u8 = 60;
    let mask: Vec<bool> = (0..n * n).map(|k| raster[k].strength > ON && base[k] >= sea).collect();
    let wet = |k: usize| mask[k];
    let mut level = vec![DRY; n * n];
    let mut seen = vec![false; n * n];
    let mut comp = Vec::new();
    for start in 0..n * n {
        if seen[start] || !wet(start) || raster[start].moving {
            continue;
        }
        comp.clear();
        comp.push(start);
        seen[start] = true;
        let mut head = 0;
        while head < comp.len() {
            let k = comp[head];
            head += 1;
            let (i, j) = (k % n, k / n);
            for (a, b) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
                if a < n && b < n && !seen[b * n + a] && wet(b * n + a) && !raster[b * n + a].moving {
                    seen[b * n + a] = true;
                    comp.push(b * n + a);
                }
            }
        }
        let mut hs: Vec<f32> = comp.iter().map(|&k| base[k]).collect();
        hs.sort_by(f32::total_cmp);
        let (low, high) = (hs[hs.len() / 5], hs[hs.len() * 9 / 10]);
        for &k in &comp {
            // Steil liegende Komponenten sind Rinnsale, kein See.
            level[k] = if high - low < 0.25 { low - 0.012 } else { base[k] - 0.012 };
        }
    }
    for k in 0..n * n {
        if !wet(k) {
            continue;
        }
        let s = (raster[k].strength - ON) as f32 / (255 - ON) as f32;
        let (l, depth) =
            if raster[k].moving { (base[k] - 0.012, 0.02 + 0.05 * s) } else { (level[k], 0.02 + 0.15 * s) };
        base[k] = base[k].min(l - depth);
        filled[k] = l;
    }
}

/// So viele Zellen reicht das Spiegelfeld über die Uferlinie hinaus.
const SHORE_RINGS: usize = 2;

/// Seen und Meer: Spiegel je Zelle, etwas über die Uferlinie hinaus, damit die Uferlinie aus Bett ∩ Spiegel entsteht und nicht am Zellrand.
fn still_water(n: usize, base: &[f32], filled: &[f32], sea: f32) -> Vec<f32> {
    let mut own = vec![DRY; n * n];
    for k in 0..n * n {
        if base[k] < sea {
            own[k] = sea;
        } else if filled[k] - base[k] > 0.018 {
            own[k] = filled[k];
        }
    }
    for _ in 0..SHORE_RINGS {
        let prev = own.clone();
        for k in 0..n * n {
            if prev[k] > DRY {
                continue;
            }
            let (i, j) = (k % n, k / n);
            let mut best = DRY;
            for b in j.saturating_sub(1)..=(j + 1).min(n - 1) {
                for a in i.saturating_sub(1)..=(i + 1).min(n - 1) {
                    best = best.max(prev[b * n + a]);
                }
            }
            if best > DRY {
                // Am Auslass liegt der Nachbar tiefer: Spiegel folgt dem Bett,
                // sonst stünde eine Wasserwand am Zellrand.
                own[k] = best.min(base[k] + 0.01);
            }
        }
    }
    own
}

/// Dreieck auf ein h×h-Raster; `v[..2]` sind Texelkoordinaten, der Rest wird
/// interpoliert. Texelmitten auf Kanten zählen mit (keine Nahtlücken).
fn raster<const K: usize>(h: usize, v: [[f32; K]; 3], mut put: impl FnMut(usize, [f32; K])) {
    let [a, b, c] = v;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area.abs() < 1e-12 {
        return;
    }
    let lo = |k: usize| a[k].min(b[k]).min(c[k]).ceil().max(0.0) as usize;
    let hi = |k: usize| a[k].max(b[k]).max(c[k]).floor().min(h as f32 - 1.0);
    let (hx, hy) = (hi(0), hi(1));
    if hx < 0.0 || hy < 0.0 {
        return;
    }
    const E: f32 = -1e-4;
    for y in lo(1)..=hy as usize {
        for x in lo(0)..=hx as usize {
            let (px, py) = (x as f32, y as f32);
            let wb = ((px - a[0]) * (c[1] - a[1]) - (py - a[1]) * (c[0] - a[0])) / area;
            let wc = ((b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0])) / area;
            let wa = 1.0 - wb - wc;
            if wa >= E && wb >= E && wc >= E {
                put(y * h + x, std::array::from_fn(|k| a[k] * wa + b[k] * wb + c[k] * wc));
            }
        }
    }
}

fn unit8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raster_covers_and_interpolates() {
        let mut hit = vec![None; 64];
        raster(8, [[1.0, 1.0, 0.0], [5.0, 1.0, 4.0], [1.0, 5.0, 0.0]], |k, a| hit[k] = Some(a[2]));
        assert_eq!(hit.iter().flatten().count(), 15);
        assert!((hit[8 + 3].unwrap() - 2.0).abs() < 1e-5);
        assert!(hit[8 * 5 + 5].is_none());
    }

    #[test]
    fn nearest_source_and_distance_from_every_side() {
        let h = 9;
        let v = nearest(h, |k| k == 4 * h + 4 || k == 0);
        assert_eq!(v[4 * h + 1], (4 * h as u32 + 4, 3.0));
        assert_eq!(v[8 * h + 4], (4 * h as u32 + 4, 4.0));
        assert_eq!(v[1].0, 0);
        assert!((v[8 * h + 8].1 - 4.0 * std::f32::consts::SQRT_2).abs() < 1e-5);
        assert!(nearest(3, |_| false).iter().all(|c| c.0 == NONE));
    }

    #[test]
    fn oxbow_gets_a_level_pool() {
        let n = 5;
        let mut base: Vec<f32> = (0..25).map(|k| 5.0 + 0.01 * (k % 5) as f32).collect();
        let mut filled = base.clone();
        let mut r = vec![RasterCell { strength: 0, moving: false }; 25];
        for c in &mut r[11..14] {
            c.strength = 255;
        }
        carve_raster_water(n, &mut base, &mut filled, &r, 1.0);
        assert!(filled[11] == filled[13] && filled[12] - base[12] > 0.15);
        assert_eq!(base[0], 5.0);
    }

    #[test]
    fn still_water_reaches_past_shore_without_walls() {
        // Zeile: Meer, Land knapp über dem Meer, Land hoch; See mit tiefem Auslass.
        let n = 4;
        let base = [
            0.5, 1.5, 3.0, 3.0, //
            0.5, 1.5, 3.0, 3.0, //
            9.0, 9.0, 9.0, 9.0, //
            9.0, 5.0, 4.0, 9.0,
        ];
        let mut filled = base;
        filled[13] = 5.5;
        let s = still_water(n, &base, &filled, 1.0);
        assert_eq!(s[0], 1.0);
        assert_eq!(s[1], 1.0);
        assert_eq!(s[2], 1.0);
        assert_eq!(s[3], DRY);
        assert_eq!(s[13], 5.5);
        assert!((s[14] - 4.01).abs() < 1e-5, "Auslass folgt dem Bett: {}", s[14]);
    }
}
