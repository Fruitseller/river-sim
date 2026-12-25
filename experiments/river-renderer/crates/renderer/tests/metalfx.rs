//! MetalFX an echten Texturen (nur mit `RR_GPU_TESTS=1`): Etwas wandert, erst waagerecht, dann
//! senkrecht. Verglichen wird Pixel für Pixel mit dem Bild, in dem es an der richtigen Stelle steht: Der
//! Schwerpunkt allein stünde auch bei bloßem Überblenden oder falschem Vorzeichen in der Mitte.
#![cfg(target_os = "macos")]

use std::time::Duration;

use glam::Vec2;
use renderer::frame::depth_state;
use renderer::metalfx::{Between, Interpolator, MARGIN, Receipt, Upscale, Upscaler, support};
use renderer::{Camera, Gpu};
use wgpu::{TextureFormat as F, TextureUsages as U};

const SIZE: [u32; 2] = [512, 512];
const HALF: [u32; 2] = [256, 256];
/// So weit wandert der Balken von Bild zu Bild (Pixel).
const STEP: u32 = 16;
const BAR: u32 = 40;

#[derive(Clone, Copy, Debug)]
enum Axis {
    X,
    Y,
}

fn gpu() -> Option<Gpu> {
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        eprintln!("übersprungen: RR_GPU_TESTS=1 setzen, um GPU-Tests zu fahren");
        return None;
    }
    Some(Gpu::headless().unwrap())
}

fn texture(gpu: &Gpu, [width, height]: [u32; 2], format: F, usage: U) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("metalfx test"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: usage | U::TEXTURE_BINDING | U::COPY_DST | U::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// Textur mit `at(x, y)` als Bytes je Pixel.
fn filled(gpu: &Gpu, [w, h]: [u32; 2], format: F, at: impl Fn(u32, u32) -> Vec<u8>) -> wgpu::Texture {
    let t = texture(gpu, [w, h], format, U::empty());
    let data: Vec<u8> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| at(x, y)).collect();
    gpu.queue.write_texture(
        t.as_image_copy(),
        &data,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(data.len() as u32 / h), rows_per_image: None },
        t.size(),
    );
    t
}

/// Je Pixel `at(im Balken)` als Bytes; `from` = Anfang des Balkens in Pixeln des großen Bilds, auch
/// wenn `size` kleiner ist.
fn bar(gpu: &Gpu, size: [u32; 2], format: F, axis: Axis, from: u32, at: impl Fn(bool) -> Vec<u8>) -> wgpu::Texture {
    filled(gpu, size, format, |x, y| {
        let along = match axis {
            Axis::X => x * SIZE[0] / size[0],
            Axis::Y => y * SIZE[1] / size[1],
        };
        at((from..from + BAR).contains(&along))
    })
}

const DEPTH: &str = "
@group(0) @binding(0) var values: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(k & 1u) * 4.0 - 1.0, f32(k & 2u) * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs(@builtin(position) at: vec4<f32>) -> @builtin(frag_depth) f32 {
    return textureLoad(values, vec2<i32>(at.xy), 0).r;
}";

/// Tiefe `at(x, y)`. wgpu beschreibt sie nur in einem Render-Pass.
fn depth(gpu: &Gpu, size: [u32; 2], at: impl Fn(u32, u32) -> f32) -> wgpu::Texture {
    let device = &gpu.device;
    let from = filled(gpu, size, F::R16Float, |x, y| half(at(x, y)).to_vec());
    let to = texture(gpu, size, F::Depth32Float, U::RENDER_ATTACHMENT);
    let source = wgpu::ShaderSource::Wgsl(DEPTH.into());
    let module = &device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("Tiefe"), source });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Tiefe"),
        layout: None,
        vertex: wgpu::VertexState { module, entry_point: None, compilation_options: Default::default(), buffers: &[] },
        primitive: Default::default(),
        depth_stencil: Some(depth_state(true, wgpu::CompareFunction::Always, Default::default())),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: None,
            compilation_options: Default::default(),
            targets: &[],
        }),
        multiview_mask: None,
        cache: None,
    });
    let [from, view] = [&from, &to].map(|t| t.create_view(&Default::default()));
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&from) }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
    gpu.queue.submit([encoder.finish()]);
    to
}

