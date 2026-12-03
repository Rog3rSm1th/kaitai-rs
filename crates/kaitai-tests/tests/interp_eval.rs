//! Expressions evaluated in the structs of a type (`interpret_eval`), as the
//! Web IDE's console does.

use kaitai_codegen::{interpret_eval, EVAL};
use kaitai_rt::tree::{Ctx, Value};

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
const DATA: &[u8] = &[0xca, 0xfe, 1, 0xaa, 2, 0xbb, 0xcc];

fn eval(ty: &str, expr: &str) -> kaitai_codegen::Result<Value> {
    let mut ctx = Ctx { instances: true, ..Ctx::default() };
    Ok(interpret_eval(SPEC, None, DATA, &Default::default(), &mut ctx, ty, expr)?.tree)
}

/// The value of the expression in a struct.
fn value(st: &Value) -> &Value {
    let Value::Struct(s) = st else { panic!("not a struct: {st:?}") };
    &s.fields.iter().find(|f| f.name == EVAL).expect("evaluated").value
}

fn items(tree: &Value) -> Vec<&Value> {
    let Value::Struct(s) = tree else { panic!() };
    let Value::List(l) = &s.fields.iter().find(|f| f.name == "items").unwrap().value else { panic!() };
    l.iter().collect()
}

#[test]
fn in_each_struct_of_the_type() {
    let t = eval("item", "len * 10 + _parent.items.size").unwrap();
    let got: Vec<_> = items(&t).into_iter().map(value).cloned().collect();
    assert_eq!(got, [Value::Int(12), Value::Int(22)]);
}

#[test]
fn in_the_root_type() {
    let t = eval("outer", "_io.size - items[1].body.size").unwrap();
    assert_eq!(value(&t), &Value::Int(5));
}

#[test]
fn errors() {
    // Evaluating fails: said in the tree.
    let t = eval("item", "body[5]").unwrap();
    assert!(matches!(value(items(&t)[0]), Value::Error(_)), "{t:?}");
    // The expression or the type is wrong: no tree.
    assert!(eval("item", "len +").is_err());
    assert!(eval("nope", "1").unwrap_err().to_string().contains("no type named `nope`"));
}
