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
    // Files and streams inside: offsets in a header point at them.
    for e in kaitai_formats::scan(d).found {
        starts.push((e.offset, format!("{} ({} bytes)", e.id, e.len)));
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
                // `NOTA 00 02` at the start: a magic then a big-endian
                // version is as likely as a string and its NUL.
                let or = match d.get(end + 1) {
                    Some(&b) if b != 0 && at < 16 => format!(", or {} bytes then u2be {:#x} at {end:#x}", end - at, b),
                    _ => String::new(),
                };
                out.push((at, format!("{at:#x}: {} ({} bytes + NUL{or})", quote(&d[at..end]), end - at)));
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
    // (start, end, big-endian, text)
    let mut runs: Vec<(usize, usize, bool, Vec<u8>)> = Vec::new();
    for big in [false, true] {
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
                runs.push((at, i, big, text));
                at = i;
            } else {
                at += 1;
            }
        }
    }
    runs.sort_by_key(|r| r.0);
    // A length before the text (in characters or bytes): where it starts.
    let prefix = |start: usize, big: bool, n: usize| -> Option<(usize, String)> {
        let b = d.get(start.checked_sub(2)?..start)?;
        let v = usize::from(if big { u16::from_be_bytes([b[0], b[1]]) } else { u16::from_le_bytes([b[0], b[1]]) });
        let order = if big { "be" } else { "le" };
        (v == n || v == 2 * n).then(|| (start - 2, format!(" after u2{order} {v} at {:#x}", start - 2)))
    };
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut i = 0;
    while i < runs.len() {
        let r = &runs[i];
        // The same bytes read both ways, one byte apart.
        let other = runs.get(i + 1).filter(|o| o.0 < r.1 && o.2 != r.2);
        let pick = match other {
            None => vec![r],
            Some(o) => {
                let (le, be) = if r.2 { (o, r) } else { (r, o) };
                match (prefix(le.0, false, le.3.len()).is_some(), prefix(be.0, true, be.3.len()).is_some()) {
                    // Both with a length before (a 0 ending what is before
                    // makes one): little-endian, far more common.
                    (true, _) => vec![le],
                    (false, true) => vec![be],
                    // A letter more is not much: both readings.
                    _ if le.3.len().abs_diff(be.3.len()) <= 1 => vec![le, be],
                    _ => vec![if le.3.len() > be.3.len() { le } else { be }],
                }
            }
        };
        i += if other.is_some() { 2 } else { 1 };
        let line = |r: &(usize, usize, bool, Vec<u8>)| {
            let name = if r.2 { "UTF-16BE" } else { "UTF-16LE" };
            let len = prefix(r.0, r.2, r.3.len());
            let after = len.as_ref().map(|(_, s)| s.clone()).unwrap_or_default();
            (len.map_or(r.0, |(p, _)| p), format!("{:#x}: {name} {} ({} bytes{after})", r.0, quote(&r.3), r.1 - r.0))
        };
        match pick.as_slice() {
            [one] => out.push(line(one)),
            [le, be] => out.push((
                le.0.min(be.0),
                format!("{:#x}: UTF-16 {} (LE at {:#x}, or BE at {:#x})", le.0.min(be.0), quote(&le.3), le.0, be.0),
            )),
            _ => {}
        }
    }
    out
}

/// u4/u8 equal to the file size, or to it minus up to 16 (a size that
/// leaves out a header), u2 equal to it, in the first 4 KiB or the last 64
/// bytes (one per offset).
fn sizes(d: &[u8], size: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut taken = 0;
    let tail = d.len().saturating_sub(64).max(4096.min(d.len()));
    for at in (0..d.len().min(4096)).chain(tail..d.len()) {
        for (n, name) in [(8usize, "u8"), (4, "u4"), (2, "u2")] {
            for (order, big) in [("le", false), ("be", true)] {
                let Some(b) = d.get(at..at + n) else { continue };
                let it: Box<dyn Iterator<Item = &u8>> = if big { Box::new(b.iter()) } else { Box::new(b.iter().rev()) };
                let v = it.fold(0u64, |a, &x| (a << 8) | u64::from(x)) as usize;
                // Random u2 are near any size: only an exact one counts.
                // In a small file, small numbers (ids, counts) are near its
                // size by chance: only the size itself.
                let near = if n == 2 || size < 1024 {
                    v == size && v > 255.min(size)
                } else {
                    v > 64 && v <= size && size - v <= 16
                };
                // One reading of some bytes (a u4be is a shifted u4le too).
                if near && at >= taken {
                    let rel = if v == size { String::new() } else { format!(" - {}", size - v) };
                    out.push(format!("{at:#x}: {name}{order} {v} = file size{rel}"));
                    taken = at + n;
                }
            }
        }
    }
    out
}