/// Halbe Genauigkeit, nur für Werte, die genau hineinpassen.
fn half(v: f32) -> [u8; 2] {
    let bits = v.abs().to_bits();
    let small = if v == 0.0 { 0 } else { (bits >> 13) - (112 << 10) };
    (small as u16 | if v < 0.0 { 0x8000 } else { 0 }).to_le_bytes()
}

/// Rückweg; was kleiner ist als die kleinste normale Zahl, zählt als 0.
fn whole(b: &[u8]) -> f32 {
    let bits = u16::from_le_bytes([b[0], b[1]]) as u32;
    let size = if bits & 0x7c00 == 0 { 0.0 } else { f32::from_bits(((bits & 0x7fff) << 13) + (112 << 23)) };
    if bits & 0x8000 == 0 { size } else { -size }
}

/// Bewegung im Balken, wie `gb_motion`: uv jetzt − uv im Vorbild. `sign` −1 = absichtlich falsch.
fn motion(gpu: &Gpu, size: [u32; 2], axis: Axis, from: u32, sign: f32) -> wgpu::Texture {
    bar(gpu, size, F::Rg16Float, axis, from, |inside| {
        let d = if inside { sign * STEP as f32 / SIZE[0] as f32 } else { 0.0 };
        let v = match axis {
            Axis::X => [d, 0.0],
            Axis::Y => [0.0, d],
        };
        v.iter().flat_map(|v| half(*v)).collect()
    })
}

/// Alle Bytes einer Textur, `texel` je Pixel.
fn read(gpu: &Gpu, t: &wgpu::Texture, texel: u32) -> Vec<u8> {
    let row = t.width() * texel;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * t.height()) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        t.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
        },
        t.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    buffer.get_mapped_range(..).unwrap().to_vec()
}

/// Falsche Pixel im Zwischenbild auf der Mittellinie quer zum Balken, gegen einen Balken ab `from`.
fn wrong(gpu: &Gpu, t: &wgpu::Texture, axis: Axis, from: u32) -> usize {
    let data = read(gpu, t, 4);
    let mid = SIZE[0] as usize / 2;
    let line: Vec<f32> = (0..SIZE[0] as usize)
        .map(|k| {
            let (x, y) = match axis {
                Axis::X => (k, mid),
                Axis::Y => (mid, k),
            };
            data[(y * SIZE[0] as usize + x) * 4] as f32 / 255.0
        })
        .collect();
    assert!(line.iter().any(|l| *l > 0.5), "schwarzes Bild");
    let bar = from as usize..(from + BAR) as usize;
    line.iter().enumerate().filter(|(k, l)| (**l - bar.contains(k) as u32 as f32).abs() > 0.25).count()
}

#[test]
fn half_precision_survives_the_round_trip() {
    for v in [0.0, 1.0, STEP as f32 / SIZE[0] as f32, 0.1015625, -0.25] {
        assert_eq!(whole(&half(v)), v);
    }
    assert_eq!(half(-1.0), 0xbc00u16.to_le_bytes());
}

/// Falsche Pixel im Zwischenbild, Tiefe und Bewegung in `small`.
fn between(gpu: &Gpu, small: [u32; 2], axis: Axis, sign: f32) -> usize {
    let color = |from| {
        let px = |inside| [[0, 0, 0, 255], [255; 4]][inside as usize].to_vec();
        bar(gpu, SIZE, F::Rgba8UnormSrgb, axis, from, px)
    };
    let output = texture(gpu, SIZE, F::Rgba8UnormSrgb, U::RENDER_ATTACHMENT);
    // wgpu sieht nicht, wer hineinschreibt, und nullte sie sonst beim ersten Lesen.
    unsafe { output.mark_externally_initialized() };
    let interpolator = Interpolator::new(&gpu.device, small, SIZE, F::Rgba8UnormSrgb).unwrap();
    assert!(interpolator.fits(small, SIZE) && !interpolator.fits([small[0] / 4, small[1] / 4], SIZE));
    let camera = Camera { world_from_camera: glam::Mat4::IDENTITY, fov_y: 1.0, near: 0.1, far: 100.0 };
    let depth = depth(gpu, small, |_, _| 0.125);
    let mut last = (0, color(100));
    for k in 1..5 {
        let from = 100 + k * STEP;
        let now = color(from);
        let motion = motion(gpu, small, axis, from, sign);
        gpu.queue.submit([]);
        assert!(interpolator.encode(
            &gpu.queue,
            &Between {
                color: &now,
                before: &last.1,
                depth: &depth,
                motion: &motion,
                output: &output,
                camera: &camera,
                jitter: Vec2::ZERO,
                dt: 1.0 / 60.0,
                reset: k == 1,
            },
        ));
        last = (from, now);
    }
    let wrong = wrong(gpu, &output, axis, last.0 - STEP / 2);
    assert!(!interpolator.take_times().is_empty());
    renderer::gpu::check_errors().unwrap();
    wrong
}

