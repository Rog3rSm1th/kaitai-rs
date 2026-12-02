//! Rendering of a `tree::Value` as an indented tree for the terminal.

use std::fmt::Write as _;

use kaitai_rt::tree::{FieldKind, Struct, Value};

/// Elements shown per array, unless `--all`.
pub const MAX_ITEMS: usize = 32;
/// Characters shown per string, unless `--all`.
const MAX_CHARS: usize = 120;
/// Bytes shown per byte array, unless `--all`.
const MAX_BYTES: usize = 16;

pub struct Style {
    pub color: bool,
    pub all: bool,
    pub offsets: bool,
}

impl Style {
    pub fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }
    pub fn header(&self, s: &str) -> String {
        self.paint("1", s)
    }
    pub fn name(&self, s: &str) -> String {
        self.paint("36", s)
    }
    pub fn ty(&self, s: &str) -> String {
        self.paint("33", s)
    }
    fn value(&self, s: &str) -> String {
        self.paint("32", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.paint("2", s)
    }
    pub fn error(&self, s: &str) -> String {
        self.paint("31", s)
    }
}

/// The whole tree, root first.
pub fn tree(v: &Value, style: &Style) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}", summary(v, style));
    children(v, "", style, &mut out);
    out
}

/// `0.0`, `21.5`, `1e300`: never written as an integer.
fn float(f: f64) -> String {
    let s = f.to_string();
    if f.is_finite() && !s.contains(['.', 'e']) {
        format!("{s}.0")
    } else {
        s
    }
}

/// Of one size in a list: numbers, not strings or bytes.
fn fixed(v: &Value) -> bool {
    matches!(v, Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Enum { .. } | Value::More(_))
}

fn is_scalar(v: &Value) -> bool {
    !matches!(v, Value::Struct(_) | Value::List(_))
}

/// One line describing a value (scalars in full, containers by kind).
fn summary(v: &Value, style: &Style) -> String {
    match v {
        Value::Int(i) if (-9..=9).contains(i) => style.value(&i.to_string()),
        Value::Int(i) if *i >= 0 => format!("{} {}", style.value(&i.to_string()), style.dim(&format!("(0x{i:x})"))),
        Value::Int(i) => style.value(&i.to_string()),
        Value::Float(f) => style.value(&float(*f)),
        Value::Bool(b) => style.value(&b.to_string()),
        Value::Str(s) => {
            let shown: String = if style.all { s.clone() } else { s.chars().take(MAX_CHARS).collect() };
            let more = if shown.len() < s.len() {
                style.dim(&format!(" … ({} chars)", s.chars().count()))
            } else {
                String::new()
            };
            format!("{}{more}", style.value(&format!("{shown:?}")))
        }
        Value::Bytes { len, head } => bytes(*len, head, style),
        Value::Enum { name: Some(n), value } => format!("{} {}", style.value(n), style.dim(&format!("({value})"))),
        Value::Enum { name: None, value } => format!("{} {}", style.error("unknown"), style.dim(&format!("({value})"))),
        Value::Struct(s) => style.ty(s.type_name),
        Value::List(items) => {
            if !items.is_empty() && items.iter().all(is_scalar) && items.len() <= 16 {
                let inner: Vec<String> = items.iter().map(|i| summary(i, style)).collect();
                format!("[{}]", inner.join(", "))
            } else {
                let kind = match items.first() {
                    Some(Value::Struct(s)) => format!(" × {}", s.type_name),
                    _ => String::new(),
                };
                let len = match items.last() {
                    Some(Value::More(n)) => items.len() - 1 + n,
                    _ => items.len(),
                };
                // `[0]` would read as a list holding 0.
                if len == 0 {
                    return style.ty("[]");
                }
                style.ty(&format!("[{len}{kind}]"))
            }
        }
        Value::Null => style.dim("null"),
        Value::Error(e) => style.error(&format!("error: {e}")),
        Value::Truncated => style.dim("…"),
        Value::NeedsContext => style.dim("(needs values from _root/_parent: not evaluated)"),
        Value::More(n) => style.dim(&format!("… {n} more (--all)")),
    }
}

fn bytes(len: usize, head: &[u8], style: &Style) -> String {
    let n = if style.all { head.len() } else { head.len().min(MAX_BYTES) };
    let hex: Vec<String> = head[..n].iter().map(|b| format!("{b:02x}")).collect();
    let mut s = style.value(&hex.join(" "));
    if n < len {
        s.push_str(&style.dim(" …"));
    }
    // Mostly printable: show the text too.
    let printable = head[..n].iter().filter(|b| b.is_ascii_graphic() || **b == b' ').count();
    if n >= 4 && printable * 10 >= n * 9 {
        let text: String =
            head[..n].iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' }).collect();
        s.push_str(&style.dim(&format!(" \"{text}\"")));
    }
    s.push_str(&style.dim(&format!(" ({len} byte{})", if len == 1 { "" } else { "s" })));
    s
}

