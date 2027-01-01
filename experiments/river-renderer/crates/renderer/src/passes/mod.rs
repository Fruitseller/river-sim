//! Die Bildkette. Stufen und ihre Einhängepunkte stehen in `Passes::record`,
//! und nur dort. Ein neues Modul: Ordner `passes/<name>/` mit `SWITCHES`,
//! `new(&PassInit)` und `draw(&mut RenderPass, &FrameCtx)` (Stufen `geometry`,
//! `forward`: gemeinsamer Pass) bzw. `record(&mut CommandEncoder, &FrameCtx)`
//! (alle anderen: eigener Pass); dann hier je eine Zeile bei `mod`, `SWITCHES`,
//! im Struct, in `new` und in `record`. Anleitung: README § Ein Subsystem einhängen.

pub mod accumulate;
pub mod bloom;
pub mod boulders;
pub mod clouds;
pub mod compose;
pub mod life;
pub mod light;
pub mod moving;
pub mod probe;
pub mod stress;
pub mod taa;
pub mod terrain;
pub mod tonemap;
pub mod vegetation;
pub mod water;

use std::cell::Cell;

use crate::fields::FieldStage;
use crate::fields::past_water::PastWater;
use crate::fields::rest::Rest;
use crate::fields::synth::{Prepared, Synth};
use crate::frame::{FrameCtx, PassInit};
use crate::fresh::{self, Fresh};
use crate::switches::Switch;
use crate::targets::Targets;

/// Schalter aller Pässe (Reihenfolge = Index in WGSL).
pub const SWITCHES: &[&[Switch]] = &[
    // geometry
    terrain::SWITCHES,
    boulders::SWITCHES,
    vegetation::SWITCHES,
    stress::SWITCHES,
    // light
    light::SWITCHES,
    // forward
    water::SWITCHES,
    life::SWITCHES,
    // air
    clouds::SWITCHES,
    // post
    moving::SWITCHES,
    taa::SWITCHES,
    bloom::SWITCHES,
    compose::SWITCHES,
    tonemap::SWITCHES,
];

/// So beginnt der erste Pass hinter der Stelle, an der `Renderer::halves` ein Bild teilt: die Strömung (`water_sim`),
/// ohne sie das Wasser selbst.
pub const SECOND_HALF: [&str; 2] = ["water/", "forward"];

pub struct Passes {
    pub fields: FieldStage,
    // geometry
    terrain: terrain::TerrainPass,
    boulders: boulders::BoulderPass,
    pub vegetation: vegetation::VegetationPass,
    stress: stress::StressPass,
    // light
    light: light::LightPass,
    // forward
    pub water: water::WaterPass,
    life: life::LifePass,
    // air
    clouds: clouds::CloudPass,
    // post
    accumulate: accumulate::AccumulatePass,
    pub moving: moving::MovingPass,
    taa: taa::TaaPass,
    bloom: bloom::BloomPass,
    tonemap: tonemap::TonemapPass,
    /// Nicht in der Kette, s. `Renderer::probe`.
    probe: probe::ProbePass,
    rest: Rest,
    past_water: PastWater,
    /// Wie weit `advance` ist.
    ahead: Cell<Ahead>,
    /// Dauer der Abschnitte von `new` (ms), für die Übernahme neuer Stände im Spiel.
    pub build: Vec<(&'static str, f64)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Ahead {
    Fields,
    Plants,
    /// Ab diesem Byte von `Passes::fresh`.
    Memory(u64),
    Sun,
    Done,
}

impl Passes {
    pub fn new(init: &PassInit) -> anyhow::Result<Passes> {
        let mut build = Vec::new();
        let mut since = std::time::Instant::now();
        let mut lap = |name| build.push((name, std::mem::replace(&mut since, std::time::Instant::now()).elapsed()));
        let (scene, min_discharge) = (init.scene, scene::channel::Params::default().min_discharge);
        // Zuerst das Wasser: Synthese, Bewuchs und Licht lesen dessen Felder.
        let (prepared, water) = std::thread::scope(|scope| {
            // Rechnet auf einem Kern und liest nur die Szene, muss also nicht auf die Felder warten.
            let prepared = scope.spawn(|| scene::seated(|| Prepared::new(scene, min_discharge)));
            let water = crate::fields::water::compute(init);
            lap("Gerinne");
            // Auch nach einem Fehler abholen: Eine Panik des Fadens machte `scope` sonst zu seiner eigenen.
            (prepared.join(), water)
        });
        let water = water?;
        let prepared = prepared.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
        let synth = Synth::new(init, prepared)?;
        if let Some(turns) = &init.turns {
            synth.compute(init, turns)?;
        }
        lap("Synthese");
        // Erst jetzt: Die Zwischenstufen der Synthese sind frei.
        if let Some(water) = water {
            crate::fields::water::register(init, water);
        }
        crate::fields::aue::register(init)?;
        lap("Aue");
        crate::fields::wind::register(init)?;
        crate::fields::lift::register(init);
        crate::fields::rest::register(init)?;
        crate::fields::live::register(init);
        crate::fields::past_water::register(init)?;
        lap("Wind");
        let ground = crate::fields::Ground::new(init, synth)?;
        let rest = Rest::new(init)?;
        let past_water = PastWater::new(init)?;
        lap("Boden");
        // Vor dem Licht: trägt `crown` (liest das Licht), `veg_site`, `veg_ground`, `veg_shore` ein.
        let vegetation = vegetation::VegetationPass::new(init)?;
        // Vor den übrigen: trägt die abgeleiteten Felder ein, die die Pässe binden.
        lap("Bewuchs");
        let fields = FieldStage::new(init, ground)?;
        lap("Licht");
        let mut passes = Passes {
            terrain: terrain::TerrainPass::new(init, fields.relief(), &fields.drawn())?,
            boulders: boulders::BoulderPass::new(init, fields.relief())?,
            fields,
            vegetation,
            stress: stress::StressPass::new(init)?,
            light: light::LightPass::new(init)?,
            water: water::WaterPass::new(init)?,
            life: life::LifePass::new(init)?,
            clouds: clouds::CloudPass::new(init)?,
            accumulate: accumulate::AccumulatePass::new(init)?,
            moving: moving::MovingPass::new(init)?,
            taa: taa::TaaPass::new(init)?,
            bloom: bloom::BloomPass::new(init)?,
            tonemap: tonemap::TonemapPass::new(init)?,
            probe: probe::ProbePass::new(init)?,
            rest,
            past_water,
            ahead: Cell::new(Ahead::Fields),
            build: Vec::new(),
        };
        lap("Bildkette");
        passes.build = build.into_iter().map(|(name, t)| (name, t.as_secs_f64() * 1e3)).collect();
        Ok(passes)
    }

