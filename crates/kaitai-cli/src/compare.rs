//! `kaitai compare`: two files of one format, field by field: the values
//! that changed, the fields one has and not the other. Also what `kaitai
//! set` checks an edit against: nothing else may change.

use std::collections::HashMap;
use std::fmt::Write as _;

use kaitai_rt::tree::{Struct, Value};

use crate::render::{plain, Style};

/// A value of the tree, by its path (as `kaitai get` takes it).
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub path: String,
    /// As `kaitai get` prints it: `24`, `truecolor`, bytes in hex.
    pub value: String,
    pub span: Option<(usize, usize)>,
}

/// Every value of a tree, in tree order: scalars, and empty structs and
/// lists (so that their presence counts).
pub fn entries(tree: &Value) -> Vec<Entry> {
    let mut out = Vec::new();
    walk(tree, "", None, &mut out);
    out
}

fn walk(v: &Value, path: &str, span: Option<(usize, usize)>, out: &mut Vec<Entry>) {
    let join = |name: &str| if path.is_empty() { name.to_string() } else { format!("{path}.{name}") };
    match v {
        Value::Struct(Struct { fields, type_name, span: own }) => {
            if fields.is_empty() {
                out.push(Entry { path: path.to_string(), value: format!("({type_name})"), span: own.or(span) });
            }
            for f in fields {
                walk(&f.value, &join(f.name), f.span, out);
            }
        }
        Value::List(items) => {
            if items.is_empty() {
                out.push(Entry { path: path.to_string(), value: "[]".into(), span });
            }
            for (i, it) in items.iter().enumerate() {
                let p = format!("{path}[{i}]");
                match it {
                    Value::More(n) => out.push(Entry { path: p, value: format!("… {n} more"), span: None }),
                    Value::Struct(s) => walk(it, &p, s.span, out),
                    _ => walk(it, &p, None, out),
                }
            }
        }
        _ => {
            let value = plain(v).unwrap_or_else(|| match v {
                Value::Truncated => "(too deep)".into(),
                Value::NeedsContext => "(needs _root/_parent)".into(),
                _ => String::new(),
            });
            out.push(Entry { path: path.to_string(), value, span });
        }
    }
}

/// How one value differs between two trees.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub path: String,
    pub old: Option<Entry>,
    pub new: Option<Entry>,
}

impl Change {
    pub fn kind(&self) -> &'static str {
        match (&self.old, &self.new) {
            (Some(_), Some(_)) => "changed",
            (None, _) => "added",
            (_, None) => "removed",
        }
    }
}

/// What differs from `a` to `b`, by path (list elements by index): values,
/// and with `spans`, where they are.
pub fn changes(a: &[Entry], b: &[Entry], spans: bool) -> Vec<Change> {
    let in_b: HashMap<&str, &Entry> = b.iter().map(|e| (e.path.as_str(), e)).collect();
    let in_a: HashMap<&str, &Entry> = a.iter().map(|e| (e.path.as_str(), e)).collect();
    let mut out = Vec::new();
    for e in a {
        match in_b.get(e.path.as_str()) {
            Some(f) if f.value == e.value && (!spans || f.span == e.span) => {}
            Some(f) => out.push(Change { path: e.path.clone(), old: Some(e.clone()), new: Some((*f).clone()) }),
            None => out.push(Change { path: e.path.clone(), old: Some(e.clone()), new: None }),
        }
    }
    for f in b {
        if !in_a.contains_key(f.path.as_str()) {
            out.push(Change { path: f.path.clone(), old: None, new: Some(f.clone()) });
        }
    }
    out
}

/// What differs from `a` to `b`, the two trees walked together: fields by
/// name, list elements aligned (those equal in both, then those of the same
/// kind: a chunk inserted is one `added` line, not a change of every chunk
/// after it). A subtree in one tree only is one line, summed up (`(chunk
/// tEXt)`). Paths are those of `b`, or of `a` for what was removed.
pub fn diff(a: &Value, b: &Value) -> Vec<Change> {
    let mut out = Vec::new();
    diff_at(a, b, ("", ""), (None, None), &mut out);
    out
}

type Spans = (Option<(usize, usize)>, Option<(usize, usize)>);

