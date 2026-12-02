//! `kaitai hex`: the bytes of a file, each one colored and named by the field
//! that reads it, and the bytes no field describes.

use std::fmt::Write as _;
use std::ops::Range;

use kaitai_rt::tree::{Struct, Value};

use crate::render::Style;

const PER_LINE: usize = 16;
/// Bytes no field describes are what one studies: shown, unless there are
/// more than this in a row.
const SHOWN_GAP: usize = 4096;
/// Colors given to fields in turn (red is for errors, dim for the rest).
const COLORS: [&str; 5] = ["36", "33", "35", "32", "34"];
/// Characters of field names shown after a line, at most.
const MAX_NAMES: usize = 64;

/// A field read from the data: its bytes and where it is in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    pub start: usize,
    pub end: usize,
    /// `ihdr.width`, `chunks[2].body`.
    pub path: String,
}

/// The fields with bytes of their own, by offset, without overlaps (the
/// first one read keeps its bytes). The bytes of a struct that none of its
/// fields describes (padding, an opaque body, data read again by
/// instances) are its own, given to the smallest struct around them.
pub fn leaves(tree: &Value, len: usize) -> Vec<Leaf> {
    let (mut fields, mut structs) = (Vec::new(), Vec::new());
    collect(tree, "", &mut fields, &mut structs);
    fields.sort_by_key(|l| l.start);
    let mut out: Vec<Leaf> = Vec::with_capacity(fields.len());
    let mut covered = std::collections::BTreeMap::new();
    let mut end = 0;
    let mut last = None;
    for mut l in fields {
        // Fields of the same bytes (the bits of one byte): one, named after all.
        if last == Some((l.start, l.end)) {
            if let Some(prev) = out.last_mut() {
                prev.path = merge(&prev.path, &l.path);
                continue;
            }
        }
        last = Some((l.start, l.end));
        l.start = l.start.max(end);
        l.end = l.end.min(len);
        if l.start < l.end {
            end = l.end;
            covered.insert(l.start, l.end);
            out.push(l);
        } else {
            last = None;
        }
    }
    // Innermost first.
    structs.sort_by_key(|l| l.end - l.start);
    for l in structs {
        for piece in uncovered(&covered, l.start..l.end.min(len)) {
            covered.insert(piece.start, piece.end);
            out.push(Leaf { start: piece.start, end: piece.end, path: l.path.clone() });
        }
    }
    out.sort_by_key(|l| l.start);
    out
}

/// Every field with bytes of its own, as read (overlaps kept, by tree
/// order): what `kaitai find` names a place with.
pub fn fields(tree: &Value) -> Vec<Leaf> {
    let (mut fields, mut structs) = (Vec::new(), Vec::new());
    collect(tree, "", &mut fields, &mut structs);
    fields
}

/// `flags.a` and `flags.b`: `flags.{a,b}`; then `flags.{a,b,c}`.
fn merge(acc: &str, new: &str) -> String {
    fn split(p: &str) -> (&str, &str) {
        p.rfind('.').map_or(("", p), |i| (&p[..i], &p[i + 1..]))
    }
    let (parent, name) = split(new);
    let dot = if parent.is_empty() { "" } else { "." };
    if let Some(inner) = acc.strip_suffix('}').and_then(|a| a.strip_prefix(&format!("{parent}{dot}{{"))) {
        return format!("{parent}{dot}{{{inner},{name}}}");
    }
    match split(acc) {
        (p, first) if p == parent => format!("{parent}{dot}{{{first},{name}}}"),
        _ => format!("{acc} {new}"),
    }
}

/// The parts of `r` outside the disjoint ranges of `covered` (start -> end).
fn uncovered(covered: &std::collections::BTreeMap<usize, usize>, r: Range<usize>) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = r.start;
    // The range starting before `r` may overlap it.
    let before = covered.range(..r.start).next_back().map(|(&s, &e)| (s, e));
    for (s, e) in before.into_iter().chain(covered.range(r.start..r.end).map(|(&s, &e)| (s, e))) {
        if s > at {
            out.push(at..s.min(r.end));
        }
        at = at.max(e);
        if at >= r.end {
            break;
        }
    }
    if at < r.end {
        out.push(at..r.end);
    }
    out
}

