//! River Renderer: wgpu-Bibliothek (Issue #344). Aufbau s. `docs/ARCHITECTURE.md`.

pub mod between;
pub mod camera;
pub mod carry;
pub mod fields;
pub mod frame;
pub mod fresh;
pub mod gpu;
pub mod memory;
pub mod metalfx;
pub mod orbit;
#[path = "between/own.rs"]
pub mod own;
pub mod pace;
pub mod passes;
pub mod pool;
pub mod programs;
pub mod resources;
pub mod screen;
pub mod shader;
pub mod shown;
pub mod switches;
pub mod targets;
pub mod timer;
pub mod trace;

use crate::memory::Tracked;
use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

pub use camera::Camera;
pub use carry::Carry;
pub use gpu::Gpu;
pub use screen::Screen;
pub use switches::Switches;

use fields::FieldStore;
use frame::{FrameBindings, FrameCtx, FrameInput, FrameUniforms, Layouts, PassInit, texture_2d};
use targets::Targets;

/// Alle Schalter mit Vorgaben.
pub fn default_switches() -> Switches {
    const FRAME: &[&[switches::Switch]] = &[&[
        switches::Switch {
            name: "pause_rollout",
            default: 1.0,
            doc: "Spiel: nach dem Anhalten bis zum Jahr der Simulation ausrollen, 0 = sofort stehen, der erste Strich holt nach",
        },
        switches::Switch {
            name: "screen_age",
            default: 0.0,
            doc: "Spiel: misst am Schirm, wie alt jedes Bild dort ankommt, alle 5 s eine Zeile (nur macOS, wirkt beim Start)",
        },
        switches::Switch { name: "jitter", default: 0.0, doc: "Sub-Pixel-Jitter auch ohne TAA (mit TAA immer an)" },
        switches::Switch {
            name: "render_scale",
            default: 0.67,
            doc: "interne Auflösung je Achse, 1 = nativ (Referenzbild immer nativ)",
        },
        switches::Switch {
            name: "out_max",
            default: 0.0,
            doc: "größte Ausgabe in Megapixeln (3456×2104 = 7,3), größere Fenster zieht das Tonemapping hoch; 0 = unbegrenzt",
        },
        switches::Switch {
            name: "dyn_scale",
            default: 1.0,
            doc: "im Fenster mit VSync: Auflösung und Bildtakt nach der GPU-Zeit regeln (pace.rs), 0 = fest",
        },
        switches::Switch {
            name: "dyn_min",
            default: 0.5,
            doc: "kleinste geregelte Auflösung je Achse, wirkt beim Start (0,58 = schärfer, dafür eher 40 Bilder/s)",
        },
    ]];
    Switches::new(&[FRAME, fields::SWITCHES, passes::SWITCHES].concat())
}

/// Gütestufen als Schalterlisten über den Vorgaben, wie `MOODS`. „film“ rechnet ohne Rücksicht auf den
/// Takt: volle interne Auflösung, alle Pflanzen als Dreiecke, Fels und Wolken fein, mehr Wasser in der Luft.
pub const QUALITY: &[(&str, &[(&str, f32)])] = &[
    ("spiel", &[]),
    (
        "film",
        &[
            ("render_scale", 1.0),
            ("out_max", 0.0),
            ("veg_full", 1.0),
            ("surface_detail", 2.0),
            ("cloud_quality", 1.0),
            ("cloud_steps", 2.0),
            ("sun_res", 8192.0),
            ("water_veil_count", 2.5),
        ],
    ),
];

/// Setzt die Schalter der Gütestufe `name`; unbekannte Namen sind ein Fehler.
pub fn set_quality(switches: &mut Switches, name: &str) -> Result<(), String> {
    let level =
        QUALITY.iter().find(|q| q.0 == name).ok_or_else(|| format!("Güte `{name}`: bekannt sind spiel, film"))?;
    level.1.iter().try_for_each(|&(switch, value)| switches.set(switch, value))
}

/// Shader-Bibliothek samt der generierten Dateien (`generated/…`).
pub fn shader_lib(dir: &Path, switches: &Switches) -> shader::ShaderLib {
    let mut lib = shader::ShaderLib::new(dir);
    lib.set_virtual("generated/switches.wgsl", switches.wgsl());
    lib.set_virtual("generated/classes.wgsl", targets::classes_wgsl());
    lib.set_virtual("generated/rest.wgsl", fields::rest::wgsl());
    lib.set_virtual("generated/opening.wgsl", fields::water::wgsl());
    lib.set_virtual("generated/delta.wgsl", fields::water::delta_wgsl());
    lib.set_virtual("generated/lithos.wgsl", passes::boulders::library::wgsl());
    lib.set_virtual("generated/flora.wgsl", passes::vegetation::library::wgsl());
    lib.set_virtual("generated/atmosphere.wgsl", fields::light::atmosphere::wgsl());
    lib.set_virtual("generated/weather.wgsl", fields::light::weather_wgsl(switches));
    lib.set_virtual("generated/sun_h.wgsl", fields::light::sun_h_wgsl());
    lib.set_virtual("generated/life.wgsl", passes::life::wgsl());
    lib
}

/// Interne Auflösung zu einer Ausgabegröße; `scale` 0 (Schalter aus) = nativ.
pub fn internal_size(output: [u32; 2], scale: f32) -> [u32; 2] {
    let s = if scale > 0.0 { scale.clamp(0.25, 1.0) } else { 1.0 };
    output.map(|v| ((v as f32 * s).round() as u32).max(1))
}

/// So viel Mal schneller gehen Licht, Fels, Farbe und Gischt auf einer langsamen GPU in den neuen Stand über. Solange lesen
/// fast alle Passe die Felder beider Stände: Auf einer integrierten Radeon kostet ein Bild dann rund ein Drittel mehr.
const HURRY: f32 = 6.0;