/// Bytes that one key (xor) turns into text, whatever its language: in each
/// 32-byte window, the key that makes it most like text (printable, half
/// letters of any script, spaces between words), when it did not read as
/// text before; windows of one key merged, in the first 256 KiB. Told only
/// when the key is also a byte of the header (its first 64 bytes, before
/// the text), where formats keep it: tables and code turned into
/// something like text by some key are common, and nothing tells them from
/// text without knowing its language. Text shorter than 20 bytes is not
/// looked for; `kaitai peek` tries every key on given bytes.
fn xored(d: &[u8], noise: &[std::ops::Range<usize>]) -> Vec<(std::ops::Range<usize>, u8, String)> {
    use crate::text::{letters, printable, prose, score, spaces, text_like};
    const W: usize = 32;
    let d = &d[..d.len().min(256 << 10)];
    let decode = |b: &[u8], k: u8| -> Vec<u8> { b.iter().map(|&x| x ^ k).collect() };
    let mut found: Vec<(std::ops::Range<usize>, u8)> = Vec::new();
    let mut at = 0;
    while at + W <= d.len() {
        let w = &d[at..at + W];
        // Text with its spaces is text already.
        let plain = printable(w) >= 0.9 && spaces(w) >= 0.05;
        if !plain && !noise.iter().any(|r| r.contains(&at)) {
            // Keys that make most bytes printable or UTF-8, counted first.
            let mut hits = [0u8; 256];
            for &b in w {
                for c in (0x20u8..0x7f).chain([b'\n']) {
                    hits[usize::from(b ^ c)] += 1;
                }
                if b & 0x80 != 0 {
                    // Bytes of UTF-8 stay above 0x7f with keys below 0x80.
                    for k in 0..0x80u8 {
                        hits[usize::from(k)] += 1;
                    }
                }
            }
            // 0x20 swaps the case of letters only; 0x09, 0x0a, 0x0d and 0x20
            // turn the zeros between strings into spaces or lines.
            let best = (1..=255u8)
                .filter(|&k| !matches!(k, 0x09 | 0x0a | 0x0d | 0x20) && hits[usize::from(k)] as usize * 10 >= W * 8)
                .map(|k| (k, decode(w, k)))
                .filter(|(_, t)| printable(t) >= 0.85 && letters(t) >= 0.5 && spaces(t) >= 0.05)
                .max_by(|a, b| (score(&a.1) + letters(&a.1)).total_cmp(&(score(&b.1) + letters(&b.1))));
            // A window may hold a few bytes of what is around the text.
            if let Some((k, _)) = best {
                match found.last_mut() {
                    Some((r, key)) if *key == k && r.end >= at => r.end = at + W,
                    _ => found.push((at..at + W, k)),
                }
            }
        }
        at += 8;
    }
    // What text is made of, as bytes: printable ASCII, spaces, UTF-8.
    let ok = |b: u8, k: u8| {
        let c = b ^ k;
        (0x20..0x7f).contains(&c) || c == b'\n' || c == b'\r' || c == b'\t' || c >= 0x80
    };
    found
        .into_iter()
        .filter_map(|(r, k)| {
            // The longest run of text among the windows (they may begin or
            // end in what is around it).
            let (mut best, mut at) = (r.start..r.start, r.start);
            while at < r.end {
                let end = at + d[at..r.end].iter().take_while(|&&b| ok(b, k)).count();
                if end - at > best.len() {
                    best = at..end;
                }
                at = end + 1;
            }
            let mut r = best;
            while r.end < d.len() && ok(d[r.end], k) {
                r.end += 1;
            }
            // Bytes above 0x7f are text only as well-formed UTF-8: the
            // longest well-formed part.
            let dec = decode(&d[r.clone()], k);
            let (mut part, mut at) = (0..0, 0);
            while at < dec.len() {
                let (len, skip) = match std::str::from_utf8(&dec[at..]) {
                    Ok(_) => (dec.len() - at, dec.len() - at),
                    Err(e) => (e.valid_up_to(), e.valid_up_to() + e.error_len().unwrap_or(1)),
                };
                if len > part.len() {
                    part = at..at + len;
                }
                at += skip.max(1);
            }
            r = r.start + part.start..r.start + part.end;
            // From the first word of two letters to the last (and the sign
            // ending it): around the text, bytes decode to signs as often.
            // Zeros around it decode to the key: not letters. A word: 3
            // letters (bytes of UTF-8 count), no capital after a small one.
            let letter = |i: usize| {
                let c = d[i] ^ k;
                d[i] != 0 && (c.is_ascii_alphabetic() || c >= 0x80)
            };
            let word = |i: usize| {
                i + 3 <= d.len()
                    && (i..i + 3).all(letter)
                    && !(i..i + 2).any(|j| (d[j] ^ k).is_ascii_lowercase() && (d[j + 1] ^ k).is_ascii_uppercase())
            };
            while r.start + 3 <= r.end && !word(r.start) {
                r.start += 1;
            }
            // A short first word (`Le chat`): after a byte that is not a
            // letter (a header ends right before it).
            let short = (1..=2).find(|&n| {
                r.start > n
                    && d[r.start - 1] ^ k == b' '
                    && (r.start - 1 - n..r.start - 1).all(letter)
                    && (r.start - 1 - n == 0 || !(d[r.start - 2 - n] ^ k).is_ascii_alphabetic())
            });
            if let Some(n) = short {
                r.start -= n + 1;
            }
            while r.end >= r.start + 3 && !word(r.end - 3) {
                r.end -= 1;
            }
            if r.end < d.len() && b".!?".contains(&(d[r.end] ^ k)) {
                r.end += 1;
            }
            let text = decode(&d[r.clone()], k);
            if text.len() < 20 || !text_like(&text) || !prose(&text) {
                return None;
            }
            let shown: String = String::from_utf8_lossy(&text).chars().take(40).collect();
            let more = if shown.chars().count() < String::from_utf8_lossy(&text).chars().count() { "…" } else { "" };
            let shown = format!("\"{}{more}\"", shown.replace('\n', "\\n"));
            let stored = d[..d.len().min(64)].iter().position(|&b| b == k).filter(|&p| p < r.start)?;
            let line = format!(
                "{:#x}..{:#x}: with {k:#04x}: {shown} (the key is also the byte at {stored:#x})",
                r.start, r.end
            );
            Some((r, k, line))
        })
        // The same text found twice (windows of another key between).
        .fold(Vec::new(), |mut out: Vec<(std::ops::Range<usize>, u8, String)>, x| {
            if !out.iter().any(|(r, k, _)| *k == x.1 && r.start < x.0.end && x.0.start < r.end) {
                out.push(x);
            }
            out
        })
}

