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
