//! Was die Gerinne von Weltstand zu Weltstand mitnehmen: neue Arme wachsen ein, verlassene
//! versiegen, beides in Sim-Jahren. Alle 1000 Jahre koppelt die Sim ihre Mäander in EINEM
//! Schritt neu ans Flussnetz; ohne Gedächtnis spränge das Bild.
//!
//! Behalten werden nur die zuletzt gezeigten Läufe und die Höhen dazu (für `wall.rs`). Lage, Breite,
//! Spiegel und alles Übrige in `Size` nähern sich dem neuen Stand wie eine kritisch gedämpfte Feder
//! (`memory::ease`). Altarme laufen mit: aus der abgeschnittenen Schleife wird im selben Bett stehendes
//! Wasser. Einwachsende und versiegende Arme sind gewöhnliche Läufe, Bett, Kies und Bewuchs folgen also
//! von selbst.

use std::cell::LazyCell;

use super::network::dist;
use super::raster::parallel;
use super::station::{LEAP, Station, WIDTH_CAP_CELLS};
use super::{Input, lerp, smoothstep};
use crate::floodplain::par_map;

/// Zeitkonstanten (Sim-Jahre): nach dem Viereinhalbfachen, also 180 und 150 Jahren, sind es
/// 94 %. Gegenstück `WaterRender.ribbonGrowYears` und `ribbonGhostYears`.
const GROW: f32 = 40.0;
const DRY: f32 = 33.0;
/// Ein verlassenes großes Bett verliert zuerst seine Strömung und den Schaum. In den Kolken bleibt sein Wasser
/// stehen und verlandet erst nach und nach: nach 1100 Jahren sind es 94 %.
const STILL: f32 = 12.0;
const POOL: f32 = 240.0;
/// So breit (Welt) war ein Lauf, in dessen Kolken Wasser bleibt.
const POOLS: [f32; 2] = [0.15, 0.35];
/// Über so viele Stützpunkte läuft ein Tümpel längs aus.
const TAPER: f32 = 14.0;
/// So breit, im Verhältnis zum alten Bett, wird aus einem Bach darin ein Fluss.
const BROOK: [f32; 2] = [0.15, 0.28];
/// Seitwärts folgt der gezeigte Lauf schneller, sonst läge er neben seiner Rinne.
const SLIDE: f32 = 12.0;
/// Schmaler (Halbbreite, Welt) zeigt das Raster einen versiegenden Arm nicht mehr.
const GONE: f32 = 0.012;
/// Schmaler (Welt) ist vom Kies eines verlassenen Betts nichts mehr zu sehen.
const BED: f32 = 0.05;
/// So breit, im Verhältnis zum Bett, sind die letzten Kieslinsen darin.
const LENS: f32 = 0.45;
/// So hoch (Welt) darf das Gelände über dem alten Spiegel liegen, sonst ist das Bett verschüttet.
const BURIED: f32 = 0.4;
/// Kürzer verlassen (Stützpunkte) und davor wie dahinter vom selben Lauf gedeckt: Zittern
/// der Mittellinie.
const JITTER: usize = 8;
/// So tief (Welt) unter dem Gelände beginnt der Spiegel eines neuen Arms.
const RILL: f32 = 0.008;
/// Kürzer gedeckt versiegt ein Lauf durchgehend, sonst zerfiele er in Stücke.
const TOUCH: usize = 16;
/// Nach so vielen Jahren (Zeitsprung) sagen die Höhen des vorigen Stands nichts mehr über eine Wand: Dann liegt
/// jeder Hang neben einem wandernden Lauf tiefer als vorher.
const AGES: f64 = 2000.0;
/// Weniger Stützpunkte zeichnen keinen Lauf.
const MIN_RUN: usize = 3;
/// So weit (Stützpunkte) zieht der Spiegel des Nachbarn einen angrenzenden Lauf mit.
const LEAN: f32 = 24.0;

/// Teil `channel` von `scene::Memory`.
#[derive(Clone, Default)]
pub struct Memory {
    /// Jahr des letzten Stands, `None` = leer.
    year: Option<f64>,
    shown: Vec<Run>,
    /// Seine Höhen (Welt-Y).
    ground: Vec<f32>,
    /// Wen sein Wasser verlassen hat.
    pub(super) left: super::station::Left,
}

/// Ein gezeigter Lauf; `dry` = in der Sim verlassen.
#[derive(Clone)]
struct Run {
    stations: Vec<Station>,
    lag: Vec<Lag>,
    dry: bool,
    /// Eines verlassenen Betts: seit wie vielen Jahren, und wie weit Wasser und Kies je Seite
    /// reichten, als der Fluss ging.
    since: f32,
    full: Vec<[f32; 2]>,
}

/// Größen, die sich angleichen: Halbbreiten, Tiefe, Bänke, Abfluss, Schaum, Tempo; ab `LEVEL`,
/// was kein Lauf verliert: Spiegel, Riffel, drei Stoffe, Bogen; zuletzt der Versatz (Welt).
type Size = [f32; 16];
/// Breite und Tiefe des Wassers; Schaum und Tempo.
const WATER: [usize; 3] = [0, 1, 2];
const FLOW: [usize; 2] = [6, 7];
const LEVEL: usize = 8;
const RIFFLE: usize = 9;
const BEND: usize = 13;
const OFFSET: usize = 14;

/// Was einem Stützpunkt zu seinem Ziel fehlt, und wie schnell es sich ändert (je Jahr).
#[derive(Clone, Copy, Default)]
struct Lag {
    off: Size,
    rate: Size,
    /// Wie sehr ein großes Bett ohne Zufluss ist, und wie viel Wasser darin zurückbleibt: 0 Riffel … 1 Kolk.
    calm: f32,
    pool: f32,
}

/// Alter Lauf an einem Stützpunkt und dessen Rückstand.
type Was<'a> = Option<(&'a Station, Option<&'a Lag>)>;

impl Lag {
    /// `years` weiter; `turned`: der Lauf fließt jetzt andersherum, links ist rechts.
    fn after(mut self, years: f32, turned: bool) -> Lag {
        for v in [&mut self.off, &mut self.rate].into_iter().filter(|_| turned) {
            v.swap(0, 1);
            v.swap(3, 4);
            v[BEND] = -v[BEND];
        }
        for k in 0..self.off.len() {
            let (d, v) = (self.off[k], self.rate[k]);
            let tau = if k >= OFFSET {
                SLIDE
            } else if d < 0.0 && k < LEVEL {
                GROW
            } else if WATER.contains(&k) {
                lerp(DRY, POOL, self.pool)
            } else if FLOW.contains(&k) {
                lerp(DRY, STILL, self.calm)
            } else {
                DRY
            };
            (self.off[k], self.rate[k]) = crate::memory::ease(d, v, years, tau);
        }
        self
    }
}

fn size(s: &Station) -> Size {
    let [silt, milk, humus] = s.tint;
    let size = [s.half[0], s.half[1], s.depth, s.bar[0], s.bar[1], s.discharge, s.foam, s.speed];
    let kept = [s.level, s.riffle, silt, milk, humus, s.bend, 0.0, 0.0];
    std::array::from_fn(|k| if k < LEVEL { size[k] } else { kept[k - LEVEL] })
}

fn resize(s: &mut Station, v: Size) {
    s.half = [v[0].max(0.006), v[1].max(0.006)];
    s.depth = v[2].max(0.004);
    s.bar = [v[3].max(0.0), v[4].max(0.0)];
    s.discharge = v[5].max(1.0);
    s.foam = v[6].clamp(0.0, 1.0);
    // Genau 0 heißt stehend.
    s.speed = if v[7] < 0.01 { 0.0 } else { v[7] };
    s.level = v[LEVEL];
    s.riffle = v[RIFFLE].clamp(-1.0, 1.0);
    s.tint = [v[10], v[11], v[12]].map(|t| t.clamp(0.0, 1.0));
    s.bend = v[BEND].clamp(-1.0, 1.0);
    s.pos = [s.pos[0] + v[OFFSET], s.pos[1] + v[OFFSET + 1]];
}

/// Füllt Lücken zwischen bekannten Werten: dazwischen im Verhältnis der Abstände, und jeder
/// wirkt nur `reach` Stützpunkte weit. Ohne bekannten 0.
fn bridge(known: &[Option<f32>], reach: f32) -> Vec<f32> {
    let seen = |order: &mut dyn Iterator<Item = usize>| {
        let (mut last, mut out) = (None, vec![(0.0, f32::MAX); known.len()]);
        for i in order {
            last = known[i].map(|v| (v, i)).or(last);
            if let Some((v, at)) = last {
                out[i] = (v, i.abs_diff(at) as f32);
            }
        }
        out
    };
    let (before, behind) = (seen(&mut (0..known.len())), seen(&mut (0..known.len()).rev()));
    let weight = |d: f32| if d == f32::MAX { 0.0 } else { (1.0 - smoothstep(0.0, reach, d)) / d.max(0.01) };
    let mean = |(a, b): (&(f32, f32), &(f32, f32))| {
        let (u, v) = (weight(a.1), weight(b.1));
        // Der nähere bestimmt, wie viel davon ankommt.
        let near = 1.0 - smoothstep(0.0, reach, a.1.min(b.1));
        if u + v > 0.0 { near * (u * a.0 + v * b.0) / (u + v) } else { 0.0 }
    };
    before.iter().zip(&behind).map(mean).collect()
}

fn along(a: &Station, b: &Station) -> f32 {
    a.tan[0] * b.tan[0] + a.tan[1] * b.tan[1]
}

fn wide(s: &Station) -> f32 {
    s.half[0] + s.half[1]
}

