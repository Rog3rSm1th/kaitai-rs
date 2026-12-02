//! `kaitai find FILE VALUE`: where a value one knows is stored, in every
//! encoding it could have: an integer as u16, u32 or u64 in both byte
//! orders, a number with a point as f32 or f64, text as ASCII/UTF-8 and
//! UTF-16, raw bytes. Where a spec describes the file, the field there.

/// One way a value can be written: its name and bytes.
pub struct Needle {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// The encodings of `value`: `1600`, `0x640`, `-3`, `21.5`, `"text"` (or
/// any other word); with `raw`, hex bytes (`89 50 4e 47`).
pub fn needles(value: &str, raw: bool) -> Result<Vec<Needle>, String> {
    let n = |name: &str, bytes: Vec<u8>| Needle { name: name.to_string(), bytes };
    if raw {
        let hex: String = value.chars().filter(|c| !c.is_whitespace()).collect();
        if hex.is_empty() || hex.len() & 1 == 1 {
            return Err(format!("`{value}`: hex bytes expected, such as `89 50 4e 47`"));
        }
        let bytes = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
            .collect::<Result<Vec<u8>, _>>()
            .map_err(|_| format!("`{value}`: hex bytes expected, such as `89 50 4e 47`"))?;
        return Ok(vec![n("bytes", bytes)]);
    }
    let int = match value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
        Some(h) => i128::from_str_radix(h, 16).ok(),
        None => value.parse::<i128>().ok(),
    };
    if let Some(v) = int {
        let mut out = Vec::new();
        for bits in [16u32, 32, 64] {
            let (min, max) = (-(1i128 << (bits - 1)), (1i128 << bits) - 1);
            if v < min || v > max {
                continue;
            }
            let sign = if v < 0 { "s" } else { "u" };
            let u = (v as u128) & ((1u128 << bits) - 1);
            let le: Vec<u8> = (0..bits / 8).map(|i| (u >> (8 * i)) as u8).collect();
            let be: Vec<u8> = le.iter().rev().copied().collect();
            out.push(n(&format!("{sign}{}le", bits / 8), le));
            out.push(n(&format!("{sign}{}be", bits / 8), be));
        }
        if out.is_empty() {
            return Err(format!("`{value}` does not fit in 64 bits"));
        }
        return Ok(out);
    }
    if let Ok(f) = value.parse::<f64>() {
        if value.contains('.') || value.contains('e') {
            let mut out = Vec::new();
            // f4 only if the value survives it (21.5, not 0.1).
            if f64::from(f as f32) == f {
                out.push(n("f4le", (f as f32).to_le_bytes().to_vec()));
                out.push(n("f4be", (f as f32).to_be_bytes().to_vec()));
            }
            out.push(n("f8le", f.to_le_bytes().to_vec()));
            out.push(n("f8be", f.to_be_bytes().to_vec()));
            return Ok(out);
        }
    }
    let text = value.strip_prefix('"').and_then(|t| t.strip_suffix('"')).unwrap_or(value);
    if text.is_empty() {
        return Err("nothing to find".into());
    }
    let mut out = vec![n("text", text.as_bytes().to_vec())];
    out.push(n("UTF-16LE", text.encode_utf16().flat_map(u16::to_le_bytes).collect()));
    out.push(n("UTF-16BE", text.encode_utf16().flat_map(u16::to_be_bytes).collect()));
    Ok(out)
}

/// Where the needles are in `data`, grouped: readings that overlap (a u2
/// inside a u4 inside a u8, the zeros of a small number) make one group,
/// as only the file's layout can tell which is meant. Each: `(offset,
/// needle index)`, by offset.
pub fn find(data: &[u8], needles: &[Needle]) -> Vec<Vec<(usize, usize)>> {
    let mut all: Vec<(usize, usize)> = Vec::new();
    for (k, n) in needles.iter().enumerate() {
        if n.bytes.is_empty() || n.bytes.len() > data.len() {
            continue;
        }
        let first = n.bytes[0];
        let mut at = 0;
        while at + n.bytes.len() <= data.len() {
            match data[at..=data.len() - n.bytes.len()].iter().position(|&b| b == first) {
                Some(p) => at += p,
                None => break,
            }
            if data[at..].starts_with(&n.bytes) {
                all.push((at, k));
            }
            at += 1;
        }
    }
    all.sort();
    let mut groups: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut end = 0;
    for (at, k) in all {
        match groups.last_mut() {
            Some(g) if at < end => g.push((at, k)),
            _ => groups.push(vec![(at, k)]),
        }
        end = end.max(at + needles[k].bytes.len());
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_finds() {
        let names = |v: &str| needles(v, false).unwrap().into_iter().map(|n| n.name).collect::<Vec<_>>();
        assert_eq!(names("1600"), ["u2le", "u2be", "u4le", "u4be", "u8le", "u8be"]);
        assert_eq!(names("100000"), ["u4le", "u4be", "u8le", "u8be"]);
        assert_eq!(names("-3"), ["s2le", "s2be", "s4le", "s4be", "s8le", "s8be"]);
        assert_eq!(names("21.5"), ["f4le", "f4be", "f8le", "f8be"]);
        assert_eq!(names("0.1"), ["f8le", "f8be"]);
        assert_eq!(names("IHDR"), ["text", "UTF-16LE", "UTF-16BE"]);
        assert_eq!(needles("89 50 4e 47", true).unwrap()[0].bytes, [0x89, 0x50, 0x4e, 0x47]);
        assert!(needles("8g", true).is_err());

        let mut d = vec![0u8; 8];
        d.extend_from_slice(&1600u32.to_be_bytes());
        d.extend_from_slice(&1600u16.to_le_bytes());
        let n = needles("1600", false).unwrap();
        let got: Vec<Vec<(usize, String)>> =
            find(&d, &n).into_iter().map(|g| g.into_iter().map(|(at, k)| (at, n[k].name.clone())).collect()).collect();
        // The u4be at 8 holds a u2be at 10 and ends a u8be at 4: one group.
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got[0], [(4, "u8be".to_string()), (8, "u4be".to_string()), (10, "u2be".to_string())]);
        assert_eq!(got[1], [(12, "u2le".to_string())]);
    }
}
