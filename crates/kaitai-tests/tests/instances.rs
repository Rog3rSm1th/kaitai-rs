use kaitai_tests::instances::*;

fn sample() -> Vec<u8> {
    let mut d = vec![
        0x23, // flags: mode 2 (slow), trailer_len 3
        2,    // len_words -> payload_len 4
        12,   // name_ofs
        16,   // table_ofs
        2,    // num_entries
    ];
    d.extend_from_slice(b"PAYL"); // payload (5..9)
    d.extend_from_slice(b"TRL"); // trailer (9..12)
    d.extend_from_slice(b"abc\0"); // name at 12
    d.extend_from_slice(&[1, 2, 10, 20]); // table at 16
    d
}

#[test]
fn value_instances() {
    let data = sample();
    let i = Instances::parse(&data).unwrap();
    assert_eq!(i.header.payload_len().unwrap(), 4);
    assert_eq!(i.payload, b"PAYL");
    assert_eq!(i.trailer, b"TRL");
    assert_eq!(i.trailer_len().unwrap(), 3);
    assert_eq!(i.double_trailer().unwrap(), 6);
    assert_eq!(i.total_len().unwrap(), 20);
    assert_eq!(i.mode().unwrap(), Mode::Slow);
}

#[test]
fn positional_instances() {
    let data = sample();
    let i = Instances::parse(&data).unwrap();
    assert_eq!(i.name().unwrap(), "abc");
    let table = i.table().unwrap();
    assert_eq!(table.len(), 2);
    assert_eq!((table[1].key, table[1].val), (10, 20));
    assert_eq!(table[1].sum().unwrap(), 30);
    assert_eq!(i.maybe().unwrap(), None);
}

#[test]
fn positional_out_of_bounds_is_lazy() {
    let mut data = sample();
    data[2] = 200; // name_ofs outside the file
                   // Parsing succeeds: the instance is only read on demand.
    let i = Instances::parse(&data).unwrap();
    assert!(matches!(i.name(), Err(kaitai_rt::Error::SeekOutOfBounds { pos: 200, .. })));
}
