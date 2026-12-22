//! Gerinne, Seen und Küste in Raster schreiben. Kacheln laufen parallel über
//! disjunkte Bereiche, das Ergebnis hängt nicht von der Aufteilung ab.

use super::march::{contour_seeds, march, signed_distance};
use super::quality::Quality;
use super::section::{self, bounds};
use super::spray::{self, Emitter};
use super::station::Station;
use super::still::{Pond, StillWater};
use super::tiles::{self, SimTile};
use super::{Input, Params, lerp, noise, smoothstep};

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
    /// Uferlinie (negativ im Wasser), z Seite (−1 Gleithang … +1 Prallhang, unter −1 der Kies eines verlassenen Betts),
    /// w Riffel (0 Kolk … 1); Halbfloat-Bits.
    pub channel: Vec<[u16; 4]>,
    /// Halbe Auflösung, alle Mip-Stufen hintereinander: xy Geschwindigkeit
    /// (Welt/s), z Weißwasser, w Halbbreite.
    pub flow: Vec<[u16; 4]>,
    /// Halbe Auflösung: Fracht, Gletschermilch, Huminstoffe, Bindung der
    /// Strömungssimulation (`Station::hold`), je 0…255.
    pub quality: Vec<[u8; 4]>,
    pub coast: Coast,
    /// Kacheln der Strömungssimulation (Flüsse und Küstenstreifen).
    pub sim: Vec<SimTile>,
    /// Quellen der Gischt.
    pub spray: Vec<Emitter>,
    /// Quelle des Schwebstoffstoßes je Zelle (n², 0…255), leer ohne; s. `silt.rs`.
    pub silt: Vec<u8>,
    /// Kantenlänge und Texel des Felds, mit dem sich neue Betten öffnen, 0 ohne; s. `opening.rs`.
    pub opening: (usize, Vec<[u16; 2]>),
}

/// Küste auf dem Sim-Raster.
pub struct Coast {
    pub n: usize,
    /// x Abstand zur Küstenlinie (Welt, + im Meer), y Laufzeit der Wellen (s).
    pub data: Vec<[f32; 2]>,
}

impl Coast {
    /// Abstand zur Küstenlinie (Welt, + im Meer), bilinear an Zellkoordinaten.
    pub fn distance(&self, x: f32, z: f32) -> f32 {
        let m = self.n as f32 - 1.001;
        let (x, z) = (x.clamp(0.0, m), z.clamp(0.0, m));
        let (i, j) = (x as usize, z as usize);
        let at = |a: usize, b: usize| self.data[b * self.n + a][0];
        let (u, v) = (x - i as f32, z - j as f32);
        lerp(lerp(at(i, j), at(i + 1, j), u), lerp(at(i, j + 1), at(i + 1, j + 1), u), v)
    }
}

/// Summen eines Texels über alle Gerinne.
#[derive(Clone, Copy)]
struct Acc {
    hi: f32,
    lo: f32,
    /// Spiegel stehenden Wassers; der der Gerinne steht in `sum`.
    level: f32,
    /// Hier steht See oder Meer: Gerinne ziehen ihre Rinne, aber keine Dämme.
    standing: bool,
    /// Tümpel der Aue an dieser Stelle oder in Ufernähe.
    pond: Option<Pond>,
    shore: f32,
    /// Lage im Kies verlassener Betten: 0 am letzten Wasser, 1 an der alten Uferlinie.
    bed: f32,
    /// Seite, Riffel, vx, vz, Schaum, Halbbreite, Spiegel, drei Stoffe, Bindung,
    /// gewichtet mit der Nähe zum Wasser: an Zusammenflüssen geht alles stetig
    /// ineinander über.
    sum: [f32; 11],
    weight: f32,
}

const EMPTY: Acc = Acc {
    hi: 1e3,
    lo: -1e3,
    level: NO_WATER,
    standing: false,
    pond: None,
    shore: 4.0,
    bed: 1e9,
    sum: [0.0; 11],
    weight: 0.0,
};

const TILE: usize = 128;
/// Tiefste fließende Wassersäule (Kolk im engen Bogen).
const COLUMN_MAX: f32 = 0.34;

