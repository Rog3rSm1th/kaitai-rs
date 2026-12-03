//! WebAssembly interface of the gallery formats, used by `web/`.
//!
//! A plain C ABI, so that no binding generator is needed: the page copies
//! its inputs into memory obtained from [`kaitai_alloc`], calls a function,
//! and reads the JSON result at [`kaitai_result_ptr`] /
//! [`kaitai_result_len`].

use std::cell::RefCell;

use std::fmt::Write as _;

use kaitai_rt::tree::{json_str, Ctx};

thread_local! {
    static RESULT: RefCell<String> = const { RefCell::new(String::new()) };
}

fn set_result(s: String) {
    RESULT.with(|r| *r.borrow_mut() = s);
}

/// Allocates `len` bytes for an input.
#[no_mangle]
pub extern "C" fn kaitai_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// Frees memory obtained from [`kaitai_alloc`].
///
/// # Safety
/// `ptr` and `len` must come from one call to `kaitai_alloc`.
#[no_mangle]
pub unsafe extern "C" fn kaitai_free(ptr: *mut u8, len: usize) {
    drop(unsafe { Vec::from_raw_parts(ptr, 0, len.max(1)) });
}

/// Address of the last result.
#[no_mangle]
pub extern "C" fn kaitai_result_ptr() -> *const u8 {
    RESULT.with(|r| r.borrow().as_ptr())
}

/// Length of the last result.
#[no_mangle]
pub extern "C" fn kaitai_result_len() -> usize {
    RESULT.with(|r| r.borrow().len())
}

/// Lists the formats as JSON: `[{"id", "title", "path", "extensions"}]`.
#[no_mangle]
pub extern "C" fn kaitai_formats() {
    set_result(formats_json());
}

/// Parses a file and stores the result as JSON (see [`parse_json`]).
///
/// # Safety
/// The pointers must be valid for their lengths (`format` may be empty).
#[no_mangle]
pub unsafe extern "C" fn kaitai_parse(
    data: *const u8,
    data_len: usize,
    name: *const u8,
    name_len: usize,
    format: *const u8,
    format_len: usize,
    instances: u32,
) {
    let data = unsafe { slice(data, data_len) };
    let name = String::from_utf8_lossy(unsafe { slice(name, name_len) });
    let format = String::from_utf8_lossy(unsafe { slice(format, format_len) });
    set_result(parse_json(data, &name, &format, instances != 0));
}

/// What is inside the data (`kaitai_formats::scan`): `{"found": [...],
/// "stopped_at": offset | null}`, with `{"offset", "len", "id", "title", "path", "inflated"}` (`path`: of the
/// gallery spec, or null for zlib streams; `inflated` for compressed ones).
///
/// # Safety
/// The pointer must be valid for its length.
#[no_mangle]
pub unsafe extern "C" fn kaitai_scan(data: *const u8, data_len: usize) {
    set_result(scan_json(unsafe { slice(data, data_len) }));
}

fn scan_json(data: &[u8]) -> String {
    let scan = kaitai_formats::scan(data);
    let mut out = String::from("{\"found\":[");
    for (i, e) in scan.found.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"offset\":{},\"len\":{},\"id\":", e.offset, e.len);
        json_str(e.id, &mut out);
        out.push_str(",\"title\":");
        match e.format.and_then(|f| f.title) {
            Some(t) => json_str(t, &mut out),
            None => out.push_str("null"),
        }
        out.push_str(",\"path\":");
        match e.format {
            Some(f) => json_str(f.path, &mut out),
            None => out.push_str("null"),
        }
        match e.inflated {
            Some(n) => {
                let _ = write!(out, ",\"inflated\":{n}}}");
            }
            None => out.push_str(",\"inflated\":null}"),
        }
    }
    let _ = write!(out, "],\"stopped_at\":{}}}", scan.stopped_at.map_or("null".into(), |n| n.to_string()));
    out
}

/// The `.ksy` source of a gallery file (`image/png.ksy`), or nothing.
///
/// # Safety
/// The pointer must be valid for its length.
#[no_mangle]
pub unsafe extern "C" fn kaitai_source(path: *const u8, path_len: usize) {
    let path = String::from_utf8_lossy(unsafe { slice(path, path_len) });
    set_result(kaitai_formats::source(&path).unwrap_or("").to_string());
}

