//! Vegetation: Bäume, Büsche, Schilf (Stufe `geometry`, Klasse `vegetation`)
//! samt ihrer Felder. Ablauf je Bild:
//!
//! 1. `prepare`, bei neuem Stand: Standort aus den Sim-Feldern, dann alle
//!    Pflanzen der Welt in EINEN Puffer (`plants.rs`, ortsfest, ohne Kamera)
//!    und daraus das Kronenfeld `crown` (`crown.rs`), ebenso weltfest.
//! 2. `prepare`, jedes Bild: Auswahl und LOD (`cull.wgsl`) in dicht gepackte
//!    Instanzlisten je Mesh × Stufe.
//!    Gras und Kraut um die Kamera (`meadow.rs`).
//! 3. `draw`: ein indirekter Aufruf je Mesh × Zeichen-Schritt.
//!
//! Meshes kommen nur aus `library.rs`.

mod bind;
mod blades;
mod clumps;
mod crown;
pub mod library;
mod matching;
mod meadow;
mod plants;
mod view;

use crate::memory::Tracked;
use crate::programs::Reused;
use wgpu::BufferUsages as U;

use std::cell::Cell;

use crate::fields::Dirty;
use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};
use crate::fresh::Fresh;
use crate::switches::Switch;
use library::Library;
pub use plants::FloraCarry;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "vegetation", default: 1.0, doc: "Bäume, Büsche, Schilf zeichnen (samt Kronenfeld)" },
    // Alle Dreiecke eines Passes liegen im Kachel-Puffer des Treibers. Mit dem ganzen Bewuchs
    // waren das rund 2 GiB; legt der Treiber ihn neu an, steht das Bild. In vier Teilen sind es
    // 0,6 GiB bei gleicher GPU-Zeit, die Hänger sind kürzer und seltener, aber nicht weg.
    Switch {
        name: "veg_passes", default: 4.0, doc: "Bewuchs in so vielen eigenen Render-Passes, 0 = mit dem Gelände"
    },
    Switch { name: "veg_meadow", default: 1.0, doc: "Bodenbewuchs in der Nähe: Gras, Kraut, Blüten" },
    Switch { name: "veg_size", default: 0.7, doc: "Baumgröße: 1 = reifer Baum 52 m, 0,7 = 36 m" },
    Switch { name: "veg_symbol", default: 1.4, doc: "Kartensymbol: größter Faktor ferner Bäume (1 = aus)" },
    Switch {
        name: "veg_river_sight",
        default: 1.0,
        doc: "Ferne Bäume bleiben unter der Sichtlinie zu breiten Flüssen",
    },
    Switch { name: "veg_thin", default: 0.6, doc: "Ausdünnung mit dem Kartensymbol, Exponent (2 = Fläche bleibt)" },
    Switch {
        name: "veg_full", default: 0.0, doc: "Qualitätsstufe: fünffaches Dreiecks-Budget, keine Bestands-Körper"
    },
    // Ziel im Bild: höchstens 7,5 Mio. Dreiecke in `nah`, 7 Mio. in `tal`. Mit `veg_leaf_face` 0,7 von
    // 0,35 auf 0,26 gesenkt: Karten, die sich zum Blick drehen, schließen die Krone mit weniger.
    Switch { name: "veg_budget", default: 0.26, doc: "Dreiecke je Pixel Pflanzenfläche (LOD-Wahl)" },
    Switch { name: "veg_prune", default: 1.0, doc: "Laub innerhalb einer LOD-Stufe stetig ausdünnen" },
    Switch { name: "veg_occlude", default: 1.0, doc: "Pflanzen hinter dem Gelände auslassen" },
    Switch {
        name: "veg_aggregate",
        default: 5.0,
        doc: "Bestands-Körper unter dieser Baumhöhe (Pixel bei 1410 Zeilen), 0 aus",
    },
    Switch { name: "veg_fade", default: 1.0, doc: "LOD-Übergang: 1 Laub schrumpft/wächst stetig, 0 harter Wechsel" },
    Switch {
        name: "veg_leaf_split",
        default: 7.0,
        doc: "Nahe Bäume: Laub in bis zu so viele feinere Kopien teilen, 1 aus",
    },
    Switch {
        name: "veg_leaf_face",
        default: 0.7,
        doc: "Blattkarten drehen sich zur Kamera: vollere Kronen, weicherer Umriss; 0 = starr",
    },
    Switch { name: "veg_aue", default: 1.0, doc: "Bewuchs der Aue nach ihrer Geschichte: Sukzession, Wälle, Altarme" },
    Switch { name: "veg_sheen", default: 1.0, doc: "Lichtwelle der Böen über Laub und Gras" },
    Switch { name: "veg_wind", default: 1.0, doc: "Wie weit der Wind Pflanzen biegt, 0 still … 2" },
    Switch { name: "veg_ao", default: 0.9, doc: "Stärke der Kronen-Eigenverschattung (ao, reist in gb_id)" },
    Switch {
        name: "veg_settle",
        default: 1.0,
        doc: "Bestand gleitet in den neuen Stand (`frame.settle`), 0 = springt",
    },
    Switch {
        name: "veg_turf_light",
        default: 1.0,
        doc: "Licht im Halmfeld: Saum, Durchleuchten, dunkler Waldrand; 0 = glatter Boden",
    },
    Switch { name: "veg_debug", default: 0.0, doc: "Falschfarben mit debug_view=1: 1 Art, 2 Alter" },
];

