//! Verschiebung `V` (LIVE_PLAN.md § 3.3): Sim-Höhe jetzt minus Sim-Höhe, aus der der
//! gezeigte Stand gerechnet ist, auf dem Sim-Raster. Sie zeigt Strich und Zeitraffer
//! sofort, während das volle Detail noch entsteht. Nur das Gelände hebt damit seine
//! Vertices an; alles Gebackene bleibt im Bezugsraum des Stands.
//!
//! Textur `lift`, Rgba32Float, n²: R V (Welt-Y) · G V im vorigen Bild (Bewegungsvektoren) ·
//! BA Gefälle dV/dx, dV/dz. Gelesen über `common/lift.wgsl` (Gruppe 1, Bindung 11).
//!
//! Dazu das grobe Bett eines neuen Laufs (`dig`): Es gräbt sich mit der Front ein und weicht nach
//! dem Tausch dem feinen, das der neue Stand mitbringt.

use std::sync::Arc;

use scene::channel::front::{Bed, RISE};

use super::relief::{Rect, gather};
use super::{Field, FieldStore, world_rect};
use crate::frame::PassInit;
use crate::memory::Tracked;
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "lift", default: 1.0, doc: "Strich und Zeitraffer sofort als Verschiebung des Geländes zeigen" },
    Switch {
        name: "settle_drift",
        default: 1.0,
        doc: "ein wandernder Lauf rückt samt Bett, Ufer und Bank zur Seite, statt überzublenden",
    },
    Switch {
        name: "settle_hold",
        default: 1.0,
        doc: "Messung: hält den Übergang bei diesem Fortschritt fest (< 1), der eigene Stand steht für beide",
    },
];

/// Darunter gilt eine Zelle als unbewegt (Welteinheiten).
const EPS: f32 = 1e-4;

/// Ein Strich, oder ein Stück davon: um wie viel er jede Zelle eines Rechtecks (x, z; halboffen)
/// bewegt hat.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub min: [usize; 2],
    pub max: [usize; 2],
    /// Sim-Höhe, zeilenweise.
    pub by: Vec<f32>,
}

impl Stroke {
    /// Der Unterschied zweier Höhenstände auf dem Sim-Raster, `None` = keiner.
    pub fn between(n: usize, before: &[f32], after: &[f32]) -> Option<Stroke> {
        if before.len() != n * n || after.len() != n * n {
            return None;
        }
        let differs = |k: &usize| before[*k] != after[*k];
        let (mut min, mut max) = ([n; 2], [0; 2]);
        for j in 0..n {
            let row = j * n..(j + 1) * n;
            let Some(first) = row.clone().find(differs) else { continue };
            let last = row.rev().find(differs).expect("eine gibt es");
            (min, max) = ([min[0].min(first - j * n), min[1].min(j)], [max[0].max(last - j * n + 1), j + 1]);
        }
        let cells = (min[1]..max[1]).flat_map(|j| (min[0]..max[0]).map(move |i| j * n + i));
        (max[1] > 0).then(|| Stroke { min, max, by: cells.map(|k| after[k] - before[k]).collect() })
    }

    /// Beide zusammen.
    pub fn and(self, other: &Stroke) -> Stroke {
        let min = [0, 1].map(|a| self.min[a].min(other.min[a]));
        let max = [0, 1].map(|a| self.max[a].max(other.max[a]));
        let wide = max[0] - min[0];
        let mut by = vec![0.0; wide * (max[1] - min[1])];
        for s in [&self, other] {
            let row = s.max[0] - s.min[0];
            for (j, line) in s.by.chunks_exact(row).enumerate() {
                let at = (s.min[1] + j - min[1]) * wide + s.min[0] - min[0];
                by[at..at + row].iter_mut().zip(line).for_each(|(sum, v)| *sum += v);
            }
        }
        Stroke { min, max, by }
    }

    /// Wo er etwas bewegt hat (x, z). Sein Rechteck umspannt auch Hiebe an entfernten Stellen.
    fn areas(&self) -> Vec<Rect> {
        const TILE: usize = 32;
        let wide = self.max[0] - self.min[0];
        let mut tiles = vec![Rect::default(); wide.div_ceil(TILE) * self.by.len().div_ceil(wide * TILE)];
        for (k, _) in self.by.iter().enumerate().filter(|(_, by)| **by != 0.0) {
            let (i, j) = (k % wide, k / wide);
            let at = [i + self.min[0], j + self.min[1]].map(|v| v as i32);
            let tile = &mut tiles[j / TILE * wide.div_ceil(TILE) + i / TILE];
            *tile = tile.union(&Rect::new(at, at.map(|v| v + 1)));
        }
        let mut areas = Vec::new();
        tiles.into_iter().filter(|t| !t.is_empty()).for_each(|t| gather(&mut areas, t));
        areas
    }
}

