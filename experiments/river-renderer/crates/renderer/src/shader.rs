//! WGSL zur Laufzeit von der Platte, mit `#import "pfad"`.
//!
//! - Pfade sind relativ zur Shader-Wurzel (`shaders/`), nicht zur
//!   importierenden Datei: `#import "common/frame.wgsl"` heißt überall dasselbe.
//! - Jede Datei wird höchstens einmal eingefügt. WGSL kennt keine
//!   Deklarationsreihenfolge auf Modulebene, Zyklen sind damit harmlos.
//! - Virtuelle Dateien (`generated/…`) erzeugt der Renderer, z. B. die
//!   Schalter-Konstanten (`Switches::wgsl`).
//! - Vor `create_shader_module` prüft naga den Text; Fehler nennen Datei und
//!   Zeile der QUELLE, nicht des zusammengesetzten Texts.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::programs;

pub struct ShaderLib {
    root: PathBuf,
    virtual_files: BTreeMap<String, String>,
}

/// Zusammengesetzter Shader-Text plus Herkunft jeder Zeile.
pub struct Preprocessed {
    pub code: String,
    /// Für Zeile k (0-basiert) des Texts: (Datei, Zeile 1-basiert).
    origin: Vec<(String, u32)>,
}

#[derive(Debug)]
pub struct ShaderError(pub String);

impl fmt::Display for ShaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ShaderError {}

impl ShaderLib {
    pub fn new(root: impl Into<PathBuf>) -> ShaderLib {
        ShaderLib { root: root.into(), virtual_files: BTreeMap::new() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Legt eine virtuelle Datei an (überschreibt eine gleichnamige).
    pub fn set_virtual(&mut self, name: &str, code: String) {
        self.virtual_files.insert(name.into(), code);
    }

    pub fn preprocess(&self, entry: &str) -> Result<Preprocessed, ShaderError> {
        let mut out = Preprocessed { code: String::new(), origin: Vec::new() };
        let mut seen = HashSet::new();
        self.include(entry, None, &mut seen, &mut out)?;
        Ok(out)
    }

    fn read(&self, name: &str) -> Option<String> {
        self.virtual_files.get(name).cloned().or_else(|| std::fs::read_to_string(self.root.join(name)).ok())
    }

    fn include(
        &self,
        name: &str,
        from: Option<(&str, u32)>,
        seen: &mut HashSet<String>,
        out: &mut Preprocessed,
    ) -> Result<(), ShaderError> {
        if !seen.insert(name.to_string()) {
            return Ok(());
        }
        let text = self.read(name).ok_or_else(|| {
            let wo = from.map(|(f, l)| format!("{f}:{l}: ")).unwrap_or_default();
            ShaderError(format!("{wo}#import \"{name}\": Datei fehlt unter {}", self.root.display()))
        })?;
        for (k, line) in text.lines().enumerate() {
            let line_no = k as u32 + 1;
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("#import") {
                let path = rest.trim();
                let path = path.strip_prefix('"').and_then(|p| p.strip_suffix('"')).ok_or_else(|| {
                    ShaderError(format!("{name}:{line_no}: erwartet #import \"pfad\", gefunden `{trimmed}`"))
                })?;
                self.include(path, Some((name, line_no)), seen, out)?;
                continue;
            }
            out.code.push_str(line);
            out.code.push('\n');
            out.origin.push((name.to_string(), line_no));
        }
        Ok(())
    }

    /// Liest, prüft (naga) und übersetzt einen Shader, in einem Bau nur, wenn er nicht
    /// schon im Vorrat liegt ([`crate::programs`]).
    pub fn module(&self, device: &wgpu::Device, entry: &str) -> Result<wgpu::ShaderModule, ShaderError> {
        let pre = self.preprocess(entry)?;
        programs::module(device, entry, &pre.code, || {
            pre.validate()?;
            let source = wgpu::ShaderSource::Wgsl(pre.code.as_str().into());
            Ok(device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(entry), source }))
        })
    }
}

impl Preprocessed {
    /// Datei:Zeile zur Zeile `line` (1-basiert) des zusammengesetzten Texts.
    pub fn locate(&self, line: u32) -> String {
        match self.origin.get(line.saturating_sub(1) as usize) {
            Some((file, l)) => format!("{file}:{l}"),
            None => format!("<zusammengesetzt>:{line}"),
        }
    }

    /// Parsen und Validieren mit naga; Fehler mit Quell-Datei und -Zeile.
    pub fn validate(&self) -> Result<(), ShaderError> {
        let module = naga::front::wgsl::parse_str(&self.code).map_err(|e| {
            let at = e.location(&self.code).map(|l| self.locate_col(l)).unwrap_or_default();
            ShaderError(format!("{at}{}\n{}", e.message(), self.snippet(e.location(&self.code))))
        })?;
        let mut validator =
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
        validator.validate(&module).map_err(|e| {
            let loc = e.spans().next().map(|(span, _)| span.location(&self.code));
            let at = loc.map(|l| self.locate_col(l)).unwrap_or_default();
            let mut msg = format!("{at}{}", e.as_inner());
            let mut src: Option<&dyn std::error::Error> = std::error::Error::source(e.as_inner());
            while let Some(s) = src {
                msg.push_str(&format!(": {s}"));
                src = s.source();
            }
            ShaderError(format!("{msg}\n{}", self.snippet(loc)))
        })?;
        Ok(())
    }

    fn locate_col(&self, l: naga::SourceLocation) -> String {
        format!("{}:{}: ", self.locate(l.line_number), l.line_position)
    }

    fn snippet(&self, loc: Option<naga::SourceLocation>) -> String {
        loc.and_then(|l| self.code.lines().nth(l.line_number.saturating_sub(1) as usize))
            .map(|s| format!("    | {}", s.trim_end()))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib_with(files: &[(&str, &str)]) -> ShaderLib {
        let mut lib = ShaderLib::new("/nicht/vorhanden");
        for (n, c) in files {
            lib.set_virtual(n, c.to_string());
        }
        lib
    }

    #[test]
    fn imports_once_and_maps_lines() {
        let lib = lib_with(&[
            ("a.wgsl", "#import \"c.wgsl\"\nconst A: f32 = 1.0;\n"),
            ("b.wgsl", "#import \"c.wgsl\"\n#import \"a.wgsl\"\nconst B: f32 = 2.0;\n"),
            ("c.wgsl", "const C: f32 = 3.0;\n"),
        ]);
        let p = lib.preprocess("b.wgsl").unwrap();
        assert_eq!(p.code.matches("const C").count(), 1);
        assert_eq!(p.locate(1), "c.wgsl:1");
        assert_eq!(p.locate(2), "a.wgsl:2");
        assert_eq!(p.locate(3), "b.wgsl:3");
        p.validate().unwrap();
    }

    #[test]
    fn error_names_source_file_and_line() {
        let lib = lib_with(&[
            ("main.wgsl", "#import \"lib.wgsl\"\nconst X: f32 = 1.0;\n"),
            ("lib.wgsl", "const Y: f32 = 1.0;\nconst Z: f32 = undefined_name;\n"),
        ]);
        let e = lib.preprocess("main.wgsl").unwrap().validate().unwrap_err();
        assert!(e.0.starts_with("lib.wgsl:2:"), "{e}");
    }

    #[test]
    fn missing_import_names_importer() {
        let lib = lib_with(&[("main.wgsl", "\n#import \"fehlt.wgsl\"\n")]);
        let e = lib.preprocess("main.wgsl").err().unwrap();
        assert!(e.0.starts_with("main.wgsl:2: #import \"fehlt.wgsl\""), "{e}");
    }
}
