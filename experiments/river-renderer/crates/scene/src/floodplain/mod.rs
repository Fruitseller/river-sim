//! Geschichte der Aue als Felder (Issue #344, `research/konzept-auengeschichte.md`),
//! ohne GPU gerechnet und geprüft. Aus dem Bankalter der Sim werden Bankeinheiten mit
//! ihren früheren Uferlinien (`lobes`), aus `sim_oxbow_*` Altarme in der Reihenfolge,
//! in der ein Bett das andere gelöscht hat (`oxbow`), daraus die mittlere Geländeform
//! (`form`). Die Uferwälle selbst entstehen erst beim Lesen:
//! `shaders/common/aue.wgsl`, in Rust gespiegelt in `read`. `check` misst, ob sich
//! der frühere Lauf aus der Höhe allein ablesen lässt. Zwischen zwei Weltständen gleiten die
//! Felder (`memory`), wie viel dabei springt, zählt `examples/aue-folge.rs`.
//!
//! | Feld | Format | Kanäle |
//! | --- | --- | --- |
//! | `aue_time` | Rgba32Float, (2n)² | R Ablagerungsjahr (im Altarm das Jahr des Abschnürens), außerhalb fortgesetzt · G Weg des Ufers als Schritt in `aue_chron`, wächst zur älteren Seite, je Lappen eigener Bereich · B Abstand zur nächsten Schnittkante (Welt, + ältere Seite, auf ±1 gekappt) · A Spiegel des nächsten Flusses (Welt-Y) |
//! | `aue_form` | Rgba16Float, 2n × 4n | Obere Hälfte: R mittlere Höhenform (Welt-Y, addieren) · G Altarm-Lage (0 Achse, 1 Rand, 4 fern) · B Verlandung (0 offen … 1 verlandet, −1 kein Altarm) · A Deckung 0…1 (Bank oder Altarm; im Fluss und am Steilhang 0). Untere Hälfte, gleiches Weltquadrat: R Höhe des nächsten Walls gegen sein Mittel · G Alterslage des Lappens 0…1 · B Altarm-Ufer (+1 Prallufer … −1 Gleitufer) · A Stärke der Schnittkante 0…1 |
//! | `aue_chron` | Rgba32Float, 4096×13 | Kanal = Stufe 0…3. Zeile 0–7: Weg → Phase (ganzzahlig = Wall) · Zeile 8–9 Höhe und 10–11 Weg (Kanalbreiten) jedes Walls · Zeile 12, Texel 0: ältestes Jahr, Kanalbreiten je Schritt, Zahl der Wälle, Jahr heute |
//!
//! Echt sind Lage und Verlauf jeder Uferlinie, jeder Schnittkante und jedes Altarms, dazu
//! das Tempo, mit dem das Ufer wanderte. Gestaltet ist, WELCHE der vielen früheren
//! Uferlinien einen Wall trägt, wie hoch ein Hochwasser ihn aufwarf und wo er abbricht.

pub mod check;
pub mod demo;
mod form;
mod lobes;
mod memory;
mod oxbow;
pub mod read;
mod shores;

pub use form::filtered_heights;
pub use lobes::Lobe;
pub use memory::Memory;
pub use oxbow::{Arm, Pool, relict};
pub use shores::Shore;

use crate::channel::{self, Input, Station, half_bits, lerp, march::march, smoothstep, station::width_cells};
use crate::{Scene, SceneError};

use std::sync::Mutex;

/// Breite und Höhe von `aue_chron`.
pub const CHRON_SIZE: [usize; 2] = [4096, read::WAY_ROWS + 2 * read::WALL_ROWS + 1];
/// Stufen der Uferlinien: jede behält nur die höchsten der vorigen.
pub const LEVELS: usize = 4;
/// Texel der Felder je Zelle der Sim.
pub(crate) const RES_PER_CELL: usize = 2;
/// Flüsse mit Mäandergürtel (`SimConfig.meanderBeltMinCells`, Zellen Einzugsgebiet).
const BELT_MIN_Q: f32 = 2000.0;
/// Kleinere Bäche schneiden keine Bank in zwei Lappen.
const CUT_MIN_Q: f32 = 700.0;
/// Bankfull-Tiefe je Kanalbreite (`SimConfig.meanderBeltDepthPerWidth`, Sim-Höhe
/// je Welteinheit).
const DEPTH_PER_WIDTH: f32 = 0.0021;