/// Ausgabegröße zu einem Bild von `view` Pixeln: höchstens `most` Megapixel (`out_max`, 0 =
/// unbegrenzt), Seitenverhältnis bleibt. Alles, was voll aufgelöst rechnet, wächst sonst mit
/// dem Fenster, und auf einem 6K-Schirm sieht den Unterschied niemand.
pub fn limited_size(view: [u32; 2], most: f32) -> [u32; 2] {
    let pixels = view[0] as f32 * view[1] as f32 * 1e-6;
    // Knapp darüber lohnt das Hochziehen nicht, es kostete nur Schärfe.
    if most <= 0.0 || pixels <= 1.1 * most {
        return view;
    }
    let s = (most / pixels).sqrt();
    view.map(|v| ((v as f32 * s).round() as u32).max(1))
}

/// Halton-Phasen, bis jede Ausgabezelle Proben hat: 8 je Ausgabepixel (FSR 2), nativ 16.
fn jitter_phases(scale: f32) -> u32 {
    ((8.0 / (scale * scale)).ceil() as u32).max(16)
}

/// Schalter, die sich ändern dürfen, ohne dass der Verlauf des TAAU verfällt: Die Sonne
/// wandert stetig (`--sun`), und das Spiel schaltet bei jedem Strich zwischen gerechneter und
/// analytischer Strömung um, das Wasser ist ohnehin reaktiv. Den Wind stellt eine Taste, ebenso die
/// Zwischenbilder, und die ändern am Bild selbst nichts. Im Zeitraffer spart das Spiel auf einer langsamen GPU an
/// Abprallern und Wolken.
const CONTINUOUS: &[&str] =
    &["sun_elevation", "sun_azimuth", "water_sim", "wind_gust", "veg_wind", "between", "gi_bounce", "cloud_steps"];

pub struct Renderer {
    scene: Arc<scene::Scene>,
    pub switches: Switches,
    shaders: shader::ShaderLib,
    layouts: Layouts,
    frame: FrameBindings,
    fields: FieldStore,
    /// Verschiebung des Geländes gegen den gerechneten Stand, s. `set_heights`.
    lift: fields::lift::Lift,
    lift_changed: bool,
    /// Uhr des Übergangs vom vorigen Stand, 0…1 gleichmäßig, und ihr weicher Wert im Vorbild.
    settle: [f32; 2],
    /// Dauer des Übergangs (s), 0 = harter Wechsel.
    pub settle_seconds: f32,
    live: fields::live::Live,
    /// Fortschritt des Übergangs (0…1), wenn das Spiel ihn führt; `None` = nach `settle_seconds`.
    pub settle_at: Option<f32>,
    /// So weit lag der Boden beim Tausch höchstens neben dem dieses Stands (Welt-Y).
    swap_most: f32,
    /// `HURRY` auf einer als langsam gemessenen GPU, sonst 1. Während eines Übergangs bleibt es, wie es beim Tausch war.
    hurry: f32,
    targets: Targets,
    passes: passes::Passes,
    output_format: wgpu::TextureFormat,
    prev_view_proj: Option<glam::Mat4>,
    /// Uniforms des letzten Bilds.
    uniforms: FrameUniforms,
    frame_index: u32,
    /// Schalterstand, mit dem die Weltfelder gerechnet sind (None = neu rechnen).
    fields_state: Option<Vec<f32>>,
    /// Schalterstand des letzten gezeigten Bilds, dessen Verlauf noch gilt (None = keiner).
    seen: Option<Vec<f32>>,
    /// Geregelte interne Auflösung statt `render_scale`, s. `set_scale`.
    scale: Option<f32>,
    /// Gemittelte Bilder des Referenzbilds; neue Größe und neue Shader fangen es von vorn an.
    accumulated: Option<u32>,
    pub timer: Option<timer::GpuTimer>,
    /// Höchstens so viel GPU-Zeit (ms) je Bild für Felder, die der Kamera nachlaufen. Wer im selben
    /// Bild am nächsten Stand rechnet (`advance`), senkt sie; `catching_up` sagt, ob es darauf ankommt.
    pub field_ms: f32,
    /// So viel Mal das Budget in ms darf das Licht je Bild, das nachzieht (`light_budget`). Wo ein Bild länger steht, ist
    /// auch mehr Platz darin.
    pub share: f32,
    /// [`Renderer::render`] reicht nur ein, was vor dem Wasser liegt, etwa die Hälfte der GPU-Zeit. Den Rest holt
    /// [`Renderer::finish`]: Dazwischen kann ein fertiges Bild auf den Schirm, ohne auf dieses zu warten.
    pub halves: bool,
    rest: Option<wgpu::CommandBuffer>,
    pub trace: trace::Trace,
}

/// Bewegung und Tiefe eines Bilds in interner Auflösung, s. [`Renderer::moved`]. Das nächste Bild
/// überschreibt beide.
pub struct Moved {
    pub motion: wgpu::Texture,
    pub depth: wgpu::Texture,
    pub jitter: glam::Vec2,
    /// Es schließt an das vorige Bild an; sonst gehört die Bewegung zu nichts.
    pub follows: bool,
}

impl Renderer {
    /// `output_format` muss ein sRGB-Format sein (Tonemap schreibt linear).
    pub fn new(
        gpu: &Gpu,
        scene: scene::Scene,
        switches: Switches,
        shader_dir: &Path,
        output_format: wgpu::TextureFormat,
        size: [u32; 2],
    ) -> anyhow::Result<Renderer> {
        Renderer::following(gpu, scene, switches, shader_dir, output_format, size, None, &mut Default::default())
    }

