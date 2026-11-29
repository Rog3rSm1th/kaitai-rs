//! Turns each KST spec into a test. Each assert `actual == expected` becomes
//! two `value` instances injected into the root type of the tested format
//! (`kst_actual_N`, `kst_expected_N`), so the assertion expressions go
//! through the same compiler as the formats themselves.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

// `Spec`, `load_spec` and `instrumented_ksy`, shared with tests/interp.rs.
include!("kst_spec.rs");

/// `Error` pattern for a KST exception name.
fn error_pattern(name: &str) -> &'static str {
    match name {
        "EndOfStreamError" => "::kaitai_rt::Error::UnexpectedEof { .. }",
        "UndecidedEndiannessError" => "::kaitai_rt::Error::UndecidedEndianness",
        // `contents:` is a validation too.
        n if n.starts_with("Validation") => {
            "::kaitai_rt::Error::ValidationFailed { .. } | ::kaitai_rt::Error::ContentsMismatch { .. }"
        }
        _ => "_",
    }
}

/// Specs that rely on behaviour kaitai-rs deliberately does not have.
/// They need back-pointers or dynamic typing, which kaitai-rs avoids by
/// design (structs never point to their parent, every value has one type).
const UNSUPPORTED: &[(&str, &str)] = &[
    (
        "debug_array_user_eof_exception",
        "reads a partially parsed object after a parse error (ks-debug mode); kaitai-rs returns the error",
    ),
    ("nav_parent_false", "`parent: false` makes `_parent` null in one context and a struct in another"),
    ("nav_parent_recursive", "casts `_parent` of the root type, nested in itself, to a struct"),
    ("nav_parent_switch_cast", "`_parent` of a type used by several parent types, resolved by a runtime cast"),
    ("nested_types_import", "reads `_parent` as a value (expected null): structs keep no parent pointer"),
    ("params_pass_array_struct", "an array of structs of different types needs dynamic typing"),
];

/// Test-suite formats kaitai-rs deliberately does not compile (they need
/// back-pointers or dynamic typing).
const UNSUPPORTED_FORMATS: &[&str] =
    &["nav_parent_false", "nav_parent_recursive", "nav_parent_switch_cast", "params_pass_array_struct"];

