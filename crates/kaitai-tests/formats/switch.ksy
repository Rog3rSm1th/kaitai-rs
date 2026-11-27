meta:
  id: switch
  endian: le
  encoding: ASCII
seq:
  - id: records
    type: record
    repeat: eos
types:
  record:
    seq:
      - id: kind
        type: u1
        enum: kind
      - id: len
        type: u1
      - id: body
        size: len
        type:
          switch-on: kind
          cases:
            'kind::point': point
            'kind::name': str
            'kind::count': u4
      - id: tag
        type:
          switch-on: len
          cases:
            0: u1
            -1: u2
            _: empty
  empty: {}
  point:
    seq:
      - id: x
        type: s2
      - id: y
        type: s2
  by_string:
    seq:
      - id: magic
        type: str
        size: 2
      - id: body
        type:
          switch-on: magic
          cases:
            '"P1"': point
enums:
  kind:
    1: point
    2: name
    3: count
