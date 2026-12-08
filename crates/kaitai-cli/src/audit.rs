//! `kaitai audit`: the bytes of files that no field reads, where they are
//! (after the end of the format, inside a struct) and what they hold
//! (padding, text, a file, compressed or encrypted data): data appended to
//! an image, a file smuggled into another, what a format leaves unread.

use std::fmt::Write as _;
use std::ops::Range;

use kaitai_rt::tree::{Struct, Value};

use crate::render::Style;

/// Bytes no field reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub range: Range<usize>,
    /// `after the end of png`, `before png`, `inside chunks[2].body`.
    pub place: String,
    /// `zeros`, `0xff repeated`, `text "..."`, `contains zip at 0x40`,
    /// `high entropy: compressed or encrypted`, `data`.
    pub what: String,
    /// Padding: what formats leave, nothing to look at.
    pub padding: bool,
    /// What hides data: anything after the end of the format, a file inside,
    /// or 64 bytes and more that are not padding.
    pub suspect: bool,
}

/// What an audit says of a file.
pub fn verdict(regions: &[Region]) -> &'static str {
    if regions.iter().any(|r| r.suspect) {
        "hidden data"
    } else if regions.iter().any(|r| !r.padding) {
        "unread bytes"
    } else {
        "clean"
    }
}

/// The regions of `data` that no field of `tree` (a file of `format`) reads.
pub fn regions(tree: &Value, data: &[u8], format: &str) -> Vec<Region> {
    let mut read = Vec::new();
    let mut structs = Vec::new();
    collect(tree, "", None, &mut read, &mut structs);
    read.sort_by_key(|r: &Range<usize>| r.start);
    let root = match tree {
        Value::Struct(s) => s.span,
        _ => None,
    };
    // Innermost first: the struct a region is in.
    structs.sort_by_key(|(r, _): &(Range<usize>, String)| r.len());
    let mut out = Vec::new();
    let mut at = 0;
    let mut unread = Vec::new();
    for r in read {
        if r.start > at {
            unread.push(at..r.start.min(data.len()));
        }
        at = at.max(r.end);
    }
    if at < data.len() {
        unread.push(at..data.len());
    }
    for range in unread.into_iter().filter(|r| !r.is_empty()) {
        // Split at the end of the format: what is after it is apart.
        let pieces = match root {
            Some((_, end)) if range.start < end && end < range.end => vec![range.start..end, end..range.end],
            _ => vec![range],
        };
        for range in pieces {
            let after = root.is_some_and(|(_, end)| range.start >= end);
            let before = root.is_some_and(|(start, _)| range.end <= start);
            let place = if after {
                format!("after the end of {format}")
            } else if before {
                format!("before {format}")
            } else {
                match structs.iter().find(|(r, _)| r.start <= range.start && range.end <= r.end) {
                    Some((_, p)) if !p.is_empty() => format!("inside {p}"),
                    _ => format!("inside {format}"),
                }
            };
            let (what, padding, embedded) = describe(&data[range.clone()], range.start);
            let suspect = !padding && (after || before || embedded || range.len() >= 64);
            out.push(Region { range, place, what, padding, suspect });
        }
    }
    out
}

/// The byte ranges fields read, and the structs with theirs and their path.
fn collect(
    v: &Value,
    path: &str,
    span: Option<(usize, usize)>,
    read: &mut Vec<Range<usize>>,
    structs: &mut Vec<(Range<usize>, String)>,
) {
    let join = |name: &str| if path.is_empty() { name.to_string() } else { format!("{path}.{name}") };
    match v {
        Value::Struct(Struct { fields, span: own, .. }) => {
            if let Some((a, b)) = own.or(span) {
                structs.push((a..b, path.to_string()));
                if fields.iter().all(|f| f.span.is_none()) {
                    // Opaque: read as a whole.
                    read.push(a..b);
                }
            }
            for f in fields {
                collect(&f.value, &join(f.name), f.span, read, structs);
            }
        }
        Value::List(items) => {
            for (i, it) in items.iter().enumerate() {
                let s = match it {
                    Value::Struct(s) => s.span,
                    _ => None,
                };
                collect(it, &format!("{path}[{i}]"), s, read, structs);
            }
            // Elements with no span of their own (numbers): the list's bytes.
            if items.iter().any(|it| !matches!(it, Value::Struct(_) | Value::List(_) | Value::More(_))) {
                if let Some((a, b)) = span {
                    read.push(a..b);
                }
            }
        }
        _ => {
            if let Some((a, b)) = span {
                read.push(a..b);
            }
        }
    }
}

/// What bytes look like: (description, padding, a file inside).
fn describe(b: &[u8], offset: usize) -> (String, bool, bool) {
    if b.iter().all(|&x| x == 0) {
        return ("zeros".into(), true, false);
    }
    if b.len() > 1 && b.iter().all(|&x| x == b[0]) {
        return (format!("{:#04x} repeated", b[0]), true, false);
    }
    let found = kaitai_formats::scan(b).found;
    if !found.is_empty() {
        let list: Vec<String> = found.iter().take(3).map(|e| format!("{} at {:#x}", e.id, offset + e.offset)).collect();
        let more = if found.len() > 3 { format!(" (+{} more)", found.len() - 3) } else { String::new() };
        return (format!("contains {}{more} → kaitai scan", list.join(", ")), false, true);
    }
    let printable = kaitai_formats::text::printable(b);
    if b.len() >= 4 && printable >= 0.9 {
        let text: String =
            b.iter().take(40).map(|&c| if c.is_ascii_graphic() || c == b' ' { c as char } else { '.' }).collect();
        let more = if b.len() > 40 { "…" } else { "" };
        return (format!("text \"{text}{more}\""), false, false);
    }
    if b.len() >= 64 && entropy(b) >= 7.0 {
        return ("high entropy: compressed or encrypted".into(), false, false);
    }
    ("data".into(), false, false)
}

