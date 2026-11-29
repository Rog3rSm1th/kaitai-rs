//! `kaitai`: detects the format of a file among the Kaitai Struct gallery
//! formats and shows its tree.

mod render;

use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use kaitai_formats::{Format, FORMATS};
use kaitai_rt::tree::{Ctx, Value};

const USAGE: &str = "\
usage: kaitai [options] <file>
       kaitai --list

Detects the format of <file> among the Kaitai Struct gallery formats and shows
its tree.

options:
  -f, --format <id>   use this format (see --list) instead of detecting it
  -k, --ksy <spec>    parse with this .ksy file (interpreted; imports are
                      looked up next to it, then in the gallery)
  -i, --instances     also evaluate instances (lazily computed values)
  -d, --depth <n>     expand nested structs down to depth <n> (default 64)
  -a, --all           show every array element and the full byte arrays
  -o, --offsets       show the byte range of each field
      --json          print the tree as JSON
      --check         only detect and validate the file
  -s, --scan          find the files and compressed streams inside <file>
                      (gallery formats by signature, zlib, gzip)
  -x, --extract <dir> with --scan: write what is found to <dir>
      --color <when>  auto (default), always or never
  -l, --list          list the supported formats
      --licenses      show the licenses of the built-in gallery formats
  -V, --version       show the version
  -h, --help          show this help";

struct Args {
    file: Option<String>,
    format: Option<&'static Format>,
    ksy: Option<String>,
    instances: bool,
    depth: u32,
    all: bool,
    offsets: bool,
    json: bool,
    check: bool,
    list: bool,
    licenses: bool,
    color: Option<bool>,
    scan: bool,
    extract: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        file: None,
        format: None,
        ksy: None,
        instances: false,
        depth: 64,
        all: false,
        offsets: false,
        json: false,
        check: false,
        list: false,
        licenses: false,
        color: None,
        scan: false,
        extract: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} expects a value"));
        match arg.as_str() {
            "-f" | "--format" => {
                let id = value(&arg)?;
                a.format = Some(kaitai_formats::find(&id).ok_or(format!("unknown format `{id}` (see --list)"))?);
            }
            "-k" | "--ksy" => a.ksy = Some(value(&arg)?),
            "-i" | "--instances" => a.instances = true,
            "-d" | "--depth" => {
                a.depth = value(&arg)?.parse().map_err(|_| "--depth expects a number".to_string())?;
            }
            "-a" | "--all" => a.all = true,
            "-o" | "--offsets" => a.offsets = true,
            "--json" => a.json = true,
            "--check" => a.check = true,
            "-s" | "--scan" => a.scan = true,
            "-x" | "--extract" => {
                a.scan = true;
                a.extract = Some(value(&arg)?);
            }
            "-l" | "--list" => a.list = true,
            "--licenses" => a.licenses = true,
            "--color" => {
                a.color = match value(&arg)?.as_str() {
                    "always" => Some(true),
                    "never" => Some(false),
                    "auto" => None,
                    other => return Err(format!("unknown --color value `{other}`")),
                }
            }
            "-V" | "--version" => {
                println!("kaitai {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            s if s.starts_with('-') && s.len() > 1 => return Err(format!("unknown option `{s}`")),
            _ if a.file.is_none() => a.file = Some(arg),
            _ => return Err(format!("unexpected argument `{arg}`")),
        }
    }
    Ok(a)
}

fn list() {
    let width = FORMATS.iter().map(|f| f.id.len()).max().unwrap_or(0);
    for f in FORMATS {
        let exts = if f.extensions.is_empty() { String::new() } else { format!(" [.{}]", f.extensions.join(", .")) };
        println!("{:<width$}  {}{exts}", f.id, f.title.unwrap_or(""));
    }
    println!("\n{} formats", FORMATS.len());
}

fn main() -> ExitCode {
    kaitai_codegen::build::large_stack(run)
}

fn run() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("kaitai: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if args.licenses {
        println!("kaitai is licensed under MIT or Apache-2.0. It includes these formats of");
        println!("https://github.com/kaitai-io/kaitai_struct_formats, each under its own license");
        println!("(see the `meta/license` key and the comments of each .ksy):\n");
        for (path, license) in kaitai_formats::NOTICES {
            println!("{path:<50} {license}");
        }
        return ExitCode::SUCCESS;
    }
    if args.list {
        list();
        return ExitCode::SUCCESS;
    }
    let Some(file) = &args.file else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let path = Path::new(file);
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("kaitai: cannot read {file}: {e}");
            return ExitCode::FAILURE;
        }
    };
    if args.scan {
        return scan(&args, file, &data);
    }
    let mut ctx = Ctx {
        instances: args.instances,
        depth: args.depth,
        max_bytes: if args.all { usize::MAX } else { 64 },
        max_items: if args.all || args.json { usize::MAX } else { render::MAX_ITEMS },
        ..Ctx::default()
    };

    if let Some(ksy) = &args.ksy {
        return interpret(&args, file, ksy, &data, &mut ctx);
    }
    let tried: Vec<&Format> = match args.format {
        Some(f) => vec![f],
        None => {
            let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
            kaitai_formats::candidates(&ext, &data)
        }
    };
    if tried.is_empty() {
        eprintln!("kaitai: {file}: no format matches its extension or signature; try --format <id> (see --list)");
        return ExitCode::FAILURE;
    }
    let mut errors = Vec::new();
    for f in &tried {
        match (f.parse)(&data, &mut ctx) {
            Ok(tree) => {
                let title = f.title.map(|t| format!(" - {t}")).unwrap_or_default();
                return show(&args, &format!("{file}: {}{title} ({})", f.id, f.path), &tree);
            }
            Err(e) => errors.push((f.id, e)),
        }
    }
    eprintln!("kaitai: {file}: not recognized");
    for (id, e) in errors {
        eprintln!("  {id}: {e}");
    }
    ExitCode::FAILURE
}

