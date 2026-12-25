//! MetalFX an echten Texturen (nur mit `RR_GPU_TESTS=1`): Ein Balken wandert, erst waagerecht, dann
//! senkrecht. Verglichen wird Pixel für Pixel mit dem Balken an der richtigen Stelle: Der Schwerpunkt
//! allein stünde auch bei bloßem Überblenden oder falschem Vorzeichen in der Mitte.
#![cfg(target_os = "macos")]

use glam::Vec2;
use renderer::metalfx::{Between, Interpolator, Upscale, Upscaler, support};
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

/// Je Pixel `at(im Balken)` als Bytes; `from` = Anfang des Balkens in Pixeln des großen Bilds, auch
/// wenn `size` kleiner ist.
fn bar(gpu: &Gpu, size: [u32; 2], format: F, axis: Axis, from: u32, at: impl Fn(bool) -> Vec<u8>) -> wgpu::Texture {
    let t = texture(gpu, size, format, U::empty());
    let [w, h] = size;
    let inside = |x: u32, y: u32| {
        let along = match axis {
            Axis::X => x * SIZE[0] / w,
            Axis::Y => y * SIZE[1] / h,
        };
        (from..from + BAR).contains(&along)
    };
    let data: Vec<u8> =
        (0..h).flat_map(|y| (0..w).flat_map(move |x| [(x, y)])).flat_map(|(x, y)| at(inside(x, y))).collect();
    gpu.queue.write_texture(
        t.as_image_copy(),
        &data,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(data.len() as u32 / h), rows_per_image: None },
        t.size(),
    );
    t
}

fn depth(gpu: &Gpu, size: [u32; 2]) -> wgpu::Texture {
    let t = texture(gpu, size, F::Depth32Float, U::RENDER_ATTACHMENT);
    let view = t.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &view,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.1), store: wgpu::StoreOp::Store }),
            stencil_ops: None,
        }),
        ..Default::default()
    });
    gpu.queue.submit([encoder.finish()]);
    t
}

/// Halbe Genauigkeit, nur für Werte, die genau hineinpassen.
fn half(v: f32) -> [u8; 2] {
    let bits = v.abs().to_bits();
    let small = if v == 0.0 { 0 } else { (bits >> 13) - (112 << 10) };
    (small as u16 | if v < 0.0 { 0x8000 } else { 0 }).to_le_bytes()
}

/// Rückweg für Werte ab 0; was kleiner ist als die kleinste normale Zahl, zählt als 0.
fn whole(b: &[u8]) -> f32 {
    let bits = u16::from_le_bytes([b[0], b[1]]) as u32;
    if bits & 0x7c00 == 0 { 0.0 } else { f32::from_bits((bits << 13) + (112 << 23)) }
}

/// Bewegung im Balken, wie `gb_motion`: uv jetzt − uv im Vorbild.
fn motion(gpu: &Gpu, size: [u32; 2], axis: Axis, from: u32) -> wgpu::Texture {
    bar(gpu, size, F::Rg16Float, axis, from, |inside| {
        let d = if inside { STEP as f32 / SIZE[0] as f32 } else { 0.0 };
        let v = match axis {
            Axis::X => [d, 0.0],
            Axis::Y => [0.0, d],
        };
        v.iter().flat_map(|v| half(*v)).collect()
    })
}

/// Alle Bytes eines Bilds in `SIZE`, `texel` je Pixel.
fn read(gpu: &Gpu, t: &wgpu::Texture, texel: usize) -> Vec<u8> {
    let row = SIZE[0] as usize * texel;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * SIZE[1] as usize) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        t.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row as u32), rows_per_image: None },
        },
        t.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    buffer.get_mapped_range(..).unwrap().to_vec()
}

