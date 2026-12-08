//! `kaitai doc`: Markdown documentation of a .ksy spec. For each type, the
//! layout of its fields drawn as in RFCs (32 bits a line, bit fields
//! included), then a table of its fields, its instances and its enums.

use std::fmt::Write as _;

use kaitai_ksy::{Attr, TypeSpec, Value};

/// A field's size, as far as the spec tells it without data.
#[derive(Debug, Clone, PartialEq)]
enum Size {
    Bits(u64),
    /// Known only when reading: what it depends on (`len_body`, `to the end`).
    Var(String),
}

/// `4`, `0x10`.
fn literal(e: &str) -> Option<u64> {
    kaitai_rt::edit::integer(e).and_then(|v| u64::try_from(v).ok())
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => String::new(),
        Value::Sequence(items) => format!("[{}]", items.iter().map(text_of).collect::<Vec<_>>().join(", ")),
        Value::Mapping(m) => {
            let kv: Vec<String> = m.iter().map(|(k, v)| format!("{}: {}", text_of(k), text_of(v))).collect();
            format!("{{{}}}", kv.join(", "))
        }
        Value::Tagged(t) => text_of(&t.value),
    }
}

/// The bytes of `contents:`.
fn contents(v: &Value) -> Vec<u8> {
    match v {
        Value::String(s) => s.as_bytes().to_vec(),
        Value::Number(n) => vec![n.as_u64().unwrap_or(0) as u8],
        Value::Sequence(items) => items.iter().flat_map(contents).collect(),
        _ => Vec::new(),
    }
}

/// Types visible from a type: its own, then its parents'.
struct Scope<'a> {
    types: Vec<&'a TypeSpec>,
    endian: Option<String>,
}

impl<'a> Scope<'a> {
    fn find(&self, name: &str) -> Option<&'a TypeSpec> {
        self.types.iter().rev().find_map(|t| t.types.get(name))
    }

    fn enter(&self, t: &'a TypeSpec) -> Scope<'a> {
        let mut types = self.types.clone();
        types.push(t);
        let endian = match t.meta.as_ref().and_then(|m| m.endian.as_ref()) {
            Some(Value::String(e)) => Some(e.clone()),
            Some(_) => Some("(varies)".into()),
            None => self.endian.clone(),
        };
        Scope { types, endian }
    }
}

/// The size of one value of a primitive type, in bits.
fn primitive(ty: &str) -> Option<u64> {
    let base = ty.trim_end_matches("le").trim_end_matches("be");
    match base {
        "u1" | "s1" => Some(8),
        "u2" | "s2" => Some(16),
        "u4" | "s4" | "f4" => Some(32),
        "u8" | "s8" | "f8" => Some(64),
        _ => base.strip_prefix('b').and_then(|n| n.parse().ok()),
    }
}

/// The type as it reads: `u4le`, `str (UTF-8)`, `chunk`, `bytes`.
fn type_label(a: &Attr, scope: &Scope) -> String {
    match &a.ty {
        Some(Value::String(t)) => {
            let byte_int = primitive(t).is_some() && !t.starts_with('b');
            let endian = scope.endian.as_deref().filter(|_| byte_int && !t.ends_with("le") && !t.ends_with("be"));
            match (t.as_str(), endian) {
                ("u1" | "s1", _) => t.clone(),
                (_, Some(e)) if e.len() == 2 => format!("{t}{e}"),
                (_, Some(e)) => format!("{t} {e}"),
                ("str" | "strz", _) => {
                    let enc = a.encoding.clone().unwrap_or_else(|| "?".into());
                    format!("{t} ({enc})")
                }
                _ => t.clone(),
            }
        }
        Some(Value::Mapping(m)) => {
            let on = m.get("switch-on").map(text_of).unwrap_or_default();
            format!("switch on `{on}`")
        }
        _ if a.contents.is_some() => "magic".into(),
        _ => "bytes".into(),
    }
}

