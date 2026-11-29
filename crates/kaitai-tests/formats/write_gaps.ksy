meta:
  id: write_gaps
  endian: le
doc: What serialization must not lose or misplace.
seq:
  - id: num
    type: u1
  - id: items
    type: item
    repeat: expr
    repeat-expr: num
  - id: rest
    type: tail
    size-eos: true
types:
  item:
    seq:
      - id: len
        type: u1
      - id: slot
        type: slot
        size: len
      - id: tag
        type: u2
    instances:
      first:
        io: slot._io
        pos: 0
        type: u1
      len_again:
        pos: 0
        type: u1
  slot: {}
  tail:
    seq:
      - id: a
        type: u1
