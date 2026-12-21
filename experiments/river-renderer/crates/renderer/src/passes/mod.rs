//! Alle Pässe in fester Reihenfolge. Ein neuer Pass: Modul unter
//! `passes/<name>/` mit `SWITCHES`, `new(&PassInit)` und
//! `record(&mut CommandEncoder, &FrameCtx)`, WGSL unter
//! `shaders/passes/<name>/`; dann hier ein Feld, eine Zeile in `new`, eine in
//! `record` und seine Schalter in `SWITCHES`.

pub mod lighting;
pub mod rivers;
pub mod sea;
pub mod sky;
pub mod terrain;
pub mod tonemap;

use crate::frame::{FrameCtx, PassInit};
use crate::switches::Switch;

/// Schalter aller Pässe (Reihenfolge = Index in WGSL).
pub const SWITCHES: &[&[Switch]] =
    &[terrain::SWITCHES, rivers::SWITCHES, sea::SWITCHES, lighting::SWITCHES, sky::SWITCHES, tonemap::SWITCHES];

pub struct Passes {
    terrain: terrain::TerrainPass,
    rivers: rivers::RiversPass,
    sea: sea::SeaPass,
    lighting: lighting::LightingPass,
    sky: sky::SkyPass,
    tonemap: tonemap::TonemapPass,
}

impl Passes {
    pub fn new(init: &PassInit) -> anyhow::Result<Passes> {
        Ok(Passes {
            terrain: terrain::TerrainPass::new(init)?,
            rivers: rivers::RiversPass::new(init)?,
            sea: sea::SeaPass::new(init)?,
            lighting: lighting::LightingPass::new(init)?,
            sky: sky::SkyPass::new(init)?,
            tonemap: tonemap::TonemapPass::new(init)?,
        })
    }

    /// Die Bildfolge: Sichtbarkeit (G-Buffer) → Licht → Himmel → Tonemap.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        ctx.gbuffer.clear(encoder);
        self.terrain.record(encoder, ctx);
        self.rivers.record(encoder, ctx);
        self.sea.record(encoder, ctx);
        self.lighting.record(encoder, ctx);
        self.sky.record(encoder, ctx);
        self.tonemap.record(encoder, ctx);
    }
}
