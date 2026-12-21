//! Die Bildkette. Stufen und ihre Einhängepunkte stehen in `Passes::record`,
//! und nur dort. Ein neues Modul: Ordner `passes/<name>/` mit `SWITCHES`,
//! `new(&PassInit)` und `draw(&mut RenderPass, &FrameCtx)` (Stufen `geometry`,
//! `forward`: gemeinsamer Pass) bzw. `record(&mut CommandEncoder, &FrameCtx)`
//! (alle anderen: eigener Pass); dann hier je eine Zeile bei `mod`, `SWITCHES`,
//! im Struct, in `new` und in `record`. Anleitung: README § Ein Subsystem einhängen.

pub mod accumulate;
pub mod light;
pub mod rivers;
pub mod sea;
pub mod sky;
pub mod terrain;
pub mod tonemap;
pub mod vegetation;

use crate::fields::FieldStage;
use crate::frame::{FrameCtx, PassInit};
use crate::switches::Switch;

/// Schalter aller Pässe (Reihenfolge = Index in WGSL).
pub const SWITCHES: &[&[Switch]] = &[
    // geometry
    terrain::SWITCHES,
    rivers::SWITCHES,
    vegetation::SWITCHES,
    // light
    light::SWITCHES,
    // forward
    sea::SWITCHES,
    // air
    sky::SWITCHES,
    // post
    tonemap::SWITCHES,
];

pub struct Passes {
    pub fields: FieldStage,
    // geometry
    terrain: terrain::TerrainPass,
    rivers: rivers::RiversPass,
    pub vegetation: vegetation::VegetationPass,
    // light
    light: light::LightPass,
    // forward
    sea: sea::SeaPass,
    // air
    sky: sky::SkyPass,
    // post
    accumulate: accumulate::AccumulatePass,
    tonemap: tonemap::TonemapPass,
}

impl Passes {
    pub fn new(init: &PassInit) -> anyhow::Result<Passes> {
        Ok(Passes {
            // Zuerst: trägt die abgeleiteten Felder ein, die die Pässe binden.
            fields: FieldStage::new(init)?,
            // Vor allen Lesern: trägt `crown`, `veg_site`, `veg_ground`, `veg_shore` ein.
            vegetation: vegetation::VegetationPass::new(init)?,
            terrain: terrain::TerrainPass::new(init)?,
            rivers: rivers::RiversPass::new(init)?,
            light: light::LightPass::new(init)?,
            sea: sea::SeaPass::new(init)?,
            sky: sky::SkyPass::new(init)?,
            accumulate: accumulate::AccumulatePass::new(init)?,
            tonemap: tonemap::TonemapPass::new(init)?,
        })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let debug = ctx.switches.on("debug_view");

        // fields: Weltfelder (Compute), nur bei neuem Stand.
        self.fields.record(encoder, ctx);
        self.vegetation.prepare(encoder, ctx);

        // geometry: EIN Pass in G-Buffer und Tiefe, alle opaken Flächen.
        {
            let mut pass = ctx.geometry(encoder);
            self.terrain.draw(&mut pass, ctx);
            self.rivers.draw(&mut pass, ctx);
            self.vegetation.draw(&mut pass, ctx);
        }

        // light: G-Buffer → HDR.
        self.light.record(encoder, ctx);
        self.vegetation.shade(encoder, ctx);

        // Kopien für Brechung: scene_color, scene_depth.
        ctx.targets.copy_color(encoder);
        ctx.targets.copy_depth(encoder);

        // forward: EIN Pass, liest die Kopien, schreibt HDR und Tiefe.
        if !debug {
            let mut pass = ctx.forward(encoder);
            self.sea.draw(&mut pass, ctx);
        }

        // air: Himmel, Luft; mischen in HDR, lesen die fertige Tiefe.
        self.sky.record(encoder, ctx);

        // post: (Mittel für das Referenzbild →) HDR → Ausgabe.
        if ctx.accumulate {
            ctx.targets.copy_color(encoder);
            self.accumulate.record(encoder, ctx);
        }
        self.tonemap.record(encoder, ctx);
    }
}
