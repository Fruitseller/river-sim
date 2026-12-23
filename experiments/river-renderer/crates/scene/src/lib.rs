//! Szenen-Export laden und prüfen (Format `river-sim-scene`, s.
//! `docs/EXPORT_FORMAT.md`). Ohne GPU, damit `cargo test` überall läuft.
//!
//! `Scene::load` liest `manifest.json`, lädt JEDEN dort genannten Puffer und
//! prüft Größe, `dtype` und die Mesh-Indizes. Was hier durchkommt, darf der
//! Renderer ohne weitere Prüfung hochladen.

pub mod channel;
mod error;
pub mod floodplain;
mod manifest;
mod memory;
pub mod synth;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub use error::SceneError;
pub use manifest::{Camera, Light, Manifest, MeshDesc, World};
pub use memory::Memory;

static RESERVED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// So viele Kerne lassen die Rechnungen dieser Crate ab jetzt frei. Das Spiel baut neue
/// Stände, während es zeichnet; auf allen Kernen stockte dabei das Bild.
pub fn reserve_cores(count: usize) {
    RESERVED.store(count, std::sync::atomic::Ordering::Relaxed);
}

/// Stuft den eigenen Faden hinter das Bild zurück (macOS: QoS „default"), wenn nebenher
/// gezeichnet wird. Jeder Faden einer Rechnung ruft das selbst: Die Stufe vererbt sich nicht
/// verlässlich. „utility" ist zu tief: Das Gerinne schwankte damit zwischen 0,6 und 2,3 s,
/// so blieb es bei 0,6 s, ohne ein langsames Bild mehr (je zwei Läufe im Wechsel).
pub fn step_back() {
    #[cfg(target_os = "macos")]
    if RESERVED.load(std::sync::atomic::Ordering::Relaxed) > 0 {
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
        }
        const DEFAULT: u32 = 0x15;
        // SAFETY: betrifft nur den eigenen Faden; ein Fehler lässt ihn, wie er ist.
        unsafe { pthread_set_qos_class_self_np(DEFAULT, 0) };
    }
}

/// Fäden für eine parallele Rechnung.
pub(crate) fn threads() -> usize {
    let all = std::thread::available_parallelism().map_or(4, |n| n.get());
    all.saturating_sub(RESERVED.load(std::sync::atomic::Ordering::Relaxed)).max(1)
}

/// Die einzige Formatversion, die dieser Loader kennt.
pub const FORMAT: &str = "river-sim-scene";
pub const VERSION: u32 = 1;

/// Element-Typ eines Puffers, little-endian.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DType {
    F32,
    /// IEEE half, z. B. die Godot-Verfeinerung (`amplify_relief`).
    F16,
    U8,
    U16,
    I32,
    U32,
}

impl DType {
    pub fn parse(s: &str) -> Option<DType> {
        Some(match s {
            "f32" => DType::F32,
            "f16" => DType::F16,
            "u8" => DType::U8,
            "u16" => DType::U16,
            "i32" => DType::I32,
            "u32" => DType::U32,
            _ => return None,
        })
    }

    /// Name im Manifest, Umkehrung von `parse`.
    pub fn name(self) -> &'static str {
        match self {
            DType::F32 => "f32",
            DType::F16 => "f16",
            DType::U8 => "u8",
            DType::U16 => "u16",
            DType::I32 => "i32",
            DType::U32 => "u32",
        }
    }

    pub fn size(self) -> usize {
        match self {
            DType::U8 => 1,
            DType::U16 | DType::F16 => 2,
            DType::F32 | DType::I32 | DType::U32 => 4,
        }
    }
}

/// Ein geladener Puffer: Rohbytes plus Form. Zugriff typisiert über
/// `f32s`/`u32s`/…, die kopieren (Ausrichtung der Rohbytes ist nicht
/// garantiert, und geladen wird einmal je Szene).
#[derive(Clone, Debug, PartialEq)]
pub struct Buffer {
    pub name: String,
    pub dtype: DType,
    /// Letzte Achse = Komponenten; bei 1-D-Puffern genau ein Eintrag.
    pub shape: Vec<usize>,
    pub bytes: Vec<u8>,
    pub source: String,
    pub desc: String,
}

