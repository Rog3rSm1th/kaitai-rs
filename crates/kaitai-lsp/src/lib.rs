//! Help for writing `.ksy` specs, shared by the language server and the Web
//! IDE: documentation under the cursor, completion, where a message is about,
//! where things are declared.

mod docs;
mod outline;

pub use docs::describe;
pub use outline::{outline, Outline, Symbol, SymbolKind};

/// A suggestion of [`complete`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    pub detail: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Key,
    Type,
    Value,
}

/// Suggestions for the word being typed, from column `start` (in characters).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Completion {
    pub start: usize,
    pub items: Vec<Item>,
}

/// Documentation (Markdown) of the word at a position.
pub fn hover(text: &str, line: usize, col: usize) -> Option<String> {
    word_at(text.lines().nth(line)?, col).and_then(describe)
}

/// What can be typed at a position: the keys allowed where it is, or the
/// values of the key before it (types and enums of the spec included).
pub fn complete(text: &str, line: usize, col: usize) -> Completion {
    let lines: Vec<&str> = text.lines().collect();
    let before: String = lines.get(line).unwrap_or(&"").chars().take(col).collect();
    let word = before.chars().rev().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':'));
    let start = before.chars().count() - word.count();
    let typed: String = before.chars().skip(start).collect();
    let head: String = before.chars().take(start).collect();
    // `key: val`, also in `{key: val}`.
    let (key, typed, start) = match head.trim_end().strip_suffix(':') {
        Some(k) if head.ends_with(' ') => {
            (Some(k.rsplit([' ', '{', ',']).next().unwrap_or("").to_string()), typed, start)
        }
        // A list item or a key: what was taken for a word may be `- `.
        _ => (None, typed.clone(), start),
    };
    if key.is_none() && !head.trim_matches([' ', '-', '{']).is_empty() && !head.trim_end().ends_with(['{', ',']) {
        return Completion::default();
    }
    if head.contains('#') {
        return Completion::default();
    }
    let item = |kind| move |(l, d): &(&str, &str)| Item { label: l.to_string(), detail: d.to_string(), kind };
    let values = |v: &[&str]| v.iter().map(|l| (*l, "")).map(|i| item(Kind::Value)(&i)).collect::<Vec<_>>();
    let declared = |section, detail: &str, kind| {
        declared(&lines, section)
            .into_iter()
            .map(|label| Item { label, detail: detail.to_string(), kind })
            .collect::<Vec<_>>()
    };
    let mut items = match key.as_deref() {
        Some("type") => {
            let mut items = declared("types", "type of this spec", Kind::Type);
            let explicit = !lines.iter().any(|l| l.trim_start().trim_start_matches("- ").starts_with("endian:"));
            for (t, d) in docs::TYPES {
                let sized = t.len() == 2 && t != &"u1" && t != &"s1" && !t.starts_with('b');
                if !(sized && explicit) {
                    items.push(item(Kind::Type)(&(t, d)));
                }
                if sized {
                    for (end, order) in [("le", "little-endian"), ("be", "big-endian")] {
                        items.push(item(Kind::Type)(&(&format!("{t}{end}"), &format!("{d}, {order}"))));
                    }
                }
            }
            items
        }
        Some("enum") => declared("enums", "enum of this spec", Kind::Value),
        Some("endian" | "bit-endian") => values(&["le", "be"]),
        Some("repeat") => values(&["expr", "eos", "until"]),
        Some("encoding") => {
            values(&["UTF-8", "ASCII", "UTF-16LE", "UTF-16BE", "ISO-8859-1", "windows-1252", "IBM437", "Shift_JIS"])
        }
        Some("process") => values(&["zlib", "xor(key)", "rol(1)", "ror(1)"]),
        Some("size-eos" | "consume" | "include" | "eos-error") => values(&["true", "false"]),
        Some(_) => Vec::new(),
        None => {
            let allowed = keys_at(&lines, line, &before);
            docs::KEYS
                .iter()
                .filter(|(k, _)| !matches!(allowed, Some(a) if !a.contains(k)))
                .map(item(Kind::Key))
                .collect()
        }
    };
    items.retain(|i| i.label.starts_with(&typed) && i.label != typed);
    Completion { start, items }
}

