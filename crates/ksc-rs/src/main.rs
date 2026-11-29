//! `ksc-rs file.ksy [-o output.rs] [-I dir]... [--tree]`

use std::process::ExitCode;

const USAGE: &str =
    "usage: ksc-rs <file.ksy> [-o <output.rs>] [-I <import dir>]... [--tree] [--cache] [--write] [--serde] [--lazy] [--mermaid | --dot]";

fn main() -> ExitCode {
    kaitai_codegen::build::large_stack(run)
}

fn run() -> ExitCode {
    let (mut input, mut output, mut opts) = (None, None, kaitai_codegen::Options::default());
    let mut diagram = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-o" | "--output" if output.is_none() => output = args.next(),
            "-I" | "--import-path" => opts.import_paths.extend(args.next().map(Into::into)),
            "--tree" => opts.tree = true,
            "--cache" => opts.cache = true,
            "--write" => opts.write = true,
            "--serde" => opts.serde = true,
            "--lazy" => opts.lazy = true,
            "--mermaid" => diagram = Some(kaitai_codegen::DiagramFormat::Mermaid),
            "--dot" => diagram = Some(kaitai_codegen::DiagramFormat::Dot),
            "-V" | "--version" => {
                println!("ksc-rs {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ if input.is_none() && !a.starts_with('-') => input = Some(a),
            _ => {
                eprintln!("unexpected argument: {a}\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let Some(input) = input else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    // A diagram of the spec instead of code.
    if let Some(format) = diagram {
        let src = match std::fs::read_to_string(&input) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: cannot read {input}: {e}");
                return ExitCode::FAILURE;
            }
        };
        return match kaitai_codegen::diagram(&src, Some(input.as_ref()), &opts, format) {
            Ok(d) => match output {
                Some(path) => std::fs::write(&path, d).map_or(ExitCode::FAILURE, |()| ExitCode::SUCCESS),
                None => {
                    print!("{d}");
                    ExitCode::SUCCESS
                }
            },
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let out = match kaitai_codegen::compile_file_with(&input, &opts) {
        Ok(out) => out,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    for w in &out.warnings {
        eprintln!("warning: {w}");
    }
    match output {
        None => print!("{}", out.code),
        Some(path) => {
            if let Err(e) = std::fs::write(&path, out.code) {
                eprintln!("cannot write {path}: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}
