//! Compiles the official gallery (`vendor/kaitai_struct_formats`) with
//! `_tree` methods and generates the `FORMATS` registry.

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
    let gallery = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../vendor/kaitai_struct_formats")
        .canonicalize()
        .expect("vendor/kaitai_struct_formats is missing: run `git submodule update --init`");
    println!("cargo:rerun-if-changed={}", gallery.display());
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let opts = kaitai_codegen::Options {
        import_paths: vec![gallery.clone()],
        tree: true,
        // `KAITAI_CACHE=1`: checks the gallery with cached instances.
        cache: std::env::var_os("KAITAI_CACHE").is_some(),
        // `KAITAI_WRITE=1`: serialization too (`Format::write`).
        write: std::env::var_os("KAITAI_WRITE").is_some(),
        ..Default::default()
    };
    println!("cargo:rerun-if-env-changed=KAITAI_CACHE");
    println!("cargo:rerun-if-env-changed=KAITAI_WRITE");

    let mut files = Vec::new();
    ksy_files(&gallery, &mut files);
    files.sort();
    let mut modules = String::new();
    let mut sources = String::from("/// The `.ksy` sources of the gallery: (path in the gallery, contents).\npub static SOURCES: &[(&str, &str)] = &[\n");
    let mut registry = String::from(
        "/// Every gallery format that can be parsed from data alone.\npub static FORMATS: &[Format] = &[\n",
    );
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        let rel = f.strip_prefix(&gallery).unwrap_or(f).display().to_string();
        writeln!(sources, "    ({rel:?}, include_str!({:?})),", f.display().to_string()).unwrap();
        let out = kaitai_codegen::compile_file_with(f, &opts).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let name = f.file_stem().expect("file name").to_string_lossy().into_owned();
        std::fs::write(out_dir.join(format!("{name}.rs")), &out.code).expect("write generated code");
        writeln!(modules, "/// `{rel}`\npub mod {name} {{\n    kaitai_rt::include_ksy!(\"{name}\");\n}}").unwrap();
        let info = &out.info;
        if !info.standalone {
            continue;
        }
        let ty = &out.root_type;
        let write =
            if opts.write { format!("Some(|d| {name}::{ty}::parse(d)?._to_bytes())") } else { "None".to_string() };
        let signature = match &info.signature {
            Some(s) => format!("Some(&{s:?})"),
            None => "None".to_string(),
        };
        writeln!(
            registry,
            "    Format {{ id: {:?}, path: {rel:?}, title: {:?}, extensions: &{:?}, signature: {signature}, parse: |d, o| {{ o.set_data(d); Ok({name}::{ty}::parse(d)?._tree(o, None)) }}, write: {write} }},",
            info.id,
            info.title,
            info.file_extensions,
        )
        .unwrap();
    }
    registry.push_str("];\n");
    sources.push_str("];\n");
    registry.push_str(&sources);
    std::fs::write(out_dir.join("formats.rs"), modules + "\n" + &registry).expect("write formats.rs");
}
