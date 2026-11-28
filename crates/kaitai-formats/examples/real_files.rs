//! Parses real files found on this machine with some gallery formats, and
//! evaluates every instance of the result, recursively:
//! `cargo run --release -p kaitai-formats --example real_files [max-per-format]`.
//!
//! A file rejected on its signature (bad magic near offset 0) is just not in
//! that format and is counted apart; any other error is reported.
//! `KAITAI_FILES=<format>` prints the status of every file of one format.
//! `KAITAI_INTERP=1` also parses each file with the `.ksy` interpreter and
//! compares its tree with the compiled parser's. With the gallery built with
//! `KAITAI_WRITE=1`, each file is also written back and parsed again: the
//! trees must be equal.

use std::path::{Path, PathBuf};

use kaitai_rt::tree::{Ctx, Value};
use kaitai_rt::Error;

/// (format, file extensions)
const FORMATS: &[(&str, &[&str])] = &[
    ("png", &["png"]),
    ("gif", &["gif"]),
    ("jpeg", &["jpg", "jpeg"]),
    ("bmp", &["bmp"]),
    ("ico", &["ico"]),
    ("wav", &["wav"]),
    ("ogg", &["ogg", "oga"]),
    ("ttf", &["ttf", "otf"]),
    ("icc_4", &["icc", "icm"]),
    ("gettext_mo", &["mo"]),
    ("gzip", &["gz", "svgz"]),
    ("zip", &["zip", "jar", "whl"]),
    ("java_class", &["class"]),
    ("sqlite3", &["sqlite", "db"]),
    ("elf", &["so"]),
    ("id3v2", &["mp3"]),
    ("webp", &["webp"]),
];

thread_local! {
    /// Write round trips of the current format, by outcome.
    static WRITES: std::cell::RefCell<std::collections::BTreeMap<&'static str, usize>> = Default::default();
}

fn strip_spans(v: &mut Value) {
    match v {
        Value::Struct(s) => {
            s.span = None;
            for f in &mut s.fields {
                f.span = None;
                strip_spans(&mut f.value);
            }
        }
        Value::List(l) => l.iter_mut().for_each(strip_spans),
        _ => {}
    }
}

/// The first instance error in a tree.
fn first_error(v: &Value) -> Option<&str> {
    match v {
        Value::Error(e) => Some(e),
        Value::Struct(s) => s.fields.iter().find_map(|f| first_error(&f.value)),
        Value::List(l) => l.iter().find_map(first_error),
        _ => None,
    }
}

fn find_files(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>, max: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if out.len() >= max {
            return;
        }
        if p.is_symlink() {
            continue;
        } else if p.is_dir() {
            find_files(&p, exts, out, max);
        } else if p.extension().is_some_and(|x| exts.contains(&x.to_string_lossy().to_ascii_lowercase().as_str())) {
            out.push(p);
        }
    }
}

fn ctx() -> Ctx {
    Ctx { instances: true, depth: 48, max_bytes: 0, max_nodes: 200_000, ..Ctx::default() }
}

/// Where the interpreter's tree differs from `tree`.
fn interp_diff(id: &str, data: &[u8], tree: &Value) -> Option<String> {
    let gallery = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/kaitai_struct_formats");
    let ksy = gallery.join(kaitai_formats::find(id)?.path);
    let src = std::fs::read_to_string(&ksy).ok()?;
    let opts = kaitai_codegen::Options { import_paths: vec![gallery], ..Default::default() };
    let mut c = ctx();
    match kaitai_codegen::interpret(&src, Some(&ksy), data, &opts, &mut c) {
        Err(e) => Some(format!("spec: {e}")),
        Ok(out) => match out.error {
            Some(e) => Some(format!("parse: {e}")),
            None => kaitai_formats::tree_diff(tree, &out.tree, id),
        },
    }
}

