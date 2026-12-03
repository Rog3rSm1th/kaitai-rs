//! Where things are declared in a spec: its types, `seq` fields, instances and
//! parameters, with the lines they span. Read from the indentation, as the
//! rest of this crate, so that a spec being typed (invalid) still has one.

/// What a [`Symbol`] declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Type,
    Seq,
    Instance,
    Param,
}

impl SymbolKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SymbolKind::Type => "type",
            SymbolKind::Seq => "seq",
            SymbolKind::Instance => "instance",
            SymbolKind::Param => "param",
        }
    }
}

/// A declaration, on lines `line..=end` (0-based); `col`: where its name or
/// item starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    /// Names of the types it is in (`[]`: the top-level type); for a type, the
    /// types around it.
    pub path: Vec<String>,
    pub name: String,
    pub kind: SymbolKind,
    pub line: usize,
    pub end: usize,
    pub col: usize,
}

/// The declarations of a spec, in the order of the text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outline {
    /// `meta/id`: the name of the top-level type.
    pub id: Option<String>,
    pub symbols: Vec<Symbol>,
}

impl Outline {
    /// The innermost declaration on a line.
    pub fn at(&self, line: usize) -> Option<&Symbol> {
        self.symbols.iter().filter(|s| s.line <= line && line <= s.end).min_by_key(|s| s.end - s.line)
    }
}

/// A line of the spec: a key (`key: …`), a list item (`- …`) or both.
struct Frame {
    col: usize,
    line: usize,
    /// `None` for a list item.
    key: Option<String>,
    /// The symbol it declares.
    symbol: Option<usize>,
}

/// The declarations of a spec. Sections in flow style (`types: {…}`) are not
/// looked into; items in flow style (`- {id: a, …}`) are.
pub fn outline(text: &str) -> Outline {
    let mut out = Outline::default();
    let mut stack: Vec<Frame> = Vec::new();
    let mut last = 0;
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim_end();
        let t = line.trim_start();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let mut col = line.len() - t.len();
        let mut rest = t;
        // `- ` items, possibly followed by a key on the same line.
        let item = rest.starts_with("- ") || rest == "-";
        if item {
            close(&mut stack, &mut out, last, |f| f.col > col || (f.col == col && f.key.is_none()));
            stack.push(Frame { col, line: n, key: None, symbol: None });
            let after = rest[1..].trim_start();
            col += rest.len() - after.len();
            rest = after;
            if let Some(flow) = rest.strip_prefix('{') {
                if let Some(id) = flow_value(flow, "id") {
                    item_symbol(&mut stack, &mut out, id);
                }
                last = n;
                continue;
            }
        }
        let Some((key, value)) = split_key(rest) else {
            last = n;
            continue;
        };
        close(&mut stack, &mut out, last, |f| f.col >= col);
        // The key of the frame on top, if it is a section of a type.
        let parent = match stack.len() {
            0 => None,
            n if stack[n - 1].key.is_none() => Some(None),
            n => in_type(&stack, &out, n - 1).then(|| stack[n - 1].key.as_deref()),
        };
        let mut symbol = None;
        match parent {
            // `types:` and `instances:` children are names.
            Some(Some("types")) | Some(Some("instances")) => {
                let kind = if parent == Some(Some("types")) { SymbolKind::Type } else { SymbolKind::Instance };
                symbol = Some(out.symbols.len());
                out.symbols.push(Symbol {
                    path: type_path(&stack, &out),
                    name: key.to_string(),
                    kind,
                    line: n,
                    end: n,
                    col,
                });
            }
            // `id:` of an item of `seq:` or `params:`.
            Some(None) if key == "id" && !value.is_empty() => item_symbol(&mut stack, &mut out, value),
            Some(Some("meta")) if key == "id" && stack.len() == 1 => out.id = Some(value.to_string()),
            _ => {}
        }
        stack.push(Frame { col, line: n, key: Some(key.to_string()), symbol });
        last = n;
    }
    close(&mut stack, &mut out, last, |_| true);
    out
}

/// Pops the frames `done` says are over: what they declare ends on `last`.
fn close(stack: &mut Vec<Frame>, out: &mut Outline, last: usize, done: impl Fn(&Frame) -> bool) {
    while stack.last().is_some_and(&done) {
        if let Some(i) = stack.pop().and_then(|f| f.symbol) {
            out.symbols[i].end = last;
        }
    }
}

