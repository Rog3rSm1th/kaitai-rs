//! `value: _io.pos`: evaluated once, where first used (compiled and
//! interpreted alike).

mod s {
    kaitai_rs_macros::ksy!("formats/stream_values.ksy", tree = true);
}

use kaitai_rt::tree::{Ctx, Value};

const DATA: &[u8] = &[0; 18];

#[test]
fn first_evaluation() {
    let v = s::StreamValues::parse(DATA).unwrap();
    assert_eq!(v.direct.start(), Ok(2));
    assert_eq!((v.indirect.start(), v.indirect.twice()), (Ok(4), Ok(8)));
    assert_eq!(v.conditional.start(), Ok(Some(6)));
    assert_eq!(v.skipped.start(), Ok(10));
    assert_eq!((v.own_struct.start(), v.own_struct.wrapped()), (Ok(11), Ok(11)));
    // Never used while parsing: where the struct ends.
    assert_eq!((v.own_struct.left(), v.later.end()), (Ok(5), Ok(15)));
}

#[test]
fn same_as_interpreted() {
    let ctx = || Ctx { instances: true, ..Ctx::default() };
    let spec = include_str!("../formats/stream_values.ksy");
    let i = kaitai_codegen::interpret(spec, None, DATA, &Default::default(), &mut ctx()).unwrap();
    assert_eq!(i.error, None);
    let c = s::StreamValues::parse(DATA).unwrap()._tree(&mut ctx(), None);
    let ints = |v: &Value| {
        let mut out = Vec::new();
        fn walk(v: &Value, path: String, out: &mut Vec<(String, Value)>) {
            match v {
                Value::Struct(s) => s.fields.iter().for_each(|f| walk(&f.value, format!("{path}.{}", f.name), out)),
                other => out.push((path, other.clone())),
            }
        }
        walk(v, String::new(), &mut out);
        out
    };
    assert_eq!(ints(&c), ints(&i.tree));
}
