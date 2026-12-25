//! Wie sich ein neues Flussbett im Übergang zweier Stände öffnet: vom Einlauf her stromab und
//! in jedem Querschnitt zuerst im Stromstrich, dann zu den Ufern hin. Gelände, Wasser und
//! Pflanzen lesen denselben örtlichen Fortschritt (`common/lift.wgsl::settle_at`), sonst läge
//! das Kiesbett vor dem Fluss da.
//!
//! Je Texel Beginn und Dauer in Anteilen des ganzen Übergangs. (0, 1) = der gewöhnliche Gang,
//! dahin läuft das Feld am Rand stetig aus. Beginn + Dauer ≤ 1: Am Ende steht überall genau der
//! neue Stand. Wohin ein Lauf wandert (`drift.rs`), steht daneben in einem eigenen Feld: Der Shader rechnet
//! beide Uhren und mischt erst sie. In einem Feld stellte die Naht dazwischen Nadeln ins Gelände.

use std::ops::Range;

use super::drift::{self, Before, Move};
use super::raster::{by_strips, half_bits, parallel};
use super::station::Station;
use super::{Input, lerp, smoothstep, wall};
use crate::floodplain::par_map;

/// So lange (Anteil des Übergangs) öffnet sich ein Querschnitt an einem Punkt.
pub const DURATION: f32 = 0.35;
/// Bis dahin hat die Rinne das Ende der neuen Strecke erreicht.
const ALONG: f32 = 0.30;
/// Kürzere Strecken (Welt) brauchen entsprechend weniger.
const FULL_LENGTH: f32 = 4.0;
/// So weit (Welt) reicht das Bett an seinen Enden ins alte Wasser hinein.
const OVER: f32 = 0.6;
/// So viel später als der Stromstrich folgt die Uferlinie.
const BANK: f32 = 0.12;
/// So weit neben der Uferlinie (Zellen) reicht das Feld; dort beginnt das Land zuletzt.
const REACH: f32 = 9.0;
/// So weit neben ihr (Zellen) endet die Rinne, die ein neuer Zubringer durch stehendes Land zieht.
const RILL: f32 = 1.5;
/// So weit neben ihr (Zellen) endet die neue Rinne, wo sie an altes Wasser stößt.
const CORE: f32 = 2.2;
/// Von hier an (Zellen neben der Uferlinie) läuft es in den gewöhnlichen Gang aus.
const FADE: f32 = 4.0;
/// So weit (Zellen) neben dem alten Wasser liegt neues Bett; näher ist es ein wandernder Lauf,
/// der im gewöhnlichen Gang gleitet.
const APART: [f32; 2] = [0.5, 2.5];
/// Altes Wasser, das schmaler ist als dieser Anteil des neuen Laufs, ist kein altes Bett.
const NARROW: f32 = 0.4;
/// So weit (halbe Breiten) neben dem alten Wasser setzt der Versatz einen Lauf auf, der ihn gar nicht mehr trägt. Sein
/// Bett geht ab der Hälfte davon auf (`missed`).
const MISSES: f32 = 0.5;
/// Kleinere Läufe (Zellen Einzugsgebiet) öffnen kein Bett, außer an einem Stück, das `missed` über sie fortsetzt.
const FLOW: [f32; 2] = [300.0, 900.0];

/// Kante (Zellen) der Kacheln, nach denen `field` ruhige Gegenden auslässt. Je Kachelzeile rechnet ein Faden.
const TILE: usize = 16;

/// Kantenlänge des Felds je Sim-Zelle.
const FINE: usize = 2;

/// Ein altes Bett hält an seinem Einlauf so lange (Anteil des Übergangs), bis sein Ersatz dort offen ist: Verlandete
/// es zugleich, liefe der Fluss unterwegs nirgends.
const CLOSES: f32 = 0.50;
/// So viel später leert es sich am unteren Ende: Der Zufluss versiegt oben, das Wasser darin läuft noch ab.
const DRAINS: f32 = 0.15;
const _: () = assert!(CLOSES + DRAINS + DURATION <= 1.0, "ein verlassenes Bett ginge erst nach dem Übergang zu");

/// Kleinste Ankunft an jedem Ort, der seine eigene Uhr hat.
const TOUCHED: f32 = 1e-3;

/// Stützpunkt einer neuen Strecke.
struct Fresh {
    /// Stromstrich (Zellen).
    pos: [f32; 2],
    half: f32,
    start: f32,
    weight: f32,
    /// Nur die Rinne selbst: Verlängerung in einen wandernden Lauf hinein.
    rill: bool,
}

impl Fresh {
    /// So weit (Zellen) um ihn nimmt ihn ein Texel auf.
    fn reach(&self) -> f32 {
        self.half + if self.rill { RILL } else { REACH }
    }
}

/// Was ein Texel sammelt: Beginn, Gewicht des neuen Betts samt Umland, samt Böschung, nur seiner Rinne,
/// Gewicht eines verlassenen Betts samt Umland, nur seines Wassers, Gewicht eines, aus dem auch kein Lauf
/// herausgewandert ist, Gewicht eines Laufs, der an seinem Ort bleibt, dasselbe weit auslaufend, dasselbe nur in seinem
/// Wasser, Wasser eines verlassenen Betts, in dessen Mitte keiner mehr fließt; wann ein verlassenes Bett zugeht, als
/// Summe und Gewicht.
#[derive(Clone, Copy)]
struct Texel {
    start: f32,
    opens: f32,
    bed: f32,
    rill: f32,
    closes: f32,
    water: f32,
    lone: f32,
    stays: f32,
    around: f32,
    inside: f32,
    left: f32,
    shuts: [f32; 2],
}

impl Texel {
    /// Von nichts berührt.
    const BARE: Texel = Texel {
        start: 1.0 - DURATION,
        opens: 0.0,
        bed: 0.0,
        rill: 0.0,
        closes: 0.0,
        water: 0.0,
        lone: 0.0,
        stays: 0.0,
        around: 0.0,
        inside: 0.0,
        left: 0.0,
        shuts: [0.0; 2],
    };

    /// Nimmt einen Stützpunkt einer neuen Strecke auf, `d` Zellen neben ihm.
    fn open(&mut self, f: &Fresh, d: f32) {
        let beside = (d - f.half).max(0.0);
        let bank = BANK * (d / f.half).min(1.0).powi(2);
        // Bis zum Rand der Reichweite holt jeder Punkt den spätesten Beginn ein: Dort zählt
        // der Stützpunkt nicht mehr, und das Feld bleibt stetig.
        let start = f.start + bank;
        let late = start + (1.0 - DURATION - start).max(0.0) * smoothstep(0.0, REACH, beside);
        self.start = self.start.min(late);
        let core = if f.rill { RILL } else { CORE };
        self.rill = self.rill.max(f.weight * (1.0 - smoothstep(-0.3 * f.half, core, d - f.half)));
        if !f.rill {
            self.opens = self.opens.max(f.weight * (1.0 - smoothstep(FADE, REACH, beside)));
            self.bed = self.bed.max(f.weight * (1.0 - smoothstep(0.0, FADE, beside)));
        }
    }

    /// Dasselbe mit einem Stützpunkt eines verlassenen Betts, `half` (Zellen) seine halbe Breite, dahinter Gewicht,
    /// dasselbe nur ohne wandernden und ohne jeden Lauf daneben, Beginn.
    fn close(&mut self, half: f32, [w, lone, left, shuts]: [f32; 4], d: f32) {
        let near = w * (1.0 - smoothstep(1.0, REACH, d - half));
        self.closes = self.closes.max(near);
        self.shuts = [self.shuts[0] + near * shuts, self.shuts[1] + near];
        self.water = self.water.max(w * (1.0 - smoothstep(0.0, 2.0, d - half)));
        self.lone = self.lone.max(lone * (1.0 - smoothstep(1.0, FADE, d - half)));
        self.left = self.left.max(left * (1.0 - smoothstep(0.0, 2.0, d - half)));
    }

    /// Dasselbe mit einem Stützpunkt eines Laufs, der mit dem Gewicht `w` an seinem Ort bleibt.
    fn stay(&mut self, half: f32, w: f32, d: f32) {
        self.stays = self.stays.max(w * (1.0 - smoothstep(0.0, 2.5, d - half)));
        self.around = self.around.max(w * (1.0 - smoothstep(0.0, FADE, d - half)));
        self.inside = self.inside.max(w * (1.0 - smoothstep(-1.0, 1.0, d - half)));
    }

    /// Hier öffnet oder schließt sich etwas.
    fn changes(&self) -> bool {
        self.opens.max(self.rill).max(self.closes) > 0.0
    }