/// Parses data with a `.ksy` source (see [`interpret_json`]).
///
/// # Safety
/// The pointers must be valid for their lengths.
#[no_mangle]
pub unsafe extern "C" fn kaitai_interpret(
    ksy: *const u8,
    ksy_len: usize,
    path: *const u8,
    path_len: usize,
    data: *const u8,
    data_len: usize,
    instances: u32,
) {
    let ksy = String::from_utf8_lossy(unsafe { slice(ksy, ksy_len) });
    let path = String::from_utf8_lossy(unsafe { slice(path, path_len) });
    set_result(interpret_json(&ksy, &path, unsafe { slice(data, data_len) }, instances != 0));
}

/// Evaluates an expression in the structs of a type (see
/// [`interpret_json_eval`]).
///
/// # Safety
/// The pointers must be valid for their lengths.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn kaitai_eval(
    ksy: *const u8,
    ksy_len: usize,
    path: *const u8,
    path_len: usize,
    ty: *const u8,
    ty_len: usize,
    expr: *const u8,
    expr_len: usize,
    data: *const u8,
    data_len: usize,
    instances: u32,
) {
    let [ksy, path, ty, expr] = [(ksy, ksy_len), (path, path_len), (ty, ty_len), (expr, expr_len)]
        .map(|(p, n)| String::from_utf8_lossy(unsafe { slice(p, n) }));
    let data = unsafe { slice(data, data_len) };
    set_result(interpret_json_eval(&ksy, &path, data, instances != 0, Some((&ty, &expr))));
}

/// The Rust parser generated for a `.ksy` source (see [`compile_json`]).
///
/// # Safety
/// The pointers must be valid for their lengths.
#[no_mangle]
pub unsafe extern "C" fn kaitai_compile(ksy: *const u8, ksy_len: usize, path: *const u8, path_len: usize) {
    let ksy = String::from_utf8_lossy(unsafe { slice(ksy, ksy_len) });
    let path = String::from_utf8_lossy(unsafe { slice(path, path_len) });
    set_result(compile_json(&ksy, &path));
}

/// Completion at a position of a spec: `{"start": column, "items": [{"label",
/// "detail"}]}`.
///
/// # Safety
/// The pointer must be valid for its length.
#[no_mangle]
pub unsafe extern "C" fn kaitai_complete(ksy: *const u8, ksy_len: usize, line: usize, col: usize) {
    let ksy = String::from_utf8_lossy(unsafe { slice(ksy, ksy_len) });
    let c = kaitai_lsp::complete(&ksy, line, col);
    let mut out = format!("{{\"start\":{},\"items\":[", c.start);
    for (i, item) in c.items.iter().enumerate() {
        out.push_str(if i > 0 { ",{\"label\":" } else { "{\"label\":" });
        json_str(&item.label, &mut out);
        out.push_str(",\"detail\":");
        json_str(&item.detail, &mut out);
        out.push('}');
    }
    out.push_str("]}");
    set_result(out);
}

/// Documentation of the word at a position of a spec: a JSON string or null.
///
/// # Safety
/// The pointer must be valid for its length.
#[no_mangle]
pub unsafe extern "C" fn kaitai_hover(ksy: *const u8, ksy_len: usize, line: usize, col: usize) {
    let ksy = String::from_utf8_lossy(unsafe { slice(ksy, ksy_len) });
    let mut out = String::new();
    match kaitai_lsp::hover(&ksy, line, col) {
        Some(doc) => json_str(&doc, &mut out),
        None => out.push_str("null"),
    }
    set_result(out);
}

/// Leads in data no spec describes (`kaitai_formats::hints`), by kind:
/// `{"sections": [{"kind", "title", "hints": [{"start", "end", "text"}]}],
/// "looked_at": bytes}`.
///
/// # Safety
/// The pointer must be valid for its length.
#[no_mangle]
pub unsafe extern "C" fn kaitai_hints(data: *const u8, data_len: usize) {
    set_result(hints_json(unsafe { slice(data, data_len) }));
}

