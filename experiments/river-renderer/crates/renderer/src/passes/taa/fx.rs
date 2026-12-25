//! MetalFX Temporal anstelle des eigenen TAAU (Schalter `metalfx`, nur macOS).
//!
//! Der Skalierer hält seinen Verlauf selbst, deshalb reist er bei der Übernahme eines Weltstands mit
//! (`continue_from`). Er entsteht im Hintergrund; bis dahin, ohne Unterstützung, außerhalb seiner
//! Auflösungen und nach einem Abbruch der GPU rechnet das TAAU. Wer dran ist, steht vor dem Bild fest
//! ([`Fx::prepare`]): Mip-Versatz und Verlauf hängen daran.
//!
//! Er rechnet in einem eigenen Befehlspuffer, mitten im Bild: [`Fx::record`] hält zurück, was davor liegt, und
//! [`Fx::submit`] reicht beides ein, unmittelbar vor dem Rest (`Renderer::finish`).

use std::cell::RefCell;
use std::time::Instant;

use crate::Gpu;
use crate::frame::{FrameCtx, ImageCompute, Layouts, PassInit, storage_entry, tex_entry};
use crate::memory::Tracked;
use crate::metalfx::{MARGIN, Receipt, STEADY, Soon, Upscale, Upscaler};
use crate::passes::taa::water_entry;
use crate::shader::ShaderLib;
use crate::switches::Switches;
use crate::targets::{HDR_FORMAT, MOTION_FORMAT, Targets};

pub const PASS: &str = "post/metalfx";
const REACTIVE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// Größte interne Auflösung und Ausgabe.
type Sizes = [[u32; 2]; 2];

pub struct Fx {
    /// Nur auf macOS: Anderswo gibt es keinen Abnehmer, und nicht jede GPU schreibt R8Unorm.
    fill: Option<ImageCompute>,
    /// `fill` ist gebaut oder nicht zu haben.
    tried: bool,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    builder: Builder<Upscaler>,
    /// Entsteht mit dem ersten Bild einer Größe und geht, wenn er für sie ausfällt.
    images: Option<Images>,
    /// Er rechnet das Bild, das gerade entsteht.
    due: bool,
    /// Das vorige Bild kam von ihm, sein Verlauf gilt. Nie ohne `images`.
    running: bool,
    waiting: Option<Waiting>,
}

/// Ein aufgezeichnetes Bild, das noch nicht eingereicht ist.
struct Waiting {
    /// Alles bis zu seinen Eingaben.
    before: wgpu::CommandBuffer,
    depth: wgpu::Texture,
    jitter: glam::Vec2,
    reset: bool,
    receipt: Receipt,
}

struct Images {
    sizes: Sizes,
    color: wgpu::TextureView,
    motion: wgpu::TextureView,
    reactive: wgpu::TextureView,
    output: wgpu::TextureView,
}

impl Images {
    fn new(device: &wgpu::Device, sizes: Sizes) -> Images {
        use wgpu::TextureUsages as U;
        let [input, output] = sizes;
        let view = |label, [width, height]: [u32; 2], format, usage| {
            let texture = device.texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: usage | U::TEXTURE_BINDING | U::STORAGE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            texture.create_view(&Default::default())
        };
        Images {
            sizes,
            color: view("metalfx color", input, HDR_FORMAT, U::empty()),
            motion: view("metalfx motion", input, MOTION_FORMAT, U::empty()),
            reactive: view("metalfx reactive", input, REACTIVE_FORMAT, U::empty()),
            output: view("metalfx output", output, HDR_FORMAT, U::RENDER_ATTACHMENT),
        }
    }
}

/// Baut `T` für die Größen, die gerade gebraucht werden, sobald sie [`STEADY`] lang stehen, und nichts
/// Zweites daneben: Ein Bau lässt sich nicht abbrechen. Nur wer den Schalter aus- und wieder anmacht, hat kurz
/// zwei, denn der alte läuft ohne seinen `Builder` zu Ende.
struct Builder<T> {
    asked: Option<(Sizes, Instant)>,
    made: Option<(Sizes, Soon<T>)>,
}

impl<T> Default for Builder<T> {
    fn default() -> Self {
        Builder { asked: None, made: None }
    }
}

impl<T: Send + 'static> Builder<T> {
    /// `None`: noch nicht da oder nicht zu haben. `at_once` wartet auf den Bau (Prüfläufe).
    fn get(
        &mut self,
        sizes: Sizes,
        now: Instant,
        at_once: bool,
        make: impl FnOnce(Sizes) -> Option<T> + Send + 'static,
    ) -> Option<&T> {
        let since = match self.asked {
            Some((asked, since)) if asked == sizes => since,
            _ => self.asked.insert((sizes, now)).1,
        };
        let busy = self.made.as_mut().is_some_and(|(_, soon)| {
            if at_once {
                soon.wait()
            } else {
                soon.get()
            };
            matches!(soon, Soon::Building(_))
        });
        let fits = self.made.as_ref().is_some_and(|(made, _)| *made == sizes);
        if !fits && !busy && (at_once || now.duration_since(since) >= STEADY) {
            self.made = Some((sizes, Soon::start(move || make(sizes))));
        }
        let (_, soon) = self.made.as_mut().filter(|(made, _)| *made == sizes)?;
        if at_once { soon.wait() } else { soon.get() }
    }

    /// Für diese Größen kein weiterer Versuch.
    fn give_up(&mut self) {
        if let Some((_, soon)) = &mut self.made {
            *soon = Soon::Never;
        }
    }
}

