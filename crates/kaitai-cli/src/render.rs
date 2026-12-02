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

fn is_scalar(v: &Value) -> bool {
    !matches!(v, Value::Struct(_) | Value::List(_))
}

/// One line describing a value (scalars in full, containers by kind).
fn summary(v: &Value, style: &Style) -> String {
    match v {
        Value::Int(i) if (-9..=9).contains(i) => style.value(&i.to_string()),
        Value::Int(i) if *i >= 0 => format!("{} {}", style.value(&i.to_string()), style.dim(&format!("(0x{i:x})"))),
        Value::Int(i) => style.value(&i.to_string()),
        Value::Float(f) => style.value(&f.to_string()),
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
        let colored = tree(&root, &Style { color: true, all: true, offsets: false });
        assert!(colored.contains("\x1b[36mbig\x1b[0m") && !colored.contains("@0x"));
        assert!(colored.contains(&"x".repeat(130)));
        assert!(!out.contains("── n ") && colored.contains("null"));
    }
}
