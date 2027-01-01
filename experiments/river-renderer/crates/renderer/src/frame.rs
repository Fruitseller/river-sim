//! Gemeinsame Typen aller Pässe: Frame-Uniforms (Kamera, Sonne, Zeit,
//! Viewport, Welt), Bind-Group-Layouts und Pipeline-Helfer. Render-Ziele und
//! Klassen-IDs stehen in `targets.rs`, Weltfelder in `fields/`.
//!
//! Feste Gruppen (WGSL-Gegenstück in `shaders/common/`):
//! - 0 `frame.wgsl`: Uniforms, Schalter, Sampler (immer).
//! - 1 `surface.wgsl`: abgeleitete Geländehöhe (immer außer in ihrem Erzeuger),
//!   dazu `channel.wgsl` (Wasserspiegel, Gerinne, Strömung), `aue.wgsl` (Geschichte
//!   der Aue), `wind.wgsl`, `lift.wgsl` und `live.wgsl` (Übergang der Stände).
//! - 2 `gbuffer_read.wgsl`: Bild lesen (alle Stufen nach `geometry`).
//! - 3 eigene Bindungen des Moduls (Felder über `Field::layout_entry` und `Field::entry`).
//! - 4 `light_fields.wgsl`: Licht-Felder (alle Stufen nach `geometry`).
//!
//! `FrameUniforms` spiegelt `struct Frame` Feld für Feld; ein neues Feld kommt in beide, hinten an.

use crate::memory::Tracked;
use crate::programs::Reused;
use glam::{Mat4, Vec2, Vec4};

use crate::camera::Camera;
use crate::fields::FieldStore;
use crate::shader::ShaderLib;
use crate::switches::{MAX_SWITCHES, Switches};
use crate::targets::{DEPTH_FORMAT, Targets, gbuffer_targets};
use crate::timer::GpuTimer;

/// Spiegel von `struct Frame` in `shaders/common/frame.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FrameUniforms {
    pub view: Mat4,
    /// Mit Sub-Pixel-Jitter; damit wird gerastert und zurückgerechnet.
    pub proj: Mat4,
    pub view_proj: Mat4,
    pub inv_view: Mat4,
    pub inv_proj: Mat4,
    pub inv_view_proj: Mat4,
    /// view_proj des Vorbilds OHNE Jitter; im ersten Bild = `view_proj_stable`.
    pub prev_view_proj: Mat4,
    /// xyz Kameraposition, w near.
    pub camera_pos: Vec4,
    /// x far, y fov_y (rad), z Seitenverhältnis, w über 1 = langsame GPU: Eile im Übergang
    /// (`early` in common/lift.wgsl), weniger Proben in Dunst und Tonwerten.
    pub camera: Vec4,
    /// xyz Richtung ZUR Sonne (normiert), w Schranke der Verschiebung des Geländes (`common/lift.wgsl`).
    pub sun_dir: Vec4,
    /// rgb Farbe × Energie, w 1 / Bildhöhe für Detailstufen (`lod_texel`).
    pub sun_color: Vec4,
    /// Breite, Höhe, 1/Breite, 1/Höhe (Pixel des internen Ziels).
    pub viewport: Vec4,
    /// x Sekunden, y dt, z Bildnummer, w schon gemittelte Bilder (`accumulate`).
    pub time: Vec4,
    /// x height_scale, y sea_level (Sim), z cell, w n.
    pub world: Vec4,
    /// x origin.x, y origin.z, z world_size, w Meeresspiegel in Welt-Y.
    pub grid: Vec4,
    /// view_proj ohne Jitter (Bewegungsvektoren).
    pub view_proj_stable: Mat4,
    /// xy Jitter dieses Bilds in Pixeln (x rechts, y unten), z Mip-Versatz bei
    /// Hochskalierung (log2 `render_scale`, sonst 0), w 1 = Vorbild gültig.
    pub jitter: Vec4,
    /// rgb Umgebungslicht (Farbe × Energie aus `light.ambient`), w 1 = Striche seit der Übernahme
    /// (`fields::lift`), sonst 0.
    pub ambient: Vec4,
    /// Weltabdeckung aller Sim-Raster-Felder und von `height`: xy Ecke (xz), z 1/Kante, w Kante.
    pub field_rect: Vec4,
    /// Übergang vom vorigen Stand (`Renderer::continue_from`): x jetzt, y im Vorbild,
    /// 0 = Form des alten, 1 = kein Übergang; z größtes |V| (`fields::lift`), w Wasser unterwegs (`fields::live`).
    pub settle: Vec4,
}

