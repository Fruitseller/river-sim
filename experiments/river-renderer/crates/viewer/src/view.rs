//! `rr view`: Fenster mit frei beweglicher Kamera.
//!
//! Start exakt an der Export-Kamera. WASD fahren, Q/E runter/hoch, Shift
//! schneller, rechte (oder linke) Maustaste ziehen = umsehen. R lädt Shader
//! neu, Tab wählt einen Schalter, Leertaste schaltet ihn, C zurück zur
//! Export-Kamera, P druckt die Kamera.

use std::sync::Arc;
use std::time::Instant;

use glam::{Mat4, Vec3};
use renderer::{Camera, Gpu, Renderer};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use crate::Args;
use crate::orbit::Ground;

pub fn run(args: &Args) -> anyhow::Result<()> {
    let scene = args.scene()?;
    let switches = args.switches()?;
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App { pending: Some((scene, switches, args.shader_dir())), state: None, error: None };
    event_loop.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

struct App {
    pending: Option<(scene::Scene, renderer::Switches, std::path::PathBuf)>,
    state: Option<State>,
    error: Option<anyhow::Error>,
}

/// Fensterfläche samt Konfiguration (auch für `rr bench --window 1`).
pub struct Screen {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

impl Screen {
    pub fn new(window: Arc<Window>, vsync: bool) -> anyhow::Result<(Gpu, Screen)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let size = window.inner_size();
        let surface = instance.create_surface(window)?;
        let gpu = Gpu::with_instance(instance, Some(&surface))?;
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or_else(|| anyhow::anyhow!("Fläche wird vom Adapter nicht unterstützt"))?;
        let caps = surface.get_capabilities(&gpu.adapter);
        config.format =
            caps.formats.iter().copied().find(|f| f.has_srgb_suffix()).unwrap_or(config.format.add_srgb_suffix());
        // Kein stilles Ausweichen: die Messung muss nennen können, was wirklich gilt.
        config.present_mode = match vsync || !caps.present_modes.contains(&wgpu::PresentMode::Immediate) {
            true => wgpu::PresentMode::Fifo,
            false => wgpu::PresentMode::Immediate,
        };
        surface.configure(&gpu.device, &config);
        Ok((gpu, Screen { surface, config }))
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    pub fn size(&self) -> [u32; 2] {
        [self.config.width, self.config.height]
    }

    pub fn describe(&self) -> String {
        let vsync = if self.config.present_mode == wgpu::PresentMode::Fifo { "VSync an" } else { "VSync aus" };
        format!("{vsync} ({:?})", self.config.present_mode)
    }

    pub fn resize(&mut self, gpu: &Gpu, size: [u32; 2]) {
        if size[0] > 0 && size[1] > 0 {
            (self.config.width, self.config.height) = (size[0], size[1]);
            self.surface.configure(&gpu.device, &self.config);
        }
    }

    /// Nächstes Bild der Fläche, `None` (verdeckt, veraltet) = später noch einmal.
    pub fn acquire(&self, gpu: &Gpu) -> Option<(wgpu::SurfaceTexture, wgpu::TextureView)> {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&gpu.device, &self.config);
                return None;
            }
            _ => return None,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor { format: Some(self.config.format), ..Default::default() });
        Some((frame, view))
    }
}

struct State {
    window: Arc<Window>,
    screen: Screen,
    ground: Ground,
    gpu: Gpu,
    renderer: Renderer,
    fly: Fly,
    keys: std::collections::HashSet<KeyCode>,
    looking: bool,
    selected: usize,
    start: Instant,
    last: Instant,
    frames: u32,
    fps_since: Instant,
}

/// Freie Kamera: Position + Gier/Nick (Godot: Gier 0 blickt nach −Z).
/// Bis zur ersten Eingabe gilt die Export-Matrix unverändert.
struct Fly {
    export: Camera,
    moved: bool,
    pos: Vec3,
    yaw: f32,
    pitch: f32,
    speed: f32,
}

impl Fly {
    fn new(export: Camera, world_size: f32) -> Fly {
        let f = export.forward();
        Fly {
            export,
            moved: false,
            pos: export.position(),
            yaw: (-f.x).atan2(-f.z),
            pitch: f.y.clamp(-1.0, 1.0).asin(),
            speed: world_size / 15.0,
        }
    }

    fn camera(&self) -> Camera {
        if !self.moved {
            return self.export;
        }
        let m = Mat4::from_translation(self.pos) * Mat4::from_rotation_y(self.yaw) * Mat4::from_rotation_x(self.pitch);
        Camera { world_from_camera: m, ..self.export }
    }

