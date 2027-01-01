//! Speicher-Aufstellung: jede GPU-Textur und jeder Puffer mit Label, Format und Größe,
//! summiert je Subsystem, dazu der Programmspeicher grob nach Herkunft.
//!
//! wgpu zählt seine Objekte nicht nach außen auf. Alle Texturen und Puffer entstehen
//! deshalb über [`Tracked`]; ein Test prüft, dass niemand daran vorbeigeht. Das
//! Subsystem ist die Quelldatei des Aufrufers.
//!
//! Unter Metal hält das Register schwache Verweise auf die echten Objekte: Es kennt ihre
//! wirkliche Größe und merkt, wann sie frei sind, auch wenn nur noch eine Ansicht oder
//! Bind-Group sie hielt. Unter Vulkan und DirectX 12 zählt der Allokator von wgpu, was unter
//! einem Label noch lebt; die Größen sind dort gerechnet.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::panic::Location;
use std::sync::Mutex;

use crate::pool;
use wgpu::util::{BufferInitDescriptor, DeviceExt, TextureDataOrder};

struct Entry {
    owner: &'static str,
    label: String,
    what: String,
    bytes: u64,
    #[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "dort weiß es der Allokator"))]
    alive: live::Handle,
}

static ENTRIES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
static CPU: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());

/// Programmspeicher, den `name` dauerhaft hält (ersetzt die vorige Angabe).
pub fn cpu(name: &'static str, bytes: usize) {
    CPU.lock().unwrap().insert(name, bytes as u64);
}

