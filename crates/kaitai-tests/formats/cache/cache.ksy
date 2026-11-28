meta:
  id: cache
  endian: le
seq:
  - id: ofs
    type: u1
instances:
  point:
    pos: ofs
    type: point
  name:
    pos: 0
    size: 2
types:
  point:
    seq:
      - id: x
        type: u2
      - id: y
        type: u2
