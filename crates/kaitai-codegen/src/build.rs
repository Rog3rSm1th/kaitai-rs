//! Intégration dans un `build.rs`.
//!
//! ```ignore
//! // build.rs
//! fn main() {
//!     kaitai_codegen::build::compile("formats/png.ksy");
//! }
//!
//! // src/lib.rs
//! mod png {
//!     kaitai_rt::include_ksy!("png");
//! }
//! ```

use std::path::{Path, PathBuf};

/// Compile `ksy` vers `$OUT_DIR/<nom>.rs`. Panique (et fait échouer le build)
/// en cas d'erreur, avec un message explicite.
pub fn compile(ksy: impl AsRef<Path>) -> PathBuf {
    let ksy = ksy.as_ref();
    println!("cargo:rerun-if-changed={}", ksy.display());
    let out_dir = std::env::var_os("OUT_DIR").expect("OUT_DIR absent : à appeler depuis build.rs");
    let out = crate::compile_file(ksy).unwrap_or_else(|e| panic!("kaitai-rs : {} : {e}", ksy.display()));
    for w in &out.warnings {
        println!("cargo:warning={} : {w}", ksy.display());
    }
    let stem = ksy.file_stem().expect("nom de fichier .ksy");
    let dest = Path::new(&out_dir).join(stem).with_extension("rs");
    std::fs::write(&dest, out.code).unwrap_or_else(|e| panic!("écriture de {} : {e}", dest.display()));
    dest
}

/// Compile tous les `.ksy` d'un dossier (non récursif), triés par nom.
pub fn compile_dir(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let dir = dir.as_ref();
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("lecture de {} : {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "ksy"))
        .collect();
    files.sort();
    files.iter().map(compile).collect()
}
