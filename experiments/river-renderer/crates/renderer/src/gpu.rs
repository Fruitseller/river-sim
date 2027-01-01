//! wgpu-Kontext: Instanz, Adapter, Gerät, Warteschlange.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::Context;

use crate::programs::Programs;

/// Unerwartete GPU-Fehler seit Programmstart (außerhalb von `validated`).
static ERRORS: AtomicUsize = AtomicUsize::new(0);

/// `Err`, wenn seit Programmstart ein GPU-Fehler gemeldet wurde.
pub fn check_errors() -> anyhow::Result<()> {
    let n = ERRORS.load(Ordering::Relaxed);
    anyhow::ensure!(n == 0, "{n} GPU-Fehler, das Ergebnis ist nicht verlässlich");
    Ok(())
}

/// Ein Fehler, den nicht wgpu meldet (`metalfx`, eigener Interpolator): zählt wie einer von dort.
pub(crate) fn note_error(what: String) {
    if ERRORS.fetch_add(1, Ordering::Relaxed) < 5 {
        eprintln!("GPU-Fehler: {what}");
    }
}

/// Der Grafikspeicher reicht nicht. Was dabei entstehen sollte, ist unbrauchbar, alles andere gilt weiter.
#[derive(Debug)]
pub struct OutOfMemory;

impl std::fmt::Display for OutOfMemory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Der Grafikspeicher ist voll")
    }
}

impl std::error::Error for OutOfMemory {}

/// Wartet auf `submission`, während ein anderer Faden Bilder zeigt. Ein wartendes `Device::poll` hält die ganze Zeit
/// die Sperre, die `Queue::present` dort für sich allein braucht (wgpu-core 31, `snatchable_lock`).
pub(crate) fn wait_aside(device: &wgpu::Device, submission: Option<wgpu::SubmissionIndex>) {
    // Ohne Nummer hieße es „auf alles“, und der andere Faden reicht immer weiter ein.
    let Some(index) = submission else { return };
    let wait = wgpu::PollType::Wait { submission_index: Some(index), timeout: Some(Duration::ZERO) };
    while let Err(wgpu::PollError::Timeout) = device.poll(wait.clone()) {
        std::thread::sleep(Duration::from_micros(500));
    }
}

/// Lässt `old` los, sobald die GPU es nicht mehr braucht; der Faden wartet so lange. Ginge es vorher, gäbe erst das
/// nächste `submit` den Speicher frei, und das Bild wartete mit: bei einem ganzen Weltstand unter Windows 80 bis 150 ms.
pub(crate) fn release(device: &wgpu::Device, queue: &wgpu::Queue, old: impl Sized) {
    wait_aside(device, queue.submit([]));
    drop(old);
}

/// Blockgröße des Allokators in Byte.
const BLOCK: u64 = 4 << 20;

pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Shader und Pipelines aller Renderer dieses Geräts.
    pub programs: Programs,
}

impl Gpu {
    /// Ohne Fenster (shot, bench, Tests).
    pub fn headless() -> anyhow::Result<Gpu> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        Gpu::with_instance(instance, None)
    }

    /// `surface` (falls gegeben) muss vom Adapter bedient werden können.
    pub fn with_instance(instance: wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> anyhow::Result<Gpu> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: surface,
            apply_limit_buckets: false,
        }))
        .context("kein passender GPU-Adapter")?;
        // Zeitstempel nur, wenn vorhanden; sonst misst `rr bench` CPU-Zeit.
        let optional = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::INDIRECT_FIRST_INSTANCE;
        // R32Float-Höhe wird linear gelesen (`surface_height`).
        let required_features = (adapter.features() & optional) | wgpu::Features::FLOAT32_FILTERABLE
            // Schattenhöhen `sun_h` in 16 Bit (fields/light).
            | wgpu::Features::TEXTURE_FORMAT_16BIT_NORM
            // Lesen und Schreiben derselben Rgba8-Textur (fields/relief).
            | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("river-renderer"),
            required_features,
            required_limits: adapter.limits(),
            // Kleine Blöcke: In großen hält ein kurzlebiges Stück neben einem langlebigen bis zu 256 MiB fest, und
            // Grafikchips ohne eigenen Speicher haben davon wenig. Was nicht hineinpasst, bekommt einen eigenen Block,
            // der mit ihm frei wird. Im Zeitraffer bleiben so 85 MiB ungenutzt, mit 16 MiB je Block 165. Metal kennt
            // keine Blöcke.
            memory_hints: wgpu::MemoryHints::Manual { suballocated_device_memory_block_size: BLOCK..BLOCK },
            ..Default::default()
        }))
        .context("GPU-Gerät nicht anlegbar")?;
        // Statt des Abbruchs mitten im Bild: melden, zählen, `rr` endet mit Fehler.
        device.on_uncaptured_error(Arc::new(|e| {
            if ERRORS.fetch_add(1, Ordering::Relaxed) < 5 {
                eprintln!("GPU-Fehler: {e}");
            }
        }));
        device.set_device_lost_callback(|reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                ERRORS.fetch_add(1, Ordering::Relaxed);
                eprintln!("GPU-Gerät verloren ({reason:?}): {message}");
            }
        });
        Ok(Gpu { instance, adapter, device, queue, programs: Default::default() })
    }

    pub fn describe(&self) -> String {
        let i = self.adapter.get_info();
        format!("{} ({:?}, {:?})", i.name, i.backend, i.device_type)
    }

    /// [`wait_aside`] auf diesem Gerät.
    pub fn wait_aside(&self, submission: Option<wgpu::SubmissionIndex>) {
        wait_aside(&self.device, submission);
    }

    /// [`release`] auf diesem Gerät.
    pub fn release(&self, old: impl Sized) {
        release(&self.device, &self.queue, old);
    }

    /// Führt `f` in Fehlerbereichen aus; ein Fehler (z. B. ungültige Pipeline
    /// nach Shader-Änderung) wird zum `Err`, statt nur gemeldet und
    /// gezählt zu werden. Lehnt der Treiber eine Pipeline ab, meldet wgpu das
    /// als `Internal`. Fehlt Speicher, ist es immer [`OutOfMemory`]: Was danach auf der
    /// ungültigen Textur scheitert, auch mit einer Panik, ist nur die Folge.
    pub fn validated<T>(&self, f: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
        let scope = |filter| self.device.push_error_scope(filter);
        let memory = scope(wgpu::ErrorFilter::OutOfMemory);
        let (outer, inner) = (scope(wgpu::ErrorFilter::Internal), scope(wgpu::ErrorFilter::Validation));
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        let [invalid, internal, full] = [inner, outer, memory].map(|scope| pollster::block_on(scope.pop()));
        if full.is_some() {
            return Err(OutOfMemory.into());
        }
        let out = out.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
        match invalid.or(internal) {
            None => Ok(out),
            Some(e) => Err(anyhow::anyhow!("wgpu: {e}")),
        }
    }
}
