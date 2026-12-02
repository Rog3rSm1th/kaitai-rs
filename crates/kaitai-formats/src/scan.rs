//! Finding files inside files, like binwalk: gallery formats by their
//! signature (confirmed by parsing them), zlib and gzip streams (confirmed
//! by inflating them).

use std::collections::HashMap;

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
pub(crate) const EXTRA: &[(&[u8], &str)] = &[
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

/// Bytes inflated or given to parsers, at most: hostile data (bombs, a
/// signature repeated everywhere) must not take forever.
const MAX_WORK: u64 = 64 << 30;

/// What [`scan`] found.
#[derive(Debug, Clone, Default)]
pub struct Scan {
    /// By offset.
    pub found: Vec<Embedded>,
    /// Where the search stopped, when it gave up before the end.
    pub stopped_at: Option<usize>,
}

/// Formats and compressed streams found in `data`. A format is reported
/// where its signature is and it parses; occurrences of a format inside a
/// larger one of the same format (zip entries…), and the zlib streams of
/// formats made of them (PNG data), are left out.
pub fn scan(data: &[u8]) -> Scan {
    scan_within(data, MAX_WORK)
}

fn scan_within(data: &[u8], max_work: u64) -> Scan {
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
    let mut out = Scan::default();
    // Where the last occurrence of each format ends.
    let mut ends: HashMap<&str, usize> = HashMap::new();
    let mut inflater = Inflater::new(max_work);
    for off in 0..data.len() {
        let rest = &data[off..];
        let first = rest[0];
        let is_gzip = rest.starts_with(&[0x1f, 0x8b, 8]);
        if by_byte[first as usize].is_empty() && !is_gzip && first & 0x0f != 8 {
            continue;
        }
        let inside = |id: &str| ends.get(id).is_some_and(|&e| off < e);
        let mut hit = None;
        for (s, f) in &by_byte[first as usize] {
            if !rest.starts_with(s) || inside(f.id) {
                continue;
            }
            // What a parser reads before failing is not known.
            inflater.spend(rest.len().min(1 << 16));
            if let Some(len) = parsed_len(f, rest).filter(|&n| n > s.len()) {
                inflater.spend(len);
                hit = Some((len, f.id, Some(*f), None));
                break;
            }
        }
        if hit.is_none() && is_gzip && !inside("gzip") {
            hit = inflater.gzip(rest).map(|(len, n)| (len, "gzip", gzip, Some(n)));
        }
        if hit.is_none() && is_zlib_header(rest) && !inside("zlib") && !ZLIB_INSIDE.iter().any(|f| inside(f)) {
            let r = inflater.run(rest, true).filter(|r| r.len > 8);
            hit = r.map(|r| (r.len, "zlib", None, Some(r.size)));
        }
        if inflater.work == 0 {
            out.stopped_at = Some(off);
            break;
        }
        if let Some((len, id, format, inflated)) = hit {
            ends.insert(id, off + len);
            out.found.push(Embedded { offset: off, len, id, format, inflated });
        }
    }
    out
}

/// Bytes read when parsing `data` as `f`, if it parses. Instances are
/// evaluated too, near the root: formats whose header says where the rest
/// is (`pos:` instances) parse from any bytes that start with their
/// signature; what they point at must be readable.
fn parsed_len(f: &Format, data: &[u8]) -> Option<usize> {
    let mut ctx = Ctx { instances: true, depth: 3, max_items: 4, max_nodes: 64, max_bytes: 0, ..Ctx::default() };
    match (f.parse)(data, &mut ctx) {
        Ok(tree) if !has_error(&tree) && plausible(f.id, data) => extent(&tree, None),
        _ => None,
    }
}

/// What a format requires beyond its spec, for those that otherwise parse
/// from unrelated bytes that happen to hold their signature.
fn plausible(id: &str, d: &[u8]) -> bool {
    let u4 = |at: usize| d.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    match id {
        // The bytes of a block add up to 0.
        "edid" => d.get(..128).is_some_and(|b| b.iter().fold(0u8, |a, x| a.wrapping_add(*x)) == 0),
        // Entries of 64 bytes, inside the file, with a name.
        "quake_pak" => (|| {
            let (at, len) = (u4(4)?, u4(8)?);
            let index = d.get(at..at.checked_add(len)?)?;
            let entry = |e: &[u8]| {
                let name = e[..56].split(|b| *b == 0).next().unwrap_or(&[]);
                !name.is_empty() && name.iter().all(u8::is_ascii_graphic)
            };
            Some(len > 0 && len % 64 == 0 && at >= 12 && index.chunks(64).all(entry))
        })()
        .unwrap_or(false),
        // The page size is a power of two (1: 65536); three fixed fractions.
        "sqlite3" => d.get(16..24).is_some_and(|h| {
            let page = u16::from_be_bytes([h[0], h[1]]);
            (page == 1 || (page >= 512 && page.is_power_of_two())) && h[5..] == [64, 32, 32]
        }),
        "gif" => gif_blocks(d).is_some(),
        _ => true,
    }
}

/// The blocks of a GIF, up to its trailer.
fn gif_blocks(d: &[u8]) -> Option<()> {
    let table = |flags: u8| if flags & 0x80 != 0 { 3 << ((flags & 7) + 1) } else { 0 };
    let mut p = 13 + table(*d.get(10)?);
    loop {
        match d.get(p)? {
            0x21 => p += 2,
            0x2c => p += 11 + table(*d.get(p + 9)?),
            0x3b => return Some(()),
            _ => return None,
        }
        // Data: blocks of at most 255 bytes, until an empty one.
        loop {
            let n = usize::from(*d.get(p)?);
            p += 1 + n;
            if n == 0 {
                break;
            }
        }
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

pub(crate) struct Inflated {
    /// Bytes of the stream.
    pub len: usize,
    /// Bytes it inflates to, and their CRC-32.
    pub size: usize,
    pub crc: u32,
}

/// Inflates streams to check them; only sizes and checksums are kept.
pub(crate) struct Inflater {
    state: Box<DecompressorOxide>,
    /// A ring buffer.
    out: Vec<u8>,
    /// Bytes that may still be processed.
    work: u64,
}

impl Inflater {
    pub fn new(work: u64) -> Self {
        Inflater { state: Box::default(), out: vec![0; 1 << 16], work }
    }

    fn spend(&mut self, n: usize) {
        self.work = self.work.saturating_sub(n as u64);
    }

    /// A gzip member, with its CRC and size checked: its length and
    /// inflated size.
    fn gzip(&mut self, d: &[u8]) -> Option<(usize, usize)> {
        let p = gzip_header(d)?;
        let r = self.run(d.get(p..)?, false)?;
        let end = p + r.len + 8;
        let trailer = d.get(end - 8..end)?;
        let ok = trailer[..4] == r.crc.to_le_bytes() && trailer[4..] == (r.size as u32).to_le_bytes();
        ok.then_some((end, r.size))
    }

    /// The zlib (checksum verified) or raw deflate stream at the start of `d`.
    pub fn run(&mut self, d: &[u8], zlib: bool) -> Option<Inflated> {
        self.state.init();
        let flags = if zlib {
            inflate_flags::TINFL_FLAG_PARSE_ZLIB_HEADER | inflate_flags::TINFL_FLAG_COMPUTE_ADLER32
        } else {
            0
        };
        let (mut len, mut at, mut size, mut crc) = (0, 0, 0, !0);
        while self.work > 0 {
            let (status, read, written) = decompress(&mut self.state, &d[len..], &mut self.out, at, flags);
            if !zlib {
                crc = crc32(crc, &self.out[at..at + written]);
            }
            self.spend(read + written + 1);
            len += read;
            size += written;
            at = (at + written) & (self.out.len() - 1);
            match status {
                TINFLStatus::Done => return Some(Inflated { len, size, crc: !crc }),
                TINFLStatus::HasMoreOutput => {}
                _ => return None,
            }
        }
        None
    }
}

/// The inflated bytes of a zlib or gzip stream found by [`scan`] in `data`
/// (no more than the size the scan found); `None` for other finds.
pub fn inflate(data: &[u8], e: &Embedded) -> Option<Vec<u8>> {
    let size = e.inflated?;
    let d = data.get(e.offset..e.offset + e.len)?;
    let out = match e.id {
        "zlib" => miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(d, size),
        "gzip" => miniz_oxide::inflate::decompress_to_vec_with_limit(d.get(gzip_header(d)?..)?, size),
        _ => return None,
    };
    out.ok().filter(|o| o.len() == size)
}

/// Length of the header of a gzip member.
pub(crate) fn gzip_header(d: &[u8]) -> Option<usize> {
    let flags = *d.get(3)?;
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
    Some(p)
}

pub(crate) fn crc32(mut crc: u32, data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut t = [0; 256];
        let mut n = 0;
        while n < 256 {
            let mut c = n as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
                k += 1;
            }
            t[n] = c;
            n += 1;
        }
        t
    };
    for b in data {
        crc = TABLE[((crc ^ u32::from(*b)) & 0xff) as usize] ^ (crc >> 8);
    }
    crc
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
        gz.extend_from_slice(&(!crc32(!0, &text)).to_le_bytes());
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
        let found = scan(&data).found;
        let got: Vec<_> = found.iter().map(|e| (e.offset, e.len, e.id, e.inflated)).collect();
        assert_eq!(
            got,
            [
                (at[0], z.len(), "zlib", Some(text.len())),
                (at[1], gz.len(), "gzip", Some(text.len())),
                (at[2], gif.len(), "gif", None)
            ]
        );
        // Their inflated bytes.
        assert_eq!(inflate(&data, &found[0]).as_deref(), Some(&text[..]));
        assert_eq!(inflate(&data, &found[1]).as_deref(), Some(&text[..]));
        assert_eq!(inflate(&data, &found[2]), None);
        assert!(scan(&[0u8; 4096]).found.is_empty() && scan(&[]).found.is_empty());
        // Wrong checksums: not streams.
        for (at, len) in [(at[0], z.len()), (at[1], gz.len() - 4)] {
            let mut bad = data.clone();
            bad[at + len - 1] ^= 1;
            assert_eq!(scan(&bad).found.len(), 2);
        }
    }

    #[test]
    fn implausible() {
        let ids = |d: &[u8]| scan(d).found.iter().map(|e| e.id).collect::<Vec<_>>();
        // Found in a real binary: strings and tables that hold signatures.
        for s in [
            &b"GIF89a\0gray8a\0GIF87a"[..],
            b"SQLite format 3\0\xe9\xff\xe9\xff",
            b"_WAVPACK4\0",
            b"\0\xff\xff\xff\xff\xff\xff\0\0\0\x3c\x3c\x3c",
        ] {
            let mut d = s.to_vec();
            // Not 0x3b, the trailer of a GIF: it would make a valid one.
            d.resize(4096, 0x55);
            assert_eq!(ids(&d), [] as [&str; 0], "{s:?}");
        }
        let mut edid = b"\0\xff\xff\xff\xff\xff\xff\0".to_vec();
        edid.resize(128, 1);
        edid[127] = 0u8.wrapping_sub(edid[..127].iter().fold(0, |a: u8, x| a.wrapping_add(*x)));
        assert_eq!(ids(&edid), ["edid"]);
        let mut pak = b"PACK\x0c\0\0\0\x40\0\0\0maps/e1m1.bsp".to_vec();
        pak.resize(12 + 64, 0);
        assert_eq!(ids(&pak), ["quake_pak"]);
    }

    #[test]
    fn never_stops_silently() {
        // Many candidates that are not streams, many results, then a GIF.
        let mut data = [0x78, 0x9c, 0xff, 0xff].repeat(50_000);
        let gif = b"GIF89a\x01\x00\x01\x00\x00\x00\x00\x3b";
        for _ in 0..1000 {
            data.extend_from_slice(gif);
        }
        let s = scan(&data);
        assert_eq!((s.found.len(), s.stopped_at), (1000, None));
        assert!(scan_within(&data, 1000).stopped_at.is_some());
    }
}
