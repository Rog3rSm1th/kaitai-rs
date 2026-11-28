use std::process::Command;

fn kaitai(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_kaitai")).args(args).env("NO_COLOR", "1").output().expect("run kaitai");
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into(),
        String::from_utf8_lossy(&o.stderr).into(),
    )
}

/// A minimal PNG (1x1, no image data).
fn png() -> Vec<u8> {
    let mut d = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13];
    d.extend_from_slice(b"IHDR");
    d.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0, 0, 0, 0]);
    d.extend_from_slice(&[0, 0, 0, 0]);
    d.extend_from_slice(b"IEND");
    d.extend_from_slice(&[0, 0, 0, 0]);
    d
}

#[test]
fn views_a_file() {
    let dir = std::env::temp_dir().join(format!("kaitai-cli-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.png");
    std::fs::write(&file, png()).unwrap();
    let f = file.to_str().unwrap();

    let (code, out, _) = kaitai(&[f]);
    assert_eq!(code, 0);
    assert!(out.contains("png - PNG") && out.contains("color_type: truecolor_alpha (6)"), "{out}");
    assert!(kaitai(&["-o", "-i", "-d", "2", "-a", f]).1.contains("width @0x10..0x14: 1"));
    assert!(kaitai(&["--json", f]).1.starts_with(r#"{"s":[0,45],"k":"struct","t":"png""#));
    assert!(kaitai(&["--check", f]).1.ends_with(": OK\n"));
    assert!(kaitai(&["-f", "png", "--color", "always", f]).1.contains("\x1b["));

    // Forced to a format it is not in.
    let (code, _, err) = kaitai(&["-f", "gif", f]);
    assert_eq!(code, 1);
    assert!(err.contains("not recognized") && err.contains("gif: "), "{err}");
    let other = dir.join("a.unknown");
    std::fs::write(&other, b"nothing").unwrap();
    assert!(kaitai(&[other.to_str().unwrap()]).2.contains("no format matches"));
    // A custom spec, interpreted.
    let ksy = dir.join("t.ksy");
    std::fs::write(&ksy, "meta: {id: t, endian: be}\nseq:\n  - {id: magic, size: 8}\n  - {id: len, type: u4}\n  - {id: rest, size: 100}\n").unwrap();
    let (code, out, err) = kaitai(&["-k", ksy.to_str().unwrap(), f]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("len: 13 (0xd)") && err.contains("parsing stopped (at offset 0xc)"), "{out}{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn usage() {
    let (code, out, _) = kaitai(&["--list"]);
    assert_eq!(code, 0);
    assert!(out.contains("png ") && out.ends_with("182 formats\n"), "{out}");
    assert!(kaitai(&["--help"]).1.starts_with("usage"));
    let licenses = kaitai(&["--licenses"]).1;
    assert!(licenses.contains("image/png.ksy") && licenses.contains("CC0-1.0") && !licenses.contains("GPL"));
    for bad in [
        &[][..],
        &["--nope"],
        &["-f", "no_such_format", "x"],
        &["--color", "pink", "x"],
        &["-d", "x", "y"],
        &["a", "b"],
    ] {
        assert_eq!(kaitai(bad).0, 2, "{bad:?}");
    }
    assert_eq!(kaitai(&["/no/such/file"]).0, 1);
}
