# AGENTS.md

Guide for AI coding agents working on kaitai-rs. Read it before changing
code; `README.md` is the user-facing documentation.

## What this is

A Rust rewrite of [Kaitai Struct](https://kaitai.io/): a `.ksy` → Rust
compiler that runs from `build.rs` (no Java), generating **zero-copy**
parsers (`&'a [u8]`, `&'a str`, **no `Rc`/`RefCell`** in generated code),
plus a `.ksy` interpreter, a CLI and a WebAssembly Web IDE.

## Layout

| Path | Role |
|---|---|
| `crates/kaitai-rt` | Runtime used by generated code: `Reader`, `Error`, decoding, `process_*`, `tree` (generic value tree + JSON), `kst` (conformance helpers) |
| `crates/kaitai-ksy` | serde model of `.ksy` files |
| `crates/kaitai-expr` | Expression parser (Pratt) → `Expr` AST |
| `crates/kaitai-codegen` | The compiler (`lib.rs`: loading, imports, resolution; `emit.rs`: structs/enums/reads; `expr.rs`: expressions; `names.rs`) **and** the interpreter (`interp.rs`) |
| `crates/ksc-rs` | Compiler CLI (`ksc-rs file.ksy -o out.rs -I dir [--tree]`) |
| `crates/kaitai-tests` | End-to-end tests: `formats/*.ksy` compiled by `build.rs`, checked in `tests/`; `examples/bench.rs` |
| `crates/kaitai-conformance` | Official KST specs (`vendor/kaitai_struct_tests`): compiled parsers (`build.rs` → generated tests) and the interpreter (`tests/interp.rs`); `kst_spec.rs` is shared by both |
| `crates/kaitai-formats` | The whole official gallery (`vendor/kaitai_struct_formats`) compiled with `_tree`, a `FORMATS` registry, embedded `.ksy` `SOURCES`; `examples/real_files.rs` |
| `crates/kaitai-cli` | `kaitai` binary: detects a file's format, prints its tree (`--ksy` uses the interpreter) |
| `crates/kaitai-wasm` | C-ABI WebAssembly interface (no wasm-bindgen) for `web/` |
| `web/` | Web IDE (plain HTML/JS, no build step): `index.html`, `app.js`, `worker.js`; `build.sh` builds the module |
| `vendor/` | Git submodules: `kaitai_struct_formats` (gallery), `kaitai_struct_tests` (KST). Never edit them. |
| `scripts/coverage.sh` | Line coverage of `cargo test` (build scripts included) |

## Commands

The machine this is developed on is modest (4 cores, 8 GB): **run heavy
builds at low priority on 3 jobs** (`nice -n 19 cargo … -j 3`).

```sh
cargo test                      # light default members: compiler, runtime, tests, conformance (~1 min cold)
cargo test --workspace          # + gallery (kaitai-formats), CLI, wasm: heavy
cargo clippy --workspace --all-targets   # must stay warning-free, generated code included
cargo fmt --all                 # rustfmt.toml: max_width 120
cargo run -p ksc-rs -- path/to/x.ksy -I vendor/kaitai_struct_formats   # see generated code
cargo run --release -p kaitai-tests --example bench                     # throughputs
KAITAI_INTERP=1 cargo run -p kaitai-formats --example real_files -- 30  # real files, compiled vs interpreted
KAITAI_FILES=png cargo run -p kaitai-formats --example real_files       # per-file status of one format
web/build.sh && python3 -m http.server -d web 8000                     # Web IDE (needs wasm32-unknown-unknown)
scripts/coverage.sh             # needs `rustup component add llvm-tools`
```

Generated code lands in `target/<profile>/build/<crate>-*/out/<name>.rs`;
read it when debugging code generation. Build scripts only rerun when their
inputs change: `touch crates/<crate>/build.rs` to force it.

## Invariants (check before committing)

- `cargo test` passes; `cargo clippy --workspace --all-targets` has no warning.
- **Gallery: 192/192 formats compile** without rustc or clippy warnings
  (`cargo build -p kaitai-formats`), 189 in the registry (the 3 others
  cannot be parsed on their own: parameters or inherited endianness).
- **Conformance, compiled: 314/320 pass, 0 fail**; the 6 others are listed
  with a reason in `UNSUPPORTED` (`crates/kaitai-conformance/build.rs`).
- **Conformance, interpreter: 316/320**; the 4 others (custom processors)
  are in `KNOWN_FAILURES` (`tests/interp.rs`). A spec that starts passing
  must be removed from the list (the test enforces it).
- **Interpreter = compiled**: `KAITAI_INTERP=1 … real_files` reports no
  `interpreter differs` line.
- Unsupported features must **fail compilation with an explicit message**,
  never produce a silently wrong parser.
- Generated code: zero-copy, no `Rc`/`RefCell`, no `unsafe`.
- **Everything in English**: code, comments, docs, error messages, commit
  messages. One commit per stable step; message = what and why.

## How the compiler works (`crates/kaitai-codegen`)

1. **Load** (`lib.rs`): parse YAML (`kaitai-ksy`), `load_imports` (relative
   to the file, then `Options::import_paths`; `Options::files` is an
   in-memory file system checked first).
2. **Resolve**: `Compiler::new` collects types, enums and names;
   `resolve_fields` turns each `seq`/`instances`/`params` entry into a
   `Field` with an `ElemTy` (`Prim`, `Bits`, `Bytes`, `Str`, `User`, `Enum`,
   `Switch`, `Stream`), `Repeat`, `cond`, `process`, `valid`;
   `resolve_struct_params`, `box_recursion` (recursive types get `Box`),
   `compute_parents`.
3. **Emit** (`run`): a fixed point. Emitting expressions discovers what each
   type needs from its context, which changes signatures, so `emit()` runs
   again until nothing changes:
   - `ctx_params`: implicit parameters for `_parent.x` / `_root.x`, as
     `CtxKind::Stored` (scalar copied into the struct), `Ref` (borrowed
     while parsing) or `MethodArg` (`lazy_args`: passed to instance methods);
   - `io_needed` / `stores_io`: a type keeps `_io`/`_root_io` only if a
     method or an expression uses them;
   - `inst_uses`, `cached` (instances computed while parsing).
   Then `syn` + `prettyplease` format the output.
4. **Expressions** (`expr.rs`): `Compiler::expr(&Expr, &Cx) -> (TokenStream, ETy)`.
   `ETy` is the static type of an expression (`Int`, `Float`, `Bool`, `Str`,
   `Bytes`, `Enum`, `User`, `Array`, `Io`, …); `Cx` is the context (current
   type, fields read so far, `self_mode` inside instance methods, …).
   Integers are `i64` with Kaitai semantics (`kaitai_rt::ops::div/modulo`).

Options: `tree` adds `_tree(&self, ctx, root) -> tree::Value` (with byte
spans) to every type; `kst` (hidden) adds what the conformance harness
compares.

## The interpreter (`crates/kaitai-codegen/src/interp.rs`)

`interpret(src, path, data, &options, &mut tree::Ctx)` runs steps 1–2 above,
then executes the resolved model: objects in an arena (`Obj` with `parent`,
`root`, fields, lazily evaluated instances), streams as windows on shared
buffers, values as `V`. It must build **exactly the same `tree::Value`** as
compiled `_tree` methods (field order, processed fields as bytes + parsed,
spans); `kaitai_formats::tree_diff` is the comparison. When changing a
semantic in one engine, change the other and check both conformance tests
and `KAITAI_INTERP=1 real_files`.

## Common tasks

- **Support a new `.ksy` feature**: resolve it in `lib.rs`, emit it in
  `emit.rs`/`expr.rs`, interpret it in `interp.rs`; add a format in
  `crates/kaitai-tests/formats/` + a test; error cases go in
  `crates/kaitai-codegen/tests/errors.rs`. Then run the gallery and
  conformance checks above.
- **Runtime helper**: `crates/kaitai-rt/src/lib.rs`; anything called per
  field by generated code is `#[inline]` (no cross-crate inlining otherwise).
- **Web IDE**: `web/app.js` (UI), `web/worker.js` (calls into wasm),
  `crates/kaitai-wasm/src/lib.rs` (exports; results are JSON strings read via
  `kaitai_result_ptr/len`). Rebuild with `web/build.sh`.
- **Performance**: measure with `examples/bench.rs` before and after.

## Gotchas

- `pkill -f <pattern>` also matches the shell running it if the pattern is
  in its command line: anchor it (`pkill -f '^python3 -m http.server'`).
- In zsh, an unquoted `$var` is not split into words (`scripts/coverage.sh`
  runs under `sh`).
- The gallery and the conformance suite are submodules: `git submodule
  update --init` if `vendor/` is empty.
- `web/kaitai_wasm.wasm*` are build outputs (git-ignored); the page loads the
  gzipped one and inflates it itself.
- `target/` grows fast with the gallery; `cargo clean` is safe.
