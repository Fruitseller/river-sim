//! Die Brücke zu Metal. Alles `unsafe` des Moduls steht hier.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyClass, ProtocolObject};
use objc2_foundation::NSOperatingSystemVersion;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue, MTLDevice,
    MTLOrigin, MTLPixelFormat, MTLSize, MTLTexture,
};
use objc2_metal_fx::{
    MTLFXFrameInterpolator, MTLFXFrameInterpolatorBase, MTLFXFrameInterpolatorDescriptor, MTLFXTemporalScaler,
    MTLFXTemporalScalerBase, MTLFXTemporalScalerDescriptor,
};
use wgpu::hal::api::Metal;

use super::{Between, MARGIN, Receipt, Spans, Support, Upscale};
use crate::memory::Tracked;
use crate::targets::{DEPTH_FORMAT, HDR_FORMAT, MOTION_FORMAT};

type Device = Retained<ProtocolObject<dyn MTLDevice>>;
type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

/// Größtes Verhältnis Ausgabe zu Eingabe je Achse (`dyn_min` ist 0,5).
const MOST: f32 = 2.0;

fn device(device: &wgpu::Device) -> Option<Device> {
    // SAFETY: Das Gerät wird nur benutzt, nie freigegeben.
    unsafe { device.as_hal::<Metal>() }.map(|d| d.raw_device().clone())
}

fn texture(texture: &wgpu::Texture) -> Option<Texture> {
    // SAFETY: wie oben; `Retained` hält die Textur, bis der Befehlspuffer sie selbst hält.
    let hal = unsafe { texture.as_hal::<Metal>() }?;
    Some(Retained::from(hal.raw_handle()))
}

fn format(format: wgpu::TextureFormat) -> Option<MTLPixelFormat> {
    use wgpu::TextureFormat as F;
    Some(match format {
        F::Rgba16Float => MTLPixelFormat::RGBA16Float,
        F::Rg16Float => MTLPixelFormat::RG16Float,
        F::R8Unorm => MTLPixelFormat::R8Unorm,
        F::Depth32Float => MTLPixelFormat::Depth32Float,
        F::Bgra8UnormSrgb => MTLPixelFormat::BGRA8Unorm_sRGB,
        F::Rgba8UnormSrgb => MTLPixelFormat::RGBA8Unorm_sRGB,
        _ => return None,
    })
}

fn at_least(major: isize, minor: isize) -> bool {
    let version = NSOperatingSystemVersion { majorVersion: major, minorVersion: minor, patchVersion: 0 };
    objc2_foundation::NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(version)
}

fn supports(device: &ProtocolObject<dyn MTLDevice>) -> Support {
    // Die Klasse der Zwischenbilder fehlt vor macOS 26, sie dort anzusprechen bräche ab.
    let known = AnyClass::get(c"MTLFXFrameInterpolatorDescriptor").is_some();
    // SAFETY: reine Abfragen an Klassen, die es gibt.
    unsafe {
        Support {
            temporal: at_least(14, 4) && MTLFXTemporalScalerDescriptor::supportsDevice(device),
            between: known && MTLFXFrameInterpolatorDescriptor::supportsDevice(device),
        }
    }
}

pub fn support(gpu: &wgpu::Device) -> Support {
    device(gpu).map_or(Support::default(), |d| supports(&d))
}