/// Falsche Pixel auf der Mittellinie quer zum Balken, gegen einen Balken ab `from`. `texel` = Bytes
/// je Pixel, `light` liest eins davon (0…1).
fn wrong(gpu: &Gpu, t: &wgpu::Texture, axis: Axis, from: u32, texel: usize, light: impl Fn(&[u8]) -> f32) -> usize {
    let (data, row) = (read(gpu, t, texel), SIZE[0] as usize * texel);
    let mid = SIZE[0] as usize / 2;
    let line: Vec<f32> = (0..SIZE[0] as usize)
        .map(|k| {
            let (x, y) = match axis {
                Axis::X => (k, mid),
                Axis::Y => (mid, k),
            };
            light(&data[y * row + x * texel..][..texel])
        })
        .collect();
    assert!(line.iter().any(|l| *l > 0.5), "schwarzes Bild");
    let bar = from as usize..(from + BAR) as usize;
    line.iter().enumerate().filter(|(k, l)| (**l - bar.contains(k) as u32 as f32).abs() > 0.25).count()
}

#[test]
fn half_precision_survives_the_round_trip() {
    for v in [0.0, 1.0, STEP as f32 / SIZE[0] as f32, 0.1015625] {
        assert_eq!(whole(&half(v)), v);
    }
    assert_eq!(half(-1.0), 0xbc00u16.to_le_bytes());
}

/// Zwischenbild in der Mitte zweier Bilder, Tiefe und Bewegung in `small`. `color(from)` zeichnet ein Bild, `motion(from)`
/// seine Bewegung; `from` wächst je Bild um `STEP`. Dazu das letzte `from`.
fn between(
    gpu: &Gpu,
    small: [u32; 2],
    color: impl Fn(u32) -> wgpu::Texture,
    motion: impl Fn(u32) -> wgpu::Texture,
) -> (wgpu::Texture, u32) {
    let output = texture(gpu, SIZE, F::Rgba8UnormSrgb, U::RENDER_ATTACHMENT);
    // wgpu sieht nicht, wer hineinschreibt, und nullte sie sonst beim ersten Lesen.
    unsafe { output.mark_externally_initialized() };
    let interpolator = Interpolator::new(&gpu.device, small, SIZE, F::Rgba8UnormSrgb).unwrap();
    assert!(interpolator.fits(small, SIZE) && !interpolator.fits([small[0] / 4, small[1] / 4], SIZE));
    let camera = Camera { world_from_camera: glam::Mat4::IDENTITY, fov_y: 1.0, near: 0.1, far: 100.0 };
    let depth = depth(gpu, small);
    let mut last = (0, color(100));
    for k in 1..5 {
        let from = 100 + k * STEP;
        let (now, motion) = (color(from), motion(from));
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
    // Erst fertige Aufträge melden ihre Zeit und ihre Fehler.
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert!(!interpolator.take_times().is_empty());
    renderer::gpu::check_errors().unwrap();
    (output, last.0)
}

/// Schwarz und weiß in Kacheln von 4 Pixeln, die mit `from` ziehen.
fn tile(axis: Axis, from: u32, x: u32, y: u32) -> bool {
    let (x, y) = match axis {
        Axis::X => (x + SIZE[0] - from, y),
        Axis::Y => (x, y + SIZE[1] - from),
    };
    ((x / 4).wrapping_mul(73_856_093) ^ (y / 4).wrapping_mul(19_349_663)).wrapping_mul(2_654_435_761) >> 31 == 1
}

/// Anteil falscher Pixel im Zwischenbild eines Musters, das als Ganzes zieht. Der Rand zählt nicht mit.
fn wrong_tiles(gpu: &Gpu, small: [u32; 2], axis: Axis, sign: f32) -> f32 {
    let color = |from| {
        let t = texture(gpu, SIZE, F::Rgba8UnormSrgb, U::empty());
        let px = |x, y| if tile(axis, from, x, y) { [255; 4] } else { [0, 0, 0, 255] };
        let data: Vec<u8> = (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).flat_map(move |x| px(x, y))).collect();
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE[0] * 4), rows_per_image: None };
        gpu.queue.write_texture(t.as_image_copy(), &data, layout, t.size());
        t
    };
    let d = sign * STEP as f32 / SIZE[0] as f32;
    let way = match axis {
        Axis::X => [half(d), half(0.0)],
        Axis::Y => [half(0.0), half(d)],
    };
    let motion = |_| bar(gpu, small, F::Rg16Float, axis, 0, |_| way.concat());
    let (output, from) = between(gpu, small, color, motion);
    let data = read(gpu, &output, 4);
    let inner = 2 * STEP..SIZE[0] - 2 * STEP;
    let (mut wrong, mut all) = (0, 0);
    assert!(data.chunks(4).any(|px| px[0] > 127), "schwarzes Bild");
    for (x, y) in inner.clone().flat_map(|y| inner.clone().map(move |x| (x, y))) {
        let white = data[((y * SIZE[0] + x) * 4) as usize] > 127;
        wrong += (white != tile(axis, from - STEP / 2, x, y)) as u32;
        all += 1;
    }
    wrong as f32 / all as f32
}