pub struct VegetationPass {
    library: Library,
    plants: plants::Plants,
    /// Schalter, von denen der Bestand abhängt.
    dirty: Dirty,
    /// Fertige Schritte von `advance`.
    ahead: Cell<u32>,
    crown: crown::Crown,
    meadow: meadow::Meadow,
    /// Zwischenspeicher der Auswahl, für beide Ansichten derselbe.
    scratch: view::Scratch,
    camera: view::View,
    pipeline: wgpu::RenderPipeline,
    /// Zweite Ansicht (Schattenkarte), nur Tiefe.
    depth_view: view::View,
    depth_pipeline: wgpu::RenderPipeline,
}

impl VegetationPass {
    pub fn new(init: &PassInit) -> anyhow::Result<VegetationPass> {
        let device = init.device;
        let library = Library::new(device);
        let plants = plants::Plants::new(init, &library)?;
        let crown = crown::Crown::new(init, &plants, &library)?;
        let meadow = meadow::Meadow::new(init, &plants)?;
        let scratch = view::Scratch::new(device);
        let camera = view::View::new(init, &plants, &library, &scratch, true)?;
        let depth_view = view::View::new(init, &plants, &library, &scratch, false)?;
        let module = init.shaders.module(device, "passes/vegetation/tree.wgsl")?;
        let layout = init.layouts.world(device, Some(&camera.draw_layout));
        let pipeline = GeometryPipeline {
            label: "vegetation",
            module: &module,
            layout: &layout,
            buffers: &[Some(library::VERTEX_LAYOUT)],
            constants: &[],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build(device);
        let depth_pipeline = device.render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("vegetation depth"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(library::VERTEX_LAYOUT)],
            },
            primitive: Default::default(),
            depth_stencil: Some(frame::depth_state(true, wgpu::CompareFunction::Greater, Default::default())),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        Ok(VegetationPass {
            library,
            plants,
            // `vegetation`: ohne Pflanzen ist auch das Kronenfeld leer.
            dirty: Dirty::on(&["vegetation", "veg_size", "veg_aue"]),
            ahead: Cell::new(0),
            crown,
            meadow,
            scratch,
            camera,
            pipeline,
            depth_view,
            depth_pipeline,
        })
    }

    /// Der Bestand für den nächsten Weltstand.
    pub fn carry(&self) -> FloraCarry {
        let mut carry = self.plants.carry();
        carry.crown = Some(self.crown.field.clone());
        carry
    }

    /// Der Übergang vom vorigen Stand ist zu Ende.
    pub fn release_then(&mut self, old: &mut Vec<wgpu::BindGroup>) {
        self.camera.release_then(old);
        self.depth_view.release_then(old);
    }