fn hints_json(data: &[u8]) -> String {
    use kaitai_formats::HintKind;
    let found = kaitai_formats::hints(data);
    let mut out = String::from("{\"sections\":[");
    let mut first = true;
    for kind in HintKind::ALL {
        let mut hints = found.iter().filter(|h| h.kind == kind).peekable();
        if hints.peek().is_none() {
            continue;
        }
        out.push_str(if first { "{\"kind\":\"" } else { ",{\"kind\":\"" });
        first = false;
        out.push_str(kind.as_str());
        out.push_str("\",\"title\":");
        json_str(kind.title(), &mut out);
        out.push_str(",\"hints\":[");
        for (i, h) in hints.enumerate() {
            let _ = write!(
                out,
                "{}{{\"start\":{},\"end\":{},\"text\":",
                if i > 0 { "," } else { "" },
                h.range.start,
                h.range.end
            );
            json_str(&h.text, &mut out);
            out.push('}');
        }
        out.push_str("]}");
    }
    let _ = write!(out, "],\"looked_at\":{}}}", data.len().min(kaitai_formats::hints::MAX));
    out
}

/// Where things are declared in a spec (`kaitai_lsp::outline`): `{"id": name
/// | null, "symbols": [{"path": [type names], "name", "kind", "line", "end",
/// "col"}]}`.
///
/// # Safety
/// The pointer must be valid for its length.
#[no_mangle]
pub unsafe extern "C" fn kaitai_outline(ksy: *const u8, ksy_len: usize) {
    let ksy = String::from_utf8_lossy(unsafe { slice(ksy, ksy_len) });
    set_result(outline_json(&ksy));
}

fn outline_json(ksy: &str) -> String {
    let o = kaitai_lsp::outline(ksy);
    let mut out = String::from("{\"id\":");
    match &o.id {
        Some(id) => json_str(id, &mut out),
        None => out.push_str("null"),
    }
    out.push_str(",\"symbols\":[");
    for (i, s) in o.symbols.iter().enumerate() {
        out.push_str(if i > 0 { ",{\"path\":[" } else { "{\"path\":[" });
        for (j, p) in s.path.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            json_str(p, &mut out);
        }
        out.push_str("],\"name\":");
        json_str(&s.name, &mut out);
        let _ =
            write!(out, ",\"kind\":\"{}\",\"line\":{},\"end\":{},\"col\":{}}}", s.kind.as_str(), s.line, s.end, s.col);
    }
    out.push_str("]}");
    out
}

/// Checksums and sizes to update (`kaitai_formats::checksums`): `[{"offset",
/// "bytes": [...], "what"}]`.
///
/// # Safety
/// The pointers must be valid for their lengths.
#[no_mangle]
pub unsafe extern "C" fn kaitai_checksums(data: *const u8, data_len: usize, id: *const u8, id_len: usize) {
    let id = String::from_utf8_lossy(unsafe { slice(id, id_len) });
    let mut out = String::from("[");
    for (i, c) in kaitai_formats::checksums(&id, unsafe { slice(data, data_len) }).iter().enumerate() {
        let sep = if i > 0 { "," } else { "" };
        let _ = write!(out, "{sep}{{\"offset\":{},\"bytes\":{:?},\"what\":", c.offset, c.bytes);
        json_str(&c.what, &mut out);
        out.push('}');
    }
    out.push(']');
    set_result(out);
}

/// # Safety
/// `p` must be valid for `n` bytes (or `n` is 0).
unsafe fn slice<'a>(p: *const u8, n: usize) -> &'a [u8] {
    if n == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(p, n) }
    }
}

/// Where the user's own files are (see [`set_files`]).
const USER: &str = "/user";

thread_local! {
    /// The gallery and the user's files, for imports.
    static OPTIONS: RefCell<kaitai_codegen::Options> = RefCell::new(kaitai_codegen::Options {
        import_paths: vec!["/gallery".into(), USER.into()],
        files: kaitai_formats::gallery_files(),
        ..Default::default()
    });
}

