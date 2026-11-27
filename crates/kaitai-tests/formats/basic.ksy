meta:
  id: basic
  title: Format de test couvrant le MVP
  endian: le
  encoding: UTF-8
doc: |
  Format inventé pour tester le compilateur de bout en bout.
seq:
  - id: magic
    contents: ["KT", 0x01]
  - id: version
    type: u2
  - id: flags
    type: flags
  - id: num_entries
    type: u1
  - id: entries
    type: entry
    repeat: expr
    repeat-expr: num_entries
  - id: extra
    type: u4be
    if: version >= 2
  - id: color
    type: u1
    enum: color
  - id: title
    type: strz
  - id: padded
    type: str
    size: 6
    pad-right: 0x20
  - id: words
    type: u2
    repeat: until
    repeat-until: _ == 0xffff
  - id: body_len
    type: u1
  - id: body
    type: body
    size: body_len
  - id: has_tail
    type: u1
  - id: tail
    size-eos: true
    if: has_tail != 0 and _io.pos < _io.size
types:
  flags:
    seq:
      - id: compressed
        type: b1
      - id: level
        type: b3
      - id: reserved
        type: b4
  entry:
    seq:
      - id: kind
        type: u1
        enum: kind
      - id: name_len
        type: u1
      - id: name
        type: str
        size: name_len
      - id: value
        type: s4
        if: kind == kind::number
    enums:
      kind:
        1: number
        2: label
  body:
    seq:
      - id: items
        type: u2be
        repeat: eos
enums:
  color:
    0: red
    1: green
    0xff:
      id: unknown
      doc: Couleur inconnue (renommée UnknownValue en Rust)
