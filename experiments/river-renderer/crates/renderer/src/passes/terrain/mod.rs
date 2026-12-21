//! Gelände (Stufe `geometry`): Kacheln aus `lod.rs` (Halbierung der längsten
//! Kante, je Bild auf der CPU gewählt), Höhe aus `common/surface.wgsl`, Fels als
//! räumliche Verschiebung nach `common/geology.wgsl`, Material je Pixel aus den
//! Sim-Feldern und den Scans (`scans.rs`, shaders/passes/terrain/material.wgsl).

mod clouds;
mod lod;
mod scans;

use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "terrain", default: 1.0, doc: "Gelände zeichnen" },
    Switch {
        name: "terrain_px",
        default: 7.0,
        doc: "Längste Kante der Gelände-Dreiecke in Pixeln (räumlich); Vertexabstand im Mittel das 0,6-fache",
    },
    Switch { name: "terrain_morph", default: 1.0, doc: "LOD-Morph (0 = Kacheln springen)" },
    Switch {
        name: "surface_rock",
        default: 1.0,
        doc: "Fels: Verschiebung im Raum (Bänke, Klüfte, Bruchflächen), Stärke",
    },
    Switch { name: "surface_shell", default: 1.0, doc: "Fels-Feinform: Strahl durch die Schale, Haarrisse" },
    Switch { name: "surface_material", default: 1.0, doc: "Material aus den Feldern (0 = Makrofarbe des Exports)" },
    Switch { name: "surface_micro", default: 1.0, doc: "Mikrostruktur aus Scans und Rauschen" },
    Switch {
        name: "surface_debug",
        default: 0.0,
        doc: "Albedo: 1 Fels, 2 Schutt/Abfluss, 3 Bankhärte, 4 Schnee/Sand, 5 LOD-Kacheln",
    },
];

/// Höchste Abweichung der gezeichneten Fläche von der Sim-Höhe (Welt-Y).
const MARGIN: f32 = 0.8;

pub struct TerrainPass {
    pipeline: wgpu::RenderPipeline,
    fields: wgpu::BindGroup,
    lod: lod::Lod,
    patch: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    leaves: wgpu::Buffer,
}

/// Felder, die das Material liest, in Bindungs-Reihenfolge (terrain/fields.wgsl).
const FIELDS: &[&str] = &[
    "color",
    "surface",
    "cover",
    "sim_lithBed",
    "sim_lithProvince",
    "sim_barAge",
    "terrain_maps",
    "water",
    "filled",
    "sim_rain",
    "sim_veg",
    "forest",
    "surface_bank",
];

/// Gruppe 3: `FIELDS`, danach Scan-Arrays, ihr Mittel und der wiederholende Sampler.
fn bindings(init: &PassInit) -> anyhow::Result<(wgpu::BindGroupLayout, wgpu::BindGroup)> {
    use wgpu::util::DeviceExt;
    let device = init.device;
    let fields = FIELDS.iter().map(|n| init.fields.get(n)).collect::<anyhow::Result<Vec<_>>>()?;
    let scans = scans::Scans::new(init)?;
    let means = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("scan means"),
        contents: bytemuck::cast_slice(&scans.means),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let clouds = clouds::texture(device, init.queue);
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("terrain repeat"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: 8,
        ..Default::default()
    });
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: frame::ALL, ty, count: None };
    let array = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: wgpu::TextureViewDimension::D2Array,
        multisampled: false,
    };
    let uniform = wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    let mut layout: Vec<_> = fields.iter().enumerate().map(|(k, f)| f.layout_entry(k as u32)).collect();
    layout.extend([
        entry(20, array),
        entry(21, array),
        entry(22, uniform),
        entry(23, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
        frame::tex_entry(24, wgpu::TextureSampleType::Float { filterable: true }),
    ]);
    let layout =
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("terrain"), entries: &layout });
    let mut entries: Vec<_> = fields.iter().enumerate().map(|(k, f)| f.entry(k as u32)).collect();
    entries.extend([
        wgpu::BindGroupEntry { binding: 20, resource: wgpu::BindingResource::TextureView(&scans.albedo) },
        wgpu::BindGroupEntry { binding: 21, resource: wgpu::BindingResource::TextureView(&scans.normal) },
        wgpu::BindGroupEntry { binding: 22, resource: means.as_entire_binding() },
        wgpu::BindGroupEntry { binding: 23, resource: wgpu::BindingResource::Sampler(&sampler) },
        wgpu::BindGroupEntry { binding: 24, resource: wgpu::BindingResource::TextureView(&clouds) },
    ]);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("terrain"),
        layout: &layout,
        entries: &entries,
    });
    Ok((layout, group))
}

impl TerrainPass {
    pub fn new(init: &PassInit) -> anyhow::Result<TerrainPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/terrain/terrain.wgsl")?;
        let (layout, fields) = bindings(init)?;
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
        let heights: Vec<f32> = init.scene.buffer("heights")?.f32s()?.into_iter().map(|h| h * w.height_scale).collect();
        let (verts, idx) = lod::patch();
        Ok(TerrainPass {
            pipeline,
            fields,
            lod: lod::Lod::new(w, &heights, MARGIN),
            patch: frame::vertex_buffer(device, "terrain patch", bytemuck::cast_slice(&verts)),
            index_count: idx.len() as u32,
            indices: frame::index_buffer(device, "terrain indices", &idx),
            leaves: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("terrain leaves"),
                size: (lod::MAX_LEAVES * std::mem::size_of::<lod::Leaf>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        })
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        if !ctx.switches.on("terrain") {
            return;
        }
        let u = ctx.uniforms;
        let px_angle = 2.0 * (u.camera.y * 0.5).tan() * u.viewport.w;
        let px = ctx.switches.get("terrain_px").max(0.5);
        let leaves = self.lod.select(u.camera_pos.truncate(), u.view_proj_stable, px, px_angle);
        ctx.queue.write_buffer(&self.leaves, 0, bytemuck::cast_slice(&leaves));
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(3, &self.fields, &[]);
        pass.set_vertex_buffer(0, self.patch.slice(..));
        pass.set_vertex_buffer(1, self.leaves.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..leaves.len() as u32);
    }
}
