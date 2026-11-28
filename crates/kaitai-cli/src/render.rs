//! Rendering of a `tree::Value`: an indented tree for the terminal, or JSON.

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
    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }
    pub fn header(&self, s: &str) -> String {
        self.paint("1", s)
    }
    fn name(&self, s: &str) -> String {
        self.paint("36", s)
    }
    fn ty(&self, s: &str) -> String {
        self.paint("33", s)
    }
    fn value(&self, s: &str) -> String {
        self.paint("32", s)
    }
    fn dim(&self, s: &str) -> String {
        self.paint("2", s)
    }
    fn error(&self, s: &str) -> String {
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
            let more = if shown.len() < s.len() { style.dim(&format!(" … ({} chars)", s.chars().count())) } else { String::new() };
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
        let text: String = head[..n].iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' }).collect();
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
            .map(|(i, it)| (if matches!(it, Value::More(_)) { String::new() } else { style.dim(&format!("[{i}]")) }, it))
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

/// The tree as JSON.
pub fn json(v: &Value) -> String {
    let mut out = String::new();
    write_json(v, &mut out);
    out
}

fn json_str(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_json(v: &Value, out: &mut String) {
    match v {
        Value::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Value::Float(f) if f.is_finite() => {
            let _ = write!(out, "{f}");
        }
        Value::Float(_) => out.push_str("null"),
        Value::Bool(b) => {
            let _ = write!(out, "{b}");
        }
        Value::Str(s) => json_str(s, out),
        Value::Bytes { len, head } => {
            let hex: String = head.iter().map(|b| format!("{b:02x}")).collect();
            let _ = write!(out, "{{\"bytes\":\"{hex}\",\"len\":{len}}}");
        }
        Value::Enum { name, value } => {
            out.push_str("{\"enum\":");
            match name {
                Some(n) => json_str(n, out),
                None => out.push_str("null"),
            }
            let _ = write!(out, ",\"value\":{value}}}");
        }
        Value::Struct(s) => {
            out.push_str("{\"_type\":");
            json_str(s.type_name, out);
            for f in &s.fields {
                out.push(',');
                json_str(f.name, out);
                out.push(':');
                write_json(&f.value, out);
            }
            out.push('}');
        }
        Value::List(items) => {
            out.push('[');
            for (i, it) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(it, out);
            }
            out.push(']');
        }
        Value::Null | Value::Truncated | Value::NeedsContext | Value::More(_) => out.push_str("null"),
        Value::Error(e) => {
            out.push_str("{\"error\":");
            json_str(e, out);
            out.push('}');
        }
    }
}
