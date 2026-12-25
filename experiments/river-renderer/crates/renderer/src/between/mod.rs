//! Zwischenbild-Betrieb (Schalter `between`): Aus zwei echten Bildern entstehen ein oder zwei dazwischen, und das
//! Spiel zeigt mehr Bilder, als es zeichnet.
//!
//! [`Flow`] hält dafür die Szene ohne Pinselring und Oberfläche: das neue und das vorige echte Bild und, was die
//! Interpolatoren daraus machen. Wer zeigt, holt eines davon auf seine Fläche ([`Flow::show`]) und zeichnet beide
//! frisch darüber.
//!
//! Je echtem Bild: [`Flow::target`] → `Renderer::render` dorthin → [`Flow::judge`]. Sagt es [`Verdict::Between`], sind
//! jetzt die Zwischenbilder ([`Picture::Middle`]) an der Reihe und am Ende der Runde das echte. Ob es welche gibt,
//! entscheidet allein [`judge()`].
//!
//! Es gibt zwei Interpolatoren. Der eigene ([`Own`]) kann jede Phase und läuft überall. MetalFX kann nur die Mitte: Es
//! kommt bei einem Zwischenbild je Paar zum Zug, wenn es da ist, sonst rechnet auch dort der eigene.

mod judge;

pub use judge::{Means, Moment, Plan, Verdict, Why, along, judge};

use std::sync::Arc;
use std::time::Instant;

use crate::memory::Tracked;
use crate::metalfx::{Between, Interpolator, STEADY, Soon, support};
use crate::own::Own;
use crate::programs::Reused;
use crate::shader::ShaderLib;
use crate::targets::{DEPTH_FORMAT, MOTION_FORMAT};
use crate::timer::{Done, GpuTimer, Work};
use crate::{Camera, Gpu, Moved, Renderer, internal_size, limited_size, pace, resources};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picture {
    /// Das neueste echte.
    Real,
    /// Das beim Anteil `t` (0 bis 1) des Wegs vom vorigen echten zum neuesten.
    Middle(f32),
    /// Das vorige echte noch einmal, nach einem Ereignis ([`Verdict::repeats`]).
    Before,
}

/// Bild in Fenstergröße samt seiner Bindung zum Kopieren.
struct Plate {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
}

/// Was an der Bildgröße hängt.
struct Made {
    size: [u32; 2],
    /// Größte interne Auflösung dazu.
    input: [u32; 2],
    since: Instant,
    /// Zwei echte im Wechsel, `newest` ist das letzte.
    real: [Plate; 2],
    newest: usize,
    own: Option<Soon<Own>>,
    metal: Option<Metal>,
}

/// MetalFX und was es über die beiden echten Bilder hinaus braucht.
struct Metal {
    interpolator: Soon<Interpolator>,
    middle: Plate,
    /// Tiefe und Bewegung in der einen Größe, für die der Interpolator gebaut ist. Ein neuer kostet bis zu 0,6 s,
    /// die interne Auflösung regelt das Spiel aber laufend.
    depth: (wgpu::Texture, wgpu::TextureView),
    motion: (wgpu::Texture, wgpu::TextureView),
}

/// Erst mit dem vierten Bild einer Folge rechnet MetalFX wirklich ein Zwischenbild. Beim zweiten und dritten gibt es
/// das neue echte unverändert zurück (gesehen unter macOS 27.2).
const WARM: u32 = 4;
/// Gezeigte Bilder, die zugleich unterwegs sein dürfen: drei je Runde, gemeldet nach gut zwei Runden.
const SHOWING: usize = 8;

pub struct Flow {
    gpu: Arc<Gpu>,
    format: wgpu::TextureFormat,
    over: wgpu::RenderPipeline,
    fit: wgpu::RenderPipeline,
    /// MetalFX nehmen, wo es geht.
    metal: bool,
    made: Option<Made>,
    /// Die beiden letzten echten Bilder, das neueste zuletzt.
    moments: [Option<Moment>; 2],
    /// So viele echte Bilder in Folge hat MetalFX gesehen, das neueste eingeschlossen.
    fed: u32,
    /// Das Zwischenbild dieser Runde liegt in [`Metal::middle`].
    ready: bool,
    showing: Option<GpuTimer>,
    fitting: Option<GpuTimer>,
}

