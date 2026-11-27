# kaitai-rs

A Rust rewrite of [Kaitai Struct](https://kaitai.io/): a `.ksy` -> Rust
compiler that runs straight from `build.rs` (no Java), generating **zero-copy**
parsers (`&'a [u8]`, `&'a str`, no `Rc`/`RefCell`).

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

## Layout

| Crate | Role |
|---|---|
| `kaitai-rt` | Runtime: zero-copy `Reader`, primitives, bit fields, errors |
| `kaitai-ksy` | serde model of `.ksy` files |
| `kaitai-expr` | Expression language parser |
| `kaitai-codegen` | Type resolution and code generation (`quote` + `prettyplease`) |
| `ksc-rs` | CLI |
| `kaitai-tests` | End-to-end tests (`formats/*.ksy` compiled by `build.rs`) |

`cargo test` runs everything.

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
  `Cow<'a, str>` (borrowed when the text is pure ASCII)
- computed endianness (`meta/endian: {switch-on, cases}`), inherited by
  nested types
- `.as<type>` casts (integers, switch-on variants)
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
- `_parent.x` / `_root.x` as **implicit parameters**: the caller evaluates the
  value in its own context and passes it down, so there are no back-pointers.
  Streams (`_parent._io`, `_root.x._io`) are passed the same way. Limits:
  scalar values and streams only, `_parent` must be unambiguous (one parent type),
  and the value must already be parsed when the child is. When a type is
  parsed on its own, these values are extra `parse` arguments (sorted by name,
  after the explicit parameters)
- `io:` on instances (`_root._io`, `_io`, `field._io`), instances without `pos`
- recursive types (fields closing a containment cycle are boxed)
- `process: zlib | xor(key) | rol(n) | ror(n)`: the field stores the processed
  bytes as `Vec<u8>`; for a user type, a method of the same name parses them on
  demand (`chunk.text` is the decompressed data, `chunk.text()` the parsed
  struct borrowing it). zlib uses `miniz_oxide` behind the default `zlib`
  feature of `kaitai-rt`
- `valid` (`eq`, `min`, `max`, `any-of`, `expr`, `in-enum`), checked right
  after the field is read, on each element of repeated fields
- expressions: arithmetic, bitwise, comparisons, `and`/`or`/`not`, ternary,
  `a.b`, `a[i]`, `.size`, `.length`, `.first`, `.last`, `.to_i`, `.to_s`,
  `enum::value`, `_io.pos`/`.size`/`.eof`, literal byte arrays

Unsupported features produce an **explicit compile error**, never a silently
wrong parser.

### Official gallery coverage

134 of the 192 formats of
[kaitai_struct_formats](https://github.com/kaitai-io/kaitai_struct_formats)
compile. The generated code for all of them type-checks; the only rustc
diagnostic is a legitimate infinite-recursion warning caused by a bug in
`lvm2.ksy` itself. `png`, `gif`, `tcp_segment` and `udp_datagram` are tested on
real data.

## Roadmap

In priority order (by number of gallery formats unblocked):

1. integer `.to_s` and other methods returning owned strings
2. arrays and structs through `_parent` / `_root` (e.g.
   `_root.constant_pool[idx]` in instances): probably by passing the context
   explicitly to instance methods (`entry.name(&root)`), keeping the
   no-back-pointer design
3. Conformance suite based on [`kaitai_struct_tests`](https://github.com/kaitai-io/kaitai_struct_tests)
4. Benchmarks against the official Rust runtime