/// The size of one element of `a` (before `repeat`).
fn element_size(a: &Attr, scope: &Scope, depth: usize) -> Size {
    if let Some(s) = &a.size {
        return match literal(&s.0) {
            Some(n) => Size::Bits(n * 8),
            None => Size::Var(format!("`{}` bytes", s.0)),
        };
    }
    if a.size_eos {
        return Size::Var("to the end".into());
    }
    if let Some(c) = &a.contents {
        return Size::Bits(contents(c).len() as u64 * 8);
    }
    match &a.ty {
        Some(Value::String(t)) => {
            if let Some(b) = primitive(t) {
                return Size::Bits(b);
            }
            if t == "strz" || a.terminator.is_some() {
                let term = a.terminator.unwrap_or(0);
                return Size::Var(format!("until {term:#04x}"));
            }
            match scope.find(t) {
                Some(sub) if depth < 16 => match type_size(sub, &scope.enter(sub), depth + 1) {
                    Some(bits) => Size::Bits(bits),
                    None => Size::Var(format!("a `{t}`")),
                },
                _ => Size::Var(format!("a `{t}`")),
            }
        }
        Some(Value::Mapping(_)) => Size::Var("depends on the case".into()),
        _ => Size::Var("?".into()),
    }
}

/// A field's whole size: its element's times a literal count; a field
/// that may be absent has none.
fn size(a: &Attr, scope: &Scope, depth: usize) -> Size {
    match &a.if_ {
        Some(cond) => Size::Var(format!("if `{}`", cond.0)),
        None => present_size(a, scope, depth),
    }
}

/// A field's size when it is there.
fn present_size(a: &Attr, scope: &Scope, depth: usize) -> Size {
    let one = element_size(a, scope, depth);
    match a.repeat.as_deref() {
        None => one,
        Some("expr") => match (one, a.repeat_expr.as_ref().and_then(|e| literal(&e.0))) {
            (Size::Bits(b), Some(n)) => Size::Bits(b * n),
            _ => Size::Var(format!("× `{}`", a.repeat_expr.as_ref().map_or("?", |e| e.0.as_str()))),
        },
        Some("eos") => Size::Var("repeated to the end".into()),
        Some(_) => Size::Var("repeated until a condition".into()),
    }
}

/// The size of a type, if all its fields have one.
fn type_size(t: &TypeSpec, scope: &Scope, depth: usize) -> Option<u64> {
    t.seq.iter().map(|a| if let Size::Bits(b) = size(a, scope, depth) { Some(b) } else { None }).sum()
}

/// One line of the diagram: who owns each of its bits.
#[derive(Debug, Clone)]
enum Row {
    /// Fields side by side: (field, its name here or "", bits).
    Cells(Vec<(usize, String, u32)>),
    /// A field of variable size, or the rest of a large one: `/ name /`.
    Slash(usize, String),
}

impl Row {
    fn width(&self) -> u32 {
        match self {
            Row::Cells(c) => c.iter().map(|c| c.2).sum(),
            Row::Slash(..) => 32,
        }
    }

    fn owner(&self, bit: u32) -> Option<usize> {
        match self {
            Row::Slash(f, _) => Some(*f),
            Row::Cells(cells) => {
                let mut at = 0;
                for (f, _, n) in cells {
                    if bit < at + n {
                        return Some(*f);
                    }
                    at += n;
                }
                None
            }
        }
    }
}

