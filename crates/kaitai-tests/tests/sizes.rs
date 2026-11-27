use kaitai_tests::sizes::*;

#[test]
fn static_sizes() {
    // header: 2 (total_len) + 1 (3+5 bits) + 3 (pad) + 4 (2 words) = 10 bytes.
    let mut d = b"SZ".to_vec();
    d.extend_from_slice(&[15, 0, 0, 0, 0, 0, 0, 0, 0, 0]); // header, total_len = 15
    d.extend_from_slice(b"abc"); // body: 15 - 2 - 10 = 3
    d.extend_from_slice(&[1, 2, 3, 4, 5, 6]); // tail: 5 + 4 / 4 - 1 = 5
    let s = Sizes::parse(&d).unwrap();
    assert_eq!(s.body, b"abc");
    assert_eq!(s.tail, &[1, 2, 3, 4, 5]);
}
