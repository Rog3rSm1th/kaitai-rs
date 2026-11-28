//! Compiles every `.ksy` of `vendor/kaitai_struct_formats` (a git submodule)
//! and generates one module per format. Any failure fails the build, unless
//! `KAITAI_GALLERY_ALLOW_FAILURES=1` is set (failures are then warnings).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn ksy_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            ksy_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "ksy") {
            out.push(p);
        }
    }
}

/// Test-suite formats kaitai-rs deliberately does not support (they need
/// back-pointers or dynamic typing; see kaitai-conformance).
const UNSUPPORTED_TEST_FORMATS: &[&str] =
    &["nav_parent_false", "nav_parent_recursive", "nav_parent_switch_cast", "params_pass_array_struct"];

/// Compiles every `.ksy` under `dir` into `OUT_DIR/<prefix><name>.rs` and
/// returns the module declarations, or the failures.
fn compile_all(
    dir: &Path,
    prefix: &str,
    import_paths: Vec<PathBuf>,
    preamble: &str,
    skip: &[&str],
    modules: &mut String,
    failures: &mut Vec<String>,
) -> usize {
    let mut files = Vec::new();
    ksy_files(dir, &mut files);
    files.sort();
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    // `_walk` lets examples/real_files.rs read every instance; `_tree` is
    // checked on every format here.
    let opts = kaitai_codegen::Options { import_paths, walk: true, tree: true };
    let mut count = 0;
    for f in &files {
        let stem = f.file_stem().expect("file name").to_string_lossy().into_owned();
        if skip.contains(&stem.as_str()) {
            continue;
        }
        count += 1;
        let rel = f.strip_prefix(dir).unwrap_or(f).display().to_string();
        println!("cargo:rerun-if-changed={}", f.display());
        match kaitai_codegen::compile_file_with(f, &opts) {
            Ok(out) => {
                let name = format!("{prefix}{stem}");
                std::fs::write(out_dir.join(format!("{name}.rs")), out.code).expect("write generated code");
                writeln!(
                    modules,
                    "/// `{rel}`\npub mod {name} {{\n    {preamble}\n    kaitai_rt::include_ksy!(\"{name}\");\n}}"
                )
                .unwrap();
            }
            Err(e) => failures.push(format!("{rel}: {e}")),
        }
    }
    count
}

fn main() {
    let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor");
    let gallery = vendor.join("kaitai_struct_formats").canonicalize().expect(
        "vendor/kaitai_struct_formats is missing: run `git submodule update --init`",
    );
    let tests = vendor.join("kaitai_struct_tests/formats").canonicalize().expect(
        "vendor/kaitai_struct_tests is missing: run `git submodule update --init`",
    );
    println!("cargo:rerun-if-changed={}", gallery.display());
    println!("cargo:rerun-if-changed={}", tests.display());
    println!("cargo:rerun-if-env-changed=KAITAI_GALLERY_ALLOW_FAILURES");
    let allow_failures = std::env::var("KAITAI_GALLERY_ALLOW_FAILURES").is_ok_and(|v| v == "1");

    let mut modules = String::new();
    let mut failures = Vec::new();
    // The official gallery.
    let mut total = compile_all(&gallery, "", vec![gallery.clone()], "", &[], &mut modules, &mut failures);
    // Every format of the official test suite (modules prefixed with `t_`);
    // custom processors come from `crate::custom_processors`.
    total += compile_all(
        &tests,
        "t_",
        vec![tests.join("ks_path"), tests.clone(), gallery.clone()],
        "#[allow(unused_imports)]\n    use crate::custom_processors::*;",
        UNSUPPORTED_TEST_FORMATS,
        &mut modules,
        &mut failures,
    );
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(out_dir.join("gallery.rs"), modules).expect("write gallery.rs");

    let summary = format!("{} of {total} formats compile", total - failures.len());
    if failures.is_empty() {
        return;
    }
    if allow_failures {
        println!("cargo:warning={summary}");
        for f in &failures {
            println!("cargo:warning={f}");
        }
    } else {
        panic!("{summary}; failures:\n{}", failures.join("\n"));
    }
}