fn layout(fields: &[(String, Size)]) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut cur: Vec<(usize, String, u32)> = Vec::new();
    let mut pos = 0u32;
    for (i, (name, size)) in fields.iter().enumerate() {
        match size {
            Size::Bits(0) => {}
            Size::Bits(n) => {
                let mut left = *n;
                let mut first = true;
                while left > 0 {
                    if pos == 0 && left >= 3 * 32 {
                        // A large field: one line, then `/ /` for the rest.
                        let label = if first { name.clone() } else { String::new() };
                        rows.push(Row::Cells(vec![(i, label, 32)]));
                        rows.push(Row::Slash(i, String::new()));
                        left -= 32 * (left / 32);
                        first = false;
                        continue;
                    }
                    let take = (32 - pos).min(left as u32);
                    cur.push((i, if first { name.clone() } else { String::new() }, take));
                    first = false;
                    left -= u64::from(take);
                    pos += take;
                    if pos == 32 {
                        rows.push(Row::Cells(std::mem::take(&mut cur)));
                        pos = 0;
                    }
                }
            }
            Size::Var(why) => {
                if !cur.is_empty() {
                    rows.push(Row::Cells(std::mem::take(&mut cur)));
                    pos = 0;
                }
                rows.push(Row::Slash(i, format!("{name} ({why})")));
            }
        }
    }
    if !cur.is_empty() {
        rows.push(Row::Cells(cur));
    }
    rows
}

fn fit(s: &str, width: usize) -> String {
    let n = s.chars().count();
    if n <= width {
        let pad = width - n;
        format!("{}{s}{}", " ".repeat(pad / 2), " ".repeat(pad - pad / 2))
    } else if width == 0 {
        String::new()
    } else {
        let mut t: String = s.chars().take(width.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

/// The line between two rows (or an edge).
fn separator(above: Option<&Row>, below: Option<&Row>) -> String {
    let w = above.map_or(0, Row::width).max(below.map_or(0, Row::width));
    let own = |r: Option<&Row>, b: u32| r.and_then(|r| r.owner(b));
    let mut out = String::new();
    for k in 0..=w {
        // The boundary before bit k.
        let edge = k == 0 || k == w;
        let split = |r: Option<&Row>| k > 0 && k < w && own(r, k - 1) != own(r, k);
        let dash = |b: u32| b < w && (own(above, b).is_none() || own(above, b) != own(below, b));
        let plus = edge || split(above) || split(below) || (k > 0 && dash(k - 1)) || dash(k);
        out.push(if plus { '+' } else { ' ' });
        if k < w {
            out.push(if dash(k) { '-' } else { ' ' });
        }
    }
    out
}

/// The diagram of fields, RFC style.
fn diagram(fields: &[(String, Size)]) -> String {
    let rows = layout(fields);
    if rows.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        " 0                   1                   2                   3\n 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1\n",
    );
    // Names that do not fit a narrow cell: a letter, told under the diagram.
    let mut legend: Vec<(char, &str)> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let _ = writeln!(out, "{}", separator(i.checked_sub(1).map(|p| &rows[p]), Some(row)));
        match row {
            Row::Cells(cells) => {
                out.push('|');
                for (_, label, n) in cells {
                    let width = (2 * n - 1) as usize;
                    // Cut short, a name is still read if most of it is left.
                    let len = label.chars().count();
                    if len > width && (width.saturating_sub(1)) * 10 < len * 7 {
                        let key = (b'a' + (legend.len() % 26) as u8) as char;
                        legend.push((key, label));
                        out.push_str(&fit(&key.to_string(), width));
                    } else {
                        out.push_str(&fit(label, width));
                    }
                    out.push('|');
                }
                out.push('\n');
            }
            Row::Slash(_, label) => {
                let _ = writeln!(out, "/{}/", fit(label, 63));
            }
        }
    }
    let _ = writeln!(out, "{}", separator(rows.last(), None));
    if !legend.is_empty() {
        let items: Vec<String> = legend.iter().map(|(k, l)| format!("{k}: {l}")).collect();
        let _ = writeln!(out, "{}", items.join("  "));
    }
    out
}

/// Markdown table cell: one line, `|` escaped.
fn cell(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "\\|")
}

fn first_line(doc: &Option<String>) -> String {
    doc.as_deref().map(|d| d.trim().split("\n\n").next().unwrap_or("").to_string()).unwrap_or_default()
}

