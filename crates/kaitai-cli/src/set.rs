//! `kaitai set`: values of a file changed in place, into a new file. A value
//! is encoded as its field is (`u4be`, `str:UTF-8`...), in the same bytes;
//! checksums and sizes the format requires are updated. The new file is
//! read again: it is written only if the values set read back and nothing
//! else changed (else a size or count was set: what it measures would move).

/// `path=value`, split at the first `=` outside brackets (`chunks[type=iend]`).
pub fn assignment(arg: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    for (i, c) in arg.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            '=' if depth == 0 => return Some((&arg[..i], &arg[i + 1..])),
            _ => {}
        }
    }
    None
}

/// `42`, `-3`, `0x2a`.
fn integer(s: &str) -> Option<i128> {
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

/// The bytes of `text` as a field of type `ty` (see `Field::ty`), taking
/// `len` bytes as the old value `old` (a string's).
pub fn encode(ty: &str, text: &str, len: usize, old: Option<&str>) -> Result<Vec<u8>, String> {
    if let Some(rest) = ty.strip_prefix('u').or_else(|| ty.strip_prefix('s')) {
        let signed = ty.starts_with('s');
        let (n, order) = rest.split_at(1);
        if let (Ok(n), "" | "le" | "be") = (n.parse::<usize>(), order) {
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
            let le = (v as u128).to_le_bytes();
            let mut out = le[..n].to_vec();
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
    if let Some(enc) = ty.strip_prefix("str:") {
        let bytes = |s: &str| text_bytes(enc, s);
        let new = bytes(text)?;
        let before = old.map(bytes).transpose()?.map_or(len, |b| b.len());
        if new.len() != before {
            return Err(format!("the new text must take {before} bytes, as the old one does ({} here)", new.len()));
        }
        return Ok(new);
    }
    Err(format!("cannot encode a `{ty}` field here"))
}

/// `s` in an encoding (its label: UTF-8, ASCII, ISO-8859-1, UTF-16LE...).
fn text_bytes(encoding: &str, s: &str) -> Result<Vec<u8>, String> {
    let label: String = encoding.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    match label.as_str() {
        "utf8" => Ok(s.as_bytes().to_vec()),
        "ascii" | "usascii" => {
            if s.is_ascii() {
                Ok(s.as_bytes().to_vec())
            } else {
                Err(format!("`{s}` is not ASCII"))
            }
        }
        "iso88591" | "latin1" => {
            s.chars().map(|c| u8::try_from(u32::from(c)).map_err(|_| format!("`{c}` is not in ISO-8859-1"))).collect()
        }
        "utf16le" => Ok(s.encode_utf16().flat_map(u16::to_le_bytes).collect()),
        "utf16be" => Ok(s.encode_utf16().flat_map(u16::to_be_bytes).collect()),
        _ => Err(format!("cannot encode {encoding} text here")),
    }
}

/// The value a field reads after `encode`, as `kaitai get` prints it: what
/// the new file must give back.
pub fn expected(ty: &str, text: &str) -> String {
    if ty.starts_with("str:") {
        return text.to_string();
    }
    if ty.starts_with('f') {
        let v: f64 = text.trim().parse().unwrap_or(f64::NAN);
        let v = if ty.starts_with("f4") { f64::from(v as f32) } else { v };
        return crate::render::plain(&kaitai_rt::tree::Value::Float(v)).unwrap_or_default();
    }
    integer(text).map_or(text.to_string(), |v| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes() {
        assert_eq!(assignment("ihdr.width=2"), Some(("ihdr.width", "2")));
        assert_eq!(assignment("chunks[type=iend].len=0"), Some(("chunks[type=iend].len", "0")));
        assert_eq!(assignment("chunks[type=iend]"), None);
        assert_eq!(encode("u4be", "0x102", 4, None), Ok(vec![0, 0, 1, 2]));
        assert_eq!(encode("u2le", "258", 2, None), Ok(vec![2, 1]));
        assert_eq!(encode("s1", "-1", 1, None), Ok(vec![0xff]));
        assert_eq!(encode("u1", "256", 1, None).unwrap_err(), "u1 holds 0 to 255, not 256");
        assert_eq!(encode("u4le", "x", 4, None).unwrap_err(), "not an integer: `x`");
        assert_eq!(encode("f4be", "1.5", 4, None), Ok(vec![0x3f, 0xc0, 0, 0]));
        assert_eq!(encode("str:UTF-8", "abc", 3, Some("xyz")), Ok(b"abc".to_vec()));
        assert!(encode("str:UTF-8", "abcd", 3, Some("xyz")).unwrap_err().contains("take 3 bytes"));
        assert_eq!(encode("str:UTF-16LE", "a", 2, Some("b")), Ok(vec![b'a', 0]));
        assert_eq!(expected("u4be", "0x10"), "16");
        assert_eq!(expected("str:ASCII", "hi"), "hi");
    }
}
