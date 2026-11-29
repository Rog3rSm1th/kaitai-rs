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
    assert_err("meta: {id: t}\nseq:\n  - id: a\n    size: b\n  - id: b\n    type: u1", "`b` is used before being read");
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
    let out = kaitai_codegen::compile_str(
        "meta: {id: t}\nseq:\n  - id: a\n    type: str\n    size: 2\n    encoding: NOPE-42",
    )
    .expect("unknown encodings fail at runtime, not at compile time");
    assert!(out.warnings.iter().any(|w| w.contains("unrecognized encoding name `NOPE-42`")), "{:?}", out.warnings);
    // Shift_JIS is known (through encoding_rs): no warning.
    let out = kaitai_codegen::compile_str(
        "meta: {id: t}\nseq:\n  - id: a\n    type: str\n    size: 2\n    encoding: Shift_JIS",
    )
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

#[test]
fn invalid_case_keys() {
    let sw = |on: &str, key: &str| {
        format!("meta: {{id: t}}\nseq:\n  - {{id: k, {on}}}\n  - id: v\n    type:\n      switch-on: k\n      cases:\n        {key}: u1\n")
    };
    assert_err(&sw("type: u1", "'18446744073709551616'"), "out of range");
    assert_err(&sw("type: u1", "'-k'"), "not a constant");
    assert_err(&sw("type: u1", "'k + 1'"), "does not match");
    assert_err(&sw("size: 2", "'[1, k]'"), "not a byte array");
}

#[test]
fn invalid_types_in_keys() {
    let t = "meta: {id: t}\nseq:\n  - {id: n, type: u1}\n";
    assert_err(&format!("{t}instances:\n  i:\n    io: n\n    pos: 0\n    type: u1\n"), "`io` must be a stream");
    assert_err(&format!("{t}  - id: d\n    size: 1\n    process: xor(1.5)\n"), "xor key must be an integer or bytes");
    assert_err(&format!("{t}  - id: d\n    size: 1\n    process: my_fx(_io)\n"), "custom processor argument");
    assert_err(
        &format!("{t}  - id: c\n    type: child(n)\ntypes:\n  child:\n    params:\n      - {{id: a, type: 'u1[]'}}\n    seq: []\n"),
        "expects an array",
    );
}

#[test]
fn inherited_endianness_without_caller() {
    assert_err(
        "meta: {id: t}\nseq:\n  - {id: c, type: child}\n  - {id: g, type: 'child::grand'}\ntypes:\n  child:\n    meta: {endian: {switch-on: 1, cases: {1: le}}}\n    seq:\n      - {id: g, type: grand}\n    types:\n      grand:\n        seq: [{id: x, type: u2}]\n",
        "computed endianness",
    );
}

#[test]
fn invalid_expressions() {
    let v = |e: &str| {
        format!("meta: {{id: t}}\nseq:\n  - {{id: n, type: u1}}\n  - {{id: s, size: 2, type: str, encoding: UTF-8}}\ninstances:\n  i:\n    value: '{e}'\n")
    };
    for (e, msg) in [
        ("18446744073709551616", "too large"),
        ("[1, [2]]", "arrays must hold"),
        ("f\"{_io}\"", "cannot interpolate"),
        ("n[0]", "cannot index"),
        ("(n + 1)._sizeof", "only supported on fields"),
        ("n.as<s>", "cannot cast"),
        ("_ + 1", "`_` can only be used"),
        ("_index", "only be used inside a repeat"),
        ("_root.foo", "unknown field `foo`"),
        ("i + 1", "recursive"),
    ] {
        assert_err(&v(e), msg);
    }
}

/// Instances that need each other: an error, on a small stack, at once. (Both
/// were reported at the limit of depth: the stack overflowed before it on ARM,
/// and the time doubled at each level.)
#[test]
fn long_chains_and_cycles() {
    let chain = |n: usize, last: &str| {
        let mut s = format!("meta: {{id: t}}\nseq:\n  - {{id: x, type: u1}}\ninstances:\n  v0: {{value: {last}}}\n");
        for i in 1..n {
            s += &format!("  v{i}: {{value: v{} + 1}}\n", i - 1);
        }
        s
    };
    // Used before they are declared, too.
    let reversed = |n: usize| {
        let s = chain(n, "x");
        let (head, list) = s.split_once("instances:\n").unwrap();
        let mut lines: Vec<_> = list.lines().collect();
        lines.reverse();
        format!("{head}instances:\n{}\n", lines.join("\n"))
    };
    let small = |f: &(dyn Fn() + Sync)| {
        std::thread::scope(|s| {
            std::thread::Builder::new().stack_size(1 << 20).spawn_scoped(s, f).unwrap().join().unwrap();
        });
    };
    let start = std::time::Instant::now();
    small(&|| drop(kaitai_codegen::compile_str(&chain(200, "x")).unwrap()));
    small(&|| assert_err(&chain(2, "v1"), "recursive"));
    small(&|| assert_err(&chain(1, "v0 + 1"), "recursive"));
    // Deeper: with the stack that `build.rs` gets.
    kaitai_codegen::build::large_stack(|| {
        assert_err(&chain(200, "v199"), "recursive");
        drop(kaitai_codegen::compile_str(&reversed(30)).unwrap())
    });
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}
