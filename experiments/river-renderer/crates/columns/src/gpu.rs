//! wgpu-Kontext, Texturen und Compute-Pässe, deren Bindegruppe aus den Namen
//! der WGSL-Variablen entsteht (`Resources`).

use std::cell::RefCell;
use std::collections::HashMap;

use anyhow::Context;

use crate::shader::{Binding, ShaderLib};

pub struct Gpu {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// `true` = wgpus Sicherheitsprüfungen (Grenzen, Schleifen) bleiben im
    /// Shader. Standard aus: gemessen wird der Tracer, nicht die Prüfung.
    pub checked_shaders: bool,
}

impl Gpu {
    pub fn headless(checked_shaders: bool) -> anyhow::Result<Gpu> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .context("kein GPU-Adapter")?;
        let wanted = wgpu::Features::TIMESTAMP_QUERY
            | wgpu::Features::FLOAT32_FILTERABLE
            | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
        let have = adapter.features();
        anyhow::ensure!(have.contains(wgpu::Features::FLOAT32_FILTERABLE), "GPU filtert keine R32Float-Texturen");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("saeulenwelt"),
            required_features: have & wanted,
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .context("GPU-Gerät nicht anlegbar")?;
        Ok(Gpu { adapter, device, queue, checked_shaders })
    }

    pub fn describe(&self) -> String {
        let i = self.adapter.get_info();
        format!("{} ({:?})", i.name, i.backend)
    }

    pub fn wait(&self) {
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU antwortet");
    }

    /// Texelgröße aus dem Format; Daten dicht gepackt, Zeile 0 zuerst.
    pub fn upload(&self, t: &Tex, data: &[u8]) {
        self.upload_mip(t, 0, data);
    }

    pub fn upload_mip(&self, t: &Tex, mip: u32, data: &[u8]) {
        let bpp = t.tex.format().block_copy_size(None).expect("unkomprimiertes Format");
        let mut s = t.tex.size();
        s.width = (s.width >> mip).max(1);
        s.height = (s.height >> mip).max(1);
        assert_eq!(data.len() as u64, bpp as u64 * s.width as u64 * s.height as u64 * s.depth_or_array_layers as u64);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t.tex,
                mip_level: mip,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bpp * s.width),
                rows_per_image: Some(s.height),
            },
            s,
        );
    }

    /// Liest Mip 0 einer 2D-Textur dicht gepackt zurück.
    pub fn read(&self, t: &Tex) -> Vec<u8> {
        let bpp = t.tex.format().block_copy_size(None).expect("unkomprimiertes Format");
        let s = t.tex.size();
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let row = (s.width * bpp).div_ceil(align) * align;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: row as u64 * s.height as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &t.tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            s,
        );
        self.queue.submit([enc.finish()]);
        buf.map_async(wgpu::MapMode::Read, .., |r| r.expect("Rücklesen"));
        self.wait();
        let data = buf.get_mapped_range(..).expect("gemappt");
        data.chunks_exact(row as usize).flat_map(|r| &r[..(s.width * bpp) as usize]).copied().collect()
    }
}

/// Textur mit Sicht auf alle Mips und je einer Sicht pro Mip.
pub struct Tex {
    pub tex: wgpu::Texture,
    pub all: wgpu::TextureView,
    pub mips: Vec<wgpu::TextureView>,
}

impl Tex {
    pub fn d2(gpu: &Gpu, label: &str, size: [u32; 2], format: wgpu::TextureFormat, mips: u32) -> Tex {
        Tex::new(gpu, label, [size[0], size[1], 1], wgpu::TextureDimension::D2, format, mips)
    }

    pub fn d3(gpu: &Gpu, label: &str, size: [u32; 3], format: wgpu::TextureFormat, mips: u32) -> Tex {
        Tex::new(gpu, label, size, wgpu::TextureDimension::D3, format, mips)
    }

    fn new(
        gpu: &Gpu,
        label: &str,
        size: [u32; 3],
        dimension: wgpu::TextureDimension,
        format: wgpu::TextureFormat,
        mips: u32,
    ) -> Tex {
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: size[2] },
            mip_level_count: mips,
            sample_count: 1,
            dimension,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let all = tex.create_view(&Default::default());
        let mips = (0..mips)
            .map(|m| {
                tex.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: m,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        Tex { tex, all, mips }
    }

    pub fn bytes(&self) -> u64 {
        let s = self.tex.size();
        let bpp = self.tex.format().block_copy_size(None).unwrap_or(4) as u64;
        (0..self.mips.len() as u32)
            .map(|m| {
                let d = if self.tex.dimension() == wgpu::TextureDimension::D3 { 1 } else { 0 };
                ((s.width >> m).max(1) as u64)
                    * ((s.height >> m).max(1) as u64)
                    * ((s.depth_or_array_layers >> (m * d)).max(1) as u64)
                    * bpp
            })
            .sum()
    }
}

/// Alles, was ein Shader über seinen Variablennamen binden kann.
#[derive(Default)]
pub struct Resources {
    pub tex: HashMap<String, Tex>,
    pub buf: HashMap<String, wgpu::Buffer>,
    pub samp: HashMap<String, wgpu::Sampler>,
}

impl Resources {
    pub fn bytes(&self) -> u64 {
        self.tex.values().map(Tex::bytes).sum::<u64>() + self.buf.values().map(|b| b.size()).sum::<u64>()
    }

