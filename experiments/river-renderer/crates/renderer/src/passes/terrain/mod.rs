//! Gelände (Stufe `geometry`): Kacheln aus `lod.rs` (Halbierung der längsten
//! Kante, je Bild auf der CPU gewählt). Form, Normale, Verdeckung und Material
//! liest der Pass fertig gebacken aus `fields/relief`.

mod lod;

use std::cell::RefCell;

use crate::fields::relief::{Drawn, Relief};
use crate::frame::{self, FLOAT, FrameCtx, GeometryPipeline, PassInit, texture_2d};
use crate::memory::Tracked;
use crate::programs::Reused;
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "terrain", default: 1.0, doc: "Gelände zeichnen" },
    // 7 zeichnete im Übergang doppelt so viele Dreiecke und kostete bei F2 rund 1 ms je Bild mehr,
    // ohne dass man es am Fels, am Ufer oder in Fahrt sah. Ab 14 wird der Fels weicher.
    Switch {
        name: "terrain_px",
        default: 10.0,
        doc: "Längste Kante der Gelände-Dreiecke in Pixeln (räumlich); Vertexabstand im Mittel das 0,6-fache",
    },
    Switch { name: "terrain_morph", default: 1.0, doc: "LOD-Morph (0 = Kacheln springen)" },
    Switch {
        name: "surface_detail",
        default: 1.0,
        doc: "Feinstruktur je Bildpunkt an Wänden: 0 aus, 1 Bruch aus dem Würfel, 2 Bruch im Raum gerechnet (teuer)",
    },
    Switch {
        name: "surface_space",
        default: 1.0,
        doc: "Wo die Aufsicht gestreckt oder zu grob ist, Feines je Bildpunkt aus dem Raum (0 = gebacken, mit Schlieren)",
    },
    Switch {
        name: "surface_near",
        default: 1.0,
        doc: "Dicht vor der Kamera eine feinere Oktave für Fels, Schutt und Boden je Bildpunkt, Stärke",
    },
    Switch {
        name: "surface_loose",
        default: 1.0,
        doc: "Sand und Schnee: Rippeln, Korn und Spülsaum, verwehte Kanten, auf Absätzen und in Rinnen (0 = glatt)",
    },
    Switch { name: "surface_moss", default: 1.0, doc: "Moos und dünner Rasen auf Absätzen im Fels, Stärke" },
    Switch {
        name: "surface_gust",
        default: 1.0,
        doc: "Schimmern der fernen Wiese im Wind: Striche und Flecken, die mit der Böe anschwellen",
    },
    Switch { name: "surface_shade", default: 1.0, doc: "Verdeckung durch das eigene Relief an das Licht geben" },
    Switch {
        name: "surface_debug",
        default: 0.0,
        doc: "Albedo: 1 Fels, 2 Schutt/Abfluss, 3 Bank, 4 Schnee/Kies/Nässe, 5 LOD-Kacheln, 6 Relief-Stufe, 7 Verdeckung",
    },
];

/// Höchste Abweichung der gezeichneten Fläche von der Sim-Höhe (Welt-Y), ohne `lift`.
const MARGIN: f32 = 0.8;
/// Bindung des Höhensprungs zwischen zwei Ständen, hinter `Drawn::layout`.
const STEP: u32 = 30;

pub struct TerrainPass {
    pipeline: wgpu::RenderPipeline,
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    /// Gruppe 3. Statt eines alten Stands steht dort noch einmal der eigene.
    settled: RefCell<wgpu::BindGroup>,
    /// Was dort statt des Höhensprungs liegt.
    flat: wgpu::TextureView,
    /// Höhensprung vom Vorgänger, bis zum Tausch. Ohne Tausch (`rr shot --after`) bleibt er liegen.
    step: RefCell<Option<Step>>,
    glide: RefCell<Option<Glide>>,
    lod: lod::Lod,
    patch: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    leaves: wgpu::Buffer,
}

/// `step_texels` auf der GPU und der größte Sprung der Höhe darin (Betrag).
struct Step {
    view: wgpu::TextureView,
    most: f32,
}

/// Übergang aus dem abgelösten Stand (`frame.settle`). Seine Texturen hält nur er: fällt er weg,
/// sind sie frei.
struct Glide {
    group: wgpu::BindGroup,
    old: Drawn,
    step: wgpu::TextureView,
    /// So weit (Welt-Y) kann das Gezeichnete von den Höhen in `lod` abweichen.
    reach: f32,
}

/// Bezugshöhe des neuen minus die des alten Stands (x) und ihr Gefälle (yz), n².
fn step_texels(n: usize, cell: f32, step: &[f32]) -> Vec<[f32; 4]> {
    (0..n * n)
        .map(|k| {
            let (i, j) = (k % n, k / n);
            let x = step[j * n + (i + 1).min(n - 1)] - step[j * n + i.saturating_sub(1)];
            let z = step[(j + 1).min(n - 1) * n + i] - step[j.saturating_sub(1) * n + i];
            [step[k], 0.5 * x / cell, 0.5 * z / cell, 0.0]
        })
        .collect()
}

fn step_texture(device: &wgpu::Device, queue: &wgpu::Queue, n: usize, cell: f32, step: &[f32]) -> wgpu::TextureView {
    let texture = device.texture_with(
        queue,
        &texture_2d(
            "terrain step",
            [n as u32; 2],
            wgpu::TextureFormat::Rgba32Float,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        ),
        bytemuck::cast_slice(&step_texels(n, cell, step)),
    );
    texture.create_view(&Default::default())
}

fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    relief: &Relief,
    own: &Drawn,
    old: &Drawn,
    step: &wgpu::TextureView,
) -> wgpu::BindGroup {
    let mut entries = relief.read_entries(own);
    entries.extend(old.entries());
    entries.push(wgpu::BindGroupEntry { binding: STEP, resource: wgpu::BindingResource::TextureView(step) });
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("terrain"), layout, entries: &entries })
}

impl TerrainPass {
    pub fn new(init: &PassInit, relief: &Relief, own: &Drawn) -> anyhow::Result<TerrainPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/terrain/terrain.wgsl")?;
        let mut entries = relief.read_layout.clone();
        entries.extend(Drawn::layout());
        entries.push(frame::tex_entry(STEP, FLOAT));
        let layout =
            device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("terrain"), entries: &entries });
        let flat = step_texture(device, init.queue, 1, 1.0, &[0.0]);
        let settled = group(device, &layout, relief, own, own, &flat);
        let corner = wgpu::vertex_attr_array![0 => Float32x2];
        let leaf = wgpu::vertex_attr_array![1 => Float32x2, 2 => Float32x2, 3 => Float32x2, 4 => Float32x2];
        let pipeline = GeometryPipeline {
            label: "terrain",
            module: &module,
            layout: &init.layouts.world(device, Some(&layout)),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &corner,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<lod::Leaf>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &leaf,
                }),
            ],
            constants: &[("LOD_UNITS", lod::UNITS as f64), ("LOD_SEG", lod::SEG as f64)],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build(device);

        let w = &init.scene.manifest.world;
        // Schon hier, beim Bau im Hintergrund: Im Tausch-Bild hielte es den Hauptthread auf.
        let step = init.step.as_ref().map(|s| Step {
            view: step_texture(device, init.queue, w.n, w.cell, s),
            most: s.iter().fold(0.0f32, |m, s| m.max(s.abs())),
        });
        let heights: Vec<f32> = init.scene.buffer("heights")?.f32s()?.into_iter().map(|h| h * w.height_scale).collect();
        let (verts, idx) = lod::patch();
        Ok(TerrainPass {
            pipeline,
            device: device.clone(),
            layout,
            settled: settled.into(),
            flat,
            step: RefCell::new(step),
            glide: RefCell::default(),
            lod: lod::Lod::new(w, &heights),
            patch: frame::vertex_buffer(device, "terrain patch", bytemuck::cast_slice(&verts)),
            index_count: idx.len() as u32,
            indices: frame::index_buffer(device, "terrain indices", &idx),
            leaves: device.buffer(
                "terrain leaves",
                (lod::MAX_LEAVES * std::mem::size_of::<lod::Leaf>()) as u64,
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            ),
        })
    }

    /// Gleitet aus dem Gelände `old` des abgelösten Stands hervor, solange `frame.settle` läuft.
    /// Er muss der Vorgänger sein, mit dem dieser gebaut ist.
    pub fn glide_from(&self, relief: &Relief, own: &Drawn, old: Drawn) {
        let step = self.step.take().filter(|_| own.matches(&old));
        *self.glide.borrow_mut() = step.map(|s| Glide {
            group: group(&self.device, &self.layout, relief, own, &old, &s.view),
            old,
            step: s.view,
            // Dazu das Detail: auch der alte Stand weicht um `MARGIN` von SEINEN Höhen ab.
            reach: s.most + MARGIN,
        });
    }

    /// Der eigene Stand hat andere Fenster-Texturen, s. [`Relief::grown`].
    pub fn rebind(&self, relief: &Relief, own: &Drawn) {
        *self.settled.borrow_mut() = group(&self.device, &self.layout, relief, own, own, &self.flat);
        if let Some(glide) = &mut *self.glide.borrow_mut() {
            glide.group = group(&self.device, &self.layout, relief, own, &glide.old, &glide.step);
        }
    }

    /// Nach dem Übergang liest niemand mehr den Boden des Vorgängers.
    pub fn release_then(&self, old: &mut Vec<wgpu::BindGroup>) {
        old.extend(self.glide.take().map(|glide| glide.group));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        if !ctx.switches.on("terrain") {
            return;
        }
        let u = ctx.uniforms;
        let glide = self.glide.borrow();
        let settled = self.settled.borrow();
        let (group, reach) =
            glide.as_ref().filter(|_| u.settle.y < 1.0).map_or((&*settled, 0.0), |g| (&g.group, g.reach));
        let px_angle = 2.0 * (u.camera.y * 0.5).tan() * u.sun_color.w;
        let px = ctx.switches.get("terrain_px").max(0.5);
        let leaves =
            self.lod.select(u.camera_pos.truncate(), u.view_proj_stable, px, px_angle, MARGIN + u.sun_dir.w + reach);
        ctx.queue.write_buffer(&self.leaves, 0, bytemuck::cast_slice(&leaves));
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(3, group, &[]);
        pass.set_vertex_buffer(0, self.patch.slice(..));
        pass.set_vertex_buffer(1, self.leaves.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..leaves.len() as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Höhe unverändert, Gefälle über zwei Zellen, am Rand nur über eine und deshalb halb.
    #[test]
    fn the_step_carries_its_slope() {
        // Steigt je Zelle um 2 nach x und um 6 nach z.
        let step: Vec<f32> = (0..16).map(|k| (2 * (k % 4) + 6 * (k / 4)) as f32 - 5.0).collect();
        let half = |c: usize| if c == 0 || c == 3 { 0.5 } else { 1.0 };
        for (k, texel) in step_texels(4, 0.25, &step).into_iter().enumerate() {
            assert_eq!(texel, [step[k], 8.0 * half(k % 4), 24.0 * half(k / 4), 0.0], "Zelle {k}");
        }
    }
}