const ATTR: &[&str] = &[
    "id",
    "type",
    "size",
    "size-eos",
    "contents",
    "terminator",
    "consume",
    "include",
    "eos-error",
    "pad-right",
    "repeat",
    "repeat-expr",
    "repeat-until",
    "if",
    "enum",
    "encoding",
    "process",
    "valid",
    "parent",
    "doc",
    "doc-ref",
];
const INSTANCE: &[&str] = &[
    "value",
    "pos",
    "io",
    "type",
    "size",
    "size-eos",
    "contents",
    "terminator",
    "consume",
    "include",
    "eos-error",
    "pad-right",
    "repeat",
    "repeat-expr",
    "repeat-until",
    "if",
    "enum",
    "encoding",
    "process",
    "valid",
    "parent",
    "doc",
    "doc-ref",
];
const TYPE: &[&str] = &["meta", "doc", "doc-ref", "params", "seq", "instances", "types", "enums"];
const META: &[&str] = &["id", "title", "file-extension", "endian", "bit-endian", "encoding", "imports"];
const PARAM: &[&str] = &["id", "type", "enum", "doc", "doc-ref"];

/// The keys allowed on line `line` (`None`: not known), from the sections that enclose it.
fn keys_at(lines: &[&str], line: usize, before: &str) -> Option<&'static [&'static str]> {
    let indent = |l: &str| l.len() - l.trim_start().len();
    let key = |l: &str| l.trim_start_matches([' ', '-']).split(':').next().unwrap_or("").to_string();
    let mut path = Vec::new();
    let in_item = before.trim_start().starts_with('-');
    let mut column = indent(before);
    if let Some(open) = before.rfind('{') {
        // `key: {…`; `- {…` has no key.
        let k = key(&before[..open]);
        if !k.trim().is_empty() {
            path.push(k);
        }
    }
    // Looking for the line that encloses `column`: a key on its left or, for
    // a list item (`- `), also at the same column.
    let mut item = in_item;
    for l in lines[..line.min(lines.len())].iter().rev() {
        let t = l.trim();
        let i = indent(l);
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t.starts_with("- ") {
            if !item && i < column {
                // Keys under the first key of the item (`- type:`).
                if i + 2 < column && t.ends_with(':') {
                    path.push(key(l));
                }
                (column, item) = (i, true);
            } else if item && i < column {
                column = i;
            }
        } else if i < column || (item && i == column) {
            path.push(key(l));
            (column, item) = (i, false);
        }
    }
    let p: Vec<&str> = path.iter().map(String::as_str).collect();
    match p.as_slice() {
        [] => Some(TYPE),
        ["seq", ..] => Some(ATTR),
        ["params", ..] => Some(PARAM),
        ["meta", ..] => Some(META),
        ["type", ..] => Some(&["switch-on", "cases"]),
        // Names, chosen by the author.
        ["types" | "instances" | "enums" | "cases", ..] | [_, "enums", ..] | [_, _, "enums", ..] => Some(&[]),
        [_, "instances", ..] => Some(INSTANCE),
        [_, "types", ..] => Some(TYPE),
        _ => None,
    }
}