    fn resolve<'a>(&'a self, name: &str) -> Option<wgpu::BindingResource<'a>> {
        if let Some(t) = self.tex.get(name) {
            return Some(wgpu::BindingResource::TextureView(&t.all));
        }
        // `out_x` schreibt Mip 0 von `x`.
        if let Some(t) = name.strip_prefix("out_").and_then(|n| self.tex.get(n)) {
            return Some(wgpu::BindingResource::TextureView(&t.mips[0]));
        }
        if let Some(b) = self.buf.get(name) {
            return Some(b.as_entire_binding());
        }
        self.samp.get(name).map(wgpu::BindingResource::Sampler)
    }
}

/// Ein Compute-Einstiegspunkt samt seiner benutzten Bindungen.
pub struct Pass {
    pub label: String,
    pipeline: wgpu::ComputePipeline,
    bindings: Vec<Binding>,
}

impl Pass {
    /// Alle Einstiegspunkte einer Datei.
    pub fn load(gpu: &Gpu, lib: &ShaderLib, file: &str) -> anyhow::Result<Vec<Pass>> {
        let checked = lib.load(file).and_then(|s| s.check()).with_context(|| format!("Shader {file}"))?;
        let desc = wgpu::ShaderModuleDescriptor {
            label: Some(file),
            source: wgpu::ShaderSource::Wgsl(checked.code.clone().into()),
        };
        let module = if gpu.checked_shaders {
            gpu.device.create_shader_module(desc)
        } else {
            // SAFETY: eigene Shader. Jede Schleife ist durch einen Zähler
            // begrenzt, Textur- und Pufferzugriffe klemmen ihre Indizes selbst.
            unsafe { gpu.device.create_shader_module_trusted(desc, wgpu::ShaderRuntimeChecks::unchecked()) }
        };
        Ok(checked
            .entries
            .into_iter()
            .map(|(name, bindings)| Pass {
                pipeline: gpu.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(&name),
                    layout: None,
                    module: &module,
                    entry_point: Some(&name),
                    compilation_options: Default::default(),
                    cache: None,
                }),
                label: name,
                bindings,
            })
            .collect())
    }

    /// Zeichnet einen Dispatch auf. `over` ersetzt einzelne Namen (z. B. eine
    /// bestimmte Mip-Stufe), alles andere kommt aus `res`.
    pub fn run(
        &self,
        gpu: &Gpu,
        enc: &mut wgpu::CommandEncoder,
        res: &Resources,
        over: &[(&str, wgpu::BindingResource<'_>)],
        groups: [u32; 3],
        timer: Option<&Timer>,
    ) {
        let entries: Vec<_> = self
            .bindings
            .iter()
            .map(|b| wgpu::BindGroupEntry {
                binding: b.index,
                resource: over
                    .iter()
                    .find(|(n, _)| *n == b.name)
                    .map(|(_, r)| r.clone())
                    .or_else(|| res.resolve(&b.name))
                    .unwrap_or_else(|| panic!("{}: keine Ressource `{}`", self.label, b.name)),
            })
            .collect();
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(&self.label),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(&self.label),
            timestamp_writes: timer.and_then(|t| t.slot(&self.label)),
        });
        cp.set_pipeline(&self.pipeline);
        cp.set_bind_group(0, &group, &[]);
        cp.dispatch_workgroups(groups[0], groups[1], groups[2]);
    }
}

const TIMER_SLOTS: u32 = 64;

/// GPU-Zeit je Compute-Pass über Timestamp-Queries.
pub struct Timer {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    names: RefCell<Vec<String>>,
    period: f64,
}

impl Timer {
    pub fn new(gpu: &Gpu) -> Option<Timer> {
        if !gpu.device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let size = TIMER_SLOTS as u64 * 16;
        let buf = |usage| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("timer"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Timer {
            set: gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("timer"),
                ty: wgpu::QueryType::Timestamp,
                count: TIMER_SLOTS * 2,
            }),
            resolve: buf(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            read: buf(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
            names: RefCell::default(),
            period: gpu.queue.get_timestamp_period() as f64,
        })
    }

    fn slot(&self, name: &str) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let mut names = self.names.borrow_mut();
        let k = names.len() as u32;
        if k >= TIMER_SLOTS {
            return None;
        }
        names.push(name.to_string());
        Some(wgpu::ComputePassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: Some(2 * k),
            end_of_pass_write_index: Some(2 * k + 1),
        })
    }

    pub fn finish(&self, enc: &mut wgpu::CommandEncoder) {
        let n = self.names.borrow().len() as u32 * 2;
        if n > 0 {
            enc.resolve_query_set(&self.set, 0..n, &self.resolve, 0);
            enc.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, n as u64 * 8);
        }
    }

    /// Wartet auf die GPU und liefert (Pass, Millisekunden).
    pub fn take(&self, gpu: &Gpu) -> Vec<(String, f64)> {
        let names = std::mem::take(&mut *self.names.borrow_mut());
        if names.is_empty() {
            return Vec::new();
        }
        let bytes = names.len() as u64 * 16;
        self.read.map_async(wgpu::MapMode::Read, 0..bytes, |r| r.expect("Zeitstempel"));
        gpu.wait();
        let ticks: Vec<u64> = bytemuck::pod_collect_to_vec(&self.read.get_mapped_range(0..bytes).expect("gemappt"));
        self.read.unmap();
        names
            .into_iter()
            .enumerate()
            .map(|(k, n)| (n, ticks[2 * k + 1].saturating_sub(ticks[2 * k]) as f64 * self.period * 1e-6))
            .collect()
    }
}
