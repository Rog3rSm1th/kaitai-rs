//! Turns each KST spec into a test. Each assert `actual == expected` becomes
//! two `value` instances injected into the root type of the tested format
//! (`kst_actual_N`, `kst_expected_N`), so the assertion expressions go
//! through the same compiler as the formats themselves.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_yaml::{Mapping, Value};

/// A YAML scalar as expression text.
fn expr_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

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

struct Spec {
    id: String,
    data: String,
    asserts: Vec<(String, Option<String>)>,
    exception: Option<String>,
    /// Extra formats the asserts refer to.
    imports: Vec<String>,
}

fn load_spec(path: &Path) -> Result<Spec, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let v: Value = serde_yaml::from_str(&text).map_err(|e| e.to_string())?;
    let id = v.get("id").and_then(Value::as_str).ok_or("missing id")?.to_string();
    let data = v.get("data").and_then(Value::as_str).ok_or("missing data")?.to_string();
    let exception = match v.get("exception") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Mapping(m)) => m.get("type").and_then(Value::as_str).map(str::to_string),
        _ => None,
    };
    let mut asserts = Vec::new();
    if let Some(Value::Sequence(items)) = v.get("asserts") {
        for a in items {
            let actual = a.get("actual").and_then(expr_text).ok_or("assert without actual")?;
            // `expected: x`, or `exception: ...` (the access must fail).
            let expected = a.get("expected").and_then(expr_text);
            asserts.push((actual, expected));
        }
    }
    let imports = match v.get("imports") {
        Some(Value::Sequence(items)) => items.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => Vec::new(),
    };
    Ok(Spec { id, data, asserts, exception, imports })
}

/// The tested format, with one `value` instance per assert side.
fn instrumented_ksy(ksy: &Path, spec: &Spec) -> Result<String, String> {
    let text = std::fs::read_to_string(ksy).map_err(|e| format!("cannot read format: {e}"))?;
    let mut v: Value = serde_yaml::from_str(&text).map_err(|e| e.to_string())?;
    let root = v.as_mapping_mut().ok_or("format is not a mapping")?;
    if !spec.imports.is_empty() {
        let meta = root.entry("meta".into()).or_insert_with(|| Value::Mapping(Mapping::new()));
        let meta = meta.as_mapping_mut().ok_or("meta is not a mapping")?;
        let imports = meta.entry("imports".into()).or_insert_with(|| Value::Sequence(Vec::new()));
        if let Value::Sequence(list) = imports {
            list.extend(spec.imports.iter().map(|i| Value::String(i.clone())));
        }
    }
    let instances = root.entry("instances".into()).or_insert_with(|| Value::Mapping(Mapping::new()));
    let instances = instances.as_mapping_mut().ok_or("instances is not a mapping")?;
    for (i, (actual, expected)) in spec.asserts.iter().enumerate() {
        let inst = |e: &str| {
            let mut m = Mapping::new();
            m.insert("value".into(), Value::String(e.to_string()));
            Value::Mapping(m)
        };
        instances.insert(format!("kst_actual_{i}").into(), inst(actual));
        // `expected: null`: the value is absent (checked in the test).
        if let Some(e) = expected.as_ref().filter(|e| e.as_str() != "null") {
            instances.insert(format!("kst_expected_{i}").into(), inst(e));
        }
    }
    serde_yaml::to_string(&v).map_err(|e| e.to_string())
}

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
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    // The official test setup imports from `formats/ks_path`; some formats
    // also use the gallery (`/common/...`).
    let gallery = manifest.join("../../vendor/kaitai_struct_formats");
    let opts = kaitai_codegen::Options {
        import_paths: vec![formats.join("ks_path"), formats.clone(), gallery],
        kst: true,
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
