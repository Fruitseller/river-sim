//! River Renderer: wgpu-Bibliothek (Issue #344). Aufbau s. `docs/ARCHITECTURE.md`.
//!
//! - `frame`: gemeinsame Uniforms, Layouts, G-Buffer, Feld-Texturen.
//! - `passes`: je Pass ein Modul, feste Reihenfolge in `Passes::record`.
//! - `shader`: WGSL von der Platte mit `#import`, Fehler mit Datei/Zeile.
//! - `switches`: Feature-Schalter (`--set name=wert`).

pub mod camera;
pub mod frame;
pub mod gpu;
pub mod passes;
pub mod shader;
pub mod switches;
pub mod timer;

use std::path::{Path, PathBuf};

pub use camera::Camera;
pub use gpu::Gpu;
pub use switches::Switches;

use frame::{FrameBindings, FrameCtx, FrameInput, FrameUniforms, GBuffer, Layouts, PassInit, SceneFields};

/// Shader-Wurzel des Checkouts (zur Laufzeit gelesen, nicht eingebettet).
pub fn default_shader_dir() -> PathBuf {
    std::env::var_os("RR_SHADERS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders"))
}

/// Alle Schalter mit Vorgaben.
pub fn default_switches() -> Switches {
    Switches::new(passes::SWITCHES)
}

pub struct Renderer {
    scene: scene::Scene,
    pub switches: Switches,
    shaders: shader::ShaderLib,
    layouts: Layouts,
    frame: FrameBindings,
    fields: SceneFields,
    gbuffer: GBuffer,
    passes: passes::Passes,
    output_format: wgpu::TextureFormat,
    prev_view_proj: Option<glam::Mat4>,
    frame_index: u32,
    pub timer: Option<timer::GpuTimer>,
}

impl Renderer {
    /// `output_format` muss ein sRGB-Format sein (Tonemap schreibt linear).
    pub fn new(
        gpu: &Gpu,
        scene: scene::Scene,
        switches: Switches,
        shader_dir: &Path,
        output_format: wgpu::TextureFormat,
        size: [u32; 2],
    ) -> anyhow::Result<Renderer> {
        anyhow::ensure!(output_format.has_srgb_suffix(), "Ausgabeformat {output_format:?} ist kein sRGB-Format");
        let device = &gpu.device;
        let mut shaders = shader::ShaderLib::new(shader_dir);
        shaders.set_virtual("generated/switches.wgsl", switches.wgsl());
        let layouts = Layouts::new(device);
        let frame = FrameBindings::new(device, &layouts);
        let fields = SceneFields::new(device, &gpu.queue, &layouts, &scene)?;
        let gbuffer = GBuffer::new(device, &layouts, size);
        let passes = build_passes(gpu, &shaders, &layouts, &scene, output_format)?;
        Ok(Renderer {
            scene,
            switches,
            shaders,
            layouts,
            frame,
            fields,
            gbuffer,
            passes,
            output_format,
            prev_view_proj: None,
            frame_index: 0,
            timer: None,
        })
    }

    pub fn scene(&self) -> &scene::Scene {
        &self.scene
    }

    pub fn size(&self) -> [u32; 2] {
        self.gbuffer.size
    }

    pub fn resize(&mut self, gpu: &Gpu, size: [u32; 2]) {
        if size != self.gbuffer.size && size[0] > 0 && size[1] > 0 {
            self.gbuffer = GBuffer::new(&gpu.device, &self.layouts, size);
        }
    }

    /// Liest alle Shader neu und baut die Pässe; bei Fehler bleibt der alte Stand.
    pub fn reload_shaders(&mut self, gpu: &Gpu) -> anyhow::Result<()> {
        self.passes = build_passes(gpu, &self.shaders, &self.layouts, &self.scene, self.output_format)?;
        Ok(())
    }

    /// Ein Bild nach `output` (Größe = `size()`), eingereicht, nicht abgewartet.
    pub fn render(&mut self, gpu: &Gpu, camera: &Camera, time: f32, dt: f32, output: &wgpu::TextureView) {
        let uniforms = FrameUniforms::new(
            &self.scene.manifest,
            &FrameInput {
                camera,
                size: self.gbuffer.size,
                time,
                dt,
                frame_index: self.frame_index,
                prev_view_proj: self.prev_view_proj,
            },
        );
        self.frame.update(&gpu.queue, &uniforms, &self.switches);
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        let ctx = FrameCtx {
            frame: &self.frame.bind_group,
            fields: &self.fields.bind_group,
            gbuffer: &self.gbuffer,
            output,
            switches: &self.switches,
            timer: self.timer.as_ref(),
        };
        self.passes.record(&mut encoder, &ctx);
        if let Some(t) = &self.timer {
            t.resolve(&mut encoder);
        }
        gpu.queue.submit([encoder.finish()]);
        self.prev_view_proj = Some(uniforms.view_proj);
        self.frame_index = self.frame_index.wrapping_add(1);
    }
}

fn build_passes(
    gpu: &Gpu,
    shaders: &shader::ShaderLib,
    layouts: &Layouts,
    scene: &scene::Scene,
    output_format: wgpu::TextureFormat,
) -> anyhow::Result<passes::Passes> {
    gpu.validated(|| {
        passes::Passes::new(&PassInit {
            device: &gpu.device,
            queue: &gpu.queue,
            shaders,
            layouts,
            scene,
            output_format,
        })
    })
}

/// Offscreen-Ziel mit Rücklesen, für `shot`, `path` und `bench`.
pub struct Offscreen {
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    readback: wgpu::Buffer,
    size: [u32; 2],
    padded_row: u32,
}

impl Offscreen {
    pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

    pub fn new(device: &wgpu::Device, size: [u32; 2]) -> Offscreen {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let padded_row =
            (size[0] * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("offscreen readback"),
            size: padded_row as u64 * size[1] as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Offscreen { texture, view, readback, size, padded_row }
    }

    /// Wartet auf die GPU und liefert RGBA8 (sRGB), Zeile 0 oben, dicht gepackt.
    pub fn read(&self, gpu: &Gpu) -> Vec<u8> {
        let [w, h] = self.size;
        let mut encoder =
            gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("readback") });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([encoder.finish()]);
        self.readback.map_async(wgpu::MapMode::Read, .., |r| r.expect("Rücklesen"));
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU antwortet");
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        {
            let data = self.readback.get_mapped_range(..).expect("gemappt");
            for row in data.chunks_exact(self.padded_row as usize) {
                out.extend_from_slice(&row[..(w * 4) as usize]);
            }
        }
        self.readback.unmap();
        out
    }
}
