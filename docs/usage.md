# Using kaitai-rs

kaitai-rs turns [Kaitai Struct](https://kaitai.io/) `.ksy` specs into Rust
parsers. This guide is for people (and assistants) who want to **use** it;
to change kaitai-rs itself, see [contributing.md](contributing.md).

## Pick a tool

| You want to… | Use |
|---|---|
| Parse a format from a Rust program, fast and zero-copy | the library: `kaitai-codegen` in `build.rs` + `kaitai-rt` ([below](#in-a-rust-project)) |
| See the Rust generated for a spec | `ksc-rs spec.ksy` ([CLI](#ksc-rs-the-compiler)) |
| Know what files are, like `file` | `kaitai file...` ([CLI](#kaitai-what-files-are)) |
| Inspect a file (any gallery format, or your own spec) from a terminal | `kaitai tree file` / `kaitai tree -k spec.ksy file` ([CLI](#kaitai-what-files-are)) |
| Find files hidden inside a file (firmware, documents…) | `kaitai scan file`, or the Web IDE ([scanning](#scanning-for-embedded-files)) |
| Write or debug a spec interactively | the Web IDE ([`web/`](#the-web-ide)) |
| Parse with a spec only known at run time | the interpreter: `kaitai_codegen::interpret` ([API](#the-interpreter)) |
| Get errors, hover and completion while writing a spec in your editor | `kaitai-lsp` ([setup](../crates/kaitai-lsp/README.md)) |
| Parse from Python | `pip install ./crates/kaitai-py`, then `kaitai_rs.parse(data)` ([bindings](../crates/kaitai-py/README.md)) |

kaitai-rs reads binary data, and can write it back (see [Writing](#writing)).

## In a Rust project

```toml
[dependencies]
kaitai-rt = "0.1"

[build-dependencies]
kaitai-codegen = "0.1"
```

Rust 1.77 or newer. The `kaitai` viewer and the compiled gallery are not on
crates.io (the gallery is a submodule): see the
[releases](https://github.com/Rog3rSm1th/kaitai-rs/releases).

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

### Without `build.rs`: the `ksy!` macro

```toml
[dependencies]
kaitai-rt = { path = "../kaitai-rs/crates/kaitai-rt" }
kaitai-rs-macros = { path = "../kaitai-rs/crates/kaitai-rs-macros" }
```

```rust
mod png {
    kaitai_rs_macros::ksy!("formats/png.ksy"); // relative to Cargo.toml
}
// options: ksy!("x.ksy", import_paths = ["vendor/formats"], tree = true, cache = true)
```

The spec and its imports are tracked (editing them recompiles the crate);
errors point at the path in your code. Compiler warnings are not shown by
the macro: run `ksc-rs` on the spec to see them. `build.rs` is still the
better choice for many specs (it compiles them once, not on every change of
the crate).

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
- `tree`: also generate `_tree()` methods (see [Generic trees](#generic-trees));
- `cache`: cache stream instances (see [Instances](#instances));
- `write`: generate serialization (see [Writing](#writing));
- `serde`: derive `serde::Serialize` (see [Exporting](#exporting-with-serde));
- `lazy`: lazy arrays (see [Large files](#large-files)).

### Runtime features

`kaitai-rt` features, all on by default: `std`, `zlib` (`process: zlib`,
through `miniz_oxide`) and `encodings` (any encoding known to `encoding_rs`).
Without `zlib` or `encodings`, the generated code still compiles; the
operations fail at run time (`Error::Decompression`, `Error::UnknownEncoding`).

**`no_std`**: generated parsers only need `alloc`. Use
`kaitai-rt = { …, default-features = false, features = ["zlib", "encodings"] }`
(without `std`, `kaitai_rt::Error` does not implement `std::error::Error`).
`crates/kaitai-no-std` checks it on a bare-metal ARM target.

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

- By default results are not cached (no `RefCell`): call once and keep the
  value if it is expensive. Instances evaluated while parsing (because a
  `seq` field needs them) are computed once and stored.
- Stream values (`value: _io.pos`, `_io.size`…) are, as in Kaitai, those
  of the first evaluation: when parsing evaluates one, even through another
  instance (the `size: 0, if: ofs < 0` idiom saves the start of a struct),
  that value is stored; otherwise the stream is where the struct ends.
- With `Options { cache: true, .. }` (`ksc-rs --cache`), instances read from
  the stream (`pos:`, `io:`) whose value does not borrow the input are read
  on the first call and then returned as `&T` (a `OnceCell` in the struct,
  not part of equality). Values borrowing the input are not cached: a cell
  would make the struct invariant in `'a`.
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

### Large files

Parsers take a `&[u8]` and copy nothing, so a memory-mapped file works as
is: only the pages actually read are loaded. With the `memmap2` crate:

```rust
let file = std::fs::File::open("disk.img")?;
// Safety: the file must not be modified while it is mapped.
let map = unsafe { memmap2::Mmap::map(&file)? };
let image = vdi::Vdi::parse(&map)?; // borrows the mapping
```

`seq` fields are read eagerly when a type is parsed; `pos:` instances are
read only when called, which is how formats with large bodies (archives,
disk images) usually point at them.

With `Options { lazy: true, .. }` (`ksc-rs --lazy`, `ksy!(…, lazy = true)`),
arrays of fixed-size records are not parsed with their type: the field is a
`kaitai_rt::LazyArray<'a, T>`, a view on the bytes, and `get(i)` parses
record `i` from its own offset (`len()`, `iter()`, `to_vec()` too). Parsing
a 65535-record table takes 0.1 µs instead of 250 µs; reading every record
through it is slower than parsing them at once (610 µs): use it when few
elements are read. An array is lazy when
it is a `repeat-expr` of a user type of static size, that type can be read
on its own (no parameters, `_parent`, `_root`, `_io` or `pos`/`io`
instances, no borrowed bytes or strings), and no expression of the spec
reads the array; otherwise it stays a `Vec`. With `serde`, enable the
`serde` feature of `kaitai-rt`.

### Streams

A struct that keeps its stream exposes it as `_io()` (a `kaitai_rt::Reader`:
`pos()`, `size()`, `is_eof()`…). `read()` parses from a stream at its
current position; `parse()` is `read()` on a new stream over `data`.

## Exporting with serde

With `Options { serde: true, .. }` (`ksc-rs --serde`, `ksy!(…, serde = true)`)
generated types implement `serde::Serialize` (add `serde` with its `derive`
feature to your dependencies):

```rust
let img = png::Png::parse(&data)?;
println!("{}", serde_json::to_string_pretty(&img)?);
// {"magic":[137,80,…],"ihdr":{"width":640,"height":480,"color_type":"truecolor_alpha",…},…}
```

Fields are serialized by name, enums as their Kaitai name (their number
when unknown), switch-ons as their value, byte arrays as arrays of numbers.
Internal fields (`_io`, byte ranges, caches, context values) are skipped;
instances, being methods, are not included. `kaitai-formats` has a `serde`
feature for the gallery types.

## Writing

With `Options { write: true, .. }` (`ksc-rs --write`, `ksy!(…, write = true)`),
every struct also gets:

```rust
pub fn _write(&self, io: &mut kaitai_rt::Writer) -> kaitai_rt::Result<()>;
pub fn _to_bytes(&self) -> kaitai_rt::Result<Vec<u8>>;
pub fn _to_bytes_from(&self, original: &[u8]) -> kaitai_rt::Result<Vec<u8>>;
```

Parse, change fields, write back:

```rust
let mut img = png::Png::parse(&data)?;
img.ihdr.width = 640;
std::fs::write("out.png", img._to_bytes_from(&data)?)?;
```

- Fields are written in order, as `_read` reads them: bit fields, strings
  in their encoding, terminators and padding, enums, switch-ons, sized
  substreams, `process: zlib | xor | rol | ror` (applied in reverse).
- Sizes are computed from the struct (`size: len` uses `len`): keeping them
  consistent is up to you, as in Kaitai. A value that does not fit is an
  error (`Error::WriteMismatch`), never a wrong file.
- **Bytes no field describes are not in the object** (alignment, the end of a sized substream its type does not read, data after
  the last field). `_to_bytes()` fails with `Error::WriteIncomplete` rather
  than lose them; `_to_bytes_from(&original)` takes them from the data the
  object was parsed from. It fails if fields moved (a size changed, an
  element added, swapped or cloned) and such bytes exist: their place is no
  longer known.
- Unread bits of a byte, and what follows a terminator in a fixed size, are
  never read: `_to_bytes_from` keeps them when nothing moved, otherwise they
  are zeros and padding.
- Objects built in code have no original. To accept zeros in gaps, write
  them yourself: `obj._write(&mut w)?; w.finish()`.
- Instances read at `pos:` are written back there, as they were read: in the
  type's own stream (the writer moves like the reader), or in another one
  (`io: _root._io`, `_parent._io`, `field._io`): their bytes are placed once
  that stream is written. They are read from the original data, so they
  never overwrite the bytes of fields, which may be edited. Instances that
  read nothing (types decoding their parameters) have nothing to write.
  Streams inside an instance's value can be targets of other instances
  (RIFF: chunks inside a list read by an instance).
- Values from `_root` needed by instances are read from the root object,
  which `_write` passes down. An instance reading another object's stream
  through `_parent` values is skipped when that object's type reads its
  whole stream (a string table): its bytes are written with that object.
- A size computed from the stream (`_io.size - _io.pos`) is given by the
  value; a position saved while parsing (`value: _io.pos`, see
  [stream values](#instances)) is the one stored in the object.
- Not supported (the type's `_write` returns `Error::WriteUnsupported`, and
  the compiler warns): custom processors, other values from `_parent` only
  known while parsing.

On the official test suite, 265 of the 280 parsable specs can be written
with `_to_bytes_from`: 264 give back identical bytes (the other one
normalizes padding). On real files, PNG, GIF, JPEG, BMP, ICO, WAV, OGG, TrueType, ICC, gettext, gzip, ZIP, Java
class, ELF, ID3v2 and WebP are rewritten byte for byte, or refused.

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
| `WriteMismatch { field, expected, actual }`, `WriteUnsupported(why)` | writing (see above) |

## Generic trees

With `Options { tree: true, .. }`, every type also gets
`_tree(&self, &mut kaitai_rt::tree::Ctx, None) -> kaitai_rt::tree::Value`:
a generic tree (structs, fields with their kind, lists, enums with names,
byte arrays) for viewers, with the byte range of each field when
`ctx.set_data(data)` was called. `Ctx` sets what to build: `instances`
(evaluate them), `depth`, `max_items`, `max_bytes`, `max_nodes`.
`Value::to_json()` gives JSON: each node is `{"s": [start, end] | null,
"k": kind, …}` (see the doc of `to_json`).

### Editing trees

`kaitai_rt::edit` changes data as its tree reads it (`kaitai set` uses it):
`encode(ty, text, len)` gives the bytes of a value for a field of type
`Field::ty` (`u4be`, `f8le`, `str:UTF-8`); `lengths(tree)` finds the
integer fields that measure later bytes (the field after them of that
size, or the rest of their struct); `resize(data, tree, at, remove,
insert)` replaces bytes and updates those lengths. It guesses from the
values: parse the result again and compare (`kaitai compare`) to be sure.

## The interpreter

To parse with a spec known only at run time (no code generation):

```rust
let opts = kaitai_codegen::Options::default(); // imports: import_paths / files
let mut ctx = kaitai_rt::tree::Ctx { instances: true, ..Default::default() };
let out = kaitai_codegen::interpret(&ksy_source, Some(path), &data, &opts, &mut ctx)?; // Err: invalid spec
println!("{}", out.tree.to_json());
if let Some(e) = out.error { eprintln!("stopped at {:?}: {e}", out.error_at); } // the tree is partial
if let Some((ty, id)) = out.error_field { eprintln!("in {ty}.{id}"); } // the innermost field that failed
```

`kaitai_codegen::interpret_eval(…, type_name, expr)` also evaluates an
expression in every struct of a type (of the spec or its imports): it is
added to that type as an instance `value: expr` named `kaitai_codegen::EVAL`,
found in the tree with the other instances (`ctx.instances`).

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

`--mermaid` and `--dot` print a diagram of the spec instead: each type with
its fields (`u4be`, `bytes[len]`, `entry × num_entries`, `u4 if version >= 2`…)
and instances, composition arrows to the types it contains (with `0..1` and
`0..*` multiplicities), dashed arrows to switch-on cases and to types read by
instances. Mermaid renders in GitHub/GitLab Markdown; DOT with
`dot -Tsvg`. From Rust: `kaitai_codegen::diagram(src, path, &options, DiagramFormat::Mermaid)`.

## `kaitai`, what files are

```sh
cargo install --path crates/kaitai-cli
kaitai *                        # what each file is (see below)
kaitai tree file.png            # its structure (format detected), field by field
kaitai tree -i -o file.png      # with instances and byte ranges
kaitai tree -a file.png         # every element, full byte arrays, null fields
kaitai tree -k my.ksy file.bin  # with your own spec (interpreted)
kaitai tree -f zip file.jar     # with a gallery format (`kaitai formats` lists them)
kaitai tree --json file.png     # JSON (same format as Value::to_json)
kaitai hex file.png             # its bytes, colored and named by field (see below)
kaitai hex -s 0x100 -l 64 f.png # ... from 0x100, 64 bytes
kaitai get file.png ihdr.width  # one value (see below)
kaitai set f.png ihdr.width=640 --out new.png  # change values, checked (see below)
kaitai compare a.png b.png      # two files, field by field (see below)
kaitai audit photos/            # bytes no field reads: hidden data (see below)
kaitai query photos/ -w 'png: ihdr.width > 4000'  # files by their values (see below)
kaitai redact photo.jpg --out clean.jpg  # metadata removed (see below)
kaitai doc my.ksy > my.md       # a spec documented in Markdown (see below)
kaitai peek -s 0x27 -l 8 f.bin  # bytes read every way (see below)
kaitai find file.wav 8000       # where a value is stored, and the field there
kaitai tree -f zip --at 0x104 f # a part of a file (a zip inside it), offsets of the file
kaitai hints f.bin              # leads in raw bytes (see below)
kaitai diff a.bin b.bin c.bin   # samples of a format, byte by byte (see below)
kaitai study a.bin b.bin c.bin  # unknown files: what they are, share, and hold, at once
kaitai check my.ksy             # a spec's errors and warnings, by line
kaitai guide                    # how to study a file with these commands
kaitai --help                   # the main commands, with examples
kaitai tree --help              # one command: what it does, its options
kaitai agent                    # everything, for AI agents (see below)
kaitai scan firmware.bin        # what is inside (see below)
kaitai scan -x out/ fw.bin      # ... and extract it to out/
kaitai licenses                 # the licenses of the built-in formats
```

`kaitai <file>...` says what each file is, in one line, like `file`:

```console
$ kaitai *
animated.gif  GIF image · 24×16 · 2 frames · version 89a · 500 bytes
archive.jar   ZIP archive · 2 files · 987 bytes
library.so    ELF · 64-bit shared object · x86-64 · 3.4 KiB
nmap.exe      Windows PE · x86 · 32-bit · console · 16 sections · 253 KiB
notes.txt     ASCII text · 2 lines · 8 bytes
polyglot.png  PNG image · 24×16 · RGB, 8-bit · 1.2 KiB
              contains zip at 0x104 → kaitai scan
data.tar.xz   xz compressed data (by signature) · 2.5 MiB
module.pyc    Python bytecode (by extension) · version 3571 (unknown) · 11 KiB
broken.png    data · 20 bytes
              not a valid png: unexpected end of stream at position 20: 4 byte(s) requested, 0 available
```

- the format: the first gallery format whose signature and extension match
  that parses (then signature only, then extension only: marked `by
  extension`, a weaker hint; text files stay text unless a signature says
  otherwise); else a few formats known by their signature only (xz, bzip2,
  zstd, 7z, tar, PDF, WebAssembly, FLAC...); else text or data;
- key facts for the common formats (dimensions, architecture, sample rate,
  number of entries...), read from the parsed tree; a value the spec does not
  know is shown as `(unknown)`, often a newer version of the format;
- what is inside (as `kaitai scan`, in the first 32 MiB);
- a format whose signature matches but that does not parse: why;
- checksums and sizes of the format that are wrong, with the right bytes
  (`wrong CRC of tEXt at 0x3f (should be 72 6d 28 ad)`; PNG, ZIP, gzip, Ogg,
  TrueType, BMP, RIFF, EDID);
- for other data, a trailing CRC-32 or Adler-32 of what comes before it
  (`ends with the CRC-32 (le) of 0x0..0x193`), also told by `kaitai hex`.

`--json` prints `[{"file", "size", "id", "label", "facts", "signature_only",
"by_extension", "errors", "inside"}]`; `-f` and `-k` check files against a
format or a spec; with `-k`, each line tells how much of the file the spec
describes (`spk.ksy · 100% described · 407 bytes`), or where it stops.

`kaitai hex` shows the bytes of a file, each field in its color with its
name where it starts (`ihdr.width .height`: same parent), the bytes no field
describes dim, and how much of the file the spec describes:

```console
$ kaitai hex icon.ico
icon.ico: ico - Microsoft Windows icon file (image/ico.ksy)
00000000  00 00 01 00 01 00 10 10  00 00 00 00 18 00 48 03  ..............H.  magic num_images images[0].width .height .num_colors .reserved +3
00000010  00 00 16 00 00 00 28 00  00 00 10 00 00 00 20 00  ......(....... .  images[0].ofs_img .img
00000020  00 00 01 00 18 00 00 00  00 00 00 03 00 00 c4 0e  ................  … images[0].img
          … 784 more bytes of images[0].img
00000340  00 00 00 00 00 00 00 00  00 00 00 00 00 00 00 00  ................  … images[0].img
00000350  00 00 00 00 00 00 00 00  00 00 00 00 00 00        ..............    … images[0].img
862 of 862 bytes described by the spec (100%)
$ kaitai hex tone.mp3 | tail -2
49 of 691 bytes described by the spec (7.1%)
not described: 0x31..0x2b3 (642 bytes)
```

Instances count (what they read elsewhere in the file too), and the bytes of
a struct its fields leave out are the struct's; a long
field shows its first and last lines (`-a`: all). `--json` prints `{"size",
"described", "fields": [{"start", "end", "path"}], "gaps": [[start, end]]}`.

Exit codes: 0 ok, 1 a file cannot be read, not recognized (`tree`) or parse
error, 2 usage error. A file named like a command is given as a path:
`kaitai ./tree`.

### For agents (and scripts)

The commands work for people and programs alike; an agent can study a file
with them alone (`kaitai agent` prints the full reference: every command and
option, what to run when, output formats, JSON shapes and exit codes;
`kaitai guide` prints the method, `kaitai guide ksy` the
guide to writing specs, [Writing a .ksy spec](writing-ksy.md);
[`skills/kaitai`](../skills/kaitai/SKILL.md) is the same as a skill to
install, e.g. in `~/.claude/skills/`):

```console
$ kaitai tree --flat rgb.png | head -4
# rgb.png: png - PNG (Portable Network Graphics) file (image/png.ksy)
magic = 89 50 4e 47 0d 0a 1a 0a (8 bytes)  [bytes @0x0+8]
ihdr_len = 13 (0xd)  [u4be @0x8+4]
ihdr_type = 49 48 44 52 "IHDR" (4 bytes)  [bytes @0xc+4]
$ kaitai get rgb.png ihdr.width
24
$ kaitai get rgb.png ihdr.colour
kaitai: rgb.png: no field `colour`; fields: width, height, bit_depth, color_type, compression_method, filter_method, interlace_method (in `ihdr`)
$ kaitai check my.ksy
my.ksy:6:3: error: t: seq[1] `len`: `u4` has no endianness and `meta/endian` is missing
$ kaitai tree --flat -k off.ksy rgb.png
kaitai: rgb.png: parsing stopped (at offset 0x2a, after `chunks[1].type`): unexpected end of stream at position 42: 5749 byte(s) requested, 218 available
```

- `tree --flat`: one line per value, `path = value  [type @offset+size]`,
  paths as `kaitai get` takes them; null fields left out (`--all`), long lists
  cut (`items[32..] … 120 more (--all)`).
- `get FILE PATH`: a value as is (`24`, `truecolor`, hex for bytes, a string
  unquoted), a struct or list as flat lines; `--raw` writes the bytes it was
  read from, `--inflate` them inflated (zlib, gzip or raw deflate: the data
  of a zip entry), `--json` its node with its span. Values that need the
  parent of a struct (ELF section names) are evaluated by the interpreter
  when compiled code cannot. Paths: `a.b`, `list[2]` or
  `list.2` (no brackets for the shell), `list[field=value]` (first match;
  `prefix*`; case does not matter; dots inside brackets are fine:
  `sections[name=.text]`). A wrong path says which fields exist there.
- `find FILE VALUE`: where a value one knows is stored, every way it could
  be: an integer as u16, u32, u64 (both byte orders; s for negatives), a
  number with a point as f32 (when exact) and f64, a word as ASCII/UTF-8 and
  UTF-16, `--bytes` hex bytes. Readings that overlap (the zeros of a small
  number) make one line; where the file's format is known (or `-f`, `-k`),
  the field there: `0x18: u2le at 0x18, u4le at 0x18  →
  subchunks[0].chunk_data.n_samples_per_sec`.
- `--at OFFSET` (tree, hex, get): the file from there, for a format (`-f`) or
  a spec (`-k`) that describes a part of it; offsets stay those of the file.
- `check SPEC`: `file:line:col: error|warning: ...`, then `file: ok`; exit 1 on
  errors. Imports resolve next to the spec, then in the gallery.
- With `-k`, where parsing stops: the offset, and the field it is in or after.
- `hex` works without a spec (raw bytes), and shows bytes no field describes
  unless there are more than 4 KiB of them in a row.
- `hints FILE`: leads in a file no spec describes, each with its offset:
  strings with their length before them (u1, u2, u4; both readings when they
  overlap), NUL-terminated and UTF-16 strings, text xored with one byte
  (when the key is also a byte of the header), numbers pointing exactly at
  another lead or at a file or stream found inside (a footer at its index,
  a record at its data, a header at a zlib stream), tables of records (three
  or more such numbers at one stride, with the header field pointing at the
  table), numbers equal
  to the file size (or up to 16 less) in its first 4 KiB or last 64 bytes,
  runs of one byte (padding), and parts of high entropy (compressed or
  encrypted). Text found
  inside high-entropy parts is left out, and so are dates (a third of random
  numbers read as one): only leads random data rarely gives.
- `study FILE...`: where to start with unknown files, in one command: the
  line of `kaitai FILE` for each, what the samples share (as `diff`, without
  the bytes), and the leads of `hints` in each.
- `diff A B C...` (first 256 bytes; `-s`, `-l`): the files line by line, the
  bytes that differ marked, then the ranges that are the same in all (magic,
  version) and the numbers that follow the size of each file (`u4le at 0x4 =
  file size - 8 in all: a size field`).
- `peek FILE -s OFFSET -l LEN` (16 bytes by default) reads some bytes every
  common way, for a format no spec describes yet: u1 to u8 (and signed) and
  f4/f8 in both byte orders, the values that fit in the file marked as
  possible offsets or lengths, plausible Unix dates (1990-2040), ASCII,
  UTF-8 and UTF-16 text, and the one-byte xor keys that give words:

```console
$ kaitai peek -s 4 -l 27 notes.bin
27 bytes at 0x4: 2f 34 7a 2a 3f 2e 33 2e 7a 29 3f 39 28 3f 2e 7a 38 33 3f 34 7a 39 3b 39 32 99 f3
numbers (from the first byte):
  …
text:
  ASCII     "/4z*?.3.z)?9(?.z83?4z9;92\x99ó"
xor with one byte (keys giving text: printable, with spaces):
  0x5a  "un petit secret bien caché"  (its most frequent byte as a space)
  …
```

Text is told from other bytes without knowing its language: printable
(ASCII or UTF-8), with spaces between words, and in `hints` half letters of
any script, words without capitals inside, no repetition every few bytes
(tables), and letters repeating as in a language. A single word is not told
from other printable bytes: the key that makes the most frequent byte a
space is marked, as it is the right one for most text.

### Changing, comparing, auditing, querying, redacting

`kaitai set` changes values and writes a new file (`--out`, which may be
the file itself; `-` is stdout). Numbers, enums (by number) and texts are
encoded as their field is (`u4be`, `str:UTF-8`). A text of another length
moves what follows it, and the integer fields measuring it follow (a PNG
chunk's `len`, a `len_name` before a `name`: found from the values, see
[Editing trees](#editing-trees)); a text of fixed size keeps its padding.
The checksums and sizes the format requires (CRCs of PNG, ZIP, gzip, Ogg,
BMP and RIFF sizes...) are updated (`--no-fix` leaves them). The new file is parsed again and written only if every value set
reads back and nothing else changed: setting a size, a count or an offset
would move what it measures, and is refused with the field that would
change. The structure is checked, not the meaning of values.

```console
$ kaitai set rgb.png ihdr.width=7 ihdr.height=9 --out small.png
set ihdr.width: 2520 → 7  [@0x10+4]
set ihdr.height: 1184 → 9  [@0x14+4]
updated CRC of IHDR at 0x1d
wrote small.png
$ kaitai set photo.png 'chunks[0].body.text=Alice Martin' --out new.png
set chunks[0].body.text: Alice → Alice Martin  [@0x30+12]
updated chunks[0].len: 12 → 19 (the length of the text)
updated CRC of tEXt at 0x3c
wrote new.png
$ kaitai set rgb.png chunks.0.len=5 --out x.png
kaitai: rgb.png: the new file does not parse: not recognized (png: validation failed for `type_raw`); nothing written
```

`kaitai compare a b` parses both files with one format (that of `a`, or
`-f`/`-k`) and lists what differs, by path: `~ path: old → new`, `+ path`
(only in `b`), `- path` (only in `a`). List elements are aligned (those
equal in both, then those of the same type and key, such as a chunk's
type): a chunk inserted is one line, `+ chunks[1]: (chunk tEXt)`, not a
change of every chunk after it. Paths are those of `b` (of `a` for what was
removed); `-i` adds instances. For field by field diffs of binaries in git, make
`kaitai tree --flat` a textconv:

```sh
git config diff.kaitai.textconv 'kaitai tree --flat -i'
echo '*.png diff=kaitai' >> .gitattributes   # and other formats
```

`kaitai audit` lists, for each file (directories are walked), the bytes no
field reads, where they are and what they hold: `zeros` and a repeated byte
are padding; text, files found inside (as `scan` finds them) and high
entropy (compressed or encrypted) are told. Each file gets a verdict:
`clean`, `unread bytes`, `hidden data` (anything after the end of the
format, a file inside, or 64 bytes and more that are not padding) or `not
parsed`.

```console
$ kaitai audit rgb.png hidden.png
rgb.png  png · 100% read by fields · clean
hidden.png  png · 99.7% read by fields · hidden data
  0x461f..0x464e  47 bytes  after the end of png: text "PK..hidden-secret-data-here-and-a-lot-mo…"
2 files: 1 clean, 1 hidden data
```

`kaitai query` lists the files (directories are walked) whose values meet
a condition, a Kaitai Struct expression evaluated on each file's tree,
instances included. `png:` before it (or `-f png`) keeps to the files of
that format, without parsing the others. On a list, a field gives that
field of every element and a comparison holds if one of them matches; an
enum equals its name and its number; `_io.size` is the file's size.
`--show` prints values of each file. The count goes to stderr, so that
stdout is only the files; a field that does not exist is told there, with
those that do.

```console
$ kaitai query photos -w 'png: ihdr.width > 1000' --show 'ihdr.width, ihdr.height'
photos/a.png  png  ihdr.width=2520  ihdr.height=1184
kaitai: 1 of 11 png files match (21 files read)
$ kaitai query photos -w 'chunks.type == "tEXt"'
photos/t.png  png
kaitai: 1 of 11 files match (21 files read)
```

`kaitai redact` removes the metadata of an image, whole blocks at a time:
PNG text chunks, `eXIf` and `tIME`; JPEG APP1 (EXIF, with GPS and camera,
and XMP), APP13 (IPTC) and comments; GIF comments; WebP EXIF and XMP. Sizes
and checksums follow (a WebP's RIFF size). The new file is parsed again and
compared with the old one (as `kaitai compare` does): it is written only
if the blocks removed are the only difference. `-n` says what would be
removed. Which blocks hold metadata is a table of conditions on blocks
(`src/redact.rs`), evaluated as `kaitai query` does.

```console
$ kaitai redact photo.jpg --out clean.jpg
removed segments[2]: EXIF or XMP (camera, GPS, dates) (segment app1)  [@0x14+36]
removed segments[3]: comment (segment com)  [@0x38+20]
wrote clean.jpg
```

All five take `--json` (shapes in `kaitai agent`) and exit with 0 whatever
the answer (files that differ, hidden data, no file matching); `set` and
`redact` exit with 1, writing nothing, when the new file would not read as
it should.

### Documenting a spec

`kaitai doc spec.ksy` (or a format id: `kaitai doc tcp_segment`) prints
Markdown documentation of a spec: for each type, its fields drawn as in
RFCs, 32 bits a line, then a table of its fields (offset, size, type, and
notes: magic bytes, enum, repeat, condition, the first paragraph of its
doc), its instances and its enums. A field of variable size is a `/ ... /`
line; offsets after it are not known (`…`). Names too long for a narrow
cell get a letter, told under the diagram.

```
 0                   1                   2                   3
 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|           src_port            |           dst_port            |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                            seq_num                            |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
…
/                       body (to the end)                       /
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
```

### Scanning for embedded files

`kaitai scan` (and `kaitai_formats::scan`, the Web IDE) looks for files
inside a file, like binwalk:

```console
$ kaitai scan document.odt
offset       bytes  what
0x14df        3761  png - PNG (Portable Network Graphics) file
```

- gallery formats, at each offset where their signature is (signatures of
  at least 4 bytes, 3 of them non-zero, plus ZIP, JPEG, GIF, OGG and ID3
  headers), kept only when they **parse**, their instances included near
  the root (a header pointing at nothing is not a file), and when they are
  plausible, for formats that parse from almost anything (EDID, GIF,
  SQLite, Quake PAK: checksums, structure); the length is up
  to the farthest bytes their parser reads;
- zlib and gzip streams, kept when they **inflate** and their checksum is
  right, with their inflated size; zlib streams of PNG data are left out, as are occurrences of a
  format inside a larger one of the same format (zip entries).

`-x <dir>` writes each one to `<dir>/<offset>.<extension>`, and the
content of zlib and gzip streams to `<dir>/<offset>.inflated`, telling each
path; `--json` prints
`{"found": [{"offset", "len", "id", "inflated"}], "stopped_at"}`. A 300 MB
binary takes about 6 seconds. On data made to take forever the scan gives
up, and says where (`stopped_at`). Formats the gallery spec cannot parse from their start are not
found (zips whose entries use data descriptors, for instance).

## The Web IDE

```sh
rustup target add wasm32-unknown-unknown
web/build.sh
python3 -m http.server -d web 8000   # http://localhost:8000
```

The page opens on a sample (a PNG with a GIF hidden after its end), unless
the address has a file (`?url=<file>`) or a shared spec (`#ksy=…`), or a spec
was typed here last time.

Drop a file: its format is detected and its spec opens in the editor. Edit
the spec (or press *New*) and the file is parsed again as you type. A spec
written or edited here is kept for the next files opened (pick a format in
the list, or *Reset*, to have it detected again), and by the browser: the
page opens on it next time, instead of the sample (*Reset* forgets it). The
file is not kept. Select a
field to highlight its bytes, click a byte to find its field. Everything
runs in the browser.

The tree and the spec are linked too: the field selected (in the tree or the
hex view) has its declaration marked in the spec, and a click on a
declaration in the spec (a field of `seq`, an instance, a parameter, a type)
selects it in the tree: in the struct around the selection when it has that
type, else in the first struct of that type. Structs are known by the name
of their type, so the types of imported specs are not found in the spec.

When the spec stops parsing early, the declaration of the field that failed
(the innermost one) is marked in the spec, and the status under it and the
banner over the tree say which (`Parsing stopped in chunk.body at 0x1c: …`);
a click on either brings the declaration into view (the banner also selects
the bytes where it stopped). Fields of imported specs are named, not marked.

The console under the tree evaluates an expression (`len * 2`,
`_parent.header.size`, `_io.size`, `_root.chunks.size`…) in the struct of the
selection (the selected struct, or the one holding the selected field), as
an instance of its type would: Enter evaluates, the arrows go through the
expressions typed. Errors are said: an invalid expression, a missing field.

*Find field or value*, above the tree, finds fields by name, by value
(numbers in decimal or `0x…` hex, enums by name or number, strings, bytes as
hex pairs) or by type (`u4be`): matching fields are underlined, folded structs
and lists say how many they hold, Enter goes to the next one (unfolding what
holds it), Shift+Enter to the previous one, Escape clears.

An integer may be an offset: when its value falls in the file, the footer
offers to *go to* it, from the start of the file and, inside a struct, from
the start of that struct; *‹ back* returns to the field followed (as many
times as followed).

The data inspector under the hex view reads the bytes at the cursor as
integers (8 to 64 bits, signed and unsigned), floats, a Unix time, bits and
UTF-8, little- and big-endian side by side. *Find* searches bytes (`89 50
4e 47`, spaced pairs) or text (`IHDR`); Enter goes to the next match,
Shift+Enter to the previous one.

The strip above the hex view shows the whole file: on top, which bytes the
fields describe (colored by top-level field, dithered where no field reads the
bytes, with the share described and *next gap* to jump to the next
undescribed range); below, the entropy (0 to 8 bits per byte), high in
compressed or encrypted data. The frame marks the part shown in the hex
view; click anywhere to go there.

*Show map* (in the header, off by default) adds a map of the file under the
panels: each field is a block as wide as the bytes it covers, with the
fields inside it on the rows below (like a flame graph), names in bold
before their values as in the tree, colored by kind (struct, list, number,
enum, text, bytes: always the same colors); bytes no field reads are
dithered as in the strip; fields
too small to see make one dotted run per row ("50 000 fields": click it to
zoom in). Lines mark the edges of the selected field. Click a block to
select its field, double-click to fit it; zoom with Ctrl + wheel, a pinch
or *+* and *−* (the wheel alone scrolls, as elsewhere), drag to pan.
Zoomed in, the bar on top shows the part of the file in view (click or drag
it to move) and the bottom row shows the bytes. With the map focused, the
arrows walk the tree, Enter fits the selected field, *+*, *−* zoom and
Escape or *0* show the whole file. Drag the line above the map to change
its height. It is hidden when the page opens.

The file can be edited. Select an integer, float, enum or string field: the
footer has its type (`u4be`, `str UTF-8`…) and a box to set a new value,
encoded in place (strings must keep their length in bytes; enums take their
number). In the hex view, type hex digits to overwrite the byte at the
cursor, arrows to move. The file is parsed again after each edit, edited
bytes are underlined, *Undo* (Ctrl+Z) reverts, *Download* saves the edited
file. A value that changes the size of something (a longer string, a
length field) is not rewritten around: the following fields are read from
where they are. Trees carry the type of scalar fields for this
(`tree::Field::ty`, `"ty"` in JSON).

Bytes can be inserted and deleted too. *insert* (or the Insert key) turns on
insert mode: bytes typed go in before the cursor. *Delete* (or the Delete
key) deletes the selected bytes, or the byte at the cursor. The lengths that
measure the field changed follow: an integer of the same struct, before the
field, whose value was the field's length (or the length from the field to
the end of the struct); a toast says which (`chunks[1].len 18 → 20`). Bytes
inserted go into the field of the byte at the cursor. Bookmarks after move
with the bytes. Each insertion or deletion, with its lengths, is undone at
once; checksums are offered to fix as after any edit. While the size of the
file has changed, the browser keeps the bookmarks as they were in the file
opened.

Files found inside the file (see [scanning](#scanning-for-embedded-files))
are marked on the coverage strip and listed under it (*N embedded files*):
click one to see its bytes, *Open* to open it as a file of its own (zlib
and gzip streams inflated first), *Back* to return.

The editor completes keys (those allowed where the caret is), types
(including the spec's own) and values as you type, or on Ctrl+Space; Enter
or Tab accepts, Escape closes. Keep the mouse on a key or a type to read what
it does. This is the help of [`kaitai-lsp`](../crates/kaitai-lsp/README.md).

**A field from bytes**: select bytes in the hex view (drag, Shift+click,
Shift+arrows), choose a name and a type (guessed from the bytes), *Add field*.
Right after what the spec reads, or further (the bytes between get a field
too), it goes at the end of the top-level `seq`; elsewhere it is an instance
with a `pos`. The spec only changes if the new field reads these bytes.
Sections must be in block style (one field per line, not `[{…}]`).

**Bookmarks**: with bytes selected, *Bookmark* names them (with the name in
the box). Bookmarked bytes have a line over them in the hex view (their name
on hover) and on the strip; *N bookmarks*, under the strip, lists them: click
one to select its bytes, then *Bookmark* again to rename it or *Add field* to
make it a field; ✕ removes it. The browser keeps them for the file (known by
its length and bytes as opened), not the file itself.

**Hints**: *hints*, above the hex view (or in the tree when the format is
not recognized), lists the leads of [`kaitai hints`](#kaitai-what-files-are) in the file:
strings with their length, NUL-terminated and UTF-16 strings, text xored
with one byte, offsets, sizes, padding, high entropy. Click one to select its
bytes, ready to be made a field. They are computed again after an edit. In
Rust: `kaitai_formats::hints(data)`, each `Hint` with its kind, byte range
and text.

**Checksums**: when an edit makes one wrong, *Fix* updates it. Known: PNG,
gzip, ZIP, OGG, TrueType and EDID checksums, and the file size in RIFF and
BMP headers when it is past the end (`kaitai_formats::checksums`). Specs do
not describe them: other formats are left as edited.

**Compare…** parses another file with the same format (or the spec in the
editor) and lists the fields that differ; click one to see it. List elements
are compared by position: an element added at the start makes the next ones
differ. Trees are limited (2000 elements of a list): it says when only a part
is compared.

**Agent demo** (*agent demo* in the header, or `#agents` at the end of the
address): an agent given a folder of photos and one instruction, played back:
it finds a ZIP hidden in one, EXIF with a GPS position in another, removes
them with `kaitai redact` and checks the copies with `kaitai audit`. The
commands and outputs are real; the files are drawn block by block as it goes.

**Offline, as an app**: once opened with a network, the Web IDE works
without one (a service worker keeps its files; online, they always come from
the server). Browsers offer to install it as an app (*Install* in Chrome's
address bar). Specs, files of one's own and bookmarks stay in the browser
either way; files opened are never kept.

**Files of one's own**: *+ file*, in the spec's header, adds a `.ksy` file
that specs import by its id (`meta: {imports: [common]}` finds the file whose
`meta/id` is `common`), from any spec, gallery ones included. Tabs over the
editor go from the spec to the files; editing a file parses the file opened
again with the spec. A file is named after its id, and ✕ on its tab removes
it. The browser keeps them, as it keeps the spec typed; *Share* links to the
spec only.

*Show Rust code*, in the header (off by default), adds a tab next to the spec with the
Rust parser generated for it, compiled in the browser with the default
options: the same code as `ksc-rs spec.ksy`. It follows the edits; when the
spec does not compile, the error is shown over the previous code, dimmed.
Nothing is compiled while the tab is not shown.

*Save* downloads the spec, *JSON* the tree. *Share* puts a link to the spec
in the address bar (and the clipboard): the spec is compressed in the part
after `#`, which browsers never send to the server; the file is not shared.

## What is supported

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

Not supported by compiled parsers, by design (no back-pointers, one static
type per value): reading `_parent` as a value, `parent: false`, runtime
casts of an ambiguous `_parent`, arrays of structs of different types (the
interpreter handles them). kaitai-rs never generates a silently wrong
parser: anything unsupported is a compile error.
