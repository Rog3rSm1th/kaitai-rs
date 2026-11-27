//! `ksc-rs fichier.ksy [-o sortie.rs]`

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut input = None;
    let mut output = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "-o" | "--output" => output = args.next(),
            "-h" | "--help" => {
                println!("usage : ksc-rs <fichier.ksy> [-o <sortie.rs>]");
                return ExitCode::SUCCESS;
            }
            _ if input.is_none() => input = Some(a),
            _ => {
                eprintln!("argument inattendu : {a}");
                return ExitCode::from(2);
            }
        }
    }
    let Some(input) = input else {
        eprintln!("usage : ksc-rs <fichier.ksy> [-o <sortie.rs>]");
        return ExitCode::from(2);
    };
    match kaitai_codegen::compile_file(&input) {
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
