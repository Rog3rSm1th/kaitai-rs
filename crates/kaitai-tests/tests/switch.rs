use kaitai_tests::switch::*;

#[test]
fn switch_on_enum_with_size() {
    let data: &[u8] = &[
        1, 4, 0xff, 0xff, 0x02, 0x00, // point (-1, 2)
        2, 3, b'a', b'b', b'c', // name "abc"
        3, 6, 7, 0, 0, 0, 0xaa, 0xbb, // count 7, extra bytes ignored (substream)
        9, 2, 0x12, 0x34, // unknown kind -> raw bytes
        0, 0, 0x55, // kind 0, len 0 -> tag u1
    ];
    let s = Switch::parse(data).unwrap();
    let bodies: Vec<_> = s.records.iter().map(|r| r.body.clone()).collect();
    assert_eq!(
        bodies,
        vec![
            RecordBody::Point(Point { x: -1, y: 2 }),
            RecordBody::Str("abc"),
            RecordBody::U4(7),
            RecordBody::Raw(&[0x12, 0x34]),
            RecordBody::Raw(&[]),
        ]
    );
    assert_eq!(s.records[0].tag, RecordTag::Empty(Empty {}));
    assert_eq!(s.records[4].tag, RecordTag::U1(0x55));
}

#[test]
fn switch_on_string_without_default() {
    let p = ByString::parse(b"P1\x01\x00\x02\x00").unwrap();
    assert_eq!(p.body, ByStringBody::Point(Point { x: 1, y: 2 }));
    let q = ByString::parse(b"ZZ").unwrap();
    assert_eq!(q.body, ByStringBody::Unmatched);
}
