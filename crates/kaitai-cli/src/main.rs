//! `kaitai`: what files are, like `file(1)`, and what is in them: their
//! structure (with the Kaitai Struct gallery formats or a `.ksy`), and the
//! files hidden inside.

mod checksum;
mod diff;
mod find;
mod hex;
mod hints;
mod identify;
mod path;
mod peek;
mod render;
mod text;

use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use kaitai_formats::{Format, FORMATS};
use kaitai_rt::tree::{Ctx, Value};

const USAGE: &str = "\
usage: kaitai <file>...          what each file is, with its key facts
       kaitai tree <file>        its structure, field by field
       kaitai hex <file>         its bytes, colored and named by field
       kaitai peek <file>        bytes read every way: numbers, dates, text, xor (-s, -l)
       kaitai hints <file>       leads in a file with no spec: strings, sizes, dates, padding...
       kaitai diff <file>...     files of one format byte by byte: what is the same, what differs
       kaitai study <file>...    all of it at once for unknown files: what they are, what they
                                 share, the leads in each (start here)
       kaitai find <file> <value> where a value one knows is stored (1600, 21.5, IHDR, --bytes '89 50')
       kaitai get <file> <path>  one value (`ihdr.width`, `chunks[2]`, `chunks[type=iend]`)
       kaitai scan <file>        the files and compressed streams inside it
       kaitai check <spec.ksy>   errors and warnings of a spec, by line
       kaitai formats            the formats kaitai knows
       kaitai guide              how to study an unknown file with these commands
       kaitai guide ksy [topic]  how to write a .ksy spec (topic: repeat, switch...)
       kaitai licenses           the licenses of these formats

options of `kaitai <file>...`, `tree`, `hex` and `get`:
  -f, --format <id>   use this format instead of detecting it (see `kaitai formats`)
  -k, --ksy <spec>    use this .ksy spec (interpreted; imports are looked up next
                      to it, then in the gallery)
      --json          print JSON

options of `kaitai tree`, `kaitai hex` and `kaitai get`:
      --at <n>        the file from offset <n>: a spec or format (-k, -f) for a part of it

options of `kaitai tree`:
      --flat          one line per value: `path = value  [type @offset+size]`
  -i, --instances     also evaluate instances (values computed from others)
  -d, --depth <n>     expand nested structs down to depth <n> (default 64)
  -a, --all           show every array element, full byte arrays, null fields
  -o, --offsets       show the byte range of each field

options of `kaitai hex`, `kaitai peek` and `kaitai diff`:
  -s, --start <n>     from offset <n> (decimal, or hex with 0x)
  -l, --length <n>    only <n> bytes (peek: 16, diff: 256 by default)
  -a, --all           every line, even inside long fields
  The bytes no field describes are dim, and listed at the end.

options of `kaitai get`:
      --raw           write the bytes the value was read from
      --inflate       the same, inflated (zlib, gzip or raw deflate: a zip entry)

options of `kaitai find`:
      --bytes         the value is hex bytes
  -a, --all           every place, not the first 50

options of `kaitai scan`:
  -x, --extract <dir> write what is found to <dir>
      --json          print JSON

      --color <when>  auto (default), always or never
  -h, --help          show this help
  -V, --version       show the version

A file named like a command is given as a path: `kaitai ./tree`.";

/// `kaitai guide`: how to study a file with these commands, for people and
/// agents alike.
const GUIDE: &str = include_str!("guide.txt");

/// `kaitai guide ksy`: how to write a spec (docs/writing-ksy.md).
const GUIDE_KSY: &str = include_str!("../../../docs/writing-ksy.md");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Identify,
    Tree,
    Hex,
    Peek,
    Find,
    Diff,
    Study,
    Hints,
    Get,
    Scan,
    Check,
    Formats,
    Guide,
    Licenses,
}