/// Parses with format `id` and evaluates every instance.
fn check(id: &str, data: &[u8]) -> Result<Result<(), String>, Error> {
    // ID3v2 tags: the format depends on the version byte.
    let id = match (id, data.get(3)) {
        ("id3v2", Some(3)) => "id3v2_3",
        ("id3v2", Some(4)) => "id3v2_4",
        ("id3v2", _) => return Err(Error::ContentsMismatch { pos: 0, expected: b"ID3", actual: Vec::new() }),
        _ => id,
    };
    let format = kaitai_formats::find(id).expect("known format");
    let tree = (format.parse)(data, &mut ctx())?;
    if let Some(e) = first_error(&tree) {
        return Ok(Err(e.to_string()));
    }
    if let Some(write) = format.write {
        let full = || Ctx { instances: false, max_bytes: usize::MAX, ..ctx() };
        let mut before = (format.parse)(data, &mut full())?;
        let consumed = match &before {
            Value::Struct(s) => s.span.map_or(data.len(), |(_, end)| end),
            _ => data.len(),
        };
        let outcome = match write(data) {
            Ok(bytes) if bytes == data[..consumed] => "exact",
            Ok(bytes) => {
                // Bytes the object does not hold (unread bits, padding, data
                // after the parsed fields) are lost: the object must not be.
                let mut after = match (format.parse)(&bytes, &mut full()) {
                    Ok(t) => t,
                    Err(e) => return Ok(Err(format!("written bytes do not parse: {e}"))),
                };
                strip_spans(&mut before);
                strip_spans(&mut after);
                if let Some(d) = kaitai_formats::tree_diff(&before, &after, id) {
                    return Ok(Err(format!("write round trip: {d}")));
                }
                "lossy"
            }
            Err(Error::WriteUnsupported(_)) => "unsupported",
            Err(e) => return Ok(Err(format!("write: {e}"))),
        };
        WRITES.with(|w| *w.borrow_mut().entry(outcome).or_insert(0) += 1);
    }
    if std::env::var_os("KAITAI_INTERP").is_some() {
        if let Some(d) = interp_diff(id, data, &tree) {
            return Ok(Err(format!("interpreter differs: {d}")));
        }
    }
    Ok(Ok(()))
}

fn main() {
    // Deep recursive instances need more than the default stack.
    let code = std::thread::Builder::new().stack_size(1 << 30).spawn(run).expect("spawn").join().expect("thread");
    std::process::exit(code);
}

fn run() -> i32 {
    let max: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(300);
    let verbose = std::env::var("KAITAI_FILES").ok();
    let mut total_fail = 0;
    for &(id, exts) in FORMATS {
        if verbose.as_deref().is_some_and(|v| v != id) {
            continue;
        }
        let mut files = Vec::new();
        for r in ["/usr/share", "/usr/lib", "/etc", "/var/cache", "/home"] {
            find_files(Path::new(r), exts, &mut files, max);
        }
        let (mut ok, mut other, mut fails, mut inst_fails) = (0, 0, Vec::new(), Vec::new());
        for f in &files {
            let Ok(data) = std::fs::read(f) else { continue };
            if data.len() > 64 << 20 {
                continue;
            }
            let r = check(id, &data);
            if verbose.is_some() {
                match &r {
                    Ok(Ok(())) => println!("FILE\tok\t{}", f.display()),
                    Err(e) => println!("FILE\terr\t{}\t{e}", f.display()),
                    Ok(Err(e)) => println!("FILE\tinst\t{}\t{e}", f.display()),
                }
            }
            match r {
                Ok(Ok(())) => ok += 1,
                // Rejected on the signature: not a file of this format.
                Err(Error::ContentsMismatch { pos: 0..=8, .. } | Error::ValidationFailed { .. }) => other += 1,
                Err(e) => fails.push(format!("{}: {e}", f.display())),
                Ok(Err(e)) => inst_fails.push(format!("{}: {e}", f.display())),
            }
        }
        total_fail += fails.len() + inst_fails.len();
        let writes = WRITES.with(|w| std::mem::take(&mut *w.borrow_mut()));
        let writes = if writes.is_empty() {
            String::new()
        } else {
            let parts: Vec<String> = writes.iter().map(|(k, n)| format!("{n} {k}")).collect();
            format!("  writes: {}", parts.join(", "))
        };
        println!(
            "{id:<12} {ok:>4} ok  {:>4} parse errors  {:>4} instance errors  {other:>4} other formats{writes}",
            fails.len(),
            inst_fails.len()
        );
        for f in fails.iter().take(3) {
            println!("    parse: {f}");
        }
        for f in inst_fails.iter().take(3) {
            println!("    instance: {f}");
        }
    }
    i32::from(total_fail != 0)
}
