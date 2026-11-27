meta:
  id: valids
  endian: le
  encoding: ASCII
seq:
  - id: version
    type: u1
    valid:
      min: 1
      max: 3
  - id: kind
    type: u1
    valid:
      any-of: [2, 4, 8]
  - id: color
    type: u1
    enum: color
    valid:
      in-enum: true
  - id: tag
    type: str
    size: 2
    valid: '"OK"'
  - id: values
    type: u1
    repeat: expr
    repeat-expr: 2
    valid:
      expr: _ % 2 == 0
  - id: payload
    size: 2
    process: xor(0xff)
enums:
  color:
    0: red
    1: green
