meta:
  id: realfile_bugs
  imports:
    - lib/subfmt
seq:
  - id: pad
    type: u1
  - id: sub
    size: 3
    type: subfmt
  - id: num_headers
    type: u1
instances:
  # Like elf.ksy: headers are an instance, names a table they point into.
  headers:
    pos: 5
    type: header
    repeat: expr
    repeat-expr: num_headers
  names:
    pos: headers[0].ofs
    size: headers[0].len
    type: blob
  # A switch-on without a matching case reads nothing: repeat-eos must stop.
  endless:
    pos: 0
    type:
      switch-on: pad
      cases:
        0xff: blob
    repeat: eos
types:
  header:
    seq:
      - id: ofs
        type: u1
      - id: len
        type: u1
    instances:
      # Reaches into `names`, which needs `headers`: must stay lazy.
      name:
        io: _root.names._io
        pos: 0
        size: 2
  blob:
    seq:
      - id: data
        size-eos: true
