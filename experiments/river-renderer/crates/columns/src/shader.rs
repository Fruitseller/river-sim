//! WGSL von der Platte mit drei Zusätzen, damit Bindungen nicht von Hand
//! nummeriert werden:
//!
//! - `#import "datei.wgsl"`: höchstens einmal je Modul, Pfad ab Shader-Wurzel.
//! - `@bind var…`: bekommt die nächste freie Bindungsnummer in Gruppe 0; die
//!   Bindegruppe entsteht später aus dem NAMEN der Variablen (`gpu::Pass`).
//! - `$name`: Stellwert aus `params::PARAMS`, wird zu `PAR[i][k]`.
//!
//! Vor dem Übersetzen prüft naga den Text; Fehler nennen Datei und Zeile.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow, bail};

pub struct ShaderLib {
    root: PathBuf,
    params: Vec<&'static str>,
}

pub struct Source {
    pub code: String,
    origin: Vec<(String, usize)>,
}

/// Geprüftes Modul: Text plus die benutzten Bindungen je Einstiegspunkt.
pub struct Checked {
    pub code: String,
    pub entries: Vec<(String, Vec<Binding>)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub index: u32,
    pub name: String,
}

impl ShaderLib {
    pub fn new(root: impl Into<PathBuf>, params: impl IntoIterator<Item = &'static str>) -> ShaderLib {
        ShaderLib { root: root.into(), params: params.into_iter().collect() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn load(&self, file: &str) -> anyhow::Result<Source> {
        let mut out = Source { code: String::new(), origin: Vec::new() };
        let mut next = 0;
        self.include(file, &mut HashSet::new(), &mut next, &mut out)?;
        Ok(out)
    }

    fn include(&self, name: &str, seen: &mut HashSet<String>, next: &mut u32, out: &mut Source) -> anyhow::Result<()> {
        if !seen.insert(name.to_string()) {
            return Ok(());
        }
        let path = self.root.join(name);
        let text = std::fs::read_to_string(&path).with_context(|| format!("Shader {} fehlt", path.display()))?;
        for (k, line) in text.lines().enumerate() {
            let at = || format!("{name}:{}", k + 1);
            if let Some(rest) = line.trim_start().strip_prefix("#import") {
                let file = rest.trim().trim_matches('"');
                self.include(file, seen, next, out).with_context(at)?;
                continue;
            }
            let mut line = line.to_string();
            if line.contains("@bind ") {
                line = line.replacen("@bind ", &format!("@group(0) @binding({next}) "), 1);
                *next += 1;
            }
            out.code.push_str(&self.expand_params(&line).with_context(at)?);
            out.code.push('\n');
            out.origin.push((name.to_string(), k + 1));
        }
        Ok(())
    }

    /// Ersetzt `$name` durch den Zugriff auf den Stellwert-Block.
    fn expand_params(&self, line: &str) -> anyhow::Result<String> {
        let code = line.split("//").next().unwrap_or("");
        let mut parts = code.split('$');
        let mut out = parts.next().unwrap_or("").to_string();
        for part in parts {
            let end = part.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(part.len());
            let (name, rest) = part.split_at(end);
            let k =
                self.params.iter().position(|p| *p == name).ok_or_else(|| anyhow!("unbekannter Stellwert ${name}"))?;
            out.push_str(&format!("PAR[{}][{}]{rest}", k / 4, k % 4));
        }
        Ok(out)
    }
}

impl Source {
    fn at(&self, line: u32) -> String {
        match self.origin.get(line.saturating_sub(1) as usize) {
            Some((f, l)) => format!("{f}:{l}"),
            None => format!("<Modul>:{line}"),
        }
    }

    fn describe(&self, loc: Option<naga::SourceLocation>) -> String {
        let Some(l) = loc else { return String::new() };
        let text = self.code.lines().nth(l.line_number.saturating_sub(1) as usize).unwrap_or("");
        format!("{}:{}: `{}`: ", self.at(l.line_number), l.line_position, text.trim())
    }

    /// Prüft das Modul und liest die Bindungen je Einstiegspunkt aus.
    pub fn check(self) -> anyhow::Result<Checked> {
        let module = match naga::front::wgsl::parse_str(&self.code) {
            Ok(m) => m,
            Err(e) => bail!("{}{}", self.describe(e.location(&self.code)), e.message()),
        };
        let mut validator =
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
        let info = match validator.validate(&module) {
            Ok(i) => i,
            Err(e) => {
                let loc = e.spans().next().map(|(s, _)| s.location(&self.code));
                let mut msg = format!("{}{}", self.describe(loc), e.as_inner());
                let mut src = std::error::Error::source(e.as_inner());
                while let Some(s) = src {
                    msg.push_str(&format!(": {s}"));
                    src = s.source();
                }
                bail!(msg);
            }
        };
        let entries = module
            .entry_points
            .iter()
            .enumerate()
            .map(|(k, ep)| {
                let used = info.get_entry_point(k);
                let binds = module
                    .global_variables
                    .iter()
                    .filter(|(h, _)| !used[*h].is_empty())
                    .filter_map(|(_, v)| {
                        Some(Binding { index: v.binding.as_ref()?.binding, name: v.name.clone().unwrap_or_default() })
                    })
                    .collect();
                (ep.name.clone(), binds)
            })
            .collect();
        Ok(Checked { code: self.code, entries })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib(name: &str, files: &[(&str, &str)]) -> ShaderLib {
        let dir = std::env::temp_dir().join(format!("rc-shader-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (f, c) in files {
            std::fs::write(dir.join(f), c).unwrap();
        }
        ShaderLib::new(dir, ["a", "b", "c", "d", "e"])
    }

    #[test]
    fn numbers_bindings_and_expands_params() {
        let l = lib(
            "ok",
            &[
                ("c.wgsl", "@bind var<uniform> PAR: array<vec4f, 2>;\n@bind var tex: texture_2d<f32>;\n"),
                (
                    "m.wgsl",
                    "#import \"c.wgsl\"\n#import \"c.wgsl\"\n@bind var out_x: texture_storage_2d<r32float, write>;\n\
                     @compute @workgroup_size(1) fn main() { textureStore(out_x, vec2i(0), vec4f($e)); }\n",
                ),
            ],
        );
        let c = l.load("m.wgsl").unwrap().check().unwrap();
        assert!(c.code.contains("PAR[1][0]"));
        // `tex` ist deklariert, aber unbenutzt: gehört nicht in die Bindegruppe.
        let names: Vec<_> = c.entries[0].1.iter().map(|b| (b.index, b.name.as_str())).collect();
        assert_eq!(names, [(0, "PAR"), (2, "out_x")]);
    }

    #[test]
    fn errors_name_file_and_line() {
        let l = lib("err", &[("x.wgsl", "const A: f32 = 1.0;\nconst B: f32 = fehlt;\n"), ("y.wgsl", "\n$zz\n")]);
        let e = l.load("x.wgsl").unwrap().check().err().unwrap().to_string();
        assert!(e.starts_with("x.wgsl:2"), "{e}");
        let e = format!("{:#}", l.load("y.wgsl").err().unwrap());
        assert!(e.contains("y.wgsl:2") && e.contains("$zz"), "{e}");
    }
}