    /// Was von ihm in `Opening` steht, wenn er alles gesammelt hat; `k`: seine Nummer im ganzen Feld.
    fn clock(
        mut self,
        input: &Input,
        before: &Wet,
        drift: &[[f32; 5]],
        walls: &[[f32; 2]],
        k: usize,
    ) -> ([u16; 2], [u16; 4]) {
        let size = input.n * FINE;
        let calm = ([0.0, 1.0].map(half_bits), [0; 4]);
        let [i, j] = [k % size, k / size].map(|t| (t as f32 + 0.5) / FINE as f32 - 0.5);
        let [x, z, arrives, inner, leaves] = drift::sample(drift, input.n, i, j);
        if !self.changes() && [x, z] == [0.0; 2] {
            return calm;
        }
        // Eine Uhr je Ort: Wohin ein Lauf wandert, zöge das neue Bett eines Zubringers ihn sonst
        // auseinander. Vor dessen neuem Ufer öffnet es sich wie jedes andere, dahinter nur seine
        // Rinne durch das stehende Land, damit er unterwegs nicht abreißt.
        let moved = smoothstep(0.0, 0.25, x.hypot(z));
        let beyond = 1.0 - moved * (1.0 - smoothstep(1.0, 1.4, arrives));
        let meets = smoothstep(0.4, 0.8, inner).max(smoothstep(0.7, 0.95, arrives));
        // Wo vorher Land lag, trägt kein altes Wasser die neue Rinne: Sie geht nach ihrer eigenen Uhr auf, auch auf
        // dem Weg eines wandernden Laufs. Sonst bliebe ein Arm, über den er nur hinwegzieht, bis zuletzt zu. In dessen
        // neuem Bett nicht: Dort ist sie offen, ehe das Ufer kommt, sonst stünde altes Land im Fluss.
        let ashore = if self.rill > 0.0 { smoothstep(0.0, 1.0, before.smooth_distance([i, j])) } else { 0.0 };
        let dry = ashore * (1.0 - smoothstep(0.4, 0.8, inner));
        // Wo der wandernde Fluss vorher wie nachher fließt, ist die Rinne längst nass. Mit eigener Uhr eilte ihr Spiegel
        // seinem voraus, und an ihrem Rand stürzte er wie an einem Wehr.
        self.rill *= 1.0 - moved * (1.0 - ashore) * smoothstep(0.8, 1.0, leaves);
        // Im alten Wasser steht die Rinne offen, bis das Ufer sie erreicht: Danach zeigt sie das neue Hauptbett.
        let due = lerp(1.0 - moved * (1.0 - arrives.clamp(0.05, 1.0)), 1.0, self.rill * dry);
        let start = self.start.min((1.0 - DURATION) * due);
        let takes = DURATION.min(due - start);
        // Ein Anschluss, den kein Lauf mitnimmt, bleibt auch neben einem wandernden Lauf offen, bis der neue
        // Weg trägt. Nur wohin dessen Ufer noch kommt, gilt dessen Uhr: Bis dahin steht dort ohnehin das Alte.
        let swept = moved * smoothstep(0.0, 0.1, arrives) * (1.0 - smoothstep(1.0, 1.4, arrives));
        let shuts = (self.closes * beyond).max(self.lone * (1.0 - swept));
        // Wo beides zusammentrifft, geht die neue Rinne vor. Ihre Böschung weicht dem alten Wasser, ihr Umland auch
        // dessen Umland, sonst verlandete das alte Bett, ehe das neue offen ist.
        let new = (self.opens * beyond * (1.0 - shuts))
            .max(self.bed * beyond * (1.0 - self.water.min(shuts)))
            .max(self.rill * beyond.max(moved * meets).max(dry));
        let old = shuts * (1.0 - new);
        let share = if new + old > 0.0 { new / (new + old) } else { 1.0 };
        // Wo ein Lauf bleibt, gilt in seinem Wasser die Uhr aller, nur eine neue Rinne, die in ihn mündet, geht vor. Liegt
        // er im alten Bett, läuft seine Uhr weit in dessen Verlanden aus, aber nicht in einen verlassenen Arm, der neben
        // ihm abzweigt: Der verlandete sonst an seinem Anfang zuerst.
        let stays = self.stays * (1.0 - self.rill);
        let left = self.left * (1.0 - self.inside);
        let w = new * (1.0 - stays) + old * (1.0 - self.around * (1.0 - left) * (1.0 - self.rill));
        let late = if self.shuts[1] > 0.0 { self.shuts[0] / self.shuts[1] } else { CLOSES };
        let (start, takes) = (lerp(late, start, share), lerp(DURATION, takes, share));
        // Wo ein Bett aufgeht, rutscht nichts. In der Rinne bleibt der Versatz: An ihrem Saum stünde sonst
        // ein Grat im Hauptfluss.
        let slides = 1.0 - smoothstep(0.0, 0.15, (self.opens * beyond).max(shuts));
        // Unmerklich wenig Versatz ist keiner: Wo auch kein Bett aufgeht, spart sich der Shader alles Weitere.
        let seen = smoothstep(0.5 * drift::LEAST, 1.5 * drift::LEAST, x.hypot(z));
        let bed = [w * start, 1.0 - w * (1.0 - takes)];
        // Eine weichende Wand rutscht trotzdem, nur nicht in einem Bett, das gerade hier auf- oder zugeht: Sein weiter Saum
        // allein ließe die Kante absacken, ehe der Fluss sie erreicht.
        let [reached, holds] = drift::sample(walls, input.n, i, j);
        // Der Kern in `wall::field` lässt einer einzelnen Zelle samt ihrem Saum (14 / 16)²: Auch sie rückt ganz.
        let holds = (1.3 * holds).min(1.0) * (1.0 - smoothstep(0.1, 0.5, (1.0 - bed[1]) / (1.0 - DURATION)));
        let bed = [bed[0] * (1.0 - holds), lerp(bed[1], 1.0, holds)].map(half_bits);
        if seen == 0.0 && bed == calm.0 {
            return calm;
        }
        // `+ 0.0` macht aus −0 eine 0: Das Feld ruht dort Bit für Bit.
        let [x, z] = [x, z].map(|v| v * lerp(slides, 1.0, holds) * seen + 0.0);
        (bed, [x, z, lerp(arrives, reached, holds).max(TOUCHED), leaves].map(half_bits))
    }
}

/// Beide Felder je Texel (Halbfloat-Bits) auf `size`² über dem Sim-Raster, leer ohne Übergang.
#[derive(Default)]
pub struct Opening {
    pub size: usize,
    /// Beginn und Dauer eines neuen oder verlassenen Betts.
    pub beds: Vec<[u16; 2]>,
    /// Versatz (Welt, xz) eines wandernden Laufs, Ankunft seines vorderen Ufers, an einer weichenden Wand die ihrer
    /// Kante (`wall.rs`), und Abzug des hinteren. Alles null heißt: Hier geht auch kein Bett auf (`TOUCHED`), der
    /// Shader liest `beds` dann nicht.
    pub drift: Vec<[u16; 4]>,
}

/// Leer, wenn sich zwischen den gezeigten Läufen `before` (`old`) und `now` weder ein neues Bett öffnet noch ein
/// Lauf wandert. Ein wandernder Lauf öffnet ein Bett nur, wo sein Versatz das alte Wasser verfehlt (`missed`). `was`:
/// s. `wall::field`.
pub(super) fn field(
    input: &Input,
    was: &[f32],
    before: &Wet,
    old: &Before,
    now: &[Vec<Station>],
    moves: &[Vec<Move>],
) -> Opening {
    let Settled { drift, moves, missed } = settled(input, old, now, moves);
    let moves = &moves[..];
    let walls = wall::field(input, was, &drift);
    let fresh = par_map(now.len(), |r| stretches(input, before, old, &drift, &now[r], &moves[r], &missed[r]));
    let fresh: Vec<Fresh> = fresh.into_iter().flatten().collect();
    if fresh.is_empty() && drift.is_empty() {
        return Opening::default();
    }
    let runs = Before::new(input, now.iter().map(|r| &r[..]));
    // Woher die wandernden Läufe kommen, nur ihre Mitte: Das Bett, das stehen bleibt, überlappt den Anfang des
    // wandernden, sonst risse beides beim Auseinanderlaufen ab.
    let sources: Vec<Station> = (now.iter().zip(moves))
        .flat_map(|(run, moves)| run.iter().zip(moves).filter(|(_, m)| m.1 > 0.98))
        .map(|(s, m)| Station { pos: [0, 1].map(|c| s.pos[c] - m.0[c]), ..*s })
        .collect();
    let sources = Before::new(input, std::iter::once(&sources[..]));
    let leaves = |s: &Station| {
        s.open
            * smoothstep(APART[0], APART[1], runs.beside(s)[1] / input.cell)
            * smoothstep(FLOW[0], FLOW[1], s.discharge)
    };
    // Ort und halbe Breite (Zellen), Gewicht, dasselbe nur ohne wandernden und ohne jeden Lauf daneben, Beginn.
    let closing = par_map(old.lines().len(), |line| {
        let stamps = shutting(&old.lines()[line], leaves).into_iter().map(|(s, w, shuts)| {
            let c = [0, 1].map(|c| (s.pos[c] - input.origin[c]) / input.cell);
            let half = s.half[0].max(s.half[1]) / input.cell;
            let lone = w * smoothstep(APART[0], APART[1], sources.beside(s)[0] / input.cell);
            let left = w * smoothstep(0.0, 1.0, runs.near(s, 0.0)[1] / input.cell);
            (c, half, [w, lone, left, shuts])
        });
        stamps.collect::<Vec<_>>()
    })
    .concat();
    let size = input.n * FINE;
    let tiles = input.n.div_ceil(TILE);
    // Texelzeilen einer Kachelzeile; die letzte kann kürzer sein.
    let rows = |strip: usize| strip * TILE * FINE..((strip + 1) * TILE * FINE).min(size);
    // Je Kachelzeile ihre Texel und die Kacheln, in denen sich etwas öffnet oder schließt. Die meisten Läufe der Welt
    // liegen in keiner.
    let (at, busy): (Vec<Vec<Texel>>, Vec<Vec<bool>>) = par_map(tiles, |strip| {
        let rows = rows(strip);
        let mut at = vec![Texel::BARE; rows.len() * size];
        for f in &fresh {
            for (k, d) in around(input.n, FINE, &rows, f.pos, f.reach()) {
                at[k].open(f, d);
            }
        }
        for &(c, half, closing) in &closing {
            for (k, d) in around(input.n, FINE, &rows, c, half + REACH) {
                at[k].close(half, closing, d);
            }
        }
        let mut busy = vec![false; tiles];
        for (k, _) in at.iter().enumerate().filter(|(_, t)| t.changes()) {
            busy[k % size / FINE / TILE] = true;
        }
        (at, busy)
    })
    .into_iter()
    .unzip();
    let busy = busy.concat();
    let tile = |c: [f32; 2]| c.map(|v| (v.max(0.0) as usize / TILE).min(tiles - 1));
    // Ein Lauf, der an seinem Ort bleibt, geht nach der gemeinsamen Uhr. Nach der eines Betts daneben stünde sein Spiegel
    // hier noch, während er ein Stück weiter schon sinkt, und eilte steigend voraus.
    let mut staying = Vec::new();
    for (s, m) in now.iter().zip(moves).flat_map(|(run, moves)| run.iter().zip(moves)) {
        let w = m.1 * drift::stands(m.0);
        let c = [0, 1].map(|c| (s.pos[c] - input.origin[c]) / input.cell);
        let half = s.half[0].max(s.half[1]) / input.cell;
        let [[i0, j0], [i1, j1]] = [-1.0, 1.0].map(|side| tile(c.map(|v| v + side * (half + FADE))));
        let near = || (j0..=j1).any(|j| (i0..=i1).any(|i| busy[j * tiles + i]));
        if w > 0.0 && s.speed > 0.0 && near() {
            staying.push((c, half, w));
        }
    }
    let (mut beds, mut slides) = (vec![[0; 2]; size * size], vec![[0; 4]; size * size]);
    let wide = TILE * FINE * size;
    let strips: Vec<_> = at.into_iter().zip(beds.chunks_mut(wide).zip(slides.chunks_mut(wide))).enumerate().collect();
    parallel(
        strips,
        || (),
        |_, (strip, (mut at, (beds, slides)))| {
            let rows = rows(strip);
            for &(c, half, w) in &staying {
                for (k, d) in around(input.n, FINE, &rows, c, half + FADE) {
                    at[k].stay(half, w, d);
                }
            }
            for (k, (t, (bed, slide))) in at.into_iter().zip(beds.iter_mut().zip(slides)).enumerate() {
                (*bed, *slide) = t.clock(input, before, &drift, &walls, rows.start * size + k);
            }
        },
    );
    Opening { size, beds, drift: slides }
}