/// Was Striche am Boden bewegt haben, je Zelle summiert (Welt-Y), und die Gebiete, die noch
/// hochzuladen sind. Nur die Striche, nicht ganz `V`: Darin steckt im Zeitraffer auch, was die Sim
/// seit dem Stand überall sonst bewegt hat, am Rand des Rechtecks bräche es ab.
struct Struck {
    raised: wgpu::Texture,
    stroke: wgpu::Texture,
    /// Alle Striche, die dem Stand fehlen: mit Vorzeichen und als Betrag. Dazu der Betrag derer
    /// seit seiner Übernahme.
    by: Arc<Vec<f32>>,
    all: Vec<f32>,
    since: Vec<f32>,
    /// Steht in `since` etwas?
    fresh: bool,
    /// V beim Tausch ohne die Striche in `by`: So stand der Boden über dem dieses Stands. Leer ohne Vorgänger.
    swap: Arc<Vec<f32>>,
    /// Dasselbe auf der GPU, und ob es dort noch fehlt.
    swap_field: wgpu::Texture,
    swapped: bool,
    open: Vec<Rect>,
}

pub struct Lift {
    texture: wgpu::Texture,
    n: usize,
    cell: f32,
    origin: glam::Vec2,
    scale: f32,
    /// Bezugshöhe: Sim-Höhen, aus denen das Gezeigte gerechnet ist. Wer einen Teil des
    /// Geländes neu rechnet, zieht sie dort im selben Bild nach.
    pub base: Vec<f32>,
    /// Dieselbe in Welt-Y, erst ab dem Tausch und nur für `local`.
    ground: Arc<Vec<f32>>,
    /// Sim-Höhen jetzt.
    now: Vec<f32>,
    /// Betten neuer Läufe, `start` auf der Uhr des Bilds. Die ersten `inherited` hat der vorige
    /// Stand gegraben, dieser bringt sie fertig mit.
    beds: Vec<Bed>,
    inherited: usize,
    /// Um so viel ist der Boden darin gerade tiefer (Welt-Y, ≤ 0), je Zelle; leer ohne Betten.
    dug: Vec<f32>,
    /// Uhr des letzten Bilds.
    clock: f32,
    texels: Vec<[f32; 4]>,
    /// Zeilen, deren `G` noch vom Vorbild abweicht.
    moving: std::ops::Range<usize>,
    /// Zeilen, deren Gefälle nicht mehr zu `V` passt.
    steep: std::ops::Range<usize>,
    most: f32,
    revision: u32,
    struck: Struck,
}

