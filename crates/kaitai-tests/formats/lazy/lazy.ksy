meta:
  id: lazy
  endian: le
seq:
  - id: count
    type: u2
  - id: records
    type: record
    repeat: expr
    repeat-expr: count
  - id: used
    type: record
    repeat: expr
    repeat-expr: 2
  - id: trailer
    type: u1
instances:
  first_used:
    value: used[0].id
types:
  record:
    seq:
      - id: id
        type: u4
      - id: kind
        type: u1
      - id: flags
        type: b3
      - id: rest
        type: b5
