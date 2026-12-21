//! Aufbau der Welt (einmal je Sim-Stand) und Bildfolge.

use std::collections::HashMap;
use std::path::Path;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use wgpu::TextureFormat as Fmt;

use crate::gpu::{Gpu, Pass, Resources, Tex, Timer};
use crate::params::{PARAMS, Params};
use crate::shader::ShaderLib;
use crate::world::World;

pub const SHADERS: &[&str] = &[
    "bake_noise.wgslt",
    "bake_sky.wgslt",
    "erode.wgslt",
    "bake_bed.wgslt",
    "bake_albedo.wgslt",
    "bake_canopy.wgslt",
    "bake_clouds.wgslt",
    "bake_light.wgslt",
    "primary.wgslt",
    "shade.wgslt",
    "reference.wgslt",
    "post.wgslt",
    "debug.wgslt",
    "check.wgslt",
];

/// Strahlungsatlas und Sondengitter.
const ATLAS: u32 = 1440;
const PROBES: [u32; 3] = [192, 48, 192];
/// Baumslots je Achse: 0,11 Einheiten, rund 6,6 m.
const SLOTS: u32 = 1024;
const CLOUDS: [u32; 3] = [416, 40, 416];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WorldU {
    org: [f32; 2],
    span: f32,
    d: f32,
    fine: f32,
    sea: f32,
    top: f32,
    hscale: f32,
    sun: [f32; 3],
    sun_w: f32,
    sun_rgb: [f32; 3],
    seed: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FrameU {
    cam: Mat4,
    view_proj: Mat4,
    prev_view_proj: Mat4,
    pos: [f32; 3],
    time: f32,
    tan_half: [f32; 2],
    size: [f32; 2],
    jitter: [f32; 2],
    pixel: f32,
    index: u32,
    prev_pos: [f32; 3],
    history: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub world_from_camera: Mat4,
    pub fov_y: f32,
}

impl Camera {
    pub fn from_scene(c: &scene::Camera) -> Camera {
        Camera { world_from_camera: Mat4::from_cols_array(&c.world_from_camera), fov_y: c.fov_y_deg.to_radians() }
    }

    pub fn look_at(eye: Vec3, target: Vec3, fov_y: f32) -> Camera {
        let back = (eye - target).normalize();
        let right = Vec3::Y.cross(back).normalize();
        let m = [right.extend(0.0), back.cross(right).extend(0.0), back.extend(0.0), eye.extend(1.0)];
        Camera { world_from_camera: Mat4::from_cols(m[0], m[1], m[2], m[3]), fov_y }
    }

    pub fn pos(&self) -> Vec3 {
        self.world_from_camera.w_axis.truncate()
    }

    /// Nur für Bewegungsvektoren, daher Tiefe egal.
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let f = 1.0 / (self.fov_y * 0.5).tan();
        Mat4::from_cols(
            Vec4::new(f / aspect, 0.0, 0.0, 0.0),
            Vec4::new(0.0, f, 0.0, 0.0),
            Vec4::new(0.0, 0.0, 0.0, -1.0),
            Vec4::new(0.0, 0.0, 0.05, 0.0),
        ) * self.world_from_camera.inverse()
    }
}

pub struct Renderer {
    pub gpu: Gpu,
    pub params: Params,
    pub res: Resources,
    pub timer: Option<Timer>,
    pub size: [u32; 2],
    passes: HashMap<String, Pass>,
    world_u: WorldU,
    frame: u32,
    prev: Option<(Mat4, Vec3)>,
    temporal: bool,
    /// Dauer des letzten Weltaufbaus (Einreichen bis GPU fertig), Sekunden.
    pub bake_seconds: f32,
}

fn groups(size: [u32; 2]) -> [u32; 3] {
    [size[0].div_ceil(8), size[1].div_ceil(8), 1]
}

