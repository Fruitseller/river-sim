//! Render-Ziele eines Bilds und die Flächen-Klassen des G-Buffers. Formate
//! und Packung stehen NUR hier und in `shaders/common/gbuffer_write.wgsl` bzw.
//! `gbuffer_read.wgsl`; alle Module benutzen diese beiden Helfer.

use crate::memory::Tracked;
use std::fmt::Write;

use crate::frame::Layouts;

pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Reverse-Z: nah 1, fern 0.
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Albedo (linear geschrieben, sRGB gespeichert), A = Rauheit.
pub const ALBEDO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// Weltnormale, oktaedrisch.
pub const NORMAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// Klasse (Bits 28–31) · Flags (24–27) · Instanz (0–23).
pub const ID_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;
/// Bildkoordinate jetzt − im Vorbild (uv, ohne Jitter).
pub const MOTION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

/// Flächen-Klassen: Index = ID, in WGSL `CLASS_<NAME>` (virtuelle Datei
/// `generated/classes.wgsl`). Neue Klassen hinten anhängen (höchstens 16).
pub const CLASSES: &[(&str, &str)] = &[
    ("none", "nichts getroffen (Himmel)"),
    ("terrain", "Gelände"),
    ("rock", "Fels-Geometrie"),
    ("bed", "Flussbett und Ufer"),
    ("vegetation", "Vegetation"),
    ("water", "Wasser-Geometrie im G-Buffer"),
];

/// ID einer Klasse, z. B. für Override-Konstanten.
pub fn class_id(name: &str) -> u32 {
    CLASSES.iter().position(|c| c.0 == name).unwrap_or_else(|| panic!("Klasse `{name}` unbekannt")) as u32
}

/// Inhalt von `generated/classes.wgsl`.
pub fn classes_wgsl() -> String {
    assert!(CLASSES.len() <= 16, "Klasse hat 4 Bit");
    let mut s = String::from("// generiert aus renderer/src/targets.rs, nicht editieren\n");
    for (k, (name, doc)) in CLASSES.iter().enumerate() {
        let _ = writeln!(s, "const CLASS_{}: u32 = {k}u; // {doc}", name.to_uppercase());
    }
    s
}

/// Farbziele der Stufe `geometry`, Reihenfolge = `@location`.
pub fn gbuffer_targets() -> [Option<wgpu::ColorTargetState>; 4] {
    [ALBEDO_FORMAT, NORMAL_FORMAT, ID_FORMAT, MOTION_FORMAT].map(|f| Some(f.into()))
}

/// Alle Ziele in interner Auflösung (`size`), nur `post` in Ausgabegröße
/// (`output`). `scene_color`/`scene_depth` sind die Kopien nach `light`, die
/// `forward` lesen darf, während es HDR und Tiefe schreibt.
pub struct Targets {
    /// Interne Auflösung (`render_scale`): G-Buffer, Tiefe, HDR.
    pub size: [u32; 2],
    /// Ausgabegröße: `post` und das Ausgabeziel.
    pub output: [u32; 2],
    pub albedo: wgpu::TextureView,
    pub normal: wgpu::TextureView,
    pub id: wgpu::TextureView,
    pub motion: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    /// A = zeitliche Verlässlichkeit fürs TAA: 1 ruhig (Vorgabe), 0 reaktiv.
    pub hdr: wgpu::TextureView,
    /// HDR nach TAA, Tiefenschärfe und Bloom, Ausgabegröße (`passes/compose`).
    pub post: wgpu::TextureView,
    pub scene_color: wgpu::TextureView,
    pub scene_depth: wgpu::TextureView,
    /// Gruppe 2 für `light` und `air`: Tiefe + `scene_color` (HDR ist Ziel).
    pub read_opaque: wgpu::BindGroup,
    /// Gruppe 2 für `forward`: `scene_depth` + `scene_color` (Tiefe und HDR sind Ziel).
    pub read_scene: wgpu::BindGroup,
    /// Gruppe 2 für `post` vor `compose`: Tiefe + HDR, interne Auflösung.
    pub read_hdr: wgpu::BindGroup,
    /// Gruppe 2 fürs Tonemapping: `image_color` = `post` in AUSGABEGRÖSSE, der
    /// Rest (Tiefe, G-Buffer) weiter in interner Auflösung.
    pub read_post: wgpu::BindGroup,
}

impl Targets {
    pub fn new(device: &wgpu::Device, layouts: &Layouts, size: [u32; 2], output: [u32; 2]) -> Targets {
        use wgpu::TextureUsages as U;
        let sized = |label, format, extra: U, size: [u32; 2]| {
            device
                .texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: U::TEXTURE_BINDING | extra,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let target = |label, format, extra: U| sized(label, format, extra, size);
        let albedo = target("gb_albedo", ALBEDO_FORMAT, U::RENDER_ATTACHMENT);
        let normal = target("gb_normal", NORMAL_FORMAT, U::RENDER_ATTACHMENT);
        let id = target("gb_id", ID_FORMAT, U::RENDER_ATTACHMENT);
        let motion = target("gb_motion", MOTION_FORMAT, U::RENDER_ATTACHMENT);
        let depth = target("depth", DEPTH_FORMAT, U::RENDER_ATTACHMENT | U::COPY_SRC);
        let hdr = target("hdr", HDR_FORMAT, U::RENDER_ATTACHMENT | U::COPY_SRC);
        let post = sized("post", HDR_FORMAT, U::STORAGE_BINDING, output);
        let scene_color = target("scene_color", HDR_FORMAT, U::COPY_DST);
        let scene_depth = target("scene_depth", DEPTH_FORMAT, U::COPY_DST);
        let read = |label, depth: &wgpu::TextureView, color: &wgpu::TextureView| {
            let views = [&albedo, &normal, &id, &motion, depth, color];
            let entries: Vec<_> = views
                .iter()
                .enumerate()
                .map(|(k, v)| wgpu::BindGroupEntry {
                    binding: k as u32,
                    resource: wgpu::BindingResource::TextureView(v),
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &layouts.image,
                entries: &entries,
            })
        };
        let read_opaque = read("read_opaque", &depth, &scene_color);
        let read_scene = read("read_scene", &scene_depth, &scene_color);
        let read_hdr = read("read_hdr", &depth, &hdr);
        let read_post = read("read_post", &depth, &post);
        Targets {
            size,
            output,
            albedo,
            normal,
            id,
            motion,
            depth,
            hdr,
            post,
            scene_color,
            scene_depth,
            read_opaque,
            read_scene,
            read_hdr,
            read_post,
        }
    }

    /// HDR → `scene_color`.
    pub fn copy_color(&self, encoder: &mut wgpu::CommandEncoder) {
        copy(encoder, &self.hdr, &self.scene_color);
    }

    /// Tiefe → `scene_depth`.
    pub fn copy_depth(&self, encoder: &mut wgpu::CommandEncoder) {
        copy(encoder, &self.depth, &self.scene_depth);
    }
}

fn copy(encoder: &mut wgpu::CommandEncoder, from: &wgpu::TextureView, to: &wgpu::TextureView) {
    let (from, to) = (from.texture(), to.texture());
    encoder.copy_texture_to_texture(from.as_image_copy(), to.as_image_copy(), from.size());
}
