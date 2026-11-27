//! `ksc-rs fichier.ksy [-o sortie.rs] [-I dossier]…`

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage : ksc-rs <fichier.ksy> [-o <sortie.rs>] [-I <dossier d'import>]…";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut input = None;
    let mut output = None;
    let mut opts = kaitai_codegen::Options::default();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-o" | "--output" => output = args.next(),
            "-I" | "--import-path" => match args.next() {
                Some(p) => opts.import_paths.push(PathBuf::from(p)),
                None => {
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                }
            },
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ if input.is_none() => input = Some(a),
            _ => {
                eprintln!("argument inattendu : {a}\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let Some(input) = input else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match kaitai_codegen::compile_file_with(&input, &opts) {
        Ok(out) => {
            for w in &out.warnings {
                eprintln!("avertissement : {w}");
            }
            match output {
                Some(path) => {
                    if let Err(e) = std::fs::write(&path, out.code) {
                        eprintln!("écriture de {path} : {e}");
                        return ExitCode::FAILURE;
                    }
                }
                None => print!("{}", out.code),
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("erreur : {e}");
            ExitCode::FAILURE
        }
    }
}
