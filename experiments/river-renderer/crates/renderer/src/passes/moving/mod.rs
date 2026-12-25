//! Bewegung und Reaktivität des fertigen Bilds als zwei Texturen (Stufe `post`, vor dem TAAU), für
//! die, die unsere Shader nicht einbinden können: MetalFX (`crate::metalfx`). Shader, Pipeline und Texturen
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
    doc: "experimentell, nur im Spiel: gerechnete Zwischenbilder, wenn die Grafikkarte Luft hat. Im Fenster ab Werk 1, \
          0 = aus (zum Vergleichen: 2 über MetalFX und auch über einen neuen Weltstand, 3 erzwingt 40 echte und 120 gezeigte)",
}];

const REACTIVE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

pub fn wanted(switches: &Switches) -> bool {
    switches.on("between")
}

/// Beide in interner Auflösung. Bewegung: uv jetzt − uv im Vorbild, ohne Jitter.
#[derive(Clone)]
pub struct Moving {
    pub motion: wgpu::Texture,
    /// 1 = Verlauf hier nicht benutzen.
    pub reactive: wgpu::Texture,
}

impl Moving {
    fn new(device: &wgpu::Device, size: wgpu::Extent3d) -> Moving {
        let texture = |label, format| {
            device.texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        Moving {
            motion: texture("moving motion", MOTION_FORMAT),
            reactive: texture("moving reactive", REACTIVE_FORMAT),
        }
    }
}

pub struct MovingPass {
    device: wgpu::Device,
    /// Nur auf macOS: Anderswo gibt es keinen Abnehmer, und nicht jede GPU schreibt R8Unorm.
    write: Option<ImageCompute>,
    /// `write` ist gebaut oder nicht zu haben.
    tried: bool,
    latest: RefCell<Option<Moving>>,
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
        let m = match latest.take() {
            Some(m) if m.motion.size() == size => latest.insert(m),
            _ => latest.insert(Moving::new(&self.device, size)),
        };
        let [motion, reactive] = [&m.motion, &m.reactive].map(|t| t.create_view(&Default::default()));
        let views = [&ctx.targets.scene_depth, water, &motion, &reactive];
        write.run(encoder, ctx, &ctx.targets.read_hdr, &views, ctx.targets.size);
    }

    /// Zum zuletzt aufgezeichneten Bild, `None`, wenn niemand sie braucht.
    pub fn latest(&self) -> Option<Moving> {
        self.latest.borrow().clone()
    }
}

fn build(device: &wgpu::Device, shaders: &ShaderLib, layouts: &Layouts) -> anyhow::Result<Option<ImageCompute>> {
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }
    let types = [
        tex_entry(0, wgpu::TextureSampleType::Depth),
        water_entry(1),
        storage_entry(2, MOTION_FORMAT),
        storage_entry(3, REACTIVE_FORMAT),
    ];
    ImageCompute::build(device, shaders, layouts, "post/moving", "passes/moving/moving.wgsl", "cs_main", &types)
        .map(Some)
}
