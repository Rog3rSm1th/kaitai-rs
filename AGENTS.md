# AGENTS.md

Guide for AI coding agents working on kaitai-rs: read it before changing
code. To help someone *use* kaitai-rs, read [docs/usage.md](docs/usage.md).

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
| `crates/kaitai-rs-macros` | `ksy!("x.ksy")` proc macro: compiles a spec in place (tracked with `include_bytes!`) |
| `crates/kaitai-no-std` | `#![no_std]` crate including generated parsers: building it (`--target thumbv7em-none-eabihf`) checks `no_std` support |
| `crates/ksc-rs` | Compiler CLI (`ksc-rs file.ksy -o out.rs -I dir [--tree]`) |
| `crates/kaitai-tests` | End-to-end tests: `formats/*.ksy` compiled by `build.rs`, checked in `tests/`; `examples/bench.rs` |
| `crates/kaitai-conformance` | Official KST specs (`vendor/kaitai_struct_tests`): compiled parsers (`build.rs` → generated tests) and the interpreter (`tests/interp.rs`); `kst_spec.rs` is shared by both |
| `crates/kaitai-formats` | The whole official gallery (`vendor/kaitai_struct_formats`) compiled with `_tree`, a `FORMATS` registry, embedded `.ksy` `SOURCES`; `examples/real_files.rs` |
| `crates/kaitai-cli` | `kaitai` binary: detects a file's format, prints its tree (`--ksy` uses the interpreter) |
| `crates/kaitai-py` | Python bindings (PyO3, `import kaitai_rs`): `pip install ./crates/kaitai-py`, tests in `tests/test_kaitai.py` |
| `crates/kaitai-lsp` | `.ksy` language server (stdio JSON-RPC, no framework): diagnostics from the compiler, hover and contextual completion in `src/lib.rs` (also used by the Web IDE) |
| `crates/kaitai-wasm` | C-ABI WebAssembly interface (no wasm-bindgen) for `web/` |
| `web/` | Web IDE (plain HTML/JS, no build step): `index.html`, `app.js`, `worker.js`, `sw.js` (offline, network first); `build.sh` builds the module; `test/`: tests in real browsers (no dependencies) |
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
node web/test/run.mjs           # Web IDE tests in Chrome and Firefox (Node 22; 20: --experimental-websocket), after web/build.sh
scripts/coverage.sh             # needs `rustup component add llvm-tools`
```

Generated code lands in `target/<profile>/build/<crate>-*/out/<name>.rs`;
read it when debugging code generation. Build scripts only rerun when their
inputs change: `touch crates/<crate>/build.rs` to force it.

## Invariants (check before committing)

- `cargo test` passes; `cargo clippy --workspace --all-targets` has no warning.
- **Gallery: 192/192 formats compile** without rustc or clippy warnings
  (`cargo build -p kaitai-formats --features all-formats`). By default only
  the 185 under permissive licenses are built in (182 in the registry, the
  3 others cannot be parsed on their own): never build copyleft formats
  into the tools by default.
- **Conformance, compiled: 314/320 pass, 0 fail**; the 6 others are listed
  with a reason in `UNSUPPORTED` (`crates/kaitai-conformance/build.rs`).
- **Conformance, interpreter: 316/320**; the 4 others (custom processors)
  are in `KNOWN_FAILURES` (`tests/interp.rs`). A spec that starts passing
  must be removed from the list (the test enforces it).
- **Serialization**: never a wrong file: what cannot be told to be right is
  an error. Every `kst_write_*` test passes (written over zeros, it parses
  to the same object) and `KAITAI_WRITE=1 … real_files` reports no `lossy`; `KAITAI_WRITE=1 cargo clippy -p
  kaitai-formats` stays clean.
- **Web IDE**: `node web/test/run.mjs` passes in Chrome and Firefox; what it
  does is tested there (`web/test/tests.mjs`).
- **Interpreter = compiled**: `KAITAI_INTERP=1 … real_files` reports no
  `interpreter differs` line.
- Unsupported features must **fail compilation with an explicit message**,
  never produce a silently wrong parser.
- Generated code: zero-copy, no `Rc`/`RefCell`, no `unsafe`, and no `std`
  (paths go through `::kaitai_rt::__alloc`): `kaitai-no-std` must build.
- **Everything in English**: code, comments, docs, error messages, commit
  messages. One commit per stable step; message = what and why.

## Where to read more

- [docs/contributing.md](docs/contributing.md): design decisions (what not
  to "fix"), the compiler pipeline and fixed point, context values
  (`_parent`/`_root`), a **feature → function map** (resolution, code
  generation, interpreter), test layers, debugging recipes, adding a feature.
- [docs/writing-ksy.md](docs/writing-ksy.md): how to write a `.ksy` spec
  (also `kaitai guide ksy`); its specs are compiled by a test, keep them so.
- [docs/usage.md](docs/usage.md): what users get: the generated API
  (`.ksy` → Rust types), errors, trees, the interpreter API, the CLIs, the
  Web IDE. Update it when a change is visible to users.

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