/// Sets the user's own `.ksy` files, importable by name from any spec
/// (`imports: [common]` finds `/user/common.ksy`): `files` is pairs of name
/// and source, each followed by a NUL. They replace those set before.
pub fn set_files(files: &str) {
    let mut parts = files.split('\0');
    OPTIONS.with(|o| {
        let mut o = o.borrow_mut();
        o.files.retain(|p, _| !p.starts_with(USER));
        while let (Some(name), Some(src)) = (parts.next(), parts.next()) {
            if !name.is_empty() {
                o.files.insert(std::path::Path::new(USER).join(name), src.to_string());
            }
        }
    });
}

/// See [`set_files`].
///
/// # Safety
/// The pointer must be valid for its length.
#[no_mangle]
pub unsafe extern "C" fn kaitai_set_files(files: *const u8, len: usize) {
    set_files(&String::from_utf8_lossy(unsafe { slice(files, len) }));
}

/// Interprets `ksy` (at `path`, e.g. `/gallery/image/png.ksy`, for relative
/// imports) on `data`. Result: `{"tree": node, "error": msg | null,
/// "error_at": offset | null, "error_field": [type, id] | null, "warnings":
/// [...]}`, or `{"spec_error": msg,
/// "line": n | null}` when the spec is invalid.
pub fn interpret_json(ksy: &str, path: &str, data: &[u8], instances: bool) -> String {
    interpret_json_eval(ksy, path, data, instances, None)
}

/// [`interpret_json`], with an expression evaluated in the structs of a type
/// (`(type, expr)`, see `kaitai_codegen::interpret_eval`): its value is the
/// field `kaitai_rs_eval` of these structs (instances are evaluated).
pub fn interpret_json_eval(ksy: &str, path: &str, data: &[u8], instances: bool, eval: Option<(&str, &str)>) -> String {
    let instances = instances || eval.is_some();
    let mut ctx = Ctx { instances, max_bytes: 256, max_items: 2000, max_nodes: 200_000, ..Ctx::default() };
    let path = (!path.is_empty()).then(|| std::path::Path::new(path));
    let r = OPTIONS.with(|o| match eval {
        None => kaitai_codegen::interpret(ksy, path, data, &o.borrow(), &mut ctx),
        Some((ty, expr)) => kaitai_codegen::interpret_eval(ksy, path, data, &o.borrow(), &mut ctx, ty, expr),
    });
    let mut out = String::new();
    match r {
        Err(e) => spec_error(&e, &mut out),
        Ok(i) => {
            out.push_str("{\"tree\":");
            out.push_str(&i.tree.to_json());
            out.push_str(",\"error\":");
            match &i.error {
                Some(e) => json_str(e, &mut out),
                None => out.push_str("null"),
            }
            let _ = write!(out, ",\"error_at\":{}", i.error_at.map_or("null".into(), |p| p.to_string()));
            out.push_str(",\"error_field\":");
            match &i.error_field {
                Some((ty, id)) => {
                    out.push('[');
                    json_str(ty, &mut out);
                    out.push(',');
                    json_str(id, &mut out);
                    out.push(']');
                }
                None => out.push_str("null"),
            }
            warnings(&i.warnings, &mut out);
        }
    }
    out
}

/// Compiles `ksy` (at `path`, for relative imports) to Rust, with the
/// default options, as `build.rs` does. Result: `{"code": "...", "warnings":
/// [...]}`, or `{"spec_error": msg, "line": n | null}`.
pub fn compile_json(ksy: &str, path: &str) -> String {
    let r = OPTIONS.with(|o| match path {
        "" => kaitai_codegen::compile_str_with(ksy, &o.borrow()),
        p => kaitai_codegen::compile_str_at(ksy, std::path::Path::new(p), &o.borrow()),
    });
    let mut out = String::new();
    match r {
        Err(e) => spec_error(&e, &mut out),
        Ok(o) => {
            out.push_str("{\"code\":");
            json_str(&o.code, &mut out);
            warnings(&o.warnings, &mut out);
        }
    }
    out
}

fn spec_error(e: &kaitai_codegen::Error, out: &mut String) {
    let msg = e.to_string();
    out.push_str("{\"spec_error\":");
    json_str(&msg, out);
    // serde_yaml reports `at line N column M`.
    let line = msg.split("at line ").nth(1).and_then(|r| r.split(' ').next()?.parse::<u32>().ok());
    let _ = write!(out, ",\"line\":{}}}", line.map_or("null".into(), |l| l.to_string()));
}