/// Überblenden der beiden Bilder ergäbe `2 * STEP` falsche Pixel. Halbe Auflösung zeigt, in wessen
/// Pixeln MetalFX die Bewegung will; das falsche Vorzeichen zeigt, dass die Messung es merkt.
#[test]
fn the_picture_between_shows_the_bar_halfway() {
    let Some(gpu) = gpu() else { return };
    assert!(support(&gpu.device).between, "dieses Gerät kann keine Zwischenbilder, der Test prüft nichts");
    let mut found = Vec::new();
    for axis in [Axis::X, Axis::Y] {
        for small in [SIZE, HALF] {
            let [right, flipped] = [1.0, -1.0].map(|sign| between(&gpu, small, axis, sign));
            eprintln!("Zwischenbild {axis:?}, Bewegung {small:?}: {right} Pixel falsch, umgedreht {flipped}");
            found.push((right, flipped));
        }
    }
    assert!(found.iter().all(|(right, _)| *right < STEP as usize / 2), "{found:?}");
    assert!(found.iter().all(|(right, flipped)| *flipped >= right + STEP as usize / 2), "{found:?}");
}

/// Ausgabe des Upscalers. Nicht quadratisch: Vertauschte Achsen fielen sonst nicht auf.
const OUT: [u32; 2] = [512, 256];
const HALF_OUT: [u32; 2] = [256, 128];
const FRAMES: u32 = 6;
/// Ecken des Blocks in [`world`] zur Zeit 0.
const BLOCK: [Vec2; 2] = [Vec2::new(180.0, 40.0), Vec2::new(300.0, 120.0)];

/// Was eine Stelle der Ausgabe zeigt.
#[derive(Clone, Copy)]
struct Texel {
    light: f32,
    /// Weg seit dem vorigen Bild in Pixeln der Ausgabe.
    way: Vec2,
    depth: f32,
    reactive: f32,
}

/// Ein Block zieht je Bild um `way` vor einem Grund, der mitzieht (`together`) oder steht und hinter ihm frei wird.
/// `tone(im Block, Stelle)` ist das Muster beider.
fn world(way: Vec2, together: bool, tone: impl Fn(bool, Vec2) -> f32 + Copy) -> impl Fn(u32, Vec2) -> Texel + Copy {
    move |k, p| {
        let own = p - way * k as f32;
        let block = own.cmpge(BLOCK[0]).all() && own.cmplt(BLOCK[1]).all();
        let (at, way) = if block || together { (own, way) } else { (p, Vec2::ZERO) };
        Texel { light: tone(block, at), way, depth: if block { 0.25 } else { 0.125 }, reactive: 0.0 }
    }
}

/// Schwarz und weiß in Kacheln von 4 Pixeln: Ringsum liegen immer beide Farben.
fn noise(_: bool, p: Vec2) -> f32 {
    let [x, y] = (p / 4.0).floor().as_ivec2().to_array().map(|v| v as u32);
    ((x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663)).wrapping_mul(2_654_435_761) >> 31) as f32
}

fn scaling_gpu() -> Option<Gpu> {
    let gpu = gpu()?;
    assert!(support(&gpu.device).temporal, "dieses Gerät kann MetalFX Temporal nicht, der Test prüft nichts");
    Some(gpu)
}

