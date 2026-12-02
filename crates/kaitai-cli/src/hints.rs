//! `kaitai hints`: leads in a file no spec describes yet, each with its
//! offset: strings (with a length before them, NUL-terminated, UTF-16),
//! numbers that are the file's size, padding, and parts that look compressed
//! or encrypted. Only leads that random data rarely gives: dates are not
//! among them (a third of random numbers read as one), `kaitai peek` reads
//! one at a chosen offset.

use std::fmt::Write as _;

use crate::render::Style;

/// Hints of one kind shown at most (`--all`: every one).
const PER_KIND: usize = 12;
/// Bytes looked at, at most.
const MAX: usize = 16 << 20;

pub fn hints(data: &[u8], all: bool, style: &Style) -> String {
    let d = &data[..data.len().min(MAX)];
    let mut out = String::new();
    let mut section = |title: &str, items: Vec<String>| {
        if items.is_empty() {
            return;
        }
        let _ = writeln!(out, "{}", style.header(title));
        let n = items.len();
        for it in items.iter().take(if all { usize::MAX } else { PER_KIND }) {
            let _ = writeln!(out, "  {it}");
        }
        if n > PER_KIND && !all {
            let _ = writeln!(out, "  {}", style.dim(&format!("… {} more (--all)", n - PER_KIND)));
        }
    };
    // Text found in random-looking data is chance.
    let noise = noisy_blocks(d);
    let outside = |lines: Vec<(usize, String)>| -> Vec<String> {
        lines.into_iter().filter(|(at, _)| !noise.iter().any(|r| r.contains(at))).map(|(_, l)| l).collect()
    };
    section("strings with their length before them (u1, u2 or u4):", outside(prefixed(d)));
    section("NUL-terminated strings:", outside(terminated(d)));
    section("UTF-16 text:", outside(utf16(d)));
    section("numbers that are the file size (or close):", sizes(d, data.len()));
    section("runs of one byte (padding?):", runs(d));
    let high: Vec<String> = noise.iter().map(|r| format!("{:#x}..{:#x} ({} bytes)", r.start, r.end, r.len())).collect();
    section("high entropy (compressed or encrypted?):", high);
    if data.len() > MAX {
        let _ = writeln!(out, "{}", style.dim(&format!("(the first {} MiB looked at)", MAX >> 20)));
    }
    if out.is_empty() {
        out.push_str("no lead found\n");
    }
    out
}

/// Text: at least 4 characters, 60% of them letters, digits or spaces (code
/// and tables give printable bytes too, mostly punctuation).
fn texty(t: &[u8]) -> bool {
    let words = t.iter().filter(|b| b.is_ascii_alphanumeric() || **b == b' ').count();
    t.len() >= 4 && t.iter().filter(|b| b.is_ascii_alphabetic()).count() >= 2 && words * 5 >= t.len() * 3
}

fn printable(b: u8) -> bool {
    b.is_ascii_graphic() || b == b' '
}

fn quote(b: &[u8]) -> String {
    let s: String = b.iter().take(40).map(|&c| c as char).collect();
    format!("\"{s}{}\"", if b.len() > 40 { "…" } else { "" })
}

