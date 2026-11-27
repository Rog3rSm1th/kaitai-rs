use kaitai_tests::imports::*;

#[test]
fn imported_types_keep_their_own_endianness() {
    let data: &[u8] = &[0x00, 0x01, 0xff, 0xfe, 7, 1, 0x34, 0x12];
    let i = Imports::parse(data).unwrap();
    assert_eq!(i.origin, Vec2 { x: 1, y: -2 });
    assert_eq!(i.unit, Vec2Unit { v: 7 });
    assert_eq!(i.axis, Vec2Axis::Vertical);
    assert_eq!(i.local, 0x1234);
}
