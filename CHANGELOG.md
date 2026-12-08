# Changelog

## Unreleased

The Web IDE gains an agent demo (`#agents`): an agent cleaning a folder of
photos with the `kaitai` CLI, played back with the files drawn as it goes.
The map no longer fails in Safari on files of many fields.

## 0.1.6

The `kaitai` CLI changes files and works on many at once: `set` edits
values (texts of any length included) and checks the result, `redact`
removes the metadata of images, `compare` diffs two files field by field,
`audit` finds the bytes no field reads, `query` finds files by their
values, `doc` documents a spec with RFC-style diagrams. All of them take
`--json` and are in `kaitai agent`, for agents. The Web IDE gains a map of
the file's fields. The runtime gains `kaitai_rt::edit`.

- `kaitai set FILE PATH=VALUE... --out NEW`: numbers, enums and texts
  encoded as their field is. A text of another length moves what follows
  it, and the lengths measuring it follow; a text of fixed size keeps its
  padding. Checksums and sizes the format requires (CRCs of PNG, ZIP,
  gzip, Ogg...) are updated. The new file is parsed again and written only
  if nothing but what was meant changed: setting a size or a count is
  refused, with nothing written.
- `kaitai redact FILE --out NEW`: PNG text, `eXIf` and `tIME` chunks, JPEG
  EXIF (GPS, camera), XMP, IPTC and comments, GIF comments, WebP EXIF and
  XMP removed; checked as `set` is (`-n`: only say what).
- `kaitai compare A B`: what differs, field by field, list elements
  aligned (a chunk inserted is one line). `kaitai tree --flat` names the
  file without its directory, and works as a git textconv for field by
  field diffs of binaries.
- `kaitai audit FILE|DIR...`: the bytes no field reads, where they are and
  what they hold (padding, text, files inside, high entropy), with a
  verdict per file (`clean`, `unread bytes`, `hidden data`).
- `kaitai query DIR --where 'png: ihdr.width > 4000'`: the files whose
  values meet a Kaitai Struct expression; on a list a field gives every
  element's (`chunks.type == "tEXt"`). `--show` prints values.
- `kaitai doc SPEC.ksy` (or a format id): Markdown documentation, fields
  drawn as in RFCs (bit fields included), then tables of fields, instances
  and enums.
- `kaitai_rt::edit` (`no_std`): `encode` a value as its field is,
  `lengths` the integer fields that measure later bytes, `resize` bytes
  with those lengths following.
- Web IDE: *Show map* adds a map of the file under the panels, off by
  default: each field a block as wide as its bytes, the fields inside it on
  the rows below, colored by kind of value; click to select, zoom (Ctrl +
  wheel, pinch, keys), drag to pan, unread bytes dithered.

## 0.1.5

The Web IDE as a tool for reverse engineering and for writing specs: find
fields by name or value, see in the spec where parsing stopped, follow
offsets, bookmark byte ranges, insert and delete bytes (lengths follow),
split a spec into files of one's own, evaluate expressions in a struct;
faster on large files, and it works offline and installs as an app. The
interpreter says which field failed (`Interpretation::error_field`) and
evaluates expressions (`interpret_eval`).

- Web IDE: *find field or value*, above the tree, finds fields by name,
  value or type, in the whole tree (folded parts included); Enter and
  Shift+Enter go from one to the next.
- Web IDE: when parsing stops early, the declaration of the field that
  failed is marked in the spec, and named in the status and over the tree.
  The interpreter says which field it is: `Interpretation::error_field`
  (its type and id).
- Web IDE: an integer whose value falls in the file can be followed as an
  offset (from the file's start or its struct's), and back.
- Web IDE: bookmarks, named byte ranges kept by the browser for the file:
  marked in the hex view and on the strip, listed under it, renamed, made
  fields. The selected item of the lists under the strip stays readable.
- Web IDE: bytes can be inserted (insert mode) and deleted; the lengths
  that measure the field changed follow, bookmarks move, Undo reverts each
  at once. Typing fast in the hex view no longer loses the cursor to the
  parse that follows each edit.
- Web IDE: specs in several files: *+ file* adds a `.ksy` file of one's own
  that specs import by its id, edited in a tab over the editor and kept by
  the browser. The WebAssembly module takes them with `kaitai_set_files`.
- Web IDE: a console under the tree evaluates expressions in the selected
  struct. `kaitai_codegen::interpret_eval` evaluates an expression in every
  struct of a type (as an instance added to it); `kaitai_eval` in the
  WebAssembly module.
- Web IDE: faster on large files (64 MB): byte search goes through native
  `indexOf` (~20× faster), coverage gaps come from the fields' spans instead
  of every byte, and the overview keeps its pixels between drawings. A file
  opened while the editor showed an imported file is parsed with the spec.
- Web IDE: works offline once opened online, and installs as an app: a
  service worker (network first, so never stale online), a manifest, icons.