/// Ob `s` ein Fluss ist, dessen Bett ohne Zufluss als stehendes Wasser liegen bleibt, 0…1.
fn large(s: &Station) -> f32 {
    if s.speed > 0.0 { smoothstep(POOLS[0], POOLS[1], wide(s)) * s.open } else { 0.0 }
}

/// Wie sehr Wasser vom Tempo `speed` ruht, 0…1.
fn rests(speed: f32) -> f32 {
    smoothstep(0.08, 0.01, speed)
}

/// Lässt `v` von beiden Enden und von jeder Senke her nur allmählich ansteigen.
fn tapered(mut v: Vec<f32>) -> Vec<f32> {
    for _ in 0..2 {
        let mut most = 0.0f32;
        for v in &mut v {
            *v = v.min(most);
            most = *v + 1.0 / TAPER;
        }
        v.reverse();
    }
    v.iter().map(|&v| smoothstep(0.0, 1.0, v)).collect()
}

/// Kolk und Riffel wechseln im Takt der Breite. Fließt im alten Bett nur noch ein Rinnsal,
/// zeigt sich sein enges Muster erst, wenn auch das Wasser so schmal ist (`shown`).
fn pattern(s: &Station, shown: f32) -> f32 {
    s.riffle * (wide(s) / shown.max(1e-4)).min(1.0)
}

impl Memory {
    /// Die zuletzt gezeigten Läufe, wenn der Stand `year` ihnen folgt.
    pub(super) fn shown(&self, year: f64) -> Option<impl Iterator<Item = &[Station]>> {
        self.year.filter(|&y| y <= year).map(|_| self.shown.iter().map(|r| &r.stations[..]))
    }

    /// Höhen des vorigen Stands, leer ohne vergangene Zeit und nach `AGES`; behalten werden nun die von `input`. Vor
    /// `step`.
    pub(super) fn trade_ground(&mut self, input: &Input, year: f64) -> Vec<f32> {
        let was = std::mem::replace(&mut self.ground, input.h.clone());
        if self.year.is_some_and(|y| y < year && year < y + AGES) { was } else { Vec::new() }
    }

    /// Größe: Läufe, davon versiegend, Stützpunkte aller Läufe, belegte Bytes.
    pub fn size(&self) -> [usize; 4] {
        let points = |r: &Run| r.stations.len();
        let bytes = |r: &Run| {
            r.stations.capacity() * size_of::<Station>()
                + r.lag.capacity() * size_of::<Lag>()
                + r.full.capacity() * size_of::<[f32; 2]>()
        };
        [
            self.shown.len(),
            self.shown.iter().filter(|r| r.dry).count(),
            self.shown.iter().map(points).sum(),
            self.shown.capacity() * size_of::<Run>()
                + self.shown.iter().map(bytes).sum::<usize>()
                + self.ground.capacity() * size_of::<f32>()
                + self.left.bytes(),
        ]
    }

    /// Aus `rivers`, den ausgewachsenen Läufen des Stands `year`, wird, was zu zeigen ist;
    /// dahinter kommen die versiegenden. `born`: Knoten der Sim (Zelle) und das Jahr, in dem
    /// die Kopplung sie eingesetzt hat, −∞ = schon immer da. Ergebnis: Stützpunkte, an denen
    /// vorher nichts floss, ausgewachsen, ohne die Altarme; ohne vorigen Stand alle.
    pub(super) fn step(
        &mut self,
        input: &Input,
        year: f64,
        born: &[([f32; 2], f64)],
        rivers: &mut Vec<Vec<Station>>,
    ) -> Vec<Station> {
        let mut opened: Vec<Station> = rivers.iter().flatten().filter(|s| s.speed > 0.0).copied().collect();
        let mut lag: Vec<Vec<Lag>> = rivers.iter().map(|r| vec![Lag::default(); r.len()]).collect();
        let mut dry = Vec::new();
        // Läuft die Uhr rückwärts, ist es eine andere Welt.
        if let Some(before) = self.year.filter(|&y| y <= year) {
            let near = |dry| {
                let runs = self.shown.iter().filter(move |r| dry || !r.dry);
                Near::new(input, runs.map(|r| (&r.stations[..], &r.lag[..])))
            };
            let mut old = near(false);
            let known = par_map(opened.len(), |k| old.find(&opened[k], 0.0).is_some());
            opened = opened.into_iter().zip(known).filter(|(_, known)| !known).map(|(s, _)| s).collect();
            // Nach einem Strich ist das Wasser sofort da, auch in einem trockenen Bett.
            if year > before {
                old = near(true);
            }
            // Wohin sie ausgewachsen und angekommen reichen.
            let goal = rivers.clone();
            // Nach einem großen Sprung sind alle Arme ausgewachsen: Wachsen sehen hat sie niemand.
            let seen = year - before <= LEAP;
            let fresh: Vec<_> = born.iter().filter(|b| seen && b.1.is_finite() && b.1 > before).copied().collect();
            // Jeder wächst für sich.
            let runs: Vec<_> = rivers.iter_mut().zip(&mut lag).collect();
            parallel(runs, || (), |_, (r, lag)| *lag = grow(r, input, &old, &fresh, (before, year)));
            let now = Near::new(input, rivers.iter().map(|r| (&r[..], Default::default())));
            let goal = LazyCell::new(|| Near::new(input, goal.iter().map(|r| (&r[..], Default::default()))));
            dry = dried(&self.shown, input, &now, &goal, (year - before) as f32);
        }
        self.year = Some(year);
        self.shown = rivers
            .iter()
            .zip(lag)
            .map(|(r, lag)| Run { stations: r.clone(), lag, dry: false, since: 0.0, full: Vec::new() })
            .collect();
        rivers.extend(dry.iter().map(|r| r.stations.clone()));
        self.shown.append(&mut dry);
        opened
    }
}

fn grow(
    river: &mut [Station],
    input: &Input,
    old: &Near,
    fresh: &[([f32; 2], f64)],
    (before, year): (f64, f64),
) -> Vec<Lag> {
    let passed = (year - before) as f32;
    let still = river[0].speed <= 0.0;
    let was = slid(river, old, input.cell);
    let mut each: Vec<Lag> = river
        .iter()
        .zip(&was)
        .map(|(s, was)| match *was {
            Some((o, lag)) => {
                let along = along(o, s);
                // Führt das Bett wieder einen Lauf, steht darin nichts mehr.
                let mut lag = Lag { calm: 0.0, pool: 0.0, ..lag.copied().unwrap_or_default() };
                // Ohne vergangene Zeit war es der Pinsel: das Ziel springt mit, der Rückstand bleibt.
                if passed > 0.0 {
                    let (had, full) = (size(o), size(s));
                    let d = [o.pos[0] - s.pos[0], o.pos[1] - s.pos[1]];
                    let across = -s.tan[1] * d[0] + s.tan[0] * d[1];
                    let turned = along < 0.0;
                    lag.off = std::array::from_fn(|k| {
                        // `after` tauscht links und rechts; hier zählt das Ziel in alter Ordnung.
                        let pair = [1, 0, 2, 4, 3];
                        had[k] - full[if turned && k < pair.len() { pair[k] } else { k }]
                    });
                    lag.off[RIFFLE] = had[RIFFLE] - pattern(s, wide(o));
                    lag.off[BEND] = had[BEND] - if turned { -s.bend } else { s.bend };
                    (lag.off[OFFSET], lag.off[OFFSET + 1]) = (-s.tan[1] * across, s.tan[0] * across);
                }
                lag.after(passed, along < 0.0)
            }
            // Ohne vergangene Zeit hat ihn der Pinsel verlegt: er ist sofort da.
            None if passed <= 0.0 => Lag::default(),
            None => {
                let at = [0, 1].map(|c| (s.pos[c] - input.origin[c]) / input.cell);
                let near = fresh.iter().filter(|b| dist(b.0, at) < 2.5);
                let since = near.min_by(|a, b| dist(a.0, at).total_cmp(&dist(b.0, at))).map_or(before, |b| b.1);
                let full = size(s);
                let mut none =
                    Lag { off: std::array::from_fn(|k| if k < LEVEL { -full[k] } else { 0.0 }), ..Lag::default() };
                // Er rinnt erst auf dem Gelände und schneidet sich ein, während er breiter wird. Gleich
                // auf ganzer Tiefe wäre er ein dunkler Graben, dessen Faden Wasser niemand sieht.
                none.off[LEVEL] = (input.sample(&input.h, at[0], at[1]) - RILL - s.level).max(0.0);
                none.after((year - since.min(year)) as f32, false)
            }
        })
        .collect();
    // Ein neues Stück schließt mit seinem Spiegel an den alten Lauf an.
    let known: Vec<_> = each.iter().zip(&was).map(|(l, was)| was.map(|_| l.off[LEVEL])).collect();
    for ((l, v), known) in each.iter_mut().zip(bridge(&known, LEAN)).zip(&known) {
        l.off[LEVEL] = known.unwrap_or(v.max(l.off[LEVEL]));
    }
    // Um Nähte über ein paar Punkte gemittelt: kein Absatz, wo neuer und alter Lauf oder zwei
    // alte aneinanderstoßen. Sonst gilt der Rückstand genau, gemittelt käme alles Feine des
    // neuen Laufs (Stufen im Spiegel) sofort durch.
    let seam = seams(&was, 3.0 * input.cell);
    let lag: Vec<Lag> = (0..each.len())
        .map(|i| {
            let near = &each[i.saturating_sub(4)..(i + 5).min(each.len())];
            let mean = |v: fn(&Lag) -> &Size, k: usize| {
                let mean = near.iter().map(|l| v(l)[k]).sum::<f32>() / near.len() as f32;
                lerp(v(&each[i])[k], mean, seam[i])
            };
            Lag {
                off: std::array::from_fn(|k| mean(|l| &l.off, k)),
                rate: std::array::from_fn(|k| mean(|l| &l.rate, k)),
                ..each[i]
            }
        })
        .collect();
    keep_phase(river, &was);
    for ((s, l), was) in river.iter_mut().zip(&lag).zip(&was) {
        let full = size(s);
        let mut shown: Size = std::array::from_fn(|k| full[k] + l.off[k]);
        // Unter 0 heißt stehend: Das ist nur ein Altarm, oder was gerade noch einer war und noch kaum strömt.
        let least = s.riffle.min(was.map_or(0.0, |(o, _)| o.riffle)).min(0.0);
        let least = if s.speed > 0.0 { least * rests(shown[7]) } else { least };
        shown[RIFFLE] = (pattern(s, shown[0] + shown[1]) + l.off[RIFFLE]).max(least);
        // Auch ein Faden fließt schon; als stehendes Wasser bekäme er das Ufer eines Tümpels.
        if s.speed > 0.0 {
            shown[7] = shown[7].max(0.01);
        }
        resize(s, shown);
    }
    let pos: Vec<[f32; 2]> = river.iter().map(|s| s.pos).collect();
    for (i, s) in river.iter_mut().enumerate() {
        let (a, b) = (pos[i.saturating_sub(2)], pos[(i + 2).min(pos.len() - 1)]);
        let d = dist(a, b);
        if d > 1e-5 {
            s.tan = [(b[0] - a[0]) / d, (b[1] - a[1]) / d];
        }
    }
    for i in 1..if still { 0 } else { river.len() } {
        river[i].level = river[i].level.min(river[i - 1].level);
    }
    lag
}