    /// Wie `new`, aber als Fortsetzung eines früheren Stands derselben Welt. `carry` ist dessen
    /// GPU-Zustand: der Wald wächst weiter, statt neu gesetzt zu werden. `memory` ist, was auf
    /// der CPU über Sim-Jahre wächst und vergeht (`scene::Memory`); es nimmt den neuen Stand
    /// auf. Ohne `carry` und mit leerem Gedächtnis dasselbe wie `new`. Die Höhe steht danach schon.
    #[allow(clippy::too_many_arguments)]
    pub fn following(
        gpu: &Gpu,
        scene: scene::Scene,
        switches: Switches,
        shader_dir: &Path,
        output_format: wgpu::TextureFormat,
        size: [u32; 2],
        carry: Option<Carry>,
        memory: &mut scene::Memory,
    ) -> anyhow::Result<Renderer> {
        // Am Stück bräche Windows den Auftrag auf einer langsamen GPU ab.
        let aside = || Ok(None);
        Renderer::in_turns(gpu, scene, switches, shader_dir, output_format, size, carry, memory, &aside, None)
    }

    /// Wie `following`, neben einem Renderer, der Bilder zeigt: Die Höhe rechnet schon der Bau auf der GPU, und vor
    /// jeder Scheibe fragt er `next`, `timer` misst sie (`frame::Turns`).
    #[allow(clippy::too_many_arguments)]
    pub fn in_turns(
        gpu: &Gpu,
        scene: scene::Scene,
        switches: Switches,
        shader_dir: &Path,
        output_format: wgpu::TextureFormat,
        size: [u32; 2],
        carry: Option<Carry>,
        memory: &mut scene::Memory,
        next: &dyn Fn() -> anyhow::Result<Option<f32>>,
        timer: Option<&timer::GpuTimer>,
    ) -> anyhow::Result<Renderer> {
        let carry = carry.filter(|c| c.fits(&scene.manifest.world));
        anyhow::ensure!(output_format.has_srgb_suffix(), "Ausgabeformat {output_format:?} ist kein sRGB-Format");
        let device = &gpu.device;
        let programs = gpu.programs.enter();
        let scene = Arc::new(scene);
        let shaders = shader_lib(shader_dir, &switches);
        let layouts = Layouts::new(device);
        let frame = FrameBindings::new(device, &layouts);
        let fields = FieldStore::new(device, &gpu.queue, scene.clone());
        let output = limited_size(size, switches.get("out_max"));
        let targets = Targets::new(device, &layouts, internal_size(output, switches.get("render_scale")), output, size);
        // Die Höhe hängt an keiner Kamera.
        let camera = Camera::from_scene(&scene.manifest.camera);
        frame.update(&gpu.queue, &still_uniforms(&scene, &targets, &camera, &switches), &switches);
        let turns = frame::Turns { frame: &frame.bind_group, next, timer };
        let shared = RefCell::new(std::mem::take(memory));
        let passes = build_passes(
            gpu,
            &shaders,
            &layouts,
            &scene,
            &fields,
            &targets,
            &switches,
            &shared,
            output_format,
            carry.as_ref(),
            Some(turns),
        );
        *memory = shared.into_inner();
        let passes = passes?;
        let followed = carry.as_ref().is_some_and(|c| c.ground.is_some());
        let lift = fields::lift::Lift::new(&fields, &scene, followed)?;
        let live = fields::live::Live::new(&fields, &scene, carry.as_ref().and_then(|c| c.live.as_ref()))?;
        programs.keep();
        Ok(Renderer {
            lift,
            lift_changed: false,
            settle: [1.0; 2],
            settle_seconds: 1.0,
            live,
            settle_at: None,
            swap_most: 0.0,
            hurry: 1.0,
            scene,
            switches,
            shaders,
            layouts,
            frame,
            fields,
            targets,
            passes,
            output_format,
            prev_view_proj: None,
            uniforms: bytemuck::Zeroable::zeroed(),
            frame_index: 0,
            fields_state: None,
            seen: None,
            scale: None,
            accumulated: None,
            timer: None,
            field_ms: f32::INFINITY,
            share: 1.0,
            halves: false,
            rest: None,
            trace: Default::default(),
        })
    }

    pub fn scene(&self) -> &scene::Scene {
        &self.scene
    }

    pub fn fields(&self) -> &FieldStore {
        &self.fields
    }

    /// Sim-Höhen jetzt (n²): Ab dem nächsten Bild steht das Gelände um den Unterschied zur
    /// Bezugshöhe (`Lift::base`) verschoben. Bleibt, bis neue kommen.
    pub fn set_heights(&mut self, now: &[f32]) {
        self.lift.set_heights(now);
        self.lift_changed = true;
    }

    /// Ein Strich, den die Höhen von `set_heights` enthalten, dieser Stand aber nicht: Ab dem nächsten
    /// Bild steht auf dem neuen Boden sein Fels, statt erst mit dem nächsten Stand. `inherited`: Der
    /// Strich war schon vor der Übernahme zu sehen.
    pub fn strike(&mut self, stroke: &fields::lift::Stroke, inherited: bool) {
        if self.switches.on("lift") {
            self.lift.strike(stroke, inherited);
        }
    }

    /// Der gezeigte Boden bei der Uhr `t` des Übergangs, wo er anders steht als die Sim-Höhe des Jahrs; `None`,
    /// wo nichts gleitet. Für [`orbit::Ground::local`].
    pub fn local_ground(&self, t: f32) -> Option<fields::local::Local> {
        let opening = self.fields.opening()?;
        (t < 1.0 && self.switches.on("lift") && self.switches.on("settle_drift"))
            .then(|| self.lift.local(opening, t))?
    }

    fn hurry_now(&self) -> f32 {
        if self.timer.as_ref().is_some_and(timer::GpuTimer::slow) { HURRY } else { 1.0 }
    }

    /// Ist der Übergang vom vorigen Stand zu Ende? Vorher darf der nächste nicht ablösen.
    pub fn settled(&self) -> bool {
        self.settle == [1.0; 2]
    }

    /// Uniforms des letzten Bilds.
    pub fn frame_uniforms(&self) -> &FrameUniforms {
        &self.uniforms
    }

