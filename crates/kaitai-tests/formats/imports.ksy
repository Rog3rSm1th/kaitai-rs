meta:
  id: imports
  endian: le
  imports:
    - lib/vec2
seq:
  - id: origin
    type: vec2
  - id: unit
    type: vec2::unit
  - id: axis
    type: u1
    enum: vec2::axis
  - id: local
    type: u2
