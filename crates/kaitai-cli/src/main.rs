//! `kaitai`: what files are, like `file(1)`, and what is in them: their
//! structure (with the Kaitai Struct gallery formats or a `.ksy`), and the
//! files hidden inside.

mod audit;
mod checksum;
mod compare;
mod diff;
mod doc;
mod find;
mod help;
mod hex;
mod hints;
mod identify;
mod path;
mod peek;
mod query;
mod redact;
mod render;
mod set;

use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use kaitai_formats::{Format, FORMATS};
use kaitai_rt::tree::{Ctx, Value};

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
    Set,
    Compare,
    Audit,
    Query,
    Redact,
    Doc,
    Scan,
    Check,
    Formats,
    Guide,
    Licenses,
    Agent,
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
    out: Option<String>,
    no_fix: bool,
    dry_run: bool,
    /// `kaitai query`: the condition, and the values to show.
    cond: Option<String>,
    show: Option<String>,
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
        out: None,
        no_fix: false,
        dry_run: false,
        cond: None,
        show: None,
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
        Some("set") => Command::Set,
        Some("compare") => Command::Compare,
        Some("audit") => Command::Audit,
        Some("query") => Command::Query,
        Some("redact") => Command::Redact,
        Some("scan") => Command::Scan,
        Some("check") => Command::Check,
        Some("doc") => Command::Doc,
        Some("guide") => Command::Guide,
        Some("formats") => Command::Formats,
        Some("licenses") => Command::Licenses,
        Some("agent") => Command::Agent,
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
                only(
                    &arg,
                    &[
                        Command::Identify,
                        Command::Tree,
                        Command::Hex,
                        Command::Get,
                        Command::Find,
                        Command::Set,
                        Command::Compare,
                        Command::Audit,
                        Command::Query,
                        Command::Redact,
                    ],
                )?;
                let id = value(&arg)?;
                let f = kaitai_formats::find(&id).ok_or(format!("unknown format `{id}` (see `kaitai formats`)"))?;
                a.format = Some(f);
            }
            "-k" | "--ksy" => {
                only(
                    &arg,
                    &[
                        Command::Identify,
                        Command::Tree,
                        Command::Hex,
                        Command::Get,
                        Command::Find,
                        Command::Set,
                        Command::Compare,
                        Command::Audit,
                        Command::Query,
                    ],
                )?;
                a.ksy = Some(value(&arg)?);
            }
            "--json" => {
                only(
                    &arg,
                    &[
                        Command::Identify,
                        Command::Tree,
                        Command::Hex,
                        Command::Get,
                        Command::Scan,
                        Command::Set,
                        Command::Compare,
                        Command::Audit,
                        Command::Query,
                        Command::Redact,
                    ],
                )?;
                a.json = true;
            }
            "-i" | "--instances" => {
                only(&arg, &[Command::Tree, Command::Compare])?;
                a.instances = true;
            }
            "-d" | "--depth" => {
                only(&arg, &[Command::Tree])?;
                a.depth = value(&arg)?.parse().map_err(|_| "--depth expects a number".to_string())?;
            }
            "-a" | "--all" => {
                only(
                    &arg,
                    &[Command::Tree, Command::Hex, Command::Hints, Command::Study, Command::Find, Command::Audit],
                )?;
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
            "-w" | "--where" => {
                only(&arg, &[Command::Query])?;
                a.cond = Some(value(&arg)?);
            }
            "--show" => {
                only(&arg, &[Command::Query])?;
                a.show = Some(value(&arg)?);
            }
            "--out" => {
                only(&arg, &[Command::Set, Command::Redact])?;
                a.out = Some(value(&arg)?);
            }
            "--no-fix" => {
                only(&arg, &[Command::Set])?;
                a.no_fix = true;
            }
            "-n" | "--dry-run" => {
                only(&arg, &[Command::Redact])?;
                a.dry_run = true;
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
                match cmd {
                    Command::Identify => print!("{}", help::MAIN),
                    _ => print!("{}", help::for_command(name(cmd))),
                }
                std::process::exit(0);
            }
            _ => return Err(format!("unknown option `{arg}`")),
        }
    }
    match (a.command, a.files.len()) {
        (Command::Formats | Command::Licenses | Command::Guide | Command::Agent, 0) => {}
        (Command::Guide, 1 | 2) if a.files[0] == "ksy" => {}
        (Command::Formats | Command::Licenses | Command::Guide | Command::Agent, _) => {
            return Err(format!("unexpected argument `{}`", a.files[0]))
        }
        (_, 0) => return Err("no file given".into()),
        (Command::Get, 1) => return Err("no path given: `kaitai get <file> <path>`".into()),
        (Command::Find, 1) => return Err("no value given: `kaitai find <file> <value>`".into()),
        (Command::Get | Command::Find, 2)
        | (
            Command::Tree
            | Command::Hex
            | Command::Peek
            | Command::Hints
            | Command::Scan
            | Command::Check
            | Command::Doc,
            1,
        )
        | (Command::Identify, _) => {}
        (Command::Diff, 1) => return Err("`kaitai diff` compares several files".into()),
        (Command::Compare, 2) | (Command::Audit, _) => {}
        (Command::Query, _) if a.cond.is_none() => {
            return Err(
                "`kaitai query` needs a condition: `kaitai query <file or dir>... --where 'ihdr.width > 4000'`".into()
            )
        }
        (Command::Query, _) => {}
        (Command::Redact, 1) if a.out.is_none() && !a.dry_run => {
            return Err("`kaitai redact` writes a new file: give it with `--out <new>` (or `--dry-run`)".into())
        }
        (Command::Redact, 1) => {}
        (Command::Redact, _) => return Err("`kaitai redact` takes one file: `kaitai redact <file> --out <new>`".into()),
        (Command::Compare, _) => return Err("`kaitai compare` compares two files: `kaitai compare <a> <b>`".into()),
        (Command::Set, 1) => return Err("nothing to set: `kaitai set <file> <path>=<value>... --out <new>`".into()),
        (Command::Set, _) if a.out.is_none() => {
            return Err("`kaitai set` writes a new file: give it with `--out <new>` (`--out -`: stdout)".into())
        }
        (Command::Set, _) => {
            if let Some(bad) = a.files[1..].iter().find(|s| set::assignment(s).is_none()) {
                return Err(format!("`{bad}`: expected <path>=<value>"));
            }
        }
        (Command::Diff | Command::Study, _) => {}
        (Command::Get | Command::Find, _) => return Err(format!("unexpected argument `{}`", a.files[2])),
        (_, _) => return Err(format!("one file at a time (unexpected `{}`)", a.files[1])),
    }
    Ok(a)
}

