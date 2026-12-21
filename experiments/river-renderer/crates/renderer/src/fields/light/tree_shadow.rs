//! Schattenkarte der echten Bäume: eine orthografische Ansicht von der Sonne,
//! an den Bildausschnitt angepasst (nah wie fern rund ein Texel je Pixel).
//! Außerhalb übernimmt das Kronenfeld, `common/light.wgsl` blendet am Rand.
//! Gezeichnet mit dem Vertex-Shader und den Instanzen der Vegetation, also
//! genau den Bäumen des Bilds, samt Stämmen und Wind.

use glam::{Mat4, Vec3, Vec4};

use crate::frame::{FrameCtx, PassInit};
use crate::passes::vegetation::VegetationPass;
use crate::targets::DEPTH_FORMAT;

/// Tiefenbereich der Karte entlang der Sonne (Welteinheiten).
const DEPTH_RANGE: f32 = 260.0;

pub struct TreeShadow {
    pub view: wgpu::TextureView,
    res: u32,
    /// Sim-Höhen in Welt-Y, für den Blickpunkt.
    heights: Vec<f32>,
    n: usize,
    rect: [f32; 4],
    sea: f32,
}

/// Lage der Karte: Matrix und halbe Kante.
#[derive(Clone, Copy)]
pub struct Fit {
    pub view_proj: Mat4,
    pub half: f32,
}

impl TreeShadow {
    pub fn new(init: &PassInit, rect: [f32; 4]) -> anyhow::Result<TreeShadow> {
        let res = init.switches.get("tree_shadow_res").clamp(512.0, 8192.0) as u32;
        let map = init.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tree_shadow"),
            size: wgpu::Extent3d { width: res, height: res, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let w = &init.scene.manifest.world;
        let heights = init.scene.buffer("heights")?.f32s()?.iter().map(|h| h * w.height_scale).collect();
        Ok(TreeShadow {
            view: map.create_view(&Default::default()),
            res,
            heights,
            n: w.n,
            rect,
            sea: w.sea_level * w.height_scale,
        })
    }

    fn ground(&self, x: f32, z: f32) -> f32 {
        let cell = |v: f32, origin: f32| (((v - origin) * self.rect[2] * self.n as f32) as isize).max(0) as usize;
        let (i, j) = (cell(x, self.rect[0]), cell(z, self.rect[1]));
        if i >= self.n || j >= self.n {
            return self.sea;
        }
        self.heights[j * self.n + i].max(self.sea)
    }

    /// Karte um den Blickpunkt: Kante nach dem Abstand, in Stufen und auf ganze
    /// Texel gerastet, damit Schatten bei Kamerafahrt nicht flimmern.
    pub fn fit(&self, camera: Mat4, fov_y: f32, aspect: f32, sun: Vec3) -> Fit {
        let eye = camera.w_axis.truncate();
        let dir = -camera.z_axis.truncate().normalize();
        let mut t = 0.0;
        while t < 170.0 {
            let p = eye + dir * t;
            let above = p.y - self.ground(p.x, p.z);
            if above <= 0.0 {
                break;
            }
            t += (0.4 * above).max(0.25);
        }
        // Bei flachem Blick zählt der Vordergrund, nicht der ferne Hang.
        let focus = t.clamp(4.0, 150.0);
        let need = focus * (0.5 * fov_y).tan() * aspect.max(1.0) * 1.35 + 0.15 * focus;
        let step = 1.3f32;
        let half = step.powf((need.max(4.0).ln() / step.ln()).ceil()).min(80.0);
        let right = Vec3::Y.cross(sun).normalize_or(Vec3::X);
        let up = sun.cross(right);
        let texel = 2.0 * half / self.res as f32;
        let center = eye + dir * focus;
        let snap = |v: f32| (v / texel).round() * texel;
        let (x, y) = (snap(center.dot(right)), snap(center.dot(up)));
        let row = |axis: Vec3, scale: f32, offset: f32| (axis * scale).extend(offset);
        // Reverse-Z: zur Sonne hin größer.
        let rows = [
            row(right, 1.0 / half, -x / half),
            row(up, 1.0 / half, -y / half),
            row(sun, 1.0 / DEPTH_RANGE, 0.5 - center.dot(sun) / DEPTH_RANGE),
            Vec4::W,
        ];
        Fit { view_proj: Mat4::from_cols(rows[0], rows[1], rows[2], rows[3]).transpose(), half }
    }

    pub fn draw(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, trees: &VegetationPass, fit: &Fit) {
        let on = ctx.switches.on("tree_shadow");
        if on {
            // Umriss und Lücken zählen, nicht das Blatt: gröbere Stufen als im Bild.
            let pixels = 0.35 * self.res as f32 / (2.0 * fit.half);
            trees.cull_depth(encoder, ctx, fit.view_proj, pixels, 0.0);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("tree shadow"),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: ctx.timestamps("light/tree-shadow"),
            ..Default::default()
        });
        if on {
            pass.set_bind_group(0, ctx.frame, &[]);
            pass.set_bind_group(1, ctx.surface, &[]);
            trees.draw_depth_only(&mut pass, ctx);
        }
    }
}

/// Weltlänge einer Einheit Kartentiefe, für Laubdicke und Vorhalt.
pub const fn depth_range() -> f32 {
    DEPTH_RANGE
}
