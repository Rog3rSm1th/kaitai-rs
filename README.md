# kaitai-rs

A Rust rewrite of [Kaitai Struct](https://kaitai.io/): a `.ksy` -> Rust
compiler that runs straight from `build.rs` (no Java), generating **zero-copy**
parsers (`&'a [u8]`, `&'a str`, no `Rc`/`RefCell`).

## Documentation

- [docs/usage.md](docs/usage.md): using kaitai-rs (setup, the generated API,
  errors, interpreter, CLIs, Web IDE)
- [docs/contributing.md](docs/contributing.md): how it works inside, where
  each feature lives, tests, debugging
- [AGENTS.md](AGENTS.md) and [llms.txt](llms.txt): entry points for AI
  assistants

## Usage

```toml
# Cargo.toml
[dependencies]
kaitai-rt = { path = "…/crates/kaitai-rt" }

[build-dependencies]
kaitai-codegen = { path = "…/crates/kaitai-codegen" }
```

```rust
// build.rs
fn main() {
    kaitai_codegen::build::compile("formats/tcp_segment.ksy");
    // or: kaitai_codegen::build::compile_dir("formats");
    // with absolute imports (`/common/...`):
    // kaitai_codegen::build::compile_with("formats/zip.ksy", &kaitai_codegen::Options {
    //     import_paths: vec!["path/to/kaitai_struct_formats".into()],
    //     ..Default::default()
    // });
}
```

```rust
// src/main.rs
mod tcp {
    kaitai_rt::include_ksy!("tcp_segment");
}

fn main() -> Result<(), kaitai_rt::Error> {
    let data = std::fs::read("packet.bin").unwrap();
    let seg = tcp::TcpSegment::parse(&data)?;
    println!("{} -> {} syn={}", seg.src_port, seg.dst_port, seg.flags.syn);
    Ok(())
}
```

From the command line: `cargo run -p ksc-rs -- format.ksy -o format.rs [-I import_dir]`.

### Viewing any file: the `kaitai` CLI

`kaitai` detects the format of a file among the gallery formats (by extension
and leading `contents` signature; the first one that parses wins) and prints
its tree:

```console
$ cargo install --path crates/kaitai-cli
$ kaitai icon.png
icon.png: png - PNG (Portable Network Graphics) file (image/png.ksy)
png
├── magic: 89 50 4e 47 0d 0a 1a 0a (8 bytes)
├── ihdr_len: 13 (0xd)
├── ihdr: ihdr_chunk
│   ├── width: 22 (0x16)
│   ├── color_type: truecolor_alpha (6)
…
```

Options: `-f <id>` forces a format (`--list` lists the 189 formats that parse
from data alone), `-i` also evaluates instances, `-d <n>` limits the depth,
`-a` shows full arrays and byte arrays, `--json` prints JSON, `--check` only
validates. Instances that need values from `_parent`, or that borrow the result
of another instance, are shown as not evaluated.

`-o` shows the byte range of each field (`magic @0x0..0x8: 89 50 4e 47 …`).

### In the browser: `web/`

`web/` is a Web IDE in the spirit of the [Kaitai Web IDE](https://ide.kaitai.io/),
running entirely in the browser (nothing is uploaded):

- drop a file: its format is detected and parsed by the gallery parsers
  compiled to WebAssembly, and the format's `.ksy` opens in the editor;
- edit the spec (or write a new one): the file is parsed again as you type,
  by the `.ksy` interpreter, with errors located in the spec (YAML line) or
  in the data (a partial tree, and the offset where parsing stopped);
- the structure and the hex view are linked both ways: selecting a field
  highlights its bytes (and colors the fields of a selected struct), clicking
  a byte reveals its field, even inside instances.

```console
$ rustup target add wasm32-unknown-unknown
$ web/build.sh                       # builds web/kaitai_wasm.wasm (7.5 MB, 1.9 MB gzipped)
$ python3 -m http.server -d web 8000 # then open http://localhost:8000
```

The page downloads the gzipped module and inflates it itself
(`DecompressionStream`), so it stays small even on servers that do not
compress. `?sample` opens a generated PNG, `?url=<file>` a file next to the page. The
WebAssembly module (`kaitai-wasm`) has a plain C ABI and embeds the gallery
sources (for the editor and imports); parsing runs in a Web Worker.

### The `.ksy` interpreter

`kaitai_codegen::interpret(src, path, data, &options, &mut ctx)` parses data
with a spec without generating code. It reuses the compiler's resolved model
and evaluates expressions at run time; objects live in an arena and know
their parent, so it also handles what compiled parsers cannot (`_parent`
resolved dynamically, `struct` parameters of different types). It returns
the same tree as compiled `_tree` methods, partial when parsing fails.
**316 of the 320 official test specs pass through it** (the other 4 use
custom processors, which are user code); `KAITAI_INTERP=1` with the
`real_files` example checks that it builds the same trees as the compiled
parsers on real files. The CLI uses it with `kaitai --ksy spec.ksy file`.

The tree comes from `Options::tree`, which generates a hidden
`_tree(&self, ctx, root) -> kaitai_rt::tree::Value` method on every type
(`ksc-rs --tree`), along with the byte range of every `seq` field (substreams
borrow the original buffer, so their addresses give file offsets);
`kaitai-formats` compiles the whole gallery with it, along
with a `FORMATS` registry (id, title, extensions, signature, parse function).

The official format gallery and test suite are git submodules: clone with
`git clone --recurse-submodules`, or run `git submodule update --init`.

## Layout

| Crate | Role |
|---|---|
| `kaitai-rt` | Runtime: zero-copy `Reader`, primitives, bit fields, errors |
| `kaitai-ksy` | serde model of `.ksy` files |
| `kaitai-expr` | Expression language parser |
| `kaitai-codegen` | Type resolution, code generation (`quote` + `prettyplease`) and the `.ksy` interpreter |
| `ksc-rs` | Compiler CLI |
| `kaitai-formats` | Every format of `vendor/kaitai_struct_formats` (submodule), compiled with `_tree` methods, plus a format registry |
| `kaitai-cli` | `kaitai`: detects a file's format and prints its tree |
| `kaitai-wasm` | WebAssembly interface of `kaitai-formats` and of the interpreter, for the Web IDE (`web/`) |
| `kaitai-tests` | End-to-end tests (`formats/*.ksy` compiled by `build.rs`) |
| `kaitai-conformance` | Runs the official test specs of `vendor/kaitai_struct_tests` (submodule) |

`cargo test` runs the compiler, runtime and conformance tests (about a minute
from scratch). `cargo test --workspace` also compiles the whole gallery, the
CLI and the WebAssembly module. `scripts/coverage.sh` measures the line coverage of `cargo
test`, build scripts included (about 92%; needs `rustup component add
llvm-tools`). `cargo run --release -p kaitai-tests --example bench` prints
parsing throughputs.

## Status

Supported:

- `seq`; nested types (Kaitai scoping rules, `a::b` paths)
- integers `u1`…`s8`, floats `f4`/`f8`, `le`/`be` (suffix or `meta/endian`)
- bit fields `b1`…`b64` (`b1` -> `bool`), big- or little-endian
  (`meta/bit-endian`, `b12le`/`b12be`)
- bytes and strings (`str`, `strz`): `size`, `size-eos`, `terminator`,
  `include`, `consume`, `eos-error`, `pad-right`, `contents`
- encodings: UTF-8 / ASCII strings are borrowed `&'a str`; ISO-8859-1,
  windows-1252, windows-1251, CP437 and UTF-16 LE/BE strings are
  `Cow<'a, str>` (borrowed when the text is pure ASCII); any other encoding
  known to `encoding_rs` (Shift_JIS, EUC-JP, GBK...) is decoded through it
  (default `encodings` feature of `kaitai-rt`); an unknown encoding compiles
  with a warning and fails with `Error::UnknownEncoding` when decoded, as with
  the official compiler
- computed endianness (`meta/endian: {switch-on, cases}`), inherited by
  nested types
- `.as<type>` casts (integers, switch-on variants); switch-on values whose
  cases are all numbers are usable as numbers
- computed strings (`.to_s`, `+`, `.reverse`, `.substring`) and literal arrays
  of any shape; `value` instances return owned copies (`String`, `Vec<u8>`, a
  clone) when their result borrows a temporary
- `sizeof<type>`, `bitsizeof<type>` and `field._sizeof`, computed at compile
  time (an error is reported when the size depends on the data)
- `repeat: expr | eos | until` (`_`, `_index`)
- `if`
- `enum` (an `Unknown(i64)` variant catches unlisted values)
- `type: { switch-on, cases }` -> one Rust enum per field (`Raw(&[u8])` or
  `Unmatched` when no case matches and there is no `_`)
- user types with `size` / `size-eos` (substreams)
- `instances`:
  - `value:` -> a method `fn x(&self) -> Result<T>`; when referenced from
    `seq`, the expression is inlined into the parsing code (nothing is stored)
  - `pos:` -> a method that re-reads the stream on demand from a clone of the
    `Reader` (no cache, hence no `RefCell`: call it once and keep the result
    if it is expensive)
- `meta/imports`: imported types are compiled into the same output, prefixed
  with the imported file's id (`Vec2`, `Vec2Unit`...)
- `params` (integers, floats, `bool`, `str`, `bytes`, enums) and
  `type: name(args)`; they become arguments of `read`/`parse` and struct fields
- `_parent.x` / `_root.x` without back-pointers: the caller evaluates the
  value in its own context and passes it down.
  - scalars and streams are **implicit parameters** of `read`/`parse`, stored
    in the struct (sorted by name, after the explicit parameters);
  - structs and arrays read while parsing are passed to `_read` by reference;
  - in instances, structs, arrays and values not parsed yet when the child is
    read become **method arguments**: `entry.name(&file.names)`. Each method
    only takes the values it uses.
  The receiver of a method call knows its `_parent` (the struct it was read
  from); `parent:` overrides it. `_parent` must be unambiguous.
- `io:` on instances (`_root._io`, `_io`, `field._io`), instances without `pos`
- `repeat: eos` stops with `Error::NoProgress` when an element consumes
  nothing, instead of looping forever
- every struct that keeps its stream exposes it as `_io()`
- recursive types (fields closing a containment cycle are boxed); a type that
  contains itself unconditionally (a format bug) fails with
  `Error::InfiniteRecursion` instead of overflowing the stack
- `process: zlib | xor(key) | rol(n) | ror(n)`: the field stores the processed
  bytes as `Vec<u8>` (`Vec<Vec<u8>>` when repeated); for a user type or a
  switch-on, a method of the same name parses them on demand (`chunk.text` is
  the decompressed data, `chunk.text()` the parsed struct borrowing it). zlib
  uses `miniz_oxide` behind the default `zlib` feature of `kaitai-rt`
- custom processors (`process: my_fx(7, true)`, `process: a.b.fx`): the
  generated code calls `my_fx(data: &[u8], 7, true) -> kaitai_rt::Result<Vec<u8>>`
  (`a::b::fx(...)`), which you provide in the module including the format;
  integers are `i64`, booleans `bool`, byte arrays `&[u8]`
- `valid` (`eq`, `min`, `max`, `any-of`, `expr`, `in-enum`), checked right
  after the field is read, on each element of repeated fields
- expressions: arithmetic, bitwise, comparisons, `and`/`or`/`not`, ternary,
  `a.b`, `a[i]`, `.size`, `.length`, `.first`, `.last`, `.to_i`, `.to_s`,
  `enum::value`, `_io.pos`/`.size`/`.eof`, literal byte arrays

Unsupported features produce an **explicit compile error**, never a silently
wrong parser.

### Official conformance suite

The 320 test specs of
[kaitai_struct_tests](https://github.com/kaitai-io/kaitai_struct_tests)
(`spec/ks/*.kst`) run as part of `cargo test`: **314 pass, none fail**. Each
assert is compiled by kaitai-rs itself (as two `value` instances injected into
the tested format) and compared with the parsed data. The 6 remaining specs
rely on behaviour kaitai-rs avoids by design and are listed, with the reason,
in `crates/kaitai-conformance/build.rs`: reading `_parent` as a value,
`parent: false`, runtime casts of an ambiguous `_parent`, arrays of structs of
different types, and partially parsed objects in `ks-debug` mode.

Other things the suite checks: instance caching (a `pos:` instance evaluated
while parsing keeps that value), custom processors, opaque types
(`ks-opaque-types`: `<name>.ksy` files found like imports), f-strings,
`io`/`struct`/array parameters, and the exact semantics of terminators,
padding, integer division and validation errors.

### Real files

`cargo run --release -p kaitai-formats --example real_files` parses files found
on the machine with 17 gallery formats (png, gif, jpeg, bmp, ico, wav, ogg,
ttf, icc_4, gettext_mo, gzip, zip, java_class, sqlite3, elf, id3v2, webp) and
then reads **every instance** of each object, recursively (the gallery is
built as a `tree` with instances). On a typical Linux desktop, png, jpeg, bmp,
ico, ogg, gzip, java_class, elf, id3v2 and webp read all their files
completely. Every remaining failure was checked against the file and the
format: they come from the formats themselves, not from kaitai-rs
(`zip.ksy` does not support data descriptors, `ttf.ksy` lacks cmap format 12
and reads name strings in both encodings, `icc_4.ksy` only accepts version 4
profiles, `sqlite3.ksy` has a commented-out `if`, truncated or non-conforming
test files...).

### Official gallery coverage

**All 192 formats** of
[kaitai_struct_formats](https://github.com/kaitai-io/kaitai_struct_formats)
(vendored as a submodule) compile, and the generated code builds without any
rustc or clippy warning: `cargo build -p kaitai-formats` checks it (part of
`cargo test --workspace`). `png`, `gif`, `tcp_segment` and `udp_datagram` are also
tested on real data.

## Roadmap

1. Benchmarks against the official Rust runtime
2. Optional caching for lazily parsed `pos:` instances that are only read
   after parsing (without `RefCell` in the default API)
