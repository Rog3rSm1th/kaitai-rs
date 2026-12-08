//! Paths to values of a tree: `ihdr.width`, `chunks[2].body` (or
//! `chunks.2.body`, with no brackets for shells to expand),
//! `chunks[type=iend]` (the first element whose field has that value),
//! `segments[marker=sof*]` (a prefix).

use kaitai_rt::tree::Value;

/// A value and the bytes it was read from.
pub struct Found<'a> {
    pub value: &'a Value,
    pub span: Option<(usize, usize)>,
    /// How a `seq` field is encoded (see `Field::ty`); empty otherwise.
    pub ty: &'static str,
}

/// The value at `path` (empty: the root), or why there is none, saying what
/// is there instead.
pub fn resolve<'a>(tree: &'a Value, path: &str) -> Result<Found<'a>, String> {
    let root_span = match tree {
        Value::Struct(s) => s.span,
        _ => None,
    };
    let mut at = Found { value: tree, span: root_span, ty: "" };
    let mut done = String::new();
    for seg in segments(path) {
        at = step(at.value, seg).map_err(|e| match done.as_str() {
            "" => e,
            d => format!("{e} (in `{d}`)"),
        })?;
        if !done.is_empty() {
            done.push('.');
        }
        done.push_str(seg);
    }
    Ok(at)
}

/// The steps of a path: split at dots, not those between brackets
/// (`sections[name=.text].size`).
fn segments(path: &str) -> Vec<&str> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0, 0);
    for (i, c) in path.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            '.' if depth == 0 => {
                out.push(&path[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&path[start..]);
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

/// One step: `name`, `name[3]`, `name[field=value]`, or `3` in a list.
fn step<'a>(v: &'a Value, seg: &str) -> Result<Found<'a>, String> {
    if let (Value::List(items), Ok(_)) = (v, seg.parse::<usize>()) {
        return pick(items, seg, "");
    }
    let (name, sel) = match seg.split_once('[') {
        Some((n, s)) => (n, Some(s.strip_suffix(']').ok_or_else(|| format!("`{seg}`: missing `]`"))?)),
        None => (seg, None),
    };
    let Value::Struct(s) = v else {
        return Err(format!("`{name}`: not a struct here, but {}", kind(v)));
    };
    let Some(f) = s.fields.iter().find(|f| f.name == name) else {
        let names: Vec<&str> = s.fields.iter().map(|f| f.name).collect();
        return Err(format!("no field `{name}`; fields: {}", names.join(", ")));
    };
    let seq = f.kind == kaitai_rt::tree::FieldKind::Seq;
    let Some(sel) = sel else { return Ok(Found { value: &f.value, span: f.span, ty: if seq { f.ty } else { "" } }) };
    let Value::List(items) = &f.value else {
        return Err(format!("`{name}`: not a list, but {}", kind(&f.value)));
    };
    pick(items, sel, name)
}

/// The element of a list at `sel`: an index, or `field=value`.
fn pick<'a>(items: &'a [Value], sel: &str, name: &str) -> Result<Found<'a>, String> {
    let len = items.iter().filter(|i| !matches!(i, Value::More(_))).count();
    let item = match sel.parse::<usize>() {
        Ok(i) => items.get(i).filter(|v| !matches!(v, Value::More(_))).ok_or_else(|| {
            let more = match items.last() {
                Some(Value::More(n)) => format!(" ({n} more not loaded)"),
                _ => String::new(),
            };
            format!("`{name}[{i}]`: the list has {len} elements{more}")
        })?,
        Err(_) => {
            items.iter().find(|it| matches(it, sel)).ok_or_else(|| format!("`{name}[{sel}]`: no element matches"))?
        }
    };
    let span = match item {
        Value::Struct(s) => s.span,
        _ => None,
    };
    Ok(Found { value: item, span, ty: "" })
}

