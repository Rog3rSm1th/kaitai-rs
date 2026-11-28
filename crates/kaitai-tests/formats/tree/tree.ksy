meta:
  id: tree
  endian: le
  bit-endian: be
seq:
  - id: magic
    contents: "TR"
  - id: num
    type: u2
  - id: ratio
    type: f4
  - id: flag
    type: b1
  - id: nibble
    type: b7
  - id: name
    type: strz
    encoding: ASCII
  - id: kind
    type: u1
    enum: kind
  - id: other_kind
    type: u1
    enum: kind
  - id: count
    type: u1
  - id: items
    type: item
    repeat: expr
    repeat-expr: count
  - id: maybe
    type: u1
    if: num == 0
  - id: body
    size: 2
    type:
      switch-on: kind
      cases:
        'kind::point': point
  - id: raw_body
    size: 2
    type:
      switch-on: other_kind
      cases:
        'kind::point': point
  - id: secret
    size: 2
    process: xor(0xff)
    type: point
  - id: blob
    size: 3
instances:
  doubled:
    value: num * 2
  label:
    value: '"n=" + name'
  half:
    value: ratio / 2
  is_big:
    value: num > 100
  kind_again:
    value: kind
  first_item:
    value: items[0]
  all_items:
    value: items
  head:
    pos: 0
    size: 2
  first_byte:
    pos: 0
    type: u1
types:
  item:
    seq:
      - id: v
        type: u1
    instances:
      blob_len:
        value: _root.blob.size
      parent_secret:
        value: _parent.secret.x
  point:
    seq:
      - id: x
        type: u1
      - id: y
        type: u1
enums:
  kind:
    1: point
    2: line
