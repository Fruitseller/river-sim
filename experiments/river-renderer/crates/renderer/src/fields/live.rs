//! Grobes Wasser zwischen einem Pinselstrich und dem fertigen Stand: Das Wasser läuft den neuen
//! Weg entlang ein, der verlassene Lauf leer, Seen steigen und sinken (`scene::channel::front`).
//! Nach der Übernahme laufen dieselben Zeiten weiter, die Änderung reist über [`crate::Carry`] mit.
//!
//! Textur `live`, Rgba32Float, n²: Der Spiegel geht ab B (Uhr des Bilds, s) von R nach G
//! (Welt-Y). A: Gewicht 0…1, negativ, wenn die Wasserfelder schon G zeigen statt R. Gelesen
//! über `common/live.wgsl` (Gruppe 1, Bindung 12).

use anyhow::Context;
use scene::channel::front::{self, RISE, State};

use super::{Field, world_rect};
use crate::frame::PassInit;
use crate::memory::Tracked;

/// So lange (s) bleibt ein leer gelaufenes Bett nass. Gegenstück in water.wgsl (`damp`).
const DAMP: f32 = 7.0;

/// Was gerade läuft, je Zelle wie in der Textur.
#[derive(Clone)]
pub struct Changes {
    cells: Vec<[f32; 4]>,
    /// Uhr des Bilds, zu der alles angekommen ist.
    until: f32,
    /// Die Wasserfelder zeigen schon das Ziel.
    known: bool,
}

/// Netz und Spiegel des letzten bekannten Stands (Höhen in Welteinheiten, Abfluss in Zellen).
struct Net {
    heights: Vec<f32>,
    filled: Vec<f32>,
    receiver: Vec<i32>,
    area: Vec<f32>,
}

impl Net {
    fn new(w: &scene::World, heights: &[f32], filled: &[f32], fields: &[&scene::Buffer]) -> anyhow::Result<Net> {
        let field = |name: &str| fields.iter().find(|b| b.name == name).with_context(|| format!("{name} fehlt"));
        let world = |v: &[f32]| v.iter().map(|h| h * w.height_scale).collect::<Vec<f32>>();
        let (heights, mut filled) = (world(heights), world(filled));
        // Wie im Gerinne, sonst gälte der Abtrag des letzten Schritts als Wasser vor dem Strich.
        if [heights.len(), filled.len()] == [w.n * w.n; 2] {
            scene::channel::held(w.n, &heights, &mut filled, w.sea_level * w.height_scale);
        }
        let net = Net {
            heights,
            filled,
            receiver: bytemuck::pod_collect_to_vec(&field("sim_receiver")?.bytes),
            area: field("sim_area")?.f32s()?.into_iter().map(|a| a / (w.cell * w.cell)).collect(),
        };
        let sizes = [net.heights.len(), net.filled.len(), net.receiver.len(), net.area.len()];
        anyhow::ensure!(sizes == [w.n * w.n; 4], "Felder auf dem Sim-Raster erwartet: {sizes:?}");
        Ok(net)
    }

    fn state(&self) -> State<'_> {
        State { heights: &self.heights, filled: &self.filled, receiver: &self.receiver, area: &self.area }
    }
}

pub struct Live {
    texture: wgpu::Texture,
    world: scene::World,
    /// `None` bei Szenen ohne Abflussnetz: dort zeigt sich nichts.
    net: Option<Net>,
    changes: Option<Changes>,
    fresh: bool,
}