impl Buffer {
    pub fn len(&self) -> usize {
        self.shape.iter().product()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Anzahl Elemente der ersten Achse (Vertices, Zeilen).
    pub fn rows(&self) -> usize {
        self.shape.first().copied().unwrap_or(0)
    }

    /// Komponenten je Element (letzte Achse bei ≥ 2 Achsen, sonst 1).
    pub fn components(&self) -> usize {
        if self.shape.len() >= 2 { *self.shape.last().unwrap() } else { 1 }
    }

    pub fn f32s(&self) -> Result<Vec<f32>, SceneError> {
        self.expect(DType::F32)?;
        Ok(bytemuck::pod_collect_to_vec(&self.bytes))
    }

    pub fn u8s(&self) -> Result<&[u8], SceneError> {
        self.expect(DType::U8)?;
        Ok(&self.bytes)
    }

    /// Ganzzahlige Puffer (u8/u16/i32/u32) als u32, z. B. für Indizes.
    pub fn indices(&self) -> Result<Vec<u32>, SceneError> {
        Ok(match self.dtype {
            DType::U8 => self.bytes.iter().map(|&b| b as u32).collect(),
            DType::U16 => bytemuck::pod_collect_to_vec::<u8, u16>(&self.bytes).into_iter().map(u32::from).collect(),
            DType::U32 => bytemuck::pod_collect_to_vec(&self.bytes),
            DType::I32 => {
                let v: Vec<i32> = bytemuck::pod_collect_to_vec(&self.bytes);
                let mut out = Vec::with_capacity(v.len());
                for x in v {
                    out.push(u32::try_from(x).map_err(|_| SceneError::Invalid {
                        what: self.name.clone(),
                        why: format!("negativer Index {x}"),
                    })?);
                }
                out
            }
            DType::F32 | DType::F16 => {
                return Err(SceneError::Invalid {
                    what: self.name.clone(),
                    why: format!("Indizes müssen ganzzahlig sein, gefunden {:?}", self.dtype),
                });
            }
        })
    }

    fn expect(&self, dtype: DType) -> Result<(), SceneError> {
        if self.dtype == dtype {
            Ok(())
        } else {
            Err(SceneError::Invalid {
                what: self.name.clone(),
                why: format!("erwartet dtype {dtype:?}, gefunden {:?}", self.dtype),
            })
        }
    }
}

/// Ein geprüfter Export: Manifest plus alle Puffer im Speicher.
#[derive(Debug)]
pub struct Scene {
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub buffers: BTreeMap<String, Buffer>,
}

impl Scene {
    /// Liest und prüft einen Export. Sein `filled` kann danach vom Puffer auf der Platte abweichen:
    /// Wasser, das der Boden nicht hält, ist abgelassen (`hold_water`). `save` schreibt den neuen Stand.
    pub fn load(dir: impl AsRef<Path>) -> Result<Scene, SceneError> {
        let dir = dir.as_ref().to_path_buf();
        let manifest = Manifest::read(&dir.join("manifest.json"))?;

        let mut buffers = Vec::new();
        for (name, desc) in &manifest.buffers {
            let dtype = DType::parse(&desc.dtype)
                .ok_or_else(|| SceneError::UnknownDtype { buffer: name.clone(), dtype: desc.dtype.clone() })?;
            let path = dir.join(&desc.file);
            let bytes = std::fs::read(&path).map_err(|e| SceneError::MissingFile {
                buffer: name.clone(),
                path: path.clone(),
                reason: e.to_string(),
            })?;
            buffers.push(Buffer {
                name: name.clone(),
                dtype,
                shape: desc.shape.clone(),
                bytes,
                source: desc.source.clone(),
                desc: desc.desc.clone(),
            });
        }
        Scene::checked(dir, manifest, buffers)?.hold_water()
    }