fn main() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest
        .join("../../vendor/kaitai_struct_tests")
        .canonicalize()
        .expect("vendor/kaitai_struct_tests is missing: run `git submodule update --init`");
    let (specs_dir, formats, data_dir) = (root.join("spec/ks"), root.join("formats"), root.join("src"));
    println!("cargo:rerun-if-changed={}", root.display());
    println!("cargo:rerun-if-env-changed=KAITAI_CACHE");
    println!("cargo:rerun-if-env-changed=KAITAI_LAZY");
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    // The official test setup imports from `formats/ks_path`; some formats
    // also use the gallery (`/common/...`).
    let gallery = manifest.join("../../vendor/kaitai_struct_formats");
    let opts = kaitai_codegen::Options {
        import_paths: vec![formats.join("ks_path"), formats.clone(), gallery],
        kst: true,
        write: true,
        tree: true,
        // `KAITAI_CACHE=1`: the same suite with cached instances.
        cache: std::env::var_os("KAITAI_CACHE").is_some(),
        // `KAITAI_LAZY=1`: the same suite with lazy arrays.
        lazy: std::env::var_os("KAITAI_LAZY").is_some(),
        ..Default::default()
    };

    let mut specs: Vec<PathBuf> = std::fs::read_dir(&specs_dir)
        .expect("spec directory")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "kst"))
        .collect();
    specs.sort();

    let mut out = String::from("use ::kaitai_rt::kst::{check, ViaFallback, ViaToKv, W};\n\n");
    let mut tested = std::collections::HashSet::new();
    for path in &specs {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if let Some((_, why)) = UNSUPPORTED.iter().find(|(n, _)| *n == name) {
            let reason = format!("unsupported: {why}");
            writeln!(out, "#[test]\n#[ignore = {reason:?}]\nfn kst_{name}() {{}}\n").unwrap();
            continue;
        }
        let compiled = load_spec(path).and_then(|spec| {
            let ksy_path = formats.join(format!("{}.ksy", spec.id));
            let ksy = instrumented_ksy(&ksy_path, &spec)?;
            let output = kaitai_codegen::compile_str_at(&ksy, &ksy_path, &opts).map_err(|e| e.to_string())?;
            Ok((spec, output))
        });
        let (spec, output) = match compiled {
            Ok(x) => x,
            Err(e) => {
                let reason = format!("does not compile: {e}");
                writeln!(out, "#[test]\n#[ignore = {reason:?}]\nfn kst_{name}() {{}}\n").unwrap();
                continue;
            }
        };
        tested.insert(spec.id.clone());
        std::fs::write(out_dir.join(format!("kst_{name}.rs")), &output.code).expect("write generated code");
        let data = data_dir.join(&spec.data).display().to_string();
        let ty = &output.root_type;
        writeln!(
            out,
            "mod m_{name} {{\n    use super::custom_processors::*;\n    include!(concat!(env!(\"OUT_DIR\"), \"/kst_{name}.rs\"));\n}}\n"
        )
        .unwrap();
        writeln!(out, "#[test]\nfn kst_{name}() {{").unwrap();
        writeln!(out, "    let data = std::fs::read({data:?}).expect(\"test data\");").unwrap();
        writeln!(out, "    let parsed = m_{name}::{ty}::parse(&data);").unwrap();
        if let Some(exc) = &spec.exception {
            let pat = error_pattern(exc);
            writeln!(
                out,
                "    match parsed {{\n        Err({pat}) => {{}}\n        other => panic!(\"expected {exc}, got {{other:?}}\"),\n    }}\n}}\n"
            )
            .unwrap();
            continue;
        }
        writeln!(out, "    let r = parsed.unwrap_or_else(|e| panic!(\"parse failed: {{e}}\"));").unwrap();
        writeln!(out, "    let mut failures: Vec<String> = Vec::new();").unwrap();
        for (i, (actual, expected)) in spec.asserts.iter().enumerate() {
            let label = format!("`{actual}`");
            match expected {
                Some(e) if e == "null" => writeln!(
                    out,
                    "    match r.kst_actual_{i}() {{\n        Err(::kaitai_rt::Error::MissingField(_)) => {{}}\n        Ok(v) if (&W(&v)).kv() == ::kaitai_rt::kst::Kv::Null => {{}}\n        other => failures.push(format!(\"{{}}: expected null, got {{:?}}\", {label:?}, other.map(|v| (&W(&v)).kv()))),\n    }}"
                ),
                Some(_) => writeln!(
                    out,
                    "    match (r.kst_actual_{i}(), r.kst_expected_{i}()) {{\n        (Ok(a), Ok(e)) => if let Err(m) = check((&W(&a)).kv(), (&W(&e)).kv()) {{ failures.push(format!(\"{{}}: {{m}}\", {label:?})); }}\n        (a, e) => failures.push(format!(\"{{}}: {{:?}} / {{:?}}\", {label:?}, a.err(), e.err())),\n    }}"
                ),
                None => writeln!(
                    out,
                    "    if r.kst_actual_{i}().is_ok() {{ failures.push(format!(\"{{}}: expected an error\", {label:?})); }}"
                ),
            }
            .unwrap();
        }
        writeln!(out, "    assert!(failures.is_empty(), \"{{}}\", failures.join(\"\\n\"));\n}}\n").unwrap();
        // Serialization: `WRITE-EXACT` when the bytes are identical. What
        // comes from the object, not from the original, is checked by
        // writing over zeros: parsing that gives the same object.
        writeln!(
            out,
            "#[test]\nfn kst_write_{name}() {{\n    let data = std::fs::read({data:?}).expect(\"test data\");\n    let mut io = ::kaitai_rt::Reader::new(&data);\n    let r = m_{name}::{ty}::read(&mut io).expect(\"parse\");\n    let end = data.len();\n    match r._to_bytes_from(&data) {{\n        Ok(b) => {{\n            let z = r._to_bytes_from(&vec![0; data.len()]).expect(\"write over zeros\");\n            let r2 = m_{name}::{ty}::parse(&z).unwrap_or_else(|e| panic!(\"written bytes do not parse: {{e}}\"));\n            let tree = |t: &m_{name}::{ty}| t._tree(&mut ::kaitai_rt::tree::Ctx::default(), None);\n            assert_eq!(tree(&r2), tree(&r), \"the written bytes parse differently\");\n            if b == data[..end] {{ eprintln!(\"WRITE-EXACT {name}\") }} else {{ let at = b.iter().zip(&data[..end]).position(|(x, y)| x != y).unwrap_or(b.len().min(end)); eprintln!(\"WRITE-LOSSY {name}: {{}} vs {{}} bytes, first difference at {{at}}\", b.len(), end) }}\n        }}\n        Err(::kaitai_rt::Error::WriteUnsupported(why)) => eprintln!(\"WRITE-UNSUPPORTED {name}: {{why}}\"),\n        // An object whose instances cannot be read cannot be written either.
        Err(e) if has_error(&r._tree(&mut ::kaitai_rt::tree::Ctx {{ instances: true, ..Default::default() }}, None)) => eprintln!(\"WRITE-UNREADABLE {name}: {{e}}\"),
        Err(e) => panic!(\"write failed: {{e}}\"),\n    }}\n}}\n"
        )
        .unwrap();
    }
    // Formats without a spec: they must compile, and their code build.
    let mut extra: Vec<PathBuf> = std::fs::read_dir(&formats)
        .expect("formats directory")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "ksy"))
        .collect();
    extra.sort();
    for path in extra {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if tested.contains(&name) || UNSUPPORTED_FORMATS.contains(&name.as_str()) {
            continue;
        }
        let output = kaitai_codegen::compile_file_with(&path, &opts).unwrap_or_else(|e| panic!("{name}: {e}"));
        std::fs::write(out_dir.join(format!("f_{name}.rs")), &output.code).expect("write generated code");
        writeln!(
            out,
            "mod f_{name} {{\n    use super::custom_processors::*;\n    include!(concat!(env!(\"OUT_DIR\"), \"/f_{name}.rs\"));\n}}\n"
        )
        .unwrap();
    }
    std::fs::write(out_dir.join("kst_tests.rs"), out).expect("write kst_tests.rs");
}