/// The words that name a command.
const COMMANDS: &[&str] = &[
    "tree", "hex", "peek", "find", "diff", "study", "hints", "get", "set", "compare", "audit", "query", "redact",
    "scan", "check", "doc", "guide", "formats", "licenses", "agent",
];

/// The word of a command, as `kaitai <command> --help` names it.
fn name(cmd: Command) -> &'static str {
    match cmd {
        Command::Identify => "identify",
        Command::Tree => "tree",
        Command::Hex => "hex",
        Command::Peek => "peek",
        Command::Find => "find",
        Command::Diff => "diff",
        Command::Study => "study",
        Command::Hints => "hints",
        Command::Get => "get",
        Command::Set => "set",
        Command::Compare => "compare",
        Command::Audit => "audit",
        Command::Query => "query",
        Command::Redact => "redact",
        Command::Scan => "scan",
        Command::Check => "check",
        Command::Doc => "doc",
        Command::Formats => "formats",
        Command::Guide => "guide",
        Command::Licenses => "licenses",
        Command::Agent => "agent",
    }
}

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
        eprint!("{}", help::MAIN);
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
        Command::Agent => {
            print!("{}", help::agent());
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
        Command::Doc => return doc_spec(&args.files[0]),
        Command::Compare => return compare(&args, color),
        Command::Audit => return audit(&args, color),
        Command::Query => return query_files(&args, color),
        Command::Redact => return redact_file(&args),
        Command::Set => return set_values(&args),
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
        // The file's name, not its path: the same for git's copies of it
        // (`kaitai tree --flat` as a textconv).
        let name = path.file_name().map_or(file.clone(), |n| n.to_string_lossy().into_owned());
        let header = parsed.header.replacen(file.as_str(), &name, 1);
        let _ = writeln!(out, "{}", style.dim(&format!("# {header}")));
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

/// A file parsed for `compare`, `audit` and `set`.
struct Loaded {
    /// The format's id, or the spec's file name.
    label: String,
    /// The gallery format, to parse other files the same way.
    format: Option<&'static Format>,
    tree: Value,
    /// Where parsing stopped, and why.
    stopped: Option<String>,
}

/// Parses `data` with `-k`, `-f`, `format`, or the format detected, quietly:
/// the reason it cannot is the error.
fn load(
    args: &Args,
    file: &str,
    data: &[u8],
    ctx: &mut Ctx,
    format: Option<&'static Format>,
) -> Result<Loaded, String> {
    if let Some(ksy) = &args.ksy {
        let src = std::fs::read_to_string(ksy).map_err(|e| format!("cannot read {ksy}: {e}"))?;
        let opts = kaitai_codegen::Options {
            import_paths: vec!["/gallery".into()],
            files: kaitai_formats::gallery_files(),
            ..Default::default()
        };
        let out = kaitai_codegen::interpret(&src, Some(Path::new(ksy)), data, &opts, ctx).map_err(|e| e.to_string())?;
        let stopped = out.error.map(|e| {
            let at =
                out.error_at.map(|p| format!(" at {p:#x}{}", where_in(&out.tree, p, data.len()))).unwrap_or_default();
            format!("parsing stopped{at}: {e}")
        });
        let label = Path::new(ksy).file_name().map_or(ksy.clone(), |n| n.to_string_lossy().into_owned());
        return Ok(Loaded { label, format: None, tree: out.tree, stopped });
    }
    let tried: Vec<&'static Format> = match format.or(args.format) {
        Some(f) => vec![f],
        None => {
            let ext = Path::new(file).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            kaitai_formats::candidates(&ext, data)
        }
    };
    if tried.is_empty() {
        return Err("no format matches its extension or signature (`--format <id>`, or `-k spec.ksy`)".into());
    }
    let mut errors = Vec::new();
    for f in tried {
        match (f.parse)(data, ctx) {
            Ok(mut tree) => {
                if ctx.instances && needs_context(&tree) {
                    if let Some(t) = interpret_gallery(f, data, ctx) {
                        tree = t;
                    }
                }
                return Ok(Loaded { label: f.id.to_string(), format: Some(f), tree, stopped: None });
            }
            Err(e) => errors.push(format!("{}: {e}", f.id)),
        }
    }
    Err(format!("not recognized ({})", errors.join("; ")))
}