/// Was zur Laufzeit je Bild in die Uniforms geht.
pub struct FrameInput<'a> {
    pub camera: &'a Camera,
    pub size: [u32; 2],
    /// Ausgabegröße, für das Seitenverhältnis: Das der internen Größe ist gerundet und änderte
    /// sich mit der geregelten Auflösung.
    pub output: [u32; 2],
    pub time: f32,
    pub dt: f32,
    pub frame_index: u32,
    pub prev_view_proj: Option<Mat4>,
    /// Sub-Pixel-Versatz in Pixeln, je Achse −0,5…0,5.
    pub jitter: Vec2,
    /// Schon gemittelte Bilder (`rr shot --accumulate`), sonst 0.
    pub accumulated: u32,
}

/// Glied `i` der Halton-Folge zur Basis `base`, in 0…1.
pub fn halton(mut i: u32, base: u32) -> f32 {
    let (mut f, mut r) = (1.0, 0.0);
    while i > 0 {
        f /= base as f32;
        r += f * (i % base) as f32;
        i /= base;
    }
    r
}

/// Sub-Pixel-Versatz des Bilds `k`: Halton (2, 3), zentriert auf 0.
pub fn halton_jitter(k: u32) -> Vec2 {
    Vec2::new(halton(k + 1, 2) - 0.5, halton(k + 1, 3) - 0.5)
}

/// Verschiebt das gerasterte Bild um `jitter` Pixel (x rechts, y unten).
pub fn jittered(proj: Mat4, jitter: Vec2, size: [u32; 2]) -> Mat4 {
    let ndc = glam::Vec3::new(2.0 * jitter.x / size[0] as f32, -2.0 * jitter.y / size[1] as f32, 0.0);
    Mat4::from_translation(ndc) * proj
}

impl FrameUniforms {
    pub fn new(scene: &scene::Manifest, input: &FrameInput) -> FrameUniforms {
        let [w, h] = input.size;
        let aspect = input.output[0] as f32 / input.output[1] as f32;
        let cam = input.camera;
        let view = cam.view();
        let view_proj_stable = cam.proj(aspect) * view;
        let proj = jittered(cam.proj(aspect), input.jitter, input.size);
        let view_proj = proj * view;
        let wld = &scene.world;
        let l = &scene.light;
        let sun = glam::Vec3::from(l.sun_direction).normalize_or(glam::Vec3::Y);
        FrameUniforms {
            view,
            proj,
            view_proj,
            inv_view: view.inverse(),
            inv_proj: proj.inverse(),
            inv_view_proj: view_proj.inverse(),
            prev_view_proj: input.prev_view_proj.unwrap_or(view_proj_stable),
            camera_pos: cam.position().extend(cam.near),
            camera: Vec4::new(cam.far, cam.fov_y, aspect, 1.0),
            sun_dir: sun.extend(0.0),
            sun_color: (glam::Vec3::from(l.sun_rgb()) * l.sun_energy).extend(0.0),
            viewport: Vec4::new(w as f32, h as f32, 1.0 / w as f32, 1.0 / h as f32),
            time: Vec4::new(input.time, input.dt, input.frame_index as f32, input.accumulated as f32),
            world: Vec4::new(wld.height_scale, wld.sea_level, wld.cell, wld.n as f32),
            grid: Vec4::new(wld.grid_origin[0], wld.grid_origin[1], wld.world_size, wld.sea_level * wld.height_scale),
            view_proj_stable,
            jitter: input.jitter.extend(0.0).extend(0.0),
            ambient: glam::Vec3::from(l.ambient_rgb()).extend(0.0),
            field_rect: Vec4::from(crate::fields::world_rect(wld)),
            settle: Vec4::new(1.0, 1.0, 0.0, 0.0),
        }
    }
}