fn notes(a: &Attr) -> String {
    let mut n = Vec::new();
    if let Some(c) = &a.contents {
        let hex: Vec<String> = contents(c).iter().map(|b| format!("{b:02x}")).collect();
        n.push(format!("= `{}`", hex.join(" ")));
    }
    if let Some(e) = &a.enum_ {
        n.push(format!("enum [`{e}`](#enum-{})", e.replace("::", "-")));
    }
    match a.repeat.as_deref() {
        Some("expr") => n.push(format!("× `{}`", a.repeat_expr.as_ref().map_or("?", |e| e.0.as_str()))),
        Some("eos") => n.push("repeated to the end".into()),
        Some("until") => n.push(format!("until `{}`", a.repeat_until.as_ref().map_or("?", |e| e.0.as_str()))),
        _ => {}
    }
    if let Some(c) = &a.if_ {
        n.push(format!("if `{}`", c.0));
    }
    if let Some(p) = &a.process {
        n.push(format!("process `{p}`"));
    }
    if let Some(v) = &a.valid {
        n.push(format!("valid: `{}`", text_of(v)));
    }
    let doc = first_line(&a.doc);
    if !doc.is_empty() {
        n.push(doc);
    }
    cell(&n.join("; "))
}

fn size_text(s: &Size) -> String {
    match s {
        Size::Bits(b) if b % 8 == 0 => (b / 8).to_string(),
        Size::Bits(b) => format!("{b} bits"),
        Size::Var(why) => why.clone(),
    }
}

fn section(out: &mut String, name: &str, t: &TypeSpec, scope: &Scope, level: usize) {
    let h = "#".repeat(level.min(6));
    let _ = writeln!(out, "{h} `{name}`\n");
    let doc = t.doc.as_deref().unwrap_or("").trim();
    if !doc.is_empty() {
        let _ = writeln!(out, "{doc}\n");
    }
    let fields: Vec<(String, Size)> =
        t.seq.iter().map(|a| (a.id.clone().unwrap_or_else(|| "_".into()), size(a, scope, 0))).collect();
    if !fields.is_empty() {
        let total = type_size(t, scope, 0);
        let _ = writeln!(out, "```\n{}```\n", diagram(&fields));
        if let Some(b) = total {
            let _ = writeln!(
                out,
                "{} bytes{}.\n",
                b / 8,
                if b % 8 != 0 { format!(" and {} bits", b % 8) } else { String::new() }
            );
        }
        let _ = writeln!(out, "| Offset | Size | Field | Type | Notes |\n|---|---|---|---|---|");
        let mut at = Some(0u64);
        for (a, (id, s)) in t.seq.iter().zip(&fields) {
            let off = match at {
                Some(b) if b % 8 == 0 => format!("{:#x}", b / 8),
                Some(b) => format!("{:#x}.{}", b / 8, b % 8),
                None => "…".into(),
            };
            let _ = writeln!(
                out,
                "| {off} | {} | `{id}` | {} | {} |",
                cell(&size_text(&present_size(a, scope, 0))),
                cell(&type_label(a, scope)),
                notes(a)
            );
            at = match (at, s) {
                (Some(x), Size::Bits(b)) => Some(x + b),
                _ => None,
            };
        }
        out.push('\n');
    }
    if !t.instances.is_empty() {
        let _ = writeln!(out, "Instances (values read elsewhere, or computed):\n");
        let _ = writeln!(out, "| Name | Where | Type | Notes |\n|---|---|---|---|");
        for (id, a) in &t.instances {
            let at = match (&a.pos, &a.value) {
                (_, Some(v)) => format!("= `{}`", v.0),
                (Some(p), _) => format!("at `{}`", p.0),
                _ => String::new(),
            };
            let ty = if a.value.is_some() { String::new() } else { type_label(a, scope) };
            let _ = writeln!(out, "| `{id}` | {} | {} | {} |", cell(&at), cell(&ty), notes(a));
        }
        out.push('\n');
    }
    for (en, values) in &t.enums {
        let _ = writeln!(out, "<a id=\"enum-{en}\"></a>Enum `{en}`:\n\n| Value | Name | Notes |\n|---|---|---|");
        for (k, v) in values {
            let key = match k.as_i64() {
                Some(i) if i >= 10 => format!("{i} ({i:#x})"),
                _ => text_of(k),
            };
            let (id, doc) = match v {
                Value::Mapping(m) => {
                    (m.get("id").map(text_of).unwrap_or_default(), m.get("doc").map(text_of).unwrap_or_default())
                }
                other => (text_of(other), String::new()),
            };
            let _ = writeln!(out, "| {} | `{id}` | {} |", cell(&key), cell(&doc));
        }
        out.push('\n');
    }
    for (sub_name, sub) in &t.types {
        section(out, &format!("{name}::{sub_name}"), sub, &scope.enter(sub), level + 1);
    }
}

