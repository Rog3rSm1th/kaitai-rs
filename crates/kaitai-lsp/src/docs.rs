//! Short documentation of `.ksy` keys and built-in types, for hover and
//! completion.

/// Keys of a spec, with what they do.
pub const KEYS: &[(&str, &str)] = &[
    ("meta", "File metadata: `id`, `title`, `endian`, `encoding`, `imports`…"),
    ("id", "Identifier (lowercase, digits, `_`): of the file in `meta`, of a field in `seq`"),
    ("title", "Human-readable name of the format"),
    ("file-extension", "File extensions of the format (used to detect it)"),
    ("endian", "Default byte order: `le`, `be`, or `{switch-on, cases}` computed from the data"),
    ("bit-endian", "Bit order of `bN` fields: `be` (default) or `le`"),
    ("encoding", "Default text encoding of `str`/`strz` (`UTF-8`, `ASCII`, `UTF-16LE`…)"),
    ("imports", "Other specs whose types this one uses (`/common/x` from import paths, `x` next to the file)"),
    ("doc", "Documentation (becomes rustdoc)"),
    ("doc-ref", "Reference to the format's specification"),
    ("seq", "Fields read in order"),
    ("instances", "Fields computed (`value`) or read elsewhere (`pos`, `io`) on demand"),
    ("types", "Nested user types"),
    ("enums", "Named integer values: `enum_name: {1: first, 2: second}`"),
    ("params", "Parameters of the type, given by the caller: `type: my_type(arg1, arg2)`"),
    ("type", "`u1`…`u8`, `s1`…`s8` (`le`/`be`), `f4`, `f8`, `bN`, `str`, `strz`, a user type, or `{switch-on, cases}`"),
    ("size", "Size in bytes (an expression): bytes, a string, or a substream for a user type"),
    ("size-eos", "Read everything left in the stream"),
    ("contents", "Fixed bytes that must be there (a signature): `[0x89, PNG]`"),
    ("terminator", "Read until this byte (default for `strz`: 0)"),
    ("consume", "Skip the terminator after reading (default `true`)"),
    ("include", "Keep the terminator in the value (default `false`)"),
    ("eos-error", "Fail when the terminator is missing (default `true`)"),
    ("pad-right", "Strip this padding byte at the end"),
    ("repeat", "`expr` (`repeat-expr` times), `eos` (until the end of the stream) or `until` (`repeat-until`)"),
    ("repeat-expr", "Number of elements of `repeat: expr`"),
    ("repeat-until", "Condition ending `repeat: until`, checked after each element (`_` is the element)"),
    ("if", "Read the field only when this is true (otherwise it is absent)"),
    ("enum", "Read an integer as a value of this enum"),
    ("process", "Transform the bytes before parsing: `zlib`, `xor(key)`, `rol(n)`, `ror(n)`, or a custom function"),
    ("valid", "Constraint checked after reading: a value, or `{eq, min, max, any-of, expr, in-enum}`"),
    ("pos", "Instance: absolute position where it is read"),
    ("io", "Instance: stream it is read from (`_root._io`, `field._io`…)"),
    ("value", "Instance: an expression computed from other fields"),
    ("switch-on", "Expression whose value selects the type in `cases`"),
    ("cases", "`value: type` pairs of a `switch-on` (`_` is the default)"),
    ("parent", "What the field's type sees as `_parent`"),
];

/// Built-in types (the numeric ones also exist with a `le`/`be` suffix).
pub const TYPES: &[(&str, &str)] = &[
    ("u1", "unsigned 8-bit integer"),
    ("u2", "unsigned 16-bit integer"),
    ("u4", "unsigned 32-bit integer"),
    ("u8", "unsigned 64-bit integer"),
    ("s1", "signed 8-bit integer"),
    ("s2", "signed 16-bit integer"),
    ("s4", "signed 32-bit integer"),
    ("s8", "signed 64-bit integer"),
    ("f4", "32-bit IEEE 754 float"),
    ("f8", "64-bit IEEE 754 float"),
    ("str", "string of `size` bytes (or `terminator`), in `encoding`"),
    ("strz", "zero-terminated string, in `encoding`"),
    ("b1", "1 bit (a boolean)"),
];

/// Markdown documentation of a word, if it is a key or a type.
pub fn describe(word: &str) -> Option<String> {
    if let Some((k, d)) = KEYS.iter().find(|(k, _)| *k == word) {
        return Some(format!("**`{k}`**: {d}"));
    }
    if let Some((t, d)) = TYPES.iter().find(|(t, _)| *t == word) {
        return Some(format!("**`{t}`**: {d}"));
    }
    // Numeric types with a byte order, and bit fields.
    let (base, order) = match word.strip_suffix("le").or_else(|| word.strip_suffix("be")) {
        Some(b) => (b, if word.ends_with("le") { "little-endian" } else { "big-endian" }),
        None => (word, ""),
    };
    if let Some((_, d)) = TYPES.iter().find(|(t, _)| *t == base && !order.is_empty()) {
        return Some(format!("**`{word}`**: {d}, {order}"));
    }
    let bits: u32 = base.strip_prefix('b')?.parse().ok().filter(|n| (1..=64).contains(n))?;
    let order = if order.is_empty() { "in the type's `bit-endian` order".to_string() } else { order.to_string() };
    Some(format!("**`{word}`**: {bits}-bit unsigned integer (bit field), {order}"))
}

#[cfg(test)]
mod tests {
    use super::describe;

    #[test]
    fn describes() {
        assert!(describe("size-eos").unwrap().contains("everything left"));
        assert_eq!(describe("u4be").unwrap(), "**`u4be`**: unsigned 32-bit integer, big-endian");
        assert!(describe("b12le").unwrap().contains("12-bit") && describe("b3").is_some());
        assert!(describe("b65").is_none() && describe("width").is_none());
    }
}