/// Die gemeinsamen Bind-Group-Layouts (Gruppen 0–2 und 4).
pub struct Layouts {
    pub frame: wgpu::BindGroupLayout,
    pub surface: wgpu::BindGroupLayout,
    /// Gruppe 1 im Erzeuger der Höhe: nur Wasser (`channel.wgsl`), Aue (`aue.wgsl`) und `delta`.
    pub channel: wgpu::BindGroupLayout,
    /// Bild lesen, s. `Targets::read_*`.
    pub image: wgpu::BindGroupLayout,
    /// Licht-Felder, s. `fields::light`.
    pub light: wgpu::BindGroupLayout,
}

pub const ALL: wgpu::ShaderStages = wgpu::ShaderStages::VERTEX_FRAGMENT.union(wgpu::ShaderStages::COMPUTE);
/// Textur, die der Shader gefiltert liest.
pub const FLOAT: wgpu::TextureSampleType = wgpu::TextureSampleType::Float { filterable: true };

pub fn tex_entry(binding: u32, sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: ALL,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// Textur-Array, gefiltert gelesen.
pub fn array_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        ty: wgpu::BindingType::Texture {
            sample_type: FLOAT,
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        ..tex_entry(binding, FLOAT)
    }
}

/// Filternder Sampler.
pub fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: ALL,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

/// Ganzer Puffer, sichtbar für `visibility`.
pub fn buffer_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BufferBindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

impl Layouts {
    pub fn new(device: &wgpu::Device) -> Layouts {
        let bgl = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        Layouts {
            frame: bgl(
                "frame",
                &[
                    buffer_entry(0, ALL, wgpu::BufferBindingType::Uniform),
                    buffer_entry(1, ALL, wgpu::BufferBindingType::Uniform),
                    sampler_entry(2),
                    wgpu::BindGroupLayoutEntry {
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                        ..sampler_entry(3)
                    },
                ],
            ),
            // 10 ist frei, 18 gehört zu `channel`.
            surface: bgl(
                "surface",
                &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 19]
                    .map(|b| tex_entry(b, if b == 14 { wgpu::TextureSampleType::Uint } else { FLOAT })),
            ),
            // 18 liest nur `delta_relief` (fields/height.wgsl).
            channel: bgl("channel", &[2, 3, 4, 5, 6, 7, 18].map(|b| tex_entry(b, FLOAT))),
            image: bgl(
                "image",
                &[
                    tex_entry(0, FLOAT),
                    tex_entry(1, FLOAT),
                    tex_entry(2, wgpu::TextureSampleType::Uint),
                    tex_entry(3, FLOAT),
                    tex_entry(4, wgpu::TextureSampleType::Depth),
                    tex_entry(5, FLOAT),
                ],
            ),
            light: crate::fields::light::light_layout(device),
        }
    }

    /// Erzeuger der Geländehöhe selbst: Gruppen 0 und 3, in Gruppe 1 nur Wasser,
    /// Aue und `delta` (die ganze Gruppe läse, was er schreibt).
    pub fn height_producer(&self, device: &wgpu::Device, own: &wgpu::BindGroupLayout) -> wgpu::PipelineLayout {
        pipeline_layout(device, &[Some(&self.frame), Some(&self.channel), None, Some(own)])
    }

    /// Stufen `fields` und `geometry`: Gruppen 0, 1 und optional eine eigene Gruppe 3.
    pub fn world(&self, device: &wgpu::Device, own: Option<&wgpu::BindGroupLayout>) -> wgpu::PipelineLayout {
        pipeline_layout(device, &[Some(&self.frame), Some(&self.surface), None, own])
    }

    /// Erzeuger der Licht-Felder: wie `world`, dazu Gruppe 4 ohne die eigenen Ziele.
    pub fn light_producer(&self, device: &wgpu::Device, own: &wgpu::BindGroupLayout) -> wgpu::PipelineLayout {
        pipeline_layout(device, &[Some(&self.frame), Some(&self.surface), None, Some(own), Some(&self.light)])
    }

    /// Stufen `light`, `forward`, `air`, `post`: Gruppen 0–2, 4 und optional eine eigene Gruppe 3.
    pub fn image(&self, device: &wgpu::Device, own: Option<&wgpu::BindGroupLayout>) -> wgpu::PipelineLayout {
        pipeline_layout(device, &[Some(&self.frame), Some(&self.surface), Some(&self.image), own, Some(&self.light)])
    }
}

