//! Parses real files found on this machine with the gallery formats:
//! `cargo run --release -p kaitai-gallery --example real_files [max-per-format]`.
//!
//! Each parsed object is then walked: every instance is read, recursively
//! (the gallery is compiled with `Options::walk`).
//!
//! A file rejected on its signature (bad magic at offset 0) is just not in
//! that format and is counted apart; any other error is reported.
//! `KAITAI_FILES=<format>` prints the status of every file of one format.

use std::path::{Path, PathBuf};

use kaitai_gallery as g;
use kaitai_rt::Error;

/// Parsing error, or error while reading the instances.
enum Failure {
    Parse(Error),
    Instance(Error),
}

type Parser = fn(&[u8]) -> Result<(), Failure>;

/// Objects walked per file at most, and maximum depth (recursive instances).
const BUDGET: (u64, u32) = (200_000, 48);

macro_rules! parser {
    ($m:ident :: $t:ident) => {
        (|d: &[u8]| {
            let v = g::$m::$t::parse(d).map_err(Failure::Parse)?;
            v._walk(&mut BUDGET.clone()).map_err(Failure::Instance)
        }) as Parser
    };
}

/// ID3v2 tags: the format depends on the version byte.
fn id3(d: &[u8]) -> Result<(), Failure> {
    match d.get(3) {
        Some(3) => parser!(id3v2_3::Id3v23)(d),
        Some(4) => parser!(id3v2_4::Id3v24)(d),
        // ID3v2.2, or no tag: not in these formats.
        _ => Err(Failure::Parse(Error::ContentsMismatch { pos: 0, expected: b"ID3", actual: Vec::new() })),
    }
}

/// (format, file extensions, parser)
fn formats() -> Vec<(&'static str, &'static [&'static str], Parser)> {
    vec![
        ("png", &["png"], parser!(png::Png)),
        ("gif", &["gif"], parser!(gif::Gif)),
        ("jpeg", &["jpg", "jpeg"], parser!(jpeg::Jpeg)),
        ("bmp", &["bmp"], parser!(bmp::Bmp)),
        ("ico", &["ico"], parser!(ico::Ico)),
        ("wav", &["wav"], parser!(wav::Wav)),
        ("ogg", &["ogg", "oga"], parser!(ogg::Ogg)),
        ("ttf", &["ttf", "otf"], parser!(ttf::Ttf)),
        ("icc_4", &["icc", "icm"], parser!(icc_4::Icc4)),
        ("gettext_mo", &["mo"], parser!(gettext_mo::GettextMo)),
        ("gzip", &["gz", "svgz"], parser!(gzip::Gzip)),
        ("zip", &["zip", "jar", "whl"], parser!(zip::Zip)),
        ("java_class", &["class"], parser!(java_class::JavaClass)),
        ("sqlite3", &["sqlite", "db"], parser!(sqlite3::Sqlite3)),
        ("elf", &["so"], parser!(elf::Elf)),
        ("id3v2", &["mp3"], id3 as Parser),
        ("webp", &["webp"], parser!(webp::Webp)),
    ]
}

fn walk(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>, max: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.path());
    for e in entries {
        if out.len() >= max {
            return;
        }
        let Ok(ft) = e.file_type() else { continue };
        let p = e.path();
        if ft.is_dir() {
            walk(&p, exts, out, max);
        } else if ft.is_file() {
            let ext = p.extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            if exts.contains(&ext.as_str()) {
                out.push(p);
            }
        }
    }
}

/// Rejected on the signature: not a file of this format.
fn not_this_format(e: &Error) -> bool {
    matches!(e, Error::ContentsMismatch { pos: 0..=8, .. } | Error::ValidationFailed { .. })
}

fn main() {
    // Walking deep recursive instances needs more than the default stack.
    let code = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(run)
        .expect("spawn")
        .join()
        .expect("walker thread");
    std::process::exit(code);
}

fn run() -> i32 {
    let max: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(300);
    let roots = ["/usr/share", "/usr/lib", "/etc", "/var/cache", "/home"];
    let verbose = std::env::var("KAITAI_FILES").ok();
    let mut total_fail = 0;
    for (name, exts, parse) in formats() {
        if verbose.as_deref().is_some_and(|v| v != name) {
            continue;
        }
        let mut files = Vec::new();
        for r in roots {
            walk(Path::new(r), exts, &mut files, max);
        }
        let (mut ok, mut other, mut fails, mut inst_fails) = (0, 0, Vec::new(), Vec::new());
        for f in &files {
            let Ok(data) = std::fs::read(f) else { continue };
            if data.len() > 64 << 20 {
                continue;
            }
            if verbose.is_some() {
                eprintln!("TRY\t{}", f.display());
            }
            let r = parse(&data);
            if verbose.is_some() {
                match &r {
                    Ok(()) => println!("FILE\tok\t{}", f.display()),
                    Err(Failure::Parse(e)) => println!("FILE\terr\t{}\t{e}", f.display()),
                    Err(Failure::Instance(e)) => println!("FILE\tinst\t{}\t{e}", f.display()),
                }
            }
            match r {
                Ok(()) => ok += 1,
                Err(Failure::Parse(e)) if not_this_format(&e) => other += 1,
                Err(Failure::Parse(e)) => fails.push(format!("{}: {e}", f.display())),
                Err(Failure::Instance(e)) => inst_fails.push(format!("{}: {e}", f.display())),
            }
        }
        total_fail += fails.len() + inst_fails.len();
        println!(
            "{name:<12} {ok:>4} ok  {:>4} parse errors  {:>4} instance errors  {other:>4} other formats",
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
    if total_fail == 0 { 0 } else { 1 }
}
