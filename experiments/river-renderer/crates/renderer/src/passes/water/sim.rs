//! Strömungssimulation (Entwurf § 4.2 „Strömungsfenster", hier ohne Fenster): die
//! Flachwassergleichungen auf dem gezeichneten Bett, auf den Kacheln aus
//! `scene::channel` (alle Flüsse ab fünf Texeln Breite und der Küstenstreifen).
//! Quellen und Ränder folgen dem analytischen Feld (`Ground::hold`), dazwischen
//! ist die Strömung frei; Reibung und eine schwache Bindung (`water_sim_bind`)
//! halten Abfluss und Spiegel der Sim.
//!
//! Zeit: feste Schritte `DT` bis zur Zeit des Bilds. Springt sie (Start, Schalter,
//! Einzelbild), läuft die Simulation `water_sim_warmup` Sekunden ein; ein Standbild
//! hängt damit nur von seiner Zeit ab.

use std::cell::Cell;

use glam::{Vec2, Vec3};
use scene::channel::{SIM_TILE, SimTile};
use wgpu::util::DeviceExt;

use crate::fields::Field;
use crate::frame::{self, FrameCtx, PassInit, storage_entry, tex_entry};
use crate::targets::HDR_FORMAT;

/// Gegenstück `DT` in sim_common.wgsl.
const DT: f64 = 1.0 / 180.0;
/// Schritte je Transport von Schaum und Farbe (1/60 s).
const STEPS_PER_CARRY: u32 = 3;
/// Zellen je Kachel und Größe von `struct Ground`.
const CELLS: u64 = 256;
const GROUND_BYTES: u64 = 32;

