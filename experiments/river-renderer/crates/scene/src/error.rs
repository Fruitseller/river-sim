use std::fmt;
use std::path::PathBuf;

/// Alle Gründe, aus denen ein Export abgelehnt wird. Jede Meldung nennt den
/// Puffer bzw. das Mesh und, wo es passt, erwartete und gefundene Größe.
#[derive(Debug)]
pub enum SceneError {
    Io { path: PathBuf, reason: String },
    Json { path: PathBuf, reason: String },
    Format { found: String },
    Version { found: u32, expected: u32 },
    MissingFile { buffer: String, path: PathBuf, reason: String },
    UnknownDtype { buffer: String, dtype: String },
    SizeMismatch { buffer: String, shape: Vec<usize>, dtype: String, expected: usize, found: usize },
    MissingBuffer { context: String, buffer: String },
    IndexOutOfRange { mesh: String, at: usize, index: u32, vertices: usize },
    Invalid { what: String, why: String },
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use SceneError::*;
        match self {
            Io { path, reason } => write!(f, "{}: nicht lesbar: {reason}", path.display()),
            Json { path, reason } => write!(f, "{}: ungültiges Manifest: {reason}", path.display()),
            Format { found } => {
                write!(f, "fremdes Format \"{found}\", erwartet \"{}\"", crate::FORMAT)
            }
            Version { found, expected } => {
                write!(f, "Formatversion {found} unbekannt, dieser Loader kennt {expected}")
            }
            MissingFile { buffer, path, reason } => {
                write!(f, "Puffer {buffer}: Datei {} fehlt ({reason})", path.display())
            }
            UnknownDtype { buffer, dtype } => {
                write!(f, "Puffer {buffer}: unbekannter dtype \"{dtype}\" (f32|f16|u8|u16|i32|u32)")
            }
            SizeMismatch { buffer, shape, dtype, expected, found } => {
                write!(f, "Puffer {buffer}: Form {shape:?} × {dtype} erwartet {expected} Bytes, Datei hat {found}")
            }
            MissingBuffer { context, buffer } => write!(f, "{context}: Puffer {buffer} fehlt"),
            IndexOutOfRange { mesh, at, index, vertices } => {
                write!(f, "Mesh {mesh}: Index {index} an Stelle {at} ≥ Vertexzahl {vertices}")
            }
            Invalid { what, why } => write!(f, "{what}: {why}"),
        }
    }
}

impl std::error::Error for SceneError {}