/// Die Felder über dem Weltquadrat der Sim-Raster, wie `channel::WaterFields`.
pub struct AueFields {
    pub res: usize,
    pub time: Vec<[f32; 4]>,
    /// Halbfloat-Bits, zwei Hälften zu je (2n)² übereinander.
    pub form: Vec<[u16; 4]>,
    /// `CHRON_SIZE`, Zeile für Zeile.
    pub chron: Vec<[f32; 4]>,
    /// Weltquadrat: Ecke xz, 1/Kante, Kante (wie `frame.field_rect`).
    pub rect: [f32; 4],
    pub info: Info,
}

/// Kennzahlen für Prüfung und Protokoll, nicht für den Renderer.
pub struct Info {
    /// Kanalbreite der Gürtelflüsse (Zellen, Median).
    pub width: f32,
    pub lobes: Vec<Lobe>,
    /// Lappen je Texel, `u32::MAX` neben jeder Bank.
    pub unit: Vec<u32>,
    /// Bankzellen ohne Lappen (Flecken) und aufgefüllte Lücken in Bänken.
    pub dropped: usize,
    pub closed: usize,
    /// Uferlinien, die im Kreis liefen und deshalb entfallen.
    pub rings: usize,
    pub arms: Vec<Arm>,
    /// Knotenzahl und Alter ALLER Altarme des Exports, auch der verworfenen.
    pub all_arms: Vec<(usize, f32)>,
}

/// Rechnet die drei Felder; einmal je Szene. Wer auch `channel::fields` braucht, ruft
/// `channel::fields_with_floodplain`.
pub fn fields(scene: &Scene) -> Result<AueFields, SceneError> {
    let input = Input::new(scene)?;
    let rivers = channel::flowing(scene, &input)?;
    let past = Past::new(scene, &input, &rivers, true)?;
    Ok(fields_from(&input, &rivers, || rivers.clone(), past, &mut Memory::default()))
}

