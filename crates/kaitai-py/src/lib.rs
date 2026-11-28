//! Python bindings (`import kaitai_rs`): the gallery parsers compiled by
//! kaitai-rs, and the `.ksy` interpreter. Parsed objects are
//! `types.SimpleNamespace` trees: `img.ihdr.width`.

use std::path::Path;

use kaitai_rt::tree::{Ctx, FieldKind, Value};
use pyo3::create_exception;
use pyo3::exceptions::PyException;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList};

create_exception!(kaitai_rs, ParseError, PyException, "The data does not match the format.");
create_exception!(kaitai_rs, SpecError, PyException, "The .ksy spec is invalid or unsupported.");

/// An enum value: its Kaitai name (`None` when unknown) and its integer.
/// Compares equal to its name and to its value.
#[pyclass(module = "kaitai_rs", frozen)]
struct EnumValue {
    #[pyo3(get)]
    name: Option<&'static str>,
    #[pyo3(get)]
    value: i64,
}

#[pymethods]
impl EnumValue {
    fn __repr__(&self) -> String {
        match self.name {
            Some(n) => format!("<{n}: {}>", self.value),
            None => format!("<unknown: {}>", self.value),
        }
    }
    fn __int__(&self) -> i64 {
        self.value
    }
    fn __index__(&self) -> i64 {
        self.value
    }
    fn __hash__(&self) -> u64 {
        self.value as u64
    }
    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        if let Ok(o) = other.downcast::<EnumValue>() {
            return o.get().value == self.value;
        }
        if let Ok(s) = other.extract::<String>() {
            return self.name == Some(s.as_str());
        }
        other.extract::<i64>().is_ok_and(|v| v == self.value)
    }
}

fn ctx(instances: bool, data: &[u8]) -> Ctx {
    let mut c = Ctx { instances, depth: u32::MAX, max_bytes: usize::MAX, ..Ctx::default() };
    c.set_data(data);
    c
}

/// A tree value as Python objects.
fn to_py(py: Python<'_>, v: &Value, ns: &Bound<'_, PyAny>) -> PyResult<PyObject> {
    Ok(match v {
        Value::Int(i) => i.into_pyobject(py)?.into_any().unbind(),
        Value::Float(f) => f.into_pyobject(py)?.into_any().unbind(),
        Value::Bool(b) => b.into_pyobject(py)?.to_owned().into_any().unbind(),
        Value::Str(s) => s.into_pyobject(py)?.into_any().unbind(),
        Value::Bytes { head, .. } => PyBytes::new(py, head).into_any().unbind(),
        Value::Enum { name, value } => Py::new(py, EnumValue { name: *name, value: *value })?.into_any(),
        Value::List(items) => {
            let l = PyList::empty(py);
            for it in items {
                l.append(to_py(py, it, ns)?)?;
            }
            l.into_any().unbind()
        }
        Value::Struct(s) => {
            let fields = PyDict::new(py);
            let spans = PyDict::new(py);
            let errors = PyDict::new(py);
            for f in &s.fields {
                // A processed field: the parsed value replaces the bytes.
                let value = match &f.value {
                    Value::Error(e) => {
                        errors.set_item(f.name, e)?;
                        py.None()
                    }
                    v => to_py(py, v, ns)?,
                };
                fields.set_item(f.name, value)?;
                if let (Some((a, b)), false) = (f.span, f.kind == FieldKind::Processed) {
                    spans.set_item(f.name, (a, b))?;
                }
            }
            fields.set_item("_type", s.type_name)?;
            fields.set_item("_span", s.span)?;
            fields.set_item("_spans", spans)?;
            fields.set_item("_errors", errors)?;
            ns.call((), Some(&fields))?.unbind()
        }
        Value::Null | Value::Truncated | Value::NeedsContext | Value::More(_) | Value::Error(_) => py.None(),
    })
}

fn namespace(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    py.import("types")?.getattr("SimpleNamespace")
}

