//! Fensterfläche: Anlegen, Größe, nächstes Bild. Ohne Bindung an ein Fenster-Paket.

use crate::Gpu;
use crate::shown::Shown;

/// Fensterfläche samt Konfiguration (`rr view`, `rr bench --window 1`, Spiel).
pub struct Screen {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

impl Screen {
    /// `size` = Größe des Fensters in Pixeln.
    pub fn new(
        window: impl Into<wgpu::SurfaceTarget<'static>>,
        size: [u32; 2],
        vsync: bool,
    ) -> anyhow::Result<(Gpu, Screen)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window)?;
        let gpu = Gpu::with_instance(instance, Some(&surface))?;
        let mut config = surface
            .get_default_config(&gpu.adapter, size[0].max(1), size[1].max(1))
            .ok_or_else(|| anyhow::anyhow!("Fläche wird vom Adapter nicht unterstützt"))?;
        let caps = surface.get_capabilities(&gpu.adapter);
        config.format =
            caps.formats.iter().copied().find(|f| f.has_srgb_suffix()).unwrap_or(config.format.add_srgb_suffix());
        // Ohne `Immediate` gilt Fifo, auch wenn VSync aus sein soll; `describe` nennt, was wirklich gilt.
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

    /// Schreibt von jetzt an mit, wann jedes Bild wirklich zu sehen ist. Vor dem ersten Bild rufen; `hertz` = Bildrate
    /// des Schirms.
    pub fn watch(&self, hertz: f64) -> Shown {
        Shown::new(&self.surface, hertz)
    }

    /// Übergibt ein geholtes Bild dem Schirm. Jedes Bild eines Fensters geht hier durch, echte wie Zwischenbilder.
    pub fn present(&self, gpu: &Gpu, frame: wgpu::SurfaceTexture) {
        gpu.queue.present(frame);
    }
}