/// The children of a container, with tree guides.
fn children(v: &Value, prefix: &str, style: &Style, out: &mut String) {
    let entries: Vec<(String, &Value)> = match v {
        Value::Struct(Struct { fields, .. }) => fields
            .iter()
            // Absent fields (`if:` false) are noise, unless all is asked for.
            .filter(|f| style.all || !matches!(f.value, Value::Null))
            .map(|f| {
                let marker = match f.kind {
                    FieldKind::Seq => "",
                    FieldKind::Param => " (param)",
                    FieldKind::Instance => " (instance)",
                    FieldKind::Processed => " (parsed)",
                };
                let at = match (style.offsets, f.span) {
                    (true, Some((s, e))) => format!(" @{s:#x}..{e:#x}"),
                    _ => String::new(),
                };
                (format!("{}{}{}", style.name(f.name), style.dim(marker), style.dim(&at)), &f.value)
            })
            .collect(),
        // Short scalar lists are shown inline.
        Value::List(items) if !(items.iter().all(is_scalar) && items.len() <= 16) => items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                (if matches!(it, Value::More(_)) { String::new() } else { style.dim(&format!("[{i}]")) }, it)
            })
            .collect(),
        _ => return,
    };
    // Lists are already cut at `MAX_ITEMS` (see `Ctx::max_items`).
    for (i, (label, child)) in entries.iter().enumerate() {
        let last = i + 1 == entries.len();
        let (branch, next) = if last { ("└── ", "    ") } else { ("├── ", "│   ") };
        let sep = if label.is_empty() { "" } else { ": " };
        let _ = writeln!(out, "{prefix}{}{label}{sep}{}", style.dim(branch), summary(child, style));
        children(child, &format!("{prefix}{}", style.dim(next)), style, out);
    }
}

/// The tree as one line per value, for reading by tools and agents:
/// `ihdr.width = 24 (0x18)  [u4be @0x10+4]`, paths in full (as `kaitai get`
/// takes them), no drawing.
pub fn flat(v: &Value, path: &str, style: &Style) -> String {
    let mut out = String::new();
    flat_into(v, path, None, "", false, style, &mut out);
    out
}

fn flat_into(
    v: &Value,
    path: &str,
    span: Option<(usize, usize)>,
    ty: &str,
    instance: bool,
    style: &Style,
    out: &mut String,
) {
    let join = |name: &str| if path.is_empty() { name.to_string() } else { format!("{path}.{name}") };
    match v {
        Value::Struct(Struct { fields, type_name, .. }) if !fields.is_empty() || path.is_empty() => {
            for f in fields {
                if !style.all && matches!(f.value, Value::Null) {
                    continue;
                }
                let inst = matches!(f.kind, FieldKind::Instance);
                flat_into(&f.value, &join(f.name), f.span, f.ty, inst, style, out);
            }
            if fields.is_empty() {
                let _ = writeln!(out, "{} = {}", style.name("(root)"), style.ty(type_name));
            }
        }
        Value::List(items) if !(items.iter().all(is_scalar) && items.len() <= 16) => {
            // Numbers of one size each: where each one is.
            let total = items.iter().map(|it| if let Value::More(n) = it { *n } else { 1 }).sum::<usize>();
            let size = match span {
                Some((s, e)) if total > 0 && (e - s) % total == 0 && items.iter().all(fixed) => {
                    Some((s, (e - s) / total))
                }
                _ => None,
            };
            for (i, it) in items.iter().enumerate() {
                match it {
                    Value::More(n) => {
                        let _ = writeln!(out, "{}", style.dim(&format!("{path}[{i}..] … {n} more (--all)")));
                    }
                    Value::Struct(s) => flat_into(it, &format!("{path}[{i}]"), s.span, "", instance, style, out),
                    _ => {
                        let (at, t) = match size {
                            Some((s, n)) => (Some((s + i * n, s + (i + 1) * n)), ty),
                            None => (None, ""),
                        };
                        flat_into(it, &format!("{path}[{i}]"), at, t, instance, style, out)
                    }
                }
            }
        }
        _ => {
            let ty = match (ty, v) {
                ("", Value::Bytes { .. }) => "bytes",
                ("", Value::Str(_)) => "str",
                ("", Value::Struct(s)) => s.type_name,
                (t, _) => t,
            };
            let mut what = Vec::new();
            if !ty.is_empty() {
                what.push(ty.to_string());
            }
            if let Some((s, e)) = span {
                what.push(format!("@{s:#x}+{}", e - s));
            }
            if instance {
                what.push("instance".into());
            }
            let what = if what.is_empty() { String::new() } else { style.dim(&format!("  [{}]", what.join(" "))) };
            let _ = writeln!(out, "{} = {}{what}", style.name(path), summary(v, style));
        }
    }
}

