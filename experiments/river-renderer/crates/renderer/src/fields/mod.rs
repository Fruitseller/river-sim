//! Weltfelder: das Register benannter Texturen (`FieldStore`) und die Stufe
//! `fields`, die abgeleitete Felder rechnet (`FieldStage`).
//!
//! - Feld des Exports lesen: `init.fields.get("sim_area")?` lädt den Puffer beim
//!   ersten Zugriff als Textur hoch; `init.fields.group(&["color", "cover"])?`
//!   liefert gleich Layout und Bind-Group (Bindung k = k-ter Name).
//! - Abgeleitetes Feld: Modul hier, in `new` die Textur anlegen und mit
//!   `init.fields.register(name, …)` eintragen, in `record` rechnen. Spätere
//!   Erzeuger und alle Pässe finden es unter dem Namen.

pub mod aue;
mod fade;
pub mod height;
pub mod lift;
pub mod light;
pub mod live;
pub mod local;
pub mod past_water;
pub mod relief;
pub mod rest;
pub mod synth;
pub mod water;
pub mod wind;

use crate::memory::Tracked;
use crate::programs::Reused;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Context, bail, ensure};
use scene::DType;
use wgpu::TextureFormat as F;

use crate::frame::{FrameCtx, PassInit, tex_entry};
use crate::switches::Switch;

/// Schalter aller Feld-Erzeuger.
pub const SWITCHES: &[&[Switch]] = &[
    water::SWITCHES,
    aue::SWITCHES,
    height::SWITCHES,
    synth::SWITCHES,
    relief::SWITCHES,
    wind::SWITCHES,
    lift::SWITCHES,
    light::SWITCHES,
];

/// Die Stufe `fields`: Erzeuger in fester Reihenfolge.
pub struct FieldStage {
    height: height::HeightField,
    height_dirty: Dirty,
    /// Fels, Normale, Verdeckung und Material des Geländes; trägt `surface_top` ein.
    relief: relief::Relief,
    shelter: wind::Shelter,
    ahead: Cell<Ahead>,
    /// Zuletzt (`record_light`): liest alle anderen Felder, auch `crown` der Vegetation.
    light: light::LightField,
}

/// Der fertige Boden: trägt `height`, `surface_top` und die `relief_*`-Felder ein. Vor
/// dem Bewuchs, der darauf steht, und vor dem Licht.
pub struct Ground {
    height: height::HeightField,
    relief: relief::Relief,
}

impl Ground {
    pub fn new(init: &PassInit) -> anyhow::Result<Ground> {
        Ok(Ground { height: height::HeightField::new(init)?, relief: relief::Relief::new(init)? })
    }
}

/// Wie weit `FieldStage::advance` ist.
#[derive(Clone, Copy, PartialEq)]
enum Ahead {
    Start,
    Height,
    Relief,
    Done,
}

impl FieldStage {
    pub fn new(init: &PassInit, ground: Ground) -> anyhow::Result<FieldStage> {
        Ok(FieldStage {
            height: ground.height,
            height_dirty: Dirty::on(height::DEPENDS),
            relief: ground.relief,
            shelter: wind::Shelter::new(init)?,
            ahead: Cell::new(Ahead::Start),
            light: light::LightField::new(init)?,
        })
    }

    /// Gruppe 1 (`common/surface.wgsl`).
    pub fn surface(&self) -> &wgpu::BindGroup {
        &self.height.surface
    }

    /// Woraus das Gelände gezeichnet wird, für den nächsten Stand.
    pub fn drawn(&self) -> relief::Drawn {
        self.relief.drawn(&self.height.height)
    }

    pub fn relief(&self) -> &relief::Relief {
        &self.relief
    }

    /// Rinnen und Grate, für den nächsten Stand.
    pub fn shape(&self) -> synth::ShapeCarry {
        self.height.shape()
    }

    /// Gruppe 4 (`common/light_fields.wgsl`).
    pub fn light(&self) -> &light::LightField {
        &self.light
    }

    /// Der Übergang vom vorigen Stand ist zu Ende: gibt frei, was das Licht von ihm hält.
    pub fn release_then(&mut self) {
        self.light.release_then();
    }

    /// Neue interne Auflösung: nur das Luft-Volumen hängt am Bild.
    pub fn resize(&mut self, device: &wgpu::Device, targets: &crate::targets::Targets) {
        self.light.resize(device, targets);
    }