    /// Was die Auswahl je Bild füllt, s. `crate::fresh`.
    pub fn fresh(&self) -> Vec<Fresh> {
        [&self.camera.visible, &self.scratch.picks, &self.depth_view.visible].map(|b| Fresh::Buffer(b.clone())).into()
    }

    /// Bestand eines noch nicht gezeigten Stands, ein Schritt je Aufruf, wenn Höhe und Fels
    /// stehen. `true`: fertig, `prepare` holt nichts nach.
    pub fn advance(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) -> bool {
        let step = self.ahead.get();
        match step {
            0 => {
                self.dirty.check(ctx, false);
                self.plants.sites(encoder, ctx);
            }
            1 => self.plants.place(encoder, ctx),
            2 => self.plants.settle(encoder, ctx),
            3 => self.crown.record(encoder, ctx, &self.plants),
            _ => return true,
        }
        self.ahead.set(step + 1);
        step == 3
    }

    /// Nach den Feldern, vor `geometry`.
    /// `height` = das Gelände ist eben neu gerechnet.
    pub fn prepare(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, height: bool) {
        if self.dirty.check(ctx, height) {
            ctx.trace.event("Pflanzen gesetzt");
            self.plants.sites(encoder, ctx);
            self.plants.place(encoder, ctx);
            self.plants.settle(encoder, ctx);
            self.crown.record(encoder, ctx, &self.plants);
        }
        self.plants.gliding(1.0 - ctx.uniforms.settle.x);
        if !ctx.switches.on("vegetation") {
            return;
        }
        if ctx.switches.on("veg_meadow") {
            self.meadow.prepare(encoder, ctx);
        }
        self.camera.cull(encoder, ctx, &self.plants, "vegetation/cull");
    }

    /// Für eine Schattenkarte, vor ihrem Pass: Auswahl für `view_proj`
    /// (Reverse-Z), LOD nach `pixels_per_unit` der Karte, `aggregate` 0 Einzelbäume …
    /// 1 Bestands-Körper. Eine Ansicht je Bild.
    pub fn cull_depth(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &FrameCtx,
        view_proj: glam::Mat4,
        pixels_per_unit: f32,
        aggregate: f32,
    ) {
        self.depth_view.set(ctx.queue, view_proj, pixels_per_unit, aggregate);
        self.depth_view.cull(encoder, ctx, &self.plants, "vegetation/cull_depth");
    }

    /// Bäume aus der Ansicht von `cull_depth` in einen reinen Tiefenpass
    /// (`DEPTH_FORMAT`, größer = näher); Gruppen 0 und 1 bindet der Aufrufer.
    pub fn draw_depth_only(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        if ctx.switches.on("vegetation") {
            pass.set_pipeline(&self.depth_pipeline);
            self.depth_view.draw(pass, &self.library, (0, 1));
        }
    }

    /// `part`: der wievielte von wie vielen Teilen.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx, part: (usize, usize)) {
        if !ctx.switches.on("vegetation") {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        self.camera.draw(pass, &self.library, part);
    }

    /// Zählt das letzte Bild aus den indirekten Argumenten.
    pub fn stats(&self, gpu: &crate::Gpu) -> Stats {
        let args = read_u32(gpu, &self.camera.args);
        let mut s = Stats { plants: read_u32(gpu, &self.plants.counter)[0], ..Default::default() };
        for (b, a) in args.as_chunks::<5>().0.iter().enumerate() {
            let (mesh, lod) = (b / library::STEPS, b % library::STEPS / library::PER_LOD);
            let k = library::group(mesh);
            s.instances[k][lod] += a[1] as u64;
            s.triangles[k][lod] += a[1] as u64 * a[0] as u64 / 3;
        }
        s
    }