/// Was allein an der Höhe hängt. Rechnet lange auf wenigen Kernen: wer kann, fängt damit an,
/// bevor die Läufe feststehen.
pub(super) struct Ground {
    closed: Vec<f32>,
    coast: Coast,
}

impl Ground {
    pub fn new(input: &Input) -> Ground {
        std::thread::scope(|scope| {
            let closed = scope.spawn(|| {
                crate::step_back();
                closed_ground(input)
            });
            let coast = coast(input);
            Ground { closed: closed.join().expect("Grund"), coast }
        })
    }
}

/// `ground` gehört zu den Höhen von `input`.
pub(super) fn rasterize(
    input: &Input,
    quality: &Quality,
    rivers: &[Vec<Station>],
    params: &Params,
    ground: Ground,
) -> WaterFields {
    let res = params.res;
    let Ground { closed, coast } = ground;
    let still = StillWater::new(input);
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

    // `acc` und `best` sind Arbeitspuffer eines Fadens, ein Eintrag je Texel der Kachel.
    let tile = |t: usize, acc: &mut Vec<Acc>, best: &mut Vec<(f32, u32, f32)>| {
        let (ti, tj) = (t % tiles, t / tiles);
        let at = |i: usize, j: usize| [corner[0] + (i as f32 + 0.5) * texel, corner[1] + (j as f32 + 0.5) * texel];
        acc.clear();
        if bins[t].is_empty() {
            let cells = |c: usize, i: usize| {
                let cell = |t: usize| (corner[c] + (t as f32 + 0.5) * texel - input.origin[c]) / input.cell;
                let (a, b) = (cell(i * TILE).floor() - 1.0, cell((i + 1) * TILE).ceil() + 2.0);
                (a.max(0.0) as usize)..(b as usize).min(input.n)
            };
            if let Some(level) = still.everywhere(input, [cells(0, ti), cells(1, tj)]) {
                acc.resize(TILE * TILE, Acc { level, ..EMPTY });
                return;
            }
        }
        acc.extend((0..TILE * TILE).map(|q| {
            let p = at(ti * TILE + q % TILE, tj * TILE + q / TILE);
            let s = still.at(input, p);
            let c = [(p[0] - input.origin[0]) / input.cell, (p[1] - input.origin[1]) / input.cell];
            let highest = s.pond.map_or(s.level, |p| s.level.max(p.level));
            let standing = highest > input.sample(&input.h, c[0], c[1]) + 0.006;
            Acc { level: s.level, standing, pond: s.pond, ..EMPTY }
        }));
        best.resize(TILE * TILE, (f32::MAX, 0, 0.0));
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
                        // Vor der Quelle und hinter dem Ende hört ein Gerinne auf, eine
                        // runde Kappe schnitte Dellen in den Hang. Altwasser endet rund.
                        let beyond = (k == 0 && u < 0.0) || (k as usize + 2 == river.len() && u > 1.0);
                        if beyond && a.speed > 0.0 {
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
            // Blöcke in Schnellen: Hindernisse für Wasser und Auge zugleich.
            if a.weight > 0.0 && a.shore < 0.04 && a.sum[5] / a.weight > 0.13 && params.boulders > 0.0 {
                // Nicht im Prallhang: dort steht die Wand selbst.
                let clear = 1.0 - smoothstep(0.25, 0.5, a.sum[0] / a.weight);
                let top = section::boulder(p, params.boulders * clear * (a.sum[4] / a.weight).min(1.0));
                let rock = a.sum[6] / a.weight + top - 2.0 * a.shore.max(0.0);
                a.hi = a.hi.max(rock);
                a.lo = a.lo.max(rock.min(a.hi));
            }
        }
    };

    let half = res / 2;
    let mut out = WaterFields {
        res,
        level: vec![[0.0; 2]; res * res],
        channel: vec![[0; 4]; res * res],
        flow: Vec::new(),
        quality: vec![[0; 4]; half * half],
        coast,
        sim: Vec::new(),
        spray: spray::emitters(input, rivers),
        silt: Vec::new(),
        opening: Default::default(),
    };
    let mut simulated = vec![false; res * res];
    let mut flow = vec![[0.0f32; 4]; half * half];
    // Jeder Texel wird sofort zu seiner Ausgabe: alle `Acc` zusammen wären 1,6 GB.
    let write = |t: usize, acc: &[Acc], b: &mut Part| {
        let (ti, tj) = (t % tiles, t / tiles);
        for (q, a) in acc.iter().enumerate() {
            let (i, j) = (q % TILE, q / TILE);
            let (x, y) = (ti * TILE + i, tj * TILE + j);
            if x >= res || y >= res {
                continue;
            }
            let w = a.weight.max(1e-20);
            // Bezug der Solltiefe ist der Spiegel desselben Texels, auch wo W
            // jenseits des Ufers abfällt: W − Tiefe ergibt wieder `hi`.
            // Ein Tümpel endet, wo das Ufer eines tieferen Gerinnes ihn anschneidet.
            let pond = a.pond.filter(|_| a.shore > 0.0);
            let mut still = pond.map_or(a.level, |p| a.level.max(p.level.min(a.hi - 0.003)));
            let mut level = still;
            if a.weight > 0.0 {
                let river = a.sum[6] / w;
                // Hat sich ein Lauf tiefer eingeschnitten als der See daneben
                // (Klamm), gilt in ihm sein Spiegel und der See endet am Ufer.
                let cut = if a.shore > 0.0 { still.min(a.hi - 0.003) } else { still.min(river) };
                still = lerp(still, cut, smoothstep(0.03, 0.10, a.level - river));
                level = still.max(river);
            }
            // Liegt das Bett eines tieferen Nachbarn darunter, fällt das Wasser
            // zu ihm hinab: fließend steht nirgends mehr als `COLUMN_MAX`.
            if a.weight > 0.0 {
                level = level.min(a.hi + COLUMN_MAX).max(still);
            }
            // In See und Meer gilt neben der Rinne deren Spiegel.
            if a.standing && a.shore > 0.0 {
                level = lerp(level, still, smoothstep(0.0, 0.05, a.shore));
            }
            // Schneidet ein tieferer Nachbar das Ufer an, endet das Wasser dort.
            if a.weight > 0.0 && a.shore > 0.0 && level > still {
                level = level.min(a.hi - 0.003).max(still);
            }
            // Im Kies eines verlassenen Betts liegt der Spiegel knapp unter dem Grund, gleich welcher Lauf
            // der nächste ist: der Shader hielte ihn sonst nur auf einer Seite der Grenze für Ufer.
            if a.shore > 0.0 && a.bed < 1.5 {
                level = level.max(a.lo.min(a.hi) - 0.2 - 3.0 * (a.bed - 0.9).max(0.0));
            }
            let (mut lo, mut hi, mut shore, mut riffle) = (a.lo, a.hi, a.shore, a.sum[1] / w);
            // Tümpel: Grund und Ufer aus der Mulde der Sim. Im Gerinne gilt dessen Bett.
            if let Some(p) = pond.filter(|p| a.shore > 0.02 && a.hi > p.level) {
                let (top, floor) = p.bounds(a.hi - p.level);
                hi = hi.min(level.max(p.level) + top);
                lo = if p.depth > 0.0 { p.level + floor } else { lo.max(p.level + floor) };
                // Für Ufermaterial und Bewuchs ein Altwasser: Schlick und Schilf.
                shore = shore.min(if p.depth > 0.0 { -0.5 * p.depth } else { p.shore });
                riffle = lerp(riffle, -0.45, smoothstep(0.02, 0.10, a.shore));
            }
            let depth = if hi < 900.0 { level - hi } else { NO_CUT };
            b.level[j][i] = [level, lo.min(hi)];
            b.channel[j][i] = [depth, shore, a.side(), riffle].map(half_bits);
            // Simuliert wird, was mindestens fünf Texel breit ist und fließt.
            let moving = (a.sum[2] / w).hypot(a.sum[3] / w) > 0.01;
            b.simulated[j][i] = a.weight > 0.0 && a.shore < 0.06 && a.sum[5] / w > 0.065 && moving;
            if x % 2 == 0 && y % 2 == 0 && x / 2 < half && y / 2 < half {
                let p = [corner[0] + (x as f32 + 0.5) * texel, corner[1] + (y as f32 + 0.5) * texel];
                let c = [(p[0] - input.origin[0]) / input.cell, (p[1] - input.origin[1]) / input.cell];
                // Abseits der Läufe (Seen) gilt das Feld der Zellen.
                let near = smoothstep(0.25, 0.0, a.shore);
                let cells = quality.at(input, c[0], c[1]);
                let mut q: [f32; 4] =
                    std::array::from_fn(|i| if i < 3 { lerp(cells[i], a.sum[7 + i] / w, near) } else { 0.0 });
                q[3] = a.sum[10] / w * near;
                if a.pond.is_some() {
                    q[2] = q[2].max(0.6 * (1.0 - near)); // Laub und Algen
                }
                b.quality[j / 2][i / 2] = q.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                let v = [a.sum[2] / w, a.sum[3] / w, (a.sum[4] / w).min(1.0), a.half()];
                b.flow[j / 2][i / 2] = v;
            }
        }
    };
    let mut level = split(&mut out.level, res, TILE).into_iter();
    let mut channel = split(&mut out.channel, res, TILE).into_iter();
    let mut quality = split(&mut out.quality, half, TILE / 2).into_iter();
    let mut marks = split(&mut simulated, res, TILE).into_iter();
    let mut speeds = split(&mut flow, half, TILE / 2).into_iter();
    let jobs = (0..tiles * tiles).map(|t| {
        let part = Part {
            level: level.next().unwrap_or_default(),
            channel: channel.next().unwrap_or_default(),
            quality: quality.next().unwrap_or_default(),
            simulated: marks.next().unwrap_or_default(),
            flow: speeds.next().unwrap_or_default(),
        };
        (t, part)
    });
    let buffers = || (Vec::new(), Vec::new());
    parallel(jobs.collect(), buffers, |(acc, best), (t, mut part)| {
        tile(t, acc, best);
        write(t, acc, &mut part);
    });
    out.sim = tiles::build(res, &simulated, &out.level, |i, j| {
        let p = [(i as f32 + 0.5) * texel / input.cell - 0.5, (j as f32 + 0.5) * texel / input.cell - 0.5];
        out.coast.distance(p[0], p[1])
    });
    let mut size = half;
    loop {
        let from = out.flow.len();
        out.flow.resize(from + size * size, [0; 4]);
        by_rows(&mut out.flow[from..], size, |k| flow[k].map(half_bits));
        if size == 1 {
            return out;
        }
        size /= 2;
        let mut coarse = vec![[0.0f32; 4]; size * size];
        by_rows(&mut coarse, size, |k| {
            let q = (k / size * 2) * (2 * size) + k % size * 2;
            std::array::from_fn(|c| {
                0.25 * (flow[q][c] + flow[q + 1][c] + flow[q + 2 * size][c] + flow[q + 2 * size + 1][c])
            })
        });
        flow = coarse;
    }
}

