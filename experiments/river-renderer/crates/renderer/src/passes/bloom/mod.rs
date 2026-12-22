//! Bloom (Stufe `post`): Abwärts- und Aufwärtskette nach Jimenez 2014 (13er-
//! und 9er-Kern), ohne Schwelle. Jede Stufe mischt statt zu addieren, die
//! Energie bleibt also erhalten. Den letzten Aufwärtsschritt (halbe Größe) rechnet
//! `compose.wgsl` beim Einmischen, er braucht keine eigene Textur.

use crate::frame::{FrameCtx, ImageCompute, PassInit, post_texture, storage_entry, tex_entry};
use crate::switches::Switch;
use crate::targets::{HDR_FORMAT, Targets};

pub const SWITCHES: &[Switch] =
    &[Switch { name: "bloom", default: 0.035, doc: "Bloom: gestreuter Anteil des Lichts, 0 aus" }];

/// Halbe Größe bis 1/128: die Streuung reicht über etwa ein Achtel des Bilds.
const LEVELS: u32 = 7;

pub struct BloomPass {
    down: ImageCompute,
    up: ImageCompute,
    chain: Chain,
}

struct Chain {
    sizes: Vec<[u32; 2]>,
    downs: Vec<wgpu::TextureView>,
    /// Stelle k gehört zu `sizes[k + 1]`.
    ups: Vec<wgpu::TextureView>,
}

impl Chain {
    fn new(device: &wgpu::Device, targets: &Targets) -> Chain {
        let mut sizes = vec![targets.output.map(|v| v.div_ceil(2))];
        while sizes.len() < LEVELS as usize && sizes[sizes.len() - 1].iter().all(|&v| v > 8) {
            sizes.push(sizes[sizes.len() - 1].map(|v| v.div_ceil(2)));
        }
        let views = |label: &str, sizes: &[[u32; 2]]| {
            sizes.iter().map(|&s| post_texture(device, label, s, 1).create_view(&Default::default())).collect()
        };
        let ups = views("bloom up", sizes.get(1..sizes.len() - 1).unwrap_or(&[]));
        Chain { downs: views("bloom down", &sizes), ups, sizes }
    }
}

impl BloomPass {
    pub fn new(init: &PassInit) -> anyhow::Result<BloomPass> {
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let types = [tex_entry(0, float), tex_entry(1, float), storage_entry(2, HDR_FORMAT)];
        let pass = |entry| ImageCompute::new(init, "post/bloom", "passes/bloom/bloom.wgsl", entry, &types);
        Ok(BloomPass { down: pass("cs_down")?, up: pass("cs_up")?, chain: Chain::new(init.device, init.targets) })
    }

    pub fn resize(&mut self, device: &wgpu::Device, targets: &Targets) {
        self.chain = Chain::new(device, targets);
    }

    /// Feinste Stufe (halbe Ausgabegröße) und die Mischung aller gröberen, `None` ohne Bloom.
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &FrameCtx,
        source: &wgpu::TextureView,
    ) -> Option<[&wgpu::TextureView; 2]> {
        if !ctx.switches.on("bloom") || ctx.switches.on("debug_view") {
            return None;
        }
        let read = &ctx.targets.read_hdr;
        let Chain { sizes, downs, ups } = &self.chain;
        for (k, (to, &size)) in downs.iter().zip(sizes).enumerate() {
            let from = if k == 0 { source } else { &downs[k - 1] };
            self.down.run(encoder, ctx, read, &[from, from, to], size);
        }
        let mut from = downs.last()?;
        for k in (0..ups.len()).rev() {
            self.up.run(encoder, ctx, read, &[from, &downs[k + 1], &ups[k]], sizes[k + 1]);
            from = &ups[k];
        }
        Some([&downs[0], from])
    }
}
