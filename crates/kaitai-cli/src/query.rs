//! `kaitai query`: the files whose fields meet a condition, a Kaitai Struct
//! expression evaluated on each file's tree (`ihdr.width > 4000`).
//!
//! On a list, a field gives the list of that field of its elements, and a
//! comparison holds if it holds for one of them: `chunks.type == "tEXt"`
//! (a PNG with a tEXt chunk). `_io.size` is the file's size.

use kaitai_expr::{BinOp, Expr, UnOp};
use kaitai_rt::tree::{Struct, Value};

/// A value while evaluating.
#[derive(Debug, Clone)]
pub enum Q<'a> {
    Int(i128),
    Float(f64),
    Bool(bool),
    Str(String),
    /// Bytes, and whether they are all there (the tree keeps the first ones).
    Bytes(Vec<u8>, bool),
    Enum(Option<&'static str>, i64),
    List(Vec<Q<'a>>),
    Struct(&'a Struct),
    /// `_io`: the file, by its size.
    Io(usize),
    Null,
}

/// `png: ihdr.width > 4000`: the format the condition is for, if given, and
/// the condition.
pub fn split_format(cond: &str) -> (Option<&str>, &str) {
    if let Some((f, rest)) = cond.split_once(':') {
        let f = f.trim();
        if !rest.starts_with(':') && !f.is_empty() && f.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
            return (Some(f), rest.trim());
        }
    }
    (None, cond.trim())
}

/// Expressions separated by commas outside brackets and quotes.
pub fn split_list(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut quote, mut start) = (Vec::new(), 0i32, None, 0);
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') => depth -= 1,
            (None, ',') if depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out.retain(|e| !e.is_empty());
    out
}

pub fn of(v: &Value) -> Q<'_> {
    match v {
        Value::Int(i) => Q::Int(*i),
        Value::Float(f) => Q::Float(*f),
        Value::Bool(b) => Q::Bool(*b),
        Value::Str(s) => Q::Str(s.clone()),
        Value::Bytes { len, head } => Q::Bytes(head.clone(), *len == head.len()),
        Value::Enum { name, value } => Q::Enum(*name, *value),
        Value::Struct(s) => Q::Struct(s),
        Value::List(items) => Q::List(items.iter().filter(|i| !matches!(i, Value::More(_))).map(of).collect()),
        _ => Q::Null,
    }
}

/// `e` on the tree `root` of a file of `size` bytes.
pub fn eval<'a>(e: &Expr, root: &'a Value, size: usize) -> Result<Q<'a>, String> {
    let ev = |e: &Expr| eval(e, root, size);
    Ok(match e {
        Expr::Int(i) => Q::Int(*i),
        Expr::Float(f) => Q::Float(*f),
        Expr::Bool(b) => Q::Bool(*b),
        Expr::Str(s) => Q::Str(s.clone()),
        Expr::EnumRef { value, .. } => Q::Str(value.clone()),
        Expr::Array(items) => Q::List(items.iter().map(ev).collect::<Result<_, _>>()?),
        Expr::Name(n) if n == "_root" => of(root),
        Expr::Name(n) if n == "_io" => Q::Io(size),
        Expr::Name(n) => attr(of(root), n)?,
        Expr::Attr { e, name } => attr(ev(e)?, name)?,
        Expr::Call { e, name, args } => {
            let args: Vec<Q> = args.iter().map(ev).collect::<Result<_, _>>()?;
            call(ev(e)?, name, &args)?
        }
        Expr::Index { e, idx } => {
            let i = match ev(idx)? {
                Q::Int(i) => i,
                q => return Err(format!("an index must be an integer, not {}", kind(&q))),
            };
            match ev(e)? {
                Q::List(items) => usize::try_from(i).ok().and_then(|i| items.get(i).cloned()).unwrap_or(Q::Null),
                Q::Bytes(b, _) => usize::try_from(i).ok().and_then(|i| b.get(i)).map_or(Q::Null, |&b| Q::Int(b.into())),
                q => return Err(format!("cannot index {}", kind(&q))),
            }
        }
        Expr::Unary { op, e } => match (op, ev(e)?) {
            (UnOp::Not, Q::Bool(b)) => Q::Bool(!b),
            (UnOp::Neg, Q::Int(i)) => Q::Int(-i),
            (UnOp::Neg, Q::Float(f)) => Q::Float(-f),
            (UnOp::BitNot, Q::Int(i)) => Q::Int(!i),
            (_, q) => return Err(format!("{op:?} of {}", kind(&q))),
        },
        Expr::Ternary { cond, then, else_ } => match ev(cond)? {
            Q::Bool(true) => ev(then)?,
            Q::Bool(false) => ev(else_)?,
            q => return Err(format!("a condition must be true or false, not {}", kind(&q))),
        },
        Expr::Binary { op: op @ (BinOp::And | BinOp::Or), l, r } => {
            let b = |q: Q| match q {
                Q::Bool(b) => Ok(b),
                q => Err(format!("`and`/`or` take true or false, not {}", kind(&q))),
            };
            let l = b(ev(l)?)?;
            Q::Bool(match op {
                BinOp::And => l && b(ev(r)?)?,
                _ => l || b(ev(r)?)?,
            })
        }
        Expr::Binary { op, l, r } => binary(*op, ev(l)?, ev(r)?)?,
        Expr::Cast { e, .. } => ev(e)?,
        Expr::SizeOf { .. } | Expr::FString(_) => return Err("not supported in a query".into()),
    })
}