struct Args {
    command: Command,
    files: Vec<String>,
    format: Option<&'static Format>,
    ksy: Option<String>,
    instances: bool,
    depth: u32,
    all: bool,
    offsets: bool,
    json: bool,
    color: Option<bool>,
    extract: Option<String>,
    start: usize,
    length: Option<usize>,
    flat: bool,
    raw: bool,
    inflate: bool,
    at: Option<usize>,
    bytes: bool,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut a = Args {
        command: Command::Identify,
        files: Vec::new(),
        format: None,
        ksy: None,
        instances: false,
        depth: 64,
        all: false,
        offsets: false,
        json: false,
        color: None,
        extract: None,
        start: 0,
        length: None,
        flat: false,
        raw: false,
        inflate: false,
        at: None,
        bytes: false,
    };
    // Options of every command may come before it: `kaitai --color never
    // diff a b` is `kaitai diff --color never a b`.
    let mut args: Vec<String> = args.into_iter().collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--color" => i += 2,
            "--json" | "-h" | "--help" | "-V" | "--version" => i += 1,
            _ => break,
        }
    }
    if i > 0 && i < args.len() && COMMANDS.contains(&args[i].as_str()) {
        let cmd = args.remove(i);
        args.insert(0, cmd);
    }
    let mut it = args.into_iter().peekable();
    a.command = match it.peek().map(String::as_str) {
        Some("tree") => Command::Tree,
        Some("hex") => Command::Hex,
        Some("peek") => Command::Peek,
        Some("find") => Command::Find,
        Some("diff") => Command::Diff,
        Some("study") => Command::Study,
        Some("hints") => Command::Hints,
        Some("get") => Command::Get,
        Some("scan") => Command::Scan,
        Some("check") => Command::Check,
        Some("guide") => Command::Guide,
        Some("formats") => Command::Formats,
        Some("licenses") => Command::Licenses,
        _ => Command::Identify,
    };
    if a.command != Command::Identify {
        it.next();
    }
    let cmd = a.command;
    // Which command an option belongs to.
    let only = |arg: &str, ok: &[Command]| {
        if ok.contains(&cmd) {
            Ok(())
        } else {
            Err(format!("`{arg}` is not an option of this command"))
        }
    };
    let mut paths_only = false;
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} expects a value"));
        if paths_only || !arg.starts_with('-') || arg == "-" {
            a.files.push(arg);
            continue;
        }
        match arg.as_str() {
            "--" => paths_only = true,
            "-f" | "--format" => {
                only(&arg, &[Command::Identify, Command::Tree, Command::Hex, Command::Get, Command::Find])?;
                let id = value(&arg)?;
                let f = kaitai_formats::find(&id).ok_or(format!("unknown format `{id}` (see `kaitai formats`)"))?;
                a.format = Some(f);
            }
            "-k" | "--ksy" => {
                only(&arg, &[Command::Identify, Command::Tree, Command::Hex, Command::Get, Command::Find])?;
                a.ksy = Some(value(&arg)?);
            }
            "--json" => {
                only(&arg, &[Command::Identify, Command::Tree, Command::Hex, Command::Get, Command::Scan])?;
                a.json = true;
            }
            "-i" | "--instances" => {
                only(&arg, &[Command::Tree])?;
                a.instances = true;
            }
            "-d" | "--depth" => {
                only(&arg, &[Command::Tree])?;
                a.depth = value(&arg)?.parse().map_err(|_| "--depth expects a number".to_string())?;
            }
            "-a" | "--all" => {
                only(&arg, &[Command::Tree, Command::Hex, Command::Hints, Command::Study, Command::Find])?;
                a.all = true;
            }
            "-o" | "--offsets" => {
                only(&arg, &[Command::Tree])?;
                a.offsets = true;
            }
            "--flat" => {
                only(&arg, &[Command::Tree])?;
                a.flat = true;
            }
            "--raw" => {
                only(&arg, &[Command::Get])?;
                a.raw = true;
            }
            "--at" => {
                only(&arg, &[Command::Tree, Command::Hex, Command::Get])?;
                a.at = Some(number(&value(&arg)?).ok_or("--at expects a number")?);
            }
            "--bytes" => {
                only(&arg, &[Command::Find])?;
                a.bytes = true;
            }
            "--inflate" => {
                only(&arg, &[Command::Get])?;
                a.raw = true;
                a.inflate = true;
            }
            "-s" | "--start" => {
                only(&arg, &[Command::Hex, Command::Peek, Command::Diff])?;
                a.start = number(&value(&arg)?).ok_or("--start expects a number")?;
            }
            "-l" | "--length" => {
                only(&arg, &[Command::Hex, Command::Peek, Command::Diff])?;
                a.length = Some(number(&value(&arg)?).ok_or("--length expects a number")?);
            }
            "-x" | "--extract" => {
                only(&arg, &[Command::Scan])?;
                a.extract = Some(value(&arg)?);
            }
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
            _ => return Err(format!("unknown option `{arg}`")),
        }
    }
    match (a.command, a.files.len()) {
        (Command::Formats | Command::Licenses | Command::Guide, 0) => {}
        (Command::Guide, 1 | 2) if a.files[0] == "ksy" => {}
        (Command::Formats | Command::Licenses | Command::Guide, _) => {
            return Err(format!("unexpected argument `{}`", a.files[0]))
        }
        (_, 0) => return Err("no file given".into()),
        (Command::Get, 1) => return Err("no path given: `kaitai get <file> <path>`".into()),
        (Command::Find, 1) => return Err("no value given: `kaitai find <file> <value>`".into()),
        (Command::Get | Command::Find, 2)
        | (Command::Tree | Command::Hex | Command::Peek | Command::Hints | Command::Scan | Command::Check, 1)
        | (Command::Identify, _) => {}
        (Command::Diff, 1) => return Err("`kaitai diff` compares several files".into()),
        (Command::Diff | Command::Study, _) => {}
        (Command::Get | Command::Find, _) => return Err(format!("unexpected argument `{}`", a.files[2])),
        (_, _) => return Err(format!("one file at a time (unexpected `{}`)", a.files[1])),
    }
    Ok(a)
}

