# Using kaitai-rs

kaitai-rs turns [Kaitai Struct](https://kaitai.io/) `.ksy` specs into Rust
parsers. This guide is for people (and assistants) who want to **use** it;
to change kaitai-rs itself, see [contributing.md](contributing.md).

## Pick a tool

| You want to… | Use |
|---|---|
| Parse a format from a Rust program, fast and zero-copy | the library: `kaitai-codegen` in `build.rs` + `kaitai-rt` ([below](#in-a-rust-project)) |
| See the Rust generated for a spec | `ksc-rs spec.ksy` ([CLI](#ksc-rs-the-compiler)) |
| Inspect a file (any gallery format, or your own spec) from a terminal | `kaitai file` / `kaitai --ksy spec.ksy file` ([CLI](#kaitai-the-viewer)) |
| Write or debug a spec interactively | the Web IDE ([`web/`](#the-web-ide)) |
| Parse with a spec only known at run time | the interpreter: `kaitai_codegen::interpret` ([API](#the-interpreter)) |

kaitai-rs **reads** binary data; it does not write or serialize it.

## In a Rust project

kaitai-rs is not on crates.io yet: depend on it by path (or git).

```toml
[dependencies]
kaitai-rt = { path = "../kaitai-rs/crates/kaitai-rt" }

[build-dependencies]
kaitai-codegen = { path = "../kaitai-rs/crates/kaitai-codegen" }
```

```rust
// build.rs
fn main() {
    kaitai_codegen::build::compile("formats/my_format.ksy");
    // every .ksy of a directory (not recursive):
    // kaitai_codegen::build::compile_dir("formats");
    // with options:
    // kaitai_codegen::build::compile_with("formats/zip.ksy", &kaitai_codegen::Options {
    //     import_paths: vec!["vendor/kaitai_struct_formats".into()], // for `/common/...` imports
    //     ..Default::default()
    // });
}
```

```rust
// src/main.rs
mod my_format {
    kaitai_rt::include_ksy!("my_format"); // the file name, without `.ksy`
}

fn main() -> Result<(), kaitai_rt::Error> {
    let data = std::fs::read("input.bin").expect("read");
    let f = my_format::MyFormat::parse(&data)?; // borrows `data`
    println!("{:?}", f.header.version);
    Ok(())
}
```

`build.rs` fails with an explicit message when a spec is invalid or uses
something kaitai-rs does not support; warnings (style, deprecated
encodings…) are printed by cargo. The generated code lands in
`$OUT_DIR/<name>.rs`, and `cargo doc` documents it (the `doc:` keys become
rustdoc). Imports (`meta/imports`) are compiled into the same file.

### Options

`kaitai_codegen::Options`:

- `import_paths`: directories searched for imports, like `ksc -I`
  (relative imports are first looked up next to the importing file);
- `files`: in-memory files (path → contents), looked up before the file
  system;
- `tree`: also generate `_tree()` methods (see [Generic trees](#generic-trees)).

### Runtime features

`kaitai-rt` features, both on by default: `zlib` (`process: zlib`, through
`miniz_oxide`) and `encodings` (any encoding known to `encoding_rs`). Without
them, the generated code still compiles; the operations fail at run time
(`Error::Decompression`, `Error::UnknownEncoding`).

## The generated API

Each type of the spec becomes a struct, with one public field per `seq`
entry, and these functions:

```rust
impl<'a> MyFormat<'a> {
    pub fn parse(data: &'a [u8] /*, params… */) -> kaitai_rt::Result<Self>;
    pub fn read(io: &mut kaitai_rt::Reader<'a> /*, params… */) -> kaitai_rt::Result<Self>;
    // one method per instance, see below
}
```

The lifetime `'a` is the input buffer: byte arrays and UTF-8 strings borrow
it. A type that borrows nothing has no lifetime.

### Names

- Types and enums: `CamelCase` of their id (`ihdr_chunk` → `IhdrChunk`).
  Enums, switch-on types and types whose name is taken are prefixed with the
  enclosing type (`entry`'s enum `kind` → `EntryKind`). Imported types are
  prefixed with the imported file's id when needed (`Vec2`, `Vec2Unit`).
- Fields and methods: the Kaitai id; Rust keywords become raw identifiers
  (`type` → `r#type`).
- Enum members: `CamelCase`; a member named `unknown` becomes `UnknownValue`.

### Types

| `.ksy` | Rust field type |
|---|---|
| `u1` `u2` `u4` `u8`, `s1`…`s8` (`le`/`be`) | `u8` `u16` `u32` `u64`, `i8`…`i64` |
| `f4`, `f8` | `f32`, `f64` |
| `b1` | `bool` |
| `b2`…`b64` | the smallest of `u8` `u16` `u32` `u64` |
| `contents: …` | `&'a [u8]` (checked) |
| bytes (`size`, `size-eos`, `terminator`) | `&'a [u8]` |
| `str`/`strz` in UTF-8 or ASCII | `&'a str` |
| `str`/`strz` in another encoding | `Cow<'a, str>` (borrowed when the text is ASCII) |
| `type: user_type` | `UserType<'a>` (`Box<…>` when the type is recursive) |
| `enum: e` | the enum `E` |
| `type: {switch-on: …}` | an enum with one variant per case (see below) |
| `process: …` on bytes | `Vec<u8>` (the processed bytes) |
| `if: …` | `Option<T>` |
| `repeat: …` | `Vec<T>` (`Option<Vec<T>>` with `if`) |

### Enums

```rust
pub enum Color { Red, Green, Blue, Unknown(i64) } // unlisted values are kept
impl Color {
    pub fn from_i64(v: i64) -> Self;
    pub fn to_i64(self) -> i64;
    pub fn ks_name(self) -> Option<&'static str>; // "red"; None for Unknown
}
```

`Color` also implements `From<Color> for i64` and `kaitai_rt::KaitaiEnum`.

### Switch-on fields

`type: {switch-on: kind, cases: {1: point, 2: u4}}` on field `body` of type
`record` gives:

```rust
pub enum RecordBody<'a> {
    Point(Point),
    U4(u32),
    Raw(&'a [u8]), // no case matched, the field has a size: its bytes
    // or `Unmatched` when there is no size and no `_` case: nothing was read
}
```

### Instances

Each instance is a method computed on demand:

```rust
let n: i64 = header.num_entries_total()?;  // `value:` instances
let table = file.section_table()?;         // `pos:`/`io:` instances re-read the stream
```

- Results are not cached (no `RefCell`): call once and keep the value if it
  is expensive. Instances evaluated while parsing (because a `seq` field
  needs them) are computed once and stored.
- Integers computed by expressions are `i64`; strings and bytes computed
  from the data borrow it, or are owned (`String`, `Vec<u8>`) when they are
  built.
- An instance that needs a value from `_parent` or `_root` that is not
  available when its own struct is parsed takes it as an argument:
  `entry.name(&file.names)?`. Check the signature (or `cargo doc`).

### Parameters, `_parent` and `_root`

- `params:` become arguments of `parse`/`read`, in declaration order, and
  public fields.
- Generated structs have no pointer to their parent: `_parent.x` and
  `_root.x` are evaluated by the caller and passed down when the child is
  parsed. This is invisible when you parse the root type; it only shows in
  instance methods taking context arguments (above).

### Processed fields

`process: zlib | xor(key) | rol(n) | ror(n)`: the field stores the processed
bytes (`Vec<u8>`). For a user type or a switch-on, a method of the same name
parses them: `chunk.text` holds the decompressed bytes, `chunk.text()?` the
parsed struct borrowing them.

Custom processors (`process: my_fx(7, true)`, `process: a.b.fx`) call a
function you write in the module that includes the format:

```rust
mod fmt {
    pub fn my_fx(data: &[u8], key: i64, flag: bool) -> kaitai_rt::Result<Vec<u8>> { /* … */ }
    kaitai_rt::include_ksy!("fmt");
}
```

Arguments: integers are `i64`, booleans `bool`, byte arrays `&[u8]`.

### Streams

A struct that keeps its stream exposes it as `_io()` (a `kaitai_rt::Reader`:
`pos()`, `size()`, `is_eof()`…). `read()` parses from a stream at its
current position; `parse()` is `read()` on a new stream over `data`.

## Errors

Parsing returns `kaitai_rt::Result<T>`; `kaitai_rt::Error` covers the
format's checks and the data's problems:

| Variant | When |
|---|---|
| `UnexpectedEof { pos, requested, available }` | the data ends too early |
| `ContentsMismatch { pos, expected, actual }` | `contents:` (a magic number) does not match |
| `ValidationFailed { field }` | a `valid:` constraint does not hold |
| `TerminatorNotFound`, `InvalidUtf8`, `InvalidUtf16`, `UnknownEncoding` | bytes and strings |
| `MissingField(name)` | an expression used a field absent because of its `if:` |
| `InvalidSize`, `IndexOutOfBounds`, `DivisionByZero`, `InvalidInteger`, `SeekOutOfBounds` | expressions |
| `NoProgress { pos }` | a `repeat: eos` element read nothing (would loop forever) |
| `InfiniteRecursion { type_name }` | the type contains itself unconditionally (a spec bug) |
| `UndecidedEndianness`, `CastFailed`, `Decompression` | computed endianness, `.as<T>`, `process: zlib` |

## Generic trees

With `Options { tree: true, .. }`, every type also gets
`_tree(&self, &mut kaitai_rt::tree::Ctx, None) -> kaitai_rt::tree::Value`:
a generic tree (structs, fields with their kind, lists, enums with names,
byte arrays) for viewers, with the byte range of each field when
`ctx.set_data(data)` was called. `Ctx` sets what to build: `instances`
(evaluate them), `depth`, `max_items`, `max_bytes`, `max_nodes`.
`Value::to_json()` gives JSON: each node is `{"s": [start, end] | null,
"k": kind, …}` (see the doc of `to_json`).

## The interpreter

To parse with a spec known only at run time (no code generation):

```rust
let opts = kaitai_codegen::Options::default(); // imports: import_paths / files
let mut ctx = kaitai_rt::tree::Ctx { instances: true, ..Default::default() };
let out = kaitai_codegen::interpret(&ksy_source, Some(path), &data, &opts, &mut ctx)?; // Err: invalid spec
println!("{}", out.tree.to_json());
if let Some(e) = out.error { eprintln!("stopped at {:?}: {e}", out.error_at); } // the tree is partial
```

It returns the same tree as compiled `_tree` methods. It is slower than
compiled parsers but supports everything they do, plus `_parent` resolved at
run time; it cannot run custom processors. The gallery is available for
imports with `kaitai_formats::gallery_files()` (as `Options::files`, with
`import_paths: vec!["/gallery".into()]`).

## `ksc-rs`, the compiler

```sh
cargo run -p ksc-rs -- spec.ksy [-o out.rs] [-I import_dir]... [--tree]
```

Prints (or writes) the generated Rust; errors and warnings go to stderr.

## `kaitai`, the viewer

```sh
cargo install --path crates/kaitai-cli
kaitai file.png                 # detect the format (extension + signature), print the tree
kaitai -i -o file.png           # with instances and byte ranges
kaitai --ksy my.ksy file.bin    # with your own spec (interpreted)
kaitai -f zip file.jar          # force a gallery format; --list lists them
kaitai --json file.png          # JSON (same format as Value::to_json)
kaitai --check file.png         # only validate
```

Exit codes: 0 ok, 1 not recognized / parse error, 2 usage error.

## The Web IDE

```sh
rustup target add wasm32-unknown-unknown
web/build.sh
python3 -m http.server -d web 8000   # http://localhost:8000 (?sample for a demo file)
```

Drop a file: its format is detected and its spec opens in the editor. Edit
the spec (or press *New*) and the file is parsed again as you type. Select a
field to highlight its bytes, click a byte to find its field. Everything
runs in the browser.

## What is supported

Most of Kaitai Struct: every format of the official gallery compiles, and
314 of the 320 official test specs pass with compiled parsers (316 with the
interpreter). The README's *Status* section lists the features. Not
supported by compiled parsers, by design (no back-pointers, one static type
per value): reading `_parent` as a value, `parent: false`, runtime casts of
an ambiguous `_parent`, arrays of structs of different types. kaitai-rs
never generates a silently wrong parser: anything unsupported is a compile
error.
