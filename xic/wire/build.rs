//! Generates `OUT_DIR/protocols.rs` from the XML in `../protocols/`.

#[path = "build/codegen.rs"]
mod codegen;
#[path = "build/emit.rs"]
mod emit;
#[path = "build/idents.rs"]
mod idents;
#[path = "build/model.rs"]
mod model;
#[path = "build/xml.rs"]
mod xml;

use std::path::{Path, PathBuf};

fn main() {
    if let Err(message) = run() {
        panic!("protocol codegen failed: {message}");
    }
}

fn run() -> Result<(), String> {
    // A directory is watched with its contents, so a new spec rebuilds too.
    println!("cargo::rerun-if-changed=../protocols");
    let documents = documents(Path::new("../protocols"))?;
    let code = codegen::generate(&documents)?;
    let out = std::env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?;
    let path = PathBuf::from(out).join("protocols.rs");
    std::fs::write(&path, code).map_err(|e| format!("{}: {e}", path.display()))
}

/// Every `*.xml` in `dir`, sorted by name so the output is reproducible.
fn documents(dir: &Path) -> Result<Vec<(String, String)>, String> {
    let fail = |e: std::io::Error| format!("{}: {e}", dir.display());
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(fail)? {
        let path = entry.map_err(fail)?.path();
        if path.extension().is_some_and(|e| e == "xml") {
            paths.push(path);
        }
    }
    paths.sort();
    paths
        .iter()
        .map(|path| {
            let source =
                std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok((path.display().to_string(), source))
        })
        .collect()
}