- Web IDE: offline in Safari too: the page fetches the parsers' module
  and gives it to its worker (Safari does not route a worker's requests
  through the service worker); the module is compiled once, not again after
  a crash.

## 0.1.4

The Web IDE for files no spec describes yet, and for writing specs: the
spec typed is kept, the tree and the spec are linked, the leads of
`kaitai hints` are bytes to select; a lighter, finer landscape and a little
more contrast. The `kaitai` CLI has two helps. `kaitai-lsp` gains
`outline`; `kaitai-formats` gains `hints` and `text`.

- Web IDE: the last spec typed is kept by the browser and the page opens on
  it next time, instead of the sample (*Reset* forgets it). A spec written or
  edited here also parses the next files opened, instead of being replaced by
  the spec of their detected format.
- Web IDE: the tree and the spec are linked: the declaration of the selected
  field is marked in the spec, and a click on a declaration selects it in the
  tree. `kaitai_lsp::outline` says where the types, fields, instances and
  parameters of a spec are declared (lines it spans), even while it is being
  typed; checked on the whole gallery.
- Web IDE: *hints* lists the leads of `kaitai hints` for the file (also
  offered when its format is not recognized); a click selects the bytes of
  one, ready to be made a field. `kaitai_formats::hints` returns them, each
  with its kind and byte range (`kaitai hints` prints the same text as
  before), and `kaitai_formats::text` the text heuristics they use.
- Web IDE: the landscape behind the panels is dithered again with 1-pixel
  dots and a third of the ink, shown unscaled (no thick patches); inks and
  borders have a little more contrast.
- Two helps: `kaitai --help` is short (the main commands, with examples) and
  `kaitai <command> --help` shows one command; `kaitai agent` is the reference
  for AI agents: every command and option, what to run when, output formats,
  JSON shapes, conventions and exit codes. A test keeps every option of the
  CLI in it.

## 0.1.3

The `kaitai` CLI, for people and AI agents: what files are (like `file`),
their fields and bytes, leads in files no spec describes, the writing of
specs, and a guide built in. The crates change (byte ranges of instances and
bit fields in trees, `Ctx::span_of`, `Value::to_json_at`, `Reader::bit_addr`)
and are published again.

- **Breaking**: `kaitai` has commands. `kaitai <file>...` says what each file
  is, like `file`: the format, its key facts (dimensions, architecture, sample
  rate...), what is hidden inside, why a file with a known signature does not
  parse. The tree is `kaitai tree`, the scan `kaitai scan`, the list `kaitai
  formats`, the licenses `kaitai licenses`; `--check` is gone (`kaitai <file>`).
- `kaitai hex`: the bytes of a file, each field in its color and named where
  it starts, the bytes no field describes, and how much of the file the spec
  describes.
- `kaitai tree` leaves out absent (`null`) fields, unless `--all`.
- For agents (and scripts): `kaitai tree --flat` (one line per value: `path =
  value  [type @offset+size]`), `kaitai get <file> <path>` (one value; `--raw`:
  its bytes; a wrong path lists the fields there), `kaitai check <spec>`
  (errors as `file:line:col`), `kaitai guide` (the method), and a skill in
  `skills/kaitai`. With `-k`, where parsing stops: offset and field.
  `kaitai hex` shows raw bytes when no spec applies.
- `Value::to_json_at`: the JSON of a value with its span.
- [Writing a .ksy spec](docs/writing-ksy.md): a guide to the .ksy language
  for agents and people (the loop with the CLI, every construct with an
  example, patterns, YAML pitfalls, error messages and what they mean);
  `kaitai guide ksy [topic]` prints it, or its sections about a topic. A test
  compiles each of its specs.
- `kaitai check` leaves out the warnings of imported specs.
- `kaitai hints`: leads in a file no spec describes (length-prefixed,
  NUL-terminated and UTF-16 strings, the file size, padding, high-entropy
  parts), tuned on real files to leave out what random data gives.
- `kaitai hints` also finds text xored with one byte when the key is also a
  header byte, and numbers pointing at a lead (offsets); it takes ~3 s on
  16 MiB. Text is told without knowing its language (printable ASCII or
  UTF-8, spaces between words, letters of any script, no table-like
  repetition), in `kaitai peek` too.
- From a fourth agent's try (French and German texts xored, a zlib stream, an
  index, a CRC), where a lead misled it: a string ending with a 0 at the start
  of a file is also told as a magic followed by a big-endian number (`NOTA`
  then u2be 2); `hints` links numbers to the files and streams found inside,
  and tells tables of records (offsets at one stride, and the header field
  pointing at them); `diff` no longer tells the zero high bytes of a number
  that differs as the same in all; `scan -x` tells the paths it writes; the
  guide covers processed strings, checksums and the `a..b` notation.
- `kaitai find FILE VALUE`: where a value one knows is stored, in every
  width, byte order and text encoding, with the field there when the format
  is known. `--at OFFSET` (tree, hex, get): a format or spec for a part of a
  file, with the file's offsets.
