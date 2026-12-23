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

use scene::channel::front::{Bed, RISE};

use super::{Field, FieldStore, world_rect};
use crate::frame::PassInit;
use crate::memory::Tracked;
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "lift", default: 1.0, doc: "Strich und Zeitraffer sofort als Verschiebung des Geländes zeigen" },
    Switch {
        name: "settle_hold",
        default: 1.0,
        doc: "Messung: hält den Übergang bei diesem Fortschritt fest (< 1), der eigene Stand steht für beide",
    },
];

/// Darunter gilt eine Zelle als unbewegt (Welteinheiten).
const EPS: f32 = 1e-4;

pub struct Lift {
    texture: wgpu::Texture,
    n: usize,
    cell: f32,
    scale: f32,
    /// Bezugshöhe: Sim-Höhen, aus denen das Gezeigte gerechnet ist. Wer einen Teil des
    /// Geländes neu rechnet, zieht sie dort im selben Bild nach.
    pub base: Vec<f32>,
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
    most: f32,
    revision: u32,
}

/// Legt die Textur an (null) und trägt sie ein; einmal je Szene.
pub fn register(init: &PassInit) {
    if init.fields.registered("lift") {
        return;
    }
    let w = &init.scene.manifest.world;
    let n = w.n as u32;
    let texture = init.device.texture_own(&wgpu::TextureDescriptor {
        label: Some("lift"),
        size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    init.fields.register("lift", Field::new(texture, world_rect(w)));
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
            scale,
            base,
            now,
            beds: Vec::new(),
            inherited: 0,
            dug: Vec::new(),
            clock: 0.0,
            texels: vec![[0.0; 4]; w.n * w.n],
            moving: 0..0,
            most: 0.0,
            revision: 0,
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
                rows = if rows.is_empty() { wide } else { rows.start.min(wide.start)..rows.end.max(wide.end) };
            }
        }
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
        }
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

    /// `V` und Gefälle der Zeilen `part` aus Höhen und Betten; geänderte Zeilen, ohne und mit Rand
    /// fürs Gefälle.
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
        self.slopes(wide.clone());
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