/// The last member of a result: its warnings.
fn warnings(list: &[String], out: &mut String) {
    out.push_str(",\"warnings\":[");
    for (k, w) in list.iter().enumerate() {
        if k > 0 {
            out.push(',');
        }
        json_str(w, out);
    }
    out.push_str("]}");
}

pub fn formats_json() -> String {
    let mut out = String::from("[");
    for (i, f) in kaitai_formats::FORMATS.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        json_str(f.id, &mut out);
        out.push_str(",\"title\":");
        match f.title {
            Some(t) => json_str(t, &mut out),
            None => out.push_str("null"),
        }
        out.push_str(",\"path\":");
        json_str(f.path, &mut out);
        out.push_str(",\"extensions\":[");
        for (j, e) in f.extensions.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            json_str(e, &mut out);
        }
        out.push_str("]}");
    }
    out.push(']');
    out
}

/// Parses `data` with `format` (detected from the file name and the data
/// when empty). Result: `{"format": {...}, "tree": node}` (see
/// `kaitai_rt::tree::Value::to_json`) or `{"error": "...", "tried": [{"id",
/// "error"}]}`.
pub fn parse_json(data: &[u8], name: &str, format: &str, instances: bool) -> String {
    let tried = if format.is_empty() {
        let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        kaitai_formats::candidates(ext, data)
    } else {
        match kaitai_formats::find(format) {
            Some(f) => vec![f],
            None => return format!("{{\"error\":\"unknown format `{format}`\",\"tried\":[]}}"),
        }
    };
    let mut errors = String::new();
    for f in &tried {
        let mut ctx = Ctx { instances, max_bytes: 256, max_items: 2000, max_nodes: 200_000, ..Ctx::default() };
        match (f.parse)(data, &mut ctx) {
            Ok(tree) => {
                let mut out = String::from("{\"format\":{\"id\":");
                json_str(f.id, &mut out);
                out.push_str(",\"title\":");
                match f.title {
                    Some(t) => json_str(t, &mut out),
                    None => out.push_str("null"),
                }
                out.push_str(",\"path\":");
                json_str(f.path, &mut out);
                out.push_str("},\"tree\":");
                out.push_str(&tree.to_json());
                out.push('}');
                return out;
            }
            Err(e) => {
                if !errors.is_empty() {
                    errors.push(',');
                }
                errors.push_str("{\"id\":");
                json_str(f.id, &mut errors);
                errors.push_str(",\"error\":");
                json_str(&e.to_string(), &mut errors);
                errors.push('}');
            }
        }
    }
    let msg = if tried.is_empty() { "no format matches the file name or signature" } else { "not recognized" };
    format!("{{\"error\":\"{msg}\",\"tried\":[{errors}]}}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn compile_json() {
        let j = super::compile_json("meta: {id: t, endian: le}\nseq: [{id: n, type: u2}]", "");
        assert!(j.starts_with("{\"code\":") && j.contains("pub n: u16") && j.ends_with(",\"warnings\":[]}"), "{j}");
        // Imports come from the gallery.
        let j = super::compile_json(kaitai_formats::source("image/png.ksy").unwrap(), "/gallery/image/png.ksy");
        assert!(j.contains("pub struct Png<'a>"), "{j}");
        let j = super::compile_json("meta: {id: t}\nseq: [{id: n, type: nope}]", "");
        assert!(j.starts_with("{\"spec_error\":") && j.ends_with(",\"line\":null}"), "{j}");
    }

    #[test]
    fn hints_json() {
        let mut d = b"MYFMT\x09demo pack\0".to_vec();
        d.extend_from_slice(&[0; 9]);
        assert_eq!(
            super::hints_json(&d),
            r#"{"sections":[{"kind":"prefixed","title":"strings with their length before them (u1, u2 or u4):","hints":[{"start":5,"end":15,"text":"0x5: u1 9, then \"demo pack\""}]},{"kind":"terminated","title":"NUL-terminated strings:","hints":[{"start":6,"end":16,"text":"0x6: \"demo pack\" (9 bytes + NUL)"}]},{"kind":"run","title":"runs of one byte (padding?):","hints":[{"start":15,"end":25,"text":"0xf..0x19: 10 × 0x00"}]}],"looked_at":25}"#
        );
        assert_eq!(super::hints_json(&[1, 2]), r#"{"sections":[],"looked_at":2}"#);
    }

    #[test]
    fn outline_json() {
        assert_eq!(
            super::outline_json("meta:\n  id: t\nseq:\n  - id: \"a\"\n    type: u1\ntypes:\n  b:\n    instances:\n      c: {value: 1}\n"),
            r#"{"id":"t","symbols":[{"path":[],"name":"a","kind":"seq","line":3,"end":4,"col":2},{"path":[],"name":"b","kind":"type","line":6,"end":8,"col":2},{"path":["b"],"name":"c","kind":"instance","line":8,"end":8,"col":6}]}"#
        );
        assert_eq!(super::outline_json(""), r#"{"id":null,"symbols":[]}"#);
    }

    #[test]
    fn scan_json() {
        let mut data = vec![0u8; 64];
        data.extend_from_slice(b"GIF89a\x01\x00\x01\x00\x00\x00\x00\x3b");
        assert_eq!(
            super::scan_json(&data),
            r#"{"found":[{"offset":64,"len":14,"id":"gif","title":"GIF (Graphics Interchange Format) image file","path":"image/gif.ksy","inflated":null}],"stopped_at":null}"#
        );
    }

    #[test]
    fn png_json() {
        let mut png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13];
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]);
        png.extend_from_slice(&[0, 0, 0, 0]);
        png.extend_from_slice(&[0, 0, 0, 0]);
        png.extend_from_slice(b"IEND");
        png.extend_from_slice(&[0, 0, 0, 0]);
        let j = super::parse_json(&png, "a.png", "", false);
        assert!(j.starts_with("{\"format\":{\"id\":\"png\""), "{j}");
        assert!(
            j.contains("{\"name\":\"width\",\"kind\":\"seq\",\"ty\":\"u4be\",\"node\":{\"s\":[16,20],\"k\":\"int\",\"v\":\"1\"}}"),
            "{j}"
        );
        let j = super::parse_json(b"nothing", "a.xyz", "", false);
        assert!(j.starts_with("{\"error\":"), "{j}");
        // The interpreter, with a gallery spec (and its imports).
        let src = kaitai_formats::source("image/png.ksy").unwrap();
        let j = super::interpret_json(src, "/gallery/image/png.ksy", &png, true);
        assert!(j.starts_with("{\"tree\":{\"s\":[0,") && j.contains("\"error\":null"), "{j}");
        let j = super::interpret_json("meta: {id: t}\nseq:\n  - id: a\n    type: u4le\n", "", b"ab", false);
        assert!(j.contains("\"error\":\"unexpected end of stream") && j.contains("\"error_at\":0"), "{j}");
        assert!(j.contains("\"error_field\":[\"t\",\"a\"]"), "{j}");
        // The user's files, imported by name; replaced by the next ones.
        let main = "meta: {id: m, imports: [common]}\nseq:\n  - {id: h, type: common}\n";
        super::set_files("common.ksy\0meta: {id: common}\nseq:\n  - {id: a, type: u1}\n\0");
        let j = super::interpret_json(main, "", b"\x07", false);
        assert!(j.contains("\"error\":null") && j.contains("\"a\""), "{j}");
        super::set_files("");
        let j = super::interpret_json(main, "", b"\x07", false);
        assert!(j.starts_with("{\"spec_error\":"), "{j}");
        // An expression, in the structs of a type.
        let j = super::interpret_json_eval(
            "meta: {id: t}\nseq:\n  - {id: a, type: u1}\n",
            "",
            b"\x07",
            false,
            Some(("t", "a * 6")),
        );
        assert!(j.contains("\"kaitai_rs_eval\"") && j.contains("42"), "{j}");
        let j = super::interpret_json("meta: [", "", b"", false);
        assert!(j.starts_with("{\"spec_error\":") && j.contains("\"line\":1"), "{j}");
    }
}