    /// Bäume und Büsche samt Mesh (liest zurück, nur für Tests).
    pub fn read_trees(&self, gpu: &crate::Gpu) -> Vec<Tree> {
        let n = read_u32(gpu, &self.plants.counter)[0] as usize;
        let raw = read_u32(gpu, &self.plants.buffer);
        // Ohne die, die beim Ausgleiten nur noch schrumpfen (`SETTLE_GONE`).
        let stands = |p: &&[u32; 8]| library::group(p[4] as usize & 255) == 0 && p[7] >> 24 != 2;
        let trees = raw.as_chunks::<8>().0.iter().take(n).filter(stands);
        trees
            .map(|p| {
                let mesh = p[4] as usize & 255;
                let kinds = flora::LIBRARY_AGES.len() * flora::LIBRARY_VARIANTS;
                Tree {
                    place: [p[0], p[2]],
                    species: mesh / kinds,
                    stage: mesh / flora::LIBRARY_VARIANTS % flora::LIBRARY_AGES.len(),
                    height: f32::from_bits(p[3]) * library::top(mesh),
                }
            })
            .collect()
    }

    /// Fuß (xyz) und Größe aller gezeichneten Instanzen des letzten Bilds, für Tests.
    pub fn read_visible(&self, gpu: &crate::Gpu) -> Vec<[f32; 4]> {
        let n: u32 = read_u32(gpu, &self.camera.args).as_chunks::<5>().0.iter().map(|a| a[1]).sum();
        let raw = read_u32(gpu, &self.camera.visible);
        raw.as_chunks::<12>().0.iter().take(n as usize).map(|p| [p[0], p[1], p[2], p[3]].map(f32::from_bits)).collect()
    }

    /// Fuß (xyz) und Skala aller Pflanzen, für Tests.
    pub fn read_plants(&self, gpu: &crate::Gpu) -> Vec<[f32; 4]> {
        let n = read_u32(gpu, &self.plants.counter)[0] as usize;
        let raw = read_u32(gpu, &self.plants.buffer);
        raw.as_chunks::<8>().0.iter().take(n).map(|p| [p[0], p[1], p[2], p[3]].map(f32::from_bits)).collect()
    }
}

/// Ein gesetzter Baum oder Busch.
#[derive(Clone, Copy, Debug)]
pub struct Tree {
    /// x und z als Bits: derselbe Platz in zwei Ständen ist bitgleich.
    pub place: [u32; 2],
    pub species: usize,
    pub stage: usize,
    /// Welteinheiten.
    pub height: f32,
}

/// Pflanzen der Welt sowie Instanzen und Dreiecke des Bilds je LOD-Stufe.
#[derive(Debug, Default)]
pub struct Stats {
    pub plants: u32,
    /// Je Gruppe (Bäume und Büsche, Bodenpflanzen, Bestands-Körper) und Stufe.
    pub instances: [[u64; flora::LODS]; 3],
    pub triangles: [[u64; flora::LODS]; 3],
}

impl Stats {
    pub fn describe(&self) -> String {
        let sum = |v: &[[u64; flora::LODS]; 3]| v.iter().flatten().sum::<u64>();
        let mut s = format!(
            "{} Pflanzen in der Welt, Bild {} Instanzen / {:.2} Mio. Dreiecke;",
            self.plants,
            sum(&self.instances),
            sum(&self.triangles) as f64 * 1e-6
        );
        for (k, name) in ["Bäume", "Boden", "Körper"].iter().enumerate() {
            s += &format!(" {name} {:?} / {:?} k", self.instances[k], self.triangles[k].map(|t| t / 1000));
        }
        s
    }
}

fn read_u32(gpu: &crate::Gpu, buffer: &wgpu::Buffer) -> Vec<u32> {
    let copy = gpu.device.buffer("veg stats", buffer.size(), U::COPY_DST | U::MAP_READ);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(buffer, 0, &copy, 0, buffer.size());
    gpu.queue.submit([encoder.finish()]);
    copy.map_async(wgpu::MapMode::Read, .., |r| r.expect("Rücklesen"));
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU antwortet");
    let data = copy.get_mapped_range(..).expect("gemappt");
    bytemuck::pod_collect_to_vec(&data)
}