    /// Rechnet Höhe und Fels eines noch nicht gezeigten Stands in Scheiben von höchstens rund
    /// `ms` Millisekunden GPU, je Aufruf eine. `true`: beides steht, `record` rechnet es nicht
    /// noch einmal.
    pub fn advance(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, ms: f32) -> bool {
        let next = match self.ahead.get() {
            stage @ (Ahead::Start | Ahead::Height) => {
                self.height_dirty.check(ctx, false);
                let texels = (ms * synth::TEXELS_PER_MS) as u64;
                if self.height.record(encoder, ctx, stage == Ahead::Start, Some(texels)) {
                    Ahead::Relief
                } else {
                    Ahead::Height
                }
            }
            Ahead::Relief if self.relief.advance(encoder, ctx, ms) => Ahead::Done,
            stage => stage,
        };
        self.ahead.set(next);
        next == Ahead::Done
    }

    /// Läuft jedes Bild; wer nur bei neuem Stand rechnet, fragt seinen `Dirty`.
    /// Liefert, ob das Gelände oder sein Fels neu ist (für `record_light`).
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) -> bool {
        self.shelter.glide_flow(encoder, ctx);
        if ctx.world_dirty && self.ahead.replace(Ahead::Start) == Ahead::Done {
            // Schon vorausgerechnet; nur seither geänderte Schalter und die Kamera zählen.
            let quiet = FrameCtx { world_dirty: false, ..*ctx };
            let height = self.height.record(encoder, &quiet, self.height_dirty.check(&quiet, false), None);
            self.relief.record(encoder, &quiet, height);
            return true;
        }
        let height = self.height.record(encoder, ctx, self.height_dirty.check(ctx, false), None);
        self.relief.record(encoder, ctx, height)
    }

    pub fn record_light(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &FrameCtx,
        height: bool,
        trees: &crate::passes::vegetation::VegetationPass,
    ) {
        self.shelter.record(encoder, ctx, height);
        self.light.record(encoder, ctx, height, trees);
    }
}

/// Merkt sich, mit welchen Werten SEINER Schalter ein Erzeuger zuletzt
/// gerechnet hat: `exposure` oder `debug_view` lassen die Weltfelder stehen.
pub struct Dirty {
    names: Vec<&'static str>,
    /// `None` = noch nie gefragt. Eine leere Liste hieße für einen Erzeuger ohne Schalter
    /// „unverändert“, und er rechnete nie, wenn der Weltstand schon vorausgerechnet ist.
    seen: RefCell<Option<Vec<f32>>>,
}

impl Dirty {
    pub fn on(names: &[&'static str]) -> Dirty {
        Dirty { names: names.to_vec(), seen: Default::default() }
    }

    /// Alle Schalter, die das Modul deklariert.
    pub fn of(switches: &[Switch]) -> Dirty {
        Dirty { names: switches.iter().map(|s| s.name).collect(), seen: Default::default() }
    }

    /// Neu rechnen? Ja bei neuem Weltstand, geändertem Schalter oder wenn ein
    /// gelesenes Feld eben neu gerechnet wurde (`upstream`).
    pub fn check(&self, ctx: &FrameCtx, upstream: bool) -> bool {
        let now: Vec<f32> = self.names.iter().map(|n| ctx.switches.get(n)).collect();
        let changed = self.seen.borrow().as_ref() != Some(&now);
        *self.seen.borrow_mut() = Some(now);
        ctx.world_dirty || upstream || changed
    }
}

/// Eine Feld-Textur mit ihrer Weltabdeckung.
#[derive(Clone)]
pub struct Field {
    pub texture: wgpu::Texture,
    /// Ganze Textur (alle Mip-Stufen).
    pub view: wgpu::TextureView,
    /// Für `world_to_field_uv`: Ecke x, Ecke z, 1/Kante, Kante (Welt).
    pub rect: [f32; 4],
}

impl Field {
    pub fn new(texture: wgpu::Texture, rect: [f32; 4]) -> Field {
        Field { view: texture.create_view(&Default::default()), texture, rect }
    }
}

/// Abdeckung der Sim-Raster: Zelle k ist Texel k mit Mitte (k + ½)/n, die
/// Texturkante liegt also eine halbe Zelle VOR `grid_origin`. Jedes Feld mit
/// dieser Abdeckung (auch `height`, `amplify_*`) liest man über `sim_uv`.
pub fn world_rect(w: &scene::World) -> [f32; 4] {
    let edge = w.n as f32 * w.cell;
    [w.grid_origin[0] - 0.5 * w.cell, w.grid_origin[1] - 0.5 * w.cell, 1.0 / edge, edge]
}

pub struct FieldStore {
    device: wgpu::Device,
    queue: wgpu::Queue,
    scene: Arc<scene::Scene>,
    fields: RefCell<BTreeMap<String, Field>>,
    /// Listen, die kein Raster sind (z. B. `sim_tiles`), als Rohbytes.
    lists: RefCell<BTreeMap<String, Arc<[u8]>>>,
    /// Dasselbe wie die Texturen `opening` und `drift`, für die CPU; `None`, wo im Übergang nichts wandert.
    opening: RefCell<Option<local::Opening>>,
    /// Zeit in `create_texture_with_data` (s), s. `upload_ms`.
    uploading: Cell<f64>,
}

impl FieldStore {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, scene: Arc<scene::Scene>) -> FieldStore {
        crate::memory::cpu("Szene des Renderers", scene.buffers.values().map(|b| b.bytes.len()).sum());
        FieldStore {
            device: device.clone(),
            queue: queue.clone(),
            scene,
            fields: Default::default(),
            lists: Default::default(),
            opening: Default::default(),
            uploading: Default::default(),
        }
    }