fn kind(q: &Q) -> String {
    match q {
        Q::Int(i) => format!("the integer {i}"),
        Q::Float(f) => format!("the number {f}"),
        Q::Bool(b) => format!("{b}"),
        Q::Str(s) => format!("the text {s:?}"),
        Q::Bytes(..) => "bytes".into(),
        Q::Enum(n, v) => format!("the enum {}", n.map_or(v.to_string(), str::to_string)),
        Q::List(_) => "a list".into(),
        Q::Struct(s) => format!("a {}", s.type_name),
        Q::Io(_) => "_io".into(),
        Q::Null => "null (absent)".into(),
    }
}

/// `q.name`: a field, or `size`, `length`, `first`, `last`, `min`, `max`,
/// `to_i`, `to_s`; on a list, the field of each element.
fn attr<'a>(q: Q<'a>, name: &str) -> Result<Q<'a>, String> {
    if let Q::Struct(s) = &q {
        if let Some(f) = s.fields.iter().find(|f| f.name == name) {
            return Ok(of(&f.value));
        }
    }
    match (q, name) {
        (Q::List(items), "size") => Ok(Q::Int(items.len() as i128)),
        (Q::List(items), "first") => Ok(items.into_iter().next().unwrap_or(Q::Null)),
        (Q::List(items), "last") => Ok(items.into_iter().last().unwrap_or(Q::Null)),
        (Q::List(items), "min" | "max") => {
            let mut best: Option<Q> = None;
            for it in items {
                best = Some(match best {
                    None => it,
                    Some(b) => {
                        let less = matches!(binary(BinOp::Lt, it.clone(), b.clone())?, Q::Bool(true));
                        if less == (name == "min") {
                            it
                        } else {
                            b
                        }
                    }
                });
            }
            Ok(best.unwrap_or(Q::Null))
        }
        (Q::List(items), _) => {
            // The field of each element that has it.
            let mut out = Vec::new();
            let mut err = None;
            for it in items {
                match attr(it, name) {
                    Ok(Q::List(inner)) => out.extend(inner),
                    Ok(v) => out.push(v),
                    Err(e) => err = Some(e),
                }
            }
            match (out.is_empty(), err) {
                (true, Some(e)) => Err(e),
                _ => Ok(Q::List(out)),
            }
        }
        (Q::Bytes(b, _), "size") => Ok(Q::Int(b.len() as i128)),
        (Q::Str(s), "length") => Ok(Q::Int(s.chars().count() as i128)),
        (Q::Str(s), "to_i") => s.trim().parse().map(Q::Int).map_err(|_| format!("`{s}` is not an integer")),
        (Q::Int(i), "to_s") => Ok(Q::Str(i.to_string())),
        (Q::Enum(_, v), "to_i") => Ok(Q::Int(v.into())),
        (Q::Io(n), "size") => Ok(Q::Int(n as i128)),
        (Q::Null, _) => Ok(Q::Null),
        (Q::Struct(s), _) => {
            let names: Vec<&str> = s.fields.iter().map(|f| f.name).collect();
            Err(format!("no field `{name}` in {} (it has {})", s.type_name, names.join(", ")))
        }
        (q, _) => Err(format!("{} has no `{name}`", kind(&q))),
    }
}

