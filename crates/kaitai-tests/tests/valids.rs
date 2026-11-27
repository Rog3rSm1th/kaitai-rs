use kaitai_rt::Error;
use kaitai_tests::valids::*;

const GOOD: &[u8] = &[2, 4, 1, b'O', b'K', 6, 8, 0xf0, 0x0f];

fn failing_field(patch: (usize, u8)) -> &'static str {
    let mut d = GOOD.to_vec();
    d[patch.0] = patch.1;
    match Valids::parse(&d) {
        Err(Error::ValidationFailed { field }) => field,
        other => panic!("expected a validation error, got {other:?}"),
    }
}

#[test]
fn valid_data() {
    let v = Valids::parse(GOOD).unwrap();
    assert_eq!(v.color, Color::Green);
    assert_eq!(v.values, vec![6, 8]);
    assert_eq!(v.payload, vec![0x0f, 0xf0]);
}

#[test]
fn each_constraint_is_checked() {
    assert_eq!(failing_field((0, 0)), "version"); // min
    assert_eq!(failing_field((0, 4)), "version"); // max
    assert_eq!(failing_field((1, 3)), "kind"); // any-of
    assert_eq!(failing_field((2, 7)), "color"); // in-enum
    assert_eq!(failing_field((4, b'X')), "tag"); // eq
    assert_eq!(failing_field((6, 9)), "values"); // expr, on each element
}
