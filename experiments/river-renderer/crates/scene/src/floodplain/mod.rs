//! Geschichte der Aue als Felder (Issue #344, `research/konzept-auengeschichte.md`),
//! ohne GPU gerechnet und geprüft. Aus dem Bankalter der Sim werden Linien
//! gleichen Alters (`iso`), aus `sim_oxbow_*` Altarme mit gemessener Resttiefe
//! (`oxbow`), aus dem Welt-Seed eine Folge von Hochwassern (`chron`), daraus
//! die mittlere Geländeform (`form`). Die Rippen selbst entstehen erst beim
//! Lesen: `shaders/common/aue.wgsl`, in Rust gespiegelt in `read`.
//!
//! | Feld | Format | Kanäle |
//! | --- | --- | --- |
//! | `aue_time` | Rgba32Float, (2n)² | R Ablagerungsjahr, außerhalb der Bänke fortgesetzt · G Altersgradient (Jahre/Welt) · B Abstand zur Altersdiskordanz (Welt, + ältere Seite, auf ±1 gekappt) · A Spiegel des nächsten Flusses (Welt-Y) |
//! | `aue_form` | Rgba16Float, (2n)² | R mittlere Höhenform (Welt-Y, addieren) · G Altarm-Lage (0 Achse, 1 Rand, 4 fern) · B Verlandung (0 offen … 1 verlandet, −1 kein Altarm) · A Deckung 0…1 (Bank oder Altarm, im Fluss 0) |
//! | `aue_chron` | Rgba32Float, 4096×4 | Kanal = Stufe 0…3. Zeile 0 Phase zum Jahr, Zeile 1 Hub-Faktor und Zeile 2 Jahr je Ereignis · Zeile 3, Texel 0: Jahr min, Jahr max, T0, Jahr heute |
//!
//! Echt sind Lage und Verlauf jeder Rippe, Kante und jedes Altarms. Zahl und
//! Höhe der Rippen sind gestaltet: die Sim kennt keine Hochwasser.

mod chron;
pub mod demo;
mod form;
mod iso;
mod oxbow;
pub mod read;

pub use chron::Chronicle;
pub use form::filtered_heights;
pub use oxbow::Arm;

use crate::channel::{self, Input, Station, half_bits, lerp, march::march, station::width_cells};
use crate::{Scene, SceneError};

/// Breite und Höhe von `aue_chron`.
pub const CHRON_SIZE: [usize; 2] = [4096, 4];
/// Flüsse mit Mäandergürtel (`SimConfig.meanderBeltMinCells`, Zellen Einzugsgebiet).
const BELT_MIN_Q: f32 = 2000.0;
/// Bankfull-Tiefe je Kanalbreite (`SimConfig.meanderBeltDepthPerWidth`, Sim-Höhe
/// je Welteinheit).
const DEPTH_PER_WIDTH: f32 = 0.0021;
/// Größter Sprung im Alter (Jahre je Zelle), der noch als stetig gilt, wo die
/// Umgebung keinen Gradienten hergibt.
const MIN_JUMP: f32 = 150.0;

/// Die Felder über dem Weltquadrat der Sim-Raster, wie `channel::WaterFields`.
pub struct AueFields {
    pub res: usize,
    pub time: Vec<[f32; 4]>,
    /// Halbfloat-Bits.
    pub form: Vec<[u16; 4]>,
    /// `CHRON_SIZE`, Zeile für Zeile.
    pub chron: Vec<[f32; 4]>,
    /// Weltquadrat: Ecke xz, 1/Kante, Kante (wie `frame.field_rect`).
    pub rect: [f32; 4],
    pub info: Info,
}

/// Kennzahlen für Prüfung und Protokoll, nicht für den Renderer.
pub struct Info {
    pub chronicle: Chronicle,
    /// Kanalbreite der Gürtelflüsse (Zellen, Median).
    pub width: f32,
    /// Median des Altersgradienten junger Bänke (Jahre/Zelle).
    pub gradient: f32,
    pub arms: Vec<Arm>,
    /// Bankzellen, die die Bereinigung verwirft (Säume, Flecken), und Zellen mit
    /// abweichendem Alter, die das Jahr ihrer Umgebung bekommen.
    pub dropped: [usize; 2],
    /// Knotenzahl und Alter ALLER Altarme des Exports, auch der verworfenen.
    pub all_arms: Vec<(usize, f32)>,
}