fn read(file: &str) -> Result<Vec<u8>, ExitCode> {
    std::fs::read(file).map_err(|e| {
        eprintln!("kaitai: cannot read {file}: {e}");
        ExitCode::FAILURE
    })
}

/// `kaitai compare`: two files of one format, field by field.
fn compare(args: &Args, color: bool) -> ExitCode {
    let (a, b) = (&args.files[0], &args.files[1]);
    let (da, db) = match (read(a), read(b)) {
        (Ok(x), Ok(y)) => (x, y),
        (Err(c), _) | (_, Err(c)) => return c,
    };
    let ctx = || Ctx { instances: args.instances, max_bytes: usize::MAX, max_items: usize::MAX, ..Ctx::default() };
    let la = match load(args, a, &da, &mut ctx(), None) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("kaitai: {a}: {e}");
            return ExitCode::FAILURE;
        }
    };
    // The second file is read as the first one is.
    let lb = match load(args, b, &db, &mut ctx(), la.format) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("kaitai: {b}: {e}");
            return ExitCode::FAILURE;
        }
    };
    for (f, l) in [(a, &la), (b, &lb)] {
        if let Some(e) = &l.stopped {
            eprintln!("kaitai: {f}: {e} (compared up to there)");
        }
    }
    let changes = compare::diff(&la.tree, &lb.tree);
    let style = render::Style { color, all: false, offsets: false };
    let out = if args.json {
        format!("{}\n", compare::json((a, b), &la.label, &changes))
    } else {
        compare::text((a, b), &la.label, &changes, &style)
    };
    let _ = std::io::stdout().lock().write_all(out.as_bytes());
    ExitCode::SUCCESS
}

/// The files of `args`, directories walked (sorted, hidden entries left out).
fn files_of(paths: &[String]) -> Vec<String> {
    fn walk(dir: &Path, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
                continue;
            }
            if p.is_dir() {
                walk(&p, out);
            } else if p.is_file() {
                out.push(p.to_string_lossy().into_owned());
            }
        }
    }
    let mut out = Vec::new();
    for p in paths {
        if Path::new(p).is_dir() {
            walk(Path::new(p), &mut out);
        } else {
            out.push(p.clone());
        }
    }
    out
}