/// `rivers`: `channel::flowing` zu `input`, beides dasselbe wie für `past`. `shown`: was davon
/// zu sehen ist, in derselben Reihenfolge, dahinter alles, was steht oder versiegt; gleich zu Beginn
/// auf einem eigenen Faden abgefragt, `shown` darf dort also warten.
pub(crate) fn fields_from(
    input: &Input,
    rivers: &[Vec<Station>],
    shown: impl FnOnce() -> Vec<Vec<Station>> + Send,
    past: Past,
    memory: &mut Memory,
) -> AueFields {
    let (n, res) = (input.n, RES_PER_CELL * input.n);
    let Past { year, width, smooth, slope, outline, ahead, nodes, arms, all_arms } = past;
    let lobes::Ahead { origin, hole } = ahead.expect("mit `whole` angelegt");
    // Fluss, Altarme und Schnittkanten wissen nichts von den Wällen.
    let (banks, (level, far), bows, edges, dry, mut surface, base) = std::thread::scope(|scope| {
        let river = scope.spawn(|| {
            crate::step_back();
            let (level, far) = nearest_level(input, rivers, width);
            (level, far.iter().map(|d| d / width).collect::<Vec<f32>>())
        });
        let bows = scope.spawn(|| {
            crate::step_back();
            oxbow::rasterize(input, res, &arms)
        });
        let edges = scope.spawn(|| {
            crate::step_back();
            lobes::borders(&outline, hole)
        });
        let dry = scope.spawn(|| {
            crate::step_back();
            // Was versiegt oder zum Altarm wird, gibt sein Bett mit dem Tempo frei.
            let flows = |r: usize, s: &Station| if r < rivers.len() { 1.0 } else { smoothstep(0.0, 0.2, s.speed) };
            let shown = shown();
            let stations = shown.iter().enumerate().flat_map(|(r, run)| run.iter().map(move |s| (s, flows(r, s))));
            outside_water(input, res, [0.0, memory::SHORE], stations)
        });
        let banks = lobes::lobes(&outline, origin, |p| width_at(&nodes, width, p));
        let bows = bows.join().expect("Altarme");
        let surface = form::Surface::new(n, &smooth, &slope, &banks, &bows, year);
        let base = form::Base::new(input, &smooth, &surface, &bows, year);
        let (river, edges) = (river.join().expect("Fluss"), edges.join().expect("Kanten"));
        (banks, river, bows, edges, dry.join().expect("Ufer"), surface, base)
    });
    surface.cut_by(input, &edges, &bows, &slope, &far);
    let mut time = par_map(res * res, |k| [surface.year[k], banks.way[k], edges.disc[k], sample2(&level, n, k)]);
    let target = |k: usize, had: bool| {
        let (on, cut, b) = (surface.on[k], surface.cut[k], &bows[k]);
        let edge = cut > 0.0 && edges.disc[k].abs() < 0.5;
        if !(had || on > 0.0 || edge || dry[k][1] < 1.0) {
            return None;
        }
        let values =
            [on, cut, b.q, b.fill, b.bank(), time[k][0], time[k][3], banks.set[k], banks.run[k] * surface.walls[k]];
        Some(memory::Target { values, dry: dry[k] })
    };
    let passed = memory.step(f64::from(year), res, target);
    let mut form = par_map(2 * res * res, |t| {
        let k = t % (res * res);
        let texel = if t < res * res {
            [0.0, bows[k].q, bows[k].fill, surface.on[k] * dry[k][0]]
        } else {
            [banks.run[k] * surface.walls[k], banks.set[k], bows[k].bank(), surface.cut[k] * dry[k][0]]
        };
        texel.map(half_bits)
    });
    for (k, v) in memory.shown().filter(|_| passed.is_some()) {
        use memory::{BANK, CUT, FILL, LEVEL, ON, Q, RUN, SET, YEAR};
        (time[k][0], time[k][3]) = (v[YEAR], v[LEVEL]);
        let arm = match v[Q] < 2.0 {
            true => [v[Q], v[FILL], v[BANK]],
            false if bows[k].q >= 2.0 => [bows[k].q, bows[k].fill, bows[k].bank()],
            false => [4.0, -1.0, 0.0],
        };
        form[k] = [0.0, arm[0], arm[1], v[ON] * dry[k][0]].map(half_bits);
        form[res * res + k] = [v[RUN], v[SET], arm[2], v[CUT] * dry[k][0]].map(half_bits);
    }
    let edge = n as f32 * input.cell;
    let rect = [input.origin[0] - 0.5 * input.cell, input.origin[1] - 0.5 * input.cell, 1.0 / edge, edge];
    let mut out = AueFields {
        res,
        time,
        form,
        chron: banks.table.texels,
        rect,
        info: Info {
            width,
            lobes: banks.list,
            unit: banks.unit,
            dropped: banks.dropped,
            closed: banks.closed,
            rings: banks.rings,
            arms,
            all_arms,
        },
    };
    // Erst mit den Wällen zusammen steht fest, wie weit die Mittelform tragen darf.
    let texel = edge / res as f32;
    // Ohne Deckung und Kante ringsum legt der Leser nichts dazu.
    let bare = |k: usize| {
        let (i, j) = (k % res, k / res);
        let columns = i.saturating_sub(1)..(i + 2).min(res);
        let empty = |t: usize| (out.form[t][3] | out.form[res * res + t][3]) & 0x7fff == 0;
        (j.saturating_sub(1)..(j + 2).min(res)).all(|j| columns.clone().all(|i| empty(j * res + i)))
    };
    let detail = par_map(res * res, |k| {
        if bare(k) {
            return 0.0;
        }
        read::aue_relief(&out, [0, 1].map(|c| rect[c] + ([k % res, k / res][c] as f32 + 0.5) * texel))
    });
    let mut form = form::mean_form(input, &base, &surface, &bows, [&level, &far], &detail, width);
    let heights: Vec<_> = memory.heights(passed, |k| form[k] + detail[k]).collect();
    for (k, height) in heights.into_iter().filter(|_| passed.is_some()) {
        form[k] = height - detail[k];
    }
    out.form.iter_mut().zip(form).for_each(|(t, v)| t[0] = half_bits(v));
    out
}