/// Whether a list element has `field=value` (enum name or number, `prefix*`).
pub fn matches(item: &Value, sel: &str) -> bool {
    let Some((field, want)) = sel.split_once('=') else { return false };
    let Value::Struct(s) = item else { return false };
    let Some(f) = s.fields.iter().find(|f| f.name == field) else { return false };
    let text = match &f.value {
        Value::Enum { name: Some(n), .. } => n.to_string(),
        Value::Enum { name: None, value } => value.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Str(s) => s.clone(),
        _ => return false,
    };
    match want.strip_suffix('*') {
        // `type=iend` finds `IEND`: case is no matter for names.
        Some(prefix) => text.to_lowercase().starts_with(&prefix.to_lowercase()),
        None => text.eq_ignore_ascii_case(want),
    }
}

/// `a struct (png)`, `a list of 5`, `an integer`...
fn kind(v: &Value) -> String {
    match v {
        Value::Struct(s) => format!("a struct ({})", s.type_name),
        Value::List(items) => format!("a list of {}", items.len()),
        Value::Int(_) | Value::Float(_) => "a number".into(),
        Value::Bool(_) => "a boolean".into(),
        Value::Str(_) => "a string".into(),
        Value::Bytes { .. } => "bytes".into(),
        Value::Enum { .. } => "an enum".into(),
        Value::Null => "null (absent)".into(),
        Value::Error(e) => format!("an error ({e})"),
        Value::Truncated => "not expanded (too deep)".into(),
        Value::NeedsContext => "not evaluated (needs _root/_parent)".into(),
        Value::More(_) => "more elements".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaitai_rt::tree::{Field, FieldKind, Struct};

    type Fields = Vec<(&'static str, Value, Option<(usize, usize)>)>;

    fn st(fields: Fields) -> Value {
        Value::Struct(Struct {
            type_name: "t",
            span: Some((0, 9)),
            fields: fields
                .into_iter()
                .map(|(name, value, span)| Field { name, kind: FieldKind::Seq, value, span, ty: "" })
                .collect(),
        })
    }

    #[test]
    fn resolves() {
        let item = |k| st(vec![("kind", Value::Enum { name: Some(k), value: 1 }, Some((2, 3)))]);
        let tree = st(vec![
            ("a", Value::Int(7), Some((0, 1))),
            ("items", Value::List(vec![item("one"), item("two"), Value::More(3)]), Some((1, 9))),
        ]);
        let get = |p| resolve(&tree, p).map(|f| (f.value.clone(), f.span));
        assert_eq!(get("a"), Ok((Value::Int(7), Some((0, 1)))));
        assert_eq!(get("").unwrap().1, Some((0, 9)));
        assert_eq!(get("items[1].kind"), Ok((Value::Enum { name: Some("two"), value: 1 }, Some((2, 3)))));
        assert!(get("items[kind=tw*]").is_ok());
        assert!(get("items[kind=TWO]").is_ok(), "case is no matter");
        assert_eq!(segments("a[x=.b].c"), ["a[x=.b]", "c"]);
        assert_eq!(get("items.1.kind"), get("items[1].kind"));
        assert_eq!(get("items.7").unwrap_err(), "`[7]`: the list has 2 elements (3 more not loaded) (in `items`)");
        assert_eq!(get("b").unwrap_err(), "no field `b`; fields: a, items");
        assert_eq!(get("items[0].x").unwrap_err(), "no field `x`; fields: kind (in `items[0]`)");
        assert_eq!(get("items[5]").unwrap_err(), "`items[5]`: the list has 2 elements (3 more not loaded)");
        assert_eq!(get("a.b").unwrap_err(), "`b`: not a struct here, but a number (in `a`)");
        assert_eq!(get("a[0]").unwrap_err(), "`a`: not a list, but a number");
        assert_eq!(get("items[kind=zzz]").unwrap_err(), "`items[kind=zzz]`: no element matches");
    }
}
