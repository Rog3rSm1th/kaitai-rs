meta:
  id: sizes
  endian: le
seq:
  - id: magic
    contents: "SZ"
  - id: header
    type: header
  # Everything after the fixed-size prefix, up to `total_len`.
  - id: body
    size: header.total_len - magic._sizeof - header._sizeof
  - id: tail
    size: sizeof<footer> + bitsizeof<b4> / 4 - 1
types:
  header:
    seq:
      - id: total_len
        type: u2
      - id: flags
        type: b3
      - id: kind
        type: b5
      - id: pad
        size: 3
      - id: words
        type: u2
        repeat: expr
        repeat-expr: 2
  footer:
    seq:
      - id: crc
        type: u4
      - id: marker
        contents: [0xff]