fn diff_at(a: &Value, b: &Value, paths: (&str, &str), spans: Spans, out: &mut Vec<Change>) {
    let join = |path: &str, name: &str| if path.is_empty() { name.to_string() } else { format!("{path}.{name}") };
    match (a, b) {
        (Value::Struct(x), Value::Struct(y)) if x.type_name == y.type_name => {
            for f in &x.fields {
                let pa = join(paths.0, f.name);
                match y.fields.iter().find(|g| g.name == f.name) {
                    Some(g) => diff_at(&f.value, &g.value, (&pa, &join(paths.1, f.name)), (f.span, g.span), out),
                    None => out.push(gone(pa, &f.value, f.span)),
                }
            }
            for g in y.fields.iter().filter(|g| !x.fields.iter().any(|f| f.name == g.name)) {
                out.push(came(join(paths.1, g.name), &g.value, g.span));
            }
        }
        (Value::List(x), Value::List(y)) => {
            let item = |path: &str, i: usize| format!("{path}[{i}]");
            for step in align(x, y) {
                match step {
                    (Some(i), Some(j)) => {
                        let (pa, pb) = (item(paths.0, i), item(paths.1, j));
                        diff_at(&x[i], &y[j], (&pa, &pb), (own_span(&x[i]), own_span(&y[j])), out);
                    }
                    (Some(i), None) => out.push(gone(item(paths.0, i), &x[i], own_span(&x[i]))),
                    (None, Some(j)) => out.push(came(item(paths.1, j), &y[j], own_span(&y[j]))),
                    (None, None) => {}
                }
            }
        }
        _ => {
            let (va, vb) = (summary(a), summary(b));
            if va != vb {
                let old = Entry { path: paths.0.to_string(), value: va, span: spans.0 };
                let new = Entry { path: paths.1.to_string(), value: vb, span: spans.1 };
                out.push(Change { path: paths.1.to_string(), old: Some(old), new: Some(new) });
            }
        }
    }
}

fn gone(path: String, v: &Value, span: Option<(usize, usize)>) -> Change {
    Change { path: path.clone(), old: Some(Entry { path, value: summary(v), span }), new: None }
}

fn came(path: String, v: &Value, span: Option<(usize, usize)>) -> Change {
    Change { path: path.clone(), old: None, new: Some(Entry { path, value: summary(v), span }) }
}

fn own_span(v: &Value) -> Option<(usize, usize)> {
    match v {
        Value::Struct(s) => s.span,
        _ => None,
    }
}

/// A value in one line: scalars as `get` prints them, a struct as its type
/// and what tells it from its siblings (`(chunk tEXt)`), a list by size.
pub fn summary(v: &Value) -> String {
    match v {
        Value::Struct(s) => match key(v) {
            Some(k) => format!("({} {k})", s.type_name),
            None => format!("({})", s.type_name),
        },
        Value::List(items) => format!("[{} items]", items.len()),
        Value::More(n) => format!("… {n} more"),
        Value::Truncated => "(too deep)".into(),
        Value::NeedsContext => "(needs _root/_parent)".into(),
        _ => plain(v).unwrap_or_default(),
    }
}

/// Fields that tell a struct from others of its type: a chunk's type, an
/// entry's name.
const KEYS: &[&str] =
    &["type", "type_raw", "chunk_type", "fourcc", "tag", "marker", "code", "kind", "name", "id", "magic", "signature"];

/// What tells a struct from its siblings: the first of `KEYS` it has, as
/// text when its bytes are printable.
fn key(v: &Value) -> Option<String> {
    let Value::Struct(s) = v else { return None };
    let f = KEYS.iter().find_map(|k| s.fields.iter().find(|f| f.name == *k))?;
    match &f.value {
        Value::Bytes { head, len } if *len == head.len() && head.iter().all(|c| c.is_ascii_graphic() || *c == b' ') => {
            Some(String::from_utf8_lossy(head).into_owned())
        }
        Value::Struct(_) | Value::List(_) => None,
        other => plain(other).map(|t| short(&t)),
    }
}

