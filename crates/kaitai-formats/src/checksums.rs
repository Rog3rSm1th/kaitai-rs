//! Checksums and sizes that formats require but specs do not describe, to
//! update them after editing a file in place.

use crate::scan::{crc32, gzip_header, Inflater};

/// A checksum or size field, and the bytes it should hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checksum {
    pub offset: usize,
    pub bytes: Vec<u8>,
    /// Such as `CRC of IHDR`.
    pub what: String,
}

/// The checksums and sizes of `data` (a file of format `id`) that are wrong.
/// Only what can be told from the bytes is looked at, up to where they stop
/// making sense. Nothing for formats that are not known here.
pub fn checksums(id: &str, data: &[u8]) -> Vec<Checksum> {
    let mut f = Fixes { d: data, out: Vec::new() };
    // `None`: the structure ends there.
    let _ = match id {
        "png" => f.png(),
        "gzip" => f.gzip(),
        "zip" => f.zip(),
        "ogg" => f.ogg(),
        "ttf" => f.ttf(),
        "edid" => f.edid(),
        "wav" | "webp" | "avi" | "riff" => f.riff(),
        "bmp" => f.bmp(),
        _ => None,
    };
    f.out
}

struct Fixes<'a> {
    d: &'a [u8],
    out: Vec<Checksum>,
}

