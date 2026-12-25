//! Mit GPU (nur mit `RR_GPU_TESTS=1`): Ein gemustertes Rechteck zieht vor gemustertem Grund, der anders
//! zieht. Beides ist für jeden Zeitpunkt exakt bekannt, verglichen wird das ganze Bild. Das Rechteck kann auch
//! eine Wolke sein (Tiefe des Grunds, eigene Bewegung), ein Grat vor Wolken oder das Bild verlassen.

use glam::Vec2;
use wgpu::TextureFormat as F;

use super::*;
use crate::frame::{FrameBindings, FrameUniforms, depth_state};
use crate::shader::ShaderLib;
use crate::targets::{Targets, gbuffer_targets};
use crate::{Camera, Offscreen, Switches};

const SIZE: [u32; 2] = [512, 384];

/// Alles in Ausgabepixeln; Farbe, Bewegung und Tiefe derselben Welt.
const WORLD: &str = r#"
#import "common/fullscreen.wgsl"
#import "generated/classes.wgsl"

struct World {
    ground: vec2<f32>,   // Weg je Bild
    block: vec2<f32>,
    lo: vec2<f32>,       // Ecken des Rechtecks zur Zeit 0
    hi: vec2<f32>,
    size: vec2<f32>,
    jitter: vec2<f32>,
    depth: vec2<f32>,    // Tiefenpuffer am Grund und am Rechteck
    cloud: vec2<f32>,    // Tiefe der Wolke, die dort deckt, 0 = keine
    time: f32,
    turn: f32,           // −1 = absichtlich falsche Bewegung
    water: f32,          // Tiefe des Wassers über allem, 0 = keins
    pad: f32,
}
@group(0) @binding(0) var<uniform> world: World;

fn in_block(at: vec2<f32>) -> bool {
    let p = at - world.block * world.time;
    return all(p >= world.lo) && all(p < world.hi);
}

fn tone(p: vec2<f32>) -> vec3<f32> {
    let q = vec2<u32>(vec2<i32>(floor(p)) + 4096);
    let h = ((q.x * 73856093u) ^ (q.y * 19349663u)) * 2654435761u;
    return vec3<f32>((vec3<u32>(h >> 8u, h >> 16u, h >> 24u) & vec3<u32>(255u))) / 255.0;
}

@fragment
fn fs_image(in: FullscreenOut) -> @location(0) vec4<f32> {
    let at = in.pos.xy;
    if (in_block(at)) {
        return vec4<f32>(0.5 + 0.5 * tone((at - world.block * world.time) / 6.0), 1.0);
    }
    return vec4<f32>(0.25 * tone((at - world.ground * world.time) / 10.0), 1.0);
}

