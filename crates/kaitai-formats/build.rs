//! Compiles the official gallery (`vendor/kaitai_struct_formats`) with
//! `_tree` methods and generates the `FORMATS` registry.
//!
//! Each gallery format has its own license (`meta/license`). By default only
//! formats under a permissive license, importing only such formats, are
//! included, so that binaries built on this crate stay MIT/Apache-2.0; the
//! `all-formats` feature includes the others (copyleft or unknown license),
//! and binaries are then bound by their licenses.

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

/// Licenses that only ask for the notice (kept in the embedded sources).
const PERMISSIVE: &[&str] =
    &["CC0-1.0", "MIT", "Unlicense", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "BSD-3-Clause-Attribution", "WTFPL"];

/// `meta/license` of a `.ksy` file.
fn license(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let line = text.lines().find(|l| l.trim_start().starts_with("license:"))?;
    Some(line.trim_start().trim_start_matches("license:").trim().trim_matches(['"', '\'']).to_string())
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
        serde: std::env::var_os("CARGO_FEATURE_SERDE").is_some(),
        // `KAITAI_LAZY=1`: checks the gallery with lazy arrays.
        lazy: std::env::var_os("KAITAI_LAZY").is_some(),
        ..Default::default()
    };
    println!("cargo:rerun-if-env-changed=KAITAI_CACHE");
    println!("cargo:rerun-if-env-changed=KAITAI_WRITE");
    println!("cargo:rerun-if-env-changed=KAITAI_LAZY");
    let all = std::env::var_os("CARGO_FEATURE_ALL_FORMATS").is_some();
    let allowed = |p: &Path| all || license(p).is_some_and(|l| PERMISSIVE.contains(&l.as_str()));
    let mut notices = String::from(
        "/// The gallery formats built in, with their licenses (`meta/license`).\npub static NOTICES: &[(&str, &str)] = &[\n",
    );
    let mut embedded = std::collections::BTreeSet::new();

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
        let rel = f.strip_prefix(&gallery).unwrap_or(f).display().to_string().replace('\\', "/");
        let out = kaitai_codegen::compile_file_with(f, &opts).unwrap_or_else(|e| panic!("{rel}: {e}"));
        // The format, and every file its code includes, must be allowed.
        if !allowed(f) || !out.dependencies.iter().all(|d| allowed(d)) {
            continue;
        }
        embedded.insert(f.clone());
        embedded.extend(out.dependencies.iter().filter_map(|d| d.canonicalize().ok()));
        let name = f.file_stem().expect("file name").to_string_lossy().into_owned();
        std::fs::write(out_dir.join(format!("{name}.rs")), &out.code).expect("write generated code");
        writeln!(modules, "/// `{rel}`\npub mod {name} {{\n    kaitai_rt::include_ksy!(\"{name}\");\n}}").unwrap();
        let info = &out.info;
        if !info.standalone {
            continue;
        }
        let ty = &out.root_type;
        let write = if opts.write {
            format!("Some(|d, original| {name}::{ty}::parse(d)?._to_bytes_from(original))")
        } else {
            "None".to_string()
        };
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
    for f in &embedded {
        let rel = f.strip_prefix(&gallery).unwrap_or(f).display().to_string().replace('\\', "/");
        writeln!(sources, "    ({rel:?}, include_str!({:?})),", f.display().to_string()).unwrap();
        let l = license(f).unwrap_or_else(|| "unknown".into());
        writeln!(notices, "    ({rel:?}, {l:?}),").unwrap();
    }
    sources.push_str("];\n");
    notices.push_str("];\n");
    registry.push_str(&sources);
    registry.push_str(&notices);
    std::fs::write(out_dir.join("formats.rs"), modules + "\n" + &registry).expect("write formats.rs");
}
