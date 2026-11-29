# kaitai-rs

A Rust rewrite of [Kaitai Struct](https://kaitai.io/): describe a binary
format once in a `.ksy` file, get a fast Rust parser for it.

- **Compiled from `build.rs`**: no Java, no generated files to commit.
- **Zero-copy**: fields borrow the input (`&'a [u8]`, `&'a str`); no `Rc`,
  no `RefCell`, no `unsafe` in generated code.
- **Read and write**: optional serialization; parse, edit, write back.
- **serde**: optional `Serialize` on generated types (JSON, YAML…).
- **`no_std`-ready**: generated parsers only need `alloc`.
- **Strict**: anything unsupported is a compile error, never a silently
  wrong parser.
- **Batteries**: a `.ksy` interpreter, a CLI that opens any file of the
  official format gallery, and a Web IDE with live spec editing.

<p align="center"><img src="docs/img/architecture.svg" alt="A .ksy spec is resolved by kaitai-codegen, then compiled to a zero-copy parser (build.rs, ksc-rs) or interpreted at run time; both give the same tree, used by the kaitai CLI and the Web IDE." width="880"></p>

## Quick start

```toml
# Cargo.toml (kaitai-rs is not on crates.io yet: use a path or git dependency)
[dependencies]
kaitai-rt = { path = "../kaitai-rs/crates/kaitai-rt" }

[build-dependencies]
kaitai-codegen = { path = "../kaitai-rs/crates/kaitai-codegen" }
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

No `build.rs`? `kaitai_macros::ksy!("formats/png.ksy")` compiles the spec
in place.

Each `.ksy` type becomes a struct with public fields, `if` becomes `Option`,
`repeat` becomes `Vec`, enums keep unknown values, `switch-on` becomes an
enum, instances become methods. [docs/usage.md](docs/usage.md) has the full
mapping, errors, options and the supported features.

<p align="center"><img src="docs/img/zero-copy.svg" alt="The parsed PNG header: magic and ihdr_type borrow ranges of the input buffer, ihdr_len and ihdr.width are decoded integers." width="880"></p>

## Tools

[Releases](https://github.com/Rog3rSm1th/kaitai-rs/releases) have `kaitai`,
`ksc-rs` and `kaitai-lsp` for Linux, macOS (Apple silicon) and Windows, and the
Web IDE to host yourself.

**`kaitai`** detects the format of a file among the 182 standalone gallery
formats and prints its tree; `--ksy` parses with your own spec instead;
`--scan` finds the files and zlib/gzip streams hidden inside a file.

```console
$ cargo install --path crates/kaitai-cli
$ kaitai -o icon.png
icon.png: png - PNG (Portable Network Graphics) file (image/png.ksy)
png
├── magic @0x0..0x8: 89 50 4e 47 0d 0a 1a 0a (8 bytes)
├── ihdr_len @0x8..0xc: 13 (0xd)
├── ihdr @0x10..0x1d: ihdr_chunk
│   ├── width @0x10..0x14: 22 (0x16)
…
```

**The Web IDE** (`web/`, [online](https://rog3rsm1th.github.io/kaitai-rs/))
runs in the browser, in the spirit of the
[Kaitai Web IDE](https://ide.kaitai.io/): drop a file, its format is
detected and its spec opens in an editor; edit the spec and the file is
parsed again as you type; the structure and the hex view are linked both
ways; a coverage map shows the bytes no field describes, next to an
entropy graph and the files found inside; values can be edited in the tree or the hex view and the
file downloaded. Select bytes to make a field of them, with
completion and documentation in the editor; checksums can be updated, and
two files compared field by field. An optional tab shows the generated Rust.
Nothing is uploaded.

```console
$ rustup target add wasm32-unknown-unknown
$ web/build.sh && python3 -m http.server -d web 8000   # http://localhost:8000
```

**Python**: `pip install ./crates/kaitai-py`, then
`kaitai_rs.parse(open("x.png", "rb").read()).ihdr.width`: the compiled
gallery from Python (an ELF binary with its instances in about 1 ms), and
`kaitai_rs.interpret(spec, data)` for any spec
([details](crates/kaitai-py/README.md)).

**`kaitai-lsp`**: a language server for `.ksy` files (compiler diagnostics
as you type, hover, completion) for Neovim, Helix, VS Code…
([setup](crates/kaitai-lsp/README.md)).

**`ksc-rs`** prints the Rust generated for a spec
(`cargo run -p ksc-rs -- spec.ksy -I import_dir`), or a diagram of it
(`--mermaid`, `--dot`), and
**`kaitai_codegen::interpret`** parses with a spec known only at run time.

## Status

| | |
|---|---|
| [Official format gallery](https://github.com/kaitai-io/kaitai_struct_formats) | **192/192** formats compile, without rustc or clippy warnings; the 185 under permissive licenses are built into the CLI, Web IDE and Python package |
| [Official test suite](https://github.com/kaitai-io/kaitai_struct_tests), compiled | **314/320** specs pass, none fail; the 6 others need back-pointers or dynamic typing (excluded by design) |
| Official test suite, interpreter | **316/320**; the 4 others use custom processors (user code) |
| Real files (17 gallery formats, hundreds of files) | parsed with every instance evaluated; the interpreter gives the same trees; remaining failures come from the formats themselves |
| Tests | `cargo test` in about a minute, ~92% line coverage |

Throughput (`cargo run --release -p kaitai-tests --example bench`): a PNG
with 100k chunks parses at ~450 MB/s, integer reads run at ~9 GB/s.

## Documentation

- [docs/usage.md](docs/usage.md): using kaitai-rs: the generated API,
  errors, options, interpreter, CLIs, Web IDE, supported features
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
```

| Crate | Role |
|---|---|
| `kaitai-codegen` | the compiler (`build.rs` API) and the interpreter |
| `kaitai-macros` | the `ksy!` macro (compiler without `build.rs`) |
| `kaitai-rt` | runtime used by generated code |
| `kaitai-ksy`, `kaitai-expr` | `.ksy` model, expression parser |
| `ksc-rs`, `kaitai-cli` | the `ksc-rs` and `kaitai` binaries |
| `kaitai-formats`, `kaitai-wasm` | the compiled gallery and its registry; the Web IDE's WebAssembly module |
| `kaitai-py` | Python bindings (`import kaitai_rs`) |
| `kaitai-lsp` | language server for `.ksy` files |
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
(`kaitai --licenses` lists them); the `all-formats` feature of
`kaitai-formats` adds the copyleft ones, whose licenses then apply.