/// A scalar as a program would want it: `24`, `truecolor`, the full hex of
/// bytes, a string unquoted; `None` for containers.
pub fn plain(v: &Value) -> Option<String> {
    Some(match v {
        Value::Int(i) => i.to_string(),
        Value::Float(f) => float(*f),
        Value::Bool(b) => b.to_string(),
        Value::Str(s) => s.clone(),
        Value::Bytes { head, .. } => head.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "),
        Value::Enum { name: Some(n), .. } => n.to_string(),
        Value::Enum { name: None, value } => value.to_string(),
        Value::Null => "null".into(),
        Value::Error(e) => format!("error: {e}"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaitai_rt::tree::Field;

    fn field(name: &'static str, kind: FieldKind, value: Value) -> Field {
        Field { name, kind, value, span: Some((0, 4)), ty: "" }
    }

    #[test]
    fn renders_every_kind() {
        let inner = Value::Struct(Struct {
            type_name: "inner",
            fields: vec![field("x", FieldKind::Seq, Value::Int(-3))],
            span: None,
        });
        let root = Value::Struct(Struct {
            type_name: "root",
            span: None,
            fields: vec![
                field("big", FieldKind::Seq, Value::Int(255)),
                field("f", FieldKind::Param, Value::Float(0.5)),
                field("b", FieldKind::Instance, Value::Bool(true)),
                field("s", FieldKind::Seq, Value::Str("x".repeat(130))),
                field("text", FieldKind::Seq, Value::Bytes { len: 40, head: b"hello world, this is text".to_vec() }),
                field("e", FieldKind::Seq, Value::Enum { name: Some("png"), value: 1 }),
                field("u", FieldKind::Seq, Value::Enum { name: None, value: 9 }),
                field("small", FieldKind::Seq, Value::List(vec![Value::Int(1), Value::Int(2)])),
                field("structs", FieldKind::Processed, Value::List(vec![inner.clone(), Value::More(5)])),
                field("n", FieldKind::Seq, Value::Null),
                Field {
                    name: "many",
                    kind: FieldKind::Seq,
                    value: Value::List((0..18).map(Value::Int).collect()),
                    span: Some((0, 36)),
                    ty: "u2le",
                },
                field("err", FieldKind::Instance, Value::Error("boom".into())),
                field("deep", FieldKind::Seq, Value::Truncated),
                field("ctx", FieldKind::Instance, Value::NeedsContext),
            ],
        });
        let out = tree(&root, &Style { color: false, all: false, offsets: true });
        for part in [
            "root\n",
            "├── big @0x0..0x4: 255 (0xff)",
            "├── f (param) @0x0..0x4: 0.5",
            "├── b (instance) @0x0..0x4: true",
            "… (130 chars)",
            "68 65 6c 6c 6f 20 77 6f 72 6c 64 2c 20 74 68 69 … \"hello world, thi\" (40 bytes)",
            "png (1)",
            "unknown (9)",
            "[1, 2]",
            "structs (parsed) @0x0..0x4: [6 × inner]",
            "│   ├── [0]: inner",
            "│   │   └── x @0x0..0x4: -3",
            "│   └── … 5 more (--all)",
            "error: boom",
            "deep @0x0..0x4: …",
            "└── ctx (instance) @0x0..0x4: (needs values",
        ] {
            assert!(out.contains(part), "{part:?} not in\n{out}");
        }
        let flat = flat(&root, "", &Style { color: false, all: false, offsets: false });
        for part in [
            "big = 255 (0xff)  [@0x0+4]\n",
            "f = 0.5  [@0x0+4]\n",
            "b = true  [@0x0+4 instance]\n",
            "text = 68 65 6c 6c 6f 20 77 6f 72 6c 64 2c 20 74 68 69 … \"hello world, thi\" (40 bytes)  [bytes @0x0+4]\n",
            "e = png (1)  [@0x0+4]\n",
            "small = [1, 2]  [@0x0+4]\n",
            "structs[0].x = -3  [@0x0+4]\n",
            "structs[1..] … 5 more (--all)\n",
            "many[1] = 1  [u2le @0x2+2]\n",
            "many[17] = 17 (0x11)  [u2le @0x22+2]\n",
            "err = error: boom  [@0x0+4 instance]\n",
        ] {
            assert!(
                flat.contains(part),
                "{part:?} not in\n{flat}"
            );
        }
        assert!(!flat.contains("n = null") && !flat.contains('─'));
        assert_eq!(summary(&Value::List(Vec::new()), &Style { color: false, all: false, offsets: false }), "[]");
        assert_eq!(plain(&Value::Bytes { len: 2, head: vec![1, 0xab] }).as_deref(), Some("01 ab"));
        assert_eq!(plain(&Value::Enum { name: Some("rgb"), value: 2 }).as_deref(), Some("rgb"));
        let colored = tree(&root, &Style { color: true, all: true, offsets: false });
        assert!(colored.contains("\x1b[36mbig\x1b[0m") && !colored.contains("@0x"));
        assert!(colored.contains(&"x".repeat(130)));
        assert!(!out.contains("── n ") && colored.contains("null"));
    }
}