impl Fx {
    pub fn new(init: &PassInit) -> anyhow::Result<Fx> {
        let (tried, mut fill) = (init.switches.on("metalfx"), None);
        if tried {
            fill = build(init.device, init.shaders, init.layouts)?;
        }
        Ok(Fx { fill, tried, state: Default::default() })
    }

    /// Übernimmt Skalierer und Verlauf; `old` zeichnet nie wieder.
    pub fn continue_from(&mut self, old: &Fx) {
        self.state = RefCell::new(old.state.take());
    }

    /// Vor jedem Bild: Rechnet er es? `active`: Es wird überhaupt zeitlich geglättet.
    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        shaders: &ShaderLib,
        layouts: &Layouts,
        switches: &Switches,
        targets: &Targets,
        active: bool,
    ) -> bool {
        if !self.tried && switches.on("metalfx") {
            self.tried = true;
            let programs = gpu.programs.enter();
            match gpu.validated(|| build(&gpu.device, shaders, layouts)) {
                Ok(fill) => {
                    programs.keep();
                    self.fill = fill;
                }
                Err(e) => crate::gpu::note_error(format!("Eingaben für MetalFX: {e:#}")),
            }
        }
        let state = &mut *self.state.borrow_mut();
        let mode = switches.get("metalfx");
        if mode == 0.0 || self.fill.is_none() {
            *state = State::default();
            return false;
        }
        // Referenzbild und Prüfansicht brauchen ihn nicht, auch nicht in ihrer Größe. Danach geht es mit ihm weiter,
        // aber ohne den alten Verlauf.
        if !active {
            (state.due, state.running) = (false, false);
            return false;
        }
        // Für die größte geregelte Auflösung gebaut: Kleinere nimmt er ohne Neuanlage.
        let (size, out) = (targets.size, targets.output);
        let most = crate::internal_size(out, crate::pace::SCALES[crate::pace::SCALES.len() - 1]);
        let sizes = [[size[0].max(most[0]), size[1].max(most[1])], out];
        let device = gpu.device.clone();
        let make = move |[input, output]: Sizes| Upscaler::new(&device, input, output);
        let upscaler = state.builder.get(sizes, Instant::now(), mode >= 2.0, make);
        let broken = upscaler.is_some_and(Upscaler::broken);
        state.due = !broken && upscaler.is_some_and(|u| u.fits(size, out));
        if broken {
            state.builder.give_up();
        }
        if state.images.as_ref().is_some_and(|i| !state.due || i.sizes != sizes) {
            state.images = None;
        }
        // Zu neuen Größen gehört ein neuer Skalierer, auch wenn er im selben Bild fertig ist (`metalfx=2`).
        state.running &= state.images.is_some();
        state.due
    }

    /// Kam das letzte Bild von ihm?
    pub fn running(&self) -> bool {
        self.state.borrow().running
    }

    /// Blieb das letzte Bild aus? Dann steht noch das vorige da. Bricht die GPU ab, zeigt sich das erst, wenn sie so
    /// weit ist.
    pub fn failed(&self) -> bool {
        let state = self.state.borrow();
        state.due && !matches!(&state.builder.made, Some((_, Soon::Ready(u))) if !u.broken())
    }

    /// Als hätte die GPU ein Bild abgebrochen, nur für Tests.
    pub fn give_up(&self) {
        if let Some((_, Soon::Ready(upscaler))) = &self.state.borrow().builder.made {
            upscaler.give_up();
        }
    }

    /// Zeichnet seine Eingaben auf und gibt den Platz seines Bilds zurück; es entsteht erst mit [`Fx::submit`].
    /// `encoder` ist danach ein neuer. `None`: Das TAAU ist dran.
    pub fn record(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &FrameCtx,
        water: &wgpu::TextureView,
    ) -> Option<wgpu::TextureView> {
        let State { builder, images, due, running, waiting } = &mut *self.state.borrow_mut();
        let fill = self.fill.as_ref().filter(|_| *due)?;
        let Some((sizes, Soon::Ready(_))) = &builder.made else { return None };
        let images = images.get_or_insert_with(|| Images::new(device, *sizes));
        if !*running {
            ctx.trace.event("MetalFX beginnt einen Verlauf");
        }
        let views = [&ctx.targets.scene_depth, water, &images.color, &images.motion, &images.reactive];
        let filled = [0, 1].map(|k| (ctx.targets.size[k] + MARGIN).min(sizes[0][k]));
        fill.run(encoder, ctx, &ctx.targets.read_hdr, &views, filled);
        let next = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame, post") });
        let receipt = Receipt::default();
        if let Some(timer) = ctx.timer {
            timer.outside(PASS, receipt.clone());
        }
        let jitter = ctx.uniforms.jitter;
        *waiting = Some(Waiting {
            before: std::mem::replace(encoder, next).finish(),
            depth: ctx.targets.depth.texture().clone(),
            jitter: glam::Vec2::new(jitter.x, jitter.y),
            // Ein neuer Weltstand (w = 2) ist kein Schnitt: Ein Bild ohne Verlauf flimmerte überall.
            reset: jitter.w == 0.0 || !*running,
            receipt,
        });
        *running = true;
        Some(images.output.clone())
    }

    /// Reicht ein, was [`Fx::record`] zurückhielt, und rechnet das Bild. Danach darf der Rest kommen.
    pub fn submit(&self, queue: &wgpu::Queue) {
        let State { builder, images, running, waiting, .. } = &mut *self.state.borrow_mut();
        let Some(Waiting { before, depth, jitter, reset, receipt }) = waiting.take() else { return };
        queue.submit([before]);
        let went = match (images, &builder.made) {
            (Some(images), Some((_, Soon::Ready(upscaler)))) => {
                let u = Upscale {
                    color: images.color.texture(),
                    depth: &depth,
                    motion: images.motion.texture(),
                    reactive: images.reactive.texture(),
                    output: images.output.texture(),
                    jitter,
                    reset,
                };
                upscaler.encode(queue, &u, &receipt)
            }
            _ => false,
        };
        if !went {
            // Dieses eine Bild zeigt noch das vorige, ab dem nächsten rechnet das TAAU.
            crate::gpu::note_error("MetalFX nahm das Bild nicht an".into());
            *running = false;
            builder.give_up();
        }
    }
}

