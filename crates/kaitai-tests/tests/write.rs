//! Serialization (`Options::write`): `_to_bytes()` gives back the bytes.

mod png {
    kaitai_macros::ksy!("../../vendor/kaitai_struct_formats/image/png.ksy", write = true);
}

mod gif {
    kaitai_macros::ksy!("../../vendor/kaitai_struct_formats/image/gif.ksy", write = true);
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
