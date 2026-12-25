//! Strömungssimulation (Entwurf § 4.2 „Strömungsfenster", hier ohne Fenster): die
//! Flachwassergleichungen auf dem gezeichneten Bett, auf den Kacheln aus
//! `scene::channel` (alle Flüsse ab fünf Texeln Breite und der Küstenstreifen).
//! Quellen und Ränder folgen dem analytischen Feld (`Ground::hold`), dazwischen
//! ist die Strömung frei; Reibung und eine schwache Bindung (`water_sim_bind`)
//! halten Abfluss und Spiegel der Sim.
//!
//! Zeit: feste Schritte `DT` bis zur Zeit des Bilds, höchstens so viele, wie
//! `water_sim_budget` erlaubt. Was darüber liegt, verfällt: die Uhr springt vor, der
//! Zustand bleibt. Arbeit im Verhältnis zur Lücke dauerte länger als die Lücke und
//! löste die nächste aus. Neues Bett und Start beginnen beim analytischen Feld und
//! laufen von dort in Echtzeit. Das erste Bild nach einer Übernahme (`continue_from`)
//! zeigt mit Deckel das Wasser des Vorgängers ohne einen Schritt, die nächsten holen die Zeit nach.
//! Ohne Deckel (0: Standbild, Film) läuft die Simulation nach einem Start ohne Vorgänger
//! `water_sim_warmup` Sekunden im ersten Bild ein, und ein Bild hängt nur von seiner Zeit ab.
//!
//! Reichweite: gerechnet wird, was im Bild liegt und nah genug ist, dass man die Wellen
//! der Zellen noch sieht (`water_sim_px`), höchstens `MAX_TILES` Kacheln. So bleibt für
//! jede Ansicht Echtzeit im Deckel. Dahinter, und solange eine Kachel noch einläuft, zeigt
//! `water.wgsl` das analytische Feld; den Anteil je Kachel trägt die Textur `share`.

use crate::memory::Tracked;
use crate::programs::Reused;
use std::cell::{Cell, RefCell};

use glam::{Vec2, Vec3};
use scene::channel::{SIM_TILE, SimTile};

use crate::fields::Field;
use crate::frame::{self, FrameCtx, PassInit, storage_entry, tex_entry};
use crate::fresh::Fresh;
use crate::targets::HDR_FORMAT;

/// Gegenstück `DT` in sim_common.wgsl.
const DT: f64 = 1.0 / 180.0;
/// Rückstand (s), den die Simulation höchstens aufholt.
const MAX_LAG: f64 = 0.1;
/// So viele Kacheln laufen bei 45 Bildern je Sekunde noch in Echtzeit unter dem Deckel.
const MAX_TILES: usize = 5500;
/// Schritte je Transport von Schaum und Farbe (1/60 s).
const STEPS_PER_CARRY: u32 = 3;
/// Kacheln je Zeile des Atlas und Texel je Kachelkante samt Rand, s. `sim_atlas.wgsl`.
pub const ATLAS_COLUMNS: u32 = 128;
pub const ATLAS_EDGE: u32 = SIM_TILE as u32 + 2;
/// Zellen je Kachel und Größe von `struct Ground`.
const CELLS: u64 = 256;
const GROUND_BYTES: u64 = 32;

pub struct Sim {
    device: wgpu::Device,
    tiles: Vec<SimTile>,
    rect: [f32; 4],
    res: u32,
    tile_buffer: wgpu::Buffer,
    /// Nummern der Kacheln, die dieses Bild rechnet.
    active: wgpu::Buffer,
    core: wgpu::BindGroup,
    ground: wgpu::ComputePipeline,
    stages: [wgpu::ComputePipeline; 2],
    tick: wgpu::ComputePipeline,
    publish: (wgpu::ComputePipeline, wgpu::BindGroup),
    /// Gerade und ungerade Transportschritte.
    carry: wgpu::ComputePipeline,
    seed: wgpu::ComputePipeline,
    carry_groups: [wgpu::BindGroup; 2],
    clock: wgpu::Buffer,
    carry_dt: wgpu::Buffer,
    /// Atlas: nur belegte Kacheln (`ATLAS_*`), `index` sagt, wo eine Kachel der Welt liegt.
    pub flow: wgpu::TextureView,
    pub index: wgpu::TextureView,
    /// Anteil der Simulation am gezeigten Wasser, ein Texel je Kachel der Welt (R8Unorm).
    pub share: wgpu::TextureView,
    shares: RefCell<Shares>,
    /// Ein Durchstich trägt Schlamm ein (`silt`).
    muddy: bool,
    /// Schaum und Farbstoffe; `carried` sagt, welche der beiden gilt.
    pub tracers: [wgpu::TextureView; 2],
    state: Cell<State>,
    work: Cell<SimWork>,
    /// Boden und Wasser der Kacheln, für den Nachfolger.
    cells: [wgpu::Buffer; 3],
    adopt: (wgpu::ComputePipeline, wgpu::BindGroupLayout),
    /// Was das erste Bild vom Vorgänger übernimmt.
    past: RefCell<Option<Past>>,
}