/// Was das Gerinne von früheren Läufen braucht: die sichtbaren Altarme, und woraus sie folgen.
pub(crate) struct Past {
    /// Jahr heute.
    year: f32,
    /// Kanalbreite der Gürtelflüsse (Zellen, Median).
    width: f32,
    /// Geglättete Geländefläche und ihre Steigung (`form`).
    smooth: Vec<f32>,
    slope: Vec<[f32; 2]>,
    outline: lobes::Outline,
    /// Nur mit `whole`.
    ahead: Option<lobes::Ahead>,
    nodes: Vec<([f32; 2], f32)>,
    pub arms: Vec<Arm>,
    all_arms: Vec<(usize, f32)>,
}

impl Past {
    /// `rivers`: nur Fließendes. `whole`: `fields_from` kommt danach, seine längsten Rechnungen
    /// beginnen schon hier auf eigenen Fäden. Wer nur die Altarme will, spart sie.
    pub fn new(scene: &Scene, input: &Input, rivers: &[Vec<Station>], whole: bool) -> Result<Past, SceneError> {
        let n = input.n;
        let year = scene.manifest.world.year as f32;
        let smooth = form::smooth(input);
        let slope = form::slope(input, &smooth);
        let age = bank_age(scene, n)?;
        let nodes = belt_nodes(scene)?;
        let width = median(nodes.iter().map(|m| m.1).collect()).unwrap_or(5.0);
        let cut = rivers.iter().flatten().filter(|s| s.discharge >= CUT_MIN_Q);
        let cut = outside_water(input, n, [0.0], cut.map(|s| (s, 1.0)));
        let wet: Vec<bool> = cut.iter().map(|d| d[0] < 0.5).collect();
        let (outline, ahead) = lobes::outline(n, input.cell, year, &age, &wet, whole);
        let covered = |k: usize| outline.age_at(RES_PER_CELL * RES_PER_CELL * n * (k / n) + RES_PER_CELL * (k % n));
        let depth_per_width = DEPTH_PER_WIDTH * scene.manifest.world.height_scale;
        let flowing = river_beds(input, rivers);
        let ground = oxbow::Ground { depth_per_width, slope: &slope, width, flowing: &flowing };
        let (arms, all_arms) = oxbow::arms(scene, input, covered, &nodes, ground)?;
        Ok(Past { year, width, smooth, slope, outline, ahead, nodes, arms, all_arms })
    }
}

/// Breite des nächsten Knotens der Gürtelflüsse, ohne Knoten `width`.
fn width_at(nodes: &[([f32; 2], f32)], width: f32, p: [f32; 2]) -> f32 {
    let far = |m: &([f32; 2], f32)| (m.0[0] - p[0]).hypot(m.0[1] - p[1]);
    nodes.iter().min_by(|a, b| far(a).total_cmp(&far(b))).map_or(width, |m| m.1)
}

/// Die sichtbaren Altarme: DIE Auskunft, welcher Bogen Wasser führt (`Arm::fill`:
/// offen unter 0,3, Sumpf bis 0,6).
pub(crate) fn visible_arms(scene: &Scene, input: &Input, rivers: &[Vec<Station>]) -> Result<Vec<Arm>, SceneError> {
    Ok(Past::new(scene, input, rivers, false)?.arms)
}

/// `sim_barAge`, −1 = keine Bank; ohne Sim-Felder überall −1.
pub(crate) fn bank_age(scene: &Scene, n: usize) -> Result<Vec<f32>, SceneError> {
    match scene.buffers.get("sim_barAge") {
        Some(b) if b.len() == n * n => b.f32s(),
        Some(b) => Err(SceneError::Invalid {
            what: "sim_barAge".into(),
            why: format!("erwartet {n}×{n} Zellen, gefunden {:?}", b.shape),
        }),
        None => Ok(vec![-1.0; n * n]),
    }
}

