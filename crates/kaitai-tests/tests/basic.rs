use kaitai_rt::Error;
use kaitai_tests::basic::*;

fn sample(version: u16, with_tail: bool) -> Vec<u8> {
    let mut d = vec![b'K', b'T', 0x01];
    d.extend_from_slice(&version.to_le_bytes());
    d.push(0b1101_0011); // compressed=1, level=5 (101), reserved=3 (0011)
    d.push(2); // num_entries
    d.extend_from_slice(&[1, 3, b'f', b'o', b'o']);
    d.extend_from_slice(&(-42i32).to_le_bytes());
    d.extend_from_slice(&[2, 2, b'h', b'i']);
    if version >= 2 {
        d.extend_from_slice(&0xdead_beefu32.to_be_bytes());
    }
    d.push(1); // color = green
    d.extend_from_slice(b"titre\0");
    d.extend_from_slice(b"ab    ");
    d.extend_from_slice(&[0x01, 0x00, 0xff, 0xff]); // words
    d.push(4); // body_len
    d.extend_from_slice(&[0x00, 0x0a, 0x00, 0x0b]);
    d.push(with_tail as u8);
    if with_tail {
        d.extend_from_slice(b"reste");
    }
    d
}

#[test]
fn parse_v2() {
    let data = sample(2, true);
    let b = Basic::parse(&data).unwrap();
    assert_eq!(b.magic, b"KT\x01");
    assert_eq!(b.version, 2);
    assert_eq!(b.flags, Flags { compressed: true, level: 5, reserved: 3 });
    assert_eq!(b.entries.len(), 2);
    assert_eq!(b.entries[0].kind, EntryKind::Number);
    assert_eq!(b.entries[0].name, "foo");
    assert_eq!(b.entries[0].value, Some(-42));
    assert_eq!(b.entries[1].kind, EntryKind::Label);
    assert_eq!(b.entries[1].name, "hi");
    assert_eq!(b.entries[1].value, None);
    assert_eq!(b.extra, Some(0xdead_beef));
    assert_eq!(b.color, Color::Green);
    assert_eq!(b.title, "titre");
    assert_eq!(b.padded, "ab");
    assert_eq!(b.words, vec![1, 0xffff]);
    assert_eq!(b.body.items, vec![10, 11]);
    assert_eq!(b.tail, Some(&b"reste"[..]));
}

#[test]
fn parse_v1_without_tail() {
    let data = sample(1, false);
    let b = Basic::parse(&data).unwrap();
    assert_eq!(b.extra, None);
    assert_eq!(b.tail, None);
}

#[test]
fn zero_copy() {
    let data = sample(2, true);
    let b = Basic::parse(&data).unwrap();
    // Les chaînes pointent dans le buffer d'origine.
    let range = data.as_ptr_range();
    assert!(range.contains(&b.title.as_ptr()));
    assert!(range.contains(&b.entries[0].name.as_ptr()));
}

#[test]
fn enum_unknown_value() {
    assert_eq!(Color::from_i64(0xff), Color::UnknownValue);
    assert_eq!(Color::from_i64(7), Color::Unknown(7));
    assert_eq!(i64::from(Color::Unknown(7)), 7);
}

#[test]
fn errors() {
    let mut data = sample(2, true);
    data[0] = b'X';
    assert!(matches!(Basic::parse(&data), Err(Error::ContentsMismatch { pos: 0, .. })));

    let data = sample(2, true);
    let truncated = &data[..10];
    assert!(matches!(Basic::parse(truncated), Err(Error::UnexpectedEof { .. })));
}
