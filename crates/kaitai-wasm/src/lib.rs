//! WebAssembly interface of the gallery formats, used by `web/`.
//!
//! A plain C ABI, so that no binding generator is needed: the page copies
//! its inputs into memory obtained from [`kaitai_alloc`], calls a function,
//! and reads the JSON result at [`kaitai_result_ptr`] /
//! [`kaitai_result_len`].

use std::cell::RefCell;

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
    let slice = |p: *const u8, n: usize| if n == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(p, n) } };
    let data = slice(data, data_len);
    let name = String::from_utf8_lossy(slice(name, name_len));
    let format = String::from_utf8_lossy(slice(format, format_len));
    set_result(parse_json(data, &name, &format, instances != 0));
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
            j.contains("{\"name\":\"width\",\"kind\":\"seq\",\"node\":{\"s\":[16,20],\"k\":\"int\",\"v\":\"1\"}}"),
            "{j}"
        );
        let j = super::parse_json(b"nothing", "a.xyz", "", false);
        assert!(j.starts_with("{\"error\":"), "{j}");
    }
}