/// Mäander-Knoten der Gürtelflüsse: Zellkoordinaten und Kanalbreite (Zellen).
/// Hat kein Fluss die Mindestgröße, zählen alle.
fn belt_nodes(scene: &Scene) -> Result<Vec<([f32; 2], f32)>, SceneError> {
    let (Some(cells), Some(q)) = (scene.buffers.get("sim_meander_cell"), scene.buffers.get("sim_meander_discharge"))
    else {
        return Ok(Vec::new());
    };
    let (cells, q) = (cells.f32s()?, q.f32s()?);
    let width = match scene.buffers.get("sim_meander_width") {
        Some(b) => b.f32s()?,
        None => q.iter().map(|&q| width_cells(q)).collect(),
    };
    if cells.len() != 2 * q.len() || width.len() != q.len() {
        return Err(SceneError::Invalid {
            what: "sim_meander_*".into(),
            why: format!("{} Koordinaten, {} Breiten, {} Abflüsse", cells.len(), width.len(), q.len()),
        });
    }
    let all = |min: f32| -> Vec<_> {
        (0..q.len()).filter(|&k| q[k] >= min).map(|k| ([cells[2 * k], cells[2 * k + 1]], width[k])).collect()
    };
    let belt = all(BELT_MIN_Q);
    Ok(if belt.is_empty() { all(0.0) } else { belt })
}

/// Spiegel des nächsten Gürtelflusses je Sim-Zelle, ohne Fluss der des Meeres, und
/// der Abstand zu ihm (Zellen). Bäche zählen nicht: ihr Spiegel liegt überall knapp
/// unter der Aue, die Höhe über Wasser sagte dort nichts mehr über Hochwasser.
fn nearest_level(input: &Input, rivers: &[Vec<Station>], width: f32) -> (Vec<f32>, Vec<f32>) {
    let n = input.n;
    let big = |r: &&Vec<Station>| r.iter().any(|s| s.discharge >= BELT_MIN_Q);
    let any = rivers.iter().any(|r| big(&r));
    let mut at = vec![f32::INFINITY; n * n];
    for s in rivers.iter().filter(|r| !any || big(r)).flatten() {
        let c = [0, 1].map(|k| ((s.pos[k] - input.origin[k]) / input.cell).round().clamp(0.0, n as f32 - 1.0) as usize);
        let v = &mut at[c[1] * n + c[0]];
        *v = v.min(s.level);
    }
    let seeds: Vec<_> = (0..n * n).filter(|&k| at[k].is_finite()).map(|k| (k, 0.0)).collect();
    let (far, origin) = march(n, &seeds, |_| 1.0, f32::MAX);
    let near: Vec<f32> = origin.iter().map(|&o| if o == u32::MAX { input.sea } else { at[o as usize] }).collect();
    // Auf halbem Weg zwischen zwei Schlingen springt der nächste Spiegel: abseits
    // des Ufers gleitend.
    let calm = blur(&near, n, width as usize);
    let level = (0..n * n).map(|k| lerp(near[k], calm[k], smoothstep(0.6 * width, 1.5 * width, far[k]))).collect();
    (level, far)
}