/// Der Vorgänger, bis das erste Bild ihn übernommen hat.
struct Past {
    group: wgpu::BindGroup,
    time: f64,
    age: Vec<f32>,
}

/// Was die Simulation im letzten Bild gerechnet hat.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SimWork {
    pub steps: u32,
    /// Kacheln je Schritt.
    pub tiles: u32,
}

impl SimWork {
    /// Gerechnete Wasserzeit (s).
    pub fn seconds(&self) -> f64 {
        self.steps as f64 * DT
    }
}

struct Shares {
    texture: wgpu::Texture,
    /// Kachel der Welt ohne Wasser neben einer mit: übernimmt deren Anteil, sonst filterte
    /// die Textur ihn am Rand gegen null.
    rim: Vec<(usize, u32)>,
    /// Gerechnete Wasserzeit je Kachel (s).
    age: Vec<f32>,
    /// Zuletzt hochgeladen.
    shown: Vec<u8>,
}

#[derive(Clone, Copy, Default)]
struct State {
    /// Zeit der Simulation, None = noch nicht belegt.
    time: Option<f64>,
    steps: u64,
    carried: usize,
}

impl Sim {
    /// None, wenn die Szene keine Kacheln hat.
    pub fn new(init: &PassInit) -> anyhow::Result<Option<Sim>> {
        let device = init.device;
        let list: Vec<SimTile> = init.fields.list("sim_tiles");
        let count = list.len() as u32;
        let most = device.limits().max_compute_workgroups_per_dimension.min(u16::MAX as u32 - 1);
        if count == 0 || count > most {
            return Ok(None);
        }
        let tiles = device.buffer_with(&wgpu::util::BufferInitDescriptor {
            label: Some("sim tiles"),
            contents: bytemuck::cast_slice(&list),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let buffer = |label, size| {
            device.buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let cells = count as u64 * CELLS;
        let ground = buffer("sim ground", cells * GROUND_BYTES);
        let states = [buffer("sim state a", cells * 16), buffer("sim state b", cells * 16)];
        let clock = buffer("sim clock", 16);
        let active = buffer("sim active tiles", count as u64 * 4);
        let carry_dt = device.buffer_with(&wgpu::util::BufferInitDescriptor {
            label: Some("sim carry dt"),
            contents: bytemuck::cast_slice(&[0.0f32; 4]),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let level = init.fields.get("water_level")?;
        let res = level.texture.width();
        let atlas = |label: &str| {
            // Nur Kacheln mit Wasser werden beschrieben, außerhalb muss null stehen.
            let texture = device.texture_own(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: ATLAS_COLUMNS * ATLAS_EDGE,
                    height: count.div_ceil(ATLAS_COLUMNS) * ATLAS_EDGE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::RENDER_ATTACHMENT, // zum Nullen, s. fresh.rs
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            Field::new(texture, level.rect)
        };
        let flow = atlas("sim_flow");
        // Für andere Leser, als Atlas: xy Tempo, z Spiegel − W, w 0 außerhalb, sonst 1 + Schaumquelle.
        init.fields.register("sim_flow", flow.clone());
        let flow = flow.view;
        let tracers = [atlas("sim_tracers a").view, atlas("sim_tracers b").view];
        let shares = Shares::new(device, &list, res / SIM_TILE as u32);
        let share = shares.texture.create_view(&Default::default());
        let index = index(init, &list, res / SIM_TILE as u32);
        let uint = wgpu::TextureSampleType::Uint;
        let quality = init.fields.get("water_quality")?;
        let coast = init.fields.get("coast")?;
        let silt = init.fields.get("silt")?;

        let rw = |binding| storage(binding, false);
        let ro = |binding| storage(binding, true);
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        let group = |label, layout: &wgpu::BindGroupLayout, resources: &[wgpu::BindingResource]| {
            let entries: Vec<_> = resources
                .iter()
                .enumerate()
                .map(|(k, r)| wgpu::BindGroupEntry { binding: k as u32, resource: r.clone() })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout, entries: &entries })
        };
        let tex = wgpu::BindingResource::TextureView;

        let core_layout =
            layout("sim", &[ro(0), rw(1), rw(2), rw(3), rw(4), quality.layout_entry(5), coast.layout_entry(6), ro(7)]);
        let core = group(
            "sim",
            &core_layout,
            &[
                tiles.as_entire_binding(),
                ground.as_entire_binding(),
                states[0].as_entire_binding(),
                states[1].as_entire_binding(),
                clock.as_entire_binding(),
                tex(&quality.view),
                tex(&coast.view),
                active.as_entire_binding(),
            ],
        );
        let module = init.shaders.module(device, "passes/water/sim.wgsl")?;
        let pipeline_layout = init.layouts.world(device, Some(&core_layout));
        let core_pipeline = |entry| frame::compute_pipeline(device, &module, &pipeline_layout, entry);

        let publish_layout =
            layout("sim publish", &[ro(0), ro(1), ro(2), storage_entry(3, HDR_FORMAT), ro(4), tex_entry(5, uint)]);
        let publish_group = group(
            "sim publish",
            &publish_layout,
            &[
                tiles.as_entire_binding(),
                ground.as_entire_binding(),
                states[0].as_entire_binding(),
                tex(&flow),
                active.as_entire_binding(),
                tex(&index),
            ],
        );
        let module = init.shaders.module(device, "passes/water/sim_publish.wgsl")?;
        let publish =
            frame::compute_pipeline(device, &module, &init.layouts.world(device, Some(&publish_layout)), "cs_publish");

        let carry_layout = layout(
            "sim carry",
            &[
                ro(0),
                ro(1),
                tex_entry(2, float),
                tex_entry(3, float),
                quality.layout_entry(4),
                storage_entry(5, HDR_FORMAT),
                ro(6),
                ro(7),
                ro(8),
                tex_entry(9, uint),
                silt.layout_entry(10),
            ],
        );
        let carry_group = |from: usize, to: usize| {
            group(
                "sim carry",
                &carry_layout,
                &[
                    tiles.as_entire_binding(),
                    ground.as_entire_binding(),
                    tex(&flow),
                    tex(&tracers[from]),
                    tex(&quality.view),
                    tex(&tracers[to]),
                    carry_dt.as_entire_binding(),
                    clock.as_entire_binding(),
                    active.as_entire_binding(),
                    tex(&index),
                    tex(&silt.view),
                ],
            )
        };
        let module = init.shaders.module(device, "passes/water/sim_carry.wgsl")?;
        let pipeline_layout = init.layouts.world(device, Some(&carry_layout));
        let carry_pipeline = |entry| frame::compute_pipeline(device, &module, &pipeline_layout, entry);
        let carry_groups = [carry_group(0, 1), carry_group(1, 0)];
        let adopt = layout(
            "sim adopt",
            &[ro(0), ro(1), rw(2), rw(3), storage_entry(4, HDR_FORMAT), ro(5), ro(6), ro(7), tex_entry(8, float)],
        );
        let module = init.shaders.module(device, "passes/water/sim_adopt.wgsl")?;
        let pipeline = frame::compute_pipeline(device, &module, &init.layouts.world(device, Some(&adopt)), "cs_adopt");
        let [state_a, state_b] = states;
        Ok(Some(Sim {
            device: device.clone(),
            tiles: list,
            rect: level.rect,
            res,
            active,
            ground: core_pipeline("cs_ground"),
            stages: [core_pipeline("cs_stage1"), core_pipeline("cs_stage2")],
            tick: core_pipeline("cs_tick"),
            core,
            publish: (publish, publish_group),
            carry: carry_pipeline("cs_carry"),
            seed: carry_pipeline("cs_seed"),
            carry_groups,
            clock,
            carry_dt,
            flow,
            index,
            share,
            shares: RefCell::new(shares),
            muddy: silt.texture.width() > 1,
            tracers,
            state: Default::default(),
            work: Default::default(),
            cells: [ground, state_a, state_b],
            adopt: (pipeline, adopt),
            past: Default::default(),
            tile_buffer: tiles,
        }))
    }

    /// Das Wasser läuft weiter, wo `old` es zuletzt hatte, statt neu zu beginnen: Wellen, Schaum
    /// und Einlauf der Kacheln, die es dort schon gab. Vor dem ersten Bild aufzurufen.
    pub fn continue_from(&self, old: &Sim) {
        let device = &self.device;
        let last = old.state.get();
        let Some(time) = last.time.filter(|_| old.rect == self.rect && old.res == self.res) else { return };
        let known: std::collections::HashMap<_, _> =
            old.tiles.iter().zip(0u32..).map(|(t, k)| ((t.x, t.z), k)).collect();
        let from: Vec<u32> = self.tiles.iter().map(|t| known.get(&(t.x, t.z)).copied().unwrap_or(u32::MAX)).collect();
        let ages = &old.shares.borrow().age;
        let age = from.iter().map(|&k| ages.get(k as usize).copied().unwrap_or(0.0)).collect();
        let from = device.buffer_with(&wgpu::util::BufferInitDescriptor {
            label: Some("sim old tiles"),
            contents: bytemuck::cast_slice(&from),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let tex = wgpu::BindingResource::TextureView;
        let resources = [
            self.tile_buffer.as_entire_binding(),
            self.cells[0].as_entire_binding(),
            self.cells[1].as_entire_binding(),
            self.cells[2].as_entire_binding(),
            // `cs_seed` schreibt nach 1, von dort geht es weiter.
            tex(&self.tracers[1]),
            from.as_entire_binding(),
            old.cells[0].as_entire_binding(),
            old.cells[1].as_entire_binding(),
            tex(&old.tracers[last.carried]),
        ];
        let entries: Vec<_> = resources
            .into_iter()
            .zip(0..)
            .map(|(resource, binding)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sim adopt"),
            layout: &self.adopt.1,
            entries: &entries,
        });
        *self.past.borrow_mut() = Some(Past { group, time, age });
    }

    /// Atlanten, s. `crate::fresh`. Der Wasserpass bindet sie auch ohne Strömung.
    pub fn fresh(&self) -> Vec<Fresh> {
        [&self.flow, &self.tracers[0], &self.tracers[1]].map(|v| Fresh::Texture(v.clone())).to_vec()
    }

    /// Boden und Zustand. Ohne Strömung fasst sie kein Bild an.
    pub fn fresh_cells(&self) -> Vec<Fresh> {
        self.cells.iter().cloned().map(Fresh::Buffer).collect()
    }

    pub fn work(&self) -> SimWork {
        self.work.get()
    }

    /// Welche der beiden `tracers` den aktuellen Stand hat.
    pub fn carried(&self) -> usize {
        self.state.get().carried
    }

    /// Rechnet bis zur Zeit des Bilds; `changed` = Bett oder Schalter neu.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, changed: bool) {
        let now = ctx.uniforms.time.x as f64;
        self.work.set(Default::default());
        // Belegen und Einlaufen läuft überall, danach nur, was zu sehen ist; der Rest
        // steht und rechnet weiter, sobald er ins Bild kommt.
        let restart = changed || self.state.get().time.is_none_or(|t| now < t - DT);
        let seen = self.seen(ctx);
        let reach = self.reach(ctx, &seen);
        let active: Vec<u32> = match restart {
            true => (0..self.tiles.len() as u32).collect(),
            false => seen.iter().filter(|t| t.1 < reach).map(|t| t.0).collect(),
        };
        if !active.is_empty() {
            self.advance(encoder, ctx, &active, restart);
        }
        // Auch ohne Arbeit: was außer Reichweite gerät, gibt seinen Anteil ab.
        let eye = ctx.uniforms.camera_pos.truncate();
        let near = |t: &SimTile| 1.0 - smoothstep(0.75, 0.97, self.center(t).distance(eye) / reach);
        self.shares.borrow_mut().update(ctx.queue, &self.tiles, near, self.muddy);
    }

    /// Ein Bild Arbeit an den Kacheln `active`; `restart` belegt sie neu.
    fn advance(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, active: &[u32], restart: bool) {
        let now = ctx.uniforms.time.x as f64;
        let mut s = self.state.get();
        let budget = ctx.switches.get("water_sim_budget").max(0.0) as u32;
        ctx.queue.write_buffer(&self.active, 0, bytemuck::cast_slice(active));
        let tiles = active.len() as u32;
        let mut adopted = false;
        if restart {
            ctx.trace.event(format!("Strömung neu gestartet ({} Kacheln)", active.len()));
            let warmup = if budget > 0 { 0.0 } else { ctx.switches.get("water_sim_warmup").clamp(0.0, 30.0) as f64 };
            let start = (now - warmup) as f32;
            let carry = [(DT * STEPS_PER_CARRY as f64) as f32, start, self.muddy as u32 as f32, 0.0];
            ctx.queue.write_buffer(&self.carry_dt, 0, bytemuck::cast_slice(&carry));
            let mut pass = ctx.compute(encoder, "water/sim_start");
            pass.set_pipeline(&self.ground);
            pass.set_bind_group(3, &self.core, &[]);
            pass.dispatch_workgroups(tiles, 1, 1);
            pass.set_pipeline(&self.seed);
            pass.set_bind_group(3, &self.carry_groups[0], &[]);
            pass.dispatch_workgroups(tiles, 1, 1);
            s = State { time: Some(now - warmup), steps: 0, carried: 1 };
            let age = &mut self.shares.borrow_mut().age;
            age.fill(0.0);
            if let Some(past) = self.past.take() {
                pass.set_pipeline(&self.adopt.0);
                pass.set_bind_group(3, &past.group, &[]);
                pass.dispatch_workgroups(tiles, 1, 1);
                s.time = Some(past.time.min(now));
                *age = past.age;
                adopted = true;
            }
        }
        let (start, steps) = plan(s.time.unwrap_or(now), now, tiles, budget);
        // Im Bild der Übernahme liefe jeder Schritt über alle Kacheln, danach nur über die sichtbaren.
        let steps = if adopted && budget > 0 { 0 } else { steps };
        // Die Uhr der GPU zählt in f32: jedes Bild neu gestellt, läuft sie nicht davon.
        ctx.queue.write_buffer(&self.clock, 0, bytemuck::cast_slice(&[start as f32; 4]));
        // Ein flüssiges Bild braucht höchstens sechs (30 Bilder/s), das zweite nach einer Übernahme doppelt so viele.
        if steps > 6 {
            ctx.trace.event(format!("Strömung {steps} Schritte"));
        }
        let mut pass = ctx.compute(encoder, "water/sim");
        for _ in 0..steps {
            pass.set_bind_group(3, &self.core, &[]);
            for stage in &self.stages {
                pass.set_pipeline(stage);
                pass.dispatch_workgroups(tiles, 1, 1);
            }
            pass.set_pipeline(&self.tick);
            pass.dispatch_workgroups(1, 1, 1);
            s.steps += 1;
            if s.steps.is_multiple_of(STEPS_PER_CARRY as u64) {
                self.publish(&mut pass, tiles);
                pass.set_pipeline(&self.carry);
                pass.set_bind_group(3, &self.carry_groups[s.carried], &[]);
                pass.dispatch_workgroups(tiles, 1, 1);
                s.carried = 1 - s.carried;
            }
        }
        if restart || (steps > 0 && !s.steps.is_multiple_of(STEPS_PER_CARRY as u64)) {
            self.publish(&mut pass, tiles);
        }
        s.time = Some(start + steps as f64 * DT);
        self.state.set(s);
        self.work.set(SimWork { steps, tiles });
        let mut shares = self.shares.borrow_mut();
        for &k in active {
            shares.age[k as usize] += (steps as f64 * DT) as f32;
        }
    }

    /// Kachelmitte auf dem Wasserspiegel (Welt).
    fn center(&self, t: &SimTile) -> Vec3 {
        let edge = self.rect[3] * SIM_TILE as f32 / self.res as f32;
        let xz = Vec2::new(self.rect[0], self.rect[1]) + (Vec2::new(t.x as f32, t.z as f32) + 0.5) * edge;
        Vec3::new(xz.x, t.level, xz.y)
    }

    fn publish(&self, pass: &mut wgpu::ComputePass<'_>, tiles: u32) {
        pass.set_pipeline(&self.publish.0);
        pass.set_bind_group(3, &self.publish.1, &[]);
        pass.dispatch_workgroups(tiles, 1, 1);
    }

    /// Kacheln im Bild mit ihrem Abstand von der Kamera.
    fn seen(&self, ctx: &FrameCtx) -> Vec<(u32, f32)> {
        let edge = self.rect[3] * SIM_TILE as f32 / self.res as f32;
        let (proj, eye) = (ctx.uniforms.proj, ctx.uniforms.camera_pos.truncate());
        // Kugel um die Kachel gegen die Seitenebenen, mit einer Kachel Rand.
        let r = 2.2 * edge * Vec2::new(proj.x_axis.x, proj.y_axis.y).abs().max_element();
        let inside = |p: Vec3| {
            let clip = ctx.uniforms.view_proj * p.extend(1.0);
            clip.w > -2.0 * edge && clip.x.abs() < clip.w + r && clip.y.abs() < clip.w + r
        };
        let all = self.tiles.iter().enumerate().map(|(k, t)| (k as u32, self.center(t)));
        all.filter(|t| inside(t.1)).map(|t| (t.0, t.1.distance(eye))).collect()
    }

    /// Reichweite der Simulation ab der Kamera (Welt).
    fn reach(&self, ctx: &FrameCtx, seen: &[(u32, f32)]) -> f32 {
        let least = ctx.switches.get("water_sim_px");
        if least <= 0.0 {
            return 1e6;
        }
        // Bildschirmgröße einer Zelle in Ausgabepixeln: so hängt das Wasser nicht am TAAU.
        let texel = self.rect[3] / self.res as f32;
        let far = texel * 0.5 * ctx.uniforms.proj.y_axis.y.abs() * ctx.targets.output[1] as f32 / least;
        reach(seen, far, MAX_TILES)
    }
}

/// Je Kachel der Welt (`n`²) ihre Nummer im Atlas + 1, 0 = keine.
pub fn index(init: &PassInit, tiles: &[SimTile], n: u32) -> wgpu::TextureView {
    let mut cells = vec![0u16; (n * n) as usize];
    for (k, t) in tiles.iter().enumerate() {
        cells[(t.z * n + t.x) as usize] = u16::try_from(k + 1).expect("höchstens 65.535 Kacheln");
    }
    let descriptor = wgpu::TextureDescriptor {
        label: Some("sim index"),
        size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R16Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    };
    let texture = init.device.texture_with(init.queue, &descriptor, bytemuck::cast_slice(&cells));
    texture.create_view(&Default::default())
}

impl Shares {
    fn new(device: &wgpu::Device, tiles: &[SimTile], n: u32) -> Shares {
        let texture = device.texture_own(&wgpu::TextureDescriptor {
            label: Some("sim share"),
            size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let n = n as usize;
        let mut taken = vec![false; n * n];
        tiles.iter().for_each(|t| taken[t.z as usize * n + t.x as usize] = true);
        let around = |v: u32| (v as usize).saturating_sub(1)..(v as usize + 2).min(n);
        let rim = |(k, t): (usize, &SimTile)| -> Vec<(usize, u32)> {
            around(t.z).flat_map(|z| around(t.x).map(move |x| (z * n + x, k as u32))).collect()
        };
        let rim = tiles.iter().enumerate().flat_map(rim).filter(|c| !taken[c.0]).collect();
        Shares { texture, rim, age: vec![0.0; tiles.len()], shown: vec![0; n * n] }
    }

    /// Lädt die Anteile hoch, wenn sie sich geändert haben. `near` sagt je Kachel, wie weit
    /// sie in Reichweite liegt (0…1), `soon`, dass der Fluss gleich zu sehen sein soll.
    fn update(&mut self, queue: &wgpu::Queue, tiles: &[SimTile], near: impl Fn(&SimTile) -> f32, soon: bool) {
        let size = self.texture.size();
        let mut now = vec![0u8; self.shown.len()];
        let cell = |t: &SimTile| (t.z * size.width + t.x) as usize;
        for (t, &age) in tiles.iter().zip(&self.age) {
            now[cell(t)] = (255.0 * near(t) * settled(t.kind, age, soon)).round() as u8;
        }
        for &(c, k) in &self.rim {
            now[c] = now[c].max(now[cell(&tiles[k as usize])]);
        }
        if now == self.shown {
            return;
        }
        let rows = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.width), rows_per_image: None };
        queue.write_texture(self.texture.as_image_copy(), &now, rows, size);
        self.shown = now;
    }
}

/// Wie weit eine Kachel eingelaufen ist: der Fluss trägt nach ein paar Sekunden Schaum, die
/// Dünung muss erst vom Außenrand bis an den Strand kommen. Nach einem Durchstich (`soon`)
/// zählt der Fluss sofort: die Schlammfahne zieht in den ersten Sekunden los.
fn settled(kind: u32, age: f32, soon: bool) -> f32 {
    match (kind & 2 > 0, soon) {
        (true, _) => smoothstep(4.0, 7.0, age),
        (false, false) => smoothstep(1.5, 4.0, age),
        (false, true) => smoothstep(0.2, 1.2, age),
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Reichweite, in der höchstens `most` der Kacheln `(Nummer, Abstand)` liegen, nie über `far`.
fn reach(seen: &[(u32, f32)], far: f32, most: usize) -> f32 {
    let mut near: Vec<f32> = seen.iter().map(|t| t.1).filter(|&d| d < far).collect();
    if near.len() <= most {
        return far;
    }
    *near.select_nth_unstable_by(most, f32::total_cmp).1
}

/// Arbeit eines Bilds: Zeit, auf der es beginnt, und Zahl der Schritte. Schritte mal
/// `tiles` bleiben unter `budget` (0 = ohne Deckel), einer ist es immer.
fn plan(time: f64, now: f64, tiles: u32, budget: u32) -> (f64, u32) {
    let (start, most) = match budget {
        0 => (time, u32::MAX),
        _ => (time.max(now - MAX_LAG), (budget / tiles.max(1)).max(1)),
    };
    (start, (((now - start) / DT).round().max(0.0) as u32).min(most))
}

fn storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUDGET: u32 = 18_000;

    /// Fährt Bilder der Länge `frame` ab; Ergebnis: höchste Arbeit je Bild und Rückstand.
    fn run(frame: f64, tiles: u32, budget: u32) -> (u32, f64) {
        let (mut time, mut now, mut most) = (0.0, 0.0, 0);
        for _ in 0..200 {
            now += frame;
            let (start, steps) = plan(time, now, tiles, budget);
            assert!(start >= time && steps >= 1, "die Uhr läuft vorwärts");
            time = start + steps as f64 * DT;
            most = most.max(steps * tiles);
        }
        (most, now - time)
    }

    #[test]
    fn reach_never_takes_more_tiles_than_fit() {
        let seen: Vec<(u32, f32)> = (0..1000).map(|k| (k, ((k * 377) % 1000) as f32)).collect();
        let within = |r: f32| seen.iter().filter(|t| t.1 < r).count();
        assert_eq!(reach(&seen, 300.0, 500), 300.0);
        assert_eq!(within(reach(&seen, 2000.0, 500)), 500);
        assert_eq!(within(reach(&seen, 2000.0, 1000)), 1000);
        assert_eq!(reach(&[], 40.0, 500), 40.0);
    }

    #[test]
    fn work_per_frame_is_bounded_however_long_the_gap() {
        // Schnelle Bilder: jeder Schritt wird gerechnet.
        let (work, lag) = run(1.0 / 60.0, 1000, BUDGET);
        assert!(work == 3000 && lag.abs() < DT, "{work} {lag}");
        // Lange Bilder und volle Welt: gleiche Arbeit, der Rückstand wächst nicht.
        for (frame, tiles) in [(0.05, 6000), (0.9, 100), (1.5, 6000), (30.0, 6000), (0.05, 12_000)] {
            let (work, lag) = run(frame, tiles, BUDGET);
            assert!(work <= BUDGET && lag <= MAX_LAG + 1e-9, "{frame} s, {tiles} Kacheln: {work} {lag}");
        }
        // Ein Schritt bleibt auch, wo er den Deckel sprengt: sonst stünde das Wasser.
        assert_eq!(plan(0.0, 1.0, 50_000, BUDGET).1, 1);
        // Ohne Deckel (Standbild, Film) läuft alles nach.
        assert_eq!(plan(-8.0, 0.0, 12_000, 0), (-8.0, 1440));
    }
}
