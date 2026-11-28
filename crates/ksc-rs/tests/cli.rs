use std::process::Command;

fn ksc(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_ksc-rs")).args(args).output().expect("run ksc-rs");
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into(),
        String::from_utf8_lossy(&o.stderr).into(),
    )
}

#[test]
fn compiles() {
    let dir = std::env::temp_dir().join(format!("ksc-rs-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ksy = dir.join("t.ksy");
    std::fs::write(
        &ksy,
        "meta: {id: t}\nseq:\n  - id: a\n    type: u1\n  - id: b\n    size: 1\n    encoding: ascii\n    type: str\n",
    )
    .unwrap();
    let ksy = ksy.to_str().unwrap();
    let (code, out, err) = ksc(&[ksy, "--tree"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("pub struct T") && out.contains("fn _tree"));
    assert!(err.contains("warning: ") && err.contains("ASCII"), "{err}");
    let rs = dir.join("t.rs");
    assert_eq!(ksc(&[ksy, "-o", rs.to_str().unwrap(), "-I", "."]).0, 0);
    assert!(std::fs::read_to_string(&rs).unwrap().contains("pub struct T"));
    assert_eq!(ksc(&[ksy, "-o", dir.join("missing/t.rs").to_str().unwrap()]).0, 1);
    let (code, out, _) = ksc(&[ksy, "--mermaid"]);
    assert!(code == 0 && out.starts_with("classDiagram") && out.contains("a : u1"), "{out}");
    assert!(ksc(&[ksy, "--dot"]).1.starts_with("digraph ksy {"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn errors() {
    assert!(ksc(&["--help"]).1.starts_with("usage"));
    assert_eq!(ksc(&[]).0, 2);
    assert_eq!(ksc(&["a.ksy", "b.ksy"]).0, 2);
    let (code, _, err) = ksc(&["/no/such/file.ksy"]);
    assert_eq!(code, 1);
    assert!(err.starts_with("error: "), "{err}");
}
