use kaitai_rt::Error;
use kaitai_tests::lazyctx::*;

const DATA: &[u8] = &[
    2, b'a', b'b', 0, b'x', b'y', b'z', 0, // names: "ab", "xyz"
    1, b'1', b'2', b'3', 0x34, 0x12, // entry: idx 1, data "123", num u2
    0, b'q', b'r', 7, // entry: idx 0, data "qr", num u1
    40, // footer
];

#[test]
fn root_array_read_while_parsing() {
    let l = Lazyctx::parse(DATA).unwrap();
    assert_eq!(l.refs[0].data, b"123");
    assert_eq!(l.refs[1].data, b"qr");
}

#[test]
fn instances_receive_context_values() {
    let l = Lazyctx::parse(DATA).unwrap();
    let e = &l.refs[0];
    // `_root.names` is passed explicitly: no back-pointer to the root.
    assert_eq!(e.name(&l.names).unwrap(), "xyz");
    assert_eq!(e.footer_plus_idx(&(l.footer as i64)).unwrap(), 41);
    assert_eq!(e.label(&l.names).unwrap(), "xyz#4660");
    assert_eq!(l.refs[1].label(&l.names).unwrap(), "ab#7");
}

#[test]
fn numeric_switch_in_expressions() {
    let l = Lazyctx::parse(DATA).unwrap();
    assert_eq!(l.refs[0].num, EntryNum::U2(0x1234));
    assert_eq!(l.refs[0].doubled().unwrap(), 0x2468);
    assert_eq!(l.refs[1].doubled().unwrap(), 14);
}

#[test]
fn unconditional_self_containment_fails_cleanly() {
    assert_eq!(
        Broken::parse(&[0; 4]).unwrap_err(),
        Error::InfiniteRecursion { type_name: "lazyctx::broken" }
    );
}