/// Texturen und Puffer anlegen, sodass die Aufstellung sie kennt.
pub trait Tracked {
    /// Ohne Anfangsinhalt. Beim Bau eines Renderers darf er vom vorigen stammen
    /// ([`crate::pool`]): Wer liest, muss vorher selbst geschrieben haben.
    fn texture(&self, desc: &wgpu::TextureDescriptor) -> wgpu::Texture;
    /// Sicher null und nie geteilt.
    fn texture_own(&self, desc: &wgpu::TextureDescriptor) -> wgpu::Texture;
    /// Unveränderliche Daten des Programms, von allen Renderern geteilt.
    fn texture_shared(&self, queue: &wgpu::Queue, desc: &wgpu::TextureDescriptor, data: &'static [u8])
    -> wgpu::Texture;
    fn buffer_shared(&self, label: &str, usage: wgpu::BufferUsages, data: &'static [u8]) -> wgpu::Buffer;
    /// `data` Schicht für Schicht, darin Mip für Mip.
    fn texture_with(&self, queue: &wgpu::Queue, desc: &wgpu::TextureDescriptor, data: &[u8]) -> wgpu::Texture;
    fn buffer(&self, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer;
    /// Den füllt jedes Bild, bevor es ihn liest: Renderer, die einander ablösen, teilen ihn ([`crate::pool`]).
    fn buffer_refilled(&self, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer;
    fn buffer_with(&self, desc: &BufferInitDescriptor) -> wgpu::Buffer;
}

impl Tracked for wgpu::Device {
    #[track_caller]
    fn texture(&self, desc: &wgpu::TextureDescriptor) -> wgpu::Texture {
        let from = Location::caller();
        pool::texture(desc, None, || note_texture(self, self.create_texture(desc), desc.label, from))
    }

    #[track_caller]
    fn texture_own(&self, desc: &wgpu::TextureDescriptor) -> wgpu::Texture {
        note_texture(self, self.create_texture(desc), desc.label, Location::caller())
    }

    #[track_caller]
    fn texture_shared(
        &self,
        queue: &wgpu::Queue,
        desc: &wgpu::TextureDescriptor,
        data: &'static [u8],
    ) -> wgpu::Texture {
        let from = Location::caller();
        let make = || self.create_texture_with_data(queue, desc, TextureDataOrder::LayerMajor, data);
        pool::texture(desc, Some(data), || note_texture(self, make(), desc.label, from))
    }

    #[track_caller]
    fn buffer_shared(&self, label: &str, usage: wgpu::BufferUsages, data: &'static [u8]) -> wgpu::Buffer {
        let from = Location::caller();
        let desc = BufferInitDescriptor { label: Some(label), contents: data, usage };
        pool::buffer(label, usage, data.len() as u64, Some(data), || {
            note_buffer(self, self.create_buffer_init(&desc), desc.label, from)
        })
    }

    #[track_caller]
    fn texture_with(&self, queue: &wgpu::Queue, desc: &wgpu::TextureDescriptor, data: &[u8]) -> wgpu::Texture {
        note_texture(self, upload(self, queue, desc, data), desc.label, Location::caller())
    }

    #[track_caller]
    fn buffer(&self, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let desc = wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false };
        note_buffer(self, self.create_buffer(&desc), desc.label, Location::caller())
    }

    #[track_caller]
    fn buffer_refilled(&self, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let from = Location::caller();
        let desc = wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false };
        pool::buffer(label, usage, size, None, || note_buffer(self, self.create_buffer(&desc), desc.label, from))
    }

    #[track_caller]
    fn buffer_with(&self, desc: &BufferInitDescriptor) -> wgpu::Buffer {
        note_buffer(self, self.create_buffer_init(desc), desc.label, Location::caller())
    }
}

/// Ab dieser Größe geht ein Upload über einen eigenen Puffer.
const LARGE: usize = 1 << 20;

/// Textur anlegen und füllen, ohne den Faden aufzuhalten, der zeichnet. `Queue::write_texture`
/// kopiert die Daten unter der Sperre, die auch jedes `write_buffer` und `submit` eines Bilds
/// braucht; bei den 134 MB des Wasserspiegels wartete ein Bild des Spiels so lange mit. Hier
/// kopiert die CPU in einen eigenen Puffer, gesperrt ist nur das Einreichen.
fn upload(device: &wgpu::Device, queue: &wgpu::Queue, desc: &wgpu::TextureDescriptor, data: &[u8]) -> wgpu::Texture {
    if data.len() < LARGE || desc.dimension != wgpu::TextureDimension::D2 {
        return device.create_texture_with_data(queue, desc, TextureDataOrder::LayerMajor, data);
    }
    let texture =
        device.create_texture(&wgpu::TextureDescriptor { usage: desc.usage | wgpu::TextureUsages::COPY_DST, ..*desc });
    let block = desc.format.block_copy_size(None).expect("Farbformat");
    let (bw, bh) = desc.format.block_dimensions();
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("upload") });
    let mut rest = data;
    for layer in 0..desc.size.depth_or_array_layers {
        for mip in 0..desc.mip_level_count {
            // Kopiert werden ganze Blöcke, auch wo die Stufe kleiner ist als einer.
            let [width, height] = [(desc.size.width, bw), (desc.size.height, bh)]
                .map(|(size, block)| (size >> mip).max(1).next_multiple_of(block));
            let (row, rows) = ((width / bw * block) as usize, height / bh);
            let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
            let (level, after) = rest.split_at(row * rows as usize);
            rest = after;
            // Lebt nur bis zum Ende dieser Kopie, darum nicht in der Aufstellung.
            let staging = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("upload"),
                size: (padded * rows as usize) as u64,
                usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            });
            {
                let mut to = staging.get_mapped_range_mut(..).expect("beim Anlegen gemappt");
                for (k, from) in level.chunks_exact(row).enumerate() {
                    to.slice(k * padded..k * padded + row).copy_from_slice(from);
                }
            }
            staging.unmap();
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded as u32),
                        rows_per_image: None,
                    },
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: mip,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            );
        }
    }
    queue.submit([encoder.finish()]);
    texture
}

fn note_texture(
    device: &wgpu::Device,
    t: wgpu::Texture,
    label: wgpu::Label,
    from: &Location<'static>,
) -> wgpu::Texture {
    let depth = if t.depth_or_array_layers() > 1 { format!("×{}", t.depth_or_array_layers()) } else { String::new() };
    let mips = if t.mip_level_count() > 1 { format!(", {} Mips", t.mip_level_count()) } else { String::new() };
    let what = format!("{:?} {}×{}{depth}{mips}", t.format(), t.width(), t.height());
    let (alive, real) = live::texture(&t);
    note(device, label, what, real.unwrap_or_else(|| texture_bytes(&t)), alive, from);
    t
}

