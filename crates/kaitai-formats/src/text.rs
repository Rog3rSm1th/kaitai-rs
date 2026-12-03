//! Telling text from other bytes without knowing its language: text is made
//! of printable characters (ASCII or UTF-8), separated by spaces about one
//! time in six, and its most frequent byte is almost always the space.

/// Share of `b` that is printable: ASCII characters, tabs and line breaks,
/// and well-formed UTF-8 sequences (letters of any script).
pub fn printable(b: &[u8]) -> f64 {
    if b.is_empty() {
        return 0.0;
    }
    let mut good = 0;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'\n' || c == b'\r' || c == b'\t' || (0x20..0x7f).contains(&c) {
            good += 1;
            i += 1;
            continue;
        }
        // A UTF-8 sequence: its length from its first byte.
        let n = match c {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => 0,
        };
        match b.get(i..i + n).and_then(|s| std::str::from_utf8(s).ok()) {
            Some(s) if n > 0 && !s.chars().any(char::is_control) => {
                good += n;
                i += n;
            }
            _ => i += 1,
        }
    }
    good as f64 / b.len() as f64
}

/// Share of spaces, tabs and line breaks.
pub fn spaces(b: &[u8]) -> f64 {
    if b.is_empty() {
        return 0.0;
    }
    b.iter().filter(|c| matches!(c, b' ' | b'\n' | b'\r' | b'\t')).count() as f64 / b.len() as f64
}

/// The most frequent byte, and its share.
pub fn mode(b: &[u8]) -> (u8, f64) {
    let mut counts = [0usize; 256];
    for &x in b {
        counts[usize::from(x)] += 1;
    }
    let (byte, n) = counts.iter().enumerate().max_by_key(|(_, n)| **n).unwrap_or((0, &0));
    (byte as u8, *n as f64 / b.len().max(1) as f64)
}

/// Share of letters (of any script) among the characters of `b`.
pub fn letters(b: &[u8]) -> f64 {
    let s = String::from_utf8_lossy(b);
    let n = s.chars().count();
    if n == 0 {
        return 0.0;
    }
    s.chars().filter(|c| c.is_alphabetic()).count() as f64 / n as f64
}

/// Whether `b` reads as text: nearly all printable, half of it letters (of
/// any script), with spaces between words (from a twentieth to two fifths
/// of it), no byte everywhere.
pub fn text_like(b: &[u8]) -> bool {
    let s = spaces(b);
    b.len() >= 12 && printable(b) >= 0.95 && letters(b) >= 0.5 && (0.05..=0.4).contains(&s) && mode(b).1 <= 0.4
}

/// Whether `b` has the structure of writing, in any alphabetic language: at
/// least 3 words of 2 to 12 characters on average, no capital inside a word,
/// and letters that repeat as in a language (index of coincidence above
/// 0.045; letters drawn at random give 1 / the size of the alphabet, 0.038
/// for 26 letters, 0.03 for 33).
pub fn prose(b: &[u8]) -> bool {
    let s = String::from_utf8_lossy(b);
    let words: Vec<&str> = s.split_whitespace().collect();
    let chars: usize = words.iter().map(|w| w.chars().count()).sum();
    if words.len() < 3 || !(2.0..=12.0).contains(&(chars as f64 / words.len() as f64)) {
        return false;
    }
    let camel = s.chars().zip(s.chars().skip(1)).any(|(a, b)| a.is_lowercase() && b.is_uppercase());
    let letters: Vec<char> = s.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect();
    let n = letters.len();
    // Too few letters: the index means little.
    let ic = if n >= 60 {
        let mut counts = std::collections::HashMap::new();
        for c in &letters {
            *counts.entry(*c).or_insert(0usize) += 1;
        }
        counts.values().map(|&k| k * k.saturating_sub(1)).sum::<usize>() as f64 / (n * (n - 1)) as f64
    } else {
        1.0
    };
    // A table repeats itself every few bytes; writing does not.
    let b: Vec<char> = s.chars().collect();
    let periodic = (2..=16).any(|p| {
        let same = b.iter().zip(b.iter().skip(p)).filter(|(x, y)| x == y).count();
        b.len() > p && same * 2 > b.len() - p
    });
    !camel && !periodic && ic >= 0.045
}

/// How much `b` looks like text, to rank keys: printable, and spaces near
/// one in six.
pub fn score(b: &[u8]) -> f64 {
    printable(b) - (spaces(b) - 0.17).abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_text() {
        assert!(text_like(b"Hello, world! nothing yet"));
        assert!(text_like("Привет, мир: ничего пока нет".as_bytes()));
        assert!(text_like("Ça marche, même en français.".as_bytes()));
        assert!(!text_like(b"HelloWorldNothingYetAtAll"), "no spaces");
        assert!(!text_like(&[0x9c, 0x13, 0xe7, 0x42, 0x88, 0x0d, 0xf1, 0x6a, 0x20, 0x41, 0x42, 0x43, 0x44]));
        assert!(!text_like(b"            "), "only spaces");
        assert!(!text_like(b"2=&' xt <1:t <1t&1' z"), "few letters");
        assert_eq!(printable("é".as_bytes()), 1.0);
        assert_eq!(printable(&[0xc3]), 0.0);
        assert_eq!(mode(b"aab").0, b'a');
        assert!(score(b"a few words here") > score(b"\x01\x02\x03\x04"));
        assert!(prose(b"Hello, world! nothing yet, then the rest of it."));
        assert!(prose("Привет, мир: здесь ничего нет, правда.".as_bytes()));
        assert!(!prose(b"xOKN GO LCXY"), "a capital inside a word");
        assert!(!prose(b"wvvtw' //wvvtt' //wvvtr' //wvvts' //"), "a table");
    }
}