    /// Wasser am Strichende: Höhen und Seespiegel (Sim-Einheiten, n²) samt `sim_receiver` und
    /// `sim_area` aus demselben Paket. Von da an steigt es im neuen Weg und sinkt im alten, auch
    /// über den nächsten Stand hinweg. `time`: dieselbe Uhr wie bei `render`.
    pub fn set_water(
        &mut self,
        time: f32,
        heights: &[f32],
        filled: &[f32],
        fields: &[scene::Buffer],
    ) -> anyhow::Result<()> {
        self.live.set(time, heights, filled, fields)
    }

    /// Rechnen Felder noch der Kamera hinterher?
    pub fn catching_up(&self) -> bool {
        self.passes.fields.relief().behind()
    }

    /// Woraus der Aufbau bestand: Abschnitte (ms) und, darin enthalten, die Uploads (ms).
    pub fn build_times(&self) -> (&[(&'static str, f64)], f64) {
        (&self.passes.build, self.fields.upload_ms())
    }

    /// Größe des Ausgabeziels (intern: `internal_size`).
    #[allow(clippy::misnamed_getters)]
    pub fn size(&self) -> [u32; 2] {
        self.targets.view
    }

    /// Was `metalfx::Between` zum zuletzt gezeichneten Bild braucht; `None`, solange `between` aus ist.
    pub fn moved(&self) -> Option<Moved> {
        let passes::moving::Moving { motion, .. } = self.passes.moving.latest()?;
        let j = self.uniforms.jitter;
        Some(Moved {
            motion,
            depth: self.targets.depth.texture().clone(),
            jitter: glam::Vec2::new(j.x, j.y),
            follows: self.follows(),
        })
    }

    /// Schloss das letzte Bild an das davor an? Sonst gehört seine Bewegung zu nichts.
    pub fn follows(&self) -> bool {
        self.uniforms.jitter.w > 0.0
    }

    /// Größe von G-Buffer und HDR (`render_scale`).
    pub fn internal_size(&self) -> [u32; 2] {
        self.targets.size
    }

    /// Tiefe der Vegetation aus einer eigenen Ansicht (Reverse-Z, quadratisch),
    /// nach mindestens einem Bild.
    pub fn vegetation_depth(
        &self,
        gpu: &Gpu,
        view_proj: glam::Mat4,
        size: u32,
        pixels_per_unit: f32,
        aggregate: f32,
    ) -> Vec<f32> {
        let map = gpu.device.texture(&texture_2d(
            "vegetation depth",
            [size; 2],
            targets::DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        ));
        let view = map.create_view(&Default::default());
        let ctx = FrameCtx {
            frame: &self.frame.bind_group,
            surface: self.passes.fields.surface(),
            light: self.passes.fields.light(),
            targets: &self.targets,
            output: &view,
            switches: &self.switches,
            camera: Camera { world_from_camera: glam::Mat4::IDENTITY, fov_y: 1.0, near: 0.1, far: 1000.0 },
            time: 0.0,
            timer: None,
            world_dirty: false,
            accumulate: false,
            field_ms: self.field_ms,
            share: self.share,
            queue: &gpu.queue,
            uniforms: &self.uniforms,
            lifted: self.lift.revision(),
            trace: &self.trace,
            parts: None,
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        self.passes.vegetation.cull_depth(&mut encoder, &ctx, view_proj, pixels_per_unit, aggregate);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("vegetation depth"),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, ctx.frame, &[]);
            pass.set_bind_group(1, ctx.surface, &[]);
            self.passes.vegetation.draw_depth_only(&mut pass, &ctx);
        }
        let row = (size * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = gpu.device.buffer(
            "vegetation depth",
            row as u64 * size as u64,
            wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { aspect: wgpu::TextureAspect::DepthOnly, ..map.as_image_copy() },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            map.size(),
        );
        gpu.queue.submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |r| r.expect("Rücklesen"));
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU antwortet");
        let data = buffer.get_mapped_range(..).expect("gemappt");
        data.chunks_exact(row as usize)
            .flat_map(|r| bytemuck::pod_collect_to_vec::<u8, f32>(&r[..size as usize * 4]))
            .collect()
    }

    /// Stufe 0 eines Felds aus Rgba8 oder R32Float, zeilenweise.
    pub fn read_field(&self, gpu: &Gpu, name: &str) -> anyhow::Result<Vec<u8>> {
        let t = self.fields.get(name)?.texture;
        let four_bytes = matches!(t.format(), wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::R32Float);
        anyhow::ensure!(four_bytes, "`{name}` ist {:?}", t.format());
        anyhow::ensure!(t.usage().contains(wgpu::TextureUsages::COPY_SRC), "`{name}` ohne COPY_SRC: läse still Nullen");
        let row = (t.width() * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = gpu.device.buffer(
            "read field",
            row as u64 * t.height() as u64,
            wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        );
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            t.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            wgpu::Extent3d { width: t.width(), height: t.height(), depth_or_array_layers: 1 },
        );
        gpu.queue.submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |r| r.expect("Rücklesen"));
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU antwortet");
        let data = buffer.get_mapped_range(..).expect("gemappt");
        Ok(data.chunks_exact(row as usize).flat_map(|r| r[..t.width() as usize * 4].to_vec()).collect())
    }

    /// Alle Pflanzen (Fuß, Skala), nach mindestens einem Bild; für Tests.
    pub fn vegetation_plants(&self, gpu: &Gpu) -> Vec<[f32; 4]> {
        self.passes.vegetation.read_plants(gpu)
    }