- From an agent studying files of known formats: values that need a
  struct's parent (ELF section names) are evaluated by the interpreter when
  compiled code cannot (`get`, `hex`, `tree -i`); `kaitai get --inflate`
  writes a value inflated (zlib, gzip, raw deflate: a zip entry); `kaitai
  tree` says when instances are left out; `[field=value]` ignores case and
  takes dots (`sections[name=.text]`); `diff` says how much it compared.
- `kaitai FILE` tells the checksums and sizes of the format that are wrong,
  with the right bytes (`bad_checksums` in JSON); RIFF files (WAV, AVI, WebP)
  are known by what they say at offset 8, not only by their name.
- `kaitai study FILE...`: unknown files in one command: what they are, what
  the samples share, and the leads in each (the overview an agent asked for).
- `kaitai diff`: samples of one format byte by byte, what is the same in all,
  what differs, and numbers that follow each file's size.
- `kaitai peek`: some bytes read every common way (integers and floats in
  both byte orders, possible offsets and lengths, Unix dates, text in ASCII,
  UTF-8 and UTF-16, one-byte xor keys ranked by how much they give words).
- From a second agent's try (three files of a format with bit fields and
  versions): conditional (`if:`) and bit fields have their type in trees
  (`u4be`, `b1`; the Web IDE edits only the types it can encode); `kaitai
  hex` names the fields of one byte together (`flags.{a,b,c}`) and says
  `+N more (-a)`; floats always have a decimal point; `kaitai FILE` points
  to `kaitai hex` for data; the guide shows expressions as `process`
  arguments and how to process some cases of a switch-on only.
- From an AI agent's first try at an unknown format with the CLI alone:
  `kaitai scan -x` also writes the inflated content of zlib and gzip streams
  (`<offset>.inflated`); `kaitai FILE` and `kaitai hex` tell a trailing
  CRC-32 or Adler-32 of what comes before; `kaitai -k spec.ksy FILE...` says
  how much of each file the spec describes; instances read from the data
  have their type in trees (`u4le`); `kaitai hex` without a spec says it
  once; `kaitai guide ksy` takes everyday words (`array`, `offset`,
  `endianness`).
- Bit fields have the right byte range in trees (`Reader::bit_addr`): those
  after the first in a byte were given an empty range after it.
- Trees give the byte range of instances read from the data: bytes and
  strings (`Ctx::span_of`), structs, switch-ons (`_span()` of their enums),
  under `if:` too. The Web IDE's coverage map counts them, when instances are
  shown. `kaitai hex` describes a PE at 99.8%, `/usr/bin/ls` at 96.5%.
- `kaitai hex`: the bytes of a struct its fields leave out (padding, data
  read again by instances) are the struct's.
- ZIP, JPEG, GIF, Ogg and ID3 files are detected by their first bytes, whatever
  their name (a `.jar`, a `.docx`), also in the Web IDE and the Python bindings.

## 0.1.2

The Web IDE only: the crates are the same as in 0.1.1, and stay at that version
on crates.io.

- The theme of https://rog3rsm1th.github.io/: ink on paper, JetBrains Mono, a few
  faded inks, panels slightly see-through over a dithered landscape.
- Light by default; the inverted theme when asked for.
- A "?" says what the site is.

## 0.1.1

- On crates.io: `kaitai-rt`, `kaitai-codegen`, `kaitai-rs-macros`, `ksc-rs`,
  `kaitai-lsp`.
- Generated code no longer warns about what a program does not use.
- **Breaking**: the crate of the `ksy!` macro is `kaitai-rs-macros` (it was
  `kaitai-macros`, the name of another project on crates.io).
- **Breaking**: `kaitai_rt::Error` is `#[non_exhaustive]`.

## 0.1.0

First release.

- **Compiler**: `.ksy` → Rust from `build.rs`, the `ksy!` macro or `ksc-rs`;
  zero-copy parsers, without `Rc`, `RefCell` nor `unsafe`, `no_std`-ready.
  The 192 formats of the official gallery compile; 314 of the 320 specs of
  the official test suite pass, the 6 others are refused when compiling.
- **Interpreter** for specs known at run time: 316 of 320.
- **Writing** (`Options::write`): what cannot be told to be right is an
  error. 264 of the 280 parsable specs of the test suite are written back
  byte for byte.
- `Options::serde`, `cache`, `lazy`; diagrams (Mermaid, Graphviz).
- **`kaitai`**: shows a file of any of 182 formats, finds the files inside a
  file (`--scan`), extracts them.
- **Web IDE**: live spec editing with completion, coverage and entropy of the
  file, editing, fields from selected bytes, checksums, comparison, generated
  Rust. Everything runs in the browser.
- **`kaitai-lsp`**: errors, documentation and completion in editors.
- **Python** bindings (`pip install ./crates/kaitai-py`).

Known limits: custom processors cannot be written back nor interpreted; the
Web IDE was not tried on iOS; the crates are not on crates.io.
