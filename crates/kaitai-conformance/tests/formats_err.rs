//! `vendor/kaitai_struct_tests/formats_err`: formats the compiler must
//! reject. Each file starts with the diagnostic the official compiler gives:
//! `error: ...` (kaitai-rs must fail) or `warning: ...` (it must compile and
//! warn). Files without such a header are helpers imported by the others.

use std::path::Path;

#[derive(Debug, PartialEq)]
enum Expect {
    Error,
    Warning,
    Valid,
    /// `# ?`: the expected outcome is undecided upstream.
    Either,
}

fn expectation(src: &str) -> Expect {
    for line in src.lines().take_while(|l| l.starts_with('#')) {
        let l = line.trim_start_matches('#').trim();
        if l == "?" {
            return Expect::Either;
        }
        if l.starts_with("error:") {
            return Expect::Error;
        }
        if l.starts_with("warning:") {
            return Expect::Warning;
        }
    }
    Expect::Valid
}

#[test]
fn invalid_formats_are_rejected() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/kaitai_struct_tests");
    let dir = root.join("formats_err");
    let opts = kaitai_codegen::Options { import_paths: vec![dir.clone(), root.join("formats")], ..Default::default() };
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("formats_err (git submodule update --init)")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "ksy"))
        .collect();
    files.sort();
    assert!(files.len() > 100, "formats_err looks empty");

    let mut problems = Vec::new();
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        let name = f.file_name().unwrap().to_string_lossy();
        let result = kaitai_codegen::compile_str_at(&src, f, &opts);
        match (expectation(&src), result) {
            (Expect::Error, Ok(_)) => problems.push(format!("{name}: accepted, but must be rejected")),
            (Expect::Warning, Ok(out)) if out.warnings.is_empty() => {
                problems.push(format!("{name}: compiled without the expected warning"))
            }
            (Expect::Warning | Expect::Valid, Err(e)) => problems.push(format!("{name}: rejected: {e}")),
            _ => {}
        }
    }
    assert!(problems.is_empty(), "{} problem(s):\n{}", problems.len(), problems.join("\n"));
}
