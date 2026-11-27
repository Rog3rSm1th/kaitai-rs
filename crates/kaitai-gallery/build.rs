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

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/kaitai_struct_formats");
    let root = root.canonicalize().expect(
        "vendor/kaitai_struct_formats is missing: run `git submodule update --init`",
    );
    println!("cargo:rerun-if-changed={}", root.display());
    println!("cargo:rerun-if-env-changed=KAITAI_GALLERY_ALLOW_FAILURES");
    let allow_failures = std::env::var("KAITAI_GALLERY_ALLOW_FAILURES").is_ok_and(|v| v == "1");

    let mut files = Vec::new();
    ksy_files(&root, &mut files);
    files.sort();

    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let opts = kaitai_codegen::Options { import_paths: vec![root.clone()] };
    let mut modules = String::new();
    let mut failures = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap_or(f).display().to_string();
        println!("cargo:rerun-if-changed={}", f.display());
        match kaitai_codegen::compile_file_with(f, &opts) {
            Ok(out) => {
                let name = f.file_stem().expect("file name").to_string_lossy().into_owned();
                std::fs::write(out_dir.join(format!("{name}.rs")), out.code).expect("write generated code");
                writeln!(modules, "/// `{rel}`\npub mod {name} {{\n    kaitai_rt::include_ksy!(\"{name}\");\n}}")
                    .unwrap();
            }
            Err(e) => failures.push(format!("{rel}: {e}")),
        }
    }
    std::fs::write(out_dir.join("gallery.rs"), modules).expect("write gallery.rs");

    let summary = format!("{} of {} gallery formats compile", files.len() - failures.len(), files.len());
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
