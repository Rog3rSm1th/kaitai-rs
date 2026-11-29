//! Integration into a `build.rs`.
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

use crate::Options;

/// Compiles `ksy` into `$OUT_DIR/<name>.rs`. Panics (failing the build) with
/// an explicit message on error.
pub fn compile(ksy: impl AsRef<Path>) -> PathBuf {
    compile_with(ksy, &Options::default())
}

/// Like [`compile`], with options (import directories...).
pub fn compile_with(ksy: impl AsRef<Path>, opts: &Options) -> PathBuf {
    let ksy = ksy.as_ref();
    println!("cargo:rerun-if-changed={}", ksy.display());
    let out_dir = std::env::var_os("OUT_DIR").expect("OUT_DIR is not set: call this from build.rs");
    let out = large_stack(|| crate::compile_file_with(ksy, opts))
        .unwrap_or_else(|e| panic!("kaitai-rs: {}: {e}", ksy.display()));
    for dep in &out.dependencies {
        println!("cargo:rerun-if-changed={}", dep.display());
    }
    for w in &out.warnings {
        println!("cargo:warning={}: {w}", ksy.display());
    }
    let stem = ksy.file_stem().expect(".ksy file name");
    let dest = Path::new(&out_dir).join(stem).with_extension("rs");
    std::fs::write(&dest, out.code).unwrap_or_else(|e| panic!("cannot write {}: {e}", dest.display()));
    dest
}

/// Runs `f` with room for deeply nested specs: the main thread only has 1 MB
/// on Windows, and build scripts are not optimized.
#[doc(hidden)]
pub fn large_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        let t = std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, f).expect("cannot start a thread");
        t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))
    })
}

/// Compiles every `.ksy` of a directory (non-recursive), sorted by name.
pub fn compile_dir(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    compile_dir_with(dir, &Options::default())
}

/// Like [`compile_dir`], with options.
pub fn compile_dir_with(dir: impl AsRef<Path>, opts: &Options) -> Vec<PathBuf> {
    let dir = dir.as_ref();
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "ksy"))
        .collect();
    files.sort();
    files.iter().map(|f| compile_with(f, opts)).collect()
}
