meta:
  id: dynamic
  encoding: UTF-8
seq:
  - id: magic
    size: 2
  - id: body
    type: body
  - id: names
    type: names
types:
  body:
    meta:
      endian:
        switch-on: _root.magic
        cases:
          '[0x49, 0x49]': le
          '[0x4d, 0x4d]': be
    seq:
      - id: value
        type: u2
      - id: forced_be
        type: u2be
      - id: nested
        type: nested
      - id: kind
        type: u1
      - id: payload
        size: 2
        type:
          switch-on: kind
          cases:
            1: word
            2: pair
    instances:
      later:
        pos: 2
        type: u2
      payload_as_word:
        value: payload.as<word>.w
      truncated:
        value: value.as<u1>
    types:
      # Inherits the computed endianness of `body`.
      nested:
        seq:
          - id: x
            type: u4
      word:
        seq:
          - id: w
            type: u2
      pair:
        seq:
          - id: a
            type: u1
          - id: b
            type: u1
  names:
    seq:
      - id: latin1
        type: strz
        encoding: ISO-8859-1
      - id: utf16
        type: str
        size: 4
        encoding: UTF-16LE
      - id: dos
        type: str
        size: 2
        encoding: CP437
