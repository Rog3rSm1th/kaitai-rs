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
  -i, --instances     also evaluate instances (lazily computed values)
  -d, --depth <n>     expand nested structs down to depth <n> (default 64)
  -a, --all           show every array element and the full byte arrays
      --json          print the tree as JSON
      --check         only detect and validate the file
      --color <when>  auto (default), always or never
  -l, --list          list the supported formats
  -h, --help          show this help";

struct Args {
    file: Option<String>,
    format: Option<String>,
    instances: bool,
    depth: u32,
    all: bool,
    json: bool,
    check: bool,
    list: bool,
    color: Option<bool>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        file: None,
        format: None,
        instances: false,
        depth: 64,
        all: false,
        json: false,
        check: false,
        list: false,
        color: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} expects a value"));
        match arg.as_str() {
            "-f" | "--format" => a.format = Some(value(&arg)?),
            "-i" | "--instances" => a.instances = true,
            "-d" | "--depth" => {
                a.depth = value(&arg)?.parse().map_err(|_| "--depth expects a number".to_string())?;
            }
            "-a" | "--all" => a.all = true,
            "--json" => a.json = true,
            "--check" => a.check = true,
            "-l" | "--list" => a.list = true,
            "--color" => {
                a.color = match value(&arg)?.as_str() {
                    "always" => Some(true),
                    "never" => Some(false),
                    "auto" => None,
                    other => return Err(format!("unknown --color value `{other}`")),
                }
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

/// Formats to try, most likely first: extension and signature, signature
/// only, extension only.
fn candidates(path: &Path, data: &[u8]) -> Vec<&'static Format> {
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out: Vec<&Format> = Vec::new();
    let mut add = |pred: &dyn Fn(&Format) -> bool| {
        for f in FORMATS {
            if pred(f) && !out.iter().any(|o| o.id == f.id) {
                out.push(f);
            }
        }
    };
    add(&|f| f.has_extension(&ext) && f.matches_signature(data));
    add(&|f| f.matches_signature(data));
    add(&|f| f.has_extension(&ext));
    out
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
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("kaitai: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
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
    let mut ctx = Ctx {
        instances: args.instances,
        depth: args.depth,
        max_bytes: if args.all { usize::MAX } else { 64 },
    };

    let tried: Vec<&Format> = match &args.format {
        Some(id) => match kaitai_formats::find(id) {
            Some(f) => vec![f],
            None => {
                eprintln!("kaitai: unknown format `{id}` (see --list)");
                return ExitCode::from(2);
            }
        },
        None => candidates(path, &data),
    };
    if tried.is_empty() {
        eprintln!("kaitai: {file}: no format matches its extension or signature; try --format <id> (see --list)");
        return ExitCode::FAILURE;
    }
    let mut errors = Vec::new();
    for f in &tried {
        match (f.parse)(&data, &mut ctx) {
            Ok(tree) => return show(&args, file, f, &tree),
            Err(e) => errors.push((f.id, e)),
        }
    }
    eprintln!("kaitai: {file}: not recognized");
    for (id, e) in errors {
        eprintln!("  {id}: {e}");
    }
    ExitCode::FAILURE
}

fn show(args: &Args, file: &str, f: &Format, tree: &Value) -> ExitCode {
    let mut out = std::io::stdout().lock();
    let title = f.title.map(|t| format!(" - {t}")).unwrap_or_default();
    if args.check {
        let _ = writeln!(out, "{file}: {}{title} ({}): OK", f.id, f.path);
        return ExitCode::SUCCESS;
    }
    if args.json {
        let _ = writeln!(out, "{}", render::json(tree));
        return ExitCode::SUCCESS;
    }
    let color = args.color.unwrap_or_else(|| std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none());
    let style = render::Style { color, all: args.all };
    let _ = writeln!(out, "{}", style.header(&format!("{file}: {}{title} ({})", f.id, f.path)));
    let _ = write!(out, "{}", render::tree(tree, &style));
    ExitCode::SUCCESS
}
