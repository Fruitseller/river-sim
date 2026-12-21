//! Ohne GPU: jede WGSL-Datei unter `shaders/` setzt sich mit ihren Imports
//! zusammen und besteht naga (Parser + Validierung) mit den echten
//! Schalter-Konstanten. Fängt Tippfehler in Shadern in `cargo test`.

use std::path::Path;

fn wgsl_files(dir: &Path, root: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            wgsl_files(&p, root, out);
        } else if p.extension().is_some_and(|e| e == "wgsl") {
            out.push(p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
        }
    }
}

#[test]
fn all_shaders_validate() {
    let root = renderer::default_shader_dir();
    let mut lib = renderer::shader::ShaderLib::new(&root);
    lib.set_virtual("generated/switches.wgsl", renderer::default_switches().wgsl());
    let mut files = Vec::new();
    wgsl_files(&root, &root, &mut files);
    files.sort();
    assert!(files.iter().any(|f| f == "passes/terrain/terrain.wgsl"), "{files:?}");
    for f in &files {
        let pre = lib.preprocess(f).unwrap_or_else(|e| panic!("{f}: {e}"));
        pre.validate().unwrap_or_else(|e| panic!("{f}: {e}"));
    }
}