fn pipeline_layout(device: &wgpu::Device, groups: &[Option<&wgpu::BindGroupLayout>]) -> wgpu::PipelineLayout {
    device.pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: groups,
        immediate_size: 0,
    })
}

/// Uniform-Puffer und Bind-Group der Gruppe 0.
pub struct FrameBindings {
    uniforms: wgpu::Buffer,
    switches: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
}

impl FrameBindings {
    pub fn new(device: &wgpu::Device, layouts: &Layouts) -> FrameBindings {
        let buf = |label, size: usize| {
            device.buffer(label, size as u64, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST)
        };
        let uniforms = buf("frame uniforms", std::mem::size_of::<FrameUniforms>());
        let switches = buf("switches", MAX_SWITCHES * 4);
        let sampler = |label, filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                mag_filter: filter,
                min_filter: filter,
                mipmap_filter: match filter {
                    wgpu::FilterMode::Linear => wgpu::MipmapFilterMode::Linear,
                    wgpu::FilterMode::Nearest => wgpu::MipmapFilterMode::Nearest,
                },
                ..Default::default()
            })
        };
        let linear = sampler("linear clamp", wgpu::FilterMode::Linear);
        let nearest = sampler("nearest clamp", wgpu::FilterMode::Nearest);
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame"),
            layout: &layouts.frame,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: switches.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&linear) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&nearest) },
            ],
        });
        FrameBindings { uniforms, switches, bind_group }
    }

    pub fn update(&self, queue: &wgpu::Queue, u: &FrameUniforms, switches: &Switches) {
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(u));
        queue.write_buffer(&self.switches, 0, bytemuck::cast_slice(&switches.uniform()));
    }
}

/// Tiefentest für Reverse-Z: näher = größer.
pub fn depth_state(write: bool, compare: wgpu::CompareFunction, bias: wgpu::DepthBiasState) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(write),
        depth_compare: Some(compare),
        stencil: wgpu::StencilState::default(),
        bias,
    }
}

/// Was ein Modul beim Anlegen sieht. Angelegt wird neu bei Start, `R` (Shader neu laden) und
/// jedem Weltstand; bei neuer Bildgröße läuft nur `Passes::resize`.
pub struct PassInit<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub shaders: &'a ShaderLib,
    pub layouts: &'a Layouts,
    pub scene: &'a scene::Scene,
    /// Register der Weltfelder (Name → Textur).
    pub fields: &'a FieldStore,
    /// Render-Ziele samt Größe (für eigene bildgroße Texturen).
    pub targets: &'a Targets,
    /// Startwerte; für Schalter, die beim Anlegen gelesen werden (Auflösungen).
    pub switches: &'a Switches,
    /// Vom vorigen Stand derselben Welt; jeder Teil liest seinen und schreibt den neuen.
    pub memory: &'a std::cell::RefCell<scene::Memory>,
    /// Format des Ausgabeziels (nur der letzte Pass schreibt dorthin).
    pub output_format: wgpu::TextureFormat,
    /// GPU-Zustand des vorigen Stands derselben Welt; ohne ihn beginnt alles von vorn.
    pub carry: Option<&'a crate::Carry>,
    /// Die Höhe schon beim Bau rechnen (`Synth::compute`, `HeightField::compute`), `None` = im ersten Bild.
    pub turns: Option<Turns<'a>>,
    /// Sprung der Sim-Höhe gegen dessen Boden (`GroundCarry::step`); ohne Vorgänger keiner.
    pub step: Option<Vec<f32>>,
}

/// GPU-Zeit je Scheibe (ms) auf einem eigenen Faden, der jede abwartet.
pub const ASIDE_MS: f32 = 4.0;

