//! `kaitai diff`: several files of one format, byte by byte. What is the same
//! in all of them is magic, version or flags; what differs are the fields;
//! a number that follows the size of each file is a size field.

use std::fmt::Write as _;
use std::ops::Range;

use crate::render::Style;

const PER_LINE: usize = 16;

pub fn diff(files: &[(String, Vec<u8>)], range: Range<usize>, style: &Style) -> String {
    let mut out = String::new();
    let longest = files.iter().map(|(_, d)| d.len()).max().unwrap_or(0);
    let range = range.start.min(longest)..range.end.min(longest);
    let width = files.iter().map(|(n, _)| n.chars().count()).max().unwrap_or(0).min(24);
    let digits = format!("{:x}", longest.max(1)).len().max(8);
    let same_at = |at: usize| {
        let mut bytes = files.iter().map(|(_, d)| d.get(at));
        let first = bytes.next().flatten();
        first.is_some() && bytes.all(|b| b == first)
    };
    let mut line = range.start - range.start % PER_LINE;
    while line < range.end {
        for (k, (name, data)) in files.iter().enumerate() {
            let mut hex = String::new();
            for at in line..line + PER_LINE {
                if at == line + PER_LINE / 2 {
                    hex.push(' ');
                }
                match data.get(at).filter(|_| range.contains(&at)) {
                    Some(b) if same_at(at) => hex.push_str(&style.dim(&format!("{b:02x} "))),
                    Some(b) => hex.push_str(&style.paint("33", &format!("{b:02x} "))),
                    None => hex.push_str("   "),
                }
            }
            let offset = if k == 0 { format!("{line:0digits$x}") } else { " ".repeat(digits) };
            let short: String = name.chars().take(width).collect();
            let _ = writeln!(out, "{}  {short:<width$}  {}", style.dim(&offset), hex.trim_end());
        }
        // Where the files differ.
        let mut marks = String::new();
        for at in line..line + PER_LINE {
            if at == line + PER_LINE / 2 {
                marks.push(' ');
            }
            let differ = range.contains(&at) && at < longest && !same_at(at);
            marks.push_str(if differ { "^^ " } else { "   " });
        }
        if marks.contains('^') {
            let _ =
                writeln!(out, "{}  {}  {}", " ".repeat(digits), " ".repeat(width), style.paint("33", marks.trim_end()));
        }
        line += PER_LINE;
    }
    out.push_str(&summary(files, range, style));
    out
}

/// What the files have in common: the ranges the same in all (magic,
/// version), the numbers that follow each file's size, the sizes.
pub fn summary(files: &[(String, Vec<u8>)], range: Range<usize>, style: &Style) -> String {
    let mut out = String::new();
    let longest = files.iter().map(|(_, d)| d.len()).max().unwrap_or(0);
    let shortest = files.iter().map(|(_, d)| d.len()).min().unwrap_or(0);
    let range = range.start.min(longest)..range.end.min(longest);
    let same_at = |at: usize| {
        let mut bytes = files.iter().map(|(_, d)| d.get(at));
        let first = bytes.next().flatten();
        first.is_some() && bytes.all(|b| b == first)
    };
    let mut same = Vec::new();
    let mut at = range.start;
    while at < range.end.min(shortest) {
        if same_at(at) {
            let start = at;
            while at < range.end.min(shortest) && same_at(at) {
                at += 1;
            }
            same.push(start..at);
        } else {
            at += 1;
        }
    }
    // Zeros next to bytes that differ are the high bytes of a number that
    // differs (a u4be offset), not something the same in all.
    let differs = |at: usize| at < longest && !same_at(at);
    let shown: Vec<String> = same
        .iter()
        .filter(|r| {
            let zeros = files[0].1[r.start..r.end].iter().all(|&b| b == 0);
            !(zeros && r.len() <= 3 && (differs(r.end) || (r.start > 0 && differs(r.start - 1))))
        })
        .filter(|r| r.len() >= 2)
        .map(|r| {
            let bytes = &files[0].1[r.clone()];
            let text: String = bytes.iter().map(|&b| if b.is_ascii_graphic() { b as char } else { '.' }).collect();
            let printable = bytes.iter().filter(|b| b.is_ascii_graphic()).count() * 2 >= bytes.len();
            let text = if printable { format!(" \"{text}\"") } else { String::new() };
            format!("{:#x}..{:#x}{text}", r.start, r.end)
        })
        .collect();
    if !shown.is_empty() {
        let _ = writeln!(out, "{}", style.dim(&format!("same in all: {}", shown.join(", "))));
    }
    for hint in size_fields(files, range.start..range.end.min(shortest)) {
        let _ = writeln!(out, "{}", style.dim(&hint));
    }
    if range.end < longest {
        let _ = writeln!(out, "{}", style.dim(&format!("(the first {} bytes compared: -l for more)", range.end)));
    }
    if longest != shortest {
        let sizes: Vec<String> = files.iter().map(|(_, d)| d.len().to_string()).collect();
        let _ = writeln!(out, "{}", style.dim(&format!("sizes: {}", sizes.join(", "))));
    }
    out
}

