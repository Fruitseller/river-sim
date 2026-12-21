//! Die Bildkette. Stufen und ihre Einhängepunkte stehen in `Passes::record`,
//! und nur dort. Ein neues Modul: Ordner `passes/<name>/` mit `SWITCHES`,
//! `new(&PassInit)` und `draw(&mut RenderPass, &FrameCtx)` (Stufen `geometry`,
//! `forward`: gemeinsamer Pass) bzw. `record(&mut CommandEncoder, &FrameCtx)`
//! (alle anderen: eigener Pass); dann hier je eine Zeile bei `mod`, `SWITCHES`,
//! im Struct, in `new` und in `record`. Anleitung: README § Ein Subsystem einhängen.

pub mod accumulate;
pub mod light;
pub mod terrain;
pub mod tonemap;
pub mod vegetation;
pub mod water;

use crate::fields::FieldStage;
use crate::frame::{FrameCtx, PassInit};
use crate::switches::Switch;

/// Schalter aller Pässe (Reihenfolge = Index in WGSL).
pub const SWITCHES: &[&[Switch]] = &[
    // geometry
    terrain::SWITCHES,
    vegetation::SWITCHES,
    // light
    light::SWITCHES,
    // forward
    water::SWITCHES,
    // post
    tonemap::SWITCHES,
];

pub struct Passes {
    pub fields: FieldStage,
    // geometry
    terrain: terrain::TerrainPass,
    pub vegetation: vegetation::VegetationPass,
    // light
    light: light::LightPass,
    // forward
    water: water::WaterPass,
    // post
    accumulate: accumulate::AccumulatePass,
    tonemap: tonemap::TonemapPass,
}

impl Passes {
    pub fn new(init: &PassInit) -> anyhow::Result<Passes> {
        // Zuerst das Wasser: Bett-Einschnitt, Bewuchs und Licht lesen dessen Felder.
        crate::fields::water::register(init)?;
        // Vor allen Lesern: trägt `crown` (liest das Licht), `veg_site`, `veg_ground`, `veg_shore` ein.
        let vegetation = vegetation::VegetationPass::new(init)?;
        Ok(Passes {
            // Vor den übrigen: trägt die abgeleiteten Felder ein, die die Pässe binden.
            fields: FieldStage::new(init)?,
            vegetation,
            terrain: terrain::TerrainPass::new(init)?,
            light: light::LightPass::new(init)?,
            water: water::WaterPass::new(init)?,
            accumulate: accumulate::AccumulatePass::new(init)?,
            tonemap: tonemap::TonemapPass::new(init)?,
        })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let debug = ctx.switches.on("debug_view");

        // fields: Weltfelder (Compute), nur bei neuem Stand.
        // Das Licht zuletzt: es liest das Kronenfeld der Vegetation.
        let height = self.fields.record(encoder, ctx);
        self.vegetation.prepare(encoder, ctx);
        self.fields.record_light(encoder, ctx, height);

        // geometry: EIN Pass in G-Buffer und Tiefe, alle opaken Flächen.
        {
            let mut pass = ctx.geometry(encoder);
            self.terrain.draw(&mut pass, ctx);
            self.vegetation.draw(&mut pass, ctx);
        }

        // Ufer- und Bettmaterial auf das gezeichnete Gelände.
        self.water.record_bed(encoder, ctx);

        // light: G-Buffer → HDR, samt Himmel und Luft: `scene_color` ist vollständig.
        self.light.record(encoder, ctx);

        // Kopien für Brechung: scene_color, scene_depth.
        ctx.targets.copy_color(encoder);
        ctx.targets.copy_depth(encoder);

        // forward: liest die Kopien, schreibt HDR und Tiefe. Das Wasser hat einen
        // eigenen Pass (zweites Ziel mit der Bewegung der Oberfläche); weitere
        // Forward-Flächen (Gischt) kommen danach in `ctx.forward(encoder)`.
        if !debug {
            self.water.record(encoder, ctx);
        }

        // air: Wolken, Nebelfetzen (Einhängepunkt); mischen in HDR, lesen die fertige Tiefe.

        // post: (Mittel für das Referenzbild →) HDR → Ausgabe.
        if ctx.accumulate {
            ctx.targets.copy_color(encoder);
            self.accumulate.record(encoder, ctx);
        }
        self.tonemap.record(encoder, ctx);
    }
}