/// Wer beim Bau schon auf der GPU rechnet, holt sich vor jeder Scheibe die Erlaubnis.
pub struct Turns<'a> {
    /// Gruppe 0; ihre Uniforms gelten schon für den neuen Stand.
    pub frame: &'a wgpu::BindGroup,
    /// Wartet, bis die nächste Scheibe dran ist, und sagt, wie viel GPU-Zeit (ms) sie haben darf. `None`: Niemand teilt
    /// ein, nach jeder `ASIDE_MS` wird gewartet. `Err` bricht den Bau ab.
    pub next: &'a dyn Fn() -> anyhow::Result<Option<f32>>,
    /// Misst die Scheiben: Die Zeit aus `next` gilt dann für diese GPU, s. `GpuTimer::rate`. Ein eigener, denn der des
    /// gezeigten Stands gehört dem Faden, der die Bilder zeichnet.
    pub timer: Option<&'a GpuTimer>,
}

impl Turns<'_> {
    /// Wartet auf die nächste Scheibe und reicht ein, was `run` in ihrer Zeit (ms) rechnet; es liefert, was das geschätzt
    /// kostet (ms). Gruppe 0 ist gebunden.
    pub fn slice(
        &self,
        init: &PassInit,
        label: &'static str,
        run: impl FnOnce(&mut wgpu::ComputePass<'_>, f32) -> f32,
    ) -> anyhow::Result<()> {
        let ms = (self.next)()?;
        if let Some(t) = self.timer {
            t.collect(init.device, init.queue);
            t.begin_aside();
        }
        let mut encoder = init.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some(label) });
        {
            let timestamp_writes = self.timer.and_then(|t| t.compute_pass(label));
            let mut pass =
                encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some(label), timestamp_writes });
            pass.set_bind_group(0, self.frame, &[]);
            let rate = self.timer.map_or(1.0, |t| t.rate(label));
            let spent = run(&mut pass, ms.unwrap_or(ASIDE_MS) / rate);
            if let Some(t) = self.timer {
                t.expect(label, spent);
            }
        }
        let submission = init.queue.submit([encoder.finish()]);
        if let Some(t) = self.timer {
            t.submitted(init.queue);
        }
        if ms.is_none() {
            crate::gpu::wait_aside(init.device, submission);
        }
        Ok(())
    }
}

/// Ein Bild, das neben anderen entsteht, in Stücken: Ein Auftrag am Stück hielte die Bilder dahinter so lange auf.
/// Eingereicht wird erst am Ende, denn wgpu schreibt Puffer (`write_buffer`) vor dem nächsten Auftrag.
pub struct Parts {
    pub device: wgpu::Device,
    pub done: std::cell::RefCell<Vec<wgpu::CommandBuffer>>,
}

impl Parts {
    fn cut(&self, encoder: &mut wgpu::CommandEncoder) {
        let next = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        self.done.borrow_mut().push(std::mem::replace(encoder, next).finish());
    }
}

/// Was ein Modul beim Aufzeichnen eines Bilds sieht.
pub struct FrameCtx<'a> {
    pub frame: &'a wgpu::BindGroup,
    pub surface: &'a wgpu::BindGroup,
    /// Gruppe 4 (Licht-Felder).
    pub light: &'a crate::fields::light::LightField,
    pub targets: &'a Targets,
    pub output: &'a wgpu::TextureView,
    pub switches: &'a Switches,
    /// Kamera des Bilds (ohne Jitter).
    pub camera: Camera,
    /// Sekunden, wie `frame.time.x`.
    pub time: f32,
    pub timer: Option<&'a GpuTimer>,
    /// Neuer Weltstand (erstes Bild, Shader neu geladen), Schalter zählen nicht:
    /// die prüft jeder Erzeuger selbst (`fields::Dirty`).
    pub world_dirty: bool,
    /// Referenzbild: Bilder werden gemittelt, zeitliche Filter (TAA) bleiben aus.
    pub accumulate: bool,
    /// Was der gezeigte Stand in diesem Bild an Feldern nachrechnen darf (ms GPU), s.
    /// `Renderer::field_ms`.
    pub field_ms: f32,
    /// `Renderer::share`.
    pub share: f32,
    /// Für Puffer, die ein Modul je Bild auf der CPU füllt (LOD-Auswahl).
    pub queue: &'a wgpu::Queue,
    /// Uniforms dieses Bilds (Kamera auf der CPU).
    pub uniforms: &'a FrameUniforms,
    /// `Lift::revision`: Ein anderer Wert heißt, der Boden hat sich bewegt.
    pub lifted: u32,
    /// Hier melden Module, was nicht in jedem Bild geschieht (`trace.event`).
    pub trace: &'a crate::trace::Trace,
    /// Vor jedem Rechen-Pass (`compute`) ein neues Stück, `None` = ein Auftrag.
    pub parts: Option<&'a Parts>,
}

