# Writing a .ksy spec

How to describe a binary format in Kaitai Struct's `.ksy` language, for
kaitai-rs: written for AI agents, useful to anyone. `kaitai guide ksy` prints
this page; `kaitai guide ksy <topic>` only the sections about a topic
(`kaitai guide ksy repeat`).

A `.ksy` file is YAML. It says what a file contains, in order (`seq`), what
can be found elsewhere in it (`instances`), and how its parts are built
(`types`). kaitai-rs compiles it to a Rust parser, or interprets it directly
(`kaitai ... -k spec.ksy`). What it cannot do right is an error, never a
parser that reads wrong.

## The loop

Write a spec in small steps, checking each one against real files:

```sh
kaitai hex FILE                      # 1. the raw bytes (and the format, if known)
kaitai check my.ksy                  # 2. errors as my.ksy:LINE:COL
kaitai hex -k my.ksy FILE            # 3. what the spec reads; the gaps at the end
kaitai tree --flat -k my.ksy FILE    # 4. every value: path = value  [type @offset+size]
kaitai get -k my.ksy FILE PATH       # 5. one value
```

- Start with what is certain (a magic number, a version, a size), end with
  `- id: rest` + `size-eos: true`, and refine `rest` step by step.
- `kaitai hex -k` lists the bytes no field describes: each gap is either
  padding, data your spec skips, or a field to add.
- When parsing stops, kaitai prints the offset and the last field read:
  `parsing stopped (at offset 0x2a, after chunks[1].type)`. The field after
  it has a wrong type or size, or a size read from a wrong field.
- Values that look absurd (a length of 1946157056, a count of 0 everywhere)
  usually mean a wrong endianness or an offset off by a few bytes.
- Try the spec on several files of the format: one file proves little.
- Ranges such as `0x10..0x20` exclude their end: 16 bytes, from 0x10 to
  0x1f.
