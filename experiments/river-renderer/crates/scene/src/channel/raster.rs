//! Gerinne, Seen und Küste in Raster schreiben. Kacheln laufen parallel über
//! disjunkte Bereiche, das Ergebnis hängt nicht von der Aufteilung ab.

use std::ops::Range;

use super::march::{contour_seeds, march, signed_distance};
use super::quality::Quality;
use super::section::{self, bounds};
use super::spray::{self, Emitter};
use super::station::Station;
use super::still::{Pond, StillWater};
use super::tiles::{self, SimTile};
use super::{Input, Params, Place, lerp, smoothstep};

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
    /// Wie sich neue Betten öffnen und Läufe wandern, leer ohne Übergang; s. `opening.rs`.
    pub opening: super::opening::Opening,
    /// Form der Deltas, leer ohne; s. `delta.rs`.
    pub delta: super::delta::Relief,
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
    /// Der Anteil der Dämme an `lo`, ohne die aufgefüllte Aue.
    dam: f32,
    /// Spiegel stehenden Wassers; der der Gerinne steht in `sum`.
    level: f32,
    /// Hier steht See oder Meer: Gerinne ziehen ihre Rinne, aber keine Dämme. Nur in Kacheln mit Lauf gesetzt.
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
    dam: -1e3,
    level: NO_WATER,
    standing: false,
    pond: None,
    shore: 4.0,
    bed: 1e9,
    sum: [0.0; 11],
    weight: 0.0,
};

const TILE: usize = 128;
/// Kante der Blöcke einer Kachel, die auf Stillwasser geprüft werden (Texel).
const BLOCK: usize = 16;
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

