//! Conversion of Kaitai identifiers into Rust identifiers.

use proc_macro2::{Ident, Span};

const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "do",
    "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl", "in",
    "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "static", "struct", "trait", "true", "try", "type", "typeof", "unsafe", "unsized",
    "use", "virtual", "where", "while", "yield",
];
/// Keywords that cannot be used as `r#...`.
const NON_RAW: &[&str] = &["crate", "self", "super", "Self"];

/// Valid Kaitai identifier: `[a-z][a-z0-9_]*`.
pub fn is_valid_id(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_lowercase())
        && c.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

/// Struct field name.
pub fn field(id: &str) -> Ident {
    if NON_RAW.contains(&id) {
        Ident::new(&format!("{id}_"), Span::call_site())
    } else if KEYWORDS.contains(&id) {
        Ident::new_raw(id, Span::call_site())
    } else {
        Ident::new(id, Span::call_site())
    }
}

/// Method generated for an instance (`parse`/`read` are taken).
pub fn method(id: &str) -> Ident {
    match id {
        "parse" | "read" => Ident::new(&format!("{id}_"), Span::call_site()),
        _ => field(id),
    }
}

/// Local variable used while parsing.
pub fn local(id: &str) -> Ident {
    Ident::new(&format!("f_{id}"), Span::call_site())
}

/// `foo_bar` -> `FooBar`.
pub fn camel(s: &str) -> String {
    let mut out = String::new();
    for part in s.split('_').filter(|p| !p.is_empty()) {
        let mut c = part.chars();
        if let Some(f) = c.next() {
            out.push(f.to_ascii_uppercase());
            out.push_str(c.as_str());
        }
    }
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, 'V');
    }
    if out == "Self" {
        out.push('_');
    }
    out
}

pub fn ident(s: &str) -> Ident {
    Ident::new(s, Span::call_site())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions() {
        assert_eq!(camel("chunk_type"), "ChunkType");
        assert_eq!(camel("self"), "Self_");
        assert_eq!(camel("_1"), "V1");
        assert_eq!(field("type").to_string(), "r#type");
        assert_eq!(field("self").to_string(), "self_");
        assert!(is_valid_id("len_2"));
        assert!(!is_valid_id("Len"));
    }
}
