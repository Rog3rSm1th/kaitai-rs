//! `Options::cache`: stream instances are read once, then borrowed.

use kaitai_tests::cache::{Cache, Point};

#[test]
fn cached_instances() {
    let data = [1u8, 0x34, 0x12, 0x78, 0x56];
    let c = Cache::parse(&data).unwrap();
    let (a, b) = (c.point().unwrap(), c.point().unwrap());
    assert_eq!(*a, Point { x: 0x1234, y: 0x5678 });
    assert!(std::ptr::eq(a, b), "read once, then borrowed");
    // A value borrowing the input is not cached (it is returned by value).
    assert_eq!(c.name().unwrap(), &[1, 0x34]);
    // The cache does not take part in equality.
    assert_eq!(c, Cache::parse(&data).unwrap());
    assert!(format!("{:?}", Cache::parse(&data).unwrap()).contains("(not read)"));
}
