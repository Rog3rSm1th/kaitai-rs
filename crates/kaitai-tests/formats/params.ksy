meta:
  id: params
  endian: le
  encoding: UTF-8
seq:
  - id: width
    type: u1
  - id: mode
    type: u1
  - id: rows
    type: row(width, mode == 1, kind::wide)
    repeat: expr
    repeat-expr: 2
  - id: tree
    type: node
types:
  row:
    params:
      - id: len
        type: u2
      - id: signed
        type: bool
      - id: kind
        type: u1
        enum: kind
    seq:
      - id: cells
        type: u1
        repeat: expr
        repeat-expr: len
    instances:
      first_cell:
        value: 'signed ? -cells[0] : cells[0]'
  # Recursive type: a node optionally contains another node.
  node:
    seq:
      - id: value
        type: u1
      - id: has_child
        type: u1
      - id: child
        type: node
        if: has_child != 0
enums:
  kind:
    1: narrow
    2: wide
