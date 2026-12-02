//! Checksums at the end of a file: formats often end with the CRC-32 or
//! Adler-32 of what comes before, and telling it saves guessing.

/// Bytes looked at, at most: these sums read the whole file.
const MAX: usize = 64 << 20;

/// Starts of the range a trailing checksum may cover: the whole file, or
/// after a magic number or a small header.
const STARTS: [usize; 5] = [0, 4, 8, 12, 16];

/// `the last 4 bytes are the CRC-32 (le) of 0x0..0x193`, when they are.
pub fn trailer(data: &[u8]) -> Option<String> {
    let n = data.len();
    if !(8..=MAX).contains(&n) {
        return None;
    }
    let last = &data[n - 4..];
    let (le, be) = (u32::from_le_bytes(last.try_into().ok()?), u32::from_be_bytes(last.try_into().ok()?));
    for start in STARTS.into_iter().filter(|&s| s + 4 <= n - 4) {
        let covered = &data[start..n - 4];
        for (name, sum) in [("CRC-32", crc32(covered)), ("Adler-32", adler32(covered))] {
            let order = if sum == le {
                "le"
            } else if sum == be {
                "be"
            } else {
                continue;
            };
            return Some(format!("the last 4 bytes are the {name} ({order}) of {start:#x}..{:#x}", n - 4));
        }
    }
    None
}

fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *e = c;
        }
        t
    });
    !data.iter().fold(!0u32, |c, &b| table[((c ^ u32::from(b)) & 0xff) as usize] ^ (c >> 8))
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_trailing_sums() {
        // Known values.
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        let body = b"MAGIhello, this is the body".to_vec();
        let with = |sum: [u8; 4]| [&body[..], &sum].concat();
        assert_eq!(
            trailer(&with(crc32(&body).to_le_bytes())).as_deref(),
            Some("the last 4 bytes are the CRC-32 (le) of 0x0..0x1b")
        );
        assert_eq!(
            trailer(&with(adler32(&body[4..]).to_be_bytes())).as_deref(),
            Some("the last 4 bytes are the Adler-32 (be) of 0x4..0x1b")
        );
        assert_eq!(trailer(&with([1, 2, 3, 4])), None);
        assert_eq!(trailer(b"tiny"), None);
    }
}