/// Das letzte von `FRAMES` Bildern von `world(Bild, Stelle in Pixeln der Ausgabe)`. Es füllt `content` Pixel der `OUT`
/// großen Eingaben; daneben kommt der Rand wie in `fx.wgsl` und dann Weiß, das nirgends auftauchen darf.
fn upscaled(
    gpu: &Gpu,
    upscaler: &Upscaler,
    content: [u32; 2],
    always_reset: bool,
    world: impl Fn(u32, Vec2) -> Texel,
) -> Vec<f32> {
    assert!(upscaler.fits(content, OUT));
    let (out, [w, h]) = (OUT.map(|v| v as f32), content);
    let output = texture(gpu, OUT, F::Rgba16Float, U::RENDER_ATTACHMENT | U::STORAGE_BINDING);
    let mut receipt = Receipt::default();
    for k in 0..FRAMES {
        let at = |x: u32, y: u32| {
            let p = Vec2::new(x.min(w - 1) as f32, y.min(h - 1) as f32) + 0.5;
            world(k, p * Vec2::new(out[0] / w as f32, out[1] / h as f32))
        };
        let color = filled(gpu, OUT, F::Rgba16Float, |x, y| {
            let light = if x < w + MARGIN && y < h + MARGIN { at(x, y).light } else { 1.0 };
            [light; 4].into_iter().flat_map(half).collect()
        });
        let motion = filled(gpu, OUT, F::Rg16Float, |x, y| {
            (at(x, y).way / Vec2::from(out)).to_array().into_iter().flat_map(half).collect()
        });
        let reactive = filled(gpu, OUT, F::R8Unorm, |x, y| vec![(at(x, y).reactive * 255.0) as u8]);
        let depth = depth(gpu, content, |x, y| at(x, y).depth);
        receipt = Receipt::default();
        let went = upscaler.encode(
            &gpu.queue,
            &Upscale {
                color: &color,
                depth: &depth,
                motion: &motion,
                reactive: &reactive,
                output: &output,
                jitter: Vec2::ZERO,
                reset: k == 0 || always_reset,
            },
            &receipt,
        );
        assert!(went);
    }
    let picture = read(gpu, &output, 8).as_chunks::<8>().0.iter().map(|px| whole(px)).collect();
    // Metal meldet die Zeit in einem eigenen Thread, das Bild kann vorher da sein.
    let took = (0..2000).find_map(|_| {
        std::thread::sleep(Duration::from_millis(1));
        receipt.lock().unwrap().first().copied()
    });
    assert!(took.is_some_and(|(from, to)| from < to), "{took:?}");
    assert!(!upscaler.broken());
    renderer::gpu::check_errors().unwrap();
    picture
}

/// Abweichung des Bilds von `world`, je Pixel, für den `here` gilt.
fn off(picture: &[f32], world: impl Fn(u32, Vec2) -> Texel, here: impl Fn(Vec2) -> bool) -> Vec<f32> {
    let at = |k: usize| Vec2::new((k % OUT[0] as usize) as f32, (k / OUT[0] as usize) as f32) + 0.5;
    let pixels = picture.iter().enumerate().map(|(k, light)| (at(k), light)).filter(|(p, _)| here(*p));
    pixels.map(|(p, light)| (light - world(FRAMES - 1, p).light).abs()).collect()
}

fn mean(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len() as f32
}

