//! Finding files inside files, like binwalk: gallery formats by their
//! signature (confirmed by parsing them), zlib and gzip streams (confirmed
//! by inflating them).

use kaitai_rt::tree::{Ctx, Value};
use miniz_oxide::inflate::core::{decompress, inflate_flags, DecompressorOxide};
use miniz_oxide::inflate::TINFLStatus;

use crate::{find, Format, FORMATS};

/// Something found by [`scan`].
#[derive(Debug, Clone)]
pub struct Embedded {
    pub offset: usize,
    /// Bytes it takes: up to the farthest bytes its parser reads.
    pub len: usize,
    /// The gallery format, or `zlib` (a raw zlib stream, not a gallery format).
    pub id: &'static str,
    /// The gallery format, to parse it with.
    pub format: Option<&'static Format>,
    /// For compressed streams: the inflated size.
    pub inflated: Option<usize>,
}

/// Signatures that are not the start of the gallery spec (no `contents` in
/// first place) or too short to search alone, made stronger.
const EXTRA: &[(&[u8], &str)] = &[
    (b"PK\x03\x04", "zip"),
    (b"\xff\xd8\xff", "jpeg"),
    (b"GIF87a", "gif"),
    (b"GIF89a", "gif"),
    (b"OggS\x00", "ogg"),
    (b"ID3\x03", "id3v2_3"),
    (b"ID3\x04", "id3v2_4"),
];

/// Formats made of zlib streams: theirs are not reported.
const ZLIB_INSIDE: &[&str] = &["png"];

/// At most this many results, and parse attempts.
const MAX_FOUND: usize = 512;
const MAX_TRIES: usize = 20_000;
/// Inflating stops there (the stream is still reported).
const MAX_INFLATED: usize = 256 << 20;