    /// Weltfelder eines noch nicht gezeigten Stands bis auf das Licht, eine Scheibe je Aufruf (`Renderer::advance`).
    /// Reihenfolge wie in `record`: wer liest, kommt nach dem, der schreibt. `true`: fertig.
    pub fn advance(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, ms: f32) -> bool {
        // Das Licht fehlt hier: Es erbt den Stand des Vorgängers und zieht nach dem Tausch nach.
        // Nur die Schattenhöhen rechnet die letzte Scheibe schon (2,5 ms), sie gehören jedem Stand
        // selbst.
        let next = match self.ahead.get() {
            Ahead::Fields if self.fields.advance(encoder, ctx, ms) => Ahead::Plants,
            Ahead::Plants if self.vegetation.advance(encoder, ctx) => Ahead::Memory(0),
            Ahead::Memory(from) => {
                let list = self.fresh(ctx.switches.on("water_sim"));
                fresh::clear(encoder, &list, from, ms).map_or(Ahead::Sun, Ahead::Memory)
            }
            Ahead::Sun => {
                self.fields.light().advance_sun(encoder, ctx);
                Ahead::Done
            }
            stage => stage,
        };
        self.ahead.set(next);
        next == Ahead::Done
    }

    /// Großer Speicher, den erst das erste Bild beschriebe. Texturen zuerst, nur Puffer lassen sich teilen. Die
    /// Zellen der Strömung braucht es nur mit ihr (`sim`), im Zeitraffer also nicht. Sie stehen hinten: Geht
    /// `sim` zwischen zwei Scheiben an oder aus, stimmt der Rest der Liste noch.
    pub fn fresh(&self, sim: bool) -> Vec<Fresh> {
        let cells = if sim { self.water.fresh_cells() } else { Vec::new() };
        [self.water.fresh(), self.vegetation.fresh(), self.boulders.fresh(), cells].concat()
    }

    /// Kann der Stand mit der Form dessen beginnen, der aus `base` gerechnet ist?
    pub fn can_glide(&self, base: &std::sync::Arc<Vec<f32>>) -> bool {
        self.rest.follows(base)
    }

    /// Der nächste Stand löst `old` ab, Gelände. Nur mit `can_glide`: Wie weit beide Bezugshöhen
    /// auseinander liegen, steht seit dem Bau auf der GPU.
    pub fn glide_from(&mut self, old: &Passes) {
        self.terrain.glide_from(self.fields.relief(), &self.fields.drawn(), old.fields.drawn());
        self.fields.light().glide_from();
    }

    /// Der Übergang vom vorigen Stand ist zu Ende: gibt ab, was nur er noch hielt.
    pub fn release_then(&mut self, old: &mut Vec<wgpu::BindGroup>) {
        self.fields.release_then(old);
        self.vegetation.release_then(old);
        self.terrain.release_then(old);
        self.water.release_then(old);
    }

    /// Übernimmt, was über Bilder hinweg sammelt, s. `Renderer::continue_from`.
    pub fn continue_from(&mut self, old: &Passes) {
        self.taa.continue_from(&old.taa);
        self.clouds.continue_from(&old.clouds);
        self.fields.light().continue_from(old.fields.light());
    }