/// Überblenden der beiden Bilder ergäbe `2 * STEP` falsche Pixel. Halbe Auflösung zeigt, in wessen
/// Pixeln MetalFX die Bewegung will. Einen glatten Balken zeigt es auch mit umgedrehter Bewegung richtig (gemessen, M4
/// Max), erst ein feines Muster verrät das Vorzeichen.
#[test]
fn the_picture_between_shows_the_bar_halfway() {
    let Some(gpu) = gpu() else { return };
    assert!(support(&gpu.device).between, "dieses Gerät kann keine Zwischenbilder, der Test prüft nichts");
    let mut found = Vec::new();
    for axis in [Axis::X, Axis::Y] {
        for small in [SIZE, HALF] {
            let color = |from| {
                let px = |inside| [[0, 0, 0, 255], [255; 4]][inside as usize].to_vec();
                bar(&gpu, SIZE, F::Rgba8UnormSrgb, axis, from, px)
            };
            let (output, from) = between(&gpu, small, color, |from| motion(&gpu, small, axis, from));
            let smooth = wrong(&gpu, &output, axis, from - STEP / 2, 4, |px| px[0] as f32 / 255.0);
            let [right, flipped] = [1.0, -1.0].map(|sign| wrong_tiles(&gpu, small, axis, sign));
            eprintln!(
                "Zwischenbild {axis:?}, Bewegung {small:?}: {smooth} Pixel falsch | Muster {right:.3}, umgedreht {flipped:.3}"
            );
            found.push((smooth, right, flipped));
        }
    }
    assert!(found.iter().all(|(smooth, ..)| *smooth < STEP as usize / 2), "{found:?}");
    // Gemessen (M4 Max, beide Größen): richtig 0,000, umgedreht 0,247 (X) und 0,251 (Y).
    assert!(found.iter().all(|(_, right, flipped)| *right < 0.1 && *flipped > 0.15), "{found:?}");
}

#[test]
fn the_upscaler_follows_the_bar() {
    let Some(gpu) = gpu() else { return };
    assert!(support(&gpu.device).temporal, "dieses Gerät kann MetalFX Temporal nicht, der Test prüft nichts");
    let f16s = |v: [f32; 4]| v.iter().flat_map(|v| half(*v)).collect::<Vec<u8>>();
    let depth = depth(&gpu, SIZE);
    for axis in [Axis::X, Axis::Y] {
        let color = |from| bar(&gpu, SIZE, F::Rgba16Float, axis, from, |inside| f16s([inside as u32 as f32; 4]));
        let output = texture(&gpu, SIZE, F::Rgba16Float, U::RENDER_ATTACHMENT | U::STORAGE_BINDING);
        unsafe { output.mark_externally_initialized() };
        let reactive = bar(&gpu, SIZE, F::R8Unorm, axis, 0, |_| vec![0]);
        let upscaler = Upscaler::new(&gpu.device, SIZE, SIZE).unwrap();
        let mut from = 100;
        for k in 0..6 {
            from = 100 + k * STEP;
            let (color, motion) = (color(from), motion(&gpu, SIZE, axis, from));
            gpu.queue.submit([]);
            assert!(upscaler.encode(
                &gpu.queue,
                &Upscale {
                    color: &color,
                    depth: &depth,
                    motion: &motion,
                    reactive: &reactive,
                    output: &output,
                    jitter: Vec2::ZERO,
                    reset: k == 0,
                },
            ));
        }
        let wrong = wrong(&gpu, &output, axis, from, 8, whole);
        eprintln!("Upscaler {axis:?}: {wrong} Pixel falsch");
        assert!(wrong <= 4, "{axis:?}: {wrong} Pixel falsch");
        assert!(!upscaler.take_times().is_empty());
    }
    renderer::gpu::check_errors().unwrap();
}