struct Out {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec2<f32>,
    @location(2) id: u32,
    @location(3) motion: vec2<f32>,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fs_gbuffer(in: FullscreenOut) -> Out {
    // `size` ist hier intern je Ausgabepixel.
    let hit = in_block((in.pos.xy - world.jitter) / world.size);
    var o: Out;
    o.id = CLASS_TERRAIN << 28u;
    o.motion = world.turn * select(world.ground, world.block, hit && world.cloud.y == 0.0) / vec2<f32>(512.0, 384.0);
    o.depth = select(world.depth.x, world.depth.y, hit);
    return o;
}

// Wie `surface_out`: Wasser über allem, darüber die Wolken aus `passes/clouds/composite.wgsl`.
@fragment
fn fs_surface(in: FullscreenOut) -> @location(0) vec4<f32> {
    let hit = in_block((in.pos.xy - world.jitter) / world.size);
    let depth = select(world.cloud.x, world.cloud.y, hit);
    if (depth == 0.0 && world.water == 0.0) {
        discard;
    }
    return vec4<f32>(world.turn * select(world.ground, world.block, hit) / vec2<f32>(512.0, 384.0), -depth, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct World {
    ground: Vec2,
    block: Vec2,
    lo: Vec2,
    hi: Vec2,
    size: Vec2,
    jitter: Vec2,
    depth: Vec2,
    cloud: Vec2,
    time: f32,
    turn: f32,
    water: f32,
    pad: f32,
}

impl World {
    /// Rechteck und Grund ziehen gegeneinander, zusammen 36 Pixel je Bild. Ein Drittel und die Hälfte
    /// davon sind ganze Pixel, das wahre Bild ist also exakt.
    fn along(axis: Vec2) -> World {
        World {
            ground: axis * -12.0,
            block: axis * 24.0,
            lo: Vec2::new(180.0, 130.0),
            hi: Vec2::new(300.0, 230.0),
            size: Vec2::ONE,
            jitter: Vec2::ZERO,
            depth: Vec2::new(0.01, 0.02),
            cloud: Vec2::ZERO,
            time: 0.0,
            turn: 1.0,
            water: 0.0,
            pad: 0.0,
        }
    }

    fn still() -> World {
        World { ground: Vec2::ZERO, block: Vec2::ZERO, ..World::along(Vec2::X) }
    }

    /// Abstand eines Pixels vom Rand des Rechtecks zur Zeit `t`.
    fn edge_distance(&self, x: usize, y: usize, t: f32) -> f32 {
        let p = Vec2::new(x as f32, y as f32) + 0.5 - self.block * t;
        let out = (self.lo - p).max(p - self.hi);
        if out.max_element() < 0.0 { -out.max_element() } else { out.max(Vec2::ZERO).length() }
    }
}

fn gpu() -> Option<Gpu> {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        eprintln!("übersprungen: RR_GPU_TESTS=1 setzen, um GPU-Tests zu fahren");
        return None;
    }
    Some(Gpu::headless().unwrap())
}

fn texture(gpu: &Gpu, size: [u32; 2], format: F) -> wgpu::Texture {
    gpu.device.texture_own(&wgpu::TextureDescriptor {
        label: Some("between test"),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn world_shaders() -> ShaderLib {
    let mut lib = shader_lib(&resources::shaders(), &default_switches());
    lib.set_virtual("test/world.wgsl", WORLD.into());
    lib
}

struct Rig {
    gpu: Gpu,
    layouts: Layouts,
    image: wgpu::RenderPipeline,
    gbuffer: wgpu::RenderPipeline,
    surface: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    own: Own,
}

impl Rig {
    fn new(gpu: Gpu) -> Rig {
        let device = &gpu.device;
        let module = world_shaders().module(device, "test/world.wgsl").unwrap();
        let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world"),
            entries: &[buffer_entry(0, B::Uniform)],
        });
        let full = device.pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry, targets: &[_], depth_stencil| {
            device.render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&full),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_fullscreen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let depth = depth_state(true, wgpu::CompareFunction::Always, Default::default());
        Rig {
            image: pipeline("fs_image", &[Some(Offscreen::FORMAT.into())], None),
            gbuffer: pipeline("fs_gbuffer", &gbuffer_targets(), Some(depth)),
            surface: pipeline("fs_surface", &[Some(HDR_FORMAT.into())], None),
            layouts: Layouts::new(device),
            own: Own::new(&gpu, SIZE, Offscreen::FORMAT).unwrap(),
            layout,
            gpu,
        }
    }

    fn draw(&self, world: World, pipeline: &wgpu::RenderPipeline, desc: &wgpu::RenderPassDescriptor) {
        let uniform = self.gpu.device.buffer_with(&BufferInitDescriptor {
            label: Some("world"),
            contents: bytemuck::bytes_of(&world),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let group = self.own.group("world", &self.layout, [(0, uniform.as_entire_binding())]);
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(desc);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.gpu.queue.submit([encoder.finish()]);
    }

    fn image(&self, world: World, time: f32, view: &wgpu::TextureView) {
        let desc =
            &wgpu::RenderPassDescriptor { color_attachments: &[color_attachment(view, true)], ..Default::default() };
        self.draw(World { time, ..world }, &self.image, desc);
    }

    fn truth(&self, world: World, time: f32) -> Vec<u8> {
        let off = Offscreen::new(&self.gpu.device, SIZE);
        self.image(world, time, &off.view);
        off.read(&self.gpu)
    }

    /// Das Bild zu jeder Phase zwischen Zeit 0 und 1, Bewegung und Tiefe in `scale` je Achse.
    fn between(&mut self, world: World, scale: f32, phases: &[f32]) -> Vec<Vec<u8>> {
        let inner = crate::internal_size(SIZE, scale);
        let pair = [0.0, 1.0].map(|time| {
            let t = texture(&self.gpu, SIZE, Offscreen::FORMAT);
            self.image(world, time, &t.create_view(&Default::default()));
            t
        });
        let device = &self.gpu.device;
        let targets = Targets::new(device, &self.layouts, inner, SIZE, SIZE);
        let size = Vec2::new(inner[0] as f32 / SIZE[0] as f32, inner[1] as f32 / SIZE[1] as f32);
        let views = [&targets.albedo, &targets.normal, &targets.id, &targets.motion];
        let depth_ops = Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store });
        let desc = wgpu::RenderPassDescriptor {
            color_attachments: &views.map(|v| color_attachment(v, true)),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth,
                depth_ops,
                stencil_ops: None,
            }),
            ..Default::default()
        };
        self.draw(World { time: 1.0, size, ..world }, &self.gbuffer, &desc);
        let mut encoder = device.create_command_encoder(&Default::default());
        targets.copy_depth(&mut encoder);
        self.gpu.queue.submit([encoder.finish()]);
        if world.water > 0.0 {
            // Wie im Renderer: Das Wasser schreibt seine Tiefe nach der Kopie.
            self.draw(World { time: 1.0, size, depth: Vec2::splat(world.water), ..world }, &self.gbuffer, &desc);
        }
        let frame = FrameBindings::new(device, &self.layouts);
        let mut uniforms: FrameUniforms = bytemuck::Zeroable::zeroed();
        let [w, h] = inner.map(|v| v as f32);
        uniforms.viewport = glam::Vec4::new(w, h, 1.0 / w, 1.0 / h);
        uniforms.jitter = world.jitter.extend(0.0).extend(1.0);
        frame.update(&self.gpu.queue, &uniforms, &default_switches());
        let water = texture(&self.gpu, inner, HDR_FORMAT).create_view(&Default::default());
        // Leer wie im Wasser-Pass, also ohne Deckung: Mit Alpha 1 (`color_attachment`) gälte überall die Bewegung
        // eines Wassers, das steht, und die aus dem G-Buffer zählte nirgends.
        let empty =
            wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store };
        let surface = color_attachment(&water, true).map(|a| wgpu::RenderPassColorAttachment { ops: empty, ..a });
        let desc = wgpu::RenderPassDescriptor { color_attachments: &[surface], ..Default::default() };
        self.draw(World { time: 1.0, size, ..world }, &self.surface, &desc);
        let drawn =
            Drawn { frame: &frame.bind_group, image: &targets.read_hdr, opaque: &targets.scene_depth, water: &water };
        let outs: Vec<_> = phases.iter().map(|_| Offscreen::new(device, SIZE)).collect();
        let mut encoder = device.create_command_encoder(&Default::default());
        self.own.prepare_from(&mut encoder, &pair[0], &pair[1], &drawn);
        for (&t, out) in phases.iter().zip(&outs) {
            self.own.phase(&mut encoder, t, &out.view);
        }
        self.gpu.queue.submit([encoder.finish()]);
        let read = outs.iter().map(|out| out.read(&self.gpu)).collect();
        crate::gpu::check_errors().unwrap();
        read
    }
}