    /// Szene aus Puffern im Speicher statt aus einem Ordner, mit denselben Prüfungen
    /// wie `load`. `dir` und die Dateinamen im Manifest bleiben leer, Meshes gibt es
    /// keine. Kopiert keinen Puffer und rechnet nur den Seespiegel nach (`hold_water`). Was
    /// das kostet, wächst mit der Schrittweite der Sim (gemessen in crates/sim/README.md).
    pub fn from_parts(world: World, camera: Camera, light: Light, buffers: Vec<Buffer>) -> Result<Scene, SceneError> {
        let desc = |b: &Buffer| manifest::BufferDesc {
            file: String::new(),
            dtype: b.dtype.name().into(),
            shape: b.shape.clone(),
            source: b.source.clone(),
            desc: b.desc.clone(),
        };
        let manifest = Manifest {
            format: FORMAT.into(),
            version: VERSION,
            source: serde_json::json!({ "live": true }),
            world,
            camera,
            light,
            calibration: serde_json::Value::Null,
            buffers: buffers.iter().map(|b| (b.name.clone(), desc(b))).collect(),
            meshes: BTreeMap::new(),
        };
        Scene::checked(PathBuf::new(), manifest, buffers)?.hold_water()
    }

    /// Schreibt die Szene als Ordner, den `load` wieder liest.
    pub fn save(&self, dir: &Path) -> Result<(), SceneError> {
        let io = |e: std::io::Error| SceneError::Io { path: dir.into(), reason: e.to_string() };
        std::fs::create_dir_all(dir.join("buffers")).map_err(io)?;
        let mut manifest = self.manifest.clone();
        for (name, desc) in &mut manifest.buffers {
            desc.file = format!("buffers/{name}.bin");
            std::fs::write(dir.join(&desc.file), &self.buffer(name)?.bytes).map_err(io)?;
        }
        let text = serde_json::to_string_pretty(&manifest).expect("Manifest serialisierbar");
        std::fs::write(dir.join("manifest.json"), text).map_err(io)
    }

    /// Alle Prüfungen, gleich woher die Puffer kommen.
    fn checked(dir: PathBuf, manifest: Manifest, parts: Vec<Buffer>) -> Result<Scene, SceneError> {
        let mut buffers = BTreeMap::new();
        for b in parts {
            let expected = b.len() * b.dtype.size();
            if b.bytes.len() != expected {
                return Err(SceneError::SizeMismatch {
                    buffer: b.name,
                    shape: b.shape,
                    dtype: b.dtype.name().into(),
                    expected,
                    found: b.bytes.len(),
                });
            }
            if let Some(twice) = buffers.insert(b.name.clone(), b) {
                return Err(SceneError::Invalid { what: twice.name, why: "Puffer doppelt".into() });
            }
        }
        let scene = Scene { dir, manifest, buffers };
        scene.check_grid()?;
        for (name, mesh) in &scene.manifest.meshes {
            scene.check_mesh(name, mesh)?;
        }
        Ok(scene)
    }

    /// Bringt `filled` auf den Stand von `heights`: Die Sim misst ihren Seespiegel am Anfang eines
    /// Schritts, die Höhen sind sein Ende (`channel::held`). Beim Anlegen jeder Szene, damit alle
    /// Leser von `filled` dasselbe Wasser sehen. Was der Boden hält, bleibt Bit für Bit.
    ///
    /// `water` und `protect` malt die Sim aus dem alten Spiegel, sie bleiben, wie sie sind: Ihnen ist
    /// nicht anzusehen, ob eine Zelle zu einem See oder zu einem Fluss gehört. Wo sie einen See
    /// führten, den der Boden nicht hält, lässt die Synthese den Hang in diesem Stand glatt.
    fn hold_water(mut self) -> Result<Scene, SceneError> {
        let w = &self.manifest.world;
        let (n, scale, sea) = (w.n, w.height_scale, w.sea_level * w.height_scale);
        let Some(filled) = self.buffers.get("filled") else { return Ok(self) };
        let world = |b: &Buffer| Ok::<Vec<f32>, SceneError>(b.f32s()?.into_iter().map(|v| v * scale).collect());
        let (ground, old) = (world(self.buffer("heights")?)?, world(filled)?);
        let mut new = old.clone();
        channel::held(n, &ground, &mut new, sea);
        let bytes = &mut self.buffers.get_mut("filled").expect("eben gelesen").bytes;
        for ((cell, new), old) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(new).zip(old) {
            if new != old {
                *cell = (new / scale).to_le_bytes();
            }
        }
        Ok(self)
    }