/// Eine Kachel jeder Ausgabe von `rasterize`, je Zeile ein Stück.
struct Part<'a> {
    level: Vec<&'a mut [[f32; 2]]>,
    channel: Vec<&'a mut [[u16; 4]]>,
    quality: Vec<&'a mut [[u8; 4]]>,
    simulated: Vec<&'a mut [bool]>,
    flow: Vec<&'a mut [[f32; 4]]>,
}

/// Zerlegt ein quadratisches Raster in Kacheln, zeilenweise geordnet.
fn split<T>(out: &mut [T], width: usize, tile: usize) -> Vec<Vec<&mut [T]>> {
    let tiles = width.div_ceil(tile);
    let mut parts: Vec<Vec<&mut [T]>> = (0..tiles * tiles).map(|_| Vec::with_capacity(tile)).collect();
    for (y, row) in out.chunks_mut(width).enumerate() {
        for (i, piece) in row.chunks_mut(tile).enumerate() {
            parts[y / tile * tiles + i].push(piece);
        }
    }
    parts
}

/// Arbeitet `jobs` auf allen Kernen ab; jeder schreibt nur in das, was er mitbringt.
/// `buffers` legt je Faden an, was er von Auftrag zu Auftrag wiederverwendet.
fn parallel<J: Send, B>(jobs: Vec<J>, buffers: impl Fn() -> B + Sync, work: impl Fn(&mut B, J) + Sync) {
    let threads = crate::threads().min(jobs.len());
    let queue = std::sync::Mutex::new(jobs.into_iter());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                crate::step_back();
                let mut own = buffers();
                loop {
                    let Some(job) = queue.lock().expect("Schlange").next() else { return };
                    work(&mut own, job);
                }
            });
        }
    });
}