impl Renderer {
    pub fn new(
        gpu: Gpu,
        scene: &scene::Scene,
        params: Params,
        shader_dir: &Path,
        size: [u32; 2],
    ) -> anyhow::Result<Renderer> {
        let lib = ShaderLib::new(shader_dir, PARAMS.iter().map(|p| p.0));
        let mut passes = HashMap::new();
        for file in SHADERS {
            for p in Pass::load(&gpu, &lib, file)? {
                passes.insert(p.label.clone(), p);
            }
        }
        let world = World::new(scene)?;
        let sun = Vec3::from(scene.manifest.light.sun_direction).normalize();
        let world_u = WorldU {
            org: [world.x0 - 0.5 * world.d, world.z0 - 0.5 * world.d],
            span: world.d * world.fine as f32,
            d: world.d,
            fine: world.fine as f32,
            sea: world.sea,
            top: 0.0,
            hscale: world.height_scale,
            sun: sun.into(),
            sun_w: 0.00465,
            sun_rgb: scene.manifest.light.sun_rgb(),
            seed: scene.manifest.world.seed as f32,
        };
        let mut r = Renderer {
            gpu,
            params,
            res: Resources::default(),
            timer: None,
            size,
            passes,
            world_u,
            frame: 0,
            prev: None,
            temporal: false,
            bake_seconds: 0.0,
        };
        r.static_resources(&world, &scene.buffer("color")?.bytes);
        r.frame_targets();
        r.gpu.wait();
        let t = std::time::Instant::now();
        r.bake(&world);
        r.gpu.wait();
        r.bake_seconds = t.elapsed().as_secs_f32();
        Ok(r)
    }

    fn static_resources(&mut self, w: &World, color: &[u8]) {
        let gpu = &self.gpu;
        let n = [w.n as u32; 2];
        let half = [w.half as u32; 2];
        let fine = [w.fine as u32; 2];
        let mips = |s: u32| s.ilog2() + 1;
        let mut tex = |name: &str, size: [u32; 2], fmt: Fmt, mips: u32, data: Option<&[u8]>| {
            let t = Tex::d2(gpu, name, size, fmt, mips);
            if let Some(d) = data {
                gpu.upload(&t, d);
            }
            self.res.tex.insert(name.into(), t);
        };
        use bytemuck::cast_slice as raw;
        tex("base", n, Fmt::R32Float, 1, Some(raw(&w.base)));
        tex("still", n, Fmt::R32Float, 1, Some(raw(&w.still)));
        tex("color", n, Fmt::Rgba8Unorm, 1, Some(color));
        tex("surface", n, Fmt::Rgba8Unorm, 1, Some(&w.surface));
        tex("cover", n, Fmt::Rgba8Unorm, 1, Some(&w.cover));
        tex("bio", n, Fmt::Rgba8Unorm, 1, Some(&w.bio));
        tex("geo", n, Fmt::Rgba32Float, 1, Some(raw(&w.geo)));
        tex("hydro", n, Fmt::Rgba32Float, 1, Some(raw(&w.hydro)));
        tex("river_h", half, Fmt::Rgba32Float, 1, Some(raw(&w.river_h)));
        tex("river_a", half, Fmt::Rgba32Float, 1, Some(raw(&w.river_a)));
        tex("river_b", half, Fmt::Rgba32Float, 1, Some(raw(&w.river_b)));
        tex("river_s", half, Fmt::R32Float, 1, Some(raw(&w.river_s)));
        tex("bed", fine, Fmt::R32Float, mips(fine[0]), None);
        tex("water", half, Fmt::R32Float, 1, None);
        tex("shell", half, Fmt::Rgba16Float, 1, None);
        tex("pyr", half, Fmt::Rgba32Float, mips(half[0]), None);

        tex("sunmap", half, Fmt::Rg32Float, 1, None);
        for c in ["irr_r", "irr_g", "irr_b"] {
            tex(c, [ATLAS; 2], Fmt::Rgba16Float, 1, None);
        }
        tex("albedo", [ATLAS; 2], Fmt::Rgba16Float, 8, None);
        tex("skymap", [1024, 512], Fmt::Rgba16Float, 8, None);
        tex("noise2", [1024; 2], Fmt::Rgba8Unorm, 11, None);
        tex("joints", [1024; 2], Fmt::Rgba8Unorm, 11, None);
        tex("slots", [SLOTS; 2], Fmt::Rgba32Float, 1, None);
        tex("canpyr", [SLOTS; 2], Fmt::R32Float, mips(SLOTS), None);
        tex("cangnd", fine, Fmt::R8Unorm, 1, None);
        tex("cansun", [2048; 2], Fmt::Rgba8Unorm, 1, None);
        tex("cansky", [SLOTS; 2], Fmt::Rgba8Unorm, 1, None);
        {
            use crate::trees::{H, VARIANTS, W};
            let t = Tex::d3(gpu, "trees", [(W * VARIANTS) as u32, H as u32, W as u32], Fmt::Rgba8Unorm, 5);
            gpu.upload(&t, &crate::trees::atlas(self.world_u.sun));
            self.res.tex.insert("trees".into(), t);
        }
        for c in ["prb_r", "prb_g", "prb_b"] {
            self.res.tex.insert(c.into(), Tex::d3(gpu, c, PROBES, Fmt::Rgba16Float, 1));
        }
        for c in ["clouddens", "cloudvol"] {
            self.res.tex.insert(c.into(), Tex::d3(gpu, c, CLOUDS, Fmt::Rgba8Unorm, 1));
        }
        self.res.tex.insert("cloudsh".into(), Tex::d2(gpu, "cloudsh", [1024; 2], Fmt::R8Unorm, 1));
        self.res.tex.insert("noise3".into(), Tex::d3(gpu, "noise3", [128; 3], Fmt::Rgba8Unorm, 8));
        for k in 0..3 {
            let name = format!("wave{k}");
            let mips = crate::waves::cascade(k, 0.0, 8.0);
            let t = Tex::d2(gpu, &name, [256; 2], Fmt::Rgba32Float, mips.len() as u32);
            for (m, d) in mips.iter().enumerate() {
                gpu.upload_mip(&t, m as u32, raw(d));
            }
            self.res.tex.insert(name, t);
        }

        let sampler = |mode| {
            gpu.device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: mode,
                address_mode_v: mode,
                address_mode_w: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        };
        self.res.samp.insert("lin".into(), sampler(wgpu::AddressMode::ClampToEdge));
        self.res.samp.insert("rep".into(), sampler(wgpu::AddressMode::Repeat));
        for (name, size) in [
            ("PAR", crate::params::BLOCK * 4),
            ("W", std::mem::size_of::<WorldU>()),
            ("F", std::mem::size_of::<FrameU>()),
            ("G", 16),
        ] {
            let b = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(name),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.res.buf.insert(name.into(), b);
        }
    }