/// A u1, u2 or u4 (le or be) followed by exactly that many printable bytes
/// (at least 3), not followed by another printable byte.
fn prefixed(d: &[u8]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < d.len() {
        let mut found = None;
        // Not the continuation of a text (a space before a word is not a
        // length; a magic then a length byte is).
        if at > 0 && printable(d[at - 1]) && printable(d[at]) {
            at += 1;
            continue;
        }
        for (n, name) in [(1usize, "u1"), (2, "u2"), (4, "u4")] {
            for (order, big) in [("le", false), ("be", true)] {
                if n == 1 && big {
                    continue;
                }
                let Some(b) = d.get(at..at + n) else { continue };
                let it: Box<dyn Iterator<Item = &u8>> = if big { Box::new(b.iter()) } else { Box::new(b.iter().rev()) };
                let len = it.fold(0usize, |a, &x| (a << 8) | usize::from(x));
                let start = at + n;
                let Some(text) = d.get(start..start + len) else { continue };
                let ends = d.get(start + len).is_none_or(|&b| !printable(b) || b == b' ');
                // A last byte that is a character may well start the text
                // (`#` is 35): only lengths that are not characters count.
                if printable(b[if big || n == 1 { n - 1 } else { 0 }]) {
                    continue;
                }
                if len <= 4096 && texty(text) && text.iter().all(|&b| printable(b)) && ends {
                    let order = if n == 1 { "" } else { order };
                    // `00 09 text`: a u2be is as likely.
                    let wider = match (n, big) {
                        (1, _) if at > 0 && d[at - 1] == 0 => format!(" (or u2be at {:#x})", at - 1),
                        (2, true) if b[0] == 0 => format!(" (or u1 at {:#x})", at + 1),
                        _ => String::new(),
                    };
                    found = Some((n + len, format!("{at:#x}: {name}{order} {len}, then {}{wider}", quote(text))));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        match found {
            Some((skip, line)) => {
                out.push((at, line));
                at += skip;
            }
            None => at += 1,
        }
    }
    out
}

/// At least 4 printable bytes then a 0, not after another printable byte.
fn terminated(d: &[u8]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < d.len() {
        if printable(d[at]) && (at == 0 || !printable(d[at - 1])) {
            let end = at + d[at..].iter().take_while(|&&b| printable(b)).count();
            if texty(&d[at..end]) && d.get(end) == Some(&0) {
                out.push((at, format!("{at:#x}: {} ({} bytes + NUL)", quote(&d[at..end]), end - at)));
            }
            at = end.max(at + 1);
        } else {
            at += 1;
        }
    }
    out
}

/// At least 4 characters of ASCII as UTF-16 (`h\0e\0` or `\0h\0e`); of two
/// readings of the same bytes, the one that starts first.
fn utf16(d: &[u8]) -> Vec<(usize, String)> {
    let mut runs = Vec::new();
    for (name, big) in [("UTF-16LE", false), ("UTF-16BE", true)] {
        let mut at = 0;
        while at + 1 < d.len() {
            let ch = |i: usize| -> Option<u8> {
                let (hi, lo) = if big { (*d.get(i)?, *d.get(i + 1)?) } else { (*d.get(i + 1)?, *d.get(i)?) };
                (hi == 0 && printable(lo) && lo != b' ').then_some(lo)
            };
            let mut text = Vec::new();
            let mut i = at;
            while let Some(c) = ch(i) {
                text.push(c);
                i += 2;
            }
            if texty(&text) {
                runs.push((at, i, format!("{at:#x}: {name} {} ({} bytes)", quote(&text), i - at)));
                at = i;
            } else {
                at += 1;
            }
        }
    }
    runs.sort_by_key(|r| r.0);
    let mut out = Vec::new();
    let mut end = 0;
    for (start, stop, line) in runs {
        if start >= end {
            out.push((start, line));
            end = stop;
        }
    }
    out
}

/// u4/u8 equal to the file size, or to it minus up to 16 (a size that
/// leaves out a header), u2 equal to it, in the first 4 KiB or the last 64
/// bytes (one per offset).
fn sizes(d: &[u8], size: usize) -> Vec<String> {
    let mut out = Vec::new();
    let tail = d.len().saturating_sub(64).max(4096.min(d.len()));
    for at in (0..d.len().min(4096)).chain(tail..d.len()) {
        for (n, name) in [(8usize, "u8"), (4, "u4"), (2, "u2")] {
            for (order, big) in [("le", false), ("be", true)] {
                let Some(b) = d.get(at..at + n) else { continue };
                let it: Box<dyn Iterator<Item = &u8>> = if big { Box::new(b.iter()) } else { Box::new(b.iter().rev()) };
                let v = it.fold(0u64, |a, &x| (a << 8) | u64::from(x)) as usize;
                // Random u2 are near any size: only an exact one counts.
                let near = if n == 2 { v == size && v > 255 } else { v > 64 && v <= size && size - v <= 16 };
                if near && !out.iter().any(|l: &String| l.starts_with(&format!("{at:#x}:"))) {
                    let rel = if v == size { String::new() } else { format!(" - {}", size - v) };
                    out.push(format!("{at:#x}: {name}{order} {v} = file size{rel}"));
                }
            }
        }
    }
    out
}

/// At least 8 times the same byte.
fn runs(d: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < d.len() {
        let n = d[at..].iter().take_while(|&&b| b == d[at]).count();
        if n >= 8 {
            out.push(format!("{at:#x}..{:#x}: {n} × {:#04x}", at + n, d[at]));
        }
        at += n;
    }
    out
}

/// 1 KiB blocks above 7 bits per byte, merged when less than 1 KiB apart
/// (random or compressed data reach 7.5 to 7.9; machine code, tables and
/// text stay near 6 or below).
fn noisy_blocks(d: &[u8]) -> Vec<std::ops::Range<usize>> {
    const BLOCK: usize = 1024;
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, block) in d.chunks(BLOCK).enumerate() {
        if block.len() == BLOCK && bits(block) > 7.0 {
            let r = i * BLOCK..i * BLOCK + BLOCK;
            match out.last_mut() {
                Some(last) if r.start - last.end <= BLOCK => last.end = r.end,
                _ => out.push(r),
            }
        }
    }
    // A block is noisy as a whole: its edges may be a header or a table.
    // Trimmed by 64-byte windows (noise reaches ~5.7 bits there, text ~4.5).
    let noisy = |at: usize| bits(&d[at..(at + 64).min(d.len())]) > 5.2;
    for r in &mut out {
        while r.start + 64 < r.end && !noisy(r.start) {
            r.start += 16;
        }
        while r.end > r.start + 64 && !noisy(r.end - 64) {
            r.end -= 16;
        }
    }
    out
}

/// Shannon entropy, in bits per byte.
fn bits(b: &[u8]) -> f64 {
    let mut counts = [0usize; 256];
    for &x in b {
        counts[x as usize] += 1;
    }
    let n = b.len() as f64;
    counts.iter().filter(|&&c| c > 0).map(|&c| c as f64 / n).map(|p| -p * p.log2()).sum()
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
            "0x1c: UTF-16BE \"hello\" (10 bytes)",
            &size_hint,
            "0x26..0x32: 12 × 0x00",
            "high entropy (compressed or encrypted?):",
        ] {
            assert!(out.contains(part), "{part:?} not in\n{out}");
        }
        assert!(!out.contains("UTF-16LE") && !out.contains("u4le 1296"), "{out}");
        assert_eq!(hints(&[1, 2, 3], false, &plain), "no lead found\n");
    }
}