    /// Dauer aller Uploads bisher (ms, CPU-Seite).
    pub fn upload_ms(&self) -> f64 {
        self.uploading.get() * 1e3
    }

    /// Textur anlegen und füllen, `bytes` Mip für Mip.
    fn texture(&self, desc: &wgpu::TextureDescriptor, bytes: &[u8]) -> wgpu::Texture {
        let since = std::time::Instant::now();
        let texture = self.device.texture_with(&self.queue, desc, bytes);
        self.uploading.set(self.uploading.get() + since.elapsed().as_secs_f64());
        texture
    }

    /// Abgeleitetes Feld eintragen (ersetzt ein gleichnamiges).
    pub fn register(&self, name: &str, field: Field) {
        self.fields.borrow_mut().insert(name.into(), field);
    }

    /// Fertig gerechnete Texel hochladen und eintragen; `bytes` Mip für Mip.
    pub fn create(&self, name: &str, size: [usize; 2], mips: u32, format: F, bytes: &[u8], rect: [f32; 4]) {
        let texture = self.texture(
            &wgpu::TextureDescriptor {
                label: Some(name),
                size: wgpu::Extent3d { width: size[0] as u32, height: size[1] as u32, depth_or_array_layers: 1 },
                mip_level_count: mips,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            bytes,
        );
        self.register(name, Field::new(texture, rect));
    }

    pub fn set_opening(&self, opening: Option<local::Opening>) {
        self.opening.replace(opening);
    }

    pub fn opening(&self) -> Option<local::Opening> {
        self.opening.borrow().clone()
    }

    /// Liste eintragen bzw. holen (leer, wenn es sie nicht gibt).
    pub fn register_list<T: bytemuck::NoUninit>(&self, name: &str, items: &[T]) {
        self.lists.borrow_mut().insert(name.into(), bytemuck::cast_slice(items).into());
    }

    pub fn list<T: bytemuck::Pod>(&self, name: &str) -> Vec<T> {
        self.lists.borrow().get(name).map_or_else(Vec::new, |b| bytemuck::pod_collect_to_vec(b))
    }

    /// Ist das Feld eingetragen?
    pub fn registered(&self, name: &str) -> bool {
        self.fields.borrow().contains_key(name)
    }

    /// Eingetragenes Feld oder der gleichnamige 2D-Puffer des Exports.
    pub fn get(&self, name: &str) -> anyhow::Result<Field> {
        if let Some(f) = self.fields.borrow().get(name) {
            return Ok(f.clone());
        }
        let field = self.upload(name).with_context(|| format!("Feld `{name}`"))?;
        self.register(name, field.clone());
        Ok(field)
    }

    fn upload(&self, name: &str) -> anyhow::Result<Field> {
        let b = self.scene.buffer(name)?;
        ensure!(b.shape.len() >= 2 && b.shape.len() <= 3, "Form {:?} ist kein Raster", b.shape);
        let comps = b.shape.get(2).copied().unwrap_or(1);
        let format = format_of(b.dtype, comps, &b.source)?;
        let texture = self.texture(
            &wgpu::TextureDescriptor {
                label: Some(name),
                size: wgpu::Extent3d { width: b.shape[1] as u32, height: b.shape[0] as u32, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            &b.bytes,
        );
        Ok(Field::new(texture, world_rect(&self.scene.manifest.world)))
    }

    /// Bind-Group nur aus Feldern, Bindung k = `names[k]`, für Gruppe 3. Der
    /// WGSL-Typ folgt dem Format: Float/Unorm `texture_2d<f32>`, `*Uint` `<u32>`, `*Sint` `<i32>`.
    pub fn group(&self, names: &[&str]) -> anyhow::Result<(wgpu::BindGroupLayout, wgpu::BindGroup)> {
        let fields = names.iter().map(|n| self.get(n)).collect::<anyhow::Result<Vec<_>>>()?;
        let label = names.join(" ");
        let entries: Vec<_> = fields.iter().enumerate().map(|(k, f)| f.layout_entry(k as u32)).collect();
        let layout =
            self.device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(&label), entries: &entries });
        let entries: Vec<_> = fields.iter().enumerate().map(|(k, f)| f.entry(k as u32)).collect();
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(&label),
            layout: &layout,
            entries: &entries,
        });
        Ok((layout, group))
    }
}

