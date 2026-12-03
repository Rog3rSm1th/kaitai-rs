//! Where the interpreter says parsing stopped: the offset, and the innermost
//! field that failed (its type and id), for editors to point at it.

use kaitai_rt::tree::Ctx;

const SPEC: &str = "
meta: {id: outer, endian: be}
seq:
  - {id: magic, contents: [0xca, 0xfe]}
  - {id: items, type: item, repeat: expr, repeat-expr: 2}
types:
  item:
    seq:
      - {id: len, type: u1}
      - {id: body, size: len}
";

fn run(data: &[u8]) -> kaitai_codegen::Interpretation {
    kaitai_codegen::interpret(SPEC, None, data, &Default::default(), &mut Ctx::default()).unwrap()
}

#[test]
fn innermost_failing_field() {
    // The second item's body is cut short.
    let i = run(&[0xca, 0xfe, 1, 0xaa, 5, 0xbb]);
    assert!(i.error.is_some());
    assert_eq!(i.error_at, Some(5));
    assert_eq!(i.error_field, Some(("item".to_string(), "body".to_string())));
}

#[test]
fn top_level_field() {
    let i = run(&[0xca, 0xff]);
    assert_eq!(i.error_field, Some(("outer".to_string(), "magic".to_string())));
}

#[test]
fn none_when_parsed() {
    let i = run(&[0xca, 0xfe, 0, 1, 0xaa]);
    assert_eq!((i.error, i.error_at, i.error_field), (None, None, None));
}
