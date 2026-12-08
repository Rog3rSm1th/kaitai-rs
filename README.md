# kaitai-rs

[![crates.io](https://img.shields.io/crates/v/kaitai-codegen.svg)](https://crates.io/crates/kaitai-codegen)
[![docs.rs](https://img.shields.io/docsrs/kaitai-codegen)](https://docs.rs/kaitai-codegen)
[![CI](https://github.com/Rog3rSm1th/kaitai-rs/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/Rog3rSm1th/kaitai-rs/actions/workflows/ci.yml)

**[Try the Web IDE](https://rog3rsm1th.github.io/kaitai-rs/)** ·
[Downloads](https://github.com/Rog3rSm1th/kaitai-rs/releases) ·
[Documentation](docs/usage.md)

A Rust rewrite of [Kaitai Struct](https://kaitai.io/): describe a binary
format once in a `.ksy` file, get a fast Rust parser for it.

- **Compiled from `build.rs`**: no Java, no generated files to commit.
- **Zero-copy**: fields borrow the input (`&'a [u8]`, `&'a str`); no `Rc`,
  no `RefCell`, no `unsafe` in generated code.
- **Read and write**: parse, edit, write back; what cannot be written back
  right is an error, never a wrong file.
- **serde**: optional `Serialize` on generated types (JSON, YAML…).
- **`no_std`-ready**: generated parsers only need `alloc`.
- **Strict**: anything unsupported is a compile error, never a silently
  wrong parser.
- **Batteries**: a `.ksy` interpreter, a CLI that opens any file of the
  official format gallery, a language server, and a Web IDE.

<p align="center"><a href="https://rog3rsm1th.github.io/kaitai-rs/"><img src="docs/img/web-ide.png" alt="The Web IDE: the PNG spec, the structure of the parsed file, and its bytes, with the fields of the header in color, the coverage and entropy of the file, and a GIF found after its end." width="880"></a></p>

## Quick start

Rust 1.77 or newer:

```toml
# Cargo.toml
[dependencies]
kaitai-rt = "0.1"

[build-dependencies]
kaitai-codegen = "0.1"
```

```rust
// build.rs
fn main() {
    kaitai_codegen::build::compile("formats/png.ksy");
}
```

```rust
// src/main.rs
mod png {
    kaitai_rt::include_ksy!("png");
}

fn main() -> Result<(), kaitai_rt::Error> {
    let data = std::fs::read("image.png").expect("read");
    let img = png::Png::parse(&data)?; // borrows `data`
    println!("{}x{}, {:?}", img.ihdr.width, img.ihdr.height, img.ihdr.color_type);
    for chunk in &img.chunks {
        println!("{} ({} bytes)", chunk.r#type()?, chunk.len);
    }
    Ok(())
}
```

No `build.rs`? With the `kaitai-rs-macros` crate,
`kaitai_rs_macros::ksy!("formats/png.ksy")` compiles the spec in place.

Each `.ksy` type becomes a struct with public fields, `if` becomes `Option`,
`repeat` becomes `Vec`, enums keep unknown values, `switch-on` becomes an
enum, instances become methods. [docs/usage.md](docs/usage.md) has the full
mapping, errors, options and the supported features.

<p align="center"><img src="docs/img/zero-copy.svg" alt="The parsed PNG header: magic and ihdr_type borrow ranges of the input buffer, ihdr_len and ihdr.width are decoded integers." width="880"></p>

<p align="center"><img src="docs/img/architecture.svg" alt="A .ksy spec is resolved by kaitai-codegen, then compiled to a zero-copy parser (build.rs, ksc-rs) or interpreted at run time; both give the same tree, used by the kaitai CLI and the Web IDE." width="880"></p>

## Tools

| Tool | What it does | Get it |
|---|---|---|
| **Web IDE** | write a spec and see a file parsed as you type | [online](https://rog3rsm1th.github.io/kaitai-rs/), or [download](https://github.com/Rog3rSm1th/kaitai-rs/releases) it to host it |
| **`kaitai`** | says what files are, shows their fields and bytes, finds the files inside; changes values, compares, queries and cleans files; made for agents too ([skill](skills/kaitai/SKILL.md)) | [download](https://github.com/Rog3rSm1th/kaitai-rs/releases), or from source |
| **`ksc-rs`** | prints the Rust generated for a spec, or a diagram | `cargo install ksc-rs`, or [download](https://github.com/Rog3rSm1th/kaitai-rs/releases) |
| **`kaitai-lsp`** | errors, documentation and completion in your editor ([setup](crates/kaitai-lsp/README.md)) | `cargo install kaitai-lsp`, or [download](https://github.com/Rog3rSm1th/kaitai-rs/releases) |
| **Python** | the gallery, or any spec, from Python ([details](crates/kaitai-py/README.md)) | `pip install ./crates/kaitai-py`, from source |

Downloads are for Linux (x86-64, ARM), macOS (Apple silicon) and Windows. They
are not signed: macOS and Windows may warn on the first run.

### Web IDE

In the spirit of the [Kaitai Web IDE](https://ide.kaitai.io/): drop a file, its
format is detected and its spec opens in an editor. Everything runs in the
browser, nothing is uploaded.

- **Write a spec**: the file is parsed again as you type, with completion and
  documentation; select bytes to make a field of them; see the generated Rust.
- **Understand a file**: structure and bytes linked both ways, the bytes no
  field describes, entropy, a data inspector, the files hidden inside.
- **Change it**: edit values or bytes, fix checksums, compare two files field
  by field.

### `kaitai`

Like `file`, with the key facts of each format and what is hidden inside; then
reads, changes, compares and searches files field by field:

```console
$ kaitai photo.png library.so tone.wav firmware.bin
photo.png     PNG image · 1600×900 · RGB, 8-bit · 101 KiB
library.so    ELF · 64-bit shared object · x86-64 · 3.4 KiB
tone.wav      WAVE audio · PCM · 8000 Hz · 8-bit · 1 channel · 846 bytes
firmware.bin  data · 4.8 KiB
              contains gzip at 0x400, elf at 0x576 → kaitai scan
$ kaitai tree -o icon.png           # the structure, field by field
$ kaitai hex icon.png               # the bytes, named by field; those no field describes
$ kaitai tree -k my.ksy file.bin    # with your own spec
$ kaitai scan -x out/ firmware.bin  # the files and streams inside, extracted
$ kaitai get icon.png ihdr.width     # one value
$ kaitai set icon.png ihdr.width=640 --out new.png   # changed, checksums and lengths follow, checked
$ kaitai compare a.png b.png        # what differs, field by field
$ kaitai query ~/Pictures --where 'png: ihdr.width > 4000'   # files by their values
$ kaitai audit photos/              # bytes no field reads: hidden data
$ kaitai redact photo.jpg --out clean.jpg   # EXIF, GPS, comments removed, image untouched
$ kaitai doc my.ksy > my.md         # a spec documented, with RFC-style diagrams
```

For AI agents too: the commands that read or change files have `--json`;
`kaitai tree --flat` gives one line per value (`ihdr.width =
22  [u4be @0x10+4]`), `kaitai get` one value, `kaitai check` a spec's errors by
line, `kaitai agent` the whole reference (commands, options, output formats,
exit codes) and `kaitai guide` the method; [`skills/kaitai`](skills/kaitai/SKILL.md)
is a skill to drop into an agent (`~/.claude/skills/` for Claude Code).

## Status

| | |
|---|---|
| [Official format gallery](https://github.com/kaitai-io/kaitai_struct_formats) | **192/192** formats compile, without rustc or clippy warnings; the 185 under permissive licenses are built into the CLI, Web IDE and Python package |
| [Official test suite](https://github.com/kaitai-io/kaitai_struct_tests), compiled | **314/320** specs pass, none fail; the 6 others need back-pointers or dynamic typing (excluded by design) |
| Official test suite, interpreter | **316/320**; the 4 others use custom processors (user code) |
| Writing | **264** of the 280 parsable specs of the test suite are written back byte for byte; real files of 16 formats too, or refused |
| Real files (17 gallery formats, hundreds of files) | parsed with every instance evaluated; the interpreter gives the same trees; remaining failures come from the formats themselves |
| Tests | 773 Rust tests (721 in the default suite, 91% line coverage); the Web IDE is tested in Chrome, Firefox and Safari |

Throughput (`cargo run --release -p kaitai-tests --example bench`, 4 cores): a PNG with 100k chunks parses at about 400 MB/s, integer reads run at about 8 GB/s.

kaitai-rs is young (0.1): its API may still change. [CHANGELOG.md](CHANGELOG.md)
says what did.

## Documentation

- [docs/usage.md](docs/usage.md): using kaitai-rs: the generated API,
  errors, options, interpreter, CLIs, Web IDE, supported features
- [docs/writing-ksy.md](docs/writing-ksy.md): writing a `.ksy` spec, step by step, for
  agents and people (also `kaitai guide ksy`).
- [docs/contributing.md](docs/contributing.md): how it works inside, where
  each feature lives, tests, debugging
- [AGENTS.md](AGENTS.md), [llms.txt](llms.txt): entry points for AI assistants

## Development

The gallery and the test suite are git submodules:
`git clone --recurse-submodules`, or `git submodule update --init`.

```sh
cargo test                 # compiler, runtime, conformance (light)
cargo test --workspace     # + the whole gallery, CLI, WebAssembly
cargo clippy --workspace --all-targets
web/build.sh && python3 -m http.server -d web 8000   # the Web IDE, locally
```

| Crate | Role |
|---|---|
| [`kaitai-codegen`](https://crates.io/crates/kaitai-codegen) | the compiler (`build.rs` API) and the interpreter |
| [`kaitai-rs-macros`](https://crates.io/crates/kaitai-rs-macros) | the `ksy!` macro (compiler without `build.rs`) |
| [`kaitai-rt`](https://crates.io/crates/kaitai-rt) | runtime used by generated code |
| [`kaitai-ksy`](https://crates.io/crates/kaitai-ksy), [`kaitai-expr`](https://crates.io/crates/kaitai-expr) | `.ksy` model, expression parser |
| [`ksc-rs`](https://crates.io/crates/ksc-rs), `kaitai-cli` | the `ksc-rs` and `kaitai` binaries |
| `kaitai-formats`, `kaitai-wasm` | the compiled gallery and its registry; the Web IDE's WebAssembly module |
| `kaitai-py` | Python bindings (`import kaitai_rs`) |
| [`kaitai-lsp`](https://crates.io/crates/kaitai-lsp) | language server for `.ksy` files |
| `kaitai-tests`, `kaitai-conformance` | end-to-end tests; the official test suite |

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option.

kaitai-rs is an independent project, not affiliated with the
[Kaitai Struct](https://kaitai.io/) project; it implements the `.ksy`
language and contains no code of the official compiler. The format gallery
and the test suite are git submodules, under their own licenses: each
gallery format has its own (`meta/license`). The CLI, the Web IDE and the
Python package only build in the formats under permissive licenses
(`kaitai licenses` lists them, downloads have their notices); the `all-formats` feature of
`kaitai-formats` adds the copyleft ones, whose licenses then apply.