fn note_buffer(device: &wgpu::Device, b: wgpu::Buffer, label: wgpu::Label, from: &Location<'static>) -> wgpu::Buffer {
    let (alive, real) = live::buffer(&b);
    note(device, label, "Puffer".into(), real.unwrap_or(b.size()), alive, from);
    b
}

fn note(
    device: &wgpu::Device,
    label: wgpu::Label,
    what: String,
    bytes: u64,
    alive: live::Handle,
    from: &Location<'static>,
) {
    let file = from.file();
    let owner = file.rsplit_once("src/").map_or(file, |f| f.1).trim_end_matches(".rs").trim_end_matches("/mod");
    let mut entries = ENTRIES.lock().unwrap();
    // Jeder Weltstand legt Texturen und Puffer neu an: Das Register darf nicht wachsen.
    if entries.len().is_multiple_of(1024) {
        live::prune(device, &mut entries);
    }
    entries.push(Entry { owner, label: label.unwrap_or("ohne Namen").into(), what, bytes, alive });
}

/// Rechnerische Größe über alle Mips, Schichten und Tiefen.
pub(crate) fn texture_bytes(t: &wgpu::Texture) -> u64 {
    let texel = t.format().block_copy_size(None).unwrap_or(4) as u64;
    let volume = t.dimension() == wgpu::TextureDimension::D3;
    (0..t.mip_level_count())
        .map(|m| {
            let at = |v: u32| (v >> m).max(1) as u64;
            let depth = if volume { at(t.depth_or_array_layers()) } else { t.depth_or_array_layers() as u64 };
            at(t.width()) * at(t.height()) * depth * texel
        })
        .sum()
}

/// Belegter GPU-Speicher laut Treiber (Metal) oder Allokator (Vulkan, DirectX 12), samt Verschnitt.
pub fn driver_bytes(device: &wgpu::Device) -> Option<u64> {
    live::allocated(device)
}

/// Gibt Seiten zurück, die der Allokator nach einem Bau leer behält. macOS hält sie sonst
/// auf Vorrat, bei den vielen kurzlebigen Stücken des Gerinnes rund 2 GB.
pub fn release_free_pages() {
    live::release();
}

/// Die ganze Aufstellung als Text.
pub fn report(device: &wgpu::Device) -> String {
    let mib = |b: u64| b as f64 / (1 << 20) as f64;
    let mut entries = ENTRIES.lock().unwrap();
    live::prune(device, &mut entries);
    /// (Label, Form) → (Anzahl, Bytes).
    type Items<'a> = BTreeMap<(&'a str, &'a str), (u32, u64)>;
    let mut owners: BTreeMap<&str, Items> = BTreeMap::new();
    for e in entries.iter() {
        let sum = owners.entry(e.owner).or_default().entry((&e.label, &e.what)).or_default();
        *sum = (sum.0 + 1, sum.1 + e.bytes);
    }
    let mut owners: Vec<_> =
        owners.into_iter().map(|(o, items)| (o, items.values().map(|v| v.1).sum(), items)).collect();
    owners.sort_by_key(|o: &(_, u64, _)| std::cmp::Reverse(o.1));
    let total: u64 = owners.iter().map(|o| o.1).sum();

    let mut s = String::from("SPEICHER (MiB)\n");
    let mut line = |indent: &str, bytes: u64, text: &str| {
        let _ = writeln!(s, "{indent}{:>9.1}  {text}", mib(bytes));
    };
    let process = live::process();
    if let Some(p) = &process {
        line("", p.footprint, &format!("Prozess gesamt (Spitze {:.0})", mib(p.peak)));
    }
    line("", total, &format!("GPU: {} Texturen und Puffer", entries.len()));
    if let Some(driver) = live::allocated(device) {
        line("", driver, live::ALLOCATED);
    }
    for (owner, sum, items) in &owners {
        line("  ", *sum, owner);
        let mut items: Vec<_> = items.iter().collect();
        items.sort_by_key(|i| std::cmp::Reverse(i.1.1));
        let small: Vec<_> = items.extract_if(.., |i| i.1.1 < 1 << 20).collect();
        for ((label, what), (count, bytes)) in items {
            let times = if *count > 1 { format!("{count}× ") } else { String::new() };
            line("      ", *bytes, &format!("{times}{label}: {what}"));
        }
        if !small.is_empty() {
            let (count, bytes) = small.iter().fold((0, 0), |a, i| (a.0 + i.1.0, a.1 + i.1.1));
            line("      ", bytes, &format!("{count} kleine unter 1 MiB"));
        }
    }
    let cpu = CPU.lock().unwrap();
    let named: u64 = cpu.values().sum();
    match &process {
        Some(p) => {
            line("", p.malloc_used, "Programmspeicher im System-Allokator (Rust, Swift, Treiber)");
            line("", p.malloc_held.saturating_sub(p.malloc_used), "davon leer zurückgehalten");
        }
        None => line("", named, "Programmspeicher mit bekannter Herkunft"),
    }
    let mut cpu: Vec<_> = cpu.iter().collect();
    cpu.sort_by_key(|c| std::cmp::Reverse(*c.1));
    for (name, bytes) in cpu {
        line("  ", *bytes, name);
    }
    if let Some(p) = &process {
        // Unter Metal ist alles bis hier bekannt; der Rest ist, was der Treiber neben den
        // Texturen hält. Die benannten Posten liegen selbst im System-Allokator.
        let known = live::allocated(device).unwrap_or(total) + p.malloc_held;
        line("", p.footprint.saturating_sub(known), "ungeklärt");
    }
    s
}

