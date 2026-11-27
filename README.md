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
- big-endian bit fields `b1`…`b64` (`b1` -> `bool`)
- bytes and strings (`str`, `strz`): `size`, `size-eos`, `terminator`,
  `include`, `consume`, `eos-error`, `pad-right`, `contents`
- UTF-8 / ASCII encodings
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
- expressions: arithmetic, bitwise, comparisons, `and`/`or`/`not`, ternary,
  `a.b`, `a[i]`, `.size`, `.length`, `.first`, `.last`, `.to_i`, `.to_s`,
  `enum::value`, `_io.pos`/`.size`/`.eof`, literal byte arrays

Unsupported features produce an **explicit compile error** (never a silently
wrong parser), except `valid`, which is ignored with a warning.

### Official gallery coverage

62 of the 192 formats of
[kaitai_struct_formats](https://github.com/kaitai-io/kaitai_struct_formats)
compile, and the generated code for all of them type-checks with no errors or
warnings. `gif`, `tcp_segment` and `udp_datagram` are tested on real data.

Main blockers for the remaining formats:

| Feature | Formats blocked |
|---|---|
| `params` | 36 |
| `io:` on instances | 27 |
| little-endian bits (`bit-endian: le`, `b12le`) | 13 |
| `_root` / `_parent` | 13 |
| computed endianness | 4 |
| `process`, UTF-16 / cp437 encodings, `sizeof`, misc. | ~15 |

## Roadmap

In priority order (by number of gallery formats unblocked):

1. `params`
2. `_root` / `_parent` (context passed as parameters)
3. `io:` on instances
4. little-endian bit fields
5. `valid`, `process` (xor, rol, zlib), other encodings, computed endianness
6. Conformance suite based on [`kaitai_struct_tests`](https://github.com/kaitai-io/kaitai_struct_tests)
7. Benchmarks against the official Rust runtime