/// The item on top of the stack declares `id`, if it is in `seq:` or `params:`.
fn item_symbol(stack: &mut [Frame], out: &mut Outline, id: &str) {
    let n = stack.len();
    if n < 2 || !in_type(stack, out, n - 2) {
        return;
    }
    let [.., list, item] = stack else { return };
    let kind = match list.key.as_deref() {
        Some("seq") => SymbolKind::Seq,
        Some("params") => SymbolKind::Param,
        _ => return,
    };
    if item.symbol.is_some() {
        return;
    }
    // The item starts at its `-`, maybe above `id:`.
    let (col, line) = (item.col, item.line);
    item.symbol = Some(out.symbols.len());
    let path = type_path(&stack[..n - 2], out);
    out.symbols.push(Symbol { path, name: id.to_string(), kind, line, end: line, col });
}

/// Whether frame `i` is a key of a type (`seq:`, `types:`…), not of something
/// in it (an enum named `types`).
fn in_type(stack: &[Frame], out: &Outline, i: usize) -> bool {
    i == 0 || stack[i - 1].symbol.is_some_and(|s| out.symbols[s].kind == SymbolKind::Type)
}

/// Names of the types the frames are in.
fn type_path(stack: &[Frame], out: &Outline) -> Vec<String> {
    stack
        .iter()
        .filter_map(|f| f.symbol.map(|s| &out.symbols[s]))
        .filter(|s| s.kind == SymbolKind::Type)
        .map(|s| s.name.clone())
        .collect()
}

/// `key: value` (value without quotes nor comment), or `key:`.
fn split_key(s: &str) -> Option<(&str, &str)> {
    let i = s.find(": ").or_else(|| s.strip_suffix(':').map(str::len))?;
    let key = unquote(s[..i].trim());
    (!key.is_empty() && !key.contains(['{', '[', '#'])).then(|| (key, scalar(&s[i + 1..])))
}

/// A scalar value: without comment nor quotes.
fn scalar(s: &str) -> &str {
    let s = s.trim();
    let s = if s.starts_with(['"', '\'']) { s } else { s.split(" #").next().unwrap_or("").trim_end() };
    unquote(s)
}

fn unquote(s: &str) -> &str {
    for q in ['"', '\''] {
        if let Some(inner) = s.strip_prefix(q).and_then(|s| s.strip_suffix(q)) {
            return inner;
        }
    }
    s
}

/// The value of `key` in a flow mapping (`id: a, type: u4}`), if a plain one.
fn flow_value<'a>(flow: &'a str, key: &str) -> Option<&'a str> {
    flow.split([',', '}']).find_map(|pair| {
        let (k, v) = pair.split_once(':')?;
        (unquote(k.trim()) == key).then(|| unquote(v.trim())).filter(|v| !v.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn short(o: &Outline) -> Vec<String> {
        o.symbols
            .iter()
            .map(|s| {
                format!(
                    "{} {}{} {}-{}:{}",
                    s.kind.as_str(),
                    s.path.join("::") + if s.path.is_empty() { "" } else { "::" },
                    s.name,
                    s.line,
                    s.end,
                    s.col
                )
            })
            .collect()
    }

    #[test]
    fn declarations() {
        let spec = "\
meta:
  id: top # the root
  endian: le
seq:
  - id: magic
    contents: [1, 2]
  - {id: len, type: u4}
  - type: u2
    id: 'later'
instances:
  body:
    pos: 0
    size: len
types:
  chunk:
    params:
      - id: n
        type: u1
    seq:
    - id: a
      type: u1
    - id: b
      type: inner
    instances:
      c: {value: a + 1}
    types:
      inner:
        seq:
          - id: x
            type: u1
enums:
  kind:
    1: one
";
        let o = outline(spec);
        assert_eq!(o.id.as_deref(), Some("top"));
        assert_eq!(
            short(&o),
            [
                "seq magic 4-5:2",
                "seq len 6-6:2",
                "seq later 7-8:2",
                "instance body 10-12:2",
                "type chunk 14-29:2",
                "param chunk::n 16-17:6",
                "seq chunk::a 19-20:4",
                "seq chunk::b 21-22:4",
                "instance chunk::c 24-24:6",
                "type chunk::inner 26-29:6",
                "seq chunk::inner::x 28-29:10",
            ]
        );
        // The innermost declaration of a line.
        assert_eq!(o.at(29).map(|s| s.name.as_str()), Some("x"));
        assert_eq!(o.at(15).map(|s| s.name.as_str()), Some("chunk"));
        assert_eq!(o.at(1), None);
    }

    #[test]
    fn being_typed() {
        // Items of `seq` at the column of `seq`, a key with no value yet.
        let o = outline("seq:\n- id: a\n  type:\n- id:\ntypes:\n  t:\n");
        assert_eq!(short(&o), ["seq a 1-2:0", "type t 5-5:2"]);
        assert_eq!(outline("").symbols, []);
    }
}
