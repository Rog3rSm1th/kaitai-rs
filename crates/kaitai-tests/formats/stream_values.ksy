meta:
  id: stream_values
  endian: le
doc: |
  Values read from the stream (`_io.pos`) are those of their first
  evaluation, however a field reaches them.
seq:
  - id: head
    type: u2
  - id: direct
    type: direct
  - id: indirect
    type: indirect
  - id: conditional
    type: conditional
  - id: skipped
    type: skipped
  - id: own_struct
    type: own_struct
  - id: later
    type: later
types:
  direct:
    seq:
      - {size: 0, if: start < 0}
      - {id: a, type: u2}
    instances:
      start: {value: _io.pos}
  indirect:
    seq:
      - {size: 0, if: twice < 0}
      - {id: a, type: u2}
    instances:
      start: {value: _io.pos}
      twice: {value: start * 2}
  conditional:
    seq:
      - {size: 0, if: start < 0}
      - {id: a, type: u2}
    instances:
      start: {value: _io.pos, if: 1 == 1}
  skipped:
    doc: The first field using it is not read, so it is not evaluated then.
    seq:
      - {id: flag, type: u1}
      - {id: never, size: start, if: flag == 77}
      - {id: a, type: u1}
      - {size: 0, if: start < 0}
      - {id: b, type: u1}
    instances:
      start: {value: _io.pos}
  own_struct:
    seq:
      - {size: 0, if: wrapped < 0}
      - {id: a, type: u2}
    instances:
      start: {value: _io.pos}
      wrapped: {value: 'start > 0 ? start : 0'}
      left: {value: _io.size - _io.pos}
  later:
    doc: Never used while parsing.
    seq:
      - {id: a, type: u2}
    instances:
      end: {value: _io.pos}
