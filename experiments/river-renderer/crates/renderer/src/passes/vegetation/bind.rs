//! Kurzschrift für gemischte Bind-Groups (Gruppe 3) aus Texturen und Puffern.

use crate::fields::Field;
use crate::frame::{ALL, storage_entry};
use crate::memory::Tracked;

#[derive(Clone, Copy)]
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
    let layout =
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries: &layout });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: &layout,
        entries: &entries(slots),
    });
    (layout, group)
}

/// Was eine Gruppe bindet, zum Mitnehmen.
#[derive(Clone)]
pub enum Kept {
    View(wgpu::TextureView),
    Buffer(wgpu::Buffer),
}

/// Eine Gruppe, die sich später mit einzelnen anderen Bindungen noch einmal bauen lässt.
pub struct Recipe {
    layout: wgpu::BindGroupLayout,
    kept: Vec<(u32, Kept)>,
}

impl Recipe {
    pub fn new(layout: wgpu::BindGroupLayout, slots: &[(u32, Slot)]) -> Recipe {
        let keep = |(k, s): &(u32, Slot)| {
            let kept = match s {
                Slot::Field(f) => Kept::View(f.view.clone()),
                Slot::Out(v) => Kept::View((*v).clone()),
                Slot::Uniform(b) | Slot::Read(b) | Slot::Write(b) => Kept::Buffer((*b).clone()),
            };
            (*k, kept)
        };
        Recipe { layout, kept: slots.iter().map(keep).collect() }
    }

    /// Mit `other` an den dort genannten Bindungen; Bindungen, die es hier nicht gibt, zählen nicht.
    pub fn with(&self, device: &wgpu::Device, other: &[(u32, Kept)]) -> wgpu::BindGroup {
        let entry = |(k, kept): &'_ (u32, Kept)| {
            let kept = other.iter().find(|(o, _)| o == k).map_or(kept, |(_, o)| o).clone();
            (*k, kept)
        };
        let kept: Vec<_> = self.kept.iter().map(entry).collect();
        let entries: Vec<_> = kept
            .iter()
            .map(|(binding, k)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: match k {
                    Kept::View(v) => wgpu::BindingResource::TextureView(v),
                    Kept::Buffer(b) => b.as_entire_binding(),
                },
            })
            .collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("veg legacy"),
            layout: &self.layout,
            entries: &entries,
        })
    }
}

fn entries<'a>(slots: &'a [(u32, Slot)]) -> Vec<wgpu::BindGroupEntry<'a>> {
    let entry = |(k, s): &'a (u32, Slot)| match s {
        Slot::Field(f) => f.entry(*k),
        Slot::Out(v) => wgpu::BindGroupEntry { binding: *k, resource: wgpu::BindingResource::TextureView(v) },
        Slot::Uniform(b) | Slot::Read(b) | Slot::Write(b) => {
            wgpu::BindGroupEntry { binding: *k, resource: b.as_entire_binding() }
        }
    };
    slots.iter().map(entry).collect()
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
    device.texture(&world_texture_desc(label, size, mips, format, usage))
}

pub fn world_texture_desc(
    label: &str,
    size: u32,
    mips: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureDescriptor<'_> {
    wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    }
}