/// Numbers that are the size of their file, give or take the same amount in
/// all of them (`u4le at 0x4 = file size - 8`).
pub fn size_fields(files: &[(String, Vec<u8>)], range: Range<usize>) -> Vec<String> {
    let mut out = Vec::new();
    // Different sizes are needed to tell a size from a constant.
    let sizes: Vec<i64> = files.iter().map(|(_, d)| d.len() as i64).collect();
    if sizes.iter().all(|&s| s == sizes[0]) {
        return out;
    }
    for at in range {
        // The widest reading first, then no narrower one at that offset.
        for (n, name) in [(8usize, "u8"), (4, "u4"), (2, "u2")] {
            for (order, big) in [("le", false), ("be", true)] {
                let values: Option<Vec<i64>> = files
                    .iter()
                    .map(|(_, d)| {
                        let b = d.get(at..at + n)?;
                        let it: Box<dyn Iterator<Item = &u8>> =
                            if big { Box::new(b.iter()) } else { Box::new(b.iter().rev()) };
                        Some(it.fold(0u64, |a, &x| (a << 8) | u64::from(x)) as i64)
                    })
                    .collect();
                let Some(values) = values else { continue };
                let delta = values[0] - sizes[0];
                let taken = out.iter().any(|l: &String| l.contains(&format!(" at {at:#x} ")));
                if !taken && delta.abs() <= 64 && values.iter().zip(&sizes).all(|(v, s)| v - s == delta) {
                    let rel = match delta {
                        0 => String::new(),
                        d if d < 0 => format!(" - {}", -d),
                        d => format!(" + {d}"),
                    };
                    out.push(format!("{name}{order} at {at:#x} = file size{rel} in all: a size field"));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares() {
        let file = |version: u8, body: &[u8]| {
            let mut d = b"MAG1".to_vec();
            d.push(version);
            d.extend_from_slice(&((body.len() + 9) as u32).to_le_bytes());
            d.extend_from_slice(body);
            d
        };
        let files = vec![("a.bin".to_string(), file(1, b"hello")), ("b.bin".to_string(), file(2, b"hello world"))];
        let plain = Style { color: false, all: false, offsets: false };
        let out = diff(&files, 0..64, &plain);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "00000000  a.bin  4d 41 47 31 01 0e 00 00  00 68 65 6c 6c 6f", "{out}");
        assert_eq!(lines[1], "          b.bin  4d 41 47 31 02 14 00 00  00 68 65 6c 6c 6f 20 77");
        assert_eq!(lines[2], "                             ^^ ^^                          ^^ ^^");
        assert!(out.contains("same in all: 0x0..0x4 \"MAG1\", 0x6..0xe \"...hello\""), "{out}");
        assert!(out.contains("u4le at 0x5 = file size in all: a size field"), "{out}");
        assert!(!out.contains("u2le at 0x5"), "{out}");
        assert!(out.ends_with("sizes: 14, 20\n"));
    }
}