    /// Für den Renderer des nächsten Stands derselben Welt, s. `carry.rs`.
    pub fn carry(&self) -> Carry {
        let mut carry = Carry::of(&self.scene.manifest.world);
        carry.flora = Some(self.passes.vegetation.carry());
        let sun = self.uniforms.sun_dir.truncate();
        carry.ground = fields::rest::GroundCarry::of(&self.fields, self.lift.base(), sun).ok();
        carry.water = fields::past_water::WaterCarry::of(&self.fields).ok();
        carry.spray = self.fields.list("spray_emitters");
        carry.live = self.live.carry(self.uniforms.time.x);
        carry.shape = Some(self.passes.fields.shape());
        carry.boulders = Some(self.passes.fields.relief().carry());
        carry
    }

    /// Bäume und Büsche samt Art, Altersstufe und Höhe, nach mindestens einem Bild; für Tests.
    pub fn vegetation_trees(&self, gpu: &Gpu) -> Vec<passes::vegetation::Tree> {
        self.passes.vegetation.read_trees(gpu)
    }

    /// Fuß und Größe aller gezeichneten Pflanzen des letzten Bilds; für Tests.
    pub fn vegetation_visible(&self, gpu: &Gpu) -> Vec<[f32; 4]> {
        self.passes.vegetation.read_visible(gpu)
    }

    /// Vegetation des letzten Bilds (liest zurück, nur für Messungen).
    pub fn vegetation_stats(&self, gpu: &Gpu) -> passes::vegetation::Stats {
        self.passes.vegetation.stats(gpu)
    }

    /// Speicher, den `advance` vorab nullt; für Tests.
    pub fn fresh(&self) -> Vec<fresh::Fresh> {
        self.passes.fresh(self.switches.on("water_sim"))
    }

    /// Ohne Strömungssimulation gebaut (`water_sim=0`)? Dann hilft es nicht, sie später einzuschalten.
    pub fn without_flow(&self) -> bool {
        self.passes.water.analytic
    }

    /// Schritte und Kacheln der Strömungssimulation im letzten Bild.
    pub fn water_sim_work(&self) -> passes::water::sim::SimWork {
        self.passes.water.sim_work()
    }

    /// Neue Ausgabegröße: legt nur die bildgroßen Texturen neu an.
    pub fn resize(&mut self, gpu: &Gpu, size: [u32; 2]) {
        if size[0] > 0 && size[1] > 0 {
            self.fit_targets(gpu, size);
        }
    }

    /// Löst `old` ab, einen Stand derselben Welt, unmittelbar vor dem ersten eigenen `render`.
    /// `old` rechnet danach nichts mehr und wird nur EINMAL abgelöst: Der Nachfolger schreibt in
    /// den Verläufen von `old` weiter, ein zweiter erbte, was der erste dort hinterließ.
    /// Nachfolger baut man in `pool::Pool::scope`, sonst fehlt ihnen das Licht von `old`, und das
    /// erste Bild rechnet es am Stück.
    ///
    /// - Das Gelände beginnt mit der Form, die `old` zeigte, und gleitet in `settle_seconds` in
    ///   die eigene. Dafür muss der Stand mit `carry` von `old` gebaut sein, sonst wechselt die
    ///   Form hart.
    /// - Das Wasser strömt weiter, wo es zuletzt zu sehen war, statt neu anzulaufen. Im ersten Bild
    ///   steht es noch so da, außer ohne Deckel (`water_sim_budget=0`).
    /// - Verlauf von TAAU und Wolken, Kamera, Bildzähler und Auflösung laufen weiter. Wo die Welt
    ///   gleich blieb, steht das Bild, wo sie sich änderte, blendet es über den Verlauf des TAAU
    ///   hinein (`taa_frames`), statt in einem Bild dazustehen: Im Zeitraffer sieht man sonst jeden Tausch.
    pub fn continue_from(&mut self, old: &Renderer) {
        debug_assert!(old.rest.is_none(), "erst `finish`: Der Rest des letzten Bilds schreibt die Verläufe");
        self.passes.water.continue_from(&old.passes.water);
        if self.settle_seconds > 0.0 && self.passes.can_glide(old.lift.base()) {
            self.passes.glide_from(&old.passes);
            self.lift.continue_from(&old.lift);
            self.swap_most = self.lift.most();
            self.lift_changed = true;
            self.settle = [0.0; 2];
            self.hurry = self.hurry_now();
        }
        if old.targets.output != self.targets.output || old.targets.view != self.targets.view || old.seen.is_none() {
            return;
        }
        self.passes.continue_from(&old.passes);
        self.prev_view_proj = old.prev_view_proj;
        self.frame_index = old.frame_index;
        self.seen = old.seen.clone();
        self.scale = old.scale;
    }

    /// Nach so vielen Bildern wiederholt sich der Versatz des TAAU.
    pub fn jitter_phases(&self) -> u32 {
        jitter_phases(self.targets.size[1] as f32 / self.targets.output[1] as f32)
    }

    /// Das nächste Bild beginnt ohne Verlauf, die Weltfelder bleiben.
    pub fn mark_history_lost(&mut self) {
        self.seen = None;
    }

    /// Interne Auflösung ab dem nächsten Bild (`pace::Pace::scale`), `None` = `render_scale`.
    /// Der Verlauf des TAAU und der Wolken überlebt den Wechsel, Weltfelder und Detailstufen
    /// hängen nicht daran.
    pub fn set_scale(&mut self, scale: Option<f32>) {
        self.scale = scale;
    }

    /// 1 / Bildhöhe für die Wahl der Detailstufen: die gewählte Auflösung, nicht die geregelte.
    /// Sonst wechselte mit ihr auch die Geometrie.
    fn lod_texel(&self) -> f32 {
        let nominal = internal_size(self.targets.output, self.switches.get("render_scale"));
        1.0 / if self.scale.is_some() { nominal[1] } else { self.targets.size[1] } as f32
    }