/// Names declared in the `types:` or `enums:` sections of the spec.
fn declared(lines: &[&str], section: &str) -> Vec<String> {
    let indent = |l: &str| l.len() - l.trim_start().len();
    let mut out: Vec<String> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if l.trim().strip_suffix(':') != Some(section) {
            continue;
        }
        let mut level = None;
        for l in &lines[i + 1..] {
            let t = l.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            if indent(l) <= indent(lines[i]) {
                break;
            }
            let level = *level.get_or_insert(indent(l));
            let name = t.split(':').next().unwrap_or("").to_string();
            if indent(l) == level && !name.is_empty() && !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// The identifier (`a-z`, digits, `_`, `-`) around a column.
pub fn word_at(line: &str, col: usize) -> Option<&str> {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let col = line.char_indices().nth(col).map_or(line.len(), |(i, _)| i);
    let start = line[..col].rfind(|c| !is_word(c)).map_or(0, |i| i + 1);
    let end = line[col..].find(|c| !is_word(c)).map_or(line.len(), |i| col + i);
    (start < end).then(|| &line[start..end])
}

/// Where a message is about: `at line N column M` (YAML errors), else the
/// first `` `name` `` it quotes that is declared in the spec (`id: name`,
/// `name:`), else the type path (`file::type`), else the top.
pub fn locate(text: &str, msg: &str) -> (usize, usize) {
    if let Some(rest) = msg.split("at line ").nth(1) {
        let mut nums = rest.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty());
        if let (Some(l), Some(c)) = (nums.next(), nums.next()) {
            if let (Ok(l), Ok(c)) = (l.parse::<usize>(), c.parse::<usize>()) {
                return (l.saturating_sub(1), c.saturating_sub(1));
            }
        }
    }
    let quoted = msg.split('`').skip(1).step_by(2);
    let label = msg.split(':').next().unwrap_or("");
    let path_names = label.split("::").skip(1).collect::<Vec<_>>();
    for name in quoted.chain(path_names.into_iter().rev()) {
        for (i, line) in text.lines().enumerate() {
            let t = line.trim_start().trim_start_matches("- ").trim();
            let declared = t.strip_prefix("id:").map(str::trim) == Some(name)
                || t.strip_suffix(':') == Some(name)
                || t.starts_with(&format!("{name}:"));
            if declared {
                return (i, line.len() - line.trim_start().len());
            }
        }
    }
    (0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(word_at("    type: u4be", 11), Some("u4be"));
        assert_eq!(word_at("  - id: size-eos", 9), Some("size-eos"));
        let spec = "meta:\n  id: t\nseq:\n  - id: a\n    type: u4\n";
        assert_eq!(locate(spec, "t: seq[0] `a`: `u4` has no endianness"), (3, 2));
        assert_eq!(locate(spec, "invalid YAML: x at line 2 column 5"), (1, 4));
        assert_eq!(locate(spec, "nothing to point at"), (0, 0));
        assert!(hover(spec, 4, 6).unwrap().contains("a user type") && hover(spec, 9, 0).is_none());
    }

    /// Suggestions at the `|` of a spec.
    fn at(spec: &str) -> (usize, Vec<String>) {
        let i = spec.find('|').unwrap();
        let line = spec[..i].matches('\n').count();
        let col = i - spec[..i].rfind('\n').map_or(0, |n| n + 1);
        let c = complete(&spec.replacen('|', "", 1), line, col);
        (c.start, c.items.into_iter().map(|i| i.label).collect())
    }

    #[test]
    fn completes_keys() {
        assert_eq!(at("me|"), (0, vec!["meta".into()]));
        assert_eq!(at("meta:\n  id: t\n  en|"), (2, vec!["endian".into(), "encoding".into()]));
        for spec in [
            "seq:\n  - id: a\n    repeat-|",
            "seq:\n- id: a\n  repeat-|",
            "types:\n  t:\n    seq:\n      - id: a\n        repeat-|",
            "seq:\n  - repeat-|",
            "seq:\n- repeat-|",
            "seq:\n  - {id: a, repeat-|",
            "instances:\n  a:\n    repeat-|",
            "instances:\n  a: {pos: 0, repeat-|",
        ] {
            assert_eq!(at(spec).1, ["repeat-expr", "repeat-until"], "{spec}");
        }
        // `pos` is for instances only, names are the author's.
        assert_eq!(at("seq:\n  - id: a\n    po|").1, [""; 0]);
        assert_eq!(at("instances:\n  a:\n    po|").1, ["pos"]);
        assert_eq!(at("types:\n  se|").1, [""; 0]);
        assert_eq!(at("types:\n  t:\n    se|").1, ["seq"]);
        assert_eq!(at("enums:\n  e:\n    i|").1, [""; 0]);
        assert_eq!(at("doc: some te|").1, [""; 0]);
        assert_eq!(at("# me|").1, [""; 0]);
    }

    #[test]
    fn completes_values() {
        let spec = "meta:\n  endian: le\nseq:\n  - id: a\n    type: |\ntypes:\n  point:\n    types:\n      pair: {}\nenums:\n  kind:\n    1: x\n";
        let (start, items) = at(spec);
        assert_eq!((start, &items[..2]), (10, &["point".to_string(), "pair".to_string()][..]));
        assert!(items.contains(&"u4".to_string()) && items.contains(&"u4be".to_string()));
        assert_eq!(at(&spec.replace("type: |", "type: poi|")).1, ["point"]);
        assert_eq!(at(&spec.replace("type: |", "enum: |")).1, ["kind"]);
        // Without a default endianness, `u4` alone does not compile.
        let (_, items) = at("seq:\n  - id: a\n    type: u4|");
        assert_eq!(items, ["u4le", "u4be"]);
        assert_eq!(at("meta:\n  endian: |").1, ["le", "be"]);
        assert_eq!(at("seq:\n  - {id: a, repeat: u|").1, ["until"]);
        assert_eq!(at("seq:\n  - id: a\n    size: le|").1, [""; 0]);
    }
}
