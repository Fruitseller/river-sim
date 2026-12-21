//! wgpu-Kontext: Instanz, Adapter, Gerät, Warteschlange.

use anyhow::Context;

pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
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
        let optional = wgpu::Features::TIMESTAMP_QUERY
            | wgpu::Features::SHADER_F16
            | wgpu::Features::SUBGROUP
            | wgpu::Features::INDIRECT_FIRST_INSTANCE;
        // R32Float-Höhe wird linear gelesen (`surface_height`).
        let required_features = (adapter.features() & optional) | wgpu::Features::FLOAT32_FILTERABLE;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("river-renderer"),
            required_features,
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .context("GPU-Gerät nicht anlegbar")?;
        Ok(Gpu { instance, adapter, device, queue })
    }

    pub fn describe(&self) -> String {
        let i = self.adapter.get_info();
        format!("{} ({:?}, {:?})", i.name, i.backend, i.device_type)
    }

    /// Führt `f` in einem Validierungs-Fehlerbereich aus; ein Fehler (z. B.
    /// ungültige Pipeline nach Shader-Änderung) wird zum `Err`, statt das
    /// Programm über den Standard-Handler abzubrechen.
    pub fn validated<T>(&self, f: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let out = f();
        let err = pollster::block_on(scope.pop());
        match (out, err) {
            (Ok(v), None) => Ok(v),
            (Err(e), _) => Err(e),
            (Ok(_), Some(e)) => Err(anyhow::anyhow!("wgpu-Validierung: {e}")),
        }
    }
}
