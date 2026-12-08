//! `kaitai set`: values of a file changed, into a new file. A value is
//! encoded as its field is (`u4be`, `str:UTF-8`...; `kaitai_rt::edit`); a
//! text of another length moves what follows, and the lengths measuring it
//! follow; checksums the format requires are updated. The new file is read
//! again: it is written only if the values set read back and nothing else
//! changed (else a size or count was set: what it measures would move).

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

/// The value a field reads after `kaitai_rt::edit::encode`, as `kaitai get` prints it: what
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
    kaitai_rt::edit::integer(text).map_or(text.to_string(), |v| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes() {
        assert_eq!(assignment("ihdr.width=2"), Some(("ihdr.width", "2")));
        assert_eq!(assignment("chunks[type=iend].len=0"), Some(("chunks[type=iend].len", "0")));
        assert_eq!(assignment("chunks[type=iend]"), None);
        assert_eq!(expected("u4be", "0x10"), "16");
        assert_eq!(expected("str:ASCII", "hi"), "hi");
    }
}