/// Der alte Lauf an jedem Stützpunkt. Liegt das alte Bett auf einer kurzen Strecke zu weit daneben,
/// davor und dahinter aber nicht, ist der Lauf dort nur gerutscht: gesucht wird, wo es nach seinem
/// Versatz an beiden Enden liegen müsste. Sonst finge der Fluss mitten im Bett als Faden neu an
/// oder hielte sich für den Bach, der dort mündet.
fn slid<'a>(river: &[Station], old: &Near<'a>, cell: f32) -> Vec<Was<'a>> {
    let mut was: Vec<_> = river.iter().map(|s| old.find(s, 0.0)).collect();
    let at = breaks(&was, 3.0 * cell);
    let mut done = 0;
    for (k, &start) in at.iter().enumerate() {
        let Some((a, _)) = was[start - 1].filter(|_| start >= done) else { continue };
        let from = &river[start - 1];
        for &end in at[k + 1..].iter().take_while(|&&end| end - start < LEAN as usize) {
            let Some((b, _)) = was[end] else { continue };
            let to = &river[end];
            let way = to.s - from.s;
            if ((a.s - b.s).abs() - way).abs() > 0.5 * way + cell {
                continue;
            }
            let found: Vec<_> = (start..end)
                .map(|i| {
                    let t = (i + 1 - start) as f32 / (end + 1 - start) as f32;
                    let aside = |c: usize| lerp(a.pos[c] - from.pos[c], b.pos[c] - to.pos[c], t);
                    let pos = std::array::from_fn(|c| river[i].pos[c] + aside(c));
                    let there = old.find(&Station { pos, half: a.half, ..river[i] }, 0.6);
                    there.filter(|(o, _)| (o.s - lerp(a.s, b.s, t)).abs() < 0.25 * way + 2.0 * cell)
                })
                .collect();
            if found.iter().all(|f| f.is_some()) {
                was[start..end].copy_from_slice(&found);
                done = end + 1;
                break;
            }
        }
    }
    was
}

/// Stützpunkte, an denen der gefundene alte Lauf beginnt, endet oder wechselt: sein `s` springt
/// um mehr als `jump`.
fn breaks(was: &[Was], jump: f32) -> Vec<usize> {
    let apart = |i: &usize| match (was[i - 1], was[*i]) {
        (Some((a, _)), Some((b, _))) => (a.s - b.s).abs() > jump,
        (a, b) => a.is_some() != b.is_some(),
    };
    (1..was.len()).filter(apart).collect()
}

/// Nähe zu einer solchen Naht: 1 bis vier Punkte daneben, ab zwölf 0.
fn seams(was: &[Was], jump: f32) -> Vec<f32> {
    let at = breaks(was, jump);
    (0..was.len())
        .map(|i| {
            let k = at.partition_point(|&s| s <= i);
            let near = [k.checked_sub(1).map(|k| i - at[k]), at.get(k).map(|s| s - i)].into_iter().flatten().min();
            near.map_or(0.0, |d| 1.0 - smoothstep(4.0, 12.0, d as f32))
        })
        .collect()
}

/// Buchten, Rippen und Abbrüche der Ufer hängen an der Bogenlänge. Sie zählt am alten Lauf
/// weiter, sonst wanderte das ganze Muster, sobald weiter oben ein Bogen länger wird.
fn keep_phase(river: &mut [Station], was: &[Was]) {
    let known: Vec<_> = river
        .iter()
        .zip(was)
        .map(|(s, was)| {
            let (o, _) = was.filter(|(o, _)| along(o, s) > 0.0)?;
            Some(o.s + (s.pos[0] - o.pos[0]) * o.tan[0] + (s.pos[1] - o.pos[1]) * o.tan[1] - s.s)
        })
        .collect();
    let Some(mut shift) = known.iter().flatten().next().copied() else { return };
    let mut last = river[0].s;
    for (s, known) in river.iter_mut().zip(known) {
        // Höchstens halb so schnell wie der Lauf selbst: das Muster dehnt sich, statt zu reißen.
        let most = 0.5 * (s.s - last);
        last = s.s;
        shift += (known.unwrap_or(shift) - shift).clamp(-most, most);
        s.s += shift;
    }
}