/// Rechnet die drei Felder; einmal je Szene, nach `channel::fields`.
pub fn fields(scene: &Scene) -> Result<AueFields, SceneError> {
    let input = Input::new(scene)?;
    let (n, res) = (input.n, 2 * input.n);
    let year = scene.manifest.world.year as f32;
    let age = match scene.buffers.get("sim_barAge") {
        Some(b) if b.len() == n * n => b.f32s()?,
        Some(b) => {
            return Err(SceneError::Invalid {
                what: "sim_barAge".into(),
                why: format!("erwartet {n}×{n} Zellen, gefunden {:?}", b.shape),
            });
        }
        None => vec![-1.0; n * n],
    };
    let iso = iso::isochrones(n, input.cell, year, &age);

    let nodes = belt_nodes(scene)?;
    let width = median(nodes.iter().map(|m| m.1).collect()).unwrap_or(5.0);
    let gradient = iso.young_gradient(year).map_or(100.0, |g| g * input.cell);
    // Stufe 1 (Abstand 2·T0) liegt damit eine halbe Kanalbreite auseinander
    // (Strick et al. 2018: Mittel über 19 Flüsse).
    let t0 = 0.25 * width * gradient;
    let chronicle = Chronicle::new(scene.manifest.world.seed as u64, iso.oldest.min(year - 1000.0), year, t0);

    let (arms, all_arms) =
        oxbow::arms(scene, &input, &age, &nodes, DEPTH_PER_WIDTH * scene.manifest.world.height_scale)?;
    let bows = oxbow::rasterize(&input, res, &arms);

    let rivers = channel::rivers(scene, &channel::Params::default())?;
    let level = nearest_level(&input, &rivers);
    let dry = outside_water(&input, res, &rivers);
    let form = form::mean_form(&input, res, year, &iso, &bows, &level);

    let time = (0..res * res).map(|k| [iso.year[k], iso.grad[k], iso.disc[k], sample2(&level, n, k)]).collect();
    let form = (0..res * res)
        .map(|k| {
            let b = &bows[k];
            let on = iso.cover[k].max(b.cover()) * dry[k];
            [form[k], b.q, b.fill, on].map(half_bits)
        })
        .collect();
    let edge = n as f32 * input.cell;
    let rect = [input.origin[0] - 0.5 * input.cell, input.origin[1] - 0.5 * input.cell, 1.0 / edge, edge];
    let chron = chronicle.texels();
    Ok(AueFields {
        res,
        time,
        form,
        chron,
        rect,
        info: Info { chronicle, width, gradient, arms, dropped: iso.dropped, all_arms },
    })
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

/// Spiegel des nächsten Gürtelflusses je Sim-Zelle, ohne Fluss der des Meeres.
/// Bäche zählen nicht: ihr Spiegel liegt überall knapp unter der Aue, die Höhe
/// über Wasser sagte dort nichts mehr über Hochwasser.
fn nearest_level(input: &Input, rivers: &[Vec<Station>]) -> Vec<f32> {
    let n = input.n;
    let mut level = vec![input.sea; n * n];
    let big = |r: &&Vec<Station>| r.iter().any(|s| s.discharge >= BELT_MIN_Q);
    let any = rivers.iter().any(|r| big(&r));
    let mut at = vec![f32::INFINITY; n * n];
    for s in rivers.iter().filter(|r| !any || big(r)).flatten() {
        let c = [0, 1].map(|k| ((s.pos[k] - input.origin[k]) / input.cell).round().clamp(0.0, n as f32 - 1.0) as usize);
        let v = &mut at[c[1] * n + c[0]];
        *v = v.min(s.level);
    }
    let seeds: Vec<_> = (0..n * n).filter(|&k| at[k].is_finite()).map(|k| (k, 0.0)).collect();
    let (_, origin) = march(n, &seeds, |_| 1.0, f32::MAX);
    for (l, &o) in level.iter_mut().zip(&origin) {
        if o != u32::MAX {
            *l = at[o as usize];
        }
    }
    level
}

/// 0 im heutigen Flusswasser, 1 außerhalb, Übergang über ein Texel.
fn outside_water(input: &Input, res: usize, rivers: &[Vec<Station>]) -> Vec<f32> {
    let texel = input.n as f32 * input.cell / res as f32;
    let mut out = vec![1.0f32; res * res];
    for s in rivers.iter().flatten() {
        let c = [0, 1].map(|k| (s.pos[k] - input.origin[k] + 0.5 * input.cell) / texel - 0.5);
        let r = 0.5 * (s.half[0] + s.half[1]) / texel;
        for [i, j] in disc_texels(c, r + 1.0, res) {
            let d = (i as f32 - c[0]).hypot(j as f32 - c[1]);
            let v = &mut out[j * res + i];
            *v = v.min((d - r + 0.5).clamp(0.0, 1.0));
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

fn median(mut v: Vec<f32>) -> Option<f32> {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied()
}

/// `f(0..count)` auf allen Kernen, Ergebnis in Reihenfolge: hängt nicht von der
/// Aufteilung ab.
fn par_map<T: Send>(count: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(4, |v| v.get());
    let step = count.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let f = &f;
        let work: Vec<_> = (0..count)
            .step_by(step)
            .map(|a| scope.spawn(move || (a..(a + step).min(count)).map(f).collect::<Vec<T>>()))
            .collect();
        work.into_iter().flat_map(|w| w.join().expect("Aue-Zeilen")).collect()
    })
}

#[cfg(test)]
mod tests;