/// Formats and compressed streams found in `data`, by offset. A format is
/// reported where its signature is and it parses; occurrences of a format
/// inside a larger one of the same format (zip entries…), and the zlib
/// streams of formats made of them (PNG data), are left out.
pub fn scan(data: &[u8]) -> Vec<Embedded> {
    // Signatures by first byte, longest first; only distinctive ones.
    let mut sigs: Vec<(&[u8], &'static Format)> = FORMATS
        .iter()
        .filter_map(|f| f.signature.map(|s| (s, f)))
        .filter(|(s, _)| s.len() >= 4 && s.iter().filter(|b| **b != 0).count() >= 3)
        .chain(EXTRA.iter().filter_map(|(s, id)| Some((*s, find(id)?))))
        .collect();
    sigs.sort_by_key(|(s, _)| std::cmp::Reverse(s.len()));
    let mut by_byte: Vec<Vec<(&[u8], &Format)>> = vec![Vec::new(); 256];
    for (s, f) in sigs {
        by_byte[s[0] as usize].push((s, f));
    }
    let gzip = find("gzip");
    let mut found: Vec<Embedded> = Vec::new();
    let mut tries = 0;
    let inside = |found: &[Embedded], off: usize, id: &str| {
        found.iter().any(|e| off < e.offset + e.len && (e.id == id || (id == "zlib" && ZLIB_INSIDE.contains(&e.id))))
    };
    for off in 0..data.len() {
        if found.len() >= MAX_FOUND || tries >= MAX_TRIES {
            break;
        }
        let rest = &data[off..];
        let mut hit = None;
        for (s, f) in &by_byte[rest[0] as usize] {
            if !rest.starts_with(s) || inside(&found, off, f.id) {
                continue;
            }
            tries += 1;
            if let Some(len) = parsed_len(f, rest).filter(|&n| n > s.len()) {
                hit = Some(Embedded { offset: off, len, id: f.id, format: Some(f), inflated: None });
                break;
            }
        }
        if hit.is_none() && rest.len() > 18 && rest[..3] == [0x1f, 0x8b, 8] && !inside(&found, off, "gzip") {
            tries += 1;
            hit = gzip_len(rest).map(|(len, n)| Embedded {
                offset: off,
                len,
                id: "gzip",
                format: gzip,
                inflated: Some(n),
            });
        }
        if hit.is_none() && is_zlib_header(rest) && !inside(&found, off, "zlib") {
            tries += 1;
            hit = inflate(rest, true).filter(|&(len, _)| len > 8).map(|(len, n)| Embedded {
                offset: off,
                len,
                id: "zlib",
                format: None,
                inflated: Some(n),
            });
        }
        found.extend(hit);
    }
    found
}

/// Bytes read when parsing `data` as `f`, if it parses. Instances are
/// evaluated too, near the root: formats whose header says where the rest
/// is (`pos:` instances) parse from any bytes that start with their
/// signature; what they point at must be readable.
fn parsed_len(f: &Format, data: &[u8]) -> Option<usize> {
    let mut ctx = Ctx { instances: true, depth: 3, max_items: 4, max_nodes: 64, max_bytes: 0, ..Ctx::default() };
    match (f.parse)(data, &mut ctx) {
        Ok(tree) if !has_error(&tree) => extent(&tree, None),
        _ => None,
    }
}

/// The end of the farthest bytes read, instances included (`span`: the
/// field's own).
fn extent(v: &Value, span: Option<(usize, usize)>) -> Option<usize> {
    let own = span.map(|(_, b)| b);
    let inner = match v {
        Value::Struct(s) => s.span.map(|(_, b)| b).max(s.fields.iter().filter_map(|f| extent(&f.value, f.span)).max()),
        Value::List(items) => items.iter().filter_map(|i| extent(i, None)).max(),
        _ => None,
    };
    own.max(inner)
}

fn has_error(v: &Value) -> bool {
    match v {
        Value::Error(_) => true,
        Value::Struct(s) => s.fields.iter().any(|f| has_error(&f.value)),
        Value::List(items) => items.iter().any(has_error),
        _ => false,
    }
}

/// CMF/FLG of a zlib stream: deflate, a window of at most 32 KiB, no preset
/// dictionary, valid check bits.
fn is_zlib_header(d: &[u8]) -> bool {
    d.len() > 8
        && d[0] & 0x0f == 8
        && d[0] >> 4 <= 7
        && d[1] & 0x20 == 0
        && (u16::from(d[0]) << 8 | u16::from(d[1])) % 31 == 0
}

/// A gzip member: its length and inflated size.
fn gzip_len(d: &[u8]) -> Option<(usize, usize)> {
    let flags = d[3];
    if flags & 0xe0 != 0 {
        return None;
    }
    let mut p = 10;
    if flags & 4 != 0 {
        p += 2 + usize::from(u16::from_le_bytes([*d.get(10)?, *d.get(11)?]));
    }
    for bit in [8, 16] {
        if flags & bit != 0 {
            p += d.get(p..)?.iter().position(|&b| b == 0)? + 1;
        }
    }
    if flags & 2 != 0 {
        p += 2;
    }
    let (len, n) = inflate(d.get(p..)?, false)?;
    let end = p + len + 8;
    (end <= d.len()).then_some((end, n))
}

/// Inflates a zlib (`zlib`) or raw deflate stream at the start of `d`:
/// (compressed length, inflated size).
fn inflate(d: &[u8], zlib: bool) -> Option<(usize, usize)> {
    let mut r = DecompressorOxide::new();
    // A ring buffer: only the sizes matter.
    let mut out = vec![0u8; 1 << 16];
    let (mut inp, mut outp, mut total) = (0, 0, 0);
    let flags = if zlib { inflate_flags::TINFL_FLAG_PARSE_ZLIB_HEADER } else { 0 };
    loop {
        let (status, read, written) = decompress(&mut r, &d[inp..], &mut out, outp, flags);
        inp += read;
        total += written;
        outp = (outp + written) & (out.len() - 1);
        match status {
            TINFLStatus::Done => return Some((inp, total)),
            TINFLStatus::HasMoreOutput if total < MAX_INFLATED => {}
            TINFLStatus::HasMoreOutput => return Some((inp, total)),
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zlib(data: &[u8]) -> Vec<u8> {
        miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
    }

    #[test]
    fn finds_formats_and_streams() {
        let text = b"hello hello hello hello hello hello, embedded world".repeat(20);
        let z = zlib(&text);
        // A gzip member: header, raw deflate, CRC32 and size.
        let mut gz = vec![0x1f, 0x8b, 8, 8, 0, 0, 0, 0, 0, 3];
        gz.extend_from_slice(b"a.txt\0");
        gz.extend(miniz_oxide::deflate::compress_to_vec(&text, 6));
        gz.extend_from_slice(&[0; 4]);
        gz.extend_from_slice(&(text.len() as u32).to_le_bytes());
        // A minimal GIF: header, 1x1 screen, no colors, trailer.
        let gif = b"GIF89a\x01\x00\x01\x00\x00\x00\x00\x3b";
        let mut data = vec![0x55; 100];
        let at = [data.len(), 0, 0];
        data.extend_from_slice(&z);
        let at = [at[0], data.len() + 7, 0];
        data.extend_from_slice(&[0xaa; 7]);
        data.extend_from_slice(&gz);
        let at = [at[0], at[1], data.len() + 3];
        data.extend_from_slice(b"GIF");
        data.extend_from_slice(gif);
        data.extend_from_slice(&[0x55; 50]);
        let found = scan(&data);
        let got: Vec<_> = found.iter().map(|e| (e.offset, e.len, e.id, e.inflated)).collect();
        assert_eq!(
            got,
            [
                (at[0], z.len(), "zlib", Some(text.len())),
                (at[1], gz.len(), "gzip", Some(text.len())),
                (at[2], gif.len(), "gif", None)
            ]
        );
        assert!(scan(&[0u8; 4096]).is_empty() && scan(&[]).is_empty());
    }
}
