//! Bewegung des fertigen Bilds als Textur (Stufe `post`, vor dem TAAU), für die Zwischenbilder von
//! MetalFX (`crate::metalfx`), die unsere Shader nicht einbinden können. Shader, Pipeline und Textur
//! entstehen erst mit dem Schalter dafür.

use std::cell::RefCell;

use crate::Gpu;
use crate::frame::{FrameCtx, ImageCompute, Layouts, PassInit, storage_entry, tex_entry};
use crate::memory::Tracked;
use crate::passes::taa::water_entry;
use crate::shader::ShaderLib;
use crate::switches::{Switch, Switches};
use crate::targets::MOTION_FORMAT;

pub const SWITCHES: &[Switch] = &[Switch {
    name: "between",
    default: 0.0,
    doc: "Versuch, nur im Spiel: gerechnete Zwischenbilder (1 an, 2 auch über einen neuen Weltstand, 3 nie über MetalFX, \
          4 erzwingt 40 echte und 120 gezeigte, ebenfalls ohne MetalFX)",
}];

pub fn wanted(switches: &Switches) -> bool {
    switches.on("between")
}

fn texture(device: &wgpu::Device, size: wgpu::Extent3d) -> wgpu::Texture {
    device.texture(&wgpu::TextureDescriptor {
        label: Some("moving motion"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: MOTION_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

pub struct MovingPass {
    device: wgpu::Device,
    /// Nur auf macOS: Anderswo gibt es keinen Abnehmer.
    write: Option<ImageCompute>,
    /// `write` ist gebaut oder nicht zu haben.
    tried: bool,
    latest: RefCell<Option<wgpu::Texture>>,
}

impl MovingPass {
    pub fn new(init: &PassInit) -> anyhow::Result<MovingPass> {
        let (tried, mut write) = (wanted(init.switches), None);
        if tried {
            write = build(init.device, init.shaders, init.layouts)?;
        }
        Ok(MovingPass { device: init.device.clone(), write, tried, latest: RefCell::new(None) })
    }

    /// Vor jedem Bild: holt nach, was fehlt, wenn der Schalter erst nach dem Bau anging.
    pub fn prepare(&mut self, gpu: &Gpu, shaders: &ShaderLib, layouts: &Layouts, switches: &Switches) {
        if self.tried || !wanted(switches) {
            return;
        }
        self.tried = true;
        let programs = gpu.programs.enter();
        match gpu.validated(|| build(&gpu.device, shaders, layouts)) {
            Ok(write) => {
                programs.keep();
                self.write = write;
            }
            Err(e) => crate::gpu::note_error(format!("Bewegung für MetalFX: {e:#}")),
        }
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, water: &wgpu::TextureView) {
        let mut latest = self.latest.borrow_mut();
        let on = wanted(ctx.switches) && !ctx.accumulate && !ctx.switches.on("debug_view");
        let Some(write) = self.write.as_ref().filter(|_| on) else {
            *latest = None;
            return;
        };
        let size = ctx.targets.depth.texture().size();
        let motion = match latest.take() {
            Some(m) if m.size() == size => latest.insert(m),
            _ => latest.insert(texture(&self.device, size)),
        };
        let views = [&ctx.targets.scene_depth, water, &motion.create_view(&Default::default())];
        write.run(encoder, ctx, &ctx.targets.read_hdr, &views, ctx.targets.size);
    }

    /// Bewegung im zuletzt aufgezeichneten Bild, interne Auflösung: uv jetzt − uv im Vorbild, ohne
    /// Jitter. `None`, wenn niemand sie braucht.
    pub fn latest(&self) -> Option<wgpu::Texture> {
        self.latest.borrow().clone()
    }
}

fn build(device: &wgpu::Device, shaders: &ShaderLib, layouts: &Layouts) -> anyhow::Result<Option<ImageCompute>> {
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }
    let types = [tex_entry(0, wgpu::TextureSampleType::Depth), water_entry(1), storage_entry(2, MOTION_FORMAT)];
    ImageCompute::build(device, shaders, layouts, "post/moving", "passes/moving/moving.wgsl", "cs_main", &types)
        .map(Some)
}