    fn reset(&mut self) {
        *self = Fly::new(self.export, self.speed * 15.0);
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let Some((scene, switches, shaders)) = self.pending.take() else { return };
        match State::new(el, scene, switches, &shaders) {
            Ok(s) => self.state = Some(s),
            Err(e) => {
                self.error = Some(e);
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(s) = self.state.as_mut() else { return };
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(size) => s.resize([size.width, size.height]),
            WindowEvent::MouseInput { state, button: MouseButton::Right | MouseButton::Left, .. } => {
                s.looking = state == ElementState::Pressed;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else { return };
                if event.state == ElementState::Pressed {
                    if !event.repeat {
                        s.key(code, el);
                    }
                    s.keys.insert(code);
                } else {
                    s.keys.remove(&code);
                }
            }
            WindowEvent::RedrawRequested => s.redraw(),
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        let Some(s) = self.state.as_mut() else { return };
        if let DeviceEvent::MouseMotion { delta } = event
            && s.looking
        {
            s.fly.moved = true;
            s.fly.yaw -= delta.0 as f32 * 0.003;
            s.fly.pitch = (s.fly.pitch - delta.1 as f32 * 0.003).clamp(-1.55, 1.55);
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(s) = &self.state {
            s.window.request_redraw();
        }
    }
}

impl State {
    fn new(
        el: &ActiveEventLoop,
        scene: scene::Scene,
        switches: renderer::Switches,
        shaders: &std::path::Path,
    ) -> anyhow::Result<State> {
        let [vw, vh] = scene.manifest.camera.viewport;
        // Exportgröße in logischen Pixeln halbiert (Retina): gleiches Seitenverhältnis.
        let attrs = Window::default_attributes()
            .with_title("rr view")
            .with_inner_size(winit::dpi::LogicalSize::new(vw as f64 / 2.0, vh as f64 / 2.0));
        let window = Arc::new(el.create_window(attrs)?);
        let (gpu, screen) = Screen::new(window.clone(), true)?;
        let ground = Ground::new(&scene)?;
        let camera = Camera::from_scene(&scene.manifest.camera);
        let world_size = scene.manifest.world.world_size;
        let renderer = Renderer::new(&gpu, scene, switches, shaders, screen.format(), screen.size())?;
        println!(
            "rr view: {} | {}×{} | Schalter: {}",
            gpu.describe(),
            screen.size()[0],
            screen.size()[1],
            renderer.switches.describe()
        );
        let now = Instant::now();
        Ok(State {
            window,
            screen,
            ground,
            gpu,
            renderer,
            fly: Fly::new(camera, world_size),
            keys: Default::default(),
            looking: false,
            selected: 0,
            start: now,
            last: now,
            frames: 0,
            fps_since: now,
        })
    }

    fn resize(&mut self, size: [u32; 2]) {
        self.screen.resize(&self.gpu, size);
        self.renderer.resize(&self.gpu, size);
    }

    fn key(&mut self, code: KeyCode, el: &ActiveEventLoop) {
        let decls = self.renderer.switches.decls();
        match code {
            KeyCode::Escape => el.exit(),
            KeyCode::KeyR => match self.renderer.reload_shaders(&self.gpu) {
                Ok(()) => println!("Shader neu geladen"),
                Err(e) => eprintln!("Shader-Fehler (alter Stand bleibt):\n{e:#}"),
            },
            KeyCode::Tab => {
                self.selected = (self.selected + 1) % decls.len();
                let d = decls[self.selected];
                println!("Schalter {} = {} ({})", d.name, self.renderer.switches.values()[self.selected], d.doc);
            }
            KeyCode::Space => {
                self.renderer.switches.toggle(self.selected);
                println!("{}", self.renderer.switches.describe());
            }
            KeyCode::KeyC => self.fly.reset(),
            KeyCode::KeyP => {
                let c = self.fly.camera();
                println!("Kamera: pos {:?} vorwärts {:?}", c.position(), c.forward());
            }
            _ => {}
        }
    }

    fn redraw(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32();
        self.last = now;
        self.fly_step(dt);

        let Some((frame, view)) = self.screen.acquire(&self.gpu) else { return };
        let t = (now - self.start).as_secs_f32();
        let camera = self.fly.camera();
        if self.fly.moved {
            // Schärfe auf die Bildmitte ziehen, geglättet wie in Atmosphere.gd (0,15 s).
            let hit = self.ground.hit(camera.position(), camera.forward(), 400.0);
            self.renderer.focus += (hit - self.renderer.focus) * (1.0 - (-dt / 0.15).exp());
        }
        self.renderer.render(&self.gpu, &camera, t, dt, &view);
        self.gpu.queue.present(frame);

        self.frames += 1;
        let since = (now - self.fps_since).as_secs_f32();
        if since > 0.5 {
            let d = self.renderer.switches.decls()[self.selected];
            self.window.set_title(&format!(
                "rr view | {:.1} ms | [Tab] {} = {}",
                since * 1000.0 / self.frames as f32,
                d.name,
                self.renderer.switches.values()[self.selected]
            ));
            self.frames = 0;
            self.fps_since = now;
        }
    }

    fn fly_step(&mut self, dt: f32) {
        let k = |c| self.keys.contains(&c);
        let (f, r) = {
            let cam = self.fly.camera();
            let m = cam.world_from_camera;
            (-m.z_axis.truncate().normalize(), m.x_axis.truncate().normalize())
        };
        let mut v = Vec3::ZERO;
        if k(KeyCode::KeyW) {
            v += f;
        }
        if k(KeyCode::KeyS) {
            v -= f;
        }
        if k(KeyCode::KeyD) {
            v += r;
        }
        if k(KeyCode::KeyA) {
            v -= r;
        }
        if k(KeyCode::KeyE) {
            v += Vec3::Y;
        }
        if k(KeyCode::KeyQ) {
            v -= Vec3::Y;
        }
        if v != Vec3::ZERO {
            let boost = if k(KeyCode::ShiftLeft) || k(KeyCode::ShiftRight) { 4.0 } else { 1.0 };
            self.fly.moved = true;
            self.fly.pos += v.normalize() * self.fly.speed * boost * dt;
        }
    }
}