struct Process {
    footprint: u64,
    peak: u64,
    malloc_used: u64,
    malloc_held: u64,
}

#[cfg(target_os = "macos")]
mod live {
    use objc2::rc::Weak;
    use objc2::runtime::ProtocolObject;
    use objc2_metal::{MTLBuffer, MTLDevice, MTLResource, MTLTexture};
    use wgpu::hal::api::Metal;

    pub enum Handle {
        Texture(Weak<ProtocolObject<dyn MTLTexture>>),
        Buffer(Weak<ProtocolObject<dyn MTLBuffer>>),
        Unknown,
    }

    // SAFETY: Metal-Objekte sind threadsicher; hier werden sie nur auf Leben geprüft.
    unsafe impl Send for Handle {}

    pub const ALLOCATED: &str = "GPU laut Treiber (samt Fensterbildern und Zwischenpuffern von wgpu)";

    /// Streicht, was frei ist.
    pub fn prune(_: &wgpu::Device, entries: &mut Vec<super::Entry>) {
        entries.retain(|e| e.alive.is_alive());
    }

    impl Handle {
        fn is_alive(&self) -> bool {
            match self {
                Handle::Texture(t) => t.load().is_some(),
                Handle::Buffer(b) => b.load().is_some(),
                Handle::Unknown => true,
            }
        }
    }

    pub fn texture(t: &wgpu::Texture) -> (Handle, Option<u64>) {
        // SAFETY: nur gelesen, der Griff lebt so lange wie `t`.
        match unsafe { t.as_hal::<Metal>() } {
            Some(hal) => {
                let raw = hal.raw_handle();
                (Handle::Texture(Weak::new(raw)), Some(raw.allocatedSize() as u64))
            }
            None => (Handle::Unknown, None),
        }
    }

    pub fn buffer(b: &wgpu::Buffer) -> (Handle, Option<u64>) {
        // SAFETY: wie bei `texture`.
        match unsafe { b.as_hal::<Metal>() } {
            Some(hal) => {
                let raw = hal.raw_handle();
                (Handle::Buffer(Weak::new(raw)), Some(raw.allocatedSize() as u64))
            }
            None => (Handle::Unknown, None),
        }
    }

    pub fn allocated(device: &wgpu::Device) -> Option<u64> {
        // SAFETY: nur gelesen.
        unsafe { device.as_hal::<Metal>() }.map(|d| d.raw_device().currentAllocatedSize() as u64)
    }