/// Bits per byte, 0 to 8.
fn entropy(b: &[u8]) -> f64 {
    let mut counts = [0usize; 256];
    for &x in b {
        counts[usize::from(x)] += 1;
    }
    let n = b.len() as f64;
    counts.iter().filter(|&&c| c > 0).map(|&c| c as f64 / n).map(|p| -p * p.log2()).sum()
}

/// `FILE  FORMAT · P% read · VERDICT`, then a line per region (padding with
/// `all`).
pub fn text(file: &str, format: &str, len: usize, regions: &[Region], all: bool, style: &Style) -> String {
    let unread: usize = regions.iter().map(|r| r.range.len()).sum();
    let pct = if len == 0 { 100.0 } else { (len - unread) as f64 * 100.0 / len as f64 };
    let pct = if unread > 0 && pct >= 99.95 { "99.9".to_string() } else { format!("{pct:.1}") };
    let v = verdict(regions);
    let verdict = match v {
        "hidden data" => style.error(v),
        "unread bytes" => style.ty(v),
        _ => style.dim(v),
    };
    let mut out = format!(
        "{}  {} · {}% read by fields · {verdict}\n",
        style.name(file),
        style.header(format),
        pct.trim_end_matches(".0")
    );
    let mut hidden = 0;
    for r in regions {
        if r.padding && !all {
            hidden += 1;
            continue;
        }
        let n = r.range.len();
        let line = format!(
            "  {:#x}..{:#x}  {n} byte{}  {}: {}",
            r.range.start,
            r.range.end,
            if n == 1 { "" } else { "s" },
            r.place,
            r.what
        );
        let _ = writeln!(out, "{}", if r.suspect { style.error(&line) } else { line });
    }
    if hidden > 0 {
        let _ = writeln!(out, "{}", style.dim(&format!("  (+{hidden} of padding: -a shows them)")));
    }
    out
}

/// `{"file", "format", "size", "read", "verdict", "regions": [{"start", "end",
/// "place", "what", "padding", "suspect"}]}`.
pub fn json(file: &str, format: &str, len: usize, regions: &[Region]) -> String {
    let s = |t: &str| {
        let mut o = String::new();
        kaitai_rt::tree::json_str(t, &mut o);
        o
    };
    let unread: usize = regions.iter().map(|r| r.range.len()).sum();
    let items: Vec<String> = regions
        .iter()
        .map(|r| {
            format!(
                r#"{{"start":{},"end":{},"place":{},"what":{},"padding":{},"suspect":{}}}"#,
                r.range.start,
                r.range.end,
                s(&r.place),
                s(&r.what),
                r.padding,
                r.suspect
            )
        })
        .collect();
    format!(
        r#"{{"file":{},"format":{},"size":{len},"read":{},"verdict":"{}","regions":[{}]}}"#,
        s(file),
        s(format),
        len - unread,
        verdict(regions),
        items.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaitai_rt::tree::{Field, FieldKind};

    #[test]
    fn finds_what_no_field_reads() {
        // A 12-byte format: magic (0..4), then a body struct (4..12) whose
        // one field reads 4 bytes; then 70 bytes appended.
        let body = Value::Struct(Struct {
            type_name: "body",
            span: Some((4, 12)),
            fields: vec![Field { name: "x", kind: FieldKind::Seq, value: Value::Int(1), span: Some((4, 8)), ty: "" }],
        });
        let tree = Value::Struct(Struct {
            type_name: "f",
            span: Some((0, 12)),
            fields: vec![
                Field { name: "magic", kind: FieldKind::Seq, value: Value::Int(0), span: Some((0, 4)), ty: "" },
                Field { name: "body", kind: FieldKind::Seq, value: body, span: Some((4, 12)), ty: "" },
            ],
        });
        let mut data = vec![1u8; 12];
        data[8..12].fill(0);
        data.extend(b"secret: the key is under the mat, and more text after it to be long enough".iter().take(70));
        let r = regions(&tree, &data, "f");
        assert_eq!(r.len(), 2, "{r:?}");
        assert_eq!((r[0].range.clone(), r[0].place.as_str(), r[0].what.as_str()), (8..12, "inside body", "zeros"));
        assert!(r[0].padding && !r[0].suspect);
        assert_eq!((r[1].range.clone(), r[1].place.as_str()), (12..82, "after the end of f"));
        assert!(r[1].what.starts_with("text \"secret: the key"), "{}", r[1].what);
        assert!(r[1].suspect);
        assert_eq!(verdict(&r), "hidden data");
        assert_eq!(verdict(&r[..1]), "clean");
        assert!(json("a", "f", data.len(), &r).contains(r#""read":8,"verdict":"hidden data""#));
    }
}
