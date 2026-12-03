# Contributing to kaitai-rs

How kaitai-rs works inside, and how to change it safely. For using it, see
[usage.md](usage.md). Commands and invariants are summarized in
[AGENTS.md](../AGENTS.md).

## Design decisions (do not "fix" these)

- **Zero-copy, no `Rc`/`RefCell`, no `unsafe` in generated code.** Fields
  borrow the input (`&'a [u8]`, `&'a str`); this is the point of the
  project (performance), and it shapes everything else.
- **No back-pointers.** A struct never points to its parent. `_parent.x` and
  `_root.x` are resolved at compile time: the caller evaluates the value and
  passes it down (see [Context values](#context-values)). Hence the 6 KST
  specs listed as unsupported (`crates/kaitai-conformance/build.rs`): they
  need a dynamic parent or dynamic typing. The interpreter, which has no
  such constraint, passes them.
- **One static type per value.** Expressions are typed at compile time
  (`ETy`); integers are `i64` with Kaitai's semantics (floor division,
  non-negative modulo, wrapping arithmetic).
- **Fail loudly.** Anything unsupported or invalid is a compile error with a
  message naming the type and field (`"png::chunk: `body`: …"`), never a
  silently wrong parser. Style problems are warnings.
- **No cache in instance methods** (would need `RefCell`); instances needed
  while parsing are computed once and stored instead.
- **The public API of generated code is stable**: `parse`/`read`, public
  fields, `#[derive(Debug, Clone, PartialEq)]`, enums with `Unknown(i64)`,
  `kaitai_rt::Error`. Changing it needs the maintainer's agreement.
- **No wasm-bindgen**: `kaitai-wasm` exports a plain C ABI and returns JSON.
- **The interpreter and compiled parsers must agree** on every tree.

## Pipeline

```
.ksy ──kaitai-ksy──▶ TypeSpec ──load_imports──▶ [Loaded]
     ──Compiler::new──▶ types, enums (collect, collect_enum)
     ──resolve_fields / resolve_struct_params / box_recursion / compute_parents──▶ resolved model
          ├──run(): emit() until a fixed point ──syn + prettyplease──▶ Rust code   (emit.rs, expr.rs)
          └──interpret(): execute the model on data ──▶ tree::Value               (interp.rs)
```

### The resolved model (`lib.rs`)

- `TypeInfo`: one per type (nested and imported included), with `fields:
  Vec<Field>` (params first, then `seq`), `instances`, `endian`
  (`TypeEndian::{None, Fixed, Computed, Inherited}`), `ns` (file id), `path`.
- `Field`: `elem: ElemTy`, `repeat: Repeat`, `cond`, `process: Option<Process>`,
  `valid: Vec<Valid>`, `parent` (`parent:` key), `param`.
- `ElemTy`: `Prim` (with the `Reader` method, or `dyn_methods` for computed
  endianness), `Bits(n, endian)`, `Bytes(BytesSpec)`, `Str(BytesSpec, Enc)`,
  `User { id, size, args, boxed }`, `Enum { src, id }`, `Switch(sid)`,
  `Stream`.
- `SwitchInfo` (in `Compiler::switches`): `on`, `arms`, `variants`,
  `fallback` (`Default`, `Raw`, `Unmatched`), `size`.
- `EnumInfo`: `(value, Rust name, doc, Kaitai id)` per member.

### Emission (`emit.rs`, `expr.rs`) and the fixed point

`emit()` generates every type; while doing so, expressions discover what a
type needs from its context, which changes signatures and lifetimes. `run()`
therefore loops `compute_lifetimes(); emit()` until these stop changing:

- `ctx_params[tid]`: implicit parameters (`CtxParam`) for `_parent…`/`_root…`;
- `lazy_args[tid]`: context values passed to instance methods instead;
- `inst_uses`: which context arguments each instance method uses;
- `cached`: instances evaluated while parsing (stored in `_c_x` fields);
- `io_needed` → `stores_io`: the type keeps `_io`/`_root_io` (only when a
  method or an expression uses them);
- `retry`: set when anything else changed.

`expr(&Expr, &Cx) -> (TokenStream, ETy)` generates an expression. `Cx` says
where: `tid`, `prior` (fields already read), `self_mode` (inside an instance
method: fields are `self.x`), `underscore`/`in_repeat` (`_`, `_index`),
`type_io` (instance with `io:`), `tree_root` (inside `_tree`), …

### Context values

`ctx_value` resolves `_parent.a.b` / `_root.a.b` in type `T` to a
`CtxParam` of `T`, in one of three modes (`CtxKind`):

- `Stored`: a scalar, copied into `T` (a hidden public field) when the
  caller parses it;
- `Ref`: a reference passed to `T::_read`, valid while parsing only;
- `MethodArg`: not available when `T` is parsed (read later, or through an
  instance): `T`'s instance methods take it as an argument.

The caller computes the value in its own context (`emit_args`). `_parent` is
resolved within the file defining the type and must be unambiguous.

## Where each feature lives

| Feature | Resolution (`lib.rs`) | Code generation | Interpreter (`interp.rs`) |
|---|---|---|---|
| imports, opaque types | `load_imports`, `resolve_import`, `opaque_type_names` | — | same |
| integers, floats, endianness | `parse_prim`, `parse_endian` | `emit_elem` | `read_prim`, `read_body` (computed endianness) |
| bit fields | `parse_prim` (`Bits`) | `emit_elem`, `bits_ty` | `read_elem` |
| bytes, strings, terminators, padding | `bytes_spec`, `check_encoding` | `emit_bytes` | `read_bytes`, `decode` |
| `contents` | `bytes_spec` | `emit_bytes` | `read_bytes` |
| user types, `size`, substreams | `resolve_elem` | `emit_elem`, `emit_args` | `read_elem`, `sized`, `read_obj` |
| `params` | `resolve_param`, `resolve_struct_params` | `emit_type`, `emit_args` | `read_body` |
| `enum` | `collect_enum`, `with_enum`, `resolve_enum` | `emit_enum` | `V::Enum` |
| `switch-on` | `resolve_switch` | `emit_switch_enum`, `case_pattern`, `emit_elem` | `read_elem` (`Switch`) |
| `if` | `resolve_field` | `emit_field_value` | `read_field` |
| `repeat` (`expr`, `eos`, `until`) | `resolve_field` | `emit_field_value_unchecked` | `read_field`, `repeat` |
| `process` (+ custom) | `resolve_field` | `emit_processed`, `emit_processed_method`, `parse_processed` | `read_one`, `read_raw`, `process` |
| `valid` | `parse_valid` | `emit_valid` | `read_one` |
| instances (`value`, `pos`, `io`) | `resolve_instance` | `emit_instance_method`, `emit_positioned`, `instance_value` | `instance`, `eval_instance` |
| diagrams (`--mermaid`, `--dot`) | — | `diagram.rs` (on the resolved model); expressions print with `Display` (`kaitai-expr`) | — |
| `Options::write` (serialization) | — | `write.rs` (`emit_write`, `write_elem`, `write_bytes`), `kaitai_rt::Writer`; KST round trips (`kst_write_*`), `KAITAI_WRITE=1` for the gallery and `real_files`. Objects are identified by where they were read (`_origin`, `Origin`, `_addr`), so instances computed again find their streams; `_write_in` passes the root down for `_root` context values (`root_method_args`, a `match` scrutinee keeps temporaries alive); `stream_owner_covers` skips redundant `io:` instances. Each byte has a provenance (`VALUE`, `PARTIAL`, `PADDING`, `FILLER`); `finish_from` fills the unsure ones from the original, or fails (`Checks`: moved, conflicting or cloned objects) | — |
| stream values (`value: _io.pos`…) | — | `instance_value`: value instances depending on `_io` (`depends_on_io`) are cached in a slot at their first evaluation while parsing, like `pos:` instances (`io_values`); otherwise the stream is where the struct ends | instance cache, `instance` (stream put back at the object's end) |
| `Options::lazy` | — | `lazy.rs` (`mark_lazy`, eligibility), `kaitai_rt::LazyArray`; `KAITAI_LAZY=1` for KST and the gallery | — |
| `Options::cache` | — | `caches`, `kaitai_rt::InstanceCache` (`KAITAI_CACHE=1` runs KST and the gallery with it) | — |
| `_parent`, `_root` | `compute_parents` | `ctx_value`, `method_args`, `emit_args` | `member`, `read_obj` (root) |
| `parent:` key | `resolve_field` | `Cx::parent_override` | `read_field` (`child_parent`) |
| expressions | `parse_expr` (`kaitai-expr`) | `expr`, `expr_raw`, `binary`, `attr`, `cast` | `eval`, `binary`, `attr` |
| `sizeof`, `_sizeof` | — | `sizeof_of`, `type_bits`, `elem_bits` | `sizeof`, `type_bits` |
| recursion | `box_recursion`, `infinite_fields` | `Box<T>`, `InfiniteRecursion` | depth limit in `read_body` |
| `_tree` (`Options::tree`) | `format_info` | `emit_tree`, `tree_*` | `tree`, `value` |
| names | `names.rs`, `unique_name` | — | `intern` |

## Runtime (`crates/kaitai-rt`)

`Reader` (zero-copy stream: integers, bits, bytes, terminators, `seek`,
`substream`; `state`/`from_state` for the interpreter), `Error`, decoding
(`decode`, `decode_label`), `process_*`, `ops::{div, modulo}`, helpers used
by generated code (`index`, `to_usize`, `substring`, `find_byte`…), `tree`
(generic value tree and its JSON), `kst` (conformance only). Anything called
per field by generated code must be `#[inline]`: there is no cross-crate
inlining otherwise. Measure with `examples/bench.rs` (kaitai-tests).

## Tests

| Layer | Where | Run |
|---|---|---|
| unit tests | `src/` of each crate | `cargo test` |
| compile errors | `crates/kaitai-codegen/tests/errors.rs` | `cargo test` |
| end to end | `crates/kaitai-tests/formats/*.ksy` + `tests/*.rs` (`formats/tree/` is compiled with `tree`) | `cargo test` |
| KST, compiled | `crates/kaitai-conformance/build.rs` turns each `.kst` into a test: asserts become `value` instances injected in the format | `cargo test -p kaitai-conformance --test kst` |
| KST, interpreter | `crates/kaitai-conformance/tests/interp.rs` | `cargo test -p kaitai-conformance --test interp` |
| invalid formats | `crates/kaitai-conformance/tests/formats_err.rs` | `cargo test` |
| gallery compiles | `crates/kaitai-formats` | `cargo build -p kaitai-formats` |
| CLI, registry, wasm | `crates/kaitai-{cli,formats,wasm}/tests`, unit tests | `cargo test --workspace` |
| real files | `crates/kaitai-formats/examples/real_files.rs` | `cargo run -p kaitai-formats --example real_files` |
| coverage | `scripts/coverage.sh` | ~92% of lines |

## Debugging

- **A KST spec fails (compiled)**: `cargo test -p kaitai-conformance --test
  kst kst_<name>`; the instrumented code is in
  `target/debug/build/kaitai-conformance-*/out/kst_<name>.rs`; the spec in
  `vendor/kaitai_struct_tests/spec/ks/<name>.kst`, the format in
  `…/formats/`, the data in `…/src/`. Compare with the interpreter's result
  (`tests/interp.rs`), which is often easier to reason about.
- **A gallery format no longer compiles**: `cargo run -p ksc-rs --
  vendor/kaitai_struct_formats/<path>.ksy -I vendor/kaitai_struct_formats
  --tree > /tmp/x.rs`, then read the error or the code.
- **The interpreter differs from compiled code**: `KAITAI_INTERP=1
  KAITAI_FILES=<format> cargo run -p kaitai-formats --example real_files`
  prints the path of the first difference (`tree_diff`).
- **A real file fails**: `KAITAI_FILES=<format>` lists each file; `kaitai tree
  -i -o <file>` shows how far parsing went. Many failures come from the formats
  themselves (see the README's *Real files*).
- **Generated code**: `target/debug/build/<crate>-*/out/<name>.rs`;
  `touch crates/<crate>/build.rs` to regenerate.

## Adding a feature

1. Resolve it in `lib.rs` (or reject it with a clear message).
2. Generate it (`emit.rs`, `expr.rs`) and interpret it (`interp.rs`) with the
   same semantics.
3. Test it: a format in `crates/kaitai-tests/formats/` with a test, error
   cases in `crates/kaitai-codegen/tests/errors.rs`.
4. Check: `cargo test`, `cargo build -p kaitai-formats --features all-formats` (192/192, no
   warning), `cargo clippy --workspace --all-targets`, both KST tests (a spec
   that starts passing must leave its exclusion list),
   `KAITAI_INTERP=1 … real_files`.
5. Update `README.md` (*Status*) and `docs/usage.md` if users see it.
6. Commit in English: one commit per stable step, what and why.

## Web IDE (`web/`, `crates/kaitai-wasm`)

- `kaitai-wasm` exports `kaitai_alloc/free`, `kaitai_formats`,
  `kaitai_parse` (compiled gallery parsers), `kaitai_interpret`,
  `kaitai_source`; each stores a JSON string read with
  `kaitai_result_ptr/len`. It embeds the gallery's `.ksy` sources
  (`kaitai_formats::SOURCES`).
- `worker.js` loads `kaitai_wasm.wasm.gz` (inflated in JS), keeps the file
  in wasm memory, and answers `formats`, `source`, `data`, `parse`,
  `interpret`, `outline`… messages (listed at its top). A trap reloads the
  module.
- Help in the editor comes from `kaitai-lsp`: `complete`, `hover`, and
  `outline` (where types and fields are declared, read from the indentation
  so that a spec being typed has one) for the links between tree and spec.
- `app.js`: editor (textarea over a highlighted `<pre>`), tree (rows built
  lazily), virtualized hex view, splitters, theme. No framework, no build.
- `web/build.sh` uses the size-optimized `wasm` profile (`Cargo.toml`).

## Releasing

1. Set `version` in `Cargo.toml`, and describe it in `CHANGELOG.md`.
2. Dry run: the *Release* workflow from the Actions tab builds and tests every
   archive, and creates nothing. Locally: `python3 scripts/package.py <target>`.
3. Tag `v<version>` and push the tag: the archives go to a **draft** release.
4. Review it, and publish it by hand. Publishing puts its Web IDE on GitHub
   Pages (`pages.yml`), except for pre-releases.

Archives hold `THIRD-PARTY.txt`, the notices of the crates and formats built in
(`scripts/third_party.py`); a crate without a license file fails the build.

To crates.io, by hand (a published version can never be replaced):
`scripts/try_packages.sh 1.77` checks the packages, then, from a clean checkout
of the tag, `rm -rf target/package` and

```sh
cargo publish -p kaitai-rt -p kaitai-ksy -p kaitai-expr -p kaitai-codegen -p kaitai-rs-macros -p ksc-rs -p kaitai-lsp
```

Their versions are the same, and internal dependencies are exact (`=`): change
them together, in `Cargo.toml`.