/// u4 (le or be), in the first 256 bytes, the last 32 or just after a
/// length-prefixed string (a record), whose value is where a lead starts.
fn pointers(d: &[u8], starts: &[(usize, String)], records: &[(usize, String)]) -> Vec<String> {
    let mut places: Vec<usize> = (0..d.len().min(256)).chain(d.len().saturating_sub(32)..d.len()).collect();
    // Records near the start: deep in a large file, chance takes over.
    for (at, _) in records.iter().filter(|(at, _)| *at < 1 << 20).take(64) {
        places.extend(*at..(*at + 300).min(d.len()));
    }
    places.sort_unstable();
    places.dedup();
    let starts: std::collections::HashMap<usize, &String> = starts.iter().map(|(s, w)| (*s, w)).collect();
    let mut hits: Vec<(usize, &str, usize, &String)> = Vec::new();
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
                hits.push((at, order, v, what));
            }
        }
    }
    // A format has one byte order: the one most pointers are in.
    let le = hits.iter().filter(|h| h.1 == "le").count();
    let order = if le * 2 >= hits.len() { "le" } else { "be" };
    let mut kept: Vec<(usize, &str, usize, &String)> = Vec::new();
    for h in hits {
        // Two readings of the same bytes: the first.
        if h.1 != order || kept.last().is_some_and(|k| h.0 < k.0 + 4) {
            continue;
        }
        kept.push(h);
    }
    let mut out: Vec<String> = kept.iter().map(|(at, o, v, what)| format!("{at:#x}: u4{o} {v:#x} → {what}")).collect();
    // Pointers at a fixed stride are a table of records; a number of the
    // header pointing at or just before the first is where it starts.
    let ats: Vec<usize> = kept.iter().map(|k| k.0).collect();
    let mut i = 0;
    while i + 1 < ats.len() {
        let stride = ats[i + 1] - ats[i];
        let mut j = i + 1;
        while j + 1 < ats.len() && ats[j + 1] - ats[j] == stride {
            j += 1;
        }
        // Two may be chance: three at one stride are a table.
        if (4..=256).contains(&stride) && j - i >= 2 {
            let first = ats[i];
            let start = (0..d.len().min(64).saturating_sub(3)).find_map(|h| {
                let b = [d[h], d[h + 1], d[h + 2], d[h + 3]];
                let v = if order == "le" { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } as usize;
                (v >= 16 && v <= first && first - v < stride).then_some((h, v))
            });
            let n = j - i + 1;
            out.push(match start {
                Some((h, v)) => format!(
                    "{v:#x}: a table of {n}+ records of {stride} bytes (u4{order} at {h:#x} points at it), each with an offset at +{}",
                    first - v
                ),
                None => format!("{first:#x}: offsets every {stride} bytes ({n} of them): a table of records"),
            });
        }
        i = j;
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