/// Strecken von `shown`, die kein Lauf des neuen Stands mehr deckt, um `passed` Jahre
/// weiter versiegt. Ohne vergangene Zeit hat der Pinsel den Lauf verlegt: das Wasser ist sofort
/// weg, sein Kies bleibt liegen. `goal`: die Läufe des neuen Stands, wie sie ausgewachsen liegen; gefragt wird nur, wo
/// ein großer eben erst trockenfällt.
fn dried<'a>(
    shown: &[Run],
    input: &Input,
    now: &Near,
    goal: &LazyCell<Near<'a>, impl FnOnce() -> Near<'a>>,
    passed: f32,
) -> Vec<Run> {
    // Ein schmaler Bach im breiten Bett deckt es nicht.
    let covers = par_map(shown.len(), |r| shown[r].stations.iter().map(|s| now.find(s, 0.6)).collect::<Vec<_>>());
    let mut out = Vec::new();
    for (run, cover) in shown.iter().zip(covers) {
        let mut open: Vec<bool> = cover.iter().map(|c| c.is_none()).collect();
        flip_short(&mut open, false, TOUCH, |_| true);
        flip_short(&mut open, true, JITTER, |r| {
            let (Some((a, _)), Some((b, _))) = (cover[r.start - 1], cover[r.end]) else { return false };
            let was = run.stations[r.end].s - run.stations[r.start - 1].s;
            ((b.s - a.s).abs() - was).abs() < 0.5 * was
        });
        for (open, s) in open.iter_mut().zip(&run.stations).filter(|_| passed <= 0.0) {
            *open &= !lost(input, s);
        }
        // Der heutige Lauf zieht den Spiegel der angrenzenden Stücke mit, nicht, was sie nur
        // streift: das wechselte von Punkt zu Punkt.
        let gap: Vec<_> = (cover.iter().zip(&open).zip(&run.stations))
            .map(|((c, open), s)| c.filter(|_| !open).map(|(o, _)| o.level - s.level))
            .collect();
        let lean = bridge(&gap, LEAN);
        let mut start = 0;
        for part in open.chunk_by(|a, b| a == b) {
            let range = start..start + part.len();
            start = range.end;
            if !part[0] || part.len() < MIN_RUN {
                continue;
            }
            // Ein Stück in den heutigen Lauf hinein, sonst klaffte dort eine Lücke. An den
            // Enden zuerst schmal: ein Arm fällt von seinen Anschlüssen her trocken.
            let wide = range.start.saturating_sub(3)..(range.end + 3).min(run.stations.len());
            let m = wide.len();
            let since = run.since + passed;
            // Lässt die Sim nebenan selbst einen Altarm stehen, ist dort das Wasser der Schleife. Einer, der zu schmal
            // ist, um das Bett zu decken, liegt im Tümpel: Im Raster ist beides eine Fläche.
            let beside = [range.start.checked_sub(1), Some(range.end)].into_iter().flatten();
            let oxbow = || beside.filter_map(|i| goal.find(run.stations.get(i)?, 0.6)).any(|(o, _)| o.speed <= 0.0);
            let full = match &run.full[..] {
                [] => run.stations[wide.clone()].iter().map(|s| [0, 1].map(|c| s.half[c] + s.bar[c])).collect(),
                full => full[wide.clone()].to_vec(),
            };
            let stations = run.stations[wide.clone()].to_vec();
            let mut arm = Run { stations, lag: Vec::new(), dry: true, since, full };
            let kept = (-since / (3.0 * DRY)).exp();
            let calm: Vec<f32> = match run.dry {
                true => Vec::new(),
                false if passed <= 0.0 || arm.stations.iter().all(|s| large(s) == 0.0) || oxbow() => vec![0.0; m],
                false => arm.stations.iter().map(|s| large(s) * goal.free(s)).collect(),
            };
            let pools = calm.iter().zip(&arm.stations).map(|(c, s)| c * smoothstep(0.45, 0.15, s.riffle)).collect();
            let (calm, pools) = (tapered(calm), tapered(pools));
            if !run.dry {
                // Mit dem Zufluss geht auch dessen Fahne, gezählt wird wie im Altarm.
                let lee = super::oxbow::lee(arm.stations.iter().map(|s| s.pos.map(|v| v / input.cell)));
                arm.stations.iter_mut().zip(lee).for_each(|(s, lee)| s.veil = [lee, 0.0, 0.0]);
            }
            for (i, ((s, lag), lean)) in
                arm.stations.iter_mut().zip(&run.lag[wide.clone()]).zip(&lean[wide]).enumerate()
            {
                let end = smoothstep(0.0, 12.0, i.min(m - 1 - i) as f32);
                // Ziel ist nichts, der Rückstand also alles, was noch da ist; er bleibt liegen.
                // Spiegel und Farbe behält er.
                let had = size(s);
                let water = |v: &Size| std::array::from_fn(|k| if k < LEVEL { v[k] } else { 0.0 });
                // Wuchs es noch, als der Zufluss ausblieb, hört das damit auf.
                let rate = water(&lag.rate).map(|r: f32| r.min(0.0));
                let (calm, pool) = if run.dry { (lag.calm, lag.pool) } else { (calm[i], pools[i]) };
                let left = if run.dry || passed > 0.0 {
                    Lag { off: water(&had), rate, calm, pool }.after(passed * (2.0 - end), false)
                } else {
                    Lag::default()
                };
                let wet = s.half;
                resize(s, std::array::from_fn(|k| if k < LEVEL { left.off[k] } else { had[k] }));
                s.level += lean;
                // Es kommt zur Ruhe, und je weiter es verlandet, desto mehr Schilf. Längs des Laufs stetig, sonst
                // stieße fließendes Wasser an einer Kante an stehendes.
                let rests = rests(s.speed) * smoothstep(0.0, 0.6, calm);
                let open = (s.half[0] + s.half[1]) / (arm.full[i][0] + arm.full[i][1]).max(1e-4);
                let silted = smoothstep(0.45, 0.1, open) * smoothstep(0.7, 1.0, rests);
                s.riffle = s.riffle.min((1.0 - 4.0 * rests).max(0.0) - 0.05 * rests - 0.75 * silted);
                // Das Wasser zieht sich in die Rinne zurück und lässt sein Bett als Kies liegen. Der
                // wächst nicht als Band zu, das läse sich als Weg: Er zerfällt in Linsen, je Ufer andere.
                // Um einen Tümpel hält er sich so lange wie dieser, sonst stünde das Wasser in einem Kanal.
                let shelf = crate::memory::ease(1.0, 0.0, since, POOL).0;
                s.bar = std::array::from_fn(|c| {
                    let bare = (arm.full[i][c] - s.half[c]).max(0.0);
                    let lens = lerp(LENS, 1.0, kept) * lens(s.s, c, kept) * smoothstep(0.0, 0.06, kept);
                    bare * lerp(lens, shelf.sqrt(), pool)
                });
                s.bend *= (s.half[0] + s.half[1]) / (wet[0] + wet[1]);
                arm.lag.push(left);
            }
            // Nur, wovon noch etwas zu sehen ist: Dazwischen bliebe ein Faden als gestrichelte Linie.
            let seen = |s: &Station| s.half[0].max(s.half[1]) > GONE || s.bar[0].max(s.bar[1]) > BED;
            let near = |i: usize| arm.stations[i.saturating_sub(2)..(i + 3).min(m)].iter().any(seen);
            let near: Vec<bool> = (0..m).map(near).collect();
            let mut from = 0;
            for part in near.chunk_by(|a, b| a == b) {
                let r = from..from + part.len();
                from = r.end;
                if part[0] && part.len() >= MIN_RUN {
                    let (stations, lag) = (arm.stations[r.clone()].to_vec(), arm.lag[r.clone()].to_vec());
                    out.push(Run { stations, lag, dry: true, since, full: arm.full[r].to_vec() });
                }
            }
        }
    }
    out
}

/// Wie viel Kies an der Bogenlänge `s` auf Seite `side` noch offen liegt, wenn der Anteil `kept`
/// übrig ist: 1 überall bei `kept` = 1, dann reißen Lücken auf und wachsen. Am selben Ort immer
/// dasselbe Muster, die Lücken eines Stands schließen sich im nächsten also nicht.
fn lens(s: f32, side: usize, kept: f32) -> f32 {
    let hash = |k: i32, salt: u32| {
        let mut h = (k as u32).wrapping_mul(0x9E37_79B1) ^ (salt + side as u32).wrapping_mul(0x85EB_CA77);
        h = (h ^ (h >> 15)).wrapping_mul(0xC2B2_AE3D);
        (h ^ (h >> 13)) as f32 / u32::MAX as f32
    };
    let wave = |length: f32, salt: u32| {
        let (at, t) = ((s / length).floor(), (s / length).rem_euclid(1.0));
        lerp(hash(at as i32, salt), hash(at as i32 + 1, salt), smoothstep(0.0, 1.0, t))
    };
    let pattern = 0.7 * wave(2.3, 11) + 0.3 * wave(0.8, 29);
    let gone = 1.0 - kept;
    lerp(1.0, smoothstep(0.75 * gone, 0.75 * gone + 0.3, pattern), smoothstep(0.0, 0.3, gone))
}

/// Der Strich hat das Bett bei `s` verschüttet oder aufgestaut.
fn lost(input: &Input, s: &Station) -> bool {
    let [x, z] = [0, 1].map(|c| (((s.pos[c] - input.origin[c]) / input.cell) as usize).min(input.n - 1));
    let (ground, water) = (input.h[z * input.n + x], input.filled[z * input.n + x]);
    ground > s.level + BURIED || water > ground.max(s.level) + BED
}

/// Dreht Strecken mit dem Wert `from` um, die kürzer als `shorter` sind, beiderseits Nachbarn
/// haben und `ok` bestehen.
fn flip_short(v: &mut [bool], from: bool, shorter: usize, ok: impl Fn(std::ops::Range<usize>) -> bool) {
    let mut start = 0;
    while start < v.len() {
        let end = (start..v.len()).find(|&i| v[i] != v[start]).unwrap_or(v.len());
        if v[start] == from && start > 0 && end < v.len() && end - start < shorter && ok(start..end) {
            v[start..end].fill(!from);
        }
        start = end;
    }
}

/// Stützpunkte nach Ort, für „lag hier schon ein Lauf?".
struct Near<'a> {
    origin: [f32; 2],
    cell: f32,
    n: i32,
    bins: Vec<Vec<(&'a Station, Option<&'a Lag>)>>,
}

impl<'a> Near<'a> {
    /// Kantenlänge eines Fachs (Zellen).
    const BIN: f32 = 8.0;

