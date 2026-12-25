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

    /// Wartet auf `submission`, während ein anderer Faden Bilder zeigt. Ein wartendes `Device::poll` hält die ganze Zeit
    /// die Sperre, die `Queue::present` dort für sich allein braucht (wgpu-core 31, `snatchable_lock`).
    pub fn wait_aside(&self, submission: Option<wgpu::SubmissionIndex>) {
        // Ohne Nummer hieße es „auf alles“, und der andere Faden reicht immer weiter ein.
        let Some(index) = submission else { return };
        let wait = wgpu::PollType::Wait { submission_index: Some(index), timeout: Some(Duration::ZERO) };
        while let Err(wgpu::PollError::Timeout) = self.device.poll(wait.clone()) {
            std::thread::sleep(Duration::from_micros(500));
        }
    }

    /// Führt `f` in Fehlerbereichen aus; ein Fehler (z. B. ungültige Pipeline
    /// nach Shader-Änderung) wird zum `Err`, statt nur gemeldet und
    /// gezählt zu werden. Lehnt der Treiber eine Pipeline ab, meldet wgpu das
    /// als `Internal`.
    pub fn validated<T>(&self, f: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
        let outer = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let inner = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let out = f();
        let err = [inner, outer].map(|scope| pollster::block_on(scope.pop())).into_iter().flatten().next();
        match (out, err) {
            (Ok(v), None) => Ok(v),
            (Err(e), _) => Err(e),
            (Ok(_), Some(e)) => Err(anyhow::anyhow!("wgpu: {e}")),
        }
    }
}