impl<'a> Fixes<'a> {
    fn get(&self, at: usize, n: usize) -> Option<&'a [u8]> {
        self.d.get(at..at.checked_add(n)?)
    }

    fn le(&self, at: usize, n: usize) -> Option<usize> {
        Some(self.get(at, n)?.iter().rev().fold(0, |v, b| v << 8 | usize::from(*b)))
    }

    fn be(&self, at: usize, n: usize) -> Option<usize> {
        Some(self.get(at, n)?.iter().fold(0, |v, b| v << 8 | usize::from(*b)))
    }

    fn expect(&mut self, offset: usize, bytes: &[u8], what: impl Into<String>) -> Option<()> {
        if self.get(offset, bytes.len())? != bytes {
            self.out.push(Checksum { offset, bytes: bytes.to_vec(), what: what.into() });
        }
        Some(())
    }

    fn png(&mut self) -> Option<()> {
        let mut p = 8;
        loop {
            let len = self.be(p, 4)?;
            let kind = self.get(p + 4, 4)?;
            let crc = !crc32(!0, self.get(p + 4, len.checked_add(4)?)?);
            self.expect(p + 8 + len, &crc.to_be_bytes(), format!("CRC of {}", String::from_utf8_lossy(kind)))?;
            if kind == b"IEND" {
                return Some(());
            }
            p += 12 + len;
        }
    }

    /// Every member: CRC and size of the inflated data.
    fn gzip(&mut self) -> Option<()> {
        let mut inflater = Inflater::new(1 << 32);
        let mut p = 0;
        while self.get(p, 3) == Some(&[0x1f, 0x8b, 8]) {
            let start = p + gzip_header(&self.d[p..])?;
            let r = inflater.run(self.d.get(start..)?, false)?;
            p = start + r.len;
            self.expect(p, &r.crc.to_le_bytes(), "CRC of the data")?;
            self.expect(p + 4, &(r.size as u32).to_le_bytes(), "size of the data")?;
            p += 8;
        }
        Some(())
    }

    /// CRCs of the stored and deflated entries, in both headers.
    fn zip(&mut self) -> Option<()> {
        let mut inflater = Inflater::new(1 << 32);
        // The end record: 22 bytes and a comment that reaches the end.
        let end = (0..=self.d.len().checked_sub(22)?)
            .rev()
            .take(1 << 16)
            .find(|&p| self.get(p, 4) == Some(b"PK\x05\x06") && self.le(p + 20, 2) == Some(self.d.len() - p - 22))?;
        let mut p = self.le(end + 16, 4)?;
        for _ in 0..self.le(end + 10, 2)? {
            if self.get(p, 4)? != b"PK\x01\x02" {
                return None;
            }
            let (flags, method, len) = (self.le(p + 8, 2)?, self.le(p + 10, 2)?, self.le(p + 20, 4)?);
            let (name, extra, comment) = (self.le(p + 28, 2)?, self.le(p + 30, 2)?, self.le(p + 32, 2)?);
            let local = self.le(p + 42, 4)?;
            let label = String::from_utf8_lossy(self.get(p + 46, name)?).into_owned();
            let start = local + 30 + self.le(local + 26, 2)? + self.le(local + 28, 2)?;
            // Not the encrypted ones: their CRC is of unknown data.
            let crc = match (flags & 1, method) {
                (0, 0) => Some(!crc32(!0, self.get(start, len)?)),
                (0, 8) => inflater.run(self.get(start, len)?, false).filter(|r| r.len == len).map(|r| r.crc),
                _ => None,
            };
            if let Some(crc) = crc.map(u32::to_le_bytes) {
                // With a data descriptor, the local header has none.
                if flags & 8 == 0 {
                    self.expect(local + 14, &crc, format!("CRC of {label}"))?;
                }
                self.expect(p + 16, &crc, format!("CRC of {label} (directory)"))?;
            }
            p += 46 + name + extra + comment;
        }
        Some(())
    }

    fn ogg(&mut self) -> Option<()> {
        let mut p = 0;
        for n in 0.. {
            if self.get(p, 4)? != b"OggS" {
                break;
            }
            let segments = usize::from(*self.d.get(p + 26)?);
            let len = 27 + segments + self.get(p + 27, segments)?.iter().map(|b| usize::from(*b)).sum::<usize>();
            // The CRC itself counts as zeros.
            let mut crc = 0u32;
            for (i, &b) in self.get(p, len)?.iter().enumerate() {
                crc ^= if (22..26).contains(&i) { 0 } else { u32::from(b) << 24 };
                for _ in 0..8 {
                    crc = if crc >> 31 != 0 { crc << 1 ^ 0x04c1_1db7 } else { crc << 1 };
                }
            }
            self.expect(p + 22, &crc.to_le_bytes(), format!("CRC of page {n}"))?;
            p += len;
        }
        Some(())
    }

    /// Checksums of the tables, and of the whole font.
    fn ttf(&mut self) -> Option<()> {
        // Sum of big-endian words, the last one padded with zeros.
        let sum = |d: &[u8]| {
            d.chunks(4).fold(0u32, |s, c| {
                let mut w = [0; 4];
                w[..c.len()].copy_from_slice(c);
                s.wrapping_add(u32::from_be_bytes(w))
            })
        };
        let n = self.be(4, 2)?;
        let mut font = sum(self.get(0, 12 + 16 * n)?);
        let mut adjust = None;
        let mut entries = Vec::new();
        for i in 0..n {
            let e = 12 + 16 * i;
            let (tag, at, len) = (self.get(e, 4)?, self.be(e + 8, 4)?, self.be(e + 12, 4)?);
            let mut table = sum(self.get(at, len)?);
            if tag == b"head" {
                adjust = Some(at + 8);
                table = table.wrapping_sub(self.be(at + 8, 4)? as u32);
            }
            entries.push((e + 4, table, tag));
            font = font.wrapping_add(table);
        }
        for (at, table, tag) in entries {
            // The directory will hold the new checksum.
            font = font.wrapping_add(table.wrapping_sub(self.be(at, 4)? as u32));
            self.expect(at, &table.to_be_bytes(), format!("checksum of {}", String::from_utf8_lossy(tag)))?;
        }
        self.expect(adjust?, &0xb1b0_afbau32.wrapping_sub(font).to_be_bytes(), "checksum of the font")
    }

    fn edid(&mut self) -> Option<()> {
        for n in 0..=usize::from(*self.d.get(126)?) {
            let sum = self.get(n * 128, 127)?.iter().fold(0u8, |s, b| s.wrapping_add(*b));
            self.expect(n * 128 + 127, &[0u8.wrapping_sub(sum)], format!("checksum of block {n}"))?;
        }
        Some(())
    }

    /// The size of the file. (Bytes after the RIFF chunk are kept out of it,
    /// when the size leaves some.)
    fn riff(&mut self) -> Option<()> {
        // Not RIFX nor RF64, whose sizes are elsewhere.
        if self.get(0, 4)? != b"RIFF" {
            return None;
        }
        let size = self.d.len().checked_sub(8)?;
        if self.le(4, 4)? > size {
            self.expect(4, &u32::try_from(size).ok()?.to_le_bytes(), "size of the file")?;
        }
        Some(())
    }

    fn bmp(&mut self) -> Option<()> {
        if self.le(2, 4)? > self.d.len() {
            self.expect(2, &u32::try_from(self.d.len()).ok()?.to_le_bytes(), "size of the file")?;
        }
        Some(())
    }
}
