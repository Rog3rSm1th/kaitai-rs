//! `kaitai hints`: the leads of `kaitai_formats::hints`, by kind, each with
//! its offset; `kaitai peek` reads a value at a chosen offset.

use std::fmt::Write as _;

use kaitai_formats::hints::{HintKind, MAX};

use crate::render::Style;

/// Hints of one kind shown at most (`--all`: every one).
const PER_KIND: usize = 12;

pub fn hints(data: &[u8], all: bool, style: &Style) -> String {
    let found = kaitai_formats::hints(data);
    let mut out = String::new();
    for kind in HintKind::ALL {
        let items: Vec<&str> = found.iter().filter(|h| h.kind == kind).map(|h| h.text.as_str()).collect();
        if items.is_empty() {
            continue;
        }
        let _ = writeln!(out, "{}", style.header(kind.title()));
        let n = items.len();
        for it in items.iter().take(if all { usize::MAX } else { PER_KIND }) {
            let _ = writeln!(out, "  {it}");
        }
        if n > PER_KIND && !all {
            let _ = writeln!(out, "  {}", style.dim(&format!("… {} more (--all)", n - PER_KIND)));
        }
    }
    if data.len() > MAX {
        let _ = writeln!(out, "{}", style.dim(&format!("(the first {} MiB looked at)", MAX >> 20)));
    }
    if out.is_empty() {
        out.push_str("no lead found\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_leads() {
        let mut d = b"MYFMT".to_vec();
        d.push(9);
        d.extend_from_slice(b"demo pack\0\0");
        d.extend_from_slice(b"readme.txt\0");
        d.extend_from_slice(&[0, 0x68, 0, 0x65, 0, 0x6c, 0, 0x6c, 0, 0x6f]);
        d.extend_from_slice(&[0; 12]);
        d.extend_from_slice(&1_600_000_002u32.to_be_bytes());
        // Pseudo-random bytes: high entropy.
        let mut x = 7u32;
        for _ in 0..4096 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            d.push((x >> 16) as u8);
        }
        let size = (d.len() + 4) as u32;
        d.extend_from_slice(&size.to_le_bytes());
        let size_hint = format!("u4le {size} = file size");
        let plain = Style { color: false, all: false, offsets: false };
        let out = hints(&d, false, &plain);
        for part in [
            "0x5: u1 9, then \"demo pack\"",
            "0x6: \"demo pack\" (9 bytes + NUL)",
            "0x11: \"readme.txt\" (10 bytes + NUL)",
            "0x1c: UTF-16 \"hello\" (LE at 0x1d, or BE at 0x1c)",
            &size_hint,
            "0x26..0x32: 12 × 0x00",
            "high entropy (compressed or encrypted?):",
        ] {
            assert!(out.contains(part), "{part:?} not in\n{out}");
        }
        assert!(!out.contains("UTF-16LE") && !out.contains("u4le 1296"), "{out}");
        assert_eq!(hints(&[1, 2, 3], false, &plain), "no lead found\n");
        // A magic, then a big-endian number: both readings.
        let out = hints(b"NOTA\x00\x02\x4d\x01", false, &plain);
        assert!(out.contains("\"NOTA\" (4 bytes + NUL, or 4 bytes then u2be 0x2 at 0x4)"), "{out}");
        // A header pointing at a table of records pointing at strings.
        let mut t = b"TBL0".to_vec();
        t.extend_from_slice(&32u32.to_le_bytes());
        t.resize(16, 0);
        for name in [&b"alpha"[..], b"bravo", b"charlie"] {
            t.extend_from_slice(&(name.len() as u16).to_le_bytes());
            t.extend_from_slice(name);
            t.push(0);
        }
        while t.len() < 64 {
            t.push(0xee);
        }
        let table = t.len();
        t[4..8].copy_from_slice(&(table as u32).to_le_bytes());
        for at in [16u32, 24, 32] {
            t.extend_from_slice(b"rc");
            t.extend_from_slice(&at.to_le_bytes());
            t.extend_from_slice(&[9, 9]);
        }
        let out = hints(&t, false, &plain);
        assert!(
            out.contains(
                "0x40: a table of 3+ records of 8 bytes (u4le at 0x4 points at it), each with an offset at +2"
            ),
            "{out}"
        );
        // Text xored with a key stored before it, and a pointer to a string.
        let mut x = b"HDR\x5c\x10\x00\x00\x00".to_vec();
        x.extend(b"Read me first, then the rest.".iter().map(|b| b ^ 0x5c));
        x.extend_from_slice(&[0x01, 0x02, 0x03]);
        x.extend_from_slice(&5u16.to_le_bytes());
        x.extend_from_slice(b"notes\0");
        x.extend_from_slice(&0x28u32.to_le_bytes());
        let out = hints(&x, false, &plain);
        assert!(
            out.contains("0x8..0x25: with 0x5c: \"Read me first, then the rest.\" (the key is also the byte at 0x3)"),
            "{out}"
        );
        assert!(out.contains("0x30: u4le 0x28 → u2le 5, then \"notes\""), "{out}");
        // Any language: Russian, in UTF-8.
        let mut z = b"RU\x01\x6b\0\0\0\0".to_vec();
        z.extend("Привет, мир: здесь ничего нет, правда.".as_bytes().iter().map(|b| b ^ 0x6b));
        z.extend_from_slice(&[0, 0, 0, 0]);
        let out = hints(&z, false, &plain);
        assert!(out.contains("0x8..0x4b: with 0x6b: \"Привет, мир: здесь ничего нет, правда.\""), "{out}");
    }
}