/// `kaitai audit`: the bytes no field reads, in each file.
fn audit(args: &Args, color: bool) -> ExitCode {
    let style = render::Style { color, all: args.all, offsets: false };
    let mut out = std::io::stdout().lock();
    let mut json = Vec::new();
    let mut failed = false;
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    let files = files_of(&args.files);
    for file in &files {
        let data = match read(file) {
            Ok(d) => d,
            Err(_) => {
                failed = true;
                continue;
            }
        };
        let mut ctx = Ctx { instances: true, max_bytes: 0, ..Ctx::default() };
        let loaded = load(args, file, &data, &mut ctx, None);
        let (text, verdict) = match &loaded {
            Err(e) => {
                let s = |t: &str| json_str(t);
                json.push(format!(
                    r#"{{"file":{},"format":null,"size":{},"read":null,"verdict":"not parsed","error":{},"regions":[]}}"#,
                    s(file),
                    data.len(),
                    s(e)
                ));
                (format!("{}  {}\n", style.name(file), style.dim(&format!("not parsed: {e}"))), "not parsed")
            }
            Ok(l) => {
                let regions = audit::regions(&l.tree, &data, &l.label);
                let mut t = audit::text(file, &l.label, data.len(), &regions, args.all, &style);
                if let Some(e) = &l.stopped {
                    t.push_str(&style.error(&format!("  {e}\n")));
                }
                json.push(audit::json(file, &l.label, data.len(), &regions));
                (t, audit::verdict(&regions))
            }
        };
        *counts.entry(verdict).or_default() += 1;
        if !args.json && out.write_all(text.as_bytes()).is_err() {
            return ExitCode::SUCCESS;
        }
    }
    if args.json {
        let _ = writeln!(out, "[{}]", json.join(","));
    } else if files.len() > 1 {
        let parts: Vec<String> = counts.iter().map(|(k, n)| format!("{n} {k}")).collect();
        let _ = writeln!(out, "{}", style.dim(&format!("{} files: {}", files.len(), parts.join(", "))));
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Whether `v` (read again) is what `kaitai set` wrote: `want` as
/// `set::expected` gives it (enums by number).
fn reads_back(v: &Value, want: &str) -> bool {
    match v {
        Value::Enum { value, .. } => value.to_string() == want,
        _ => render::plain(v).as_deref() == Some(want),
    }
}

/// `kaitai set`: values changed in place, into a new file, checked.
fn set_values(args: &Args) -> ExitCode {
    let file = &args.files[0];
    let out_path = args.out.as_deref().unwrap_or("-");
    let fail = |e: String| {
        eprintln!("kaitai: {file}: {e}; nothing written");
        ExitCode::FAILURE
    };
    let data = match read(file) {
        Ok(d) => d,
        Err(c) => return c,
    };
    let ctx = || Ctx { instances: false, max_bytes: usize::MAX, max_items: usize::MAX, ..Ctx::default() };
    let before = match load(args, file, &data, &mut ctx(), None) {
        Ok(l) => l,
        Err(e) => return fail(e),
    };
    if let Some(e) = &before.stopped {
        return fail(format!("the file does not parse to the end ({e})"));
    }
    let mut new = data.clone();
    // The tree of `new`, parsed again after a text changes length.
    let mut tree = before.tree.clone();
    // (path, old value, expected value, span in the new file)
    let mut done: Vec<(String, String, String, (usize, usize))> = Vec::new();
    // Lengths that followed a text: (path, old, new).
    let mut followed: Vec<(String, i128, i128)> = Vec::new();
    for arg in &args.files[1..] {
        let (path, text) = set::assignment(arg).unwrap_or_default();
        let found = match path::resolve(&tree, path) {
            Ok(f) => f,
            Err(e) => return fail(e),
        };
        let (Some((s, e)), false) = (found.span, found.ty.is_empty()) else {
            return fail(format!(
                "`{path}` cannot be set: only numbers, enums and texts read from the file as such can (it is {})",
                render::plain(found.value).map_or("a struct or a list".into(), |v| format!("`{v}`"))
            ));
        };
        let old_text = match found.value {
            Value::Enum { value, .. } => value.to_string(),
            v => render::plain(v).unwrap_or_default(),
        };
        let bytes = match kaitai_rt::edit::encode(found.ty, text, e - s) {
            Ok(b) => b,
            Err(err) => return fail(format!("`{path}`: {err}")),
        };
        let ty = found.ty;
        match (ty.strip_prefix("str:"), found.value) {
            (Some(enc), Value::Str(old)) => {
                // The text's own bytes: a terminator or padding after them stays.
                let old_bytes = match kaitai_rt::edit::encode_text(enc, old) {
                    Ok(b) if new.get(s..s + b.len()) == Some(&b[..]) => b,
                    _ => return fail(format!("`{path}`: its bytes are not its text in {enc}: cannot be set")),
                };
                let want = set::expected(ty, text);
                // Read again: the text in its place, and read back.
                let check = |data: &[u8]| -> Result<Value, String> {
                    let l = load(args, file, data, &mut ctx(), before.format)?;
                    if let Some(e) = l.stopped {
                        return Err(e);
                    }
                    match path::resolve(&l.tree, path) {
                        Ok(f) if reads_back(f.value, &want) && f.span.is_some_and(|(a, _)| a == s) => Ok(()),
                        Ok(f) => Err(format!(
                            "it would read `{}`",
                            compare::short(&render::plain(f.value).unwrap_or_default())
                        )),
                        Err(e) => Err(e),
                    }?;
                    Ok(l.tree)
                };
                let rest = &new[s + old_bytes.len()..e];
                // A text of fixed size, padded (with 0 or spaces): the padding
                // takes what the text does not.
                let padded = (bytes.len() <= e - s && !rest.is_empty() && rest.iter().all(|&b| b == rest[0]))
                    .then(|| {
                        let mut d = new.clone();
                        d[s..s + bytes.len()].copy_from_slice(&bytes);
                        d[s + bytes.len()..e].fill(rest[0]);
                        check(&d)
                            .ok()
                            .filter(|t| path::resolve(t, path).is_ok_and(|f| f.span == Some((s, e))))
                            .map(|t| (d, t))
                    })
                    .flatten();
                if old_bytes.len() == bytes.len() {
                    new[s..s + bytes.len()].copy_from_slice(&bytes);
                } else if let Some((d, t)) = padded {
                    new = d;
                    tree = t;
                } else {
                    let (data, lengths) = kaitai_rt::edit::resize(&new, &tree, s, old_bytes.len(), &bytes);
                    tree = match check(&data) {
                        Ok(t) => t,
                        Err(e) => return fail(text_moved(path, &e, lengths.is_empty())),
                    };
                    new = data;
                    followed.extend(lengths.into_iter().map(|l| (l.path, l.old, l.new)));
                }
                done.push((path.to_string(), old_text, set::expected(ty, text), (s, s + bytes.len())));
            }
            _ => {
                new[s..e].copy_from_slice(&bytes);
                done.push((path.to_string(), old_text, set::expected(ty, text), (s, e)));
            }
        }
    }
    // Checksums and sizes the format requires, made right again.
    let fixed = match (before.format, args.no_fix) {
        (Some(f), false) => fix_sums(f, &mut new),
        _ => Vec::new(),
    };
    // Read again: the values set, and nothing else but checksums, changed.
    let after = match load(args, file, &new, &mut ctx(), before.format) {
        Ok(l) => l,
        Err(e) => return fail(format!("the new file does not parse: {e}")),
    };
    if let Some(e) = &after.stopped {
        return fail(format!("the new file does not parse to the end ({e})"));
    }
    for (path, _, want, _) in &done {
        match path::resolve(&after.tree, path) {
            Ok(f) if reads_back(f.value, want) => {}
            Ok(f) => {
                let got = render::plain(f.value).unwrap_or_default();
                return fail(format!("`{path}` reads `{got}` in the new file, not `{want}`"));
            }
            Err(e) => return fail(format!("`{path}` is no more in the new file: {e}")),
        }
    }
    // Allowed to change: the values set, the lengths that followed them, the
    // checksums (where they are in the new file).
    let mut spans = Vec::new();
    for (path, _, _, _) in &done {
        if let Some(sp) = path::resolve(&after.tree, path).ok().and_then(|f| f.span) {
            spans.push(sp);
        }
    }
    spans.extend(fixed.iter().map(|&(o, _, n)| (o, o + n)));
    let allowed = |c: &compare::Change| {
        c.kind() == "changed"
            && (followed.iter().any(|(p, _, _)| *p == c.path)
                || c.new.as_ref().and_then(|n| n.span).is_some_and(|(a, b)| spans.iter().any(|&(s, e)| a < e && s < b)))
    };
    // A text that changed length moves what follows it: only values count.
    let moved = new.len() != data.len() || !followed.is_empty();
    let changes = compare::changes(&compare::entries(&before.tree), &compare::entries(&after.tree), !moved);
    if let Some(c) = changes.iter().find(|c| !allowed(c)) {
        let what = match (&c.old, &c.new) {
            (Some(o), Some(n)) if o.value != n.value => {
                format!("`{}` would read `{}` instead of `{}`", c.path, n.value, o.value)
            }
            (Some(_), Some(_)) => format!("`{}` would move", c.path),
            (None, _) => format!("`{}` would appear", c.path),
            (_, None) => format!("`{}` would disappear", c.path),
        };
        return fail(format!("this changes how the file reads: {what} (a size, count or offset was set?)"));
    }
    let written =
        if out_path == "-" { std::io::stdout().lock().write_all(&new) } else { std::fs::write(out_path, &new) };
    if let Err(e) = written {
        eprintln!("kaitai: cannot write {out_path}: {e}");
        return ExitCode::FAILURE;
    }
    // What was done: on stdout, unless the file went there.
    let report = if args.json {
        let s = |t: &str| json_str(t);
        let set: Vec<String> = done
            .iter()
            .map(|(p, o, n, (a, b))| format!(r#"{{"path":{},"old":{},"new":{},"at":[{a},{b}]}}"#, s(p), s(o), s(n)))
            .collect();
        let fixed: Vec<String> =
            fixed.iter().map(|(o, w, n)| format!(r#"{{"offset":{o},"len":{n},"what":{}}}"#, s(w))).collect();
        let lengths: Vec<String> =
            followed.iter().map(|(p, o, n)| format!(r#"{{"path":{},"old":{o},"new":{n}}}"#, s(p))).collect();
        format!(
            r#"{{"file":{},"out":{},"set":[{}],"lengths":[{}],"fixed":[{}]}}"#,
            s(file),
            s(out_path),
            set.join(","),
            lengths.join(","),
            fixed.join(",")
        )
    } else {
        let mut lines: Vec<String> =
            done.iter().map(|(p, o, n, (a, b))| format!("set {p}: {o} → {n}  [@{a:#x}+{}]", b - a)).collect();
        lines.extend(followed.iter().map(|(p, o, n)| format!("updated {p}: {o} → {n} (the length of the text)")));
        lines.extend(fixed.iter().map(|(o, w, _)| format!("updated {w} at {o:#x}")));
        lines.push(format!("wrote {out_path}"));
        lines.join("\n")
    };
    if out_path == "-" {
        eprintln!("{report}");
    } else {
        println!("{report}");
    }
    ExitCode::SUCCESS
}

/// Why a text of another length cannot be set.
fn text_moved(path: &str, why: &str, none: bool) -> String {
    let lengths = if none {
        "no length measuring it was found, or could hold its new size"
    } else {
        "the lengths measuring it were updated"
    };
    format!("`{path}` takes another number of bytes and the file reads differently ({why}): {lengths}; give it as many bytes as before")
}

/// `kaitai query`: the files whose values meet a condition.
fn query_files(args: &Args, color: bool) -> ExitCode {
    let usage = |e: String| {
        eprintln!("kaitai: {e}");
        ExitCode::from(2)
    };
    let (id, cond) = query::split_format(args.cond.as_deref().unwrap_or_default());
    let format = match id {
        Some(id) => match kaitai_formats::find(id) {
            Some(f) => Some(f),
            None => return usage(format!("--where: no format `{id}` (`kaitai formats` lists them)")),
        },
        None => args.format,
    };
    let expr = match kaitai_expr::parse(cond) {
        Ok(e) => e,
        Err(e) => return usage(format!("--where `{cond}`: {e}")),
    };
    let mut shows = Vec::new();
    for s in query::split_list(args.show.as_deref().unwrap_or_default()) {
        match kaitai_expr::parse(s) {
            Ok(e) => shows.push((s, e)),
            Err(e) => return usage(format!("--show `{s}`: {e}")),
        }
    }
    let style = render::Style { color, all: false, offsets: false };
    let mut out = std::io::stdout().lock();
    let (mut json, mut matched, mut parsed, mut failed) = (Vec::new(), 0, 0, false);
    // Why the condition could not be evaluated, and on how many files.
    let mut errors: Vec<(String, usize)> = Vec::new();
    let files = files_of(&args.files);
    for file in &files {
        let Ok(data) = read(file) else {
            failed = true;
            continue;
        };
        if let (Some(f), None) = (format, &args.ksy) {
            // Files of other formats are left out without parsing them.
            let ext = Path::new(file).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !kaitai_formats::candidates(&ext, &data).iter().any(|c| c.id == f.id) {
                continue;
            }
        }
        let mut ctx = Ctx { instances: true, max_items: usize::MAX, max_bytes: 256, ..Ctx::default() };
        let Ok(loaded) = load(args, file, &data, &mut ctx, format) else { continue };
        parsed += 1;
        match query::eval(&expr, &loaded.tree, data.len()) {
            Ok(query::Q::Bool(true)) => {}
            Ok(query::Q::Bool(false)) => continue,
            Ok(q) => return usage(format!("--where `{cond}` gives {}, not true or false", query::show(&q))),
            Err(e) => {
                match errors.iter_mut().find(|(m, _)| *m == e) {
                    Some((_, n)) => *n += 1,
                    None => errors.push((e, 1)),
                }
                continue;
            }
        }
        matched += 1;
        let values: Vec<(&str, String)> = shows
            .iter()
            .map(|(s, e)| {
                let v = query::eval(e, &loaded.tree, data.len())
                    .map_or_else(|e| format!("error: {e}"), |q| query::show(&q));
                (*s, v)
            })
            .collect();
        if args.json {
            let vals: Vec<String> = values.iter().map(|(k, v)| format!("{}:{}", json_str(k), json_str(v))).collect();
            json.push(format!(
                r#"{{"file":{},"format":{},"values":{{{}}}}}"#,
                json_str(file),
                json_str(&loaded.label),
                vals.join(",")
            ));
        } else {
            let vals: Vec<String> = values.iter().map(|(k, v)| format!("{}={v}", style.name(k))).collect();
            let line = format!("{}  {}  {}", file, style.dim(&loaded.label), vals.join("  "));
            if writeln!(out, "{}", line.trim_end()).is_err() {
                return ExitCode::SUCCESS;
            }
        }
    }
    if args.json {
        let _ = writeln!(out, "[{}]", json.join(","));
    }
    // How many, on stderr: stdout is the list of files.
    let what = format.map_or(String::new(), |f| format!(" {}", f.id));
    eprintln!("kaitai: {matched} of {parsed}{what} files match ({} files read)", files.len());
    if !errors.is_empty() {
        errors.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let (e, n) = &errors[0];
        eprintln!("kaitai: the condition cannot be evaluated on {n} of them: {e}");
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Makes the checksums and sizes `kaitai_formats::checksums` knows right in
/// `data`: (offset, what, length) of each one written.
fn fix_sums(f: &Format, data: &mut [u8]) -> Vec<(usize, String, usize)> {
    let mut fixed: Vec<(usize, String, usize)> = Vec::new();
    // A size can change a checksum after it, and so on: a few rounds.
    for _ in 0..8 {
        let sums = kaitai_formats::checksums(f.id, data);
        if sums.is_empty() {
            break;
        }
        for c in sums {
            data[c.offset..c.offset + c.bytes.len()].copy_from_slice(&c.bytes);
            if !fixed.iter().any(|(o, _, _)| *o == c.offset) {
                fixed.push((c.offset, c.what, c.bytes.len()));
            }
        }
    }
    fixed
}

/// `kaitai redact`: the metadata of a file removed, checked.
fn redact_file(args: &Args) -> ExitCode {
    let file = &args.files[0];
    let out_path = args.out.as_deref().unwrap_or("-");
    let fail = |e: String| {
        eprintln!("kaitai: {file}: {e}; nothing written");
        ExitCode::FAILURE
    };
    let data = match read(file) {
        Ok(d) => d,
        Err(c) => return c,
    };
    let ctx = || Ctx { instances: false, max_bytes: usize::MAX, max_items: usize::MAX, ..Ctx::default() };
    let before = match load(args, file, &data, &mut ctx(), None) {
        Ok(l) => l,
        Err(e) => return fail(e),
    };
    if let Some(e) = &before.stopped {
        return fail(format!("the file does not parse to the end ({e})"));
    }
    let Some(format) = before.format else { return fail("a gallery format is needed".into()) };
    let rules: Vec<&redact::Rule> = redact::RULES.iter().filter(|r| r.format == format.id).collect();
    if rules.is_empty() {
        let known = redact::formats().join(", ");
        return fail(format!("redact knows where {known} files keep metadata, not {} files", format.id));
    }
    // The blocks to remove: (path, bytes, what they hold, the block).
    let mut gone: Vec<(String, (usize, usize), &str, String)> = Vec::new();
    for r in rules {
        let cond = kaitai_expr::parse(r.cond).expect("a redact rule parses");
        let Ok(found) = path::resolve(&before.tree, r.list) else { continue };
        let Value::List(items) = found.value else { continue };
        for (i, it) in items.iter().enumerate() {
            if let (Value::Struct(st), Ok(query::Q::Bool(true))) = (it, query::eval(&cond, it, data.len())) {
                if let Some(span) = st.span {
                    gone.push((format!("{}[{i}]", r.list), span, r.what, compare::summary(it)));
                }
            }
        }
    }
    gone.sort_by_key(|g| g.1);
    let mut new = data.clone();
    for (_, (a, b), _, _) in gone.iter().rev() {
        new.drain(*a..*b);
    }
    let fixed = fix_sums(format, &mut new);
    // Read again: the same, less the blocks removed.
    let after = match load(args, file, &new, &mut ctx(), Some(format)) {
        Ok(l) => l,
        Err(e) => return fail(format!("the new file does not parse: {e}")),
    };
    if let Some(e) = &after.stopped {
        return fail(format!("the new file does not parse to the end ({e})"));
    }
    let allowed = |c: &compare::Change| match c.kind() {
        "removed" => gone.iter().any(|g| g.0 == c.path),
        "changed" => {
            c.new.as_ref().and_then(|n| n.span).is_some_and(|(a, b)| fixed.iter().any(|&(o, _, n)| a < o + n && o < b))
        }
        _ => false,
    };
    if let Some(c) = compare::diff(&before.tree, &after.tree).iter().find(|c| !allowed(c)) {
        return fail(format!("removing the metadata would change `{}` ({}): please report it", c.path, c.kind()));
    }
    if !args.dry_run {
        let written =
            if out_path == "-" { std::io::stdout().lock().write_all(&new) } else { std::fs::write(out_path, &new) };
        if let Err(e) = written {
            eprintln!("kaitai: cannot write {out_path}: {e}");
            return ExitCode::FAILURE;
        }
    }
    let report = if args.json {
        let s = |t: &str| json_str(t);
        let removed: Vec<String> = gone
            .iter()
            .map(|(p, (a, b), w, blk)| {
                format!(r#"{{"path":{},"what":{},"block":{},"at":[{a},{b}]}}"#, s(p), s(w), s(blk))
            })
            .collect();
        let fixed: Vec<String> =
            fixed.iter().map(|(o, w, n)| format!(r#"{{"offset":{o},"len":{n},"what":{}}}"#, s(w))).collect();
        let out = if args.dry_run { "null".to_string() } else { s(out_path) };
        format!(
            r#"{{"file":{},"out":{out},"removed":[{}],"bytes_removed":{},"fixed":[{}]}}"#,
            s(file),
            removed.join(","),
            data.len() - new.len(),
            fixed.join(",")
        )
    } else {
        let mut lines: Vec<String> =
            gone.iter().map(|(p, (a, b), w, blk)| format!("removed {p}: {w} {blk}  [@{a:#x}+{}]", b - a)).collect();
        if gone.is_empty() {
            lines.push("no metadata found".into());
        }
        lines.extend(fixed.iter().map(|(o, w, _)| format!("updated {w} at {o:#x}")));
        lines.push(if args.dry_run { "nothing written (--dry-run)".into() } else { format!("wrote {out_path}") });
        lines.join("\n")
    };
    if out_path == "-" && !args.dry_run {
        eprintln!("{report}");
    } else {
        println!("{report}");
    }
    ExitCode::SUCCESS
}

/// `kaitai doc`: a spec, or a gallery format, documented in Markdown.
fn doc_spec(what: &str) -> ExitCode {
    let src = match kaitai_formats::find(what).and_then(|f| kaitai_formats::source(f.path)) {
        Some(src) if !Path::new(what).exists() => src.to_string(),
        _ => match std::fs::read_to_string(what) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("kaitai: cannot read {what}: {e} (a .ksy file, or a format of `kaitai formats`)");
                return ExitCode::FAILURE;
            }
        },
    };
    match kaitai_ksy::parse(&src) {
        Ok(spec) => {
            let _ = std::io::stdout().lock().write_all(doc::markdown(&spec).as_bytes());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("kaitai: {what}: {e} (`kaitai check` says more)");
            ExitCode::FAILURE
        }
    }
}