    /// Neue Auflösung: nur Module mit eigenen bildgroßen Texturen legen diese
    /// neu an, Pipelines und Weltfelder bleiben. Wer solche Texturen hält,
    /// bekommt hier eine Zeile. `keep`: Nur die interne Auflösung ist anders, gesammelte
    /// Verläufe bleiben, und was an der Ausgabegröße hängt, passt noch.
    pub fn resize(&mut self, device: &wgpu::Device, targets: &Targets, keep: bool) {
        self.fields.resize(device, targets);
        self.water.resize(device, targets);
        self.clouds.resize(device, targets, keep);
        if keep {
            return;
        }
        self.accumulate.resize();
        self.taa.resize(device, targets);
        self.bloom.resize(device, targets);
        self.tonemap.resize(device, targets);
    }

    /// Prüfwerte des zuletzt gerenderten Bilds, s. `probe`.
    pub fn probe(&self, gpu: &crate::Gpu, frame: &wgpu::BindGroup, targets: &Targets) -> Vec<[f32; 4]> {
        self.probe.read(
            gpu,
            [frame, self.fields.surface(), self.fields.light().group()],
            self.water.surface_out(),
            targets,
        )
    }

    /// `halfway` kommt nach dem Licht, vor dem Wasser: Hier darf der Encoder wechseln.
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &FrameCtx,
        halfway: impl FnOnce(&mut wgpu::CommandEncoder),
    ) {
        let debug = ctx.switches.on("debug_view");

        // fields: Weltfelder (Compute), nur bei neuem Stand.
        // Das Licht zuletzt: es liest das Kronenfeld der Vegetation.
        let height = self.fields.record(encoder, ctx);
        self.rest.record(encoder, ctx);
        self.past_water.record(encoder, ctx);
        if self.fields.relief().grown() {
            self.terrain.rebind(self.fields.relief(), &self.fields.drawn());
        }
        ctx.trace.stage("Felder");
        // Vorgerechnet: Höhe und Bewuchs stehen, nur das Licht hat sie noch nicht gesehen.
        let ahead = ctx.world_dirty && self.ahead.replace(Ahead::Fields) == Ahead::Done;
        let quiet = FrameCtx { world_dirty: false, ..*ctx };
        let world = if ahead { &quiet } else { ctx };
        self.vegetation.prepare(encoder, world, height && !ahead);
        self.boulders.prepare(encoder, ctx);
        ctx.trace.stage("Bewuchs");
        self.fields.record_light(encoder, world, height, &self.vegetation);
        ctx.trace.stage("Lichtfelder");

        // geometry: EIN Pass in G-Buffer und Tiefe, alle opaken Flächen; der Bewuchs auf Wunsch
        // in eigenen dahinter (`veg_passes`).
        let parts = ctx.switches.get("veg_passes") as usize;
        {
            let mut pass = ctx.geometry(encoder);
            self.terrain.draw(&mut pass, ctx);
            self.boulders.draw(&mut pass, ctx);
            if parts == 0 {
                self.vegetation.draw(&mut pass, ctx, (0, 1));
            }
            self.stress.draw(&mut pass, ctx);
        }
        for part in 0..parts {
            self.vegetation.draw(&mut ctx.more_geometry(encoder), ctx, (part, parts));
        }
        ctx.trace.stage("Geometrie");

        // Ufer- und Bettmaterial auf das gezeichnete Gelände.
        self.water.record_bed(encoder, ctx);

        // light: G-Buffer → HDR, samt Himmel und Luft: `scene_color` ist vollständig.
        self.light.record(encoder, ctx);
        self.stress.record_noise(encoder, ctx);

        // Kopien für Brechung: scene_color, scene_depth.
        ctx.targets.copy_color(encoder);
        ctx.targets.copy_depth(encoder);
        ctx.trace.stage("Licht");
        halfway(encoder);

        // forward: liest die Kopien, schreibt HDR und Tiefe. Das Wasser hat einen
        // eigenen Pass (zweites Ziel mit der Bewegung der Oberfläche); weitere
        // Forward-Flächen (Gischt, Leben) kommen danach zusammen in `ctx.forward(encoder)`.
        if !debug {
            self.water.record(encoder, ctx, &self.life);
        }
        ctx.trace.stage("Wasser");

        // air: Wolken; mischen in HDR, lesen die fertige Tiefe.
        if !debug {
            self.clouds.record(encoder, ctx, self.water.surface_out());
        }
        ctx.trace.stage("Wolken");

        // post: HDR intern → (Referenzbild: Mittel | sonst TAAU) → Bloom-Ebenen →
        // Schärfen, Zusammensetzen und Tonemapping in einem Vollbild.
        self.moving.record(encoder, ctx, self.water.surface_out());
        let resolved = self.taa.record(encoder, ctx, self.water.surface_out());
        let source = match resolved {
            Some(history) => history,
            None if ctx.accumulate => self.accumulate.record(encoder, ctx),
            None => &ctx.targets.hdr,
        };
        let bloom = self.bloom.record(encoder, ctx, source);
        self.tonemap.record(encoder, ctx, compose::Inputs { source, resolved: resolved.is_some(), bloom });
        ctx.trace.stage("Nachbearbeitung");
    }
}