/// Drei Kastenfilter mit Halbmesser `r`: nahe an einer Glockenkurve.
fn blur(a: &[f32], n: usize, r: usize) -> Vec<f32> {
    let pass = |a: &[f32]| -> Vec<f32> {
        // Zeilen glätten und transponieren: zweimal ergibt beide Achsen.
        let rows = par_map(n, |j| {
            let row = &a[j * n..(j + 1) * n];
            let at = |i: isize| row[i.clamp(0, n as isize - 1) as usize] as f64;
            let mut sum: f64 = (-(r as isize)..=r as isize).map(at).sum();
            (0..n as isize)
                .map(|i| {
                    let v = sum / (2 * r + 1) as f64;
                    sum += at(i + r as isize + 1) - at(i - r as isize);
                    v as f32
                })
                .collect::<Vec<f32>>()
        });
        // In Streifen: quer durch alle Zeilen läge jeder Wert woanders im Speicher.
        const STRIP: usize = 16;
        let strips = par_map(n.div_ceil(STRIP), |s| {
            let from = s * STRIP;
            let count = STRIP.min(n - from);
            let mut out = vec![0.0; count * n];
            for (i, row) in rows.iter().enumerate() {
                (0..count).for_each(|j| out[j * n + i] = row[from + j]);
            }
            out
        });
        strips.concat()
    };
    let mut out = a.to_vec();
    for _ in 0..3 {
        out = pass(&pass(&out));
    }
    out
}

/// Spiegel des Gürtelflusses je Zelle seines Betts, sonst unendlich. Kleinere zählen
/// nicht: sie münden in den Altarm und fließen aus ihm wieder ab.
fn river_beds(input: &Input, rivers: &[Vec<Station>]) -> Vec<f32> {
    let mut out = vec![f32::INFINITY; input.n * input.n];
    for s in rivers.iter().flatten().filter(|s| s.discharge >= BELT_MIN_Q) {
        let c = [0, 1].map(|k| (s.pos[k] - input.origin[k]) / input.cell);
        // Eine Zelle Damm.
        let r = s.half[0].max(s.half[1]) / input.cell + 1.0;
        for [i, j] in disc_texels(c, r, input.n) {
            if (i as f32 - c[0]).hypot(j as f32 - c[1]) <= r {
                let v = &mut out[j * input.n + i];
                *v = v.min(s.level);
            }
        }
    }
    out
}

/// 0 im Wasser der Stützpunkte, 1 außerhalb, Übergang über ein Texel; je Wert von `beside`
/// (aufsteigend) um so viele Texel weiter. Zu jedem Stützpunkt gehört, wie weit er zählt (0…1).
fn outside_water<'a, const M: usize>(
    input: &Input,
    res: usize,
    beside: [f32; M],
    stations: impl Iterator<Item = (&'a Station, f32)>,
) -> Vec<[f32; M]> {
    let texel = input.n as f32 * input.cell / res as f32;
    let mut out = vec![[1.0f32; M]; res * res];
    for (s, part) in stations.filter(|s| s.1 > 0.0) {
        let c = [0, 1].map(|k| (s.pos[k] - input.origin[k] + 0.5 * input.cell) / texel - 0.5);
        let r = 0.5 * (s.half[0] + s.half[1]) / texel;
        for [i, j] in disc_texels(c, r + beside[M - 1] + 1.0, res) {
            let d = (i as f32 - c[0]).hypot(j as f32 - c[1]);
            for (v, beside) in out[j * res + i].iter_mut().zip(beside) {
                let dry = (d - r - beside + 0.5).clamp(0.0, 1.0);
                *v = v.min(if part < 1.0 { lerp(1.0, dry, part) } else { dry });
            }
        }
    }
    out
}

/// Texel im Quadrat mit Halbkante `r` um `c`, innerhalb des Rasters.
fn disc_texels(c: [f32; 2], r: f32, res: usize) -> impl Iterator<Item = [usize; 2]> {
    let range = move |k: usize| ((c[k] - r).ceil().max(0.0) as usize)..((c[k] + r + 1.0).max(0.0) as usize).min(res);
    range(1).flat_map(move |j| range(0).map(move |i| [i, j]))
}

/// Zellfeld bilinear an der Mitte von Texel `k` des doppelten Rasters.
fn sample2(a: &[f32], n: usize, k: usize) -> f32 {
    let axis = |t: usize| {
        let c = t / 2;
        // Texelmitte liegt eine Viertelzelle neben der Zellmitte.
        (c, if t.is_multiple_of(2) { c.saturating_sub(1) } else { (c + 1).min(n - 1) })
    };
    let ((i, i2), (j, j2)) = (axis(k % (2 * n)), axis(k / (2 * n)));
    let row = |j: usize| lerp(a[j * n + i], a[j * n + i2], 0.25);
    lerp(row(j), row(j2), 0.25)
}

