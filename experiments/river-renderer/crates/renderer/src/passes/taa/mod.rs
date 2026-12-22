//! Zeitliche Kantenglättung mit Hochskalierung (Stufe `post`, zuerst): sammelt
//! gejitterte Bilder interner Auflösung in einem Verlauf in AUSGABEGRÖSSE.
//! Verfahren und Regeln stehen in `shaders/passes/taa/taa.wgsl`.
//!
//! Vertrag mit den anderen Pässen:
//! - Bewegte Geometrie setzt `world_prev` (`gb_motion`).
//! - Das Wasser liefert Bewegung samt Strömung und Reaktivität selbst
//!   (`WaterPass::surface_out`). Andere Forward-Flächen erkennt das TAA daran,
//!   dass sie vor der opaken Tiefe liegen; ihre Bewegung folgt aus Tiefe und Kamera.
//! - `HDR.a` ist die zeitliche Verlässlichkeit: 1 ruhig, 0 reaktiv (Glitzern,
//!   Gischt, ziehende Wolken); reaktive Pixel vergessen schneller.

use crate::memory::Tracked;
use std::cell::{Cell, RefCell};

use crate::frame::{FrameCtx, ImageCompute, PassInit, post_texture, storage_entry, tex_entry};
use crate::switches::{Switch, Switches};
use crate::targets::{DEPTH_FORMAT, HDR_FORMAT, Targets};

pub const SWITCHES: &[Switch] = &[
    Switch { name: "taa", default: 1.0, doc: "zeitliche Glättung und Hochskalierung (TAAU)" },
    Switch { name: "taa_frames", default: 24.0, doc: "TAAU: Gedächtnis in Bildern (Standbild)" },
    Switch { name: "taa_clip", default: 1.0, doc: "TAAU: Faktor auf die Weite der Farbklemmung, 0 = keine" },
    Switch {
        name: "taa_swap",
        default: 1.0,
        doc: "neuer Weltstand: 1 = das Bild blendet über den Verlauf hinein, 0 = geänderte Stellen sofort neu",
    },
];

/// Läuft das TAA in diesem Bild? Referenzbild und Prüfansichten bleiben ungefiltert.
pub fn active(switches: &Switches, accumulate: bool) -> bool {
    switches.on("taa") && !accumulate && !switches.on("debug_view")
}

/// Bindung von `WaterPass::surface_out` für `motion.wgsl`.
pub fn water_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    tex_entry(binding, wgpu::TextureSampleType::Float { filterable: true })
}

pub struct TaaPass {
    device: wgpu::Device,
    resolve: ImageCompute,
    sized: Sized,
    latest: Cell<usize>,
}

#[derive(Clone)]
struct Sized {
    /// Verlauf im Wechsel: RGB linear, A gesammeltes Probengewicht.
    history: [wgpu::TextureView; 2],
    /// In interner Auflösung; nach einem Wechsel einmal noch in der alten.
    prev_depth: RefCell<wgpu::TextureView>,
}

fn depth_copy(device: &wgpu::Device, size: wgpu::Extent3d) -> wgpu::TextureView {
    let texture = device.texture(&wgpu::TextureDescriptor {
        label: Some("taa prev depth"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    texture.create_view(&Default::default())
}

impl Sized {
    fn new(device: &wgpu::Device, targets: &Targets) -> Sized {
        Sized {
            history: ["taa history 0", "taa history 1"]
                .map(|l| post_texture(device, l, targets.output, 1).create_view(&Default::default())),
            prev_depth: RefCell::new(depth_copy(device, targets.depth.texture().size())),
        }
    }
}

impl TaaPass {
    pub fn new(init: &PassInit) -> anyhow::Result<TaaPass> {
        let resolve = ImageCompute::new(
            init,
            "post/taa",
            "passes/taa/taa.wgsl",
            "cs_main",
            &[
                tex_entry(0, wgpu::TextureSampleType::Float { filterable: true }),
                tex_entry(1, wgpu::TextureSampleType::Depth),
                tex_entry(2, wgpu::TextureSampleType::Depth),
                storage_entry(3, HDR_FORMAT),
                water_entry(4),
            ],
        )?;
        Ok(TaaPass {
            device: init.device.clone(),
            resolve,
            sized: Sized::new(init.device, init.targets),
            latest: Cell::new(0),
        })
    }

    pub fn resize(&mut self, device: &wgpu::Device, targets: &Targets) {
        self.sized = Sized::new(device, targets);
    }

    /// Verlauf und Tiefe eines anderen Renderers gleicher Ausgabegröße.
    pub fn continue_from(&mut self, old: &TaaPass) {
        self.sized = old.sized.clone();
        self.latest = old.latest.clone();
    }

    /// Das aufgelöste Bild in Ausgabegröße, `None` ohne TAA.
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &FrameCtx,
        water: &wgpu::TextureView,
    ) -> Option<&wgpu::TextureView> {
        if !active(ctx.switches, ctx.accumulate) {
            return None;
        }
        let t = ctx.targets;
        let (from, to) = (self.latest.get(), 1 - self.latest.get());
        let Sized { history, prev_depth } = &self.sized;
        let before = prev_depth.borrow().clone();
        let views = [&history[from], &before, &t.scene_depth, &history[to], water];
        self.resolve.run(encoder, ctx, &t.read_hdr, &views, t.output);
        let depth = t.depth.texture();
        if before.texture().size() != depth.size() {
            prev_depth.replace(depth_copy(&self.device, depth.size()));
        }
        encoder.copy_texture_to_texture(
            depth.as_image_copy(),
            prev_depth.borrow().texture().as_image_copy(),
            depth.size(),
        );
        self.latest.set(to);
        Some(&history[to])
    }
}
