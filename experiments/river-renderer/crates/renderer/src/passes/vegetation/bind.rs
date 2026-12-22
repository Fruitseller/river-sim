//! Kurzschrift für gemischte Bind-Groups (Gruppe 3) aus Texturen und Puffern.

use crate::fields::Field;
use crate::frame::{ALL, storage_entry};
use crate::memory::Tracked;

pub enum Slot<'a> {
    Field(&'a Field),
    /// Schreibbare Speicher-Textur.
    Out(&'a wgpu::TextureView),
    Uniform(&'a wgpu::Buffer),
    Read(&'a wgpu::Buffer),
    Write(&'a wgpu::Buffer),
}

/// Layout und Gruppe, Bindungen laut `slots`.
pub fn group(device: &wgpu::Device, label: &str, slots: &[(u32, Slot)]) -> (wgpu::BindGroupLayout, wgpu::BindGroup) {
    let buffer = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    };
    let layout: Vec<_> = slots
        .iter()
        .map(|(k, s)| match s {
            Slot::Field(f) => f.layout_entry(*k),
            Slot::Out(v) => storage_entry(*k, v.texture().format()),
            Slot::Uniform(_) => buffer(*k, ALL, wgpu::BufferBindingType::Uniform),
            Slot::Read(_) => buffer(*k, ALL, wgpu::BufferBindingType::Storage { read_only: true }),
            Slot::Write(_) => {
                buffer(*k, wgpu::ShaderStages::COMPUTE, wgpu::BufferBindingType::Storage { read_only: false })
            }
        })
        .collect();
    let entries: Vec<_> = slots
        .iter()
        .map(|(k, s)| match s {
            Slot::Field(f) => f.entry(*k),
            Slot::Out(v) => wgpu::BindGroupEntry { binding: *k, resource: wgpu::BindingResource::TextureView(v) },
            Slot::Uniform(b) | Slot::Read(b) | Slot::Write(b) => {
                wgpu::BindGroupEntry { binding: *k, resource: b.as_entire_binding() }
            }
        })
        .collect();
    let layout =
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries: &layout });
    let group =
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout: &layout, entries: &entries });
    (layout, group)
}

/// Welt-Textur (Quadrat) in ihrer Abdeckung.
pub fn world_texture(
    device: &wgpu::Device,
    label: &str,
    size: u32,
    mips: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}
