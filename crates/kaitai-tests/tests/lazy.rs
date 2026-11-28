//! `Options::lazy`: arrays of fixed-size elements parsed on access.

use kaitai_rt::tree::{Ctx, Value};
use kaitai_tests::lazy::{Lazy, Record};

fn data(n: u16) -> Vec<u8> {
    let mut d = n.to_le_bytes().to_vec();
    for i in 0..n as u32 + 2 {
        d.extend_from_slice(&i.to_le_bytes());
        d.push((i as u8).wrapping_mul(3));
        d.push(0b101_00001);
    }
    d.push(0xee);
    d
}

#[test]
fn lazy_array() {
    let d = data(1000);
    let l = Lazy::parse(&d).unwrap();
    // Read by no expression: lazy; `used` is read by `first_used`: a Vec.
    let records: &kaitai_rt::LazyArray<Record> = &l.records;
    assert_eq!(records.len(), 1000);
    let r = records.get(999).unwrap();
    assert_eq!((r.id, r.kind, r.flags, r.rest), (999, (999 * 3) as u8, 5, 1));
    assert!(records.get(1000).is_err());
    assert_eq!(records.iter().filter(|r| r.as_ref().unwrap().id % 2 == 0).count(), 500);
    assert_eq!(l.used.len(), 2);
    assert_eq!((l.first_used().unwrap(), l.trailer), (1000, 0xee));
    // Written back as read; as a tree, parsed up to `max_items`.
    assert_eq!(l._to_bytes().unwrap(), d);
    let t = l._tree(&mut Ctx { max_items: 3, ..Ctx::default() }, None);
    let Value::Struct(s) = &t else { panic!() };
    let Value::List(items) = &s.fields[1].value else { panic!() };
    assert_eq!((items.len(), &items[3]), (4, &Value::More(997)));
}
