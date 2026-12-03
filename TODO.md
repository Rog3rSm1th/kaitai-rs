# TODO

## Modifying files from the CLI

The library can write files back (`_write`, used by the Web IDE's editing)
and knows which checksums and sizes are wrong (`kaitai_formats::checksums`,
used by its "fix" button), but the CLI only reads. For patching a value,
building test cases or repairing a file:

- `kaitai set FILE PATH VALUE [-o OUT]`: write a value in place (same size,
  encoded as its field's type: `u4be`, `str:UTF-8`...), as the Web IDE does.
- `kaitai fix FILE [-o OUT]`: rewrite the checksums and sizes `kaitai FILE`
  reports as wrong.

Rules to keep: never write a file that cannot be told to be right (the
invariant of serialization); write to a new file unless asked to overwrite;
say what changed (offset, old and new bytes).

## Replace `serde_yaml`

`serde_yaml` 0.9 is archived and unmaintained (`kaitai-ksy`,
`kaitai-conformance`). `serde_norway` is a maintained fork with the same API,
the same licenses and MSRV 1.71: renaming the dependency and the
`serde_yaml::` paths is enough, and `cargo test` passes with it (tried). Not
`serde_yml`: a RustSec advisory marks it unsound. `kaitai_ksy` re-exports
`Mapping`, `Value` and the error type of `parse`: their type changes (public
API). Check that YAML errors still say `at line N column M`
(`crates/kaitai-wasm/src/lib.rs` relies on it).

## Consolidate the `kaitai` CLI before adding commands

The commands for agents (`hints`, `peek`, `diff`, `study`, `find`, `--at`...)
grew one at a time: `main.rs` is over 1000 lines with hand-written argument
parsing, and `tests/cli.rs` has about 9 tests for a dozen commands (`diff`,
`find`, `peek`, `hints` have one unit test each). Their outputs are a contract
for agents, so a silent regression is costly:

- one table of commands and their options instead of ad hoc parsing;
- one integration test per command, on its expected output (text and JSON).

## More tests for `kaitai-lsp`

Five tests only, while completion depends on where the caret is and the Web
IDE uses the same code. Cheap to write: "caret here → these completions",
hover on a field, diagnostics of a broken spec.
