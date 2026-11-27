use kaitai_rt::Error;
use kaitai_tests::streams::*;

fn sample() -> Vec<u8> {
    let mut d = vec![2, 5, 7, 6, 10]; // 2 entries: (data 5, name 7), (data 6, name 10)
    d.extend_from_slice(b"\x2a\x2bab\0cd\0\0"); // strings substream (8 bytes) at 5
    d
}

#[test]
fn instances_reading_other_streams() {
    let data = sample();
    let s = Streams::parse(&data).unwrap();
    assert_eq!(s.entries[0].data().unwrap(), 0x2a);
    assert_eq!(s.entries[1].data().unwrap(), 0x2b);
    assert_eq!(s.entries[0].name().unwrap(), "ab");
    assert_eq!(s.entries[1].name().unwrap(), "cd");
}

#[test]
fn conditional_value_instances() {
    let data = sample();
    let s = Streams::parse(&data).unwrap();
    assert_eq!(s.entries[0].big().unwrap(), Some(50));
    let mut data = sample();
    data[1] = 3;
    let s = Streams::parse(&data).unwrap();
    assert_eq!(s.entries[0].big().unwrap(), None);
}

#[test]
fn instance_without_pos_reads_at_current_position() {
    let data = sample();
    let s = Streams::parse(&data).unwrap();
    assert_eq!(s.strings.first, "*+ab");
    assert_eq!(s.strings.rest().unwrap(), "cd");
    assert_eq!(s.strings.second_from_io().unwrap(), "*+ab");
}

#[test]
fn field_io_is_its_substream() {
    let data = sample();
    let s = Streams::parse(&data).unwrap();
    assert_eq!(s.table_io_size().unwrap(), 8);
}

#[test]
fn lazy_instance_errors() {
    let mut data = sample();
    data[2] = 99; // ofs_name out of the file
    let s = Streams::parse(&data).unwrap();
    assert!(matches!(s.entries[0].name(), Err(Error::SeekOutOfBounds { pos: 99, .. })));
}
