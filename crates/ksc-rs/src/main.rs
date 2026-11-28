//! `ksc-rs file.ksy [-o output.rs] [-I dir]... [--tree]`

use std::process::ExitCode;

const USAGE: &str =
    "usage: ksc-rs <file.ksy> [-o <output.rs>] [-I <import dir>]... [--tree] [--cache] [--write] [--serde]";

fn main() -> ExitCode {
    let (mut input, mut output, mut opts) = (None, None, kaitai_codegen::Options::default());
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-o" | "--output" if output.is_none() => output = args.next(),
            "-I" | "--import-path" => opts.import_paths.extend(args.next().map(Into::into)),
            "--tree" => opts.tree = true,
            "--cache" => opts.cache = true,
            "--write" => opts.write = true,
            "--serde" => opts.serde = true,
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