/// The words that name a command.
const COMMANDS: &[&str] =
    &["tree", "hex", "peek", "find", "diff", "study", "hints", "get", "scan", "check", "guide", "formats", "licenses"];

/// `42` or `0x2a`.
fn number(s: &str) -> Option<usize> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => usize::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

fn formats() {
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
    if std::env::args().len() == 1 {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("kaitai: {e}\n(see `kaitai --help`)");
            return ExitCode::from(2);
        }
    };
    let color = args.color.unwrap_or_else(|| std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none());
    match args.command {
        Command::Licenses => {
            println!("kaitai is licensed under MIT or Apache-2.0. It includes these formats of");
            println!("https://github.com/kaitai-io/kaitai_struct_formats, each under its own license");
            println!("(see the `meta/license` key and the comments of each .ksy):\n");
            for (path, license) in kaitai_formats::NOTICES {
                println!("{path:<50} {license}");
            }
            return ExitCode::SUCCESS;
        }
        Command::Formats => {
            formats();
            return ExitCode::SUCCESS;
        }
        Command::Guide => {
            return match (args.files.first(), args.files.get(1)) {
                (None, _) => {
                    print!("{GUIDE}");
                    ExitCode::SUCCESS
                }
                (_, None) => {
                    print!("{GUIDE_KSY}");
                    ExitCode::SUCCESS
                }
                (_, Some(topic)) => guide_topic(topic),
            };
        }
        Command::Check => return check(&args.files[0]),
        Command::Identify => return identify_all(&args, color),
        Command::Study => return study(&args, color),
        Command::Diff => {
            let mut files = Vec::new();
            for f in &args.files {
                match std::fs::read(f) {
                    Ok(d) => files.push((f.clone(), d)),
                    Err(e) => {
                        eprintln!("kaitai: cannot read {f}: {e}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            let end = args.start.saturating_add(args.length.unwrap_or(256));
            let style = render::Style { color, all: false, offsets: false };
            print!("{}", diff::diff(&files, args.start..end, &style));
            return ExitCode::SUCCESS;
        }
        Command::Tree
        | Command::Hex
        | Command::Peek
        | Command::Hints
        | Command::Get
        | Command::Find
        | Command::Scan => {}
    }
    let file = &args.files[0];
    let path = Path::new(file);
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("kaitai: cannot read {file}: {e}");
            return ExitCode::FAILURE;
        }
    };
    if args.command == Command::Scan {
        return scan(&args, file, &data);
    }
    if args.command == Command::Hints {
        let style = render::Style { color, all: false, offsets: false };
        print!("{}", hints::hints(&data, args.all, &style));
        return ExitCode::SUCCESS;
    }
    if args.command == Command::Find {
        return find_value(&args, color, file, &data);
    }
    if args.command == Command::Peek {
        let style = render::Style { color, all: false, offsets: false };
        print!("{}", peek::peek(&data, args.start, args.length.unwrap_or(peek::DEFAULT_LEN), &style));
        return ExitCode::SUCCESS;
    }
    let mut ctx = if args.command == Command::Hex {
        // Every field's bytes: instances included, every element.
        Ctx { instances: true, max_bytes: 0, ..Ctx::default() }
    } else if args.command == Command::Get {
        Ctx { instances: true, depth: args.depth, max_bytes: usize::MAX, ..Ctx::default() }
    } else {
        Ctx {
            instances: args.instances,
            depth: args.depth,
            max_bytes: if args.all { usize::MAX } else { 64 },
            max_items: if args.all || args.json { usize::MAX } else { render::MAX_ITEMS },
            ..Ctx::default()
        }
    };
    // With --at, the spec reads from there; offsets stay those of the file.
    let at = args.at.unwrap_or(0);
    if at > data.len() {
        eprintln!("kaitai: {file}: --at {at:#x} is past its end ({:#x})", data.len());
        return ExitCode::FAILURE;
    }
    let parsed = match parse_file(&args, file, &data[at..], &mut ctx) {
        Some(mut p) => {
            if at > 0 {
                shift(&mut p.tree, at);
                p.header.push_str(&format!(", from {at:#x}"));
            }
            p
        }
        // The bytes of an unknown file are what one studies first.
        None if args.command == Command::Hex && args.ksy.is_none() && args.format.is_none() => {
            eprintln!("kaitai: {file}: no spec, raw bytes (write one, then `kaitai hex -k spec.ksy`)");
            let tree = Value::Struct(kaitai_rt::tree::Struct { type_name: "", fields: Vec::new(), span: None });
            Parsed { header: format!("{file}: no spec"), tree, stopped: None }
        }
        None => return ExitCode::FAILURE,
    };
    let mut out = std::io::stdout().lock();
    let style = render::Style { color, all: args.all, offsets: args.offsets };
    if args.command == Command::Hex {
        let leaves = hex::leaves(&parsed.tree, data.len());
        if args.json {
            let _ = writeln!(out, "{}", hex::json(&leaves, data.len()));
        } else {
            let start = if args.start == 0 { at } else { args.start };
            let end = args.length.map_or(data.len(), |n| start.saturating_add(n));
            let opts = hex::Options { range: start..end, all: args.all };
            let _ = writeln!(out, "{}", style.header(&parsed.header));
            let _ = write!(out, "{}", hex::dump(&data, &leaves, &opts, &style));
            let _ = writeln!(out, "{}", hex::summary(&leaves, data.len(), &style));
            if let Some(sum) = checksum::trailer(&data) {
                let _ = writeln!(out, "{}", style.dim(&sum));
            }
        }
    } else if args.command == Command::Get {
        let found = match path::resolve(&parsed.tree, &args.files[1]) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("kaitai: {file}: {e}");
                return ExitCode::FAILURE;
            }
        };
        if args.raw {
            let Some((s, e)) = found.span else {
                eprintln!("kaitai: {file}: `{}` was not read from the file as such", args.files[1]);
                return ExitCode::FAILURE;
            };
            if args.inflate {
                match inflate(&data[s..e]) {
                    Some(d) => {
                        let _ = out.write_all(&d);
                    }
                    None => {
                        eprintln!("kaitai: {file}: `{}` is not zlib, gzip or deflate data", args.files[1]);
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                let _ = out.write_all(&data[s..e]);
            }
        } else if args.json {
            let _ = writeln!(out, "{}", found.value.to_json_at(found.span));
        } else {
            match render::plain(found.value) {
                Some(v) => {
                    let _ = writeln!(out, "{v}");
                }
                None => {
                    let _ = write!(out, "{}", render::flat(found.value, &args.files[1], &style));
                }
            }
        }
    } else if args.json {
        let _ = writeln!(out, "{}", parsed.tree.to_json());
    } else if args.flat {
        let _ = writeln!(out, "{}", style.dim(&format!("# {}", parsed.header)));
        let _ = write!(out, "{}", render::flat(&parsed.tree, "", &style));
    } else {
        let _ = writeln!(out, "{}", style.header(&parsed.header));
        let _ = write!(out, "{}", render::tree(&parsed.tree, &style));
    }
    // Much of some formats is in instances (WAV chunks, ELF sections).
    if args.command == Command::Tree && !args.instances && !args.json {
        let _ = writeln!(
            out,
            "{}",
            style.dim("(instances, values read elsewhere in the file, are left out: -i shows them)")
        );
    }
    match parsed.stopped {
        None => ExitCode::SUCCESS,
        Some(e) => {
            let _ = out.flush();
            eprintln!("kaitai: {file}: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `, in `x.y`` or `, after `x.y``: where an offset is among the fields read.
fn where_in(tree: &Value, at: usize, len: usize) -> String {
    let leaves = hex::leaves(tree, len);
    if let Some(l) = leaves.iter().find(|l| l.start <= at && at < l.end) {
        return format!(", in `{}`", l.path);
    }
    match leaves.iter().rev().find(|l| l.end <= at) {
        Some(l) => format!(", after `{}`", l.path),
        None => String::new(),
    }
}

/// `kaitai guide ksy <topic>`: the sections of the spec guide about a topic
/// (in their title, else in their text).
fn guide_topic(topic: &str) -> ExitCode {
    // The words one would use, for the sections that hold them.
    const ALIASES: &[(&[&str], &str)] = &[
        (&["array", "arrays", "list", "lists", "loop", "count", "eos"], "repeat"),
        (&["offset", "offsets", "pos", "seek", "pointer", "instance", "elsewhere"], "instances"),
        (&["endian", "endianness", "byte order", "id", "title"], "meta"),
        (&["int", "integer", "integers", "float", "bits", "bit", "flags", "u4", "u2"], "numbers"),
        (&["string", "text", "encoding", "bytes", "magic", "contents", "terminator", "strz"], "bytes and strings"),
        (&["size", "length", "substream", "substreams", "block", "chunk"], "sizes"),
        (&["optional", "condition", "conditional"], "if"),
        (&["enum", "constant", "names"], "enums"),
        (&["param", "parameter", "parameters", "parent", "root", "nested"], "types"),
        (&["union", "variant", "tagged", "case", "cases", "tag", "type switch"], "switch"),
        (&["expression", "operator", "operators", "method", "methods", "math"], "expressions"),
        (&["validate", "validation", "check", "assert"], "valid"),
        (&["compress", "compressed", "zlib", "xor", "rol", "ror", "decrypt", "process"], "processed"),
        (&["import", "gallery", "reuse"], "imports"),
        (&["indent", "indentation", "quote", "quotes", "syntax"], "yaml"),
        (&["error", "fail", "failed", "message", "messages", "stopped"], "errors"),
        (&["workflow", "start", "how", "steps"], "loop"),
        (&["example", "examples", "template"], "skeleton"),
        (&["pattern", "alignment", "padding", "align", "toc", "header", "footer", "version"], "patterns"),
        (&["done", "finish", "checklist"], "before"),
    ];
    let lower = topic.to_lowercase();
    let t =
        ALIASES.iter().find(|(words, _)| words.contains(&lower.as_str())).map_or(lower.clone(), |(_, s)| s.to_string());
    let sections: Vec<&str> = GUIDE_KSY.split("\n## ").skip(1).collect();
    let title = |s: &str| s.lines().next().unwrap_or("").to_lowercase();
    let mut found: Vec<&str> = sections.iter().copied().filter(|s| title(s).contains(&t)).collect();
    if found.is_empty() {
        found = sections.iter().copied().filter(|s| s.to_lowercase().contains(&t)).collect();
    }
    if found.is_empty() {
        let titles: Vec<&str> = sections.iter().map(|s| s.lines().next().unwrap_or("")).collect();
        eprintln!("kaitai: no section about `{topic}`; sections: {}", titles.join(", "));
        return ExitCode::FAILURE;
    }
    for s in found {
        println!("## {}", s.trim_end());
        println!();
    }
    ExitCode::SUCCESS
}

/// `kaitai check`: a spec's errors and warnings, as `file:line:col: ...`.
fn check(ksy: &str) -> ExitCode {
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
    let (errors, mut warnings) = match kaitai_codegen::compile_str_at(&src, Path::new(ksy), &opts) {
        Ok(out) => (Vec::new(), out.warnings),
        Err(e) => (vec![e.0], Vec::new()),
    };
    // Those about imported specs (`id::type: ...`) are not about this file.
    if let Some(id) = kaitai_ksy::parse(&src).ok().and_then(|s| s.meta?.id) {
        warnings.retain(|w| w.split(':').next() == Some(id.as_str()));
    }
    let mut out = std::io::stdout().lock();
    for (msg, what) in errors.iter().map(|m| (m, "error")).chain(warnings.iter().map(|m| (m, "warning"))) {
        let (line, col) = kaitai_lsp::locate(&src, msg);
        let _ = writeln!(out, "{ksy}:{}:{}: {what}: {msg}", line + 1, col + 1);
    }
    if errors.is_empty() {
        let _ = writeln!(out, "{ksy}: ok{}", if warnings.is_empty() { "" } else { " (with warnings)" });
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// A parsed file: what parsed it, and its tree.
struct Parsed {
    header: String,
    tree: Value,
    /// With a spec, parsing may stop before the end: why.
    stopped: Option<String>,
}

/// Parses a file with `-k`, `-f`, or the format detected; says why not.
fn parse_file(args: &Args, file: &str, data: &[u8], ctx: &mut Ctx) -> Option<Parsed> {
    if let Some(ksy) = &args.ksy {
        return interpret(file, ksy, data, ctx);
    }
    let tried: Vec<&Format> = match args.format {
        Some(f) => vec![f],
        None => {
            let ext = Path::new(file).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            kaitai_formats::candidates(&ext, data)
        }
    };
    // `kaitai hex` shows the raw bytes then, and says so.
    if tried.is_empty() && args.command == Command::Hex {
        return None;
    }
    if tried.is_empty() {
        eprintln!(
            "kaitai: {file}: no format matches its extension or signature; try --format <id> (see `kaitai formats`)"
        );
        return None;
    }
    let mut errors = Vec::new();
    for f in &tried {
        match (f.parse)(data, ctx) {
            Ok(mut tree) => {
                // Compiled parsers keep no parent: values that need one (ELF
                // section names) come from the interpreter, which gives the
                // same tree otherwise.
                if ctx.instances && needs_context(&tree) {
                    if let Some(t) = interpret_gallery(f, data, ctx) {
                        tree = t;
                    }
                }
                let title = f.title.map(|t| format!(" - {t}")).unwrap_or_default();
                return Some(Parsed { header: format!("{file}: {}{title} ({})", f.id, f.path), tree, stopped: None });
            }
            Err(e) => errors.push((f.id, e)),
        }
    }
    eprintln!("kaitai: {file}: not recognized");
    for (id, e) in errors {
        eprintln!("  {id}: {e}");
    }
    None
}

/// `kaitai study`: what files are, what they share, and the leads in each.
fn study(args: &Args, color: bool) -> ExitCode {
    let style = render::Style { color, all: args.all, offsets: false };
    let mut files = Vec::new();
    for f in &args.files {
        match std::fs::read(f) {
            Ok(d) => files.push((f.clone(), d)),
            Err(e) => {
                eprintln!("kaitai: cannot read {f}: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    println!("{}", style.header("== what they are"));
    let code = identify_all(args, color);
    if files.len() > 1 {
        println!("\n{}", style.header("== what they share (first 256 bytes; kaitai diff shows the bytes)"));
        let s = diff::summary(&files, 0..256, &style);
        print!("{}", if s.is_empty() { "nothing\n".to_string() } else { s });
    }
    for (name, data) in &files {
        println!("\n{}", style.header(&format!("== leads in {name} (kaitai peek -s OFFSET checks one)")));
        print!("{}", hints::hints(data, args.all, &style));
    }
    code
}

/// `kaitai <file>...`: one line per file.
fn identify_all(args: &Args, color: bool) -> ExitCode {
    let style = render::Style { color, all: false, offsets: false };
    // Long paths are not padded: they would push every line to the right.
    let width = args.files.iter().map(|f| f.chars().count()).filter(|&n| n <= MAX_NAME).max().unwrap_or(0);
    let mut out = std::io::stdout().lock();
    let mut failed = false;
    let mut json = Vec::new();
    for file in &args.files {
        let path = Path::new(file);
        if path.is_dir() {
            if args.json {
                json.push(format!(r#"{{"file":{},"id":"directory"}}"#, json_str(file)));
            } else if writeln!(out, "{}  {}", style.name(&pad(file, width)), style.dim("directory")).is_err() {
                break;
            }
            continue;
        }
        let data = match std::fs::read(path) {
            Ok(d) => d,
            Err(e) => {
                let _ = out.flush();
                eprintln!("kaitai: cannot read {file}: {e}");
                failed = true;
                continue;
            }
        };
        let id = match &args.ksy {
            Some(ksy) => match identify_ksy(ksy, &data) {
                Ok(id) => id,
                Err(e) => {
                    eprintln!("kaitai: {e}");
                    return ExitCode::FAILURE;
                }
            },
            None => identify::identify(&data, &identify::Options { format: args.format, scan: true, name: file }),
        };
        if args.json {
            json.push(identity_json(file, data.len(), &id));
            continue;
        }
        let mut label = style.header(&id.label);
        if id.signature_only {
            label.push_str(&style.dim(" (by signature)"));
        }
        if id.by_extension {
            label.push_str(&style.dim(" (by extension)"));
        }
        let mut parts = vec![label];
        parts.extend(id.facts.iter().cloned());
        if !data.is_empty() {
            parts.push(style.dim(&identify::size(data.len() as u64)));
        }
        let mut line = format!("{}  {}", style.name(&pad(file, width)), parts.join(&style.dim(" · ")));
        if id.id == "data" && id.inside.is_empty() && id.damaged.is_empty() {
            line.push_str(&style.dim(" → kaitai hex (a format to find out: kaitai guide)"));
        }
        for (at, what, right) in &id.bad_sums {
            let hex: Vec<String> = right.iter().map(|b| format!("{b:02x}")).collect();
            let msg = format!("wrong {what} at {at:#x} (should be {})", hex.join(" "));
            line.push_str(&format!("\n{}  {}", pad("", width), style.error(&msg)));
        }
        for (fid, e) in &id.damaged {
            line.push_str(&format!("\n{}  {}", pad("", width), style.error(&format!("not a valid {fid}: {e}"))));
        }
        if !id.inside.is_empty() {
            let shown: Vec<String> = id.inside.iter().take(3).map(|(at, k)| format!("{k} at {at:#x}")).collect();
            let more = match id.inside.len() {
                n if n > 3 => format!(" (+{} more)", n - 3),
                _ => String::new(),
            };
            let first = if id.scanned < data.len() {
                format!(" in its first {}", identify::size(id.scanned as u64))
            } else {
                String::new()
            };
            let what = format!("contains {}{more}{first}", shown.join(", "));
            line.push_str(&format!("\n{}  {} {}", pad("", width), style.ty(&what), style.dim("→ kaitai scan")));
        }
        if writeln!(out, "{line}").is_err() {
            break;
        }
    }
    if args.json {
        let _ = writeln!(out, "[{}]", json.join(","));
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// With `--ksy`: the spec's title, if the data parses.
fn identify_ksy(ksy: &str, data: &[u8]) -> Result<identify::Identity, String> {
    let src = std::fs::read_to_string(ksy).map_err(|e| format!("cannot read {ksy}: {e}"))?;
    let opts = kaitai_codegen::Options {
        import_paths: vec!["/gallery".into()],
        files: kaitai_formats::gallery_files(),
        ..Default::default()
    };
    // Every field, to tell how much of the file the spec describes.
    let mut ctx = Ctx { instances: true, max_bytes: 0, ..Ctx::default() };
    let out =
        kaitai_codegen::interpret(&src, Some(Path::new(ksy)), data, &opts, &mut ctx).map_err(|e| e.to_string())?;
    let name = Path::new(ksy).file_name().map_or(ksy.into(), |n| n.to_string_lossy().into_owned());
    let mut id = identify::Identity {
        id: name.clone(),
        label: name.clone(),
        facts: vec![hex::described(&hex::leaves(&out.tree, data.len()), data.len())],
        signature_only: false,
        by_extension: false,
        damaged: Vec::new(),
        inside: Vec::new(),
        scanned: 0,
        bad_sums: Vec::new(),
    };
    if let Some(e) = out.error {
        let at = out.error_at.map(|p| format!(" at {p:#x}{}", where_in(&out.tree, p, data.len()))).unwrap_or_default();
        id.label = "data".into();
        id.damaged.push(("spec", format!("parsing stopped{at}: {e}")));
    }
    Ok(id)
}

/// Widest file name the first column is aligned to.
const MAX_NAME: usize = 32;

fn pad(s: &str, width: usize) -> String {
    format!("{s}{}", " ".repeat(width.saturating_sub(s.chars().count())))
}

fn json_str(s: &str) -> String {
    let mut out = String::new();
    kaitai_rt::tree::json_str(s, &mut out);
    out
}

fn identity_json(file: &str, len: usize, id: &identify::Identity) -> String {
    let list = |v: Vec<String>| format!("[{}]", v.join(","));
    format!(
        r#"{{"file":{},"size":{len},"id":{},"label":{},"facts":{},"signature_only":{},"by_extension":{},"bad_checksums":{},"errors":{},"inside":{}}}"#,
        json_str(file),
        json_str(&id.id),
        json_str(&id.label),
        list(id.facts.iter().map(|f| json_str(f)).collect()),
        id.signature_only,
        id.by_extension,
        list(id.bad_sums.iter().map(|(o, w, _)| format!(r#"{{"offset":{o},"what":{}}}"#, json_str(w))).collect()),
        list(id.damaged.iter().map(|(f, e)| format!(r#"{{"id":{},"error":{}}}"#, json_str(f), json_str(e))).collect()),
        list(id.inside.iter().map(|(o, k)| format!(r#"{{"offset":{o},"id":{}}}"#, json_str(k))).collect()),
    )
}

/// `kaitai scan`: what is inside the file.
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
        let mut written = 0;
        for e in &found {
            let ext = e.format.and_then(|f| f.extensions.first().copied()).unwrap_or(e.id);
            // Streams also inflated: their content is what one wants.
            let inflated = kaitai_formats::inflate(data, e).map(|d| (format!("{:x}.inflated", e.offset), d));
            let raw = (format!("{:x}.{ext}", e.offset), data[e.offset..e.offset + e.len].to_vec());
            for (name, bytes) in std::iter::once(raw).chain(inflated) {
                let path = Path::new(dir).join(name);
                if let Err(err) = std::fs::write(&path, bytes) {
                    eprintln!("kaitai: cannot write {}: {err}", path.display());
                    return ExitCode::FAILURE;
                }
                eprintln!("wrote {}", path.display());
                written += 1;
            }
        }
        eprintln!("{written} file{} written to {dir}", if written == 1 { "" } else { "s" });
    }
    ExitCode::SUCCESS
}

/// Moves the byte ranges of a tree by `by` (a part of a file parsed alone).
fn shift(v: &mut Value, by: usize) {
    match v {
        Value::Struct(s) => {
            s.span = s.span.map(|(a, b)| (a + by, b + by));
            for f in &mut s.fields {
                f.span = f.span.map(|(a, b)| (a + by, b + by));
                shift(&mut f.value, by);
            }
        }
        Value::List(items) => items.iter_mut().for_each(|i| shift(i, by)),
        _ => {}
    }
}

/// `kaitai find`: where a value is, and the field there when the file's
/// format is known.
fn find_value(args: &Args, color: bool, file: &str, data: &[u8]) -> ExitCode {
    let style = render::Style { color, all: args.all, offsets: false };
    let needles = match find::needles(&args.files[1], args.bytes) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("kaitai: {e}");
            return ExitCode::from(2);
        }
    };
    let groups = find::find(data, &needles);
    // The fields of the file, if a spec describes it (quietly: it may not).
    let mut ctx = Ctx { instances: true, max_bytes: 0, ..Ctx::default() };
    let tree = match &args.ksy {
        Some(ksy) => std::fs::read_to_string(ksy).ok().and_then(|src| {
            let opts = kaitai_codegen::Options {
                import_paths: vec!["/gallery".into()],
                files: kaitai_formats::gallery_files(),
                ..Default::default()
            };
            kaitai_codegen::interpret(&src, Some(Path::new(ksy)), data, &opts, &mut ctx).ok().map(|o| o.tree)
        }),
        None => {
            let ext = Path::new(file).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let tried = match args.format {
                Some(f) => vec![f],
                None => kaitai_formats::candidates(&ext, data),
            };
            tried.into_iter().find_map(|f| (f.parse)(data, &mut ctx).ok())
        }
    };
    let leaves = tree.as_ref().map(|t| hex::leaves(t, data.len())).unwrap_or_default();
    let fields = tree.as_ref().map(hex::fields).unwrap_or_default();
    let mut out = std::io::stdout().lock();
    let n = groups.len();
    let _ = writeln!(
        out,
        "{}",
        style.header(&format!("{file}: {} found {n} time{}", args.files[1], if n == 1 { "" } else { "s" }))
    );
    let shown = if args.all { n } else { n.min(50) };
    for g in &groups[..shown] {
        let readings: Vec<String> = g.iter().map(|&(at, k)| format!("{} at {at:#x}", needles[k].name)).collect();
        // The field that is exactly one of the readings, else the one around it.
        let exact = g.iter().find_map(|&(at, k)| {
            fields.iter().find(|l| l.start == at && l.end == at + needles[k].bytes.len()).map(|l| l.path.clone())
        });
        let around = || {
            let (at, _) = g[g.len() - 1];
            leaves.iter().find(|l| l.start <= at && at < l.end).map(|l| format!("in {}", l.path))
        };
        let field = exact.or_else(around).map(|f| style.name(&format!("  → {f}"))).unwrap_or_default();
        let _ = writeln!(out, "{:#x}: {}{field}", g[0].0, readings.join(", "));
    }
    if shown < n {
        let _ = writeln!(out, "{}", style.dim(&format!("… {} more (--all)", n - shown)));
    }
    ExitCode::SUCCESS
}

/// Whether a tree has values that need `_root`/`_parent` to be evaluated.
fn needs_context(v: &Value) -> bool {
    match v {
        Value::NeedsContext => true,
        Value::Struct(s) => s.fields.iter().any(|f| needs_context(&f.value)),
        Value::List(items) => items.iter().any(needs_context),
        _ => false,
    }
}

/// The tree of a gallery format through the interpreter (its `.ksy`), or
/// `None` if it stops before the end.
fn interpret_gallery(f: &Format, data: &[u8], ctx: &mut Ctx) -> Option<Value> {
    let src = kaitai_formats::source(f.path)?;
    let opts = kaitai_codegen::Options {
        import_paths: vec!["/gallery".into()],
        files: kaitai_formats::gallery_files(),
        ..Default::default()
    };
    let path = Path::new("/gallery").join(f.path);
    let out = kaitai_codegen::interpret(src, Some(&path), data, &opts, ctx).ok()?;
    out.error.is_none().then_some(out.tree)
}

/// zlib, gzip or raw deflate bytes, inflated.
fn inflate(b: &[u8]) -> Option<Vec<u8>> {
    use miniz_oxide::inflate::{decompress_to_vec_with_limit, decompress_to_vec_zlib_with_limit};
    const LIMIT: usize = 1 << 30;
    if let [0x1f, 0x8b, 8, flags, ..] = *b {
        // The gzip header: 10 bytes, then optional fields.
        let mut p = 10;
        if flags & 4 != 0 {
            p += 2 + usize::from(u16::from_le_bytes([*b.get(10)?, *b.get(11)?]));
        }
        for bit in [8, 16] {
            if flags & bit != 0 {
                p += b.get(p..)?.iter().position(|&c| c == 0)? + 1;
            }
        }
        if flags & 2 != 0 {
            p += 2;
        }
        return decompress_to_vec_with_limit(b.get(p..)?, LIMIT).ok();
    }
    decompress_to_vec_zlib_with_limit(b, LIMIT).ok().or_else(|| decompress_to_vec_with_limit(b, LIMIT).ok())
}

/// Parses with a `.ksy` file through the interpreter.
fn interpret(file: &str, ksy: &str, data: &[u8], ctx: &mut Ctx) -> Option<Parsed> {
    let src = match std::fs::read_to_string(ksy) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("kaitai: cannot read {ksy}: {e}");
            return None;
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
            None
        }
        Ok(out) => {
            for w in &out.warnings {
                eprintln!("kaitai: warning: {w}");
            }
            let stopped = out.error.map(|e| {
                let at = out
                    .error_at
                    .map(|p| format!(" (at offset {p:#x}{})", where_in(&out.tree, p, data.len())))
                    .unwrap_or_default();
                format!("parsing stopped{at}: {e}")
            });
            Some(Parsed { header: format!("{file}: {ksy}"), tree: out.tree, stopped })
        }
    }
}