fn collect(v: &Value, path: &str, fields: &mut Vec<Leaf>, structs: &mut Vec<Leaf>) {
    let Value::Struct(s) = v else { return };
    for f in &s.fields {
        let p = if path.is_empty() { f.name.to_string() } else { format!("{path}.{}", f.name) };
        let span = f.span.or(match &f.value {
            Value::Struct(s) => s.span,
            _ => None,
        });
        match &f.value {
            Value::Struct(_) => {
                let before = fields.len();
                collect(&f.value, &p, fields, structs);
                if let Some((start, end)) = span.filter(|(s, e)| e > s) {
                    // Without fields of its own, it is one block, read where
                    // it is; else it only fills the gaps of its fields.
                    let to = if fields.len() == before { &mut *fields } else { &mut *structs };
                    to.push(Leaf { start, end, path: p });
                }
            }
            Value::List(items) if items.iter().any(|i| matches!(i, Value::Struct(_))) => {
                for (i, it) in items.iter().enumerate() {
                    let ip = format!("{p}[{i}]");
                    collect(it, &ip, fields, structs);
                    if let Value::Struct(Struct { span: Some((start, end)), .. }) = it {
                        if end > start {
                            structs.push(Leaf { start: *start, end: *end, path: ip });
                        }
                    }
                }
            }
            _ => {
                if let Some((start, end)) = span.filter(|(s, e)| e > s) {
                    fields.push(Leaf { start, end, path: p });
                }
            }
        }
    }
}

/// Byte ranges no field describes.
pub fn gaps(leaves: &[Leaf], len: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    for l in leaves {
        if l.start > at {
            out.push(at..l.start);
        }
        at = at.max(l.end);
    }
    if at < len {
        out.push(at..len);
    }
    out
}

pub struct Options {
    pub range: Range<usize>,
    /// Every line, even inside a long field.
    pub all: bool,
}

/// The field reading byte `at`, if any.
fn owner(leaves: &[Leaf], at: usize) -> Option<usize> {
    let i = leaves.partition_point(|l| l.end <= at);
    (i < leaves.len() && leaves[i].start <= at).then_some(i)
}

/// When the line at `line` is inside one field (or one gap) that goes on
/// after it: the start of the last line of that run, and what it is.
fn run(leaves: &[Leaf], line: usize, limit: usize) -> Option<(usize, String)> {
    let last = |end: usize| (end.min(limit).saturating_sub(PER_LINE) / PER_LINE) * PER_LINE;
    match owner(leaves, line) {
        Some(i) if leaves[i].start < line && leaves[i].end >= line + PER_LINE => {
            Some((last(leaves[i].end), format!("of {}", leaves[i].path)))
        }
        Some(_) => None,
        None => {
            let next = leaves.partition_point(|l| l.start < line);
            let end = leaves.get(next).map_or(usize::MAX, |l| l.start);
            let before = line == 0 || owner(leaves, line - 1).is_none();
            let long = end.min(limit).saturating_sub(line) > SHOWN_GAP;
            (before && long).then(|| (last(end), "not described".to_string()))
        }
    }
}

/// The dump of `data[opts.range]`.
pub fn dump(data: &[u8], leaves: &[Leaf], opts: &Options, style: &Style) -> String {
    let mut out = String::new();
    let range = opts.range.start.min(data.len())..opts.range.end.min(data.len());
    let digits = format!("{:x}", data.len().max(1)).len().max(8);
    let mut line = range.start - range.start % PER_LINE;
    while line < range.end {
        let _ = writeln!(out, "{}", render_line(data, leaves, line, &range, digits, opts.all, style));
        // A long field is shown by its first and last lines.
        if let Some((last, what)) = run(leaves, line, range.end).filter(|_| !opts.all) {
            if last >= line + 3 * PER_LINE {
                let n = last - line - PER_LINE;
                let _ = writeln!(out, "{}", style.dim(&format!("{:digits$}  … {n} more bytes {what}", "")));
                line = last;
                continue;
            }
        }
        line += PER_LINE;
    }
    out
}