/// The elements of two lists paired: equal ones first (a longest common
/// subsequence), then, between them, those of the same type and key; the
/// rest only in one list. Long lists (too slow to align) by index.
fn align(x: &[Value], y: &[Value]) -> Vec<(Option<usize>, Option<usize>)> {
    if x.len().saturating_mul(y.len()) > 4_000_000 {
        return (0..x.len().max(y.len())).map(|i| ((i < x.len()).then_some(i), (i < y.len()).then_some(i))).collect();
    }
    let same = lcs(x, y, same);
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (ei, ej) in same.into_iter().chain([(x.len(), y.len())]) {
        // Between two equal pairs: those of the same kind are paired.
        let (gx, gy) = (&x[i..ei], &y[j..ej]);
        let kind = |v: &Value| (summary(v), matches!(v, Value::Struct(_)));
        let mut last = (0, 0);
        for (a, b) in lcs(gx, gy, |a, b| {
            kind(a) == kind(b)
                || !matches!(a, Value::Struct(_) | Value::List(_)) && !matches!(b, Value::Struct(_) | Value::List(_))
        }) {
            out.extend((last.0..a).map(|k| (Some(i + k), None)));
            out.extend((last.1..b).map(|k| (None, Some(j + k))));
            out.push((Some(i + a), Some(j + b)));
            last = (a + 1, b + 1);
        }
        out.extend((last.0..gx.len()).map(|k| (Some(i + k), None)));
        out.extend((last.1..gy.len()).map(|k| (None, Some(j + k))));
        if ei < x.len() {
            out.push((Some(ei), Some(ej)));
        }
        (i, j) = (ei + 1, ej + 1);
    }
    out
}

/// Whether two values are the same, wherever they are in their files.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Struct(x), Value::Struct(y)) => {
            x.type_name == y.type_name
                && x.fields.len() == y.fields.len()
                && x.fields.iter().zip(&y.fields).all(|(f, g)| f.name == g.name && same(&f.value, &g.value))
        }
        (Value::List(x), Value::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b)),
        _ => a == b,
    }
}