/// Ohne GPU: Die Testwelt besteht naga.
#[test]
fn the_test_world_is_valid() {
    world_shaders().preprocess("test/world.wgsl").unwrap().validate().unwrap();
}

/// Größter Unterschied eines Kanals je Pixel.
fn off(a: &[u8], b: &[u8]) -> Vec<u8> {
    let pixels = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
    pixels.map(|(a, b)| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)).collect()
}

/// Falsche Pixel, wo `here` gilt, und anderswo.
fn wrong_at(got: &[u8], truth: &[u8], here: impl Fn(usize, usize) -> bool) -> [usize; 2] {
    let mut count = [0; 2];
    for (k, _) in off(got, truth).iter().enumerate().filter(|(_, d)| **d > 24) {
        count[!here(k % SIZE[0] as usize, k / SIZE[0] as usize) as usize] += 1;
    }
    count
}

/// Falsche Pixel: höchstens `RIM` vom Rand des Rechtecks entfernt und anderswo.
fn wrong(world: &World, t: f32, got: &[u8], truth: &[u8]) -> [usize; 2] {
    wrong_at(got, truth, |x, y| world.edge_distance(x, y, t) <= RIM)
}

/// Zwei Pixel Grund rings um das Rechteck wandern mit ihm (`field.wgsl`), mehr darf nicht falsch sein.
const RIM: f32 = 3.0;
const RIM_PIXELS: usize = 2 * 2 * (120 + 100) + 4 * 4;
const PHASES: [f32; 3] = [1.0 / 3.0, 0.5, 2.0 / 3.0];