/// `out[k] = f(k)`, zeilenweise parallel, sobald es sich lohnt.
fn by_rows<T: Send>(out: &mut [T], width: usize, f: impl Fn(usize) -> T + Sync) {
    let chunk = width * 32;
    let fill = |(c, part): (usize, &mut [T])| part.iter_mut().enumerate().for_each(|(i, v)| *v = f(c * chunk + i));
    if out.len() < 1 << 16 {
        return out.chunks_mut(chunk).enumerate().for_each(fill);
    }
    parallel(out.chunks_mut(chunk).enumerate().collect(), || (), |_, job| fill(job));
}

impl Acc {
    /// Halbbreite, wie der Shader sie liest. Im Kies eines verlassenen Betts nie viel schmaler als
    /// er: der Shader multipliziert sie gefiltert mit der Seite, und wo an ein Rinnsal ein Fluss
    /// grenzt, ergäbe das einen Streifen ohne Kies.
    fn half(&self) -> f32 {
        let half = self.sum[5] / self.weight.max(1e-20);
        if self.shore <= 0.0 { half } else { half.max(self.shore / self.bed.max(1e-4) / 6.0) }
    }

    /// Seite, wie der Shader sie liest: seine `bar_position` ergibt im Kies eines verlassenen
    /// Betts `bed`, dafür geht sie unter −1.
    fn side(&self) -> f32 {
        let (side, width) = (self.sum[0] / self.weight.max(1e-20), 2.0 * self.half());
        let bar = |inner: f32| width * (0.18 + 1.25 * inner * inner);
        let wide = self.shore / self.bed.max(1e-4);
        if self.shore <= 0.0 || wide <= bar(side.min(0.0)) {
            return side;
        }
        let inner = ((wide / width.max(1e-4) - 0.18) / 1.25).max(0.0).sqrt();
        side.max(0.0) * (1.0 - smoothstep(0.0, 0.3, inner)) - inner
    }

