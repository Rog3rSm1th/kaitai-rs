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
/// CRC-32 (that of PNG), big endian.
fn crc(b: &[u8]) -> [u8; 4] {
    let mut c = !0u32;
    for &x in b {
        c ^= u32::from(x);
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    (!c).to_be_bytes()
}

fn png() -> Vec<u8> {
    let mut d = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13];
    let ihdr = [&b"IHDR"[..], &[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]].concat();
    d.extend_from_slice(&ihdr);
    d.extend_from_slice(&crc(&ihdr));
    d.extend_from_slice(&[0, 0, 0, 0]);
    d.extend_from_slice(b"IEND");
    d.extend_from_slice(&crc(b"IEND"));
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
    assert!(out.starts_with(r#"[{"file":"#) && out.contains(r#""size":65,"id":"png","label":"PNG image","facts":["1×1","RGBA, 8-bit"],"signature_only":false,"by_extension":false,"bad_checksums":[],"errors":[],"inside":[{"offset":45,"id":"gzip"}]}]"#), "{out}");
    assert!(kaitai(&["--color", "always", &a]).1.contains("\x1b["));
    // Forced to a format it is not in.
    assert!(kaitai(&["-f", "gif", &a]).1.contains("not a valid gif: "));
    // A wrong checksum is told, with the right bytes.
    let mut bad = png();
    bad[29] ^= 0xff;
    let bad = write("bad.png", &bad);
    let out = kaitai(&[&bad]).1;
    assert!(out.contains("wrong CRC of IHDR at 0x1d (should be "), "{out}");
    // A spec of one's own.
    let ksy = write("t.ksy", b"meta: {id: t, endian: be}\nseq:\n  - {id: magic, size: 8}\n  - {id: len, type: u4}\n");
    assert!(kaitai(&["-k", &ksy, &a]).1.contains("t.ksy · 26.7% described · 45 bytes"));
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
    assert!(lines[2].ends_with("ihdr.width .height .bit_depth .color_type .compression_method +3 more (-a)"), "{out}");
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

    // Instances read from the data have their type.
    let inst = dir.join("i.ksy");
    std::fs::write(&inst, "meta: {id: i, endian: be}\ninstances:\n  width: {pos: 16, type: u4}\n").unwrap();
    assert_eq!(
        kaitai(&["tree", "--flat", "-i", "-k", inst.to_str().unwrap(), f]).1.lines().nth(1),
        Some("width = 1  [u4be @0x10+4 instance]")
    );
    // A trailing checksum is told.
    let mut summed = b"SUM0 some data here".to_vec();
    let crc = {
        let mut c = !0u32;
        for &b in &summed {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    };
    summed.extend_from_slice(&crc.to_le_bytes());
    let sf = dir.join("summed.bin");
    std::fs::write(&sf, &summed).unwrap();
    let (_, out, _) = kaitai(&[sf.to_str().unwrap()]);
    assert!(out.contains("data · ends with the CRC-32 (le) of 0x0..0x13 · 23 bytes"), "{out}");
    assert!(kaitai(&["hex", sf.to_str().unwrap()]).1.ends_with("the last 4 bytes are the CRC-32 (le) of 0x0..0x13\n"));
    // A stream found inside is also extracted inflated.
    let mut z = vec![0x55; 16];
    z.extend_from_slice(&[0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x06, 0x2c, 0x02, 0x15]);
    z.extend_from_slice(&[0x55; 16]);
    let zf = dir.join("z.bin");
    std::fs::write(&zf, &z).unwrap();
    let out_dir = dir.join("x");
    let (code, _, err) = kaitai(&["scan", "-x", out_dir.to_str().unwrap(), zf.to_str().unwrap()]);
    assert!(code == 0 && err.contains("2 files written") && err.contains("10.inflated"), "{err}");
    assert_eq!(std::fs::read(out_dir.join("10.inflated")).unwrap(), b"hello");
    assert_eq!(std::fs::read(out_dir.join("10.zlib")).unwrap().len(), 13);

    // Leads in raw bytes, and samples compared.
    let raw = dir.join("raw.bin");
    std::fs::write(&raw, b"MAG1\x07example\0\0\0\0\0\0\0\0\0\0").unwrap();
    let out = kaitai(&["hints", raw.to_str().unwrap()]).1;
    assert!(out.contains("0x4: u1 7, then \"example\"") && out.contains("10 × 0x00"), "{out}");
    let raw2 = dir.join("raw2.bin");
    std::fs::write(&raw2, b"MAG1\x05hello\0\0").unwrap();
    let (code, out, _) = kaitai(&["diff", raw.to_str().unwrap(), raw2.to_str().unwrap()]);
    assert!(code == 0 && out.contains("same in all: 0x0..0x4 \"MAG1\""), "{out}");
    assert_eq!(kaitai(&["diff", raw.to_str().unwrap()]).0, 2);
    let (code, out, _) = kaitai(&["study", raw.to_str().unwrap(), raw2.to_str().unwrap()]);
    assert_eq!(code, 0);
    for part in [
        "== what they are",
        "== what they share",
        "same in all: 0x0..0x4 \"MAG1\"",
        "== leads in",
        "u1 7, then \"example\"",
    ] {
        assert!(out.contains(part), "{part:?} not in\n{out}");
    }

    // Options before the command.
    assert_eq!(
        kaitai(&["--color", "never", "diff", raw.to_str().unwrap(), raw2.to_str().unwrap()]).1,
        kaitai(&["diff", "--color", "never", raw.to_str().unwrap(), raw2.to_str().unwrap()]).1
    );
    assert_eq!(kaitai(&["--json", "get", f, "ihdr.width"]).0, 0);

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

/// The two helps: short for people, complete for agents.
#[test]
fn helps() {
    let (code, main, _) = kaitai(&["--help"]);
    assert!(code == 0 && main.lines().count() < 30 && main.contains("kaitai agent"), "{main}");
    let (code, agent, _) = kaitai(&["agent"]);
    assert_eq!(code, 0);
    // Every option the CLI takes is in the reference.
    let src = include_str!("../src/main.rs");
    let parse = &src[src.find("fn parse_args").unwrap()..src.find("/// The words that name a command").unwrap()];
    let mut options = 0;
    for part in parse.split('"').skip(1).step_by(2) {
        if part.starts_with('-') && part.len() > 1 && part != "--" && !part.contains(' ') {
            assert!(agent.contains(part), "`{part}` is not in `kaitai agent`");
            options += 1;
        }
    }
    assert!(options > 30, "{options}");
    for part in ["Exit codes", "Output formats", "not described: 0xA..0xB", "\"s\": [start, end]"] {
        assert!(agent.contains(part), "{part:?} not in `kaitai agent`");
    }
    // Each command has its own help, which is also in the reference.
    for cmd in [
        "tree", "hex", "peek", "find", "diff", "study", "hints", "get", "scan", "check", "guide", "formats",
        "licenses", "agent",
    ] {
        let (code, out, _) = kaitai(&[cmd, "--help"]);
        assert!(code == 0 && out.starts_with(&format!("kaitai {cmd}")), "{cmd}: {out}");
        assert!(agent.contains(out.split("\noptions of every command").next().unwrap()), "{cmd}");
        assert_eq!(kaitai(&["--help", cmd]).1, out);
    }
    assert!(kaitai(&["x.bin", "--help"]).1.starts_with("usage"));
    assert_eq!(kaitai(&["agent", "x"]).0, 2);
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
    // The words one would use.
    assert!(kaitai(&["guide", "ksy", "array"]).1.starts_with("## Sequences: repeat"));
    assert!(kaitai(&["guide", "ksy", "endianness"]).1.starts_with("## meta"));
    assert!(kaitai(&["guide", "ksy", "offset"]).1.starts_with("## Instances"));
    // Not in a title: in the text.
    assert!(kaitai(&["guide", "ksy", "pad-right"]).1.contains("## Bytes and strings"));
    let (code, _, err) = kaitai(&["guide", "ksy", "zzzz"]);
    assert!(code == 1 && err.contains("sections: The loop, Skeleton"), "{err}");
}

/// Known formats: what needs a parent (ELF section names), zip entries,
/// what instances hide.
#[test]
fn known_formats() {
    let samples = concat!(env!("CARGO_MANIFEST_DIR"), "/../kaitai-formats/tests/samples/");
    let elf = format!("{samples}library.so");
    assert_eq!(kaitai(&["get", &elf, "header.section_headers.5.name"]).1, ".text\n");
    assert_eq!(kaitai(&["get", &elf, "header.section_headers[name=.text].ofs_body"]).1, "1024\n");
    assert!(!kaitai(&["tree", "--flat", "-i", &elf]).1.contains("not evaluated"));
    let zip = format!("{samples}files.zip");
    let (code, out, _) = kaitai(&["get", "--inflate", &zip, "sections.1.body.body"]);
    assert!(code == 0 && out.starts_with("kaitai-rs sample text"), "{out}");
    assert_eq!(kaitai(&["get", "--inflate", &zip, "sections.0.magic"]).0, 1);
    let wav = format!("{samples}tone.wav");
    assert!(kaitai(&["tree", &wav]).1.ends_with("are left out: -i shows them)\n"));
    assert!(!kaitai(&["tree", "-i", &wav]).1.contains("left out"));
    assert_eq!(kaitai(&["get", &format!("{samples}rgb.png"), "chunks[type=iend].len"]).1, "0\n");

    // Where a value is, and the field there.
    let (code, out, _) = kaitai(&["find", &wav, "8000"]);
    assert_eq!(code, 0);
    assert!(out.contains("0x18: u2le at 0x18, u4le at 0x18  → subchunks[0].chunk_data.n_samples_per_sec"), "{out}");
    assert!(kaitai(&["find", &zip, "stored.txt"]).1.contains("→ sections[0].body.header.file_name"));
    assert!(kaitai(&["find", "--bytes", &zip, "50 4b 03 04"]).1.contains("found 2 times"));
    assert_eq!(kaitai(&["find", &zip]).0, 2);
    // A part of a file, with offsets of the file: a zip after a PNG.
    let dir = std::env::temp_dir().join(format!("kaitai-cli-at-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let both = dir.join("both.png");
    let mut data = std::fs::read(format!("{samples}rgb.png")).unwrap();
    let at = data.len();
    data.extend(std::fs::read(&zip).unwrap());
    std::fs::write(&both, &data).unwrap();
    let b = both.to_str().unwrap();
    let out = kaitai(&["tree", "--flat", "-f", "zip", "--at", &at.to_string(), b]).1;
    assert!(out.contains(&format!("sections[0].magic = 50 4b (2 bytes)  [bytes @{at:#x}+2]")), "{out}");
    assert!(kaitai(&["get", "-f", "zip", "--at", &at.to_string(), b, "sections.0.body.header.file_name"])
        .1
        .contains("stored.txt"));
    assert_eq!(kaitai(&["tree", "--at", "99999", b]).0, 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sets_compares_and_audits() {
    let dir = std::env::temp_dir().join(format!("kaitai-cli-set-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
    std::fs::write(path("a.png"), png()).unwrap();

    // set: encoded in place, the CRC of IHDR updated, read back.
    let (code, out, err) =
        kaitai(&["set", &path("a.png"), "ihdr.width=0x102", "ihdr.height=3", "--out", &path("b.png")]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("set ihdr.width: 1 → 258  [@0x10+4]\n"), "{out}");
    assert!(out.contains("updated CRC of IHDR at 0x1d"), "{out}");
    assert_eq!(kaitai(&["get", &path("b.png"), "ihdr.width"]).1, "258\n");
    assert_eq!(kaitai(&[&path("b.png")]).0, 0);
    let (_, json, _) = kaitai(&["set", "--json", &path("a.png"), "ihdr.width=2", "--out", &path("c.png")]);
    assert!(json.contains(r#""set":[{"path":"ihdr.width","old":"1","new":"2","at":[16,20]}],"lengths":[],"fixed":[{"offset":29,"len":4,"what":"CRC of IHDR"}]"#), "{json}");

    // Refused, nothing written: too large, not a scalar, no --out.
    let (code, _, err) = kaitai(&["set", &path("a.png"), "ihdr.bit_depth=300", "--out", &path("x.png")]);
    assert_eq!(code, 1);
    assert!(err.contains("u1 holds 0 to 255, not 300; nothing written"), "{err}");
    assert!(!dir.join("x.png").exists());
    assert_eq!(kaitai(&["set", &path("a.png"), "magic=1", "--out", &path("x.png")]).0, 1);
    assert_eq!(kaitai(&["set", &path("a.png"), "ihdr.width=2"]).0, 2);

    // A size: what it measures would move.
    std::fs::write(path("s.bin"), [3, b'a', b'b', b'c', 9]).unwrap();
    std::fs::write(
        path("s.ksy"),
        "meta: {id: s}\nseq:\n  - {id: len, type: u1}\n  - {id: body, size: len}\n  - {id: tail, type: u1}\n",
    )
    .unwrap();
    let (code, _, err) = kaitai(&["set", &path("s.bin"), "len=2", "-k", &path("s.ksy"), "--out", &path("x.bin")]);
    assert_eq!(code, 1);
    assert!(err.contains("this changes how the file reads: `body` would read"), "{err}");
    assert!(!dir.join("x.bin").exists());

    // Texts of another length: the length measuring them follows; a text of
    // fixed size keeps its padding; no room: refused.
    std::fs::write(path("t.ksy"), "meta: {id: t}\nseq:\n  - {id: len, type: u1}\n  - {id: name, type: str, size: len, encoding: UTF-8}\n  - {id: tag, type: str, size: 4, pad-right: 0, encoding: ASCII}\n").unwrap();
    std::fs::write(path("t.bin"), b"\x03abcab\0\0").unwrap();
    let (code, out, err) =
        kaitai(&["set", &path("t.bin"), "name=héllo", "tag=xyz", "-k", &path("t.ksy"), "--out", &path("t2.bin")]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("updated len: 3 → 6 (the length of the text)"), "{out}");
    assert_eq!(std::fs::read(path("t2.bin")).unwrap(), "\x06héllo".bytes().chain(*b"xyz\0").collect::<Vec<u8>>());
    let (code, _, err) = kaitai(&["set", &path("t.bin"), "tag=abcde", "-k", &path("t.ksy"), "--out", &path("x.bin")]);
    assert_eq!(code, 1);
    assert!(err.contains("`tag` takes another number of bytes"), "{err}");

    // compare: field by field.
    let (code, out, _) = kaitai(&["compare", &path("a.png"), &path("b.png")]);
    assert_eq!(code, 0);
    let lines: Vec<&str> = out.lines().skip(1).collect();
    assert_eq!(lines[0], "~ ihdr.width: 1 → 258  [@0x10+4]", "{out}");
    assert!(out.lines().next().unwrap().ends_with("(png): 3 changed, 0 added, 0 removed"), "{out}");
    assert!(kaitai(&["compare", "--json", &path("a.png"), &path("a.png")])
        .1
        .contains(r#""changed":0,"added":0,"removed":0,"changes":[]"#));

    // audit: appended data, then a directory.
    let mut hidden = png();
    hidden.extend_from_slice(b"some text appended after the image");
    std::fs::write(path("hidden.png"), &hidden).unwrap();
    let (code, out, _) = kaitai(&["audit", &path("a.png"), &path("hidden.png")]);
    assert_eq!(code, 0);
    assert!(out.contains("png · 100% read by fields · clean"), "{out}");
    assert!(
        out.contains("0x2d..0x4f  34 bytes  after the end of png: text \"some text appended after the image\""),
        "{out}"
    );
    assert!(out.ends_with("2 files: 1 clean, 1 hidden data\n"), "{out}");
    let (_, json, _) = kaitai(&["audit", "--json", &dir.to_string_lossy()]);
    assert!(
        json.contains(r#""verdict":"hidden data","regions":[{"start":45,"end":79,"place":"after the end of png""#),
        "{json}"
    );
    assert!(json.contains(r#""verdict":"not parsed""#), "{json}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn queries_files() {
    let dir = std::env::temp_dir().join(format!("kaitai-cli-query-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
    // As the directory walk gives it (with `\` on Windows).
    let big = dir.join("sub").join("big.png").to_string_lossy().into_owned();
    std::fs::write(path("a.png"), png()).unwrap();
    std::fs::write(path("notes.txt"), "not a png").unwrap();
    assert_eq!(kaitai(&["set", &path("a.png"), "ihdr.width=5000", "--out", &big]).0, 0);
    let d = dir.to_string_lossy().into_owned();

    let (code, out, err) =
        kaitai(&["query", &d, "--where", "png: ihdr.width > 4000", "--show", "ihdr.width, _io.size"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, format!("{}  png  ihdr.width=5000  _io.size=45\n", big));
    assert!(err.contains("1 of 2 png files match (3 files read)"), "{err}");
    let (_, json, _) = kaitai(&["query", "--json", &d, "-w", "ihdr.width < 2"]);
    assert_eq!(json, format!("[{{\"file\":{:?},\"format\":\"png\",\"values\":{{}}}}]\n", path("a.png")));

    // A wrong field is told; a condition that is not true or false is a usage error.
    let (code, out, err) = kaitai(&["query", &d, "-w", "png: ihdr.widht > 1"]);
    assert_eq!((code, out.as_str()), (0, ""));
    assert!(err.contains("cannot be evaluated on 2 of them: no field `widht` in"), "{err}");
    assert_eq!(kaitai(&["query", &d, "-w", "ihdr.width"]).0, 2);
    assert_eq!(kaitai(&["query", &d]).0, 2);
    assert_eq!(kaitai(&["query", &d, "-w", "nope: x"]).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn redacts_metadata() {
    let dir = std::env::temp_dir().join(format!("kaitai-cli-redact-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
    // A tEXt chunk after IHDR (which ends at 33).
    let mut data = png();
    let body = b"tEXtAuthor\0Alice";
    let mut chunk = (body.len() as u32 - 4).to_be_bytes().to_vec();
    chunk.extend_from_slice(body);
    chunk.extend_from_slice(&crc(body));
    data.splice(33..33, chunk);
    std::fs::write(path("a.png"), &data).unwrap();

    let (code, out, err) = kaitai(&["redact", &path("a.png"), "--out", &path("b.png")]);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.starts_with("removed chunks[0]: text (author, comment, software...) (chunk tEXt)  [@0x21+24]\n"),
        "{out}"
    );
    assert_eq!(std::fs::read(path("b.png")).unwrap(), png());
    // Nothing left: the same file.
    let (_, out, _) = kaitai(&["redact", &path("b.png"), "--dry-run"]);
    assert_eq!(out, "no metadata found\nnothing written (--dry-run)\n");
    let (_, json, _) = kaitai(&["redact", "--json", "-n", &path("a.png")]);
    assert!(json.contains(r#""out":null,"removed":[{"path":"chunks[0]","what":"text"#), "{json}");
    assert!(json.contains(r#""at":[33,57]}],"bytes_removed":24"#), "{json}");
    // No --out; a format it does not know.
    assert_eq!(kaitai(&["redact", &path("a.png")]).0, 2);
    std::fs::write(path("x.gz"), [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
    let (code, _, err) = kaitai(&["redact", &path("x.gz"), "--out", &path("y.gz")]);
    assert_eq!(code, 1);
    assert!(err.contains("redact knows where png, jpeg, gif, webp files keep metadata, not gzip files"), "{err}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn documents_specs() {
    let (code, out, _) = kaitai(&["doc", "gzip"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("# `gzip`\n\nlittle endian · files: gz.\n"), "{out}");
    assert!(out.contains("| 0x4 | 4 | `mod_time` | u4le |"), "{out}");
    assert!(out.contains("|             magic             |compression_me…|     flags     |\n"), "{out}");
    let (code, _, err) = kaitai(&["doc", "no-such.ksy"]);
    assert_eq!(code, 1);
    assert!(err.contains("cannot read no-such.ksy"), "{err}");
}