/// Legt die Textur an und trägt sie ein; einmal je Szene.
pub fn register(init: &PassInit) {
    if init.fields.registered("live") {
        return;
    }
    let w = &init.scene.manifest.world;
    let n = w.n as u32;
    let texture = init.device.texture_own(&wgpu::TextureDescriptor {
        label: Some("live"),
        size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    init.fields.register("live", Field::new(texture, world_rect(w)));
}

impl Live {
    /// `before`: was beim Vorgänger lief. Die Wasserfelder dieses Stands zeigen schon sein Ziel.
    pub fn new(fields: &super::FieldStore, scene: &scene::Scene, before: Option<&Changes>) -> anyhow::Result<Live> {
        let world = scene.manifest.world.clone();
        let buffers: Vec<_> = ["sim_receiver", "sim_area"].iter().filter_map(|b| scene.buffers.get(*b)).collect();
        let net = match scene.buffers.get("filled") {
            Some(filled) if buffers.len() == 2 => {
                Some(Net::new(&world, &scene.buffer("heights")?.f32s()?, &filled.f32s()?, &buffers)?)
            }
            _ => None,
        };
        let changes = before.map(|c| Changes {
            cells: c.cells.iter().map(|&[from, to, start, weight]| [from, to, start, -weight.abs()]).collect(),
            until: c.until,
            known: true,
        });
        Ok(Live { texture: fields.get("live")?.texture, world, net, fresh: changes.is_some(), changes })
    }

    /// Stand nach einem Strich, `time` = Uhr des Bilds. Höhen und Spiegel in Sim-Einheiten.
    /// `runs` = false: alles ändert sich zugleich (Vergleich). Liefert, wo sich ein Bett gräbt.
    pub fn set(
        &mut self,
        time: f32,
        heights: &[f32],
        filled: &[f32],
        fields: &[scene::Buffer],
        runs: bool,
    ) -> anyhow::Result<Vec<front::Bed>> {
        let Some(before) = &self.net else { return Ok(Vec::new()) };
        let after = Net::new(&self.world, heights, filled, &fields.iter().collect::<Vec<_>>())?;
        let found = front::changes(self.world.n, self.world.cell, &before.state(), &after.state());
        self.net = Some(after);
        let Some((mut found, beds)) = found else { return Ok(Vec::new()) };
        if !runs {
            found.iter_mut().for_each(|c| c.start = 0.0);
        }
        let last = found.iter().filter(|c| c.weight > 0.0).map(|c| c.start).fold(0.0, f32::max);
        let old = self.changes.take();
        let mut until = time + last + RISE;
        if let Some(old) = &old {
            until = until.max(old.until);
        }
        let cells = (found.iter().enumerate())
            .map(|(k, c)| {
                // Was die Wasserfelder schon zeigen und angekommen ist, ist vorbei.
                joined(old.as_ref().map(|o| o.cells[k]).filter(|o| running(*o, time)), c, time)
            })
            .collect();
        self.changes = Some(Changes { cells, until, known: false });
        self.fresh = true;
        Ok(beds)
    }

    /// Vor jedem Bild: lädt hoch, was neu ist.
    pub fn update(&mut self, queue: &wgpu::Queue) {
        let Some(changes) = self.changes.as_ref().filter(|_| std::mem::take(&mut self.fresh)) else { return };
        let n = self.world.n as u32;
        queue.write_texture(
            self.texture.as_image_copy(),
            bytemuck::cast_slice(&changes.cells),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(n * 16), rows_per_image: None },
            self.texture.size(),
        );
    }

    /// Zeigt sich zur Zeit `time` noch etwas davon? Bis zur Übernahme immer: Die Wasserfelder
    /// kennen den neuen Weg nicht.
    pub fn running(&self, time: f32) -> bool {
        self.changes.as_ref().is_some_and(|c| !c.known || time < c.until + DAMP)
    }

    /// Was zur Zeit `time` noch läuft, für den Nachfolger.
    pub fn carry(&self, time: f32) -> Option<Changes> {
        let mut changes = self.changes.clone().filter(|_| self.running(time))?;
        for c in changes.cells.iter_mut().filter(|c| !running(**c, time)) {
            c[3] = 0.0;
        }
        Some(changes)
    }
}

/// Ob eine Zelle noch zählt: was die Wasserfelder schon zeigen und angekommen ist, ist vorbei.
fn running([_, _, start, weight]: [f32; 4], time: f32) -> bool {
    weight > 0.0 || weight < 0.0 && time < start + RISE
}

/// Die Änderung `c` ab `time`, wo `old` schon unterwegs ist. Ein Strich schickt viele Stände
/// nacheinander: Was schon läuft, behält seine Zeit und bekommt nur das neue Ziel, sonst finge das
/// Wasser mit jedem Stand von vorn an und käme nirgends an.
fn joined(old: Option<[f32; 4]>, c: &front::Change, time: f32) -> [f32; 4] {
    match old {
        Some(old) if c.weight == 0.0 => old,
        Some(old) if old[3] > 0.0 && (old[0] < old[1]) == (c.from < c.to) => [c.from, c.to, old[2], c.weight],
        Some(old) => [level(old, time), c.to, time + c.start, c.weight],
        None => [c.from, c.to, time + c.start, c.weight],
    }
}

/// Spiegel zur Zeit `time`, Gegenstück `live_at` in live.wgsl.
fn level([from, to, start, _]: [f32; 4], time: f32) -> f32 {
    let t = ((time - start) / RISE).clamp(0.0, 1.0);
    from + (to - from) * t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_on_its_way_keeps_its_time_when_the_stroke_goes_on() {
        let c = |from, to, start| front::Change { from, to, start, weight: 1.0 };
        let first = joined(None, &c(1.0, 2.0, 0.5), 10.0);
        assert_eq!(first, [1.0, 2.0, 10.5, 1.0]);
        // Der nächste Stand gräbt tiefer: neues Ziel, dieselbe Ankunft.
        assert_eq!(joined(Some(first), &c(0.9, 1.9, 0.5), 10.4), [0.9, 1.9, 10.5, 1.0]);
        assert_eq!(joined(Some(first), &front::Change::default(), 10.4), first);
        // Kehrt sich die Richtung um, geht es vom gezeigten Spiegel aus zurück.
        assert_eq!(joined(Some(first), &c(2.0, 1.0, 0.0), 12.0), [2.0, 1.0, 12.0, 1.0]);
    }
}
