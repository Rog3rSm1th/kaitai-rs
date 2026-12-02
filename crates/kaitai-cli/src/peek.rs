//! `kaitai peek`: what some bytes could be, read every common way: numbers in
//! both byte orders, dates, text in several encodings, a one-byte xor. For
//! studying a format no spec describes yet.

use std::fmt::Write as _;

use crate::render::Style;

/// Bytes shown when no length is given.
pub const DEFAULT_LEN: usize = 16;

/// Unix times from 1990 to 2040 are plausible dates.
const DATES: std::ops::Range<u64> = 631_152_000..2_208_988_800;

pub fn peek(data: &[u8], start: usize, len: usize, style: &Style) -> String {
    let mut out = String::new();
    let end = start.saturating_add(len).min(data.len());
    let b = &data[start.min(end)..end];
    let hex: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
    let _ = writeln!(
        out,
        "{}",
        style.header(&format!("{} byte{} at {start:#x}: {}", b.len(), plural(b.len()), hex.join(" ")))
    );
    if b.is_empty() {
        return out;
    }
    let size = data.len();
    let _ = writeln!(out, "{}", style.dim("numbers (from the first byte):"));
    let mut rows = Vec::new();
    for n in [1usize, 2, 4, 8] {
        let Some(bytes) = b.get(..n) else { break };
        let (le, be) = (uint(bytes, false), uint(bytes, true));
        let signed = |u: u64| ((u << (64 - 8 * n)) as i64) >> (64 - 8 * n);
        let mut cells = Vec::new();
        for (order, u) in if n == 1 { vec![("", le)] } else { vec![("le", le), ("be", be)] } {
            let mut cell = format!("u{n}{order} {u}");
            if signed(u) < 0 {
                let _ = write!(cell, " / s{n}{order} {}", signed(u));
            }
            // An offset or a size that fits in the file is a lead.
            if n > 1 && u >= 16 && (u as usize) < size {
                cell.push_str(&style.dim(&format!(" (< file size: offset or length? {u:#x})")));
            }
            if n >= 4 && DATES.contains(&u) {
                cell.push_str(&style.dim(&format!(" (as Unix time: {})", date(u))));
            }
            cells.push(cell);
        }
        rows.push(format!("  {}", cells.join("   ")));
    }
    for (n, name) in [(4usize, "f4"), (8, "f8")] {
        let Some(bytes) = b.get(..n) else { break };
        let f = |big: bool| {
            let u = uint(bytes, big);
            let v = if n == 4 { f64::from(f32::from_bits(u as u32)) } else { f64::from_bits(u) };
            let plausible = v.is_finite() && (v == 0.0 || (1e-6..1e9).contains(&v.abs()));
            if plausible {
                format!("{v}")
            } else {
                style.dim(&format!("{v:.2e}"))
            }
        };
        rows.push(format!("  {name}le {}   {name}be {}", f(false), f(true)));
    }
    for r in rows {
        let _ = writeln!(out, "{r}");
    }
    let _ = writeln!(out, "{}", style.dim("text:"));
    let _ = writeln!(out, "  ASCII     {}", shown(b.iter().map(|&x| x as char)));
    if let Ok(s) = std::str::from_utf8(b) {
        if !s.is_ascii() {
            let _ = writeln!(out, "  UTF-8     {}", shown(s.chars()));
        }
    }
    for (name, big) in [("UTF-16LE", false), ("UTF-16BE", true)] {
        let units: Vec<u16> = b
            .chunks_exact(2)
            .map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
            .collect();
        let text: String = char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect();
        if common_script(&text) {
            let _ = writeln!(out, "  {name:<9} {}", shown(text.chars()));
        }
    }
    // A one-byte xor that makes text (allowing a few other bytes).
    let mut keys: Vec<(f64, u8, String)> = (1..=255u8)
        .map(|k| {
            let text: String = b.iter().map(|&x| (x ^ k) as char).collect();
            (readable(&text), k, text)
        })
        .filter(|(score, _, text)| *score >= 0.55 && !one_char(text))
        .collect();
    // Equally readable: the one with the letters of words first.
    keys.sort_by(|a, b| (b.0 + english(&b.2)).total_cmp(&(a.0 + english(&a.2))));
    let distinct = b.iter().collect::<std::collections::BTreeSet<_>>().len();
    if b.len() >= 4
        && distinct * 2 > b.len().min(16)
        && !keys.is_empty()
        && readable(&b.iter().map(|&x| x as char).collect::<String>()) < 0.7
    {
        let _ = writeln!(out, "{}", style.dim("xor with one byte (keys giving mostly letters):"));
        for (score, k, text) in keys.iter().take(3) {
            let _ = writeln!(
                out,
                "  {k:#04x}  {}  {}",
                shown(text.chars()),
                style.dim(&format!("(score {:.0}%)", score * 100.0))
            );
        }
    }
    out
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

fn uint(b: &[u8], big: bool) -> u64 {
    let it: Box<dyn Iterator<Item = &u8>> = if big { Box::new(b.iter()) } else { Box::new(b.iter().rev()) };
    it.fold(0, |acc, &x| (acc << 8) | u64::from(x))
}

/// How much `s` looks like words: the share of ASCII letters and spaces, a
/// little more for lowercase (random bytes give digits, punctuation and
/// capitals as often as letters).
pub fn readable(s: &str) -> f64 {
    let n = s.chars().count();
    if n == 0 {
        return 0.0;
    }
    let words = s.chars().filter(|c| c.is_ascii_alphabetic() || *c == ' ').count();
    let lower = s.chars().filter(char::is_ascii_lowercase).count();
    (words as f64 + 0.25 * lower as f64) / (1.25 * n as f64)
}

/// Whether one character makes up more than 40% of `s` (zeros xored with a
/// key give one letter again and again).
pub fn one_char(s: &str) -> bool {
    let n = s.chars().count();
    let mut counts = std::collections::HashMap::new();
    for c in s.chars() {
        *counts.entry(c).or_insert(0) += 1;
    }
    counts.values().any(|&k| k * 5 > n * 2)
}

/// Average frequency (in English, per letter) of the letters of `s`: words
/// use e, t, a, o often, random letters do not.
pub fn english(s: &str) -> f64 {
    // a..z, percent.
    const FREQ: [f64; 26] = [
        8.2, 1.5, 2.8, 4.3, 12.7, 2.2, 2.0, 6.1, 7.0, 0.15, 0.77, 4.0, 2.4, 6.7, 7.5, 1.9, 0.095, 6.0, 6.3, 9.1, 2.8,
        0.98, 2.4, 0.15, 2.0, 0.074,
    ];
    let n = s.chars().count().max(1);
    let sum: f64 =
        s.chars().filter(char::is_ascii_alphabetic).map(|c| FREQ[(c.to_ascii_lowercase() as u8 - b'a') as usize]).sum();
    sum / 100.0 / n as f64
}

/// Text in the scripts most text is in (Latin, Greek, Cyrillic...): random
/// bytes as UTF-16 give ideograms.
fn common_script(s: &str) -> bool {
    let n = s.chars().count();
    n > 0
        && s.chars().filter(|c| (*c as u32) < 0x0800 && (c.is_alphanumeric() || c.is_whitespace())).count() * 4 >= n * 3
}

/// Text with control characters escaped, quoted.
fn shown(chars: impl Iterator<Item = char>) -> String {
    let mut out = String::from('"');
    for c in chars {
        match c {
            c if (c as u32) < 0x20 || (0x7f..0xa0).contains(&(c as u32)) => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `2020-09-13 12:26:40 UTC`.
pub fn date(t: u64) -> String {
    let (days, secs) = (t / 86_400, t % 86_400);
    // From days since 1970-01-01 to a civil date (Howard Hinnant).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", secs / 3600, secs / 60 % 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_way() {
        let plain = Style { color: false, all: false, offsets: false };
        let mut data = vec![0x5f, 0x5e, 0x10, 0x02, 0x01, 0x02];
        data.resize(400, 0);
        let out = peek(&data, 0, 6, &plain);
        assert!(out.starts_with("6 bytes at 0x0: 5f 5e 10 02 01 02\n"), "{out}");
        assert!(out.contains("u4be 1600000002 (as Unix time: 2020-09-13 12:26:42 UTC)"), "{out}");
        assert!(out.contains("u2le 24159   u2be 24414"), "{out}");
        assert!(out.contains("u1 95"), "{out}");
        // A small value: maybe an offset.
        let out = peek(&[0x64, 0x01, 0, 0, 9, 9, 9, 9], 0, 4, &plain);
        assert!(out.contains("u4le 356"), "{out}");
        // UTF-16 and a xored text.
        let out = peek(b"\0h\0e\0l\0l\0o", 0, 10, &plain);
        assert!(out.contains("UTF-16BE  \"hello\""), "{out}");
        let hidden: Vec<u8> = b"\x01\x02secret".iter().map(|b| b ^ 0x5a).collect();
        let out = peek(&hidden, 0, 8, &plain);
        let xor = out.split("xor with one byte").nth(1).unwrap_or_else(|| panic!("{out}"));
        assert!(xor.lines().nth(1).unwrap().starts_with("  0x5a  \"\\x01\\x02secret\""), "{out}");
        assert!(!out.contains("UTF-16"), "{out}");
        // Zeros and small numbers: no xor, no "offset" for a count.
        let mut zeros = vec![3, 0, 0, 0, 0x64, 1, 0, 0];
        zeros.resize(400, 0);
        let out = peek(&zeros, 0, 8, &plain);
        assert!(!out.contains("xor") && !out.contains("u4le 3 ("), "{out}");
        assert!(peek(&zeros, 4, 4, &plain).contains("u4le 356 (< file size: offset or length? 0x164)"));
        // Random bytes: no text claimed.
        let out = peek(&[0x9c, 0x13, 0xe7, 0x42, 0x88, 0x0d, 0xf1, 0x6a], 0, 8, &plain);
        assert!(!out.contains("UTF-16") && !out.contains("xor"), "{out}");
        // Past the end: what is there.
        assert!(peek(&[1, 2], 1, 16, &plain).starts_with("1 byte at 0x1: 02\n"));
        assert_eq!(date(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(date(951_782_400), "2000-02-29 00:00:00 UTC");
    }
}