pub struct Sim {
    tiles: Vec<SimTile>,
    rect: [f32; 4],
    res: u32,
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
    pub flow: wgpu::TextureView,
    /// Schaum und Farbstoffe; `carried` sagt, welche der beiden gilt.
    pub tracers: [wgpu::TextureView; 2],
    state: Cell<State>,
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
        if count == 0 || count > device.limits().max_compute_workgroups_per_dimension {
            return Ok(None);
        }
        let tiles = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sim tiles"),
            contents: bytemuck::cast_slice(&list),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let buffer = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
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
        let carry_dt = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sim carry dt"),
            contents: bytemuck::cast_slice(&[0.0f32; 4]),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let level = init.fields.get("water_level")?;
        let res = level.texture.width();
        let dense = |label: &str| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: res, height: res, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            Field::new(texture, level.rect)
        };
        let flow = dense("sim_flow");
        // Für andere Leser: xy Tempo, z Spiegel − W, w 0 außerhalb, sonst 1 + Schaumquelle.
        init.fields.register("sim_flow", flow.clone());
        let flow = flow.view;
        let tracers = [dense("sim_tracers a").view, dense("sim_tracers b").view];
        let quality = init.fields.get("water_quality")?;
        let coast = init.fields.get("coast")?;

        let rw = |binding| storage(binding, false);
        let ro = |binding| storage(binding, true);
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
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

        let publish_layout = layout("sim publish", &[ro(0), ro(1), ro(2), storage_entry(3, HDR_FORMAT), ro(4)]);
        let publish_group = group(
            "sim publish",
            &publish_layout,
            &[
                tiles.as_entire_binding(),
                ground.as_entire_binding(),
                states[0].as_entire_binding(),
                tex(&flow),
                active.as_entire_binding(),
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
                ],
            )
        };
        let module = init.shaders.module(device, "passes/water/sim_carry.wgsl")?;
        let pipeline_layout = init.layouts.world(device, Some(&carry_layout));
        let carry_pipeline = |entry| frame::compute_pipeline(device, &module, &pipeline_layout, entry);
        let carry_groups = [carry_group(0, 1), carry_group(1, 0)];
        Ok(Some(Sim {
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
            tracers,
            state: Default::default(),
        }))
    }

    /// Welche der beiden `tracers` den aktuellen Stand hat.
    pub fn carried(&self) -> usize {
        self.state.get().carried
    }

    /// Rechnet bis zur Zeit des Bilds; `changed` = Bett oder Schalter neu.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, changed: bool) {
        let now = ctx.uniforms.time.x as f64;
        let mut s = self.state.get();
        let gap = s.time.map(|t| now - t);
        // Einlaufen läuft überall, danach nur, was zu sehen ist; der Rest steht
        // und rechnet weiter, sobald er ins Bild kommt.
        let restart = changed || !gap.is_some_and(|g| (-DT..1.0).contains(&g));
        let active: Vec<u32> =
            (0..self.tiles.len() as u32).filter(|&k| restart || self.visible(&self.tiles[k as usize], ctx)).collect();
        if active.is_empty() {
            return;
        }
        ctx.queue.write_buffer(&self.active, 0, bytemuck::cast_slice(&active));
        let tiles = active.len() as u32;
        if restart {
            let warmup = ctx.switches.get("water_sim_warmup").clamp(0.0, 30.0) as f64;
            let start = now - warmup;
            ctx.queue.write_buffer(&self.clock, 0, bytemuck::cast_slice(&[start as f32; 4]));
            ctx.queue.write_buffer(&self.carry_dt, 0, bytemuck::cast_slice(&[(DT * STEPS_PER_CARRY as f64) as f32; 4]));
            let mut pass = ctx.compute(encoder, "water/sim_start");
            pass.set_pipeline(&self.ground);
            pass.set_bind_group(3, &self.core, &[]);
            pass.dispatch_workgroups(tiles, 1, 1);
            pass.set_pipeline(&self.seed);
            pass.set_bind_group(3, &self.carry_groups[0], &[]);
            pass.dispatch_workgroups(tiles, 1, 1);
            drop(pass);
            s = State { time: Some(start), steps: 0, carried: 1 };
        }
        let mut time = s.time.unwrap_or(now);
        let mut pass = ctx.compute(encoder, "water/sim");
        while time + 0.5 * DT < now {
            pass.set_bind_group(3, &self.core, &[]);
            for stage in &self.stages {
                pass.set_pipeline(stage);
                pass.dispatch_workgroups(tiles, 1, 1);
            }
            pass.set_pipeline(&self.tick);
            pass.dispatch_workgroups(1, 1, 1);
            time += DT;
            s.steps += 1;
            if s.steps.is_multiple_of(STEPS_PER_CARRY as u64) {
                self.publish(&mut pass, tiles);
                pass.set_pipeline(&self.carry);
                pass.set_bind_group(3, &self.carry_groups[s.carried], &[]);
                pass.dispatch_workgroups(tiles, 1, 1);
                s.carried = 1 - s.carried;
            }
        }
        self.publish(&mut pass, tiles);
        s.time = Some(time);
        self.state.set(s);
    }

    fn publish(&self, pass: &mut wgpu::ComputePass<'_>, tiles: u32) {
        pass.set_pipeline(&self.publish.0);
        pass.set_bind_group(3, &self.publish.1, &[]);
        pass.dispatch_workgroups(tiles, 1, 1);
    }

    /// Kugel um die Kachel gegen das Blickfeld, mit einer Kachel Rand.
    fn visible(&self, t: &SimTile, ctx: &FrameCtx) -> bool {
        let edge = self.rect[3] * SIM_TILE as f32 / self.res as f32;
        let xz = Vec2::new(self.rect[0], self.rect[1]) + (Vec2::new(t.x as f32, t.z as f32) + 0.5) * edge;
        let clip = ctx.uniforms.view_proj * Vec3::new(xz.x, t.level, xz.y).extend(1.0);
        // Abstand zu den Seitenebenen: Radius quer im Clip-Raum.
        let r = 2.2 * edge * Vec2::new(ctx.uniforms.proj.x_axis.x, ctx.uniforms.proj.y_axis.y).abs().max_element();
        clip.w > -2.0 * edge && clip.x.abs() < clip.w + r && clip.y.abs() < clip.w + r
    }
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