impl<'a> FrameCtx<'a> {
    /// Zeitstempel für einen Render-Pass, Name `stufe/modul` (None ohne Messung).
    pub fn timestamps(&self, name: &'static str) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.timer.and_then(|t| t.pass(name))
    }

    /// Was dieser Pass auf dieser GPU gegen die geschätzten Kosten braucht, 1 ohne Messung, s. `GpuTimer::rate`.
    pub fn rate(&self, pass: &str) -> f32 {
        self.timer.map_or(1.0, |t| t.rate(pass))
    }

    /// Meldet geschätzte Kosten (ms), s. `GpuTimer::expect`.
    pub fn expect(&self, pass: &'static str, ms: f32) {
        if let Some(t) = self.timer {
            t.expect(pass, ms);
        }
    }

    /// Rechen-Pass mit Zeitstempel. Gebunden sind Gruppe 0, Gruppe 1 (außer für den Erzeuger
    /// der Höhe) und Gruppe 4 (außer in `fields/`).
    pub fn compute<'e>(&self, encoder: &'e mut wgpu::CommandEncoder, name: &'static str) -> wgpu::ComputePass<'e> {
        if let Some(parts) = self.parts {
            parts.cut(encoder);
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(name),
            timestamp_writes: self.timer.and_then(|t| t.compute_pass(name)),
        });
        pass.set_bind_group(0, self.frame, &[]);
        if !name.starts_with(crate::fields::height::PASS) {
            pass.set_bind_group(1, self.surface, &[]);
        }
        // Feld-Erzeuger binden Gruppe 4 selbst, ohne ihre eigenen Ziele.
        if !name.starts_with("fields/") {
            pass.set_bind_group(4, self.light.group(), &[]);
        }
        pass
    }

    /// DER Geometrie-Pass: löscht und füllt G-Buffer und Tiefe. Gruppen 0 und 1 gebunden.
    pub fn geometry<'e>(&self, encoder: &'e mut wgpu::CommandEncoder) -> wgpu::RenderPass<'e> {
        self.geometry_pass(encoder, "geometry", true)
    }

    /// Zeichnet in G-Buffer und Tiefe von `geometry` weiter. Der Treiber sammelt die Dreiecke
    /// eines Passes in einem Puffer; auf mehrere verteilt braucht jeder nur einen Teil.
    pub fn more_geometry<'e>(&self, encoder: &'e mut wgpu::CommandEncoder) -> wgpu::RenderPass<'e> {
        self.geometry_pass(encoder, "geometry/flora", false)
    }

    fn geometry_pass<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        name: &'static str,
        clear: bool,
    ) -> wgpu::RenderPass<'e> {
        let t = self.targets;
        let depth = if clear { wgpu::LoadOp::Clear(0.0) } else { wgpu::LoadOp::Load };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(name),
            color_attachments: &[&t.albedo, &t.normal, &t.id, &t.motion].map(|v| color_attachment(v, clear)),
            depth_stencil_attachment: Some(depth_attachment(&t.depth, depth)),
            timestamp_writes: self.timestamps(name),
            ..Default::default()
        });
        pass.set_bind_group(0, self.frame, &[]);
        pass.set_bind_group(1, self.surface, &[]);
        pass
    }

    /// Der gemeinsame Forward-Pass: schreibt HDR und Tiefe, liest die Kopien
    /// `scene_color`/`scene_depth` (Gruppe 2). Gruppen 0–2 und 4 gebunden.
    pub fn forward<'e>(&self, encoder: &'e mut wgpu::CommandEncoder) -> wgpu::RenderPass<'e> {
        let t = self.targets;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("forward"),
            color_attachments: &[color_attachment(&t.hdr, false)],
            depth_stencil_attachment: Some(depth_attachment(&t.depth, wgpu::LoadOp::Load)),
            timestamp_writes: self.timestamps("forward"),
            ..Default::default()
        });
        self.bind_image(&mut pass, &t.read_scene);
        pass
    }

    /// Gruppen 0–2 und 4 für einen eigenen Vollbild-Pass; `read` ist eine der `Targets::read_*`.
    pub fn bind_image(&self, pass: &mut wgpu::RenderPass<'_>, read: &wgpu::BindGroup) {
        pass.set_bind_group(0, self.frame, &[]);
        pass.set_bind_group(1, self.surface, &[]);
        pass.set_bind_group(2, read, &[]);
        pass.set_bind_group(4, self.light.group(), &[]);
    }
}

