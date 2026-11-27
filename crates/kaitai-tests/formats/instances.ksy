meta:
  id: instances
  endian: le
  encoding: UTF-8
seq:
  - id: header
    type: header
  # Value instance of a subtype used in seq.
  - id: payload
    size: header.payload_len
  # Instance of the current type used in seq (inlined into parsing).
  - id: trailer
    size: trailer_len
instances:
  trailer_len:
    value: header.flags & 0x0f
  total_len:
    value: _io.size
  # Instance depending on another instance.
  double_trailer:
    value: trailer_len * 2
  mode:
    value: header.flags >> 4
    enum: mode
  # Read at an absolute position.
  name:
    pos: header.name_ofs
    type: strz
  table:
    pos: header.table_ofs
    type: entry
    repeat: expr
    repeat-expr: header.num_entries
  maybe:
    pos: 0
    type: u1
    if: header.num_entries > 100
types:
  header:
    seq:
      - id: flags
        type: u1
      - id: len_words
        type: u1
      - id: name_ofs
        type: u1
      - id: table_ofs
        type: u1
      - id: num_entries
        type: u1
    instances:
      payload_len:
        value: len_words * 2
  entry:
    seq:
      - id: key
        type: u1
      - id: val
        type: u1
    instances:
      sum:
        value: key + val
enums:
  mode:
    1: fast
    2: slow