/// Befehlspuffer auf der Warteschlange von wgpu, Zeiten nach `spans`. `false`: nichts eingereicht.
/// `broken` wird wahr, wenn die GPU ihn nicht zu Ende rechnet. `effect` lebt mindestens so lange wie
/// der Puffer: Der hält die gebundenen Texturen selbst, aber nicht, was MetalFX sonst noch besitzt.
fn submit<E: 'static>(
    queue: &wgpu::Queue,
    label: &str,
    spans: &Arc<Mutex<Spans>>,
    broken: &Arc<AtomicBool>,
    effect: E,
    encode: impl FnOnce(&ProtocolObject<dyn MTLCommandBuffer>),
) -> bool {
    // SAFETY: Die Warteschlange wird nur benutzt. Befehlspuffer laufen in der Reihenfolge, in der
    // sie eingereicht sind, also nach allem, was wgpu schon abgeschickt hat.
    let Some(hal) = (unsafe { queue.as_hal::<Metal>() }) else { return false };
    autoreleasepool(|_| {
        let Some(buffer) = hal.as_raw().commandBuffer() else { return false };
        buffer.setLabel(Some(&objc2_foundation::NSString::from_str(label)));
        encode(&buffer);
        let (spans, broken) = (spans.clone(), broken.clone());
        let done = RcBlock::new(move |b: std::ptr::NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
            // SAFETY: Metal ruft mit dem fertigen Puffer.
            let b = unsafe { b.as_ref() };
            let _ = &effect;
            if b.status() == MTLCommandBufferStatus::Error {
                broken.store(true, Ordering::Relaxed);
                crate::gpu::note_error(format!("MetalFX: {:?}", b.error()));
                return;
            }
            let mut spans = spans.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // Ohne Abnehmer nicht wachsen.
            if spans.len() > 256 {
                spans.clear();
            }
            spans.push((b.GPUStartTime(), b.GPUEndTime()));
        });
        // SAFETY: Metal ruft den Block einmal, in seinem Thread, und behält ihn so lange. Er hält nur `Arc`s
        // und `effect`, ein MetalFX-Objekt, das an keinen Thread gebunden ist (s. `Upscaler`).
        unsafe { buffer.addCompletedHandler(RcBlock::as_ptr(&done)) };
        buffer.commit();
        true
    })
}

/// Kopiert die `w`×`h` Pixel von `from` in die linke obere Ecke der größeren Textur `to` und wiederholt daneben
/// deren Rand ([`MARGIN`]). Eine Kopie allein ließe dort die Tiefe eines älteren Bilds stehen, und schreiben wie die
/// anderen Eingaben (`fx.wgsl`) kann ein Compute-Pass eine Tiefe nicht.
fn copy_padded(
    buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    from: &ProtocolObject<dyn MTLTexture>,
    to: &ProtocolObject<dyn MTLTexture>,
    [w, h]: [usize; 2],
) {
    let Some(blit) = buffer.blitCommandEncoder() else { return };
    let copy = |[x, y]: [usize; 2], [width, height]: [usize; 2], [to_x, to_y]: [usize; 2]| {
        if width == 0 || height == 0 {
            return;
        }
        let (at, size) = (MTLOrigin { x, y, z: 0 }, MTLSize { width, height, depth: 1 });
        // SAFETY: gleiches Format, das Rechteck liegt in beiden; der Befehlspuffer hält die Texturen.
        unsafe {
            blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                from, 0, 0, at, size, to, 0, 0, MTLOrigin { x: to_x, y: to_y, z: 0 },
            );
        }
    };
    copy([0, 0], [w, h], [0, 0]);
    let margin = MARGIN as usize;
    let (right, below) = ((to.width() - w).min(margin).min(w), (to.height() - h).min(margin).min(h));
    (0..right).for_each(|k| copy([w - 1, 0], [1, h], [w + k, 0]));
    (0..below).for_each(|k| copy([0, h - 1], [w, 1], [0, h + k]));
    // Die Ecke ist nur verschoben: Ihre eine Tiefe zu wiederholen, wären 64 Kopien.
    copy([w - right, h - below], [right, below], [w, h]);
    blit.endEncoding();
}