    /// `closed`: Aue ohne schmale Gräben. Die Rinne der Sim liegt oft ein, zwei
    /// Zellen neben der Mittellinie und bliebe als trockener Doppelgraben stehen;
    /// an größeren Flüssen wird sie aufgefüllt.
    fn add(&mut self, st: &Station, n: f32, closed: f32) {
        let b = bounds(st, n);
        // Altwasser kommt nach den Flüssen dran und lässt ihre Dämme stehen: trüge sein flaches
        // Ufer einen ab, stünde dort das Wasser des Nachbarn frei.
        // Dasselbe gilt für ein Bett ohne Wasser: seine Rinne wäre schmaler als ein Texel und stünde
        // im Damm des Nachbarn als Kette von Löchern.
        let width = st.half[0] + st.half[1];
        let still = if st.speed > 0.0 {
            0.0
        } else if b.shore > 0.0 {
            1.0
        } else {
            smoothstep(0.05, 0.02, width)
        };
        let hi = st.level + b.hi;
        self.hi = self.hi.min(lerp(hi, hi.max(self.lo), still));
        // Wo schon ein See oder das Meer auf gleicher Höhe steht, gibt es kein Ufer.
        let bank = if self.standing { 0.0 } else { smoothstep(0.02, 0.05, st.level - self.level) };
        self.lo = self.lo.max(st.level + b.lo - 6.0 * (1.0 - bank));
        if b.shore > 0.0 {
            // Ein trockenes Bett, viel Kies und kaum Wasser, bleibt aufgefüllt, bis es zuwächst: im
            // groben Raster der Sim ist die alte Rinne nur eine Kette tiefer Zellen.
            let bed = (st.bar[0].max(st.bar[1]) - 4.0 * width).max(0.0);
            let size = smoothstep(0.03, 0.09, width + bed) * (1.0 - smoothstep(0.35, 0.8, st.slope));
            let past = (b.shore - section::levee_reach(st) - bed).max(0.0);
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
        // Riffel brechen in Bändern quer zum Lauf, die über die Breite zerreißen;
        // die Fahnen stromab zieht die Simulation daraus.
        let torn = noise(st.s / 0.17 + 0.5 * n, n / 0.42, 81) * 0.65 + noise(st.s / 0.12, n / 0.20, 82) * 0.35;
        let riffle = 0.95
            * lerp(0.10, 1.0, smoothstep(-0.05, 0.40, torn))
            * st.riffle.max(0.0)
            // Im Tiefland kräuselt eine Schwelle das Wasser nur, weiß wird sie erst im Gefälle.
            * lerp(0.30, 1.0, smoothstep(0.05, 0.18, st.slope))
            * smoothstep(0.10, 0.36, st.speed)
            * smoothstep(0.10, 0.4, st.half[0] + st.half[1]);
        let against = 0.5 * smoothstep(0.55, 0.95, b.side) * smoothstep(0.15, 0.4, st.speed);
        let foam = (st.foam.max(riffle) * lerp(0.55, 1.0, b.share)).max(against);
        // Becken unter dem Fall: rund um den Aufprall, das Riffel trägt es als 1…2.
        let reach = 1.1 * (st.half[0] + st.half[1]).max(0.05);
        let boil = st.pool[1] * (-(st.pool[0].powi(2) + n * n) / (reach * reach)).exp();
        let foam = foam.max(boil);
        let level = st.level - section::level_drop(st, b.shore);
        let t = section::tint(st, n);
        let half = 0.5 * (st.half[0] + st.half[1]);
        // Stehendes Wasser hat keinen Prallhang: dort trägt die Seite die Lage im Wind.
        let side = if st.speed > 0.0 { b.side } else { st.veil[0] };
        // Wo sich das Wasser aus seinem Bett zurückzieht, reicht der Kies weiter, als die Breite es
        // hergibt.
        let bar = st.bar[usize::from(n > 0.0)];
        let bar = bar * smoothstep(1.6, 2.6, bar / width.max(1e-4));
        if bar > 0.0 {
            self.bed = self.bed.min(b.shore.max(0.0) / bar);
        }
        let values = [
            side,
            if boil > 0.02 { 1.0 + boil } else { st.riffle },
            v[0],
            v[1],
            foam,
            half,
            level,
            t[0],
            t[1],
            t[2],
            st.hold,
        ];
        for (s, v) in self.sum.iter_mut().zip(values) {
            *s += w * v;
        }
        self.weight += w;
    }
}

fn between(a: &Station, b: &Station, t: f32) -> Station {
    let l = |x: f32, y: f32| lerp(x, y, t);
    let l2 = |x: [f32; 2], y: [f32; 2]| [l(x[0], y[0]), l(x[1], y[1])];
    let l3 = |x: [f32; 3], y: [f32; 3]| std::array::from_fn(|c| l(x[c], y[c]));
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
        tint: l3(a.tint, b.tint),
        trib: l3(a.trib, b.trib),
        veil: [b.veil[0], l(a.veil[1], b.veil[1]), l(a.veil[2], b.veil[2])],
        hold: l(a.hold, b.hold),
        pool: l2(a.pool, b.pool),
    }
}