    /// Legt die Ziele neu an, wenn Ausgabegröße oder interne Auflösung nicht mehr passen.
    fn fit_targets(&mut self, gpu: &Gpu, view: [u32; 2]) {
        let free = self.accumulated.is_none();
        let output = if free { limited_size(view, self.switches.get("out_max")) } else { view };
        let scale = if free { self.scale.unwrap_or(self.switches.get("render_scale")) } else { 1.0 };
        let size = internal_size(output, scale);
        if size == self.targets.size && output == self.targets.output && view == self.targets.view {
            return;
        }
        self.trace.event(format!("Bildgröße {}×{}, intern {}×{}", view[0], view[1], size[0], size[1]));
        // Nur die interne Auflösung ist anders: Was über Bilder hinweg sammelt, liest sein
        // Vorbild einmal in der alten Größe.
        let keep = free && self.scale.is_some() && output == self.targets.output;
        self.targets = Targets::new(&gpu.device, &self.layouts, size, output, view);
        self.passes.resize(&gpu.device, &self.targets, keep);
        if !keep {
            self.prev_view_proj = None;
            // Die Summe des Referenzbilds ist neu und leer.
            self.accumulated = self.accumulated.map(|_| 0);
        }
    }

    /// Liest alle Shader neu und baut die Pässe; bei Fehler bleibt der alte Stand.
    pub fn reload_shaders(&mut self, gpu: &Gpu) -> anyhow::Result<()> {
        self.rebuild(gpu)
    }

    fn rebuild(&mut self, gpu: &Gpu) -> anyhow::Result<()> {
        let programs = gpu.programs.enter();
        self.shaders.set_virtual("generated/weather.wgsl", fields::light::weather_wgsl(&self.switches));
        self.passes = build_passes(
            gpu,
            &self.shaders,
            &self.layouts,
            &self.scene,
            &self.fields,
            &self.targets,
            &self.switches,
            // Die Gerinnefelder stehen schon, hier wächst nichts.
            &Default::default(),
            self.output_format,
            None,
            None,
        )?;
        programs.keep();
        self.mark_fields_dirty();
        self.lift.strike_again();
        self.prev_view_proj = None;
        // Muster über mehrere Bilder (Jitter, Wolken) beginnen mit den neuen Verläufen von vorn, das Referenzbild auch.
        self.frame_index = 0;
        self.accumulated = self.accumulated.map(|_| 0);
        Ok(())
    }

    /// Weltfelder im nächsten Bild neu rechnen.
    pub fn mark_fields_dirty(&mut self) {
        self.fields_state = None;
        self.seen = None;
    }

    /// Ab jetzt gejitterte Bilder mitteln (Referenzbild), ab dem nächsten von vorn.
    pub fn start_accumulation(&mut self) {
        self.accumulated = Some(0);
    }

    /// Zurück zum normalen Bild (TAAU, `render_scale`).
    pub fn stop_accumulation(&mut self) {
        self.accumulated = None;
    }

    /// Prüfwerte des zuletzt gerenderten Bilds, s. `passes::probe`.
    pub fn probe(&self, gpu: &Gpu) -> Vec<[f32; 4]> {
        self.passes.probe(gpu, &self.frame.bind_group, &self.targets)
    }

    /// Rechnet die Weltfelder eines Stands und zeichnet ein erstes Bild, das niemand sieht, während ein anderer Faden
    /// sein Ladebild zeigt. Rund 0,5 s GPU, in Stücken: ungerufen stünde so lange das erste Bild.
    pub fn first_frame(&mut self, gpu: &Gpu, camera: &Camera) {
        self.fields_aside(gpu, || *camera);
        let [width, height] = self.targets.view;
        let unseen = gpu.device.texture_own(&texture_2d(
            "erstes Bild",
            [width, height],
            self.output_format,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        ));
        self.draw(gpu, camera, 0.0, 0.0, &unseen.create_view(&Default::default()), true);
    }

    /// `advance` bis zum Ende, für einen eigenen Faden: wartet jede Scheibe ab, ohne die Bilder daneben aufzuhalten.
    /// `camera` wird je Scheibe gefragt: Bewegt sie sich inzwischen, liegen die Relief-Fenster trotzdem richtig.
    pub fn fields_aside(&mut self, gpu: &Gpu, camera: impl Fn() -> Camera) {
        let mut done = false;
        while !done {
            let slice = self.slice(gpu, &camera(), frame::ASIDE_MS);
            done = slice.0;
            gpu.wait_aside(slice.1);
        }
    }

    /// Rechnet an den Weltfeldern eines Stands weiter, den noch niemand sieht: je Aufruf eine
    /// Scheibe von höchstens rund `budget_ms` GPU, eingereicht, nicht abgewartet. `true`: die
    /// Felder stehen, das nächste `render` rechnet sie nicht noch einmal. `camera` sagt, worum
    /// die feinen Relief-Fenster liegen sollen; was sich bis zum ersten Bild ändert, zieht
    /// dieses nach. Auch großer Speicher, den erst dieses Bild beschriebe, ist dann schon genullt
    /// (`fresh`), deshalb darf der Stand noch kein Bild gezeichnet haben. Mit `timer` misst sie mit, und das Budget gilt
    /// für diese GPU statt für die, auf der die Kosten geschätzt sind.
    pub fn advance(&mut self, gpu: &Gpu, camera: &Camera, budget_ms: f32) -> bool {
        self.slice(gpu, camera, budget_ms).0
    }

    /// Die feinen Relief-Fenster backt nicht `advance`, sondern erst das Bild nach dem Tausch: für schwache GPUs im
    /// Zeitraffer, dafür ist naher Fels dort kurz gröber. Bis zum Tausch hält der gezeigte Stand selbst die
    /// Fenster seines Vorgängers, ein dritter Satz kostete bis zu 320 MiB.
    pub fn windows_later(&self, later: bool) {
        self.passes.fields.relief().windows_later.set(later);
    }