/// The gallery formats: `[{"id", "title", "path", "extensions"}]`.
#[pyfunction]
fn formats(py: Python<'_>) -> PyResult<Bound<'_, PyList>> {
    let l = PyList::empty(py);
    for f in kaitai_formats::FORMATS {
        let d = PyDict::new(py);
        d.set_item("id", f.id)?;
        d.set_item("title", f.title)?;
        d.set_item("path", f.path)?;
        d.set_item("extensions", f.extensions.to_vec())?;
        l.append(d)?;
    }
    Ok(l)
}

/// Ids of the gallery formats `data` may be in, most likely first.
#[pyfunction]
#[pyo3(signature = (data, filename = None))]
fn detect(data: &[u8], filename: Option<&str>) -> Vec<&'static str> {
    let ext = filename.and_then(|n| Path::new(n).extension()).and_then(|e| e.to_str()).unwrap_or("");
    kaitai_formats::candidates(ext, data).iter().map(|f| f.id).collect()
}

/// Parses `data` with a gallery format (`format`, or detected from
/// `filename` and the data). `instances=True` also evaluates instances.
#[pyfunction]
#[pyo3(signature = (data, format = None, filename = None, instances = false))]
fn parse(
    py: Python<'_>,
    data: &[u8],
    format: Option<&str>,
    filename: Option<&str>,
    instances: bool,
) -> PyResult<PyObject> {
    let tried = match format {
        Some(id) => {
            vec![kaitai_formats::find(id).ok_or_else(|| ParseError::new_err(format!("unknown format `{id}`")))?]
        }
        None => detect(data, filename).into_iter().filter_map(kaitai_formats::find).collect(),
    };
    if tried.is_empty() {
        return Err(ParseError::new_err("no format matches the file name or the data"));
    }
    let mut errors = Vec::new();
    for f in tried {
        match (f.parse)(data, &mut ctx(instances, data)) {
            Ok(tree) => return to_py(py, &tree, &namespace(py)?),
            Err(e) => errors.push(format!("{}: {e}", f.id)),
        }
    }
    Err(ParseError::new_err(errors.join("; ")))
}

/// Parses `data` with a `.ksy` spec (its source). Imports are looked up in
/// `import_paths`, then in the gallery. Raises `SpecError` for an invalid
/// spec, and `ParseError` when the data does not match (its `partial`
/// attribute holds what was read, `offset` where it stopped).
#[pyfunction]
#[pyo3(signature = (ksy, data, instances = false, import_paths = Vec::new()))]
fn interpret(py: Python<'_>, ksy: &str, data: &[u8], instances: bool, import_paths: Vec<String>) -> PyResult<PyObject> {
    let mut opts = kaitai_codegen::Options { files: kaitai_formats::gallery_files(), ..Default::default() };
    opts.import_paths = import_paths.into_iter().map(Into::into).collect();
    opts.import_paths.push("/gallery".into());
    let out = kaitai_codegen::interpret(ksy, None, data, &opts, &mut ctx(instances, data))
        .map_err(|e| SpecError::new_err(e.to_string()))?;
    let tree = to_py(py, &out.tree, &namespace(py)?)?;
    match out.error {
        None => Ok(tree),
        Some(e) => {
            let err = ParseError::new_err(e);
            let value = err.value(py);
            value.setattr("partial", tree)?;
            value.setattr("offset", out.error_at)?;
            Err(err)
        }
    }
}

#[pymodule]
fn kaitai_rs(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(formats, m)?)?;
    m.add_function(wrap_pyfunction!(detect, m)?)?;
    m.add_function(wrap_pyfunction!(parse, m)?)?;
    m.add_function(wrap_pyfunction!(interpret, m)?)?;
    m.add_class::<EnumValue>()?;
    m.add("ParseError", m.py().get_type::<ParseError>())?;
    m.add("SpecError", m.py().get_type::<SpecError>())?;
    Ok(())
}
