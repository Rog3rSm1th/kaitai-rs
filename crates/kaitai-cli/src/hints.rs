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
    let keep = |lines: Vec<(usize, String)>| -> Vec<(usize, String)> {
        lines.into_iter().filter(|(at, _)| !noise.iter().any(|r| r.contains(at))).collect()
    };
    let (pre, term, wide) = (keep(prefixed(d)), keep(terminated(d)), keep(utf16(d)));
    let xored = xored(d, &noise);
    // Where leads start: numbers pointing there are offsets.
    let mut starts: Vec<(usize, String)> = Vec::new();
    for (at, line) in pre.iter().chain(&term).chain(&wide) {
        starts.push((*at, line.split_once(": ").map_or(line.clone(), |(_, l)| l.to_string())));
    }
    for (r, key, _) in &xored {
        starts.push((r.start, format!("text xored with {key:#04x}")));
    }
    let pointers = pointers(d, &starts, &pre);
    let lines = |v: &[(usize, String)]| v.iter().map(|(_, l)| l.clone()).collect::<Vec<_>>();
    section("strings with their length before them (u1, u2 or u4):", lines(&pre));
    section("NUL-terminated strings:", lines(&term));
    section("UTF-16 text:", lines(&wide));
    section("text xored with one byte:", xored.into_iter().map(|(_, _, l)| l).collect());
    section("numbers pointing at a lead (offsets):", pointers);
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
                // Printable first: it stops at the first other byte.
                if len <= 4096 && ends && text.iter().all(|&b| printable(b)) && texty(text) {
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

/// Bytes that one key (xor) turns into text: 16-byte windows whose best key
/// gives words, merged when the key is the same, in the first 256 KiB. The
/// key is often stored nearby: a header byte equal to it is told.
fn xored(d: &[u8], noise: &[std::ops::Range<usize>]) -> Vec<(std::ops::Range<usize>, u8, String)> {
    use crate::peek::{english, one_char, readable};
    const W: usize = 16;
    let d = &d[..d.len().min(256 << 10)];
    let as_text = |b: &[u8], k: u8| -> String { b.iter().map(|&x| (x ^ k) as char).collect() };
    let mut found: Vec<(std::ops::Range<usize>, u8)> = Vec::new();
    let mut at = 0;
    while at + W <= d.len() {
        let w = &d[at..at + W];
        // Zeros or noise: not for this.
        if w.iter().all(|&b| b == w[0]) || noise.iter().any(|r| r.contains(&at)) {
            at += 4;
            continue;
        }
        let score = |t: &str| readable(t) + english(t);
        // A key must make it much more like words than it is.
        let raw = score(&as_text(w, 0));
        // Keys that make at least 10 of the 16 bytes letters or spaces,
        // counted without decoding: few keys are left to score.
        let mut hits = [0u8; 256];
        for &b in w {
            for c in (b'a'..=b'z').chain(b'A'..=b'Z').chain([b' ']) {
                hits[usize::from(b ^ c)] += 1;
            }
        }
        // 0x20 only swaps the case of letters: text stays text.
        let best = (1..=255u8)
            .filter(|&k| k != 0x20 && hits[usize::from(k)] >= 10)
            .map(|k| (k, as_text(w, k)))
            .filter(|(_, t)| {
                // A window may hold a byte or two of what is around the text.
                let other = t.chars().filter(|&c| !((' '..='~').contains(&c) || c == '\n' || c == '\t')).count();
                !one_char(t) && words(t) && other <= 2
            })
            .map(|(k, t)| (k, score(&t)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((k, _)) = best.filter(|(_, s)| *s >= 0.65 && *s > raw + 0.2) {
            match found.last_mut() {
                Some((r, key)) if *key == k && r.end >= at => r.end = at + W,
                _ => found.push((at..at + W, k)),
            }
        }
        at += 4;
    }
    // What text is made of: letters, digits, spaces, common punctuation.
    let ok = |b: u8, k: u8| {
        let c = b ^ k;
        c.is_ascii_alphanumeric() || b" \n\t.,;:!?'\"-#=()[]/".contains(&c)
    };
    found
        .into_iter()
        .filter_map(|(mut r, k)| {
            // From its first letter (a window may begin in what is before
            // it) to where the text ends.
            // The longest run of text among the windows (they may begin or
            // end in what is around it), from its first letter.
            let (mut best, mut at) = (r.start..r.start, r.start);
            while at < r.end {
                let end = at + d[at..r.end].iter().take_while(|&&b| ok(b, k)).count();
                if end - at > best.len() {
                    best = at..end;
                }
                at = end + 1;
            }
            r.start = best.start;
            while r.start < best.end && !(d[r.start] ^ k).is_ascii_alphabetic() {
                r.start += 1;
            }
            // Back to the start of its first word.
            while r.start > 0 && (d[r.start - 1] ^ k).is_ascii_alphabetic() {
                r.start -= 1;
            }
            r.end = r.start;
            while r.end < d.len() && ok(d[r.end], k) {
                r.end += 1;
            }
            // Not a bracket or a sign it would leave open at its end.
            while r.end > r.start && b"[](){}#=/-:;,'\"".contains(&(d[r.end - 1] ^ k)) {
                r.end -= 1;
            }
            let text: Vec<u8> = d[r.clone()].iter().map(|&b| b ^ k).collect();
            // The whole of it reads as words, with spaces between them.
            let spaces = text.iter().filter(|b| b.is_ascii_whitespace()).count();
            let letters = text.iter().filter(|b| b.is_ascii_alphabetic()).count();
            if text.len() < 12 || letters * 5 < text.len() * 3 || spaces * 16 < text.len() {
                return None;
            }
            // Short ones must hold a common word: chance makes short
            // word-like strings, not words.
            let t = String::from_utf8_lossy(&text);
            if !words(&t) || (text.len() < 24 && !common_word(&t)) {
                return None;
            }
            let shown = quote(&text).replace('\n', "\\n");
            let stored = d[..d.len().min(64)]
                .iter()
                .position(|&b| b == k)
                .filter(|&p| p < r.start)
                .map(|p| format!(" (the byte at {p:#x} is {k:#04x} too: the key?)"))
                .unwrap_or_default();
            let line = format!("{:#x}..{:#x}: with {k:#04x}: {shown}{stored}", r.start, r.end);
            Some((r, k, line))
        })
        .collect()
}

/// Whether `t` holds a common English word of 3 letters or more (or a word
/// files are made of: name, data, file...).
fn common_word(t: &str) -> bool {
    const WORDS: &[&str] = &[
        "the", "and", "for", "you", "not", "are", "but", "all", "any", "can", "was", "one", "our", "out", "day", "get",
        "has", "how", "new", "now", "old", "see", "two", "way", "who", "did", "its", "let", "put", "say", "too", "use",
        "with", "have", "this", "will", "your", "from", "they", "know", "want", "been", "good", "much", "some", "time",
        "very", "when", "come", "here", "just", "like", "long", "make", "many", "more", "only", "over", "such", "take",
        "than", "them", "well", "were", "what", "that", "there", "which", "their", "about", "would", "other", "into",
        "first", "last", "then", "next", "rest", "yet", "nothing", "read", "write", "file", "files", "name", "data",
        "text", "main", "level", "note", "notes", "hello", "world", "test", "info", "error", "value", "version",
        "config", "user", "open", "save", "secret", "key", "end", "start", "size", "type", "list", "item", "items",
        "line", "page", "image", "sound", "log", "message", "date", "time", "true", "false", "none", "null", "default",
        "settings", "password", "admin", "root",
    ];
    t.split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| w.len() >= 3)
        .any(|w| WORDS.contains(&w.to_ascii_lowercase().as_str()))
}

/// Whether `t` reads as words: vowels as in words (a quarter to 60% of the
/// letters), words of 2.5 to 9 letters on average, few capitals. Tables,
/// pixels and code turned into letters by a key are not like that.
fn words(t: &str) -> bool {
    let letters: Vec<char> = t.chars().filter(char::is_ascii_alphabetic).collect();
    if letters.len() < 6 {
        return false;
    }
    let vowels = letters.iter().filter(|c| "aeiouAEIOU".contains(**c)).count() as f64 / letters.len() as f64;
    let upper = letters.iter().filter(|c| c.is_ascii_uppercase()).count() as f64 / letters.len() as f64;
    let runs: Vec<usize> = t.split(|c: char| !c.is_ascii_alphabetic()).map(str::len).filter(|&n| n > 0).collect();
    let mean = letters.len() as f64 / runs.len().max(1) as f64;
    // `lEfk`, `oxUfei`: a capital after a small letter is rare in text.
    let camel = t.as_bytes().windows(2).any(|p| p[0].is_ascii_lowercase() && p[1].is_ascii_uppercase());
    (0.25..=0.6).contains(&vowels) && upper <= 0.3 && (2.5..=9.0).contains(&mean) && !camel
}

/// u4 (le or be), in the first 256 bytes, the last 32 or just after a
/// length-prefixed string (a record), whose value is where a lead starts.
fn pointers(d: &[u8], starts: &[(usize, String)], records: &[(usize, String)]) -> Vec<String> {
    let mut places: Vec<usize> = (0..d.len().min(256)).chain(d.len().saturating_sub(32)..d.len()).collect();
    for (at, _) in records {
        places.extend(*at..(*at + 300).min(d.len()));
    }
    places.sort_unstable();
    places.dedup();
    let starts: std::collections::HashMap<usize, &String> = starts.iter().map(|(s, w)| (*s, w)).collect();
    let mut out = Vec::new();
    for at in places {
        let Some(b) = d.get(at..at + 4) else { continue };
        for (order, v) in
            [("le", u32::from_le_bytes([b[0], b[1], b[2], b[3]])), ("be", u32::from_be_bytes([b[0], b[1], b[2], b[3]]))]
        {
            let v = v as usize;
            // Not itself, nor right after: a pointer goes elsewhere.
            if v < 8 || (at..at + 8).contains(&v) {
                continue;
            }
            if let Some(what) = starts.get(&v) {
                out.push(format!("{at:#x}: u4{order} {v:#x} → {what}"));
                break;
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
        // Text xored with a key stored before it, and a pointer to a string.
        let mut x = b"HDR\x5c\x10\x00\x00\x00".to_vec();
        x.extend(b"Read me first, then the rest.".iter().map(|b| b ^ 0x5c));
        x.extend_from_slice(&[0x01, 0x02, 0x03]);
        x.extend_from_slice(&5u16.to_le_bytes());
        x.extend_from_slice(b"notes\0");
        x.extend_from_slice(&0x28u32.to_le_bytes());
        let out = hints(&x, false, &plain);
        assert!(
            out.contains(
                "0x8..0x25: with 0x5c: \"Read me first, then the rest.\" (the byte at 0x3 is 0x5c too: the key?)"
            ),
            "{out}"
        );
        assert!(out.contains("0x30: u4le 0x28 → u2le 5, then \"notes\""), "{out}");
    }
}
