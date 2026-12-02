use kaitai_formats::{candidates, find, FORMATS};
use kaitai_rt::tree::{Ctx, Value};

#[test]
fn registry() {
    // Permissive licenses only (without the `all-formats` feature).
    assert_eq!(FORMATS.len(), if cfg!(feature = "all-formats") { 189 } else { 182 });
    assert!(kaitai_formats::NOTICES.iter().all(|(_, l)| *l != "GPL-3.0-or-later") || cfg!(feature = "all-formats"));
    let mut ids: Vec<_> = FORMATS.iter().map(|f| f.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), FORMATS.len(), "duplicate ids");
    let png = find("png").expect("png");
    assert_eq!((png.path, png.signature), ("image/png.ksy", Some(&b"\x89PNG\r\n\x1a\n"[..])));
    assert!(png.has_extension("PNG") && !png.has_extension("gif"));
    assert!(find("no_such_format").is_none());
}

#[test]
fn detection() {
    let gif = b"GIF89a....";
    // Signature first: the extension is wrong.
    assert_eq!(candidates("png", gif)[0].id, "gif");
    // Extension and signature agree.
    assert_eq!(candidates("gif", gif)[0].id, "gif");
    // Extension only.
    assert!(candidates("wav", b"").iter().any(|f| f.id == "wav"));
    assert!(candidates("xyz", b"nothing").is_empty());
    // Formats whose spec does not start with their signature.
    assert_eq!(candidates("jar", b"PK\x03\x04rest")[0].id, "zip");
    assert_eq!(candidates("", b"\xff\xd8\xff\xe0")[0].id, "jpeg");
    assert_eq!(candidates("bin", b"RIFF\x10\0\0\0WAVEfmt ")[0].id, "wav");
}

#[test]
fn parse_through_registry() {
    let mut png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13];
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&[0, 0, 0, 2, 0, 0, 0, 3, 8, 2, 0, 0, 0, 0, 0, 0, 0]);
    png.extend_from_slice(&[0, 0, 0, 0]);
    png.extend_from_slice(b"IEND");
    png.extend_from_slice(&[0, 0, 0, 0]);
    let tree = (find("png").unwrap().parse)(&png, &mut Ctx::default()).unwrap();
    let Value::Struct(s) = &tree else { panic!("{tree:?}") };
    assert_eq!(s.span, Some((0, png.len())));
    assert!((find("gif").unwrap().parse)(&png, &mut Ctx::default()).is_err());
}