fn build(device: &wgpu::Device, shaders: &ShaderLib, layouts: &Layouts) -> anyhow::Result<Option<ImageCompute>> {
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }
    let types = [
        tex_entry(0, wgpu::TextureSampleType::Depth),
        water_entry(1),
        storage_entry(2, HDR_FORMAT),
        storage_entry(3, MOTION_FORMAT),
        storage_entry(4, REACTIVE_FORMAT),
    ];
    ImageCompute::build(device, shaders, layouts, "post/metalfx in", "passes/taa/fx.wgsl", "cs_main", &types).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    const FRAME: Duration = Duration::from_millis(16);

    fn sizes(k: u32) -> Sizes {
        [[300 + k, 200], [400 + k, 300]]
    }

    /// Wer am Fensterrand zieht, bekommt einen Bau für die Größe, die stehen bleibt.
    #[test]
    fn dragging_the_window_builds_once() {
        let (mut builder, made) = (Builder::<Sizes>::default(), Arc::new(AtomicU32::new(0)));
        let mut now = Instant::now();
        let mut ask = |k: u32, now| {
            let made = made.clone();
            let make = move |s| {
                made.fetch_add(1, Ordering::Relaxed);
                Some(s)
            };
            builder.get(sizes(k), now, false, make).copied()
        };
        for k in 0..60 {
            assert_eq!(ask(k, now), None);
            now += FRAME;
        }
        now += STEADY;
        assert!((0..2000).any(|_| {
            std::thread::sleep(Duration::from_millis(1));
            ask(59, now) == Some(sizes(59))
        }));
        assert_eq!(made.load(Ordering::Relaxed), 1);
    }

    /// Steht die neue Größe, solange der alte Bau noch läuft, wartet sie auf dessen Ende.
    #[test]
    fn never_two_builds_at_once() {
        let mut builder = Builder::<u32>::default();
        let (go, wait) = channel::<()>();
        let start = Instant::now();
        builder.get(sizes(0), start, false, |_| None);
        assert_eq!(builder.get(sizes(0), start + STEADY, false, move |_| wait.recv().ok().map(|()| 0)), None);
        let later = start + 2 * STEADY;
        builder.get(sizes(1), later, false, |_| unreachable!());
        assert_eq!(builder.get(sizes(1), later + STEADY, false, |_| panic!("zweiter Bau")), None);
        assert!(matches!(builder.made, Some((s, Soon::Building(_))) if s == sizes(0)));
        go.send(()).unwrap();
        assert_eq!(builder.get(sizes(1), later + STEADY, true, |_| Some(1)), Some(&1));
        // Prüfläufe warten auch ohne Vorlauf.
        assert_eq!(builder.get(sizes(2), later + STEADY, true, |_| Some(2)), Some(&2));
    }

    #[test]
    fn giving_up_lasts_until_the_next_size() {
        let mut builder = Builder::<u32>::default();
        let now = Instant::now();
        assert_eq!(builder.get(sizes(0), now, true, |_| Some(0)), Some(&0));
        builder.give_up();
        assert_eq!(builder.get(sizes(0), now + STEADY, true, |_| panic!("neuer Versuch")), None);
        assert_eq!(builder.get(sizes(1), now + STEADY, true, |_| Some(1)), Some(&1));
    }
}
