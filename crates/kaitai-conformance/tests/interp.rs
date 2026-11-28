//! The official KST specs, run through the `.ksy` interpreter
//! (`kaitai_codegen::interpret`) instead of compiled parsers: the asserts are
//! `value` instances evaluated by the interpreter itself.

use std::path::{Path, PathBuf};

use kaitai_rt::tree::{Ctx, FieldKind, Value};

mod kst {
    use std::path::Path;
    include!("../kst_spec.rs");
}
use kst::{instrumented_ksy, load_spec};

/// Specs the interpreter does not pass, with the reason.
const KNOWN_FAILURES: &[(&str, &str)] = &[
    ("process_custom", CUSTOM),
    ("process_custom_no_args", CUSTOM),
    ("process_repeat_usertype_dynarg_custom", CUSTOM),
    ("process_term_struct", CUSTOM),
];
const CUSTOM: &str = "custom processors are user code: an interpreter cannot run them";

/// Numbers compare across int/float, enums by value.
fn same(a: &Value, b: &Value) -> bool {
    let num = |v: &Value| match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        Value::Enum { value, .. } => Some(*value as f64),
        _ => None,
    };
    match (a, b) {
        (Value::List(x), Value::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b)),
        (Value::Bytes { head: x, .. }, Value::Bytes { head: y, .. }) => x == y,
        // A byte array literal compared with an array of integers.
        (Value::Bytes { head, .. }, Value::List(l)) | (Value::List(l), Value::Bytes { head, .. }) => {
            head.len() == l.len() && head.iter().zip(l).all(|(b, v)| num(v) == Some(f64::from(*b)))
        }
        _ => match (num(a), num(b)) {
            (Some(x), Some(y)) => (x - y).abs() <= 1e-6 * x.abs().max(1.0),
            _ => a == b,
        },
    }
}

/// Runs one spec; `Err` explains the failure.
fn run(path: &Path, root: &Path) -> Result<(), String> {
    let spec = load_spec(path)?;
    let formats = root.join("formats");
    let ksy_path = formats.join(format!("{}.ksy", spec.id));
    let ksy = instrumented_ksy(&ksy_path, &spec)?;
    let data = std::fs::read(root.join("src").join(&spec.data)).map_err(|e| format!("test data: {e}"))?;
    let gallery = root.join("../kaitai_struct_formats");
    let opts = kaitai_codegen::Options {
        import_paths: vec![formats.join("ks_path"), formats.clone(), gallery],
        ..Default::default()
    };
    let mut ctx = Ctx { instances: true, max_bytes: usize::MAX, depth: 8, ..Ctx::default() };
    let out = kaitai_codegen::interpret(&ksy, Some(&ksy_path), &data, &opts, &mut ctx).map_err(|e| e.to_string())?;
    if let Some(exc) = &spec.exception {
        return match out.error {
            Some(_) => Ok(()),
            None => Err(format!("expected {exc}, parsing succeeded")),
        };
    }
    // In `ks-debug` mode, a partially parsed object is still checked.
    let debug = ksy.contains("ks-debug: true");
    if let (Some(e), false) = (&out.error, debug) {
        return Err(format!("parse failed: {e}"));
    }
    let Value::Struct(s) = &out.tree else { return Err("no root struct".into()) };
    let inst = |name: String| {
        s.fields.iter().find(|f| f.kind == FieldKind::Instance && f.name == name).map(|f| f.value.clone())
    };
    let mut failures = Vec::new();
    for (i, (actual, expected)) in spec.asserts.iter().enumerate() {
        let a = inst(format!("kst_actual_{i}")).unwrap_or(Value::Error("missing".into()));
        let ok = match expected.as_deref() {
            None => matches!(a, Value::Error(_)),
            Some("null") => matches!(a, Value::Null) || matches!(&a, Value::Error(e) if e.contains("absent")),
            Some(_) => match inst(format!("kst_expected_{i}")) {
                Some(e) => same(&a, &e),
                None => false,
            },
        };
        if !ok {
            let e = inst(format!("kst_expected_{i}"));
            failures.push(format!("`{actual}`: {a:?} / expected {e:?}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

#[test]
fn kst_specs_through_the_interpreter() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vendor/kaitai_struct_tests");
    let mut specs: Vec<PathBuf> = std::fs::read_dir(root.join("spec/ks"))
        .expect("vendor/kaitai_struct_tests is missing: run `git submodule update --init`")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "kst"))
        .collect();
    specs.sort();
    let mut failed = Vec::new();
    for path in &specs {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        // Interpreting a recursive spec can go deep.
        let (p, r) = (path.clone(), root.clone());
        let res = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || run(&p, &r))
            .unwrap()
            .join()
            .unwrap_or_else(|_| Err("panicked".into()));
        match (res, KNOWN_FAILURES.iter().find(|(n, _)| *n == name)) {
            (Ok(()), Some(_)) => failed.push(format!("{name}: passes now, remove it from KNOWN_FAILURES")),
            (Err(e), None) => failed.push(format!("{name}: {e}")),
            _ => {}
        }
    }
    let passed = specs.len() - failed.len() - KNOWN_FAILURES.len();
    eprintln!("interpreter: {passed}/{} KST specs pass", specs.len());
    assert!(failed.is_empty(), "{} failures:\n{}", failed.len(), failed.join("\n"));
}
