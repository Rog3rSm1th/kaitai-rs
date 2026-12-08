//! Editing parsed data in place, as `kaitai set` and the Web IDE do: values
//! encoded as their field is ([`encode`]), and bytes inserted or deleted
//! with the lengths that measure them following ([`resize`]).
//!
//! Nothing here checks the result: parse the new data again and compare
//! its tree with the old one (only what was meant to change may differ).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::tree::{FieldKind, Value};

/// `42`, `-3`, `0x2a`.
pub fn integer(s: &str) -> Option<i128> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let v = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => i128::from_str_radix(h, 16).ok()?,
        None => s.parse().ok()?,
    };
    Some(if neg { -v } else { v })
}

/// The bytes of `text` as a field of type `ty` (see
/// [`Field::ty`](crate::tree::Field::ty): `u4be`, `s2le`, `f8le`, `u1`,
/// `str:UTF-8`). Numbers must take `len` bytes, the field's; a text takes
/// what its encoding gives (the caller resizes the field if that differs).
pub fn encode(ty: &str, text: &str, len: usize) -> Result<Vec<u8>, String> {
    if let Some(rest) = ty.strip_prefix('u').or_else(|| ty.strip_prefix('s')) {
        let signed = ty.starts_with('s');
        let (n, order) = rest.split_at(1.min(rest.len()));
        if let (Ok(n @ (1 | 2 | 4 | 8)), "" | "le" | "be") = (n.parse::<usize>(), order) {
            if n != len {
                return Err(format!("the field spans {len} bytes, not {n}"));
            }
            let v = integer(text).ok_or_else(|| format!("not an integer: `{text}`"))?;
            let bits = 8 * n as u32;
            let (min, max) =
                if signed { (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1) } else { (0, (1i128 << bits) - 1) };
            if v < min || v > max {
                return Err(format!("{ty} holds {min} to {max}, not {v}"));
            }
            let mut out = (v as u128).to_le_bytes()[..n].to_vec();
            if order == "be" {
                out.reverse();
            }
            return Ok(out);
        }
    }
    if let Some(order) = ty.strip_prefix("f4").or_else(|| ty.strip_prefix("f8")) {
        let v: f64 = text.trim().parse().map_err(|_| format!("not a number: `{text}`"))?;
        let mut out = if ty.starts_with("f4") { (v as f32).to_le_bytes().to_vec() } else { v.to_le_bytes().to_vec() };
        if out.len() != len {
            return Err(format!("the field spans {len} bytes, not {}", out.len()));
        }
        if order == "be" {
            out.reverse();
        }
        return Ok(out);
    }
    if let Some(encoding) = ty.strip_prefix("str:") {
        return encode_text(encoding, text);
    }
    Err(format!("cannot encode a `{ty}` field"))
}

/// `s` in an encoding, by its label (UTF-8, ASCII, ISO-8859-1, UTF-16LE...).
pub fn encode_text(encoding: &str, s: &str) -> Result<Vec<u8>, String> {
    let label: String = encoding.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
    match label.as_str() {
        "utf8" => Ok(s.as_bytes().to_vec()),
        "ascii" | "usascii" if s.is_ascii() => Ok(s.as_bytes().to_vec()),
        "ascii" | "usascii" => Err(format!("`{s}` is not ASCII")),
        "iso88591" | "latin1" => {
            s.chars().map(|c| u8::try_from(u32::from(c)).map_err(|_| format!("`{c}` is not in ISO-8859-1"))).collect()
        }
        "utf16le" => Ok(s.encode_utf16().flat_map(u16::to_le_bytes).collect()),
        "utf16be" => Ok(s.encode_utf16().flat_map(u16::to_be_bytes).collect()),
        _ => Err(format!("cannot encode {encoding} text")),
    }
}

/// An integer field that is the length of later bytes: those of a field
/// (`len_name`, then `name` of that size), or all of a struct from a field
/// on (a chunk's `len`, then its body and what follows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Length {
    /// Its path: `chunks[2].len`.
    pub path: String,
    /// Its bytes.
    pub at: usize,
    pub end: usize,
    /// Its encoding (`u4be`).
    pub ty: &'static str,
    pub value: i128,
    /// The bytes it measures.
    pub target: (usize, usize),
}

/// The integer fields of `tree` whose value is the size of later bytes of
/// their struct: the field after them of that size, or the struct from a
/// field to its end. A guess from the values: a number that happens to
/// equal a size is taken too (the new tree tells).
pub fn lengths(tree: &Value) -> Vec<Length> {
    let mut out = Vec::new();
    walk(tree, "", &mut out);
    out
}