    fn slice(&mut self, gpu: &Gpu, camera: &Camera, budget_ms: f32) -> (bool, Option<wgpu::SubmissionIndex>) {
        assert!(self.frame_index == 0, "`advance` nach dem ersten Bild löschte dessen Wasser");
        self.trace.begin();
        let mut uniforms = still_uniforms(&self.scene, &self.targets, camera, &self.switches);
        uniforms.sun_color.w = self.lod_texel();
        self.frame.update(&gpu.queue, &uniforms, &self.switches);
        if let Some(t) = &self.timer {
            t.begin_aside();
        }
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("advance") });
        let ctx = FrameCtx {
            frame: &self.frame.bind_group,
            surface: self.passes.fields.surface(),
            light: self.passes.fields.light(),
            targets: &self.targets,
            // Gezeichnet wird nichts; irgendein Ziel verlangt der Kontext.
            output: &self.targets.hdr,
            switches: &self.switches,
            camera: *camera,
            time: 0.0,
            timer: self.timer.as_ref(),
            world_dirty: false,
            accumulate: false,
            field_ms: self.field_ms,
            share: self.share,
            queue: &gpu.queue,
            uniforms: &uniforms,
            lifted: self.lift.revision(),
            trace: &self.trace,
            parts: None,
        };
        let done = self.passes.advance(&mut encoder, &ctx, budget_ms);
        let submission = gpu.queue.submit([encoder.finish()]);
        if let Some(t) = &self.timer {
            t.submitted(&gpu.queue);
        }
        (done, submission)
    }

    /// Reicht den Rest des letzten Bilds ein (`halves`), falls er noch fehlt. Vorher liest niemand, was es schreibt:
    /// `output`, [`Renderer::moved`] und die Verläufe, die ein Nachfolger übernimmt.
    pub fn finish(&mut self, gpu: &Gpu) -> Option<wgpu::SubmissionIndex> {
        let submission = gpu.queue.submit([self.rest.take()?]);
        if let Some(t) = &self.timer {
            t.submitted(&gpu.queue);
        }
        submission
    }

    /// Ein Bild nach `output` (Größe = `size()`), eingereicht, nicht abgewartet. Mit `halves` erst zur Hälfte.
    pub fn render(
        &mut self,
        gpu: &Gpu,
        camera: &Camera,
        time: f32,
        dt: f32,
        output: &wgpu::TextureView,
    ) -> Option<wgpu::SubmissionIndex> {
        self.draw(gpu, camera, time, dt, output, false)
    }

    /// `aside`: in Stücken, jedes abgewartet (`frame::Parts`). So kommt auch das erste Bild ohne Deckel für die Strömung
    /// (Standbild, Film): Sie läuft darin Sekunden lang ein.
    fn draw(
        &mut self,
        gpu: &Gpu,
        camera: &Camera,
        time: f32,
        dt: f32,
        output: &wgpu::TextureView,
        aside: bool,
    ) -> Option<wgpu::SubmissionIndex> {
        self.finish(gpu);
        self.trace.begin();
        // Wer sein erstes Bild schon vor dem Tausch zeichnet, braucht den Vorgänger danach noch.
        if self.settled() && self.frame_index > 0 {
            let mut old = Vec::new();
            self.passes.release_then(&mut old);
            if !old.is_empty() {
                let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
                std::thread::spawn(move || gpu::release(&device, &queue, old));
            }
        }
        self.fit_targets(gpu, self.targets.view);
        self.passes.moving.prepare(gpu, &self.shaders, &self.layouts, &self.switches);
        if self.fields_state.is_none() {
            self.trace.event("erstes Bild des Stands");
        }
        let taa = passes::taa::active(&self.switches, self.accumulated.is_some());
        let scale = self.targets.size[1] as f32 / self.targets.output[1] as f32;
        let jitter = match self.accumulated {
            Some(k) => frame::halton_jitter(k),
            None if taa || self.switches.on("jitter") => frame::halton_jitter(self.frame_index % self.jitter_phases()),
            None => glam::Vec2::ZERO,
        };
        let mut uniforms = FrameUniforms::new(
            &self.scene.manifest,
            &FrameInput {
                camera,
                size: self.targets.size,
                output: self.targets.view,
                time,
                dt,
                frame_index: self.frame_index,
                prev_view_proj: self.prev_view_proj,
                jitter,
                accumulated: self.accumulated.unwrap_or(0),
            },
        );
        fields::light::apply_sun(&mut uniforms, &self.switches);
        // Weich an beiden Enden.
        let settle = match self.settle_at {
            Some(x) if self.settle != [1.0; 2] => x.clamp(self.settle[1].min(1.0), 1.0),
            _ => self.settle[0] * self.settle[0] * (3.0 - 2.0 * self.settle[0]),
        };
        let hold = self.switches.get("settle_hold");
        let [now, before] = if hold < 1.0 { [hold; 2] } else { [settle, self.settle[1]] };
        self.lift.update(&gpu.queue, std::mem::take(&mut self.lift_changed));
        for area in self.lift.upload_strokes(&gpu.queue) {
            if self.switches.on("surface_raise") {
                self.passes.fields.relief().raise(area);
            }
        }
        self.live.update(&gpu.queue);
        let most = if self.switches.on("lift") { self.lift.most() } else { 0.0 };
        uniforms.ambient.w = (self.lift.struck_since() && self.switches.on("surface_raise")) as u32 as f32;
        uniforms.settle = glam::Vec4::new(now, before, most, self.live.running(time) as u32 as f32);
        // Das Vorbild zählt mit: Im letzten Bild ist die Form fertig, die Bewegung noch nicht.
        // Und wo der alte Boden noch steht, liegt er so weit daneben wie beim Tausch; davon steckt in `most` noch,
        // was V vor sich hat.
        uniforms.sun_dir.w = most + if before < 1.0 { fields::rest::MOST + now * self.swap_most } else { 0.0 };
        // Auch ohne Übergang: Dunst und Tonwerte sparen danach mit, und der erste Stand soll aussehen wie die späteren.
        if self.settled() {
            self.hurry = self.hurry_now();
        }
        uniforms.camera.w = self.hurry;
        uniforms.sun_color.w = self.lod_texel();
        uniforms.jitter.z = if taa { scale.log2() } else { 0.0 };
        // Neuer Stand (Schalter, Shader): das gesammelte Vorbild zeigt etwas anderes.
        let same = self.seen.as_deref().is_some_and(|old| self.switches.same_except(old, CONTINUOUS));
        uniforms.jitter.w = (self.prev_view_proj.is_some() && same) as u32 as f32;
        self.frame.update(&gpu.queue, &uniforms, &self.switches);
        if let Some(t) = &self.timer {
            t.begin();
        }
        let new_encoder =
            || gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        let mut encoder = new_encoder();
        let aside = aside || self.fields_state.is_none() && self.switches.get("water_sim_budget") <= 0.0;
        let parts = aside.then(|| frame::Parts { device: gpu.device.clone(), done: Default::default() });
        let halves = self.halves && !aside;
        let ctx = FrameCtx {
            frame: &self.frame.bind_group,
            surface: self.passes.fields.surface(),
            light: self.passes.fields.light(),
            targets: &self.targets,
            output,
            switches: &self.switches,
            camera: *camera,
            time,
            timer: self.timer.as_ref(),
            world_dirty: self.fields_state.is_none(),
            accumulate: self.accumulated.is_some(),
            field_ms: self.field_ms,
            share: self.share,
            queue: &gpu.queue,
            uniforms: &uniforms,
            lifted: self.lift.revision(),
            trace: &self.trace,
            parts: parts.as_ref(),
        };
        self.trace.stage("Vorbereiten");
        let mut submission = None;
        self.passes.record(&mut encoder, &ctx, |encoder| {
            if halves {
                submission = gpu.queue.submit([std::mem::replace(encoder, new_encoder()).finish()]);
                if let Some(t) = &self.timer {
                    t.halved();
                }
            }
        });
        for part in parts.map_or(Vec::new(), |p| p.done.into_inner()) {
            gpu.wait_aside(gpu.queue.submit([part]));
        }
        self.rest = Some(encoder.finish());
        if !halves {
            submission = self.finish(gpu);
        }
        if aside {
            gpu.wait_aside(submission.clone());
        }
        self.trace.stage("Einreichen");
        self.fields_state = Some(self.switches.values().to_vec());
        self.seen = self.fields_state.clone();
        self.prev_view_proj = Some(uniforms.view_proj_stable);
        self.uniforms = uniforms;
        let next = (self.settle[0] + dt / self.settle_seconds.max(1e-3)).min(1.0);
        self.settle = [if self.settle_at.is_some() { settle } else { next }, settle];
        if self.settled() {
            // Nur der Übergang braucht die Kopie für den Zeiger (~25 MB).
            self.fields.set_opening(None);
        }
        self.frame_index = self.frame_index.wrapping_add(1);
        self.accumulated = self.accumulated.map(|k| k + 1);
        submission
    }
}

