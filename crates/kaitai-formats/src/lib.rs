//! Every format of the official Kaitai Struct gallery, compiled by kaitai-rs
//! with `_tree` methods, and [`FORMATS`]: a registry to detect a file's
//! format and view it as a generic [`tree::Value`](kaitai_rt::tree::Value).

mod checksums;
pub mod hints;
mod scan;
pub mod text;
pub use checksums::{checksums, Checksum};
pub use hints::{hints, Hint, HintKind};
pub use scan::{inflate, scan, Embedded, Scan};

use kaitai_rt::tree::{Ctx, Value};
use kaitai_rt::Error;

/// A format of the registry.
#[derive(Debug, Clone, Copy)]
pub struct Format {
    /// `meta/id`, e.g. `png`.
    pub id: &'static str,
    /// Path of the `.ksy` in the gallery, e.g. `image/png.ksy`.
    pub path: &'static str,
    /// `meta/title`.
    pub title: Option<&'static str>,
    /// `meta/file-extension`.
    pub extensions: &'static [&'static str],
    /// Bytes the format starts with, if fixed.
    pub signature: Option<&'static [u8]>,
    /// Parses data and builds its tree.
    pub parse: fn(&[u8], &mut Ctx) -> Result<Value, Error>,
    /// Parses data and writes it back (when built with `KAITAI_WRITE=1`).
    pub write: Option<WriteFn>,
}

/// Parses data and serializes the result; the bytes no field describes are
/// those of the second argument.
pub type WriteFn = fn(&[u8], &[u8]) -> Result<Vec<u8>, Error>;

impl Format {
    /// Whether `ext` (without the dot) is one of the format's extensions.
    pub fn has_extension(&self, ext: &str) -> bool {
        self.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext))
    }

    /// Whether `data` starts with the format's signature: its fixed first
    /// bytes, or those of formats whose spec does not start with them (a ZIP
    /// starts with `PK\x03\x04`, a JPEG with `ff d8 ff`...).
    pub fn matches_signature(&self, data: &[u8]) -> bool {
        self.signature_len(data) > 0
    }

    /// How many bytes of `data` the signature matches (0: none): of two
    /// formats, the one that says more (`RIFF....WAVE` against `RIFF`).
    pub fn signature_len(&self, data: &[u8]) -> usize {
        let fixed = self.signature.filter(|s| data.starts_with(s)).map_or(0, <[u8]>::len);
        let extra =
            scan::EXTRA.iter().filter(|(s, id)| *id == self.id && data.starts_with(s)).map(|(s, _)| s.len()).max();
        // RIFF files say what they hold at offset 8.
        let riff = [("wav", b"WAVE"), ("avi", b"AVI "), ("webp", b"WEBP")]
            .iter()
            .any(|(id, form)| *id == self.id && data.starts_with(b"RIFF") && data.get(8..12) == Some(&form[..]));
        fixed.max(extra.unwrap_or(0)).max(if riff { 12 } else { 0 })
    }
}

/// Formats to try for a file, most likely first: matching extension and
/// signature, signature only, extension only. `ext` has no dot.
pub fn candidates(ext: &str, data: &[u8]) -> Vec<&'static Format> {
    let mut out: Vec<&Format> = Vec::new();
    let mut add = |pred: &dyn Fn(&Format) -> bool| {
        for f in FORMATS {
            if pred(f) && !out.iter().any(|o| o.id == f.id) {
                out.push(f);
            }
        }
    };
    add(&|f| f.has_extension(ext) && f.matches_signature(data));
    // Signature only: the longest first.
    let mut signed: Vec<&Format> = FORMATS.iter().filter(|f| f.matches_signature(data)).collect();
    signed.sort_by_key(|f| std::cmp::Reverse(f.signature_len(data)));
    for f in signed {
        if !out.iter().any(|o| o.id == f.id) {
            out.push(f);
        }
    }
    let mut add = |pred: &dyn Fn(&Format) -> bool| {
        for f in FORMATS {
            if pred(f) && !out.iter().any(|o| o.id == f.id) {
                out.push(f);
            }
        }
    };
    add(&|f| f.has_extension(ext));
    out
}

/// The `.ksy` source of a gallery file (`image/png.ksy`).
pub fn source(path: &str) -> Option<&'static str> {
    SOURCES.iter().find(|(p, _)| *p == path).map(|(_, s)| *s)
}

/// Options for `kaitai_codegen::interpret` where the gallery is available
/// for imports, as in-memory files under `/gallery`.
pub fn gallery_files() -> std::collections::BTreeMap<std::path::PathBuf, String> {
    SOURCES.iter().map(|(p, s)| (std::path::Path::new("/gallery").join(p), s.to_string())).collect()
}

/// The format with this id.
pub fn find(id: &str) -> Option<&'static Format> {
    FORMATS.iter().find(|f| f.id == id)
}

/// Where two trees of the same data differ (compiled parser vs `.ksy`
/// interpreter), ignoring what only one side can know: the byte ranges of
/// instances, values the compiled tree could not evaluate (`NeedsContext`),
/// and the wording of errors.
#[doc(hidden)]
pub fn tree_diff(a: &Value, b: &Value, path: &str) -> Option<String> {
    use kaitai_rt::tree::FieldKind;
    match (a, b) {
        (Value::NeedsContext, _) | (_, Value::NeedsContext) | (Value::Error(_), Value::Error(_)) => None,
        (Value::Struct(x), Value::Struct(y)) => {
            if x.type_name != y.type_name || x.span != y.span || x.fields.len() != y.fields.len() {
                return Some(format!(
                    "{path}: {} {:?} ({} fields) / {} {:?} ({} fields)",
                    x.type_name,
                    x.span,
                    x.fields.len(),
                    y.type_name,
                    y.span,
                    y.fields.len()
                ));
            }
            x.fields.iter().zip(&y.fields).find_map(|(f, g)| {
                let p = format!("{path}.{}", f.name);
                if f.name != g.name || f.kind != g.kind || (f.kind != FieldKind::Instance && f.span != g.span) {
                    return Some(format!("{p}: {:?} {:?} / {} {:?} {:?}", f.kind, f.span, g.name, g.kind, g.span));
                }
                tree_diff(&f.value, &g.value, &p)
            })
        }
        (Value::List(x), Value::List(y)) if x.len() == y.len() => {
            x.iter().zip(y).enumerate().find_map(|(i, (u, v))| tree_diff(u, v, &format!("{path}[{i}]")))
        }
        (Value::Float(x), Value::Float(y)) if x.is_nan() && y.is_nan() => None,
        _ if a == b => None,
        _ => Some(format!("{path}: {a:?} / {b:?}")),
    }
}

include!(concat!(env!("OUT_DIR"), "/formats.rs"));