fn walk(v: &Value, path: &str, out: &mut Vec<Length>) {
    match v {
        Value::Struct(st) => {
            let mut ints: Vec<Length> = Vec::new();
            for f in &st.fields {
                let p = if path.is_empty() { f.name.to_string() } else { format!("{path}.{}", f.name) };
                let seq = f.kind == FieldKind::Seq;
                match (seq, f.span, &f.value) {
                    (true, Some((a, b)), Value::Int(i)) if is_int(f.ty) => {
                        ints.push(Length { path: p.clone(), at: a, end: b, ty: f.ty, value: *i, target: (0, 0) });
                    }
                    (true, Some((a, b)), value) => {
                        let len = (b - a) as i128;
                        let blob = matches!(value, Value::Bytes { .. } | Value::Str(_));
                        if let Some(i) = ints.iter().rev().find(|i| i.end <= a && i.value == len && (len > 0 || blob)) {
                            out.push(Length { target: (a, b), ..i.clone() });
                        }
                        if let Some((_, end)) = st.span.filter(|&(_, end)| end > b) {
                            let rest = (end - a) as i128;
                            if let Some(i) = ints.iter().rev().find(|i| i.end <= a && i.value == rest) {
                                out.push(Length { target: (a, end), ..i.clone() });
                            }
                        }
                    }
                    _ => {}
                }
                walk(&f.value, &p, out);
            }
        }
        Value::List(items) => {
            for (i, it) in items.iter().enumerate() {
                walk(it, &format!("{path}[{i}]"), out);
            }
        }
        _ => {}
    }
}

fn is_int(ty: &str) -> bool {
    let b = ty.as_bytes();
    matches!(b.first(), Some(b'u' | b's'))
        && matches!(b.get(1), Some(b'1' | b'2' | b'4' | b'8'))
        && matches!(&ty[2..], "" | "le" | "be")
}

/// A length that followed a resize.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub path: String,
    pub old: i128,
    pub new: i128,
    /// Where it is in the new data.
    pub at: usize,
}

/// `data` with the `remove` bytes at `at` replaced by `insert`; the
/// [`lengths`] of `tree` (the tree of `data`) that measure bytes holding
/// the edit follow (those that cannot hold their new value stay as they
/// are).
pub fn resize(data: &[u8], tree: &Value, at: usize, remove: usize, insert: &[u8]) -> (Vec<u8>, Vec<Followed>) {
    let delta = insert.len() as i128 - remove as i128;
    let inside = |(a, b): (usize, usize)| a <= at && at + remove.max(1) <= b;
    let mut updates: Vec<(usize, Vec<u8>, Followed)> = Vec::new();
    for l in lengths(tree) {
        if !inside(l.target) || (l.end > at && l.at < at + remove) {
            continue;
        }
        if updates.iter().any(|(_, _, f)| f.path == l.path) {
            continue;
        }
        let new = l.value + delta;
        let Ok(bytes) = encode(l.ty, &new.to_string(), l.end - l.at) else { continue };
        let pos = if l.at >= at + remove { (l.at as i128 + delta) as usize } else { l.at };
        updates.push((pos, bytes, Followed { path: l.path, old: l.value, new, at: pos }));
    }
    let mut out = Vec::with_capacity(data.len() + insert.len());
    out.extend_from_slice(&data[..at]);
    out.extend_from_slice(insert);
    out.extend_from_slice(&data[at + remove..]);
    for (pos, bytes, _) in &updates {
        out[*pos..*pos + bytes.len()].copy_from_slice(bytes);
    }
    (out, updates.into_iter().map(|(_, _, f)| f).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Field, Struct};
    use alloc::vec;

    fn field(name: &'static str, value: Value, span: (usize, usize), ty: &'static str) -> Field {
        Field { name, kind: FieldKind::Seq, value, span: Some(span), ty }
    }

    #[test]
    fn encodes() {
        assert_eq!(encode("u4be", "0x102", 4), Ok(vec![0, 0, 1, 2]));
        assert_eq!(encode("u2le", "258", 2), Ok(vec![2, 1]));
        assert_eq!(encode("s1", "-1", 1), Ok(vec![0xff]));
        assert_eq!(encode("u1", "256", 1).unwrap_err(), "u1 holds 0 to 255, not 256");
        assert_eq!(encode("u4le", "x", 4).unwrap_err(), "not an integer: `x`");
        assert_eq!(encode("f4be", "1.5", 4), Ok(vec![0x3f, 0xc0, 0, 0]));
        assert_eq!(encode("str:UTF-8", "abcd", 3), Ok(b"abcd".to_vec()));
        assert_eq!(encode("str:UTF-16LE", "a", 2), Ok(vec![b'a', 0]));
        assert!(encode("str:ASCII", "é", 2).is_err());
    }

    #[test]
    fn lengths_follow() {
        // len (u1), name (len bytes), tail (u1); the struct: 0..5.
        let data = [3, b'a', b'b', b'c', 9];
        let tree = Value::Struct(Struct {
            type_name: "t",
            span: Some((0, 5)),
            fields: vec![
                field("len", Value::Int(3), (0, 1), "u1"),
                field("name", Value::Str("abc".into()), (1, 4), "str:ASCII"),
                field("tail", Value::Int(9), (4, 5), "u1"),
            ],
        });
        let l = lengths(&tree);
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].path.as_str(), l[0].target), ("len", (1, 4)));
        let (out, followed) = resize(&data, &tree, 1, 3, b"hello");
        assert_eq!(out, [5, b'h', b'e', b'l', b'l', b'o', 9]);
        assert_eq!(followed, [Followed { path: "len".into(), old: 3, new: 5, at: 0 }]);
        // Out of range for a u1: left as it is.
        let (out, followed) = resize(&data, &tree, 1, 3, &[b'x'; 300]);
        assert_eq!((out[0], followed.len()), (3, 0));
    }
}
