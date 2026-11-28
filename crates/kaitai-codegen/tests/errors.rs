//! Unsupported or invalid specs must fail with an explicit message, never
//! produce a silently wrong parser.

fn err(src: &str) -> String {
    match kaitai_codegen::compile_str(src) {
        Ok(_) => panic!("compilation unexpectedly succeeded"),
        Err(e) => e.to_string(),
    }
}

fn assert_err(src: &str, needle: &str) {
    let e = err(src);
    assert!(e.contains(needle), "error `{e}` does not contain `{needle}`");
}

#[test]
fn missing_meta_id() {
    assert_err("seq: []", "meta/id is required");
}

#[test]
fn forward_reference() {
    assert_err(
        "meta: {id: t}\nseq:\n  - id: a\n    size: b\n  - id: b\n    type: u1",
        "`b` is used before being read",
    );
}

#[test]
fn ambiguous_parent() {
    assert_err(
        r#"
meta: {id: t}
seq:
  - id: a
    type: x
  - id: b
    type: y
types:
  x:
    seq:
      - {id: n, type: u1}
      - {id: c, type: child}
  y:
    seq:
      - {id: n, type: u1}
      - {id: c, type: child}
  child:
    seq:
      - {id: v, size: _parent.n}
"#,
        "`_parent` is ambiguous",
    );
}

#[test]
fn root_has_no_parent() {
    assert_err("meta: {id: t}\nseq:\n  - id: a\n    size: _parent.x", "has no parent type");
}

#[test]
fn missing_endianness() {
    assert_err("meta: {id: t}\nseq:\n  - id: a\n    type: u4", "`meta/endian` is missing");
}

#[test]
fn wrong_argument_count() {
    assert_err(
        "meta: {id: t}\nseq:\n  - id: a\n    type: p(1, 2)\ntypes:\n  p:\n    params:\n      - {id: n, type: u1}",
        "expects 1 argument(s), 2 given",
    );
}

#[test]
fn unsupported_features_are_named() {
    assert_err(
        "meta: {id: t}\nseq:\n  - id: a\n    size: 2\n    process: My-Cipher(3)",
        "invalid processor name `My-Cipher`",
    );
}

#[test]
fn unknown_encodings_compile_with_a_warning() {
    let out = kaitai_codegen::compile_str("meta: {id: t}\nseq:\n  - id: a\n    type: str\n    size: 2\n    encoding: NOPE-42")
        .expect("unknown encodings fail at runtime, not at compile time");
    assert!(out.warnings.iter().any(|w| w.contains("unrecognized encoding name `NOPE-42`")), "{:?}", out.warnings);
    // Shift_JIS is known (through encoding_rs): no warning.
    let out = kaitai_codegen::compile_str("meta: {id: t}\nseq:\n  - id: a\n    type: str\n    size: 2\n    encoding: Shift_JIS")
        .unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn type_errors_in_expressions() {
    assert_err(
        "meta: {id: t, encoding: ASCII}\nseq:\n  - id: s\n    type: strz\n  - id: a\n    size: s",
        "expected an integer, found string",
    );
}
