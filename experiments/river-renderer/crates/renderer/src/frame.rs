//! Gemeinsame Typen aller Pässe: Frame-Uniforms (Kamera, Sonne, Zeit,
//! Viewport, Welt), Bind-Group-Layouts, G-Buffer und Feld-Texturen.
//!
//! Bindungen (WGSL-Gegenstück in `shaders/common/`):
//! - Gruppe 0 `frame.wgsl`: Uniforms, Schalter, Sampler.
//! - Gruppe 1 `fields.wgsl`: Feld-Texturen der Szene (Höhe, Farbe).
//! - Gruppe 2 `gbuffer_read.wgsl`: G-Buffer lesen (nur Vollbild-Pässe).
//!   Ein Vollbild-Pass, der den HDR-Puffer liest, nimmt `Layouts::texture`.
//!
//! Änderungen hier klein und additiv halten: neue Uniform-Felder hinten an
//! `FrameUniforms` UND `struct Frame` anhängen, neue Felder als neue Bindung.

use glam::{Mat4, Vec4};
use wgpu::util::DeviceExt;

use crate::camera::Camera;
use crate::shader::ShaderLib;
use crate::switches::{MAX_SWITCHES, Switches};
use crate::timer::GpuTimer;

pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Albedo linear geschrieben, sRGB-kodiert gespeichert (Präzision im Dunkeln).
pub const ALBEDO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// xyz Weltnormale, w Material-ID (`MAT_*` in `gbuffer.wgsl`).
pub const NORMAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Spiegel von `struct Frame` in `shaders/common/frame.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FrameUniforms {
    pub view: Mat4,
    pub proj: Mat4,
    pub view_proj: Mat4,
    pub inv_view: Mat4,
    pub inv_proj: Mat4,
    pub inv_view_proj: Mat4,
    /// view_proj des Vorbilds (für TAA/Bewegungsvektoren); im ersten Bild = view_proj.
    pub prev_view_proj: Mat4,
    /// xyz Kameraposition, w near.
    pub camera_pos: Vec4,
    /// x far, y fov_y (rad), z Seitenverhältnis, w frei.
    pub camera: Vec4,
    /// xyz Richtung ZUR Sonne (normiert), w frei.
    pub sun_dir: Vec4,
    /// rgb Farbe × Energie, w frei.
    pub sun_color: Vec4,
    /// Breite, Höhe, 1/Breite, 1/Höhe (Pixel des internen Ziels).
    pub viewport: Vec4,
    /// x Sekunden, y dt, z Bildnummer, w frei.
    pub time: Vec4,
    /// x height_scale, y sea_level (Sim), z cell, w n.
    pub world: Vec4,
    /// x origin.x, y origin.z, z world_size, w Meeresspiegel in Welt-Y.
    pub grid: Vec4,
}

/// Was zur Laufzeit je Bild in die Uniforms geht.
pub struct FrameInput<'a> {
    pub camera: &'a Camera,
    pub size: [u32; 2],
    pub time: f32,
    pub dt: f32,
    pub frame_index: u32,
    pub prev_view_proj: Option<Mat4>,
}

impl FrameUniforms {
    pub fn new(scene: &scene::Manifest, input: &FrameInput) -> FrameUniforms {
        let [w, h] = input.size;
        let aspect = w as f32 / h as f32;
        let cam = input.camera;
        let view = cam.view();
        let proj = cam.proj(aspect);
        let view_proj = proj * view;
        let wld = &scene.world;
        let l = &scene.light;
        let sun = glam::Vec3::from(l.sun_direction).normalize_or(glam::Vec3::Y);
        FrameUniforms {
            view,
            proj,
            view_proj,
            inv_view: view.inverse(),
            inv_proj: proj.inverse(),
            inv_view_proj: view_proj.inverse(),
            prev_view_proj: input.prev_view_proj.unwrap_or(view_proj),
            camera_pos: cam.position().extend(cam.near),
            camera: Vec4::new(cam.far, cam.fov_y, aspect, 0.0),
            sun_dir: sun.extend(0.0),
            sun_color: (glam::Vec3::from(l.sun_rgb()) * l.sun_energy).extend(0.0),
            viewport: Vec4::new(w as f32, h as f32, 1.0 / w as f32, 1.0 / h as f32),
            time: Vec4::new(input.time, input.dt, input.frame_index as f32, 0.0),
            world: Vec4::new(wld.height_scale, wld.sea_level, wld.cell, wld.n as f32),
            grid: Vec4::new(wld.grid_origin[0], wld.grid_origin[1], wld.world_size, wld.sea_level * wld.height_scale),
        }
    }
}

/// Die gemeinsamen Bind-Group-Layouts (Gruppen 0–2 und eine Einzeltextur).
pub struct Layouts {
    pub frame: wgpu::BindGroupLayout,
    pub fields: wgpu::BindGroupLayout,
    pub gbuffer: wgpu::BindGroupLayout,
    /// Eine filterbare `texture_2d<f32>` an Bindung 0 (z. B. HDR lesen).
    pub texture: wgpu::BindGroupLayout,
}

const ALL: wgpu::ShaderStages = wgpu::ShaderStages::VERTEX_FRAGMENT.union(wgpu::ShaderStages::COMPUTE);

fn tex_entry(binding: u32, sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: ALL,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: ALL,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32, ty: wgpu::SamplerBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: ALL, ty: wgpu::BindingType::Sampler(ty), count: None }
}

impl Layouts {
    pub fn new(device: &wgpu::Device) -> Layouts {
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let unfilterable = wgpu::TextureSampleType::Float { filterable: false };
        let bgl = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        Layouts {
            frame: bgl(
                "frame",
                &[
                    uniform_entry(0),
                    uniform_entry(1),
                    sampler_entry(2, wgpu::SamplerBindingType::Filtering),
                    sampler_entry(3, wgpu::SamplerBindingType::NonFiltering),
                ],
            ),
            fields: bgl("fields", &[tex_entry(0, unfilterable), tex_entry(1, float)]),
            gbuffer: bgl(
                "gbuffer",
                &[tex_entry(0, float), tex_entry(1, float), tex_entry(2, wgpu::TextureSampleType::Depth)],
            ),
            texture: bgl("texture", &[tex_entry(0, float)]),
        }
    }

    /// Pipeline-Layout aus Gruppe 0 (frame) + 1 (fields) + optional eigenen Gruppen.
    pub fn pipeline(
        &self,
        device: &wgpu::Device,
        label: &str,
        extra: &[&wgpu::BindGroupLayout],
    ) -> wgpu::PipelineLayout {
        let mut groups: Vec<Option<&wgpu::BindGroupLayout>> = vec![Some(&self.frame), Some(&self.fields)];
        groups.extend(extra.iter().map(|l| Some(*l)));
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &groups,
            immediate_size: 0,
        })
    }
}

/// Uniform-Puffer und Bind-Group der Gruppe 0.
pub struct FrameBindings {
    uniforms: wgpu::Buffer,
    switches: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
}

impl FrameBindings {
    pub fn new(device: &wgpu::Device, layouts: &Layouts) -> FrameBindings {
        let buf = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let uniforms = buf("frame uniforms", std::mem::size_of::<FrameUniforms>());
        let switches = buf("switches", MAX_SWITCHES * 4);
        let sampler = |label, filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        let linear = sampler("linear clamp", wgpu::FilterMode::Linear);
        let nearest = sampler("nearest clamp", wgpu::FilterMode::Nearest);
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame"),
            layout: &layouts.frame,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: switches.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&linear) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&nearest) },
            ],
        });
        FrameBindings { uniforms, switches, bind_group }
    }

    pub fn update(&self, queue: &wgpu::Queue, u: &FrameUniforms, switches: &Switches) {
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(u));
        queue.write_buffer(&self.switches, 0, bytemuck::cast_slice(&switches.uniform()));
    }
}

/// Feld-Texturen der Szene (Gruppe 1), texelgenau n×n wie das Sim-Gitter.
/// Ein neues Feld: Textur hier anlegen, Bindung in `Layouts::fields` und
/// `shaders/common/fields.wgsl` hinten anhängen.
pub struct SceneFields {
    pub heights: wgpu::Texture,
    pub color: wgpu::Texture,
    pub bind_group: wgpu::BindGroup,
}

impl SceneFields {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layouts: &Layouts,
        scene: &scene::Scene,
    ) -> anyhow::Result<SceneFields> {
        let n = scene.manifest.world.n as u32;
        let grid = |label, format: wgpu::TextureFormat, data: &[u8]| {
            device.create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                data,
            )
        };
        let heights = grid("field heights", wgpu::TextureFormat::R32Float, &scene.buffer("heights")?.bytes);
        // Godot liest `color_tex` ohne `source_color`: die Bytes SIND lineare Albedo.
        let gray;
        let color_bytes = match scene.buffers.get("color") {
            Some(b) => b.u8s()?,
            None => {
                gray = vec![128u8; (n * n * 4) as usize];
                &gray
            }
        };
        let color = grid("field color", wgpu::TextureFormat::Rgba8Unorm, color_bytes);
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fields"),
            layout: &layouts.fields,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view(&heights)) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view(&color)) },
            ],
        });
        Ok(SceneFields { heights, color, bind_group })
    }
}

/// Render-Ziele eines Bilds in interner Auflösung.
pub struct GBuffer {
    pub size: [u32; 2],
    pub albedo: wgpu::TextureView,
    pub normal: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    pub hdr: wgpu::TextureView,
    /// Gruppe 2: albedo, normal, depth zum Lesen.
    pub read: wgpu::BindGroup,
    /// `Layouts::texture` mit dem HDR-Puffer.
    pub hdr_read: wgpu::BindGroup,
}

impl GBuffer {
    pub fn new(device: &wgpu::Device, layouts: &Layouts, size: [u32; 2]) -> GBuffer {
        let target = |label, format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let albedo = target("gbuffer albedo", ALBEDO_FORMAT);
        let normal = target("gbuffer normal", NORMAL_FORMAT);
        let depth = target("gbuffer depth", DEPTH_FORMAT);
        let hdr = target("hdr", HDR_FORMAT);
        let tv = |b, v| wgpu::BindGroupEntry { binding: b, resource: wgpu::BindingResource::TextureView(v) };
        let read = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gbuffer read"),
            layout: &layouts.gbuffer,
            entries: &[tv(0, &albedo), tv(1, &normal), tv(2, &depth)],
        });
        let hdr_read = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hdr read"),
            layout: &layouts.texture,
            entries: &[tv(0, &hdr)],
        });
        GBuffer { size, albedo, normal, depth, hdr, read, hdr_read }
    }

    /// Löscht G-Buffer und Tiefe (Reverse-Z: fern = 0). Die Geometrie-Pässe laden danach.
    pub fn clear(&self, encoder: &mut wgpu::CommandEncoder) {
        let clear = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("gbuffer clear"),
            color_attachments: &[clear(&self.albedo), clear(&self.normal)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            ..wgpu::RenderPassDescriptor::default()
        });
    }

    /// Farb- und Tiefen-Anhänge für einen Geometrie-Pass, der in den G-Buffer zeichnet.
    pub fn geometry_attachments(&self) -> [Option<wgpu::RenderPassColorAttachment<'_>>; 2] {
        let load = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })
        };
        [load(&self.albedo), load(&self.normal)]
    }

    pub fn depth_attachment(&self) -> wgpu::RenderPassDepthStencilAttachment<'_> {
        wgpu::RenderPassDepthStencilAttachment {
            view: &self.depth,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
            stencil_ops: None,
        }
    }
}

/// Zielformate der Geometrie-Pässe (G-Buffer), Reihenfolge = `@location`.
pub fn gbuffer_targets() -> [Option<wgpu::ColorTargetState>; 2] {
    [ALBEDO_FORMAT, NORMAL_FORMAT]
        .map(|format| Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL }))
}

/// Tiefentest für Reverse-Z: näher = größer.
pub fn depth_state(write: bool, compare: wgpu::CompareFunction, bias: wgpu::DepthBiasState) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(write),
        depth_compare: Some(compare),
        stencil: wgpu::StencilState::default(),
        bias,
    }
}

/// Was ein Pass beim Anlegen sieht.
pub struct PassInit<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub shaders: &'a ShaderLib,
    pub layouts: &'a Layouts,
    pub scene: &'a scene::Scene,
    /// Format des Ausgabeziels (nur der letzte Pass schreibt dorthin).
    pub output_format: wgpu::TextureFormat,
}

/// Was ein Pass beim Aufzeichnen eines Bilds sieht.
pub struct FrameCtx<'a> {
    pub frame: &'a wgpu::BindGroup,
    pub fields: &'a wgpu::BindGroup,
    pub gbuffer: &'a GBuffer,
    pub output: &'a wgpu::TextureView,
    pub switches: &'a Switches,
    pub timer: Option<&'a GpuTimer>,
}

impl FrameCtx<'_> {
    /// Zeitstempel für einen Render-Pass (None, wenn nicht gemessen wird).
    pub fn timestamps(&self, name: &'static str) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.timer.and_then(|t| t.pass(name))
    }

    /// Gruppen 0 und 1 binden.
    pub fn bind_common(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(0, self.frame, &[]);
        pass.set_bind_group(1, self.fields, &[]);
    }
}

/// Vertex-Puffer aus Rohdaten.
pub fn vertex_buffer(device: &wgpu::Device, label: &str, data: &[u8]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: data,
        usage: wgpu::BufferUsages::VERTEX,
    })
}

pub fn index_buffer(device: &wgpu::Device, label: &str, data: &[u32]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: bytemuck::cast_slice(data),
        usage: wgpu::BufferUsages::INDEX,
    })
}

/// Render-Pipeline für einen Geometrie-Pass in den G-Buffer (Einstieg
/// `vs_main`/`fs_main`, Override-Konstanten über `constants`).
pub struct GeometryPipeline<'a> {
    pub label: &'a str,
    pub module: &'a wgpu::ShaderModule,
    pub layout: &'a wgpu::PipelineLayout,
    pub buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    pub constants: &'a [(&'a str, f64)],
    pub depth_compare: wgpu::CompareFunction,
    pub bias: wgpu::DepthBiasState,
}

impl GeometryPipeline<'_> {
    pub fn build(&self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        let options = wgpu::PipelineCompilationOptions { constants: self.constants, ..Default::default() };
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(self.label),
            layout: Some(self.layout),
            vertex: wgpu::VertexState {
                module: self.module,
                entry_point: Some("vs_main"),
                compilation_options: options.clone(),
                buffers: self.buffers,
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(depth_state(true, self.depth_compare, self.bias)),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: self.module,
                entry_point: Some("fs_main"),
                compilation_options: options,
                targets: &gbuffer_targets(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

/// Vollbild-Pipeline: Vertex `vs_fullscreen` aus `common/fullscreen.wgsl`,
/// Fragment `fs_main`, ein Farbziel, optional Tiefentest.
pub fn fullscreen_pipeline(
    device: &wgpu::Device,
    label: &str,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    depth: Option<wgpu::DepthStencilState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_fullscreen"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: depth,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Farbanhang, der erst gelöscht (`clear`) oder geladen wird.
pub fn color_attachment(view: &wgpu::TextureView, clear: bool) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    let load = if clear { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load };
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
    })
}