/// `--scan`: what is inside the file.
fn scan(args: &Args, file: &str, data: &[u8]) -> ExitCode {
    let kaitai_formats::Scan { found, stopped_at } = kaitai_formats::scan(data);
    if let Some(at) = stopped_at {
        eprintln!("kaitai: {file}: too much to check, the scan stopped at 0x{at:x}");
    }
    // Writes fail when the reader is gone (`| head`): stop quietly.
    let mut out = std::io::stdout().lock();
    if args.json {
        let items: Vec<String> = found
            .iter()
            .map(|e| {
                let inflated = e.inflated.map_or("null".to_string(), |n| n.to_string());
                format!(r#"{{"offset":{},"len":{},"id":"{}","inflated":{inflated}}}"#, e.offset, e.len, e.id)
            })
            .collect();
        let _ = writeln!(
            out,
            r#"{{"found":[{}],"stopped_at":{}}}"#,
            items.join(","),
            stopped_at.map_or("null".into(), |n| n.to_string())
        );
    } else if found.is_empty() {
        let _ = writeln!(out, "{file}: nothing found");
    } else {
        let w = format!("{:x}", data.len()).len().max(4);
        let _ = writeln!(out, "{:<w2$}  {:>10}  what", "offset", "bytes", w2 = w + 2);
        for e in &found {
            let name = match e.format.and_then(|f| f.title) {
                Some(t) => format!("{} - {t}", e.id),
                None if e.id == "zlib" => "zlib stream".to_string(),
                None => e.id.to_string(),
            };
            let what = match e.inflated {
                Some(n) => format!("{name}, {n} bytes inflated"),
                None => name,
            };
            if writeln!(out, "0x{:0w$x}  {:>10}  {what}", e.offset, e.len).is_err() {
                break;
            }
        }
    }
    if let Some(dir) = &args.extract {
        if let Err(e) = std::fs::create_dir_all(dir) {
            eprintln!("kaitai: cannot create {dir}: {e}");
            return ExitCode::FAILURE;
        }
        for e in &found {
            let ext = e.format.and_then(|f| f.extensions.first().copied()).unwrap_or(e.id);
            let path = Path::new(dir).join(format!("{:x}.{ext}", e.offset));
            if let Err(err) = std::fs::write(&path, &data[e.offset..e.offset + e.len]) {
                eprintln!("kaitai: cannot write {}: {err}", path.display());
                return ExitCode::FAILURE;
            }
        }
        eprintln!("{} file{} written to {dir}", found.len(), if found.len() == 1 { "" } else { "s" });
    }
    ExitCode::SUCCESS
}

/// Parses with a `.ksy` file through the interpreter.
fn interpret(args: &Args, file: &str, ksy: &str, data: &[u8], ctx: &mut Ctx) -> ExitCode {
    let src = match std::fs::read_to_string(ksy) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("kaitai: cannot read {ksy}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let opts = kaitai_codegen::Options {
        import_paths: vec!["/gallery".into()],
        files: kaitai_formats::gallery_files(),
        ..Default::default()
    };
    match kaitai_codegen::interpret(&src, Some(Path::new(ksy)), data, &opts, ctx) {
        Err(e) => {
            eprintln!("kaitai: {e}");
            ExitCode::FAILURE
        }
        Ok(out) => {
            for w in &out.warnings {
                eprintln!("kaitai: warning: {w}");
            }
            let code = show(args, &format!("{file}: {ksy}"), &out.tree);
            match out.error {
                None => code,
                Some(e) => {
                    let at = out.error_at.map(|p| format!(" (at offset {p:#x})")).unwrap_or_default();
                    eprintln!("kaitai: {file}: parsing stopped{at}: {e}");
                    ExitCode::FAILURE
                }
            }
        }
    }
}

fn show(args: &Args, header: &str, tree: &Value) -> ExitCode {
    let mut out = std::io::stdout().lock();
    if args.check {
        let _ = writeln!(out, "{header}: OK");
        return ExitCode::SUCCESS;
    }
    if args.json {
        let _ = writeln!(out, "{}", tree.to_json());
        return ExitCode::SUCCESS;
    }
    let color = args.color.unwrap_or_else(|| std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none());
    let style = render::Style { color, all: args.all, offsets: args.offsets };
    let _ = writeln!(out, "{}", style.header(header));
    let _ = write!(out, "{}", render::tree(tree, &style));
    ExitCode::SUCCESS
}