impl Flow {
    /// `format`: das der Fläche, ein sRGB-Format mit 8 Bit. `metal`: MetalFX für die Mitte, wo Gerät und System es
    /// können.
    pub fn new(gpu: &Arc<Gpu>, format: wgpu::TextureFormat, metal: bool) -> anyhow::Result<Flow> {
        let device = &gpu.device;
        let programs = gpu.programs.enter();
        let module = ShaderLib::new(resources::shaders()).module(device, "between/show.wgsl")?;
        let pipeline = |label, entry, target: wgpu::TextureFormat, depth: Option<wgpu::TextureFormat>| {
            device.render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: depth.map(|format| wgpu::DepthStencilState {
                    format,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(target.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let [over, fit] = gpu.validated(|| {
            Ok([
                pipeline("between/over", "fs_over", format, None),
                pipeline("between/fit", "fs_fit", MOTION_FORMAT, Some(DEPTH_FORMAT)),
            ])
        })?;
        programs.keep();
        Ok(Flow {
            gpu: gpu.clone(),
            format,
            over,
            fit,
            metal: metal && support(device).between,
            made: None,
            moments: [None; 2],
            fed: 0,
            ready: false,
            showing: GpuTimer::with_slots(device, &gpu.queue, SHOWING),
            fitting: GpuTimer::new(device, &gpu.queue),
        })
    }

    /// Ziel des nächsten echten Bilds. `most` = Schalter `out_max`.
    pub fn target(&mut self, size: [u32; 2], most: f32) -> wgpu::TextureView {
        if !self.fits(size) {
            let most_scale = pace::SCALES.iter().copied().fold(0.0, f32::max);
            self.made = Some(Made {
                size,
                input: internal_size(limited_size(size, most), most_scale),
                since: Instant::now(),
                real: [self.plate("between real a", size), self.plate("between real b", size)],
                newest: 0,
                own: None,
                metal: None,
            });
            (self.fed, self.ready) = (0, false);
        }
        let m = self.made.as_ref().expect("eben angelegt");
        m.real[1 - m.newest].view.clone()
    }

    fn texture(
        &self,
        label: &str,
        [width, height]: [u32; 2],
        format: wgpu::TextureFormat,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let texture = self.gpu.device.texture_own(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        (texture, view)
    }

    fn plate(&self, label: &str, size: [u32; 2]) -> Plate {
        let (texture, view) = self.texture(label, size, self.format);
        let bind = self.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.over.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
        });
        Plate { texture, view, bind }
    }

    /// Beide Interpolatoren für die Größe `size`, jeder in seinem Thread.
    fn start(&self, size: [u32; 2], input: [u32; 2]) -> (Soon<Own>, Option<Metal>) {
        let (gpu, format) = (self.gpu.clone(), self.format);
        let own = Soon::start(move || {
            let own = Own::new(&gpu, size, format);
            own.map_err(|e| crate::gpu::note_error(format!("eigener Interpolator: {e:#}"))).ok()
        });
        let metal = self.metal.then(|| {
            let middle = self.plate("between middle", size);
            // SAFETY: Bevor jemand es liest, hat MetalFX es ganz beschrieben. wgpu sieht das nicht und nullte es sonst
            // beim ersten Lesen.
            unsafe { middle.texture.mark_externally_initialized() };
            let device = self.gpu.device.clone();
            Metal {
                interpolator: Soon::start(move || Interpolator::new(&device, input, size, format)),
                middle,
                depth: self.texture("between depth", input, DEPTH_FORMAT),
                motion: self.texture("between motion", input, MOTION_FORMAT),
            }
        });
        (own, metal)
    }

    /// S. [`Means::built`]: der eigene Interpolator. Er entsteht, sobald die Größe steht. Bis dahin und ohne ihn soll
    /// niemand Platz für Zwischenbilder freihalten.
    pub fn built(&mut self) -> Option<bool> {
        let Some(m) = &self.made else { return Some(false) };
        if m.own.is_none() && m.since.elapsed() > STEADY {
            self.build();
        }
        let Some(m) = &mut self.made else { return Some(false) };
        if let Some(metal) = &mut m.metal {
            metal.interpolator.get();
        }
        let Some(soon) = &mut m.own else { return Some(false) };
        soon.get();
        match soon {
            Soon::Never => None,
            soon => Some(matches!(soon, Soon::Ready(_))),
        }
    }

    fn build(&mut self) {
        let Some((size, input)) = self.made.as_ref().map(|m| (m.size, m.input)) else { return };
        let (own, metal) = self.start(size, input);
        let m = self.made.as_mut().expect("eben gelesen");
        (m.own, m.metal) = (Some(own), metal);
    }

    /// Wartet, bis die Interpolatoren für die letzte Bildgröße stehen (Prüfläufe, Tests). `false`: Es gibt keinen.
    pub fn wait(&mut self) -> bool {
        if self.made.as_ref().is_some_and(|m| m.own.is_none()) {
            self.build();
        }
        let Some(m) = &mut self.made else { return false };
        if let Some(metal) = &mut m.metal {
            metal.interpolator.wait();
        }
        m.own.as_mut().is_some_and(|soon| soon.wait().is_some())
    }

    /// Rechnet MetalFX in einer solchen Runde? Dann braucht es [`Renderer::moved`] (Schalter `between` im Renderer).
    pub fn takes_metal(&self, plan: Option<Plan>) -> bool {
        plan.is_some_and(|p| p.pictures == 1)
            && match self.made.as_ref().and_then(|m| m.metal.as_ref()) {
                Some(Metal { interpolator: Soon::Ready(i), .. }) => !i.broken(),
                _ => false,
            }
    }

    /// Nach dem Einreichen des Bilds in [`Flow::target`]: Sind jetzt Zwischenbilder dran? Dann rechnet die GPU schon
    /// daran. `now` ist `None` beim Ladebild, `drawn` hat das Bild gezeichnet; `plan` und `across_swaps` wie in
    /// [`Means`].
    pub fn judge(
        &mut self,
        now: Option<Moment>,
        drawn: Option<&Renderer>,
        plan: Option<Plan>,
        across_swaps: bool,
    ) -> Verdict {
        let means = Means { built: self.built(), plan, across_swaps };
        let takes_metal = self.takes_metal(plan);
        let Some(m) = &mut self.made else { return Verdict::Real(Why::Loading) };
        m.newest = 1 - m.newest;
        // `now` entstand bei einem Bild in zwei Hälften vor der zweiten; erst jetzt steht fest, ob es wirklich da ist.
        let now = now.map(|now| Moment { follows: now.follows && drawn.is_none_or(Renderer::follows), ..now });
        self.moments = [self.moments[1], now];
        self.ready = false;
        let fed = std::mem::take(&mut self.fed);
        let verdict = judge(self.moments[0].as_ref(), now.as_ref(), &means);
        let (Verdict::Begin(_) | Verdict::Between, Some(now), Some(drawn)) = (verdict, now, drawn) else {
            return verdict;
        };
        let between = verdict == Verdict::Between;
        let reset = !between || fed == 0;
        let [before, new] = [&m.real[1 - m.newest].texture, &m.real[m.newest].texture];
        if takes_metal
            && let (Some(metal), Some(moved)) = (&m.metal, drawn.moved())
            && let Soon::Ready(interpolator) = &metal.interpolator
        {
            fit(&self.gpu, &self.fit, metal, &moved, self.fitting.as_ref());
            let went = interpolator.encode(
                &self.gpu.queue,
                &Between {
                    color: new,
                    before,
                    depth: &metal.depth.0,
                    motion: &metal.motion.0,
                    output: &metal.middle.texture,
                    camera: &now.camera,
                    // Die Bilder sind schon geglättet, in ihnen steckt kein Versatz mehr.
                    jitter: glam::Vec2::ZERO,
                    dt: now.gap,
                    reset,
                },
            );
            self.fed = match (went, reset) {
                (false, _) => 0,
                (_, true) => 1,
                _ => fed + 1,
            };
            // Bis dahin übernimmt der eigene.
            self.ready = between && self.fed >= WARM;
        }
        if !between || self.ready {
            return verdict;
        }
        let Some(Soon::Ready(own)) = &mut m.own else { return Verdict::Real(Why::Building) };
        let mut encoder = open(&self.gpu, self.fitting.as_ref(), "Vorarbeit");
        let follows = lent(&mut self.fitting, own, |own| own.prepare(&mut encoder, before, new, drawn));
        send(&self.gpu, self.fitting.as_ref(), encoder);
        if follows { verdict } else { Verdict::Begin(Why::History) }
    }

    /// Das nächste echte Bild schließt an keines an.
    pub fn interrupt(&mut self) {
        (self.moments, self.fed, self.ready) = ([None; 2], 0, false);
    }

    /// Haben die Bilder diese Größe?
    pub fn fits(&self, size: [u32; 2]) -> bool {
        self.made.as_ref().is_some_and(|m| m.size == size)
    }

    /// Welt im neuesten echten Bild, `None` = Ladebild oder noch keins.
    pub fn world(&self) -> Option<u32> {
        self.moments[1].map(|m| m.world)
    }

    /// Kamera, aus der dieses Bild die Welt zeigt. `None` vor dem ersten.
    pub fn camera(&self, which: Picture) -> Option<Camera> {
        let now = self.moments[1]?.camera;
        match (which, &self.moments[0]) {
            (Picture::Middle(t), Some(before)) => Some(along(&before.camera, &now, t)),
            (Picture::Before, Some(before)) => Some(before.camera),
            _ => Some(now),
        }
    }

    /// Bringt ein Bild auf die Fläche `view` derselben Größe. Liefert seine Nummer für `pace::Pace::showing`. Danach
    /// kommen Pinselring und Oberfläche, gemessen über [`Flow::timer`], zuletzt [`Flow::shown`]. Ein
    /// [`Picture::Middle`] gibt es nur, bis das nächste echte Bild beurteilt ist, und [`Picture::Before`], bis es
    /// gezeichnet wird.
    pub fn show(&mut self, which: Picture, view: &wgpu::TextureView) -> u64 {
        let Some(m) = &mut self.made else { return 0 };
        if let Some(t) = &self.showing {
            // Oft lesen: So ist je Bild früher wieder ein Platz frei.
            t.collect(&self.gpu.device, &self.gpu.queue);
        }
        let mut encoder = open(&self.gpu, self.showing.as_ref(), "Zeigen");
        let plate = match (which, &m.metal) {
            (Picture::Real, _) => Some(&m.real[m.newest]),
            (Picture::Before, _) => Some(&m.real[1 - m.newest]),
            (Picture::Middle(_), Some(metal)) if self.ready => Some(&metal.middle),
            _ => None,
        };
        if let Some(plate) = plate {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("between/over"),
                color_attachments: &[Some(attachment(view))],
                timestamp_writes: self.showing.as_ref().and_then(|t| t.pass("Kopie")),
                ..Default::default()
            });
            pass.set_pipeline(&self.over);
            pass.set_bind_group(0, &plate.bind, &[]);
            pass.draw(0..3, 0..1);
        } else if let (Picture::Middle(t), Some(Soon::Ready(own))) = (which, &mut m.own) {
            lent(&mut self.showing, own, |own| own.phase(&mut encoder, t, view));
        }
        self.gpu.queue.submit([encoder.finish()]);
        self.showing.as_ref().map_or(0, GpuTimer::serial)
    }

    /// Misst, was zwischen [`Flow::show`] und [`Flow::shown`] noch auf dieselbe Fläche kommt.
    pub fn timer(&self) -> Option<&GpuTimer> {
        self.showing.as_ref()
    }

    /// Alles für dieses Bild ist eingereicht. Ohne diesen Aufruf bleibt es ungemessen.
    pub fn shown(&self) {
        if let Some(t) = &self.showing {
            t.submitted(&self.gpu.queue);
        }
    }

    /// Was die GPU seit dem letzten Mal fertig hat, für `pace::Pace::composed`. Wartet nie auf sie. Beim eigenen
    /// Interpolator steckt das Rechnen der Phase im Zeigen.
    pub fn take_times(&self) -> Vec<(Work, Done)> {
        let mut out = Vec::new();
        for (work, timer) in [(Work::Show, &self.showing), (Work::Inputs, &self.fitting)] {
            if let Some(t) = timer {
                t.collect(&self.gpu.device, &self.gpu.queue);
                out.extend(t.take_ends().into_iter().map(|done| (work, done)));
            }
        }
        if let Some(Metal { interpolator: Soon::Ready(i), .. }) = self.made.as_ref().and_then(|m| m.metal.as_ref()) {
            out.extend(i.take_times().iter().map(|(from, to)| (Work::Middle, Done::span(from * 1e9, to * 1e9))));
        }
        out
    }
}

/// Tiefe und Bewegung des Bilds in die feste Größe.
fn fit(gpu: &Gpu, pipeline: &wgpu::RenderPipeline, metal: &Metal, moved: &Moved, timer: Option<&GpuTimer>) {
    let [depth, motion] = [&moved.depth, &moved.motion].map(|t| t.create_view(&Default::default()));
    let entry = |binding, view| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) };
    let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("between/fit"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[entry(1, &depth), entry(2, &motion)],
    });
    let mut encoder = open(gpu, timer, "Tiefe und Bewegung");
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("between/fit"),
            color_attachments: &[Some(attachment(&metal.motion.1))],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &metal.depth.1,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: timer.and_then(|t| t.pass("Tiefe und Bewegung")),
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
    send(gpu, timer, encoder);
}

/// Der eigene Interpolator misst seine Schritte selbst, solange bekommt er den Timer geliehen.
fn lent<R>(timer: &mut Option<GpuTimer>, own: &mut Own, draw: impl FnOnce(&mut Own) -> R) -> R {
    own.timer = timer.take();
    let said = draw(own);
    *timer = own.timer.take();
    said
}

fn open(gpu: &Gpu, timer: Option<&GpuTimer>, name: &str) -> wgpu::CommandEncoder {
    if let Some(t) = timer {
        t.begin();
    }
    gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some(name) })
}

fn send(gpu: &Gpu, timer: Option<&GpuTimer>, encoder: wgpu::CommandEncoder) {
    gpu.queue.submit([encoder.finish()]);
    if let Some(t) = timer {
        t.submitted(&gpu.queue);
    }
}

fn attachment(view: &wgpu::TextureView) -> wgpu::RenderPassColorAttachment<'_> {
    wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        // Das Dreieck deckt alles.
        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
    }
}