/// The documentation of a spec, in Markdown.
pub fn markdown(spec: &TypeSpec) -> String {
    let meta = spec.meta.as_ref();
    let id = meta.and_then(|m| m.id.clone()).unwrap_or_else(|| "spec".into());
    let mut out = String::new();
    let title = meta.and_then(|m| m.title.clone());
    let _ = writeln!(out, "# {}\n", title.map_or(format!("`{id}`"), |t| format!("{t} (`{id}`)")));
    let mut facts = Vec::new();
    if let Some(Value::String(e)) = meta.and_then(|m| m.endian.as_ref()) {
        facts.push(format!("{} endian", if e == "le" { "little" } else { "big" }));
    }
    if let Some(e) = meta.and_then(|m| m.encoding.as_ref()) {
        facts.push(format!("texts in {e}"));
    }
    if let Some(x) = meta.and_then(|m| m.extra.get("file-extension")) {
        facts.push(format!("files: {}", text_of(x)));
    }
    if let Some(imports) = meta.map(|m| &m.imports).filter(|i| !i.is_empty()) {
        facts.push(format!("imports {}", imports.join(", ")));
    }
    if !facts.is_empty() {
        let _ = writeln!(out, "{}.\n", facts.join(" · "));
    }
    let root = Scope { types: Vec::new(), endian: None }.enter(spec);
    section(&mut out, &id, spec, &root, 2);
    out.trim_end().to_string() + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_a_spec() {
        let spec = kaitai_ksy::parse(
            r#"
meta: {id: demo, title: Demo, endian: be}
doc: A demo format.
seq:
  - id: magic
    contents: "DM"
  - id: version
    type: u1
  - id: flags
    type: b4
  - id: kind
    type: b4
    enum: kind
  - id: len_body
    type: u4
  - id: body
    size: len_body
  - id: crc
    type: u4
enums:
  kind:
    1: text
    2: {id: image, doc: pixels}
types:
  point:
    seq:
      - {id: x, type: s2}
      - {id: y, type: s2}
"#,
        )
        .unwrap();
        let md = markdown(&spec);
        let diagram = "\
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|             magic             |    version    | flags | kind  |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                           len_body                            |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
/                    body (`len_body` bytes)                    /
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                              crc                              |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
";
        assert!(md.contains(diagram), "{md}");
        assert!(md.starts_with("# Demo (`demo`)\n\nbig endian.\n\n## `demo`\n\nA demo format.\n"), "{md}");
        assert!(md.contains("| 0x3.4 | 4 bits | `kind` | b4 | enum [`kind`](#enum-kind) |"), "{md}");
        assert!(md.contains("| 0x4 | 4 | `len_body` | u4be |"), "{md}");
        assert!(md.contains("| … | 4 | `crc` | u4be |"), "{md}");
        assert!(md.contains("| 2 | `image` | pixels |"), "{md}");
        assert!(md.contains("### `demo::point`\n"), "{md}");
        assert!(md.contains("|               x               |               y               |"), "{md}");
        assert!(md.contains("4 bytes.\n"), "{md}");
    }
}