fn take(spans: &Mutex<Spans>) -> Spans {
    std::mem::take(&mut *spans.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

/// `MTLFXTemporalScaler` für interne Auflösungen bis `input`.
pub struct Upscaler {
    raw: Retained<ProtocolObject<dyn MTLFXTemporalScaler>>,
    input: [u32; 2],
    output: [u32; 2],
    /// Die Tiefe in der Größe `input`, s. `Upscale::depth`.
    depth: Texture,
    broken: Arc<AtomicBool>,
}

// SAFETY: Gebaut in einem Thread, danach benutzt ihn immer nur der, der das Bild zeichnet; MetalFX
// bindet seine Objekte an keinen Thread.
unsafe impl Send for Upscaler {}

impl Upscaler {
    /// Dauert beim ersten Mal rund eine Sekunde, s. [`super::Soon`].
    pub fn new(gpu: &wgpu::Device, input: [u32; 2], output: [u32; 2]) -> Option<Upscaler> {
        let device = device(gpu)?;
        if !supports(&device).temporal {
            return None;
        }
        // SAFETY: Eigenschaften eines frisch angelegten Descriptors, Formate wie in `Upscale`.
        let raw = unsafe {
            let d = MTLFXTemporalScalerDescriptor::new();
            d.setColorTextureFormat(format(HDR_FORMAT)?);
            d.setDepthTextureFormat(format(DEPTH_FORMAT)?);
            d.setMotionTextureFormat(format(MOTION_FORMAT)?);
            d.setOutputTextureFormat(format(HDR_FORMAT)?);
            d.setReactiveMaskTextureEnabled(true);
            d.setReactiveMaskTextureFormat(MTLPixelFormat::R8Unorm);
            d.setInputWidth(input[0] as usize);
            d.setInputHeight(input[1] as usize);
            d.setOutputWidth(output[0] as usize);
            d.setOutputHeight(output[1] as usize);
            d.setInputContentPropertiesEnabled(true);
            d.setInputContentMinScale(1.0);
            d.setInputContentMaxScale(MOST);
            // Sonst rechnet er am Anfang mit einem langsameren Programm.
            d.setRequiresSynchronousInitialization(true);
            d.newTemporalScalerWithDevice(&device)?
        };
        // SAFETY: reine Eigenschaft.
        unsafe { raw.setDepthReversed(true) };
        let depth = texture(&gpu.texture_own(&wgpu::TextureDescriptor {
            label: Some("metalfx depth"),
            size: wgpu::Extent3d { width: input[0], height: input[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        }))?;
        Some(Upscaler { raw, input, output, depth, broken: Default::default() })
    }

    pub fn fits(&self, input: [u32; 2], output: [u32; 2]) -> bool {
        let small = |k: usize| input[k] <= self.input[k] && input[k] as f32 * MOST >= output[k] as f32 - 1.0;
        output == self.output && small(0) && small(1)
    }

    /// Eigener Befehlspuffer, eingereicht, seine Zeit nach `receipt`. `false`: nichts gerechnet.
    pub fn encode(&self, queue: &wgpu::Queue, u: &Upscale, receipt: &Receipt) -> bool {
        let size = u.depth.size();
        let full = |t: &wgpu::Texture| [t.width(), t.height()] == self.input;
        debug_assert!([u.color, u.motion, u.reactive].into_iter().all(full), "Eingaben nicht in Baugröße");
        let [Some(color), Some(depth), Some(motion), Some(reactive), Some(output)] =
            [u.color, u.depth, u.motion, u.reactive, u.output].map(texture)
        else {
            return false;
        };
        let sent = submit(queue, "MetalFX Temporal", receipt, &self.broken, self.raw.clone(), |buffer| {
            let depth = match full(u.depth) {
                true => &depth,
                false => {
                    copy_padded(buffer, &depth, &self.depth, [size.width as usize, size.height as usize]);
                    &self.depth
                }
            };
            // SAFETY: Formate und Größen nach `Upscale`; der Befehlspuffer hält die Texturen.
            unsafe {
                let s = &self.raw;
                s.setColorTexture(Some(&color));
                s.setDepthTexture(Some(depth));
                s.setMotionTexture(Some(&motion));
                s.setReactiveMaskTexture(Some(&reactive));
                s.setOutputTexture(Some(&output));
                s.setInputContentWidth(size.width as usize);
                s.setInputContentHeight(size.height as usize);
                s.setMotionVectorScaleX(-(size.width as f32));
                s.setMotionVectorScaleY(-(size.height as f32));
                s.setJitterOffsetX(u.jitter.x);
                s.setJitterOffsetY(u.jitter.y);
                s.setReset(u.reset);
                s.encodeToCommandBuffer(buffer);
            }
        });
        if sent {
            // SAFETY: Der Befehlspuffer eben beschreibt jedes Pixel. wgpu sieht das nicht und löschte die
            // Textur sonst vor dem ersten Lesen.
            unsafe { u.output.mark_externally_initialized() };
        }
        sent
    }

    /// Die GPU hat ein Bild abgebrochen: Ausgabe und Verlauf sind nicht mehr zu gebrauchen, ab jetzt gilt der
    /// eigene Weg.
    pub fn broken(&self) -> bool {
        self.broken.load(Ordering::Relaxed)
    }

    /// Als wäre das geschehen, nur für Tests.
    pub fn give_up(&self) {
        self.broken.store(true, Ordering::Relaxed);
    }
}

/// `MTLFXFrameInterpolator`: das Bild zeitlich in der Mitte zwischen zwei echten.
pub struct Interpolator {
    raw: Retained<ProtocolObject<dyn MTLFXFrameInterpolator>>,
    input: [u32; 2],
    output: [u32; 2],
    spans: Arc<Mutex<Spans>>,
    broken: Arc<AtomicBool>,
}

// SAFETY: wie `Upscaler`.
unsafe impl Send for Interpolator {}

impl Interpolator {
    /// `input` ist die Größe von Tiefe und Bewegung, `output` die der Bilder.
    pub fn new(
        gpu: &wgpu::Device,
        input: [u32; 2],
        output: [u32; 2],
        color: wgpu::TextureFormat,
    ) -> Option<Interpolator> {
        let device = device(gpu)?;
        if !supports(&device).between {
            return None;
        }
        // SAFETY: wie in `Upscaler::new`.
        let raw = unsafe {
            let d = MTLFXFrameInterpolatorDescriptor::new();
            d.setColorTextureFormat(format(color)?);
            d.setOutputTextureFormat(format(color)?);
            d.setDepthTextureFormat(format(DEPTH_FORMAT)?);
            d.setMotionTextureFormat(format(MOTION_FORMAT)?);
            d.setInputWidth(input[0] as usize);
            d.setInputHeight(input[1] as usize);
            d.setOutputWidth(output[0] as usize);
            d.setOutputHeight(output[1] as usize);
            d.newFrameInterpolatorWithDevice(&device)?
        };
        // SAFETY: reine Eigenschaft.
        unsafe { raw.setDepthReversed(true) };
        Some(Interpolator { raw, input, output, spans: Default::default(), broken: Default::default() })
    }

    pub fn fits(&self, input: [u32; 2], output: [u32; 2]) -> bool {
        input == self.input && output == self.output
    }

    /// Eigener Befehlspuffer, eingereicht. `false`: nichts gerechnet.
    pub fn encode(&self, queue: &wgpu::Queue, b: &Between) -> bool {
        let size = b.motion.size();
        let [Some(color), Some(before), Some(depth), Some(motion), Some(output)] =
            [b.color, b.before, b.depth, b.motion, b.output].map(texture)
        else {
            return false;
        };
        submit(queue, "MetalFX Zwischenbild", &self.spans, &self.broken, self.raw.clone(), |buffer| {
            // SAFETY: Formate und Größen nach `Between`; der Befehlspuffer hält die Texturen.
            unsafe {
                let i = &self.raw;
                i.setColorTexture(Some(&color));
                i.setPrevColorTexture(Some(&before));
                i.setDepthTexture(Some(&depth));
                i.setMotionTexture(Some(&motion));
                i.setOutputTexture(Some(&output));
                i.setMotionVectorScaleX(-(size.width as f32));
                i.setMotionVectorScaleY(-(size.height as f32));
                i.setJitterOffsetX(b.jitter.x);
                i.setJitterOffsetY(b.jitter.y);
                i.setDeltaTime(b.dt);
                i.setNearPlane(b.camera.near);
                i.setFarPlane(b.camera.far);
                i.setFieldOfView(b.camera.fov_y.to_degrees());
                i.setAspectRatio(self.output[0] as f32 / self.output[1] as f32);
                i.setShouldResetHistory(b.reset);
                i.encodeToCommandBuffer(buffer);
            }
        })
    }

    /// S. [`Upscaler::broken`].
    pub fn broken(&self) -> bool {
        self.broken.load(Ordering::Relaxed)
    }

    /// GPU-Zeiten der seit dem letzten Aufruf fertigen Bilder.
    pub fn take_times(&self) -> Spans {
        take(&self.spans)
    }
}