/// Legt die Textur an (null) und trägt sie ein; einmal je Szene.
pub fn register(init: &PassInit) {
    if init.fields.registered("lift") {
        return;
    }
    let w = &init.scene.manifest.world;
    let n = w.n as u32;
    let field = |name: &str, format| {
        let texture = init.device.texture_own(&wgpu::TextureDescriptor {
            label: Some(name),
            size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            // COPY_SRC: Tests lesen zurück.
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        init.fields.register(name, Field::new(texture, world_rect(w)));
    };
    field("lift", wgpu::TextureFormat::Rgba32Float);
    // Striche, die dem Stand fehlen, für das Relief (fields/relief/fields.wgsl): R Summe (Welt-Y) ·
    // G Summe der Beträge · BA Gefälle von R. Null, wo es keine gab.
    field("raised", wgpu::TextureFormat::Rgba32Float);
    // Gruppe 1, Bindung 16: R Betrag der Striche seit der Übernahme · G alle, die dem Stand fehlen.
    field("stroke", wgpu::TextureFormat::Rg32Float);
    // Gruppe 1, Bindung 19: V beim Tausch ohne sie, null ohne Vorgänger.
    field("swap", wgpu::TextureFormat::R32Float);
}

impl Lift {
    pub fn new(fields: &FieldStore, scene: &scene::Scene) -> anyhow::Result<Lift> {
        let w = &scene.manifest.world;
        let texture = fields.get("lift")?.texture;
        let base = scene.buffer("heights")?.f32s()?;
        let (now, scale) = (base.clone(), w.height_scale);
        Ok(Lift {
            texture,
            n: w.n,
            cell: w.cell,
            origin: w.grid_origin.into(),
            scale,
            base,
            ground: Default::default(),
            now,
            beds: Vec::new(),
            inherited: 0,
            dug: Vec::new(),
            clock: 0.0,
            texels: vec![[0.0; 4]; w.n * w.n],
            moving: 0..0,
            steep: 0..0,
            most: 0.0,
            revision: 0,
            struck: Struck {
                raised: fields.get("raised")?.texture,
                stroke: fields.get("stroke")?.texture,
                by: Default::default(),
                all: Vec::new(),
                since: Vec::new(),
                fresh: false,
                swap: Default::default(),
                swap_field: fields.get("swap")?.texture,
                swapped: false,
                open: Vec::new(),
            },
        })
    }

    /// Größtes |V|, 0 = nirgends verschoben.
    pub fn most(&self) -> f32 {
        self.most
    }

    /// Zählt mit, sooft sich `V` ändert.
    pub fn revision(&self) -> u32 {
        self.revision
    }

    /// Neue Sim-Höhen (n²); wirken mit dem nächsten `update(…, true)`.
    pub fn set_heights(&mut self, now: &[f32]) {
        assert_eq!(now.len(), self.n * self.n, "Höhen auf dem Sim-Raster");
        self.now.copy_from_slice(now);
    }

    /// Gab es seit der Übernahme dieses Stands einen Strich? Sonst liest kein Shader `stroke`.
    pub fn struck_since(&self) -> bool {
        self.struck.fresh
    }

    /// Merkt einen Strich vor, den `set_heights` schon kennt. `inherited`: Er war schon vor der
    /// Übernahme dieses Stands zu sehen, fehlt ihm aber.
    pub fn strike(&mut self, stroke: &Stroke, inherited: bool) {
        let s = &mut self.struck;
        let sum = Arc::make_mut(&mut s.by);
        sum.resize(self.n * self.n, 0.0);
        s.all.resize(self.n * self.n, 0.0);
        s.since.resize(self.n * self.n, 0.0);
        s.fresh |= !inherited;
        // Er steckt in V beim Tausch schon drin.
        s.swapped |= inherited && !s.swap.is_empty();
        let mut swap = inherited.then(|| Arc::make_mut(&mut s.swap));
        let cells = (stroke.min[1]..stroke.max[1]).flat_map(|j| (stroke.min[0]..stroke.max[0]).map(move |i| (i, j)));
        for ((i, j), by) in cells.zip(&stroke.by) {
            let k = j * self.n + i;
            sum[k] += by * self.scale;
            if let Some(v) = swap.as_mut().and_then(|s| s.get_mut(k)) {
                *v -= by * self.scale;
            }
            let by = by.abs() * self.scale;
            s.all[k] += by;
            if !inherited {
                s.since[k] += by;
            }
        }
        self.reopen(stroke);
    }

    /// Meldet alle Striche noch einmal: Ein neu gebautes Relief kennt sie nicht.
    pub fn strike_again(&mut self) {
        let by = std::mem::take(&mut self.struck.all);
        if !by.is_empty() {
            let all = Stroke { min: [0, 0], max: [self.n; 2], by };
            self.reopen(&all);
            self.struck.all = all.by;
        }
    }

    fn reopen(&mut self, stroke: &Stroke) {
        // Eine Zelle Rand: So weit reicht das Gefälle.
        let world = Rect::new([0, 0], [self.n as i32; 2]);
        stroke.areas().iter().for_each(|r| gather(&mut self.struck.open, r.grown(1).intersect(&world)));
    }

    /// Lädt den Boden unter neuen Strichen hoch, nach einem Tausch auch V von dort. Liefert die Zellen der
    /// Striche (x, z).
    pub(crate) fn upload_strokes(&mut self, queue: &wgpu::Queue) -> Vec<Rect> {
        if std::mem::take(&mut self.struck.swapped) {
            write(queue, &self.struck.swap_field, &Rect::new([0, 0], [self.n as i32; 2]), &self.struck.swap);
        }
        let open = std::mem::take(&mut self.struck.open);
        open.iter().for_each(|r| self.upload_struck(queue, r));
        open
    }

    fn upload_struck(&self, queue: &wgpu::Queue, area: &Rect) {
        let (n, s) = (self.n, &self.struck);
        let [min, max] = [area.min, area.max].map(|c| c.map(|v| v as usize));
        let cells = || (min[1]..max[1]).flat_map(move |j| (min[0]..max[0]).map(move |i| j * n + i));
        let steep = 0.5 / self.cell;
        let raised: Vec<[f32; 4]> = cells()
            .map(|k| {
                let (i, j) = (k % n, k / n);
                let x = s.by[j * n + (i + 1).min(n - 1)] - s.by[j * n + i.saturating_sub(1)];
                let z = s.by[(j + 1).min(n - 1) * n + i] - s.by[j.saturating_sub(1) * n + i];
                [s.by[k], s.all[k], x * steep, z * steep]
            })
            .collect();
        write(queue, &s.raised, area, &raised);
        let stroke: Vec<[f32; 2]> = cells().map(|k| [s.since[k], s.by[k]]).collect();
        write(queue, &s.stroke, area, &stroke);
    }

    /// Betten eines Strichs zur Zeit `time`; sie bleiben bis zur Übernahme.
    pub fn dig(&mut self, time: f32, beds: Vec<Bed>) {
        self.beds.extend(beds.into_iter().map(|b| Bed { start: time + b.start, ..b }));
        self.clock = time;
    }

    /// Rechnet `V` für das nächste Bild und lädt die geänderten Zeilen hoch. Vor JEDEM Bild
    /// rufen; `changed` = Höhen oder Bezugshöhe sind neu. Danach ruht die Fläche wieder.
    /// `left` = Anteil, zu dem die Betten des vorigen Stands noch gelten.
    pub fn update(&mut self, queue: &wgpu::Queue, changed: bool, time: f32, left: f32) {
        let n = self.n;
        let mut rows = std::mem::take(&mut self.moving);
        for t in &mut self.texels[rows.start * n..rows.end * n] {
            t[1] = t[0];
        }
        // Nur am Bett bewegt sich etwas, solange die Höhen stehen; weicht es ganz, zählt alles.
        let digging = self.inherited > 0 || self.beds.iter().any(|b| self.clock < b.start + RISE);
        self.clock = time;
        if changed || digging {
            let gone = self.inherited > 0 && left <= 0.0;
            let dug = self.deepen(left);
            if gone {
                self.beds.drain(..std::mem::take(&mut self.inherited));
            }
            if self.beds.is_empty() {
                self.dug = Vec::new();
            }
            let part = if changed || gone { 0..n } else { dug };
            if let Some((changed, wide)) = self.raise(part) {
                self.moving = changed;
                rows = span(rows, wide);
            }
        }
        // Erst jetzt: Beim Tausch ändert sich V zweimal vor dem Bild.
        let steep = std::mem::take(&mut self.steep);
        self.slopes(steep);
        if rows.is_empty() {
            return;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: rows.start as u32, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&self.texels[rows.start * n..rows.end * n]),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(n as u32 * 16), rows_per_image: None },
            wgpu::Extent3d { width: n as u32, height: rows.len() as u32, depth_or_array_layers: 1 },
        );
    }

    /// Übernimmt die Höhe, die der abgelöste Stand zeigte, als Vorbild: Beim Tausch hat sich
    /// nichts bewegt. Vor dem ersten `update`.
    pub fn continue_from(&mut self, old: &Lift) {
        if old.now.len() == self.now.len() {
            self.now.copy_from_slice(&old.now);
            (self.beds, self.inherited, self.clock) = (old.beds.clone(), old.beds.len(), old.clock);
            self.deepen(1.0);
            if let Some((_, wide)) = self.raise(0..self.n) {
                self.moving = wide;
            }
            self.struck.swap = Arc::new(self.texels.iter().map(|t| t[0]).collect());
            self.struck.swapped = true;
            self.ground = Arc::new(self.base.iter().map(|h| h * self.scale).collect());
        }
    }

    /// Boden im Übergang bei der Uhr `t`, für Zeiger und Pinsel; `None` ohne Vorgänger.
    pub fn local(&self, opening: super::local::Opening, t: f32) -> Option<super::local::Local> {
        if self.struck.swap.is_empty() || self.ground.is_empty() {
            return None;
        }
        Some(super::local::Local {
            n: self.n,
            cell: self.cell,
            origin: self.origin,
            base: self.ground.clone(),
            swap: self.struck.swap.clone(),
            strokes: self.struck.by.clone(),
            opening,
            t,
        })
    }

    /// Größter Abstand des Bodens beim Tausch zu diesem Stand (Welt-Y).
    pub fn swap_most(&self) -> f32 {
        self.struck.swap.iter().fold(0.0, |most, v| v.abs().max(most))
    }

    /// Bezugshöhe dieses Stands minus die von `old` (Welt-Y): `V_alt` = `V` + dieser Sprung.
    pub fn step_from(&self, old: &Lift) -> Vec<f32> {
        self.base.iter().zip(&old.base).map(|(new, old)| (new - old) * self.scale).collect()
    }

    /// Wie tief die Betten jetzt sind; ihre Zeilen. `left` wie bei `update`.
    fn deepen(&mut self, left: f32) -> std::ops::Range<usize> {
        self.dug.clear();
        if self.beds.is_empty() {
            return 0..0;
        }
        self.dug.resize(self.n * self.n, 0.0);
        let mut rows = self.n..0;
        for (i, b) in self.beds.iter().enumerate() {
            let t = ((self.clock - b.start) / RISE).clamp(0.0, 1.0);
            let share = if i < self.inherited { left } else { 1.0 };
            let deep = (b.ground - self.now[b.cell] * self.scale).min(0.0) * t * t * (3.0 - 2.0 * t) * share;
            self.dug[b.cell] = self.dug[b.cell].min(deep);
            rows = rows.start.min(b.cell / self.n)..rows.end.max(b.cell / self.n + 1);
        }
        rows
    }

    /// `V` der Zeilen `part` aus Höhen und Betten; geänderte Zeilen, ohne und mit Rand fürs Gefälle, das
    /// noch zu rechnen ist (`steep`).
    fn raise(&mut self, part: std::ops::Range<usize>) -> Option<(std::ops::Range<usize>, std::ops::Range<usize>)> {
        let n = self.n;
        let mut changed = n..0;
        if part.len() == n {
            self.most = 0.0;
        }
        for j in part {
            let row = j * n..(j + 1) * n;
            let dug = self.dug.get(row.clone());
            let v = self.now[row.clone()].iter().zip(&self.base[row.clone()]).zip(&mut self.texels[row]);
            let mut moved = false;
            for (i, ((now, base), t)) in v.enumerate() {
                let to = (now - base) * self.scale + dug.map_or(0.0, |d| d[i]);
                let to = if to.abs() < EPS { 0.0 } else { to };
                moved |= t[0] != to;
                t[0] = to;
                self.most = self.most.max(to.abs());
            }
            if moved {
                changed = changed.start.min(j)..j + 1;
            }
        }
        if changed.start >= changed.end {
            return None;
        }
        self.revision = self.revision.wrapping_add(1);
        // Das Gefälle reicht eine Zeile weiter.
        let wide = changed.start.saturating_sub(1)..(changed.end + 1).min(n);
        self.steep = span(std::mem::take(&mut self.steep), wide.clone());
        Some((changed, wide))
    }

    /// Zentrale Differenzen, am Rand einseitig halbiert.
    fn slopes(&mut self, rows: std::ops::Range<usize>) {
        let (n, k) = (self.n, 0.5 / self.cell);
        for j in rows {
            let (up, down) = (j.saturating_sub(1) * n, (j + 1).min(n - 1) * n);
            for i in 0..n {
                let (left, right) = (j * n + i.saturating_sub(1), j * n + (i + 1).min(n - 1));
                let x = (self.texels[right][0] - self.texels[left][0]) * k;
                let z = (self.texels[down + i][0] - self.texels[up + i][0]) * k;
                let t = &mut self.texels[j * n + i];
                (t[2], t[3]) = (x, z);
            }
        }
    }
}