fn depth_attachment(view: &wgpu::TextureView, load: wgpu::LoadOp<f32>) -> wgpu::RenderPassDepthStencilAttachment<'_> {
    wgpu::RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(wgpu::Operations { load, store: wgpu::StoreOp::Store }),
        stencil_ops: None,
    }
}

pub fn vertex_buffer(device: &wgpu::Device, label: &str, data: &[u8]) -> wgpu::Buffer {
    device.buffer_with(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: data,
        usage: wgpu::BufferUsages::VERTEX,
    })
}

pub fn index_buffer(device: &wgpu::Device, label: &str, data: &[u32]) -> wgpu::Buffer {
    device.buffer_with(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: bytemuck::cast_slice(data),
        usage: wgpu::BufferUsages::INDEX,
    })
}

/// Pipeline für Flächen der Stufe `geometry` (G-Buffer), Einstieg `vs_main`/`fs_main`,
/// Override-Konstanten über `constants`. Testet und schreibt Tiefe.
pub struct GeometryPipeline<'a> {
    pub label: &'a str,
    pub module: &'a wgpu::ShaderModule,
    pub layout: &'a wgpu::PipelineLayout,
    pub buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    pub constants: &'a [(&'a str, f64)],
    pub depth_compare: wgpu::CompareFunction,
    pub bias: wgpu::DepthBiasState,
}

impl GeometryPipeline<'_> {
    pub fn build(&self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        let options = wgpu::PipelineCompilationOptions { constants: self.constants, ..Default::default() };
        device.render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(self.label),
            layout: Some(self.layout),
            vertex: wgpu::VertexState {
                module: self.module,
                entry_point: Some("vs_main"),
                compilation_options: options.clone(),
                buffers: self.buffers,
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(depth_state(true, self.depth_compare, self.bias)),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: self.module,
                entry_point: Some("fs_main"),
                compilation_options: options,
                targets: &gbuffer_targets(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

/// Vollbild-Pipeline: Vertex `vs_fullscreen` aus `common/fullscreen.wgsl`,
/// Fragment `fs_main`, ein Farbziel, optional Tiefentest.
pub fn fullscreen_pipeline(
    device: &wgpu::Device,
    label: &str,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    depth: Option<wgpu::DepthStencilState>,
) -> wgpu::RenderPipeline {
    fullscreen_pipeline_at(device, label, module, layout, format, depth, "fs_main")
}

/// Dasselbe mit anderem Einstieg als `fs_main`.
pub fn fullscreen_pipeline_at(
    device: &wgpu::Device,
    label: &str,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    depth: Option<wgpu::DepthStencilState>,
    entry: &str,
) -> wgpu::RenderPipeline {
    device.render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_fullscreen"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: depth,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Farbanhang: `clear` löscht auf Schwarz mit Alpha 1, sonst wird geladen.
pub fn color_attachment(view: &wgpu::TextureView, clear: bool) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    let load = if clear { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load };
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
    })
}

pub fn compute_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    entry: &str,
) -> wgpu::ComputePipeline {
    device.compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: Some(layout),
        module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

/// Schreibbarer Speicher-Puffer (Compute) an `binding`.
pub fn storage_buffer_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    buffer_entry(binding, wgpu::ShaderStages::COMPUTE, wgpu::BufferBindingType::Storage { read_only: false })
}

