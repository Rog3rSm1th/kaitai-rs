meta:
  id: instances
  endian: le
  encoding: UTF-8
seq:
  - id: header
    type: header
  # Instance de valeur d'un sous-type utilisée dans le seq.
  - id: payload
    size: header.payload_len
  # Instance du type courant utilisée dans le seq (recopiée dans le parsing).
  - id: trailer
    size: trailer_len
instances:
  trailer_len:
    value: header.flags & 0x0f
  total_len:
    value: _io.size
  # Instance qui dépend d'une autre instance.
  double_trailer:
    value: trailer_len * 2
  mode:
    value: header.flags >> 4
    enum: mode
  # Lecture à une position absolue.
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