#[test]
fn a_block_before_moving_ground_stands_where_it_belongs() {
    let Some(gpu) = gpu() else { return };
    let mut rig = Rig::new(gpu);
    let mut bad = Vec::new();
    for axis in [Vec2::X, Vec2::Y, Vec2::new(1.0, -1.0)] {
        for (scale, jitter) in [(0.5, Vec2::ZERO), (0.67, Vec2::new(0.3, -0.4)), (1.0, Vec2::new(-0.4, 0.2))] {
            let right = World { jitter, ..World::along(axis) };
            let flipped = World { turn: -1.0, ..right };
            let ends = [0.0, 1.0].map(|t| rig.truth(right, t));
            let [good, false_] = [right, flipped].map(|w| rig.between(w, scale, &PHASES));
            for (k, &t) in PHASES.iter().enumerate() {
                let truth = rig.truth(right, t);
                show(&format!("own-{axis:.0}-{scale}-{t:.2}.png"), &good[k]);
                show(&format!("own-{axis:.0}-{scale}-{t:.2}-wahr.png"), &truth);
                let count = |px: &[u8]| wrong(&right, t, px, &truth);
                let [own, turned, held] = [&good[k], &false_[k], &ends[(t >= 0.5) as usize]].map(|px| count(px));
                eprintln!(
                    "{axis:.0} intern {scale} t {t:.2}: falsch am Rand {} sonst {} | umgedreht {turned:?} | nächstes echtes {held:?}",
                    own[0], own[1]
                );
                // Zieht der Grund schräg, streift er eine Bildecke: Dort war er in keinem der beiden Bilder.
                let (x, y) = ((right.ground * t).abs(), (right.ground * (1.0 - t)).abs());
                let unseen = (x.x * y.y).max(x.y * y.x).round() as usize;
                if own[1] > unseen || own[0] > RIM_PIXELS || turned[1] < 50_000 {
                    bad.push((axis, scale, t, own, turned));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// Zählt falsche Pixel, Summe über vier Richtungen und drei Phasen, wenn das Rechteck mit 3 und mit 12 Texeln
/// gegen den Grund zieht. `most`: so viele dürfen es je Tempo sein.
fn count_wrong(rig: &mut Rig, name: &str, world: World, most: [usize; 2]) {
    let mut bad = Vec::new();
    for (texels, block, ground, most) in [(3, 6.0, 0.0, most[0]), (12, 18.0, -6.0, most[1])] {
        for scale in [0.5, 1.0] {
            let mut sum = 0;
            for axis in [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y] {
                let world = World { block: axis * block, ground: axis * ground, ..world };
                for (t, got) in PHASES.into_iter().zip(rig.between(world, scale, &PHASES)) {
                    let truth = rig.truth(world, t);
                    show(&format!("own-{name}-{texels}-{axis:.0}-{scale}-{t:.2}.png"), &got);
                    sum += wrong(&world, t, &got, &truth).iter().sum::<usize>();
                }
            }
            eprintln!("{name}, {texels} Texel gegen den Grund, intern {scale}: {sum} falsch, erlaubt {most}");
            if sum > most {
                bad.push((texels, scale, sum));
            }
        }
    }
    assert!(bad.is_empty(), "{name}: {bad:?}");
}

/// Eine Wolke liegt vor dem Grund, obwohl der Tiefenpuffer dort ihn zeigt, auch vor Wasser, das näher liegt als
/// der Grund darunter. Im NumPy-Modell des Verfahrens sind vor beidem 772 Pixel falsch (3 Texel) und 1180 (12),
/// ohne eigene Tiefe der Wolke 3196 und 17356. Die Schranken liegen dazwischen.
#[test]
fn a_cloud_hides_the_ground_behind_it() {
    let Some(gpu) = gpu() else { return };
    let mut rig = Rig::new(gpu);
    let world = World { depth: Vec2::splat(0.01), cloud: Vec2::new(0.0, 0.02), ..World::along(Vec2::X) };
    count_wrong(&mut rig, "wolke-vor-land", world, [1600, 2400]);
    count_wrong(&mut rig, "wolke-vor-wasser", World { water: 0.014, ..world }, [1600, 2400]);
}

/// Ein Grat (0,15 näher als der Grund, log2) bleibt vor der Wolke, die auf halbem Weg hinter ihm liegt. Im
/// NumPy-Modell sind höchstens 2270 Pixel falsch (3 Texel) und 9208 (12), Schuld ist der Saum am Grat
/// ([`RIM`]). Gälte die Wolke 0,25 näher als der Grund, wären es mindestens 3324 und 33776.
#[test]
fn a_ridge_hides_the_cloud_behind_it() {
    let Some(gpu) = gpu() else { return };
    let mut rig = Rig::new(gpu);
    let [ridge, cloud] = [0.15f32, 0.075].map(|near| 0.01 * near.exp2());
    let world = World { depth: Vec2::new(0.01, ridge), cloud: Vec2::new(cloud, 0.0), ..World::along(Vec2::X) };
    count_wrong(&mut rig, "grat-vor-wolke", world, [2800, 14000]);
}

/// Bekannte Grenze (README): Was im jetzigen Bild schon draußen liegt, hat dort keine Bewegung. Falsch darf nur
/// der Weg des Rechtecks sein, und auch dort weniger als im nächsten echten Bild.
#[test]
fn a_block_that_leaves_is_wrong_only_on_its_way() {
    let Some(gpu) = gpu() else { return };
    let mut rig = Rig::new(gpu);
    let right = SIZE[0] as f32;
    let mut bad = Vec::new();
    for way in [30.0, 60.0] {
        let world = World {
            block: Vec2::X * way,
            ground: Vec2::ZERO,
            lo: Vec2::new(right - 120.0, 130.0),
            hi: Vec2::new(right, 230.0),
            ..World::along(Vec2::X)
        };
        let ends = [0.0, 1.0].map(|t| rig.truth(world, t));
        for (t, got) in PHASES.into_iter().zip(rig.between(world, 0.5, &PHASES)) {
            let truth = rig.truth(world, t);
            show(&format!("own-hinaus-{way}-{t:.2}.png"), &got);
            // Der Weg vom alten Platz bis über den Bildrand, samt `RIM` ringsum.
            let count = |px: &[u8]| wrong_at(px, &truth, |x, y| x >= 389 && (127..233).contains(&y));
            let [own, held] = [&got, &ends[(t >= 0.5) as usize]].map(|px| count(px));
            eprintln!("hinaus {way} t {t:.2}: auf dem Weg {} sonst {} | nächstes echtes {held:?}", own[0], own[1]);
            if own[1] > 0 || own[0] >= held[0] {
                bad.push((way, t, own, held));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// Hundert Zwischenbilder kommen mit den Puffern aus, die `Own` beim Bau angelegt hat.
#[test]
fn no_picture_needs_a_new_buffer() {
    let Some(gpu) = gpu() else { return };
    let mut rig = Rig::new(gpu);
    let before = rig.own.phases.clone();
    let _ = rig.between(World::still(), 0.5, &[0.5]);
    let out = Offscreen::new(&rig.gpu.device, SIZE);
    let mut encoder = rig.gpu.device.create_command_encoder(&Default::default());
    for k in 0..100 {
        // Wie das Spiel sie rechnet.
        let pictures = 1 + k / 2 % 2;
        let t = (1 + k % pictures) as f32 / (pictures + 1) as f32;
        rig.own.phase(&mut encoder, t, &out.view);
        assert!(before.iter().any(|(_, ready)| *ready == rig.own.at_phase(t)), "neuer Puffer für Phase {t}");
    }
    rig.gpu.queue.submit([encoder.finish()]);
    crate::gpu::check_errors().unwrap();
}

/// Wo nichts zieht, steht das Bild auf das Byte genau.
#[test]
fn a_still_picture_stays_as_it_is() {
    let Some(gpu) = gpu() else { return };
    let mut rig = Rig::new(gpu);
    let truth = rig.truth(World::still(), 0.0);
    for got in rig.between(World::still(), 0.67, &PHASES) {
        assert_eq!(off(&got, &truth).iter().max(), Some(&0));
    }
}

/// Legt ein Bild ab, wenn `RR_SHOW` einen Ordner nennt.
fn show(name: &str, px: &[u8]) {
    if let Some(dir) = std::env::var_os("RR_SHOW") {
        let file = std::path::Path::new(&dir).join(name.replace(['[', ']', ' '], ""));
        image::RgbaImage::from_raw(SIZE[0], SIZE[1], px.to_vec()).unwrap().save(file).unwrap();
    }
}

/// Stand aus `RR_BETWEEN_STAND`, sonst die kleine Testszene.
fn scene() -> scene::Scene {
    if let Some(dir) = std::env::var_os("RR_BETWEEN_STAND") {
        return scene::Scene::load(std::path::Path::new(&dir)).unwrap();
    }
    let dir = std::env::temp_dir().join(format!("rr-gpu-test-own-{}", std::process::id()));
    scene::synth::write(&dir, 64).unwrap();
    let scene = scene::Scene::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    scene
}

fn renderer(gpu: &Gpu, size: [u32; 2], sets: &[&str]) -> (Renderer, Camera) {
    let scene = scene();
    let camera = Camera::from_scene(&scene.manifest.camera);
    let mut switches: Switches = default_switches();
    sets.iter().for_each(|s| switches.set_from_arg(s).unwrap());
    (Renderer::new(gpu, scene, switches, &resources::shaders(), Offscreen::FORMAT, size).unwrap(), camera)
}

/// Die Kamera zieht mit `step` je Bild zur Seite und dreht sich dabei.
fn moved(camera: &Camera, frames: f32, step: f32) -> Camera {
    let turn = glam::Mat4::from_rotation_y(0.004 * frames);
    let shift = glam::Mat4::from_translation(glam::Vec3::new(step * frames, 0.0, 0.0));
    Camera { world_from_camera: camera.world_from_camera * shift * turn, ..*camera }
}

/// Mit dem echten Renderer: Das Zwischenbild liegt näher am gerechneten als das Überblenden und das nächste
/// echte. Ohne Verlauf und Skalierung hängt ein Bild allein an der Kamera, das wahre ist also zu haben.
#[test]
fn the_real_scene_moves_too() {
    let Some(gpu) = gpu() else { return };
    let (mut r, camera) = renderer(&gpu, SIZE, &["height_res=256", "render_scale=1", "taa=0", "bloom=0"]);
    let images = [0, 1].map(|_| texture(&gpu, SIZE, Offscreen::FORMAT));
    let views = images.each_ref().map(|t| t.create_view(&Default::default()));
    let mut own = Own::new(&gpu, SIZE, Offscreen::FORMAT).unwrap();
    let off_screen = Offscreen::new(&gpu.device, SIZE);
    let far = camera.position().length().max(1.0);
    let at = |t: f32| moved(&camera, t, 0.01 * far);
    let draw = |r: &mut Renderer, t: f32, view: &wgpu::TextureView| r.render(&gpu, &at(t), 0.0, 0.0, view);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    draw(&mut r, 0.0, &views[0]);
    assert!(!own.prepare(&mut encoder, &images[1], &images[0], &r), "das erste Bild schließt an nichts an");
    for _ in 0..40 {
        draw(&mut r, 0.0, &views[0]);
    }
    draw(&mut r, 1.0, &views[1]);
    assert!(own.prepare(&mut encoder, &images[0], &images[1], &r));
    let mut got = Vec::new();
    for t in PHASES {
        own.phase(&mut encoder, t, &off_screen.view);
        gpu.queue
            .submit([std::mem::replace(&mut encoder, gpu.device.create_command_encoder(&Default::default())).finish()]);
        got.push(off_screen.read(&gpu));
    }
    let mut truth = |t: f32| {
        draw(&mut r, t, &off_screen.view);
        off_screen.read(&gpu)
    };
    let ends = [truth(0.0), truth(1.0)];
    for (t, got) in PHASES.into_iter().zip(got) {
        let truth = truth(t);
        let mean = |px: &[u8]| off(px, &truth).iter().map(|d| *d as f64).sum::<f64>() / (truth.len() / 4) as f64;
        let mixed: Vec<u8> =
            ends[0].iter().zip(&ends[1]).map(|(a, b)| (*a as f32 * (1.0 - t) + *b as f32 * t) as u8).collect();
        let [own, held, mixed] = [&got, &ends[(t >= 0.5) as usize], &mixed].map(|px| mean(px));
        eprintln!("Szene t {t:.2}: Fehler {own:.2}, nächstes echtes {held:.2}, überblendet {mixed:.2}");
        show(&format!("own-szene-{t:.2}.png"), &got);
        show(&format!("own-szene-{t:.2}-wahr.png"), &truth);
        assert!(own < 0.5 * held.min(mixed), "t {t}: {own} gegen {held} und {mixed}");
    }
    crate::gpu::check_errors().unwrap();
}

/// GPU-Zeit je Schritt in der Größe des maximierten Fensters, `RR_BETWEEN_STAND` = Weltstand.
#[test]
#[ignore = "Messung"]
fn costs_at_full_size() {
    let Some(gpu) = gpu() else { return };
    let size = [3456, 2104];
    let (mut r, camera) = renderer(&gpu, size, &[]);
    let images = [0, 1].map(|_| texture(&gpu, size, Offscreen::FORMAT));
    let views = images.each_ref().map(|t| t.create_view(&Default::default()));
    let target = texture(&gpu, size, Offscreen::FORMAT).create_view(&Default::default());
    let mut own = Own::new(&gpu, size, Offscreen::FORMAT).unwrap();
    own.timer = GpuTimer::new(&gpu.device, &gpu.queue);
    let mut times: std::collections::BTreeMap<&str, Vec<f64>> = Default::default();
    let far = camera.position().length().max(1.0);
    for k in 0..160 {
        r.render(&gpu, &moved(&camera, k as f32, 0.002 * far), k as f32 / 40.0, 1.0 / 40.0, &views[k % 2]);
        own.timer.as_ref().expect("Gerät ohne Zeitstempel").begin();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        if own.prepare(&mut encoder, &images[1 - k % 2], &images[k % 2], &r) {
            for t in [1.0 / 3.0, 2.0 / 3.0] {
                own.phase(&mut encoder, t, &target);
            }
        }
        gpu.queue.submit([encoder.finish()]);
        let timer = own.timer.as_ref().unwrap();
        timer.submitted(&gpu.queue);
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        for frame in timer.collect(&gpu.device, &gpu.queue) {
            if k > 60 {
                frame.into_iter().for_each(|(name, ms)| times.entry(name).or_default().push(ms));
            }
        }
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    }
    eprintln!("intern {:?}, ein Paar mit zwei Zwischenbildern, Median und p95 (ms):", r.internal_size());
    for (name, mut ms) in times {
        ms.sort_by(f64::total_cmp);
        eprintln!("  {name:18} {:.3} {:.3}  ({} Paare)", ms[ms.len() / 2], ms[ms.len() * 95 / 100], ms.len());
    }
    crate::gpu::check_errors().unwrap();
}
