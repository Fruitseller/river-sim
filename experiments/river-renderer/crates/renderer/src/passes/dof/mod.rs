//! Tilt-Shift-Tiefenschärfe (Stufe `post`, nach dem TAAU): dünne Linse mit
//! gekippter Schärfeebene durch das Orbit-Ziel (`Renderer::focus`), s.
//! `shaders/passes/dof/lens.wgsl`. Bis `LIGHT` genügen acht Proben je Pixel im
//! Vollbild-Pass (`compose.wgsl`, `blur_light`). Darüber liefert dieser Pass Hinter- und
//! Vordergrund getrennt in halber Ausgabegröße, `compose.wgsl` legt sie übers Bild.

use std::cell::OnceCell;

use crate::frame::{FrameCtx, ImageCompute, PassInit, post_texture, storage_entry, tex_entry};
use crate::switches::Switch;
use crate::targets::{HDR_FORMAT, Targets};

pub const SWITCHES: &[Switch] = &[
    Switch { name: "dof", default: 0.0, doc: "Tilt-Shift-Tiefenschärfe (Faktor auf die Linsenöffnung), 0 aus" },
    Switch {
        name: "dof_far",
        default: 1.0,
        doc: "Tiefenschärfe: Anteil der Linsenöffnung in der Totalen (1 = Modell auf dem Tisch)",
    },
    Switch { name: "dof_tilt", default: 1.0, doc: "Schärfeebene: 0 parallel zum Bild, 1 senkrecht in der Welt" },
];

const TILE: u32 = 16;
/// Bis zu dieser Stärke (`dof`) bleiben die Radien bei zwei Pixeln, eigene Ebenen lohnen nicht.
const LIGHT: f32 = 0.25;

pub struct DofPass {
    prepare: ImageCompute,
    tiles: ImageCompute,
    gather: ImageCompute,
    device: wgpu::Device,
    /// Erst beim ersten Gebrauch angelegt (44 MB bei 3456×2104).
    planes: OnceCell<Planes>,
}

struct Planes {
    size: [u32; 2],
    half: wgpu::TextureView,
    tile_max: wgpu::TextureView,
    layers: [wgpu::TextureView; 2],
    /// Platzhalter für Bindungen, die ein Schritt nicht liest bzw. schreibt.
    unused: [wgpu::TextureView; 2],
}

impl Planes {
    fn new(device: &wgpu::Device, targets: &Targets) -> Planes {
        let size = targets.output.map(|v| v.div_ceil(2));
        let texture = |label, size| post_texture(device, label, size, 1).create_view(&Default::default());
        Planes {
            size,
            half: texture("dof half", size),
            tile_max: texture("dof tiles", size.map(|v| v.div_ceil(TILE))),
            layers: [texture("dof far", size), texture("dof near", size)],
            unused: [texture("dof unused 0", [1, 1]), texture("dof unused 1", [1, 1])],
        }
    }
}

impl DofPass {
    pub fn new(init: &PassInit) -> anyhow::Result<DofPass> {
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let types =
            [tex_entry(0, float), tex_entry(1, float), storage_entry(2, HDR_FORMAT), storage_entry(3, HDR_FORMAT)];
        let pass = |entry| ImageCompute::new(init, "post/dof", "passes/dof/dof.wgsl", entry, &types);
        Ok(DofPass {
            prepare: pass("cs_prepare")?,
            tiles: pass("cs_tiles")?,
            gather: pass("cs_gather")?,
            device: init.device.clone(),
            planes: OnceCell::new(),
        })
    }

    pub fn resize(&mut self) {
        self.planes = OnceCell::new();
    }

    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &FrameCtx,
        source: &wgpu::TextureView,
    ) -> Option<[&wgpu::TextureView; 2]> {
        if ctx.switches.get("dof") <= LIGHT || ctx.switches.on("debug_view") {
            return None;
        }
        let read = &ctx.targets.read_hdr;
        let Planes { size, half, tile_max, layers: [far, near], unused: [none, sink] } =
            self.planes.get_or_init(|| Planes::new(&self.device, ctx.targets));
        self.prepare.run(encoder, ctx, read, &[source, none, half, sink], *size);
        self.tiles.run(encoder, ctx, read, &[half, none, tile_max, sink], size.map(|v| v.div_ceil(TILE)));
        self.gather.run(encoder, ctx, read, &[half, tile_max, far, near], *size);
        Some([far, near])
    }
}