/// `ground` gehört zu den Höhen von `input`, `still` zu seinem Wasser.
pub(super) fn rasterize(
    input: &Input,
    quality: &Quality,
    rivers: &[Vec<Station>],
    params: &Params,
    ground: Ground,
    still: StillWater,
) -> WaterFields {
    let res = params.res;
    let Ground { closed, coast } = ground;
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

    let centre = |c: usize, i: usize| corner[c] + (i as f32 + 0.5) * texel;
    // Zellen, aus denen `still` die Texel ab `from` liest.
    let cells = |c: usize, from: usize, count: usize| {
        let cell = |i: usize| (centre(c, i) - input.origin[c]) / input.cell;
        let (a, b) = (cell(from).floor() - 1.0, cell(from + count).ceil() + 2.0);
        (a.max(0.0) as usize)..(b as usize).min(input.n)
    };
    // Spiegel einer Kachel ohne Lauf, auf der er überall derselbe ist: Dann ist sie schon fertig.
    let plain = |t: usize| {
        let around = || [cells(0, t % tiles * TILE, TILE), cells(1, t / tiles * TILE, TILE)];
        bins[t].is_empty().then(|| still.everywhere(input, around())).flatten()
    };
    let tile = |t: usize, Scratch { acc, near }: &mut Scratch| {
        let first = [t % tiles * TILE, t / tiles * TILE];
        let [xs, ys]: [[f32; TILE]; 2] = [0, 1].map(|c| std::array::from_fn(|i| centre(c, first[c] + i)));
        let at = |q: usize| [xs[q % TILE], ys[q / TILE]];
        // Lage der Spalten und Zeilen im Sim-Raster.
        let places: [[Place; TILE]; 2] =
            [(0, xs), (1, ys)].map(|(c, axis)| axis.map(|v| input.place((v - input.origin[c]) / input.cell)));
        let place = |q: usize| [places[0][q % TILE], places[1][q / TILE]];
        acc.clear();
        acc.resize(TILE * TILE, EMPTY);
        for block in 0..(TILE / BLOCK).pow(2) {
            let from = [block % (TILE / BLOCK) * BLOCK, block / (TILE / BLOCK) * BLOCK];
            let around = [0, 1].map(|c| cells(c, first[c] + from[c], BLOCK));
            if still.everywhere(input, around) == Some(NO_WATER) {
                continue;
            }
            for q in (0..BLOCK * BLOCK).map(|b| (from[1] + b / BLOCK) * TILE + from[0] + b % BLOCK) {
                let s = still.on(input, place(q));
                let highest = s.pond.map_or(s.level, |p| s.level.max(p.level));
                // Ohne Lauf ändert es nichts: Es gilt überall der Spiegel des stehenden Wassers.
                let standing = !bins[t].is_empty() && highest > input.sample_at(&input.h, place(q)) + 0.006;
                acc[q] = Acc { level: s.level, standing, pond: s.pond, ..EMPTY };
            }
        }
        for run in bins[t].chunk_by(|a, b| a.0 == b.0) {
            let river = &rivers[run[0].0 as usize];
            let pair = |k: u32| [&river[k as usize], &river[k as usize + 1]];
            near.clear();
            // Weiter weg prägt kein Abschnitt dieses Laufs noch etwas.
            let widest = run.iter().map(|&(_, k)| section::reach_within(pair(k))).fold(0.0, f32::max);
            for &(_, k) in run {
                let [a, b] = pair(k);
                let far = section::reach(a).max(section::reach(b));
                let range = |c: usize| {
                    let texel = |p: f32| (p - corner[c]) / texel - first[c] as f32;
                    let (lo, hi) = (texel(a.pos[c].min(b.pos[c]) - far), texel(a.pos[c].max(b.pos[c]) + far));
                    (lo.max(0.0) as usize)..(hi.max(0.0).ceil() as usize).min(TILE)
                };
                // Vor der Quelle und hinter dem Ende hört ein Gerinne auf, eine runde Kappe
                // schnitte Dellen in den Hang. Altwasser endet rund.
                let ends = [k == 0, k as usize + 2 == river.len()].map(|end| end && a.speed > 0.0);
                near.segment(k, [a.pos, b.pos], ends, [range(0), range(1)], [&xs, &ys], widest);
            }
            for q in near.found() {
                let (dd, k, u) = (near.dd[q], near.k[q], near.u[q]);
                if dd == f32::MAX {
                    continue;
                }
                let [a, b] = pair(k);
                let (st, p) = (between(a, b, u), at(q));
                let e = [p[0] - st.pos[0], p[1] - st.pos[1]];
                let n = dd.sqrt() * (-st.tan[1] * e[0] + st.tan[0] * e[1]).signum();
                let levee = section::levee_reach(&st);
                if n.abs() < section::reach_beside(&st, levee) {
                    acc[q].add(&st, n, levee, input.sample_at(&closed, place(q)));
                }
            }
        }
        for (q, a) in acc.iter_mut().enumerate() {
            // Blöcke in Schnellen: Hindernisse für Wasser und Auge zugleich.
            if a.weight > 0.0 && a.shore < 0.04 && a.sum[5] / a.weight > 0.13 && params.boulders > 0.0 {
                // Nicht im Prallhang: dort steht die Wand selbst.
                let clear = 1.0 - smoothstep(0.25, 0.5, a.sum[0] / a.weight);
                let top = section::boulder(at(q), params.boulders * clear * (a.sum[4] / a.weight).min(1.0));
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
        delta: Default::default(),
    };
    let mut simulated = vec![false; res * res];
    let mut flow = vec![[0.0f32; 4]; half * half];
    // Wo kein Lauf hinreicht: kein Einschnitt, das Ufer fern.
    let nothing = [NO_CUT, EMPTY.shore, 0.0, 0.0].map(half_bits);
    let calm = [0.0, 0.0, 0.0, EMPTY.half()];
    // Fracht, Gletschermilch und Huminstoffe der Zellen an einem Texel.
    let stuff = |x: usize, y: usize| {
        let c = [centre(0, x), centre(1, y)];
        quality.at(input, (c[0] - input.origin[0]) / input.cell, (c[1] - input.origin[1]) / input.cell)
    };
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let write_plain = |t: usize, level: f32, b: &mut Part| {
        b.level.iter_mut().for_each(|row| row.fill([level, EMPTY.lo]));
        b.channel.iter_mut().for_each(|row| row.fill(nothing));
        b.flow.iter_mut().for_each(|row| row.fill(calm));
        b.flow_bits.iter_mut().for_each(|row| row.fill(calm.map(half_bits)));
        for (j, row) in b.quality.iter_mut().enumerate() {
            for (i, out) in row.iter_mut().enumerate() {
                let [silt, milk, humus] = stuff(t % tiles * TILE + 2 * i, t / tiles * TILE + 2 * j).map(byte);
                *out = [silt, milk, humus, 0];
            }
        }
    };
    // Jeder Texel wird sofort zu seiner Ausgabe: alle `Acc` zusammen wären 1,6 GB.
    let write = |t: usize, acc: &[Acc], b: &mut Part| {
        let (ti, tj) = (t % tiles, t / tiles);
        for (q, a) in acc.iter().enumerate() {
            let (i, j) = (q % TILE, q / TILE);
            let (x, y) = (ti * TILE + i, tj * TILE + j);
            if x >= res || y >= res {
                continue;
            }
            if a.weight == 0.0 && a.pond.is_none() {
                b.level[j][i] = [a.level, EMPTY.lo];
                b.channel[j][i] = nothing;
                if x % 2 == 0 && y % 2 == 0 {
                    let [silt, milk, humus] = stuff(x, y).map(byte);
                    b.quality[j / 2][i / 2] = [silt, milk, humus, 0];
                    b.flow[j / 2][i / 2] = calm;
                    b.flow_bits[j / 2][i / 2] = calm.map(half_bits);
                }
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
                // Abseits der Läufe (Seen) gilt das Feld der Zellen.
                let near = smoothstep(0.25, 0.0, a.shore);
                let cells = stuff(x, y);
                let mut q: [f32; 4] =
                    std::array::from_fn(|i| if i < 3 { lerp(cells[i], a.sum[7 + i] / w, near) } else { 0.0 });
                q[3] = a.sum[10] / w * near;
                if a.pond.is_some() {
                    q[2] = q[2].max(0.6 * (1.0 - near)); // Laub und Algen
                }
                b.quality[j / 2][i / 2] = q.map(byte);
                let v = [a.sum[2] / w, a.sum[3] / w, (a.sum[4] / w).min(1.0), a.half()];
                b.flow[j / 2][i / 2] = v;
                b.flow_bits[j / 2][i / 2] = v.map(half_bits);
            }
        }
    };
    let mut level = split(&mut out.level, res, TILE).into_iter();
    let mut channel = split(&mut out.channel, res, TILE).into_iter();
    let mut quality = split(&mut out.quality, half, TILE / 2).into_iter();
    let mut marks = split(&mut simulated, res, TILE).into_iter();
    let mut speeds = split(&mut flow, half, TILE / 2).into_iter();
    // Die feinste Stufe entsteht mit den Kacheln, die gröberen danach.
    out.flow.resize(half * half, [0; 4]);
    let mut bits = split(&mut out.flow, half, TILE / 2).into_iter();
    let jobs = (0..tiles * tiles).map(|t| {
        let part = Part {
            level: level.next().unwrap_or_default(),
            channel: channel.next().unwrap_or_default(),
            quality: quality.next().unwrap_or_default(),
            simulated: marks.next().unwrap_or_default(),
            flow: speeds.next().unwrap_or_default(),
            flow_bits: bits.next().unwrap_or_default(),
        };
        (t, part)
    });
    // Die längsten zuerst, sonst wartet am Ende alles auf eine.
    let mut jobs: Vec<_> = jobs.collect();
    jobs.sort_by_key(|(t, _)| std::cmp::Reverse(bins[*t].len()));
    parallel(jobs, Scratch::default, |scratch, (t, mut part)| match plain(t) {
        Some(level) => write_plain(t, level, &mut part),
        None => {
            tile(t, scratch);
            write(t, &scratch.acc, &mut part);
        }
    });
    out.sim = tiles::build(res, &simulated, &out.level, |i, j| {
        let p = [(i as f32 + 0.5) * texel / input.cell - 0.5, (j as f32 + 0.5) * texel / input.cell - 0.5];
        out.coast.distance(p[0], p[1])
    });
    let mut size = half;
    while size > 1 {
        size /= 2;
        let mut coarse = vec![[0.0f32; 4]; size * size];
        by_rows(&mut coarse, size, |k| {
            let q = (k / size * 2) * (2 * size) + k % size * 2;
            std::array::from_fn(|c| {
                0.25 * (flow[q][c] + flow[q + 1][c] + flow[q + 2 * size][c] + flow[q + 2 * size + 1][c])
            })
        });
        flow = coarse;
        let from = out.flow.len();
        out.flow.resize(from + size * size, [0; 4]);
        by_rows(&mut out.flow[from..], size, |k| flow[k].map(half_bits));
    }
    out
}

/// Arbeitspuffer eines Fadens, ein Eintrag je Texel der Kachel.
#[derive(Default)]
struct Scratch {
    acc: Vec<Acc>,
    near: Near,
}

/// So viele Texel rechnet die Suche auf einmal.
const LANES: usize = 8;

/// Der nächste Abschnitt eines Laufs je Texel. Drei Felder statt eines Tupels und innen Schleifen
/// fester Länge ohne Sprünge: Nur so bündelt der Übersetzer die Texel (halbe Zeit je Texel).
#[derive(Default)]
struct Near {
    /// Abstand im Quadrat (Welt), `MAX` wo keiner hinreicht.
    dd: Vec<f32>,
    /// Nummer des Abschnitts und Lage darin 0…1.
    k: Vec<u32>,
    u: Vec<f32>,
    /// Texel, an denen etwas stehen kann, von und bis: Spalten, Zeilen.
    range: [[usize; 2]; 2],
}

impl Near {
    fn clear(&mut self) {
        self.dd.clear();
        self.dd.resize(TILE * TILE, f32::MAX);
        self.k.resize(TILE * TILE, 0);
        self.u.resize(TILE * TILE, 0.0);
        self.range = [[TILE, 0]; 2];
    }

    /// Prüft den Abschnitt `k` von `a` nach `b` an den Texeln `columns` × `rows`, soweit sie nicht
    /// weiter als `widest` von ihm liegen. `ends`: Er hört an diesem Ende auf.
    fn segment(
        &mut self,
        k: u32,
        [a, b]: [[f32; 2]; 2],
        ends: [bool; 2],
        [columns, rows]: [Range<usize>; 2],
        [xs, ys]: [&[f32; TILE]; 2],
        widest: f32,
    ) {
        if columns.is_empty() || rows.is_empty() {
            return;
        }
        for (own, new) in self.range.iter_mut().zip([&columns, &rows]) {
            *own = [own[0].min(new.start), own[1].max(new.end)];
        }
        let d = [b[0] - a[0], b[1] - a[1]];
        let len2 = (d[0] * d[0] + d[1] * d[1]).max(1e-12);
        let from = if ends[0] { 0.0 } else { f32::MIN };
        let to = if ends[1] { 1.0 } else { f32::MAX };
        let texel = xs[1] - xs[0];
        for j in rows {
            let y = ys[j];
            // Spalten, die in dieser Zeile nahe genug sind, einen Texel zu viel je Seite.
            let beside = (a[1].min(b[1]) - y).max(y - a[1].max(b[1])).max(0.0);
            let across = (widest * widest - beside * beside).max(0.0).sqrt();
            let column = |x: f32| (x - xs[0]) / texel;
            let first = ((column(a[0].min(b[0]) - across) - 1.0).max(0.0) as usize).max(columns.start);
            let last = ((column(a[0].max(b[0]) + across) + 2.0).max(0.0) as usize).min(columns.end);
            if beside > widest || first >= last {
                continue;
            }
            let row = j * TILE..(j + 1) * TILE;
            let xs = xs.as_chunks::<LANES>().0;
            let dds = self.dd[row.clone()].as_chunks_mut::<LANES>().0;
            let ks = self.k[row.clone()].as_chunks_mut::<LANES>().0;
            let us = self.u[row].as_chunks_mut::<LANES>().0;
            for c in first / LANES..last.div_ceil(LANES) {
                let (x, dd, near, along) = (&xs[c], &mut dds[c], &mut ks[c], &mut us[c]);
                let (mut far, mut at) = ([0.0f32; LANES], [0.0f32; LANES]);
                for l in 0..LANES {
                    let v = [x[l] - a[0], y - a[1]];
                    let u = (v[0] * d[0] + v[1] * d[1]) / len2;
                    let t = if u < 0.0 { 0.0 } else { u };
                    let t = if t > 1.0 { 1.0 } else { t };
                    let e = [v[0] - t * d[0], v[1] - t * d[1]];
                    let square = e[0] * e[0] + e[1] * e[1];
                    let square = if u < from { f32::MAX } else { square };
                    far[l] = if u > to { f32::MAX } else { square };
                    at[l] = t;
                }
                let within = |i: usize| i.saturating_sub(c * LANES).min(LANES);
                far[..within(first)].fill(f32::MAX);
                far[within(last)..].fill(f32::MAX);
                for l in 0..LANES {
                    let closer = far[l] < dd[l];
                    near[l] = if closer { k } else { near[l] };
                    along[l] = if closer { at[l] } else { along[l] };
                    dd[l] = if closer { far[l] } else { dd[l] };
                }
            }
        }
    }

    /// Texel, an denen ein Abschnitt gefunden sein kann.
    fn found(&self) -> impl Iterator<Item = usize> + use<> {
        let [columns, rows] = self.range.map(|[from, to]| from..to);
        rows.flat_map(move |j| columns.clone().map(move |i| j * TILE + i))
    }
}

/// Eine Kachel jeder Ausgabe von `rasterize`, je Zeile ein Stück.
struct Part<'a> {
    level: Vec<&'a mut [[f32; 2]]>,
    channel: Vec<&'a mut [[u16; 4]]>,
    quality: Vec<&'a mut [[u8; 4]]>,
    simulated: Vec<&'a mut [bool]>,
    flow: Vec<&'a mut [[f32; 4]]>,
    flow_bits: Vec<&'a mut [[u16; 4]]>,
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

/// Arbeitet `jobs` auf allen Plätzen ab (`crew::share`); jeder schreibt nur in das, was er mitbringt.
/// `buffers` legt je Faden an, was er von Auftrag zu Auftrag wiederverwendet.
pub(super) fn parallel<J: Send, B>(jobs: Vec<J>, buffers: impl Fn() -> B + Sync, work: impl Fn(&mut B, J) + Sync) {
    let count = jobs.len();
    let queue = std::sync::Mutex::new(jobs.into_iter());
    crate::crew::share(count, buffers, |own| {
        let Some(job) = queue.lock().expect("Schlange").next() else { return false };
        work(own, job);
        true
    });
}

/// Füllt `out` in Streifen aus ganzen Zeilen, verteilt über `crew::share`: `f(Zeilen, Streifen)`. Nimmt jeder Streifen alle
/// Beiträge in derselben Reihenfolge, haben seine Summen dieselben Bits wie in einem Durchgang über alles.
pub(super) fn by_strips<T: Send>(out: &mut [T], width: usize, f: impl Fn(Range<usize>, &mut [T]) + Sync) {
    const ROWS: usize = 16;
    let strips: Vec<(usize, &mut [T])> = out.chunks_mut(ROWS * width).enumerate().collect();
    parallel(strips, || (), |_, (s, strip)| f(s * ROWS..s * ROWS + strip.len() / width, strip));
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
    /// `levee`: `section::levee_reach(st)`.
    fn add(&mut self, st: &Station, n: f32, levee: f32, closed: f32) {
        let b = bounds(st, n, levee);
        // Altwasser kommt nach den Flüssen dran und lässt ihre Dämme stehen: trüge sein flaches
        // Ufer einen ab, stünde dort das Wasser des Nachbarn frei. Dessen aufgefüllte Aue weicht ihm
        // dagegen: Sie reicht bis ans Altwasser und stünde dort als Wand. Auch der Damm läuft aus, wo
        // das Altwasser so viel näher ist, dass dessen Spiegel gilt.
        // Dasselbe gilt für ein Bett ohne Wasser: seine Rinne wäre schmaler als ein Texel und stünde
        // im Damm des Nachbarn als Kette von Löchern.
        let width = st.half[0] + st.half[1];
        let calm = st.still();
        let still = calm * if b.shore > 0.0 { 1.0 } else { smoothstep(0.05, 0.02, width) };
        let hi = st.level + b.hi;
        let dam = smoothstep(0.35, 0.12, self.shore - b.shore);
        self.hi = self.hi.min(lerp(hi, hi.max(self.dam), still * dam));
        // Wo schon ein See oder das Meer auf gleicher Höhe steht, gibt es kein Ufer.
        let bank = if self.standing { 0.0 } else { smoothstep(0.02, 0.05, st.level - self.level) };
        self.dam = self.dam.max(st.level + b.lo - 6.0 * (1.0 - bank));
        self.lo = self.lo.max(self.dam);
        if b.shore > 0.0 {
            // Ein trockenes Bett, viel Kies und kaum Wasser, bleibt aufgefüllt, bis es zuwächst: im
            // groben Raster der Sim ist die alte Rinne nur eine Kette tiefer Zellen.
            let bed = (st.bar[0].max(st.bar[1]) - 4.0 * width).max(0.0);
            let size = smoothstep(0.03, 0.09, width + bed) * (1.0 - smoothstep(0.35, 0.8, st.slope));
            let past = (b.shore - levee - bed).max(0.0);
            self.lo = self.lo.max(closed - 0.01 - 1.5 * past * past - 4.0 * (1.0 - size * bank));
        }
        self.shore = self.shore.min(b.shore);
        let w = (-b.shore.max(-0.3) / 0.04).max(-60.0).exp() * st.discharge.sqrt();
        // Stromstrich über dem Thalweg (Manning: u ∝ h^(2/3)), im Bogen an der
        // Oberfläche nach außen; am Ufer bleibt das Wasser fast stehen.
        let deep = if b.share > 0.0 { b.share.powf(2.0 / 3.0) } else { 0.0 };
        let u = st.speed * lerp(0.22, 1.0, deep);
        let out = 0.14 * st.bend * u;
        let v = [st.tan[0] * u - st.tan[1] * out, st.tan[1] * u + st.tan[0] * out];
        // Weißwasser: Schießen (Froude), Schwellen unter schnellem Wasser und der
        // Anprall am Prallhang.
        // Riffel brechen in Bändern quer zum Lauf, die über die Breite zerreißen;
        // die Fahnen stromab zieht die Simulation daraus.
        let (fast, broad) = (smoothstep(0.10, 0.36, st.speed), smoothstep(0.10, 0.4, st.half[0] + st.half[1]));
        let riffle = if st.riffle > 0.0 && fast > 0.0 && broad > 0.0 {
            let [a, b] = section::noises([st.s / 0.17 + 0.5 * n, st.s / 0.12], [n / 0.42, n / 0.20], [81, 82]);
            let torn = a * 0.65 + b * 0.35;
            // Im Tiefland kräuselt eine Schwelle das Wasser nur, weiß wird sie erst im Gefälle.
            let steep = lerp(0.30, 1.0, smoothstep(0.05, 0.18, st.slope));
            0.95 * lerp(0.10, 1.0, smoothstep(-0.05, 0.40, torn)) * st.riffle * steep * fast * broad
        } else {
            0.0
        };
        let against = 0.5 * smoothstep(0.55, 0.95, b.side) * smoothstep(0.15, 0.4, st.speed);
        let foam = (st.foam.max(riffle) * lerp(0.55, 1.0, b.share)).max(against);
        // Becken unter dem Fall: rund um den Aufprall, das Riffel trägt es als 1…2.
        let reach = 1.1 * (st.half[0] + st.half[1]).max(0.05);
        let boil =
            if st.pool[1] > 0.0 { st.pool[1] * (-(st.pool[0].powi(2) + n * n) / (reach * reach)).exp() } else { 0.0 };
        let foam = foam.max(boil);
        let level = st.level - section::level_drop(levee, b.shore);
        let t = section::tint(st, n);
        let half = 0.5 * (st.half[0] + st.half[1]);
        // Stehendes Wasser hat keinen Prallhang: dort trägt die Seite die Lage im Wind.
        let side = lerp(b.side, st.veil[0], calm);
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
    pub(super) fn sample_far(&self, a: &[f32], [x, z]: [Place; 2]) -> f32 {
        let v = |di: usize, dj: usize| a[(z.cell + dj) * self.n + x.cell + di].min(40.0);
        lerp(lerp(v(0, 0), v(1, 0), x.part), lerp(v(0, 1), v(1, 1), x.part), z.part)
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
    use super::super::tests::from_half;
    use super::*;

    /// Zieht ein Lauf durch einen tieferen See ohne Tümpel, gilt gleich neben seiner Rinne der Spiegel des Sees, und dort
    /// steht kein Damm.
    #[test]
    fn a_run_through_a_lake_leaves_no_banks() {
        let (n, cell, bed, lake) = (64, 0.16, 0.0, 0.3);
        let all = |v: f32| vec![v; n * n];
        let input = Input {
            n,
            cell,
            origin: [0.0; 2],
            sea: -1.0,
            h: all(bed),
            filled: all(lake),
            ice: all(0.0),
            floodplain: vec![false; n * n],
            area: Vec::new(),
            receiver: Vec::new(),
            disturb: Vec::new(),
        };
        let river = (0..100).map(|i| Station {
            pos: [1.0 + 0.08 * i as f32, 5.0],
            tan: [1.0, 0.0],
            s: 0.08 * i as f32,
            discharge: 5000.0,
            level: lake + 0.1,
            half: [0.3; 2],
            depth: 0.1,
            speed: 0.4,
            open: 1.0,
            ..Station::default()
        });
        let params = Params { res: 512, boulders: 0.0, ..Params::default() };
        let (ground, still) = (Ground::new(&input), StillWater::new(&input));
        let out = rasterize(&input, &Quality::clear(n), &[river.collect()], &params, ground, still);
        let mut beside = 0;
        for (level, channel) in out.level.iter().zip(&out.channel) {
            let shore = from_half(channel[1]);
            // Ohne Lauf in Reichweite ist das Ufer `EMPTY.shore` weit weg.
            if shore > 0.06 && shore < EMPTY.shore {
                assert!((level[0] - lake).abs() < 1e-4 && level[1] < bed, "{level:?}, {shore} neben dem Lauf");
                beside += 1;
            }
        }
        assert!(beside > 10_000, "nur {beside} Texel neben dem Lauf");
    }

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
            a.add(&creek, z, section::levee_reach(&creek), 1.0);
            a.add(&bed, z - 0.2, section::levee_reach(&bed), 1.0);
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
            a.add(&river, z, section::levee_reach(&river), 1.0);
            a.add(&bed, z - 1.25, section::levee_reach(&bed), 1.0);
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