/// Für alles, was vor dem ersten Bild rechnet.
fn still_uniforms(scene: &scene::Scene, targets: &Targets, camera: &Camera, switches: &Switches) -> FrameUniforms {
    let input = FrameInput {
        camera,
        size: targets.size,
        output: targets.view,
        time: 0.0,
        dt: 0.0,
        frame_index: 0,
        prev_view_proj: None,
        jitter: glam::Vec2::ZERO,
        accumulated: 0,
    };
    let mut uniforms = FrameUniforms::new(&scene.manifest, &input);
    fields::light::apply_sun(&mut uniforms, switches);
    uniforms
}

#[allow(clippy::too_many_arguments)]
fn build_passes(
    gpu: &Gpu,
    shaders: &shader::ShaderLib,
    layouts: &Layouts,
    scene: &scene::Scene,
    fields: &FieldStore,
    targets: &Targets,
    switches: &Switches,
    memory: &RefCell<scene::Memory>,
    output_format: wgpu::TextureFormat,
    carry: Option<&Carry>,
    turns: Option<frame::Turns>,
) -> anyhow::Result<passes::Passes> {
    gpu.validated(|| {
        passes::Passes::new(&PassInit {
            device: &gpu.device,
            queue: &gpu.queue,
            shaders,
            layouts,
            scene,
            fields,
            targets,
            switches,
            memory,
            output_format,
            carry,
            turns,
            step: carry.and_then(|c| c.ground.as_ref()).map(|old| old.step(scene)).transpose()?,
        })
    })
}

/// Offscreen-Ziel mit Rücklesen, für alles ohne Fenster (`rr`, `riversim --still`, Tests).
pub struct Offscreen {
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    readback: wgpu::Buffer,
    size: [u32; 2],
    padded_row: u32,
}

impl Offscreen {
    pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

    pub fn new(device: &wgpu::Device, size: [u32; 2]) -> Offscreen {
        let texture = device.texture(&texture_2d(
            "offscreen",
            size,
            Self::FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        ));
        let padded_row =
            (size[0] * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.buffer(
            "offscreen readback",
            padded_row as u64 * size[1] as u64,
            wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Offscreen { texture, view, readback, size, padded_row }
    }

    /// Wartet auf die GPU und liefert RGBA8 (sRGB), Zeile 0 oben, dicht gepackt.
    pub fn read(&self, gpu: &Gpu) -> Vec<u8> {
        let [w, h] = self.size;
        let mut encoder =
            gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("readback") });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([encoder.finish()]);
        self.readback.map_async(wgpu::MapMode::Read, .., |r| r.expect("Rücklesen"));
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU antwortet");
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        {
            let data = self.readback.get_mapped_range(..).expect("gemappt");
            for row in data.chunks_exact(self.padded_row as usize) {
                out.extend_from_slice(&row[..(w * 4) as usize]);
            }
        }
        self.readback.unmap();
        out
    }
}
