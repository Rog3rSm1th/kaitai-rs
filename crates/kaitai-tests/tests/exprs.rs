use kaitai_tests::exprs::*;

#[test]
fn expressions() {
    let mut d = vec![11u8, 3]; // a = 11, b = 3
    d.extend_from_slice(&[0xaa; 16]); // sum_bytes: 11 + 3*2 - 1 = 16
    d.extend_from_slice(&[0xbb; 1]); // by_mod: (11-10) % 3 = 1
    d.extend_from_slice(&[0xcc; 4]); // shifted: 4
    d.extend_from_slice(&[0xdd; 2]); // tern: 2
    d.extend_from_slice(&[3, 1, 5, 9]); // hdr: n=3, counts=[1,5,9]
                                        // arr: 5 + 3 - 1 = 7 elements
    d.extend_from_slice(&[7, 0, 0, 0, 0, 0, 0]);
    d.extend_from_slice(&[0, 1, 2]); // idx
    d.push(0xee); // last_check
    d.extend_from_slice(&[0xff, 0xff]); // neg: 2

    let e = Exprs::parse(&d).unwrap();
    assert_eq!(e.sum_bytes.len(), 16);
    assert_eq!(e.by_mod.len(), 1);
    assert_eq!(e.shifted.len(), 4);
    assert_eq!(e.tern.len(), 2);
    assert_eq!(e.hdr.counts, vec![1, 5, 9]);
    assert_eq!(e.arr.len(), 7);
    assert_eq!(e.last_check, Some(&[0xee][..]));
    assert_eq!(e.neg.len(), 2);
    assert_eq!(e.bit_not().unwrap(), !11);
    assert_eq!(e.greeting().unwrap(), "x11y3");
    assert_eq!(e.pick().unwrap(), "big!");
    assert_eq!((e.counts_or_none().unwrap(), e.none_or_counts().unwrap()), (&[1, 5, 9][..], &[][..]));
    assert_eq!(e.fixed_size().unwrap(), 6);
}