/// Umspannt beide; eine leere zählt nicht.
fn span(a: std::ops::Range<usize>, b: std::ops::Range<usize>) -> std::ops::Range<usize> {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b,
        (_, true) => a,
        _ => a.start.min(b.start)..a.end.max(b.end),
    }
}

fn write<T: bytemuck::NoUninit>(queue: &wgpu::Queue, texture: &wgpu::Texture, area: &Rect, texels: &[T]) {
    let [width, height] = area.size().map(|v| v as u32);
    let row = width * size_of::<T>() as u32;
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x: area.min[0] as u32, y: area.min[1] as u32, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(texels),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stroke_is_the_smallest_rectangle_that_moved() {
        let before = vec![0.5; 64];
        let mut after = before.clone();
        assert_eq!(Stroke::between(8, &before, &after), None);
        assert_eq!(Stroke::between(8, &before, &after[1..]), None);
        (after[2 * 8 + 5], after[4 * 8 + 3], after[3 * 8 + 6]) = (0.75, 0.25, 1.0);
        let by = vec![0.0, 0.0, 0.25, 0.0, 0.0, 0.0, 0.0, 0.5, -0.25, 0.0, 0.0, 0.0];
        let first = Stroke::between(8, &before, &after).unwrap();
        assert_eq!(first, Stroke { min: [3, 2], max: [7, 5], by });
        // Zwei Stücke nacheinander sind der ganze Strich, auch wo sie sich nicht decken.
        let mut last = after.clone();
        (last[6 * 8 + 1], last[4 * 8 + 3]) = (0.0, 0.75);
        let both = first.and(&Stroke::between(8, &after, &last).unwrap());
        assert_eq!(both, Stroke::between(8, &before, &last).unwrap());
    }
}