- Formats of the Kaitai Struct gallery are already known: `kaitai formats`
  lists them, `kaitai FILE` detects them. Import them rather than rewriting
  them (see [Imports](#imports)).

## Skeleton

```yaml
meta:
  id: my_format          # lowercase, `_`: the name of the root type
  title: My format       # optional
  file-extension: myf    # optional
  endian: le             # default byte order: le or be
seq:
  - id: magic
    contents: [0x4d, 0x59, 0x46, 0x00]
  - id: version
    type: u2
  - id: num_records
    type: u4
  - id: records
    type: record
    repeat: expr
    repeat-expr: num_records
  - id: rest
    size-eos: true
types:
  record:
    seq:
      - id: kind
        type: u1
        enum: record_kind
      - id: len_body
        type: u2
      - id: body
        size: len_body
enums:
  record_kind:
    1: text
    2: image
```

Identifiers (`id`, type, enum and enum value names) are lowercase, with
digits and `_`, starting with a letter. By convention: `len_x` is the size of
`x`, `num_x` its number of elements, `ofs_x` its offset.

## meta

- `id` (required): the root type's name.
- `endian: le | be`: byte order of `u2`, `s4`, `f8`... without a suffix.
  Without it, every multi-byte number needs `le`/`be` in its type (`u4le`).
  It can depend on the data, read before: put it on a type, which then
  reads in that order (as do the types inside it):

```yaml
meta:
  id: endian_by_magic
seq:
  - id: magic
    size: 2
  - id: body
    type: body
types:
  body:
    meta:
      endian:
        switch-on: _parent.magic
        cases:
          '[0x49, 0x49]': le     # "II", as in TIFF
          '[0x4d, 0x4d]': be     # "MM"
    seq:
      - id: value
        type: u4
```

- `bit-endian: be | le`: order of bit fields (default `be`, most significant
  bit first).
- `encoding`: default encoding of strings (`UTF-8`, `ASCII`...).
- `imports`: other specs to use as types (see [Imports](#imports)).

## Numbers

| Type | Size | Notes |
|---|---|---|
| `u1`, `s1` | 1 | unsigned, signed |
| `u2`, `u4`, `u8`, `s2`, `s4`, `s8` | 2, 4, 8 | `u4le`, `u4be`, or `meta/endian` |
| `f4`, `f8` | 4, 8 | IEEE 754 floats, `f4le`... |
| `b1` ... `b64` | bits | `b1` is a boolean; `b12le` / `b12be` for the bit order |

Bit fields follow each other inside bytes; a field that is not a bit field
starts at the next byte.

```yaml
meta:
  id: bit_flags
  endian: be
seq:
  - id: version
    type: b4        # high 4 bits of the first byte
  - id: header_len
    type: b4        # low 4 bits
  - id: is_compressed
    type: b1        # first bit of the next byte (a boolean)
  - id: reserved
    type: b7
  - id: total_len
    type: u2        # aligned on the next byte
```

## Bytes and strings

A field without `type` is bytes; its length is required, by one of:

- `size: 16`, or an expression: `size: len_body`, `size: num_entries * 8`;
- `size-eos: true`: everything left in the stream;
- `terminator: 0`: up to a byte (not included, unless `include: true`;
  consumed, unless `consume: false`).

`contents: [0x89, PNG]` (bytes or strings) reads fixed bytes and fails
(`invalid fixed contents`) if they differ: use it for magic numbers.

Strings are `type: str` with a size, or `type: strz` (NUL-terminated), and
an `encoding` (here or in `meta`):

```yaml
meta:
  id: strings_demo
  endian: le
  encoding: UTF-8
seq:
  - id: len_name
    type: u1
  - id: name
    type: str
    size: len_name
  - id: comment
    type: strz            # up to a 0 byte
  - id: tag
    type: str
    size: 8
    encoding: ASCII
    pad-right: 0x20       # spaces at the end removed
  - id: utf16_title
    type: str
    size: 32
    encoding: UTF-16LE
    terminator: 0         # stops at the first 0 byte... beware UTF-16:
                          # prefer a size and no terminator for UTF-16
```

Encodings: `UTF-8`, `ASCII`, `ISO-8859-1`, `windows-1252`, `UTF-16LE`,
`UTF-16BE`, `SHIFT_JIS`, and the others of the WHATWG list.

## YAML pitfalls

- Indent with spaces, never tabs; keys of one map at the same column.
- Quote expressions that contain `: `, `#`, or that start with `[`, `{`,
  `*`, `&`, `!`, `|`, `>`, `'`, `"`: `if: 'kind == 1'` is safe everywhere.
- In a one-line map (`{id: x, value: a + b}`), a comma ends the value:
  quote it (`{value: 'f(a, b)'}`) or write the map on several lines.
- Case keys of a switch-on that are strings or byte arrays are quoted
  twice: `'"IHDR"'`, `'[0x50, 0x4b]'`.

## Sequences: repeat

```yaml
meta:
  id: repeat_demo
  endian: le
seq:
  - id: num_points
    type: u2
  - id: points
    type: point
    repeat: expr               # a known number of times
    repeat-expr: num_points
  - id: tags
    type: tag
    repeat: until              # until a condition on the element just read
    repeat-until: _.kind == 0  # `_` is that element
  - id: samples
    type: s2
    repeat: eos                # until the end of the stream
types:
  point:
    seq:
      - id: x
        type: f4
      - id: y
        type: f4
  tag:
    seq:
      - id: kind
        type: u1
      - id: value
        type: u1
```

- `_index` is the index of the element being read (in `repeat-expr`,
  `repeat-until`, and expressions of the element's fields).
- `repeat: eos` with elements that can read nothing stops with an error
  instead of looping forever.
- `repeat: eos` reads up to the end of the *current stream*: give the field a
  parent with a `size` to repeat over a part of the file (next section).

## Sizes and substreams

A user type with `size` (or `size-eos`) is read from a substream of exactly
that many bytes: whatever the type does not read is skipped, and inside it
`size-eos` and `repeat: eos` stop at its end.

```yaml
meta:
  id: chunks
  endian: be
seq:
  - id: chunks
    type: chunk
    repeat: eos
types:
  chunk:
    seq:
      - id: len_body
        type: u4
      - id: kind
        type: str
        size: 4
        encoding: ASCII
      - id: body
        size: len_body
        type: chunk_body      # parsed within its len_body bytes
      - id: crc
        type: u4
  chunk_body:
    seq:
      - id: entries
        type: u2
        repeat: eos           # up to the end of the body, not of the file
```

Use substreams for every length-prefixed block: a mistake inside stays
inside, and unknown trailing data is skipped.

## Conditions: if

```yaml
meta:
  id: if_demo
  endian: le
seq:
  - id: flags
    type: u1
  - id: extra
    type: u4
    if: flags & 1 != 0        # absent (null) when false
  - id: name
    type: strz
    encoding: ASCII
    if: flags & 2 != 0
```

## Enums

```yaml
meta:
  id: enum_demo
  endian: le
seq:
  - id: kind
    type: u2
    enum: kind
  - id: payload
    size: 4
    if: kind == kind::data
enums:
  kind:
    0: none
    1: data
    0x10: text           # numbers in any base
    0xff:
      id: last
      doc: documented value
```

A value that is not listed is kept as a number (`kaitai tree` shows it as
`unknown`), not an error. In expressions: `kind::data`, `kind.to_i`.

## Types and parameters

`types` holds the types of the spec; they can be nested (`types` inside a
type) and are found by name from the inside out (`outer::inner` from
elsewhere). A type can take parameters:

```yaml
meta:
  id: params_demo
  endian: le
seq:
  - id: width
    type: u1
  - id: rows
    type: row(width)          # arguments are expressions
    repeat: expr
    repeat-expr: 2
types:
  row:
    params:
      - id: num_cells
        type: u1              # integers, floats, bool, str, bytes, enums
    seq:
      - id: cells
        type: u1
        repeat: expr
        repeat-expr: num_cells
```

`_parent` (the struct containing this one) and `_root` (the top) can be read
in expressions: `size: _parent.len_entry`, `if: _root.version >= 2`. Prefer
parameters when a value comes from far: they make the dependency explicit.

## Choosing a type: switch-on

```yaml
meta:
  id: switch_demo
  endian: le
seq:
  - id: records
    type: record
    repeat: eos
types:
  record:
    seq:
      - id: kind
        type: u1
      - id: len_body
        type: u2
      - id: body
        size: len_body
        type:
          switch-on: kind
          cases:
            1: text_body
            2: point_body
            _: unknown_body    # optional: without it, unmatched bodies stay bytes
  text_body:
    seq:
      - id: text
        type: str
        size-eos: true
        encoding: UTF-8
  point_body:
    seq:
      - id: x
        type: s4
      - id: y
        type: s4
  unknown_body:
    seq:
      - id: data
        size-eos: true
```

Cases can be numbers, enum values (`kind::text`), strings (`'"IHDR"'`, the
inner quotes are part of the value) or byte arrays (`'[0x50, 0x4b]'`). Give a
switch-on field a `size`: an unmatched case is then skipped as bytes.

## Instances

`instances` are values that are not in sequence: read at an offset, or
computed. They are evaluated when used.

```yaml
meta:
  id: instances_demo
  endian: le
seq:
  - id: ofs_index
    type: u4
  - id: num_entries
    type: u4
instances:
  index:                       # read elsewhere in the file
    pos: ofs_index
    type: entry
    repeat: expr
    repeat-expr: num_entries
  trailer:                     # the last 8 bytes
    pos: _io.size - 8
    size: 8
  has_entries:                 # computed
    value: num_entries > 0
types:
  entry:
    seq:
      - id: ofs_data
        type: u4
      - id: len_data
        type: u4
    instances:
      data:
        io: _root._io          # positions in the whole file, not in `entry`
        pos: ofs_data
        size: len_data
```

- `pos` is relative to the current stream: inside a substream, add `io:
  _root._io` to use offsets of the whole file.
- `seq` fields can use instances, which are read when first needed: a
  footer giving the offset of a table (`instances: {footer: {pos: _io.size
  - 6, type: footer}}`) can size the data before it (`size: footer.ofs_index
  - _io.pos`).
- Bytes read by instances count as described in `kaitai hex -k`, as those
  of `seq` fields do.
- `value` instances are expressions; give them `if:` to make them optional.
- `kaitai tree -i` and `kaitai hex` evaluate instances; `kaitai tree` alone
  does not.

## Expressions

Used by `size`, `if`, `repeat-expr`, `pos`, `value`, switch-ons...

- Numbers `12`, `0x1f`, `0b101`, `1_000`; strings `"x"` or `'x'`; booleans
  `true`/`false`; byte arrays `[0x50, 0x4b]`.
- Arithmetic `+ - * / %`, bits `& | ^ << >> ~`, comparisons `== != < <= > >=`,
  logic `and or not`, `cond ? a : b`.
- Fields of this type by name; `_parent.x`, `_root.x`, `other_field.sub`.
- `_io.pos`, `_io.size`, `_io.eof`: the current stream.
- `_index`, and `_` in `repeat-until`.
- Methods: `.to_i` (enum or string to integer), `.to_s` (integer to string,
  bytes to string with an encoding: `.to_s("ASCII")`), `.length` (string),
  `.size` (bytes, array), `.first`, `.last`, `[i]`, `.min`, `.max`,
  `.reverse`, `.substring(a, b)`, `.as<type>` (cast), `x._sizeof`,
  `sizeof<type>`.
- Enum values: `kind::data`.

Integer division truncates toward minus infinity, as in Python (`-7 / 2 == -4`),
and `%` is always positive.

## Checking values: valid

```yaml
meta:
  id: valid_demo
  endian: le
seq:
  - id: version
    type: u1
    valid:
      min: 1
      max: 3
  - id: kind
    type: u1
    valid:
      any-of: [1, 2, 4]
  - id: len_header
    type: u2
    valid:
      expr: _ % 4 == 0        # `_` is the value
  - id: zero
    type: u1
    valid: 0                  # short for `eq: 0`
```

A failed `valid` stops parsing with an error naming the field: a good way to
find out early that a guess about the format is wrong.

## Processed data

`process` transforms bytes before they are parsed:

```yaml
meta:
  id: process_demo
  endian: le
seq:
  - id: len_packed
    type: u4
  - id: packed
    size: len_packed
    process: zlib             # also: xor(0x5a), xor([1, 2]), rol(3), ror(3)
    type: inner               # parsed from the inflated bytes
types:
  inner:
    seq:
      - id: count
        type: u4
```

`process` applies to sized bytes and user types, not to `type: str`: for
processed text, parse the bytes as a type that holds the string
(`hidden_body` below). Arguments are expressions: `xor(key)` with a key read
before, `xor(key + 1)`. To transform only some cases of a switch-on, give those cases a type
that holds the processed field:

```yaml
meta:
  id: process_some_cases
  endian: be
seq:
  - id: key
    type: u1
  - id: records
    type: record
    repeat: eos
types:
  record:
    seq:
      - id: kind
        type: u1
      - id: len_body
        type: u2
      - id: body
        size: len_body
        type:
          switch-on: kind
          cases:
            1: plain_body
            2: hidden_body       # this one is xored
  plain_body:
    seq:
      - id: text
        type: str
        size-eos: true
        encoding: ASCII
  hidden_body:
    seq:
      - id: payload
        size-eos: true
        process: xor(_root.key)
        type: plain_body         # parsed from the unxored bytes
```

Offsets inside processed data are not offsets in the file: `kaitai hex`
shows the processed field as one block, and `kaitai tree --flat` gives its
fields a type but no offset.

## Checksums

A spec cannot compute a checksum (CRC-32, Adler-32...) to check one: read it
as a number, with a `doc:` saying what it covers. `kaitai FILE` and `kaitai
hex FILE` tell when the last 4 bytes of a file are the CRC-32 or Adler-32 of
what comes before them.

## Imports

A spec can use the types of another, or of the gallery:

```yaml
meta:
  id: with_import
  endian: le
  imports:
    - /image/png              # from the gallery (see `kaitai formats`)
seq:
  - id: len_thumbnail
    type: u4
  - id: thumbnail
    size: len_thumbnail
    type: png
```

Relative imports (`imports: [header]`) are found next to the spec; absolute
ones (`/common/vlq_base128_le`) in the gallery.

## Patterns

**Magic, then a version that changes the layout.**

```yaml
meta:
  id: versioned
  endian: le
seq:
  - id: magic
    contents: VER0
  - id: version
    type: u2
  - id: header
    type:
      switch-on: version
      cases:
        1: header_v1
        2: header_v2
types:
  header_v1:
    seq:
      - id: num_items
        type: u2
  header_v2:
    seq:
      - id: num_items
        type: u4
      - id: flags
        type: u4
```

**A table of contents: offsets and sizes, then the data elsewhere.**

```yaml
meta:
  id: archive_toc
  endian: le
seq:
  - id: num_files
    type: u4
  - id: files
    type: file_entry
    repeat: expr
    repeat-expr: num_files
types:
  file_entry:
    seq:
      - id: name
        type: str
        size: 16
        encoding: ASCII
        pad-right: 0
      - id: ofs_data
        type: u4
      - id: len_data
        type: u4
    instances:
      data:
        io: _root._io
        pos: ofs_data
        size: len_data
```

**Alignment.** Records padded to 4 bytes:

```yaml
meta:
  id: aligned
  endian: le
seq:
  - id: records
    type: record
    repeat: eos
types:
  record:
    seq:
      - id: len_data
        type: u2
      - id: data
        size: len_data
      - id: padding
        size: (4 - (2 + len_data) % 4) % 4
```

**A footer that says where things are** (read it as an instance:
`pos: _io.size - N`), **a length that includes its own header** (`size:
len_record - 4`), **a count stored after the data** (an instance reading it
at its offset, then the array as another instance).

**Unknown parts.** Keep them as named bytes (`- id: unknown1`, `size: 12`)
rather than skipping them: they show in `kaitai hex`, and stay easy to
refine.

## kaitai-rs specifics

- Anything unsupported is an error when compiling, with a message; no spec
  compiles into a parser that reads wrong.
- `kaitai ... -k spec.ksy` interprets the spec: no Rust compiler needed.
  The same spec compiles to Rust with `ksc-rs` or `build.rs`.
- Compiled parsers keep no pointer to their parent: they cannot read
  `_parent` as a value, take `parent: false`, cast an ambiguous `_parent`
  at run time, or hold structs of different types in one array. The
  interpreter (`-k`) handles these.
- Custom processors (`process: my_fx(...)`) are Rust functions you write:
  the interpreter cannot run them.
- `repeat: eos` stops with an error when an element reads nothing.
- Warnings (`kaitai check` prints them) are worth reading: for instance a
  `size_of_x` field only used as a size should be named `len_x`.

## Errors and what they mean

`kaitai check` and `kaitai ... -k` report errors like these:

| Message | Usually |
|---|---|
| `invalid YAML: did not find expected '-' indicator at line L column C` | a line indented by one space too many or too few |
| `invalid YAML: found character that cannot start any token` | a tab, or an expression to quote (see [YAML pitfalls](#yaml-pitfalls)) |
| `` `u4` has no endianness and `meta/endian` is missing `` | add `meta/endian`, or write `u4le`/`u4be` |
| `` type `x` not found `` | a typo, a type defined in another scope, a missing import |
| `` unknown or unsupported key `typ` `` | a misspelled key |
| `` `size` makes no sense for `u1` `` | a size on a fixed-size type |
| `` `x` is used before being read `` | an expression reading a field that comes later (use an instance) |
| `` value `x` is not in enum `e` `` | an enum literal the enum does not define |
| `invalid fixed contents at position N: expected [...], got [...]` | a `contents` (magic) that does not match: wrong format or offset |
| `unexpected end of stream at position N: K byte(s) requested, M available` | a size or count read from the wrong place, or the wrong endianness |
| `` validation failed for `x` `` | a `valid` did not hold: the guess is wrong for this file |
| `` `repeat: eos` element at position N consumed nothing (endless loop) `` | elements that can be empty: give them a size, or stop with `repeat: until` |

With `-k`, kaitai also says where parsing stopped: `parsing stopped (at
offset 0x2a, after chunks[1].type)`.

## Before calling it done

- `kaitai check` prints `ok`, and its warnings are understood.
- `kaitai hex -k` describes the files you have, or the gaps are explained
  (padding, unknown fields named as such).
- Every count, size and offset has been checked against several files.
- Field names say what they hold (`len_`, `num_`, `ofs_` prefixes), with a
  `doc:` where a value has a meaning that is not obvious.
- Reference: https://doc.kaitai.io/user_guide.html and the gallery's specs
  (`vendor/kaitai_struct_formats`, or https://formats.kaitai.io) as examples.
