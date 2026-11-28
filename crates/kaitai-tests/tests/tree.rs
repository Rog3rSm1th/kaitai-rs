//! `_tree` (`Options::tree`) and `kaitai_rt::tree`.

use kaitai_rt::tree::{Ctx, FieldKind, Value};
use kaitai_tests::tree::Tree;

fn sample() -> Vec<u8> {
    let mut d = b"TR".to_vec();
    d.extend_from_slice(&5u16.to_le_bytes()); // num
    d.extend_from_slice(&1.5f32.to_le_bytes()); // ratio
    d.push(0b1000_0011); // flag = 1, nibble = 3
    d.extend_from_slice(b"ab\0"); // name
    d.extend_from_slice(&[1, 9, 2]); // kind = point, other_kind = 9 (unknown), count
    d.extend_from_slice(&[10, 11]); // items
    d.extend_from_slice(&[3, 4]); // body: point
    d.extend_from_slice(&[5, 6]); // raw_body: no case matches
    d.extend_from_slice(&[!7, !8]); // secret: xor 0xff
    d.extend_from_slice(&[1, 2, 3]); // blob
    d
}

/// The field `name` of a struct value.
fn get<'v>(v: &'v Value, name: &str) -> &'v Value {
    match v {
        Value::Struct(s) => {
            &s.fields.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no field {name}")).value
        }
        _ => panic!("not a struct: {v:?}"),
    }
}

fn tree(data: &[u8], ctx: &mut Ctx) -> Value {
    ctx.set_data(data);
    Tree::parse(data).unwrap()._tree(ctx, None)
}

#[test]
fn values() {
    let data = sample();
    let t = tree(&data, &mut Ctx { instances: true, ..Ctx::default() });
    assert_eq!(get(&t, "magic"), &Value::Bytes { len: 2, head: b"TR".to_vec() });
    assert_eq!(get(&t, "num"), &Value::Int(5));
    assert_eq!(get(&t, "ratio"), &Value::Float(1.5));
    assert_eq!(get(&t, "flag"), &Value::Bool(true));
    assert_eq!(get(&t, "nibble"), &Value::Int(3));
    assert_eq!(get(&t, "name"), &Value::Str("ab".into()));
    assert_eq!(get(&t, "kind"), &Value::Enum { name: Some("point"), value: 1 });
    assert_eq!(get(&t, "other_kind"), &Value::Enum { name: None, value: 9 });
    assert_eq!(get(&t, "maybe"), &Value::Null);
    assert_eq!(get(get(&t, "body"), "y"), &Value::Int(4));
    assert_eq!(get(&t, "raw_body"), &Value::Bytes { len: 2, head: vec![5, 6] });
    let Value::List(items) = get(&t, "items") else { panic!() };
    assert_eq!(get(&items[1], "v"), &Value::Int(11));
    // A `_root` value is read from the root given to `_tree`; a `_parent`
    // one cannot be.
    assert_eq!(get(&items[0], "blob_len"), &Value::Int(3));
    assert_eq!(get(&items[0], "parent_secret"), &Value::NeedsContext);
    // Processed field: the bytes, then the parsed struct.
    let Value::Struct(s) = &t else { panic!() };
    let secret: Vec<_> = s.fields.iter().filter(|f| f.name == "secret").collect();
    assert_eq!(secret[0].value, Value::Bytes { len: 2, head: vec![7, 8] });
    assert_eq!((secret[1].kind, get(&secret[1].value, "x")), (FieldKind::Processed, &Value::Int(7)));
    // Instances.
    assert_eq!(get(&t, "doubled"), &Value::Int(10));
    assert_eq!(get(&t, "label"), &Value::Str("n=ab".into()));
    assert_eq!(get(&t, "half"), &Value::Float(0.75));
    assert_eq!(get(&t, "is_big"), &Value::Bool(false));
    assert_eq!(get(&t, "kind_again"), &Value::Enum { name: Some("point"), value: 1 });
    assert_eq!(get(get(&t, "first_item"), "v"), &Value::Int(10));
    assert!(matches!(get(&t, "all_items"), Value::List(l) if l.len() == 2));
    assert_eq!(get(&t, "head"), &Value::Bytes { len: 2, head: b"TR".to_vec() });
    assert_eq!(get(&t, "first_byte"), &Value::Int(b'T' as i128));
}

#[test]
fn spans() {
    let data = sample();
    let t = tree(&data, &mut Ctx::default());
    let Value::Struct(s) = &t else { panic!() };
    assert_eq!(s.span, Some((0, data.len())));
    let span = |name: &str| s.fields.iter().find(|f| f.name == name).unwrap().span;
    assert_eq!(span("num"), Some((2, 4)));
    assert_eq!(span("items"), Some((15, 17)));
    // Without `set_data`, offsets are unknown.
    let t = Tree::parse(&data).unwrap()._tree(&mut Ctx::default(), None);
    assert!(matches!(&t, Value::Struct(s) if s.span.is_none()));
}

#[test]
fn limits() {
    let data = sample();
    // Instances are only evaluated on request.
    let t = tree(&data, &mut Ctx::default());
    assert!(matches!(&t, Value::Struct(s) if !s.fields.iter().any(|f| f.kind == FieldKind::Instance)));
    let t = tree(&data, &mut Ctx { depth: 1, max_items: 1, max_bytes: 1, ..Ctx::default() });
    assert_eq!(get(&t, "body"), &Value::Truncated);
    assert_eq!(get(&t, "magic"), &Value::Bytes { len: 2, head: b"T".to_vec() });
    let Value::List(items) = get(&t, "items") else { panic!() };
    assert_eq!((&items[0], &items[1]), (&Value::Truncated, &Value::More(1)));
    let t = tree(&data, &mut Ctx { max_nodes: 2, ..Ctx::default() });
    let Value::List(items) = get(&t, "items") else { panic!() };
    assert_eq!(
        (&items[0], &items[1]),
        (
            &Value::Struct(match &items[0] {
                Value::Struct(s) => s.clone(),
                _ => panic!(),
            }),
            &Value::Truncated
        )
    );
}

#[test]
fn json() {
    let data = sample();
    let j = tree(&data, &mut Ctx { instances: true, ..Ctx::default() }).to_json();
    for part in [
        r#"{"s":[0,26],"k":"struct","t":"tree","f":["#,
        r#"{"name":"num","kind":"seq","ty":"u2le","node":{"s":[2,4],"k":"int","v":"5"}}"#,
        r#""k":"float","v":"1.5""#,
        r#""k":"bool","v":true"#,
        r#""k":"str","v":"ab""#,
        r#""k":"enum","v":"point","n":"1""#,
        r#""k":"enum","v":null,"n":"9""#,
        r#""k":"bytes","v":"5452","len":2"#,
        r#""k":"null""#,
        r#""k":"list","v":["#,
        r#""kind":"processed""#,
        r#""kind":"instance""#,
        r#""k":"context""#,
    ] {
        assert!(j.contains(part), "{part} not in {j}");
    }
    let mut out = String::new();
    kaitai_rt::tree::json_str("a\"\\\n\r\t\u{1}é", &mut out);
    assert_eq!(out, r#""a\"\\\n\r\t\u0001é""#);
    let small = Value::List(vec![Value::Error("e".into()), Value::Truncated, Value::More(3), Value::Float(f64::NAN)]);
    assert_eq!(
        small.to_json(),
        r#"{"s":null,"k":"list","v":[{"s":null,"k":"error","v":"e"},{"s":null,"k":"truncated"},{"s":null,"k":"more","v":3},{"s":null,"k":"float","v":"NaN"}]}"#
    );
}