fn render_line(
    data: &[u8],
    leaves: &[Leaf],
    line: usize,
    range: &Range<usize>,
    digits: usize,
    all: bool,
    style: &Style,
) -> String {
    let mut hex = String::new();
    let mut text = String::new();
    let mut names = Vec::new();
    // Offsets, not just bytes: they find the field and the range.
    #[allow(clippy::needless_range_loop)]
    for at in line..line + PER_LINE {
        if at == line + PER_LINE / 2 {
            hex.push(' ');
        }
        if !range.contains(&at) {
            hex.push_str("   ");
            text.push(' ');
            continue;
        }
        let b = data[at];
        let c = if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' };
        match owner(leaves, at) {
            Some(i) => {
                let color = COLORS[i % COLORS.len()];
                hex.push_str(&style.paint(color, &format!("{b:02x}")));
                text.push_str(&style.paint(color, &c.to_string()));
                if leaves[i].start == at {
                    names.push(i);
                }
            }
            None => {
                hex.push_str(&style.dim(&format!("{b:02x}")));
                text.push_str(&style.dim(&c.to_string()));
            }
        }
        hex.push(' ');
    }
    let names = if names.is_empty() {
        // A line inside a field that started above says which.
        match owner(leaves, line.max(range.start)) {
            Some(i) => style.dim(&format!("… {}", leaves[i].path)),
            None => String::new(),
        }
    } else {
        label(leaves, &names, all, style)
    };
    let s = format!("{}  {hex} {text}  {names}", style.dim(&format!("{line:0digits$x}")));
    s.trim_end().to_string()
}

/// The names of fields starting on a line: `ihdr.width .height` (a leading
/// dot: same parent as the one before), cut at [`MAX_NAMES`] characters.
fn label(leaves: &[Leaf], names: &[usize], all: bool, style: &Style) -> String {
    let parent = |p: &str| p.rfind('.').map(|i| p[..i].to_string());
    let mut out = Vec::new();
    let mut width = 0;
    let mut prev: Option<Option<String>> = None;
    for (n, &i) in names.iter().enumerate() {
        let path = &leaves[i].path;
        let p = parent(path);
        let shown = match (&prev, &p) {
            (Some(Some(a)), Some(b)) if a == b => path[b.len()..].to_string(),
            _ => path.clone(),
        };
        if width + shown.len() > MAX_NAMES && n > 0 && !all {
            out.push(style.dim(&format!("+{} more (-a)", names.len() - n)));
            break;
        }
        width += shown.len() + 1;
        out.push(style.paint(COLORS[i % COLORS.len()], &shown));
        prev = Some(p);
    }
    out.join(" ")
}

/// `100% described`, `84.9% described`.
pub fn described(leaves: &[Leaf], len: usize) -> String {
    let missing: usize = gaps(leaves, len).iter().map(|g| g.len()).sum();
    format!("{}% described", percent(len - missing, len))
}

/// `84.9`, `100`; never 100 when something is missing.
fn percent(part: usize, total: usize) -> String {
    let pct = if total == 0 { 100.0 } else { part as f64 * 100.0 / total as f64 };
    let pct = if part < total && pct >= 99.95 { "99.9".to_string() } else { format!("{pct:.1}") };
    pct.trim_end_matches(".0").to_string()
}

/// `1206 of 1206 bytes described (100%)`, and the largest gaps.
pub fn summary(leaves: &[Leaf], len: usize, style: &Style) -> String {
    let gaps = gaps(leaves, len);
    let missing: usize = gaps.iter().map(|g| g.len()).sum();
    let described = len - missing;
    let pct = percent(described, len);
    let mut out = format!("{described} of {len} bytes described by the spec ({pct}%)");
    if !gaps.is_empty() {
        let mut largest = gaps.clone();
        largest.sort_by_key(|g| std::cmp::Reverse(g.len()));
        let shown: Vec<String> = largest
            .iter()
            .take(5)
            .map(|g| format!("{:#x}..{:#x} ({} byte{})", g.start, g.end, g.len(), if g.len() == 1 { "" } else { "s" }))
            .collect();
        let more = if gaps.len() > 5 { format!(", and {} more", gaps.len() - 5) } else { String::new() };
        let _ = write!(out, "\nnot described: {}{more}", shown.join(", "));
    }
    style.dim(&out)
}