/// Quadratisches Raster mit Kante `n`, Zugriff mit Rand.
#[derive(Clone, Copy)]
struct TexelMap {
    n: usize,
}

impl TexelMap {
    fn at(&self, k: usize, d: [i32; 2]) -> Option<usize> {
        let (i, j) = ((k % self.n) as i32 + d[0], (k / self.n) as i32 + d[1]);
        let inside = i >= 0 && j >= 0 && i < self.n as i32 && j < self.n as i32;
        inside.then(|| j as usize * self.n + i as usize)
    }

    /// Die acht Nachbarn.
    fn around(self, k: usize) -> impl Iterator<Item = usize> {
        const DIRS: [[i32; 2]; 8] = [[1, 0], [0, 1], [-1, 0], [0, -1], [1, 1], [-1, 1], [-1, -1], [1, -1]];
        DIRS.into_iter().filter_map(move |d| self.at(k, d))
    }

    /// Zelle eines Texels des doppelten Rasters und sein Versatz gegen ihre Mitte (Zellen).
    fn cell(&self, texel: usize) -> (usize, [f32; 2]) {
        let c = [texel % (RES_PER_CELL * self.n), texel / (RES_PER_CELL * self.n)];
        let off = c.map(|t| ((t % RES_PER_CELL) as f32 + 0.5) / RES_PER_CELL as f32 - 0.5);
        (c[1] / RES_PER_CELL * self.n + c[0] / RES_PER_CELL, off)
    }
}

/// Zusammenhängende Gebiete; `near` hängt die Nachbarn eines Punkts an.
fn patches(count: usize, on: impl Fn(usize) -> bool, near: impl Fn(usize, &mut Vec<usize>)) -> Vec<Vec<usize>> {
    let mut seen: Vec<bool> = (0..count).map(|k| !on(k)).collect();
    let (mut out, mut around) = (Vec::new(), Vec::new());
    for start in 0..count {
        if std::mem::replace(&mut seen[start], true) {
            continue;
        }
        let mut patch = vec![start];
        let mut next = 0;
        while next < patch.len() {
            around.clear();
            near(patch[next], &mut around);
            for &m in &around {
                if !std::mem::replace(&mut seen[m], true) {
                    patch.push(m);
                }
            }
            next += 1;
        }
        out.push(patch);
    }
    out
}

fn median(mut v: Vec<f32>) -> Option<f32> {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied()
}

/// `f(0..count)` auf allen Kernen, Ergebnis in Reihenfolge: hängt nicht von der
/// Aufteilung ab. Wer fertig ist, holt sich den nächsten Block: Bänke füllen nur einen
/// kleinen Teil des Rasters, feste Anteile ließen die meisten Kerne warten.
fn par_map<T: Send>(count: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = crate::threads();
    let block = count.div_ceil(16 * threads).max(1);
    let mut out: Vec<T> = Vec::with_capacity(count);
    // Jeder schreibt gleich an seinen Platz: aus Stücken zusammengesetzt kostete das Kopieren auf
    // einem Kern so viel wie manche Rechnung.
    let blocks = Mutex::new(out.spare_capacity_mut()[..count].chunks_mut(block).enumerate());
    let work = || {
        crate::step_back();
        loop {
            let Some((b, slots)) = blocks.lock().expect("Blöcke").next() else { return };
            slots.iter_mut().enumerate().for_each(|(i, slot)| {
                slot.write(f(b * block + i));
            });
        }
    };
    std::thread::scope(|scope| {
        (0..threads.min(count.div_ceil(block))).for_each(|_| {
            scope.spawn(work);
        });
    });
    // SAFETY: Alle Blöcke sind vergeben und ganz beschrieben; bricht ein Faden ab, endet schon
    // `scope` mit dessen Fehler.
    unsafe { out.set_len(count) };
    out
}

#[cfg(test)]
mod tests;
