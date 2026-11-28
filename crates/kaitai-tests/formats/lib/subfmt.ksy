meta:
  id: subfmt
seq:
  - id: first
    type: u1
instances:
  # `_root` is this format's own root: its stream starts where it is read.
  second_via_root:
    io: _root._io
    pos: 1
    type: u1