/// Stützpunkte eines alten Laufs, die `leaves` verlässt, mit diesem Gewicht und dem Beginn, ab dem ihr Bett zugeht:
/// vom Anfang jeder verlassenen Strecke stromab.
fn shutting(line: &[Station], leaves: impl Fn(&Station) -> f32) -> Vec<(&Station, f32, f32)> {
    let weights: Vec<(&Station, f32)> = line.iter().map(|s| (s, leaves(s))).collect();
    let stretch = |part: &[(&'_ Station, f32)]| {
        let (from, to) = (part[0].0.s, part[part.len() - 1].0.s);
        let long = (to - from).max(FULL_LENGTH);
        part.iter().map(|&(s, w)| (w, CLOSES + DRAINS * (s.s - from) / long)).collect::<Vec<_>>()
    };
    let timed: Vec<_> = weights.chunk_by(|a, b| (a.1 > 0.0) == (b.1 > 0.0)).flat_map(stretch).collect();
    line.iter().zip(timed).filter(|(_, (w, _))| *w > 0.0).map(|(s, (w, start))| (s, w, start)).collect()
}

/// Welche Läufe wandern und welche ihr Bett stattdessen öffnen.
struct Settled {
    drift: Vec<[f32; 5]>,
    /// Versatz unverändert, Gewicht nur, soweit der Lauf wandert.
    moves: Vec<Vec<Move>>,
    missed: Vec<Vec<f32>>,
}

fn settled(input: &Input, old: &Before, now: &[Vec<Station>], moves: &[Vec<Move>]) -> Settled {
    let missed = par_map(now.len(), |r| missed(old, &now[r], &moves[r]));
    let less = |by: fn(&Move, f32) -> Move| -> Vec<Vec<Move>> {
        let run = |r: usize| moves[r].iter().zip(&missed[r]).map(|(m, miss)| by(m, 1.0 - miss)).collect();
        (0..now.len()).map(run).collect()
    };
    // Wo ein Bett aufgeht, ruht der Ort, statt ohne Versatz zu sein: Sonst zöge ihn der Fluss nebenan mit.
    let drift = drift::field(input, now, &less(|m, keeps| (m.0.map(|v| v * keeps), m.1)));
    Settled { drift, moves: less(|m, keeps| (m.0, m.1 * keeps)), missed }
}

/// Wie sehr ein Lauf je Stützpunkt nicht wandert, sondern sein Bett aufgeht wie ein neues, 0…1: wo sein Versatz das
/// alte Wasser verfehlt. Er ist geglättet: Rückt ein Bogen auf kurzer Strecke hin und her, hebt er sich auf, und mündet
/// ein Arm früher als vorher, zeigt er flussab statt zur Seite. Der Fluss käme aus trockenem Land. Das neue Bett reicht
/// bis dorthin, wo es das alte zur Hälfte deckt, oder in einen See: An jeder anderen Naht risse der Lauf vom wandernden
/// Rest ab. Ein Bach, der kein Bett öffnet, behält seinen Versatz, außer er hängt an einem solchen Stück.
fn missed(old: &Before, run: &[Station], moves: &[Move]) -> Vec<f32> {
    let miss = |(s, m): (&Station, &Move)| {
        if s.speed <= 0.0 || m.1 * s.open <= 0.0 {
            return 0.0;
        }
        let from = Station { pos: [0, 1].map(|c| s.pos[c] - m.0[c]), ..*s };
        let beside = old.near(&from, NARROW * drift::wide(s))[1];
        m.1 * s.open
            * smoothstep(0.0, MISSES, beside / s.half[0].max(s.half[1]))
            * smoothstep(FLOW[0], FLOW[1], s.discharge)
    };
    let mut miss: Vec<f32> = run.iter().zip(moves).map(miss).collect();
    let apart = |i: usize| {
        let (by, w) = moves[i];
        run[i].open > 0.5 && w > 0.0 && by[0].hypot(by[1]) > 0.5 * drift::wide(&run[i])
    };
    for i in 1..run.len() {
        miss[i] = if apart(i) { miss[i].max(miss[i - 1]) } else { miss[i] };
    }
    for i in (1..run.len()).rev() {
        miss[i - 1] = if apart(i - 1) { miss[i - 1].max(miss[i]) } else { miss[i - 1] };
    }
    // Ganz oder gar nicht: Halb gewandert und halb aufgegangen, trüge ihn beides nicht.
    miss.iter_mut().for_each(|m| *m = f32::from(*m > 0.5));
    // Über die Enden hinaus läuft es auf `OVER` aus, damit der Versatz nicht springt. Das Bett selbst kann dort schon ganz
    // offen sein.
    let fades = |i: usize, j: usize| miss[j] * (1.0 - (run[j].s - run[i].s).abs() / OVER);
    let near = |i: usize, j: usize| (run[j].s - run[i].s).abs() < OVER;
    (0..run.len())
        .map(|i| {
            let down = (i..run.len()).take_while(|&j| near(i, j)).map(|j| fades(i, j));
            let up = (0..i).rev().take_while(|&j| near(i, j)).map(|j| fades(i, j));
            down.chain(up).fold(0.0, f32::max)
        })
        .collect()
}

/// Neue Strecken eines Laufs, je Stützpunkt mit Beginn ab ihrem Einlauf.
fn stretches(
    input: &Input,
    before: &Wet,
    old: &Before,
    drift: &[[f32; 5]],
    run: &[Station],
    moves: &[Move],
    missed: &[f32],
) -> Vec<Fresh> {
    let cells = |s: &Station| [0, 1].map(|c| (s.pos[c] - input.origin[c]) / input.cell);
    // Ein Bach, in dessen Tal nun ein Fluss kommt, ist noch kein Bett für ihn.
    let beside = |s: &Station| before.distance(cells(s)).max(old.near(s, NARROW * drift::wide(s))[1] / input.cell);
    let apart: Vec<f32> = (run.iter().zip(moves))
        .map(|(s, m)| if s.speed > 0.0 { beside(s) * s.open * (1.0 - m.1) } else { 0.0 })
        .collect();
    let fresh = |i: &usize| apart[*i] > 0.0 || missed[*i] > 0.0;
    let stations: Vec<usize> = (0..run.len()).collect();
    let mut out = Vec::new();
    let mut from = 0;
    for part in stations.chunk_by(|a, b| fresh(a) == fresh(b)) {
        let to = from + part.len();
        let far = apart[from..to].iter().copied().fold(0.0, f32::max);
        if far > APART[0] || part.iter().any(|&i| missed[i] > 0.0) {
            let length = run[to - 1].s - run[from].s;
            let first = out.len();
            // Am alten Wasser liegt noch dessen Bank: Das neue Bett reicht darüber hinweg, sonst bliebe seine
            // Mündung zu, bis der gewöhnliche Gang sie öffnet.
            let near = |k: &usize| moves[*k].1 < 0.5;
            let head = (0..from).rev().take_while(near).take_while(|&k| run[from].s - run[k].s < OVER).count();
            let tail = (to..run.len()).take_while(near).take_while(|&k| run[k].s - run[to - 1].s < OVER).count();
            for (k, s) in run.iter().enumerate().take(to + tail).skip(from - head) {
                // Im Bogen liegt der Stromstrich am Prallhang (section.rs).
                let side = 0.6 * s.bend * s.half[(s.bend >= 0.0) as usize];
                let c = cells(s);
                out.push(Fresh {
                    pos: [c[0] - side * s.tan[1] / input.cell, c[1] + side * s.tan[0] / input.cell],
                    half: (s.half[0].max(s.half[1]) / input.cell).max(0.5),
                    start: ALONG * (s.s - run[from].s).clamp(0.0, length) / length.max(FULL_LENGTH),
                    weight: (smoothstep(APART[0], APART[1], far) * smoothstep(FLOW[0], FLOW[1], s.discharge))
                        .max(missed[k]),
                    rill: false,
                });
            }
            let ends = [(from == 0, first), (to == run.len(), out.len() - 1)];
            for (_, k) in ends.into_iter().filter(|e| e.0) {
                reach_out(input, drift, k, &mut out);
            }
        }
        from = to;
    }
    out.retain(|f| f.weight > 0.0);
    out
}

/// Mündet der Lauf in einen wandernden, endet er in dessen neuer Mitte. Unterwegs steht dessen Ufer
/// noch davor: Seine Rinne geht ihm entgegen, so weit das neue Hauptbett reicht.
fn reach_out(input: &Input, drift: &[[f32; 5]], end: usize, out: &mut Vec<Fresh>) {
    let Fresh { mut pos, half, start, weight, .. } = out[end];
    for _ in 0..32 {
        let [x, z, _, inner, _] = drift::sample(drift, input.n, pos[0], pos[1]);
        let far = x.hypot(z);
        if far < 0.1 || inner < 0.7 {
            break;
        }
        pos = [pos[0] - 0.5 * x / far, pos[1] - 0.5 * z / far];
        out.push(Fresh { pos, half, start, weight, rill: true });
    }
}

/// Abstand (Zellen) neben dem Wasser der gezeigten Läufe, bis `NEAR`.
pub(super) struct Wet {
    n: usize,
    beside: Vec<f32>,
}

const NEAR: f32 = 3.0;

impl Wet {
    pub fn new<'a>(input: &Input, runs: impl Iterator<Item = &'a [Station]>) -> Wet {
        let cells = |s: &Station| [0, 1].map(|c| (s.pos[c] - input.origin[c]) / input.cell);
        let wet = runs.flatten().filter(|s| s.speed > 0.0);
        let wet: Vec<_> = wet.map(|s| (cells(s), s.half[0].max(s.half[1]) / input.cell)).collect();
        let mut beside = vec![NEAR; input.n * input.n];
        by_strips(&mut beside, input.n, |rows, strip| {
            for &(c, half) in &wet {
                for (k, d) in around(input.n, 1, &rows, c, half + NEAR) {
                    strip[k] = strip[k].min((d - half).max(0.0));
                }
            }
        });
        Wet { n: input.n, beside }
    }

    fn distance(&self, c: [f32; 2]) -> f32 {
        let [i, j] = c.map(|v| (v.round().max(0.0) as usize).min(self.n - 1));
        self.beside[j * self.n + i]
    }

    /// Dasselbe bilinear, für Felder: Gerundet spränge ihre Uhr am alten Ufer von Zelle zu Zelle.
    fn smooth_distance(&self, c: [f32; 2]) -> f32 {
        let [(i, u), (j, v)] = c.map(|v| {
            let v = v.clamp(0.0, self.n as f32 - 1.001);
            (v as usize, v.fract())
        });
        let row = |j: usize| lerp(self.beside[j * self.n + i], self.beside[j * self.n + i + 1], u);
        lerp(row(j), row(j + 1), v)
    }
}