impl Input {
    /// Bilinear, unendliche Abstände auf einen großen Wert gekappt.
    pub(super) fn sample_far(&self, a: &[f32], c: [f32; 2]) -> f32 {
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

/// Abstand zur Küste und Laufzeit der Wellen: im Flachen läuft die Welle
/// langsamer, die Kämme (Isolinien) drehen sich dadurch zum Strand.
fn coast(input: &Input) -> Coast {
    let n = input.n;
    let f: Vec<f32> = input.h.iter().map(|h| input.sea - h).collect();
    // Schwerewelle im Flachen, wie die Strömungssimulation (GRAVITY, SEA_DEPTH_CAP).
    let speed = |k: usize| (2.2 * f[k].clamp(0.02, 0.55)).sqrt();
    let seeds: Vec<_> = contour_seeds(n, &f).into_iter().map(|(k, d)| (k, d * input.cell / speed(k))).collect();
    let (dist, time) = std::thread::scope(|scope| {
        let dist = scope.spawn(|| {
            crate::step_back();
            signed_distance(n, &f, 200.0)
        });
        let cost = |k: usize| if f[k] > 0.0 { input.cell / speed(k) } else { f32::INFINITY };
        let time = march(n, &seeds, cost, 120.0).0;
        (dist.join().expect("Abstand"), time)
    });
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Bach neben dem Bett, das der Strich trockengelegt hat, quer geschnitten im Texelmaß.
    #[test]
    fn a_dry_bed_keeps_its_gravel_and_no_trench() {
        let run = |half: f32, bar: f32, speed: f32, discharge: f32, level: f32| Station {
            tan: [1.0, 0.0],
            half: [half; 2],
            bar: [bar; 2],
            depth: 0.3 * half,
            open: 1.0,
            speed,
            discharge,
            level,
            ..Station::default()
        };
        let (creek, bed) = (run(0.06, 0.02, 0.4, 900.0, 0.90), run(0.006, 0.36, 0.0, 1.0, 0.85));
        let cut = |z: f32| {
            let mut a = EMPTY;
            a.add(&creek, z, 1.0);
            a.add(&bed, z - 0.2, 1.0);
            a
        };
        for shift in 0..5 {
            let hi = [-1, 0, 1].map(|k| cut(0.2 + 0.0025 * shift as f32 + 0.0275 * k as f32).hi);
            assert!(hi[1] > hi[0].min(hi[2]) - 0.02, "Loch in der Mitte: {hi:?}");
        }
        // Lage auf der Bank wie `bar_position` im Shader: Kies bis fast an die alte Uferlinie.
        let bank = |z: f32| {
            let a = cut(z);
            a.shore / (2.0 * a.half() * (0.18 + 1.25 * a.side().min(0.0).powi(2)))
        };
        assert!(bank(0.45) < 0.75 && bank(0.54) > 0.85, "{} {}", bank(0.45), bank(0.54));
    }

    /// Grenzt an den Kies eines verlassenen Betts ein breiter Fluss, reißt der Kies an der Grenze
    /// nicht ab, auch wenn der Shader Seite und Breite getrennt filtert.
    #[test]
    fn the_gravel_of_a_dry_bed_reaches_across_to_the_next_river() {
        let run = |half: f32, bar: f32, speed: f32, discharge: f32| Station {
            tan: [1.0, 0.0],
            half: [half; 2],
            bar: [bar; 2],
            depth: 0.3 * half,
            open: 1.0,
            speed,
            discharge,
            ..Station::default()
        };
        let (river, bed) = (run(0.35, 0.1, 0.8, 4000.0), run(0.006, 0.6, 0.0, 1.0));
        let at = |z: f32| {
            let mut a = EMPTY;
            a.add(&river, z, 1.0);
            a.add(&bed, z - 1.25, 1.0);
            (a.shore, a.side(), a.half(), a.bed)
        };
        // Mitten zwischen zwei Texeln; die Breite liegt in halber Auflösung.
        let texel = 0.0275;
        for k in 0..90 {
            let z = 0.60 + 0.005 * k as f32;
            let (a, b) = (at(z - 0.5 * texel), at(z + 0.5 * texel));
            let (shore, side) = (0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1));
            let half = 0.5 * (at(z - texel).2 + at(z + texel).2);
            let position = shore / (2.0 * half * (0.18 + 1.25 * side.min(0.0).powi(2)));
            let bed = 0.5 * (a.3 + b.3);
            assert!(bed > 1.0 || shore < 0.2 || (position - bed).abs() < 0.15, "z {z}: Lage {position} statt {bed}");
        }
    }
}
