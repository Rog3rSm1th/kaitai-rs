---
name: kaitai
description: Identify binary files and study their structure with the `kaitai` CLI (kaitai-rs) - what a file is, its fields with offsets, single values, bytes not described, files hidden inside, changing values safely, comparing two files field by field, and writing a .ksy spec for an unknown format. Use when asked what a file is, how a binary format is laid out, to extract or change a value, to compare binaries, to look for hidden or appended data, or to reverse engineer a file format.
---

# kaitai

`kaitai` knows the ~180 formats of the Kaitai Struct gallery (images, archives,
executables, fonts, audio, filesystems, network captures...) and reads any
other format from a `.ksy` spec. `kaitai agent` is the full reference (every
command and option, output formats, exit codes), `kaitai guide` the method; in
short:

```sh
kaitai study A B C                    # unknown files: all of the below at once (start here)
kaitai FILE...                        # what each file is, key facts, what is inside
kaitai tree --flat FILE               # one line per value: path = value  [type @offset+size]
kaitai get FILE ihdr.width            # one value; chunks.2.body; 'chunks[type=iend]'
kaitai get --raw FILE PATH > out.bin  # its bytes (--inflate: a zip entry's content)
kaitai hex FILE                       # bytes named by field; then the gaps no field describes
kaitai hex -s 0x400 -l 64 FILE        # a range (works without a spec too)
kaitai peek -s 0x27 -l 8 FILE         # bytes read every way: ints, floats, dates, text, xor
kaitai hints FILE                     # leads in raw bytes: strings, sizes, padding, entropy
kaitai find FILE 1600                 # where a known value is (any width/order/encoding), its field
kaitai tree -f zip --at 0x104 FILE    # a part of a file with a format or spec (-k), real offsets
kaitai diff A B C                     # samples of one format byte by byte: same / different
kaitai compare A B                    # two files of a known format, field by field: ~ path: old → new
kaitai audit FILE|DIR                 # bytes no field reads: hidden data, appended files, padding
kaitai set FILE ihdr.width=640 --out NEW   # change values; checksums updated; checked, else nothing written
kaitai query DIR -w 'png: ihdr.width > 4000' --show ihdr.width   # files whose values meet a condition
kaitai redact FILE --out NEW          # EXIF/GPS, XMP, texts, comments removed (png, jpeg, gif, webp); -n: dry run
kaitai scan FILE                      # files and zlib/gzip streams inside, by offset
kaitai scan -x DIR FILE               # ... extracted
kaitai check my.ksy                   # a spec's errors: my.ksy:LINE:COL
kaitai hex -k my.ksy FILE             # what a spec reads, and what it does not
kaitai doc my.ksy                     # a spec (or format id) as Markdown: RFC-style diagrams, field tables
```

Working with it:

- Prefer `tree --flat` and `get` to the drawn tree: full paths, offsets,
  sizes, and fewer tokens. Long lists are cut (`items[32..] … 120 more
  (--all)`): ask for elements with `get` instead of `--all`.
- A wrong path answers with the fields that exist there.
- `kaitai tree` leaves out instances (much of WAV, ELF sections...): add
  `-i`; `get`, `hex` and `tree -i` evaluate everything, ELF section names
  included (`'header.section_headers[name=.text].ofs_body'`).
- Quote paths with brackets (`'chunks[0]'`), or write `chunks.0`.
- `(by extension)` after a format means only the file name points to it.
- Unsure what some bytes are: `kaitai peek` instead of a script. A new
  format: `kaitai hints` on a file, `kaitai diff` on several samples.
- For an unknown format: `kaitai hex FILE` (raw bytes), write a small spec,
  `kaitai check`, then `kaitai hex -k spec.ksy FILE` and grow the spec where
  the gaps are. When parsing stops, kaitai says at which offset and after
  which field.
- Writing a spec: `kaitai guide ksy` is the full guide to the .ksy language
  (types, sizes, repeat, switch-on, instances, expressions, patterns, error
  messages); `kaitai guide ksy <topic>` prints one part (`repeat`, `switch`,
  `instances`, `errors`, `yaml`...; `array`, `offset`, `endianness` work too).
  Read the relevant part before writing.
- Check a spec on every sample at once: `kaitai -k spec.ksy *.ext` gives one
  line per file, with how much of it the spec describes, or where it stops.
- `scan -x` also writes the content of compressed streams (`OFFSET.inflated`);
  a trailing CRC-32/Adler-32 of the data is told by `kaitai FILE` and `hex`.
- To change a file, use `kaitai set` rather than a script: it encodes as the
  field is, updates checksums, and refuses (exit 1, nothing written) an edit
  that would change anything else; to see what an edit did, `kaitai compare
  OLD NEW`. A text may change length (the length fields measuring it
  follow); enums are set by number.
- Hidden or unexplained data: `kaitai audit` (a verdict per file; dirs are
  walked), then `kaitai hex -s OFFSET` or `kaitai scan` on what it points at.
- Looking for files by their content (in a directory, a disk image's
  files...): `kaitai query DIR --where 'FORMAT: CONDITION'` instead of a
  loop over `get`. The condition is a .ksy expression; on a list a field
  gives every element's (`chunks.type == "tEXt"`: one chunk is); a wrong
  field name is told, with the fields that exist (stderr).
- `--json` is available for `kaitai FILE...`, tree, hex, get, set, compare,
  audit, query, redact and scan.
- Exit codes: 0 ok, 1 failed, 2 usage error.

Install: a binary from https://github.com/Rog3rSm1th/kaitai-rs/releases, or
from a clone (with `--recursive`): `cargo install --path crates/kaitai-cli`.
