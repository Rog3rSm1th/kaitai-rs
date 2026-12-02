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
fn identifies_files() {
    let dir = std::env::temp_dir().join(format!("kaitai-cli-id-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, data: &[u8]| {
        let p = dir.join(name);
        std::fs::write(&p, data).unwrap();
        p.to_str().unwrap().to_string()
    };
    let a = write("a.png", &png());
    // A PNG followed by a gzip stream.
    let mut both = png();
    both.extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let b = write("b.bin", &both);
    let text = write("notes.txt", b"one\ntwo\n");
    let xz = write("c", b"\xfd7zXZ\0\0\x04\xe6\xd6\xb4\x46");
    let broken = write("d.png", &png()[..20]);
    let empty = write("e", b"");

    let (code, out, _) = kaitai(&[&a, &b, &text, &xz, &broken, &empty, dir.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    let line = |i: usize| lines[i].split_once("  ").map_or("", |(_, r)| r.trim_start());
    assert_eq!(line(0), "PNG image · 1×1 · RGBA, 8-bit · 45 bytes", "{out}");
    assert_eq!(line(1), "PNG image · 1×1 · RGBA, 8-bit · 65 bytes");
    assert_eq!(lines[2].trim(), "contains gzip at 0x2d → kaitai scan");
    assert_eq!(line(3), "ASCII text · 2 lines · 8 bytes");
    assert_eq!(line(4), "xz compressed data (by signature) · 12 bytes");
    assert_eq!(line(5), "data · 20 bytes");
    assert!(lines[6].trim().starts_with("not a valid png: "), "{out}");
    assert_eq!(line(7), "empty");
    assert_eq!(line(8), "directory");

    let (_, out, _) = kaitai(&["--json", &b]);
    assert!(out.starts_with(r#"[{"file":"#) && out.contains(r#""size":65,"id":"png","label":"PNG image","facts":["1×1","RGBA, 8-bit"],"signature_only":false,"by_extension":false,"errors":[],"inside":[{"offset":45,"id":"gzip"}]}]"#), "{out}");
    assert!(kaitai(&["--color", "always", &a]).1.contains("\x1b["));
    // Forced to a format it is not in.
    assert!(kaitai(&["-f", "gif", &a]).1.contains("not a valid gif: "));
    // A spec of one's own.
    let ksy = write("t.ksy", b"meta: {id: t, endian: be}\nseq:\n  - {id: magic, size: 8}\n  - {id: len, type: u4}\n");
    assert!(kaitai(&["-k", &ksy, &a]).1.contains("t.ksy · 45 bytes"));
    let (code, out, err) = kaitai(&[&a, "/no/such/file"]);
    assert_eq!(code, 1);
    assert!(out.contains("PNG image") && err.contains("cannot read /no/such/file"), "{out}{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn shows_a_tree() {
    let dir = std::env::temp_dir().join(format!("kaitai-cli-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.png");
    std::fs::write(&file, png()).unwrap();
    let f = file.to_str().unwrap();

    let (code, out, _) = kaitai(&["tree", f]);
    assert_eq!(code, 0);
    assert!(out.contains("png - PNG") && out.contains("color_type: truecolor_alpha (6)"), "{out}");
    assert!(kaitai(&["tree", "-o", "-i", "-d", "2", "-a", f]).1.contains("width @0x10..0x14: 1"));
    assert!(kaitai(&["tree", "--json", f]).1.starts_with(r#"{"s":[0,45],"k":"struct","t":"png""#));
    assert!(kaitai(&["tree", "-f", "png", "--color", "always", f]).1.contains("\x1b["));

    // Forced to a format it is not in.
    let (code, _, err) = kaitai(&["tree", "-f", "gif", f]);
    assert_eq!(code, 1);
    assert!(err.contains("not recognized") && err.contains("gif: "), "{err}");
    let other = dir.join("a.unknown");
    std::fs::write(&other, b"nothing").unwrap();
    assert!(kaitai(&["tree", other.to_str().unwrap()]).2.contains("no format matches"));
    // A custom spec, interpreted.
    let ksy = dir.join("t.ksy");
    std::fs::write(&ksy, "meta: {id: t, endian: be}\nseq:\n  - {id: magic, size: 8}\n  - {id: len, type: u4}\n  - {id: rest, size: 100}\n").unwrap();
    let (code, out, err) = kaitai(&["tree", "-k", ksy.to_str().unwrap(), f]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("len: 13 (0xd)") && err.contains("parsing stopped (at offset 0xc, after `len`)"),
        "{out}{err}"
    );
    // A file named like a command.
    std::fs::write(dir.join("tree"), b"x").unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_kaitai")).arg("./tree").current_dir(&dir).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "./tree  ASCII text · 1 line · 1 byte\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn dumps_bytes() {
    let dir = std::env::temp_dir().join(format!("kaitai-cli-hex-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.png");
    let mut data = png();
    data.extend_from_slice(b"trailing");
    std::fs::write(&file, &data).unwrap();
    let f = file.to_str().unwrap();

    let (code, out, _) = kaitai(&["hex", f]);
    assert_eq!(code, 0, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[0].ends_with("(image/png.ksy)"), "{out}");
    assert_eq!(
        lines[1],
        "00000000  89 50 4e 47 0d 0a 1a 0a  00 00 00 0d 49 48 44 52  .PNG........IHDR  magic ihdr_len ihdr_type"
    );
    assert!(lines[2].ends_with("ihdr.width .height .bit_depth .color_type .compression_method +3"), "{out}");
    assert_eq!(lines[5], "45 of 53 bytes described by the spec (84.9%)");
    assert_eq!(lines[6], "not described: 0x2d..0x35 (8 bytes)");
    // A range.
    let (_, out, _) = kaitai(&["hex", "-s", "0x10", "-l", "4", f]);
    assert_eq!(
        out.lines().nth(1),
        Some("00000010  00 00 00 01                                       ....              ihdr.width")
    );
    assert!(kaitai(&["hex", "--json", f])
        .1
        .starts_with(r#"{"size":53,"described":45,"fields":[{"start":0,"end":8,"path":"magic"}"#));
    assert!(kaitai(&["hex", "--color", "always", f]).1.contains("\x1b[36m89\x1b[0m"));
    assert_eq!(kaitai(&["hex", "-s", "x", f]).0, 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn commands_for_agents() {
    let dir = std::env::temp_dir().join(format!("kaitai-cli-agents-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.png");
    std::fs::write(&file, png()).unwrap();
    let f = file.to_str().unwrap();

    // One line per value, paths in full.
    let (code, out, _) = kaitai(&["tree", "--flat", f]);
    assert_eq!(code, 0);
    assert!(out.starts_with("# ") && out.contains("\nihdr.width = 1  [u4be @0x10+4]\n"), "{out}");
    assert!(out.contains("ihdr.color_type = truecolor_alpha (6)  [u1 @0x19+1]") && !out.contains('─'), "{out}");
    // One value.
    assert_eq!(kaitai(&["get", f, "ihdr.width"]).1, "1\n");
    assert_eq!(kaitai(&["get", f, "ihdr.color_type"]).1, "truecolor_alpha\n");
    assert_eq!(kaitai(&["get", f, "chunks.0.type_raw"]), kaitai(&["get", f, "chunks[0].type_raw"]));
    assert_eq!(kaitai(&["get", f, "chunks[0].type_raw"]).1, "49 45 4e 44\n");
    assert!(kaitai(&["get", f, "ihdr"]).1.starts_with("ihdr.width = 1  [u4be @0x10+4]\n"));
    assert_eq!(kaitai(&["get", "--raw", f, "ihdr.width"]).1, "\0\0\0\x01");
    assert_eq!(kaitai(&["get", "--json", f, "ihdr.width"]).1, "{\"s\":[16,20],\"k\":\"int\",\"v\":\"1\"}\n");
    let (code, _, err) = kaitai(&["get", f, "ihdr.colour"]);
    assert_eq!(code, 1);
    assert!(err.contains("no field `colour`; fields: width, height, bit_depth, color_type"), "{err}");
    assert_eq!(kaitai(&["get", f]).0, 2);

    // Specs: errors by line, and where parsing stops.
    let bad = dir.join("bad.ksy");
    std::fs::write(&bad, "meta:\n  id: t\nseq:\n  - id: magic\n    size: 8\n  - id: len\n    type: u4\n").unwrap();
    let (code, out, _) = kaitai(&["check", bad.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(out.contains("bad.ksy:6:3: error: t: seq[1] `len`: `u4` has no endianness"), "{out}");
    let spec = dir.join("t.ksy");
    std::fs::write(&spec, "meta: {id: t, endian: be}\nseq:\n  - {id: magic, size: 8}\n  - {id: len, type: u4}\n  - {id: rest, size: 100}\n").unwrap();
    let (code, out, _) = kaitai(&["check", spec.to_str().unwrap()]);
    assert_eq!((code, out.ends_with("t.ksy: ok\n")), (0, true), "{out}");
    let (code, _, err) = kaitai(&["tree", "--flat", "-k", spec.to_str().unwrap(), f]);
    assert_eq!(code, 1);
    assert!(err.contains("parsing stopped (at offset 0xc, after `len`)"), "{err}");

    let (code, out, _) = kaitai(&["guide"]);
    assert!(code == 0 && out.starts_with("How to study a file with kaitai") && out.contains("kaitai check my.ksy"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn usage() {
    let (code, out, _) = kaitai(&["formats"]);
    assert_eq!(code, 0);
    assert!(out.contains("png ") && out.ends_with("182 formats\n"), "{out}");
    assert!(kaitai(&["--help"]).1.starts_with("usage"));
    let licenses = kaitai(&["licenses"]).1;
    assert!(licenses.contains("image/png.ksy") && licenses.contains("CC0-1.0") && !licenses.contains("GPL"));
    for bad in [
        &[][..],
        &["--nope"],
        &["-f", "no_such_format", "x"],
        &["--color", "pink", "x"],
        &["tree", "-d", "x", "y"],
        &["tree", "a", "b"],
        &["tree"],
        &["-i", "x"],
        &["scan", "--format", "png", "x"],
        &["formats", "x"],
        &["guide", "x"],
        &["get", "a", "b", "c"],
        &["tree", "--raw", "x"],
    ] {
        assert_eq!(kaitai(bad).0, 2, "{bad:?}");
    }
    assert_eq!(kaitai(&["/no/such/file"]).0, 1);
}

/// Every complete spec of docs/writing-ksy.md compiles, with no warning.
#[test]
fn guide_specs_compile() {
    let guide = include_str!("../../../docs/writing-ksy.md");
    let opts = kaitai_codegen::Options {
        import_paths: vec!["/gallery".into()],
        files: kaitai_formats::gallery_files(),
        ..Default::default()
    };
    let mut n = 0;
    for block in guide.split("```yaml\n").skip(1) {
        let spec = block.split("```").next().unwrap();
        if !spec.starts_with("meta:") {
            continue;
        }
        let id = spec.lines().find_map(|l| l.trim().strip_prefix("id: ")).unwrap();
        let out = kaitai_codegen::compile_str_at(spec, std::path::Path::new("/guide/x.ksy"), &opts)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        // Warnings of imported gallery specs are theirs.
        let own: Vec<&String> = out.warnings.iter().filter(|w| w.starts_with(id)).collect();
        assert!(own.is_empty(), "{id}: {own:?}");
        n += 1;
    }
    assert!(n >= 15, "{n} specs");
}

#[test]
fn guide_topics() {
    let (code, out, _) = kaitai(&["guide", "ksy"]);
    assert!(code == 0 && out.starts_with("# Writing a .ksy spec"));
    let (code, out, _) = kaitai(&["guide", "ksy", "repeat"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("## Sequences: repeat") && !out.contains("## Enums"), "{out}");
    // Not in a title: in the text.
    assert!(kaitai(&["guide", "ksy", "pad-right"]).1.contains("## Bytes and strings"));
    let (code, _, err) = kaitai(&["guide", "ksy", "zzzz"]);
    assert!(code == 1 && err.contains("sections: The loop, Skeleton"), "{err}");
}