/// A longest common subsequence of `x` and `y` under `eq`, as index pairs.
fn lcs<T>(x: &[T], y: &[T], eq: impl Fn(&T, &T) -> bool) -> Vec<(usize, usize)> {
    let (n, m) = (x.len(), y.len());
    // t[i][j]: the length of one of x[i..] and y[j..].
    let mut t = vec![0u32; (n + 1) * (m + 1)];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i * (m + 1) + j] = if eq(&x[i], &y[j]) {
                t[(i + 1) * (m + 1) + j + 1] + 1
            } else {
                t[(i + 1) * (m + 1) + j].max(t[i * (m + 1) + j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n && j < m {
        if eq(&x[i], &y[j]) && t[i * (m + 1) + j] == t[(i + 1) * (m + 1) + j + 1] + 1 {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if t[(i + 1) * (m + 1) + j] >= t[i * (m + 1) + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// Long values (bytes, texts) shortened for reading.
pub fn short(v: &str) -> String {
    const MAX: usize = 48;
    if v.chars().count() <= MAX {
        return v.to_string();
    }
    let head: String = v.chars().take(MAX).collect();
    format!("{head}… ({} chars)", v.chars().count())
}

fn at(e: &Entry) -> String {
    e.span.map(|(s, e)| format!("  [@{s:#x}+{}]", e - s)).unwrap_or_default()
}

/// `a.png → b.png (png): 1 changed, 0 added, 0 removed`, then one line per
/// change: `~ path: old → new`, `+ path: new`, `- path: old`.
pub fn text(names: (&str, &str), format: &str, changes: &[Change], style: &Style) -> String {
    let count = |k: &str| changes.iter().filter(|c| c.kind() == k).count();
    let mut out = String::new();
    let head = if changes.is_empty() {
        format!("{} → {} ({format}): the same values", names.0, names.1)
    } else {
        format!(
            "{} → {} ({format}): {} changed, {} added, {} removed",
            names.0,
            names.1,
            count("changed"),
            count("added"),
            count("removed")
        )
    };
    let _ = writeln!(out, "{}", style.header(&head));
    for c in changes {
        let line = match (&c.old, &c.new) {
            (Some(o), Some(n)) => {
                format!("~ {}: {} → {}{}", style.name(&c.path), short(&o.value), short(&n.value), style.dim(&at(n)))
            }
            (None, Some(n)) => format!("+ {}: {}{}", style.name(&c.path), short(&n.value), style.dim(&at(n))),
            (Some(o), None) => format!("- {}: {}{}", style.name(&c.path), short(&o.value), style.dim(&at(o))),
            (None, None) => continue,
        };
        let _ = writeln!(out, "{line}");
    }
    out
}

/// `{"a", "b", "format", "changed", "added", "removed", "changes": [{"path",
/// "change", "old", "new", "old_at", "new_at"}]}`.
pub fn json(names: (&str, &str), format: &str, changes: &[Change]) -> String {
    let s = |t: &str| {
        let mut o = String::new();
        kaitai_rt::tree::json_str(t, &mut o);
        o
    };
    let span = |e: &Option<Entry>| match e.as_ref().and_then(|e| e.span) {
        Some((a, b)) => format!("[{a},{b}]"),
        None => "null".into(),
    };
    let value = |e: &Option<Entry>| e.as_ref().map_or("null".into(), |e| s(&e.value));
    let items: Vec<String> = changes
        .iter()
        .map(|c| {
            format!(
                r#"{{"path":{},"change":"{}","old":{},"new":{},"old_at":{},"new_at":{}}}"#,
                s(&c.path),
                c.kind(),
                value(&c.old),
                value(&c.new),
                span(&c.old),
                span(&c.new)
            )
        })
        .collect();
    let count = |k: &str| changes.iter().filter(|c| c.kind() == k).count();
    format!(
        r#"{{"a":{},"b":{},"format":{},"changed":{},"added":{},"removed":{},"changes":[{}]}}"#,
        s(names.0),
        s(names.1),
        s(format),
        count("changed"),
        count("added"),
        count("removed"),
        items.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaitai_rt::tree::{Field, FieldKind};

    fn st(fields: Vec<(&'static str, Value, (usize, usize))>) -> Value {
        Value::Struct(Struct {
            type_name: "t",
            span: Some((0, 9)),
            fields: fields
                .into_iter()
                .map(|(name, value, s)| Field { name, kind: FieldKind::Seq, value, span: Some(s), ty: "" })
                .collect(),
        })
    }

    #[test]
    fn compares_by_path() {
        let a = st(vec![
            ("w", Value::Int(1), (0, 4)),
            ("items", Value::List(vec![st(vec![("x", Value::Int(5), (4, 5))])]), (4, 5)),
        ]);
        let b = st(vec![
            ("w", Value::Int(2), (0, 4)),
            (
                "items",
                Value::List(vec![st(vec![("x", Value::Int(5), (4, 5))]), st(vec![("x", Value::Int(6), (5, 6))])]),
                (4, 6),
            ),
        ]);
        let c = changes(&entries(&a), &entries(&b), false);
        let got: Vec<(&str, &str)> = c.iter().map(|c| (c.path.as_str(), c.kind())).collect();
        assert_eq!(got, [("w", "changed"), ("items[1].x", "added")]);
        let plain = Style { color: false, all: false, offsets: false };
        let t = text(("a", "b"), "t", &c, &plain);
        assert!(
            t.starts_with("a → b (t): 1 changed, 1 added, 0 removed\n~ w: 1 → 2  [@0x0+4]\n+ items[1].x: 6"),
            "{t}"
        );
        assert!(json(("a", "b"), "t", &c)
            .contains(r#"{"path":"w","change":"changed","old":"1","new":"2","old_at":[0,4],"new_at":[0,4]}"#));
        assert!(changes(&entries(&a), &entries(&a), true).is_empty());
    }

    fn chunk(kind: &str, x: i128) -> Value {
        let b = kind.as_bytes().to_vec();
        Value::Struct(Struct {
            type_name: "chunk",
            span: None,
            fields: vec![
                Field {
                    name: "type",
                    kind: FieldKind::Seq,
                    value: Value::Bytes { len: b.len(), head: b },
                    span: None,
                    ty: "",
                },
                Field { name: "x", kind: FieldKind::Seq, value: Value::Int(x), span: None, ty: "" },
            ],
        })
    }

    #[test]
    fn aligns_lists() {
        let list = |v: Vec<Value>| st(vec![("chunks", Value::List(v), (0, 9))]);
        let a = list(vec![chunk("IHDR", 1), chunk("IDAT", 2), chunk("IDAT", 3), chunk("IEND", 0)]);
        // A chunk inserted, one changed, one removed.
        let b = list(vec![chunk("IHDR", 1), chunk("tEXt", 7), chunk("IDAT", 5), chunk("IEND", 0)]);
        let got: Vec<String> = diff(&a, &b)
            .iter()
            .map(|c| {
                let v = |e: &Option<Entry>| e.as_ref().map_or(String::new(), |e| e.value.clone());
                format!("{} {} {} {}", c.kind(), c.path, v(&c.old), v(&c.new))
            })
            .collect();
        assert_eq!(
            got,
            ["removed chunks[1] (chunk IDAT) ", "added chunks[1]  (chunk tEXt)", "changed chunks[2].x 3 5"],
            "{got:?}"
        );
        assert!(diff(&a, &a).is_empty());
    }
}
