use std::borrow::Cow;

use kaitai_rt::Error;
use kaitai_tests::dynamic::*;

fn sample(magic: &[u8; 2]) -> Vec<u8> {
    let mut d = magic.to_vec();
    d.extend_from_slice(&[0x01, 0x02]); // value
    d.extend_from_slice(&[0x00, 0x05]); // forced_be = 5
    d.extend_from_slice(&[0x01, 0x00, 0x00, 0x00]); // nested.x
    d.extend_from_slice(&[1, 0x0a, 0x0b]); // kind = word, payload
    d.extend_from_slice(b"caf\xe9\0"); // latin1
    d.extend_from_slice(b"h\0i\0"); // utf16
    d.extend_from_slice(b"\xc9\xbb"); // dos box-drawing characters
    d
}

#[test]
fn little_endian() {
    let data = sample(b"II");
    let d = Dynamic::parse(&data).unwrap();
    assert_eq!(d.body.value, 0x0201);
    assert_eq!(d.body.forced_be, 5);
    assert_eq!(d.body.nested.x, 1);
    assert_eq!(d.body.later().unwrap(), 0x0201);
    assert_eq!(d.body.payload_as_word().unwrap(), 0x0b0a);
    assert_eq!(d.body.truncated().unwrap(), 0x01);
}

#[test]
fn big_endian() {
    let data = sample(b"MM");
    let d = Dynamic::parse(&data).unwrap();
    assert_eq!(d.body.value, 0x0102);
    assert_eq!(d.body.forced_be, 5);
    assert_eq!(d.body.nested.x, 0x0100_0000);
    assert_eq!(d.body.payload_as_word().unwrap(), 0x0a0b);
    assert_eq!(d.body.truncated().unwrap(), 0x02);
}

#[test]
fn undecided_endianness() {
    let data = sample(b"XX");
    assert_eq!(Dynamic::parse(&data).unwrap_err(), Error::UndecidedEndianness);
}

#[test]
fn failed_cast() {
    let mut data = sample(b"II");
    data[10] = 2; // kind = pair
    let d = Dynamic::parse(&data).unwrap();
    assert_eq!(d.body.payload_as_word().unwrap_err(), Error::CastFailed("word"));
}

#[test]
fn encodings() {
    let data = sample(b"II");
    let d = Dynamic::parse(&data).unwrap();
    assert_eq!(d.names.latin1, "caf\u{e9}");
    assert!(matches!(d.names.latin1, Cow::Owned(_)));
    assert_eq!(d.names.utf16, "hi");
    assert_eq!(d.names.dos, "\u{2554}\u{2557}");
}
