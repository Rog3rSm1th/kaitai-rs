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
}