/// Mit halbem Inhalt zeigt sich, ob MetalFX nur den Inhalt liest und die Bewegung in dessen Pixeln nimmt. Einen glatten
/// Block zeigt es auch mit falscher Bewegung fast richtig, weil es den Verlauf auf die Farben ringsum begrenzt; erst
/// ein feines Muster verrät Vorzeichen und Tiefe. Geschätzt, der erste GPU-Lauf muss sie bestätigen: die Schranken
/// fürs Muster.
#[test]
fn the_upscaler_follows_the_block() {
    let Some(gpu) = scaling_gpu() else { return };
    let upscaler = Upscaler::new(&gpu.device, OUT, OUT).unwrap();
    let mut bad = Vec::new();
    for axis in [Vec2::X, Vec2::Y] {
        let way = axis * STEP as f32;
        for (content, together) in [(OUT, true), (OUT, false), (HALF_OUT, true), (HALF_OUT, false)] {
            let case = format!("{axis:.0}, Inhalt {content:?}, Grund zieht mit: {together}");
            // Auf einer Linie durch den Block.
            let plain = world(way, together, |block, _| block as u8 as f32);
            let middle = (BLOCK[0] + BLOCK[1]) / 2.0 + way * (FRAMES - 1) as f32;
            let line = |p: Vec2| (0.0..1.0).contains(&(p - middle).dot(Vec2::ONE - axis));
            let smooth = off(&upscaled(&gpu, &upscaler, content, false, plain), plain, line);
            let smooth = smooth.iter().filter(|d| **d > 0.25).count();
            // Überall, wo sich etwas bewegt.
            let fine = world(way, together, noise);
            let moves = |p| fine(FRAMES - 1, p).way != Vec2::ZERO;
            let blur = |input: &dyn Fn(Texel) -> Texel| {
                let picture = upscaled(&gpu, &upscaler, content, false, |k, p| input(fine(k, p)));
                mean(&off(&picture, fine, moves))
            };
            let right = blur(&|t| t);
            let flipped = blur(&|t| Texel { way: -t.way, ..t });
            let turned = blur(&|t| Texel { depth: 1.0 - t.depth, ..t });
            eprintln!(
                "Upscaler {case}: {smooth} Pixel falsch | Muster {right:.3}, umgedreht {flipped:.3}, Tiefe verkehrt {turned:.3}"
            );
            // Zieht alles zusammen, ist gleich, was vorn liegt.
            if smooth > 4 || right > 0.2 || flipped < right + 0.1 || !together && turned <= right {
                bad.push(case);
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Ein Schachbrett kippt in jedem Bild, ohne dass sich etwas bewegt. Ohne Maske mischt der Verlauf beide Farben zu Grau,
/// die volle Maske zeigt allein das neue Bild. Die Schranken sind geschätzt.
#[test]
fn the_mask_keeps_the_history_out() {
    let Some(gpu) = scaling_gpu() else { return };
    let upscaler = Upscaler::new(&gpu.device, OUT, OUT).unwrap();
    let [masked, open, reset] = [(1.0, false), (0.0, false), (0.0, true)].map(|(reactive, always_reset)| {
        let board = |k: u32, p: Vec2| {
            let light = ((p / 2.0).floor().element_sum() + k as f32) % 2.0;
            Texel { light, way: Vec2::ZERO, depth: 0.125, reactive }
        };
        mean(&off(&upscaled(&gpu, &upscaler, OUT, always_reset, board), board, |_| true))
    });
    eprintln!("Schachbrett: Maske {masked:.3}, ohne {open:.3}, ohne Verlauf {reset:.3}");
    assert!(masked < 0.15 && open > 0.3 && reset < 0.15, "{masked} {open} {reset}");
}

/// Neben einem kleineren Bild zählt nur dessen Rand, nicht die Tiefe des größeren davor. Geschätzt ist, dass zwei
/// Skalierer sonst auf 1/255 gleich rechnen.
#[test]
fn nothing_of_a_larger_picture_stays_beside_a_smaller_one() {
    let Some(gpu) = scaling_gpu() else { return };
    let fine = world(Vec2::X * STEP as f32, false, noise);
    let [used, fresh] = [0; 2].map(|_| Upscaler::new(&gpu.device, OUT, OUT).unwrap());
    // Nicht `OUT`: Tiefen in voller Größe nimmt er ohne Kopie.
    upscaled(&gpu, &used, [384, 192], false, |k, p| Texel { depth: 1.0, ..fine(k, p) });
    let [after, alone] = [&used, &fresh].map(|u| upscaled(&gpu, u, HALF_OUT, false, fine));
    let apart = after.iter().zip(&alone).filter(|(a, b)| (**a - **b).abs() > 1.0 / 255.0).count();
    let most = after.iter().zip(&alone).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    eprintln!("Nach einem größeren Bild: {apart} Pixel anders als im frischen Skalierer, höchstens um {most:.4}");
    assert_eq!(apart, 0, "höchstens um {most}");
}