    fn frame_targets(&mut self) {
        for (name, fmt) in [
            ("ghit", Fmt::Rgba32Float),
            ("leaves", Fmt::Rgba16Float),
            ("leaves_t", Fmt::R32Float),
            ("hdr", Fmt::Rgba16Float),
            ("acc", Fmt::Rgba32Float),
            ("next", Fmt::Rgba32Float),
            ("ldr", Fmt::Rgba8Unorm),
        ] {
            self.res.tex.insert(name.into(), Tex::d2(&self.gpu, name, self.size, fmt, 1));
        }
    }

    fn upload_static(&self) {
        self.gpu.queue.write_buffer(&self.res.buf["PAR"], 0, bytemuck::cast_slice(&self.params.block()));
        self.gpu.queue.write_buffer(&self.res.buf["W"], 0, bytemuck::bytes_of(&self.world_u));
    }

    fn run(&self, enc: &mut wgpu::CommandEncoder, pass: &str, over: &[(&str, wgpu::BindingResource<'_>)], g: [u32; 3]) {
        let p = self.passes.get(pass).unwrap_or_else(|| panic!("Pass {pass} fehlt"));
        p.run(&self.gpu, enc, &self.res, over, g, self.timer.as_ref());
    }

    fn mip_chain(&self, enc: &mut wgpu::CommandEncoder, pass: &str, out: &str, name: &str) {
        let t = &self.res.tex[name];
        let s = t.tex.size();
        for m in 1..t.mips.len() {
            let size = [(s.width >> m).max(1), (s.height >> m).max(1)];
            self.run(
                enc,
                pass,
                &[
                    ("src", wgpu::BindingResource::TextureView(&t.mips[m - 1])),
                    (out, wgpu::BindingResource::TextureView(&t.mips[m])),
                ],
                groups(size),
            );
        }
    }

    /// Weltaufbau: alle Schichten, Pyramide, Licht.
    pub fn bake(&mut self, w: &World) {
        self.world_u.top = w.base.iter().copied().fold(w.sea, f32::max) + 0.7;
        self.upload_static();
        self.bake_noise_and_sky();
        self.amplify(w);
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        let fine = [w.fine as u32; 2];
        let half = [w.half as u32; 2];
        self.run(&mut enc, "bed_base", &[], groups(fine));
        self.mip_chain(&mut enc, "mean_mip", "out_r32", "bed");
        self.run(&mut enc, "water_bake", &[], groups(half));
        self.run(&mut enc, "shell_bake", &[], groups(half));
        self.run(&mut enc, "pyr_base", &[], groups(half));
        self.mip_chain(&mut enc, "pyr_mip", "out_pyr", "pyr");
        self.gpu.queue.submit([enc.finish()]);
        self.res.tex.remove("state");
        self.bake_canopy(w);
        self.bake_light();
    }

    fn bake_canopy(&self, w: &World) {
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        let t = &self.res.tex["trees"];
        let s = t.tex.size();
        for m in 1..t.mips.len() {
            let over = [
                ("src3", wgpu::BindingResource::TextureView(&t.mips[m - 1])),
                ("out_trees", wgpu::BindingResource::TextureView(&t.mips[m])),
            ];
            let g = [s.width, s.height, s.depth_or_array_layers].map(|d| (d >> m).max(1).div_ceil(4));
            self.run(&mut enc, "trees_mip", &over, g);
        }
        self.run(&mut enc, "slot_bake", &[], groups([SLOTS; 2]));
        self.run(&mut enc, "canpyr_base", &[], groups([SLOTS; 2]));
        self.mip_chain(&mut enc, "canpyr_mip", "out_canpyr", "canpyr");
        self.run(&mut enc, "cangnd_bake", &[], groups([w.fine as u32; 2]));
        self.run(&mut enc, "cansun_bake", &[], groups([2048; 2]));
        self.run(&mut enc, "cansky_bake", &[], groups([SLOTS; 2]));
        self.gpu.queue.submit([enc.finish()]);
    }

    fn bake_noise_and_sky(&self) {
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        self.run(&mut enc, "noise2_bake", &[], groups([1024; 2]));
        self.mip_chain(&mut enc, "noise2_mip", "out_noise2", "noise2");
        self.run(&mut enc, "joints_bake", &[], groups([1024; 2]));
        self.mip_chain(&mut enc, "joints_mip", "out_joints", "joints");
        self.run(&mut enc, "noise3_bake", &[], [32; 3]);
        let t = &self.res.tex["noise3"];
        for m in 1..t.mips.len() {
            let over = [
                ("src3", wgpu::BindingResource::TextureView(&t.mips[m - 1])),
                ("out_noise3", wgpu::BindingResource::TextureView(&t.mips[m])),
            ];
            self.run(&mut enc, "noise3_mip", &over, [(128u32 >> m).div_ceil(4); 3]);
        }
        self.run(&mut enc, "sky_bake", &[], groups([1024, 512]));
        self.mip_chain(&mut enc, "sky_mip", "out_skymap", "skymap");
        self.gpu.queue.submit([enc.finish()]);
    }

    /// Schatten, Albedo, dann der Strahlungsatlas mit Rückkopplung: jeder
    /// Durchgang liest am Treffer das Licht des vorigen.
    fn bake_light(&mut self) {
        let half = self.res.tex["water"].tex.width();
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        self.run(&mut enc, "cloud_dens", &[], CLOUDS.map(|s| s.div_ceil(4)));
        self.run(&mut enc, "cloud_light", &[], CLOUDS.map(|s| s.div_ceil(4)));
        self.run(&mut enc, "cloud_shade", &[], groups([1024; 2]));
        self.run(&mut enc, "sun_bake", &[], groups([half; 2]));
        self.run(&mut enc, "albedo_bake", &[], groups([ATLAS; 2]));
        self.mip_chain(&mut enc, "sky_mip", "out_skymap", "albedo");
        self.gpu.queue.submit([enc.finish()]);

        let batches = self.params.get("gi_batches").max(1.0) as u32;
        let bounces = self.params.get("gi_bounces").max(1.0) as u32;
        let atlas = |n: &str| Tex::d2(&self.gpu, n, [ATLAS; 2], Fmt::Rgba16Float, 1);
        let mut a = ["r", "g", "b"].map(atlas);
        let mut b = ["r", "g", "b"].map(atlas);
        for bounce in 0..bounces {
            for batch in 0..batches {
                let u = [batch, batches, bounce, 0];
                self.gather(
                    "gi_atlas",
                    u,
                    ["sum_r", "sum_g", "sum_b"],
                    &a,
                    ["out_a_r", "out_a_g", "out_a_b"],
                    &b,
                    groups([ATLAS; 2]),
                );
                std::mem::swap(&mut a, &mut b);
            }
            let old = std::mem::replace(&mut a, ["r", "g", "b"].map(atlas));
            for (n, t) in ["irr_r", "irr_g", "irr_b"].into_iter().zip(old) {
                self.res.tex.insert(n.into(), t);
            }
        }
        let grid = |n: &str| Tex::d3(&self.gpu, n, PROBES, Fmt::Rgba16Float, 1);
        let mut a = ["r", "g", "b"].map(grid);
        let mut b = ["r", "g", "b"].map(grid);
        for batch in 0..batches {
            let u = [batch, batches, 1, 0];
            let g = PROBES.map(|s| s.div_ceil(4));
            self.gather("gi_probes", u, ["psum_r", "psum_g", "psum_b"], &a, ["out_p_r", "out_p_g", "out_p_b"], &b, g);
            std::mem::swap(&mut a, &mut b);
        }
        for (n, t) in ["prb_r", "prb_g", "prb_b"].into_iter().zip(a) {
            self.res.tex.insert(n.into(), t);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn gather(
        &self,
        pass: &str,
        u: [u32; 4],
        src: [&str; 3],
        from: &[Tex; 3],
        dst: [&str; 3],
        to: &[Tex; 3],
        g: [u32; 3],
    ) {
        self.gpu.queue.write_buffer(&self.res.buf["G"], 0, bytemuck::cast_slice(&u));
        let over: Vec<_> = (0..3)
            .map(|k| (src[k], wgpu::BindingResource::TextureView(&from[k].mips[0])))
            .chain((0..3).map(|k| (dst[k], wgpu::BindingResource::TextureView(&to[k].mips[0]))))
            .collect();
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        self.run(&mut enc, pass, &over, g);
        self.gpu.queue.submit([enc.finish()]);
    }

    /// Relief-Verstärkung auf 1440² → 2880² → 5760²; Ergebnis in `state`.
    fn amplify(&mut self, w: &World) {
        let state = |s: u32| Tex::d2(&self.gpu, "state", [s; 2], Fmt::Rgba32Float, 1);
        let view = |t: &Tex| t.mips[0].clone();
        let sizes = [w.fine as u32 / 4, w.half as u32, w.fine as u32];
        let steps = [220, 120, 40];
        let mut cur: Option<Tex> = None;
        for (size, n) in sizes.into_iter().zip(steps) {
            let (mut a, mut b) = (state(size), state(size));
            let g = groups([size; 2]);
            let low = [size / 4; 2];
            let (la, lb) = (
                Tex::d2(&self.gpu, "low", low, Fmt::Rgba32Float, 1),
                Tex::d2(&self.gpu, "low", low, Fmt::Rgba32Float, 1),
            );
            let mut enc = self.gpu.device.create_command_encoder(&Default::default());
            let mut go = |pass: &str, src: &[(&str, &Tex)], dst: (&str, &Tex), g| {
                let mut over: Vec<_> = src.iter().map(|(n, t)| (*n, view(t))).collect();
                over.push((dst.0, view(dst.1)));
                let over: Vec<_> = over.iter().map(|(n, v)| (*n, wgpu::BindingResource::TextureView(v))).collect();
                self.run(&mut enc, pass, &over, g);
            };
            match &cur {
                None => go("erode_init", &[], ("out_state", &a), g),
                Some(c) => go("erode_up", &[("state", c)], ("out_state", &a), g),
            }
            for _ in 0..n {
                go("erode_step", &[("state", &a)], ("out_state", &b), g);
                std::mem::swap(&mut a, &mut b);
            }
            let gl = groups(low);
            go("erode_diff", &[("state", &a)], ("out_low", &la), gl);
            go("blur_x", &[("low", &la)], ("out_low", &lb), gl);
            go("blur_y", &[("low", &lb)], ("out_low", &la), gl);
            go("erode_bind", &[("state", &a), ("low", &la)], ("out_state", &b), g);
            self.gpu.queue.submit([enc.finish()]);
            cur = Some(b);
        }
        self.res.tex.insert("state".into(), cur.expect("drei Stufen"));
    }

    /// Vergisst die Mittelung (Kamera- oder Moduswechsel).
    pub fn restart(&mut self) {
        self.prev = None;
        self.frame = 0;
    }

    /// Ein Bild, eingereicht, nicht abgewartet.
    pub fn frame(&mut self, cam: &Camera, time: f32) {
        self.draw(cam, time, false);
    }

    /// Ein Bild einer Kamerafahrt: Zeitfilter mit Reprojektion.
    pub fn moving(&mut self, cam: &Camera, time: f32) {
        self.temporal = true;
        self.draw(cam, time, false);
        self.temporal = false;
    }

    /// Eine Probe je Pixel der Referenz, gemittelt mit den vorigen.
    pub fn reference(&mut self, cam: &Camera) {
        self.draw(cam, 0.0, true);
    }

    fn draw(&mut self, cam: &Camera, time: f32, reference: bool) {
        let aspect = self.size[0] as f32 / self.size[1] as f32;
        let th = (cam.fov_y * 0.5).tan();
        let vp = cam.view_proj(aspect);
        let (prev_vp, prev_pos) = self.prev.unwrap_or((vp, cam.pos()));
        let u = FrameU {
            cam: cam.world_from_camera,
            view_proj: vp,
            prev_view_proj: prev_vp,
            pos: cam.pos().into(),
            time,
            tan_half: [th * aspect, th],
            size: [self.size[0] as f32, self.size[1] as f32],
            jitter: halton(self.frame),
            pixel: 2.0 * th / self.size[1] as f32,
            index: self.frame,
            prev_pos: prev_pos.into(),
            history: if self.prev.is_some() { 1.0 } else { 0.0 },
        };
        self.upload_static();
        self.gpu.queue.write_buffer(&self.res.buf["F"], 0, bytemuck::bytes_of(&u));
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        let g = groups(self.size);
        if !reference {
            self.run(&mut enc, "primary", &[], g);
        }
        if self.params.get("debug") > 0.0 {
            self.run(&mut enc, "debug_view", &[], g);
        } else {
            if reference {
                self.run(&mut enc, "reference", &[], g);
            } else {
                self.run(&mut enc, "canopy_view", &[], g);
                self.run(&mut enc, "shade", &[], g);
            }
            self.run(&mut enc, if self.temporal { "taa" } else { "accumulate" }, &[], g);
            let next = self.res.tex.remove("next").expect("next");
            let old = self.res.tex.insert("acc".into(), next).expect("acc");
            self.res.tex.insert("next".into(), old);
            self.run(&mut enc, "present", &[], g);
        }
        if let Some(t) = &self.timer {
            t.finish(&mut enc);
        }
        self.gpu.queue.submit([enc.finish()]);
        self.prev = Some((vp, cam.pos()));
        self.frame += 1;
    }

    /// Trefferentfernung je Pixel: hierarchischer Tracer oder sture Gegenprobe.
    pub fn hits(&mut self, cam: &Camera, brute: bool) -> Vec<f32> {
        self.restart();
        self.frame(cam, 0.0);
        if brute {
            let mut enc = self.gpu.device.create_command_encoder(&Default::default());
            self.run(&mut enc, "brute", &[], groups(self.size));
            self.gpu.queue.submit([enc.finish()]);
        }
        let raw: Vec<f32> = bytemuck::pod_collect_to_vec(&self.gpu.read(&self.res.tex["ghit"]));
        raw.as_chunks::<4>().0.iter().map(|p| p[0]).collect()
    }

    /// sRGB-Bild (RGBA8) des letzten Bilds.
    pub fn image(&self) -> Vec<u8> {
        self.gpu.read(&self.res.tex["ldr"])
    }

    /// Gemittelte lineare Strahldichte (RGB) des laufenden Bilds.
    pub fn radiance(&self) -> Vec<[f32; 3]> {
        let raw: Vec<f32> = bytemuck::pod_collect_to_vec(&self.gpu.read(&self.res.tex["acc"]));
        raw.as_chunks::<4>().0.iter().map(|p| [0, 1, 2].map(|k| p[k] / p[3].max(1e-6))).collect()
    }

    /// Entfernung je Pixel des letzten Bilds (Laub, Wasser und Boden gemischt).
    pub fn distance(&self) -> Vec<f32> {
        let raw: Vec<u16> = bytemuck::pod_collect_to_vec(&self.gpu.read(&self.res.tex["hdr"]));
        raw.as_chunks::<4>().0.iter().map(|p| half_to_f32(p[3])).collect()
    }

    /// Schicht je Pixel des letzten Bilds (`BED`, `WATER`, `ROCK`, `LEAF`).
    pub fn layers(&self) -> Vec<u8> {
        let raw: Vec<f32> = bytemuck::pod_collect_to_vec(&self.gpu.read(&self.res.tex["ghit"]));
        raw.as_chunks::<4>().0.iter().map(|p| p[1] as u8).collect()
    }

    /// Iterationen je Primärstrahl des letzten Bilds.
    pub fn iterations(&self) -> Vec<f32> {
        let raw: Vec<f32> = bytemuck::pod_collect_to_vec(&self.gpu.read(&self.res.tex["ghit"]));
        raw.as_chunks::<4>().0.iter().map(|p| p[2]).collect()
    }
}

fn half_to_f32(h: u16) -> f32 {
    let (e, m) = ((h >> 10) & 31, (h & 1023) as f32);
    match e {
        0 => m * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + m / 1024.0) * 2f32.powi(e as i32 - 15),
    }
}

/// Halton (2, 3) um die Pixelmitte; Bild 0 liegt genau darauf.
fn halton(k: u32) -> [f32; 2] {
    if k == 0 {
        return [0.0; 2];
    }
    let radical = |base: u32| {
        let (mut i, mut f, mut r) = (k % 1024, 1.0, 0.0);
        while i > 0 {
            f /= base as f32;
            r += f * (i % base) as f32;
            i /= base;
        }
        r - 0.5
    };
    [radical(2), radical(3)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Alle Shader ohne GPU durch naga: Syntax, Typen, Stellwerte.
    #[test]
    fn shaders_validate() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/columns");
        let lib = ShaderLib::new(dir, PARAMS.iter().map(|p| p.0));
        for file in SHADERS {
            let c = lib.load(file).and_then(|s| s.check()).unwrap_or_else(|e| panic!("{file}: {e:#}"));
            assert!(!c.entries.is_empty(), "{file} ohne Einstiegspunkt");
        }
    }

    #[test]
    fn look_at_and_view_proj_agree() {
        let cam = Camera::look_at(Vec3::new(3.0, 8.0, 9.0), Vec3::new(1.0, 2.0, -4.0), 0.96);
        let c = cam.view_proj(1.6) * Vec4::new(1.0, 2.0, -4.0, 1.0);
        assert!((c.x / c.w).abs() < 1e-5 && (c.y / c.w).abs() < 1e-5 && c.w > 0.0);
        // Rechts bleibt rechts, oben bleibt oben.
        let right = cam.world_from_camera.x_axis.truncate();
        let q = cam.view_proj(1.6) * (Vec3::new(1.0, 2.0, -4.0) + right).extend(1.0);
        assert!(q.x / q.w > 0.0);
    }

    #[test]
    fn half_floats() {
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0x4900), 10.0);
        assert_eq!(half_to_f32(0), 0.0);
    }
}