/// Texel (`fine` je Zelle) in `rows` im Umkreis `r` (Zellen) um `c` mit ihrem Abstand, gezählt ab der ersten dieser
/// Zeilen.
fn around(n: usize, fine: usize, rows: &Range<usize>, c: [f32; 2], r: f32) -> impl Iterator<Item = (usize, f32)> {
    let size = n * fine;
    // Texelmitten decken dieselbe Fläche wie die Zellen (`sim_uv`).
    let cell = move |t: usize| (t as f32 + 0.5) / fine as f32 - 0.5;
    let range = move |v: f32| {
        let t = |v: f32| ((v + 0.5) * fine as f32 - 0.5).clamp(0.0, size as f32 - 1.0);
        t(v - r).ceil() as usize..=t(v + r) as usize
    };
    let (from, to) = range(c[1]).into_inner();
    let first = rows.start;
    (from.max(first)..(to + 1).min(rows.end)).flat_map(move |j| {
        range(c[0]).filter_map(move |i| {
            let d = (cell(i) - c[0]).hypot(cell(j) - c[1]);
            (d <= r).then_some(((j - first) * size + i, d))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::from_half;
    use super::*;

    fn input() -> Input {
        sized(128)
    }

    fn sized(n: usize) -> Input {
        let flat = vec![0.0; n * n];
        Input {
            n,
            cell: 0.16,
            origin: [0.0; 2],
            sea: -1.0,
            h: flat.clone(),
            filled: flat.clone(),
            ice: flat,
            floodplain: vec![false; n * n],
            area: Vec::new(),
            receiver: Vec::new(),
            disturb: Vec::new(),
        }
    }

    /// Lauf entlang x bei Zelle z = 40; ab Zelle 50 schwenkt er um `off` Zellen zur Seite.
    fn run(off: f32) -> Vec<Station> {
        (0..200)
            .map(|i| {
                let x = 10.0 + 0.5 * i as f32;
                let z = 40.0 + off * smoothstep(50.0, 60.0, x) * (1.0 - smoothstep(90.0, 100.0, x));
                Station {
                    pos: [x * 0.16, z * 0.16],
                    tan: [1.0, 0.0],
                    s: i as f32 * 0.08,
                    discharge: 5000.0,
                    half: [0.32; 2],
                    speed: 0.4,
                    open: 1.0,
                    ..Station::default()
                }
            })
            .collect()
    }

    fn field(input: &Input, old: &[Station], now: &[Vec<Station>], moves: &[Vec<Move>]) -> Opening {
        field_from(input, &[], old, now, moves)
    }

    fn field_from(input: &Input, was: &[f32], old: &[Station], now: &[Vec<Station>], moves: &[Vec<Move>]) -> Opening {
        let (wet, before) = (Wet::new(input, [old].into_iter()), Before::new(input, [old].into_iter()));
        super::field(input, was, &wet, &before, now, moves)
    }

    /// Hang, der bei Zelle `z` über zwei Zellen auf `high` ansteigt.
    fn slope(z: f32, high: f32) -> Vec<f32> {
        (0..128 * 128).map(|k| high * smoothstep(z, z + 2.0, (k / 128) as f32)).collect()
    }

    fn near(o: &Opening, x: f32, z: f32) -> ([f32; 2], [f32; 4]) {
        let t = |v: f32| ((v + 0.5) * FINE as f32) as usize;
        let k = t(z) * o.size + t(x);
        (o.beds[k].map(from_half), o.drift[k].map(from_half))
    }

    /// Ein Lauf aus `run`, der im alten Stand keinen Vorgänger hat.
    fn still() -> Vec<Move> {
        vec![([0.0; 2], 0.0); 200]
    }

    /// Ein Arm, der bei x = 60 von oben kommt: Vorher bog er bei z = 47 ab und mündete erst weit stromab, nun mündet er
    /// bei z = 40.
    fn joins_earlier(discharge: f32) -> [Vec<Station>; 2] {
        let river = run(0.0);
        let at = |i: usize, x: f32, z: f32, tan| Station {
            pos: [x * 0.16, z * 0.16],
            tan,
            half: [0.16; 2],
            discharge,
            ..river[i]
        };
        let down = |to: f32| (0..).map(move |i| (i, 75.0 - 0.5 * i as f32)).take_while(move |(_, z)| *z >= to);
        let [mut old, now] =
            [47.0, 40.0].map(|to| down(to).map(|(i, z)| at(i, 60.0, z, [0.0, -1.0])).collect::<Vec<_>>());
        let turn = old.len();
        old.extend((0..60).map(|i| at(turn + i, 60.5 + 0.5 * i as f32, 47.0, [1.0, 0.0])));
        [old, now]
    }

    /// Fortschritt nach `clock` an einer Zelle, wie `settle_at` ihn rechnet.
    fn progress(o: &Opening, x: f32, z: f32, clock: f32) -> f32 {
        let t = |v: f32| ((v + 0.5) * FINE as f32) as usize;
        let [start, duration] = o.beds[t(z) * o.size + t(x)].map(from_half);
        ((clock - start) / duration.min(1.0 - start)).clamp(0.0, 1.0)
    }

    #[test]
    fn a_new_bed_opens_from_its_inlet_and_from_the_middle() {
        let input = input();
        let old = run(0.0);
        let field = field(&input, &old, &[run(20.0)], &[still()]);
        let at = |x, z, clock| progress(&field, x, z, clock);
        // Stromab später, zu den Ufern hin später.
        assert!(at(62.0, 60.0, 0.4) > at(75.0, 60.0, 0.4) + 0.1, "{} {}", at(62.0, 60.0, 0.4), at(75.0, 60.0, 0.4));
        assert!(at(75.0, 60.0, 0.45) > at(75.0, 62.0, 0.45) + 0.1);
        assert!(at(75.0, 62.0, 0.5) > at(75.0, 66.0, 0.5) + 0.1);
        for (x, z) in [(20.0, 40.0), (75.0, 60.0), (75.0, 66.0), (75.0, 90.0), (56.0, 50.0)] {
            assert_eq!([at(x, z, 0.0), at(x, z, 1.0)], [0.0, 1.0], "Ende nicht genau bei {x},{z}");
        }
        // Weit weg und im alten Lauf der gewöhnliche Gang.
        assert_eq!(at(75.0, 90.0, 0.3), 0.3);
        assert_eq!(at(20.0, 40.0, 0.3), 0.3);
    }

    /// `around` ohne dessen Grenzen: Jeder Texel in Reichweite zählt, dazu eine Zelle Rand, falls dort einer fehlt.
    fn every(n: usize, fine: usize, c: [f32; 2], r: f32) -> impl Iterator<Item = (usize, f32)> {
        let size = n * fine;
        let cell = move |t: usize| (t as f32 + 0.5) / fine as f32 - 0.5;
        let near = move |j: &usize| (cell(*j) - c[1]).abs() <= r + 1.0;
        (0..size).filter(near).flat_map(move |j| (0..size).map(move |i| (j, i))).filter_map(move |(j, i)| {
            let d = (cell(i) - c[0]).hypot(cell(j) - c[1]);
            (d <= r).then_some((j * size + i, d))
        })
    }

    /// `field`, wie es ein Faden der Reihe nach über das ganze Raster sammelt. Den Versatz prüft `drift.rs` für sich, in
    /// `wall.rs` rechnet jede Zelle für sich.
    fn serial(
        input: &Input,
        was: &[f32],
        before: &Wet,
        old: &Before,
        now: &[Vec<Station>],
        moves: &[Vec<Move>],
    ) -> Opening {
        let Settled { drift, moves, missed } = settled(input, old, now, moves);
        let moves = &moves[..];
        let walls = wall::field(input, was, &drift);
        let size = input.n * FINE;
        let mut at = vec![Texel::BARE; size * size];
        let fresh = (0..now.len()).flat_map(|r| stretches(input, before, old, &drift, &now[r], &moves[r], &missed[r]));
        for f in fresh {
            for (k, d) in every(input.n, FINE, f.pos, f.reach()) {
                at[k].open(&f, d);
            }
        }
        let place = |s: &Station| {
            let c = [0, 1].map(|c| (s.pos[c] - input.origin[c]) / input.cell);
            (c, s.half[0].max(s.half[1]) / input.cell)
        };
        let runs = Before::new(input, now.iter().map(|r| &r[..]));
        let sources: Vec<Station> = (now.iter().zip(moves))
            .flat_map(|(run, moves)| run.iter().zip(moves).filter(|(_, m)| m.1 > 0.98))
            .map(|(s, m)| Station { pos: [0, 1].map(|c| s.pos[c] - m.0[c]), ..*s })
            .collect();
        let sources = Before::new(input, std::iter::once(&sources[..]));
        let leaves = |s: &Station| {
            s.open
                * smoothstep(APART[0], APART[1], runs.beside(s)[1] / input.cell)
                * smoothstep(FLOW[0], FLOW[1], s.discharge)
        };
        for (s, w, shuts) in old.lines().iter().flat_map(|line| shutting(line, leaves)) {
            let (c, half) = place(s);
            let lone = w * smoothstep(APART[0], APART[1], sources.beside(s)[0] / input.cell);
            let left = w * smoothstep(0.0, 1.0, runs.near(s, 0.0)[1] / input.cell);
            for (k, d) in every(input.n, FINE, c, half + REACH) {
                at[k].close(half, [w, lone, left, shuts], d);
            }
        }
        let tiles = input.n.div_ceil(TILE);
        let mut busy = vec![false; tiles * tiles];
        for (k, _) in at.iter().enumerate().filter(|(_, t)| t.changes()) {
            busy[k / size / FINE / TILE * tiles + k % size / FINE / TILE] = true;
        }
        let tile = |c: [f32; 2]| c.map(|v| (v.max(0.0) as usize / TILE).min(tiles - 1));
        for (s, m) in now.iter().zip(moves).flat_map(|(run, moves)| run.iter().zip(moves)) {
            let (w, (c, half)) = (m.1 * drift::stands(m.0), place(s));
            let [[i0, j0], [i1, j1]] = [-1.0, 1.0].map(|side| tile(c.map(|v| v + side * (half + FADE))));
            let near = || (j0..=j1).any(|j| (i0..=i1).any(|i| busy[j * tiles + i]));
            if w > 0.0 && s.speed > 0.0 && near() {
                for (k, d) in every(input.n, FINE, c, half + FADE) {
                    at[k].stay(half, w, d);
                }
            }
        }
        let (beds, drift) = at.into_iter().enumerate().map(|(k, t)| t.clock(input, before, &drift, &walls, k)).unzip();
        Opening { size, beds, drift }
    }

    /// Verteilt kommt Bit für Bit dasselbe heraus, auch am Rand der Welt und im letzten Streifen, wenn er
    /// kürzer ist.
    #[test]
    fn strips_give_the_same_bits_as_one_thread() {
        // 130 Zellen lassen dem letzten Streifen zwei Zeilen.
        for n in [128, 130] {
            // Der Hang neben dem wandernden Lauf weicht mit ihm.
            let slope =
                |z: f32| -> Vec<f32> { (0..n * n).map(|k| 2.0 * smoothstep(z, z + 2.0, (k / n) as f32)).collect() };
            let (input, high) = (Input { h: slope(93.0), ..sized(n) }, slope(89.0));
            let aside = |off: f32, z: f32| -> Vec<Station> {
                run(off).into_iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + z * 0.16], ..s }).collect()
            };
            // Einer verlegt sein Bett, einer wandert, einer bleibt, zwei brechen am Rand der Welt aus, einer mündet
            // früher.
            let [arm, joins] = joins_earlier(5000.0);
            let old = [run(0.0), aside(0.0, 45.0), aside(0.0, -20.0), aside(0.0, -40.0), aside(0.0, 86.0), arm];
            let now = [run(20.0), aside(4.0, 45.0), aside(0.0, -20.0), aside(14.0, -40.0), aside(-20.0, 86.0), joins];
            let runs = || old.iter().map(|r| &r[..]);
            let (wet, was) = (Wet::new(&input, runs()), Before::new(&input, runs()));
            let moves = drift::moves(&was, &now);
            let missed = settled(&input, &was, &now, &moves).missed;
            assert!(missed.iter().flatten().any(|m| *m > 0.0), "kein Versatz verfehlt das alte Wasser");
            let whole = serial(&input, &high, &wet, &was, &now, &moves);
            let level = serial(&input, &[], &wet, &was, &now, &moves);
            let walls = whole.drift.iter().zip(&level.drift).filter(|(a, b)| a != b).count();
            assert!(walls > 1000, "zu wenig Wand: {walls}");
            let calm = [0.0, 1.0].map(half_bits);
            assert!(whole.beds.iter().filter(|b| **b != calm).count() > 1000, "zu wenig Bett");
            assert!(whole.drift.iter().filter(|d| **d != [0; 4]).count() > 1000, "zu wenig Versatz");
            let last = &whole.beds[(n - 2) * FINE * whole.size..];
            assert!(last.iter().any(|b| *b != calm), "n = {n}: in den letzten Zeilen ruht alles");
            let strips = super::field(&input, &high, &wet, &was, &now, &moves);
            assert!(strips.beds == whole.beds && strips.drift == whole.drift, "n = {n}");
            // Der Abstand zum alten Wasser, Stützpunkt für Stützpunkt über das ganze Raster.
            let mut beside = vec![NEAR; n * n];
            for s in old.iter().flatten() {
                let (c, half) = (s.pos.map(|v| v / input.cell), s.half[0] / input.cell);
                for (k, d) in every(n, 1, c, half + NEAR) {
                    beside[k] = beside[k].min((d - half).max(0.0));
                }
            }
            assert!(
                beside[(n - 2) * n..].iter().any(|d| *d < NEAR),
                "n = {n}: in den letzten Zeilen liegt kein Wasser"
            );
            assert!(wet.beside == beside, "n = {n}");
        }
    }

    /// Ein verlassenes Bett geht zuerst an seinem Einlauf zu, dann stromab, und nicht vor der Zeit.
    #[test]
    fn an_abandoned_bed_closes_from_its_inlet() {
        let input = input();
        let field = field(&input, &run(0.0), &[run(20.0)], &[still()]);
        let at = |x, clock| progress(&field, x, 40.0, clock);
        assert!(at(62.0, 0.5) < 0.05, "{}", at(62.0, 0.5));
        assert!(at(62.0, 0.7) > at(75.0, 0.7) + 0.05 && at(75.0, 0.7) > at(88.0, 0.7) + 0.05);
        assert_eq!([at(62.0, 1.0), at(88.0, 1.0)], [1.0; 2]);
    }

    /// Kommt ein Fluss in das Tal eines Bachs, öffnet sich sein Bett durchgehend. Der Bach hält es nirgends für schon
    /// offen, sonst versiegte dort das schmale Wasser, ehe das breite da ist.
    #[test]
    fn a_river_opens_a_bed_in_the_valley_of_a_brook() {
        let input = input();
        let brook: Vec<Station> =
            run(0.0).iter().map(|s| Station { half: [0.04; 2], discharge: 400.0, ..*s }).collect();
        // Erst neben dem Bach, von Zelle 100 an auf ihm.
        let field = field(&input, &brook, &[run(6.0)], &[still()]);
        for x in [30.0, 75.0, 95.0, 102.0, 106.0] {
            let z = 40.0 + if (60.0..90.0).contains(&x) { 6.0 } else { 0.0 };
            let z = if x == 95.0 { 43.0 } else { z };
            let open = progress(&field, x, z, ALONG + DURATION + 0.02);
            assert!(open > 0.95, "bei Zelle {x} erst zu {open} offen");
        }
    }

    #[test]
    fn the_field_has_no_steps() {
        let input = input();
        let old = run(0.0);
        let field = field(&input, &old, &[run(20.0)], &[still()]);
        assert!(steps(&field) < 0.12, "Sprung von {} zwischen zwei Texeln", steps(&field));
        let mut v = field.beds.iter().map(|t| t.map(from_half));
        assert!(v.all(|[s, d]| s >= 0.0 && s + d <= 1.0 + 1e-3));
    }

    /// Größter Sprung von Beginn oder Dauer zwischen zwei Texeln.
    fn steps(Opening { size, beds, .. }: &Opening) -> f32 {
        let v: Vec<[f32; 2]> = beds.iter().map(|t| t.map(from_half)).collect();
        (0..size * (size - 1)).filter(|k| k % size + 1 < *size).fold(0.0f32, |m, k| {
            let step = |a: usize| (0..2).map(|c| (v[k][c] - v[a][c]).abs()).fold(0.0, f32::max);
            m.max(step(k + 1)).max(step(k + size))
        })
    }

    #[test]
    fn a_wandering_river_keeps_its_clock_where_a_new_tributary_joins() {
        let input = input();
        let old = run(0.0);
        // Der Fluss rückt um 10 Zellen nach z = 50, von dort zweigt ein neues Bett nach z = 70 ab.
        let now: Vec<_> = old.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 1.6], ..*s }).collect();
        let tributary: Vec<_> = (old[..80].iter().enumerate())
            .map(|(i, s)| Station { pos: [75.0 * 0.16, (75.0 - 0.32 * i as f32) * 0.16], tan: [0.0, -1.0], ..*s })
            .collect();
        let moves = [vec![([0.0, 1.6], 1.0); 200], still()[..80].to_vec()];
        let field = field(&input, &old, &[now, tributary], &moves);
        let near = |x, z| near(&field, x, z);
        let at = |z: f32| near(75.0, z);
        for (x, z) in [(75.0, 40.0), (75.0, 45.0), (68.0, 45.0), (68.0, 50.0), (82.0, 50.0)] {
            let (bed, drift) = near(x, z);
            assert!(bed[1] > 0.95 && drift[1] > 1.4, "auf dem Weg des Flusses, ({x}, {z}): {bed:?} {drift:?}");
        }
        // Von der neuen Mitte an steht die Rinne des Zubringers offen, bevor das Ufer (Ankunft
        // (z − 42) / 10) da ist: Er reißt unterwegs nicht ab.
        for z in [50.0, 51.0, 52.0] {
            let [start, takes] = at(z).0;
            assert!(takes < 0.5 && start + takes < (z - 42.0) / 10.0 + 0.05, "Rinne, z = {z}: {:?}", at(z));
        }
        for z in [58.0, 65.0] {
            assert!(at(z).0[1] < 0.9 && at(z).1[1].abs() < 0.3, "im neuen Bett, z = {z}: {:?}", at(z));
        }
        // Neben der Rinne rutscht vor dem neuen Ufer (z = 52) kein Land, sonst klaffte dort ein Schlitz;
        // in ihr nicht mehr, sobald sie offen ist. Gezählt wie in `lift.wgsl`: Versatz, solange der
        // Ort zwischen beiden Ständen steht.
        let slides = |([start, takes], [_, d, arrives, _]): ([f32; 2], [f32; 4]), clock: f32| {
            if takes < 0.8 {
                let c = ((clock - start) / takes.min(1.0 - start)).clamp(0.0, 1.0);
                return 2.0 * c * (1.0 - c) * d;
            }
            let edge = 0.32 / d.max(0.1);
            let stands = smoothstep(0.0, edge, arrives - clock) * smoothstep(0.1, 0.5, d);
            2.0 * clock * (1.0 - clock) * d * (1.0 - stands)
        };
        for z in (104..140).map(|t| 0.5 * t as f32) {
            for (x, clock) in [(68.0, 0.3), (68.0, 0.5), (68.0, 0.7), (82.0, 0.5), (82.0, 0.7), (75.0, 0.9)] {
                let far = slides(near(x, z), clock);
                assert!(far < 0.1, "({x}, {z}) bei {clock}: {far} aus {:?}", near(x, z));
            }
        }
    }

    /// Der alte Anschluss eines Laufs, der weiterwandert, fällt nicht trocken, ehe der neue Weg trägt.
    #[test]
    fn an_abandoned_junction_beside_a_wandering_river_stays_open() {
        let input = input();
        let mut old = run(0.0);
        let now: Vec<_> = old.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 1.6], ..*s }).collect();
        let first = old[0];
        // Bis hierher mündete von z = 28 ein kurzes Stück in den Fluss, das es nicht mehr gibt.
        let spur =
            (0..25).map(|i| Station { pos: [75.0 * 0.16, (28.0 + 0.5 * i as f32) * 0.16], tan: [0.0, 1.0], ..first });
        old.extend(spur);
        let field = field(&input, &old, &[now], &[vec![([0.0, 1.6], 1.0); 200]]);
        let near = |x, z| near(&field, x, z);
        for z in [30.0, 33.0, 35.0] {
            let ([start, takes], drift) = near(75.0, z);
            // Bis dahin steht jedes neue Bett samt seinen Ufern offen.
            let carries = ALONG + DURATION + BANK;
            assert!(start > 0.4 && start + takes > carries, "z = {z}: {start} {takes}");
            assert!(drift[1].abs() < 0.1, "z = {z}: {drift:?}");
        }
        // Der wandernde Fluss selbst behält seine Uhr.
        for (x, z) in [(75.0, 45.0), (75.0, 50.0), (60.0, 40.0)] {
            assert!(near(x, z).0[1] > 0.95 && near(x, z).1[1] > 1.4, "({x}, {z}): {:?}", near(x, z));
        }
    }

    /// Ein Bach, der schmaler wird, aber an seinem Ort bleibt, fließt nach der gemeinsamen Uhr weiter. Das breitere
    /// alte Bett um ihn herum verlandet umso später, je weiter es von ihm liegt.
    #[test]
    fn a_river_that_stays_keeps_flowing_in_its_old_bed() {
        let input = input();
        let old = run(0.0);
        let creek: Vec<_> = old.iter().map(|s| Station { half: [0.16; 2], ..*s }).collect();
        // Weitab ein neues Bett, sonst gäbe es kein Feld.
        let bed = old.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 6.4], ..*s }).collect();
        let now = [creek, bed];
        let moves = drift::moves(&Before::new(&input, [&old[..]].into_iter()), &now);
        let field = field(&input, &old, &now, &moves);
        for z in [39.5, 40.0, 40.5] {
            assert!((progress(&field, 75.0, z, 0.4) - 0.4).abs() < 0.02, "im Bach: {}", progress(&field, 75.0, z, 0.4));
        }
        // Der Bach reicht bis z = 41, das alte Bett bis 42, sein Wasser läuft bis 44 aus.
        let bank = [41.5, 42.0, 43.0, 45.0].map(|z| progress(&field, 75.0, z, 0.4));
        assert!(bank.is_sorted_by(|a, b| a >= b) && bank[2] < 0.25 && bank[3] < 0.1, "im alten Bett: {bank:?}");
        assert!(steps(&field) < 0.12, "Sprung von {} zwischen zwei Texeln", steps(&field));
    }

    /// Zweigt von einem Fluss, der bleibt, ein neuer Arm ab, öffnet sich der auch an der Gabelung nach seiner eigenen
    /// Uhr: Seine Böschung rührt sich nicht, bevor das Wasser kommt.
    #[test]
    fn a_new_arm_keeps_its_clock_where_it_leaves_a_river_that_stays() {
        let input = input();
        let old = run(0.0);
        let arm: Vec<_> = (old.iter().take(100).enumerate())
            .map(|(i, s)| Station { pos: [75.0 * 0.16, (40.0 + 0.5 * i as f32) * 0.16], tan: [0.0, 1.0], ..*s })
            .collect();
        let now = [old.clone(), arm];
        let moves = drift::moves(&Before::new(&input, [&old[..]].into_iter()), &now);
        let field = field(&input, &old, &now, &moves);
        for (x, z) in [(78.0, 44.0), (79.0, 45.0), (80.0, 46.0)] {
            let at = |clock| progress(&field, x, z, clock);
            assert!(at(0.1) < 0.02 && at(0.9) > 0.95, "({x}, {z}): {} {}", at(0.1), at(0.9));
        }
        assert!(steps(&field) < 0.25, "Sprung von {} zwischen zwei Texeln", steps(&field));
        assert!(
            (progress(&field, 60.0, 40.0, 0.5) - 0.5).abs() < 0.05,
            "im Fluss: {}",
            progress(&field, 60.0, 40.0, 0.5)
        );
    }

    /// Zweigt von einem Fluss, der bleibt, ein verlassener Arm ab, hält der auch an seinem Anfang, bis sein Ersatz
    /// offen ist. Der Fluss geht daneben nach der Uhr aller, auch wenn der Arm doppelt so breit ist wie er.
    #[test]
    fn an_abandoned_arm_beside_a_river_that_stays_holds_from_its_start() {
        let input = input();
        let river = run(0.0);
        let bed: Vec<_> = river.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] - 3.2], ..*s }).collect();
        for wide in [1.0, 2.0] {
            let half = river[0].half.map(|v| wide * v);
            let arm: Vec<_> = (river.iter().take(100).enumerate())
                .map(|(i, s)| ([75.0 * 0.16, (40.0 + 0.5 * i as f32) * 0.16], s))
                .map(|(pos, s)| Station { pos, tan: [0.0, 1.0], half, ..*s })
                .collect();
            let (old, now) = ([&river[..], &arm[..]], [river.clone(), bed.clone()]);
            let before = Before::new(&input, old.into_iter());
            let moves = drift::moves(&before, &now);
            let field = super::field(&input, &[], &Wet::new(&input, old.into_iter()), &before, &now, &moves);
            let at = |z, clock| progress(&field, 75.0, z, clock);
            for z in [43.0, 44.0, 46.0, 50.0] {
                assert!(at(z, 0.5) < 0.1, "Arm {wide}, z = {z}: {}", at(z, 0.5));
            }
            for clock in [0.3, 0.5, 0.7] {
                assert!(
                    (at(40.0, clock) - clock).abs() < 0.05,
                    "Arm {wide}, im Fluss: {} bei {clock}",
                    at(40.0, clock)
                );
            }
            // Vom Arm zum Fluss sind es 0,65 auf zwei Zellen.
            assert!(steps(&field) < 0.27, "Arm {wide}: Sprung von {} zwischen zwei Texeln", steps(&field));
        }
    }

    /// Ein neuer Arm auf dem Weg eines wandernden Flusses öffnet sich nach seiner eigenen Uhr: Der Fluss zieht nur
    /// über ihn hinweg. In dessen altem Wasser bleibt es bei der Uhr des Flusses.
    #[test]
    fn a_new_arm_opens_where_a_wandering_river_only_passes() {
        let input = input();
        let old = run(0.0);
        let beside = |z: f32| old.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + z * 0.16], ..*s }).collect();
        // Der Fluss rückt von z = 40 nach z = 52, der Arm liegt bei z = 46.
        let now: [Vec<Station>; 2] = [beside(12.0), beside(6.0)];
        let field = field(&input, &old, &now, &[vec![([0.0, 1.92], 1.0); 200], still()]);
        let at = |z, clock| progress(&field, 60.0, z, clock);
        assert!(at(46.0, 0.1) < 0.1 && at(46.0, 0.55) > 0.99, "im Arm: {} {}", at(46.0, 0.1), at(46.0, 0.55));
        assert!((at(40.0, 0.5) - 0.5).abs() < 0.1, "im alten Wasser: {}", at(40.0, 0.5));
        // Die Rinne ist schmal, ihre Flanke steiler als die eines Betts.
        assert!(steps(&field) < 0.25, "Sprung von {} zwischen zwei Texeln", steps(&field));
    }

    /// Wo ein wandernder Fluss vorher wie nachher fließt, geht auch die Rinne eines neuen Arms nach seiner Uhr: Eilte
    /// ihr Spiegel voraus, stünde an ihrem Rand ein weißer Absatz mitten im Fluss.
    #[test]
    fn a_new_arm_does_not_hurry_the_water_of_a_wandering_river() {
        let input = input();
        let old = run(0.0);
        // Der Fluss rückt um zwei Zellen nach z = 42, dessen Mitte er schon vorher erreicht.
        let now: Vec<_> = old.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 0.32], ..*s }).collect();
        let arm: Vec<_> = (old[..100].iter().enumerate())
            .map(|(i, s)| Station { pos: [75.0 * 0.16, (41.0 + 0.5 * i as f32) * 0.16], tan: [0.0, 1.0], ..*s })
            .collect();
        let field = field(&input, &old, &[now, arm], &[vec![([0.0, 0.32], 1.0); 200], still()[..100].to_vec()]);
        for z in [41.5, 42.0] {
            let at = progress(&field, 75.0, z, 0.3);
            assert!((at - 0.3).abs() < 0.05, "z = {z}: {at}");
        }
        assert!(progress(&field, 75.0, 60.0, 0.9) > 0.95, "im Arm: {}", progress(&field, 75.0, 60.0, 0.9));
    }

    /// Rückt ein breiter Fluss nur wenig, ist sein Ufer früh an seiner neuen Mitte. Bis dahin ist die Rinne eines
    /// neuen Zubringers dort offen, sonst stünde altes Land im Fluss.
    #[test]
    fn a_tributary_is_open_before_a_broad_river_that_moves_a_little_arrives() {
        let input = input();
        // Der Fluss, vier Zellen zu jeder Seite, rückt um fünf nach z = 45: Sein Ufer erreicht z zur Zeit (z − 44) / 5.
        let old: Vec<_> = run(0.0).into_iter().map(|s| Station { half: [0.64; 2], ..s }).collect();
        let now: Vec<_> = old.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 0.8], ..*s }).collect();
        let tributary: Vec<_> = (run(0.0)[..80].iter().enumerate())
            .map(|(i, s)| Station { pos: [75.0 * 0.16, (70.0 - 0.32 * i as f32) * 0.16], tan: [0.0, -1.0], ..*s })
            .collect();
        let moves = [vec![([0.0, 0.8], 1.0); 200], still()[..80].to_vec()];
        let field = field(&input, &old, &[now, tributary], &moves);
        for z in [46.0, 46.5, 47.0] {
            let open = progress(&field, 75.0, z, (z - 44.0) / 5.0 + 0.1);
            assert!(open > 0.99, "z = {z}: {open}");
        }
    }

    /// Untergräbt ein wandernder Fluss einen Hang, bricht jeder Ort davor erst ab, wenn die Kante ihn erreicht, und rückt
    /// dann mit: Auch das letzte Stück der Wand, wohin das Ufer selbst nie kommt, sinkt nicht an Ort und Stelle.
    #[test]
    fn an_undercut_wall_retreats_as_a_whole() {
        // Der Fluss rückt um zehn Zellen von z = 40 nach z = 50, sein Hang von 44 nach 54.
        let input = Input { h: slope(54.0, 2.0), ..input() };
        let old = run(0.0);
        let now = [old.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 1.6], ..*s }).collect::<Vec<_>>()];
        let moves = [vec![([0.0, 1.6], 1.0); 200]];
        // Auch wenn das ganze Land dabei sinkt.
        for sunk in [0.0, 0.5] {
            let was: Vec<f32> = slope(44.0, 2.0).iter().map(|h| h + sunk).collect();
            let field = field_from(&input, &was, &old, &now, &moves);
            for z in (92..=110).map(|z| 0.5 * z as f32) {
                let ([start, takes], [_, drift, arrives, _]) = near(&field, 75.0, z);
                assert!(start < 0.01 && takes > 0.99, "eigene Uhr bei z = {z}: {start} {takes}");
                assert!(drift > 1.3, "z = {z} rückt nur um {drift}");
                let edge = (z - 45.0) / 10.0;
                assert!((arrives - edge).abs() < 0.12, "z = {z}, {sunk} tiefer: Kante bei {arrives} statt {edge}");
            }
            // Ihre letzte Zelle ist vor dem Ende frei, obwohl das Ufer selbst dort erst später käme.
            let arrives = near(&field, 75.0, 55.0).1[2];
            assert!(arrives < 1.0, "am Rand der Wand: {arrives}");
            // Sie läuft gleichmäßig, nicht in den Schritten, in denen `breaks` sucht.
            let even = vec![[0.0, 1.6, 2.0, 0.0, 0.0]; 128 * 128];
            let at = |z: usize| wall::breaks(&input, &was, &even, z * 128 + 75).unwrap();
            for z in 47..55 {
                let takes = at(z + 1) - at(z);
                assert!((takes - 0.1).abs() < 0.025, "von z = {z} an braucht sie {takes} je Zelle");
            }
        }
        // Ohne die Höhen des vorigen Stands zählt das Ufer: Zuletzt käme es hier nie an.
        let blind = field_from(&input, &[], &old, &now, &moves);
        assert!(near(&blind, 75.0, 55.0).1[2] > 1.2);
    }

    /// Mündet im Hang ein neues Bett, behält es seine eigene Uhr.
    #[test]
    fn a_new_bed_in_a_retreating_wall_keeps_its_clock() {
        let (input, was) = (Input { h: slope(54.0, 2.0), ..input() }, slope(44.0, 2.0));
        let old = run(0.0);
        let now = old.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 1.6], ..*s }).collect::<Vec<_>>();
        let tributary: Vec<_> = (old[..80].iter().enumerate())
            .map(|(i, s)| Station { pos: [75.0 * 0.16, (75.0 - 0.32 * i as f32) * 0.16], tan: [0.0, -1.0], ..*s })
            .collect();
        let (now, moves) = ([now, tributary], [vec![([0.0, 1.6], 1.0); 200], still()[..80].to_vec()]);
        let [with, without] = [&was[..], &[]].map(|was| field_from(&input, was, &old, &now, &moves));
        for z in [51.0, 53.0, 55.0, 58.0] {
            assert_eq!(near(&with, 75.0, z).0, near(&without, 75.0, z).0, "z = {z}");
        }
        // Am weiten Saum des Betts rutscht die Wand mit, statt nach dessen Uhr abzusacken.
        let [with, without] = [&with, &without].map(|o| near(o, 83.0, 53.0));
        let ([start, takes], drift) = (without.0, without.1[1]);
        assert!(start > 0.05 && takes < 0.95 && drift < 0.2, "der Test sieht keinen Saum: {without:?}");
        let ([start, takes], drift) = (with.0, with.1[1]);
        assert!(start < 0.01 && takes > 0.98 && drift > 1.4, "am Saum: {with:?}");
    }

    /// Verfehlt der Versatz eines Laufs das alte Wasser, geht dort ein Bett auf, und der Hang daneben weicht nicht mit: Er
    /// geht nach der Uhr des Betts. Hinter dem See wandert derselbe Lauf, und die Wand weicht, als täte er es überall.
    #[test]
    fn no_wall_retreats_where_a_bed_opens() {
        // Der Fluss rückt um zehn Zellen von z = 40 nach z = 50, sein Hang von 48 nach 58.
        let (input, was) = (Input { h: slope(58.0, 2.0), ..input() }, slope(48.0, 2.0));
        let old = run(0.0);
        let mut now: Vec<_> = old.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 1.6], ..*s }).collect();
        // Der See reicht von x = 60 bis 70. Davor zeigt der Versatz über das alte Wasser hinaus.
        now[100..120].iter_mut().for_each(|s| s.open = 0.0);
        let (now, wanders) = ([now], [vec![([0.0, 1.6], 1.0); 200]]);
        let moves = [(0..200).map(|i| if i < 100 { ([0.0, 2.4], 1.0) } else { wanders[0][i] }).collect()];
        let raw = wall::field(&input, &was, &drift::field(&input, &now, &moves));
        assert!(raw[59 * 128 + 22][1] > 0.9, "auch mit dem verfehlten Versatz wiche hier keine Wand");
        let [with, without] = [&was[..], &[]].map(|was| field_from(&input, was, &old, &now, &moves));
        assert!(progress(&with, 22.0, 50.0, 0.6) > 0.95, "hier geht kein Bett auf");
        for (x, z) in (28..=60).flat_map(|x| (88..=130).map(move |z| (0.5 * x as f32, 0.5 * z as f32))) {
            let (bed, drift) = near(&with, x, z);
            assert_eq!((bed, drift), near(&without, x, z), "bei {x}, {z} weicht eine Wand");
            assert_eq!(drift[..2], [0.0; 2], "bei {x}, {z}");
        }
        let whole = field_from(&input, &was, &old, &now, &wanders);
        for (x, z) in (186..=200).flat_map(|x| (88..=130).map(move |z| (0.5 * x as f32, 0.5 * z as f32))) {
            assert_eq!(near(&with, x, z), near(&whole, x, z), "bei {x}, {z} weicht die Wand anders");
        }
        let [edge, bank] = [&with, &without].map(|o| near(o, 95.0, 55.0).1[2]);
        assert!((edge - 0.6).abs() < 0.12 && bank > 1.2, "Kante bei {edge}, Ufer bei {bank}");
    }

    /// In einer Aue ändert der vorige Stand nichts, auch wenn sie seither sank und geneigt ist oder das Bett in ihr steht.
    #[test]
    fn a_floodplain_has_no_wall() {
        let old = run(0.0);
        let now = [old.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 1.6], ..*s }).collect::<Vec<_>>()];
        let moves = [vec![([0.0, 1.6], 1.0); 200]];
        // Das Land steigt mit `rise` in die Richtung, in die der Fluss rückt; sein Bett liegt `deep` darin.
        let land = |run: &[Station], rise: f32, deep: f32, above: f32| -> Vec<f32> {
            let mut beside = vec![9.0f32; 128 * 128];
            for (k, d) in run.iter().flat_map(|s| every(128, 1, s.pos.map(|v| v / 0.16), 4.0)) {
                beside[k] = beside[k].min(d - 2.0);
            }
            let bed = beside.iter().map(|d| deep * (1.0 - smoothstep(-0.5, 0.5, *d)));
            bed.enumerate().map(|(k, bed)| above + rise * 0.16 * (k / 128) as f32 - bed).collect()
        };
        for (rise, deep) in [(0.0, 0.0), (0.4, 0.0), (0.0, 0.35)] {
            let input = Input { h: land(&now[0], rise, deep, 0.0), ..input() };
            let without = field(&input, &old, &now, &moves);
            for sunk in [0.0, 0.2, 0.6] {
                let with = field_from(&input, &land(&old, rise, deep, sunk), &old, &now, &moves);
                let same = with.beds == without.beds && with.drift == without.drift;
                assert!(same, "um {sunk} gesunken, Hang {rise}, Bett {deep}");
            }
        }
    }

    /// Wo ein Lauf nur wandert, bleibt die Uhr die aller; allein der Versatz sagt, dass er rückt.
    #[test]
    fn a_river_that_only_wanders_opens_nothing() {
        let input = input();
        let (old, now) = (run(0.0), run(6.0));
        let moves = drift::moves(&Before::new(&input, [&old[..]].into_iter()), std::slice::from_ref(&now));
        let field = field(&input, &old, &[now], &moves);
        assert!(field.drift.iter().any(|d| from_half(d[1]) > 0.8), "der Lauf rückt");
        for (k, bed) in field.beds.iter().enumerate() {
            let (x, z, bed) = (0.5 * (k % field.size) as f32, 0.5 * (k / field.size) as f32, bed.map(from_half));
            // An den Schultern der Biegung, wo der Versatz ausläuft, zögert das Land etwas.
            let on_the_way = (65.0..85.0).contains(&x) && (38.0..48.0).contains(&z);
            let most = if on_the_way { 0.03 } else { 0.25 };
            assert!(bed[0] < most && bed[1] > 1.0 - most, "Bett bei {x}/{z}: {bed:?}");
        }
    }

    /// Mündet ein Arm früher als vorher, ist sein letztes Stück ein neues Bett, auch wenn sein alter Weg daneben liegt:
    /// Wanderte es, käme es aus trockenem Land und hinge bis zuletzt in der Luft. Bis in die Mitte des Flusses geht es nach
    /// der Uhr des Arms, gleich daneben nach der des Flusses. Ein Bach, der kein Bett öffnet, wandert.
    #[test]
    fn an_arm_that_joins_earlier_opens_its_new_mouth() {
        let input = input();
        let river = run(0.0);
        for discharge in [5000.0, 250.0] {
            let [old, now] = joins_earlier(discharge);
            let (old, now) = ([&river[..], &old[..]], [river.clone(), now]);
            let before = Before::new(&input, old.into_iter());
            let moves = drift::moves(&before, &now);
            assert!(moves[1].iter().rev().take(10).all(|m| m.1 > 0.9), "der Test sieht den Fall nicht: {moves:?}");
            let field = super::field(&input, &[], &Wet::new(&input, old.into_iter()), &before, &now, &moves);
            let at = |x, z, clock| progress(&field, x, z, clock);
            for x in [40.0, 56.0, 64.0] {
                assert!((at(x, 40.0, 0.5) - 0.5).abs() < 0.05, "im Fluss, x = {x}: {}", at(x, 40.0, 0.5));
            }
            let mouth = [44.0, 45.0].map(|z| at(60.0, z, 0.6));
            if discharge > FLOW[1] {
                assert!(mouth.iter().all(|p| *p > 0.95) && at(60.0, 40.0, 0.5) > 0.95, "{mouth:?}");
            } else {
                let k = |z: f32| ((z + 0.5) * FINE as f32) as usize * field.size + (60.5 * FINE as f32) as usize;
                let moves = [44.0, 45.0].map(|z| from_half(field.drift[k(z)][1]));
                assert!(mouth.iter().all(|p| (p - 0.6).abs() < 0.02), "der Bach geht nach der Uhr aller: {mouth:?}");
                assert!(moves.iter().all(|m| *m < -0.4), "der Bach wandert: {moves:?}");
            }
            assert!(steps(&field) < 0.25, "Sprung von {} zwischen zwei Texeln", steps(&field));
        }
    }

    /// Zeigt der Versatz eines Flusses auf ein Rinnsal, kommt er nicht von dort: Sein Bett geht auf. Ein Arm, der halb so
    /// breit ist wie er, trägt ihn.
    #[test]
    fn a_trickle_does_not_carry_a_wandering_river() {
        let river = run(0.0);
        let aside = |z: f32, half: f32| -> Vec<Station> {
            river.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + z], half: [half; 2], ..*s }).collect()
        };
        for (half, opens) in [(0.1, 1.0), (0.16, 0.0)] {
            let arm = aside(0.64, half);
            let before = Before::new(&input(), [&river[..], &arm[..]].into_iter());
            let missed = missed(&before, &aside(1.6, 0.32), &[([0.0, 0.96], 1.0); 200]);
            assert!(missed.iter().all(|m| *m == opens), "Arm {half}: {missed:?}");
        }
    }

    /// Hebt sich der Versatz eines verlegten Laufs ganz auf, steht der Lauf deshalb nicht an seinem Ort: Sein Bett geht auf,
    /// auch am Ufer. Dort gölte sonst halb die Uhr aller; in der Mitte ginge die Rinne ohnehin vor.
    #[test]
    fn a_river_whose_shift_cancels_out_does_not_stay() {
        let now = run(0.0).iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 1.6], ..*s }).collect();
        let field = field(&input(), &run(0.0), &[now], &[vec![([0.0; 2], 1.0); 200]]);
        for z in [50.0, 52.0, 53.0] {
            let takes = near(&field, 22.0, z).0[1];
            assert!(takes < DURATION + 0.01, "z = {z}: {takes}");
        }
    }

    /// Schwingt ein Bogen auf kurzer Strecke zur anderen Seite, hebt sich sein geglätteter Versatz auf. Der Lauf geht dann
    /// als Ganzes auf, vom Einlauf stromab, auch wo altes und neues Bett sich kreuzen.
    #[test]
    fn a_bend_that_swings_over_opens_its_whole_bed() {
        let input = input();
        let bend = |side: f32| -> Vec<Station> {
            (run(0.0).iter().enumerate())
                .map(|(i, s)| {
                    let x = 10.0 + 0.5 * i as f32;
                    let ends = smoothstep(50.0, 54.0, x) * (1.0 - smoothstep(86.0, 90.0, x));
                    let z = 40.0 + side * ends * 2.0 * (std::f32::consts::TAU * (x - 50.0) / 14.0).sin();
                    Station { pos: [x * 0.16, z * 0.16], half: [0.24; 2], ..*s }
                })
                .collect()
        };
        let (old, now) = (bend(1.0), [bend(-1.0)]);
        let moves = drift::moves(&Before::new(&input, [&old[..]].into_iter()), &now);
        let field = field(&input, &old, &now, &moves);
        let at = |x: usize, clock| progress(&field, x as f32, now[0][2 * x - 20].pos[1] / 0.16, clock);
        for x in 55..=83 {
            assert!(at(x, 0.7) > 0.95, "x = {x}: {}", at(x, 0.7));
        }
        assert!(at(61, 0.3) > at(81, 0.3) + 0.3, "oben {}, unten {}", at(61, 0.3), at(81, 0.3));
    }

    /// Ein Bett, das aufgeht, setzt sich stromauf wie stromab fort, solange der Lauf neben seinem alten liegt: An einer
    /// Naht dazwischen risse er ab. Am See endet es. Dahinter wandert der Lauf weiter, auch wenn mit dem Spiegel des Sees
    /// der ganze Weg hindurch gerückt ist.
    #[test]
    fn a_bed_that_opens_goes_on_up_to_a_lake() {
        let old = run(0.0);
        let before = Before::new(&input(), [&old[..]].into_iter());
        let opens = |wrong: Range<usize>, lake: Range<usize>| {
            let mut now: Vec<_> = old.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 0.64], ..*s }).collect();
            now[lake].iter_mut().for_each(|s| s.open = 0.0);
            // In `wrong` zeigt der Versatz vom alten Wasser weg, sonst hinein.
            let by = |i: usize| [0.0, if wrong.contains(&i) { -0.64 } else { 0.64 }];
            missed(&before, &now, &(0..200).map(|i| (by(i), 1.0)).collect::<Vec<_>>())
        };
        for wrong in [0..60, 140..200] {
            assert!(opens(wrong.clone(), 0..0).iter().all(|m| *m == 1.0), "{wrong:?}: ohne See geht nicht alles auf");
            let split = opens(wrong.clone(), 60..140);
            let beyond = if wrong.start == 0 { 140..200 } else { 0..60 };
            assert!(split[wrong.clone()].iter().all(|m| *m == 1.0), "{wrong:?}: {:?}", &split[wrong.clone()]);
            assert!(split[beyond.clone()].iter().all(|m| *m == 0.0), "{beyond:?}: {:?}", &split[beyond.clone()]);
        }
    }

    /// Wo der Versatz eines wandernden Laufs unmerklich ausläuft, ruht das Feld: Sonst rechnete der Shader auf der halben
    /// Welt einen Übergang, den niemand sieht. Merklicher Versatz bleibt.
    #[test]
    fn the_field_rests_where_the_drift_fades_out() {
        let input = input();
        // Hin und zurück: Auch wo der Versatz negativ ist, bleibt keine −0 stehen.
        for (from, to) in [(0.0, 6.0), (6.0, 0.0)] {
            let (old, now) = (run(from), [run(to)]);
            let moves = drift::moves(&Before::new(&input, [&old[..]].into_iter()), &now);
            let raw = drift::field(&input, &now, &moves);
            let field = field(&input, &old, &now, &moves);
            let (mut faint, mut clear) = (0, 0);
            for (k, d) in field.drift.iter().enumerate() {
                let [i, j] = [k % field.size, k / field.size].map(|t| (t as f32 + 0.5) / FINE as f32 - 0.5);
                let [x, z, ..] = drift::sample(&raw, input.n, i, j);
                let far = x.hypot(z);
                // Wo zugleich ein Bett aufgeht, bleibt dessen Uhr, nur ohne Versatz.
                let shut = field.beds[k] == [0.0, 1.0].map(half_bits);
                if far > 0.0 && far < 0.5 * drift::LEAST {
                    faint += 1;
                    assert!(if shut { *d == [0; 4] } else { d[..2] == [0; 2] }, "{far} bei {i}/{j}: {d:?}");
                } else if (65.0..85.0).contains(&i) && (38.0..48.0).contains(&j) && far > 1.5 * drift::LEAST {
                    // Mitten auf dem Weg; an den Schultern der Biegung geht das Bett auf, dort rutscht nichts.
                    clear += 1;
                    assert!(d[..2] != [0; 2], "{far} bei {i}/{j} ging verloren");
                }
            }
            assert!(faint > 200 && clear > 500, "der Test sieht den Fall nicht: {faint}, {clear}");
        }
    }
}