    fn new(input: &Input, runs: impl Iterator<Item = (&'a [Station], &'a [Lag])>) -> Near<'a> {
        let n = (input.n as f32 / Self::BIN).ceil() as i32 + 1;
        let mut near = Near { origin: input.origin, cell: input.cell, n, bins: vec![Vec::new(); (n * n) as usize] };
        for (stations, lag) in runs {
            for (k, s) in stations.iter().enumerate() {
                let [x, z] = near.bin(s.pos);
                near.bins[(z * n + x) as usize].push((s, lag.get(k)));
            }
        }
        near
    }

    fn bin(&self, p: [f32; 2]) -> [i32; 2] {
        [0, 1].map(|c| (((p[c] - self.origin[c]) / self.cell / Self::BIN) as i32).clamp(0, self.n - 1))
    }

    /// Alle Läufe, die höchstens `reach` (Welt) von `p` liegen, und weitere in denselben Fächern.
    fn around(&self, p: [f32; 2], reach: f32) -> impl Iterator<Item = &(&'a Station, Option<&'a Lag>)> {
        let [x, z] = self.bin(p);
        let far = (reach / self.cell / Self::BIN).ceil() as i32;
        let within = move |v: i32| (v - far).max(0)..=(v + far).min(self.n - 1);
        within(z).flat_map(move |j| within(x).flat_map(move |i| &self.bins[(j * self.n + i) as usize]))
    }

    /// Wie frei das Bett von `s` von fließendem Wasser ist: 0, wo es berührt wird, 1 doppelt so weit weg. Rückt ein
    /// Fluss nur zur Seite, schüttet er sein altes Bett mit der Bank zu; bleibt ein schmalerer darin, fließt es dort.
    /// Ein Bach (`BROOK`), der es nur streift, zählt nicht.
    fn free(&self, s: &Station) -> f32 {
        let reach = wide(s) + WIDTH_CAP_CELLS * self.cell;
        let near = |(o, _): &(&Station, _)| {
            let near = 1.0 - smoothstep(1.0, 2.0, dist(o.pos, s.pos) / (0.5 * (wide(o) + wide(s))));
            1.0 - near * smoothstep(BROOK[0], BROOK[1], wide(o) / wide(s))
        };
        self.around(s.pos, reach).filter(|(o, _)| o.speed > 0.0).map(near).fold(1.0, f32::min)
    }

    /// Der Lauf, der hier schon lag: neben `s`, nicht davor zu Ende, längs statt quer und
    /// möglichst gleich breit, sonst hielte sich ein Bach an der Mündung für den Fluss. `least`: seine Breite mindestens, in
    /// Breiten von `s`.
    fn find(&self, s: &Station, least: f32) -> Option<(&'a Station, Option<&'a Lag>)> {
        let mut best: Option<(f32, (&'a Station, Option<&'a Lag>))> = None;
        for &(o, lag) in self.around(s.pos, Self::BIN * self.cell) {
            let d = dist(o.pos, s.pos);
            let turned = 1.0 - along(o, s).abs();
            let ahead = (o.pos[0] - s.pos[0]) * s.tan[0] + (o.pos[1] - s.pos[1]) * s.tan[1];
            if ahead.abs() > self.cell
                || d > 0.25 * (wide(o) + wide(s)) + self.cell
                || turned > 0.5
                || wide(o) < least * wide(s)
            {
                continue;
            }
            let cost = d / self.cell + 2.0 * turned + 0.5 * (wide(o) / wide(s)).ln().abs();
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, (o, lag)));
            }
        }
        best.map(|b| b.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input {
        let flat = vec![0.0; 200 * 200];
        Input {
            n: 200,
            cell: 0.16,
            origin: [0.0; 2],
            sea: -1.0,
            h: flat.clone(),
            filled: flat.clone(),
            ice: flat,
            floodplain: vec![false; 200 * 200],
            area: Vec::new(),
            receiver: Vec::new(),
            disturb: Vec::new(),
        }
    }

    /// Gerader Lauf in x-Richtung bei `z` (Zellen).
    fn run(z: f32, half: f32) -> Vec<Station> {
        (0..120)
            .map(|i| Station {
                pos: [(20.0 + 0.5 * i as f32) * 0.16, z * 0.16],
                tan: [1.0, 0.0],
                s: i as f32 * 0.08,
                discharge: 5000.0,
                half: [half; 2],
                depth: 0.15,
                speed: 0.4,
                open: 1.0,
                ..Station::default()
            })
            .collect()
    }

    /// Derselbe als Riffel: Darin bleibt kein Wasser stehen.
    fn riffle(z: f32) -> Vec<Station> {
        run(z, 0.3).into_iter().map(|s| Station { riffle: 0.8, ..s }).collect()
    }

    fn after(memory: &Memory, year: f64, z: f32) -> Vec<Vec<Station>> {
        let mut rivers = vec![run(z, 0.3)];
        memory.clone().step(&input(), year, &[], &mut rivers);
        rivers
    }

    #[test]
    fn an_empty_memory_shows_everything_grown() {
        let mut rivers = vec![run(60.0, 0.3)];
        Memory::default().step(&input(), 20_000.0, &[], &mut rivers);
        assert_eq!(rivers.len(), 1);
        assert!(rivers[0].iter().zip(run(60.0, 0.3)).all(|(a, b)| size(a) == size(&b)));
    }

    /// Die Höhen kommen genau einen Stand später zurück, und nur, wenn dazwischen Jahre vergingen, aber nicht zu viele.
    /// In der Pause löst der neue Boden den alten trotzdem ab: Ein Strich darin zählt nicht noch einmal.
    #[test]
    fn the_ground_comes_back_one_state_later() {
        let mut memory = Memory::default();
        let mut trade = |year: f64, h: f32| {
            let was = memory.trade_ground(&Input { h: vec![h; 4], ..input() }, year);
            memory.year = Some(year);
            was
        };
        let none = [0.0f32; 0];
        assert_eq!(trade(100.0, 1.0), none);
        assert_eq!(trade(320.0, 2.0), [1.0; 4]);
        assert_eq!(trade(320.0, 3.0), none);
        assert_eq!(trade(540.0, 4.0), [3.0; 4]);
        assert_eq!(trade(100.0, 5.0), none, "eine andere Welt");
        assert_eq!(trade(100.0 + AGES, 6.0), none, "nach einem Zeitsprung");
        assert_eq!(trade(300.0 + AGES, 7.0), [6.0; 4]);
        let bytes = memory.size()[3];
        memory.ground = Vec::new();
        assert_eq!(bytes - memory.size()[3], 16);
    }

    fn near<'a>(input: &Input, runs: &'a [Vec<Station>]) -> Near<'a> {
        Near::new(input, runs.iter().map(|r| (&r[..], Default::default())))
    }

    /// Verteilt wächst und versiegt jeder Lauf Bit für Bit wie der Reihe nach.
    #[test]
    fn many_runs_change_like_one_after_the_other() {
        let input = input();
        let runs = |shift: f32| -> Vec<Vec<Station>> {
            let z = |k: usize| 10.0 + 4.0 * k as f32 + if k.is_multiple_of(3) { shift } else { 0.0 };
            (0..40).map(|k| run(z(k), 0.05 + 0.01 * (k % 20) as f32)).collect()
        };
        let mut memory = Memory::default();
        memory.step(&input, 0.0, &[], &mut runs(0.0));
        let shown = memory.shown.clone();
        let old = Near::new(&input, shown.iter().map(|r| (&r.stations[..], &r.lag[..])));
        let (goal, mut serial) = (runs(2.0), runs(2.0));
        let opened: Vec<_> = goal.iter().flatten().filter(|s| old.find(s, 0.0).is_none()).copied().collect();
        let grown: Vec<_> = serial.iter_mut().map(|r| grow(r, &input, &old, &[], (0.0, 30.0))).collect();
        let dry: Vec<Run> = {
            let (now, goal) = (near(&input, &serial), LazyCell::new(|| near(&input, &goal)));
            shown.iter().flat_map(|r| dried(std::slice::from_ref(r), &input, &now, &goal, 30.0)).collect()
        };
        assert!(!opened.is_empty() && !dry.is_empty(), "nichts wechselt sein Bett");
        // Was jedem Stützpunkt noch fehlt, davon hängt der nächste Stand ab.
        let bits = |lag: &Vec<Lag>| -> Vec<u32> {
            lag.iter().flat_map(|l| [&l.off[..], &l.rate, &[l.calm, l.pool]].concat()).map(f32::to_bits).collect()
        };
        let lags: Vec<_> = grown.iter().chain(dry.iter().map(|r| &r.lag)).map(bits).collect();
        let behind = |lag: &&Vec<Lag>| lag.iter().any(|l| l.off.iter().any(|v| v.abs() > 1e-3));
        assert!(grown.iter().filter(behind).count() > 10, "kaum einer hängt nach");
        serial.extend(dry.into_iter().map(|r| r.stations));
        let mut now = runs(2.0);
        let new = memory.step(&input, 30.0, &[], &mut now);
        // Die Ausgabe eines f32 nennt genug Stellen, um jedes Bit zu unterscheiden.
        assert!(format!("{new:?}") == format!("{opened:?}"));
        assert!(format!("{now:?}") == format!("{serial:?}"));
        assert!(memory.shown.iter().map(|r| bits(&r.lag)).eq(lags));
    }

    #[test]
    fn a_new_arm_grows_while_the_old_one_dries_up() {
        let mut memory = Memory::default();
        memory.step(&input(), 20_000.0, &[], &mut vec![riffle(60.0)]);
        // Kurz nach der Kopplung steht der alte Arm fast voll da, der neue ist ein Faden.
        let early = after(&memory, 20_005.0, 100.0);
        assert_eq!(early.len(), 2);
        assert!(early[0][60].half[0] < 0.05 && early[1][60].half[0] > 0.24, "{:?}", early[0][60].half);
        let late = after(&memory, 20_180.0, 100.0);
        assert!(late[0][60].half[0] > 0.28);
        assert!(late[1..].iter().flatten().all(|s| s.half[0] < 0.02));
        // Ein Stück neben dem alten: derselbe Lauf, er rückt herüber, statt zu springen.
        let aside = |year| after(&memory, year, 62.0)[0][60].pos[1] / 0.16;
        assert!(aside(20_002.0) < 60.2 && aside(20_100.0) > 61.9, "{} {}", aside(20_002.0), aside(20_100.0));
        // Ein weiter Sprung lässt nichts übrig.
        let far = after(&memory, 25_000.0, 100.0);
        assert!(far.len() == 1 && (far[0][60].half[0] - 0.3).abs() < 1e-6);
    }

    /// Was verlassen wird, verschwindet auch wieder: Das Gedächtnis wächst nicht mit den Jahren,
    /// egal wie oft der Fluss sein Bett wechselt und ob dazwischen gemalt wird.
    #[test]
    fn the_memory_does_not_grow_with_the_years() {
        let mut memory = Memory::default();
        let (mut year, mut sizes) = (0.0, Vec::new());
        for k in 0..600 {
            // Alle fünf Stände ein anderes Bett, ein Bach quert die alten.
            let course = 30.0 + (k / 5 * 7 % 12) as f32 * 12.0;
            let mut rivers = vec![run(course, 0.3), run(35.0 + (k % 9) as f32 * 14.0, 0.05)[k % 40..].to_vec()];
            // Jeder siebte Stand kommt vom Pinsel, ohne vergangene Zeit.
            year += if k % 7 == 0 { 0.0 } else { 12.0 + (k % 9) as f64 * 6.0 };
            memory.step(&input(), year, &[], &mut rivers);
            sizes.push(memory.size());
        }
        let most = |range: std::ops::Range<usize>| sizes[range].iter().map(|s| s[2]).max().unwrap();
        assert!(most(500..600) <= most(0..100) * 11 / 10, "{} {}", most(0..100), most(500..600));
        // Ohne Wechsel bleibt nur, was fließt.
        memory.step(&input(), year + 2000.0, &[], &mut vec![run(30.0, 0.3)]);
        assert_eq!(memory.size()[..3], [1, 0, 120]);
    }

    #[test]
    fn a_new_arm_cuts_in_as_it_grows() {
        let mut memory = Memory::default();
        let mut world = input();
        world.h.fill(0.25);
        memory.step(&world, 0.0, &[], &mut vec![run(60.0, 0.3)]);
        let level = |year| {
            let mut rivers = vec![run(100.0, 0.3)];
            memory.clone().step(&world, year, &[], &mut rivers);
            assert!(rivers[0][60].speed > 0.0);
            rivers[0][60].level
        };
        assert!(level(5.0) > 0.23, "{}", level(5.0));
        assert!((0.05..0.15).contains(&level(60.0)), "{}", level(60.0));
        assert!(level(400.0) < 0.001);
    }

    /// Ein langer Sprung endet mit einem kleinen Schritt, seine jüngsten Arme sind 15 Jahre alt. Sie stehen voll da, im
    /// Zeitraffer wächst derselbe Arm weiter als Faden.
    #[test]
    fn a_young_arm_is_full_grown_after_a_long_jump() {
        let half = |before| {
            let mut memory = Memory::default();
            memory.step(&input(), before, &[], &mut vec![run(60.0, 0.3)]);
            let mut rivers = vec![run(100.0, 0.3)];
            let born: Vec<_> = (0..120).map(|i| ([20.0 + 0.5 * i as f32, 100.0], 985.0)).collect();
            memory.step(&input(), 1000.0, &born, &mut rivers);
            rivers[0][60].half[0]
        };
        assert!(half(0.0) > 0.299, "{}", half(0.0));
        assert!((0.001..0.05).contains(&half(900.0)), "{}", half(900.0));
    }

    #[test]
    fn many_small_steps_equal_one_big_step() {
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![run(60.0, 0.3)]);
        let once = after(&memory, 60.0, 100.0);
        let mut last = Vec::new();
        for year in [15.0, 30.0, 45.0, 60.0] {
            last = vec![run(100.0, 0.3)];
            memory.step(&input(), year, &[], &mut last);
        }
        assert!((once[0][60].half[0] - last[0][60].half[0]).abs() < 1e-3);
        assert!((once[1][40].half[0] - last[1][40].half[0]).abs() < 1e-3);
    }

    /// Wo ein Altarm die abgeschnittene Schleife übernimmt, steht beiderseits der Naht dasselbe
    /// Wasser: gleich hoch, gleich breit, und es kommt erst allmählich zur Ruhe.
    #[test]
    fn a_cut_loop_turns_into_an_oxbow_without_a_step() {
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![run(60.0, 0.3)]);
        let mut arm = run(60.0, 0.2)[40..80].to_vec();
        arm.iter_mut().for_each(|s| (s.level, s.speed, s.riffle) = (-0.2, 0.0, -0.05));
        let opened = memory.step(&input(), 15.0, &[], &mut vec![run(100.0, 0.3), arm.clone()]);
        assert_eq!(opened.len(), 120);
        for year in [30.0, 60.0, 120.0] {
            let mut shown = vec![run(100.0, 0.3), arm.clone()];
            memory.step(&input(), year, &[], &mut shown);
            let (arm, dry) = (&shown[1], &shown[2..]);
            assert!(year > 60.0 || dry.len() == 2 && arm[20].speed > 0.0, "{year}: {}", dry.len());
            for (end, side) in [(&arm[0], dry.first()), (&arm[39], dry.get(1))] {
                let Some(side) = side else { continue };
                let near = side.iter().min_by(|a, b| dist(a.pos, end.pos).total_cmp(&dist(b.pos, end.pos))).unwrap();
                assert!((near.level - end.level).abs() < 0.02, "{year}: {} {}", near.level, end.level);
            }
        }
        // Fern der Naht bleibt der versiegende Lauf auf seiner Höhe, der Altarm geht auf seine.
        let mut late = vec![run(100.0, 0.3), arm];
        memory.step(&input(), 500.0, &[], &mut late);
        assert!(late.len() == 2 && (late[1][20].level + 0.2).abs() < 1e-3 && late[1][20].speed == 0.0);
    }

    /// Verlassener Kies wächst in unregelmäßigen Linsen zu, nicht als gleich breites Band, und nach
    /// derselben Zeit liegt gleich viel da, egal in wie vielen Schritten sie verging.
    #[test]
    fn abandoned_gravel_breaks_into_lenses_whatever_the_step() {
        let left = |steps: usize| {
            let mut memory = Memory::default();
            memory.step(&input(), 0.0, &[], &mut vec![riffle(60.0)]);
            let mut shown = Vec::new();
            for k in 1..=steps {
                shown = vec![run(100.0, 0.3)];
                memory.step(&input(), 240.0 * k as f64 / steps as f64, &[], &mut shown);
            }
            let mut bar = vec![0.0f32; 120];
            for s in shown[1..].iter().flatten() {
                bar[(s.s / 0.08).round() as usize] = s.bar[0];
            }
            bar
        };
        let once = left(1);
        let open = once.iter().filter(|b| **b > BED).count();
        assert!((12..90).contains(&open), "{open} von 120 Stützpunkten zeigen noch Kies");
        let (least, most) =
            once.iter().filter(|b| **b > BED).fold((1.0f32, 0.0f32), |(a, b), v| (a.min(*v), b.max(*v)));
        assert!(most > 1.5 * least, "gleich breit: {least} bis {most}");
        for steps in [4, 16] {
            let off = left(steps).iter().zip(&once).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(off < 0.03, "in {steps} Schritten bis zu {off} anders");
        }
    }

    /// Geht ein großer Fluss, fallen seine Riffel trocken. In den Kolken steht das Wasser still, verlandet über
    /// Jahrhunderte und ist danach weg, egal in wie vielen Schritten.
    #[test]
    fn water_stays_behind_in_the_pools_of_an_abandoned_river() {
        let bed = |year: f64, steps: usize| {
            let mut memory = Memory::default();
            let old = run(60.0, 0.3).into_iter().enumerate();
            let old = old.map(|(i, s)| Station { riffle: if i < 60 { 0.8 } else { 0.0 }, ..s }).collect();
            memory.step(&input(), 0.0, &[], &mut vec![old]);
            let mut shown = Vec::new();
            for k in 1..=steps {
                shown = vec![run(100.0, 0.3)];
                memory.step(&input(), year * k as f64 / steps as f64, &[], &mut shown);
            }
            let at = |i: usize| shown[1..].iter().flatten().find(|s| (s.s / 0.08).round() as usize == i).copied();
            [30, 90].map(at)
        };
        let [riffle, pool] = bed(100.0, 1).map(Option::unwrap);
        assert!(riffle.half[0] < 0.08, "das Riffel ist noch {} breit", riffle.half[0]);
        assert!(pool.half[0] > 0.25 && pool.speed == 0.0 && pool.riffle < 0.0, "im Kolk: {pool:?}");
        let later = bed(600.0, 1)[1].unwrap();
        assert!((0.03..0.15).contains(&later.half[0]) && later.riffle < pool.riffle, "verlandet: {later:?}");
        assert!(bed(3000.0, 1)[1].is_none());
        for steps in [5, 20] {
            let off = (bed(100.0, steps)[1].unwrap().half[0] - pool.half[0]).abs();
            assert!(off < 1e-3, "in {steps} Schritten um {off} anders");
        }
    }

    /// Fällt ein Fluss trocken, während er noch breiter wird, wächst sein Tümpel nicht ohne ihn weiter.
    #[test]
    fn a_river_abandoned_while_growing_grows_no_further() {
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![run(100.0, 0.3)]);
        let mut shown = vec![run(100.0, 0.3), run(60.0, 0.3)];
        memory.step(&input(), 75.0, &[], &mut shown);
        let mut last = shown[1][60].half[0];
        assert!((0.1..0.25).contains(&last), "nach 75 Jahren {last}");
        for year in [80.0, 100.0, 150.0, 300.0] {
            let half = after(&memory, year, 100.0)[1][60].half[0];
            assert!(half <= last && half > 0.05, "im Jahr {year} {half} nach {last}");
            last = half;
        }
    }

    /// Lässt die Sim in der abgeschnittenen Schleife einen Altarm stehen, ist er ihr Wasser: Die Stücke davor und
    /// dahinter fallen trocken. Einer, der viel schmaler ist als das Bett, liegt in dessen Tümpel und nimmt ihm nichts.
    #[test]
    fn an_oxbow_of_the_sim_is_the_water_of_its_loop() {
        let left = |half: f32| {
            let mut memory = Memory::default();
            memory.step(&input(), 0.0, &[], &mut vec![run(60.0, 0.3)]);
            let arm = run(60.0, half).into_iter().skip(40).take(40);
            let arm = arm.map(|s| Station { speed: 0.0, riffle: -0.05, ..s }).collect();
            let mut shown = vec![run(100.0, 0.3), arm];
            memory.step(&input(), 150.0, &[], &mut shown);
            let half = |s: &Station| ((s.s / 0.08) as usize, s.half[0]);
            shown[2..].iter().flatten().map(half).collect::<Vec<_>>()
        };
        let widest = |v: &[(usize, f32)], from: usize, to: usize| {
            v.iter().filter(|(i, _)| (from..to).contains(i)).map(|p| p.1).fold(0.0, f32::max)
        };
        let (full, narrow) = (left(0.3), left(0.1));
        assert!(widest(&full, 0, 120) < 0.12, "neben dem Altarm {}", widest(&full, 0, 120));
        assert!(widest(&narrow, 45, 75) > 0.2, "über dem schmalen {}", widest(&narrow, 45, 75));
    }

    /// Fließt wieder ein Fluss durch ein verlassenes Bett, wird er so schnell schmal wie jeder andere: Dass dort ein
    /// Tümpel stand, zählt nicht mehr.
    #[test]
    fn a_river_back_in_its_old_bed_forgets_the_pool() {
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![run(60.0, 0.3)]);
        memory.step(&input(), 100.0, &[], &mut vec![run(100.0, 0.3)]);
        memory.step(&input(), 110.0, &[], &mut vec![run(60.0, 0.3)]);
        let mut shown = vec![run(60.0, 0.05)];
        memory.step(&input(), 210.0, &[], &mut shown);
        assert!(shown[0][60].half[0] < 0.12, "nach hundert Jahren noch {}", shown[0][60].half[0]);
    }

    /// Aus dem verlandeten Bett spült er das Ruhende fort, sobald er strömt: Er hat dann Ufer wie ein Fluss, kein
    /// flaches wie ein Tümpel.
    #[test]
    fn a_river_back_in_a_silted_bed_soon_flows() {
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![run(60.0, 0.3)]);
        memory.step(&input(), 100.0, &[], &mut vec![run(100.0, 0.3)]);
        let mut silted = vec![run(100.0, 0.3)];
        memory.step(&input(), 700.0, &[], &mut silted);
        assert!(silted[1][60].riffle < -0.3, "verlandet: {}", silted[1][60].riffle);
        let back = |years: f64| {
            let mut shown = vec![run(60.0, 0.3)];
            memory.clone().step(&input(), 700.0 + years, &[], &mut shown);
            shown[0][60]
        };
        let (first, soon) = (back(1.0), back(40.0));
        assert!(first.speed < 0.02 && first.still() > 0.9, "gleich danach {first:?}");
        assert!(soon.speed > 0.08 && soon.still() == 0.0, "nach vierzig Jahren {soon:?}");
    }

    /// Wie frei ein Bett ist, hängt nur am Abstand, auch neben den breitesten Flüssen und wo immer es im Raster liegt.
    #[test]
    fn a_wide_neighbour_counts_from_everywhere() {
        let half = 0.5 * WIDTH_CAP_CELLS * input().cell;
        for z in 0..8 {
            let river = run(60.0 + z as f32, half);
            let near = Near::new(&input(), [(&river[..], &[][..])].into_iter());
            let free = |cells: f32| near.free(&run(60.0 + z as f32 + cells, half)[60]);
            let (close, far, clear) = (free(9.0), free(11.5), free(13.0));
            assert!(
                (close - free(-9.0)).abs() < 1e-3 && close < 0.5 && (0.5..0.95).contains(&far),
                "{z}: {close} {far}"
            );
            assert!(clear == 1.0, "{z}: {clear}");
        }
    }

    /// Mit dem Zufluss geht auch die Fahne eines Nebenflusses; im stehenden Wasser zählt die Lage im Wind.
    #[test]
    fn an_abandoned_bed_lies_in_the_wind() {
        let mut memory = Memory::default();
        let old = run(60.0, 0.3).into_iter().map(|s| Station { veil: [1.0, 0.3, 0.2], ..s }).collect();
        memory.step(&input(), 0.0, &[], &mut vec![old]);
        for year in [50.0, 100.0] {
            let mut shown = vec![run(100.0, 0.3)];
            memory.step(&input(), year, &[], &mut shown);
            // Der Wind weht mit dem Lauf.
            let lee = |i: usize| shown[1][i].veil;
            assert!(lee(2)[0] < -0.9 && lee(60)[0].abs() < 0.1 && lee(117)[0] > 0.9, "{year}: {:?}", lee(60));
            assert!(shown[1].iter().all(|s| s.veil[1] == 0.0));
        }
    }

    /// Rückt ein Fluss nur um eine Breite weiter, schüttet er sein altes Bett zu, statt darin einen Tümpel zu lassen.
    #[test]
    fn a_river_that_only_steps_aside_leaves_no_pool() {
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![run(60.0, 0.3)]);
        let beside = after(&memory, 150.0, 63.7);
        assert!(beside[1..].iter().flatten().all(|s| s.half[0] < 0.03));
        let far = after(&memory, 150.0, 75.0);
        assert!(far[1..].iter().flatten().any(|s| s.half[0] > 0.2));
    }

    /// Bleibt ein schmalerer Fluss im alten Bett, fließt es dort: kein Tümpel neben ihm.
    #[test]
    fn a_smaller_river_in_the_old_bed_leaves_no_pool() {
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![run(60.0, 0.3)]);
        let mut shown = vec![run(61.0, 0.1)];
        memory.step(&input(), 150.0, &[], &mut shown);
        assert!(shown.len() > 1 && shown[1..].iter().flatten().all(|s| s.half[0] < 0.03));
        // Ein Bach nimmt es ihm nicht.
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![run(60.0, 0.3)]);
        let mut shown = vec![run(61.0, 0.03)];
        memory.step(&input(), 150.0, &[], &mut shown);
        assert!(shown[1..].iter().flatten().any(|s| s.half[0] > 0.2));
    }

    /// Am Übergang vom Kolk zum Riffel läuft der Tümpel längs aus, und um ihn bleibt der Kies liegen.
    #[test]
    fn a_pool_tapers_and_keeps_its_gravel() {
        let mut memory = Memory::default();
        let old = run(60.0, 0.3).into_iter().enumerate();
        let old = old.map(|(i, s)| Station { riffle: if i < 60 { 0.8 } else { 0.0 }, ..s }).collect();
        memory.step(&input(), 0.0, &[], &mut vec![old]);
        let shown = after(&memory, 150.0, 100.0);
        let bed: Vec<&Station> = shown[1..].iter().flatten().collect();
        let steepest = bed.windows(2).map(|w| (w[1].half[0] - w[0].half[0]).abs()).fold(0.0, f32::max);
        assert!(steepest < 0.08, "von Punkt zu Punkt {steepest}");
        let late = after(&memory, 450.0, 100.0);
        let kolk: Vec<f32> = late[1..].iter().flatten().filter(|s| s.half[0] > 0.05).map(|s| s.bar[0]).collect();
        assert!(!kolk.is_empty() && kolk.iter().all(|b| *b > 0.05), "{kolk:?}");
    }

    /// Endet der neue Lauf früher, versiegt der Rest des alten; er fehlt nicht einfach.
    #[test]
    fn a_shortened_river_leaves_no_gap() {
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![run(60.0, 0.6)]);
        let mut shown = vec![run(60.0, 0.6)[..110].to_vec()];
        memory.step(&input(), 5.0, &[], &mut shown);
        assert_eq!(shown.len(), 2);
        let (end, rest) = (shown[0][109].pos[0], &shown[1]);
        assert!(rest[0].pos[0] <= end && rest.last().unwrap().pos[0] > end + 0.7, "{end} {:?}", rest[0].pos);
    }

    /// Decken den alten Lauf abwechselnd zwei neue mit verschiedenem Spiegel, versiegt er in
    /// einem Stück und ohne Stufen; sonst läge ein Streifenmuster aus zwei Wassern im Bett.
    #[test]
    fn a_drying_bed_has_no_steps_where_new_rivers_touch_it() {
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![run(60.0, 0.3)]);
        let touching = |block: usize, level: f32| {
            let mut r = run(60.0, 0.05);
            r.iter_mut().for_each(|s| s.level = level);
            r[30..90].iter_mut().enumerate().filter(|(i, _)| i / 3 % 8 == block).for_each(|(_, s)| s.half = [0.3; 2]);
            r
        };
        let mut shown = vec![touching(0, -0.1), touching(4, -0.5)];
        memory.step(&input(), 100.0, &[], &mut shown);
        assert_eq!(shown.len(), 3);
        let step = shown[2].windows(2).map(|w| (w[0].level - w[1].level).abs()).fold(0.0, f32::max);
        assert!(step < 0.02, "Stufe {step}");
    }

    /// Bleibt vom Fluss ein Rinnsal, liegt dessen enges Riffel-Muster nicht quer über dem noch
    /// breiten Wasser.
    #[test]
    fn a_shrinking_river_does_not_wear_the_pattern_of_the_creek_it_becomes() {
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![run(60.0, 0.3)]);
        let mut creek = run(60.0, 0.01);
        creek.iter_mut().enumerate().for_each(|(i, s)| s.riffle = if i % 3 == 0 { 0.6 } else { 0.0 });
        let steps = |year| {
            let mut shown = vec![creek.clone()];
            memory.clone().step(&input(), year, &[], &mut shown);
            shown[0].windows(2).map(|w| (w[0].riffle - w[1].riffle).abs()).fold(0.0, f32::max)
        };
        assert!(steps(15.0) < 0.05 && steps(1000.0) > 0.5, "{} {}", steps(15.0), steps(1000.0));
    }

    /// Und liegt auch die breite Kiesbank noch da, bleibt sie die Innenseite des Bogens: die
    /// engen Windungen des Rinnsals schnitten sonst Kerben in ihren Rand.
    #[test]
    fn a_shrinking_river_keeps_its_bend_as_long_as_its_bed() {
        let bent = |half: f32, bend: &dyn Fn(usize) -> f32| {
            let mut r = run(60.0, half);
            r.iter_mut().enumerate().for_each(|(i, s)| s.bend = bend(i));
            r
        };
        let winding = |i: usize| if (i / 8).is_multiple_of(2) { 0.3 } else { -0.3 };
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![bent(0.3, &|_| -0.8)]);
        let most = |year, turned: bool| {
            let mut creek = bent(0.05, &winding);
            if turned {
                creek.reverse();
                creek.iter_mut().for_each(|s| (s.tan, s.bend) = (s.tan.map(|t| -t), -s.bend));
            }
            let mut shown = vec![creek];
            memory.clone().step(&input(), year, &[], &mut shown);
            shown[0].iter().map(|s| if turned { -s.bend } else { s.bend }).fold(-1.0, f32::max)
        };
        for turned in [false, true] {
            assert!(most(10.0, turned) < -0.6 && most(1000.0, turned) > 0.29, "{} {}", most(10.0, turned), turned);
        }
    }

    /// Ein Riffelwert unter 0 heißt stehendes Wasser. Auch wo der Rückstand um
    /// eine Naht gemittelt wird, fließt der Fluss: sonst läge quer in ihm eine glatte Fläche, die
    /// den Himmel spiegelt.
    #[test]
    fn a_flowing_river_never_shows_standing_water() {
        let mut memory = Memory::default();
        let mut before = run(60.0, 0.3);
        before[60..].iter_mut().for_each(|s| s.s += 10.0);
        memory.step(&input(), 0.0, &[], &mut vec![before[..60].to_vec(), before[60..].to_vec()]);
        let mut after = run(60.0, 0.3);
        after[..60].iter_mut().for_each(|s| s.riffle = 0.5);
        for year in [5.0, 10.0, 20.0, 40.0] {
            let mut shown = vec![after.clone()];
            memory.step(&input(), year, &[], &mut shown);
            let least = shown[0].iter().map(|s| s.riffle).fold(1.0, f32::min);
            assert!(least >= 0.0, "{year}: {least}");
        }
    }

    /// Dasselbe für den Spiegel: Das Rinnsal fällt in kleinen Stufen über sein Bett, der noch
    /// breite Fluss nicht; sonst stünden quer über ihm schräge Flächen, die den Himmel spiegeln.
    #[test]
    fn a_shrinking_river_does_not_show_the_steps_of_the_creek_it_becomes() {
        let mut memory = Memory::default();
        let sloping = |half: f32, step: usize| {
            let mut r = run(60.0, half);
            r.iter_mut().enumerate().for_each(|(i, s)| s.level = -0.005 * (i / step * step) as f32);
            r
        };
        memory.step(&input(), 0.0, &[], &mut vec![sloping(0.3, 1)]);
        let mut steps = Vec::new();
        for year in [5.0, 10.0, 15.0, 1000.0] {
            let mut shown = vec![sloping(0.01, 12)];
            memory.step(&input(), year, &[], &mut shown);
            steps.push(shown[0].windows(2).map(|w| w[0].level - w[1].level).fold(0.0, f32::max));
        }
        assert!(steps[2] < 0.015 && steps[3] > 0.05, "{steps:?}");
    }

    /// Biegt der neue Lauf kurz weiter aus, als das alte Bett breit ist, bleibt es ein Fluss: er
    /// rutscht hinüber, ohne dort als Faden neu anzufangen.
    #[test]
    fn a_river_that_swings_out_for_a_moment_stays_whole() {
        // Der Bach, der neben dem Bett lag, ist kein Teil des Flusses, auch wo er näher liegt.
        let mut creek = run(63.5, 0.05)[45..75].to_vec();
        creek.iter_mut().for_each(|s| s.s += 7.0);
        for before in [vec![run(60.0, 0.3)], vec![run(60.0, 0.3), creek]] {
            let mut memory = Memory::default();
            memory.step(&input(), 0.0, &[], &mut before.clone());
            let mut shown = vec![run(60.0, 0.3)];
            for (i, s) in shown[0].iter_mut().enumerate() {
                s.pos[1] += 0.6 * smoothstep(20.0, 0.0, (i as f32 - 60.0).abs());
            }
            memory.step(&input(), 5.0, &[], &mut shown);
            assert_eq!(shown.len(), before.len());
            let least = shown[0].iter().map(|s| s.half[0]).fold(f32::MAX, f32::min);
            assert!(least > 0.28 && (shown[0][60].pos[1] / 0.16 - 60.0).abs() < 0.6, "{least} {:?}", shown[0][60].pos);
        }
    }

    #[test]
    fn short_stretches_join_their_neighbours() {
        let mut v = [true, false, false, true, false, false, false, true, false];
        flip_short(&mut v, false, 3, |_| true);
        assert_eq!(v, [true, true, true, true, false, false, false, true, false]);
        flip_short(&mut v, true, 3, |r| r.start == 7);
        assert_eq!(v, [true, true, true, true, false, false, false, false, false]);
    }

    /// Wird der Lauf weiter oben länger, bleibt das Muster seiner Ufer, wo es war.
    #[test]
    fn banks_keep_their_pattern_when_the_river_grows_longer() {
        let mut memory = Memory::default();
        memory.step(&input(), 0.0, &[], &mut vec![run(60.0, 0.3)]);
        let mut longer = vec![run(60.0, 0.3)];
        longer[0].iter_mut().for_each(|s| s.s += 0.37);
        memory.step(&input(), 15.0, &[], &mut longer);
        assert!(longer[0].iter().zip(run(60.0, 0.3)).all(|(a, b)| (a.s - b.s).abs() < 1e-3));
    }

    /// Folgen echter Weltstände (`RR_EXPORT_ROOT/folge-*`): mit Gedächtnis wechselt von Stand zu
    /// Stand viel weniger zwischen Land und Wasser als ohne, auch über eine Kopplung hinweg.
    #[test]
    fn rivers_do_not_jump_between_world_states() {
        let Some(root) = std::env::var_os("RR_EXPORT_ROOT") else { return };
        let list = |dir: &std::path::Path| {
            let mut v: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect();
            v.sort();
            v
        };
        let name = |p: &std::path::Path| p.file_name().unwrap().to_string_lossy().into_owned();
        let params = crate::channel::Params { res: 2048, ..Default::default() };
        // Fließend und nass: halbe Auflösung wie das Strömungsfeld.
        let wet = |scene: &crate::Scene, memory: &mut crate::Memory| -> Vec<bool> {
            let (f, _) = crate::channel::fields_with_floodplain(scene, &params, memory).unwrap();
            let half = params.res / 2;
            // Halbfloat: Vorzeichen gesetzt heißt Uferabstand unter null.
            (0..half * half)
                .map(|k| {
                    let c = f.channel[(k / half) * 2 * params.res + (k % half) * 2];
                    let v = f.flow[k];
                    c[1] >> 15 == 1 && (v[0] & 0x7fff) + (v[1] & 0x7fff) > 0
                })
                .collect()
        };
        for folder in list(std::path::Path::new(&root)).into_iter().filter(|p| name(p).starts_with("folge-")) {
            let states: Vec<_> = list(&folder).into_iter().filter(|p| p.join("manifest.json").exists()).collect();
            let (mut memory, mut last): (crate::Memory, Option<[Vec<bool>; 2]>) = Default::default();
            // Nur kurze Schritte: über Jahrhunderte darf sich alles ändern.
            let (mut total, mut year) = ([0usize; 2], f64::MAX);
            for dir in &states {
                let scene = crate::Scene::load(dir).unwrap();
                let now = [wet(&scene, &mut memory), wet(&scene, &mut Default::default())];
                if let Some(last) = &last {
                    let moved = [0, 1].map(|k| now[k].iter().zip(&last[k]).filter(|(a, b)| a != b).count());
                    println!("{}: {} Texel wechseln, ohne Gedächtnis {}", name(dir), moved[0], moved[1]);
                    if scene.manifest.world.year - year < 20.0 {
                        total = [total[0] + moved[0], total[1] + moved[1]];
                    }
                }
                (last, year) = (Some(now), scene.manifest.world.year);
            }
            assert!(10 * total[0] < 6 * total[1], "{}: {total:?}", name(&folder));
        }
    }

    #[test]
    fn a_stroke_moves_the_river_at_once() {
        let mut memory = Memory::default();
        memory.step(&input(), 500.0, &[], &mut vec![run(60.0, 0.3)]);
        // Sein altes Bett liegt trocken da und wächst erst mit den Jahren zu.
        let mut moved = memory.clone();
        let mut now = vec![run(100.0, 0.3)];
        // Neu durchflossen ist nur der verlegte Lauf, nicht der alte.
        assert_eq!(moved.step(&input(), 500.0, &[], &mut now).len(), 120);
        assert_eq!(memory.step(&input(), 500.0, &[], &mut vec![run(60.0, 0.3)]).len(), 0);
        assert!(now.len() == 2 && now[0][60].half[0] == 0.3);
        assert!(now[1][60].half[0] < GONE && now[1][60].bar[0] > 0.28, "{:?}", now[1][60]);
        // Kies, kein Schlick: Darauf stand nie Wasser.
        assert!(now[1][60].riffle >= 0.0, "{:?}", now[1][60]);
        // Im Mittel über die Länge: Der Kies zerfällt in Linsen, statt überall gleich schmal zu werden.
        let bed = |year| after(&moved, year, 100.0)[1..].iter().flatten().map(|s| s.bar[0]).sum::<f32>() / 120.0;
        assert!(bed(500.0) > 0.25 && (0.05..0.25).contains(&bed(550.0)) && bed(900.0) == 0.0, "{}", bed(550.0));
        // Der nächste Strich holt das Wasser zurück: voll da, und das Bett ist neu durchflossen.
        let mut back = vec![run(60.0, 0.3)];
        assert_eq!(moved.clone().step(&input(), 500.0, &[], &mut back).len(), 120);
        assert!(back[0][60].half[0] == 0.3 && back[1][60].half[0] < GONE);
        // Zugeschüttet oder aufgestaut bleibt vom Bett nichts.
        for (h, filled) in [(1.0, 1.0), (0.0, 0.5)] {
            let world = Input { h: vec![h; 200 * 200], filled: vec![filled; 200 * 200], ..input() };
            let mut shown = vec![run(100.0, 0.3)];
            memory.clone().step(&world, 500.0, &[], &mut shown);
            assert_eq!(shown.len(), 1);
        }
    }
}