/// `{"size", "described", "fields": [{"start", "end", "path"}], "gaps": [[start, end]]}`.
pub fn json(leaves: &[Leaf], len: usize) -> String {
    let fields: Vec<String> = leaves
        .iter()
        .map(|l| {
            let mut path = String::new();
            kaitai_rt::tree::json_str(&l.path, &mut path);
            format!(r#"{{"start":{},"end":{},"path":{path}}}"#, l.start, l.end)
        })
        .collect();
    let gaps = gaps(leaves, len);
    let described = len - gaps.iter().map(|g| g.len()).sum::<usize>();
    let gaps: Vec<String> = gaps.iter().map(|g| format!("[{},{}]", g.start, g.end)).collect();
    format!(r#"{{"size":{len},"described":{described},"fields":[{}],"gaps":[{}]}}"#, fields.join(","), gaps.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaitai_rt::tree::{Field, FieldKind};

    type Fields = Vec<(&'static str, Value, Option<(usize, usize)>)>;

    fn st(fields: Fields) -> Value {
        Value::Struct(Struct {
            type_name: "t",
            span: None,
            fields: fields
                .into_iter()
                .map(|(name, value, span)| Field { name, kind: FieldKind::Seq, value, span, ty: "" })
                .collect(),
        })
    }

    fn tree() -> Value {
        let item = |a, b| st(vec![("x", Value::Int(0), Some((a, b)))]);
        st(vec![
            ("magic", Value::Int(0), Some((0, 4))),
            ("hdr", st(vec![("w", Value::Int(0), Some((4, 8)))]), Some((4, 8))),
            ("items", Value::List(vec![item(8, 10), item(12, 14)]), Some((8, 14))),
            ("body", Value::Bytes { len: 50, head: vec![] }, Some((14, 60))),
            ("opaque", st(vec![]), Some((60, 64))),
            // Read again by an instance: the first keeps its bytes.
            ("again", Value::Int(0), Some((60, 70))),
            ("empty", Value::Null, None),
        ])
    }

    #[test]
    fn fields_and_gaps() {
        let l = leaves(&tree(), 80);
        let got: Vec<(usize, usize, &str)> = l.iter().map(|l| (l.start, l.end, l.path.as_str())).collect();
        assert_eq!(
            got,
            [
                (0, 4, "magic"),
                (4, 8, "hdr.w"),
                (8, 10, "items[0].x"),
                (12, 14, "items[1].x"),
                (14, 60, "body"),
                (60, 64, "opaque"),
                (64, 70, "again")
            ]
        );
        assert_eq!(gaps(&l, 80), [10..12, 70..80]);
        let plain = Style { color: false, all: false, offsets: false };
        assert_eq!(
            summary(&l, 80, &plain),
            "68 of 80 bytes described by the spec (85%)\nnot described: 0x46..0x50 (10 bytes), 0xa..0xc (2 bytes)"
        );
        assert!(json(&l, 80).starts_with(r#"{"size":80,"described":68,"fields":[{"start":0,"end":4,"path":"magic"}"#));
    }

    #[test]
    fn bits_of_one_byte() {
        let bits = |n| (n, Value::Bool(true), Some((1, 2)));
        let flags = st(vec![bits("a"), bits("b"), bits("c")]);
        let tree = st(vec![("magic", Value::Int(0), Some((0, 1))), ("flags", flags, Some((1, 2)))]);
        let got: Vec<String> = leaves(&tree, 2).into_iter().map(|l| l.path).collect();
        assert_eq!(got, ["magic", "flags.{a,b,c}"]);
        assert_eq!(merge("x", "y"), "{x,y}");
        assert_eq!(merge("a.x", "b.y"), "a.x b.y");
    }

    #[test]
    fn structs_fill_their_gaps() {
        // A struct of 10 bytes, one field of 2: the struct has the rest;
        // inside it, a smaller struct claims its own bytes first.
        let inner = Value::Struct(Struct {
            type_name: "i",
            span: Some((6, 8)),
            fields: vec![Field { name: "y", kind: FieldKind::Instance, value: Value::Int(0), span: None, ty: "" }],
        });
        let outer = st(vec![("x", Value::Int(0), Some((2, 4))), ("inner", inner, None)]);
        let tree = st(vec![("outer", outer, Some((0, 10)))]);
        let got: Vec<(usize, usize, String)> =
            leaves(&tree, 10).into_iter().map(|l| (l.start, l.end, l.path)).collect();
        assert_eq!(
            got,
            [
                (0, 2, "outer".into()),
                (2, 4, "outer.x".into()),
                (4, 6, "outer".into()),
                (6, 8, "outer.inner".into()),
                (8, 10, "outer".into())
            ]
        );
        let covered = [(2, 4), (6, 8)].into_iter().collect();
        assert_eq!(uncovered(&covered, 0..10), [0..2, 4..6, 8..10]);
        assert_eq!(uncovered(&covered, 3..7), [Range { start: 4, end: 6 }]);
        assert_eq!(uncovered(&covered, 2..4), []);
    }

    #[test]
    fn dumps() {
        let data: Vec<u8> = (0..80u8).map(|b| b'A' + b % 26).collect();
        let l = leaves(&tree(), 80);
        let plain = Style { color: false, all: false, offsets: false };
        let out = dump(&data, &l, &Options { range: 0..80, all: false }, &plain);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(
            lines[0],
            "00000000  41 42 43 44 45 46 47 48  49 4a 4b 4c 4d 4e 4f 50  ABCDEFGHIJKLMNOP  magic hdr.w items[0].x items[1].x body"
        );
        // Same parent: its name once; too many: cut.
        let many: Vec<Leaf> =
            (0..12).map(|i| Leaf { start: i, end: i + 1, path: format!("header.field_{i}") }).collect();
        let plain = Style { color: false, all: false, offsets: false };
        assert_eq!(
            label(&many, &(0..12).collect::<Vec<_>>(), false, &plain),
            "header.field_0 .field_1 .field_2 .field_3 .field_4 .field_5 +6 more (-a)"
        );
        // Lines 0x20 and 0x30 are inside `body`: the first is shown.
        assert_eq!(lines[1], "00000010  51 52 53 54 55 56 57 58  59 5a 41 42 43 44 45 46  QRSTUVWXYZABCDEF  … body");
        // A run of three lines is not worth a summary line.
        assert!(lines[2].starts_with("00000020") && lines[3].starts_with("00000030"), "{out}");
        assert!(lines[4].starts_with("00000040") && lines[4].ends_with("again"), "{out}");
        // A range.
        let out = dump(&data, &l, &Options { range: 0x12..0x16, all: false }, &plain);
        assert_eq!(out, "00000010        53 54 55 56                                   STUV            … body\n");
        // Colors: one per field, dim for the gaps.
        let color = Style { color: true, all: false, offsets: false };
        let out = dump(&data, &l, &Options { range: 0..16, all: false }, &color);
        assert!(out.contains("\x1b[36m41\x1b[0m") && out.contains("\x1b[2m4b\x1b[0m"), "{out}");
    }

    #[test]
    fn squeezes_long_fields() {
        let data = vec![0u8; 0x100];
        let tree = st(vec![
            ("a", Value::Int(0), Some((0, 2))),
            ("big", Value::Bytes { len: 0, head: vec![] }, Some((2, 0x100))),
        ]);
        let l = leaves(&tree, 0x100);
        let plain = Style { color: false, all: false, offsets: false };
        let out = dump(&data, &l, &Options { range: 0..0x100, all: false }, &plain);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 4, "{out}");
        assert!(lines[1].starts_with("00000010") && lines[1].ends_with("… big"));
        assert_eq!(lines[2].trim(), "… 208 more bytes of big");
        // Bytes not described are shown, unless there are many.
        let tree = st(vec![("a", Value::Int(0), Some((0, 2)))]);
        let out = dump(&data, &leaves(&tree, 0x100), &Options { range: 0..0x100, all: false }, &plain);
        assert_eq!(out.lines().count(), 16);
        let big = vec![0u8; 0x2000];
        let out = dump(&big, &leaves(&tree, 0x2000), &Options { range: 0..0x2000, all: false }, &plain);
        assert_eq!(out.lines().nth(2).unwrap().trim(), "… 8144 more bytes not described");
        assert!(lines[3].starts_with("000000f0"));
        let all = dump(&data, &l, &Options { range: 0..0x100, all: true }, &plain);
        assert_eq!(all.lines().count(), 16);
    }
}
