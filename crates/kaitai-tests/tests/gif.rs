//! `gif.ksy` from the official gallery: switch-on, instances, repeat-until.

use kaitai_tests::gif::*;

/// Transparent 1x1 GIF89a (the classic "tracking pixel").
const PIXEL: &[u8] = &[
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00,
    0x00, 0xff, 0xff, 0xff, 0x21, 0xf9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00,
    0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3b,
];

#[test]
fn pixel() {
    let g = Gif::parse(PIXEL).unwrap();
    let lsd = &g.logical_screen_descriptor;
    assert_eq!((lsd.screen_width, lsd.screen_height), (1, 1));
    assert!(lsd.has_color_table().unwrap());
    assert_eq!(lsd.color_table_size().unwrap(), 2);

    let table = g.global_color_table.as_ref().unwrap();
    assert_eq!(table.entries.len(), 2);
    assert_eq!((table.entries[1].red, table.entries[1].green, table.entries[1].blue), (255, 255, 255));

    let types: Vec<_> = g.blocks.iter().map(|b| b.block_type).collect();
    assert_eq!(types, vec![BlockType::Extension, BlockType::LocalImageDescriptor, BlockType::EndOfFile]);

    let BlockBody::Extension(ext) = &g.blocks[0].body else { panic!("expected an extension") };
    let ExtensionBody::ExtGraphicControl(gce) = &ext.body else { panic!("expected a graphic control extension") };
    assert!(gce.transparent_color_flag().unwrap());

    let BlockBody::LocalImageDescriptor(img) = &g.blocks[1].body else { panic!("expected an image") };
    assert_eq!((img.width, img.height), (1, 1));
    assert_eq!(img.image_data.lzw_min_code_size, 2);
}

#[test]
fn bad_magic() {
    let mut data = PIXEL.to_vec();
    data[0] = b'X';
    assert!(Gif::parse(&data).is_err());
}
