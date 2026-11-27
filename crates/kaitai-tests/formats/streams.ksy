meta:
  id: streams
  endian: le
  encoding: ASCII
seq:
  - id: num_entries
    type: u1
  - id: entries
    type: entry
    repeat: expr
    repeat-expr: num_entries
  - id: strings
    size: 8
    type: string_table
types:
  entry:
    seq:
      - id: ofs_data
        type: u1
      - id: ofs_name
        type: u1
    instances:
      # Read from the root stream (absolute offset in the file).
      data:
        io: _root._io
        pos: ofs_data
        type: u1
      # Read from another field's substream.
      name:
        io: _root._io
        pos: ofs_name
        type: strz
      big:
        value: ofs_data * 10
        if: ofs_data > 4
  string_table:
    seq:
      - id: first
        type: strz
    instances:
      # No `pos`: read at the current position of the substream (after `first`).
      rest:
        type: strz
      second_from_io:
        io: _io
        pos: 0
        type: strz
instances:
  table_io_size:
    value: strings._io.size
