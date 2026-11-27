meta:
  id: exprs
  endian: be
seq:
  - id: a
    type: u1
  - id: b
    type: u1
  - id: sum_bytes
    size: a + b * 2 - 1
  - id: by_mod
    size: (a - 10) % 3
  - id: shifted
    size: (1 << 2) | (b & 0)
  - id: tern
    size: 'a > 100 ? 1 : 2'
  - id: hdr
    type: hdr
  - id: arr
    type: u1
    repeat: expr
    repeat-expr: hdr.counts[1] + hdr.counts.size - hdr.counts.first
  - id: idx
    type: u1
    repeat: expr
    repeat-expr: 3
  - id: last_check
    size: 1
    if: idx.last == 2 and arr[0] == 7 and not (a == 0)
  - id: neg
    size: -(-2)
types:
  hdr:
    seq:
      - id: n
        type: u1
      - id: counts
        type: u1
        repeat: expr
        repeat-expr: n
