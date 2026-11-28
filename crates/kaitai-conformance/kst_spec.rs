// KST specs: loading, and instrumentation of the tested format (included by
// build.rs and tests/interp.rs, which import `std::path::Path`).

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

pub(crate) struct Spec {
    pub(crate) id: String,
    pub(crate) data: String,
    pub(crate) asserts: Vec<(String, Option<String>)>,
    pub(crate) exception: Option<String>,
    /// Extra formats the asserts refer to.
    pub(crate) imports: Vec<String>,
}

pub(crate) fn load_spec(path: &Path) -> Result<Spec, String> {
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
pub(crate) fn instrumented_ksy(ksy: &Path, spec: &Spec) -> Result<String, String> {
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
