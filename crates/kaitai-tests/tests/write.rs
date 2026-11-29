//! Serialization (`Options::write`): `_to_bytes()` gives back the bytes.

mod png {
    kaitai_rs_macros::ksy!("../../vendor/kaitai_struct_formats/image/png.ksy", write = true);
}

mod gif {
    kaitai_rs_macros::ksy!("../../vendor/kaitai_struct_formats/image/gif.ksy", write = true);
}

fn png_file() -> Vec<u8> {
    let chunk = |kind: &[u8], body: &[u8]| {
        let mut c = (body.len() as u32).to_be_bytes().to_vec();
        c.extend_from_slice(kind);
        c.extend_from_slice(body);
        c.extend_from_slice(&[1, 2, 3, 4]); // crc, not checked
        c
    };
    let mut d = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
    d.extend(chunk(b"IHDR", &[0, 0, 0, 3, 0, 0, 0, 2, 8, 6, 0, 0, 0]));
    d.extend(chunk(b"tEXt", b"Software\0kaitai-rs"));
    d.extend(chunk(b"pHYs", &[0, 0, 11, 19, 0, 0, 11, 19, 1]));
    d.extend(chunk(b"IDAT", &[0x78, 0x9c, 1, 2, 3]));
    d.extend(chunk(b"IEND", &[]));
    d
}

#[test]
fn png_round_trip() {
    let data = png_file();
    let img = png::Png::parse(&data).unwrap();
    assert_eq!(img._to_bytes().unwrap(), data);
}

#[test]
fn edit_and_write() {
    let data = png_file();
    let mut img = png::Png::parse(&data).unwrap();
    img.ihdr.width = 640;
    let bytes = img._to_bytes().unwrap();
    assert_eq!(png::Png::parse(&bytes).unwrap().ihdr.width, 640);
    assert_eq!(bytes.len(), data.len());
    // A value that does not fit its size is an error, not a wrong file.
    if let png::ChunkBody::TextChunk(t) = &mut img.chunks[0].body {
        t.text = "much longer than the chunk's len".into();
    }
    assert!(matches!(img._to_bytes(), Err(kaitai_rt::Error::WriteMismatch { field: "body", .. })));
}

#[test]
fn gif_round_trip() {
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&[2, 0, 2, 0, 0x80, 0, 0]); // 2x2, global color table of 2 entries
    gif.extend_from_slice(&[0, 0, 0, 255, 255, 255]);
    gif.extend_from_slice(&[0x2c, 0, 0, 0, 0, 2, 0, 2, 0, 0, 2, 2, 0x44, 0x01, 0]); // image
    gif.push(0x3b);
    let g = gif::Gif::parse(&gif).unwrap();
    assert_eq!(g._to_bytes().unwrap(), gif);
}

mod gaps {
    kaitai_rs_macros::ksy!("formats/write_gaps.ksy", write = true);
}

/// Two items whose slots no field describes, and an undescribed tail.
const GAPS: &[u8] = &[2, 3, 10, 11, 12, 1, 0, 3, 20, 21, 22, 2, 0, 7, 8, 9];

#[test]
fn undescribed_bytes_are_never_lost() {
    use kaitai_rt::Error;
    let g = gaps::WriteGaps::parse(GAPS).unwrap();
    assert_eq!(g._to_bytes_from(GAPS).unwrap(), GAPS);
    // The slots (their first byte is read by `first`) and the tail.
    assert_eq!(g._to_bytes(), Err(Error::WriteIncomplete { pos: 3, len: 6 }));
    assert!(matches!(g._to_bytes_from(&GAPS[1..]), Err(Error::WriteMismatch { field: "original", .. })));
}

#[test]
fn edits_win_over_instances() {
    let mut g = gaps::WriteGaps::parse(GAPS).unwrap();
    g.items[1].tag = 0x1234;
    g.rest.a = 99;
    let mut expected = GAPS.to_vec();
    expected[11..14].copy_from_slice(&[0x34, 0x12, 99]);
    assert_eq!(g._to_bytes_from(GAPS).unwrap(), expected);
    // `len_again` reads byte 0, where `num` is.
    g.num = 5;
    expected[0] = 5;
    assert_eq!(g._to_bytes_from(GAPS).unwrap(), expected);
}

#[test]
fn moved_or_cloned_objects_are_refused() {
    // Anything but the right file must be an error.
    let refused = |f: &dyn Fn(&mut gaps::WriteGaps)| {
        let mut g = gaps::WriteGaps::parse(GAPS).unwrap();
        f(&mut g);
        assert!(g._to_bytes_from(GAPS).is_err());
        assert!(g._to_bytes().is_err());
    };
    refused(&|g| g.items.swap(0, 1));
    refused(&|g| g.items[1] = g.items[0].clone());
    refused(&|g| g.items.push(g.items[0].clone()));
    refused(&|g| g.items.truncate(1));
    refused(&|g| g.items[0].len = 4);
    refused(&|g| {
        // Sizes that compensate each other.
        g.items[0].len = 4;
        g.items[1].len = 2;
    });
}

mod moved {
    kaitai_rs_macros::ksy!("formats/write_moved.ksy", write = true);
}

#[test]
fn growing_fields_are_refused() {
    let data = b"ab\0.....XY";
    let mut m = moved::WriteMoved::parse(data).unwrap();
    m.name = "cd";
    assert_eq!(m._to_bytes_from(data).unwrap(), b"cd\0.....XY");
    // Over undescribed bytes, then over the instance.
    for name in ["abc", "a", "abcdefgh", "abcdefghijk"] {
        m.name = name;
        assert!(m._to_bytes_from(data).is_err() && m._to_bytes().is_err(), "{name}");
    }
}