impl Field {
    /// Layout-Eintrag zum Lesen; für Gruppen, die Felder mit anderem mischen.
    pub fn layout_entry(&self, binding: u32) -> wgpu::BindGroupLayoutEntry {
        let features = Some(wgpu::Features::FLOAT32_FILTERABLE);
        let ty = self.texture.format().sample_type(None, features).expect("Farbformat");
        tex_entry(binding, ty)
    }

    pub fn entry(&self, binding: u32) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(&self.view) }
    }
}

/// Texturformat eines Puffers. u8 aus dem Frame/Godot sind Anteile (Unorm), u8
/// aus dem Sim-Export Klassen und Masken (Uint). Auch `color` ist Unorm: Godots
/// `color_tex` trägt kein `source_color`, die Bytes gelten dort linear.
fn format_of(dtype: DType, comps: usize, source: &str) -> anyhow::Result<F> {
    Ok(match (dtype, comps) {
        (DType::F32, 1) => F::R32Float,
        (DType::F32, 2) => F::Rg32Float,
        (DType::F32, 4) => F::Rgba32Float,
        (DType::F16, 1) => F::R16Float,
        (DType::F16, 2) => F::Rg16Float,
        (DType::F16, 4) => F::Rgba16Float,
        (DType::U8, 1) if source == "sim" => F::R8Uint,
        (DType::U8, 1) => F::R8Unorm,
        (DType::U8, 2) => F::Rg8Unorm,
        (DType::U8, 4) => F::Rgba8Unorm,
        (DType::U16, 1) => F::R16Uint,
        (DType::I32, 1) => F::R32Sint,
        (DType::U32, 1) => F::R32Uint,
        _ => bail!("kein Texturformat für {dtype:?} × {comps}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_follow_meaning() {
        assert_eq!(format_of(DType::U8, 4, "frame").unwrap(), F::Rgba8Unorm);
        assert_eq!(format_of(DType::U8, 1, "sim").unwrap(), F::R8Uint);
        assert!(format_of(DType::F32, 3, "sim").is_err());
    }

    #[test]
    fn cell_centers_are_texel_centers() {
        let w = scene::World {
            seed: 0,
            year: 0.0,
            n: 720,
            world_size: 112.4789,
            sea_level: 0.15,
            height_scale: 24.0,
            height_floor: 0.0,
            height_ceiling: 1.0,
            grid_origin: [-56.23945, -56.23945],
            cell: 0.156_437_97,
            axes: String::new(),
        };
        let r = world_rect(&w);
        for k in [0.0f32, 359.0, 719.0] {
            let uv = (w.grid_origin[0] + k * w.cell - r[0]) * r[2];
            assert!((uv * 720.0 - (k + 0.5)).abs() < 1e-3, "{k}: {uv}");
        }
    }
}
