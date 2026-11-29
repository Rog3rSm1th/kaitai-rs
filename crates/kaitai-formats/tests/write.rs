//! Serialization of real files (`tests/samples`, made by other tools):
//! rewritten byte for byte. Only with `KAITAI_WRITE=1` (see CI).

use kaitai_formats::{find, tree_diff};
use kaitai_rt::tree::{Ctx, Value};

/// (file, format)
const SAMPLES: &[(&str, &str)] = &[
    ("rgb.png", "png"),
    ("palette.png", "png"),
    ("animated.gif", "gif"),
    ("photo.jpg", "jpeg"),
    ("rgb.bmp", "bmp"),
    ("palette.bmp", "bmp"),
    ("icon.ico", "ico"),
    ("photo.webp", "webp"),
    ("srgb.icc", "icc_4"),
    ("tone.wav", "wav"),
    ("tone.ogg", "ogg"),
    ("tone_v3.mp3", "id3v2_3"),
    ("tone_v4.mp3", "id3v2_4"),
    ("text.gz", "gzip"),
    ("files.zip", "zip"),
    ("catalog.mo", "gettext_mo"),
    ("Sample.class", "java_class"),
    ("font.ttf", "ttf"),
    ("library.so", "elf"),
    ("object.o", "elf"),
];

fn dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples")
}

/// Positions in the file do not matter, values do.
fn strip(v: &mut Value) {
    match v {
        Value::Struct(s) => {
            s.span = None;
            for f in &mut s.fields {
                f.span = None;
                strip(&mut f.value);
            }
        }
        Value::List(items) => items.iter_mut().for_each(strip),
        _ => {}
    }
}

fn tree(id: &str, data: &[u8]) -> Value {
    let mut ctx = Ctx { instances: true, max_bytes: usize::MAX, ..Ctx::default() };
    let mut t = (find(id).unwrap().parse)(data, &mut ctx).unwrap_or_else(|e| panic!("{id}: {e}"));
    strip(&mut t);
    t
}

#[test]
fn every_sample_is_listed() {
    let mut files: Vec<_> = std::fs::read_dir(dir()).unwrap().map(|e| e.unwrap().file_name()).collect();
    files.retain(|f| f != "generate.py");
    files.sort();
    let mut listed: Vec<_> = SAMPLES.iter().map(|s| std::ffi::OsString::from(s.0)).collect();
    listed.sort();
    assert_eq!(files, listed);
    for (file, id) in SAMPLES {
        tree(id, &std::fs::read(dir().join(file)).unwrap());
    }
}

#[test]
fn rewritten_byte_for_byte() {
    let mut failures = Vec::new();
    for (file, id) in SAMPLES {
        let Some(write) = find(id).unwrap().write else {
            assert!(std::env::var_os("KAITAI_WRITE").is_none(), "built without KAITAI_WRITE");
            return;
        };
        let data = std::fs::read(dir().join(file)).unwrap();
        match write(&data, &data) {
            Ok(b) if b == data => {}
            Ok(b) => {
                let at = b.iter().zip(&data).position(|(x, y)| x != y);
                failures.push(format!("{file}: {} bytes for {}, first difference: {at:?}", b.len(), data.len()));
            }
            Err(e) => failures.push(format!("{file}: {e}")),
        }
        // The values come from the object, not from the original.
        match write(&data, &vec![0; data.len()]) {
            Ok(b) => failures.extend(tree_diff(&tree(id, &data), &tree(id, &b), file)),
            Err(e) => failures.push(format!("{file}, over zeros: {e}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