/// Schreibbare Speicher-Textur (Compute) an `binding`.
pub fn storage_entry(binding: u32, format: wgpu::TextureFormat) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

/// Gruppe nur aus Texturansichten, Bindung = Stelle in `views`.
pub fn view_group(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    views: &[&wgpu::TextureView],
) -> wgpu::BindGroup {
    let entries: Vec<_> = views
        .iter()
        .zip(0..)
        .map(|(v, binding)| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout, entries: &entries })
}

/// Rechen-Schritt der Stufe `post`: liest das Bild (Gruppe 2) und eigene
/// Texturen (Gruppe 3), schreibt eine Speicher-Textur. Die Bind-Group entsteht
/// je Bild, weil Quelle und Verlauf wechseln.
pub struct ImageCompute {
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    label: &'static str,
}

impl ImageCompute {
    /// `label` = Zeitstempel-Name `post/modul`; Bindung = Stelle in `types`.
    pub fn new(
        init: &PassInit,
        label: &'static str,
        path: &str,
        entry: &str,
        types: &[wgpu::BindGroupLayoutEntry],
    ) -> anyhow::Result<ImageCompute> {
        ImageCompute::build(init.device, init.shaders, init.layouts, label, path, entry, types)
    }

    /// Dasselbe außerhalb eines Baus.
    pub fn build(
        device: &wgpu::Device,
        shaders: &ShaderLib,
        layouts: &Layouts,
        label: &'static str,
        path: &str,
        entry: &str,
        types: &[wgpu::BindGroupLayoutEntry],
    ) -> anyhow::Result<ImageCompute> {
        let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries: types });
        let module = shaders.module(device, path)?;
        let pipeline = compute_pipeline(device, &module, &layouts.image(device, Some(&layout)), entry);
        Ok(ImageCompute { device: device.clone(), layout, pipeline, label })
    }

    /// Bindet `views` der Reihe nach und rechnet `size` Pixel in 8×8-Gruppen.
    pub fn run(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &FrameCtx,
        read: &wgpu::BindGroup,
        views: &[&wgpu::TextureView],
        size: [u32; 2],
    ) {
        let group = view_group(&self.device, self.label, &self.layout, views);
        let mut pass = ctx.compute(encoder, self.label);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(2, read, &[]);
        pass.set_bind_group(3, &group, &[]);
        pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
    }
}

/// 2D-Textur mit einer Mip-Stufe und einer Schicht, mehr davon über `..texture_2d(…)`.
/// Ob sie geteilt sein darf, sagt der Aufrufer: `Tracked::texture` oder `texture_own`.
pub fn texture_2d(
    label: &str,
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureDescriptor<'_> {
    wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    }
}

/// Textur eines Moduls in Bildgröße (oder kleiner): lesbar und per Compute beschreibbar.
#[track_caller]
pub fn post_texture(
    device: &wgpu::Device,
    label: &str,
    size: [u32; 2],
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING;
    device.texture(&texture_2d(label, size.map(|s| s.max(1)), format, usage)).create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_is_centered_and_moves_pixels_right_and_down() {
        let mean = (0..64).map(halton_jitter).sum::<Vec2>() / 64.0;
        assert!(mean.length() < 0.03, "{mean}");
        let size = [200, 100];
        let cam = Camera { world_from_camera: Mat4::IDENTITY, fov_y: 1.0, near: 0.1, far: 100.0 };
        let p = cam.proj(2.0);
        let px = |m: Mat4| {
            let c = m.project_point3(glam::Vec3::new(0.3, 0.2, -4.0));
            Vec2::new((c.x * 0.5 + 0.5) * 200.0, (0.5 - c.y * 0.5) * 100.0)
        };
        let d = px(jittered(p, Vec2::new(0.25, -0.5), size)) - px(p);
        assert!((d - Vec2::new(0.25, -0.5)).length() < 1e-3, "{d}");
    }
}
