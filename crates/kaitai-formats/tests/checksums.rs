//! `checksums`, against files made by other tools (`tests/samples`).

use kaitai_formats::{checksums, Checksum};

fn sample(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples").join(name)).unwrap()
}

fn fixed(mut data: Vec<u8>, fixes: &[Checksum]) -> Vec<u8> {
    for f in fixes {
        data[f.offset..f.offset + f.bytes.len()].copy_from_slice(&f.bytes);
    }
    data
}

const FILES: &[(&str, &str)] = &[
    ("png", "rgb.png"),
    ("png", "palette.png"),
    ("gzip", "text.gz"),
    ("zip", "files.zip"),
    ("ogg", "tone.ogg"),
    ("ttf", "font.ttf"),
    ("wav", "tone.wav"),
    ("webp", "photo.webp"),
    ("bmp", "rgb.bmp"),
];

#[test]
fn right_ones_are_left_alone() {
    for (id, name) in FILES {
        assert_eq!(checksums(id, &sample(name)), [], "{name}");
    }
    assert_eq!(checksums("gif", &sample("animated.gif")), []);
    for id in FILES.iter().map(|f| f.0).chain(["edid"]) {
        for data in [&b""[..], b"PK\x05\x06", &[0xff; 300], &[0; 300]] {
            checksums(id, data); // must not panic
        }
    }
}

/// Flips a byte of each checksum: it is the only thing reported.
#[test]
fn wrong_ones_are_found() {
    let cases: &[(&str, &str, usize, &str)] = &[
        ("png", "rgb.png", 8 + 8 + 13, "CRC of IHDR"),
        ("gzip", "text.gz", 74 - 8, "CRC of the data"),
        ("gzip", "text.gz", 74 - 4, "size of the data"),
        ("zip", "files.zip", 14, "CRC of stored.txt"),
        ("ogg", "tone.ogg", 22, "CRC of page 0"),
        ("wav", "tone.wav", 7, "size of the file"),
        ("bmp", "rgb.bmp", 5, "size of the file"),
    ];
    for &(id, name, at, what) in cases {
        let good = sample(name);
        let mut bad = good.clone();
        bad[at] ^= 1;
        let fixes = checksums(id, &bad);
        assert_eq!(fixes.iter().map(|f| f.what.as_str()).collect::<Vec<_>>(), [what], "{name}");
        assert_eq!(fixed(bad, &fixes), good, "{name}");
    }
}

/// After an edit, fixing once is enough.
#[test]
fn edits_are_covered() {
    let edits: &[(&str, &str, usize, &[&str])] = &[
        ("png", "rgb.png", 19, &["CRC of IHDR"]),
        ("zip", "files.zip", 45, &["CRC of stored.txt", "CRC of stored.txt (directory)"]),
        ("ogg", "tone.ogg", 100, &["CRC of page 1"]),
        ("ttf", "font.ttf", 587, &["checksum of post", "checksum of the font"]),
    ];
    for &(id, name, at, what) in edits {
        let mut data = sample(name);
        data[at] ^= 0x10;
        let fixes = checksums(id, &data);
        if id != "ttf" {
            assert_eq!(fixes.iter().map(|f| f.what.as_str()).collect::<Vec<_>>(), what, "{name}");
        }
        assert!(!fixes.is_empty());
        assert_eq!(checksums(id, &fixed(data, &fixes)), [], "{name}");
    }
    let mut edid = vec![1u8; 256];
    edid[126] = 1;
    let fixes = checksums("edid", &edid);
    let edid = fixed(edid, &fixes);
    assert!(fixes.len() == 2 && edid.chunks(128).all(|b| b.iter().fold(0u8, |s, x| s.wrapping_add(*x)) == 0));
}