    pub fn buffer(&self, name: &str) -> Result<&Buffer, SceneError> {
        self.buffers.get(name).ok_or_else(|| SceneError::MissingBuffer { context: "Szene".into(), buffer: name.into() })
    }

    /// Die Gitter-Puffer, die der Renderer als Felder hochlädt, müssen n×n
    /// Zellen mit der erwarteten Komponentenzahl haben (`heights` Pflicht).
    fn check_grid(&self) -> Result<(), SceneError> {
        let n = self.manifest.world.n;
        let expect =
            [("heights", DType::F32, 1, true), ("color", DType::U8, 4, false), ("filled", DType::F32, 1, false)];
        for (name, dtype, comps, required) in expect {
            let Some(b) = self.buffers.get(name) else {
                if required {
                    self.buffer(name)?;
                }
                continue;
            };
            let ok = b.dtype == dtype
                && b.shape.len() >= 2
                && b.shape[0] == n
                && b.shape[1] == n
                && b.len() == n * n * comps;
            if !ok {
                return Err(SceneError::Invalid {
                    what: name.into(),
                    why: format!(
                        "erwartet {dtype:?} der Form [{n}, {n}, {comps}], gefunden {:?} {:?}",
                        b.dtype, b.shape
                    ),
                });
            }
        }
        Ok(())
    }

    fn check_mesh(&self, name: &str, mesh: &MeshDesc) -> Result<(), SceneError> {
        let ctx = format!("Mesh {name}");
        let pos_name = mesh
            .attributes
            .get("position")
            .ok_or_else(|| SceneError::Invalid { what: ctx.clone(), why: "Attribut `position` fehlt".into() })?;
        let mut vertices = None;
        for (attr, buf) in &mesh.attributes {
            let b = self.buffers.get(buf).ok_or_else(|| SceneError::MissingBuffer {
                context: format!("{ctx}, Attribut {attr}"),
                buffer: buf.clone(),
            })?;
            match vertices {
                None => vertices = Some(b.rows()),
                Some(v) if v != b.rows() => {
                    return Err(SceneError::Invalid {
                        what: ctx,
                        why: format!("Attribut {attr} hat {} Einträge, erwartet {v}", b.rows()),
                    });
                }
                _ => {}
            }
        }
        let pos = &self.buffers[pos_name];
        if pos.dtype != DType::F32 || pos.components() != 3 {
            return Err(SceneError::Invalid {
                what: ctx,
                why: format!("position muss f32×3 sein, gefunden {:?} {:?}", pos.dtype, pos.shape),
            });
        }
        let vertex_count = pos.rows();
        let idx_buf = self.buffers.get(&mesh.indices).ok_or_else(|| SceneError::MissingBuffer {
            context: format!("{ctx}, Indizes"),
            buffer: mesh.indices.clone(),
        })?;
        let indices = idx_buf.indices()?;
        if indices.len() % 3 != 0 {
            return Err(SceneError::Invalid {
                what: ctx,
                why: format!("{} Indizes sind kein Vielfaches von 3", indices.len()),
            });
        }
        if let Some((at, &bad)) = indices.iter().enumerate().find(|(_, i)| **i as usize >= vertex_count) {
            return Err(SceneError::IndexOutOfRange { mesh: name.into(), at, index: bad, vertices: vertex_count });
        }
        Ok(())
    }

    /// Positionen eines Meshes als `[x, y, z]` je Vertex, plus Indizes.
    pub fn mesh(&self, name: &str) -> Result<(Vec<[f32; 3]>, Vec<u32>), SceneError> {
        let desc = self
            .manifest
            .meshes
            .get(name)
            .ok_or_else(|| SceneError::MissingBuffer { context: "Meshes".into(), buffer: name.into() })?;
        let pos = self.buffer(&desc.attributes["position"])?.f32s()?;
        let pos = pos.as_chunks::<3>().0.iter().map(|c| [c[0], c[1], c[2]]).collect();
        Ok((pos, self.buffer(&desc.indices)?.indices()?))
    }
}

#[cfg(test)]
mod tests;