    pub fn release() {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut libc::malloc_zone_t, goal: usize) -> usize;
        }
        // SAFETY: null = alle Zonen, 0 = so viel wie möglich; gibt nur leere Seiten zurück.
        unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
    }

    pub fn process() -> Option<super::Process> {
        // SAFETY: beide Aufrufe füllen genau die übergebene Struktur; null = alle Zonen.
        unsafe {
            let mut usage: libc::rusage_info_v4 = std::mem::zeroed();
            let at = (&raw mut usage).cast();
            if libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V4, at) != 0 {
                return None;
            }
            let mut heap: libc::malloc_statistics_t = std::mem::zeroed();
            libc::malloc_zone_statistics(std::ptr::null_mut(), &mut heap);
            Some(super::Process {
                footprint: usage.ri_phys_footprint,
                peak: usage.ri_lifetime_max_phys_footprint,
                malloc_used: heap.size_in_use as u64,
                malloc_held: heap.size_allocated as u64,
            })
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod live {
    use std::collections::HashMap;

    pub const ALLOCATED: &str = "GPU laut Allokator (samt Zwischenpuffern von wgpu und Verschnitt, ohne Fensterbilder)";

    pub struct Handle;

    /// Streicht, was frei ist: Der Allokator nennt je Label, wie viele noch leben. Frei werden die ältesten zuerst.
    pub fn prune(device: &wgpu::Device, entries: &mut Vec<super::Entry>) {
        let Some(report) = device.generate_allocator_report() else { return };
        let mut left = HashMap::<&str, usize>::new();
        report.allocations.iter().for_each(|a| *left.entry(&a.name).or_default() += 1);
        entries.reverse();
        entries.retain(|e| left.get_mut(&*e.label).filter(|n| **n > 0).map(|n| *n -= 1).is_some());
        entries.reverse();
    }

    pub fn texture(_: &wgpu::Texture) -> (Handle, Option<u64>) {
        (Handle, None)
    }

    pub fn buffer(_: &wgpu::Buffer) -> (Handle, Option<u64>) {
        (Handle, None)
    }

    pub fn allocated(device: &wgpu::Device) -> Option<u64> {
        device.generate_allocator_report().map(|r| r.total_reserved_bytes)
    }

    pub fn release() {}

    pub fn process() -> Option<super::Process> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// Wer Texturen oder Puffer direkt anlegt, fehlt in der Aufstellung. Wer Shader, Layouts oder
    /// Pipelines direkt anlegt, übersetzt sie bei jedem Weltstand neu.
    #[test]
    fn nobody_allocates_past_the_register() {
        let register = [".create_texture", ".create_buffer"];
        let programs = [
            ".create_shader_module",
            ".create_bind_group_layout",
            ".create_pipeline_layout",
            ".create_render_pipeline",
            ".create_compute_pipeline",
        ];
        let past = |dirs: &[&str], allowed: &[&str], calls: &[&str]| {
            let mut bad = Vec::new();
            for dir in dirs {
                walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join(dir), allowed, calls, &mut bad);
            }
            bad
        };
        let bad = past(&["src", "../game/src"], &["src/memory.rs"], &register);
        assert!(bad.is_empty(), "statt create_* bitte `memory::Tracked` (texture, buffer …): {bad:#?}");
        let bad = past(&["src"], &["src/programs.rs", "src/shader.rs", "src/memory.rs"], &programs);
        assert!(bad.is_empty(), "statt create_* bitte `programs::Reused` oder `ShaderLib::module`: {bad:#?}");
    }

    fn walk(dir: &Path, allowed: &[&str], calls: &[&str], bad: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                walk(&path, allowed, calls, bad);
            } else if path.extension().is_some_and(|x| x == "rs") && !allowed.iter().any(|a| path.ends_with(a)) {
                let text = std::fs::read_to_string(&path).unwrap();
                let lines = text.lines().enumerate().filter(|(_, l)| calls.iter().any(|c| l.contains(c)));
                bad.extend(lines.map(|(k, _)| format!("{}:{}", path.display(), k + 1)));
            }
        }
    }
}