fn call<'a>(q: Q<'a>, name: &str, args: &[Q<'a>]) -> Result<Q<'a>, String> {
    match (q, name, args) {
        (Q::Bytes(b, _), "to_s", _) => Ok(Q::Str(String::from_utf8_lossy(&b).into_owned())),
        (Q::Str(s), "to_i", [Q::Int(radix)]) => u32::try_from(*radix)
            .ok()
            .and_then(|r| i128::from_str_radix(s.trim(), r).ok())
            .map(Q::Int)
            .ok_or_else(|| format!("`{s}` is not an integer in base {radix}")),
        (Q::Str(s), "substring", [Q::Int(a), Q::Int(b)]) => {
            Ok(Q::Str(s.chars().skip(*a as usize).take((*b - *a).max(0) as usize).collect()))
        }
        (q, _, []) => attr(q, name),
        (q, _, _) => Err(format!("{} has no method `{name}`", kind(&q))),
    }
}

fn num(q: &Q) -> Option<f64> {
    match q {
        Q::Int(i) => Some(*i as f64),
        Q::Float(f) => Some(*f),
        Q::Enum(_, v) => Some(*v as f64),
        _ => None,
    }
}

/// Whether two values are equal, loosely: an enum equals its name and its
/// number, bytes equal a text of the same bytes.
fn equal(a: &Q, b: &Q) -> bool {
    match (a, b) {
        (Q::Int(x), Q::Int(y)) => x == y,
        (Q::Enum(n, _), Q::Str(s)) | (Q::Str(s), Q::Enum(n, _)) => n.is_some_and(|n| n == s),
        (Q::Enum(_, v), Q::Int(i)) | (Q::Int(i), Q::Enum(_, v)) => i128::from(*v) == *i,
        (Q::Enum(n, v), Q::Enum(m, w)) => n == m && v == w,
        (Q::Str(x), Q::Str(y)) => x == y,
        (Q::Bytes(x, full), Q::Str(s)) | (Q::Str(s), Q::Bytes(x, full)) => *full && x == s.as_bytes(),
        (Q::Bytes(x, f), Q::Bytes(y, g)) => f == g && x == y,
        (Q::Bytes(x, full), Q::List(l)) | (Q::List(l), Q::Bytes(x, full)) => {
            *full && x.len() == l.len() && x.iter().zip(l).all(|(b, q)| equal(&Q::Int((*b).into()), q))
        }
        (Q::Bool(x), Q::Bool(y)) => x == y,
        (Q::Null, Q::Null) => true,
        (Q::List(x), Q::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| equal(a, b)),
        _ => match (num(a), num(b)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
    }
}

fn binary<'a>(op: BinOp, l: Q<'a>, r: Q<'a>) -> Result<Q<'a>, String> {
    use BinOp::*;
    let cmp = matches!(op, Eq | Ne | Lt | Le | Gt | Ge);
    // A list against one value: whether one of its elements matches.
    let list = |q: &Q| matches!(q, Q::List(_));
    if cmp && list(&l) != list(&r) && !matches!((&l, &r), (Q::Bytes(..), _) | (_, Q::Bytes(..))) {
        let (items, other, flip) = match (l, r) {
            (Q::List(items), o) => (items, o, false),
            (o, Q::List(items)) => (items, o, true),
            _ => unreachable!(),
        };
        let mut any = false;
        for it in items {
            let (a, b) = if flip { (other.clone(), it) } else { (it, other.clone()) };
            if matches!(binary(op, a, b), Ok(Q::Bool(true))) {
                any = true;
                break;
            }
        }
        return Ok(Q::Bool(any));
    }
    Ok(match op {
        Eq => Q::Bool(equal(&l, &r)),
        Ne => Q::Bool(!equal(&l, &r)),
        Lt | Le | Gt | Ge => {
            let ord = match (&l, &r) {
                (Q::Int(x), Q::Int(y)) => x.partial_cmp(y),
                (Q::Str(x), Q::Str(y)) => x.partial_cmp(y),
                _ => match (num(&l), num(&r)) {
                    (Some(x), Some(y)) => x.partial_cmp(&y),
                    // Absent: no order, the condition does not hold.
                    _ if matches!(l, Q::Null) || matches!(r, Q::Null) => None,
                    _ => return Err(format!("cannot compare {} with {}", kind(&l), kind(&r))),
                },
            };
            let Some(o) = ord else { return Ok(Q::Bool(false)) };
            Q::Bool(match op {
                Lt => o.is_lt(),
                Le => o.is_le(),
                Gt => o.is_gt(),
                _ => o.is_ge(),
            })
        }
        Add if matches!((&l, &r), (Q::Str(_), Q::Str(_))) => match (l, r) {
            (Q::Str(a), Q::Str(b)) => Q::Str(a + &b),
            _ => unreachable!(),
        },
        _ => match (&l, &r) {
            (Q::Int(a), Q::Int(b)) => {
                let (a, b) = (*a, *b);
                Q::Int(match op {
                    Add => a + b,
                    Sub => a - b,
                    Mul => a * b,
                    Div if b != 0 => a.div_euclid(b),
                    Mod if b != 0 => a.rem_euclid(b),
                    Shl => a << (b & 127),
                    Shr => a >> (b & 127),
                    BitAnd => a & b,
                    BitOr => a | b,
                    BitXor => a ^ b,
                    _ => return Err("division by zero".into()),
                })
            }
            _ => match (num(&l), num(&r)) {
                (Some(a), Some(b)) => Q::Float(match op {
                    Add => a + b,
                    Sub => a - b,
                    Mul => a * b,
                    Div => a / b,
                    _ => return Err(format!("{op:?} of numbers that are not integers")),
                }),
                _ => return Err(format!("{op:?} of {} and {}", kind(&l), kind(&r))),
            },
        },
    })
}

/// A value as `kaitai get` prints it.
pub fn show(q: &Q) -> String {
    match q {
        Q::Int(i) => i.to_string(),
        Q::Float(f) => crate::render::plain(&Value::Float(*f)).unwrap_or_default(),
        Q::Bool(b) => b.to_string(),
        Q::Str(s) => s.clone(),
        Q::Bytes(b, full) => {
            let hex: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
            format!("{}{}", hex.join(" "), if *full { "" } else { " …" })
        }
        Q::Enum(Some(n), _) => n.to_string(),
        Q::Enum(None, v) => v.to_string(),
        Q::List(items) => format!("[{}]", items.iter().map(show).collect::<Vec<_>>().join(", ")),
        Q::Struct(s) => format!("({})", s.type_name),
        Q::Io(n) => format!("(file of {n} bytes)"),
        Q::Null => "null".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaitai_rt::tree::{Field, FieldKind};

    fn f(name: &'static str, value: Value) -> Field {
        Field { name, kind: FieldKind::Seq, value, span: None, ty: "" }
    }

    fn run(cond: &str, tree: &Value) -> Result<String, String> {
        let e = kaitai_expr::parse(cond).map_err(|e| e.to_string())?;
        eval(&e, tree, 100).map(|q| show(&q))
    }

    #[test]
    fn evaluates_on_trees() {
        let chunk = |t: &str, n: i128| {
            Value::Struct(Struct {
                type_name: "chunk",
                span: None,
                fields: vec![f("type", Value::Bytes { len: 4, head: t.as_bytes().to_vec() }), f("len", Value::Int(n))],
            })
        };
        let ihdr = Value::Struct(Struct {
            type_name: "ihdr",
            span: None,
            fields: vec![
                f("width", Value::Int(5000)),
                f("color_type", Value::Enum { name: Some("truecolor"), value: 2 }),
            ],
        });
        let tree = Value::Struct(Struct {
            type_name: "png",
            span: None,
            fields: vec![f("ihdr", ihdr), f("chunks", Value::List(vec![chunk("tEXt", 12), chunk("IDAT", 900)]))],
        });
        assert_eq!(split_format("png: ihdr.width > 4000"), (Some("png"), "ihdr.width > 4000"));
        assert_eq!(split_format("a::b == 1"), (None, "a::b == 1"));
        assert_eq!(split_list("a, f(b, c), \"x,y\""), ["a", "f(b, c)", "\"x,y\""]);
        assert_eq!(run("ihdr.width > 4000 and ihdr.width * 2 == 10000", &tree), Ok("true".into()));
        assert_eq!(run("ihdr.color_type == color_type::truecolor", &tree), Ok("true".into()));
        assert_eq!(run("ihdr.color_type == 'truecolor' and ihdr.color_type == 2", &tree), Ok("true".into()));
        assert_eq!(run("chunks.type == 'tEXt'", &tree), Ok("true".into()));
        assert_eq!(run("chunks.type == 'zTXt'", &tree), Ok("false".into()));
        assert_eq!(run("chunks.len.max", &tree), Ok("900".into()));
        assert_eq!(run("chunks.size", &tree), Ok("2".into()));
        assert_eq!(run("chunks[1].len > 100", &tree), Ok("true".into()));
        assert_eq!(run("_io.size", &tree), Ok("100".into()));
        assert!(run("ihdr.widht > 1", &tree).unwrap_err().contains("no field `widht` in ihdr (it has width"));
    }
}
