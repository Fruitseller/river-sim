//! Letzter HDR-Schritt der Stufe `post`: EIN Vollbild-Pass in Ausgabegröße, der
//! das (aufgelöste oder interne) Bild schärft, die Unschärfe-Ebenen darüber
//! legt und Bloom einmischt → `Targets::post`, das nur noch das Tonemapping liest.

use crate::frame::{FrameCtx, ImageCompute, PassInit, post_texture, storage_entry, tex_entry};
use crate::switches::Switch;
use crate::targets::HDR_FORMAT;

pub const SWITCHES: &[Switch] = &[Switch { name: "sharpen", default: 0.4, doc: "Schärfung nach dem TAAU (0…1)" }];

/// Benannte Optik (`rr … --look name`): Tiefenschärfe, Bloom und Schärfung zusammen,
/// Schaltersätze über den Vorgaben, einzelne `--set` gelten danach.
pub const LOOKS: &[(&str, &[(&str, f32)])] = &[
    // Zum Beurteilen von Details und für Flimmer-Vergleiche.
    ("klar", &[("dof", 0.0), ("bloom", 0.02), ("sharpen", 0.4)]),
    // Leichte Tiefe, Glanz auf Wasser und Schnee; hält jedes Detail lesbar. Rund 1 Pixel
    // Zerstreuungsradius vorn und hinten in jedem Kameraabstand (3456 breit): mit
    // voller Öffnung (`dof_far` 1) wurden in der Totalen die Gipfel weich.
    ("natur", &[("dof", 0.2), ("dof_far", 0.3), ("bloom", 0.05), ("sharpen", 0.4)]),
    // Modell auf dem Tisch: scharfes Querband durch das Ziel.
    ("diorama", &[("dof", 1.0), ("dof_far", 1.0), ("bloom", 0.06), ("sharpen", 0.5)]),
];

pub struct ComposePass {
    /// Ohne TAA: nur auf Ausgabegröße ziehen.
    plain: ImageCompute,
    /// Nach dem TAA: mit Schärfung.
    resolved: ImageCompute,
    black: wgpu::TextureView,
}

pub struct Inputs<'a> {
    /// Verlauf des TAA (Ausgabegröße) oder HDR (intern).
    pub source: &'a wgpu::TextureView,
    /// `source` kommt vom TAA (wird geschärft).
    pub resolved: bool,
    /// Tiefenschärfe: Hintergrund, Vordergrund.
    pub blur: Option<[&'a wgpu::TextureView; 2]>,
    pub bloom: Option<&'a wgpu::TextureView>,
}

impl ComposePass {
    pub fn new(init: &PassInit) -> anyhow::Result<ComposePass> {
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let types = [
            tex_entry(0, float),
            tex_entry(1, float),
            tex_entry(2, float),
            tex_entry(3, float),
            storage_entry(4, HDR_FORMAT),
        ];
        let pass = |entry| ImageCompute::new(init, "post/compose", "passes/compose/compose.wgsl", entry, &types);
        Ok(ComposePass {
            plain: pass("cs_plain")?,
            resolved: pass("cs_resolved")?,
            black: post_texture(init.device, "black", [1, 1], 1).create_view(&Default::default()),
        })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, input: Inputs) {
        let [far, near] = input.blur.unwrap_or([&self.black, &self.black]);
        let views = [input.source, far, near, input.bloom.unwrap_or(&self.black), &ctx.targets.post];
        let pass = if input.resolved { &self.resolved } else { &self.plain };
        pass.run(encoder, ctx, &ctx.targets.read_hdr, &views, ctx.targets.output);
    }
}
